// Die Detailwelle einer Schnitt-Kachel: `HWP1` lesen und farbig zeichnen.
//
// `schnitt.js` ruft nur `liesAusschnitt` und `zeichneSpalten`.

import { bandFarbe } from './wellenform.js';

/** Muss zu `KOPF_BYTES` in engine/src/analyze/pyramide.rs passen. */
const KOPF = 32;

/** Sechs Byte je Spalte fuer die Huellkurve, alles Weitere haengt an den Flags. */
const SCHRITT_HUELLE = 6;

/** Flag Bit 0: drei Bänder je Spalte. */
const FLAG_BAENDER = 1;

/** Flag Bit 1: ein Onset-Byte je Spalte, hinter der Farbe. */
const FLAG_ONSETS = 2;

/**
 * Packt eine `HWP1`-Antwort aus.
 *
 * Zwei Sichten auf denselben Puffer: `Int8Array` für die Hüllkurve
 * (±127, mit Nulllinie) und `Uint8Array` für die drei Bänder (0–255, dieselbe
 * Dezibel-Kennlinie wie die `.wfm`). Beide mit derselben Schrittweite — die
 * Bytes liegen in einer Zeile je Spalte, nicht in zwei Blöcken, damit beim
 * Zeichnen nur ein Lesezeiger nötig ist.
 *
 * @param {ArrayBuffer} puffer
 * @returns {{rate:number, jeSpalte:number, spalten:number, erstesFrame:number,
 * schritt:number, farbig:boolean, huelle:Int8Array,
 * baender:Uint8Array|null, onsets:Uint8Array|null,
 * onsetVersatz:number}|null} `null`, wenn nichts Brauchbares
 * drinsteht — der Aufrufer malt dann die Übersichtswelle.
 */
export function liesAusschnitt(puffer) {
  if (!puffer || puffer.byteLength < KOPF) return null;
  const kopf = new DataView(puffer);
  // Kennung HWP1 — nichts anderes wird gezeichnet.
  if (kopf.getUint8(0) !== 0x48 || kopf.getUint8(1) !== 0x57
      || kopf.getUint8(2) !== 0x50 || kopf.getUint8(3) !== 0x31) return null;
  const flags = kopf.getUint16(6, true);
  const farbig = (flags & FLAG_BAENDER) !== 0;
  const mitOnsets = (flags & FLAG_ONSETS) !== 0;
  const onsetVersatz = SCHRITT_HUELLE + (farbig ? 3 : 0);
  const schritt = onsetVersatz + (mitOnsets ? 1 : 0);
  const bytes = new Uint8Array(puffer, KOPF);
  const eintrag = {
    rate: kopf.getUint32(8, true),
    jeSpalte: kopf.getUint32(12, true),
    spalten: kopf.getUint32(16, true),
    erstesFrame: Number(kopf.getBigUint64(20, true)),
    schritt,
    farbig,
    huelle: new Int8Array(puffer, KOPF),
    baender: farbig ? bytes : null,
    onsets: mitOnsets ? bytes : null,
    onsetVersatz,
  };
  if (!eintrag.spalten || !eintrag.rate || !eintrag.jeSpalte) return null;
  // Ein zu kurzer Puffer ist kein halbes Bild, sondern ein Lesefehler: Die Schleife
  // liefe über das Ende und läse Nullen, und aus Nullen wird eine ehrlich
  // aussehende, erfundene Welle.
  if (eintrag.huelle.length < eintrag.spalten * schritt) return null;
  return eintrag;
}

/** Ab dieser Bildhöhe bekommt jeder Kanal seine eigene Bahn; darunter teilen sich beide eine Mitte. */
export const BAHNEN_AB_PX = 44;

/**
 * Die Nulllinien beider Kanäle und ihr größter Ausschlag.
 */
export function bahnenVon(hoehe) {
  if (hoehe < BAHNEN_AB_PX) return { mitte: true, oL: hoehe / 2, oR: hoehe / 2, halb: hoehe / 2 - 1 };
  return { mitte: false, oL: hoehe / 4, oR: (3 * hoehe) / 4, halb: hoehe / 4 - 1 };
}

/**
 * Zeichnet die Spalten eines Ausschnitts: links oben, rechts unten, RMS-Kern.
 *
 * Mit Bändern bekommt jede Spalte ihre eigene Farbe aus `bandFarbe` — dieselbe
 * Funktion, die die Nahansicht im Deck benutzt. Ohne Bänder bleiben die beiden
 * Farben aus dem Stylesheet.
 *
 * @param {CanvasRenderingContext2D} g
 * @param {ReturnType<typeof liesAusschnitt>} a
 * @param {{breite:number, hoehe:number, vonS:number, bisS:number,
 * huelle:string, kern:string}} o
 */
export function zeichneSpalten(g, a, o) {
  const W = Math.max(1, Math.round(o.breite));
  const H = o.hoehe;
  const frameVon = o.vonS * a.rate;
  const framesJePx = ((o.bisS - o.vonS) * a.rate) / W;
  // Links oben um H/4, rechts unten um 3H/4; in niedrigen Spuren beide an einer Mitte (`bahnenVon`).
  const { mitte: eineMitte, oL, oR, halb } = bahnenVon(H);
  const q = halb / 127;
  const d = a.huelle;
  const b = a.baender;
  const s = a.schritt;

  // Einmal zusammenfassen, zweimal zeichnen. Die Zusammenfassung ist die
  // teure Hälfte — sie zweimal zu rechnen, nur um die Reihenfolge zu
  // behalten, wäre der doppelte Preis für dasselbe Bild.
  const lmin = new Int8Array(W);
  const lmax = new Int8Array(W);
  const rmin = new Int8Array(W);
  const rmax = new Int8Array(W);
  const lrms = new Int8Array(W);
  const rrms = new Int8Array(W);
  const tief = a.farbig ? new Uint8Array(W) : null;
  const mitte = a.farbig ? new Uint8Array(W) : null;
  const hoch = a.farbig ? new Uint8Array(W) : null;

  for (let x = 0; x < W; x += 1) {
    const f0 = frameVon + x * framesJePx;
    const f1 = f0 + framesJePx;
    let i0 = Math.floor((f0 - a.erstesFrame) / a.jeSpalte);
    let i1 = Math.ceil((f1 - a.erstesFrame) / a.jeSpalte);
    i0 = Math.max(0, Math.min(a.spalten - 1, i0));
    i1 = Math.max(i0 + 1, Math.min(a.spalten, i1));
    let a0 = 0;
    let a1 = 0;
    let a2 = 0;
    let a3 = 0;
    let a4 = 0;
    let a5 = 0;
    let t = 0;
    let m = 0;
    let h = 0;
    for (let i = i0; i < i1; i += 1) {
      const p = i * s;
      if (d[p] < a0) a0 = d[p];
      if (d[p + 1] > a1) a1 = d[p + 1];
      if (d[p + 2] < a2) a2 = d[p + 2];
      if (d[p + 3] > a3) a3 = d[p + 3];
      if (d[p + 4] > a4) a4 = d[p + 4];
      if (d[p + 5] > a5) a5 = d[p + 5];
      if (b) {
        // Die Spitze je Band, wie beim Zusammenfassen der gröberen Stufen in
        // der Engine: `db_anteil` ist streng monoton, also ist das Maximum
        // zweier Bytes dasselbe Byte wie die Quantisierung des Maximums.
        if (b[p + 6] > t) t = b[p + 6];
        if (b[p + 7] > m) m = b[p + 7];
        if (b[p + 8] > h) h = b[p + 8];
      }
    }
    lmin[x] = a0; lmax[x] = a1; rmin[x] = a2; rmax[x] = a3; lrms[x] = a4; rrms[x] = a5;
    if (tief) { tief[x] = t; mitte[x] = m; hoch[x] = h; }
  }

  // Durchgang 1: die Hüllkurve. Durchgang 2: der Kern, deckender.
  for (let teil = 0; teil < 2; teil += 1) {
    if (a.farbig) {
      g.globalAlpha = teil === 0 ? 0.55 : 0.9;
    } else {
      g.fillStyle = teil === 0 ? o.huelle : o.kern;
    }
    for (let x = 0; x < W; x += 1) {
      if (a.farbig) g.fillStyle = bandFarbe(tief[x], mitte[x], hoch[x]);
      if (eineMitte) {
        const l = (teil === 0 ? Math.max(lmax[x], -lmin[x]) : lrms[x]) * q;
        const r = (teil === 0 ? Math.max(rmax[x], -rmin[x]) : rrms[x]) * q;
        g.fillRect(x, oL - Math.max(0.5, l), 1, Math.max(0.5, l) + Math.max(0.5, r));
        continue;
      }
      if (teil === 0) {
        g.fillRect(x, oL - lmax[x] * q, 1, Math.max(1, (lmax[x] - lmin[x]) * q));
        g.fillRect(x, oR - rmax[x] * q, 1, Math.max(1, (rmax[x] - rmin[x]) * q));
      } else {
        g.fillRect(x, oL - lrms[x] * q, 1, Math.max(1, 2 * lrms[x] * q));
        g.fillRect(x, oR - rrms[x] * q, 1, Math.max(1, 2 * rrms[x] * q));
      }
    }
  }
  g.globalAlpha = 1;
}

// ── Die Onset-Ticks am oberen Kachelrand

/** Ein Haarstrich: Er sagt, wo etwas anfaengt, und steht neben der Welle, nicht vor ihr. */
export const TICK_BREITE = 1;

/** Hoehe eines Ticks: die Spanne, ueber die die Staerke abgebildet wird. */
export const TICK_H_MIN = 2;
export const TICK_H_MAX = 7;

/** Kleinster Abstand zweier gezeichneter Ticks, von Anfang zu Anfang: ein Pixel Strich, drei Pixel Luft. */
export const TICK_ABSTAND_MIN = 4;

/**
 * Zeichnet die Anschlaege eines Ausschnitts als kurze Striche oben.
 *
 * Oben und kurz, nicht ueber die ganze Hoehe. Die Welle zeichnet den linken Kanal um `H/4` und reicht bei Vollausschlag
 * bis `y = 1`; ein Strich ueber die ganze Kachel verdeckte genau das, was er erklaeren soll.
 *
 * @param {CanvasRenderingContext2D} g
 * @param {ReturnType<typeof liesAusschnitt>} a Ohne Saum. Vier Pixel breit und zehn hoch wurde daraus bei Bass und Flaeche
 *   ein Kamm, der die Welle verdeckte. Wo die Welle bis an den Rand reicht, zeigt sie den Anschlag selbst; der Strich zaehlt
 *   dort, wo sie leise ist.
 * @param {{breite:number, hoehe?:number, vonS:number, bisS:number, farbe:string}} o `hoehe`: Bildhöhe; in niedrigen Spuren
 * bleiben die Striche im selben Verhältnis kurz.
 * @returns {boolean} ob etwas gezeichnet wurde.
 */
export function zeichneTicks(g, a, o) {
  if (!a || !a.onsets) return false;
  const W = Math.max(1, Math.round(o.breite));
  const spanne = o.bisS - o.vonS;
  if (!(spanne > 0)) return false;
  const framesJePx = (spanne * a.rate) / W;
  if (!(framesJePx > 0)) return false;
  const frameVon = o.vonS * a.rate;

  // Erst sammeln, dann zeichnen: Die Ausduennung braucht den Vorgaenger, und
  // ein bereits gemalter Strich liesse sich nicht zuruecknehmen.
  const behalten = [];
  let verworfen = 0;
  for (let i = 0; i < a.spalten; i += 1) {
    const staerke = a.onsets[i * a.schritt + a.onsetVersatz];
    if (!staerke) continue;
    const f = a.erstesFrame + i * a.jeSpalte;
    const x = Math.round((f - frameVon) / framesJePx);
    if (x < 0 || x >= W) continue;
    const letzter = behalten.length ? behalten[behalten.length - 1] : null;
    if (letzter && x - letzter.x < TICK_ABSTAND_MIN) {
      verworfen += 1;
      // Dieselbe Regel wie in der Engine: Der Staerkere bleibt stehen.
      if (staerke > letzter.staerke) { letzter.x = x; letzter.staerke = staerke; }
      continue;
    }
    behalten.push({ x, staerke });
  }
  if (!behalten.length || verworfen > behalten.length) return false;

  const hoechstens = o.hoehe ? Math.max(4, Math.min(TICK_H_MAX, Math.round((o.hoehe * TICK_H_MAX) / 64))) : TICK_H_MAX;
  g.fillStyle = o.farbe;
  for (const t of behalten) {
    const h = TICK_H_MIN + Math.round((t.staerke / 255) * (hoechstens - TICK_H_MIN));
    g.fillRect(Math.max(0, Math.min(t.x, W - TICK_BREITE)), 0, TICK_BREITE, h);
  }
  return true;
}

// ── Die Sample-Stufe unter der Pyramide

/** Muss zu `KOPF_BYTES` in engine/src/analyze/samples.rs passen. */
const SAMPLE_KOPF = 32;

/** Anzeigebereich der Dezibel-Kennlinie, wie `DB_FENSTER` in `waveform.rs`. */
const DB_FENSTER = 48;

/** Unterhalb davon gilt ein Wert als Stille — wie `STILLE` in `waveform.rs`. */
const DB_STILLE = 1e-6;

/**
 * Ab so vielen Pixeln je Sample werden einzelne Punkte gezeichnet.
 *
 * Vier ist die Schwelle, ab der verbreitete Audioeditoren von der verbundenen Kurve
 * auf Punkte mit Stiel umschalten.
 */
export const STEM_AB_PX = 4;

/**
 * Frames je Spalte der feinsten Pyramidenstufe — die Grenze, unter der
 * `HWP1` nichts mehr zu sagen hat.
 *
 * Muss zu `BASIS_FRAMES` in `engine/src/analyze/pyramide.rs` passen. Die Zahl
 * steht hier als Konstante und nicht in einer Bedingung, damit sie beim
 * nächsten Blick auffällt, wenn drüben jemand 64 ändert.
 */
export const PYRAMIDE_BASIS_FRAMES = 64;

/**
 * Die Dezibel-Kennlinie der Anzeige — dieselbe Formel wie `db_anteil` in
 * `engine/src/analyze/waveform.rs`.
 *
 * Warum die Samples nicht linear gezeichnet werden: Eine zweite Skala für
 * dieselbe Welle wäre eine zweite Wahrheit. Ein Signal bei −20 dB steht auf dieser
 * Kennlinie bei 58 % Höhe und linear bei 10 %; wer über die Zoomschwelle führe,
 * sähe die Welle auf ein Sechstel zusammenfallen, ohne dass sich am Ton etwas
 * geändert hätte.
 *
 * @param {number} betrag Betrag eines Abtastwerts, 0…1
 * @returns {number} 0…1
 */
export function dbAnteil(betrag) {
  if (!Number.isFinite(betrag) || betrag <= 0) return 0;
  const db = 20 * Math.log10(Math.max(betrag, DB_STILLE));
  const a = (db + DB_FENSTER) / DB_FENSTER;
  return a < 0 ? 0 : (a > 1 ? 1 : a);
}

/**
 * Packt eine `HWS1`-Antwort aus.
 *
 * Eine Sicht auf denselben Puffer: `Int16Array` ab Byte 32, gerade Indizes
 * links, ungerade rechts. Der Kopf ist derselbe Umfang wie bei `HWF1` und
 * `HWP1`, damit ein Leser nicht drei Kopfgrössen kennen muss.
 *
 * @param {ArrayBuffer} puffer
 * @returns {{rate:number, anzahl:number, erstesFrame:number,
 * werte:Int16Array}|null} `null`, wenn nichts Brauchbares
 * drinsteht — der Aufrufer zeichnet dann aus `HWP1`.
 */
export function liesSamples(puffer) {
  if (!puffer || puffer.byteLength < SAMPLE_KOPF) return null;
  const kopf = new DataView(puffer);
  // Kennung HWS1 — nichts anderes wird gezeichnet.
  if (kopf.getUint8(0) !== 0x48 || kopf.getUint8(1) !== 0x57
      || kopf.getUint8(2) !== 0x53 || kopf.getUint8(3) !== 0x31) return null;
  const anzahl = kopf.getUint32(16, true);
  const rate = kopf.getUint32(8, true);
  if (!anzahl || !rate) return null;
  // Ein zu kurzer Puffer ist kein halbes Bild, sondern ein Lesefehler: Die Schleife
  // liefe über das Ende und läse Nullen, und aus Nullen wird eine ehrlich
  // aussehende, erfundene Welle.
  if (puffer.byteLength < SAMPLE_KOPF + anzahl * 4) return null;
  return {
    rate,
    anzahl,
    erstesFrame: Number(kopf.getBigUint64(20, true)),
    werte: new Int16Array(puffer, SAMPLE_KOPF, anzahl * 2),
  };
}

/**
 * Wieviele Pixel ein einzelnes Sample bekommt.
 *
 * Gerechnet aus der tatsächlichen Kachelbreite und nicht aus dem Zoomknopf: Nur
 * die Kachel weiss, wie breit sie wirklich ist.
 *
 * @param {number} breitePx gezeichnete Breite in Pixeln
 * @param {number} frames Anzahl Frames, die auf diese Breite fallen
 */
export function pxJeSample(breitePx, frames) {
  if (!(frames > 0) || !(breitePx > 0)) return 0;
  return breitePx / frames;
}

/**
 * Zeichnet rohe Abtastwerte — als Stem-Plot oder als Min/Max-Hülle.
 *
 * Eine Funktion und nicht zwei, weil beide dieselbe Kachel, dieselbe
 * Kennlinie und dieselbe Aufteilung (links oben, rechts unten) bedienen; nur
 * die Frage „passen mehrere Samples in einen Pixel" trennt sie. Zwei
 * Funktionen hiessen zwei Stellen, an denen die Nulllinie definiert wird.
 *
 * @param {CanvasRenderingContext2D} g
 * @param {ReturnType<typeof liesSamples>} s
 * @param {{breite:number, hoehe:number, vonFrame:number, bisFrame:number,
 * huelle:string, kern:string, farbe?:(x:number)=>string}} o
 * @returns {boolean} `false`, wenn das Fenster gar nicht in den Daten liegt
 */
export function zeichneSamples(g, s, o) {
  const W = Math.max(1, Math.round(o.breite));
  const H = o.hoehe;
  const spanne = o.bisFrame - o.vonFrame;
  if (!(spanne > 0)) return false;
  // Links oben um H/4, rechts unten um 3H/4 — dieselbe Aufteilung wie
  // `zeichneSpalten`, damit die Welle beim Zoomen nicht springt.
  const oL = H / 4;
  const oR = (3 * H) / 4;
  const q = H / 4 - 1;
  const w = s.werte;
  const n = s.anzahl;

  const proPixel = pxJeSample(W, spanne);

  /**
   * Ein Abtastwert als Auslenkung in Pixeln, mit Vorzeichen.
   *
   * Zwei Skalen, und der Wechsel ist gewollt: Unter der Stem-Schwelle wird eine
   * Hüllkurve über viele Samples gezeichnet, mit derselben Dezibel-Kennlinie wie bei
   * `HWP1`; ab der Schwelle steht je Sample ein Punkt, linear.
   */
  const px = proPixel >= STEM_AB_PX
    ? (roh) => (roh / 32767) * q
    : (roh) => {
      const a = dbAnteil(Math.abs(roh) / 32767);
      return roh < 0 ? -a * q : a * q;
    };

  if (proPixel >= STEM_AB_PX) {
    // ── Stem-Plot: jeder Abtastwert ist ein eigener Punkt ──────────────
    // Der Punkt am Ende des Stiels. Bei der Schwelle von vier Pixeln je
    // Sample sind das zwei — ein Punkt von einem Pixel wäre vom Stiel nicht
    // zu unterscheiden, und dann hätte man wieder nur eine Kurve.
    const punkt = Math.max(2, Math.min(5, Math.round(proPixel / 2)));
    for (let i = 0; i < n; i += 1) {
      const frame = s.erstesFrame + i;
      const x = (frame - o.vonFrame) * proPixel;
      if (x < -punkt || x > W + punkt) continue;
      if (o.farbe) g.fillStyle = o.farbe(x);
      else g.fillStyle = o.kern;
      const l = px(w[i * 2]);
      const r = px(w[i * 2 + 1]);
      // Die Höhe darf nie 0 sein, sonst verschwindet ein Sample bei 0 ganz — und dass
      // dort ein Sample ist, ist die Aussage dieser Zoomstufe.
      g.fillRect(x, Math.min(oL, oL - l), 1, Math.max(1, Math.abs(l)));
      g.fillRect(x, Math.min(oR, oR - r), 1, Math.max(1, Math.abs(r)));
      // Der Punkt am Ende, quadratisch und um den Wert zentriert.
      g.fillRect(x - (punkt - 1) / 2, oL - l - punkt / 2, punkt, punkt);
      g.fillRect(x - (punkt - 1) / 2, oR - r - punkt / 2, punkt, punkt);
    }
    return true;
  }

  // ── Min/Max-Hülle, im Browser aus denselben Samples gerechnet ───────
  const framesJePx = spanne / W;
  for (let x = 0; x < W; x += 1) {
    const f0 = o.vonFrame + x * framesJePx;
    let i0 = Math.floor(f0 - s.erstesFrame);
    let i1 = Math.ceil(f0 + framesJePx - s.erstesFrame);
    i0 = Math.max(0, Math.min(n - 1, i0));
    i1 = Math.max(i0 + 1, Math.min(n, i1));
    let lmin = 0;
    let lmax = 0;
    let rmin = 0;
    let rmax = 0;
    for (let i = i0; i < i1; i += 1) {
      const l = w[i * 2];
      const r = w[i * 2 + 1];
      if (l < lmin) lmin = l;
      if (l > lmax) lmax = l;
      if (r < rmin) rmin = r;
      if (r > rmax) rmax = r;
    }
    g.fillStyle = o.farbe ? o.farbe(x) : o.huelle;
    const lo = px(lmax);
    const lu = px(lmin);
    const ro = px(rmax);
    const ru = px(rmin);
    g.fillRect(x, oL - lo, 1, Math.max(1, lo - lu));
    g.fillRect(x, oR - ro, 1, Math.max(1, ro - ru));
  }
  return true;
}

/**
 * Der Schlüssel, an dem sich entscheidet, ob ein Kachelbild neu muss.
 *
 * Was drinsteht, ist genau das, was das Bild verändert: die Quelle
 * (`pfad`), der gezeigte Abschnitt (`vonS`, `bisS` — beide hängen an
 * Quellversatz, Cliplänge und Projekttempo), die Pixelgrösse und die beiden
 * Farben, mit denen gezeichnet wird.
 *
 * Nicht drin steht `startTakt`.
 *
 * @param {{pfad:string, vonS:number, bisS:number, breite:number,
 * hoehe:number, huelle:string, kern:string, quelle?:string,
 * onset?:string}} o
 * @returns {string}
 */
export function bildSchluessel(o) {
  // Vier Nachkommastellen: Bei 48 kHz ist 0,1 ms ein Zehntel eines
  // Samples — feiner, als der Ausschnitt je aufgelöst wird.
  return `${o.pfad}|${o.vonS.toFixed(4)}|${o.bisS.toFixed(4)}`
    + `|${o.breite}x${o.hoehe}|${o.huelle}|${o.kern}|${o.quelle ?? 'pyramide'}`
    + `|${o.onset ?? ''}` + (o.quellenStand === undefined ? '' : `|${o.quellenStand}`);
}

/**
 * Ein Zwischenspeicher mit Deckel: die älteste Benutzung fliegt zuerst.
 *
 * Je Eintrag sind das `32 + Spalten·9` Byte — bei der grössten Anfrage (8192
 * Spalten) 73.760, und im Schlüssel stehen Pfad, Anfang, Ende und Spaltenzahl. Wer
 * eine Fläche einen Abend lang bearbeitet, sammelt jede Zoomstufe und jede
 * gekürzte Kante ein, bis der Tab den Speicher füllt.
 */
export class Deckelspeicher {
  /** @param {number} grenzeBytes Obergrenze in Byte. */
  constructor(grenzeBytes) {
    this.grenze = grenzeBytes;
    this.eintraege = new Map();
    this.bytes = 0;
    this.verdraengt = 0;
  }

  /** Wieviele Einträge liegen drin. */
  get anzahl() {
    return this.eintraege.size;
  }

  /** Liegt etwas zu diesem Schlüssel? Ohne die Reihenfolge anzufassen. */
  hat(schluessel) {
    return this.eintraege.has(schluessel);
  }

  /**
   * @returns {*} der Wert, oder `null`, wenn nichts da ist. `null` und nicht
   * `undefined`: Der Aufrufer fragt mit `if (!a)`, und ein abgelegtes
   * `undefined` wäre sonst nicht von „nicht da" zu unterscheiden.
   */
  hole(schluessel) {
    const e = this.eintraege.get(schluessel);
    if (e === undefined) return null;
    this.eintraege.delete(schluessel);
    this.eintraege.set(schluessel, e);
    return e.wert;
  }

  /** Legt einen Wert ab und verdrängt, bis die Grenze wieder hält. */
  lege(schluessel, wert, bytes) {
    const alt = this.eintraege.get(schluessel);
    if (alt !== undefined) {
      this.bytes -= alt.bytes;
      this.eintraege.delete(schluessel);
    }
    this.eintraege.set(schluessel, { wert, bytes });
    this.bytes += bytes;
    while (this.bytes > this.grenze && this.eintraege.size > 1) {
      const aeltester = this.eintraege.keys().next().value;
      this.bytes -= this.eintraege.get(aeltester).bytes;
      this.eintraege.delete(aeltester);
      this.verdraengt += 1;
    }
    return wert;
  }

  /** Alles weg. */
  leere() {
    this.eintraege.clear();
    this.bytes = 0;
  }
}

/**
 * Zeichnet die Beatgrid-Striche eines Clips.
 *
 * Über der Farbwelle, im selben Koordinatenraum. Ein Clip zeigt seine Quelle
 * von `vonS` bis `bisS`, und ohne Zeitdehnung ist diese Abbildung linear —
 * dieselbe, mit der `zeichneSpalten` darüber die Welle malt.
 *
 * @param {CanvasRenderingContext2D} g
 * @param {Array<{s:number, eins:boolean}>} schlaege Quellzeiten mit Eins-Flag.
 * @param {{breite:number, hoehe:number, vonS:number, bisS:number,
 * schlag:string, takt:string}} o
 */
export function zeichneGrid(g, schlaege, o) {
  const W = Math.max(1, Math.round(o.breite));
  const H = o.hoehe;
  const spanne = o.bisS - o.vonS;
  if (!(spanne > 0)) return;
  // Erst die feinen, dann die kräftigen. Wo beide auf denselben Pixel
  // fallen (kleiner Zoom, Rundung), soll die Eins oben liegen — sonst
  // verschwände genau der Strich, der die Auskunft trägt.
  for (const stark of [false, true]) {
    g.fillStyle = stark ? o.takt : o.schlag;
    const dick = stark ? 2 : 1;
    for (const b of schlaege) {
      if (b.eins !== stark) continue;
      const x = Math.round(((b.s - o.vonS) / spanne) * W);
      // Ein Strich genau auf der rechten Kante gehört noch dazu; er wird
      // nach innen gezogen, statt still hinauszufallen.
      if (x < 0 || x > W) continue;
      g.fillRect(Math.min(x, W - dick), 0, dick, H);
    }
  }
}
