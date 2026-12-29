// Die schwingende Fläche der 3D-Ansicht eines Decks (Stil „Puls“): woraus ihre Wellen kommen.
//
// Reine Rechnung ohne DOM, ohne GL und ohne Zeitgeber.
import { SPALTE_FRAMES, ZEILEN, mitteFrame } from './welle3d-daten.js';
import { zeileFuerHz } from './welle3d-szene.js';
import { projiziere } from './welle3d-mathe.js';

/** Das Feld in Texeln: das Seitenverhältnis des Kastens (3,0 × 1,2), ein Texel rund 12,6 mm Welt in beide Richtungen. */
export const FELD = Object.freeze({ breite: 240, hoehe: 96 });
/** Schritte der Wellengleichung je Sekunde: Mit `courant2` laufen die Wellen rund 1,26 Kasteneinheiten je
   Sekunde. */
export const SCHRITTE_JE_S = 150;
/** Höchstens so viele Schritte je Bild: Nach einem Hänger holt die Fläche nichts nach, sie läuft nur langsamer. */
export const SCHRITTE_MAX = 6;
/** Vier Zahlen je Quelle (x, y in Texeln, 1 / (2 σ²), Stärke) und sechs Quellen je Schritt. */
export const QUELLE_WERTE = 4;
export const QUELLEN = 6;

/**
 * Die Physik der Fläche, so wie sie der Schritt-Shader bekommt. `halt` ist 1 − Dämpfung je Schritt und Feld (die
 * Amplitude fällt grob mit `halt^(n/2)`: tief in 2,2 s, mitte in 1,3 s, hoch in 0,7 s auf 1/e — so laufen die Ringe
 * mehrerer Schläge zugleich über die Fläche), `feder` zieht jede Stelle sanft zur Ruhelage (kein Wandern der Mitte),
 * am Rand schluckt ein Schwamm den größten Teil der Wellen. Mit `courant2` 0,45 laufen sie 1,26 Kasteneinheiten je
 * Sekunde; stabil bleibt die Rechnung für `4 · 2 · courant2 + feder ≤ 4`.
 */
export const PHYSIK = Object.freeze({
  courant2: 0.45,
  halt: Object.freeze([0.994, 0.99, 0.982]),
  feder: 0.0006,
  randTexel: 10,
  randDaempfung: 0.06,
  skala: 4096,
});
export const BREMSE = 0.97;

/**
 * Wie das Feld als Fläche im Kasten steht (Anteile der Kastenhöhe): Ruhelage, Hub je Feldeinheit, weicher Spielraum
 * nach oben und unten. `gewicht` ist der Anteil jedes Felds an der Höhe — der Kick hebt die Fläche, die Höhen kräuseln
 * und färben sie eher, als dass sie sie heben; `leucht` und `traegheit` formen die Farbe (wie schnell Bewegung zur
 * Bandfarbe wird, und wie stark die Geschwindigkeit neben dem Ausschlag zählt). `farbe` gewichtet jedes Feld in der
 * Farbe: Die Welle des Kicks ist breit und klingt langsam ab, die Tropfen der Höhen sind klein und kurz — ungewichtet
 * färbte der Kick fast alles.
 */
export const DARSTELLUNG = Object.freeze({
  ruhe: 0.34,
  hub: 0.3,
  oben: 0.6,
  unten: 0.3,
  gewicht: Object.freeze([1.0, 0.7, 0.45]),
  farbe: Object.freeze([1.0, 1.3, 1.9]),
  leucht: 6.0,
  traegheit: 30,
});

/** Die Bandgrenzen der Wellenfarben. */
const GRENZE_TIEF_HZ = 600;
const GRENZE_HOCH_HZ = 4000;
/** Abklingen der Hüllkurve: 300 ms. */
export const ABKLINGEN_S = 0.3;
/**
 * Gewöhnung je Band (`gewoehne`): Jedes Band stößt relativ zu seiner eigenen Bewegung der letzten Sekunden an. Gemessen
 * wird die mittlere Anstiegsrate der Hüllkurve (Pegelskala je Sekunde, Zeitkonstante `GEWOEHNUNG_S`, nur solange das Deck
 * läuft); die Verstärkung zieht sie auf `ANREGUNG_ZIEL` des Bands, begrenzt auf `VERSTAERKUNG`. Unter `ANREGUNG_MIN` gilt
 * eine Rate als `ANREGUNG_MIN`: Ein stilles Band wird nicht hochgezogen.
 */
export const GEWOEHNUNG_S = 4;
export const ANREGUNG_ZIEL = Object.freeze([0.24, 0.42, 0.55]);
export const ANREGUNG_MIN = 0.08;
export const VERSTAERKUNG = Object.freeze({ min: 0.4, max: 3 });
/** Weiter als so viele Sekunden zwischen zwei Bildern ist kein Lauf, sondern ein Sprung: Dann wird nicht gemischt. */
const SPRUNG_S = 0.3;
/**
 * Die Zeitkonstanten des Ruheschätzers — im Lauf so lang wie das längste Abklingen der Felder, bei stehendem Deck
 * (gebremst) kurz — und seine Schwelle.
 */
const ENERGIE_TAU_S = 2.4;
const ENERGIE_TAU_HALT_S = 0.5;
export const RUHE = 0.004;
/** Ohne Raster gilt ein Takt als zwei Sekunden (120 BPM). */
const TAKT_OHNE_RASTER_S = 2;

/**
 * Die sechs Quellen. `rx`, `ry` in Anteilen der halben Feldgröße (eine Ellipse im Kasten), `sigma` die Breite in
 * Texeln, `staerke` die Feldeinheiten je Pegelskala, `rasten` die Stellen je Umlauf, `umlaeufe` je Takt.
 */
const RINGE = Object.freeze([
  Object.freeze({ feld: 0, rx: 0, ry: 0, sigma: 7, staerke: 6, rasten: 1, umlaeufe: 0, richtung: 1, start: 0 }),
  Object.freeze({ feld: 1, rx: 0.42, ry: 0.55, sigma: 4.5, staerke: 3.5, rasten: 8, umlaeufe: 0.5, richtung: -1, start: 0 }),
  Object.freeze({ feld: 1, rx: 0.42, ry: 0.55, sigma: 4.5, staerke: 3.5, rasten: 8, umlaeufe: 0.5, richtung: -1, start: Math.PI }),
  Object.freeze({ feld: 2, rx: 0.78, ry: 0.68, sigma: 2.4, staerke: 5.5, rasten: 16, umlaeufe: 1, richtung: 1, start: 0 }),
  Object.freeze({ feld: 2, rx: 0.78, ry: 0.68, sigma: 2.4, staerke: 5.5, rasten: 16, umlaeufe: 1, richtung: 1, start: (2 * Math.PI) / 3 }),
  Object.freeze({ feld: 2, rx: 0.78, ry: 0.68, sigma: 2.4, staerke: 5.5, rasten: 16, umlaeufe: 1, richtung: 1, start: (4 * Math.PI) / 3 }),
]);

/**
 * Wo die drei Bänder auf der Fläche wohnen, für die Legende: `r` sind die Halbachsen ihres Rings in Anteilen der
 * halben Feldgröße — tief in der Mitte, mitte auf dem inneren, hoch auf dem äußeren Ring (`RINGE`).
 */
export const PULS_ZONEN = Object.freeze([
  Object.freeze({ band: 0, text: 'Bass', rx: RINGE[0].rx, ry: RINGE[0].ry }),
  Object.freeze({ band: 1, text: 'Mitten', rx: RINGE[1].rx, ry: RINGE[1].ry }),
  Object.freeze({ band: 2, text: 'Höhen', rx: RINGE[3].rx, ry: RINGE[3].ry }),
]);
/** Die Taktuhr liegt auf der Ruhehöhe am Rand der Fläche, wo der Schwamm die Wellen schluckt (Anteile der halben Größe). */
const UHR_RX = 0.94;
const UHR_RY = 0.9;
/** Takte je Umlauf der Taktuhr (eine Phrase), Punkte je Segment, Lücke je Seite eines Segments in Radiant. */
const UHR_TAKTE = 16;
const UHR_PUNKTE = 8;
const UHR_LUECKE = (1.4 * Math.PI) / 180;
/** Unter diesem Winkel (von hinten im Uhrzeigersinn) stehen „Mitten“ und „Höhen“ der Legende: links vorn. */
const LEGENDE_WINKEL = (235 * Math.PI) / 180;
/** So weit vom oberen Bühnenrand steht der Fuß der Stelle mindestens (Platz für zwei Zeilen darüber). */
const UHR_OBEN_MIN_PX = 52;

/**
 * - Legende: „Bass“ in der Mitte, „Mitten“ auf dem inneren, „Höhen“ auf dem äußeren Ring (`band` für die Farbe).
 * - Taktuhr: Ein Umlauf auf der Ruhehöhe am Rand ist eine Phrase aus 16 Takten, von hinten (oben im Bild) im
 *   Uhrzeigersinn. Gespielte Takte der Phrase sind `gespielt`, der laufende ist bis zur Stelle `jetzt` und danach
 *   `jetztRest`, die kommenden `kommt`; an jedem vierten Takt eine Kerbe.
 *
 * @param {{mvp: Float32Array, breitePx: number, hoehePx: number, kasten: {laenge: number, hoehe: number, tiefe: number},
 * ruhe: number, stelle: {phraseTakt: number, imTakt: number, text: string}|null, bassSatz?: string}} p
 * @returns {{etiketten: object[], uhr: {segmente: {art: string, punkte: number[][]}[], kerben: number[][][],
 * text: string, satz: string, x: number, y: number}|null}}
 */
export function pulsBeschriftung({ mvp, breitePx, hoehePx, kasten, ruhe, stelle, bassSatz = '' }) {
  const aus = { etiketten: [], uhr: null };
  if (!mvp || !(breitePx > 0) || !(hoehePx > 0) || !kasten) return aus;
  const L = kasten.laenge;
  const T = kasten.tiefe;
  const y0 = klemme(Number.isFinite(ruhe) ? ruhe : DARSTELLUNG.ruhe, 0, 1) * kasten.hoehe;
  const punkt = (rx, ry, winkel) => projiziere(mvp, L / 2 + rx * (L / 2) * Math.sin(winkel), y0,
    T / 2 - ry * (T / 2) * Math.cos(winkel), breitePx, hoehePx);
  for (const z of PULS_ZONEN) {
    const q = punkt(z.rx, z.ry, LEGENDE_WINKEL);
    if (q.sichtbar) {
      aus.etiketten.push({ x: q.x, y: q.y, text: z.text, art: 'band', band: z.band, ausrichtung: 'mitte', staerke: 0.9, punkt: true });
    }
  }
  if (!stelle) return aus;
  const segment = (2 * Math.PI) / UHR_TAKTE;
  const bogen = (von, bis) => {
    const punkte = [];
    for (let i = 0; i <= UHR_PUNKTE; i++) {
      const q = punkt(UHR_RX, UHR_RY, von + ((bis - von) * i) / UHR_PUNKTE);
      if (!q.sichtbar) return null;
      punkte.push([q.x, q.y]);
    }
    return punkte;
  };
  const segmente = [];
  const kerben = [];
  const jetzt = klemme(Math.floor(stelle.phraseTakt) - 1, 0, UHR_TAKTE - 1);
  for (let k = 0; k < UHR_TAKTE; k++) {
    const von = k * segment + UHR_LUECKE;
    const bis = (k + 1) * segment - UHR_LUECKE;
    if (k === jetzt) {
      const mitte = von + (bis - von) * klemme(stelle.imTakt, 0, 1);
      const a = bogen(von, Math.max(von + 1e-3, mitte));
      const b = bogen(mitte, bis);
      if (a) segmente.push({ art: 'jetzt', punkte: a });
      if (b && bis - mitte > 1e-3) segmente.push({ art: 'jetztRest', punkte: b });
    } else {
      const b = bogen(von, bis);
      if (b) segmente.push({ art: k < jetzt ? 'gespielt' : 'kommt', punkte: b });
    }
    if (k % 4 === 0) {
      const innen = punkt(UHR_RX * 0.95, UHR_RY * 0.93, k * segment);
      const aussen = punkt(UHR_RX * 1.06, UHR_RY * 1.08, k * segment);
      if (innen.sichtbar && aussen.sichtbar) kerben.push([[innen.x, innen.y], [aussen.x, aussen.y]]);
    }
  }
  // Stelle und Satz stehen über der Fläche, über dem Anfang der Uhr (12 Uhr, Takt 1 der Phrase): Dort ist die Bühne
  // leer.
  const oben = projiziere(mvp, L / 2, kasten.hoehe, T / 2 - UHR_RY * (T / 2), breitePx, hoehePx);
  if (!oben.sichtbar) return aus;
  aus.uhr = { segmente, kerben, text: stelle.text, satz: bassSatz || '', x: oben.x, y: Math.max(UHR_OBEN_MIN_PX, oben.y) };
  return aus;
}

/** Die Leistung eines Bytes (−96 … 0 dB über 0 … 255). */
const LEISTUNG = (() => {
  const t = new Float64Array(256);
  for (let b = 1; b < 256; b++) t[b] = 10 ** (((b / 255) * 96 - 96) / 10);
  return t;
})();

const MITTE0 = mitteFrame(0, 0);

function klemme(x, unten, oben) { return Math.min(oben, Math.max(unten, x)); }

/** Die Zeilengrenzen der drei Bänder `[0, a, b, 128]`: tief unter 600 Hz, mitte bis 4 kHz, hoch darüber. */
export function bandGrenzen(hzMax) {
  const oben = Number.isFinite(hzMax) && hzMax > GRENZE_HOCH_HZ ? hzMax : 24000;
  const a = klemme(Math.round(zeileFuerHz(GRENZE_TIEF_HZ, oben)), 1, ZEILEN - 2);
  const b = klemme(Math.round(zeileFuerHz(GRENZE_HOCH_HZ, oben)), a + 1, ZEILEN - 1);
  return Object.freeze([0, a, b, ZEILEN]);
}

/**
 * Der Pegel der drei Bänder an einer Stelle, auf der Skala 0 (Boden) … 1 (0 dBFS), nach `ziel[0…2]`. Gemischt wird
 * die Leistung zweier Spaltenmitten; fehlt eine der beiden, gilt die andere.
 *
 * @param {number} rate Abtastrate
 * @param {number} s Dateisekunden
 * @param {readonly number[]} grenzen aus `bandGrenzen`
 * @param {number} bodenDb
 * @param {Float64Array|number[]} ziel
 * @returns {boolean}
 */
export function pegelBei(bytes, C, rate, s, grenzen, bodenDb, ziel) {
  if (!bytes || !(C >= 1) || !(rate > 0) || !Number.isFinite(s) || bytes.length < C * ZEILEN) return false;
  const lage = (s * rate - MITTE0) / SPALTE_FRAMES;
  let c = Math.floor(lage);
  let w = lage - c;
  if (c < 0) { c = 0; w = 0; }
  if (c >= C - 1) { c = C - 1; w = 0; }
  const a = c * ZEILEN;
  const b = Math.min(c + 1, C - 1) * ZEILEN;
  const hatA = bytes[a] > 0;
  const hatB = bytes[b] > 0;
  if (!hatA && !hatB) return false;
  if (!hatA) w = 1;
  else if (!hatB) w = 0;
  const boden = Math.min(-1, Number.isFinite(bodenDb) ? bodenDb : -72);
  for (let band = 0; band < 3; band++) {
    const von = grenzen[band];
    const bis = grenzen[band + 1];
    let pa = 0;
    let pb = 0;
    for (let z = von; z < bis; z++) {
      pa += LEISTUNG[bytes[a + z]];
      pb += LEISTUNG[bytes[b + z]];
    }
    const p = ((1 - w) * pa + w * pb) / Math.max(1, bis - von);
    const db = p > 0 ? 10 * Math.log10(p) : -200;
    ziel[band] = klemme((db - boden) / -boden, 0, 1);
  }
  return true;
}

/**
 * Ein leerer Zustand: Hüllkurven unbekannt, Fläche ruhig, beim ersten Bild wird das Feld geleert. Die Gewöhnung beginnt
 * beim Ziel jedes Bands (Verstärkung 1): Der erste Kick nach dem Start schlägt nicht dreimal so hoch aus.
 */
export function neueSchwingung() {
  return {
    env: new Float64Array([Number.NaN, Number.NaN, Number.NaN]),
    kraft: new Float64Array(3),
    gewohnt: Float64Array.from(ANREGUNG_ZIEL),
    anstoss: new Float64Array(3),
    pegel: new Float64Array(3),
    energie: 0,
    ruht: true,
    frisch: true,
    letzteMs: 0,
    akku: 0,
    kopfS: Number.NaN,
  };
}

/**
 * Ein Schritt der Hüllkurven. `x` ist der Pegel der drei Bänder (0 … 1) oder `null` (Deck steht, Spektrum fehlt).
 */
export function regeAn(z, x, dtS) {
  const abfall = Math.exp(-dtS / ABKLINGEN_S);
  for (let b = 0; b < 3; b++) {
    z.kraft[b] = 0;
    if (!x) { z.env[b] = Number.NaN; continue; }
    const wert = x[b];
    if (Number.isNaN(z.env[b])) { z.env[b] = wert; continue; }
    if (wert > z.env[b]) {
      z.kraft[b] = wert - z.env[b];
      z.env[b] = wert;
    } else {
      z.env[b] = wert + (z.env[b] - wert) * abfall;
    }
  }
}

/**
 * Die Gewöhnung eines Schritts (nach `regeAn`): `z.anstoss` ist der Anstieg je Band, verstärkt um das Verhältnis von
 * `ANREGUNG_ZIEL` zu seiner gewohnten Anstiegsrate (begrenzt auf `VERSTAERKUNG`). Die Rate lernt nur, solange `laeuft`
 * — eine Pause verlernt sie nicht, und der erste Kick danach springt nicht hoch.
 */
export function gewoehne(z, dtS, laeuft) {
  const lernen = laeuft ? 1 - Math.exp(-dtS / GEWOEHNUNG_S) : 0;
  for (let b = 0; b < 3; b++) {
    z.gewohnt[b] += (z.kraft[b] / dtS - z.gewohnt[b]) * lernen;
    z.anstoss[b] = z.kraft[b] * verstaerkung(z, b);
  }
}

/** Die Verstärkung eines Bands aus seiner gewohnten Anstiegsrate (auch für die Diagnose der Seite). */
export function verstaerkung(z, b) {
  return klemme(ANREGUNG_ZIEL[b] / Math.max(z.gewohnt[b], ANREGUNG_MIN), VERSTAERKUNG.min, VERSTAERKUNG.max);
}

/** `u` auf `n` Stellen je Einheit gerastet; die Grenze liegt mitten zwischen zwei Stellen (nie auf einem Schlag). */
function rasten(u, n) {
  return Math.floor(u * n + 0.5) / n;
}

/**
 * Die sechs Quellen eines Schritts nach `ziel[o …]`: je Quelle x, y (Texel), 1 / (2 σ²), Stärke. `phase` sind Takte
 * ab Takt 1 (gebrochen). Gibt die Summe der Stärken zurück.
 */
export function quellenFuer(phase, kraft, ziel, o = 0) {
  const p = Number.isFinite(phase) ? phase : 0;
  const mx = FELD.breite / 2;
  const my = FELD.hoehe / 2;
  let summe = 0;
  for (let q = 0; q < RINGE.length; q++) {
    const r = RINGE[q];
    const winkel = r.start + r.richtung * 2 * Math.PI * rasten(p * r.umlaeufe, r.rasten);
    const a = kraft[r.feld] * r.staerke;
    const i = o + q * QUELLE_WERTE;
    ziel[i] = mx + r.rx * mx * Math.cos(winkel);
    ziel[i + 1] = my + r.ry * my * Math.sin(winkel);
    ziel[i + 2] = 1 / (2 * r.sigma * r.sigma);
    ziel[i + 3] = a;
    summe += a;
  }
  return summe;
}

/** Die Phase der Quellen an einer Stelle: Takte ab Takt 1 mit Raster, sonst Zwei-Sekunden-Takte. */
export function phaseVon(raster, s) {
  if (raster && raster.intervalS > 0 && raster.beatsPerBar >= 1 && Number.isFinite(raster.ersterTaktS)) {
    return (s - raster.ersterTaktS) / (raster.beatsPerBar * raster.intervalS);
  }
  return s / TAKT_OHNE_RASTER_S;
}

/**
 * Der Plan eines Bilds: Wie viele Schritte die Fläche rechnet und mit welchen Quellen. Die Schritte folgen der Uhr
 * (`SCHRITTE_JE_S`, höchstens `SCHRITTE_MAX`); der Kopf wird über die Schritte vom vorigen Bild her gemischt, nach
 * einem Sprung (rückwärts, oder weiter als 0,3 s) gilt für alle die neue Stelle. Die Hüllkurven laufen immer weiter;
 * ruht die Fläche und stößt nichts an, rechnet sie keine Schritte (`schritte` 0).
 *
 * @param {ReturnType<typeof neueSchwingung>} z
 * @param {{jetztMs: number, kopfS: number, laeuft: boolean,
 * pegelBei: (s: number, ziel: Float64Array) => (Float64Array|null), phaseBei: (s: number) => number}} e
 * @param {Float32Array} quellen mindestens `SCHRITTE_MAX · 24` Zahlen
 * @returns {{schritte: number, leeren: boolean, ruht: boolean, bremse: number}}
 */
export function planeBild(z, { jetztMs, kopfS, laeuft, pegelBei: pegel, phaseBei }, quellen) {
  const dtMs = z.letzteMs > 0 && Number.isFinite(jetztMs) ? klemme(jetztMs - z.letzteMs, 0, 250) : 1000 / 60;
  if (Number.isFinite(jetztMs)) z.letzteMs = jetztMs;
  z.akku += (dtMs / 1000) * SCHRITTE_JE_S;
  let n = Math.floor(z.akku);
  z.akku -= n;
  if (n > SCHRITTE_MAX) { n = SCHRITTE_MAX; z.akku = 0; }
  const dt = 1 / SCHRITTE_JE_S;
  let summe = 0;
  if (n > 0) {
    const vor = z.kopfS;
    const kopf = Number.isFinite(kopfS) ? kopfS : Number.NaN;
    z.kopfS = kopf;
    const sprung = !(Number.isFinite(vor) && Number.isFinite(kopf)) || kopf < vor || kopf - vor > SPRUNG_S;
    for (let i = 0; i < n; i++) {
      const s = sprung ? kopf : vor + ((kopf - vor) * (i + 1)) / n;
      const x = laeuft && Number.isFinite(s) ? pegel(s, z.pegel) : null;
      regeAn(z, x, dt);
      gewoehne(z, dt, Boolean(x));
      summe += quellenFuer(phaseBei(s), z.anstoss, quellen, i * QUELLEN * QUELLE_WERTE);
    }
  }
  z.energie = z.energie * Math.exp(-(n * dt) / (laeuft ? ENERGIE_TAU_S : ENERGIE_TAU_HALT_S)) + summe;
  const warRuhig = z.ruht;
  z.ruht = z.energie < RUHE;
  const leeren = z.frisch || (!warRuhig && z.ruht);
  z.frisch = false;
  if (z.ruht) z.energie = 0;
  return { schritte: z.ruht ? 0 : n, leeren, ruht: z.ruht, bremse: laeuft ? 1 : BREMSE };
}
