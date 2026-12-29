/**
 * Spektrum: sehen, was man hört — und ein Rechteck davon dämpfen.
 *
 * ## Was hier steht
 *
 * Eine Ebene über der Nahansicht: dasselbe Zeitfenster (±1 Takt um die
 * Stelle), dieselbe Breite, dieselben Taktstriche — nur senkrecht steht
 * statt der Spuren die Frequenz. Wer ein Rechteck darin aufzieht, wählt
 * Zeit und Frequenz; die Klappe „Spektrum" im Werkzeugband dämpft
 * genau dieses Rechteck.
 */

import { token } from './websocket.js';
import { Ladelauf, Ladeanzeige, grafikBand, grafikAntwort } from './grafik-laden.js';
import { analyseMaterialAbfrage } from './analyse-material.js';
import { quellenCacheSchluessel, quellenAbruf, quelleAntwort, quelleBesitzGilt, quelleNeuBeobachten } from './quellen-fassung.js';

/** Wie viele Takte die Nahansicht zeigt — dieselbe Zahl wie dort. */
const NAH_TAKTE = 2;

/** Kopfgrösse des `HSG1`-Blocks (`ressourcen/spektrogramm.rs`). */
const KOPF = 44;

/** Mehr Spalten als Pixel bringt nichts. */
const SPALTEN = 512;
const ZEILEN = 128;

/** Ab wieviel Pixeln ein Zug als Rechteck gilt und nicht als Klick. */
const ZUG_MIN_PX = 6;

const SCHLUESSEL = 'hades-schnitt-spektrum';

const el = {};
let holeZustand = null;
let haken = null;
/** Das zuletzt geholte Bild samt seiner Kennung. */
let bild = null;
let holtGerade = '';
const grafikLauf = new Ladelauf(s => { el.laden?.zeige(s); zeigeSpektrum(); });
let aktiveQuelle = '';
/** Das gewählte Rechteck in Quellsekunden und Hertz. */
let wahl = null;
/** Der Zug, der gerade läuft. */
let zug = null;
/** Je Clip das Paar aus Originaldatei und Ergebnis — für den A/B-Schalter. */
const paare = new Map();
let angefordert = false;

/** Ob die Ebene an ist. */
export function spektrumAn() {
  return Boolean(el.wahl?.checked);
}

/** Zeichnet beim nächsten Bild — mehrfaches Anfordern kostet eines. */
export function zeigeSpektrum() {
  if (angefordert) return;
  angefordert = true;
  requestAnimationFrame(zeichne);
}

/**
 * Hängt die Klappe und die Ebene ein.
 *
 * @param {{zustand: () => object, wechsle: (id:string, pfad:string) => void,
 *          vorhoeren: (von:number, bis:number) => void,
 *          hinweis: (text:string) => void}} anschluss
 */
export function ruesteSpektrum(anschluss) {
  holeZustand = anschluss.zustand;
  haken = anschluss;
  el.klappe = document.getElementById('schnitt-spektrum');
  el.wahl = document.getElementById('schnitt-spektrum-an');
  el.prozent = document.getElementById('schnitt-spektrum-prozent');
  el.vorhoeren = document.getElementById('schnitt-spektrum-vorhoeren');
  el.anwenden = document.getElementById('schnitt-spektrum-anwenden');
  el.vergleich = document.getElementById('schnitt-spektrum-vergleich');
  el.stand = document.getElementById('schnitt-spektrum-stand');
  if (!el.wahl) return;

  // Die Ebene entsteht hier und nicht im HTML: Sie gehört in die
  // Nahansichtsleiste, und die ist nicht Teil der Klappe.
  const leiste = document.getElementById('schnitt-nah');
  if (leiste) {
    const c = document.createElement('canvas');
    c.className = 'schnitt-spektrum-bild';
    c.id = 'schnitt-spektrum-bild';
    c.hidden = true;
    leiste.appendChild(c);
    el.laden = new Ladeanzeige(leiste, () => { holtGerade = ''; zeigeSpektrum(); }, 'Spektrum');
    el.laden.element.classList.add('spektrum-ladezustand');
    el.bild = c;
    c.addEventListener('pointerdown', zugBeginnt);
    c.addEventListener('pointermove', zugLaeuft);
    c.addEventListener('pointerup', zugEndet);
    c.addEventListener('pointercancel', zugBricht);
  }

  try {
    el.wahl.checked = localStorage.getItem(SCHLUESSEL) === 'an';
  } catch {
    // Privater Modus. Dann eben aus.
  }
  el.wahl.addEventListener('change', () => {
    try {
      localStorage.setItem(SCHLUESSEL, el.wahl.checked ? 'an' : 'aus');
    } catch {
      // Nur diese Sitzung merkt es sich dann nicht.
    }
    // Die Ebene braucht die Nahansicht. Sie liegt in deren Leiste; ist die zu,
    // wäre der Haken wirkungslos und niemand wüsste warum.
    if (el.wahl.checked) { nahansichtOeffnen(); quelleWaehlen(true); }
    bild = null;
    zeigeSpektrum();
    felder();
  });
  el.prozent?.addEventListener('change', felder);
  el.vorhoeren?.addEventListener('click', vorhoeren);
  el.anwenden?.addEventListener('click', anwenden);
  el.vergleich?.addEventListener('click', vergleichen);
  felder();
  zeigeSpektrum();
}

/** Macht die Nahansicht auf, falls sie zu ist. */
function nahansichtOeffnen() {
  const nah = document.getElementById('schnitt-nahansicht');
  if (nah && !nah.checked) {
    nah.checked = true;
    nah.dispatchEvent(new Event('change'));
    stand('Die Nahansicht wurde mit geöffnet — das Spektrum liegt darin.');
  }
}

/** Schreibt die Zeile unten in der Klappe. */
function stand(text) {
  if (el.stand) el.stand.textContent = text;
}

/** Der gewählte Clip aus dem Modell — oder `null`. */
function clip() {
  const z = holeZustand ? holeZustand() : null;
  return z?.clip || null;
}

function quelleWaehlen(neu = false) {
  const c = clip();
  const id = JSON.stringify([holeZustand?.().projekt ?? null, c?.id, c?.pfad]);
  if (neu || aktiveQuelle !== id) {
    aktiveQuelle = id; bild = null; wahl = null; zug = null;
    grafikLauf.stop(); holtGerade = ''; el.laden?.zeige(null);
    if (c?.pfad) quelleNeuBeobachten(c.pfad);
  }
}
function wahlGueltig(c) {
  return Boolean(wahl && c && wahl.clipId === c.id && wahl.pfad === c.pfad
    && quelleBesitzGilt(wahl.besitz) && wahl.fassung
    && wahl.fassung === wahl.besitz.stand.fassung);
}

/** Sekunden in der Quelle für eine Stelle auf der Fläche (in Takten). */
function quelleS(c, takt) {
  if (typeof c.quelleBeiTakt === 'function') return c.quelleBeiTakt(takt);
  const laenge = Number(c.laengeTakte) || 1;
  const spanne = Number(c.quelleSpanneS) || 0;
  return (Number(c.quelleStartS) || 0) + ((takt - c.startTakt) / laenge) * spanne;
}

/** Und zurück: welcher Takt gehört zu dieser Stelle in der Quelle. */
function taktFuer(c, sekunden) {
  if (typeof c.taktBeiQuelle === 'function') return c.taktBeiQuelle(sekunden);
  const laenge = Number(c.laengeTakte) || 1;
  const spanne = Number(c.quelleSpanneS) || 0;
  if (!(spanne > 0)) return c.startTakt;
  return c.startTakt + ((sekunden - (Number(c.quelleStartS) || 0)) / spanne) * laenge;
}

/** Das sichtbare Zeitfenster der Nahansicht in Takten — oder `null`. */
function fenster() {
  const z = holeZustand ? holeZustand() : null;
  if (!z || z.mitte === null || !Number.isFinite(z.mitte)) return null;
  return { von: z.mitte - NAH_TAKTE / 2, bis: z.mitte + NAH_TAKTE / 2 };
}

/** Setzt die Felder auf den Zustand — oder sperrt sie. */
function felder() {
  const an = spektrumAn();
  const c = clip();
  const hat = Boolean(an && wahlGueltig(c));
  if (el.prozent) el.prozent.disabled = !an;
  if (el.vorhoeren) el.vorhoeren.disabled = !hat;
  if (el.anwenden) el.anwenden.disabled = !hat;
  if (el.vergleich) {
    el.vergleich.disabled = !(an && c && paare.has(c.id));
    el.vergleich.textContent = istOriginal(c) ? 'Ergebnis hören' : 'Original hören';
  }
  if (!an) {
    stand('Der Schalter zeigt das Spektrum in der Nahansicht.');
    return;
  }
  if (!c) {
    stand('Erst einen Clip wählen.');
    return;
  }
  if (!wahlGueltig(c)) {
    stand('Im Bild ein Rechteck aufziehen — waagerecht Zeit, senkrecht Tonhöhe.');
    return;
  }
  stand(`Bereich ${sekunden(wahl.vonS)}–${sekunden(wahl.bisS)} s · `
    + `${Math.round(wahl.vonHz)}–${Math.round(wahl.bisHz)} Hz`);
}

/** Zwei Stellen, deutsches Komma — wie überall auf dieser Seite. */
function sekunden(x) {
  return x.toFixed(2).replace('.', ',');
}

/** Ob der Clip gerade auf seiner Originaldatei liegt. */
function istOriginal(c) {
  if (!c) return true;
  const paar = paare.get(c.id);
  return !paar || paar.original === c.pfad;
}

// ── Das Bild ────────────────────────────────────────────────────────────

/** Die Kennung des Bildes, das gerade gebraucht wird. */
function kennung(c, f) {
  return `${aktiveQuelle}|${quellenCacheSchluessel(c.pfad)}|${quelleS(c, f.von).toFixed(4)}|${quelleS(c, f.bis).toFixed(4)}`;
}

async function hole(c, f) {
  const k = kennung(c, f);
  if (holtGerade === k) return;
  holtGerade = k;
  const besitz = quellenAbruf(c.pfad);
  const vonS = Math.max(0, quelleS(c, f.von));
  const bisS = Math.max(vonS + 0.001, quelleS(c, f.bis));
  const gilt = () => {
    const aktuell = clip(), fAktuell = fenster();
    return spektrumAn() && aktuell?.id === c.id && aktuell?.pfad === c.pfad && fAktuell
      && holtGerade === k && quelleBesitzGilt(besitz)
      && quelleS(aktuell, fAktuell.von).toFixed(4) === quelleS(c, f.von).toFixed(4)
      && quelleS(aktuell, fAktuell.bis).toFixed(4) === quelleS(c, f.bis).toFixed(4);
  };
  grafikLauf.start((signal, aktuell) => grafikBand.hole(async () => {
    const antwort = await grafikAntwort(`/spektrogramm?pfad=${encodeURIComponent(c.pfad)}`
      + `&von_s=${vonS}&bis_s=${bisS}&spalten=${SPALTEN}&zeilen=${ZEILEN}`
      + `&token=${encodeURIComponent(token())}`, { signal });
    const roh = await antwort.arrayBuffer();
    const gelesen = lies(roh);
    if (!gelesen) throw Error('Spektrum: unbekanntes oder unvollstaendiges Format');
    if (!aktuell() || !quelleAntwort(besitz, antwort)) throw Error('Spektrum: ueberholte Quelle');
    return gelesen;
  }, { signal, gilt: aktuell }), gelesen => {
    bild = { ...gelesen, kennung: kennung(c,f), vonS, bisS, besitz, fassung:besitz.stand.fassung };
    zeigeSpektrum();
  }, gilt);
}

/** Liest einen `HSG1`-Block. */
export function lies(puffer) {
  if (!puffer || puffer.byteLength < KOPF) return null;
  const sicht = new DataView(puffer);
  if (sicht.getUint32(0, false) !== 0x48534731) return null; // "HSG1"
  const spalten = sicht.getUint32(8, true);
  const zeilen = sicht.getUint32(12, true);
  const hzMax = sicht.getUint32(20, true);
  const hzMin = sicht.getUint32(40, true) || 20;
  if (!spalten || !zeilen || puffer.byteLength < KOPF + spalten * zeilen) return null;
  const zellen = new Uint8Array(puffer, KOPF, Math.min(spalten * zeilen, puffer.byteLength - KOPF));
  return { spalten, zeilen, hzMin, hzMax, zellen };
}

/**
 * Die Frequenz einer Zeile — logarithmisch, wie in der Engine
 * (`Bildwunsch::zeile_hz`).
 *
 * Linear verteilt läge bei 24 kHz Nyquist alles unter 190 Hz in einer einzigen
 * Zeile. Logarithmisch sind Oktaven gleich breit — dieselbe Aufteilung wie auf
 * jedem Analysegerät.
 */
export function zeileHz(b, zeile) {
  return b.hzMin * ((b.hzMax / b.hzMin) ** (zeile / b.zeilen));
}

/** Und zurück: welche Zeile gehört zu dieser Frequenz. */
export function hzZeile(b, hz) {
  const oben = Math.log(b.hzMax / b.hzMin);
  if (!(oben > 0)) return 0;
  return (b.zeilen * Math.log(Math.max(hz, b.hzMin) / b.hzMin)) / oben;
}

/**
 * Die Farbe einer Zelle: dunkelblau (leise) über violett nach gelb (laut).
 *
 * Keine Graustufen. Das Bild liegt auf 102 px Höhe; ein Störton ist darin drei
 * Pixel hoch, und drei graue Pixel auf grauem Grund sieht niemand.
 */
export function farbe(wert) {
  const a = wert / 255;
  const r = Math.round(255 * Math.min(1, Math.max(0, a * 2.2 - 0.5)));
  const g = Math.round(255 * Math.min(1, Math.max(0, a * 1.9 - 0.9)));
  const b = Math.round(255 * Math.min(1, Math.max(0, 0.55 - Math.abs(a - 0.35) * 1.3)) + 24 * a);
  return [r, g, b];
}

/**
 * Sagt dem Werkzeugband, dass die Ebene ins Bild gekommen oder daraus verschwunden ist.
 *
 * Das Feld der offenen Klappe liegt unter dem Band. Das Band legt sein Feld bei Ereignissen (Auf- und Zuklappen,
 * Fenstergröße, Auswahl); der Haken hier ist keines davon.
 */
let ebeneImBild = false;
function lageMelden(sichtbar) {
  if (sichtbar === ebeneImBild) return;
  ebeneImBild = sichtbar;
  haken?.lage?.();
}

function zeichne() {
  angefordert = false;
  const c = el.bild;
  if (!c) return;
  const an = spektrumAn();
  c.hidden = !an;
  if (!an) { grafikLauf.stop(); holtGerade = ''; el.laden?.zeige(null); lageMelden(false); return; }
  const k = clip();
  const f = fenster();
  const dpr = window.devicePixelRatio || 1;
  const w = c.clientWidth;
  const h = c.clientHeight;
  lageMelden(Boolean(w && h));
  if (!w || !h) return;
  if (c.width !== Math.round(w * dpr) || c.height !== Math.round(h * dpr)) {
    c.width = Math.round(w * dpr);
    c.height = Math.round(h * dpr);
  }
  const g = c.getContext('2d');
  g.setTransform(dpr, 0, 0, dpr, 0, 0);
  g.clearRect(0, 0, w, h);
  if (!k || !f) {
    grafikLauf.stop(); holtGerade = ''; el.laden?.zeige(null);
    // Ohne Clip oder ohne Stelle bleibt die Ebene leer — die Nahansicht
    // darunter ist dann zu sehen, und das ist die richtige Auskunft.
    return;
  }
  const soll = kennung(k, f);
  if (!bild || bild.kennung !== soll) {
    hole(k, f);
    return;
  }

  // Ein gewöhnliches Canvas als Zwischenbild und kein `OffscreenCanvas`:
  // Es wird einmal je Bild gebraucht, und das hier läuft überall.
  const abbild = document.createElement('canvas');
  abbild.width = bild.spalten;
  abbild.height = bild.zeilen;
  const ag = abbild.getContext('2d');
  const daten = ag.createImageData(bild.spalten, bild.zeilen);
  for (let x = 0; x < bild.spalten; x += 1) {
    for (let y = 0; y < bild.zeilen; y += 1) {
      const wert = bild.zellen[x * bild.zeilen + y] || 0;
      const [r, gr, b] = farbe(wert);
      // Zeile 0 ist die tiefste Frequenz und gehört nach unten.
      const ziel = ((bild.zeilen - 1 - y) * bild.spalten + x) * 4;
      daten.data[ziel] = r;
      daten.data[ziel + 1] = gr;
      daten.data[ziel + 2] = b;
      daten.data[ziel + 3] = 255;
    }
  }
  ag.putImageData(daten, 0, 0);
  // Mit Glättung. 128 Zeilen auf 88 Pixeln sind weniger als ein Pixel
  // je Zeile; ohne Glättung fällt ein einzeiliger heller Strich beim
  // Verkleinern zufällig weg — genau der Strich, den man sucht.
  g.imageSmoothingEnabled = true;
  g.drawImage(abbild, 0, 0, w, h);

  // Drei beschriftete Linien. Ohne sie ist die senkrechte Achse eine Behauptung:
  // Man sieht einen Streifen und weiß nicht, bei welcher Tonhöhe er liegt.
  g.font = '9px system-ui, sans-serif';
  g.textBaseline = 'middle';
  for (const hz of [100, 1000, 10000]) {
    if (hz >= bild.hzMax) continue;
    const y = h - (hzZeile(bild, hz) / bild.zeilen) * h;
    g.strokeStyle = 'rgb(255 255 255 / 0.22)';
    g.lineWidth = 1;
    g.beginPath();
    g.moveTo(0, Math.round(y) + 0.5);
    g.lineTo(w, Math.round(y) + 0.5);
    g.stroke();
    const wort = hz >= 1000 ? `${hz / 1000}k` : String(hz);
    g.fillStyle = 'rgb(0 0 0 / 0.65)';
    g.fillRect(2, y - 6, 20, 12);
    g.fillStyle = 'rgb(255 255 255 / 0.85)';
    g.fillText(wort, 5, y);
  }

  // Das gewählte Rechteck.
  const rechteck = wahlRechteck(k, f, w, h);
  if (rechteck) {
    g.strokeStyle = 'rgb(255 255 255 / 0.95)';
    g.lineWidth = 1;
    g.strokeRect(rechteck.x + 0.5, rechteck.y + 0.5, rechteck.w, rechteck.h);
    g.fillStyle = 'rgb(255 255 255 / 0.12)';
    g.fillRect(rechteck.x, rechteck.y, rechteck.w, rechteck.h);
  }
}

/** Wo das gewählte Rechteck im Bild liegt. */
function wahlRechteck(c, f, w, h) {
  if (!wahlGueltig(c) || !bild) return null;
  const x0 = ((taktFuer(c, wahl.vonS) - f.von) / NAH_TAKTE) * w;
  const x1 = ((taktFuer(c, wahl.bisS) - f.von) / NAH_TAKTE) * w;
  // Dieselbe logarithmische Achse wie im Bild: Zeile 0 liegt unten.
  const y0 = h - (hzZeile(bild, wahl.bisHz) / bild.zeilen) * h;
  const y1 = h - (hzZeile(bild, wahl.vonHz) / bild.zeilen) * h;
  return { x: Math.min(x0, x1), y: Math.min(y0, y1), w: Math.abs(x1 - x0), h: Math.abs(y1 - y0) };
}

// ── Der Zug ─────────────────────────────────────────────────────────────

function stelle(ereignis) {
  const kasten = el.bild.getBoundingClientRect();
  return { x: ereignis.clientX - kasten.left, y: ereignis.clientY - kasten.top };
}

function zugBeginnt(ereignis) {
  if (!spektrumAn() || !clip() || !fenster()) return;
  ereignis.preventDefault();
  el.bild.setPointerCapture(ereignis.pointerId);
  zug = { ...stelle(ereignis), zeiger: ereignis.pointerId };
}

function zugLaeuft(ereignis) {
  if (!zug || ereignis.pointerId !== zug.zeiger) return;
  const jetzt = stelle(ereignis);
  setzeWahl(zug, jetzt);
  zeigeSpektrum();
}

function zugEndet(ereignis) {
  if (!zug || ereignis.pointerId !== zug.zeiger) return;
  const jetzt = stelle(ereignis);
  const weit = Math.abs(jetzt.x - zug.x) >= ZUG_MIN_PX && Math.abs(jetzt.y - zug.y) >= ZUG_MIN_PX;
  if (weit) {
    setzeWahl(zug, jetzt);
  } else {
    // Ein Klick ohne Zug nimmt die Wahl zurück — dasselbe wie ein Klick
    // ins Leere in der Fläche.
    wahl = null;
  }
  zug = null;
  felder();
  zeigeSpektrum();
}

function zugBricht() {
  zug = null;
  zeigeSpektrum();
}

function setzeWahl(a, b) {
  const c = clip();
  const f = fenster();
  if (!c || !f || !bild || bild.kennung !== kennung(c,f) || !quelleBesitzGilt(bild.besitz)) return;
  const w = el.bild.clientWidth || 1;
  const h = el.bild.clientHeight || 1;
  const taktVon = f.von + (Math.min(a.x, b.x) / w) * NAH_TAKTE;
  const taktBis = f.von + (Math.max(a.x, b.x) / w) * NAH_TAKTE;
  const hzOben = zeileHz(bild, ((h - Math.min(a.y, b.y)) / h) * bild.zeilen);
  const hzUnten = zeileHz(bild, ((h - Math.max(a.y, b.y)) / h) * bild.zeilen);
  wahl = {
    clipId:c.id, pfad:c.pfad, besitz:bild.besitz, fassung:bild.fassung,
    vonS: Math.max(0, quelleS(c, taktVon)),
    bisS: Math.max(0, quelleS(c, taktBis)),
    vonHz: Math.max(0, Math.min(hzOben, hzUnten)),
    bisHz: Math.max(hzOben, hzUnten),
  };
}

// ── Die drei Knöpfe ─────────────────────────────────────────────────────

/** Spielt den gewählten Bereich in einer Schleife. */
function vorhoeren() {
  const c = clip();
  if (!wahlGueltig(c) || !haken?.vorhoeren) return;
  const von = taktFuer(c, wahl.vonS);
  const bis = taktFuer(c, wahl.bisS);
  if (!(bis > von)) {
    stand('Der Bereich ist zu kurz zum Vorhören.');
    return;
  }
  haken.vorhoeren(von, bis);
  stand(`Schleife über ${sekunden(wahl.vonS)}–${sekunden(wahl.bisS)} s — Stop beendet sie.`);
}

/** Dämpft das Rechteck und legt den Clip auf die neue Quelle. */
async function anwenden() {
  const c = clip();
  if (!wahlGueltig(c)) return;
  const bereich = wahl;
  const prozent = Math.min(100, Math.max(0, Number(el.prozent?.value) || 0));
  const faktor = 1 - prozent / 100;
  if (el.anwenden) el.anwenden.disabled = true;
  stand('Rechnet …');
  try {
    const antwort = await fetch(`/spektrum-daempfen?pfad=${encodeURIComponent(c.pfad)}`
      + analyseMaterialAbfrage(c,'material_')
      + `&von_s=${bereich.vonS}&bis_s=${bereich.bisS}`
      + `&von_hz=${bereich.vonHz}&bis_hz=${bereich.bisHz}&faktor=${faktor}`
      + `&quellenFassung=${encodeURIComponent(bereich.fassung)}`
      + `&token=${encodeURIComponent(token())}`, { method: 'POST' });
    if (!antwort.ok) {
      stand(`Nicht gedämpft: ${antwort.status} ${await antwort.text()}`);
      return;
    }
    const d = await antwort.json();
    if (!d.quelle) {
      stand('Nicht gedämpft: die Engine nennt keine Datei.');
      return;
    }
    if (wahl !== bereich || !wahlGueltig(clip())) {
      stand('Der Clip oder seine Quelle wurde inzwischen geändert. Das Ergebnis wurde nicht zugeordnet.');
      return;
    }
    const original = paare.get(c.id)?.original ?? c.pfad;
    const standVorher=paare.get(c.id);
    const gewechselt=haken?.wechsle?.(c.id,String(d.quelle),d);
    if (typeof gewechselt==='string'&&gewechselt) {stand(`Gedämpft, aber nicht übernommen: ${gewechselt}`);return;}
    paare.set(c.id, {original,ergebnis:String(d.quelle),
      originalStand:standVorher?.originalStand??gewechselt?.original,ergebnisStand:gewechselt?.ergebnis});
    bild = null;
    const kurz = d.material ? ` (${sekunden(d.material.vonS)}–${sekunden(d.material.bisS)} s der Quelle)`
      : d.gekuerzt ? ` (gerechnet über die ersten ${Math.round(Number(d.fensterS) || 0)} s)` : '';
    stand(`Gedämpft um ${prozent} %${kurz} — „Original" vergleicht, Strg+Z nimmt zurück.`);
    haken?.hinweis?.(`Spektral gedämpft: ${Math.round(bereich.vonHz)}–${Math.round(bereich.bisHz)} Hz`);
    zeigeSpektrum();
    felder();
  } catch (fehler) {
    stand(`Nicht gedämpft: ${fehler}`);
  } finally {
    felder();
  }
}

/**
 * Schaltet den Clip zwischen Original und Ergebnis um.
 *
 * Ein Schritt im Verlauf wie jeder andere. Der Vergleich geht denselben Weg
 * wie das Anwenden — der Clip bekommt einen anderen Pfad, das Dokument wird
 * geschrieben, der Bearbeitungsdienst merkt es sich.
 */
function vergleichen() {
  const c = clip();
  const paar = c ? paare.get(c.id) : null;
  if (!c || !paar) return;
  const ziel = istOriginal(c) ? paar.ergebnis : paar.original;
  const quellstand=istOriginal(c)?paar.ergebnisStand:paar.originalStand;
  const gewechselt=haken?.wechsle?.(c.id,ziel,null,quellstand);
  if (typeof gewechselt==='string'&&gewechselt) {stand(gewechselt);return;}
  stand(ziel === paar.original ? 'Original' : 'Ergebnis');
  bild = null;
  zeigeSpektrum();
  felder();
}

/**
 * Meldet, dass sich am Modell etwas geändert hat — neuer Clip, neue Stelle,
 * neue Quelle. Ruft `schnitt.js` bei jedem Zeichnen.
 */
export function spektrumAuffrischen() {
  if (spektrumAn()) quelleWaehlen();
  zeigeSpektrum();
  felder();
}
