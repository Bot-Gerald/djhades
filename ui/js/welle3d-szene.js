// Die Szene der 3D-Ansicht eines Decks: Kasten, Blicke, Abbildungen, Wände und die Pläne je Bild.
//
// Reine Rechnung ohne DOM.
import { projiziere } from './welle3d-mathe.js';
import { SPALTE_FRAMES, ZEILEN, stufeFuer } from './welle3d-daten.js';

export { ZEILEN };

/** Der Kasten in Welteinheiten. Die Kamera passt sich ihm an, nicht umgekehrt. */
export const KASTEN = Object.freeze({ laenge: 3.0, hoehe: 0.6, tiefe: 1.2 });
/** Senkrechter Öffnungswinkel der Kamera, wenn ein Blick keinen eigenen nennt. */
export const FOV_Y_RAD = 30 * Math.PI / 180;
/**
 * Die drei Blicke; `vorlauf` ist der Anteil der Spanne links vom Kopf beim Mitlaufen, `fovGrad` der senkrechte
 * Öffnungswinkel. Flach wird mit 14° die Kick-Skyline ohne Versatz. Mit Vorlauf 0,15 liegen von 16 Takten knapp 14
 * voraus.
 */
export const BLICKE = Object.freeze({
  schraeg: Object.freeze({ azimutGrad: 12, neigungGrad: 30, vorlauf: 0.15, fovGrad: 20 }),
  flach: Object.freeze({ azimutGrad: 0, neigungGrad: 4, vorlauf: 0.15, fovGrad: 14 }),
  anflug: Object.freeze({ azimutGrad: -90, neigungGrad: 16, vorlauf: 0.04, fovGrad: 30 }),
});

/** Der senkrechte Öffnungswinkel eines Blicks in Radiant (`FOV_Y_RAD` für einen unbekannten). */
export function fovFuer(blick) {
  const grad = BLICKE[blick]?.fovGrad;
  return Number.isFinite(grad) && grad > 0 ? (grad * Math.PI) / 180 : FOV_Y_RAD;
}
/** Wie weit sich die Kamera drehen und neigen lässt. */
export const GRENZEN = Object.freeze({ azimutMin: -100, azimutMax: 60, neigungMin: 4, neigungMax: 80 });
export const BODEN_STUFEN = Object.freeze([-96, -84, -72, -60, -48]), BODEN_VORGABE = -72, HZ_MIN = 20;

/** Ein leerer Markenplatz liegt so weit links, dass ihn kein Fragment trifft. */
const LEER_REL_S = -1e6;
/** „Ohne Ende“ für den Shader: eine große Zahl statt Infinity. */
const GROSS = 1e9;
const GRAT_WEITE_MAX = 64;
/** Abstand eines Etiketts von seiner Kante, in Pixeln. */
const ABSTAND_SEITE = 8;
const UNTER_KANTE = 14;
/**
 * Die Rangfolge im Kollisionsfilter (1 gewinnt): Bandnamen und Phrasenanfänge zuerst, dann die übrigen Taktzahlen,
 * zuletzt die Pegel — ein DJ sucht Bass, Takt und Phrase, keine dB-Zahl.
 */
const BAND_STAERKE = 1;
const WERT_STAERKE_MAX = 0.95;
const TAKT_STAERKE = 0.75;
const PEGEL_STAERKE = 0.6;
/** Takte je Phrase: Harter Techno baut in 16 Takten (dieselbe Gliederung wie das Lineal der Zeitachse). */
export const PHRASE_TAKTE = 16;
/** Höchstens so viele Taktzahlen stehen in der Sicht; dazwischen tragen die Linien auf der Fläche die Takte. */
const TAKTZAHLEN_MAX = 5;
/** So viele Pixel liegen mindestens zwischen zwei Taktzahlen an der Zeitkante. */
const TAKTZAHL_PX = 44;
/** Die Bandgrenzen der Wellenfarben (wie `bandZeilen`) und die drei Namen der Bänder. */
const GRENZE_TIEF_HZ = 600;
const GRENZE_HOCH_HZ = 4000;
const BAND_NAMEN = Object.freeze(['Bass', 'Mitten', 'Höhen']);

function klemme(x, unten, oben) { return Math.min(oben, Math.max(unten, x)); }

/** Die Kamera in ihren Grenzen. */
export function klemmeKamera({ azimutGrad, neigungGrad }) {
  return {
    azimutGrad: klemme(azimutGrad, GRENZEN.azimutMin, GRENZEN.azimutMax),
    neigungGrad: klemme(neigungGrad, GRENZEN.neigungMin, GRENZEN.neigungMax),
  };
}

/** Das Byte, das ein dB-Wert in der Abbildung der Engine hätte (−96 dB = 0, 0 dB = 255), ungerundet. */
function byteFuerDb(db) { return ((db + 96) / 96) * 255; }

/** Das Byte des Bodens: `(boden + 96) / 96 · 255` — so bekommt es der Shader als `uBodenByte`. */
export function bodenByte(bodenDb) { return byteFuerDb(bodenDb); }

/**
 * Die Höhe 0 … 1 eines Bytes, genau wie `hBei()` im Shader: Byte unter 0,5 (fehlt) ist 0, sonst linear in dB
 * zwischen Boden und 0 dBFS.
 *
 * @param {number} b Byte 0 … 255
 * @param {number} bodenDb
 * @returns {number}
 */
export function hoeheAusByte(b, bodenDb) {
  if (b < 0.5) return 0;
  const bb = bodenByte(bodenDb);
  return klemme((b - bb) / (255 - bb), 0, 1);
}

/** Die Zeilenkoordinate einer Frequenz (0 = 20 Hz, 128 = hzMax), wie `zeile_hz` der Engine umgekehrt. */
export function zeileFuerHz(hz, hzMax) {
  return (ZEILEN * Math.log(hz / HZ_MIN)) / Math.log(hzMax / HZ_MIN);
}

/** Die Frequenz an einer Zeilenkoordinate: `20 · (hzMax / 20)^(zeile / 128)`. */
export function hzFuerZeile(zeile, hzMax) {
  return HZ_MIN * (hzMax / HZ_MIN) ** (zeile / ZEILEN);
}

/** Die Tiefe einer Frequenz in der Welt: `ln(f / 20) / ln(hzMax / 20) · T`. */
export function zWeltFuerHz(hz, hzMax, tiefe = KASTEN.tiefe) {
  return (Math.log(hz / HZ_MIN) / Math.log(hzMax / HZ_MIN)) * tiefe;
}

/**
 * Wo die Farbzonen wechseln: bei 600 Hz und 4 kHz (die Bandgrenzen der Wellenfarben der Engine), weich über
 * ±¼ Oktave. Alles in Zeilenkoordinaten.
 *
 * @param {number} hzMax
 * @returns {{tiefMitte: number, mitteHoch: number, weich: number}}
 */
export function bandZeilen(hzMax) {
  return {
    tiefMitte: zeileFuerHz(GRENZE_TIEF_HZ, hzMax),
    mitteHoch: zeileFuerHz(GRENZE_HOCH_HZ, hzMax),
    weich: ZEILEN / Math.log2(hzMax / HZ_MIN) / 4,
  };
}

/**
 * Die drei Bänder mit Namen, wie ein DJ sie nennt: „Bass“ unter 600 Hz, „Mitten“ bis 4 kHz, „Höhen“ darüber — je in
 * der (geometrischen) Mitte ihres Bands, mit Frequenz, Tiefe in der Welt und `band` 0 … 2 für die Farbe. Die Grenzen
 * selbst (`grenzen`) sind die Farbwechsel; der Kasten zeichnet sie am Boden.
 *
 * @param {number} hzMax
 * @returns {{namen: {text: string, band: number, hz: number, z: number}[], grenzen: {hz: number, z: number}[]}}
 */
export function bandNamen(hzMax) {
  const oben = Number.isFinite(hzMax) && hzMax > GRENZE_HOCH_HZ ? hzMax : 24000;
  const kanten = [HZ_MIN, GRENZE_TIEF_HZ, GRENZE_HOCH_HZ, oben];
  const namen = BAND_NAMEN.map((text, band) => {
    const hz = Math.sqrt(kanten[band] * kanten[band + 1]);
    return { text, band, hz, z: zWeltFuerHz(hz, oben) };
  });
  const grenzen = [GRENZE_TIEF_HZ, GRENZE_HOCH_HZ].map((hz) => ({ hz, z: zWeltFuerHz(hz, oben) }));
  return { namen, grenzen };
}

const HZ_WERTE = [50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000];

/** Die beschrifteten Frequenzen unter `hzMax`, mit Text („1k“) und Tiefe in der Welt. */
export function hzTicks(hzMax) {
  return HZ_WERTE.filter((hz) => hz < hzMax).map((hz) => ({
    hz,
    text: hz >= 1000 ? `${hz / 1000}k` : String(hz),
    z: zWeltFuerHz(hz, hzMax),
  }));
}

export function dbTicks(bodenDb, schritt = 12) {
  const aus = [];
  const s = Number.isFinite(schritt) && schritt > 0 ? schritt : 12;
  for (let db = 0; db >= bodenDb - 1e-9; db -= s) {
    aus.push({ db, text: db === 0 ? '0' : `−${-db}`, y: hoeheAusByte(byteFuerDb(db), bodenDb) * KASTEN.hoehe });
  }
  return aus;
}

/**
 * Welche Wände die Kamera vor sich hat: die Rückwand und die Seitenwand, die von ihr abgewandt sind —
 * nur diese verdecken nichts.
 *
 * @param {number[]} auge
 * @param {{laenge: number, tiefe: number}} [kasten]
 * @returns {{zWand: number, xWand: number}}
 */
export function waende(auge, kasten = KASTEN) {
  return {
    zWand: auge[2] > kasten.tiefe / 2 ? 0 : kasten.tiefe,
    xWand: auge[0] > kasten.laenge / 2 ? 0 : kasten.laenge,
  };
}

function spaltenDerStufe(spalten, stufe) {
  return Array.isArray(spalten) ? spalten[stufe] : Math.ceil(spalten / 2 ** stufe);
}

/**
 * Das Gitter der Fläche für ein Bild. Die Ecken gehören festen Datenspalten (Spaltenanker): Beim Rollen wandern
 * sie mit, statt durch die Daten zu gleiten. An beiden Kastenkanten wird zwischen zwei Spalten auf die Kante
 * gemischt (`schnitt`, je Seite `{relS, cA, cB, w}`).
 *
 * @param {object} p
 * @param {{anfangS: number, spanneS: number}} p.sicht
 * @param {number} p.rate Abtastrate
 * @param {number} p.nMax Gitterpunkte über die Spanne (aus der Qualitätsstufe)
 * @returns {{stufe: number, morph: number, basis: number, letzte: number, punkte: number, basisRelS: number,
 * spalteS: number, spanneS: number, schnitt: {relS: number, cA: number, cB: number, w: number}[]}|null}
 */
export function gitterPlan({ sicht, rate, spalten, nMax }) {
  if (!sicht || !(sicht.spanneS > 0) || !(rate > 0)) return null;
  const { stufe, morph } = stufeFuer((sicht.spanneS * rate) / SPALTE_FRAMES, nMax);
  const faktor = 2 ** stufe;
  const fk = faktor * SPALTE_FRAMES;
  const versatz = faktor * 1024 - 256;
  const ck = spaltenDerStufe(spalten, stufe);
  if (!(ck >= 2)) return null;
  const basis = Math.max(0, Math.floor((sicht.anfangS * rate - versatz) / fk));
  const letzte = Math.min(ck - 1, Math.ceil(((sicht.anfangS + sicht.spanneS) * rate - versatz) / fk));
  const punkte = letzte - basis + 1;
  if (punkte < 2) return null;
  const basisRelS = (fk * basis + versatz) / rate - sicht.anfangS;
  const spalteS = fk / rate;
  const links = basisRelS < 0
    ? { relS: 0, cA: basis, cB: basis + 1, w: klemme(-basisRelS / spalteS, 0, 1) }
    : { relS: basisRelS, cA: basis, cB: basis, w: 0 };
  const relLetzte = basisRelS + (letzte - basis) * spalteS;
  const rechts = relLetzte > sicht.spanneS
    ? { relS: sicht.spanneS, cA: letzte, cB: letzte - 1, w: klemme((relLetzte - sicht.spanneS) / spalteS, 0, 1) }
    : { relS: relLetzte, cA: letzte, cB: letzte, w: 0 };
  return { stufe, morph, basis, letzte, punkte, basisRelS, spalteS, spanneS: sicht.spanneS, schnitt: [links, rechts] };
}

/**
 * Die Grate im Stil „Linien“.
 *
 * Die Felder heißen wie die Uniforms ohne `uGrat`: `stufe` → uGratStufe, `buendel` → uGratBuendel, `erste` →
 * uGratErste (in Spalten der Gratstufe), `paritaet` → uGratParitaet, `ersteRelS` → uGratErsteRelS, `abstandS` →
 * uGratAbstandS, `feinAnteil` → uFeinAnteil; `anzahl` ist die Zahl der Instanzen.
 *
 * @param {object} p
 * @param {{anfangS: number, spanneS: number}} p.sicht
 * @param {number} p.rate
 * @param {number} p.pxJeSekundeVorn Pixel je Sekunde an der Vorderkante in Bildmitte
 * @param {number} [p.mindestPx] kleinster Abstand zweier Grate in Pixeln
 * @returns {{stufe: number, buendel: number, erste: number, paritaet: number, ersteRelS: number, abstandS: number,
 * feinAnteil: number, anzahl: number, weite: number, erste0: number}|null}
 */
export function gratPlan({ sicht, rate, spalten0, pxJeSekundeVorn, mindestPx = 6 }) {
  if (!sicht || !(sicht.spanneS > 0) || !(rate > 0) || !(spalten0 >= 1)) return null;
  const spaltePx = (pxJeSekundeVorn * SPALTE_FRAMES) / rate;
  if (!(spaltePx > 0)) return null;
  const q = mindestPx / spaltePx;
  let weite = 1;
  while (weite * 2 <= q && weite < GRAT_WEITE_MAX) weite *= 2;
  const feinAnteil = q <= 1 ? 1 : klemme(2 - q / weite, 0, 1);
  let stufe = 0;
  while (stufe < 3 && 2 ** (stufe + 1) <= weite) stufe += 1;
  const buendel = weite / 2 ** stufe;
  const erste0 = Math.max(0, Math.floor((sicht.anfangS * rate) / SPALTE_FRAMES / weite) * weite);
  if (erste0 >= spalten0) return null;
  const abstandS = (weite * SPALTE_FRAMES) / rate;
  const ersteRelS = (SPALTE_FRAMES * erste0 + 1024 * weite - 256) / rate - sicht.anfangS;
  const anzahl = Math.min(Math.ceil(sicht.spanneS / abstandS) + 1, Math.ceil((spalten0 - erste0) / weite));
  return {
    stufe, buendel, erste: erste0 / 2 ** stufe, paritaet: (erste0 / weite) & 1,
    ersteRelS, abstandS, feinAnteil, anzahl, weite, erste0,
  };
}

/**
 * Wo die Jetzt-Kurve liegt: die Gitterspalte der Flächenstufe links vom Kopf und der Anteil bis zur nächsten.
 * Außerhalb der Sicht gibt es keine. Vor der ersten und hinter der letzten Spaltenmitte gilt der Randwert.
 *
 * @returns {{spalte: number, w: number, relS: number}|null}
 */
export function jetztPlan({ kopfS, sicht, rate, stufe, spalten }) {
  if (!sicht || !(rate > 0) || !Number.isFinite(kopfS)) return null;
  const relS = kopfS - sicht.anfangS;
  if (relS < 0 || relS > sicht.spanneS) return null;
  const k = Number.isInteger(stufe) ? stufe : 0;
  const faktor = 2 ** k;
  const fk = faktor * SPALTE_FRAMES;
  const versatz = faktor * 1024 - 256;
  const ck = spaltenDerStufe(spalten, k);
  if (!(ck >= 2)) return null;
  let spalte = Math.floor((kopfS * rate - versatz) / fk);
  let w = (kopfS * rate - (fk * spalte + versatz)) / fk;
  if (spalte < 0) {
    spalte = 0;
    w = 0;
  } else if (spalte > ck - 2) {
    spalte = ck - 2;
    w = 1;
  }
  return { spalte, w, relS };
}

/** Eine Farbe als `[r, g, b]` in 0 … 1 — aus einer Liste oder aus „#rrggbb“ (so stehen die Hotcue-Farben). */
function alsRgb(farbe) {
  if (Array.isArray(farbe) || ArrayBuffer.isView(farbe)) return [Number(farbe[0]) || 0, Number(farbe[1]) || 0, Number(farbe[2]) || 0];
  const m = typeof farbe === 'string' ? /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(farbe.trim()) : null;
  if (m) return [parseInt(m[1], 16) / 255, parseInt(m[2], 16) / 255, parseInt(m[3], 16) / 255];
  return [1, 1, 1];
}

/**
 * Die sechzehn Markenplätze des Landschaftsshaders, fest belegt: 0–7 Hotcues (`farben.hotcue[i]`, volle Stärke),
 * 8 Cue (`farben.schrift`, 0,5), 9–13 die fünf Titelmarken am nächsten zum Kopf (`farben.gedaempft`, 0,6), 14
 * Ziel (`farben.ziel`, 0,9), 15 Landestelle (`farben.ziel`, 0,45). Je Platz `[r, g, b, relS]`; leer heißt `relS
 * = −1e6` und Stärke 0. Farben dürfen `[r, g, b]` (0 … 1) oder „#rrggbb“ sein.
 *
 * @returns {{marke: Float32Array, staerke: Float32Array}}
 */
export function markenPacken({ deck, zielS, landungS, titelMarken, sichtAnfangS, kopfS, farben }) {
  const marke = new Float32Array(64);
  const staerke = new Float32Array(16);
  for (let i = 0; i < 16; i++) marke[i * 4 + 3] = LEER_REL_S;
  const anfang = Number.isFinite(sichtAnfangS) ? sichtAnfangS : 0;
  const setze = (platz, s, farbe, st) => {
    if (!Number.isFinite(s)) return;
    const [r, g, b] = alsRgb(farbe);
    marke[platz * 4] = r;
    marke[platz * 4 + 1] = g;
    marke[platz * 4 + 2] = b;
    marke[platz * 4 + 3] = s - anfang;
    staerke[platz] = st;
  };
  const hotcues = Array.isArray(deck?.hotcues) ? deck.hotcues : [];
  for (let i = 0; i < 8; i++) setze(i, hotcues[i], farben?.hotcue?.[i], 1);
  setze(8, deck?.cueS, farben?.schrift, 0.5);
  const liste = Array.isArray(titelMarken) ? titelMarken : Array.isArray(deck?.titelMarken) ? deck.titelMarken : [];
  const naechste = liste
    .map((m, index) => ({ s: Number(m?.s), index }))
    .filter((m) => Number.isFinite(m.s))
    .map((m) => ({ ...m, abstand: Number.isFinite(kopfS) ? Math.abs(m.s - kopfS) : m.s }))
    .sort((a, b) => a.abstand - b.abstand || a.index - b.index)
    .slice(0, 5);
  naechste.forEach((m, j) => setze(9 + j, m.s, farben?.gedaempft, 0.6));
  setze(14, zielS, farben?.ziel, 0.9);
  setze(15, landungS, farben?.ziel, 0.45);
  return { marke, staerke };
}

/** Der erste Anfang einer Periode ab `ursprung`, der höchstens bei `s` liegt, relativ zu `s` — in (−periode, 0]. */
function anfangDavor(ursprung, periode, s) {
  let rel = ursprung + Math.floor((s - ursprung) / periode) * periode - s;
  if (rel > 0) rel -= periode;
  if (rel <= -periode) rel += periode;
  return rel;
}

/**
 * Das Raster für die Shader, relativ zum Sichtanfang. Ein unsicheres Raster ist überall blass: Dann liegt `gewissBisRelS` vor
 * der Sicht. Ohne Raster ist `an` 0 und die übrigen Werte sind harmlose Einsen (keine Division durch null im Shader).
 *
 * @param {{intervalS: number, beatsPerBar: number, ersterTaktS: number, unsicher?: boolean, gewissBisS?: number}|null} raster
 * @param {number} sichtAnfangS
 */
export function rasterUniforms(raster, sichtAnfangS) {
  if (!raster || !(raster.intervalS > 0) || !(raster.beatsPerBar >= 1)) {
    return { an: 0, taktRelS: 0, beatS: 1, bpb: 4, phraseRelS: 0, phraseS: 1, gewissBisRelS: GROSS };
  }
  const bpb = raster.beatsPerBar;
  const taktS = bpb * raster.intervalS;
  const phraseS = PHRASE_TAKTE * taktS;
  const ursprung = Number.isFinite(raster.ersterTaktS) ? raster.ersterTaktS : 0;
  const gewissBisRelS = raster.unsicher
    ? -GROSS
    : Number.isFinite(raster.gewissBisS) ? raster.gewissBisS - sichtAnfangS : GROSS;
  return {
    an: 1,
    taktRelS: anfangDavor(ursprung, taktS, sichtAnfangS),
    beatS: raster.intervalS,
    bpb,
    phraseRelS: anfangDavor(ursprung, phraseS, sichtAnfangS),
    phraseS,
    gewissBisRelS,
  };
}

/** m:ss einer Sekunde, für die Zeitachse ohne Raster. */
function minutenText(s) {
  const ganz = Math.max(0, Math.round(s));
  return `${Math.floor(ganz / 60)}:${String(ganz % 60).padStart(2, '0')}`;
}

const ZEIT_SCHRITTE = [1, 2, 5, 10, 15, 30, 60, 120, 300];

/**
 * Jeder wievielte Takt eine Zahl trägt: höchstens `TAKTZAHLEN_MAX` Zahlen in der Sicht und mindestens `TAKTZAHL_PX`
 * Pixel zwischen zweien, als Zweierpotenz bis zur Phrase — bei 16 Takten jede vierte, bei 8 jede zweite.
 *
 * @param {number} takteInSicht
 * @param {number} pxJeTakt an der Zeitkante
 * @returns {number} 1, 2, 4, 8 oder 16
 */
export function taktSchritt(takteInSicht, pxJeTakt) {
  let s = 1;
  while (s < PHRASE_TAKTE && (takteInSicht / s > TAKTZAHLEN_MAX || s * pxJeTakt < TAKTZAHL_PX)) s *= 2;
  return s;
}

/**
 * Die Beschriftung des Kastens im Overlay, mit derselben Matrix wie das Bild.
 * - Zeit an der vorderen Bodenkante: mit Raster „T 81“ an jedem `taktSchritt`-ten Takt, Phrasenanfänge (alle 16
 *   Takte) fett und stärker (`fett`); ohne Raster m:ss. Kein Achsentitel — das „T“ sagt es.
 *
 * @returns {{x: number, y: number, text: string, art: 'zeit'|'band'|'db', ausrichtung: 'links'|'mitte'|'rechts',
 * staerke: number, band?: number, fett?: boolean}[]}
 */
export function beschriftung({ sicht, raster, mvp, breitePx, hoehePx, hzMax, bodenDb, kasten = KASTEN, auge, abstandPx = 8, pegel = true }) {
  const aus = [];
  if (!sicht || !(sicht.spanneS > 0) || !mvp || !(breitePx > 0) || !(hoehePx > 0) || !auge) return aus;
  const { laenge: L, hoehe: H, tiefe: T } = kasten;
  const { zWand, xWand } = waende(auge, kasten);
  const zVorn = T - zWand;
  const xNah = L - xWand;
  const p = (x, y, z) => projiziere(mvp, x, y, z, breitePx, hoehePx);
  const mitte = p(L / 2, 0, T / 2);
  const seite = (q) => (q.x >= mitte.x ? 'links' : 'rechts');
  const weg = (ausrichtung) => (ausrichtung === 'links' ? ABSTAND_SEITE : -ABSTAND_SEITE);
  const neu = (q, dx, dy, text, art, ausrichtung, staerke, extra) => {
    if (q.sichtbar) aus.push({ x: q.x + dx, y: q.y + dy, text, art, ausrichtung, staerke, ...extra });
  };
  // Ein Etikett neben seiner Bodenkante, auf der Seite, die vom Kasten wegzeigt: Entlang der Normalen der Kante im
  // Bild, nicht fest nach unten oder zur Seite.
  const innen = p(L / 2, 0, T / 2);
  const kante = (a, b, weiter = 0) => {
    let nx = a.y - b.y;
    let ny = b.x - a.x;
    const l = Math.hypot(nx, ny);
    if (!(l > 1e-9) || !a.sichtbar || !b.sichtbar || !innen.sichtbar) return null;
    nx /= l;
    ny /= l;
    const m = { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
    if ((m.x - innen.x) * nx + (m.y - innen.y) * ny < 0) { nx = -nx; ny = -ny; }
    const waagerecht = Math.abs(nx) < 0.5;
    const weite = (waagerecht ? UNTER_KANTE : ABSTAND_SEITE) + weiter;
    return { dx: nx * weite, dy: ny * weite, ausrichtung: waagerecht ? 'mitte' : nx > 0 ? 'links' : 'rechts' };
  };
  const zeitA = p(0, 0, zVorn);
  const zeitB = p(L, 0, zVorn);
  const zeitKante = kante(zeitA, zeitB);
  const hzKante = kante(p(xNah, 0, 0), p(xNah, 0, T));
  const xBei = (s) => ((s - sicht.anfangS) / sicht.spanneS) * L;
  const ende = sicht.anfangS + sicht.spanneS;
  const kantePx = zeitA.sichtbar && zeitB.sichtbar ? Math.hypot(zeitB.x - zeitA.x, zeitB.y - zeitA.y) : 0;
  const zeitEtikett = (s, text, staerke, fett) => {
    const q = p(xBei(s), 0, zVorn);
    if (zeitKante) neu(q, zeitKante.dx, zeitKante.dy, text, 'zeit', zeitKante.ausrichtung, staerke, { fett });
    else neu(q, 0, UNTER_KANTE, text, 'zeit', 'mitte', staerke, { fett });
  };

  if (raster && raster.intervalS > 0 && raster.beatsPerBar >= 1) {
    const taktS = raster.beatsPerBar * raster.intervalS;
    const takte = sicht.spanneS / taktS;
    const schritt = taktSchritt(takte, takte > 0 ? kantePx / takte : 0);
    const erster = Math.max(0, Math.ceil((sicht.anfangS - raster.ersterTaktS) / taktS - 1e-9));
    const letzter = Math.floor((ende - raster.ersterTaktS) / taktS + 1e-9);
    for (let n = Math.ceil(erster / schritt) * schritt; n <= letzter; n += schritt) {
      const phrase = n % PHRASE_TAKTE === 0;
      zeitEtikett(raster.ersterTaktS + n * taktS, `T ${n + 1}`, phrase ? WERT_STAERKE_MAX : TAKT_STAERKE, phrase);
    }
  } else {
    const pxJeS = kantePx / sicht.spanneS;
    const schritt = ZEIT_SCHRITTE.find((s) => s * pxJeS >= 64) ?? ZEIT_SCHRITTE[ZEIT_SCHRITTE.length - 1];
    for (let s = Math.ceil(sicht.anfangS / schritt) * schritt; s <= ende + 1e-9; s += schritt) {
      const minute = s % 60 === 0;
      zeitEtikett(s, minutenText(s), minute ? WERT_STAERKE_MAX : TAKT_STAERKE, minute);
    }
  }
  const baender = [];
  for (const b of bandNamen(hzMax).namen) {
    const q = p(xNah, 0, (b.z / KASTEN.tiefe) * T);
    if (!q.sichtbar) continue;
    const a = hzKante ? hzKante.ausrichtung : seite(q);
    const dx = hzKante ? hzKante.dx : weg(a);
    const dy = hzKante ? hzKante.dy : 0;
    baender.push({ x: q.x + dx, y: q.y + dy, text: b.text, art: 'band', ausrichtung: a, staerke: BAND_STAERKE, band: b.band });
  }
  aus.push(...staffle(baender, abstandPx));
  if (pegel) {
    for (const t of dbTicks(bodenDb, 24)) {
      const q = p(xWand, (t.y / KASTEN.hoehe) * H, zVorn);
      const a = seite(q);
      neu(q, weg(a), 0, t.db === 0 ? '0 dB' : t.text, 'db', a, PEGEL_STAERKE);
    }
  }
  return duenneAus(aus, abstandPx);
}

/**
 * Die Bandnamen an ihrer Kante — oder, wenn die Kante im Bild so kurz ist, dass zwei Namen einander näher als
 * `abstandPx` kommen (frontal im Blick Flach liegt die Tiefe fast in einem Punkt), als kleine Legende untereinander am
 * Ort des mittleren Namens: Bass oben, Höhen unten, wie hinten und vorn. So fällt keiner dem Kollisionsfilter zum Opfer.
 *
 * @param {{x: number, y: number, text: string, ausrichtung: string}[]} baender in der Reihenfolge Bass, Mitten, Höhen
 * @param {number} abstandPx
 */
function staffle(baender, abstandPx) {
  const beruehrt = (e, f) => {
    const a = rechteck(e);
    const b = rechteck(f);
    return a[0] < b[2] + abstandPx && b[0] < a[2] + abstandPx && a[1] < b[3] + abstandPx && b[1] < a[3] + abstandPx;
  };
  if (!baender.some((e, i) => i > 0 && beruehrt(baender[i - 1], e))) return baender;
  const m = Math.floor(baender.length / 2);
  const mitte = baender[m];
  const ausrichtung = mitte.ausrichtung === 'mitte' ? 'rechts' : mitte.ausrichtung;
  const dx = mitte.ausrichtung === 'mitte' ? -ABSTAND_SEITE - 6.2 * 3 : 0;
  const zeile = 11 + abstandPx + 1;
  return baender.map((e, i) => ({ ...e, x: mitte.x + dx, y: mitte.y + (i - m) * zeile, ausrichtung }));
}

/** Das Rechteck eines Etiketts: 6,2 px je Zeichen, 11 px hoch, `y` in der Mitte. */
function rechteck(e) {
  const breite = 6.2 * [...String(e.text)].length;
  const links = e.ausrichtung === 'links' ? e.x : e.ausrichtung === 'rechts' ? e.x - breite : e.x - breite / 2;
  return [links, e.y - 5.5, links + breite, e.y + 5.5];
}

/**
 * Der Kollisionsfilter: Liegen zwei Etiketten näher als `abstandPx` beieinander (Rechteck gegen Rechteck), fällt
 * das schwächere; bei gleicher Stärke das spätere. Die Reihenfolge der übrigen bleibt.
 *
 * @param {{x: number, y: number, text: string, ausrichtung: string, staerke?: number}[]} etiketten
 * @param {number} abstandPx
 */
export function duenneAus(etiketten, abstandPx) {
  const reihe = etiketten
    .map((e, index) => ({ e, index, r: rechteck(e) }))
    .sort((a, b) => (b.e.staerke ?? 0) - (a.e.staerke ?? 0) || a.index - b.index);
  const behalten = [];
  for (const k of reihe) {
    const stoesst = behalten.some((m) => k.r[0] < m.r[2] + abstandPx && m.r[0] < k.r[2] + abstandPx
      && k.r[1] < m.r[3] + abstandPx && m.r[1] < k.r[3] + abstandPx);
    if (!stoesst) behalten.push(k);
  }
  return behalten.sort((a, b) => a.index - b.index).map((k) => k.e);
}
