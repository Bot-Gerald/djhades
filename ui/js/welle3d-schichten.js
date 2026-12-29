// Die Ansicht „Schichten“ der 3D-Ansicht eines Decks: was jetzt klingt, getrennt in vier Ebenen.
//
// Reine Rechnung ohne DOM, ohne GL und ohne Zeitgeber; gezeichnet wird in welle3d-schichten-gl.js, zusammengehalten in
// welle3d-schichten-seite.js.
import { SPALTE_FRAMES, ZEILEN, mitteFrame } from './welle3d-daten.js';
import { zeileFuerHz } from './welle3d-szene.js';
import { kamera, projiziere } from './welle3d-mathe.js';
import { linearAusSrgb, srgbAusLinear, oklabAusLinear, linearAusOklab } from './welle3d-glatt.js';

/** Die vier Ebenen von unten nach oben: Schlüssel, Anzeigename. */
export const EBENEN = Object.freeze([
  Object.freeze({ schluessel: 'bass', name: 'Bass' }),
  Object.freeze({ schluessel: 'beat', name: 'Beat' }),
  Object.freeze({ schluessel: 'melodie', name: 'Melodie' }),
  Object.freeze({ schluessel: 'hoehen', name: 'Höhen' }),
]);
export const BASS = 0;
export const BEAT = 1;
export const MELODIE = 2;
export const HOEHEN = 3;

export const GRENZE_BASS_HZ = 150;
export const GRENZE_HOEHEN_HZ = 4000;
/** Halbe Fensterlängen der Medianfilter: ±4 Spalten (9), ±8 Zeilen (17). */
export const MEDIAN_ZEIT = 4;
export const MEDIAN_FREQ = 8;
/** Der Trennfaktor β (in Beträgen) und die halbe Breite seiner weichen Kante in dB. */
export const TRENNFAKTOR = 2;
export const TRENN_WEICH_DB = 3;
/** So viele dB unter dem Bezug ist eine Platte flach. */
export const BEREICH_DB = 30;
/** Unter diesem Pegel (29 dB unter dem Bezug) schweigt eine Ebene: flach, ohne Anteil, „—“. */
export const STILL_PEGEL = 0.04;
export const PERZENTIL = 0.98;
/** Die Form einer Platte: Stützstellen über ihren Frequenzbereich und wie viele dB unter ihrer Spitze sie zeigt. */
export const FORM_PUNKTE = 32;
export const FORM_DB = 22;
/** Glättung der Form über die Stützstellen (Gauß, σ in Stützstellen): die Melodie am weichsten, der Beat am schärfsten. */
export const FORM_SIGMA = Object.freeze([1.0, 0.6, 1.3, 1.0]);
/** Abklingen und Anstieg der Hüllkurven in Sekunden, je Ebene. */
export const ABKLINGEN_S = Object.freeze([0.25, 0.15, 0.4, 0.2]);
export const ANSTIEG_FORM_S = Object.freeze([0, 0, 0.06, 0]);
export const RUHIG_MIN_S = 0.4;
export const ANTEIL_S = 0.3;
export const LAUTHEIT_EXPONENT = 0.3;
/** Einsätze: Mindestanstieg in dB, voller Ausschlag bei so viel mehr, und wie tief unter dem Bezug noch einer zählt. */
export const KICK_DB = 4.5;
export const SCHLAG_DB = 4;
export const EINSATZ_VOLL_DB = 12;
export const EINSATZ_UNTER_BEZUG_DB = 24;
/** Eine Kick ist der lauteste Basseinsatz in ±0,25 s (mit Raster: ±0,55 Schlag), bis auf 1,5 dB. */
export const KICK_FENSTER_S = 0.25;
export const KICK_SPIELRAUM_DB = 1.5;
/** Wie lange ein Einsatz nachwirkt: Ringe bis 1,2 s, Blitze bis 0,3 s. */
export const RING_S = 1.2;
export const BLITZ_S = 0.3;
export const RINGE_MAX = 4;
/** Was kommt: Schwellen der Anzeige (0 … 1) und Vorausschau. */
export const VORSCHAU_TAKTE = 2;
export const VORSCHAU_OHNE_RASTER_S = 4;
export const EIN = 0.45;
export const AUS = 0.15;
export const AUS_MIN_S = 0.5;
/** So lange muss eine Ebene ohne Raster schweigen, bevor die Vorschau ihren Einsatz ankündigt (mit Raster: ein Takt). */
export const STILLE_OHNE_RASTER_S = 2;
/** Neue Masken je Bild für die Vorschau (nach einem Sprung): rund 0,3 ms. */
export const VORSCHAU_BUDGET = 24;

/** Bytes → dB: 96 dB über 255 Stufen. */
const DB_JE_BYTE = 96 / 255;
/** Das Fenster der Engine (`engine/src/analyze/spektrum.rs`): 2048 Frames, ein Bin ist rate / 2048 breit. */
const FFT_FENSTER = 2048;
const HZ_MIN = 20;
const MITTE0 = mitteFrame(0, 0);
/** Histogramm der Bandleistung für den Bezug: 0,25 dB je Fach von −150 bis +50 dB. */
const HIST_UNTEN_DB = -150;
const HIST_FACH_DB = 0.25;
const HIST_FAECHER = 800;

/** Die Leistung eines Bytes (−96 … 0 dB über 1 … 255); Byte 0 heißt „fehlt“ und kommt hier nie an. */
const LEISTUNG = (() => {
  const t = new Float64Array(256);
  for (let b = 1; b < 256; b++) t[b] = 10 ** ((b * DB_JE_BYTE - 96) / 10);
  return t;
})();

function klemme(x, unten, oben) { return Math.min(oben, Math.max(unten, x)); }
function sanft(t) { const x = klemme(t, 0, 1); return x * x * (3 - 2 * x); }

/**
 * Der perkussive Anteil M_P einer Zelle für den Abstand Δ = P − H in Bytes (in halben Bytes, weil ein Median gerader
 * Länge das Mittel der zwei mittleren Werte ist): 0 unter 20 · lg β − 3 dB, 1 über 20 · lg β + 3 dB, dazwischen weich.
 */
const PERK_MASKE = (() => {
  const t = new Float64Array(1021);
  const mitteDb = 20 * Math.log10(TRENNFAKTOR);
  for (let i = 0; i < t.length; i++) {
    const db = ((i - 510) / 2) * DB_JE_BYTE;
    t[i] = sanft((db - mitteDb + TRENN_WEICH_DB) / (2 * TRENN_WEICH_DB));
  }
  return t;
})();

/** M_P zum Abstand zweier Mediane in Bytes. */
export function perkussivAnteil(pByte, hByte) {
  return PERK_MASKE[klemme(Math.round(2 * (pByte - hByte)) + 510, 0, PERK_MASKE.length - 1)];
}

// ── K-Bewertung (ITU-R BS.1770, Tabellen 1 und 2, für 48 kHz) ──────────────────────────────────────────────────────

const K1_B = [1.53512485958697, -2.69169618940638, 1.19839281085285];
const K1_A = [-1.69065929318241, 0.73248077421585];
const K2_B = [1.0, -2.0, 1.0];
const K2_A = [-1.99004745483398, 0.99007225036621];

/** |H(e^jω)|² eines Biquads mit `b0 + b1 z⁻¹ + b2 z⁻²` über `1 + a1 z⁻¹ + a2 z⁻²`. */
function betragQuadrat(b, a, w) {
  const c1 = Math.cos(w);
  const s1 = Math.sin(w);
  const c2 = Math.cos(2 * w);
  const s2 = Math.sin(2 * w);
  const zr = b[0] + b[1] * c1 + b[2] * c2;
  const zi = -(b[1] * s1 + b[2] * s2);
  const nr = 1 + a[0] * c1 + a[1] * c2;
  const ni = -(a[0] * s1 + a[1] * s2);
  return (zr * zr + zi * zi) / (nr * nr + ni * ni);
}

/** Der Leistungsfaktor der K-Bewertung bei `hz` (beide Stufen, bei 997 Hz +0,691 dB wie in der Empfehlung). */
export function kGewicht(hz) {
  const f = klemme(Number(hz) || 0, 1, 23900);
  const w = (2 * Math.PI * f) / 48000;
  return betragQuadrat(K1_B, K1_A, w) * betragQuadrat(K2_B, K2_A, w);
}

// ── Raster der Ebenen ───────────────────────────────────────────────────────────────────────────────────────────

/** Die Zeilengrenzen `[0, bass, hoehen, 128]`: Bass `[0, bass)`, Beat und Melodie `[bass, hoehen)`, Höhen darüber. */
export function ebenenZeilen(hzMax) {
  const oben = Number.isFinite(hzMax) && hzMax > GRENZE_HOEHEN_HZ ? hzMax : 24000;
  const b = klemme(Math.round(zeileFuerHz(GRENZE_BASS_HZ, oben)), 2, ZEILEN - 6);
  const h = klemme(Math.round(zeileFuerHz(GRENZE_HOEHEN_HZ, oben)), b + 4, ZEILEN - 2);
  return Object.freeze([0, b, h, ZEILEN]);
}

/** Die Zeilen einer Ebene `[von, bis)`. */
export function zeilenDerEbene(grenzen, i) {
  if (i === BASS) return [grenzen[0], grenzen[1]];
  if (i === HOEHEN) return [grenzen[2], grenzen[3]];
  return [grenzen[1], grenzen[2]];
}

/** Die harmonische Zahl H_n = 1 + 1/2 + … + 1/n: der Erwartungswert des Maximums von n unabhängigen Exp(1)-Werten. */
export function harmonischeZahl(n) {
  let h = 0;
  for (let k = 1; k <= n; k++) h += 1 / k;
  return h;
}

/**
 * Je Zeile ihr Gewicht in der Bandleistung: Breite in FFT-Bins durch H_n mal K-Bewertung an ihrer geometrischen Mitte.
 * Eine Zelle ist das Maximum ihrer Bins und der vier Rahmen ihrer Spalte (`spektrum.rs`); bei Rauschen liegt das
 * Maximum von n Bins im Mittel H_n-mal über der mittleren Binleistung (bei 40 Bins 4,3-mal, 6,3 dB). Gezählt wird nur
 * n, die gerundete Zeilenbreite in Bins — die vier Rahmen und der ganze Bin-Bereich der Engine nicht (eine Näherung).
 */
export function zeilenGewichte(rate) {
  const hzMax = Math.floor(rate / 2);
  const binHz = rate / FFT_FENSTER;
  const hz = (z) => HZ_MIN * (hzMax / HZ_MIN) ** (z / ZEILEN);
  const g = new Float64Array(ZEILEN);
  for (let z = 0; z < ZEILEN; z++) {
    const unten = hz(z);
    const oben = hz(z + 1);
    const bins = (oben - unten) / binHz;
    g[z] = (bins / harmonischeZahl(Math.max(1, Math.round(bins)))) * kGewicht(Math.sqrt(unten * oben));
  }
  return g;
}

/**
 * Die Stützstellen der Form je Ebene: Stützstelle k deckt den Anteil `[k, k + 1) / 32` der Zeilen ihrer Ebene, je Zeile
 * mit dem überdeckten Bruchteil als Gewicht. Flach: `zeile`, `gewicht` und je Stützstelle der Anfang (`anfang`, 33 Werte).
 */
function formSegmente(grenzen) {
  const aus = [];
  for (let i = 0; i < 4; i++) {
    const [von, bis] = zeilenDerEbene(grenzen, i);
    const n = bis - von;
    const zeile = [];
    const gewicht = [];
    const anfang = [0];
    for (let k = 0; k < FORM_PUNKTE; k++) {
      const a = von + (n * k) / FORM_PUNKTE;
      const e = von + (n * (k + 1)) / FORM_PUNKTE;
      for (let z = Math.floor(a); z < Math.ceil(e); z++) {
        const teil = Math.min(e, z + 1) - Math.max(a, z);
        if (teil > 1e-9) { zeile.push(z); gewicht.push(teil); }
      }
      anfang.push(zeile.length);
    }
    aus.push({ zeile: Int16Array.from(zeile), gewicht: Float64Array.from(gewicht), anfang: Int32Array.from(anfang) });
  }
  return aus;
}

/** Die Spalte (gebrochen) einer Stelle in Sekunden: dieselbe Abbildung wie `pegelBei` im Puls. */
export function spaltenLage(s, rate) { return (s * rate - MITTE0) / SPALTE_FRAMES; }
/** Die Sekunde der Mitte von Spalte c. */
export function spaltenZeit(c, rate) { return (SPALTE_FRAMES * c + MITTE0) / rate; }

/** Sortiert `werte[0 … n)` (Einfügen; n ist höchstens 17) und gibt den Median: bei gerader Zahl das Mittel der beiden mittleren. */
export function median(werte, n) {
  for (let i = 1; i < n; i++) {
    const x = werte[i];
    let j = i - 1;
    while (j >= 0 && werte[j] > x) { werte[j + 1] = werte[j]; j--; }
    werte[j + 1] = x;
  }
  const h = n >> 1;
  return n % 2 ? werte[h] : (werte[h - 1] + werte[h]) / 2;
}

// ── Der Rechner eines Tracks ────────────────────────────────────────────────────────────────────────────────────

/**
 * Beim Eintreffen jedes Stücks (`stueck`) rechnet er je Spalte die Leistung der drei Bänder (Bass, Mitte, Höhen)
 * und ihre mittlere Zelle — billig, ohne Median — und führt das Histogramm für den Bezug. Die Trennung der Mitte in
 * Beat und Melodie rechnet er erst, wenn jemand nach der Spalte fragt (am Kopf, in der Vorschau), und merkt sie
 * sich; ein neues Stück verwirft sie in seiner Reichweite.
 */
export class Ebenenrechner {
  #segmente;
  #hilf = new Float64Array(2 * MEDIAN_FREQ + 1);
  #maske = new Float64Array(ZEILEN);

  constructor(C, rate) {
    this.C = Math.max(0, Math.floor(Number(C) || 0));
    this.rate = Number(rate) > 0 ? Number(rate) : 48000;
    this.hzMax = Math.floor(this.rate / 2);
    this.grenzen = ebenenZeilen(this.hzMax);
    this.gewicht = zeilenGewichte(this.rate);
    /** Je Spalte drei Bandleistungen (Bass, Mitte, Höhen); 0 heißt: Spalte noch nicht da. */
    this.band = new Float32Array(3 * this.C);
    /** Je Spalte die mittlere Zellenleistung der drei Bänder (für die Schwelle „still“). */
    this.zelle = new Float32Array(3 * this.C);
    /** Je Spalte der perkussive Anteil an der Leistung der Mitte; NaN heißt: noch nicht gerechnet. */
    this.perk = new Float32Array(this.C).fill(Number.NaN);
    this.hist = new Uint32Array(3 * HIST_FAECHER);
    this.histFach = new Int16Array(3 * this.C).fill(-1);
    this.anzahl = new Int32Array(3);
    /** Zählt, wie oft sich Daten geändert haben (die Seite zeichnet dann neu). */
    this.stand = 0;
    this.#segmente = formSegmente(this.grenzen);
  }

  stueck(bytes, von, anzahl) {
    if (!bytes || bytes.length < this.C * ZEILEN) return;
    const a = Math.max(0, Math.floor(von));
    const e = Math.min(this.C, Math.floor(von + anzahl));
    for (let c = a; c < e; c++) this.#merkmale(bytes, c);
    // Die Maske einer Spalte liest ihre Nachbarn bis MEDIAN_ZEIT.
    this.perk.fill(Number.NaN, Math.max(0, a - MEDIAN_ZEIT), Math.min(this.C, e + MEDIAN_ZEIT));
    this.stand += 1;
  }

  #merkmale(bytes, c) {
    const basis = c * ZEILEN;
    if (bytes[basis] === 0) return;
    const [, gb, gh] = this.grenzen;
    let pb = 0, pm = 0, ph = 0, zb = 0, zm = 0, zh = 0;
    for (let z = 0; z < ZEILEN; z++) {
      const l = LEISTUNG[bytes[basis + z]];
      const w = l * this.gewicht[z];
      if (z < gb) { pb += w; zb += l; } else if (z < gh) { pm += w; zm += l; } else { ph += w; zh += l; }
    }
    const werte = [pb, pm, ph];
    const zellen = [zb / gb, zm / (gh - gb), zh / (ZEILEN - gh)];
    for (let k = 0; k < 3; k++) {
      this.band[3 * c + k] = werte[k];
      this.zelle[3 * c + k] = zellen[k];
      const alt = this.histFach[3 * c + k];
      if (alt >= 0) this.hist[k * HIST_FAECHER + alt] -= 1; else this.anzahl[k] += 1;
      const fach = werte[k] > 0
        ? klemme(Math.floor((10 * Math.log10(werte[k]) - HIST_UNTEN_DB) / HIST_FACH_DB), 0, HIST_FAECHER - 1)
        : 0;
      this.hist[k * HIST_FAECHER + fach] += 1;
      this.histFach[3 * c + k] = fach;
    }
  }

  /** Der Bezug eines Bands (0 Bass, 1 Mitte, 2 Höhen) in dB: sein 98. Perzentil über die geladenen Spalten; NaN ohne Daten. */
  bezugDb(band) {
    const n = this.anzahl[band];
    if (!(n > 0)) return Number.NaN;
    const ziel = Math.ceil(PERZENTIL * n);
    let summe = 0;
    for (let f = 0; f < HIST_FAECHER; f++) {
      summe += this.hist[band * HIST_FAECHER + f];
      if (summe >= ziel) return HIST_UNTEN_DB + (f + 0.5) * HIST_FACH_DB;
    }
    return HIST_UNTEN_DB + HIST_FAECHER * HIST_FACH_DB;
  }

  /** Ist Spalte c da? */
  da(c) { return c >= 0 && c < this.C && this.band[3 * c] > 0; }

  /**
   * Der perkussive Anteil M_P je Zeile der Mitte von Spalte c (nach `this.#maske`) und daraus der Anteil des Beats an
   * der Mitte; mit `profil` dazu die Form aller vier Ebenen (Leistung je Stützstelle, `4 · FORM_PUNKTE`). `false`, wenn
   * die Spalte fehlt.
   */
  #rechne(bytes, c, profil) {
    if (!this.da(c) || !bytes) return false;
    const [, gb, gh] = this.grenzen;
    const basis = c * ZEILEN;
    const hilf = this.#hilf;
    for (let z = gb; z < gh; z++) {
      // H: der Median der Zeile über die Zeit — nur über Spalten, die da sind.
      let n = 0;
      for (let k = c - MEDIAN_ZEIT; k <= c + MEDIAN_ZEIT; k++) {
        if (k < 0 || k >= this.C) continue;
        const b = bytes[k * ZEILEN + z];
        if (b > 0) hilf[n++] = b;
      }
      const h = median(hilf, n);
      // P: der Median der Spalte über die Frequenz.
      let m = 0;
      for (let y = z - MEDIAN_FREQ; y <= z + MEDIAN_FREQ; y++) {
        if (y >= 0 && y < ZEILEN) hilf[m++] = bytes[basis + y];
      }
      this.#maske[z] = perkussivAnteil(median(hilf, m), h);
    }
    let pp = 0, phh = 0;
    for (let z = gb; z < gh; z++) {
      const l = LEISTUNG[bytes[basis + z]] * this.gewicht[z];
      pp += l * this.#maske[z];
      phh += l * (1 - this.#maske[z]);
    }
    const summe = pp + phh;
    this.perk[c] = summe > 0 ? pp / summe : 0;
    if (profil) {
      for (let i = 0; i < 4; i++) {
        const s = this.#segmente[i];
        for (let k = 0; k < FORM_PUNKTE; k++) {
          let summeL = 0;
          let summeW = 0;
          for (let j = s.anfang[k]; j < s.anfang[k + 1]; j++) {
            const z = s.zeile[j];
            const w = s.gewicht[j];
            let l = LEISTUNG[bytes[basis + z]];
            if (i === BEAT) l *= this.#maske[z];
            else if (i === MELODIE) l *= 1 - this.#maske[z];
            summeL += l * w;
            summeW += w;
          }
          profil[i * FORM_PUNKTE + k] = summeW > 0 ? summeL / summeW : 0;
        }
      }
    }
    return true;
  }

  /** Der perkussive Anteil der Mitte von Spalte c (gerechnet bei Bedarf, dann gemerkt); NaN, wenn die Spalte fehlt. */
  perkussiv(bytes, c) {
    if (!this.da(c)) return Number.NaN;
    if (Number.isNaN(this.perk[c])) this.#rechne(bytes, c, null);
    return this.perk[c];
  }

  /** Hat Spalte c schon ihre Trennung? (Die Vorschau rechnet je Bild nur ein Budget neuer.) */
  getrennt(c) { return this.da(c) && !Number.isNaN(this.perk[c]); }

  /**
   * Die vier Ebenen einer Spalte nach `ziel`: `[0 … 4)` die Leistungen (Bass, Beat, Melodie, Höhen), `[4 … 8)` die
   * mittlere Zelle ihres Bands (für die Schwelle am Boden: Beat und Melodie teilen sich die der Mitte — ob dort etwas
   * klingt, sagt das Band; welcher Teil davon Beat ist, sagt der Pegel). `false`, wenn die Spalte fehlt.
   */
  spalte(bytes, c, ziel) {
    const p = this.perkussiv(bytes, c);
    if (Number.isNaN(p)) return false;
    const mitte = this.band[3 * c + 1];
    ziel[0] = this.band[3 * c];
    ziel[1] = mitte * p;
    ziel[2] = mitte * (1 - p);
    ziel[3] = this.band[3 * c + 2];
    ziel[4] = this.zelle[3 * c];
    ziel[5] = this.zelle[3 * c + 1];
    ziel[6] = this.zelle[3 * c + 1];
    ziel[7] = this.zelle[3 * c + 2];
    return true;
  }

  /** Wie `spalte`, dazu die Form der vier Ebenen nach `profil` (Leistung je Stützstelle). */
  spalteMitForm(bytes, c, ziel, profil) {
    if (!this.#rechne(bytes, c, profil)) return false;
    return this.spalte(bytes, c, ziel);
  }
}

// ── Am Kopf ─────────────────────────────────────────────────────────────────────────────────────────────────────

/** Ein Arbeitsfeld für `amKopf`: nichts darin wird je Bild neu angelegt. */
export function neueMessung() {
  return {
    leistung: new Float64Array(4),
    zelle: new Float64Array(4),
    profil: new Float64Array(4 * FORM_PUNKTE),
    a: new Float64Array(8),
    b: new Float64Array(8),
    pa: new Float64Array(4 * FORM_PUNKTE),
    pb: new Float64Array(4 * FORM_PUNKTE),
  };
}

/**
 * Die vier Ebenen an der Stelle `s` (Dateisekunden) nach `m`: zwischen zwei Spaltenmitten in der Leistung gemischt; fehlt
 * eine der beiden, gilt die andere. `false`, wenn beide fehlen.
 */
export function amKopf(r, bytes, s, m) {
  if (!r || !bytes || !(r.C >= 1) || !Number.isFinite(s)) return false;
  const lage = spaltenLage(s, r.rate);
  let c = Math.floor(lage);
  let w = lage - c;
  if (c < 0) { c = 0; w = 0; }
  if (c >= r.C - 1) { c = r.C - 1; w = 0; }
  const d = Math.min(c + 1, r.C - 1);
  const hatA = r.spalteMitForm(bytes, c, m.a, m.pa);
  const hatB = w > 0 && d !== c ? r.spalteMitForm(bytes, d, m.b, m.pb) : false;
  if (!hatA && !hatB) return false;
  if (!hatA) w = 1;
  else if (!hatB) w = 0;
  const qa = w < 1 ? m.a : m.b;
  const qb = hatB ? m.b : m.a;
  const fa = w < 1 ? m.pa : m.pb;
  const fb = hatB ? m.pb : m.pa;
  for (let i = 0; i < 4; i++) {
    m.leistung[i] = (1 - w) * qa[i] + w * qb[i];
    m.zelle[i] = (1 - w) * qa[4 + i] + w * qb[4 + i];
  }
  for (let k = 0; k < 4 * FORM_PUNKTE; k++) m.profil[k] = (1 - w) * fa[k] + w * fb[k];
  return true;
}

/** Das Band, an dessen Bezug sich eine Ebene misst: Bass 0, Beat und Melodie 1 (die Mitte), Höhen 2. */
export const bandDerEbene = (i) => (i === BASS ? 0 : i === HOEHEN ? 2 : 1);

/** Die Schwelle „still“: 0 unter dem Boden − 6 dB, 1 über dem Boden + 6 dB (die mittlere Zelle in dBFS). */
export function tor(zelleLeistung, bodenDb) {
  const boden = Number.isFinite(bodenDb) ? bodenDb : -72;
  const db = zelleLeistung > 0 ? 10 * Math.log10(zelleLeistung) : -200;
  return sanft((db - (boden - 6)) / 12);
}

/** Der Pegel einer Ebene 0 … 1 gegen ihren Bezug (ohne Schwelle); 0 ohne Bezug. */
export function pegelGegenBezug(leistung, bezugDb) {
  if (!(leistung > 0) || !Number.isFinite(bezugDb)) return 0;
  return klemme(1 + (10 * Math.log10(leistung) - bezugDb) / BEREICH_DB, 0, 1);
}

/**
 * Die Form einer Ebene aus ihren Leistungen je Stützstelle: dB gegen die eigene Spitze, über `FORM_DB` auf 0 … 1, dann
 * über die Stützstellen geglättet (Gauß, `sigma`). Nach `ziel[o …]`.
 */
export function formAusLeistung(profil, o, sigma, ziel, hilf) {
  let spitze = -Infinity;
  for (let k = 0; k < FORM_PUNKTE; k++) {
    const l = profil[o + k];
    const db = l > 0 ? 10 * Math.log10(l) : -300;
    hilf[k] = db;
    if (db > spitze) spitze = db;
  }
  for (let k = 0; k < FORM_PUNKTE; k++) hilf[k] = Number.isFinite(spitze) ? klemme(1 + (hilf[k] - spitze) / FORM_DB, 0, 1) : 0;
  const r = Math.max(1, Math.ceil(3 * sigma));
  for (let k = 0; k < FORM_PUNKTE; k++) {
    let summe = 0;
    let gewicht = 0;
    for (let j = -r; j <= r; j++) {
      const q = klemme(k + j, 0, FORM_PUNKTE - 1);
      const g = Math.exp(-(j * j) / (2 * sigma * sigma));
      summe += g * hilf[q];
      gewicht += g;
    }
    ziel[o + k] = summe / gewicht;
  }
}

/** Eine Hüllkurve: Anstieg mit `tauAn` (0 heißt sofort), Abklingen mit `tauAb`; ein unbekannter Wert springt. */
export function huelle(e, x, dtS, tauAn, tauAb) {
  if (!Number.isFinite(e)) return x;
  if (x > e) return tauAn > 0 ? x + (e - x) * Math.exp(-dtS / tauAn) : x;
  return x + (e - x) * Math.exp(-dtS / tauAb);
}

/**
 * Die Anteile der klingenden Ebenen nach `ziel` (0 … 1, Summe 1): Lautheit nach der Sone-Regel aus der Leistung, eine
 * stille Ebene (Schwelle unter 0,5) zählt nicht. `false`, wenn keine klingt.
 */
export function anteile(leistung, offen, ziel) {
  let summe = 0;
  for (let i = 0; i < 4; i++) {
    const s = offen[i] >= 0.5 && leistung[i] > 0 ? leistung[i] ** LAUTHEIT_EXPONENT : 0;
    ziel[i] = s;
    summe += s;
  }
  for (let i = 0; i < 4; i++) ziel[i] = summe > 0 ? ziel[i] / summe : 0;
  return summe > 0;
}

/** Ganze Prozent mit Summe 100 (größter Rest zuerst); eine Ebene mit Anteil 0 bekommt −1 („still“). */
export function prozente(anteil, ziel) {
  let summe = 0;
  const rest = [];
  for (let i = 0; i < 4; i++) {
    const a = anteil[i] > 0 ? anteil[i] : 0;
    summe += a;
  }
  if (!(summe > 0)) { ziel.fill(-1); return ziel; }
  let vergeben = 0;
  for (let i = 0; i < 4; i++) {
    const a = anteil[i] > 0 ? (100 * anteil[i]) / summe : 0;
    ziel[i] = anteil[i] > 0 ? Math.floor(a) : -1;
    if (anteil[i] > 0) { vergeben += ziel[i]; rest.push([a - Math.floor(a), i]); }
  }
  rest.sort((x, y) => y[0] - x[0] || x[1] - y[1]);
  for (let j = 0; vergeben < 100 && rest.length; j = (j + 1) % rest.length) { ziel[rest[j][1]] += 1; vergeben += 1; }
  return ziel;
}

// ── Einsätze ────────────────────────────────────────────────────────────────────────────────────────────────────

/** Die Leistung des Basses (Ebene 0) oder des Beats (Ebene 1) in Spalte c; 0, wenn sie fehlt. */
function einsatzLeistung(r, bytes, ebene, c) {
  if (!r.da(c)) return 0;
  if (ebene === BASS) return r.band[3 * c];
  const p = r.perkussiv(bytes, c);
  return Number.isNaN(p) ? 0 : r.band[3 * c + 1] * p;
}

/** Der Anstieg in Spalte c gegen die leisere der zwei Spalten davor, in dB; NaN, wenn eine fehlt. */
function anstiegDb(r, bytes, ebene, c) {
  if (c < 2) return Number.NaN;
  const p0 = einsatzLeistung(r, bytes, ebene, c);
  const p1 = einsatzLeistung(r, bytes, ebene, c - 1);
  const p2 = einsatzLeistung(r, bytes, ebene, c - 2);
  if (!(p0 > 0 && p1 > 0 && p2 > 0)) return Number.NaN;
  return 10 * Math.log10(p0 / Math.min(p1, p2));
}

/** Die halbe Breite des Fensters, in dem eine Kick der lauteste Basseinsatz sein muss: 0,55 Schlag (etwas mehr als ein halber), ohne Raster 0,25 s. */
export function kickFensterSpalten(rate, raster) {
  const halb = raster && raster.intervalS > 0 ? 0.55 * raster.intervalS : KICK_FENSTER_S;
  return Math.max(1, Math.round((halb * rate) / SPALTE_FRAMES));
}

/**
 * Wie stark in Spalte c ein Einsatz beginnt — eine Kick (`BASS`) oder ein Schlag (`BEAT`): 0 ohne, sonst 0,2 … 1. Ein
 * Einsatz liegt dort, wo der Anstieg mindestens die Schwelle erreicht und größer ist als in beiden Nachbarspalten.
 */
export function einsatzStaerke(r, bytes, ebene, c, fenster = 0) {
  if (!r || !(c >= 2) || c >= r.C) return 0;
  const schwelle = ebene === BASS ? KICK_DB : SCHLAG_DB;
  const a = anstiegDb(r, bytes, ebene, c);
  if (!(a >= schwelle)) return 0;
  const davor = anstiegDb(r, bytes, ebene, c - 1);
  if (davor >= a) return 0;
  const danach = c + 1 < r.C ? anstiegDb(r, bytes, ebene, c + 1) : Number.NaN;
  if (danach > a) return 0;
  const bezug = r.bezugDb(bandDerEbene(ebene));
  const p = einsatzLeistung(r, bytes, ebene, c);
  if (Number.isFinite(bezug) && 10 * Math.log10(p) < bezug - EINSATZ_UNTER_BEZUG_DB) return 0;
  if (ebene === BASS && fenster > 0) {
    let lautester = p;
    for (let k = Math.max(0, c - fenster); k <= Math.min(r.C - 1, c + fenster + 1); k++) {
      lautester = Math.max(lautester, einsatzLeistung(r, bytes, BASS, k));
    }
    if (10 * Math.log10(lautester / p) > KICK_SPIELRAUM_DB) return 0;
  }
  return klemme((a - schwelle) / EINSATZ_VOLL_DB, 0.2, 1);
}

/**
 * Die jüngsten Einsätze vor `s` (bis `nachS` zurück, nicht vor `abS`) nach `ziel` als `(alter, stärke)` — der jüngste
 * zuerst, höchstens `max`. Gibt ihre Zahl zurück.
 */
export function einsaetzeVor(r, bytes, ebene, s, nachS, abS, ziel, max, fenster = 0) {
  if (!r || !(r.C > 0) || !Number.isFinite(s)) return 0;
  let n = 0;
  const bis = Math.min(r.C - 1, Math.floor(spaltenLage(s, r.rate)));
  const von = Math.max(2, Math.floor(spaltenLage(Math.max(s - nachS, Number.isFinite(abS) ? abS : -Infinity), r.rate)));
  for (let c = bis; c >= von && n < max; c--) {
    const t = spaltenZeit(c, r.rate);
    if (t > s || (Number.isFinite(abS) && t < abS)) continue;
    const st = einsatzStaerke(r, bytes, ebene, c, fenster);
    if (st > 0) { ziel[2 * n] = s - t; ziel[2 * n + 1] = st; n++; }
  }
  return n;
}

// ── Was kommt ───────────────────────────────────────────────────────────────────────────────────────────────────

/** Der Pegel der vier Ebenen (mit Schwelle) einer Spalte nach `ziel`; `false`, wenn sie fehlt oder ungetrennt bleibt. */
export function pegelDerSpalte(r, bytes, c, bodenDb, hilf8, ziel) {
  if (!r.spalte(bytes, c, hilf8)) return false;
  for (let i = 0; i < 4; i++) ziel[i] = pegelGegenBezug(hilf8[i], r.bezugDb(bandDerEbene(i))) * tor(hilf8[4 + i], bodenDb);
  return true;
}

/** Die Vorausschau in Sekunden: zwei Takte mit Raster, sonst 4 s. */
export function vorschauSpanne(raster) {
  if (raster && raster.intervalS > 0 && raster.beatsPerBar >= 1) return VORSCHAU_TAKTE * raster.beatsPerBar * raster.intervalS;
  return VORSCHAU_OHNE_RASTER_S;
}

/**
 * `jetzt` sind die Pegel der Platten (die Hüllkurven). Neue Trennungen rechnet sie höchstens `budget`; reicht es
 * nicht, gilt der Rest als unbekannt (kein Einsatz).
 */
export function vorschau(r, bytes, s, raster, bodenDb, jetzt, budget, aus, schleife = null) {
  aus.art.fill(0);
  aus.inS.fill(Number.NaN);
  if (!r || !bytes || !(r.C > 0) || !Number.isFinite(s)) return true;
  const spanne = vorschauSpanne(raster);
  const schlagS = raster && raster.intervalS > 0 ? raster.intervalS : 0.5;
  const lauf = Math.max(1, Math.ceil((Math.max(AUS_MIN_S, schlagS) * r.rate) / SPALTE_FRAMES));
  const c0 = Math.floor(spaltenLage(s, r.rate)) + 1;
  // In einer aktiven Schleife kommt nichts hinter ihrem Ende: Die Vorausschau endet an der Spalte vor `bis`.
  const imLoop = schleife && Number.isFinite(schleife.von) && Number.isFinite(schleife.bis) && s >= schleife.von && s < schleife.bis;
  const loopEnde = imLoop ? Math.floor(spaltenLage(schleife.bis, r.rate)) - 1 : Infinity;
  const cEnde = Math.min(r.C - 1, Math.floor(spaltenLage(s + spanne, r.rate)), loopEnde);
  const cLesen = Math.min(r.C - 1, cEnde + lauf);
  let rest = budget;
  let vollstaendig = true;
  // Fehlt eine Spalte oder bleibt sie ungetrennt, gilt die Ebene nicht als still.
  const taktS = raster && raster.intervalS > 0 && raster.beatsPerBar >= 1 ? raster.beatsPerBar * raster.intervalS : STILLE_OHNE_RASTER_S;
  const still = Math.max(lauf, Math.ceil((taktS * r.rate) / SPALTE_FRAMES));
  const schweigt = aus.schweigt.fill(1);
  for (let c = Math.max(0, c0 - still); c < c0; c++) {
    if (!r.getrennt(c)) {
      if (r.da(c) && rest > 0) rest -= 1;
      else { if (r.da(c)) vollstaendig = false; schweigt.fill(0); break; }
    }
    if (!pegelDerSpalte(r, bytes, c, bodenDb, aus.hilf8, aus.pegel)) { schweigt.fill(0); break; }
    for (let i = 0; i < 4; i++) if (aus.pegel[i] >= AUS) schweigt[i] = 0;
  }
  const ein = aus.ein.fill(-1);
  const hoertAuf = aus.hoertAuf.fill(-1);
  const ueber = aus.ueber.fill(0);
  const unter = aus.unter.fill(0);
  const unterAb = aus.unterAb.fill(-1);
  for (let c = c0; c <= cLesen; c++) {
    // Eine Spalte ohne Trennung kostet eine Rechnung aus dem Budget; ist es aufgebraucht, bleibt sie offen (eine Lücke
    // wie eine Spalte, die noch nicht geladen ist: Dort beginnt und endet nichts).
    if (!r.getrennt(c)) {
      if (r.da(c) && rest > 0) rest -= 1;
      else {
        if (r.da(c)) vollstaendig = false;
        ueber.fill(0);
        unter.fill(0);
        continue;
      }
    }
    if (!pegelDerSpalte(r, bytes, c, bodenDb, aus.hilf8, aus.pegel)) { ueber.fill(0); unter.fill(0); continue; }
    for (let i = 0; i < 4; i++) {
      const p = aus.pegel[i];
      ueber[i] = p >= EIN ? ueber[i] + 1 : 0;
      if (unter[i] === 0) unterAb[i] = c;
      unter[i] = p < AUS ? unter[i] + 1 : 0;
      if (ein[i] < 0 && ueber[i] >= 2 && c - 1 <= cEnde) ein[i] = c - 1;
      if (hoertAuf[i] < 0 && unter[i] >= lauf && unterAb[i] <= cEnde) hoertAuf[i] = unterAb[i];
    }
  }
  for (let i = 0; i < 4; i++) {
    if (schweigt[i] && ein[i] >= 0) { aus.art[i] = 1; aus.inS[i] = Math.max(0, spaltenZeit(ein[i], r.rate) - s); }
    else if (jetzt[i] >= EIN && hoertAuf[i] >= 0) { aus.art[i] = -1; aus.inS[i] = Math.max(0, spaltenZeit(hoertAuf[i], r.rate) - s); }
  }
  return vollstaendig;
}

/** Ein Arbeitsfeld für `vorschau`. */
export function neueVorschau() {
  return {
    art: new Int8Array(4), inS: new Float64Array(4), ein: new Int32Array(4), hoertAuf: new Int32Array(4),
    ueber: new Int32Array(4), unter: new Int32Array(4), unterAb: new Int32Array(4), pegel: new Float64Array(4),
    hilf8: new Float64Array(8), schweigt: new Int8Array(4),
  };
}

/** Der Satz zur Vorschau: „setzt in 2 Takten ein“, „hört in 1 Takt auf“, „setzt gleich ein“; ohne Raster in Sekunden. */
export function vorschauText(art, inS, raster) {
  if (!art || !Number.isFinite(inS)) return '';
  let wann;
  if (raster && raster.intervalS > 0 && raster.beatsPerBar >= 1) {
    // Ab knapp einem Takt in Takten (gerundet), darunter in Schlägen, unter einem halben Schlag „gleich“.
    const takte = inS / (raster.beatsPerBar * raster.intervalS);
    const schlaege = Math.round(inS / raster.intervalS);
    if (takte >= 0.95) wann = Math.round(takte) === 1 ? 'in 1 Takt' : `in ${Math.round(takte)} Takten`;
    else if (schlaege >= 1) wann = schlaege === 1 ? 'in 1 Schlag' : `in ${schlaege} Schlägen`;
    else wann = 'gleich';
  } else {
    const sek = Math.round(inS);
    wann = sek >= 1 ? `in ${sek} s` : 'gleich';
  }
  return art > 0 ? `setzt ${wann} ein` : `hört ${wann} auf`;
}

// ── Der Zustand der Ansicht je Bild ────────────────────────────────────────────────────────────────────────────

/** Ein frischer Zustand: alles unbekannt, nichts angeregt, die Ansicht ruht. */
export function neueSchichten() {
  return {
    pegel: new Float64Array(4).fill(Number.NaN),
    zielPegel: new Float64Array(4),
    offen: new Float64Array(4),
    zaehlt: new Float64Array(4),
    form: new Float64Array(4 * FORM_PUNKTE).fill(Number.NaN),
    zielForm: new Float64Array(4 * FORM_PUNKTE),
    anteil: new Float64Array(4).fill(Number.NaN),
    zielAnteil: new Float64Array(4),
    prozent: new Int16Array(4).fill(-1),
    ringe: new Float32Array(2 * RINGE_MAX),
    ringZahl: 0,
    schlaege: new Float32Array(2 * 2),
    kickBlitz: 0,
    schlagBlitz: 0,
    lauf: 0,
    zeitS: 0,
    letzteMs: 0,
    kopfS: Number.NaN,
    abS: -Infinity,
    fehlt: true,
    ruht: true,
    stand: -1,
    vorschauArt: new Int8Array(4),
    vorschauInS: new Float64Array(4),
    vorschauGlut: new Float64Array(4),
    vorschauText: ['', '', '', ''],
    beatPhase: 0,
    mess: neueMessung(),
    vorausFeld: neueVorschau(),
    hilf: new Float64Array(FORM_PUNKTE),
  };
}

/**
 * Ein Bild weiter: Pegel, Form und Anteile am Kopf, die Hüllkurven, die Ringe der Kick, die Blitze, was kommt. Ein
 * Sprung (rückwärts oder weiter als 0,3 s) setzt alles auf die neue Stelle und vergisst die Einsätze davor; im Stand
 * klingen Ringe, Blitze und Glitzern in 150 ms aus.
 *
 * @param {ReturnType<typeof neueSchichten>} z
 * @param {{jetztMs: number, kopfS: number, laeuft: boolean, rechner: Ebenenrechner|null, bytes: Uint8Array|null,
 * bodenDb: number, raster: object|null, ruhig: boolean, schleife?: {von: number, bis: number}|null}} e
 * @returns {boolean} ob sich etwas geändert hat, das man sieht
 */
export function planeSchichten(z, { jetztMs, kopfS, laeuft, rechner, bytes, bodenDb, raster, ruhig, schleife = null }) {
  const dt = z.letzteMs > 0 && Number.isFinite(jetztMs) ? klemme((jetztMs - z.letzteMs) / 1000, 0, 0.25) : 1 / 60;
  if (Number.isFinite(jetztMs)) z.letzteMs = jetztMs;
  const vor = z.kopfS;
  const kopf = Number.isFinite(kopfS) ? kopfS : Number.NaN;
  const sprung = !Number.isFinite(vor) || !Number.isFinite(kopf) || kopf < vor - 1e-3 || kopf - vor > Math.max(0.3, 3 * dt);
  const bewegt = kopf !== vor;
  z.kopfS = kopf;
  if (sprung) {
    // Die Landestelle zählt mit (Loop-Umlauf, Hotcue, Beatjump): Der Einsatz, auf den ein Sprung fällt, steht in der
    // Spalte, deren Mitte vor ihm liegt — ab ihr, ein Bild und eine Spalte vor dem Kopf, zählen Ringe und Blitze.
    z.abS = Number.isFinite(kopf) && rechner ? kopf - dt - SPALTE_FRAMES / rechner.rate : kopf;
    z.pegel.fill(Number.NaN);
    z.form.fill(Number.NaN);
    z.anteil.fill(Number.NaN);
  }
  const datenNeu = rechner ? rechner.stand !== z.stand : z.stand !== -1;
  z.stand = rechner ? rechner.stand : -1;
  const laufZiel = laeuft ? 1 : 0;
  const laufVor = z.lauf;
  z.lauf = laufZiel + (z.lauf - laufZiel) * Math.exp(-dt / (laeuft ? 0.06 : 0.15));
  if (Math.abs(z.lauf - laufZiel) < 0.003) z.lauf = laufZiel;

  const m = z.mess;
  const da = Boolean(rechner && bytes && Number.isFinite(kopf) && amKopf(rechner, bytes, kopf, m));
  z.fehlt = !da;
  if (da) {
    for (let i = 0; i < 4; i++) {
      z.offen[i] = tor(m.zelle[i], bodenDb);
      z.zielPegel[i] = pegelGegenBezug(m.leistung[i], rechner.bezugDb(bandDerEbene(i))) * z.offen[i];
      z.zaehlt[i] = z.offen[i] >= 0.5 && z.zielPegel[i] >= STILL_PEGEL ? 1 : 0;
      formAusLeistung(m.profil, i * FORM_PUNKTE, FORM_SIGMA[i], z.zielForm, z.hilf);
    }
    anteile(m.leistung, z.zaehlt, z.zielAnteil);
  } else {
    z.offen.fill(0);
    z.zielPegel.fill(0);
    z.zielForm.fill(0);
    z.zielAnteil.fill(0);
  }
  let bewegung = 0;
  for (let i = 0; i < 4; i++) {
    const tauAb = ruhig ? Math.max(RUHIG_MIN_S, ABKLINGEN_S[i]) : ABKLINGEN_S[i];
    const tauAn = ruhig ? Math.max(0.12, ANSTIEG_FORM_S[i]) : 0;
    const alt = z.pegel[i];
    z.pegel[i] = huelle(alt, z.zielPegel[i], dt, tauAn, tauAb);
    bewegung = Math.max(bewegung, Math.abs(z.pegel[i] - z.zielPegel[i]), Number.isFinite(alt) ? Math.abs(z.pegel[i] - alt) : 1);
    const tauFormAn = ruhig ? Math.max(0.12, ANSTIEG_FORM_S[i]) : ANSTIEG_FORM_S[i];
    for (let k = i * FORM_PUNKTE; k < (i + 1) * FORM_PUNKTE; k++) {
      const f = z.form[k];
      z.form[k] = huelle(f, z.zielForm[k], dt, tauFormAn, tauAb);
      bewegung = Math.max(bewegung, Math.abs(z.form[k] - z.zielForm[k]));
    }
    const a = z.anteil[i];
    z.anteil[i] = Number.isFinite(a) ? z.zielAnteil[i] + (a - z.zielAnteil[i]) * Math.exp(-dt / ANTEIL_S) : z.zielAnteil[i];
  }
  // Eine Ebene, deren Anteil geglättet unter einem halben Prozent liegt, schweigt auch in der Zahl.
  for (let i = 0; i < 4; i++) if (!z.zaehlt[i] && z.anteil[i] < 0.005) z.anteil[i] = 0;
  prozente(z.anteil, z.prozent);

  // Ringe der Kick und Blitze des Beats.
  z.ringZahl = 0;
  z.kickBlitz = 0;
  z.schlagBlitz = 0;
  if (da && z.lauf > 0) {
    const fenster = kickFensterSpalten(rechner.rate, raster);
    z.ringZahl = ruhig ? 0 : einsaetzeVor(rechner, bytes, BASS, kopf, RING_S, z.abS, z.ringe, RINGE_MAX, fenster);
    const nk = ruhig ? einsaetzeVor(rechner, bytes, BASS, kopf, BLITZ_S, z.abS, z.ringe, 1, fenster) : z.ringZahl;
    if (nk > 0) z.kickBlitz = z.ringe[1] * Math.exp(-z.ringe[0] / 0.12) * z.lauf * (ruhig ? 0.3 : 1);
    if (ruhig) z.ringZahl = 0;
    const ns = einsaetzeVor(rechner, bytes, BEAT, kopf, BLITZ_S, z.abS, z.schlaege, 1);
    if (ns > 0) z.schlagBlitz = z.schlaege[1] * Math.exp(-z.schlaege[0] / 0.08) * z.lauf * (ruhig ? 0.3 : 1);
  }
  if (z.lauf > 0) z.zeitS += dt;

  // Reicht das Budget eines Bilds nicht (nach einem Sprung im Stand), rechnet das nächste weiter.
  const v = z.vorausFeld;
  let vorschauGanz = true;
  if (da) {
    vorschauGanz = vorschau(rechner, bytes, kopf, raster, bodenDb, z.pegel, VORSCHAU_BUDGET, v, schleife);
    const spanne = vorschauSpanne(raster);
    const takt = raster && raster.intervalS > 0 ? raster.intervalS : 0.5;
    z.beatPhase = raster && raster.intervalS > 0 && Number.isFinite(raster.ersterTaktS)
      ? (((kopf - raster.ersterTaktS) / takt) % 1 + 1) % 1
      : ((kopf / takt) % 1 + 1) % 1;
    for (let i = 0; i < 4; i++) {
      z.vorschauArt[i] = v.art[i];
      z.vorschauInS[i] = v.inS[i];
      z.vorschauText[i] = vorschauText(v.art[i], v.inS[i], raster);
      // Der Schein eines Einsatzes: schwach, sobald er angekündigt ist, stärker, je näher er kommt.
      const nah = 1 - klemme(v.inS[i] / spanne, 0, 1);
      z.vorschauGlut[i] = v.art[i] > 0 ? 0.3 + 0.7 * nah * nah : 0;
    }
  } else {
    z.vorschauArt.fill(0);
    z.vorschauGlut.fill(0);
    for (let i = 0; i < 4; i++) z.vorschauText[i] = '';
  }

  const schwingt = z.lauf > 0 || laufVor !== z.lauf;
  z.ruht = !schwingt && bewegung < 0.002 && !laeuft && vorschauGanz;
  return sprung || bewegt || datenNeu || schwingt || bewegung >= 0.002 || !vorschauGanz;
}

// ── Raum, Kamera, Beschriftung ─────────────────────────────────────────────────────────────────────────────────

/**
 * Die Platten in Welteinheiten: Breite (Frequenz quer), Tiefe, senkrechter Abstand, Hub des Kamms bei vollem Pegel,
 * Eckenradius, Dicke der Glaskante; links davon `rand` frei für die Beschriftung. Der Abstand trägt den Blick Schräg
 * (18°) ohne Überdeckung der Flächen: tan 18° · Tiefe 1,3 = 0,42 < 0,7. Im Anflug (30°: 0,75) überdecken sie sich ein
 * wenig — dort sieht man durch das Glas.
 */
export const PLATTE = Object.freeze({ breite: 5.4, tiefe: 1.3, abstand: 0.7, hub: 0.42, ecke: 0.12, dicke: 0.035, rand: 0.62 });
/** Der senkrechte Öffnungswinkel: etwas enger als im Kasten, das Regal wirkt ruhiger. */
export const FOV_SCHICHTEN_RAD = (26 * Math.PI) / 180;

/**
 * Die drei Blicke dieser Ansicht (dieselben Knöpfe): schräg von links vorn (flach genug, dass jeder Kamm als Umriss
 * steht, steil genug für die Ringe auf dem Glas), flach von vorn (die Kämme als reine Kurven), weit von links oben.
 */
export const BLICKE_SCHICHTEN = Object.freeze({
  schraeg: Object.freeze({ azimutGrad: -12, neigungGrad: 18, vorlauf: 0.25 }),
  flach: Object.freeze({ azimutGrad: 0, neigungGrad: 8, vorlauf: 0.25 }),
  anflug: Object.freeze({ azimutGrad: -40, neigungGrad: 30, vorlauf: 0.25 }),
});

/** Die Höhe der Platte i (0 Bass … 3 Höhen) über dem Boden des Regals. */
export function plattenY(i) { return 0.02 + i * PLATTE.abstand; }

/** Hub der Platten je Ebene in Anteilen von `PLATTE.hub`: Die Höhen kräuseln eher, als dass sie heben. */
export const HUB_ANTEIL = Object.freeze([1, 1, 1, 0.7]);

/** Das Regal als Kasten für die Kamera: links der Rand für die Beschriftung, oben der Hub der obersten Platte. */
export function schichtenKasten() {
  return { laenge: PLATTE.rand + PLATTE.breite + 0.1, hoehe: plattenY(3) + PLATTE.hub * HUB_ANTEIL[3] + 0.03, tiefe: PLATTE.tiefe };
}

/** Die Kamera des Regals: dieselbe Rechnung wie der Kasten (welle3d-mathe.js), eingepasst bis 0,9 der Bühne. */
export function schichtenKamera({ azimutGrad, neigungGrad, breitePx, hoehePx }) {
  return kamera({ azimutGrad, neigungGrad, fovYRad: FOV_SCHICHTEN_RAD, breitePx, hoehePx, kasten: schichtenKasten(), rand: 0.9 });
}

/** Mindestabstand zweier Beschriftungen in Pixeln (zwei Zeilen). */
export const ETIKETT_ABSTAND_PX = 34;

/**
 * Wo die Beschriftung jeder Platte steht: rechtsbündig vor ihrer linken Kante, in halber Tiefe, je Ebene `{x, y}` in
 * CSS-Pixeln der Bühne. Kommen sich zwei zu nahe (flacher Blick), rücken sie auseinander, um ihre gemeinsame Mitte.
 */
export function etikettenPlan(mvp, breitePx, hoehePx) {
  const aus = [];
  for (let i = 0; i < 4; i++) {
    const p = projiziere(mvp, PLATTE.rand - 0.12, plattenY(i) + 0.02, PLATTE.tiefe * 0.5, breitePx, hoehePx);
    aus.push({ i, x: p.x, y: p.y, sichtbar: p.sichtbar });
  }
  // Von unten (Bass, größtes y) nach oben: jede höchstens so tief wie die untere minus Abstand.
  for (let runde = 0; runde < 4; runde++) {
    for (let i = 1; i < 4; i++) {
      const unten = aus[i - 1];
      const oben = aus[i];
      const luecke = unten.y - oben.y;
      if (luecke < ETIKETT_ABSTAND_PX) {
        const schub = (ETIKETT_ABSTAND_PX - luecke) / 2;
        unten.y += schub;
        oben.y -= schub;
      }
    }
  }
  for (const e of aus) e.y = klemme(e.y, 14, Math.max(14, hoehePx - 20));
  return aus;
}

// ── Farben ──────────────────────────────────────────────────────────────────────────────────────────────────────

/** OKLab → OKLCh und zurück. */
function lchAus(lab) { return [lab[0], Math.hypot(lab[1], lab[2]), Math.atan2(lab[2], lab[1])]; }
function labAus([L, C, h]) { return [L, C * Math.cos(h), C * Math.sin(h)]; }
const imGamut = (rgb) => rgb.every((x) => x >= -1e-6 && x <= 1 + 1e-6);

/** Eine OKLCh-Farbe als sRGB 0 … 1; liegt sie außerhalb, sinkt die Buntheit, bis sie passt (der Farbton bleibt). */
function srgbAusLch(lch) {
  let [L, C, h] = lch;
  let lin = linearAusOklab(labAus([L, C, h]));
  if (!imGamut(lin)) {
    let unten = 0;
    let oben = C;
    for (let i = 0; i < 24; i++) {
      const mitte = (unten + oben) / 2;
      if (imGamut(linearAusOklab(labAus([L, mitte, h])))) unten = mitte; else oben = mitte;
    }
    C = unten;
    lin = linearAusOklab(labAus([L, C, h]));
  }
  return lin.map((x) => klemme(srgbAusLinear(klemme(x, 0, 1)), 0, 1));
}

const lchVonSrgb = (rgb) => lchAus(oklabAusLinear(rgb.map((x) => linearAusSrgb(klemme(Number(x) || 0, 0, 1)))));

/**
 * Die vier Ebenenfarben aus der Wellenpalette `[tief, mitte, hoch]` (sRGB 0 … 1): Bass tief, Melodie mitte, Höhen hoch —
 * und der Beat dazwischen, auf halbem Weg von tief nach mitte in OKLCh (Helligkeit und Buntheit gemittelt, der Farbton
 * auf dem kürzeren Bogen). Bei Blau-Orange ist das ein Magenta, bei RGB ein Gelb: dieselbe Mischung, die die Welle im
 * Pult zeigt, wo tief und mitte zusammenfallen, aber für jede Palette eine eigene, unterscheidbare Farbe.
 */
export function ebenenFarben(band) {
  const tief = Array.isArray(band?.[0]) ? band[0] : [0.12, 0.37, 1];
  const mitte = Array.isArray(band?.[1]) ? band[1] : [1, 0.54, 0.12];
  const hoch = Array.isArray(band?.[2]) ? band[2] : [0.94, 0.94, 0.94];
  const a = lchVonSrgb(tief);
  const b = lchVonSrgb(mitte);
  let dh = b[2] - a[2];
  if (dh > Math.PI) dh -= 2 * Math.PI;
  if (dh < -Math.PI) dh += 2 * Math.PI;
  const beat = srgbAusLch([(a[0] + b[0]) / 2, (a[1] + b[1]) / 2, a[2] + dh / 2]);
  return [tief.map(Number), beat, mitte.map(Number), hoch.map(Number)];
}

/** Dieselbe Farbe, mindestens so hell, dass sie als Schrift auf dem dunklen Display trägt (OKLab-Helligkeit ≥ 0,8). */
export function schriftFarbe(rgb) {
  const lch = lchVonSrgb(rgb);
  return srgbAusLch([Math.max(0.8, lch[0]), lch[1], lch[2]]);
}

/** `[r, g, b]` 0 … 1 als CSS-Farbe. */
export function cssFarbe(rgb, alpha = 1) {
  const k = (x) => Math.round(klemme(Number(x) || 0, 0, 1) * 255);
  return alpha >= 1 ? `rgb(${k(rgb[0])},${k(rgb[1])},${k(rgb[2])})` : `rgba(${k(rgb[0])},${k(rgb[1])},${k(rgb[2])},${alpha})`;
}
