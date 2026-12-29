// Der Stil „Landschaft“ der 3D-Ansicht eines Decks: eine zusammenhängende, weiche Fläche statt Lamellen, der Ausschlag
// am Kopf und der Farbverlauf. Reine Rechnung ohne DOM, ohne Zeitgeber.
import { SPALTE_FRAMES, ZEILEN, spaltenJeStufe } from './welle3d-daten.js';

/**
 * Abklingzeit der Fläche (Zeitkonstante in der Amplitude).
 */
export const TAU_S = 0.12;
/** Breite der Frequenzglättung (Gauß-Sigma in Zeilen; 128 Zeilen sind rund zehn Oktaven). */
export const SIGMA_ZEILEN = 4;
/** Breite der Zeitglättung (Gauß-Sigma in Sekunden): 0,05 s, damit das Tal zwischen zwei Kicks bleibt. */
export const SIGMA_ZEIT_S = 0.05;
/** Abklingzeit des Ausschlags am Kopf: kürzer als die der Fläche, damit er im Takt pumpt. */
export const AUSSCHLAG_TAU_S = 0.08;
/** So weit schaut das Mittel zurück, gegen das der Ausschlag zählt (eine halbe Sekunde: gut ein Schlag). */
export const AUSSCHLAG_MITTEL_S = 0.5;
/** Stützstellen des Ausschlags über die 128 Zeilen (Stütze i in der Mitte der Zeilen 4 i … 4 i + 3). */
export const AUSSCHLAG_STUETZEN = 32;
/** Breite der Frequenzglättung des Ausschlags (Sigma in Zeilen). */
const AUSSCHLAG_SIGMA_ZEILEN = 3;
/** Stützstellen des Farbverlaufs über die Tiefe (Stütze s bei Zeile 4 s). */
export const VERLAUF_STUETZEN = 33;
/** Halbe Breite eines Farbübergangs in Zeilen (rund eine Oktave). */
const UEBERGANG_ZEILEN = 12;

/** dB je Neper·2: das Abklingen in dB je Zeitkonstante (`20 / ln 10`). */
const DB_JE_TAU = 20 / Math.LN10;
/** Bytes je dB in der Abbildung der Engine (−96 dB = 0, 0 dB = 255). */
const BYTE_JE_DB = 255 / 96;

/** Amplitude (linear, 1 = 0 dBFS) eines Bytes; Byte 0 („fehlt“) ist 0. */
const AMP = (() => {
  const t = new Float64Array(256);
  for (let b = 1; b < 256; b++) t[b] = 10 ** ((b / BYTE_JE_DB - 96) / 20);
  return t;
})();

/** Das Byte einer Amplitude, ungerundet, geklemmt auf 1 … 255 (eine geladene Stelle bleibt geladen). */
function byteAusAmp(a) {
  if (!(a > 0)) return 1;
  const b = (20 * Math.log10(a) + 96) * BYTE_JE_DB;
  return b < 1 ? 1 : b > 255 ? 255 : b;
}

/**
 * Bytes je Spalte, um die eine Hüllkurve mit der Zeitkonstante `tauS` abklingt: `20 / ln 10 / τ` dB je Sekunde.
 *
 * @param {number} tauS
 * @param {number} spalteS Sekunden je Spalte
 */
export function abklingBytes(tauS, spalteS) {
  return (DB_JE_TAU / tauS) * BYTE_JE_DB * spalteS;
}

/** Normierte Gauß-Gewichte um `mitte` über die Zeilen 0 … 127 (am Rand neu normiert): `{von, gewichte}`. */
function gaussUeberZeilen(mitte, sigma) {
  const radius = Math.ceil(3 * sigma);
  const von = Math.max(0, Math.ceil(mitte - radius));
  const bis = Math.min(ZEILEN - 1, Math.floor(mitte + radius));
  const gewichte = new Float64Array(bis - von + 1);
  let summe = 0;
  for (let z = von; z <= bis; z++) {
    const d = (z - mitte) / sigma;
    gewichte[z - von] = Math.exp(-0.5 * d * d);
    summe += gewichte[z - von];
  }
  for (let i = 0; i < gewichte.length; i++) gewichte[i] /= summe;
  return { von, gewichte };
}

/** Die Frequenzglättung einer Spalte an einer Stelle: das Byte des gewichteten Amplitudenmittels. */
function glatteZeile(roh, basis, kern) {
  const { von, gewichte } = kern;
  let a = 0;
  for (let i = 0; i < gewichte.length; i++) a += gewichte[i] * AMP[roh[basis + von + i]];
  return byteAusAmp(a);
}

/**
 * Die Kerne aller 128 Zeilen flach in einem Feld (heiße Schleife ohne Objekte): Zeile z liest `laenge[z]` Gewichte ab
 * `gewicht[z · breite]` für die Zeilen ab `von[z]`.
 */
function flacheKerne(sigma) {
  const kerne = Array.from({ length: ZEILEN }, (_, z) => gaussUeberZeilen(z, sigma));
  const breite = Math.max(...kerne.map((k) => k.gewichte.length));
  const gewicht = new Float64Array(ZEILEN * breite);
  const von = new Int32Array(ZEILEN);
  const laenge = new Int32Array(ZEILEN);
  kerne.forEach((k, z) => {
    von[z] = k.von;
    laenge[z] = k.gewichte.length;
    gewicht.set(k.gewichte, z * breite);
  });
  return { gewicht, von, laenge, breite };
}

/**
 * Der Speicher der geglätteten Fläche: je Stufe ein Bytefeld `C_k · 128` wie der Spaltenspeicher (spaltenweise, 0 =
 * fehlt), gefüllt nur durch `aktualisiere()`.
 */
export class Glaettspeicher {
  #stufen;
  #kerne;
  #r;
  #k;
  #zeitGewichte;
  #zeitRadius;
  /** Die Frequenzglättung je Spalte, gerundet (sie hängt nur an ihrer Spalte); 0 = noch nicht gerechnet. */
  #fZellen;
  #h = new Float32Array(0);
  #amp = new Float64Array(ZEILEN);
  #summe = new Float64Array(ZEILEN);

  /**
   * @param {number} rate Abtastrate
   * @param {{tauS?: number, sigmaZeilen?: number, sigmaZeitS?: number}} [optionen]
   */
  constructor(C, rate, { tauS = TAU_S, sigmaZeilen = SIGMA_ZEILEN, sigmaZeitS = SIGMA_ZEIT_S } = {}) {
    this.C = C;
    this.rate = rate;
    this.spalten = spaltenJeStufe(C);
    this.#stufen = this.spalten.map((ck) => new Uint8Array(ck * ZEILEN));
    this.#fZellen = new Uint8Array(C * ZEILEN);
    this.#kerne = flacheKerne(sigmaZeilen);
    const spalteS = SPALTE_FRAMES / rate;
    this.#r = abklingBytes(tauS, spalteS);
    this.#k = Math.ceil(255 / this.#r) + 1;
    const sigma = Math.max(1e-6, sigmaZeitS / spalteS);
    this.#zeitRadius = Math.max(1, Math.ceil(2.5 * sigma));
    this.#zeitGewichte = new Float64Array(2 * this.#zeitRadius + 1);
    for (let j = -this.#zeitRadius; j <= this.#zeitRadius; j++) {
      this.#zeitGewichte[j + this.#zeitRadius] = Math.exp(-0.5 * (j / sigma) ** 2);
    }
  }

  /** Wie weit die Hüllkurve eines Stücks nach rechts reicht, in Spalten (für den Test). */
  get reichweite() { return this.#k; }

  /** Der Radius der Zeitglättung in Spalten (für den Test). */
  get zeitRadius() { return this.#zeitRadius; }

  /** Das Bytefeld der Stufe k. */
  stufe(k) { return this.#stufen[k]; }

  /**
   * @param {number} spalteVon
   * @param {number} anzahl
   * @param {Uint8Array} roh0
   * @returns {{stufe: number, spalteVon: number, anzahl: number}[]} was sich je Stufe geändert hat (für den Upload)
   */
  aktualisiere(spalteVon, anzahl, roh0) {
    const C = this.C;
    const von = Math.max(0, Math.floor(spalteVon));
    const bisStueck = Math.min(C, von + Math.floor(anzahl));
    if (!(bisStueck > von) || !roh0 || roh0.length < C * ZEILEN) return [];
    const fehlt = (c) => roh0[c * ZEILEN] === 0;
    const R = this.#zeitRadius;
    // Rechts ändert sich die Hüllkurve bis K − 1 Spalten hinter dem Stück — oder nur bis zur nächsten Lücke: dahinter
    // beginnt sie ohnehin neu.
    let bisH = Math.min(C, bisStueck + this.#k - 1);
    for (let c = bisStueck; c < bisH; c++) if (fehlt(c)) { bisH = c; break; }
    const a = Math.max(0, von - R);
    const b = Math.min(C, bisH + R);
    const ha = Math.max(0, a - R);
    const hb = Math.min(C, b + R);
    // Einschwingen: Die Hüllkurve bei ha braucht K − 1 Spalten davor — oder nur bis hinter die letzte Lücke.
    let fa = ha;
    while (fa > 0 && ha - fa < this.#k - 1 && !fehlt(fa - 1)) fa -= 1;
    const n = hb - fa;
    if (this.#h.length < n * ZEILEN) this.#h = new Float32Array(n * ZEILEN);
    const h = this.#h;
    const r = this.#r;
    const fz = this.#fZellen;
    // Das neue Stück frisch glätten; die Nachbarn kommen aus dem Speicher (oder einmal jetzt, wenn sie schon geladen,
    // aber noch nicht geglättet sind).
    for (let c = von; c < bisStueck; c++) if (!fehlt(c)) this.#glatteSpalte(roh0, c);
    let vorher = false;
    for (let c = fa; c < hb; c++) {
      const o = (c - fa) * ZEILEN;
      if (fehlt(c)) {
        h[o] = 0;
        vorher = false;
        continue;
      }
      const basis = c * ZEILEN;
      if (fz[basis] === 0) this.#glatteSpalte(roh0, c);
      for (let z = 0; z < ZEILEN; z++) {
        const x = fz[basis + z];
        const alt = vorher ? h[o - ZEILEN + z] - r : 0;
        h[o + z] = x > alt ? x : alt;
      }
      vorher = true;
    }
    // Die Zeit: ein Gauß über die Hüllkurve; fehlende Nachbarn zählen nicht, die Gewichte werden neu normiert.
    const s0 = this.#stufen[0];
    const g = this.#zeitGewichte;
    const summe = this.#summe;
    for (let c = a; c < b; c++) {
      const ziel = c * ZEILEN;
      if (fehlt(c)) {
        s0.fill(0, ziel, ziel + ZEILEN);
        continue;
      }
      summe.fill(0);
      let gewicht = 0;
      for (let j = -R; j <= R; j++) {
        const cc = c + j;
        if (cc < ha || cc >= hb || h[(cc - fa) * ZEILEN] === 0) continue;
        const w = g[j + R];
        const q = (cc - fa) * ZEILEN;
        for (let z = 0; z < ZEILEN; z++) summe[z] += w * h[q + z];
        gewicht += w;
      }
      for (let z = 0; z < ZEILEN; z++) {
        const v = Math.round(summe[z] / gewicht);
        s0[ziel + z] = v < 1 ? 1 : v > 255 ? 255 : v;
      }
    }
    const bereiche = [{ stufe: 0, spalteVon: a, anzahl: b - a }];
    let pv = a;
    let pb = b;
    for (let k = 1; k < this.#stufen.length; k++) {
      pv = Math.floor(pv / 2);
      pb = Math.min(Math.ceil(pb / 2), this.spalten[k]);
      this.#poole(k, pv, pb);
      bereiche.push({ stufe: k, spalteVon: pv, anzahl: pb - pv });
    }
    return bereiche;
  }

  /** Die Frequenzglättung einer geladenen Spalte in den Speicher: das Byte des gewichteten Amplitudenmittels, ≥ 1. */
  #glatteSpalte(roh0, c) {
    const basis = c * ZEILEN;
    const amp = this.#amp;
    const fz = this.#fZellen;
    const { gewicht: kg, von: kv, laenge: kl, breite: kb } = this.#kerne;
    for (let z = 0; z < ZEILEN; z++) amp[z] = AMP[roh0[basis + z]];
    for (let z = 0; z < ZEILEN; z++) {
      let s = 0;
      const g0 = z * kb;
      const z0 = kv[z];
      for (let i = 0, n = kl[z]; i < n; i++) s += kg[g0 + i] * amp[z0 + i];
      fz[basis + z] = Math.round(byteAusAmp(s));
    }
  }

  /** Eltern = Maximum der Kinder; fehlt eines, fehlt die Elternspalte (wie im Spaltenspeicher). */
  #poole(k, von, bis) {
    const kind = this.#stufen[k - 1];
    const eltern = this.#stufen[k];
    const kinder = this.spalten[k - 1];
    for (let m = von; m < bis; m++) {
      const a = 2 * m * ZEILEN;
      const hatB = 2 * m + 1 < kinder;
      const b = a + ZEILEN;
      const ziel = m * ZEILEN;
      if (kind[a] === 0 || (hatB && kind[b] === 0)) {
        eltern.fill(0, ziel, ziel + ZEILEN);
        continue;
      }
      for (let z = 0; z < ZEILEN; z++) {
        const x = kind[a + z];
        const y = hatB ? kind[b + z] : 0;
        eltern[ziel + z] = x > y ? x : y;
      }
    }
  }
}

/** Die Glättungskerne der Stützen des Ausschlags (einmal je Modul). */
const AUSSCHLAG_KERNE = Array.from({ length: AUSSCHLAG_STUETZEN }, (_, i) => gaussUeberZeilen(4 * i + 1.5, AUSSCHLAG_SIGMA_ZEILEN));
/** Arbeitsfeld des Ausschlags (wächst bei Bedarf; ein Bild legt sonst nichts an). */
let ausschlagWerte = new Float64Array(64);

/**
 * Der Ausschlag am Kopf: je Stützstelle, wie weit der Klang am Kopf gerade über seinem eigenen Mittel der letzten
 * `mittelS` Sekunden liegt — als Anteil der Höhe vom Boden bis 0 dBFS. Ein Schlag hebt so sein Band, ein Dauerton hebt
 * nichts, wie laut er auch ist. Fehlen beide Spalten am Kopf, ist er 0; gerechnet wird nur über lückenlos geladene
 * Spalten.
 *
 * @param {{roh0: Uint8Array, C: number, rate: number, kopfS: number, bodenByte: number, ziel: Float32Array,
 * tauS?: number, mittelS?: number}} p `ziel` hat `AUSSCHLAG_STUETZEN` Plätze und wird überschrieben
 * @returns {Float32Array} `ziel`
 */
export function ausschlagAmKopf({ roh0, C, rate, kopfS, bodenByte, ziel, tauS = AUSSCHLAG_TAU_S, mittelS = AUSSCHLAG_MITTEL_S }) {
  ziel.fill(0);
  if (!roh0 || !(rate > 0) || !(C >= 2) || !Number.isFinite(kopfS) || roh0.length < C * ZEILEN) return ziel;
  const spalteS = SPALTE_FRAMES / rate;
  const lage = (kopfS * rate - (SPALTE_FRAMES / 2 - 256)) / SPALTE_FRAMES;
  let c = Math.floor(lage);
  let w = lage - c;
  if (c < 0) { c = 0; w = 0; } else if (c > C - 2) { c = C - 2; w = 1; }
  const r = abklingBytes(tauS, spalteS);
  const tiefe = Math.ceil(255 / r) + 1;
  const n = Math.max(1, Math.round(mittelS / spalteS));
  const bb = Number.isFinite(bodenByte) ? Math.min(254, Math.max(0, bodenByte)) : 0;
  const da = (cc) => cc >= 0 && cc < C && roh0[cc * ZEILEN] > 0;
  const daLinks = da(c);
  const daRechts = da(c + 1);
  if (!daLinks && !daRechts) return ziel;
  const oben = daRechts ? c + 1 : c;
  let unten = oben;
  while (unten - 1 >= 0 && oben - (unten - 1) < Math.max(tiefe, n) && da(unten - 1)) unten -= 1;
  if (ausschlagWerte.length < oben - unten + 1) ausschlagWerte = new Float64Array(oben - unten + 1);
  const x = ausschlagWerte;
  const ausschlagBei = (spalte) => {
    let huelle = 0;
    for (let cc = spalte; cc >= unten && spalte - cc < tiefe; cc--) {
      const v = x[cc - unten] - (spalte - cc) * r;
      if (v > huelle) huelle = v;
    }
    let summe = 0;
    let m = 0;
    for (let cc = spalte; cc >= unten && spalte - cc < n; cc--) { summe += x[cc - unten]; m += 1; }
    return huelle - summe / m;
  };
  for (let i = 0; i < AUSSCHLAG_STUETZEN; i++) {
    const kern = AUSSCHLAG_KERNE[i];
    for (let cc = unten; cc <= oben; cc++) x[cc - unten] = glatteZeile(roh0, cc * ZEILEN, kern);
    let links = daLinks && c >= unten ? ausschlagBei(c) : NaN;
    let rechts = daRechts ? ausschlagBei(c + 1) : NaN;
    if (Number.isNaN(links)) links = rechts;
    if (Number.isNaN(rechts)) rechts = links;
    const ausschlag = (links + (rechts - links) * w) / (255 - bb);
    ziel[i] = ausschlag < 0 ? 0 : ausschlag > 1 ? 1 : ausschlag;
  }
  return ziel;
}

// ── Farbe ────────────────────────────────────────────────────────────────────────────────────────────────────────

/** sRGB-Kodierung (IEC 61966-2-1) → linear. */
export function linearAusSrgb(c) {
  return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
}

/** Linear → sRGB-Kodierung. */
export function srgbAusLinear(c) {
  const x = c < 0 ? 0 : c;
  return x <= 0.0031308 ? 12.92 * x : 1.055 * x ** (1 / 2.4) - 0.055;
}

/** Lineares sRGB `[r, g, b]` → OKLab `[L, a, b]`. */
export function oklabAusLinear([r, g, b]) {
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  return [
    0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
    1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
  ];
}

/** OKLab `[L, a, b]` → lineares sRGB `[r, g, b]` (ungeklemmt). */
export function linearAusOklab([L, A, B]) {
  const l = (L + 0.3963377774 * A + 0.2158037573 * B) ** 3;
  const m = (L - 0.1055613458 * A - 0.0638541728 * B) ** 3;
  const s = (L - 0.0894841775 * A - 1.291485548 * B) ** 3;
  return [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ];
}

function sanft(t) {
  const x = t < 0 ? 0 : t > 1 ? 1 : t;
  return x * x * (3 - 2 * x);
}

/**
 * Der Farbverlauf über die Tiefe: `VERLAUF_STUETZEN` Farben in linearem sRGB (Stütze s bei Zeile `128 · s / 32`).
 * Die drei Palettenfarben (sRGB 0 … 1, tief, mitte, hoch) gehen um die Bandgrenzen (Zeilen von 600 Hz und 4 kHz)
 * über je rund eine Oktave ineinander über, gemischt in OKLab.
 *
 * @param {number[][]} band die drei Farben `[r, g, b]` in 0 … 1 (sRGB-kodiert)
 * @param {{tiefMitte: number, mitteHoch: number}} grenzen Zeilen der Bandgrenzen
 * @param {Float32Array} [ziel]
 * @returns {Float32Array} `3 · VERLAUF_STUETZEN` Werte
 */
export function verlaufAusPalette(band, grenzen, ziel = new Float32Array(3 * VERLAUF_STUETZEN)) {
  const lab = [0, 1, 2].map((i) => {
    const f = Array.isArray(band?.[i]) || ArrayBuffer.isView(band?.[i]) ? band[i] : [1, 1, 1];
    return oklabAusLinear([0, 1, 2].map((k) => linearAusSrgb(Math.min(1, Math.max(0, Number(f[k]) || 0)))));
  });
  const tm = Number.isFinite(grenzen?.tiefMitte) ? grenzen.tiefMitte : 61.4;
  const mh = Number.isFinite(grenzen?.mitteHoch) ? grenzen.mitteHoch : 95.65;
  const mische = (x, y, t) => [x[0] + (y[0] - x[0]) * t, x[1] + (y[1] - x[1]) * t, x[2] + (y[2] - x[2]) * t];
  for (let s = 0; s < VERLAUF_STUETZEN; s++) {
    const zeile = (ZEILEN * s) / (VERLAUF_STUETZEN - 1);
    const t1 = sanft((zeile - (tm - UEBERGANG_ZEILEN)) / (2 * UEBERGANG_ZEILEN));
    const t2 = sanft((zeile - (mh - UEBERGANG_ZEILEN)) / (2 * UEBERGANG_ZEILEN));
    const rgb = linearAusOklab(mische(mische(lab[0], lab[1], t1), lab[2], t2));
    for (let k = 0; k < 3; k++) ziel[3 * s + k] = Math.min(1, Math.max(0, rgb[k]));
  }
  return ziel;
}
