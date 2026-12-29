/**
 * Die Nahansicht — ein zweites Fenster unter der Zeitachse.
 *
 * Die Bauart ist dieselbe wie im Deck — nicht ein anderer Ausschnitt derselben
 * Flaeche, sondern ein eigenes, mitlaufendes Fenster.
 */

import { quellenCacheSchluessel } from './quellen-fassung.js';
import { Ladeanzeige } from './grafik-laden.js';
import { gemerkteMiniatur } from './wellenform.js';
import { clipQuelleSpanneS,clipDehnung } from './schnitt-modell.js';
import { warpBildStuecke, warpQuelleBei } from './schnitt-warp-modell.js';
import { zeichneSpalten } from './schnitt-welle.js';

/**
 * Wieviele Takte im Bild stehen: zwei, also ±1 um die Mitte.
 */
export const NAH_TAKTE = 2;

/** Schlaege je Takt — dieselbe Vierergruppe wie im Lineal. */
const SCHLAEGE = 4;

/**
 * So viele Quellsekunden fasst ein geholtes Stück der Detailwelle. Die Grenzen liegen fest in der Quelle, nicht am Fenster:
 * So holt ein laufender Kopf alle vier Sekunden ein Stück und nicht mit jedem Bericht ein neues.
 */
const STUECK_S = 4;

const SCHLUESSEL = 'hades-schnitt-nahansicht';

const el = {};
let holeZustand = null;
let grafikAnschluss = null;
let ladeClip = null;
let angefordert = false;

/**
 * Die entpackten Miniaturen, nach vollständigem Pfad und belegter Quellenfassung.
 *
 * Ohne diesen Speicher waere jedes Bild ein Griff in den `localStorage`.
 * `gemerkteMiniatur` liest dort die ganze Ablage und parst sie als JSON — je
 * Aufruf, je Clip.
 */
const wellen = new Map();

/** Die Miniatur eines Clips als Ziffernkette — '' wenn es keine gibt. */
function welleVon(clip) {
  if (!clip.pfad) return '';
  const key = quellenCacheSchluessel(clip.pfad);
  if (wellen.has(key)) return wellen.get(key);
  const w = gemerkteMiniatur(clip.pfad) || '';
  wellen.set(key, w);
  while (wellen.size > 300) wellen.delete(wellen.keys().next().value);
  return w;
}

/**
 * Vergisst die gemerkten Wellen.
 *
 * Gerufen, wenn eine Miniatur nachtraeglich eintrifft.
 */
export function nahansichtVergessen(pfad = null) {
  if (pfad === null) wellen.clear();
  else {
    const p = JSON.parse(quellenCacheSchluessel(pfad))[0];
    for (const key of wellen.keys()) if (JSON.parse(key)[0] === p) wellen.delete(key);
  }
}

/** Ob die Nahansicht offen ist. */
export function nahansichtAn() {
  return Boolean(el.wahl?.checked);
}

/**
 * Die Stelle, auf die die Nahansicht schaut — oder `null`.
 *
 * @param {{kopfGeladen:boolean, kopfLaeuft:boolean, kopfTakt:number,
 *          marke:number|null}} z
 */
export function nahMitte(z) {
  if (z.kopfGeladen && z.kopfLaeuft) return z.kopfTakt;
  if (z.marke !== null && Number.isFinite(z.marke)) return z.marke;
  if (z.kopfGeladen) return z.kopfTakt;
  return null;
}

/** Wie ein Taktwert dasteht — zwei Stellen, deutsches Komma. */
function taktWort(t) {
  return (Math.round(t * 100) / 100).toFixed(2).replace('.', ',');
}

/**
 * Haengt die Nahansicht ein.
 *
 * @param {{zustand: () => object}} haken `zustand()` liefert Spuren,
 *   Clips, Tempo und die Stelle — alles, was das Bild braucht, und nichts
 *   davon aus dem DOM.
 */
export function ruesteNahansicht(haken) {
  holeZustand = haken.zustand;
  grafikAnschluss = haken;
  el.leiste = document.getElementById('schnitt-nah');
  el.bild = document.getElementById('schnitt-nah-bild');
  el.stelle = document.getElementById('schnitt-nah-stelle');
  el.wahl = document.getElementById('schnitt-nahansicht');
  if (el.leiste) {
    el.laden = new Ladeanzeige(el.leiste, () => { if (ladeClip) grafikAnschluss.wiederholen?.(ladeClip); });
    el.laden.element.classList.add('nah-ladezustand');
  }
  if (!el.wahl) return;
  // Wer nichts anfasst, merkt von der Nahansicht nichts.
  try {
    el.wahl.checked = localStorage.getItem(SCHLUESSEL) === 'an';
  } catch {
    // Privater Modus. Dann eben zu.
  }
  el.wahl.addEventListener('change', () => {
    try {
      localStorage.setItem(SCHLUESSEL, el.wahl.checked ? 'an' : 'aus');
    } catch {
      // Kein Grund fuer einen Fehler — nur diese Sitzung merkt es sich nicht.
    }
    zeigeNahansicht();
  });
  zeigeNahansicht();
}

/** Zeichnet beim naechsten Bild — mehrfaches Anfordern kostet eines. */
export function zeigeNahansicht() {
  if (angefordert) return;
  angefordert = true;
  requestAnimationFrame(zeichneNahansicht);
}

function zeichneNahansicht() {
  angefordert = false;
  const c = el.bild;
  if (!c || !el.leiste || !holeZustand) return;
  const an = nahansichtAn();
  el.leiste.hidden = !an;
  if (!an) { el.laden?.zeige(null); return; }
  const z = holeZustand();
  const mitte = nahMitte(z);
  // Ohne Stelle kein Bild, aber die Leiste bleibt. Ein Fenster, das
  // beim Loslassen der Marke verschwindet und beim naechsten Klick
  // zurueckspringt, laesst die Flaeche darunter huepfen.
  if (el.stelle) {
    el.stelle.textContent = mitte === null
      ? 'keine Stelle — ins Lineal klicken oder eine Marke setzen'
      : `Takt ${taktWort(mitte + 1)} · ±1`;
  }
  const dpr = window.devicePixelRatio || 1;
  const w = c.clientWidth;
  const h = c.clientHeight;
  if (!w || !h) return;
  if (c.width !== Math.round(w * dpr) || c.height !== Math.round(h * dpr)) {
    c.width = Math.round(w * dpr);
    c.height = Math.round(h * dpr);
  }
  const g = c.getContext('2d');
  g.setTransform(dpr, 0, 0, dpr, 0, 0);
  const stil = getComputedStyle(document.body);
  // Ein Schirm in beiden Themen: Clips sind dunkle Körper mit zwei Pixeln in der Farbe ihrer Spur, die Welle trägt sie.
  const grund = stil.getPropertyValue('--display').trim();
  const koerper = stil.getPropertyValue('--clip-koerper').trim() || grund;
  g.fillStyle = grund;
  g.fillRect(0, 0, w, h);
  if (mitte === null) { el.laden?.zeige(null); return; }

  const halb = NAH_TAKTE / 2;
  const von = mitte - halb;
  const px = w / NAH_TAKTE;
  const zeilen = Math.max(1, z.spuren.length);
  const zh = h / zeilen;
  const xVon = (takt) => (takt - von) * px;

  // ── Die Bahnen ───────────────────────────────────────────────────────
  const rand = stil.getPropertyValue('--wf-rand').trim();
  const randStark = stil.getPropertyValue('--wf-kante').trim() || rand;
  g.strokeStyle = rand;
  g.lineWidth = 1;
  for (let i = 1; i < zeilen; i += 1) {
    const y = Math.round(i * zh) + 0.5;
    g.beginPath();
    g.moveTo(0, y);
    g.lineTo(w, y);
    g.stroke();
  }

  // ── Die Clips ────────────────────────────────────────────────────────
  //
  // Nur, was das Fenster beruehrt. Bei zwei Takten sind das selten mehr
  // als eine Handvoll, und der Rest kostet dann gar nichts.
  let ladeStand = null;
  for (const clip of z.clips) {
    const a = clip.startTakt;
    const b = clip.startTakt + clip.laengeTakte;
    if (b <= von || a >= von + NAH_TAKTE) continue;
    if (!welleVon(clip)) {
      const s = grafikAnschluss.grafik?.(clip);
      if (s && (!ladeStand || s.art === 'fehler')) { ladeStand = s; ladeClip = clip; }
    }
    const farbe = z.spuren[clip.spur]?.farbe ?? 0;
    const fuell = stil.getPropertyValue(`--spur-schirm-${farbe}`).trim() || stil.getPropertyValue('--wf-gedaempft').trim();
    const x0 = xVon(a);
    const x1 = xVon(b);
    const y0 = clip.spur * zh + 1;
    const hoehe = Math.max(1, zh - 2);
    g.fillStyle = koerper;
    g.fillRect(x0, y0, Math.max(1, x1 - x0), hoehe);
    if (!zeichneDetail(g, clip, z, von, px, w, y0, hoehe, fuell, dpr)) zeichneWelle(g, clip, z, x0, x1, y0, hoehe, fuell);
    g.fillStyle = fuell;
    g.fillRect(x0, y0, Math.max(1, x1 - x0), 2);
    // Die Kanten des Clips — hier wird geschnitten, also stehen sie da.
    g.strokeStyle = randStark;
    g.beginPath();
    g.moveTo(Math.round(x0) + 0.5, y0);
    g.lineTo(Math.round(x0) + 0.5, y0 + hoehe);
    g.moveTo(Math.round(x1) - 0.5, y0);
    g.lineTo(Math.round(x1) - 0.5, y0 + hoehe);
    g.stroke();
  }
  el.laden?.zeige(document.getElementById('schnitt-spektrum-an')?.checked ? null : ladeStand);

  // ── Takt- und Schlagstriche ──────────────────────────────────────────
  //
  // Sie liegen über den Clips: In diesem Massstab sind sie die eigentliche
  // Auskunft — wo der Schlag sitzt, den man treffen will.
  const ersterSchlag = Math.ceil(von * SCHLAEGE);
  const letzterSchlag = Math.floor((von + NAH_TAKTE) * SCHLAEGE);
  for (let s = ersterSchlag; s <= letzterSchlag; s += 1) {
    if (s < 0) continue;
    const x = Math.round(xVon(s / SCHLAEGE)) + 0.5;
    const takt = s % SCHLAEGE === 0;
    g.strokeStyle = takt ? randStark : rand;
    g.globalAlpha = takt ? 0.9 : 0.45;
    g.beginPath();
    g.moveTo(x, 0);
    g.lineTo(x, h);
    g.stroke();
  }
  g.globalAlpha = 1;

  // ── Die Mitte ────────────────────────────────────────────────────────
  //
  // Der Abspielkopf in Bernstein mit einem dunklen Saum. Der Saum trennt ihn von hellen Stellen der Welle, auf dem dunklen
  // Schirm trägt die Farbe selbst.
  const xm = Math.round(w / 2);
  g.fillStyle = stil.getPropertyValue('--uebersicht-rahmen-saum').trim() || grund;
  g.fillRect(xm - 2, 0, 4, h);
  g.fillStyle = stil.getPropertyValue('--kopf-farbe').trim();
  g.fillRect(xm - 1, 0, 2, h);
}

/**
 * Die Detailwelle in Bandfarben, dieselbe wie in der Kachel, in Gerätepixeln.
 *
 * `false`, solange kein sichtbares Stück da ist; dann zeichnet die Miniatur. Geholt wird über den Anschluss der Fläche, darum
 * teilen sich beide den Speicher, und das eintreffende Stück zeichnet die Nahansicht neu.
 */
function zeichneDetail(g, clip, tempo, von, px, breiteBild, y0, hoehe, farbe, dpr) {
  if (!grafikAnschluss.detail || !clip.pfad) return false;
  const start = clip.startTakt || 0, dehnung = clipDehnung(clip, tempo), dauer = Number(clip.dauerS) > 0 ? Number(clip.dauerS) : Infinity;
  const ta = Math.max(0, von - start), tb = Math.min(clip.laengeTakte, von + NAH_TAKTE - start), breite = (tb - ta) * px;
  if (!(breite >= 1)) return false;
  const quelle = (takt) => warpQuelleBei(clip, takt, tempo, dehnung);
  let stuecke = warpBildStuecke(clip, tempo, dehnung, ta, tb, breite);
  if (!stuecke.length) stuecke = [{ zielX: 0, zielBreite: breite }];
  const teile = [], links = (start + ta - von) * px;
  for (const s of stuecke) {
    const qa = quelle(ta + s.zielX / px), qb = Math.min(dauer, quelle(ta + (s.zielX + s.zielBreite) / px)), je = (quelle(ta + (s.zielX + s.zielBreite) / px) - qa) / s.zielBreite;
    if (!(je > 0)) continue;
    for (let k = Math.floor(qa / STUECK_S); k * STUECK_S < qb; k += 1) {
      const ab = k * STUECK_S, bis = Math.min(dauer, ab + STUECK_S), a = Math.max(qa, ab), b = Math.min(qb, bis);
      if (b - a < je) continue;
      const welle = grafikAnschluss.detail(clip, ab, bis, (STUECK_S / je) * dpr);
      if (!welle) continue;
      teile.push({ welle, a, b, x: links + s.zielX + (a - qa) / je, breite: (b - a) / je });
    }
  }
  const vor = tempo.kopfLaeuft ? Math.floor(quelle(tb + NAH_TAKTE / 2) / STUECK_S) * STUECK_S : Infinity;
  if (vor < dauer && tb < clip.laengeTakte) grafikAnschluss.detail(clip, vor, Math.min(dauer, vor + STUECK_S), (STUECK_S / ((quelle(tb) - quelle(ta)) / breite)) * dpr);
  if (!teile.length) return false;
  g.save();
  g.beginPath(); g.rect(Math.max(0, links), y0 + 2, Math.min(breite, breiteBild), hoehe - 2); g.clip();
  for (const s of teile) {
    g.setTransform(1, 0, 0, 1, Math.round(s.x * dpr), Math.round((y0 + 2) * dpr));
    zeichneSpalten(g, s.welle, { breite: Math.ceil(s.breite * dpr), hoehe: (hoehe - 2) * dpr, vonS: s.a, bisS: s.b, huelle: farbe, kern: farbe });
  }
  g.restore();
  return true;
}

/**
 * Die Welle eines Clips in seinen Balken, solange die Detailwelle fehlt.
 *
 * Dieselbe Rechnung wie in `zeichneClipBild`: Welcher Teil der Miniatur
 * gehoert zu diesem Clip? Ohne Miniatur bleibt der Balken einfarbig — wie
 * drueben auch, und aus demselben Grund: Sie kommt nach, wenn sie kommt.
 */
function zeichneWelle(g, clip, tempo, x0, x1, y0, hoehe, grund) {
  const welle = welleVon(clip);
  if (!welle || x1-x0<1) return;
  const dauer=Number(clip.dauerS),breite=x1-x0,startS=Number(clip.quelleStartS)||0;
  let vonI=0,bisI=welle.length,stuecke=[];
  if(Number.isFinite(dauer)&&dauer>0) {
    const clipS=clipQuelleSpanneS(clip,tempo);
    vonI=Math.max(0,Math.min(welle.length-1,startS/dauer*welle.length));
    bisI=Math.max(vonI+1,Math.min(welle.length,(startS+clipS)/dauer*welle.length));
    stuecke=warpBildStuecke(clip,tempo,clipDehnung(clip,tempo),0,clip.laengeTakte,breite);
  }
  if(!stuecke.length)stuecke=[{quelleX:0,quelleBreite:breite,zielX:0,zielBreite:breite}];
  const n=bisI-vonI;if(n<1)return;
  g.save();g.beginPath();g.rect(Math.max(0,x0),y0,breite,hoehe);g.clip();
  g.fillStyle=grund;g.globalAlpha=.55;const mitteY=y0+hoehe/2;
  for(const s of stuecke) {
    const anfang=vonI+s.quelleX/breite*n,ende=vonI+(s.quelleX+s.quelleBreite)/breite*n;
    const a=Math.max(0,Math.floor(anfang)),b=Math.min(welle.length,Math.ceil(ende));
    const zahl=ende-anfang;if(zahl<=0||s.zielBreite<=0)continue;
    const schritt=Math.max(1,Math.floor((b-a)/Math.max(1,Math.round(s.zielBreite))));
    for(let i=a;i<b;i+=schritt) {
      // Spitzen innerhalb einer verdichteten Zelle erhalten; ein Bruchteil am Tempowechsel darf keinen Ausschlag überspringen.
      let spitze=0;for(let j=i;j<Math.min(b,i+schritt);j+=1)spitze=Math.max(spitze,Number(welle[j])||0);
      const wert=spitze/9*(hoehe/2),von=Math.max(0,(i-anfang)/zahl),bis=Math.min(1,(i+schritt-anfang)/zahl);
      const x=x0+s.zielX+von*s.zielBreite,bx=Math.max(1,(bis-von)*s.zielBreite);
      g.fillRect(x,mitteY-wert,bx,Math.max(1,wert*2));
    }
  }
  g.restore();g.globalAlpha=1;
}
