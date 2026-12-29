// Das Hauptbild von Kokytos: die Aufnahme als Welle, darin ihre Schnipsel, jeder auf seiner Taste.
//
//   Leiste    Aufnehmen über das Mikrofon oder vom Rechner, der Name der Aufnahme (ein Klick wählt eine andere), wie geteilt wird, die Klinge
//   Tasten    jede spielt: die mit Nummer ihren Schnipsel, danach beginnt die Reihe von vorn; in „Ton“ spielen alle den gewählten
//   Streifen  nur wenn die Datei länger ist als das geladene Fenster: die ganze Datei, darin das Fenster zum Verschieben
//   Aufnahme  solange sie läuft, wächst statt der Welle der gemessene Pegel
import { groessenWaechter } from './dock-zug.js';
import { abonniere } from './abgriff.js';
import { notenName } from './piano-roll.js';
import { liesAusschnitt } from './schnitt-welle.js';
import { istObertaste, maleTasten, tasteBei, tastenlageFuer } from './geraet-tasten.js';
import { sichtVon } from './sicht-melder.js';
import { rgba } from './geraet-zeilen.js';
import { legeWort } from './leinwand-wort.js';
import { symbol } from './symbole.js';
import { FEIN } from './rad-regel.js';
import { sichtSchub, sichtZoom } from './sichtfenster.js';

const klemme = (w, a = 0, b = 1) => Math.min(b, Math.max(a, w));

// ── Rechnung ────────────────────────────────────────────────────────────────────────────────────────────────────
/** Die Taste des ersten Schnipsels (C2). */
export const ERSTE_TASTE = 36;
export const SCHNIPSEL_MAX = 64;
/** Das längste Fenster in Frames (32 s bei 48 kHz). */
export const FENSTER_FRAMES = 1_572_864;
/** Kürzer wird kein Schnipsel; so viel vor seinem Schlag beginnt er; so dicht am Anfang gehört ein Schlag dem ersten (Sekunden). */
const ENG_S = 0.01, VORLAUF_S = 0.0015, ANFANG_S = 0.03;
/** Die Stufen von „Takte“ und „Stottern“ in Takten; 0 heißt: von selbst und aus. */
export const SCHLEIFEN_TAKTE = Object.freeze([0, 0.5, 1, 2, 4, 8, 16, 32]);
export const STOTTER_TAKTE = Object.freeze([0, 1 / 4, 1 / 8, 1 / 12, 1 / 16, 1 / 24, 1 / 32, 1 / 64]);

/** Die Aufnahme einer Spur, wie sie im Projekt steht; `ab` und `frames` sind das Fenster in Frames der Datei. */
export function materialVon(projekt, spurId) {
  const inst = projekt?.tracks?.find((t) => t.id === spurId)?.content?.instrument;
  const quelle = inst?.sampleSourceId ? projekt.sources?.find((s) => s.id === inst.sampleSourceId) : null;
  const rate = quelle?.format?.sampleRate, alle = quelle?.format?.frames;
  if (!(rate > 0) || !(alle > 0)) return null;
  const f = inst.parameters?.sampleAusschnitt, ab = f?.anfang ?? 0, frames = f?.laenge ?? alle;
  return { quelle: quelle.id, pfad: quelle.location, name: quelle.name, rate, dateiFrames: alle, ab, frames,
    grenzen: geordnet(inst.parameters?.schnipsel ?? [], frames, rate) };
}

/** Ordnet Grenzen: die erste bei 0, aufsteigend, keine zu eng, höchstens 64. */
export function geordnet(grenzen, frames, rate) {
  const eng = Math.max(1, Math.trunc(ENG_S * rate)), aus = [0];
  for (const g of grenzen.filter((x) => x < frames).sort((a, b) => a - b)) {
    if (g >= aus[aus.length - 1] + eng && frames - g >= Math.min(eng, frames) && aus.length < SCHNIPSEL_MAX) aus.push(g);
  }
  return aus;
}
/** Anfang und Ende eines Schnipsels in Frames des Fensters. */
export const stueck = (grenzen, i, frames) => [grenzen[i] ?? 0, grenzen[i + 1] ?? frames];
/** Was davon klingt: Start und Länge sind Anteile, die Länge zählt ab dem Start. */
export function hoerbar([von, bis], start, laenge) {
  const ab = von + klemme(start) * (bis - von);
  return [ab, ab + klemme(laenge) * (bis - ab)];
}
/** Der Schnipsel an einer Stelle des Fensters. */
export function schnipselBei(grenzen, frame) {
  let i = 0;
  while (i + 1 < grenzen.length && grenzen[i + 1] <= frame) i += 1;
  return i;
}
/** Rückt die Grenze `i` (ab 1), so weit die Nachbarn es lassen. */
export function rueckeGrenze(grenzen, i, frame, frames, rate) {
  if (i < 1 || i >= grenzen.length) return grenzen;
  const eng = Math.max(1, Math.trunc(ENG_S * rate)), neu = grenzen.slice();
  neu[i] = Math.round(klemme(frame, grenzen[i - 1] + eng, (grenzen[i + 1] ?? frames) - eng));
  return neu;
}
/** Eine Grenze mehr; `null`, wenn dort kein Platz oder keine Taste mehr frei ist. */
export function schneide(grenzen, frame, frames, rate) {
  const neu = geordnet([...grenzen, Math.round(frame)], frames, rate);
  return neu.length > grenzen.length ? neu : null;
}
export const ohneGrenze = (grenzen, i) => (i > 0 && i < grenzen.length ? grenzen.filter((_, n) => n !== i) : grenzen);
/** `n` gleiche Teile; jeder außer dem ersten beginnt kurz vor seinem Schlag. */
export const gleicheTeile = (n, frames, rate) => geordnet(Array.from({ length: n }, (_, i) => Math.max(0, Math.round(frames * i / n - VORLAUF_S * rate))), frames, rate);
/** Schläge (Sekunden der Datei) als Grenzen im Fenster ab `ab`. */
export const ausSchlaegen = (sekunden, { ab, frames, rate }) => geordnet(sekunden.map((s) => Math.round((s - VORLAUF_S) * rate) - ab).filter((g) => g >= ANFANG_S * rate), frames, rate);
/** Die `n` kräftigsten Schläge. */
export function kraeftigste(schlaege, n) {
  return schlaege.map((s, i) => [s, i]).sort((a, b) => b[0].staerke - a[0].staerke || a[1] - b[1]).slice(0, n).map(([s]) => s.s).sort((a, b) => a - b);
}
/** Wie viele Schnipsel „Schläge“ von selbst schneidet: jeder Schlag, der wenigstens ein Zehntel des kräftigsten hat. */
export const vorgabeZahl = (schlaege) => 1 + Math.min(SCHNIPSEL_MAX - 1, schlaege.filter((s) => s.staerke >= 26).length || schlaege.length);
/** Füllt die Aufnahme bei diesem Tempo gerade eine übliche Zahl von Takten? Dann ist sie eine Schleife. */
export const istSchleife = (sekunden, bpm) => bpm > 0 && [0.5, 1, 2, 4, 8, 16].some((t) => Math.abs(sekunden * bpm / 240 / t - 1) < 0.01);
/** Welcher Teil einer Datei ins Fenster kommt: ohne die Stille vorn und hinten (40 dB unter der Spitze), aus einer langen Datei
 * vier Takte (ohne Tempo acht Sekunden) ab dem ersten Ton; eine Schleife bleibt ganz. Eine eigene Aufnahme (`eigene`) füllt das
 * Fenster, so weit es reicht; `rest` sagt dann, dass dahinter noch etwas klingt. `w`: die Hülle der ganzen Datei. */
export function fensterAus(w, { rate, frames, bpm = 0, eigene = false }) {
  if (frames <= FENSTER_FRAMES && istSchleife(frames / rate, bpm)) return { ab: 0, frames };
  const leise = w ? 0.01 * w.hoechst : 0, laut = (i) => Math.max(w.spitze[i], -w.tal[i]) > leise;
  let i = 0, j = (w?.n ?? 0) - 1;
  while (i <= j && !laut(i)) i += 1;
  while (j > i && !laut(j)) j -= 1;
  let ab = 0, bis = frames;
  if (w && i <= j) {
    ab = Math.max(0, Math.round(w.ab + i * w.je - 0.01 * rate));
    bis = Math.min(frames, Math.round(w.ab + (j + 1) * w.je + 0.05 * rate));
    if (ab < 0.02 * rate) ab = 0;
    if (frames - bis < 0.1 * rate) bis = frames;
  }
  if (bis - ab > FENSTER_FRAMES && eigene) return { ab, frames: FENSTER_FRAMES, rest: true };
  if (bis - ab > FENSTER_FRAMES) return { ab, frames: Math.min(FENSTER_FRAMES, bis - ab, Math.round((bpm > 0 ? 960 / bpm : 8) * rate)) };
  return { ab, frames: bis - ab };
}
/** Dieselben Grenzen in einem anderen Fenster: Jede bleibt an ihrer Stelle der Aufnahme. */
export const imFenster = (grenzen, alt, neu, rate) => geordnet(grenzen.slice(1).map((g) => alt.ab + g - neu.ab).filter((g) => g > 0), neu.frames, rate);

/** Wie viele Takte die Schleife füllt: die Stufe, oder von selbst die nächste zur Länge der Aufnahme. */
export function schleifenTakte(stufe, sekunden, bpm) {
  const n = SCHLEIFEN_TAKTE[Math.round(stufe)] ?? 0;
  if (n > 0) return n;
  const takte = Math.max(1e-6, sekunden / (240 / Math.max(1, bpm)));
  return SCHLEIFEN_TAKTE.slice(1).reduce((beste, t) => (Math.abs(Math.log2(takte / t)) < Math.abs(Math.log2(takte / beste)) ? t : beste));
}
/** Das Tempo, in dem die Aufnahme von sich aus läuft, wenn sie `takte` Takte füllt. */
export const eigenTempo = (takte, sekunden) => takte * 240 / Math.max(1e-6, sekunden);

/** Die Taste eines Schnipsels. */
export const taste = (i) => ERSTE_TASTE + i;

// ── Die Welle ───────────────────────────────────────────────────────────────────────────────────────────────────
/** Der lineare Betrag eines Bytes der Hüllkurve: 127 Stufen über 48 dB. */
const LINEAR = Float32Array.from({ length: 128 }, (_, b) => (b ? 10 ** ((b / 127 * 48 - 48) / 20) : 0));
const linear = (b) => (b < 0 ? -LINEAR[Math.min(127, -b)] : LINEAR[b]);

/** Aus einem gelesenen Ausschnitt die Hülle beider Kanäle zusammen: Tal, Spitze und Effektivwert je Spalte, linear. */
export function huelleAus(a) {
  if (!a) return null;
  const n = a.spalten, tal = new Float32Array(n), spitze = new Float32Array(n), kern = new Float32Array(n);
  let hoechst = 0;
  for (let i = 0; i < n; i += 1) {
    const p = i * a.schritt, h = a.huelle;
    tal[i] = linear(Math.min(h[p], h[p + 2]));
    spitze[i] = linear(Math.max(h[p + 1], h[p + 3]));
    kern[i] = LINEAR[Math.min(127, Math.abs(Math.max(h[p + 4], h[p + 5])))];
    hoechst = Math.max(hoechst, spitze[i], -tal[i]);
  }
  return { ab: a.erstesFrame, je: a.jeSpalte, n, tal, spitze, kern, hoechst };
}
/** Tal, Spitze und Kern zwischen zwei Stellen der Datei; zwischen zwei Spalten liegen Zwischenwerte. */
export function huelleBei(w, von, bis) {
  const a = (von - w.ab) / w.je, b = (bis - w.ab) / w.je;
  if (b <= 0 || a >= w.n) return [0, 0, 0];
  if (b - a < 1.2) {
    const m = klemme((a + b) / 2 - 0.5, 0, w.n - 1), i = Math.floor(m), j = Math.min(w.n - 1, i + 1), t = m - i;
    const misch = (l) => l[i] + (l[j] - l[i]) * t;
    return [misch(w.tal), misch(w.spitze), misch(w.kern)];
  }
  let tal = 0, spitze = 0, kern = 0;
  for (let i = Math.max(0, Math.floor(a)); i < Math.min(w.n, Math.ceil(b)); i += 1) {
    if (w.tal[i] < tal) tal = w.tal[i];
    if (w.spitze[i] > spitze) spitze = w.spitze[i];
    if (w.kern[i] > kern) kern = w.kern[i];
  }
  return [tal, spitze, kern];
}
/** Wie hoch ein Ausschlag steht (−1 bis 1): auf die Spitze bezogen und angehoben, damit Leises lesbar bleibt. */
export const ausschlag = (wert, hoechst) => (hoechst > 0 ? Math.sign(wert) * (Math.abs(wert) / hoechst) ** 0.7 : 0);

/** Die Welle zwischen zwei Bildpunkten als geschlossene Fläche. `frame(x)`: Stelle der Datei. `teil`: 'huelle' oder 'kern'. */
export function wellenPfad(w, x0, x1, frame, mitte, halb, teil = 'huelle') {
  const p = new Path2D(), oben = [], unten = [];
  const n = Math.max(1, Math.ceil(x1 - x0));
  for (let i = 0; i <= n; i += 1) {
    const x = Math.min(x1, x0 + i), [tal, spitze, kern] = huelleBei(w, frame(x - 0.5), frame(x + 0.5));
    const hoch = Math.max(0.4, halb * ausschlag(teil === 'kern' ? kern : spitze, w.hoechst)), tief = Math.max(0.4, -halb * ausschlag(teil === 'kern' ? -kern : tal, w.hoechst));
    oben.push([x, mitte - hoch]);
    unten.push([x, mitte + tief]);
  }
  oben.forEach(([x, y], i) => (i ? p.lineTo(x, y) : p.moveTo(x, y)));
  for (let i = unten.length - 1; i >= 0; i -= 1) p.lineTo(unten[i][0], unten[i][1]);
  p.closePath();
  return p;
}

// ── Die Vorwegnahme der Tat ─────────────────────────────────────────────────────────────────────────────────────
export function materialLokal(spurId, { ausschnitt, schnipsel } = {}) {
  const lokal = (p, daten) => {
    const bild = daten?.material, spur = p?.tracks?.find((t) => t.id === spurId), inst = spur?.content?.instrument;
    if (!inst || (daten && !bild) || (bild && !p.sources?.some((s) => s.id === bild.quelle?.id))) return daten ? null : p;
    const { schnipsel: altS, sampleAusschnitt: altA, ...rest } = inst.parameters ?? {};
    const fenster = bild ? bild.ausschnitt : ausschnitt === undefined ? altA : ausschnitt ? { ...(altA ?? {}), ...ausschnitt } : null;
    const liste = bild ? bild.schnipsel : schnipsel ?? altS;
    const parameters = { ...rest, ...(fenster ? { sampleAusschnitt: fenster } : {}), ...(liste?.length > 1 ? { schnipsel: liste } : {}) };
    const instrument = { ...inst, parameters, ...(bild ? { sampleSourceId: bild.quelle.id } : {}) };
    return { ...p, tracks: p.tracks.map((t) => (t === spur ? { ...t, content: { ...t.content, instrument } } : t)) };
  };
  lokal.ausAntwort = true;
  return lokal;
}

/** Die Sätze am Notenknopf und an „Melodie“, solange nichts dagegen spricht. */
export const INS_MUSTER = 'Ins Muster legen: jeder Schnipsel mit seiner Taste, dort, wo er in der Aufnahme steht';
export const ALS_MELODIE = 'Melodie: Die gesungene Zeile steht als Noten im Muster, in der Tonart des Stücks. Mit Umschalt auf Halbtönen, wie gesungen';
/** Die zwei Wege, etwas aufzunehmen; `quelle` wie im Protokoll. Unter −80 dBFS ist am Rechner nichts zu hören (`rechneraufnahme.rs`). */
const AUFNEHMER = Object.freeze([
  { quelle: 'mikrofon', bild: 'mikro', wort: 'Aufnehmen', satz: 'Über das Mikrofon aufnehmen: Danach liegen die Schnipsel gleich auf den Tasten. Ein Rechtsklick wählt das Mikrofon.' },
  { quelle: 'rechner', bild: 'rechner', wort: 'Vom Rechner', satz: 'Aufnehmen, was andere Programme gerade spielen, ohne Mikrofon und ohne dein Stück: Danach liegen die Schnipsel gleich auf den Tasten. Fremde Musik ist nur für dich, nicht zum Veröffentlichen.' },
]);
const UNHOERBAR = 1e-4;

// ── Das Feld ────────────────────────────────────────────────────────────────────────────────────────────────────
/** So nah muss der Zeiger einer Grenze sein. */
const GRIFF_PX = 5;
/** Rand links und rechts, damit die Kanten des Fensters greifbar bleiben. */
const RAND_PX = 10;
/** Enger zeigt die Sicht nie (Sekunden): Dort liegen die Messpunkte der Welle schon weit auseinander. */
const SICHT_S = 0.1;
/** Kürzer wird das Fenster nicht (Sekunden). */
const FENSTER_S = 0.05;
/** Beim Ziehen einer Grenze klingt ihr Schnipsel höchstens so oft neu (ms). */
const ANSCHLAG_MS = 260;

const zahl = (w, stellen = 2) => w.toLocaleString('de-DE', { minimumFractionDigits: stellen, maximumFractionDigits: stellen });
const sekunden = (s) => (s < 1 ? `${Math.round(1000 * s)} ms` : `${zahl(s, s < 10 ? 2 : 1)} s`);

// Die Stile der Leiste und des Streifens stehen hier, weil sie nur zu diesem Bild gehören.
const STIL = `
.ks { display: grid; grid-template-rows: 27px minmax(0, 1fr) auto; width: 100%; height: 100%; min-width: 0; overflow: hidden; }
.ks-leiste { display: flex; align-items: center; gap: 12px; min-width: 0; padding: 0 9px 0 6px; box-shadow: inset 0 -1px 0 var(--gi-gitter-fein); }
.ks-gruppe { display: flex; align-items: center; gap: 1px; flex: none; }
.ks-taste { display: inline-flex; align-items: center; gap: 5px; height: 19px; min-width: 22px; padding: 0 6px; border: 0; border-radius: var(--radius-xs); background: none;
  box-shadow: inset 0 0 0 1px var(--gi-gitter-fein); font: inherit; font-size: 11.5px; line-height: 19px; font-variant-numeric: tabular-nums; color: var(--gi-achse); }
.ks-taste:hover:not(:disabled) { color: var(--schrift); box-shadow: inset 0 0 0 1px var(--gi-gitter); }
.ks-taste[aria-pressed="true"] { background: var(--griff); color: var(--schrift); box-shadow: inset 0 0 0 1px var(--gi-gitter); }
.ks-taste:disabled { opacity: 0.4; }
.ks-taste .sym { flex: none; width: 14px; height: 14px; color: var(--gi-licht); }
.ks-name { max-width: 30%; min-width: 0; padding-left: 5px; color: var(--schrift); font-weight: 600; }
.ks-name > span { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
.ks-wort { margin-right: 5px; font-size: 11px; color: var(--gi-achse); }
.ks-regler { width: 92px; height: 19px; margin: 0 2px 0 6px; appearance: none; background: linear-gradient(var(--gi-gitter), var(--gi-gitter)) center / 100% 2px no-repeat; cursor: ew-resize; }
.ks-regler::-webkit-slider-thumb { appearance: none; width: 7px; height: 13px; border-radius: 1.5px; background: var(--gi-licht); }
.ks-regler:disabled { opacity: 0.4; }
.ks-stand { margin-left: auto; min-width: 0; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; font-size: 11.5px; font-variant-numeric: tabular-nums; color: var(--gi-mess); }
.ks-stand[data-hinweis] { color: var(--schrift); }
.ks-nimm, .ks-lied { color: var(--schrift); font-weight: 600; }
.ks-lied { margin-left: 5px; }
.ks-nimm .sym { color: var(--display-schlecht); }
/* „Fertig“ ist so breit wie das Wort davor: Die Taste bleibt unter dem Zeiger, und die Leiste springt nicht. */
.ks-nimm > span { display: inline-grid; justify-items: start; }
.ks-nimm > span::after { content: attr(data-breit); height: 0; visibility: hidden; }
.ks-nimm[aria-pressed="true"] { background: var(--display-schlecht); color: #fff; box-shadow: none; }
.ks-nimm[aria-pressed="true"] .sym { color: #fff; }
.ks-bild, .ks-streifen { position: relative; min-width: 0; min-height: 0; overflow: hidden; touch-action: none; }
.ks-bild:focus-visible { outline: 1px solid var(--gi-licht); outline-offset: -1px; }
.ks-streifen { height: 18px; box-shadow: inset 0 1px 0 var(--gi-gitter-fein); }
.ks-streifen[hidden] { display: none; }
.ks canvas { position: absolute; inset: 0; width: 100%; height: 100%; pointer-events: none; }
/* Die erste Aufnahme läuft hinter Satz und Tasten vorbei: Sie stehen auf dem Grund des Felds. */
.ks-leer { position: absolute; inset: 0; margin: auto; display: grid; justify-items: center; gap: 14px; width: fit-content; height: fit-content; padding: 10px 16px; background: var(--gi-glas); font-size: 13px; color: var(--gi-achse); }
.ks-leer[hidden], .ks-leer .ks-taste[hidden] { display: none; }
.ks-leer > div { display: flex; gap: 10px; }
.ks-leer .ks-taste { height: 38px; padding: 0 20px 0 16px; gap: 9px; font-size: 15px; font-weight: 600; color: var(--schrift); box-shadow: inset 0 0 0 1px var(--gi-gitter); }
.ks-leer .ks-taste .sym { width: 20px; height: 20px; }
.ks-leer .ks-nimm[aria-pressed="true"] { background: var(--display-schlecht); box-shadow: none; }
.ks-leiste[data-leer] { visibility: hidden; }
.gf-kokytos .gi-auswahl[data-wirkt="nein"] { opacity: 0.42; }
.gf-kokytos .gi-auswahl[data-wirkt="nein"]:is(:hover, :focus-within) { opacity: 1; }
`;
let stilDa = false;
function setzeStil() {
  if (stilDa || typeof CSSStyleSheet !== 'function' || !document.adoptedStyleSheets) return;
  const blatt = new CSSStyleSheet();
  blatt.replaceSync(STIL);
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, blatt];
  stilDa = true;
}

/**
 * Baut das Feld in `platz`.
 * @param {HTMLElement} platz
 * @param {object} o
 * @param {() => object|null} o.material die Aufnahme im Projekt (`materialVon`)
 * @param {(id: string) => number} o.wert ein Regler, wie man ihn hört
 * @param {(werte: object) => void} o.stelle
 * @param {() => object} o.farben
 * @param {(weg: string) => Promise<Response>} o.holen
 * @param {() => object|null} o.quelle die Spur für den Abgriff
 * @param {() => number} o.bpm
 * @param {(wunsch: object, grenzen: number[]) => void} o.schreibe eine Tat: Fenster, Grenzen
 * @param {(grenzen: number[]) => void} o.live dieselben Grenzen sofort im Klang
 * @param {(note: number|null) => void} o.spiele hält einen Ton; `null` lässt los
 * @param {() => boolean} o.anspielen ob ein Zug an einer Grenze klingen soll
 * @param {((knopf: HTMLElement) => void)|null} o.waehle öffnet die Wahl der Aufnahme
 * @param {(m: object) => Promise<{ s: number, staerke: number }[]>} o.schlaege die gefundenen Schläge im Fenster
 * @param {((melodie?: boolean) => { satz: string, geht: boolean })|null} [o.legbar] was der Notenknopf (`melodie`: die Taste daneben) gerade täte oder warum nicht
 * @param {() => void} [o.lege] legt den Satz ins Muster
 * @param {(halbtoene: boolean) => void} [o.melodie] legt ihn als Melodie
 * @param {((knopf: HTMLElement, quelle: string, neu?: boolean) => void)|null} o.nimmAuf beginnt oder beendet eine Aufnahme; `neu` fragt vorher nach dem Mikrofon
 * @param {() => void} o.beiStoff nach neuer Welle oder Auswahl
 * @param {(leer: boolean) => void} [o.beiLeer] ob noch keine Aufnahme da ist
 * @param {AbortSignal} o.signal
 */
export function baueSchnipselfeld(platz, o) {
  setzeStil();
  const { signal } = o, s = { signal };
  const baue = (tag, klasse, eltern, text = '') => { const e = document.createElement(tag); e.className = klasse; if (text) e.textContent = text; eltern.append(e); return e; };
  const knopf = (eltern, bild, wort, satz) => {
    const b = baue('button', 'ks-taste', eltern);
    b.type = 'button';
    b.title = satz;
    b.setAttribute('aria-label', satz);
    if (bild) b.append(symbol(bild, 14));
    if (wort) baue('span', '', b, wort);
    return b;
  };
  const wurzel = baue('div', 'ks', platz), leiste = baue('div', 'ks-leiste', wurzel);
  const aufnehmer = [];
  const baueAufnehmer = (eltern) => {
    for (const a of AUFNEHMER) {
      const k = knopf(eltern, a.bild, a.wort, a.satz);
      k.querySelector('span').dataset.breit = a.wort;
      k.classList.add('ks-nimm');
      k.setAttribute('aria-pressed', 'false');
      aufnehmer.push({ ...a, k, mitte: eltern !== leiste });
    }
  };
  baueAufnehmer(leiste);
  const name = knopf(leiste, 'welle', '…', 'Aufnahme wählen');
  name.classList.add('ks-name');
  // Die Sample-Wahl hängt sich an diesen Knopf.
  name.dataset.rolle = 'seq-sample';
  const nachSchlag = baue('div', 'ks-gruppe', leiste), schlagKnopf = knopf(nachSchlag, 'nadel', 'Schläge', 'An den Schlägen und Silben teilen');
  const schieber = baue('input', 'ks-regler', nachSchlag);
  Object.assign(schieber, { type: 'range', min: '1', max: '64', step: '1', title: 'Wie viele Schläge zählen: links nur die kräftigsten' });
  schieber.setAttribute('aria-label', 'Zahl der Schnipsel aus den Schlägen');
  const gleich = baue('div', 'ks-gruppe', leiste);
  baue('span', 'ks-wort', gleich, 'Gleich');
  const teiler = [4, 8, 16, 32].map((n) => { const b = knopf(gleich, null, String(n), `In ${n} gleiche Teile schneiden`); b.addEventListener('click', () => teile(n), s); return b; });
  const werkzeug = baue('div', 'ks-gruppe', leiste);
  const klinge = knopf(werkzeug, 'klinge', '', 'Klinge: Ein Klick schneidet, ein Klick auf eine Grenze nimmt sie weg');
  klinge.setAttribute('aria-pressed', 'false');
  const fasse = knopf(werkzeug, 'verbinden', '', 'Den gewählten Schnipsel mit dem nächsten zusammenlegen');
  const noten = knopf(werkzeug, 'noten', '', INS_MUSTER), lied = knopf(werkzeug, 'melodie', 'Melodie', ALS_MELODIE);
  lied.classList.add('ks-lied');
  const stand = baue('output', 'ks-stand', leiste);
  const bild = baue('div', 'ks-bild', wurzel), ruhend = baue('canvas', '', bild), oben = baue('canvas', '', bild);
  bild.tabIndex = 0;
  bild.setAttribute('role', 'group');
  bild.setAttribute('aria-label', 'Schnipsel der Aufnahme');
  const leer = baue('div', 'ks-leer', bild), leerSatz = baue('span', '', leer), leerReihe = baue('div', '', leer);
  baueAufnehmer(leerReihe);
  const leerKnopf = knopf(leerReihe, 'audio', 'Aufnahme wählen', 'Aufnahme wählen');
  leerKnopf.dataset.rolle = 'seq-sample';
  leer.setAttribute('role', 'status');
  const streifen = baue('div', 'ks-streifen', wurzel), streifenBild = baue('canvas', '', streifen);
  streifen.hidden = true;
  for (const c of [ruhend, oben, streifenBild]) c.setAttribute('aria-hidden', 'true');

  // ── Stand ───────────────────────────────────────────────────────────────────────────────────────────────────
  /** `entwurf`: Grenzen oder Fenster unter der Hand; `welle`: die Hülle des Fensters, `fein`: die der gezoomten Sicht, `ganz`: der Datei. */
  let m = null, entwurf = null, welle = null, fein = null, ganz = null, sicht = null, gewaehlt = 0, unter = null, zug = null, zustand = 'leer';
  let schlaege = null, schlagSchluessel = '', geladen = '', uhr = 0, feinUhr = 0, eigen = null, pfade = [], b = 0, h = 0, wahlt = false;
  /** `ladeSatz`: was gerade geladen wird; `hinweis`: ein Satz, der nach kurzer Zeit wieder geht; `farben`: die des letzten Bilds. */
  let ladeSatz = '', hinweis = '', hinweisUhr = 0, farben = null, gezeigt = '';
  /** `lage`: die Klaviatur des letzten Bilds. */
  let nimmt = null, lage = null, klangTaste = null;
  /** Die Spielart des letzten Stands, und ob die Auswahl aus einem Klick kommt. */
  let spielartVorher = null, vonHand = false;
  const sage = (satz) => {
    hinweis = satz;
    clearTimeout(hinweisUhr);
    // Ein langer Satz will gelesen sein; dieselbe Grenze wie im Studio (`satzZeigen`).
    hinweisUhr = setTimeout(() => { hinweis = ''; plane(); }, satz.length > 56 ? 8000 : 5000);
    plane();
  };
  const stoff = { welle: () => welle, material: () => m, gewaehlt: () => wahl(), klingt: () => eigen };
  const jetzt = () => ({ ab: entwurf?.ab ?? m.ab, frames: entwurf?.frames ?? m.frames, grenzen: entwurf?.grenzen ?? m.grenzen, rate: m.rate });
  const art = () => Math.round(o.wert('slice.mode'));
  /** Der gewählte Schnipsel: In „Ton“ ist es der Regler, sonst nur eine Auswahl zum Bearbeiten. */
  const wahl = () => klemme(art() === 1 ? Math.round(o.wert('slice.select')) - 1 : gewaehlt, 0, Math.max(0, (m ? jetzt().grenzen.length : 1) - 1));
  function waehle(i) {
    if (i === wahl()) return;
    if (art() === 1) o.stelle({ 'slice.select': i + 1 }); else { gewaehlt = i; vonHand = true; }
    o.beiStoff();
    plane();
  }
  const rahmen = () => {
    const je = m.frames / Math.max(1, b - 2 * RAND_PX), rand = Math.max(0.04 * m.frames, RAND_PX * je);
    return { von: m.ab - rand, bis: m.ab + m.frames + rand };
  };
  const aufX = (frame) => (frame - sicht.von) / (sicht.bis - sicht.von) * b;
  const aufFrame = (x) => sicht.von + x / b * (sicht.bis - sicht.von);

  // ── Lesen ───────────────────────────────────────────────────────────────────────────────────────────────────
  async function hole(von, bis, spalten) {
    const r = await o.holen(`/wellen-ausschnitt?pfad=${encodeURIComponent(m.pfad)}&von_s=${von}&bis_s=${bis}&spalten=${spalten}`);
    if (!r.ok) throw Error(String(r.status));
    return huelleAus(liesAusschnitt(await r.arrayBuffer()));
  }
  /** Liest die Welle zu dem, was im Projekt steht. Eine andere Datei oder ein anderes Fenster liest neu, andere Grenzen nicht. */
  async function lade() {
    const diese = m, schluessel = `${m.pfad}|${m.ab}|${m.frames}`;
    if (geladen === schluessel) return;
    const andere = !geladen.startsWith(`${m.pfad}|`);
    geladen = schluessel;
    fein = null;
    if (andere) { welle = null; ganz = null; gewaehlt = 0; vonHand = false; zustand = 'laedt'; }
    try {
      // Rechts und links etwas mehr als das Fenster: Seine Kanten lassen sich nach außen ziehen.
      const rand = 0.05 * m.frames, w = await hole(Math.max(0, (m.ab - rand) / m.rate), Math.min(m.dateiFrames, m.ab + m.frames + rand) / m.rate, 8192);
      if (signal.aborted || geladen !== schluessel) return;
      welle = w;
      zustand = w ? 'bereit' : 'fehlt';
      o.beiStoff();
      plane();
      if (!ganz && diese.dateiFrames > 1.02 * diese.frames) { ganz = await hole(0, diese.dateiFrames / diese.rate, 2048); plane(); }
      // Der Schieber kennt die Zahl der Schläge, bevor die Hand ihn fasst.
      await holeSchlaege().catch(() => {});
    } catch {
      if (signal.aborted || geladen !== schluessel) return;
      zustand = welle ? 'bereit' : 'fehlt';
      plane();
    }
  }
  /** Hineingezoomt liest die Fläche nach kurzer Ruhe feiner nach. */
  function planeFein() {
    clearTimeout(feinUhr);
    if (!welle || !sicht || (sicht.bis - sicht.von) / welle.je > b / 1.5 || welle.je <= 64) { fein = null; return; }
    feinUhr = setTimeout(async () => {
      const von = Math.max(0, sicht.von), bis = Math.min(m.dateiFrames, sicht.bis), pfad = m.pfad;
      try {
        const w = await hole(von / m.rate, bis / m.rate, 4096);
        if (signal.aborted || pfad !== m?.pfad || !w) return;
        fein = { ...w, hoechst: welle.hoechst };
        plane();
      } catch { /* die grobe Welle bleibt */ }
    }, 150);
  }
  /** Die Hülle, die an dieser Stelle am feinsten ist. */
  const huelleFuer = (von, bis) => (fein && fein.ab <= von + fein.je && fein.ab + fein.n * fein.je >= bis - fein.je ? fein : welle);

  // ── Schreiben ───────────────────────────────────────────────────────────────────────────────────────────────
  function schreibe(grenzen) {
    entwurf = null;
    if (grenzen.length === m.grenzen.length && grenzen.every((g, i) => g === m.grenzen[i])) { plane(); return; }
    o.schreibe({ schnipsel: grenzen }, { schnipsel: grenzen });
    zeige();
  }
  function schreibeFenster({ ab, frames, grenzen }) {
    entwurf = null;
    if (ab === m.ab && frames === m.frames) { plane(); return; }
    const ausschnitt = ab === 0 && frames === m.dateiFrames ? null : { anfang: ab, laenge: frames };
    o.schreibe({ ausschnitt }, { ausschnitt, schnipsel: grenzen });
    zeige();
  }
  function teile(n) { if (m) schreibe(gleicheTeile(n, m.frames, m.rate)); }

  async function holeSchlaege() {
    const schluessel = `${m.pfad}|${m.ab}|${m.frames}`;
    if (schlaege && schlagSchluessel === schluessel) return schlaege;
    const l = await o.schlaege(m);
    if (signal.aborted || schluessel !== `${m?.pfad}|${m?.ab}|${m?.frames}`) return null;
    schlagSchluessel = schluessel;
    schlaege = l;
    plane();
    return l;
  }
  const ausN = (n) => ausSchlaegen(kraeftigste(schlaege, Math.max(0, n - 1)), m);
  schlagKnopf.addEventListener('click', async () => {
    if (!m || wahlt) return;
    wahlt = true;
    try {
      const l = await holeSchlaege();
      if (!l) return;
      if (!l.length) { sage('In diesem Fenster ist kein Schlag zu finden.'); return; }
      schreibe(ausN(vorgabeZahl(l)));
    } catch { sage('Die Schläge lassen sich gerade nicht suchen.'); } finally { wahlt = false; }
  }, s);
  // Der Schieber wirkt beim Ziehen: Die Grenzen kommen und gehen, und man hört es; losgelassen ist es eine Tat.
  schieber.addEventListener('input', () => {
    if (!m || !schlaege?.length) return;
    entwurf = { grenzen: ausN(Number(schieber.value)) };
    sendeLive();
    plane();
  }, s);
  schieber.addEventListener('change', () => { if (entwurf && m) schreibe(entwurf.grenzen); }, s);

  klinge.addEventListener('click', () => { klinge.setAttribute('aria-pressed', String(klinge.getAttribute('aria-pressed') !== 'true')); plane(); }, s);
  const schneidet = () => klinge.getAttribute('aria-pressed') === 'true';
  fasse.addEventListener('click', () => { if (m) schreibe(ohneGrenze(m.grenzen, wahl() + 1)); }, s);
  noten.addEventListener('click', () => o.lege?.(), s);
  lied.addEventListener('click', (e) => o.melodie?.(e.shiftKey), s);
  for (const k of [name, leerKnopf]) k.addEventListener('click', () => o.waehle?.(k), s);
  for (const { k, quelle } of aufnehmer) {
    k.addEventListener('click', () => o.nimmAuf?.(k, quelle), s);
    if (quelle === 'mikrofon') k.addEventListener('contextmenu', (e) => { e.preventDefault(); if (!k.disabled) o.nimmAuf?.(k, quelle, true); }, s);
  }

  let liveUhr = 0;
  function sendeLive() {
    if (liveUhr) return;
    liveUhr = requestAnimationFrame(() => { liveUhr = 0; if (m) o.live(jetzt().grenzen); });
  }

  // ── Der Zeiger ──────────────────────────────────────────────────────────────────────────────────────────────
  const amZeiger = (e, wo = bild) => { const r = wo.getBoundingClientRect(), lupe = r.width ? wo.clientWidth / r.width : 1; return [(e.clientX - r.left) * lupe, (e.clientY - r.top) * lupe]; };
  /** Was an dieser Stelle zu fassen ist: eine Taste, eine Kante des Fensters, eine Grenze oder ein Schnipsel. */
  function finde([x, y]) {
    if (!m || !sicht || nimmt || zustand !== 'bereit') return null;
    if (y >= h - klavHoch()) { const note = lage && tasteBei(lage, x, y - h + klavHoch(), klavHoch()); return note === null || !lage ? null : { art: 'taste', i: note }; }
    const { ab, frames, grenzen } = jetzt();
    let best = null;
    const pruefe = (art, i, frame, weit = GRIFF_PX) => { const d = Math.abs(aufX(frame) - x); if (d <= weit && d < (best?.d ?? Infinity)) best = { art, i, d }; };
    grenzen.forEach((g, i) => { if (i) pruefe('grenze', i, ab + g); });
    pruefe('anfang', 0, ab, RAND_PX - 2);
    pruefe('ende', 0, ab + frames, RAND_PX - 2);
    if (best) return best;
    const frame = aufFrame(x) - ab;
    return frame >= 0 && frame < frames ? { art: 'schnipsel', i: schnipselBei(grenzen, frame) } : null;
  }
  function zeigeUnter(u) {
    if (u?.art === unter?.art && u?.i === unter?.i) return;
    unter = u;
    bild.style.cursor = !u ? 'default' : u.art === 'taste' ? 'pointer' : u.art === 'schnipsel' ? (schneidet() ? 'crosshair' : 'pointer') : schneidet() && u.art === 'grenze' ? 'not-allowed' : 'ew-resize';
    plane();
  }
  let klingeX = null, zuletztGespielt = 0;
  /** Eine Taste klingt; ihr Schnipsel ist damit der gewählte, außer in „Ton“. */
  function spieleTaste(note) {
    if (art() !== 1) { const n = m.grenzen.length; waehle((((note - ERSTE_TASTE) % n) + n) % n); }
    o.spiele(note);
  }
  /** Beim Ziehen einer Grenze klingt der Schnipsel, der an ihr beginnt. */
  function hoere(i) {
    if (!o.anspielen() || performance.now() - zuletztGespielt < ANSCHLAG_MS) return;
    zuletztGespielt = performance.now();
    o.spiele(null);
    o.spiele(art() === 1 ? 60 : taste(i));
  }
  bild.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || zug || !m || leer.contains(e.target)) return;
    const wo = amZeiger(e), x = wo[0], u = finde(wo);
    if (!u) return;
    e.preventDefault();
    bild.focus({ preventScroll: true });
    try { bild.setPointerCapture(e.pointerId); } catch { /* der Zeiger ist schon weg */ }
    if (u.art === 'taste') { zug = { art: 'taste', i: u.i, zeiger: e.pointerId }; spieleTaste(u.i); return; }
    const { grenzen } = jetzt();
    if (schneidet() && u.art === 'grenze') { schreibe(ohneGrenze(grenzen, u.i)); return; }
    if (schneidet() && u.art === 'schnipsel') {
      const neu = schneide(grenzen, aufFrame(x) - m.ab, m.frames, m.rate);
      if (!neu) { sage(grenzen.length >= SCHNIPSEL_MAX ? `Mehr als ${SCHNIPSEL_MAX} Schnipsel gehen nicht.` : 'Dort ist es zu eng für einen Schnitt.'); return; }
      // Der neue Schnitt liegt gleich in der Hand und lässt sich noch rücken.
      const i = neu.findIndex((g, n) => g !== grenzen[n]);
      entwurf = { grenzen: neu };
      zug = { art: 'grenze', i, start: neu, x, zeiger: e.pointerId, neu: true };
      sendeLive();
      plane();
      return;
    }
    zug = { art: u.art, i: u.i, start: grenzen, x, zeiger: e.pointerId };
    if (u.art === 'schnipsel') { waehle(u.i); zuletztGespielt = 0; o.spiele(art() === 1 ? 60 : taste(u.i)); }
  }, s);
  bild.addEventListener('pointermove', (e) => {
    const wo = amZeiger(e), x = wo[0];
    if (!zug) { klingeX = schneidet() ? x : null; zeigeUnter(finde(wo)); if (schneidet()) plane(); return; }
    if (e.pointerId !== zug.zeiger) return;
    if (zug.art === 'taste') {
      // Über die Tasten gezogen klingt eine nach der anderen.
      const u = finde(wo);
      if (u?.art === 'taste' && u.i !== zug.i) { zug.i = u.i; unter = u; o.spiele(null, true); spieleTaste(u.i); plane(); }
      return;
    }
    const weg = (x - zug.x) * (e.shiftKey ? FEIN : 1) / b * (sicht.bis - sicht.von);
    if (zug.art === 'grenze') {
      if (!zug.zog && Math.abs(x - zug.x) < 2) return;
      zug.zog = true;
      entwurf = { grenzen: rueckeGrenze(zug.start, zug.i, zug.start[zug.i] + weg, m.frames, m.rate) };
      sendeLive();
      hoere(zug.i);
      plane();
    } else if (!zug.imStreifen && (zug.art === 'anfang' || zug.art === 'ende')) { zug.zog = true; zieheFenster(zug.art, weg); }
  }, s);
  /** Eine Kante des Fensters oder das ganze Fenster (`alles`) um `weg` Frames; die Grenzen bleiben an ihrer Stelle. */
  function zieheFenster(art, weg) {
    const kurz = Math.max(1, Math.round(FENSTER_S * m.rate)), ende = m.ab + m.frames;
    let ab = m.ab, frames = m.frames;
    if (art === 'anfang') { ab = Math.round(klemme(m.ab + weg, Math.max(0, ende - FENSTER_FRAMES), ende - kurz)); frames = ende - ab; }
    else if (art === 'ende') frames = Math.round(klemme(m.frames + weg, kurz, Math.min(FENSTER_FRAMES, m.dateiFrames - m.ab)));
    else ab = Math.round(klemme(m.ab + weg, 0, m.dateiFrames - m.frames));
    const neu = { ab, frames };
    entwurf = { ...neu, grenzen: imFenster(m.grenzen, m, neu, m.rate) };
    plane();
  }
  function schliesse(abbruch) {
    const { art, zog, neu } = zug, war = entwurf;
    zug = null;
    o.spiele(null);
    if (art === 'schnipsel' || art === 'taste') return;
    if (abbruch) { entwurf = null; if (art === 'grenze') o.live(m.grenzen); plane(); return; }
    if (art === 'grenze' ? !zog && !neu : !zog) { entwurf = null; plane(); return; }
    if (art === 'grenze') schreibe(war.grenzen); else schreibeFenster(war);
  }
  for (const wer of [bild, streifen]) for (const art of ['pointerup', 'pointercancel', 'lostpointercapture']) {
    wer.addEventListener(art, (e) => { if (zug && e.pointerId === zug.zeiger) schliesse(art === 'pointercancel'); }, s);
  }
  bild.addEventListener('pointerleave', () => { if (!zug) { klingeX = null; zeigeUnter(null); plane(); } }, s);
  bild.addEventListener('dblclick', (e) => { const u = finde(amZeiger(e)); if (u?.art === 'grenze' && !schneidet()) schreibe(ohneGrenze(m.grenzen, u.i)); }, s);
  window.addEventListener('keydown', (e) => { if (e.key === 'Escape' && zug) { e.preventDefault(); e.stopPropagation(); schliesse(true); } }, { signal, capture: true });
  bild.addEventListener('wheel', (e) => {
    if (!m || !sicht || nimmt || e.ctrlKey) return;
    e.preventDefault();
    e.stopPropagation();
    const weg = Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : e.deltaY;
    sicht = e.shiftKey || Math.abs(e.deltaX) > Math.abs(e.deltaY) ? sichtSchub(sicht, Math.sign(weg) * 0.12 * (sicht.bis - sicht.von), rahmen())
      : sichtZoom(sicht, weg > 0 ? 1.25 : 0.8, aufFrame(amZeiger(e)[0]), rahmen(), SICHT_S * m.rate);
    planeFein();
    plane();
  }, { signal, passive: false });
  bild.addEventListener('keydown', (e) => {
    if (!m || nimmt || e.ctrlKey || e.metaKey || e.altKey || e.target !== bild) return;
    const i = wahl(), n = m.grenzen.length, seite = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
    if (seite && e.shiftKey) { if (i > 0) schreibe(rueckeGrenze(m.grenzen, i, m.grenzen[i] + seite * 0.001 * m.rate, m.frames, m.rate)); }
    else if (seite) { waehle((i + seite + n) % n); zeigeWahl(); }
    else if (e.key === 'Enter') { if (!e.repeat) o.spiele(art() === 1 ? 60 : taste(i)); }
    else if (e.key === 'Delete' || e.key === 'Backspace') schreibe(ohneGrenze(m.grenzen, i));
    else if (e.key === 'Home' || e.key === 'End') { waehle(e.key === 'Home' ? 0 : n - 1); zeigeWahl(); }
    else return;
    e.preventDefault();
    e.stopPropagation();
  }, s);
  bild.addEventListener('keyup', (e) => { if (e.key === 'Enter') o.spiele(null); }, s);
  bild.addEventListener('blur', () => { if (!zug) o.spiele(null); }, s);
  /** Holt den gewählten Schnipsel ins Bild. */
  function zeigeWahl() {
    const [von, bis] = stueck(m.grenzen, wahl(), m.frames).map((g) => g + m.ab);
    if (von < sicht.von || bis > sicht.bis) sicht = sichtSchub(sicht, (von + bis) / 2 - (sicht.von + sicht.bis) / 2, rahmen());
    planeFein();
    plane();
  }

  // Der Streifen der ganzen Datei: Das Fenster lässt sich verschieben, seine Kanten ziehen, und ein Klick daneben holt es dorthin.
  const imStreifen = (e) => amZeiger(e, streifen)[0] / Math.max(1, streifen.clientWidth) * m.dateiFrames;
  function streifenTeil(f) {
    const nah = GRIFF_PX / Math.max(1, streifen.clientWidth) * m.dateiFrames, ende = m.ab + m.frames;
    if (m.frames > 3 * nah && Math.abs(f - m.ab) <= nah) return 'anfang';
    if (m.frames > 3 * nah && Math.abs(f - ende) <= nah) return 'ende';
    return f >= m.ab && f <= ende ? 'alles' : null;
  }
  streifen.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || zug || !m) return;
    e.preventDefault();
    try { streifen.setPointerCapture(e.pointerId); } catch { /* der Zeiger ist schon weg */ }
    const f = imStreifen(e), teil = streifenTeil(f);
    zug = { art: teil ?? 'alles', imStreifen: true, zeiger: e.pointerId, griff: teil ? f : m.ab + m.frames / 2, zog: !teil };
    if (!teil) zieheFenster('alles', f - zug.griff);
  }, s);
  streifen.addEventListener('pointermove', (e) => {
    if (!m) return;
    const f = imStreifen(e);
    if (!zug) { const teil = streifenTeil(f); streifen.style.cursor = !teil ? 'pointer' : teil === 'alles' ? 'grab' : 'ew-resize'; return; }
    if (!zug.imStreifen || e.pointerId !== zug.zeiger) return;
    zug.zog = true;
    zieheFenster(zug.art, f - zug.griff);
  }, s);

  // ── Zeichnen ────────────────────────────────────────────────────────────────────────────────────────────────
  function stift(c, breit, hoch) {
    const d = Math.min(3, globalThis.devicePixelRatio || 1), pb = Math.round(breit * d), ph = Math.round(hoch * d);
    if (c.width !== pb || c.height !== ph) { c.width = pb; c.height = ph; }
    const g = c.getContext('2d');
    g.setTransform(pb / breit, 0, 0, ph / hoch, 0, 0);
    g.clearRect(0, 0, breit, hoch);
    return g;
  }
  const linie = (g, x, y0, y1, farbe, dick = 1) => { g.fillStyle = farbe; g.fillRect(Math.round(x) - (dick > 1 ? dick / 2 : 0), y0, dick, y1 - y0); };
  const schrift = (g, text, x, y, wo, farbe) => legeWort(g, '11px "Bahnschrift", "Segoe UI Variable Text", "Segoe UI", sans-serif', text, x, y, farbe, wo, 'alphabetic');
  /** Oben die Fahnen, unten die Klaviatur und darüber der Platz für die Brücke vom Schnipsel zu seiner Taste. */
  const KOPF = 9, klavHoch = () => (h >= 190 ? 34 : h >= 145 ? 28 : h >= 120 ? 24 : 17), fussHoch = () => klavHoch() + (h >= 120 ? 9 : 5);
  /** „Ton“ spielt über sechs Oktaven. */
  const klaviatur = (n, spielart) => (spielart === 1 ? tastenlageFuer(b, { von: 24, hoechst: 96 })
    : tastenlageFuer(b, { von: ERSTE_TASTE, hoechst: ERSTE_TASTE + 12 * Math.max(3, Math.ceil(n / 12)) }));

  function male() {
    uhr = 0;
    if (signal.aborted) return;
    b = bild.clientWidth;
    h = bild.clientHeight;
    zeigeLeiste();
    if (!b || !h) return;
    farben = o.farben();
    if (!farben) return;
    const f = farben, g = stift(ruhend, b, h), FUSS = fussHoch();
    // Wer schon eine Aufnahme hat, liest beim Aufnehmen in der Leiste.
    leer.hidden = Boolean(m) && (zustand === 'bereit' || Boolean(nimmt));
    if (nimmt) { stift(oben, b, h); pfade = []; maleAufnahme(g, f); return; }
    if (!m || zustand !== 'bereit' || !welle) { stift(oben, b, h); pfade = []; return; }
    sicht ??= rahmen();
    const { ab, frames, grenzen } = jetzt(), mitte = KOPF + (h - KOPF - FUSS) / 2, halb = (h - KOPF - FUSS) / 2 - 2;
    const spielart = art(), i0 = wahl(), start = o.wert('slice.start'), laenge = o.wert('slice.length');
    const w = huelleFuer(Math.max(0, sicht.von), Math.min(m.dateiFrames, sicht.bis));
    const fuelle = (von, bis, farbe, deckung, kern) => {
      const x0 = klemme(aufX(von), 0, b), x1 = klemme(aufX(bis), 0, b);
      if (x1 - x0 < 0.25) return null;
      const p = wellenPfad(w, x0, x1, aufFrame, mitte, halb);
      g.fillStyle = rgba(farbe, deckung);
      g.fill(p);
      if (kern) { g.fillStyle = rgba(farbe, kern); g.fill(wellenPfad(w, x0, x1, aufFrame, mitte, halb, 'kern')); }
      return p;
    };
    // Die Nulllinie und in der Schleife ihre Schläge.
    g.fillStyle = f.gitter.fein;
    g.fillRect(0, Math.round(mitte), b, 1);
    if (spielart === 2) {
      const takte = schleifenTakte(o.wert('slice.loopBars'), frames / m.rate, o.bpm()), schlaege4 = Math.max(1, Math.round(4 * takte)), je = schlaege4 > 64 ? 4 : 1;
      for (let i = je; i < schlaege4; i += je) linie(g, aufX(ab + frames * i / schlaege4), KOPF, h - FUSS, i % 4 ? f.gitter.fein : f.gitter.stark);
    }
    fuelle(0, ab, f.licht, 0.13, 0);
    fuelle(ab + frames, m.dateiFrames, f.licht, 0.13, 0);
    pfade = grenzen.map((_, i) => {
      const [von, bis] = stueck(grenzen, i, frames), an = i === i0 && spielart !== 2, x0 = aufX(ab + von), x1 = aufX(ab + bis);
      if (x1 < 0 || x0 > b) return null;
      const drueber = unter?.art === 'schnipsel' && unter.i === i && !zug;
      if (an || drueber) { g.fillStyle = rgba(f.farbe, an ? 0.09 : 0.05); g.fillRect(klemme(x0, 0, b), KOPF, klemme(x1, 0, b) - klemme(x0, 0, b), h - KOPF - FUSS); }
      // In „Ton“ spielt nur der gewählte Schnipsel; was Start und Länge abschneiden, bleibt blass.
      const still = spielart === 1 && i !== i0, farbe = an ? f.farbe : f.licht;
      const [hAb, hBis] = spielart === 2 ? [von, bis] : hoerbar([von, bis], start, laenge);
      if (still) return fuelle(ab + von, ab + bis, farbe, 0.24, 0.12);
      fuelle(ab + von, ab + hAb, farbe, 0.2, 0);
      fuelle(ab + hBis, ab + bis, farbe, 0.2, 0);
      return fuelle(ab + hAb, ab + hBis, farbe, an ? 0.62 : 0.5, an ? 0.55 : 0.45);
    });
    // Die Nummern der Schnipsel, wo Platz ist; dieselben stehen auf ihren Tasten.
    let frei = 0;
    grenzen.forEach((gr, i) => {
      const [von, bis] = stueck(grenzen, i, frames), x0 = aufX(ab + von), x1 = aufX(ab + bis), wort = String(i + 1);
      const breit = 5.8 * wort.length + 6;
      if (x1 - x0 < breit || x0 < frei - 1 || x0 > b - breit || x0 < -1) return;
      // Auf der Welle bekommt die Nummer einen dunklen Grund.
      g.fillStyle = rgba(f.grund, 0.78);
      g.fillRect(Math.round(x0) + 2, KOPF, breit, 13);
      schrift(g, wort, x0 + 5, KOPF + 10, 'left', i === i0 && spielart !== 2 ? rgba(f.hell, 1) : f.gitter.schrift);
      frei = x0 + breit;
    });
    // Grenzen: Linie und Fahne, unter der Hand hell.
    grenzen.forEach((gr, i) => {
      if (!i) return;
      const x = aufX(ab + gr);
      if (x < -4 || x > b + 4) return;
      const hand = (zug?.art === 'grenze' && zug.i === i) || (!zug && unter?.art === 'grenze' && unter.i === i), farbe = rgba(hand ? f.hell : f.farbe, hand ? 1 : 0.7);
      linie(g, x, 0, h - FUSS, farbe, hand ? 2 : 1);
      g.fillStyle = farbe;
      g.beginPath(); g.moveTo(Math.round(x) - 4, 0); g.lineTo(Math.round(x) + 5, 0); g.lineTo(Math.round(x) + 5, 4); g.lineTo(Math.round(x) + 0.5, 8); g.lineTo(Math.round(x) - 4, 4); g.closePath(); g.fill();
    });
    // Die Kanten des Fensters als Klammern.
    for (const [wo, frame, nach] of [['anfang', ab, 1], ['ende', ab + frames, -1]]) {
      const x = Math.round(aufX(frame)), hand = zug?.art === wo || (!zug && unter?.art === wo);
      g.fillStyle = rgba(hand ? f.hell : f.farbe, 1);
      const dick = hand ? 3 : 2, links = nach > 0 ? x - dick : x;
      g.fillRect(links, 0, dick, h - FUSS);
      for (const y of [0, h - FUSS - 2]) g.fillRect(nach > 0 ? x - dick : x - 5, y, dick + 5, 2);
    }
    if (klingeX !== null && schneidet() && !zug && unter?.art === 'schnipsel') {
      g.setLineDash([3, 3]);
      g.strokeStyle = rgba(f.hell, 0.9);
      g.beginPath(); g.moveTo(Math.round(klingeX) + 0.5, 0); g.lineTo(Math.round(klingeX) + 0.5, h - FUSS); g.stroke();
      g.setLineDash([]);
    }
    maleKlaviatur(g, f, grenzen, spielart, i0);
    maleStreifen(f, ab, frames);
    maleJetzt();
  }
  /** Die Brücke vom Boden eines Schnipsels zu seiner Taste. */
  function maleBruecke(g, note, i, grenzen, frames, ab, farbe) {
    if (note < lage.von || note > lage.bis) return;
    const [x0, x1] = stueck(grenzen, i, frames).map((q) => klemme(aufX(ab + q), 0, b)), [t0, breit] = lage.taste(note);
    if (x1 <= x0) return;
    g.fillStyle = farbe;
    g.beginPath(); g.moveTo(x0, h - fussHoch()); g.lineTo(x1, h - fussHoch()); g.lineTo(t0 + breit, h - klavHoch()); g.lineTo(t0, h - klavHoch()); g.closePath(); g.fill();
  }
  function maleKlaviatur(g, f, grenzen, spielart, i0) {
    const n = grenzen.length;
    lage = klaviatur(n, spielart);
    const hoch = klavHoch(), y = h - hoch, { ab, frames } = jetzt();
    const zeigt = unter?.art === 'taste' ? unter.i : unter?.art === 'schnipsel' && spielart !== 1 ? taste(unter.i) : null;
    const erste = (note) => spielart !== 1 && note >= ERSTE_TASTE && note < ERSTE_TASTE + n, gewaehltAn = (note) => spielart === 0 && note === taste(i0);
    if (spielart !== 1 && unter?.art === 'schnipsel' && !zug) maleBruecke(g, taste(unter.i), unter.i, grenzen, frames, ab, rgba(f.licht, 0.12));
    if (spielart === 0) maleBruecke(g, taste(i0), i0, grenzen, frames, ab, rgba(f.farbe, 0.2));
    maleTasten(g, lage, y, hoch, { weiss: rgba(f.licht, 0.36), schwarz: rgba(f.grund, 1), grund: rgba(f.grund, 1) },
      (note) => (note === zeigt ? rgba(f.hell, 1) : gewaehltAn(note) ? rgba(f.farbe, 1) : erste(note) ? rgba(f.farbe, istObertaste(note) ? 0.5 : 0.62) : null));
    for (let note = lage.von; note <= lage.bis; note += 1) {
      const [x, breit] = lage.taste(note), i = note - ERSTE_TASTE;
      if (erste(note)) {
        const wort = String(i + 1);
        if (breit >= 6 * wort.length + 3) schrift(g, wort, x + breit / 2, istObertaste(note) ? y + 0.3 * hoch + 4 : h - 0.2 * hoch + 2, 'center', rgba(f.grund, 1));
      } else if (note % 12 === 0 && breit > 15) schrift(g, notenName(note), x + breit / 2, h - 3.5, 'center', rgba(f.grund, 0.9));
    }
  }
  /** Die laufende Aufnahme: jeder Pegel, den die Engine meldet, ein Strich; vorn schreibt die rote Linie. Übersteuert das Mikrofon, ist auch
   * der Strich rot. Vom Rechner kommt nichts Übersteuertes, denn die Engine bringt die Datei danach auf ihre Spitze: Lauteres rückt nur den
   * Maßstab. */
  function maleAufnahme(g, f) {
    const je = 5, n = nimmt.pegel.length, ab = Math.max(0, n - Math.floor(b / je) + 3), mitte = h / 2, halb = h / 2 - 8;
    const mikrofon = nimmt.quelle === 'mikrofon', voll = mikrofon ? 1 : Math.max(1, nimmt.hoechst);
    g.fillStyle = f.gitter.fein;
    g.fillRect(0, Math.round(mitte), b, 1);
    for (let i = ab; i < n; i += 1) {
      const w = nimmt.pegel[i], hoch = Math.max(0.5, halb * ausschlag(Math.min(voll, w), voll));
      g.fillStyle = rgba(mikrofon && w >= 0.985 ? f.schlecht : f.mess, 0.88);
      g.fillRect((i - ab) * je, mitte - hoch, je - 1.5, 2 * hoch);
    }
    g.fillStyle = rgba(f.schlecht, 1);
    g.fillRect((n - ab) * je + 1, 4, 2, h - 8);
  }
  function maleStreifen(f, ab, frames) {
    const da = Boolean(ganz) && m.dateiFrames > 1.02 * m.frames;
    if (streifen.hidden === da) { streifen.hidden = !da; plane(); return; }
    if (!da) return;
    const sb = streifen.clientWidth, sh = streifen.clientHeight;
    if (!sb || !sh) return;
    const g = stift(streifenBild, sb, sh), auf = (frame) => frame / m.dateiFrames * sb, x0 = auf(ab), x1 = Math.max(x0 + 3, auf(ab + frames)), frame = (x) => x / sb * m.dateiFrames;
    g.fillStyle = rgba(f.licht, 0.26);
    g.fill(wellenPfad(ganz, 0, sb, frame, sh / 2 + 0.5, sh / 2 - 2));
    g.fillStyle = rgba(f.farbe, 0.12);
    g.fillRect(x0, 1, x1 - x0, sh - 1);
    g.fillStyle = rgba(f.farbe, 0.85);
    g.fill(wellenPfad(ganz, x0, x1, frame, sh / 2 + 0.5, sh / 2 - 2));
    g.fillStyle = rgba(zug?.art === 'alles' ? f.hell : f.farbe, 1);
    for (const x of [x0 - 1, x1 - 1]) g.fillRect(x, 1, 2, sh - 1);
  }
  /** Der klingende Schnipsel und die Stelle, die gerade gelesen wird: beides misst die Engine. */
  function maleJetzt() {
    if (!b || !h || !m) return;
    const g = stift(oben, b, h);
    if (!eigen || !sicht || !farben || zustand !== 'bereit') return;
    const f = farben, { ab, frames, grenzen } = jetzt(), i = klemme(Math.round(eigen[1]), 0, grenzen.length - 1), p = pfade[i], FUSS = fussHoch();
    if (p) { g.fillStyle = rgba(f.jetzt, 0.85); g.fill(p); }
    const x = aufX(ab + klemme(eigen[0]) * frames);
    linie(g, x, 0, h - FUSS, rgba(f.jetzt, 1), 2);
    // Die Taste, die klingt, mit ihrer Brücke; auf einer Untertaste nur der Teil unter den Obertasten.
    // Liegt die gespielte Taste ausserhalb des Bilds, leuchtet die erste ihres Schnipsels: Alle seine Tasten klingen gleich.
    const gespielt = klangTaste !== null && lage && klangTaste >= lage.von && klangTaste <= lage.bis ? klangTaste : null, note = gespielt ?? (art() === 1 ? null : taste(i));
    if (note === null || !lage || note < lage.von || note > lage.bis) return;
    if (art() !== 1) maleBruecke(g, note, i, grenzen, frames, ab, rgba(f.jetzt, 0.3));
    const [t0, breit] = lage.taste(note), hoch = klavHoch(), schwarz = istObertaste(note);
    g.fillStyle = rgba(f.jetzt, 1);
    if (schwarz) g.fillRect(t0, h - hoch, breit, 0.6 * hoch); else g.fillRect(t0 + 0.5, h - 0.4 * hoch + 0.75, breit - 1, 0.4 * hoch - 0.75);
    if (art() !== 1 && breit >= 15) schrift(g, String(i + 1), t0 + breit / 2, schwarz ? h - 0.7 * hoch + 4 : h - 0.2 * hoch + 2, 'center', rgba(f.grund, 1));
  }
  /** Der Notenknopf hängt an den Noten des Musters, nicht am Bild: Er wird bei jedem Stand gefragt. */
  function zeigeNotenknopf() {
    for (const [k, melodie, vorgabe] of [[noten, false, INS_MUSTER], [lied, true, ALS_MELODIE]]) {
      const l = m && !nimmt && zustand !== 'fehlt' ? o.legbar?.(melodie) : null, satz = l?.satz ?? vorgabe;
      k.disabled = !l?.geht;
      if (k.title !== satz) { k.title = satz; k.setAttribute('aria-label', satz); }
    }
  }
  function zeigeLeiste() {
    zeigeNotenknopf();
    const wort = name.querySelector('span'), da = Boolean(m) && zustand !== 'fehlt', text = m?.name ?? 'Aufnahme wählen';
    if (wort.textContent !== text) { wort.textContent = text; name.title = m ? `${m.name} · andere Aufnahme wählen` : 'Aufnahme wählen'; name.setAttribute('aria-label', name.title); }
    for (const k of [schlagKnopf, klinge, ...teiler]) k.disabled = !da || Boolean(nimmt);
    schieber.disabled = !da || Boolean(nimmt) || Boolean(schlaege && !schlaege.length);
    name.disabled = !o.waehle || Boolean(nimmt);
    for (const { k, quelle, wort: ruf, satz: sagt } of aufnehmer) {
      const laeuft = nimmt?.quelle === quelle;
      k.disabled = !o.nimmAuf || (nimmt ? !laeuft : Boolean(ladeSatz));
      if (k.getAttribute('aria-pressed') === String(laeuft)) continue;
      k.setAttribute('aria-pressed', String(laeuft));
      k.querySelector('span').textContent = laeuft ? 'Fertig' : ruf;
      k.title = laeuft ? 'Aufnahme beenden und auf die Tasten legen' : sagt;
      k.setAttribute('aria-label', k.title);
    }
    // Die erste Aufnahme hat ihren Knopf in der Mitte, jede weitere den in der Leiste: „Fertig“ steht, wo der Zeiger ist. Die Tasten
    // daneben bleiben stehen und ruhen.
    leerKnopf.disabled = Boolean(nimmt);
    leiste.toggleAttribute('data-leer', !m);
    o.beiLeer?.(!m);
    // Spielt am Rechner noch nichts, steht es da, solange es sich ändern lässt.
    const stumm = nimmt?.quelle === 'rechner' && nimmt.hoechst < UNHOERBAR;
    const spruch = hinweis || ladeSatz || (nimmt ? `${stumm ? 'Noch ist nichts zu hören' : 'Aufnahme läuft'} · ${zahl((performance.now() - nimmt.seit) / 1000, 1)} s` : '');
    if (stand.dataset.hinweis !== (spruch ? 'ja' : undefined)) { if (spruch) stand.dataset.hinweis = 'ja'; else delete stand.dataset.hinweis; }
    if (nimmt) {
      if (stand.textContent !== spruch) stand.textContent = spruch;
      setzeLeer(m ? '' : spruch, m ? null : 'Aufnahme wählen');
      fasse.disabled = true;
      return;
    }
    if (!m) { setzeLeer(hinweis || ladeSatz || 'Sing etwas ein, nimm auf, was am Rechner klingt, oder zieh eine Aufnahme hierher.', ladeSatz ? null : 'Aufnahme wählen'); fasse.disabled = true; return; }
    const { grenzen, frames } = jetzt(), n = grenzen.length, dauer = frames / m.rate, spielart = art(), i = wahl();
    fasse.disabled = !da || i + 1 >= n;
    if (!zug && document.activeElement !== schieber || !entwurf) { schieber.max = String(Math.max(2, Math.min(SCHNIPSEL_MAX, (schlaege?.length ?? 63) + 1))); schieber.value = String(n); }
    teiler.forEach((k, j) => { const q = [4, 8, 16, 32][j]; k.setAttribute('aria-pressed', String(q === n && gleicheTeile(q, frames, m.rate).every((g, z) => g === grenzen[z]))); });
    const [von, bis] = stueck(grenzen, i, frames), lang = sekunden((bis - von) / m.rate);
    let satz = spielart === 1 ? `Schnipsel ${i + 1} von ${n} · ${lang}` : `${i + 1} von ${n} · ${notenName(taste(i))} · ${lang}`;
    if (spielart === 2) { const takte = schleifenTakte(o.wert('slice.loopBars'), dauer, o.bpm()); satz = `${takte === 0.5 ? '½ Takt' : takte === 1 ? '1 Takt' : `${takte} Takte`} · ${zahl(eigenTempo(takte, dauer), 1)} → ${zahl(o.bpm(), o.bpm() % 1 ? 1 : 0)} BPM`; }
    if (spruch) satz = spruch;
    if (stand.textContent !== satz) { stand.textContent = satz; stand.title = spruch; }
    if (zustand === 'laedt') setzeLeer('Die Aufnahme wird gelesen …', null);
    if (zustand === 'fehlt') setzeLeer(`„${m.name}“ ist nicht zu lesen. Kokytos bleibt still, bis die Datei wieder da ist.`, 'Andere Aufnahme wählen');
    const sagt = `Schnipsel der Aufnahme. Gewählt: ${i + 1} von ${n}, Taste ${notenName(taste(i))}`;
    if (bild.getAttribute('aria-label') !== sagt) bild.setAttribute('aria-label', sagt);
  }
  function setzeLeer(satz, knopfWort) {
    if (leerSatz.textContent !== satz) leerSatz.textContent = satz;
    leerKnopf.hidden = !knopfWort || !o.waehle;
    for (const { k, mitte } of aufnehmer) if (mitte) k.hidden = !knopfWort || !o.nimmAuf;
    if (knopfWort) leerKnopf.querySelector('span').textContent = knopfWort;
  }
  function plane() { if (!uhr && typeof requestAnimationFrame === 'function') uhr = requestAnimationFrame(male); }

  // ── Hören ───────────────────────────────────────────────────────────────────────────────────────────────────
  let abHoeren = null, gehoert = '';
  const zuSehen = sichtVon(bild, platz, (ja) => { schlaeft = !ja; hoereZu(); });
  let schlaeft = zuSehen.schlaeft;
  function hoereZu() {
    const q = schlaeft ? null : o.quelle(), wer = q ? `${q.seqDeck}/${q.stimme}` : '';
    if (wer === gehoert) return;
    abHoeren?.();
    gehoert = wer;
    abHoeren = q ? abonniere(q, (daten) => {
      const e = daten.innen?.eigen, neu = e && Number.isFinite(e[0]) && Number.isFinite(e[1]) ? e : null;
      if (!neu && !eigen) return;
      eigen = neu;
      const hz = daten.innen?.tonHz;
      klangTaste = neu && hz > 0 ? Math.round(69 + 12 * Math.log2(hz / 440)) : null;
      maleJetzt();
      o.beiKlang?.(neu);
    }, { bilder: 60 }) : null;
  }
  const waechter = typeof ResizeObserver === 'function' ? groessenWaechter(() => plane()) : null;
  waechter?.observe(bild);
  // Ein anderes Thema bringt andere Farben.
  const themaWaechter = typeof MutationObserver === 'function' && document.documentElement ? new MutationObserver(() => plane()) : null;
  themaWaechter?.observe(document.documentElement, { attributes: true, attributeFilter: ['data-thema'] });

  /** Neuer Stand von außen: Gelesen und gezeichnet wird nur, was sich wirklich geändert hat (Fahrten rufen je Bild). */
  function zeige() {
    hoereZu();
    if (!zug) {
      const neu = o.material();
      if (!neu) { if (m) { m = null; geladen = ''; welle = null; ganz = null; fein = null; schlaege = null; eigen = null; } zustand = 'leer'; }
      else {
        const anders = !m || m.pfad !== neu.pfad || m.ab !== neu.ab || m.frames !== neu.frames;
        m = neu;
        if (anders) { sicht = null; schlaege = null; void lade(); }
      }
      if (document.activeElement !== schieber) entwurf = null;
    }
    // Wer auf „Ton“ umschaltet, spielt den Schnipsel, den er zuletzt angeklickt hat; zurück bleibt er gewählt.
    const war = spielartVorher;
    spielartVorher = art();
    if (m && war !== null && war !== spielartVorher) {
      const n = m.grenzen.length;
      if (war === 1) gewaehlt = klemme(Math.round(o.wert('slice.select')) - 1, 0, n - 1);
      else if (spielartVorher === 1 && vonHand && wahl() !== klemme(gewaehlt, 0, n - 1)) o.stelle({ 'slice.select': klemme(gewaehlt, 0, n - 1) + 1 });
    }
    zeigeNotenknopf();
    const stellung = ['slice.mode', 'slice.select', 'slice.start', 'slice.length', 'slice.loopBars'].map((id) => o.wert(id)).join() + `|${o.bpm()}|${zustand}|${m?.name}|${m?.pfad}|${m?.ab}|${m?.frames}|${m?.grenzen}|${Boolean(entwurf)}`;
    if (stellung === gezeigt && farben) return;
    if (m && stellung !== gezeigt) o.beiStoff();
    gezeigt = stellung;
    plane();
  }
  return {
    zeige, stoff,
    /** Eine Aufnahme wird gerade gelesen; ein leerer Satz nimmt die Meldung weg. */
    laedt(satz) { ladeSatz = satz; plane(); },
    sage,
    /** Die Quelle, aus der gerade aufgenommen wird, oder `null`; `pegel` hängt an, was die Engine gemessen hat (1 ist voll, vom Rechner kommt
     * auch mehr). Der Satz des vorigen Versuchs geht, sobald ein neuer läuft. */
    nimmtAuf(quelle) {
      if (quelle) { hinweis = ''; clearTimeout(hinweisUhr); }
      nimmt = quelle ? { quelle, pegel: [], hoechst: 0, seit: performance.now() } : null;
      plane();
    },
    pegel(w) { if (nimmt) { nimmt.pegel.push(w); nimmt.hoechst = Math.max(nimmt.hoechst, w); plane(); } },
    zerstoere() { zuSehen.weg(); abHoeren?.(); waechter?.disconnect(); themaWaechter?.disconnect(); clearTimeout(feinUhr); clearTimeout(hinweisUhr); cancelAnimationFrame(uhr); cancelAnimationFrame(liveUhr); },
  };
}
