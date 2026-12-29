/**
 * Die Bilder der Effektkette: je Effekt zeigt eines, was seine Einstellung mit dem Klang macht. Dieselbe Optik wie im
 * Mixer (`seq-mixer-bilder.js`): ein Grund, ein feines Raster, eine Linie mit Körper; Bernstein heißt „jetzt“.
 *
 * Ein Bild bekommt die Werte des Effekts als flaches Objekt (Reglername → Zahl) und den Ort im Takt.
 */
import { bilinear, filterDb } from './effekt-bild.js';
import { klangstand, maleJetzt, maleVorher } from './effekt-klang.js';
import { KOERPER, TAT, anteilHz, fahne, fuss, gangform, gluehe, hzAnteil, hzLinie, hzRaster, hzStreifen, koerper, linie, schlagform, strich, zwischen } from './effekt-zeichnen.js';
import { flaeche, grund, klemme, ring, senkrecht, tinte, waagerecht, wort } from './seq-mixer-bilder.js';
import { SPURKLANG, SPURMALER, SPURMARKEN, SPURNAMEN } from './spureffekt-bilder.js';
import { SPUREFFEKTE } from './spureffekte.js';
import { torHuelle } from './takttor-modell.js';

const TAU = Math.PI * 2;

/** Filter: der Frequenzgang. Der Ring sitzt auf der Grenzfrequenz, seine Höhe ist die Resonanz. */
const filterY = h => db => (15 - db) / 51 * (h - 14), filterGang = w => hz => filterDb(w.mode, bilinear(hz, w.cutoffHz), w.cutoffHz, w.resonanceQ, w.mix);
function filter({ctx, b, h}, t, w, _ort, leise) {
  hzRaster(ctx, t, b, h);
  const ho = h - 14, y = filterY(h), gang = filterGang(w), bei = a => klemme(y(gang(anteilHz(a))), 1, ho);
  gangform(ctx, t, b, Math.round(b / 2), bei, y(0), ho, leise);
  ring(ctx, t, hzAnteil(w.cutoffHz) * b, klemme(bei(hzAnteil(w.cutoffHz)), 5, ho - 5));
}

/** Echo: die Wiederholungen auf der Zeitachse in Schlägen. */
const echoOrt = ({b, h}, w) => { const links = 7, br = b - links - 7, ho = h - 14, schlaege = w.beats > 1.5 ? 8 : 4; return {links, br, ho, my: Math.round(ho / 2), schlaege, x: s => links + br * s / schlaege}; };
/** Ein Schlag und seine Wiederholungen klingen aus, ehe der nächste kommt: so breit ist ihre Fahne. */
const echoBreite = (o, w) => klemme(w.beats * o.br / o.schlaege * 0.82, 4, 46);
function* wiederholungen(o, w) {
  if (w.beats > 0.01) for (let i = 1, a = 1; i * w.beats <= o.schlaege && i < 64; i++, a *= Math.min(0.99, w.length)) { const hoch = Math.sqrt(a) * o.ho * 0.42 * Math.sqrt(w.mix); if (hoch < 1) return; yield {i, beat: i * w.beats, px: Math.round(o.x(i * w.beats)), hoch}; }
}
function echo(f, t, w) {
  const {ctx, h} = f, o = echoOrt(f, w), {links, br, ho, my, schlaege, x} = o, breit = echoBreite(o, w);
  ctx.textBaseline = 'alphabetic'; ctx.textAlign = 'center';
  for (let s = 0; s <= schlaege; s++) { senkrecht(ctx, x(s), 0, ho, s % 4 ? t.fein : t.gitter); if (s < schlaege && (schlaege === 4 || s % 2 === 0)) { ctx.fillStyle = t.zahl; wort(ctx, String(s + 1), x(s) + (s ? 0 : 2), h - 4); } }
  waagerecht(ctx, my, links, links + br, t.gitter);
  schlagform(ctx, links, my, ho * 0.44, ho * 0.44, breit, t.mess);
  for (const {i, px, hoch} of wiederholungen(o, w)) {
    // Die Dämpfung nimmt jeder Wiederholung Höhen: Sie wird blasser und ihre Fahne kürzer.
    const matt = klemme(1 - w.damping * 0.12 * i, 0.35); schlagform(ctx, px, my, hoch, hoch, breit * (1 - 0.45 * w.damping * (1 - matt)), t.linie, matt);
    if (i === 1) ring(ctx, t, px + 1, my - hoch);
  }
}
/** Der laufende Schlag wandert über die Wiederholungen; was er erreicht, glüht kurz. */
const echoMarke = {
  lage: (f, w, ort) => { if (!ort.laeuft) return null; const o = echoOrt(f, w); return [o.x(((ort.beat % o.schlaege) + o.schlaege) % o.schlaege)]; },
  male(f, t, w, [px]) {
    const {ctx} = f, o = echoOrt(f, w), beat = (px - o.links) / o.br * o.schlaege;
    for (const n of wiederholungen(o, w)) { const nah = klemme(1 - ((beat - n.beat + o.schlaege) % o.schlaege) * 4); if (nah > 0) gluehe(ctx, t, n.px, o.my, n.hoch, n.hoch, echoBreite(o, w), nah); }
    senkrecht(ctx, px, 0, o.ho, t.jetzt);
  },
};

/** Die Hallzeit der Tiefen und der Höhen bei 5 kHz, gerechnet wie die Kämme in `dsp/hall.rs`. */
export function hallzeit(w) {
  const g = 0.28 * w.length + 0.7, d = 0.4 * w.damping, um = 3 * 1356 / 44100, c = TAU * 5000 / 44100, lp = (1 - d) / Math.hypot(1 - d * Math.cos(c), d * Math.sin(c));
  return {tief: um / -Math.log10(g), hoch: um / -Math.log10(g * lp)};
}
/** Hall: ein Schlag in Knochen und die Fahne, die der Raum dazugibt. */
function hall({ctx, b, h}, t, w) {
  const links = 7, br = b - links - 7, my = Math.round(h / 2), {tief: s60, hoch: s60h} = hallzeit(w), weit = s60 > 5.5 ? 12 : s60 > 2.6 ? 6 : s60 > 1.25 ? 3 : 1.5;
  for (let i = 0; i <= 6; i++) senkrecht(ctx, links + br * i / 6, 0, h, i ? t.fein : t.gitter);
  waagerecht(ctx, my, links, links + br, t.gitter);
  const ab = links + 4, voll = h * 0.42 * Math.sqrt(w.mix), huelle = s => a => voll * 10 ** (-1.5 * a * weit / s), tief = huelle(s60);
  zwischen(ctx, Math.round(br / 3), a => ab + a * (links + br - ab), a => my - tief(a), a => my + tief(a), t.linie, KOERPER);
  fahne(ctx, ab, links + br, my, tief, t.linie, 0.35); fahne(ctx, ab, links + br, my, huelle(s60h), t.linie, 0.95);
  schlagform(ctx, links, my, h * 0.44, h * 0.44, 9, t.mess);
  ctx.fillStyle = t.zahl; ctx.textBaseline = 'alphabetic'; ctx.textAlign = 'right'; wort(ctx, `${String(weit).replace('.', ',')} s`, b - 3, h - 4);
  ring(ctx, t, klemme(links + br * s60 / weit, links, links + br - 3), my + (w.damping - 0.5) * h * 0.6);
}

/** Zwei Linien über denselben Stellen. */
function wandel(ctx, t, x, vor, nach, mitte) {
  const n = nach.length - 1, V = a => vor[Math.round(a * n)], N = a => nach[Math.round(a * n)];
  zwischen(ctx, n, x, N, () => mitte, t.linie, KOERPER); zwischen(ctx, n, x, V, N, t.linie);
  linie(ctx, n, x, V); strich(ctx, t.mess, 1, 0.75, [3, 3]); linie(ctx, n, x, N); strich(ctx, t.linie);
}
/** Eine Schwingung vor und nach dem Verzerren. */
function welle({ctx, b, h}, t, form, trocken) {
  const my = h / 2, ho = h * 0.4, n = Math.max(120, Math.round(b)), bei = f => Float32Array.from({length: n + 1}, (_, i) => my - ho * klemme(f(Math.sin(TAU * 2 * i / n)), -1.15, 1.15));
  for (let i = 1; i < 4; i++) senkrecht(ctx, b * i / 4, 0, h, t.fein);
  waagerecht(ctx, my, 0, b, t.gitter);
  wandel(ctx, t, a => a * b, bei(trocken), bei(form), my);
}
/**
 * Wie weit eine Kennlinie ausgesteuert wird, entscheidet der Ton, der hineingeht: Dieselbe Wärme färbt einen leisen kaum und
 * kappt einen lauten. Im Lauf steht das Bild darum auf der gemessenen Spitze am Eingang. Vor dem ersten Ton gibt es keine.
 */
export const eingangsSpitze = (vorher, ein, dt) => !(ein > 0.04) ? vorher : Math.min(1.25, Math.max(ein, (vorher ?? 0) * Math.exp(-dt / 1.4)));
export const inViertelDb = spitze => spitze ? 10 ** (Math.round(80 * Math.log10(spitze)) / 80) : undefined;
/**
 * Die Wärme mit der Kennlinie der Engine (`dsp/xfade.rs`, `soft_clip`) und ihrem Anteil. In Fassung 2 hält sie den Pegel eines
 * Tons mit Spitze 0,35; in Fassung 1 wird die Welle so groß, wie sie klingt.
 */
const weich = v => Math.abs(v) >= 1.5 ? Math.sign(v) : v - 4 * v ** 3 / 27;
function saettigung(f, t, w) {
  const g = 10 ** (w.driveDb / 20), anteil = 1 - 1 / g, mitte = 0.35, p = w.spitze ?? mitte;
  let roh = 0, nass = 0;
  for (let i = 0; i < 64; i++) { const s = mitte * Math.sin(TAU * (i + 0.5) / 64); roh += s * s; nass += weich(g * s) ** 2; }
  const halt = w.fassung === 2 ? Math.sqrt(roh / nass) : 1;
  // Ein leiser Ton kommt lauter heraus: Dann rückt das ganze Bild enger, statt die Welle am Rand abzuschneiden.
  const nach = x => (p * x + w.mix * anteil * (halt * weich(g * p * x) - p * x)) / p, eng = Math.max(1, nach(1) / 1.15);
  welle(f, t, x => nach(x) / eng, x => x / eng);
  ring(f.ctx, t, f.b * 0.5, 6 + (1 - w.driveDb / 24) * (f.h - 12));
}
const mal = db => 10 ** (db / 20);
/** Was der Verzerrer aus einem Wert macht (`verzerrerkette.rs`): Stufe A `tanh(g·x + Schiefe) − tanh(Schiefe)`, dahinter mit der
 * Härte eine Klemme. Den Pegel gleicht die Engine über die Zerrung aus (`LEVEL`, gemessen hinter allen Filtern); im Bild
 * behält ihn ein Ton mit Spitze ein Halb. */
export function zerrform(w) {
  const z = w.distortionDb, erst = mal(z * (1 - 0.5 * w.hardness)), dann = mal(z * 0.5 * w.hardness), hart = Math.min(1, 10 * w.hardness), ruhe = Math.tanh(w.asymmetry);
  const form = x => { const a = Math.tanh(erst * x + w.asymmetry) - ruhe; return a + hart * (klemme(dann * a, -1, 1) - a); };
  let vor = 0, nach = 0; for (let i = 0; i < 64; i++) { const x = 0.5 * Math.sin(TAU * (i + 0.5) / 64); vor += x * x; nach += form(x) ** 2; }
  const laut = Math.sqrt(vor / nach); return x => laut * form(x);
}
/** Wie laut die Straffung einen Ton noch lässt, der `db` Dezibel unter seine Spitze gefallen ist. */
export function straffung(s, db) {
  const q = mal(db - Math.min(24 * s - 24, -12)), steil = klemme(2 * s - 1);
  return q >= 1 ? 1 : 1 - Math.min(1, 4 * s) * (1 - q * q * (1 - steil * (1 - q * q)));
}
/** Was der Verzerrer je Frequenz durchlässt: `sauber` der Bass unter der Grenze und der trockene Anteil, `schmutz` die Verzerrung
 * hinter Biss und Höhen (ohne ihre Obertöne). Grenze und Biss am linken Anschlag sind aus. */
export function zerrGang(w) {
  const koerper = w.bodyDb <= -60 ? 0 : w.bodyDb < -54 ? mal(-54) * (w.bodyDb + 60) / 6 : mal(w.bodyDb), teilt = w.splitHz > 20;
  const oben = hz => { const u = (hz / w.splitHz) ** 4; return teilt ? u / (1 + u) : 1; };
  return {
    sauber: hz => (1 - oben(hz)) * koerper + (1 - w.mix) * oben(hz),
    schmutz: hz => { const biss = hz / w.biteHz, tief = (hz / w.splitHz) ** 2; return w.mix * oben(hz) * (w.biteHz > 20 ? biss / Math.hypot(1, biss) : 1) * (teilt ? tief / Math.hypot(1, tief) : 1) / (1 + (hz / w.toneHz) ** 4); },
  };
}
/** Am Fuß, welche Lagen sauber bleiben (in Knochen) und welche verzerrt durchkommen. */
function verzerrer(f, t, w) {
  const {ctx, b, h} = f, streifen = fuss(h, 34), ho = streifen.oben, my = ho / 2, hoch = ho * 0.42, form = zerrform(w), gang = zerrGang(w);
  for (let i = 1; i < 4; i++) senkrecht(ctx, b * i / 4, 0, ho, t.fein);
  waagerecht(ctx, my, 0, b, t.gitter);
  const p = w.spitze ?? 0.5, huelle = a => mal(-30 * a), ton = a => Math.sin(TAU * 4 * a) * huelle(a);
  const nach = (x, a) => x * (1 - w.mix) + w.mix * form(x * p) / p * straffung(w.tightness, -30 * a), eng = Math.max(1, nach(1, 0) / 1.15, -nach(-1, 0) / 1.15);
  const y = v => my - hoch * klemme(v / eng, -1.15, 1.15), n = Math.max(160, Math.round(b)), rund = klemme(0.05 + (w.toneHz - 2000) / 14_000, 0.06, 1) ** 0.7;
  let halt = null;
  const vorher = Float32Array.from({length: n + 1}, (_, i) => y(ton(i / n))), nachher = vorher.map((_, i) => { const v = nach(ton(i / n), i / n); halt = halt === null ? v : halt + (v - halt) * rund; return y(halt); });
  wandel(ctx, t, a => a * b, vorher, nachher, my);
  ring(ctx, t, 6 + (w.toneHz - 2000) / 14_000 * (b - 12), 6 + (1 - w.distortionDb / 40) * (ho - 12));
  hzStreifen(ctx, t, b, streifen, [[gang.sauber, t.mess, 0.9, 0.24], [gang.schmutz, t.linie, 1, KOERPER]]);
}

/**
 * Die Kennlinie des Kompressors (`dsp/insert_fx.rs`): aus dem Pegel hinein der Pegel heraus, in Dezibel. Der Mix legt den
 * trockenen Ton gerade darunter (`vollsignal_mix`).
 */
export const kennlinie = w => ein => {
  const ueber = ein - w.thresholdDbfs, k = w.kneeDb, steil = 1 / w.ratio - 1, mix = w.mix ?? 1;
  const zu = (2 * ueber < -k ? 0 : 2 * Math.abs(ueber) <= k && k > 0 ? steil * (ueber + k / 2) ** 2 / (2 * k) : steil * ueber) + w.makeupDb;
  return ein + (mix >= 1 ? zu : 20 * Math.log10(1 - mix + mix * 10 ** (zu / 20)));
};
/**
 * Was Attack und Release tun: die Minderung in Dezibel an `n + 1` Stellen eines Schlags. Darin klingt `SCHLAG_AN` lang ein Ton
 * mit vollem Pegel. Die Hülle steigt und fällt wie in der Engine, und zwar eingeschwungen.
 */
const SCHLAG_AN = 0.4;
export function druckVerlauf(w, bpm, n) {
  const dauer = 60_000 / bpm, an = dauer * SCHLAG_AN, auf = Math.exp(-an / w.attackMs), ab = Math.exp(-(dauer - an) / w.releaseMs), oben = (1 - auf) / (1 - auf * ab), unten = oben * ab, bei = kennlinie({...w, makeupDb: 0});
  return Float32Array.from({length: n + 1}, (_, i) => { const ms = dauer * i / n, db = 20 * Math.log10(Math.max(1e-6, ms < an ? 1 - (1 - unten) * Math.exp(-ms / w.attackMs) : oben * Math.exp(-(ms - an) / w.releaseMs))); return bei(db) - db; });
}
const druckX = (db, b) => (db + 60) / 60 * b, druckHoehe = h => fuss(h, 26).oben, druckY = (db, h) => { const ho = druckHoehe(h); return klemme(-db / 60 * ho, 1, ho - 1); };
/** Kompressor: Pegel hinein (waagerecht) gegen Pegel heraus, der Ring sitzt auf der Schwelle; mischt er trockenen Ton zu, steht
 * die volle Wirkung blass dahinter. Am Fuß ein Schlag: So schnell greift er zu, und so lange hält er fest. */
function kompressor({ctx, b, h}, t, w, ort) {
  const {oben: ho, ab, hoch} = fuss(h, 26), x = db => druckX(db, b), y = db => druckY(db, h), aus = kennlinie(w);
  for (let db = -48; db < 0; db += 12) { senkrecht(ctx, x(db), 0, ho, t.fein); waagerecht(ctx, -db / 60 * ho, 0, b, t.fein); }
  const quer = a => a * b, gerade = a => (1 - a) * ho, kurve = a => y(aus(a * 60 - 60));
  // Was unter der Kurve liegt, kommt heraus; satt zwischen ihr und der Geraden, was er wegnimmt oder mit dem Pegel aufholt.
  linie(ctx, 120, quer, kurve); koerper(ctx, 0, b, ho, t.linie, KOERPER / 2); zwischen(ctx, 120, quer, gerade, kurve, t.linie);
  linie(ctx, 1, quer, gerade); strich(ctx, t.mess, 1, 0.6, [3, 3]);
  if (w.mix < 1) { const voll = kennlinie({...w, mix: 1}); linie(ctx, 120, quer, a => y(voll(a * 60 - 60))); strich(ctx, t.linie, 1, 0.55, [2, 2]); }
  linie(ctx, 120, quer, kurve); strich(ctx, t.linie);
  ring(ctx, t, klemme(x(w.thresholdDbfs), 5, b - 5), klemme(y(aus(w.thresholdDbfs)), 5, ho - 5));
  if (!hoch) return;
  waagerecht(ctx, ho + 1, 0, b, t.gitter);
  for (let i = 1; i < 4; i++) senkrecht(ctx, b * i / 4, ab, h, t.fein);
  const n = Math.round(b), zu = druckVerlauf(w, ort.bpm, n), skala = Math.max(18, -Math.min(...zu) * 1.05), tief = a => ab + 1 - zu[Math.round(a * n)] / skala * (hoch - 5);
  ctx.globalAlpha = 0.7; ctx.fillStyle = t.mess; ctx.fillRect(0, h - 2, Math.round(b * SCHLAG_AN), 2); ctx.globalAlpha = 1;
  linie(ctx, n, a => a * b, tief); koerper(ctx, 0, b, ab, t.linie, TAT); linie(ctx, n, a => a * b, tief); strich(ctx, t.linie);
  const oben = -zu[n] > skala * 0.4; ctx.fillStyle = oben ? t.mess : t.zahl; ctx.textBaseline = 'alphabetic'; ctx.textAlign = 'right'; wort(ctx, '1 Schlag', b - 3, oben ? ab + 10 : h - 4);
}

/** Wo er gerade arbeitet: Der Punkt steht auf der Kennlinie beim Pegel seines Fühlers, die Strecke zur Geraden ist, was er wegnimmt. */
const druckMarke = {
  lage: ({b, h}, w, _ort, m) => m && m.jetzt > -60 ? [druckX(Math.min(0, m.jetzt), b), druckY(m.jetzt, h), druckY(kennlinie(w)(m.jetzt), h)] : null,
  male({ctx}, t, _w, [x, ein, aus]) { if (Math.abs(aus - ein) >= 1) senkrecht(ctx, x - 0.5, Math.min(ein, aus), Math.max(ein, aus), t.jetzt); punkt(ctx, t, x, aus); },
};
function punkt(ctx, t, x, y) { ctx.fillStyle = t.jetzt; ctx.beginPath(); ctx.arc(x, y, 3, 0, TAU); ctx.fill(); }

const umlauf = a => a - Math.floor(a);
/** Dreieck mit runden Spitzen (`dreieck` in `dsp/bewegung.rs`). */
function dreieck(a) { const t = 1 - 4 * Math.abs(umlauf(a + 0.25) - 0.5), hoch = Math.abs(t), ueber = hoch - 0.7; return Math.sign(t) * (ueber > 0 ? hoch - ueber * ueber / 0.6 : hoch) / 0.85; }
/** Schweben, oben laut (`schwebeform`): die Farbe macht daraus eine Stufe oder ein Zupfen. */
function schweben(a, farbe) {
  const u = umlauf(a), auf = 0.5 + 0.46 * farbe, s = Math.cos(TAU * u), k = 12 * farbe * farbe;
  return farbe >= 0 ? s * (1 + k) / (1 + k * Math.abs(s)) : Math.cos(TAU * (u < 1 - auf ? 0.5 * u / (1 - auf) : 0.5 + 0.5 * (u - 1 + auf) / auf));
}
/** Die Schwingung einer Seite an der Stelle `a` ihres Umlaufs, −1 bis 1, mit der Form und dem Versatz der Engine. */
export function schwingung(w, a, rechts) {
  if (w.mode === 'ensemble') { const p = rechts ? w.width / 6 : 0; return (Math.sin(TAU * (a + p)) + 0.1 * Math.sin(TAU * (8.76 * a + p))) / 1.1; }
  const s = a + (rechts ? w.width / 2 : 0); return w.mode === 'tremolo' ? schweben(s, w.color) : dreieck(s);
}
/** Wie laut das Schweben eine Seite an der Stelle `a` macht: 1 ist so laut wie ohne Effekt, √2 das Höchste. Es mischt linear. */
export const schwebePegel = (w, a, rechts) => 1 - w.mix + w.mix * Math.SQRT2 * Math.cos(Math.PI / 4 * (1 - w.depth * schwingung(w, a, rechts)));
/** Was die Farbe am Klang tut, wie in `dsp/bewegung.rs`, an der Stelle `s` der Schwingung (−1 bis 1): bei Chorus und Ensemble der
 * Tiefpass über dem bewegten Ton, bei Phaser und Flanger der ganze Klang samt Rückkopplung. Unter 120 Hz bewegt sich nichts.
 * Gemittelt über ein Zehntel einer Oktave: Oben liegen die Kerben des Flangers dichter als die Bildpunkte. */
export function farbGang(w, s) {
  const trocken = Math.cos(Math.PI / 2 * w.mix), nass = Math.sin(Math.PI / 2 * w.mix), hoch = hz => { const q = (hz / 120) ** 4; return q / (1 + q); };
  if (w.mode === 'chorus' || w.mode === 'ensemble') { const ecke = 12_000 * 2 ** ((w.color > 0 ? 0.737 : 2) * w.color); return hz => nass * hoch(hz) / Math.sqrt(1 + (hz / ecke) ** 4); }
  const rueck = 0.88 * w.color, laut = Math.sqrt(1 - rueck * rueck), steigung = hz => Math.tan(Math.PI * Math.min(hz, 21_600) / 48_000);
  // Der Phaser dreht je Stufe um zwei Allpasswinkel. Der Flanger verzögert um 2 ms und seine Fahrt, das Trockene fest um 2 ms.
  const phaser = w.mode === 'phaser', mitte = steigung(1000 * 4 ** (w.depth * s)), nullweg = phaser ? 0 : TAU * 0.002, weg = TAU * (0.002 + 0.001896 * w.depth * s * (0.35 + 0.65 * Math.abs(s)));
  const quadrat = hz => {
    const phi = phaser ? -2 * w.stages * Math.atan(steigung(hz) / mitte) : -weg * hz, x = Math.cos(phi), y = Math.sin(phi), c = phaser ? x : Math.cos(phi + nullweg * hz), d = phaser ? y : Math.sin(phi + nullweg * hz);
    const nr = 1 - rueck * x, ni = -rueck * y, g = nass * laut / (nr * nr + ni * ni), o = hoch(hz);
    return (1 - o + o * (trocken + g * (c * nr + d * ni))) ** 2 + (o * g * (d * nr - c * ni)) ** 2;
  };
  return hz => { const n = hz < 1500 ? 1 : 4; let summe = 0; for (let k = -n; k <= n; k++) summe += quadrat(hz * 2 ** (k / 20 / n)); return Math.sqrt(summe / (2 * n + 1)); };
}
/** Der Streifen am Fuß der Bewegung. Das Schweben braucht keinen: Seine Farbe ist die Form der Linie. */
const farbStreifen = (w, h) => w.mode === 'tremolo' ? {oben: h, ab: h, hoch: 0} : fuss(h, Math.round(Math.min(60, h / 4)));
/**
 * Bewegung: ein Umlauf, links durchgezogen, rechts gestrichelt. Das Schweben zeigt seinen Pegel, unten still und bei der Linie
 * unverändert. Die übrigen Arten zeigen, wie weit sie auslenken, so hoch wie ihr nasser Anteil: Ohne Mix bewegt sich nichts.
 */
const UMLAUFRASTER = [[1 / 16, '1/64'], [0.25, '1/16'], [1, 'Schläge'], [4, 'Takte'], [16, '4 Takte'], [64, '16 Takte']];
const pegelHoehe = (h, pegel) => h * (0.92 - 0.84 * pegel / Math.SQRT2);
const wellenHoehe = ({h}, w, a, rechts) => w.mode === 'tremolo' ? pegelHoehe(h, schwebePegel(w, a, rechts)) : h / 2 - h * 0.42 * w.depth * Math.sin(Math.PI / 2 * w.mix) * schwingung(w, a, rechts);
function bewegung({ctx, b, h: ganz}, t, w, ort) {
  const streifen = farbStreifen(w, ganz), h = streifen.oben, f = {h};
  const lang = w.rateBeats > 0 ? w.rateBeats : ort.bpm / 60 / w.rateHz, [je, name] = UMLAUFRASTER.find(([s]) => lang / s <= 16) ?? UMLAUFRASTER.at(-1);
  for (let i = 1; i * je < lang - 1e-6; i++) senkrecht(ctx, i * je / lang * b, 0, h, i % 4 ? t.fein : t.gitter);
  ctx.fillStyle = t.zahl; ctx.textBaseline = 'alphabetic'; ctx.textAlign = 'left'; wort(ctx, name, 4, h - 4);
  // Ohne Bewegung stünde der Klang auf der Linie; satt ist, wie weit sie ihn davon wegträgt, links kräftig, rechts matt.
  const ruhig = w.mode === 'tremolo' ? pegelHoehe(h, 1) : h / 2, quer = a => a * b, seite = rechts => a => wellenHoehe(f, w, a, rechts);
  zwischen(ctx, 160, quer, seite(true), () => ruhig, t.linie, KOERPER / 2); zwischen(ctx, 160, quer, seite(false), () => ruhig, t.linie, KOERPER + 0.12);
  linie(ctx, 1, quer, () => ruhig); strich(ctx, t.mess, 1, 0.55, [3, 3]);
  linie(ctx, 160, quer, seite(true)); strich(ctx, t.linie, 1, 0.7, [3, 3]);
  linie(ctx, 160, quer, seite(false)); strich(ctx, t.linie);
  // Der Ring sitzt auf einem Scheitel; das Schweben hat seinen am Anfang, dort stünde er im Rand.
  const a = w.mode === 'tremolo' ? 1 : 0.25; ring(ctx, t, Math.min(b - 5, a * b), wellenHoehe(f, w, a, false));
  if (streifen.hoch) hzStreifen(ctx, t, b, streifen, [[farbGang(w, schwingung(w, a, false)), t.linie, 0.9, KOERPER]], 12);
}
/** Die Schwingung läuft in ihrer eigenen Rate weiter, und jede Messung zieht sie auf ihre wahre Lage: Fällt ein Messbild
 * aus, steht der Strich nicht, und davonlaufen kann er auch nicht. Gibt die Messung zweimal dieselbe Lage, steht die
 * Schwingung wirklich (eine freie ruht in der Stille). */
export function folgeUmlauf(z, m, jeSekunde, dt) {
  if (m !== z.m) { z.steht = m.jetzt === z.m?.jetzt; z.m = m; z.ab = null; }
  if (z.steht || z.lage === undefined) z.lage = m.jetzt; else z.lage = umlauf(z.lage + jeSekunde * dt);
  if (z.ab === null) { z.ab = m.jetzt - z.lage; z.ab -= Math.round(z.ab); z.lage = Math.abs(z.ab) > Math.max(0.12, 0.03 * jeSekunde) ? m.jetzt : umlauf(z.lage + 0.2 * z.ab); }
  return z.lage;
}
const wellenMarke = {
  lage(f, w, ort, m, dt, z) { if (!m) { z.lage = undefined; return null; } const a = folgeUmlauf(z, m, w.rateBeats > 0 ? ort.bpm / 60 / w.rateBeats : w.rateHz, dt); const h = {h: farbStreifen(w, f.h).oben}; return [a * f.b, wellenHoehe(h, w, a, false), wellenHoehe(h, w, a, true)]; },
  male({ctx, b, h}, t, w, [x, links, rechts]) {
    const streifen = farbStreifen(w, h);
    senkrecht(ctx, x - 0.5, 0, streifen.oben, t.jetzt); punkt(ctx, t, x, links); ctx.globalAlpha = 0.6; punkt(ctx, t, x, rechts); ctx.globalAlpha = 1;
    // Kerben und Spitzen wandern mit: gerechnet an der gemessenen Stelle des Umlaufs.
    if (streifen.hoch && (w.mode === 'phaser' || w.mode === 'flanger')) { hzLinie(ctx, b, streifen, farbGang(w, schwingung(w, x / b, false)), 12); strich(ctx, t.jetzt, 1); }
  },
};

/** Takttor: die Hülle über einen Umlauf der Schritte, gestrichelt der Glanz: wie weit die Höhen mit dem Tor zugehen, unten sind
 * es vier Oktaven. Öffnet eine andere Spur, ruhen die Schritte, und das Bild zeigt, was
 * ein Anschlag tut: auf, halten, zu, über einen Schlag oder so lange, wie es hält. */
const torHoehe = (offen, h) => h - 2 - offen * (h - 8);
function takttor({ctx, b, h}, t, w, ort) {
  const n = w.sourceTrackId ? Math.max(1, Math.ceil(w.holdBeats * 1.4)) : w.stepCount, je = b / n, jeSchlag = w.sourceTrackId ? 1 : 1 / w.stepBeats;
  // Mit halbem Mix geht es halb so weit zu, ohne Mix gar nicht (`vollsignal_mix` in `arrangementkanal.rs`).
  const mix = w.mix ?? 1, werte = {...w, depth: w.depth * mix, ...(w.sourceTrackId && {stepCount: 1, stepBeats: n, steps: [{level: 1, length: w.holdBeats / n, tie: false}]})};
  for (let i = 1; i < n; i++) senkrecht(ctx, i * je, 0, h, Math.abs(i / jeSchlag - Math.round(i / jeSchlag)) < 1e-6 ? t.gitter : t.fein);
  const m = Math.min(1200, Math.round(b * 2)), p = torHuelle(werte, ort.bpm, m), y = i => torHoehe(p[Math.min(m - 1, i)], h);
  // In Knochen der Klang ohne Tor; darunter satt, was es davon durchlässt.
  linie(ctx, 1, a => a * b, () => torHoehe(1, h) + 0.5); strich(ctx, t.mess, 1, 0.45, [3, 3]);
  linie(ctx, m - 1, a => a * b, a => y(Math.round(a * (m - 1)))); koerper(ctx, 0, b, h, t.linie, KOERPER + 0.15);
  if (w.gloss * mix > 0) { const offen = torHuelle({...werte, depth: 1}, ort.bpm, m); linie(ctx, m - 1, a => a * b, a => torHoehe(1 - w.gloss * mix / 4 * (1 - offen[Math.round(a * (m - 1))]), h)); strich(ctx, t.zahl, 1, 0.9, [3, 2]); }
  linie(ctx, m - 1, a => a * b, a => y(Math.round(a * (m - 1)))); strich(ctx, t.linie);
}
/** Der klingende Schritt am Fuß, darüber so hoch, wie das Tor gerade offen steht. Mit fremdem Auslöser gibt es keine Stelle im
 * Takt: Die Öffnung steht als Linie über die ganze Breite. */
const torMarke = {
  lage({b, h}, w, ort, m) {
    const hoch = m ? torHoehe(m.jetzt, h) : h - 2;
    if (w.sourceTrackId) return m ? [0, hoch, 0, b] : null;
    if (!ort.laeuft) return null;
    const a = umlauf(ort.beat / (w.stepCount * w.stepBeats)), je = b / w.stepCount; return [a * b, hoch, Math.floor(a * w.stepCount) * je + 1, je - 1];
  },
  male({ctx, h}, t, w, [x, hoch, ab, breit]) {
    ctx.fillStyle = t.jetzt;
    if (w.sourceTrackId) ctx.fillRect(0, hoch - 1, breit, 2); else { ctx.fillRect(ab, h - 2, breit, 2); ctx.fillRect(x - 1, hoch, 2, h - hoch); }
  },
};

/** Wo ein Bild den gemessenen Klang selbst zeigen kann: der Gang des Filters in diesem Augenblick und die Höhe seiner Dezibel. */
const KLANG = {filter: {gang: filterGang, y: ({h}) => ({y: filterY(h), boden: h - 14})}, ...SPURKLANG};
const MALER = {filter, echo, hall, saturation: saettigung, distortionChain: verzerrer, compressor: kompressor, movement: bewegung, gate: takttor, ...SPURMALER};
/** Was sich im Lauf bewegt: `lage` nennt die Stelle in Bildpunkten (null: keine), `male` zeichnet sie. */
const MARKEN = {echo: echoMarke, compressor: druckMarke, movement: wellenMarke, gate: torMarke, ...SPURMARKEN};
/** Diese zeichnen im Lauf ihr ganzes Bild neu. */
const LEBT = new Set(Object.keys(SPUREFFEKTE).filter(art => SPUREFFEKTE[art].lebt));

/**
 * Der Ort im Takt samt `erst`. Kamm und Körner laufen in der Engine ab dem Start durch, das Muster beginnt immer wieder
 * von vorn: Nur solange stimmen beide überein.
 */
export const neuerOrt = (alt, neu) => ({...neu, erst: neu.laeuft && (alt.laeuft ? alt.erst === true && neu.beat >= alt.beat - 0.05 : neu.beat < 0.5)});

/**
 * @typedef {{laeuft: boolean, beat: number, sekunden: number, bpm: number, erst?: boolean}} Ort `erst`: Das Muster läuft noch zum ersten Mal
 * seit dem Start. Nur dann ist bekannt, wo Kamm und Körner der Engine stehen; fehlt es, bleiben sie ruhig.
 * @returns {{zeichne(werte: object, ort: Ort): void, beginnt(): void, lebe(dt: number, ort: Ort, messung: {jetzt: number} | null, spektrum?: Uint8Array | null, hallt?: boolean, wartet?: boolean): void}}
 * `zeichne`: das Bild der Einstellung. `lebe`: je Bildschirmbild, was gemessen darüber liegt. `messung` ist der Platz des Effekts im
 * letzten Messbild (`kette` in `abgriff.js`), je Messbild ein neues Objekt; `spektrum` das der Spur, wo es zu diesem Effekt gehört
 * (`null`: keines), `hallt`, ob dahinter etwas nachklingt, `wartet`, ob die Engine die gezeigten Werte noch nicht spielt. `beginnt`: Das
 * Spektrum gehört ab jetzt zu diesem Effekt, eben noch nicht. Es zeigen nur die Filter.
 */
export function effektBild(canvas, art) {
  const f = flaeche(canvas), marke = MARKEN[art], zustand = {}, imBild = KLANG[art], klang = imBild ? klangstand() : null;
  // Unter dem Gemessenen liegt das Bild der Einstellung fertig bereit und wird je Bildschirmbild nur aufgelegt.
  const bereit = () => ({ctx: document.createElement('canvas').getContext('2d'), b: 0, h: 0}); let ruhe = marke ? bereit() : f;
  let stand = '', werte = null, wertwort = '', stelle = null, gezeigt = 'null', klingt = false, faehrt = false, seit = 0, bpm = 120;
  function lege() {
    const {ctx, d} = f; ctx.setTransform(1, 0, 0, 1, 0, 0); ctx.drawImage(ruhe.ctx.canvas, 0, 0); ctx.setTransform(d, 0, 0, d, 0, 0);
    if (klingt) { const {y, boden} = imBild.y(f, werte); maleJetzt(ctx, tinte(canvas), f.b, boden, y, klang); }
    if (stelle) marke.male(f, tinte(canvas), werte, stelle);
  }
  /** Das Bild der Einstellung, wenn sich etwas daran geändert hat. Liegt der Klang darauf, tritt sein Körper zurück. `zwang`: Nur der
   * Klang davor ist ein anderer; aufgelegt wird es gleich danach. */
  function ruhend(ort, immer, zwang = false) {
    const t = tinte(canvas), neu = `${t.thema}|${ort.bpm}|${immer}|${klingt}|${SPURNAMEN[art]?.(werte) ?? ''}|${wertwort}`;
    if (neu === stand && !f.neu && !immer && !zwang) return;
    stand = neu; f.neu = false;
    if (ruhe !== f) { const c = ruhe.ctx.canvas; c.width = canvas.width; c.height = canvas.height; ruhe.ctx.setTransform(f.d, 0, 0, f.d, 0, 0); ruhe.b = f.b; ruhe.h = f.h; }
    grund(ruhe, t); MALER[art]?.(ruhe, t, werte, ort, klingt);
    if (klingt) { const {y, boden} = imBild.y(ruhe, werte); maleVorher(ruhe.ctx, t, ruhe.b, boden, y, klang); seit = 0; }
    if (ruhe !== f && !zwang) lege();
  }
  return {
    zeichne(neueWerte, ort) {
      if (!f.messen()) return;
      const lebt = ort.laeuft && LEBT.has(art) && (art !== 'frequencyShifter' || (ort.erst === true && neueWerte.range !== 'wide'));
      const wort = JSON.stringify(neueWerte); werte = neueWerte; bpm = ort.bpm;
      if (klang && wort !== wertwort && !faehrt) klang.kurve(imBild.gang(werte, null, bpm));
      wertwort = wort; ruhend(ort, lebt);
    },
    beginnt() { klang?.beginnt(); },
    lebe(dt, ort, messung, spektrum = null, hallt = false, wartet = false) {
      if ((!marke && !klang) || !werte || !f.b) return;
      const war = klingt; let malt = false;
      if (klang) {
        // Bewegt sich das Filter von selbst, gilt seine gemessene Stelle, sonst die eingestellte.
        const j = Number.isFinite(messung?.jetzt) ? messung.jetzt : null; if (j !== null || faehrt) klang.kurve(imBild.gang(werte, j, bpm)); faehrt = j !== null;
        if (spektrum) { klang.nimm(spektrum, dt, hallt, wartet); klingt = malt = klang.da(); if (klingt && ruhe === f) ruhe = bereit(); } else klingt = false;
        // Was hineingeht, ändert sich langsam: Achtmal je Sekunde genügt, solange die Kurve steht. Bilder, die im Lauf ohnehin neu
        // entstehen (`LEBT`), bringen es mit.
        seit += dt; if (klingt !== war || (klingt && (seit > 0.12 || (faehrt && !LEBT.has(art))))) { ruhend(ort, false, klingt); gezeigt = ''; }
      }
      const neu = marke?.lage(f, werte, ort, messung, dt, zustand)?.map(v => Math.round(v * 2) / 2) ?? null, wort = String(neu);
      if ((wort === gezeigt && !malt) || ruhe === f) return;
      gezeigt = wort; stelle = neu; lege();
    },
  };
}
