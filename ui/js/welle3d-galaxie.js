// Die Galaxie der 3D-Ansicht eines Decks (Stil „Galaxie“): was jetzt am Kopf klingt, getrennt in vier Ebenen.
//
// Reine Rechnung ohne DOM, ohne GL und ohne Zeitgeber.
import { SPALTE_FRAMES, ZEILEN, mitteFrame } from './welle3d-daten.js';
import { zeileFuerHz, hzFuerZeile } from './welle3d-szene.js';
import { oklabAusLinear, linearAusOklab, linearAusSrgb, srgbAusLinear } from './welle3d-glatt.js';
import { perspektive, blickAuf, mat4Mal, kameraBasis, wende } from './welle3d-mathe.js';

// ── Konstanten ────────────────────────────────────────────────────────────────────────────────────────────────────

export const GRENZE_BASS_HZ = 150;
export const GRENZE_HOEHEN_HZ = 4000;
/** Medianlängen: über die Zeit (Spalten) für Melodie/Beat und für den Bass, über die Frequenz (Zeilen). */
export const MEDIAN_ZEIT = 9;
export const MEDIAN_ZEIT_BASS = 15;
export const MEDIAN_FREQUENZ = 17;
/** Der Exponent der weichen Masken. */
export const MASKE_P = 2;
/** Mindestens so viele Spalten muss ein Zeitfenster haben, sonst gilt die Spalte als nicht trennbar (Ladekante). */
const MINDEST_FENSTER = 5;

/** Die vier Ebenen der Legende, in dieser Reihenfolge überall. */
export const EBENEN = Object.freeze(['bass', 'beat', 'melodie', 'hoehen']);
export const EBENEN_NAMEN = Object.freeze({ bass: 'Bass', beat: 'Beat', melodie: 'Melodie', hoehen: 'Höhen' });
/** Wo jede Ebene in der Galaxie leuchtet (für die Legende): Der Radius ist die Tonhöhe. */
export const EBENEN_ORTE = Object.freeze({ bass: 'Kern', beat: 'Blitze', melodie: 'Arme', hoehen: 'Rand' });

/** Werte je Spalte im Speicher des Rechners. */
export const W = Object.freeze({ BASS: 0, STEHEND: 1, KICK: 2, BEAT: 3, MELODIE: 4, HOEHEN: 5, BEAT_ZEILE: 6, GESAMT: 7 });
export const WERTE = 8;
/** Hüllkurven: dieselben Indizes wie die ersten sechs Werte einer Spalte, je mit ihrer Zeitkonstante (Betrag). */
export const ABKLINGEN_S = Object.freeze([0.3, 0.3, 0.12, 0.15, 0.4, 0.2]);
const HUELLEN = 6;
/** Die Serie und die Hüllkurve jeder Ebene (bass, beat, melodie, hoehen). */
const EBENE_WERT = Object.freeze([W.BASS, W.BEAT, W.MELODIE, W.HOEHEN]);

/**
 * Einsätze: Anstieg je Spalte, Mindestpegel (Leistungsmittel der Zeilen), Sperrzeit in Dateisekunden. Der Kick steht in
 * `kickUrteil`.
 */
export const EINSATZ = Object.freeze({
  kick: Object.freeze({ wert: W.BASS, anstiegDb: 6, ueberStehendDb: 4, knappDb: 3, klickDb: -1, mindestDb: -45, sperreS: 0.15 }),
  beat: Object.freeze({ wert: W.BEAT, anstiegDb: 5, mindestDb: -62, sperreS: 0.09 }),
  glitzer: Object.freeze({ wert: W.HOEHEN, anstiegDb: 4, mindestDb: -66, sperreS: 0.05 }),
});
/** So viele Plätze hat jede Ereignisart (Ringe des Kicks, Funken des Beats, Glitzern der Höhen, Sterne der Töne). */
export const PLAETZE = Object.freeze({ ringe: 6, funken: 8, glitzer: 8, toene: 32 });

/**
 * Ein Kick ist neu, wenn der letzte mindestens `schlaege` Schläge zurückliegt (beim klingenden Tempo, ohne Tempo
 * `ohneTempoS`), gemessen in Wandzeit; nur dann läuft die Stoßwelle. 4,5 Schläge heißt: ein ganzer Takt ohne Kick (der
 * letzte auf der Vier, der nächste auf der Eins nach der Pause liegen fünf Schläge auseinander) — so bekommt der Drop
 * nach einem Takt Pause seine Welle, ein fehlender Schlag, Halftime und Breakbeats bleiben gewohnt. Ein gewohnter Kick
 * lässt den Kern mit `blitzGewohnt` seiner Stärke aufleuchten.
 */
export const KICK_NEU = Object.freeze({ schlaege: 4.5, ohneTempoS: 2.5, blitzGewohnt: 0.55 });

/** Wie lange (Wandsekunden) nach dem letzten Kick ein Kick wieder als neu gilt. */
export function kickNeuNachS(bpm) {
  return Number.isFinite(bpm) && bpm > 0 ? (KICK_NEU.schlaege * 60) / bpm : KICK_NEU.ohneTempoS;
}

/**
 * Toneinsätze (`tonSpitzen`): Spitze `spitzeDb` über dem Median der ±8 Nachbarzeilen, Anstieg `anstiegDb` über die
 * Spalten `c − rueckblick` bis `c − 2`, mindestens `mindestDb` und höchstens `unterDb` unter der stärksten Zeile der
 * Mitte; je Spalte höchstens `jeSpalte`, je Zeile (und ihren Nachbarn) eine Sperre von `sperreS` Dateisekunden. Ein
 * Stern lebt `leben` Wandsekunden; seine Stärke wächst von `leiseDb` bis `vollDb` (geneigt wie die Anzeige).
 */
export const TON = Object.freeze({
  spitzeDb: 8, anstiegDb: 6, rueckblick: 6, mindestDb: -66, unterDb: 24, jeSpalte: 3, sperreS: 0.12, leben: 3.2,
  leiseDb: -54, vollDb: -22,
});
/**
 * Lebensdauer: Ein Ring läuft einen Schlag lang nach außen (geklemmt), ein Funke — Blitz und Auswurf einer Supernova —
 * 420 ms (bei 90 ms Sperre leuchten höchstens fünf der acht Plätze zugleich), ein Glitzern 140 ms.
 */
export const LEBEN = Object.freeze({ ringMin: 0.3, ringMax: 0.62, ringOhneTempo: 0.45, funke: 0.42, glitzer: 0.14, blitz: 0.12 });

/** Weiter als so viele Dateisekunden zwischen zwei Bildern ist kein Lauf, sondern ein Sprung. */
const SPRUNG_S = 0.3;
/** Einblenden beim Start (Wandsekunden) und Ausdriften, wenn das Deck steht (Zeitkonstante). */
export const EINBLENDEN_S = 0.12;
export const AUSDRIFTEN_S = 0.7;
const RUHE = 0.003;

/** Die Zonen der Scheibe (Welteinheiten, Radius 1 = Rand): Kern, Band der Mitte, Rand der Höhen, Weg der Ringe. */
export const ZONEN = Object.freeze({ kern: 0.2, mitteVon: 0.27, mitteBis: 0.78, hochVon: 0.84, rand: 1.0, ringBis: 1.06 });
/** Je Qualitätsstufe der Anteil der Teilchen (welle3d-qualitaet.js, Q0 … Q5). */
export const TEILCHEN_ANTEIL = Object.freeze([1, 0.85, 0.7, 0.55, 0.45, 0.35]);
/** Die feinen Zeilen der Bahnen und des Rands, die der Zeichner bekommt. */
export const BAHN_FELDER = 64;
export const HOCH_FELDER = 16;

/**
 * Was kommt: Horizont, Schein, Fenster, Rechenbudget und je Ebene die Schwelle (geneigte dB, siehe `NEIGUNG_DB_OKTAVE`).
 * Gemessen wird jetzt und später mit demselben Maß: dem Leistungsmittel über einen Takt (ohne Raster 2 s, 9 bis 96 Spalten).
 * Eine Ebene „kommt“ an der ersten Spalte der Vorschau, die ihre Schwelle erreicht und deren folgender Takt im Mittel über der
 * Schwelle und mindestens `anstiegDb` über dem Takt vor dem Kopf liegt, mit `treffer` Spalten über der Schwelle.
 */
export const VORSCHAU = Object.freeze({
  takte: 4, scheinTakte: 2, ohneRasterS: 6, scheinOhneRasterS: 3, fensterOhneRasterS: 2, fensterMin: 9, fensterMax: 96,
  treffer: 3, anstiegDb: 9, budget: 24, platz: 1024,
  schwelleDb: Object.freeze([-40, -48, -46, -48]),
});

/**
 * Die Neigung der Anzeige: +4,5 dB je Oktave um 1 kHz. Die Zellen sind Spitzenbeträge je Zeile; ein Mix fällt darin zu den
 * Höhen stark ab. Die Neigung gilt für Pegelskala, Leuchtkraft, Anteil und Vorschau; Trennung und Einsätze rechnen auf den
 * rohen Werten.
 */
export const NEIGUNG_DB_OKTAVE = 4.5;
const NEIGUNG_BEZUG_HZ = 1000;

/**
 * Der Klang am Kopf in der Leuchtkraft: unter `von` dunkel, ab `bis` voll (Anteile der Pegelskala; beim Boden −72 dB
 * rund −56 und −27 dB geneigt).
 */
export const KONTRAST = Object.freeze({ von: 0.22, bis: 0.62 });

/**
 * Die Mischfunktion der Teilchen (welle3d-galaxie-gl.js, `zufall`): zweimal Xorshift und Multiplikation mit Faktoren aus e
 * und π (2^32 mal ihr Bruchteil, gerundet — beide ungerade), Start aus dem goldenen Schnitt und √2 − 1.
 */
export const MISCH = Object.freeze({ e: 3084996963, pi: 608135817, phi: 2654435769, wurzel2: 1779033704 });

/** Dieselbe Mischfunktion wie im Shader (32 Bit ohne Vorzeichen), als Zahl in [0, 1). */
export function zufall(i, salz) {
  let x = (Math.imul(i >>> 0, MISCH.phi) + Math.imul(salz >>> 0, MISCH.wurzel2) + (salz >>> 0)) >>> 0;
  x = (x ^ (x >>> 16)) >>> 0;
  x = Math.imul(x, MISCH.e) >>> 0;
  x = (x ^ (x >>> 15)) >>> 0;
  x = Math.imul(x, MISCH.pi) >>> 0;
  x = (x ^ (x >>> 16)) >>> 0;
  return (x >>> 8) / 16777216;
}

/** Die drei Blicke der Galaxie: schräg von oben (Vorgabe), flach am Rand der Scheibe, im Anflug steil und nah. */
export const BLICKE_GALAXIE = Object.freeze({
  schraeg: Object.freeze({ azimutGrad: 0, neigungGrad: 29, fovGrad: 38, vorlauf: 0.25 }),
  flach: Object.freeze({ azimutGrad: 0, neigungGrad: 11, fovGrad: 34, vorlauf: 0.25 }),
  anflug: Object.freeze({ azimutGrad: -20, neigungGrad: 60, fovGrad: 56, vorlauf: 0.08 }),
});
export const GRENZEN_GALAXIE = Object.freeze({ neigungMin: 6, neigungMax: 86 });

// ── Kleine Helfer ─────────────────────────────────────────────────────────────────────────────────────────────────

/** Betrag und Leistung je Byte (−96 … 0 dB über 0 … 255) */
const BETRAG = new Float64Array(256);
const LEISTUNG = new Float64Array(256);
for (let b = 1; b < 256; b += 1) {
  BETRAG[b] = 10 ** (((b / 255) * 96 - 96) / 20);
  LEISTUNG[b] = BETRAG[b] * BETRAG[b];
}
const MITTE0 = mitteFrame(0, 0);
const EINS = Float64Array.of(1, 1, 1, 1);

function klemme(x, unten, oben) { return Math.min(oben, Math.max(unten, x)); }
function sanft(t) { const x = klemme(t, 0, 1); return x * x * (3 - 2 * x); }
/** dB einer Leistung; unter der Auflösung −200. */
export function leistungDb(p) { return p > 1e-20 ? 10 * Math.log10(p) : -200; }
function dbLeistung(db) { return 10 ** (db / 10); }

/** Die Pegelskala der Anzeige: 0 am Boden, 1 bei 0 dBFS (wie `pegelBei`). */
export function anzeige(p, bodenDb) {
  const boden = Math.min(-1, Number.isFinite(bodenDb) ? bodenDb : -72);
  return klemme((leistungDb(p) - boden) / -boden, 0, 1);
}

/** Leuchtkraft aus der Pegelskala (Darstellung, nicht Messung). */
export function leuchtkraft(n) { return sanft((n - KONTRAST.von) / (KONTRAST.bis - KONTRAST.von)); }

/**
 * Der Median der ersten `n` Bytes in `feld` (wird sortiert), als Betrag; bei gerader Zahl das Mittel der beiden mittleren
 * Beträge. 0 ohne Werte.
 */
export function medianBetrag(feld, n) {
  if (!(n > 0)) return 0;
  for (let i = 1; i < n; i += 1) {
    const x = feld[i];
    let j = i - 1;
    while (j >= 0 && feld[j] > x) { feld[j + 1] = feld[j]; j -= 1; }
    feld[j + 1] = x;
  }
  const m = n >> 1;
  return n & 1 ? BETRAG[feld[m]] : 0.5 * (BETRAG[feld[m - 1]] + BETRAG[feld[m]]);
}

/** Der Median der ersten `n` Zahlen in `feld` (wird sortiert); bei gerader Zahl das Mittel der beiden mittleren. */
export function medianZahl(feld, n) {
  if (!(n > 0)) return 0;
  for (let i = 1; i < n; i += 1) {
    const x = feld[i];
    let j = i - 1;
    while (j >= 0 && feld[j] > x) { feld[j + 1] = feld[j]; j -= 1; }
    feld[j + 1] = x;
  }
  const m = n >> 1;
  return n & 1 ? feld[m] : 0.5 * (feld[m - 1] + feld[m]);
}

/** Die weiche harmonische Maske einer Zelle; ohne beide Werte halb und halb. */
export function harmonischeMaske(H, P, p = MASKE_P) {
  const h = H ** p;
  const q = P ** p;
  return h + q > 0 ? h / (h + q) : 0.5;
}

/** Die Zeilengrenzen der Ebenen: `[0, bass)` Bass, `[bass, hoehen)` Mitte, `[hoehen, 128)` Höhen. */
export function ebenenZeilen(hzMax) {
  const oben = Number.isFinite(hzMax) && hzMax > GRENZE_BASS_HZ * 2 ? hzMax : 24000;
  const bass = klemme(Math.round(zeileFuerHz(GRENZE_BASS_HZ, oben)), 2, ZEILEN - 40);
  const hoehen = klemme(Math.round(zeileFuerHz(GRENZE_HOEHEN_HZ, oben)), bass + 8, ZEILEN - 4);
  return Object.freeze({ bass, hoehen });
}

/** Der Radius einer Zeilenkoordinate auf der Scheibe: Kern, Band der Mitte, Rand — dieselbe Abbildung wie im Zeichner. */
export function radiusFuerZeile(z, grenzen) {
  const { bass, hoehen } = grenzen;
  if (z < bass) return (klemme(z, 0, bass) / bass) * ZONEN.kern;
  if (z < hoehen) return ZONEN.mitteVon + ((z - bass) / (hoehen - bass)) * (ZONEN.mitteBis - ZONEN.mitteVon);
  return ZONEN.hochVon + (klemme(z - hoehen, 0, ZEILEN - hoehen) / (ZEILEN - hoehen)) * (ZONEN.rand - ZONEN.hochVon);
}

// ── Der Rechner der Spalten ───────────────────────────────────────────────────────────────────────────────────────

/**
 * Kommt ein Stück neu an, vergisst `vergiss` seine Spalten und die Nachbarn, deren Fenster hineinreichen. `harmonie`
 * liefert für die Bahnen die harmonische Leistung jeder Zeile der Mitte.
 */
export class Ebenenrechner {
  /**
   * @param {number} rate Abtastrate
   * @param {number} hzMax Nyquist
   */
  constructor(C, rate, hzMax) {
    this.C = Math.max(0, Math.floor(C));
    this.rate = rate;
    this.grenzen = ebenenZeilen(hzMax);
    this.nb = this.grenzen.bass;
    this.nm = this.grenzen.hoehen - this.grenzen.bass;
    this.nh = ZEILEN - this.grenzen.hoehen;
    this.werte = new Float32Array(this.C * WERTE);
    /** 0 offen, 1 gerechnet, 2 fehlt (oder nicht trennbar) */
    this.stand = new Uint8Array(this.C);
    this.bassRoh = new Float64Array(this.C);
    this.bassStand = new Uint8Array(this.C);
    this.zeitFeld = new Uint8Array(MEDIAN_ZEIT);
    this.freqFeld = new Uint8Array(MEDIAN_FREQUENZ);
    this.bassFeld = new Float64Array(MEDIAN_ZEIT_BASS);
    this.nachbarn = new Int32Array(MEDIAN_ZEIT);
    this.harm = [{ c: -1, feld: new Float32Array(this.nm) }, { c: -1, feld: new Float32Array(this.nm) }];
    this.harmNaechster = 0;
    this.gerechnet = 0;
    // Die Neigung der Anzeige als Leistungsfaktor: je Ebene in der logarithmischen Mitte ihres Bands, je feinem Feld der
    // Bahnen und des Rands in seiner Mitte.
    const hz = Number.isFinite(hzMax) && hzMax > GRENZE_BASS_HZ * 2 ? hzMax : 24000;
    const fz = (z) => hzFuerZeile(z, hz);
    const neigung = (f) => dbLeistung(NEIGUNG_DB_OKTAVE * Math.log2(f / NEIGUNG_BEZUG_HZ));
    const { bass, hoehen } = this.grenzen;
    const mitte = neigung(Math.sqrt(fz(bass) * fz(hoehen)));
    this.gewichtEbene = Float64Array.of(neigung(Math.sqrt(fz(0) * fz(bass))), mitte, mitte, neigung(Math.sqrt(fz(hoehen) * fz(ZEILEN))));
    this.gewichtBahn = Float64Array.from({ length: BAHN_FELDER }, (_, k) => neigung(fz(bass + ((k + 0.5) / BAHN_FELDER) * this.nm)));
    this.gewichtHoch = Float64Array.from({ length: HOCH_FELDER }, (_, k) => neigung(fz(hoehen + ((k + 0.5) / HOCH_FELDER) * this.nh)));
    // Für die Töne: die Neigung je Zeile in dB und ein Arbeitsfeld für den Median der Nachbarzeilen.
    this.neigungZeileDb = Float64Array.from({ length: ZEILEN }, (_, z) => NEIGUNG_DB_OKTAVE * Math.log2(Math.max(1, fz(z + 0.5)) / NEIGUNG_BEZUG_HZ));
    this.tonFeld = new Float64Array(MEDIAN_FREQUENZ);
  }

  /** Ob die Spalte schon gerechnet (oder als fehlend erkannt) ist — ohne zu rechnen. */
  bekannt(c) { return c >= 0 && c < this.C && this.stand[c] !== 0; }

  vergiss(von, anzahl) {
    const r = (MEDIAN_ZEIT_BASS - 1) / 2;
    const a = Math.max(0, Math.floor(von) - r);
    const e = Math.min(this.C, Math.floor(von) + Math.floor(anzahl) + r);
    for (let c = a; c < e; c += 1) this.stand[c] = 0;
    for (let c = Math.max(0, Math.floor(von)); c < Math.min(this.C, Math.floor(von) + Math.floor(anzahl)); c += 1) this.bassStand[c] = 0;
    for (const h of this.harm) if (h.c >= a && h.c < e) h.c = -1;
  }

  /** Die Bassleistung einer Spalte (Leistungsmittel unter 150 Hz), −1 wenn sie fehlt. */
  bassBei(bytes, c) {
    if (this.bassStand[c] === 1) return this.bassRoh[c];
    if (this.bassStand[c] === 2) return -1;
    const basis = c * ZEILEN;
    if (!(bytes[basis] > 0)) { this.bassStand[c] = 2; return -1; }
    let s = 0;
    for (let z = 0; z < this.nb; z += 1) s += LEISTUNG[bytes[basis + z]];
    this.bassRoh[c] = s / this.nb;
    this.bassStand[c] = 1;
    return this.bassRoh[c];
  }

  /**
   * Der Platz der Werte einer Spalte in `werte` — oder −1, wenn die Spalte fehlt oder ihr Zeitfenster zu wenig geladene
   * Nachbarn hat (dann ist sie nicht trennbar und zählt als fehlend).
   */
  spalte(bytes, c) {
    if (!bytes || c < 0 || c >= this.C || bytes.length < this.C * ZEILEN) return -1;
    const s = this.stand[c];
    if (s === 1) return c * WERTE;
    if (s === 2) return -1;
    const ok = this.rechne(bytes, c, null);
    this.stand[c] = ok ? 1 : 2;
    this.gerechnet += 1;
    return ok ? c * WERTE : -1;
  }

  /** Die harmonische Leistung jeder Zeile der Mitte in Spalte `c` (gemerkt für zwei Spalten) — oder null. */
  harmonie(bytes, c) {
    if (!bytes || c < 0 || c >= this.C) return null;
    // Ein Treffer rückt den nächsten Platz auf den anderen: Die zuletzt gefragte Spalte wird nie als nächste überschrieben.
    for (let i = 0; i < this.harm.length; i += 1) {
      if (this.harm[i].c === c) { this.harmNaechster = (i + 1) % this.harm.length; return this.harm[i].feld; }
    }
    const h = this.harm[this.harmNaechster];
    this.harmNaechster = (this.harmNaechster + 1) % this.harm.length;
    if (!this.rechne(bytes, c, h.feld)) { h.c = -1; return null; }
    h.c = c;
    return h.feld;
  }

  /** Rechnet die Werte einer Spalte nach `werte` (und auf Wunsch die harmonischen Zeilen nach `zeilen`). */
  rechne(bytes, c, zeilen) {
    const basis = c * ZEILEN;
    if (!(bytes[basis] > 0)) return false;
    const { bass: zb, hoehen: zh } = this.grenzen;
    // Bass: Median über die Zeit der Bandleistung.
    const e = this.bassBei(bytes, c);
    const rb = (MEDIAN_ZEIT_BASS - 1) / 2;
    let n = 0;
    for (let d = -rb; d <= rb; d += 1) {
      const cc = c + d;
      if (cc < 0 || cc >= this.C) continue;
      const v = this.bassBei(bytes, cc);
      if (v >= 0) this.bassFeld[n++] = v;
    }
    if (n < MINDEST_FENSTER) return false;
    const stehend = Math.min(e, medianZahl(this.bassFeld, n));
    // Mitte: die Nachbarspalten des Zeitfensters, die geladen sind.
    const rz = (MEDIAN_ZEIT - 1) / 2;
    let k = 0;
    for (let d = -rz; d <= rz; d += 1) {
      const cc = c + d;
      if (cc >= 0 && cc < this.C && bytes[cc * ZEILEN] > 0) this.nachbarn[k++] = cc * ZEILEN;
    }
    if (k < MINDEST_FENSTER) return false;
    const rf = (MEDIAN_FREQUENZ - 1) / 2;
    let mel = 0;
    let beat = 0;
    let schwer = 0;
    let gewicht = 0;
    for (let z = zb; z < zh; z += 1) {
      for (let i = 0; i < k; i += 1) this.zeitFeld[i] = bytes[this.nachbarn[i] + z];
      const H = medianBetrag(this.zeitFeld, k);
      let m = 0;
      const von = Math.max(0, z - rf);
      const bis = Math.min(ZEILEN - 1, z + rf);
      for (let zz = von; zz <= bis; zz += 1) this.freqFeld[m++] = bytes[basis + zz];
      const P = medianBetrag(this.freqFeld, m);
      const p = LEISTUNG[bytes[basis + z]];
      const mh = harmonischeMaske(H, P);
      mel += p * mh;
      const pp = p * (1 - mh);
      beat += pp;
      schwer += pp * z;
      gewicht += pp;
      if (zeilen) zeilen[z - zb] = p * mh;
    }
    let hoch = 0;
    for (let z = zh; z < ZEILEN; z += 1) hoch += LEISTUNG[bytes[basis + z]];
    const o = c * WERTE;
    const v = this.werte;
    v[o + W.BASS] = e;
    v[o + W.STEHEND] = stehend;
    v[o + W.KICK] = e - stehend;
    v[o + W.BEAT] = beat / this.nm;
    v[o + W.MELODIE] = mel / this.nm;
    v[o + W.HOEHEN] = hoch / this.nh;
    v[o + W.BEAT_ZEILE] = gewicht > 0 ? schwer / gewicht : (zb + zh) / 2;
    v[o + W.GESAMT] = (e * this.nb + beat + mel + hoch) / ZEILEN;
    return true;
  }
}

// ── Der Zustand je Bild ───────────────────────────────────────────────────────────────────────────────────────────

function leerePlaetze(n) {
  // `radius`, `phase` und `dreh` braucht nur ein Ton: wo er steht, auf welchem Arm, und die Drehung bei seiner Geburt.
  return Array.from({ length: n }, () => ({ t0: -1e9, staerke: 0, leben: 0, zeile: 0, radius: 0, phase: 0, dreh: 0 }));
}

/** Ein leerer Zustand: nichts gehört, nichts sichtbar; der erste Wert am Kopf gilt sofort (wie nach einem Sprung). */
export function neueGalaxie() {
  return {
    letzteMs: 0,
    zeit: 0,
    kopfS: Number.NaN,
    spalte: -1,
    daten: false,
    laeuft: false,
    roh: new Float64Array(HUELLEN),
    env: new Float64Array(HUELLEN),
    bahnRoh: new Float64Array(BAHN_FELDER),
    bahnEnv: new Float64Array(BAHN_FELDER),
    hochRoh: new Float64Array(HOCH_FELDER),
    hochEnv: new Float64Array(HOCH_FELDER),
    bahn: new Float32Array(BAHN_FELDER),
    hoch: new Float32Array(HOCH_FELDER),
    pegel: new Float32Array(4),
    pegelKern: 0,
    kernWeite: 0,
    sicht: new Float32Array(4),
    anteil: new Float32Array(4),
    db: new Float32Array(4),
    beatZeile: 0,
    aktiv: 0,
    dreh: 0,
    drehRate: 0,
    ringe: leerePlaetze(PLAETZE.ringe),
    funken: leerePlaetze(PLAETZE.funken),
    glitzer: leerePlaetze(PLAETZE.glitzer),
    toene: leerePlaetze(PLAETZE.toene),
    naechster: { ringe: 0, funken: 0, glitzer: 0, toene: 0 },
    letzter: { kick: -1e9, beat: -1e9, glitzer: -1e9 },
    /** Der letzte Kick in der Uhr des Zustands (Wandzeit): Daran misst sich, ob der nächste neu ist. */
    letzterKickWand: -1e9,
    /** Je Zeile der letzte Toneinsatz (Dateisekunden; nach einem Sprung vergessen), der Arm der nächsten Einsatzspalte. */
    tonZuletzt: new Float64Array(ZEILEN).fill(-1e9),
    tonArm: 0,
    tonZeilen: new Int32Array(TON.jeSpalte),
    tonBytes: new Uint8Array(TON.jeSpalte),
    zaehler: { kick: 0, ringe: 0, beat: 0, glitzer: 0, toene: 0, sprung: 0 },
    blitz: { t0: -1e9, staerke: 0 },
    kommt: [null, null, null, null],
    vorschauGanz: true,
    vorschauSchwelle: new Float64Array(4),
    vorschauSumme: new Float64Array(4 * (VORSCHAU.platz + 1)),
    vorschauTreffer: new Int32Array(4 * (VORSCHAU.platz + 1)),
    dbRoh: new Float32Array(4),
    ruht: true,
    frisch: true,
    anzeigeZeit: -1e9,
    anzeige: { anteil: ['', '', '', ''], kommt: ['', '', '', ''] },
  };
}

/** Die Spaltenlage einer Dateisekunde: Spalte `c` und Gewicht `w` zur nächsten (wie `pegelBei`). */
function spaltenLage(kopfS, rate, C) {
  const l = (kopfS * rate - MITTE0) / SPALTE_FRAMES;
  let c = Math.floor(l);
  let w = l - c;
  if (c < 0) { c = 0; w = 0; }
  if (c >= C - 1) { c = C - 1; w = 0; }
  return { c, w };
}

/**
 * Liest den Klang am Kopf: die sechs Werte und die feinen Zeilen von Bahnen und Rand, zwischen zwei Spalten gemischt.
 * `false`, wenn beide fehlen.
 */
function kopfLesen(z, r, bytes, kopf) {
  const { c, w } = spaltenLage(kopf, r.rate, r.C);
  const c2 = Math.min(c + 1, r.C - 1);
  const oa = r.spalte(bytes, c);
  const ob = w > 0 && c2 !== c ? r.spalte(bytes, c2) : oa;
  if (oa < 0 && ob < 0) return false;
  let wa = 1 - w;
  let wb = w;
  if (oa < 0) { wa = 0; wb = 1; } else if (ob < 0) { wa = 1; wb = 0; }
  const v = r.werte;
  for (let i = 0; i < HUELLEN; i += 1) z.roh[i] = (oa >= 0 ? wa * v[oa + i] : 0) + (ob >= 0 ? wb * v[ob + i] : 0);
  z.beatZeile = (oa >= 0 ? wa * v[oa + W.BEAT_ZEILE] : 0) + (ob >= 0 ? wb * v[ob + W.BEAT_ZEILE] : 0);
  z.spalte = c;
  // Die Bahnen: harmonische Leistung je Zeile der Mitte, auf `BAHN_FELDER` gleich breite Felder gemischt.
  const ha = oa >= 0 ? r.harmonie(bytes, c) : null;
  const hb = ob >= 0 && c2 !== c ? r.harmonie(bytes, c2) : ha;
  const nm = r.nm;
  for (let k = 0; k < BAHN_FELDER; k += 1) {
    const zz = ((k + 0.5) / BAHN_FELDER) * nm - 0.5;
    const z0 = klemme(Math.floor(zz), 0, nm - 1);
    const z1 = Math.min(nm - 1, z0 + 1);
    const t = klemme(zz - z0, 0, 1);
    const a = ha ? ha[z0] * (1 - t) + ha[z1] * t : null;
    const b = hb ? hb[z0] * (1 - t) + hb[z1] * t : null;
    z.bahnRoh[k] = a !== null && b !== null ? wa * a + wb * b : (a ?? b ?? 0);
  }
  // Der Rand: rohe Leistung je Zeile über 4 kHz, auf `HOCH_FELDER` Felder.
  const zh = r.grenzen.hoehen;
  const nh = r.nh;
  const ba = oa >= 0 ? c * ZEILEN : -1;
  const bb = ob >= 0 ? c2 * ZEILEN : -1;
  for (let k = 0; k < HOCH_FELDER; k += 1) {
    const zz = zh + ((k + 0.5) / HOCH_FELDER) * nh - 0.5;
    const z0 = klemme(Math.floor(zz), zh, ZEILEN - 1);
    const z1 = Math.min(ZEILEN - 1, z0 + 1);
    const t = klemme(zz - z0, 0, 1);
    const pa = ba >= 0 ? LEISTUNG[bytes[ba + z0]] * (1 - t) + LEISTUNG[bytes[ba + z1]] * t : 0;
    const pb = bb >= 0 ? LEISTUNG[bytes[bb + z0]] * (1 - t) + LEISTUNG[bytes[bb + z1]] * t : 0;
    z.hochRoh[k] = (ba >= 0 ? wa * pa : 0) + (bb >= 0 ? wb * pb : 0);
  }
  return true;
}

/** Ein Ereignis in den nächsten Platz (der älteste wird ersetzt). */
export function setze(plaetze, naechster, art, t0, staerke, leben, zeile = 0) {
  const i = naechster[art];
  plaetze[i].t0 = t0;
  plaetze[i].staerke = staerke;
  plaetze[i].leben = leben;
  plaetze[i].zeile = zeile;
  naechster[art] = (i + 1) % plaetze.length;
}

/**
 * Ist eine Spalte ein Kick? Alles in dB (Leistungsmittel der Zeilen): `bass` die Spalte, `vor` und `vor2` die zwei davor,
 * `stehend` ihr stehender Bass, `beat`, `beatVor`, `beatVor2` der perkussive Anteil der Mitte. Ein Kick steigt um
 * `anstiegDb` über die leisere der zwei Spalten davor (ein Schlag verteilt sich oft auf zwei) und um die Hälfte über die
 * direkt davor (sonst wäre die zweite Spalte eines Tons ein neuer Schlag).
 */
export function kickUrteil({ bass, vor, vor2, stehend, beat, beatVor, beatVor2 }) {
  const k = EINSATZ.kick;
  const tief = Number.isFinite(vor2) ? Math.min(vor, vor2) : vor;
  if (!(bass - tief >= k.anstiegDb && bass - vor >= k.anstiegDb / 2 && bass >= k.mindestDb)) return false;
  const ueber = bass - stehend;
  if (ueber >= k.ueberStehendDb) return true;
  if (ueber < k.knappDb) return false;
  const klick = beat - (Number.isFinite(beatVor2) ? Math.min(beatVor, beatVor2) : beatVor);
  return klick >= k.klickDb;
}

/** Wie lange ein Ring nach außen läuft: ein Schlag beim klingenden Tempo, geklemmt. */
export function ringLeben(bpm) {
  return Number.isFinite(bpm) && bpm > 0 ? klemme(60 / bpm, LEBEN.ringMin, LEBEN.ringMax) : LEBEN.ringOhneTempo;
}

/**
 * Ein Kick der Stärke `staerke` schlägt bei `t0` (Uhr des Zustands) ein. Gewohntes leise, Neues groß: Der Kern leuchtet bei
 * jedem auf, die Stoßwelle läuft nur, wenn er nach einer Pause neu einsetzt.
 */
export function zuendeKick(z, t0, staerke, bpm) {
  const neu = t0 - z.letzterKickWand >= kickNeuNachS(bpm);
  if (neu) {
    setze(z.ringe, z.naechster, 'ringe', t0, staerke, ringLeben(bpm));
    z.zaehler.ringe += 1;
  }
  z.blitz.t0 = t0;
  z.blitz.staerke = neu ? staerke : staerke * KICK_NEU.blitzGewohnt;
  z.letzterKickWand = t0;
  z.zaehler.kick += 1;
}

/** Bytes je dB der Zellen (−96 … 0 dB über 0 … 255). */
const BYTE_JE_DB = 255 / 96;

/**
 * Die Töne, die in Spalte `c` einsetzen: Zeilen der Mitte, die
 * (1) eine Spitze sind — mindestens so hoch wie die zwei Zeilen darunter, höher als die zwei darüber (ein Plateau der
 *     Bass-Terrassen trägt so genau einen Einsatz, an seinem oberen Ende) —,
 * (2) um `TON.anstiegDb` über der lautesten der drei Zeilen um sie in den Spalten `c − 6` bis `c − 2` liegen (ein
 *     gehaltener Ton und ein Vibrato um eine Zeile setzen nicht neu ein, ein Tal bis vier Spalten — das Pumpen eines
 *     Sidechains — auch nicht; die Spalte direkt davor zählt nicht: Setzt ein Ton mit einem Kick ein, verdeckt dessen
 *     breiter Klick die Spitze, und eine Spalte später ist er dann noch ein Anstieg),
 * (3) um `TON.spitzeDb` über dem Median ihrer ±8 Nachbarzeilen derselben Spalte liegen (ein Ton ist schmal, ein Schlag
 *     breit: Clap und Klick heben die ganze Gegend und bilden keine Spitze) und
 * (4) mindestens `TON.mindestDb` laut und höchstens `TON.unterDb` unter der stärksten Zeile der Mitte sind.
 * Gerechnet auf den Bytes (der Median ist monoton). Schreibt bis zu `TON.jeSpalte` Zeilen nach `zeilen` und ihre Bytes
 * nach `werte`, die stärksten zuerst, und gibt ihre Zahl zurück — 0, wenn die Spalte oder eine der zwei davor fehlt
 * (eine fehlende weiter zurück zählt als still).
 */
export function tonSpitzen(r, bytes, c, zeilen, werte) {
  if (!bytes || !(c >= 2 && c < r.C) || bytes.length < r.C * ZEILEN) return 0;
  const basis = c * ZEILEN;
  if (!(bytes[basis] > 0) || !(bytes[basis - ZEILEN] > 0) || !(bytes[basis - 2 * ZEILEN] > 0)) return 0;
  const vorVon = Math.max(0, c - TON.rueckblick) * ZEILEN;
  const vorBis = basis - 2 * ZEILEN;
  const { bass: zb, hoehen: zh } = r.grenzen;
  let staerkste = 0;
  for (let zz = zb; zz < zh; zz += 1) if (bytes[basis + zz] > staerkste) staerkste = bytes[basis + zz];
  const unten = Math.max(((TON.mindestDb + 96) / 96) * 255, staerkste - TON.unterDb * BYTE_JE_DB);
  const rf = (MEDIAN_FREQUENZ - 1) / 2;
  let n = 0;
  for (let zz = zb; zz < zh; zz += 1) {
    const b = bytes[basis + zz];
    if (b < unten) continue;
    if ((zz - 1 >= zb && bytes[basis + zz - 1] > b) || (zz - 2 >= zb && bytes[basis + zz - 2] > b)) continue;
    if ((zz + 1 < zh && bytes[basis + zz + 1] >= b) || (zz + 2 < zh && bytes[basis + zz + 2] >= b)) continue;
    let davor = 0;
    for (let vb = vorVon; vb <= vorBis; vb += ZEILEN) {
      davor = Math.max(davor, bytes[vb + zz - 1], bytes[vb + zz], bytes[vb + zz + 1]);
    }
    if (b - davor < TON.anstiegDb * BYTE_JE_DB) continue;
    let m = 0;
    for (let zv = Math.max(0, zz - rf); zv <= Math.min(ZEILEN - 1, zz + rf); zv += 1) r.tonFeld[m++] = bytes[basis + zv];
    if (b - medianZahl(r.tonFeld, m) < TON.spitzeDb * BYTE_JE_DB) continue;
    // Einsortieren, die stärksten zuerst; ist die Liste voll, verdrängt nur ein stärkerer den schwächsten.
    if (n < TON.jeSpalte) n += 1;
    else if (b <= werte[n - 1]) continue;
    let pos = n - 1;
    while (pos > 0 && werte[pos - 1] < b) { zeilen[pos] = zeilen[pos - 1]; werte[pos] = werte[pos - 1]; pos -= 1; }
    zeilen[pos] = zz;
    werte[pos] = b;
  }
  return n;
}

/**
 * Die Töne einer Spalte als Sterne: je Zeile mit Sperre (auch für die Nachbarzeilen), auf dem Arm dieser Spalte, mit der
 * Drehung bei der Geburt (der Zeichner dreht den Stern von dort mit der Scheibe weiter).
 */
function toneinsaetze(z, r, bytes, c, t0, tOn) {
  const n = tonSpitzen(r, bytes, c, z.tonZeilen, z.tonBytes);
  let gesetzt = 0;
  for (let i = 0; i < n; i += 1) {
    const zz = z.tonZeilen[i];
    const zuletzt = Math.max(z.tonZuletzt[zz], zz > 0 ? z.tonZuletzt[zz - 1] : -1e9, zz + 1 < ZEILEN ? z.tonZuletzt[zz + 1] : -1e9);
    if (tOn - zuletzt < TON.sperreS) continue;
    z.tonZuletzt[zz] = tOn;
    const db = (z.tonBytes[i] / 255) * 96 - 96 + r.neigungZeileDb[zz];
    const nr = z.zaehler.toene;
    const p = z.toene[z.naechster.toene];
    p.t0 = t0;
    p.staerke = klemme((db - TON.leiseDb) / (TON.vollDb - TON.leiseDb), 0.15, 1);
    p.leben = TON.leben;
    p.zeile = zz;
    // Der Ort: auf dem Radius der Zeile, ein Hauch daneben, damit zwei gleiche Töne nicht genau aufeinander liegen.
    p.radius = radiusFuerZeile(zz, r.grenzen) + 0.008 * (zufall(nr, 78) - 0.5);
    p.phase = z.tonArm * Math.PI + 0.24 * (zufall(nr, 77) - 0.5);
    p.dreh = z.dreh;
    z.naechster.toene = (z.naechster.toene + 1) % z.toene.length;
    z.zaehler.toene += 1;
    gesetzt += 1;
  }
  if (gesetzt > 0) z.tonArm ^= 1;
}

/**
 * Die Einsätze der Spalten, deren Mitte zur Vorgängerin der Kopf in diesem Bild überquert hat (höchstens 16): ein Kick
 * wird ein Ring, ein perkussiver Anstieg der Mitte ein Funkenbündel, ein Anstieg der Höhen ein Glitzern.
 */
function einsaetze(z, r, bytes, vor, kopf, dtS, bpm) {
  const v = (kopf - vor) / dtS;
  if (!(v > 0.05)) return;
  const rate = r.rate;
  const c0 = Math.floor((vor * rate + 256) / SPALTE_FRAMES) + 1;
  const c1 = Math.floor((kopf * rate + 256) / SPALTE_FRAMES);
  const bis = Math.min(r.C - 1, c1, c0 + 15);
  const wv = r.werte;
  for (let c = Math.max(1, c0); c <= bis; c += 1) {
    const a = r.spalte(bytes, c - 1);
    const b = r.spalte(bytes, c);
    if (a < 0 || b < 0) continue;
    const a2 = c >= 2 ? r.spalte(bytes, c - 2) : -1;
    const tOn = (SPALTE_FRAMES * c - 256) / rate;
    const t0 = z.zeit - Math.max(0, (kopf - tOn) / v);
    const k = EINSATZ.kick;
    const kickDb = leistungDb(wv[b + W.BASS]);
    const tiefDb = a2 >= 0 ? Math.min(leistungDb(wv[a + W.BASS]), leistungDb(wv[a2 + W.BASS])) : leistungDb(wv[a + W.BASS]);
    const kick = kickUrteil({
      bass: kickDb, vor: leistungDb(wv[a + W.BASS]), vor2: a2 >= 0 ? leistungDb(wv[a2 + W.BASS]) : Number.NaN,
      stehend: leistungDb(wv[b + W.STEHEND]), beat: leistungDb(wv[b + W.BEAT]), beatVor: leistungDb(wv[a + W.BEAT]),
      beatVor2: a2 >= 0 ? leistungDb(wv[a2 + W.BEAT]) : Number.NaN,
    });
    if (kick && tOn - z.letzter.kick >= k.sperreS) {
      zuendeKick(z, t0, klemme((kickDb - tiefDb - 3) / 12, 0.25, 1), bpm);
      z.letzter.kick = tOn;
    }
    const f = EINSATZ.beat;
    const beatDb = leistungDb(wv[b + W.BEAT]);
    if (beatDb - leistungDb(wv[a + W.BEAT]) >= f.anstiegDb && beatDb >= f.mindestDb && tOn - z.letzter.beat >= f.sperreS) {
      const staerke = klemme((beatDb - leistungDb(wv[a + W.BEAT]) - 2) / 12, 0.25, 1);
      setze(z.funken, z.naechster, 'funken', t0, staerke, LEBEN.funke, wv[b + W.BEAT_ZEILE]);
      z.letzter.beat = tOn;
      z.zaehler.beat += 1;
    }
    const g = EINSATZ.glitzer;
    const hochDb = leistungDb(wv[b + W.HOEHEN]);
    if (hochDb - leistungDb(wv[a + W.HOEHEN]) >= g.anstiegDb && hochDb >= g.mindestDb && tOn - z.letzter.glitzer >= g.sperreS) {
      const staerke = klemme((hochDb - leistungDb(wv[a + W.HOEHEN]) - 2) / 10, 0.25, 1);
      setze(z.glitzer, z.naechster, 'glitzer', t0, staerke, LEBEN.glitzer);
      z.letzter.glitzer = tOn;
      z.zaehler.glitzer += 1;
    }
    toneinsaetze(z, r, bytes, c, t0, tOn);
  }
}

/**
 * Was kommt (`VORSCHAU`): Die Werte der Spalten vom Takt vor dem Kopf bis einen Takt hinter den Horizont werden
 * gesammelt (neue Spalten kosten Rechenzeit, je Bild höchstens `budget` — dann ist `vorschauGanz` falsch, und das nächste
 * Bild macht weiter) und zu Präfixsummen je Ebene. Gerechnet wird nur auf geladenen Spalten: Fehlt eine, endet die
 * Sammlung dort, und dahinter wird nichts behauptet; fehlt der Takt vor dem Kopf, gibt es keine Vorschau.
 */
function vorschau(z, r, bytes, kopf, raster, schleife = null) {
  const takt = raster && raster.intervalS > 0 && raster.beatsPerBar >= 1 ? raster.beatsPerBar * raster.intervalS : null;
  const horizontS = takt ? VORSCHAU.takte * takt : VORSCHAU.ohneRasterS;
  const F = klemme(Math.round(((takt ?? VORSCHAU.fensterOhneRasterS) * r.rate) / SPALTE_FRAMES), VORSCHAU.fensterMin, VORSCHAU.fensterMax);
  const cKopf = spaltenLage(kopf, r.rate, r.C).c;
  const von = Math.max(0, cKopf - F + 1);
  // In einer aktiven Schleife kommt nichts hinter ihrem Ende: Der Horizont endet an der Spalte vor `bis` (ein Drop hinter
  // einem Loop von einem Takt würde sonst angesagt und angeleuchtet, obwohl er nie kommt).
  const imLoop = schleife && Number.isFinite(schleife.von) && Number.isFinite(schleife.bis) && kopf >= schleife.von && kopf < schleife.bis;
  const loopEnde = imLoop ? spaltenLage(schleife.bis, r.rate, r.C).c - 1 : Infinity;
  const ende = Math.min(r.C - 1, spaltenLage(kopf + horizontS, r.rate, r.C).c, loopEnde);
  const bis = Math.min(r.C - 1, ende + F - 1, von + VORSCHAU.platz - 1);
  const schwelle = z.vorschauSchwelle;
  const summe = z.vorschauSumme;
  const treffer = z.vorschauTreffer;
  for (let e = 0; e < 4; e += 1) {
    schwelle[e] = dbLeistung(VORSCHAU.schwelleDb[e]) / r.gewichtEbene[e];
    summe[e] = 0;
    treffer[e] = 0;
  }
  // Präfixsummen: Platz i + 1 hält die Summe bis Spalte von + i.
  let budget = VORSCHAU.budget;
  let ganz = true;
  let letzte = von - 1;
  const wv = r.werte;
  for (let c = von; c <= bis; c += 1) {
    if (!r.bekannt(c)) {
      if (budget <= 0) { ganz = false; break; }
      budget -= 1;
    }
    const o = r.spalte(bytes, c);
    if (o < 0) break;
    const i = c - von;
    for (let e = 0; e < 4; e += 1) {
      const w = wv[o + EBENE_WERT[e]];
      summe[4 * (i + 1) + e] = summe[4 * i + e] + w;
      treffer[4 * (i + 1) + e] = treffer[4 * i + e] + (w >= schwelle[e] ? 1 : 0);
    }
    letzte = c;
  }
  z.vorschauGanz = ganz;
  if (letzte < cKopf) { z.kommt.fill(null); return; }
  const mittel = (e, a, b) => (summe[4 * (b - von + 1) + e] - summe[4 * (a - von) + e]) / (b - a + 1);
  const zahl = (e, a, b) => treffer[4 * (b - von + 1) + e] - treffer[4 * (a - von) + e];
  for (let e = 0; e < 4; e += 1) {
    z.kommt[e] = null;
    const noetig = Math.max(schwelle[e], mittel(e, von, cKopf) * dbLeistung(VORSCHAU.anstiegDb));
    for (let c = cKopf + 1; c <= ende && c + F - 1 <= letzte; c += 1) {
      if (wv[c * WERTE + EBENE_WERT[e]] < schwelle[e]) continue;
      if (mittel(e, c, c + F - 1) >= noetig && zahl(e, c, c + F - 1) >= VORSCHAU.treffer) {
        const inS = Math.max(0, (mitteFrame(c, 0) - SPALTE_FRAMES / 2) / r.rate - kopf);
        z.kommt[e] = { inS, takte: takt ? inS / takt : null };
        break;
      }
    }
  }
}

/** Ob noch ein Ring, Funke, Glitzern, Ton oder Blitz leuchtet. */
export function ereignisLeuchtet(z) {
  for (const p of z.ringe) if (p.staerke > 0 && z.zeit - p.t0 < p.leben) return true;
  for (const p of z.funken) if (p.staerke > 0 && z.zeit - p.t0 < p.leben) return true;
  for (const p of z.glitzer) if (p.staerke > 0 && z.zeit - p.t0 < p.leben) return true;
  for (const p of z.toene) if (p.staerke > 0 && z.zeit - p.t0 < p.leben) return true;
  return z.blitz.staerke > 0 && z.zeit - z.blitz.t0 < 4 * LEBEN.blitz;
}

/**
 * Aus dem gemessenen Klang wird, was der Zeichner zeigt: Hüllkurven (`roh`, `bahnRoh`, `hochRoh` nach `env`, `bahnEnv`,
 * `hochEnv`), Einblenden und Ausdriften, die Drehung, Pegel, Leuchtkraft und Anteile. Das Deck füllt die rohen Werte aus dem
 * Spektrogramm seiner Datei, die Bühne des Studios aus dem Live-Abgriff; ab hier gibt es nur einen Weg.
 *
 * @param {ReturnType<typeof neueGalaxie>} z `z.laeuft` und die rohen Werte gelten für dieses Bild
 * @param {{dt: number, da: boolean, sprung: boolean, spielt: boolean, bpm?: number, ruhig?: boolean, bodenDb: number,
 * rechner: Ebenenrechner|null}} e `rechner` nennt Grenzen und Neigung der Zeilen
 */
export function huelleUndAnzeige(z, { dt, da, sprung, spielt, bpm, ruhig, bodenDb, rechner }) {
  // Hüllkurven: sofort hinauf, mit ihrer Zeitkonstante hinab; nach einem Sprung gilt der neue Wert sofort. Steht das Deck,
  // bleiben sie stehen (das Ausdriften macht `aktiv`); fehlen die Daten, fallen sie.
  if (z.laeuft) {
    for (let i = 0; i < HUELLEN; i += 1) {
      const x = da ? z.roh[i] : 0;
      z.env[i] = sprung ? x : Math.max(x, z.env[i] * Math.exp((-2 * dt) / ABKLINGEN_S[i]));
    }
    const fall = Math.exp((-2 * dt) / ABKLINGEN_S[W.MELODIE]);
    const fallHoch = Math.exp((-2 * dt) / ABKLINGEN_S[W.HOEHEN]);
    for (let k = 0; k < BAHN_FELDER; k += 1) {
      const x = da ? z.bahnRoh[k] : 0;
      z.bahnEnv[k] = sprung ? x : Math.max(x, z.bahnEnv[k] * fall);
    }
    for (let k = 0; k < HOCH_FELDER; k += 1) {
      const x = da ? z.hochRoh[k] : 0;
      z.hochEnv[k] = sprung ? x : Math.max(x, z.hochEnv[k] * fallHoch);
    }
  }
  if (spielt) z.aktiv = Math.min(1, z.aktiv + dt / EINBLENDEN_S);
  else {
    z.aktiv *= Math.exp(-dt / AUSDRIFTEN_S);
    if (z.aktiv < RUHE) z.aktiv = 0;
  }
  // Die Drehung: eine Umdrehung je 16 Schläge bei Radius 0,5 — sie trägt das Tempo, und sie steht, wenn das Deck steht.
  const tempo = Number.isFinite(bpm) && bpm >= 40 && bpm <= 250 ? bpm : 120;
  z.drehRate = ((2 * Math.PI * tempo) / (60 * 16)) * (ruhig ? 0.35 : 1) * z.aktiv;
  z.dreh += z.drehRate * dt;
  // Anzeige: Pegelskala in dB mit der Neigung (für die Legende), Leuchtkraft (Darstellung, für die Teilchen), Anteil.
  const ge = rechner ? rechner.gewichtEbene : EINS;
  for (let e = 0; e < 4; e += 1) {
    const roh = z.env[EBENE_WERT[e]];
    const p = roh * ge[e];
    z.pegel[e] = anzeige(p, bodenDb);
    z.db[e] = leistungDb(p);
    z.dbRoh[e] = leistungDb(roh);
    z.sicht[e] = leuchtkraft(z.pegel[e]);
  }
  // Der Kern leuchtet mit dem ganzen Bass (er pumpt mit dem Kick), seine Größe folgt dem stehenden Bass (Rumble).
  z.pegelKern = z.sicht[0];
  z.kernWeite = leuchtkraft(anzeige(z.env[W.STEHEND] * ge[0], bodenDb));
  const nb = rechner ? rechner.nb : 1;
  const nm = rechner ? rechner.nm : 1;
  const nh = rechner ? rechner.nh : 1;
  const teile = [z.env[W.BASS] * ge[0] * nb, z.env[W.BEAT] * ge[1] * nm, z.env[W.MELODIE] * ge[2] * nm, z.env[W.HOEHEN] * ge[3] * nh];
  const summe = teile[0] + teile[1] + teile[2] + teile[3];
  for (let e = 0; e < 4; e += 1) z.anteil[e] = summe > 0 ? teile[e] / summe : 0;
  for (let k = 0; k < BAHN_FELDER; k += 1) z.bahn[k] = anzeige(z.bahnEnv[k] * (rechner ? rechner.gewichtBahn[k] : 1), bodenDb);
  for (let k = 0; k < HOCH_FELDER; k += 1) z.hoch[k] = anzeige(z.hochEnv[k] * (rechner ? rechner.gewichtHoch[k] : 1), bodenDb);
}

/**
 * Ein Bild der Galaxie planen: Klang am Kopf lesen, Einsätze prüfen, Hüllkurven, Vorschau, Drehung, Anzeige. Gibt
 * zurück, ob gezeichnet werden muss — `false`, wenn die Galaxie ruht und schon geruht hat (dann schläft die Schleife).
 *
 * Läuft das Deck nicht, frieren die Hüllkurven ein, und `aktiv` driftet mit `AUSDRIFTEN_S` aus; die Drehung wird mit ihm
 * langsamer.
 *
 * @param {ReturnType<typeof neueGalaxie>} z
 * @param {{jetztMs: number, kopfS: number, laeuft: boolean, rechner: Ebenenrechner|null, bytes: Uint8Array|null,
 * bodenDb: number, bpm?: number, raster?: object|null, ruhig?: boolean, schleife?: {von: number, bis: number}|null}} e
 * @returns {boolean}
 */
export function planeGalaxie(z, { jetztMs, kopfS, laeuft, rechner, bytes, bodenDb, bpm, raster, ruhig, schleife = null }) {
  const dt = z.letzteMs > 0 && Number.isFinite(jetztMs) ? klemme((jetztMs - z.letzteMs) / 1000, 0, 0.25) : 1 / 60;
  if (Number.isFinite(jetztMs)) z.letzteMs = jetztMs;
  z.zeit += dt;
  const warRuhig = z.ruht;
  const vor = z.kopfS;
  const kopf = Number.isFinite(kopfS) ? kopfS : Number.NaN;
  z.kopfS = kopf;
  const frisch = z.frisch;
  const sprung = !(Number.isFinite(vor) && Number.isFinite(kopf)) || kopf < vor - 1e-4 || kopf - vor > SPRUNG_S || frisch;
  if (sprung && !frisch) z.zaehler.sprung += 1;
  // Nach einem Sprung gilt keine Sperrzeit mehr: Sie zählt in Dateisekunden, und ein Sprung zurück ließe den letzten
  // Einsatz in der Zukunft liegen — jeder weitere Kick fiele dann weg.
  if (sprung) { z.letzter.kick = -1e9; z.letzter.beat = -1e9; z.letzter.glitzer = -1e9; z.tonZuletzt.fill(-1e9); }
  z.frisch = false;
  if (rechner) z.rechnerGrenzen = rechner.grenzen;
  const da = Boolean(rechner && bytes && Number.isFinite(kopf)) && kopfLesen(z, rechner, bytes, kopf);
  z.daten = da;
  z.laeuft = Boolean(laeuft);
  const spielt = z.laeuft && da;
  // Nach einem Sprung im Lauf (Loop-Umlauf, Hotcue, Beatjump) zählt auch die Landestelle: Die Überquerung, die einen
  // Einsatz auslöst, liegt 6 bis 52 ms vor ihm (mitteFrame = 2048 c + 768), und ein Sprung auf den Schlag setzt den Kopf
  // hinter sie. Darum prüft das Bild dann ab einem Bild und einer Spalte vor dem Kopf — nicht im ersten Bild des Stils.
  const ab = !sprung ? vor : frisch || !rechner || !Number.isFinite(kopf) ? Number.NaN : kopf - dt - SPALTE_FRAMES / rechner.rate;
  if (spielt && dt > 0 && Number.isFinite(ab)) einsaetze(z, rechner, bytes, ab, kopf, dt, bpm);
  huelleUndAnzeige(z, { dt, da, sprung, spielt, bpm, ruhig, bodenDb, rechner });
  if (rechner && bytes && Number.isFinite(kopf) && spielt) vorschau(z, rechner, bytes, kopf, raster, schleife);
  else if (!z.laeuft || !da) z.kommt.fill(null);
  z.ruht = z.aktiv === 0 && !ereignisLeuchtet(z);
  return !(z.ruht && warRuhig);
}

// ── Farben ────────────────────────────────────────────────────────────────────────────────────────────────────────

/** `[r, g, b]` in 0 … 1 (sRGB) als `#rrggbb`. */
function hex(c) {
  return '#' + c.map((x) => Math.round(klemme(x, 0, 1) * 255).toString(16).padStart(2, '0')).join('');
}

/**
 * Die Mitte zweier Farben im OKLCh-Kreis auf dem kürzeren Bogen. Ist eine der beiden fast grau, gilt der Farbton der
 * anderen.
 */
export function mitteImFarbkreis(a, b) {
  const la = oklabAusLinear(a.map(linearAusSrgb));
  const lb = oklabAusLinear(b.map(linearAusSrgb));
  const ca = Math.hypot(la[1], la[2]);
  const cb = Math.hypot(lb[1], lb[2]);
  const ha = Math.atan2(la[2], la[1]);
  const hb = Math.atan2(lb[2], lb[1]);
  let dh = hb - ha;
  while (dh > Math.PI) dh -= 2 * Math.PI;
  while (dh <= -Math.PI) dh += 2 * Math.PI;
  const h = ca < 0.02 ? hb : cb < 0.02 ? ha : ha + dh / 2;
  const L = (la[0] + lb[0]) / 2;
  let C = Math.max(ca, cb);
  let lin = linearAusOklab([L, C * Math.cos(h), C * Math.sin(h)]);
  for (let i = 0; i < 40 && lin.some((x) => x < -1e-4 || x > 1 + 1e-4); i += 1) {
    C *= 0.95;
    lin = linearAusOklab([L, C * Math.cos(h), C * Math.sin(h)]);
  }
  return lin.map((x) => klemme(srgbAusLinear(klemme(x, 0, 1)), 0, 1));
}

/**
 * Die vier Ebenenfarben aus der Wellenpalette (`band`: tief, mitte, hoch als sRGB 0 … 1): Bass tief, Melodie mitte,
 * Höhen hoch, Beat die Mitte zwischen tief und mitte im Farbkreis (RGB: Gelb zwischen Rot und Grün; Blau-Orange: ein
 * Magenta zwischen Blau und Orange). Je Farbe linear (für die Grafikkarte) und als Text (für die Legende).
 */
export function ebenenFarben(band) {
  const tief = Array.isArray(band?.[0]) ? band[0] : [0.12, 0.37, 1];
  const mitte = Array.isArray(band?.[1]) ? band[1] : [1, 0.54, 0.12];
  const hoch = Array.isArray(band?.[2]) ? band[2] : [0.94, 0.94, 0.94];
  const beat = mitteImFarbkreis(tief, mitte);
  const srgb = { bass: tief, beat, melodie: mitte, hoehen: hoch };
  const linear = {};
  const css = {};
  for (const [name, c] of Object.entries(srgb)) {
    linear[name] = c.map(linearAusSrgb);
    css[name] = hex(c);
  }
  return { linear, css };
}

// ── Kamera ────────────────────────────────────────────────────────────────────────────────────────────────────────

/** Die Kamera in ihren Grenzen: Der Azimut läuft frei herum (die Scheibe ist rund), die Neigung bleibt über der Scheibe. */
export function klemmeGalaxieKamera({ azimutGrad, neigungGrad }) {
  let a = Number.isFinite(azimutGrad) ? azimutGrad : 0;
  a = ((((a + 180) % 360) + 360) % 360) - 180;
  return {
    azimutGrad: a,
    neigungGrad: klemme(Number.isFinite(neigungGrad) ? neigungGrad : 36, GRENZEN_GALAXIE.neigungMin, GRENZEN_GALAXIE.neigungMax),
  };
}

/** Die Prüfpunkte des Einpassens: der Weg der Ringe in 48 Richtungen, am Boden und etwas darüber, und die Wölbung. */
const PRUEFPUNKTE = (() => {
  const aus = [];
  for (let i = 0; i < 48; i += 1) {
    const w = (2 * Math.PI * i) / 48;
    for (const y of [0, 0.05]) aus.push([ZONEN.ringBis * Math.cos(w), y, ZONEN.ringBis * Math.sin(w)]);
  }
  aus.push([0, 0.12, 0], [0, -0.06, 0]);
  return aus;
})();

/**
 * Die Kamera der Galaxie: Sie blickt auf die Mitte der Scheibe aus `azimutGrad` und `neigungGrad`, der kleinste Abstand,
 * bei dem alle Prüfpunkte im Bild liegen, wird halbiert gesucht; danach rückt der Ausschnitt die Box der projizierten
 * Punkte in die Bildmitte und lässt sie waagerecht bis `randX`, senkrecht bis `randY` reichen (wie `rahme` beim Kasten:
 * Auge, Perspektive und Ebenen bleiben, nur der Ausschnitt rückt und zoomt).
 */
export function galaxieKamera({ azimutGrad, neigungGrad, breitePx, hoehePx, fovGrad = 30, randX = 0.9, randY = 0.86 }) {
  const fov = (klemme(fovGrad, 10, 90) * Math.PI) / 180;
  const aspekt = breitePx > 0 && hoehePx > 0 ? breitePx / hoehePx : 1;
  const k = klemmeGalaxieKamera({ azimutGrad, neigungGrad });
  const az = (k.azimutGrad * Math.PI) / 180;
  const ne = (k.neigungGrad * Math.PI) / 180;
  const { zurueck } = kameraBasis(az, ne);
  const ziel = [0, 0, 0];
  const bau = (d) => {
    const auge = [d * zurueck[0], d * zurueck[1], d * zurueck[2]];
    const nah = Math.max(0.02, d - 1.4);
    const fern = d + 1.4;
    const projektion = perspektive(fov, aspekt, nah, fern);
    const ansicht = blickAuf(auge, ziel, [0, 1, 0]);
    return { auge, projektion, ansicht, mvp: mat4Mal(projektion, ansicht), nah, fern };
  };
  const passt = (m) => {
    for (const p of PRUEFPUNKTE) {
      const c = wende(m, p[0], p[1], p[2]);
      if (!(c[3] > 1e-6)) return false;
      if (Math.abs(c[0] / c[3]) > randX || Math.abs(c[1] / c[3]) > randY) return false;
    }
    return true;
  };
  let lo = ZONEN.ringBis + 0.1;
  let hi = 80;
  for (let i = 0; i < 40; i += 1) {
    const m = (lo + hi) / 2;
    if (passt(bau(m).mvp)) hi = m; else lo = m;
  }
  const b = bau(hi);
  // Ausschnitt rücken: ndc' = s · (ndc − mitte), in Clipkoordinaten x' = s · x − s · mx · w (Zeilen 0 und 1).
  let x0 = Infinity;
  let x1 = -Infinity;
  let y0 = Infinity;
  let y1 = -Infinity;
  for (const p of PRUEFPUNKTE) {
    const c = wende(b.mvp, p[0], p[1], p[2]);
    x0 = Math.min(x0, c[0] / c[3]); x1 = Math.max(x1, c[0] / c[3]);
    y0 = Math.min(y0, c[1] / c[3]); y1 = Math.max(y1, c[1] / c[3]);
  }
  const mx = (x0 + x1) / 2;
  const my = (y0 + y1) / 2;
  const s = Math.min(randX / Math.max(1e-6, (x1 - x0) / 2), randY / Math.max(1e-6, (y1 - y0) / 2));
  const P = b.projektion;
  for (let spalte = 0; spalte < 4; spalte += 1) {
    const w = P[spalte * 4 + 3];
    P[spalte * 4] = s * P[spalte * 4] - s * mx * w;
    P[spalte * 4 + 1] = s * P[spalte * 4 + 1] - s * my * w;
  }
  const mvp = mat4Mal(P, b.ansicht);
  // Der halbe Durchmesser der Scheibe auf dem Schirm (CSS-Pixel): Danach richtet sich die Größe der Teilchen.
  const links = wende(mvp, -ZONEN.rand, 0, 0);
  const rechts = wende(mvp, ZONEN.rand, 0, 0);
  const scheibePx = (Math.abs(rechts[0] / rechts[3] - links[0] / links[3]) / 2) * (breitePx / 2);
  return {
    mvp, auge: b.auge, abstand: hi, nebelNah: hi - 1.1, nebelFern: hi + 1.1, azimutGrad: k.azimutGrad,
    neigungGrad: k.neigungGrad, scheibePx,
  };
}

/** Die Größe der Teilchen zur Scheibe: 1 bei 490 CSS-Pixeln Halbmesser (1536 px breit), geklemmt. */
export function teilchenMass(scheibePx) {
  return Number.isFinite(scheibePx) && scheibePx > 0 ? klemme(scheibePx / 490, 0.55, 1.4) : 1;
}

// ── Bild, Legende, Diagnose ───────────────────────────────────────────────────────────────────────────────────────

/** Die festen Felder des Bildobjekts (einmal angelegt, je Bild überschrieben). */
function felder(z) {
  if (!z.gl) {
    z.gl = {
      pegel: new Float32Array(4), lage: new Float32Array(4), ringe: new Float32Array(4 * PLAETZE.ringe),
      funken: new Float32Array(4 * PLAETZE.funken), glitzer: new Float32Array(4 * PLAETZE.glitzer),
      toene: new Float32Array(4 * PLAETZE.toene), tonPhase: new Float32Array(PLAETZE.toene),
      kommt: new Float32Array(4),
    };
  }
  return z.gl;
}

export function scheinBass(z, raster) {
  const k = z.kommt[0];
  if (!k) return { schein: 0, naehe: 0 };
  const takt = raster && raster.intervalS > 0 && raster.beatsPerBar >= 1 ? raster.beatsPerBar * raster.intervalS : null;
  const weite = takt ? VORSCHAU.scheinTakte * takt : VORSCHAU.scheinOhneRasterS;
  const x = k.inS / weite;
  if (!(x < 1)) return { schein: 0, naehe: 0 };
  return { schein: (1 - x) * (1 - x), naehe: 1 - x };
}

/** Eine sRGB-Farbe `[r, g, b]` (0 … 1) linear; ohne Farbe schwarz. */
function linear3(c) {
  return Array.isArray(c) && c.length >= 3 ? [linearAusSrgb(c[0]), linearAusSrgb(c[1]), linearAusSrgb(c[2])] : [0, 0, 0];
}

/**
 * Das Bildobjekt für welle3d-galaxie-gl.js: Kamera, Ausschnitt, Uhren, Pegel, feine Zeilen, Ereignisse (mit ihrem Alter
 * statt der Startzeit — kleine Zahlen), Vorschau und Farben (`farben` linear aus `ebenenFarben`, `grund` als sRGB wie
 * im Bildobjekt des Zeichners der Seite; `hell` für das helle Erscheinungsbild).
 */
export function galaxieBild(z, { kam, pufferPx, dprSkala, farben, grund, qStufe, ruhig, raster, hell = false }) {
  const f = felder(z);
  f.pegel[0] = z.pegelKern;
  f.pegel[1] = z.sicht[1];
  f.pegel[2] = z.sicht[2];
  f.pegel[3] = z.sicht[3];
  const blitzAlter = z.zeit - z.blitz.t0;
  f.lage[0] = z.aktiv;
  f.lage[1] = ruhig ? 1 : 0;
  f.lage[2] = z.blitz.staerke > 0 && blitzAlter >= 0 ? z.blitz.staerke * Math.exp(-blitzAlter / LEBEN.blitz) : 0;
  f.lage[3] = z.kernWeite ?? 0;
  const packe = (ziel, plaetze, mitZeile) => {
    for (let i = 0; i < plaetze.length; i += 1) {
      const p = plaetze[i];
      const alter = z.zeit - p.t0;
      const an = p.staerke > 0 && alter >= 0 && alter < p.leben;
      ziel[4 * i] = an ? alter : -1;
      ziel[4 * i + 1] = an ? p.staerke : 0;
      ziel[4 * i + 2] = p.leben;
      ziel[4 * i + 3] = mitZeile && z.rechnerGrenzen ? radiusFuerZeile(p.zeile, z.rechnerGrenzen) : 0;
    }
  };
  packe(f.ringe, z.ringe, false);
  packe(f.funken, z.funken, true);
  packe(f.glitzer, z.glitzer, false);
  // Die Töne: Alter, Stärke, Radius und die Drehung seit ihrer Geburt (in der Einheit von `dreh`); der Arm daneben.
  for (let i = 0; i < z.toene.length; i += 1) {
    const p = z.toene[i];
    const alter = z.zeit - p.t0;
    const an = p.staerke > 0 && alter >= 0 && alter < p.leben;
    f.toene[4 * i] = an ? alter : -1;
    f.toene[4 * i + 1] = an ? p.staerke : 0;
    f.toene[4 * i + 2] = an ? p.radius : 0;
    f.toene[4 * i + 3] = an ? Math.max(0, z.dreh - p.dreh) : 0;
    f.tonPhase[i] = p.phase;
  }
  const s = scheinBass(z, raster);
  f.kommt[0] = s.schein;
  f.kommt[1] = s.naehe;
  return {
    mvp: kam.mvp,
    abstand: kam.abstand,
    mass: teilchenMass(kam.scheibePx),
    // CSS-Pixel je Welteinheit (der Halbmesser der Scheibe auf dem Schirm): die Größe der Nebel und des Staubs.
    weltPx: Number.isFinite(kam.scheibePx) && kam.scheibePx > 0 ? kam.scheibePx : 0,
    pufferPx,
    dprSkala,
    zeit: z.zeit % 4096,
    dreh: z.dreh,
    pegel: f.pegel,
    lage: f.lage,
    bahn: z.bahn,
    hoch: z.hoch,
    ringe: f.ringe,
    funken: f.funken,
    glitzer: f.glitzer,
    toene: f.toene,
    tonPhase: f.tonPhase,
    kommt: f.kommt,
    anteil: TEILCHEN_ANTEIL[klemme(Math.floor(qStufe) || 0, 0, TEILCHEN_ANTEIL.length - 1)],
    kontrast: KONTRAST,
    farben,
    grund: linear3(grund),
    grundSrgb: Array.isArray(grund) && grund.length >= 3 ? grund : [0, 0, 0],
    hell: Boolean(hell),
  };
}

/** „in 2 Takten“ (gerundet), „gleich“ unter einem Dreiviertel-Takt, ohne Raster „in 3 s“. */
export function kommtText(k) {
  if (!k) return '';
  if (Number.isFinite(k.takte)) {
    if (k.takte < 0.75) return 'gleich';
    const n = Math.max(1, Math.round(k.takte));
    return n === 1 ? 'in 1 Takt' : `in ${n} Takten`;
  }
  return `in ${Math.max(1, Math.round(k.inS))} s`;
}

/**
 * Was die Legende zeigt: je Ebene Name, Farbe, wo sie in der Galaxie leuchtet (`ort`), Pegel (ehrlich), Anteil und was
 * kommt — Zahlen und Sätze nur viermal je Sekunde neu, die Balken in jedem Bild. Dazu, wenn das Deck steht, ein Satz.
 */
export function galaxieLegende(z, { css, mitTrack }) {
  if (z.zeit - z.anzeigeZeit >= 0.25 || z.anzeigeZeit > z.zeit) {
    z.anzeigeZeit = z.zeit;
    for (let e = 0; e < 4; e += 1) {
      z.anzeige.anteil[e] = z.daten && z.laeuft && z.aktiv > 0.05 ? `${Math.round(100 * z.anteil[e])} %` : '';
      z.anzeige.kommt[e] = z.laeuft ? kommtText(z.kommt[e]) : '';
    }
  }
  const zeilen = EBENEN.map((name, e) => ({
    name: EBENEN_NAMEN[name],
    ort: EBENEN_ORTE[name],
    farbe: css[name],
    pegel: z.pegel[e] * z.aktiv,
    anteil: z.anzeige.anteil[e],
    kommt: z.anzeige.kommt[e],
    kick: e === 0 ? (z.blitz.staerke > 0 ? z.blitz.staerke * Math.exp(-Math.max(0, z.zeit - z.blitz.t0) / LEBEN.blitz) : 0) * z.aktiv : 0,
  }));
  let satz = '';
  if (mitTrack && !z.laeuft) satz = 'Deck steht';
  return { zeilen, satz };
}

/** Die Diagnosefelder der Galaxie (Namen ohne `data-galaxie-`): Pegel in dB, Anteile, Zähler, Vorschau, Ruhe. */
export function galaxieDiagnose(z) {
  const zahl = (x, n) => (Number.isFinite(x) ? x.toFixed(n) : '');
  return {
    pegel: EBENEN.map((_, e) => zahl(z.db[e], 1)).join(','),
    roh: EBENEN.map((_, e) => zahl(z.dbRoh[e], 1)).join(','),
    anteil: EBENEN.map((_, e) => zahl(z.anteil[e], 3)).join(','),
    kicks: String(z.zaehler.kick),
    ringe: String(z.zaehler.ringe),
    toene: String(z.zaehler.toene),
    funken: String(z.zaehler.beat),
    glitzer: String(z.zaehler.glitzer),
    spruenge: String(z.zaehler.sprung),
    kommt: EBENEN.map((name, e) => (z.kommt[e] ? `${name}:${zahl(z.kommt[e].inS, 2)}` : '')).filter(Boolean).join(','),
    daten: z.daten ? '1' : '0',
    aktiv: zahl(z.aktiv, 3),
    ruht: z.ruht ? '1' : '0',
  };
}
