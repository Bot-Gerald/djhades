/**
 * Die Kurve des Kanalfaders.
 *
 * Der Schieber `[data-rolle="gain"]` traegt seine Stellung als `value`,
 * gleichmaessig von -60 bis 0 gestuft; bei der linearen Kurve sind Stellung und
 * Dezibel dieselbe Zahl.
 */

/** Unterer Anschlag des Kanalfaders in Dezibel — wie `[data-rolle="gain"]` im HTML. */
export const KANALFADER_MIN_DB = -60;
/** Oberer Anschlag des Kanalfaders in Dezibel. */
export const KANALFADER_MAX_DB = 0;

/**
 * Der Exponent der "scharfen" Kurve — derselbe wie `KURVE_MAX_EXPONENT` in
 * `engine/src/audio/dsp/xfade.rs`. Eine zweite, abweichende Zahl waere eine
 * zweite Wahrheit ueber "scharf".
 */
export const KANALFADER_SCHARF_EXPONENT = 1000;

/** Die drei waehlbaren Kurven, in der Reihenfolge, in der sie im `<select>` stehen. */
export const KANALFADER_KURVEN = ['linear', 'logarithmisch', 'scharf'];

/** Die Vorgabe: Stellung und Dezibel sind dieselbe Zahl. */
export const KANALFADER_KURVE_VORGABE = 'linear';

/**
 * Faengt eine unbekannte oder fehlende Kurve ab und liefert die Vorgabe.
 * Dieselbe Vorsicht wie bei `Filtertyp`: eine verwitterte Ablage (alte
 * Version, von Hand editiert) darf nie eine Ausnahme werfen.
 * @param {unknown} wert
 * @returns {string}
 */
export function kanalfaderKurve(wert) {
  return KANALFADER_KURVEN.includes(/** @type {string} */ (wert))
    ? /** @type {string} */ (wert)
    : KANALFADER_KURVE_VORGABE;
}

/**
 * Die Gain-Kurve der "scharfen" Stellung ueber der Reise 0..1 — ein
 * Potenzgesetz um die Mitte, symmetrisch: bei 0,5 steht sie exakt auf 0,5,
 * darunter faellt sie zur Null, darueber steigt sie zur Eins, beides mit
 * demselben Exponenten wie die "scharfe" Crossfader-Kurve.
 * @param {number} t 0..1
 * @returns {number} 0..1
 */
function scharfeGain(t) {
  const e = KANALFADER_SCHARF_EXPONENT;
  return t <= 0.5 ? 0.5 * Math.pow(2 * t, e) : 1 - 0.5 * Math.pow(2 * (1 - t), e);
}

/**
 * Umkehrung von `scharfeGain`: aus dem Gain die Reise 0..1.
 *
 * Nicht eindeutig nahe den Raendern. Der Exponent 1000 draengt praktisch die ganze
 * untere Haelfte der Reise auf Gains, die unterhalb der -60-dB- Klemme liegen —
 * mehrere Stellungen liefern dann dieselbe geklemmte Dezibelzahl, und die
 * Umkehrung kann nur eine davon zurueckgeben.
 * @param {number} gain 0..1
 * @returns {number} 0..1
 */
function scharfeGainUmkehr(gain) {
  const e = KANALFADER_SCHARF_EXPONENT;
  const g = Math.min(1, Math.max(0, gain));
  return g <= 0.5 ? 0.5 * Math.pow(g / 0.5, 1 / e) : 1 - 0.5 * Math.pow((1 - g) / 0.5, 1 / e);
}

/**
 * Dezibel aus der Reglerstellung `raw` unter der gewaehlten Kurve.
 *
 * `raw` ist die Zahl, die der Schieber traegt, -60..0. Bei `linear` ist das
 * Ergebnis `raw` selbst, ohne jede Rechnung.
 * @param {string} kurve
 * @param {number} raw KANALFADER_MIN_DB..KANALFADER_MAX_DB
 * @returns {number} Dezibel, geklemmt auf KANALFADER_MIN_DB..KANALFADER_MAX_DB
 */
export function kanalfaderDb(kurve, raw) {
  if (kanalfaderKurve(kurve) === 'linear') return raw;
  const spanne = KANALFADER_MAX_DB - KANALFADER_MIN_DB;
  // NaN oder unendlich entgleisen nicht, sondern gelten als Anschlag unten -
  // dieselbe Vorsicht wie `totzone()` in dsp/xfade.rs.
  const t = Number.isFinite(raw) ? Math.min(1, Math.max(0, (raw - KANALFADER_MIN_DB) / spanne)) : 0;
  const gain = kurve === 'scharf' ? scharfeGain(t) : t;
  // 20*log10(0) ist -Infinity, kein NaN: Das Klemmen darunter braucht keinen
  // Sonderfall fuer den Anschlag ganz unten (t=0, Gain=0) — "unten gegen
  // minus unendlich, hier gekappt auf den geltenden Bereich".
  return Math.max(KANALFADER_MIN_DB, 20 * Math.log10(gain));
}

/**
 * Umkehrung von `kanalfaderDb`: aus einer bereits geltenden Dezibelzahl (wie
 * die Engine sie im Statusbericht meldet) die Reglerstellung `raw`, die sie
 * unter dieser Kurve erzeugt haette.
 *
 * Noetig fuer den Spiegel: Ohne sie spraenge der Schieber bei jedem Statusbericht
 * auf eine andere Stelle als die, an der die Hand ihn liess.
 * @param {string} kurve
 * @param {number} db
 * @returns {number} KANALFADER_MIN_DB..KANALFADER_MAX_DB
 */
export function kanalfaderRaw(kurve, db) {
  if (kanalfaderKurve(kurve) === 'linear') return db;
  if (!Number.isFinite(db)) return KANALFADER_MIN_DB;
  const gain = Math.pow(10, db / 20);
  const t = kurve === 'scharf' ? scharfeGainUmkehr(gain) : Math.min(1, Math.max(0, gain));
  return KANALFADER_MIN_DB + (KANALFADER_MAX_DB - KANALFADER_MIN_DB) * t;
}
