// Das Klangbild unter einer Fahrt: wie ihre Spur über das ganze Muster klingt, bevor sie spielt.
//
// Die Engine rechnet es (`GET /seq-klangbild`) mit Fenster, Bändern und Pegel der Messung und schickt es, während es entsteht.
import { BAENDER } from './abgriff.js';
import { fxAus, fxEffekt } from './effekt-fahrt.js';
import { DECK } from './fahrt-klang.js';
import { musterSicht } from './geraet-musterklang.js';
import { spurWert } from './geraet-regler.js';

/** Eine Spalte im Strom: die Bänder von 20 Hz bis 20 kHz und dahinter die Spitze, in Stufen von 0,38 dB über −96 dBFS. */
export const SPALTE = BAENDER + 1;
const BAND_JE_OKTAVE = BAENDER / Math.log2(1000);
const RUHE_MS = 400, SPAETER_MS = 2000;
const NACHSEHEN = 30, NACHSEHEN_MS = 100;
/** So viele Bilder bleiben im Speicher: acht Muster mit ihren offenen Fassungen und die Stände von eben, für Zurück und Vor. */
const BEHALTEN = 24;
/** Wie kräftig die Spurfarbe steht, gegen den vollen Knochen der Messung. */
const KRAFT = 0.62;
/** Ab hier klingt ein Band der offenen Fassung (−81 dB), und ab hier ist eines unter dem Filter noch zu messen (−93 dB). */
const KLINGT = 40, MESSBAR = 8;
/** Steiler geht es über dem letzten messbaren Band nicht weiter, in Stufen je Band: 30 dB je Oktave. */
const FLANKE = 5;
const BLENDE = BAND_JE_OKTAVE / 2;
/** Verschoben wird in Achteln eines Bandes. */
const FEIN = 8;
/** Das Fenster einer Spalte in Frames. */
const FENSTER = 4096;
const PLAETZE = 4096;

const klemme = (x, a, b) => Math.max(a, Math.min(b, x));

// ── Rechnen ──

/** Liest den Strom der Engine: die Länge des Kopfs, den Kopf, dann Spalte um Spalte. Gibt nach jedem Stück das Bild, so weit es ist. */
export function stromLeser() {
  let vorn = new Uint8Array(0), bild = null, voll = 0;
  return (stueck) => {
    if (!bild) {
      const alles = new Uint8Array(vorn.length + stueck.length);
      alles.set(vorn); alles.set(stueck, vorn.length); vorn = alles;
      if (alles.length < 4) return null;
      const laenge = new DataView(alles.buffer).getUint32(0, true);
      if (alles.length < 4 + laenge) return null;
      const kopf = JSON.parse(new TextDecoder().decode(alles.subarray(4, 4 + laenge)));
      bild = { ...kopf, werte: new Uint8Array(kopf.spalten * SPALTE), fertig: 0 };
      stueck = alles.subarray(4 + laenge);
    }
    bild.werte.set(stueck.subarray(0, bild.werte.length - voll), voll);
    voll += stueck.length;
    bild.fertig = Math.min(bild.spalten, Math.floor(voll / SPALTE));
    return bild;
  };
}

/** Eine Kurve je Spalte, an dem Tick, dessen Klang die Spalte zeigt. */
export const abtasten = ({ spalten, ticks, frames }, hoehe) => Float32Array.from({ length: spalten },
  (_, k) => hoehe(Math.max(0, ((k + 1) / spalten - (frames ? FENSTER / 2 / frames : 0)) * ticks)));

/**
 * Was das Filter nimmt, je Spalte und Band in Stufen; negativ, wo seine Resonanz anhebt. Zwischen zwei Teiltönen ist nichts zu
 * messen: Dort geht es gerade weiter, über dem letzten mit der Steigung davor. In einer Spalte, die das Filter ganz schließt, gilt
 * die nächste gemessene, um den Abstand der Kurve verschoben.
 */
export function daempfung(echt, offen) {
  const n = echt.spalten, ziel = new Int16Array(n * BAENDER), zu = new Set();
  for (let k = 0; k < n; k += 1) {
    const q = k * SPALTE, z = k * BAENDER;
    let letzt = -1, klingt = false;
    for (let b = 0; b < BAENDER; b += 1) {
      const o = offen.werte[q + b], e = echt.werte[q + b];
      if (o < KLINGT) continue;
      klingt = true;
      if (e < MESSBAR) continue;
      const d = o - e, a = letzt < 0 ? d : ziel[z + letzt], weit = b - letzt;
      for (let i = letzt + 1; i <= b; i += 1) ziel[z + i] = a + (d - a) * (i - letzt) / weit;
      letzt = b;
    }
    if (letzt < 0) { if (klingt) zu.add(k); continue; }
    const von = Math.max(0, letzt - 12), steigung = klemme((ziel[z + letzt] - ziel[z + von]) / Math.max(1, letzt - von), 0, FLANKE);
    for (let b = letzt + 1, d = ziel[z + letzt]; b < BAENDER; b += 1) {
      const o = offen.werte[q + b];
      d = Math.max(d + steigung, o < KLINGT ? 0 : o - echt.werte[q + b]);
      ziel[z + b] = d;
    }
  }
  for (const k of zu) {
    let j = k; while (zu.has(j)) j -= 1;
    if (j < 0) { j = k; while (zu.has(j)) j += 1; }
    if (j >= n) return null;
    const v = Math.round((echt.basis[k] - echt.basis[j]) * echt.oktaven * BAND_JE_OKTAVE);
    for (let b = 0; b < BAENDER; b += 1) ziel[k * BAENDER + b] = ziel[j * BAENDER + klemme(b - v, 0, BAENDER - 1)];
  }
  const zuFassung = ziel.slice();
  for (let z = 0; z < ziel.length; z += BAENDER) {
    // Die Spitze ist breit: gesucht im Mittel über sieben Bänder, damit kein einzelnes Loch sie vortäuscht.
    let summe = 0, tief = Infinity, spitze = 0;
    for (let b = 0; b < BAENDER; b += 1) {
      summe += ziel[z + b] - (b < 7 ? 0 : ziel[z + b - 7]);
      if (b >= 6 && summe <= tief) { tief = summe; spitze = b - 3; }
    }
    for (let b = spitze + 1; b < BAENDER; b += 1) zuFassung[z + b] = Math.max(ziel[z + b], zuFassung[z + b - 1]);
  }
  return { auf: ziel, zu: zuFassung };
}

/** Die Bänder einer Spalte, wie sie mit einer um `v` Bänder höheren Ecke klänge, nach `ziel`: Dessen Art rundet und klemmt selbst. */
export function verschoben({ offen, nimmt: { auf, zu } }, k, v, ziel) {
  const { werte } = offen, q = k * SPALTE, z = k * BAENDER, ganz = Math.floor(-v), t = -v - ganz, letzt = BAENDER - 1;
  const w = klemme(-v / BLENDE, 0, 1), von = w < 1 ? auf : zu, mischt = w > 0 && w < 1;
  for (let b = 0; b < BAENDER; b += 1) {
    const i = b + ganz, x = z + (i < 0 ? 0 : i > letzt ? letzt : i), y = z + (i < -1 ? 0 : i >= letzt ? letzt : i + 1);
    let a = von[x], c = von[y];
    if (mischt) { a += (zu[x] - a) * w; c += (zu[y] - c) * w; }
    ziel[b] = werte[q + b] - a - (c - a) * t;
  }
}

/** Die Filterart der Geräte, die eine haben, nach dem Namen ihres Klangs. 0 und 1 sind Tiefpässe, dahinter kommen Band- und Hochpass. */
const FILTERART = { supersawpoly: 'elysion.filterMode', wavepoly: 'phlegethon.filterMode' };
/**
 * Ob eine Bahn die Ecke eines Tiefpasses fährt, am Gerät oder an einem Filter-Effekt. Nur dann geht der Klang beim Ziehen mit: Die offene
 * Fassung steht am oberen Anschlag, und dort lässt ein Tiefpass alles durch, ein Hochpass nichts.
 */
export function faehrtTiefpass(projekt, musterId, { spur, kennung, an, param }) {
  if (!an || param.kurve !== 'log') return false;
  const fx = fxAus(kennung), e = fx?.feld === 'cutoffHz' ? fxEffekt(projekt, spur, fx) : null;
  if (fx) return e?.kind === 'filter' && (e.parameters?.mode ?? 'lowpass') === 'lowpass';
  if (kennung !== 'filter.baseHz') return false;
  const art = FILTERART[projekt?.tracks?.find((t) => t.id === spur)?.content?.instrument?.name];
  if (!art) return true;
  // Fährt die Filterart selbst, gilt jeder Punkt ihrer Bahn, sonst der Klang dieses Musters.
  const ids = projekt.patterns?.find((m) => m.id === musterId)?.automationIds ?? [];
  const fahrt = projekt.automation?.find((b) => b.targetId === spur && b.parameter === art && b.enabled !== false && b.points?.length && ids.includes(b.id));
  return (fahrt?.points.map((q) => q.value) ?? [spurWert(musterSicht(projekt, musterId), spur, art) ?? 0]).every((stufe) => Math.round(stufe) < 2);
}

/** LFOs, die frei laufen, stehen in jedem Durchgang woanders: ihr Taktregler, wer sie neu ansetzt, und wohin sie gehen. */
const LFOS = [
  { takt: 'lethe.lfoSync', neu: 'lethe.lfoRestart', tiefe: ['lethe.lfoFilter', 'lethe.lfoPitch'] },
  { takt: 'phlegethon.lfo1Sync', tiefe: ['phlegethon.lfo1Position'] },
  { takt: 'phlegethon.lfo2Sync', tiefe: ['phlegethon.lfo2Depth'] },
];
/** Ob diese Spur in der zweiten Runde anders klingt als im Bild: Noten mit Chance oder Runde, ein LFO ohne Takt. */
export function nurErsterDurchgang(projekt, musterId, spurId) {
  const noten = projekt?.patterns?.find((m) => m.id === musterId)?.notes ?? [];
  if (noten.some((n) => n.trackId === spurId && (n.chance != null || n.runde != null))) return true;
  const sicht = musterSicht(projekt, musterId), wert = (kennung) => spurWert(sicht, spurId, kennung) || 0;
  return LFOS.some((l) => l.tiefe.some(wert) && !wert(l.takt) && !(l.neu && wert(l.neu)));
}

// ── Zeigen ──

/**
 * @param {HTMLCanvasElement} leinwand die unterste Fläche der Bahn
 * @param {{ hole: (suche: URLSearchParams, wie: object) => Promise<Response>, melde?: (satz: string) => void,
 *   veraltet?: (von: number, bis: number) => void, da?: (ja: boolean) => void, nochmal?: () => void }} wege `hole` fragt die Engine;
 *   `veraltet` hört in Bildpunkten, wo etwas anderes klingt, als gemessen wurde; `da` hört, ob ein Bild steht; `nochmal` ruft `frage`
 *   mit dem Stand, den die Seite jetzt kennt
 */
export function fahrtVorausbild(leinwand, { hole, melde = () => {}, veraltet = () => {}, da = () => {}, nochmal = () => {} }) {
  const stift = leinwand.getContext('2d');
  let lage = null, bildUhr = 0;
  /** Das gezeigte Bild und, solange es noch einläuft, das vorige rechts davon. */
  let ist = null, davor = null;
  /** Die Kurve, wie sie gezeichnet steht, von 0 bis 1: ihre Bahn, als Formel und je Spalte. `null`: Dieses Bild geht nicht mit. */
  let bahn = '', hoehe = null, kurve = null;
  /** Die Zwischenleinwand hat einen Bildpunkt je Spalte und Band; `stand` sagt, welches Bild wie weit verschoben in einer Spalte steht. */
  let zwischen = null, feld = null, pixel = null, stand = null, farben = null;
  const spalte = new Uint8ClampedArray(BAENDER);
  /** Wo gemessen ist (1), und der leere Spalt vor dem Kopf in Ticks. */
  const maske = new Uint8Array(PLAETZE);
  let spalt = null;

  function richteEin(n) {
    const c = document.createElement('canvas'); c.width = n; c.height = BAENDER;
    zwischen = c.getContext('2d'); feld = zwischen.createImageData(n, BAENDER);
    pixel = new Uint32Array(feld.data.buffer); stand = new Int32Array(n);
  }
  const xAus = (tick) => (tick - lage.tick) * lage.px * lage.dpr;
  const platz = (tick) => klemme(Math.round(tick / lage.laenge * PLAETZE), 0, PLAETZE);
  const gleich = (a, b, k) => { for (let i = k * SPALTE; i < (k + 1) * SPALTE; i += 1) if (a.werte[i] !== b.werte[i]) return false; return true; };

  /** Malt die Spalten, in denen jetzt etwas anderes steht; mit `alle` jede, in neuer Farbe. */
  function male(alle = false) {
    if (!ist || !farben) return false;
    const n = ist.spalten;
    let a = n, z = -1, ab = -1;
    const bisHier = (k) => { if (ab >= 0) vergiss(ab, k); ab = -1; };
    for (let k = 0; k < n; k += 1) {
      const bild = k < ist.fertig ? ist : davor, alt = stand[k];
      const v = kurve && bild?.nimmt && bild.bahn === bahn ? Math.round((kurve[k] - bild.basis[k]) * bild.oktaven * BAND_JE_OKTAVE * FEIN) : 0;
      const neu = bild ? bild.nr * 65_536 + v + 32_768 : 0;
      if (neu === alt && !alle) { bisHier(k); continue; }
      stand[k] = neu;
      const dasselbe = alle || !alt || (v === 0 && davor && alt === davor.nr * 65_536 + 32_768 && gleich(davor, ist, k));
      if (dasselbe) bisHier(k); else if (ab < 0) ab = k;
      if (dasselbe && alt && !alle) continue;
      if (v) verschoben(bild, k, v / FEIN, spalte); else if (bild) spalte.set(bild.werte.subarray(k * SPALTE, k * SPALTE + BAENDER)); else spalte.fill(0);
      for (let b = 0, o = (BAENDER - 1) * n + k; b < BAENDER; b += 1, o -= n) pixel[o] = farben[spalte[b]];
      a = Math.min(a, k); z = k;
    }
    bisHier(n);
    if (z >= 0) zwischen.putImageData(feld, 0, 0, a, 0, z - a + 1, BAENDER);
    return z >= 0;
  }
  function vergiss(a, b) {
    const von = platz(a / ist.spalten * ist.ticks), bis = platz(b / ist.spalten * ist.ticks), erste = maske.indexOf(1, von);
    if (erste < 0 || erste >= bis) return;
    maske.fill(0, von, bis);
    veraltet(xAus(a / ist.spalten * ist.ticks), xAus(b / ist.spalten * ist.ticks));
  }
  function zeichne() {
    cancelAnimationFrame(bildUhr); bildUhr = 0;
    if (!lage) return;
    stift.clearRect(0, 0, leinwand.width, leinwand.height);
    const x0 = ist && xAus(0), x1 = ist && xAus(ist.ticks), von = Math.max(0, x0), bis = Math.min(leinwand.width, x1);
    if (!ist || !(bis > von)) return;
    if (lage.pegel) zeichnePegel(x0, x1);
    else if (lage.ton) {
      // Die Höhe läuft in Oktaven wie die Bänder: Die Zwischenleinwand wird als Ganzes gestreckt.
      const { oben, unten, tief, hoch } = lage.ton, zeile = (hz) => BAENDER - Math.log2(hz / 20) * BAND_JE_OKTAVE, jePx = ist.spalten / (x1 - x0);
      stift.drawImage(zwischen.canvas, (von - x0) * jePx, zeile(hoch), (bis - von) * jePx, zeile(tief) - zeile(hoch), von, oben * lage.dpr, bis - von, (unten - oben) * lage.dpr);
    }
    const leere = (a, b) => stift.clearRect(xAus(a), 0, xAus(b) - xAus(a), leinwand.height);
    for (let i = maske.indexOf(1); i >= 0;) {
      const ende = maske.indexOf(0, i), j = ende < 0 ? PLAETZE : ende;
      leere(i / PLAETZE * lage.laenge, j / PLAETZE * lage.laenge);
      i = maske.indexOf(1, j);
    }
    if (spalt) leere(...spalt);
  }
  /** An einer Pegelbahn steht statt der Frequenzen die Aussteuerung: eine gefüllte Welle mit heller Kante. */
  function zeichnePegel(x0, x1) {
    const n = ist.spalten, kante = new Path2D();
    for (let k = 0; k < n; k += 1) {
      const bild = k < ist.fertig ? ist : davor, y = lage.pegel(bild ? bild.werte[k * SPALTE + BAENDER] / 255 * 96 - 96 : -96) * lage.dpr;
      if (!k) kante.moveTo(x0, y);
      kante.lineTo(x0 + (k + 1) / n * (x1 - x0), y);
    }
    const flaeche = new Path2D(kante);
    flaeche.lineTo(x1, leinwand.height); flaeche.lineTo(x0, leinwand.height); flaeche.closePath();
    stift.fillStyle = stift.strokeStyle = `rgb(${lage.rgb.join()})`; stift.lineWidth = lage.dpr;
    stift.globalAlpha = 0.24; stift.fill(flaeche);
    stift.globalAlpha = 0.6; stift.stroke(kante); stift.globalAlpha = 1;
  }

  /** Stellt ein Bild hin. Läuft es erst ein, steht rechts davon weiter das vorige, wenn es gleich lang ist. */
  function zeige(bild) {
    if (bild !== ist) {
      const passt = !!bild && ist?.fertig === ist?.spalten && ist?.spalten === bild.spalten && ist.ticks === bild.ticks;
      davor = passt ? ist : null;
      ist = bild;
      if (bild && !passt) richteEin(bild.spalten);
      kurve = bild && hoehe ? abtasten(bild, hoehe) : null;
      da(!!bild);
      if (!bild) bildUhr ||= requestAnimationFrame(zeichne);
    }
    if (male()) bildUhr ||= requestAnimationFrame(zeichne);
    if (ist?.fertig === ist?.spalten) davor = null;
  }

  // ── Holen: eine Frage zugleich ──
  let wunsch = null, lauf = null, uhr = null, laufend = 0, pech = 0;
  /** Die Bilder nach ihrer Marke, je Spur und Muster das letzte und der Stand, für den die Engine schon geantwortet hat. */
  const speicher = new Map(), letztes = new Map(), beantwortet = new Map();
  const kennung = (w) => `${w.revision}|${w.ecke?.bahn ?? ''}`, faellig = () => !!wunsch?.ruht && beantwortet.get(wunsch.schluessel) !== kennung(wunsch);

  function frage(neu) {
    const w = neu && { ...neu, schluessel: `${neu.projekt}|${neu.muster}|${neu.spur}` }, anders = w?.schluessel !== wunsch?.schluessel;
    // Zieht die Hand wieder, ehe das neue Bild da ist, kann nur das davor mit ihr gehen.
    const gehtMit = w && !w.ruht && davor?.nimmt && davor.bahn === w.ecke?.bahn;
    if (lauf && (anders || (davor && w.revision !== lauf.revision) || gehtMit)) {
      // Was gerade einläuft, ist überholt oder gleich überholt, und das Bild davor steht noch ganz da.
      lauf.halt.abort(); lauf = null;
      if (davor) zeige(davor);
    }
    // Nur eine andere Bahn, nicht ein anderer Stand, und keine Hand eben noch am Zug: Da ist nichts, worauf zu warten wäre.
    const sofort = anders || (w?.revision === wunsch?.revision && wunsch?.ruht);
    wunsch = w;
    if (anders) zeige(w ? speicher.get(letztes.get(w.schluessel)) ?? null : null);
    if (!faellig()) { clearTimeout(uhr?.id); uhr = null; } else if (anders || uhr?.fuer !== kennung(w)) stelleUhr(sofort ? 0 : RUHE_MS);
  }
  function stelleUhr(ms) {
    clearTimeout(uhr?.id);
    uhr = { fuer: kennung(wunsch), id: setTimeout(() => { uhr = null; void rechne(); }, ms) };
  }
  async function rechne() {
    if (lauf || !faellig()) return;
    const w = wunsch, mein = lauf = { halt: new AbortController(), revision: w.revision }, { signal } = mein.halt;
    let warte = RUHE_MS;
    try {
      const echt = await lade(w, '', signal);
      if (signal.aborted) return;
      if (echt) letztes.set(w.schluessel, echt.marke); else letztes.delete(w.schluessel);
      if (echt && w.ecke) {
        // Was eine Bahn nimmt, gilt für keine andere: Eine Spur kann am Gerät und an einem Filter-Effekt fahren.
        if (echt.bahn !== w.ecke.bahn) echt.offen = echt.nimmt = null;
        Object.assign(echt, { bahn: w.ecke.bahn, oktaven: w.ecke.oktaven, basis: abtasten(echt, w.ecke.hoehe) });
      }
      zeige(echt);
      if (echt && w.ecke) {
        const auf = await lade(w, w.ecke.bahn, signal);
        if (signal.aborted) return;
        if (auf?.spalten === echt.spalten && echt.offen !== auf) { echt.offen = auf; echt.nimmt = daempfung(echt, auf); }
        zeige(ist);
      }
      beantwortet.set(w.schluessel, kennung(w)); pech = 0;
    } catch (e) {
      if (signal.aborted) return;
      // Voll oder abgerissen: später noch einmal, abgerissen höchstens dreimal.
      if (e.status === 503 || (!e.status && (pech += 1) < 3)) warte = SPAETER_MS; else { beantwortet.set(w.schluessel, kennung(w)); pech = 0; }
      if (e.status === 422) melde(`Kein Klangbild. ${e.message}`);
      if (e.status === 409) {
        // Die Datei ist weiter als die Frage. War es die Seite selbst, kommt die Quittung gleich nach.
        for (let i = 0; i < NACHSEHEN && !signal.aborted && wunsch.revision === w.revision; i += 1) {
          await new Promise((ja) => { setTimeout(ja, NACHSEHEN_MS); });
          if (!signal.aborted) nochmal();
        }
        warte = 0;
      }
    } finally {
      if (lauf === mein) { lauf = null; if (faellig()) stelleUhr(warte); }
    }
  }
  /** Ein Bild der Engine oder dasselbe aus dem Speicher, mit `ohne` die Fassung, in der diese Bahn offen steht; `null`: keine Note. */
  async function lade(w, ohne, signal) {
    const kennt = [...speicher.values()].filter((b) => b.schluessel === w.schluessel && b.ohne === ohne).map((b) => `"${b.marke}"`);
    const suche = new URLSearchParams({ projekt: w.projekt, erwartet: w.revision, muster: w.muster, spur: w.spur, ...(ohne ? { offen: ohne } : {}) });
    const antwort = await hole(suche, { signal, headers: kennt.length ? { 'If-None-Match': kennt.join(', ') } : {} });
    if (antwort.status === 204) return null;
    if (antwort.status === 304) return merke(speicher.get(antwort.headers.get('etag')?.replaceAll('"', '')));
    if (!antwort.ok) throw Object.assign(Error(await antwort.text()), { status: antwort.status });
    const lies = stromLeser(), leser = antwort.body.getReader();
    let bild = null;
    for (;;) {
      const { done, value } = await leser.read();
      if (done || signal.aborted) break;
      const jetzt = lies(value);
      if (jetzt && !bild) { laufend = laufend % 30_000 + 1; bild = Object.assign(jetzt, { schluessel: w.schluessel, ohne, nr: laufend }); }
      if (bild && !ohne) zeige(bild);
    }
    if (signal.aborted) return null;
    if (!bild || bild.fertig < bild.spalten) throw Error('Der Strom brach ab');
    return merke(bild);
  }
  /** Reiht ein Bild als jüngstes ein; das älteste geht. */
  function merke(bild) {
    if (!bild) return null;
    speicher.delete(bild.marke); speicher.set(bild.marke, bild);
    if (speicher.size > BEHALTEN) speicher.delete(speicher.keys().next().value);
    return bild;
  }

  return {
    /**
     * Stellt Ausschnitt, Skala und Farbe, wie an `fahrtKlang`; `laenge`: das ganze Muster in Ticks. `ton`: `{oben, unten, tief, hoch}`,
     * die Höhen in px und ihre Frequenzen; `pegel(db)`: stattdessen die Höhe eines Pegels. Ohne beides bleibt die Fläche leer.
     */
    stelle(neu) {
      const b = Math.round(neu.breite * neu.dpr), h = Math.round(neu.hoch * neu.dpr), alt = lage;
      if (neu.name !== alt?.name || neu.laenge !== alt.laenge) { maske.fill(0); spalt = null; }
      else if (neu.tick !== alt.tick || neu.px !== alt.px || neu.breite !== alt.breite) {
        maske.fill(0, 0, platz(alt.tick)); maske.fill(0, platz(alt.tick + alt.breite / alt.px));
      }
      const farbig = neu.rgb.join() !== alt?.rgb.join(), gross = leinwand.width !== b || leinwand.height !== h;
      lage = neu;
      if (gross) { leinwand.width = b; leinwand.height = h; }
      if (farbig) { const [r, g, bl] = neu.rgb; farben = Uint32Array.from(DECK, (d) => (Math.round(d * KRAFT) << 24 | bl << 16 | g << 8 | r) >>> 0); male(true); }
      if (farbig || gross || neu.name !== alt?.name || neu.tick !== alt.tick || neu.px !== alt.px || neu.laenge !== alt.laenge) zeichne();
    },
    /**
     * Was zu sehen sein soll: `{projekt, revision, muster, spur, ruht, ecke}`, `null` für nichts. `ruht`: Alles ist gesichert, und keine
     * Hand zieht. `ecke`: Die Bahn fährt die Ecke eines Tiefpasses, `{bahn, hoehe(tick), oktaven}` mit ihrer Kennung, ihrer Kurve in
     * diesem Stand (0 bis 1) und dem Weg des Reglers; sonst `null`.
     */
    frage,
    /** Die Kurve der Bahn, wie sie gerade gezeichnet steht (`hoehe(tick)`, 0 bis 1): Weicht sie vom Bild ab, geht der Klang mit. */
    folge(neu, vonBahn = '') { bahn = vonBahn; hoehe = neu; kurve = neu && ist ? abtasten(ist, neu) : null; if (male()) zeichne(); },
    gemessen(ab, von, bis, vor) {
      if (!lage) return;
      const tick = (x) => lage.tick + x / (lage.px * lage.dpr), weiter = spalt && ab === von && Math.abs(xAus(spalt[0]) - ab) < 1.5;
      maske.fill(0, platz(tick(ab)), platz(tick(vor))); maske.fill(1, platz(tick(von)), platz(tick(bis)));
      spalt = [tick(bis), tick(vor)];
      if (weiter) stift.clearRect(von, 0, vor - von, leinwand.height); else zeichne();
    },
    /** Der Kopf steht: Der Spalt vor ihm schließt sich. */
    halt() { if (spalt) { spalt = null; zeichne(); } },
    weg() { lauf?.halt.abort(); lauf = null; wunsch = null; clearTimeout(uhr?.id); uhr = null; cancelAnimationFrame(bildUhr); },
    /** Für Proben: das Bild, das gerade steht, und wie kräftig jedes Band einer Spalte gemalt ist. */
    bild: () => ist, deckung: (k) => Array.from({ length: BAENDER }, (_, b) => (pixel?.[(BAENDER - 1 - b) * feld.width + k] ?? 0) >>> 24),
  };
}
