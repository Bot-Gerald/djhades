// Die Ton-Ebenen der Klangkugel (3D-Ansicht eines Decks, Stil „Kugel“): was am Abspielkopf jetzt klingt.
//
// Reine Rechnung ohne DOM, ohne GL und ohne Zeitgeber.
import { SPALTE_FRAMES, ZEILEN, mitteFrame } from './welle3d-daten.js';

export { ZEILEN };

/** Die Grenzen der Ebenen. */
export const BASS_HZ = 150;
export const HOCH_HZ = 4000;
/** HPSS: halbe Länge des Zeitmedians in Spalten (9 Spalten) und halbe Breite des Frequenzmedians. */
export const ZEIT_HALB = 4;
export const FREQ_HALB_HZ = 91.5;
export const FREQ_HALB_MIN = 2;
export const FREQ_HALB_MAX = 10;
/** Der Exponent der weichen Masken. */
export const MASKE_P = 2;
/** Die Ebenen in fester Reihenfolge. */
export const EBENEN = Object.freeze(['bass', 'beat', 'melodie', 'hoehen']);
/** Auf so viele Breitengrade liegen die Mitten, auf so viele Strahlen je Kronenhälfte die Höhen. */
export const BREITENGRADE = 64;
export const STRAHLEN = 32;
/** Werte je Breitengrad: harmonisch, perkussiv, perkussiv des vorigen Schlags (klingt schnell ab), frei. */
export const BREITEN_WERTE = 4;

/**
 * Das Fenster jeder Ebene auf der Pegelskala: `OBEN_DB` ist „voll“ (dB ihrer Leistung), `FENSTER_DB` darunter liegt
 * „nichts“. `ZEILE_OBEN_DB` ist dasselbe für eine einzelne Zelle (Breitengrad oder Strahl).
 */
export const FENSTER_DB = 30;
export const OBEN_DB = Object.freeze({ bass: 0, beat: -9, melodie: -6, hoehen: -14 });
export const ZEILE_OBEN_DB = Object.freeze({ beat: -22, melodie: -22, hoehen: -40 });

/** Abklingen in Sekunden (1/e), Anstieg sofort — außer der Melodie auf den Breitengraden (weich). */
export const ABKLINGEN_S = Object.freeze({ bass: 0.25, beat: 0.15, melodie: 0.35, hoehen: 0.2 });
export const KICK_ABKLINGEN_S = 0.16;
export const MELODIE_ANSTIEG_S = 0.06;
/** Das Muster des vorigen perkussiven Schlags verschwindet in dieser Zeit (1/e). */
export const ALT_ABKLINGEN_S = 0.07;
export const ANTEIL_S = 0.25;
/** Unter dieser Summenleistung der vier Ebenen (dB) gibt es keinen Anteil: Stille hat keine Zusammensetzung. */
export const ANTEIL_AB_DB = -60;
export const DATEN_S = 0.2;
/**
 * Kick: Anstieg der Bassenergie über beide Spalten davor, von `ab` dB (0) bis `ab + spanne` dB (voll). Auch eine Bassnote
 * zwischen zwei Kicks steigt um 3 … 6 dB.
 */
export const KICK = Object.freeze({ ab: 3, spanne: 9, frei: 6, abstandS: 0.2, fensterSpalten: 1.5, mindestens: 0.25, mindestDb: -18 });
/** Ein neuer perkussiver Schlag (neues Muster der Zacken): Beat-Energie so viele dB über beiden Spalten davor. */
export const SCHLAG_AB_DB = 3;
/**
 * Was kommt: so viele dB über dem Höchstwert des letzten Schlags, mindestens so weit ins Fenster (0 … 1), und im Schlag
 * danach mindestens der Anteil `anteil` der Spalten höchstens `halten` dB unter der Schwelle; nur für Ebenen unter
 * `schwachUnter`; bei `voll` dB Anstieg ist die Stärke 1; gesucht wird `takte` Takte weit.
 */
export const KOMMT = Object.freeze({ anstieg: 9, mindestens: 0.5, halten: 3, anteil: 1 / 3, schwachUnter: 0.4, voll: 18, takte: 2 });
/** Ohne Raster gilt ein Schlag als halbe Sekunde, ein Takt als zwei. */
const SCHLAG_OHNE_RASTER_S = 0.5;
/** Ein Kickring lebt so lange (Millisekunden); höchstens so viele zugleich. */
export const RING_MS = 460;
export const RINGE_MAX = 3;
/** Weiter als so viele Sekunden zwischen zwei Bildern ist kein Lauf, sondern ein Sprung. */
const SPRUNG_S = 0.3;
/** Höchstens so viele überquerte Spalten zählen in einem Bild (nach einem Hänger). */
const UEBERQUERT_MAX = 6;
/** Unter diesem Wert gilt eine Hüllkurve als still (dann ruht die Kugel). */
export const STILL = 0.003;
/** So viele Spalten trennt ein Bild für das Gedächtnis höchstens (die Vorschau füllt sich über wenige Bilder). */
export const GEDAECHTNIS_JE_BILD = 48;

const HZ_MIN = 20;
const FFT = 2048;
const MITTE0 = mitteFrame(0, 0);

function klemme(x, unten, oben) { return Math.min(oben, Math.max(unten, x)); }

/** Die Leistung eines Bytes (−96 … 0 dB über 1 … 255); Byte 0 („fehlt“) hat keine. */
function leistungVon(b) { return b >= 0.5 ? 10 ** (((b / 255) * 96 - 96) / 10) : 0; }
const LEISTUNG = (() => {
  const t = new Float64Array(256);
  for (let b = 1; b < 256; b++) t[b] = leistungVon(b);
  return t;
})();

/** dB einer Leistung, −Infinity ohne. */
export function dbVon(p) { return p > 0 ? 10 * Math.log10(p) : -Infinity; }

/** Ein Wert in dB auf dem Fenster `[oben − FENSTER_DB, oben]`: 0 … 1. */
export function imFenster(db, oben) { return Number.isFinite(db) ? klemme((db - (oben - FENSTER_DB)) / FENSTER_DB, 0, 1) : 0; }

/**
 * Was jede Zeile bei dieser Abtastrate ist: geometrische Mitte in Hz, Bandbreite in Bins (`gewicht`), halbe Breite des
 * Frequenzmedians in Zeilen (`halb`), dazu die erste Zeile der Mitten (`bassBis`) und der Höhen (`hochAb`). Eine Zeile
 * gehört zu der Ebene, in die ihre Mitte fällt; die Kanten sind `zeile_hz` der Engine.
 *
 * @param {number} rate
 */
export function zeilenPlan(rate) {
  const hzMax = Math.floor(rate / 2);
  const hzJeBin = rate / FFT;
  const kante = (z) => HZ_MIN * (hzMax / HZ_MIN) ** (z / ZEILEN);
  const mitte = new Float64Array(ZEILEN);
  const gewicht = new Float64Array(ZEILEN);
  const halb = new Uint8Array(ZEILEN);
  let bassBis = 0;
  let hochAb = ZEILEN;
  for (let z = 0; z < ZEILEN; z++) {
    const u = kante(z);
    const o = kante(z + 1);
    mitte[z] = Math.sqrt(u * o);
    gewicht[z] = (o - u) / hzJeBin;
    halb[z] = klemme(Math.round(FREQ_HALB_HZ / (o - u)), FREQ_HALB_MIN, FREQ_HALB_MAX);
    if (mitte[z] < BASS_HZ) bassBis = z + 1;
    if (mitte[z] >= HOCH_HZ && hochAb === ZEILEN) hochAb = z;
  }
  return Object.freeze({ rate, hzMax, mitte, gewicht, halb, bassBis, hochAb, mitten: hochAb - bassBis, hoehen: ZEILEN - hochAb });
}

/** Felder für die Trennung einer Spalte, einmal angelegt und wiederverwendet. */
export function neueSpalte() {
  return {
    c: -1, nachbarn: 0, da: false,
    energie: new Float64Array(4),
    h: new Float64Array(ZEILEN), p: new Float64Array(ZEILEN), s: new Float64Array(ZEILEN),
  };
}

const zeitFeld = new Float64Array(2 * ZEIT_HALB + 1);
const freqFeld = new Float64Array(2 * FREQ_HALB_MAX + 1);
const nachbarFeld = new Int32Array(2 * ZEIT_HALB + 1);

/** Der Median der ersten `n` Werte (sortiert sie an Ort und Stelle): bei gerader Zahl das Mittel der beiden mittleren. */
function median(werte, n) {
  for (let i = 1; i < n; i++) {
    const x = werte[i];
    let j = i - 1;
    while (j >= 0 && werte[j] > x) { werte[j + 1] = werte[j]; j--; }
    werte[j + 1] = x;
  }
  const h = n >> 1;
  return n % 2 ? werte[h] : (werte[h - 1] + werte[h]) / 2;
}

/** Ob Spalte `c` geladen ist (Byte der ersten Zeile über 0, wie pegelBei und der Spaltenspeicher es halten). */
export function geladen(bytes, C, c) { return c >= 0 && c < C && bytes[c * ZEILEN] > 0; }

/** Wie viele Spalten im Zeitfenster um `c` geladen sind. */
export function nachbarnVon(bytes, C, c) {
  let n = 0;
  for (let k = -ZEIT_HALB; k <= ZEIT_HALB; k++) if (geladen(bytes, C, c + k)) n++;
  return n;
}

/**
 * Eine Spalte trennen: je Zeile die Leistung der Zelle (`s`), in den Mitten ihr harmonischer (`h`) und perkussiver
 * Teil (`p`), und die Leistung der vier Ebenen (`energie`, mit Bandbreite gewogen). Der Median über die Zeit nimmt nur
 * geladene Spalten (`nachbarn` zählt sie). `false`, wenn die Spalte selbst fehlt — dann ist nur `da` geschrieben.
 *
 * @param {number} c
 * @param {ReturnType<typeof zeilenPlan>} plan
 * @param {ReturnType<typeof neueSpalte>} aus
 */
export function trenneSpalte(bytes, C, c, plan, aus) {
  aus.c = c;
  aus.da = false;
  aus.nachbarn = 0;
  if (!bytes || !geladen(bytes, C, c)) return false;
  let n = 0;
  for (let k = -ZEIT_HALB; k <= ZEIT_HALB; k++) if (geladen(bytes, C, c + k)) nachbarFeld[n++] = (c + k) * ZEILEN;
  aus.nachbarn = n;
  const basis = c * ZEILEN;
  const { gewicht, halb, bassBis, hochAb } = plan;
  let bass = 0;
  let beat = 0;
  let melodie = 0;
  let hoehen = 0;
  for (let z = 0; z < ZEILEN; z++) aus.s[z] = LEISTUNG[bytes[basis + z]];
  for (let z = 0; z < bassBis; z++) bass += aus.s[z] * gewicht[z];
  for (let z = bassBis; z < hochAb; z++) {
    for (let i = 0; i < n; i++) zeitFeld[i] = bytes[nachbarFeld[i] + z];
    const harm = leistungVon(median(zeitFeld, n));
    const h = halb[z];
    let m = 0;
    for (let j = Math.max(0, z - h); j <= Math.min(ZEILEN - 1, z + h); j++) freqFeld[m++] = bytes[basis + j];
    const perk = leistungVon(median(freqFeld, m));
    // Leistung statt Betrag: H^p mit p = 2 ist die Leistung des Medians.
    const a = MASKE_P === 2 ? harm : harm ** (MASKE_P / 2);
    const b = MASKE_P === 2 ? perk : perk ** (MASKE_P / 2);
    const anteilH = a + b > 0 ? a / (a + b) : 0.5;
    aus.h[z] = aus.s[z] * anteilH;
    aus.p[z] = aus.s[z] - aus.h[z];
    melodie += aus.h[z] * gewicht[z];
    beat += aus.p[z] * gewicht[z];
  }
  for (let z = hochAb; z < ZEILEN; z++) hoehen += aus.s[z] * gewicht[z];
  aus.energie[0] = bass;
  aus.energie[1] = beat;
  aus.energie[2] = melodie;
  aus.energie[3] = hoehen;
  aus.da = true;
  return true;
}

/** Die Spaltenlage einer Dateisekunde wie in pegelBei. */
export function spaltenLage(s, rate) {
  const lage = (s * rate - MITTE0) / SPALTE_FRAMES;
  const c = Math.floor(lage);
  return { c, w: lage - c };
}

/** Die Dateisekunde der Mitte von Spalte `c`. */
export function spaltenMitteS(c, rate) { return (SPALTE_FRAMES * c + MITTE0) / rate; }

/** Schlag und Takt in Sekunden aus dem Raster der Seite (welle3d-zeit.js, taktRaster); ohne Raster 0,5 und 2 s. */
export function schlagUndTakt(raster) {
  if (raster && raster.intervalS > 0 && raster.beatsPerBar >= 1) return { schlagS: raster.intervalS, taktS: raster.intervalS * raster.beatsPerBar };
  return { schlagS: SCHLAG_OHNE_RASTER_S, taktS: 4 * SCHLAG_OHNE_RASTER_S };
}

/**
 * Ein leerer Zustand der Kugel: alles still, keine Daten, ruhend. `breiten` hält je Breitengrad `BREITEN_WERTE`
 * Zahlen (harmonisch, perkussiv, perkussiv des vorigen Schlags, frei) auf der Skala 0 … 1, `strahlen` je Strahl einen
 * Wert; `kommt` hält höchstens zwei Einsätze der nächsten Takte (`ebene`, `inS`, `staerke`), `kommtAnzahl` wie viele.
 */
export function neueKugel() {
  return {
    bytes: null, C: 0, rate: 0, plan: null,
    // Das Gedächtnis je Spalte: dB der vier Ebenen (NaN = noch nicht getrennt) und die Zahl geladener Nachbarn dabei.
    spaltenDb: null, spaltenNachbarn: null,
    pegel: new Float64Array(4), db: new Float64Array(4).fill(-Infinity), anteil: new Float64Array(4), anteilGilt: false,
    kick: 0, da: false, daten: 0, saat: 0, saatAlt: 0, kickSchlag: Number.NaN, kickZeitS: -Infinity,
    breiten: new Float32Array(BREITENGRADE * BREITEN_WERTE),
    strahlen: new Float32Array(STRAHLEN),
    // Kickringe: Startzeit (ms) und Stärke, die jüngsten zuletzt.
    ringMs: new Float64Array(RINGE_MAX), ringStaerke: new Float64Array(RINGE_MAX), ringe: 0,
    kommt: [{ ebene: 0, inS: 0, staerke: 0 }, { ebene: 0, inS: 0, staerke: 0 }], kommtAnzahl: 0,
    letzteMs: 0, kopfS: Number.NaN, spalte: Number.NaN,
    ruht: true, frisch: true,
    // Arbeitsfelder: die Spalte am Kopf, ihre rechte Nachbarin, eine für überquerte Spalten, die Vorschau.
    a: neueSpalte(), b: neueSpalte(), t: neueSpalte(),
    roh: new Float64Array(ZEILEN), rohH: new Float64Array(ZEILEN), energie: new Float64Array(4),
    zielBreiten: new Float32Array(BREITENGRADE * 2), zielStrahlen: new Float32Array(STRAHLEN), glattFeld: new Float32Array(BREITENGRADE),
    vorschauDb: new Float64Array(0), vorschauKandidaten: [],
  };
}

/** Den Zustand auf einen anderen Track (oder eine andere Fassung seines Speichers) setzen. */
function neuerSpeicher(z, bytes, C, rate) {
  z.bytes = bytes;
  z.C = C;
  z.rate = rate;
  z.plan = bytes && C > 0 && rate > 0 && bytes.length >= C * ZEILEN ? zeilenPlan(rate) : null;
  z.spaltenDb = z.plan ? new Float32Array(C * 4).fill(Number.NaN) : null;
  z.spaltenNachbarn = z.plan ? new Uint8Array(C) : null;
  z.kopfS = Number.NaN;
  z.spalte = Number.NaN;
  z.a.c = -1;
  z.b.c = -1;
}

/**
 * Wo die dB der vier Ebenen einer Spalte im Gedächtnis stehen (Index in `spaltenDb`).
 */
function gedaechtnis(z, c, budget) {
  if (!z.plan || !geladen(z.bytes, z.C, c)) return -1;
  const i = 4 * c;
  const n = nachbarnVon(z.bytes, z.C, c);
  const bekannt = !Number.isNaN(z.spaltenDb[i]);
  if (bekannt && z.spaltenNachbarn[c] === n) return i;
  if (budget.rest <= 0) return bekannt ? i : -1;
  budget.rest--;
  trenneSpalte(z.bytes, z.C, c, z.plan, z.t);
  for (let k = 0; k < 4; k++) z.spaltenDb[i + k] = dbVon(z.t.energie[k]);
  z.spaltenNachbarn[c] = n;
  return i;
}

/** Der Anstieg der Ebene `k` in Spalte `c` über beide Spalten davor in dB, oder null, wenn eine der drei fehlt. */
function anstieg(z, c, k, budget) {
  const j = gedaechtnis(z, c, budget);
  const v1 = gedaechtnis(z, c - 1, budget);
  const v2 = gedaechtnis(z, c - 2, budget);
  if (j < 0 || v1 < 0 || v2 < 0) return null;
  return z.spaltenDb[j + k] - Math.max(z.spaltenDb[v1 + k], z.spaltenDb[v2 + k]);
}

/** Ein Anstieg der Bassenergie in dB auf der Kick-Skala 0 … 1. */
export function kickAus(anstiegDb) {
  return anstiegDb === null || !Number.isFinite(anstiegDb) ? 0 : klemme((anstiegDb - KICK.ab) / KICK.spanne, 0, 1);
}

/** Ob das Raster der Seite die Kicks führen darf: Schlaglänge und erster Takt bekannt, das Tempo nicht unsicher. */
function rasterFuehrt(raster) {
  return Boolean(raster) && raster.intervalS > 0 && Number.isFinite(raster.ersterTaktS) && !raster.unsicher;
}

/**
 * Der Kick, wenn der Kopf die Mitte von Spalte `c` überquert (0 = keiner). Mit Raster: einmal je Schlag, der Anstieg
 * über zwei Spalten (max(L(c), L(c+1)) gegen max(L(c−1), L(c−2))); ohne: der Anstieg dieser Spalte ab `KICK.frei` dB.
 */
function kickBei(z, c, raster, budget) {
  const t = spaltenMitteS(c, z.rate);
  if (rasterFuehrt(raster)) {
    const n = Math.round((t - raster.ersterTaktS) / raster.intervalS);
    const abstandS = Math.abs(t - (raster.ersterTaktS + n * raster.intervalS));
    if (abstandS > (KICK.fensterSpalten * SPALTE_FRAMES) / z.rate || n === z.kickSchlag) return 0;
    const j = gedaechtnis(z, c, budget);
    const v1 = gedaechtnis(z, c - 1, budget);
    const v2 = gedaechtnis(z, c - 2, budget);
    if (j < 0 || v1 < 0 || v2 < 0) return 0;
    const naechste = gedaechtnis(z, c + 1, budget);
    const oben = Math.max(z.spaltenDb[j], naechste >= 0 ? z.spaltenDb[naechste] : -Infinity);
    const a = oben - Math.max(z.spaltenDb[v1], z.spaltenDb[v2]);
    // Der Anstieg muss in dieser Spalte beginnen (sonst wartet der Schlag auf seine nächste Spalte), und der Bass muss laut sein.
    if (!(z.spaltenDb[j] - Math.max(z.spaltenDb[v1], z.spaltenDb[v2]) >= KICK.ab) || !(a >= KICK.ab) || !(oben >= KICK.mindestDb)) return 0;
    z.kickSchlag = n;
    return Math.max(KICK.mindestens, kickAus(a));
  }
  const a = anstieg(z, c, 0, budget);
  const j = gedaechtnis(z, c, budget);
  if (a === null || !(a >= KICK.frei) || !(z.spaltenDb[j] >= KICK.mindestDb) || t - z.kickZeitS < KICK.abstandS) return 0;
  z.kickZeitS = t;
  return kickAus(a);
}

/** Eine Spalte (gemerkt nach Index und Nachbarschaft) in eines der beiden Felder am Kopf trennen. */
function amKopf(z, feld, c) {
  if (feld.c === c && feld.da && feld.nachbarn === nachbarnVon(z.bytes, z.C, c)) return true;
  return trenneSpalte(z.bytes, z.C, c, z.plan, feld);
}

/** Werte je Zeile (`von` … `bis`) linear auf `n` Plätze verteilt; `art` wählt, was je Zeile gilt. */
function verteile(z, n, von, bis, art, w, hatB, ziel, schritt, versatz) {
  const zeilen = bis - von;
  for (let j = 0; j < n; j++) {
    const r = klemme(((j + 0.5) / n) * zeilen - 0.5, 0, zeilen - 1);
    const i = Math.floor(r);
    const t = r - i;
    const a = zellwert(z, art, von + i, w, hatB);
    const b = zellwert(z, art, von + Math.min(zeilen - 1, i + 1), w, hatB);
    ziel[j * schritt + versatz] = a + (b - a) * t;
  }
}

/** Die Gewichte der weichen Melodie über fünf Breitengrade (ein Dreieck); am Rand zählen nur die vorhandenen. */
const MELODIE_GLATT = Object.freeze([1, 2, 3, 2, 1]);

/**
 * Die harmonischen Ziele (gerade Plätze von `feld`) über die Breitengrade weich mischen: Die Bänder der Melodie liegen
 * ruhig statt in Streifen je Halbton, die Lage eines Tons bleibt (das Dreieck ist symmetrisch).
 */
function glaetteMelodie(feld, hilf) {
  for (let j = 0; j < BREITENGRADE; j++) hilf[j] = feld[2 * j];
  for (let j = 0; j < BREITENGRADE; j++) {
    let s = 0;
    let g = 0;
    for (let k = -2; k <= 2; k++) {
      const i = j + k;
      if (i < 0 || i >= BREITENGRADE) continue;
      s += MELODIE_GLATT[k + 2] * hilf[i];
      g += MELODIE_GLATT[k + 2];
    }
    feld[2 * j] = s / g;
  }
}

/** Eine Zelle auf ihrem Fenster: 0 harmonisch (zwischen zwei Spaltenmitten gemischt), 1 perkussiv, 2 hoch. */
function zellwert(z, art, k, w, hatB) {
  if (art === 0) return imFenster(dbVon(z.a.h[k] * (1 - w) + (hatB ? z.b.h[k] * w : 0)), ZEILE_OBEN_DB.melodie);
  if (art === 1) return imFenster(dbVon(z.roh[k]), ZEILE_OBEN_DB.beat);
  return imFenster(dbVon(z.rohH[k]), ZEILE_OBEN_DB.hoehen);
}

/** Eine Hüllkurve mit sofortigem Anstieg (oder `anstiegS`) und Abklingen `abklingenS`; ohne Ziel (`null`) klingt sie ab. */
export function huelle(alt, x, dtS, abklingenS, anstiegS = 0) {
  const ziel = x === null || !Number.isFinite(x) ? 0 : x;
  if (ziel > alt) return anstiegS > 0 ? ziel + (alt - ziel) * Math.exp(-dtS / anstiegS) : ziel;
  return ziel + (alt - ziel) * Math.exp(-dtS / abklingenS);
}

/**
 * Ein Bild der Kugel planen: die Ebenen am Kopf trennen, die Hüllkurven einen Schritt weiter, Kickringe, die Vorschau.
 * Getrennt wird nur, solange das Deck läuft und am Kopf Daten liegen; sonst klingt alles ab, und die Kugel ruht danach.
 *
 * @param {ReturnType<typeof neueKugel>} z
 * @param {{bytes: Uint8Array|null, C: number, rate: number, kopfS: number, laeuft: boolean, jetztMs: number,
 *   raster?: object|null, ruhig?: boolean}} e
 * @returns {boolean} ob das Bild neu gezeichnet werden muss
 */
export function planeKugel(z, { bytes, C, rate, kopfS, laeuft, jetztMs, raster = null, ruhig = false, schleife = null }) {
  if (z.letzteMs > 0 && Number.isFinite(jetztMs) && jetztMs - z.letzteMs > 250) {
    z.breiten.fill(0);
    z.strahlen.fill(0);
    z.pegel.fill(0);
    z.anteil.fill(0);
    z.kick = 0;
  }
  const dtMs = z.letzteMs > 0 && Number.isFinite(jetztMs) ? klemme(jetztMs - z.letzteMs, 0, 250) : 1000 / 60;
  if (Number.isFinite(jetztMs)) z.letzteMs = jetztMs;
  const dt = Math.max(1e-4, dtMs / 1000);
  if (bytes !== z.bytes || C !== z.C || rate !== z.rate) neuerSpeicher(z, bytes, C, rate);
  const warRuhig = z.ruht;
  const budget = { rest: GEDAECHTNIS_JE_BILD };

  const plan = z.plan;
  const lage = plan && Number.isFinite(kopfS) ? spaltenLage(kopfS, rate) : null;
  const c = lage ? klemme(lage.c, 0, C - 1) : -1;
  const da = Boolean(lage) && geladen(bytes, C, c);
  z.da = da;
  const vor = z.spalte;
  const vorS = z.kopfS;
  z.kopfS = Number.isFinite(kopfS) ? kopfS : Number.NaN;
  z.spalte = c;
  // Nach einem Sprung im Lauf (Loop-Umlauf, Hotcue, Beatjump) die Landestelle: die Spalte am Kopf und die davor — der
  // Kick, auf den ein Sprung fällt, löst in der Spalte aus, deren Mitte vor dem Einsatz liegt. Nach einem Sprung darf
  // jeder Schlag wieder stoßen.
  const weiter = laeuft && Number.isFinite(vorS) && kopfS > vorS && kopfS - vorS <= SPRUNG_S && c >= vor;
  const gelandet = laeuft && !weiter && Number.isFinite(vorS);
  const ersteNeue = Math.max(0, weiter ? vor + 1 : gelandet ? c - 1 : c + 1, c - UEBERQUERT_MAX + 1);
  if (!weiter) { z.kickSchlag = Number.NaN; z.kickZeitS = -Infinity; }

  if (laeuft && da && amKopf(z, z.a, c)) {
    const { bassBis, hochAb } = plan;
    // Die Spalte am Kopf (Sample and Hold); Beat und Höhen als Maximum über alle überquerten Spalten.
    z.roh.set(z.a.p);
    z.rohH.set(z.a.s);
    z.energie.set(z.a.energie);
    let kick = 0;
    let schlag = false;
    for (let s = ersteNeue; s <= c; s++) {
      const stoss = kickBei(z, s, raster, budget);
      if (stoss > 0) {
        kick = Math.max(kick, stoss);
        if (!ruhig) neuerRing(z, jetztMs, stoss);
      }
      const beatAnstieg = anstieg(z, s, 1, budget);
      if (beatAnstieg !== null && beatAnstieg >= SCHLAG_AB_DB) schlag = true;
      if (s < c && trenneSpalte(bytes, C, s, plan, z.t)) {
        for (let k = bassBis; k < hochAb; k++) z.roh[k] = Math.max(z.roh[k], z.t.p[k]);
        for (let k = hochAb; k < ZEILEN; k++) z.rohH[k] = Math.max(z.rohH[k], z.t.s[k]);
        z.energie[1] = Math.max(z.energie[1], z.t.energie[1]);
        z.energie[3] = Math.max(z.energie[3], z.t.energie[3]);
      }
    }
    // Die Melodie gleitet zwischen zwei Spaltenmitten (sie ist über 0,4 s gemittelt und darf es).
    const hatB = c + 1 < C && amKopf(z, z.b, c + 1);
    const w = hatB ? klemme(lage.w, 0, 1) : 0;
    // Ein neuer Schlag: Das Muster der Zacken wechselt, das alte klingt schnell ab (Kanal 2).
    if (schlag) {
      for (let j = 0; j < BREITENGRADE; j++) z.breiten[j * BREITEN_WERTE + 2] = z.breiten[j * BREITEN_WERTE + 1];
      z.saatAlt = z.saat;
      z.saat = (c * 7919) % 997;
    }
    verteile(z, BREITENGRADE, bassBis, hochAb, 0, w, hatB, z.zielBreiten, 2, 0);
    glaetteMelodie(z.zielBreiten, z.glattFeld);
    verteile(z, BREITENGRADE, bassBis, hochAb, 1, w, hatB, z.zielBreiten, 2, 1);
    verteile(z, STRAHLEN, hochAb, ZEILEN, 2, w, hatB, z.zielStrahlen, 1, 0);
    for (let j = 0; j < BREITENGRADE; j++) {
      const o = j * BREITEN_WERTE;
      z.breiten[o] = huelle(z.breiten[o], z.zielBreiten[2 * j], dt, ABKLINGEN_S.melodie, MELODIE_ANSTIEG_S);
      z.breiten[o + 1] = huelle(z.breiten[o + 1], z.zielBreiten[2 * j + 1], dt, ABKLINGEN_S.beat);
      z.breiten[o + 2] = huelle(z.breiten[o + 2], null, dt, ALT_ABKLINGEN_S);
    }
    for (let j = 0; j < STRAHLEN; j++) z.strahlen[j] = huelle(z.strahlen[j], z.zielStrahlen[j], dt, ABKLINGEN_S.hoehen);
    let summe = 0;
    for (let k = 0; k < 4; k++) {
      const db = dbVon(z.energie[k]);
      z.db[k] = db;
      z.pegel[k] = huelle(z.pegel[k], imFenster(db, OBEN_DB[EBENEN[k]]), dt, ABKLINGEN_S[EBENEN[k]]);
      summe += z.a.energie[k];
    }
    // Anteile erst ab ANTEIL_AB_DB Summenleistung: Bei digitaler Stille hieße das Grundrauschen sonst „Höhen 82 %“.
    z.anteilGilt = summe > 0 && dbVon(summe) >= ANTEIL_AB_DB;
    for (let k = 0; k < 4; k++) z.anteil[k] = huelle(z.anteil[k], z.anteilGilt ? z.a.energie[k] / summe : null, dt, ANTEIL_S, ANTEIL_S);
    z.kick = huelle(z.kick, kick, dt, ruhig ? 2 * KICK_ABKLINGEN_S : KICK_ABKLINGEN_S);
    z.daten = huelle(z.daten, 1, dt, DATEN_S, DATEN_S);
  } else {
    for (let j = 0; j < BREITENGRADE * BREITEN_WERTE; j++) {
      const art = j % BREITEN_WERTE;
      const ab = art === 0 ? ABKLINGEN_S.melodie : art === 2 ? ALT_ABKLINGEN_S : ABKLINGEN_S.beat;
      z.breiten[j] = huelle(z.breiten[j], null, dt, ab);
    }
    for (let j = 0; j < STRAHLEN; j++) z.strahlen[j] = huelle(z.strahlen[j], null, dt, ABKLINGEN_S.hoehen);
    for (let k = 0; k < 4; k++) {
      z.pegel[k] = huelle(z.pegel[k], null, dt, ABKLINGEN_S[EBENEN[k]]);
      z.anteil[k] = huelle(z.anteil[k], null, dt, ANTEIL_S);
    }
    z.kick = huelle(z.kick, null, dt, KICK_ABKLINGEN_S);
    z.db.fill(-Infinity);
    // Ohne Daten am Kopf weicht die Farbe; ein stehendes Deck mit Daten behält sie (nur der Klang fehlt).
    z.daten = huelle(z.daten, da ? 1 : 0, dt, DATEN_S, DATEN_S);
  }
  // Abgelaufene Ringe fallen vorn heraus (die jüngsten stehen hinten).
  while (z.ringe > 0 && !(jetztMs - z.ringMs[0] < RING_MS && jetztMs >= z.ringMs[0])) {
    z.ringMs.copyWithin(0, 1);
    z.ringStaerke.copyWithin(0, 1);
    z.ringe--;
  }
  if (plan && lage) vorschau(z, c, kopfS, raster, budget, schleife);
  else z.kommtAnzahl = 0;
  // Reichte das Budget dieses Bilds nicht für alle Spalten (nach einem Sprung im Stand braucht die Vorschau rund 100),
  // ist sie noch unvollständig: Dann ruht die Kugel nicht, und das nächste Bild rechnet weiter — sonst stünden Ring und
  // Satz „Bass in 1,5 T“ erst beim Play.
  const offen = budget.rest <= 0;

  // Ruhe: nichts läuft, jede Hüllkurve still, kein Ring mehr unterwegs, die Vorschau fertig gerechnet.
  let groesste = z.kick;
  for (let k = 0; k < 4; k++) groesste = Math.max(groesste, z.pegel[k], z.anteil[k]);
  for (let j = 0; j < z.breiten.length; j++) groesste = Math.max(groesste, z.breiten[j]);
  for (let j = 0; j < STRAHLEN; j++) groesste = Math.max(groesste, z.strahlen[j]);
  const datenRuht = Math.abs(z.daten - (da ? 1 : 0)) < STILL;
  z.ruht = !laeuft && groesste < STILL && z.ringe === 0 && datenRuht && !offen;
  if (z.ruht) {
    z.breiten.fill(0);
    z.strahlen.fill(0);
    z.pegel.fill(0);
    z.anteil.fill(0);
    z.kick = 0;
    z.daten = da ? 1 : 0;
  }
  const frisch = z.frisch;
  z.frisch = false;
  return frisch || !z.ruht || !warRuhig;
}

function neuerRing(z, ms, staerke) {
  if (z.ringe === RINGE_MAX) {
    z.ringMs.copyWithin(0, 1);
    z.ringStaerke.copyWithin(0, 1);
    z.ringe--;
  }
  z.ringMs[z.ringe] = ms;
  z.ringStaerke[z.ringe] = staerke;
  z.ringe++;
}

/**
 * Was in den nächsten `KOMMT.takte` Takten einsetzt, nach `z.kommt` (höchstens zwei, der früheste zuerst): je gerade
 * schwacher Ebene die erste Spalte `KOMMT.anstieg` dB über ihrem Höchstwert des letzten Schlags und mindestens
 * `KOMMT.mindestens` in ihrem Fenster, in deren folgendem Schlag mindestens `KOMMT.anteil` der Spalten höchstens
 * `KOMMT.halten` dB darunter liegen. Fehlende Spalten zählen als still: Aus fehlenden Daten kommt nichts.
 */
function vorschau(z, c, kopfS, raster, budget, schleife = null) {
  const { schlagS, taktS } = schlagUndTakt(raster);
  const spalteS = SPALTE_FRAMES / z.rate;
  const schlag = Math.max(1, Math.round(schlagS / spalteS));
  const von = Math.max(0, c - schlag);
  const ende = Math.min(z.C - 1, c + Math.ceil((KOMMT.takte * taktS) / spalteS) + schlag);
  const n = ende - von + 1;
  if (z.vorschauDb.length < 4 * n) z.vorschauDb = new Float64Array(4 * n);
  const f = z.vorschauDb;
  for (let s = von; s <= ende; s++) {
    const i = gedaechtnis(z, s, budget);
    for (let k = 0; k < 4; k++) f[4 * (s - von) + k] = i >= 0 ? z.spaltenDb[i + k] : -Infinity;
  }
  z.kommtAnzahl = 0;
  const kandidaten = z.vorschauKandidaten;
  kandidaten.length = 0;
  // In einer aktiven Schleife kommt nichts hinter ihrem Ende: Einsätze nur bis zur Spalte vor `bis`.
  const imLoop = schleife && Number.isFinite(schleife.von) && Number.isFinite(schleife.bis) && kopfS >= schleife.von && kopfS < schleife.bis;
  const loopEnde = imLoop ? spaltenLage(schleife.bis, z.rate).c - 1 : Infinity;
  const letzte = Math.min(ende - schlag + 1, c + Math.ceil((KOMMT.takte * taktS) / spalteS), loopEnde);
  for (let k = 0; k < 4; k++) {
    if (z.pegel[k] >= KOMMT.schwachUnter && z.daten > 0.5) continue;
    let jetztMax = -Infinity;
    for (let s = von; s <= c; s++) jetztMax = Math.max(jetztMax, f[4 * (s - von) + k]);
    const oben = OBEN_DB[EBENEN[k]];
    const schwelle = Math.max(jetztMax + KOMMT.anstieg, oben - FENSTER_DB * (1 - KOMMT.mindestens));
    // Der Einsatz: die erste Spalte über der Schwelle, in deren folgendem Schlag mindestens `KOMMT.anteil` der Spalten
    // höchstens `KOMMT.halten` dB darunter liegen (gleitend gezählt) — ein einzelner Ausreißer setzt nichts ein, ein
    // Kick ohne Sub (laut nur in den Spalten nach dem Schlag) schon. Die Stärke kommt aus dem Mittel der Leistung.
    const halten = schwelle - KOMMT.halten;
    const noetig = Math.ceil(KOMMT.anteil * schlag);
    let summe = 0;
    let zahl = 0;
    for (let t = c + 1; t < c + 1 + schlag && t <= ende; t++) {
      summe += leistungAus(f[4 * (t - von) + k]);
      if (f[4 * (t - von) + k] >= halten) zahl++;
    }
    for (let s = c + 1; s <= letzte; s++) {
      if (s > c + 1) {
        const alt = f[4 * (s - 1 - von) + k];
        summe -= leistungAus(alt);
        if (alt >= halten) zahl--;
        const neu = s + schlag - 1;
        if (neu <= ende) {
          summe += leistungAus(f[4 * (neu - von) + k]);
          if (f[4 * (neu - von) + k] >= halten) zahl++;
        }
      }
      if (!(f[4 * (s - von) + k] >= schwelle)) continue;
      const mittel = dbVon(Math.max(0, summe) / schlag);
      if (zahl >= noetig) {
        const inS = spaltenMitteS(s, z.rate) - kopfS;
        const basis = Number.isFinite(jetztMax) ? jetztMax : oben - FENSTER_DB;
        if (inS > 0) kandidaten.push(k, inS, klemme((mittel - basis) / KOMMT.voll, 0, 1));
        break;
      }
    }
  }
  // Höchstens zwei, der früheste zuerst (die Kandidaten stehen zu dreien: Ebene, Sekunden, Stärke).
  for (let runde = 0; runde < 2; runde++) {
    let best = -1;
    for (let i = 0; i < kandidaten.length; i += 3) if (kandidaten[i] >= 0 && (best < 0 || kandidaten[i + 1] < kandidaten[best + 1])) best = i;
    if (best < 0) break;
    const ziel = z.kommt[z.kommtAnzahl++];
    ziel.ebene = kandidaten[best];
    ziel.inS = kandidaten[best + 1];
    ziel.staerke = kandidaten[best + 2];
    kandidaten[best] = -1;
  }
}

function leistungAus(db) { return Number.isFinite(db) ? 10 ** (db / 10) : 0; }
