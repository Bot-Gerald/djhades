// Die Zeitachse unter der 3D-Ansicht: Geometrie, Treffer, Zug, Lineal, Verdichtung, Ladestreifen.
//
// Reine Rechnung ohne DOM.
import { linealTeilung, stelleKurz, uebersichtGriff } from './schnitt-sicht.js';
import { klemmeSicht, rasteAufTakt } from './welle3d-zeit.js';

function klemme(x, unten, oben) { return Math.min(oben, Math.max(unten, x)); }

/** Sekunden auf die Achse. */
export function sAnPx(s, dauerS, breitePx) {
  return dauerS > 0 ? (s / dauerS) * breitePx : 0;
}

/** Pixel der Achse in Sekunden. */
export function pxAnS(px, dauerS, breitePx) {
  return breitePx > 0 ? (px / breitePx) * dauerS : 0;
}

/** Die Klammer der Sicht auf der Achse. */
export function klammer(sicht, dauerS, breitePx) {
  return { vonPx: sAnPx(sicht.anfangS, dauerS, breitePx), bisPx: sAnPx(sicht.anfangS + sicht.spanneS, dauerS, breitePx) };
}

/** Was ein Druck an `px` trifft: eine Kante der Klammer (±`kantePx`), ihre Mitte oder außerhalb. */
export function treffer(px, sicht, dauerS, breitePx, kantePx = 6) {
  if (!(breitePx > 0) || !(dauerS > 0)) return 'aussen';
  const k = klammer(sicht, dauerS, breitePx);
  return uebersichtGriff(px / breitePx, { von: k.vonPx / breitePx, bis: k.bisPx / breitePx }, kantePx / breitePx);
}

/** Der letzte Taktanfang, der noch im Track liegt. */
function letzterTakt(raster, dauerS) {
  const taktS = raster.beatsPerBar * raster.intervalS;
  const n = Math.floor((dauerS - raster.ersterTaktS) / taktS + 1e-9);
  return n >= 0 ? raster.ersterTaktS + n * taktS : null;
}

/** Ein Ziel aus einer Stelle: im Track, auf den nächsten Taktanfang gerastet, mit Alt frei. */
function zielAus(s, { dauerS, raster, alt }) {
  const frei = klemme(s, 0, Math.max(0, dauerS));
  if (alt || !raster) return frei;
  const gerastet = rasteAufTakt(raster, frei);
  if (gerastet <= dauerS) return gerastet;
  return letzterTakt(raster, dauerS) ?? frei;
}

/** Liegt das Ziel außerhalb der Sicht, holt die Sicht es heran: Danach steht es bei 25 %. */
function holeSicht(sicht, zielS, dauerS) {
  if (zielS >= sicht.anfangS && zielS <= sicht.anfangS + sicht.spanneS) return klemmeSicht(sicht, dauerS);
  return klemmeSicht({ anfangS: zielS - 0.25 * sicht.spanneS, spanneS: sicht.spanneS }, dauerS);
}

/**
 * Ein Zug an der Achse, immer vom Zugbeginn aus gerechnet (`start = {art, startPx, sicht0, ziel0}`, `art` aus
 * `treffer`): `mitte` verschiebt die Sicht, `links`/`rechts` ändern die Spanne in ihren Grenzen bei fester
 * anderer Kante, `aussen` zieht das Ziel (gerastet, `alt` frei) und holt die Sicht heran. Ein Klick ist ein Zug
 * der Art `aussen` mit `dPx = 0` — gleich, wo er landet.
 *
 * @returns {{sicht: {anfangS: number, spanneS: number}, zielS: number|null}}
 */
export function achsZug(start, dPx, { dauerS, breitePx, grenzen, raster, alt }) {
  const s0 = start.sicht0;
  const dS = pxAnS(dPx, dauerS, breitePx);
  const zielVorher = Number.isFinite(start.ziel0) ? start.ziel0 : null;
  if (start.art === 'mitte') {
    return { sicht: klemmeSicht({ anfangS: s0.anfangS + dS, spanneS: s0.spanneS }, dauerS), zielS: zielVorher };
  }
  if (start.art === 'links') {
    const ende = s0.anfangS + s0.spanneS;
    const spanne = klemme(ende - Math.max(0, s0.anfangS + dS), grenzen.minS, grenzen.maxS);
    return { sicht: klemmeSicht({ anfangS: ende - spanne, spanneS: spanne }, dauerS), zielS: zielVorher };
  }
  if (start.art === 'rechts') {
    const spanne = klemme(Math.min(dauerS, s0.anfangS + s0.spanneS + dS) - s0.anfangS, grenzen.minS, grenzen.maxS);
    return { sicht: klemmeSicht({ anfangS: s0.anfangS, spanneS: spanne }, dauerS), zielS: zielVorher };
  }
  const zielS = zielAus(pxAnS(start.startPx + dPx, dauerS, breitePx), { dauerS, raster, alt });
  return { sicht: holeSicht(s0, zielS, dauerS), zielS };
}

function minutenText(s) {
  const ganz = Math.max(0, Math.round(s));
  return `${Math.floor(ganz / 60)}:${String(ganz % 60).padStart(2, '0')}`;
}

/** Sekundenstufen ohne Raster und ihr feiner Strich dazwischen. */
const ZEIT_STUFEN = [[5, 1], [10, 5], [15, 5], [30, 10], [60, 15], [120, 30], [300, 60], [600, 120], [900, 300], [1800, 600], [3600, 900]];
const ZAHL_PLATZ = 38;
const STRICH_PLATZ = 7;

/**
 * Die Striche des Lineals über den ganzen Track: `lang` mit Text, kurz ohne (oder mit Schlag-Etikett beim nahen
 * Zoom). Mit Raster nach `linealTeilung` der Schnittseite in Takten ab Takt 1 („T 17“), sonst Sekunden in Stufen
 * 5/10/15/30/60 s und darüber. Beschriftete Striche liegen mindestens 38 px auseinander.
 *
 * @returns {{px: number, text: string, lang: boolean}[]}
 */
export function linealTicks(dauerS, breitePx, raster) {
  const aus = [];
  if (!(dauerS > 0) || !(breitePx > 0)) return aus;
  if (raster && raster.intervalS > 0 && raster.beatsPerBar >= 1) {
    const taktS = raster.beatsPerBar * raster.intervalS;
    const pxJeTakt = (taktS / dauerS) * breitePx;
    const { zahlAlle, strichStufe, unterZahlen } = linealTeilung(pxJeTakt, ZAHL_PLATZ);
    // Sehr weit heraus (ein langer Mix) wären selbst die gröbsten Striche nur Pixel auseinander: dann seltener.
    let strich = strichStufe;
    while (strich * pxJeTakt < STRICH_PLATZ && strich < zahlAlle) strich *= 2;
    const anzahl = Math.floor((dauerS - raster.ersterTaktS) / (taktS * strich) + 1e-9);
    for (let i = 0; i <= anzahl; i++) {
      const takt = i * strich;
      const px = sAnPx(raster.ersterTaktS + takt * taktS, dauerS, breitePx);
      const ganz = Math.round(takt);
      if (Math.abs(takt - ganz) < 1e-9 && ganz % zahlAlle === 0) {
        aus.push({ px, text: `T ${ganz + 1}`, lang: true });
      } else if (unterZahlen > 0 && Math.abs(takt * 4 - Math.round(takt * 4)) < 1e-9) {
        aus.push({ px, text: stelleKurz(takt, raster.beatsPerBar), lang: false });
      } else {
        aus.push({ px, text: '', lang: false });
      }
    }
    return aus;
  }
  const pxJeS = breitePx / dauerS;
  const [schritt, unter] = ZEIT_STUFEN.find(([s]) => s * pxJeS >= ZAHL_PLATZ) ?? ZEIT_STUFEN[ZEIT_STUFEN.length - 1];
  const fein = unter * pxJeS >= STRICH_PLATZ ? unter : schritt;
  for (let s = 0; s <= dauerS + 1e-9; s += fein) {
    const lang = s % schritt === 0;
    aus.push({ px: sAnPx(s, dauerS, breitePx), text: lang ? minutenText(s) : '', lang });
  }
  return aus;
}

/**
 * Die Übersicht auf die Breite gebracht: HWF1-Werte `[peak, low, mid, high]` je Bucket, je Pixel und Kanal das
 * Maximum der Buckets, die in das Pixel fallen (jedes Pixel bekommt mindestens einen) — ein einzelner Gipfel
 * bleibt stehen.
 *
 * @param {Uint8Array} werte
 * @param {number} buckets
 * @param {number} breitePx
 * @returns {Uint8Array} `breitePx · 4`
 */
export function verdichte(werte, buckets, breitePx) {
  const breite = Math.max(0, Math.floor(breitePx));
  const aus = new Uint8Array(breite * 4);
  const n = Math.min(buckets, Math.floor((werte?.length ?? 0) / 4));
  if (!(n > 0) || breite === 0) return aus;
  for (let p = 0; p < breite; p++) {
    const von = Math.floor((p * n) / breite);
    const bis = Math.min(n, Math.max(von + 1, Math.floor(((p + 1) * n) / breite)));
    let a = 0, b = 0, c = 0, d = 0;
    for (let i = von; i < bis; i++) {
      const j = i * 4;
      if (werte[j] > a) a = werte[j];
      if (werte[j + 1] > b) b = werte[j + 1];
      if (werte[j + 2] > c) c = werte[j + 2];
      if (werte[j + 3] > d) d = werte[j + 3];
    }
    aus[p * 4] = a;
    aus[p * 4 + 1] = b;
    aus[p * 4 + 2] = c;
    aus[p * 4 + 3] = d;
  }
  return aus;
}

/**
 * Wie weit eine Taste das Ziel in der Zeitachse schiebt, in Sekunden, oder `null`: ← → ein Takt (Umschalt ein
 * Schlag, Strg acht Takte), ohne Raster 1 s / 0,1 s / 10 s; Bild↑ Bild↓ vier Takte (ohne Raster 10 s) — Bild↑
 * später, wie an einem Schieberegler. `taste` ist `KeyboardEvent.key`.
 */
export function tastenSchritt(taste, { shift = false, strg = false } = {}, raster) {
  const takt = raster ? raster.beatsPerBar * raster.intervalS : 0;
  if (taste === 'ArrowLeft' || taste === 'ArrowRight') {
    const richtung = taste === 'ArrowRight' ? 1 : -1;
    if (raster) return richtung * (strg ? 8 * takt : shift ? raster.intervalS : takt);
    return richtung * (strg ? 10 : shift ? 0.1 : 1);
  }
  if (taste === 'PageUp' || taste === 'PageDown') {
    return (taste === 'PageUp' ? 1 : -1) * (raster ? 4 * takt : 10);
  }
  return null;
}

/** Bytes je dB in der Skala der HWF1-Bänder (255 über 48 dB, engine/src/analyze/waveform.rs `db_skala`). */
export const HWF1_BYTE_JE_DB = 255 / 48;

/** Die Leistung eines HWF1-Bytes (255 = 0 dBFS, 0 = −48 dBFS und leiser). */
const HWF1_LEISTUNG = (() => {
  const t = new Float64Array(256);
  for (let b = 0; b < 256; b++) t[b] = 10 ** ((b / HWF1_BYTE_JE_DB - 48) / 10);
  return t;
})();

/** Das HWF1-Byte einer mittleren Leistung, ungerundet, geklemmt auf 0 … 255. */
function byteAusLeistung(p) {
  if (!(p > 0)) return 0;
  const b = (10 * Math.log10(p) + 48) * HWF1_BYTE_JE_DB;
  return b < 0 ? 0 : b > 255 ? 255 : b;
}

/**
 * Die Übersicht als Strukturkarte: HWF1-Werte `[peak, low, mid, high]` je Bucket, je Pixel das Leistungsmittel der
 * drei Bänder über die Buckets, die in das Pixel fallen, und das Maximum von `peak`. Das Mittel zeigt, wie viel eines
 * Bands über eine Strecke da ist. In der Leistung gemittelt, nicht in dB: Ein Kick ohne Bassline und ein Kick mit
 * Bassline liegen dann nah beieinander (beide „Bass da“), ein Break ohne Kick weit darunter.
 *
 * @param {Uint8Array} werte
 * @param {number} buckets
 * @param {number} breitePx
 * @returns {Uint8Array} `breitePx · 4` `[peak, low, mid, high]`
 */
export function verdichteMittel(werte, buckets, breitePx) {
  const breite = Math.max(0, Math.floor(breitePx));
  const aus = new Uint8Array(breite * 4);
  const n = Math.min(buckets, Math.floor((werte?.length ?? 0) / 4));
  if (!(n > 0) || breite === 0) return aus;
  const L = HWF1_LEISTUNG;
  for (let p = 0; p < breite; p++) {
    const von = Math.floor((p * n) / breite);
    const bis = Math.min(n, Math.max(von + 1, Math.floor(((p + 1) * n) / breite)));
    let spitze = 0, b = 0, c = 0, d = 0, m = 0;
    for (let i = von; i < bis; i++) {
      const j = i * 4;
      if ((werte[j] | werte[j + 1] | werte[j + 2] | werte[j + 3]) === 0) continue;
      if (werte[j] > spitze) spitze = werte[j];
      b += L[werte[j + 1]];
      c += L[werte[j + 2]];
      d += L[werte[j + 3]];
      m += 1;
    }
    if (m === 0) continue;
    aus[p * 4] = spitze;
    aus[p * 4 + 1] = Math.round(byteAusLeistung(b / m));
    aus[p * 4 + 2] = Math.round(byteAusLeistung(c / m));
    aus[p * 4 + 3] = Math.round(byteAusLeistung(d / m));
  }
  return aus;
}

/** Das q-Perzentil einer sortierten Liste (nächster Rang). */
function perzentilSortiert(sortiert, q) {
  if (sortiert.length === 0) return 0;
  return sortiert[Math.min(sortiert.length - 1, Math.max(0, Math.round(q * (sortiert.length - 1))))];
}

/**
 * Die Höhen der Strukturkarte je Pixel und Band, 0 … 1, mit dem Kontrast des Tracks: Das `pOben`-Perzentil eines Bands
 * steht auf 1, `spanneDb` darunter auf 0 — reicht der Track tiefer (sein `pUnten`-Perzentil liegt weiter unten), dann
 * dorthin. Eine Höhe sagt so „wie weit unter dem gewohnten Pegel dieses Bands“: Ein Break 20 dB unter dem Drop fällt auf
 * null, ein Band, das kaum schwankt, bleibt ruhig — eine feste Perzentil-Spreizung bliese dort Schwankungen von einem
 * Byte auf die ganze Höhe auf.
 *
 * @param {Uint8Array} verdichtet aus `verdichteMittel`
 * @param {{spanneDb?: number, pUnten?: number, pOben?: number}} [optionen]
 * @returns {Float32Array} `breite · 3` (tief, mitte, hoch)
 */
export function strukturHoehen(verdichtet, { spanneDb = 20, pUnten = 0.1, pOben = 0.75 } = {}) {
  const n = verdichtet && typeof verdichtet.length === 'number' ? Math.floor(verdichtet.length / 4) : 0;
  const aus = new Float32Array(n * 3);
  if (n === 0) return aus;
  for (let band = 0; band < 3; band++) {
    const werte = [];
    for (let i = 0; i < n; i++) if (verdichtet[i * 4] > 0) werte.push(verdichtet[i * 4 + 1 + band]);
    if (werte.length === 0) continue;
    werte.sort((a, b) => a - b);
    const hi = perzentilSortiert(werte, pOben);
    const lo = Math.min(perzentilSortiert(werte, pUnten), hi - spanneDb * HWF1_BYTE_JE_DB);
    for (let i = 0; i < n; i++) {
      if (!(verdichtet[i * 4] > 0)) continue;
      const t = (verdichtet[i * 4 + 1 + band] - lo) / (hi - lo);
      aus[i * 3 + band] = t <= 0 ? 0 : t >= 1 ? 1 : t;
    }
  }
  return aus;
}

/**
 * Der Bass je Takt ab Takt 1: das Leistungsmittel der HWF1-Werte `low` (Tiefpass 600 Hz, Spitze je Bucket in der
 * dB-Skala) über alle Buckets, deren Mitte im Takt liegt, als Byte derselben Skala. Takte ohne Bucket oder nur mit
 * Stille bekommen NaN.
 *
 * @param {Uint8Array} werte HWF1 `[peak, low, mid, high]` je Bucket
 * @param {number} buckets
 * @param {number} sekundenJeBucket `stride / abtastrate`
 * @param {{intervalS: number, beatsPerBar: number, ersterTaktS: number}|null} raster
 * @param {number} dauerS
 * @returns {Float32Array}
 */
export function bassJeTakt(werte, buckets, sekundenJeBucket, raster, dauerS) {
  if (!raster || !(raster.intervalS > 0) || !(raster.beatsPerBar >= 1) || !(sekundenJeBucket > 0) || !(dauerS > 0)) {
    return new Float32Array(0);
  }
  const taktS = raster.beatsPerBar * raster.intervalS;
  const anzahl = Math.max(0, Math.ceil((dauerS - raster.ersterTaktS) / taktS - 1e-9));
  const summe = new Float64Array(anzahl);
  const zahl = new Uint32Array(anzahl);
  const n = Math.min(buckets, Math.floor((werte?.length ?? 0) / 4));
  for (let i = 0; i < n; i++) {
    const j = i * 4;
    if ((werte[j] | werte[j + 1] | werte[j + 2] | werte[j + 3]) === 0) continue;
    const takt = Math.floor(((i + 0.5) * sekundenJeBucket - raster.ersterTaktS) / taktS);
    if (takt < 0 || takt >= anzahl) continue;
    summe[takt] += HWF1_LEISTUNG[werte[j + 1]];
    zahl[takt] += 1;
  }
  const aus = new Float32Array(anzahl);
  for (let t = 0; t < anzahl; t++) aus[t] = zahl[t] > 0 ? byteAusLeistung(summe[t] / zahl[t]) : Number.NaN;
  return aus;
}

/**
 * Wo der Bass geht und wiederkommt, je Takt (Strukturkarte und der Satz „Bass zurück in …“). Bezug ist das
 * 75. Perzentil aller Takte mit Inhalt — in einem Techno-Track der Pegel mit Bass.
 *
 * @param {Float32Array|number[]} jeTakt aus `bassJeTakt`
 * @returns {{da: Uint8Array, wechsel: {takt: number, art: 'weg'|'ein'}[], bezug: number}}
 */
export function bassVerlauf(jeTakt, { wegDb = 10, einDb = 6, mindestTakte = 2 } = {}) {
  const n = jeTakt?.length ?? 0;
  const da = new Uint8Array(n);
  const gueltig = [];
  for (let t = 0; t < n; t++) if (Number.isFinite(jeTakt[t])) gueltig.push(jeTakt[t]);
  if (gueltig.length === 0) return { da, wechsel: [], bezug: Number.NaN };
  gueltig.sort((a, b) => a - b);
  const bezug = perzentilSortiert(gueltig, 0.75);
  const wegUnter = bezug - wegDb * HWF1_BYTE_JE_DB;
  const einAb = bezug - einDb * HWF1_BYTE_JE_DB;
  let zustand = 0;
  for (let t = 0; t < n; t++) {
    const w = jeTakt[t];
    if (!Number.isFinite(w)) zustand = 0;
    else if (zustand === 1 && w < wegUnter) zustand = 0;
    else if (zustand === 0 && w >= einAb) zustand = 1;
    da[t] = zustand;
  }
  // Zu kurze Abschnitte dem davor zuschlagen; der erste Abschnitt bleibt (davor gibt es nichts).
  let anfang = 0;
  while (anfang < n) {
    let ende = anfang;
    while (ende < n && da[ende] === da[anfang]) ende += 1;
    if (anfang > 0 && ende - anfang < mindestTakte && ende < n) da.fill(da[anfang - 1], anfang, ende);
    anfang = ende;
  }
  const wechsel = [];
  for (let t = 1; t < n; t++) {
    if (da[t] !== da[t - 1]) wechsel.push({ takt: t, art: da[t] ? 'ein' : 'weg' });
  }
  return { da, wechsel, bezug };
}

/**
 * Der Satz zum Bass am Kopf: „Bass zurück in 6 Takten · T 105“ oder „Bass weg in 1 Takt · T 89“ — der nächste Wechsel
 * hinter dem laufenden Takt, höchstens `bisTakte` (zwei Phrasen) voraus: Ein Countdown über 170 Takte sagt einem DJ
 * nichts, das zeigt die Zeitachse. Ohne Wechsel in Reichweite, ohne Verlauf oder vor Takt 1: ''.
 *
 * @param {{wechsel: {takt: number, art: string}[]}|null} verlauf
 * @param {number} taktJetzt der laufende Takt ab Takt 1, 0-basiert und gebrochen (`taktVon`)
 * @param {{bisTakte?: number}} [optionen]
 * @returns {string}
 */
export function bassSatz(verlauf, taktJetzt, { bisTakte = 32 } = {}) {
  if (!verlauf || !Number.isFinite(taktJetzt)) return '';
  const jetzt = Math.floor(taktJetzt);
  const naechster = verlauf.wechsel.find((w) => w.takt > jetzt);
  if (!naechster || naechster.takt - jetzt > bisTakte) return '';
  const takte = naechster.takt - jetzt;
  const wie = naechster.art === 'ein' ? 'Bass zurück' : 'Bass weg';
  return `${wie} in ${takte} ${takte === 1 ? 'Takt' : 'Takten'} · T ${naechster.takt + 1}`;
}

const ARTEN = ['fehlt', 'laedt', 'da', 'kaputt'];

/**
 * Der Ladestreifen unter der Übersicht: je Plan-Eintrag sein Bereich und sein Stand (0 fehlt, 1 lädt, 2 da,
 * 3 nicht lesbar), benachbarte gleiche zusammengefasst.
 *
 * @returns {{vonPx: number, bisPx: number, art: 'fehlt'|'laedt'|'da'|'kaputt'}[]}
 */
export function ladestreifen(plan, stand, dauerS, breitePx, rate) {
  const aus = [];
  const eintraege = plan?.eintraege ?? [];
  for (let i = 0; i < eintraege.length; i++) {
    const e = eintraege[i];
    const vonS = rate > 0 ? e.vonFrame / rate : e.vonS;
    const bisS = rate > 0 ? e.bisFrame / rate : e.bisS;
    const art = ARTEN[stand?.[i] ?? 0] ?? 'fehlt';
    const vonPx = sAnPx(vonS, dauerS, breitePx);
    const bisPx = sAnPx(bisS, dauerS, breitePx);
    const letzte = aus[aus.length - 1];
    if (letzte && letzte.art === art && Math.abs(letzte.bisPx - vonPx) < 1e-6) letzte.bisPx = bisPx;
    else aus.push({ vonPx, bisPx, art });
  }
  return aus;
}
