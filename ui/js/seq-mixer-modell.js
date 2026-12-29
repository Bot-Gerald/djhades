/**
 * Die Mixerseite des Studios, reiner Teil: Züge und Mix aus dem Projekt lesen, einen Griff an einer Spur oder an
 * einem ganzen Gerät rechnen, die Tat `seqMix` samt Vorwegnahme und die leichten Live-Befehle bauen.
 *
 * Kein DOM, kein Draht: alles hier ist ohne Browser prüfbar. Der Mix eines Sequenzers steht in seinem Zustand
 * (`globalSequencer.state.mix`, am Deck `decks[i].sequencer.mix`), Pan, Stumm und Solo am Kanal der Spur.
 */
import { CLUB_REGLER } from './clubfilter-fahrt.js';
import { adresseVonSpur } from './geraet-regler.js';
import { bahnenAusLokal } from './geraet-musterklang.js';
import { neueId, stimmwahl } from './protocol.js';
import { familieVon } from './seq-fahrt-modell.js';
import { geraeteListe, spurGeraete } from './seq-geraete-rack.js';
import { hzText } from './frequenz.js';
import { bpmVon, zustandVon } from './muster-tempo.js';
import { formatiere as katalogText, liesEingabe } from './geraet-katalog.js';
import { sampleNameVon, seqSchrittName } from './klang-name.js';

// ── Reglertafeln (dieselben Kennungen und Bereiche wie die Engine) ───────────────────────

const p = (id, name, einheit, min, max, vorgabe, mehr = {}) => Object.freeze({id, name, einheit, min, max, vorgabe,
  kurve: 'lin', mitte: null, stufen: null, fein: 0.01, ...mehr});
const prozent = (id, name, max, vorgabe, mehr = {}) => p(id, name, '', 0, max, vorgabe, {alsProzent: true, ...mehr});
/** Kurze Zahlen mit Einheit: Sie stehen unter jedem Knopf (rund 40 px breit). */
const komma = (w, stellen) => w.toFixed(stellen).replace('.', ',');
const hz = (id, name, min, max, vorgabe, mehr = {}) => p(id, name, 'Hz', min, max, vorgabe, {kurve: 'log', fein: 1, wort: w => hzText(w), ...mehr});
const ms = (id, name, min, max, vorgabe, mehr = {}) => p(id, name, 'ms', min, max, vorgabe, {fein: 1, wort: w => w >= 999.5 ? `${komma(w / 1000, 1)}\u00a0s` : `${komma(w, w < 9.95 && w % 1 ? 1 : 0)}\u00a0ms`, ...mehr});
const dauer = (id, name, min, max, vorgabe, mehr = {}) => p(id, name, 's', min, max, vorgabe, {kurve: 'log', wort: w => `${komma(w, w < 9.95 ? 2 : 1)}\u00a0s`, ...mehr});
/** Eine Tiefe: um wie viel es leiser wird, geschrieben mit Minus; getippt gilt der Betrag. */
const tiefe = (id, name, max) => p(id, name, 'dB', 0, max, 0, {fein: 0.1, betrag: true, wort: w => `${w < 0.05 ? '' : '\u2212'}${Math.max(0, w).toFixed(1).replace('.', ',')}\u00a0dB`});
const TEILER = [[0.125, '1/32'], [1 / 6, '1/16 T'], [0.25, '1/16'], [1 / 3, '1/8 T'], [0.375, '1/16 P'], [0.5, '1/8'], [2 / 3, '1/4 T'],
  [0.75, '1/8 P'], [1, '1/4'], [1.5, '1/4 P'], [2, '1/2']];

/** Die Regler der Seite, nach Kennung. `alsProzent` zeigt 0…1 als Prozent. */
export const REGLER = Object.freeze(Object.fromEntries([
  dauer('hall.decaySeconds', 'Fahne', 0.2, 12, 1.6),
  p('hall.size', 'Größe', '×', 0.25, 1.5, 1),
  ms('hall.predelayMs', 'Vorlauf', 0, 250, 20),
  hz('hall.highCutHz', 'Höhen', 1000, 20000, 9000, {fein: 10}),
  hz('hall.lowCutHz', 'Tiefen', 20, 1000, 250),
  prozent('hall.width', 'Breite', 1.5, 1),
  p('hall.levelDb', 'Pegel', 'dB', -60, 6, 0, {fein: 0.1, mitte: 0}),
  p('delay.timeBeats', 'Zeit', 'Schläge', 0.125, 2, 0.75, {stufen: TEILER.map(([wert, name]) => ({wert, name}))}),
  prozent('delay.feedback', 'Feedback', 0.95, 0.35),
  hz('delay.fbHighPassHz', 'Tiefen', 20, 2000, 400),
  hz('delay.fbLowPassHz', 'Höhen', 500, 20000, 5000, {fein: 10}),
  prozent('delay.width', 'Breite', 1, 1),
  p('delay.mode', 'Pingpong', '', 0, 1, 1, {fein: 1}),
  p('delay.levelDb', 'Pegel', 'dB', -60, 6, 0, {fein: 0.1, mitte: 0}),
  dauer('melinoe.decaySeconds', 'Fahne', 2, 30, 8, {fein: 0.1}),
  prozent('melinoe.shimmer', 'Schimmer', 1, 0.3),
  p('melinoe.intervalSemitones', 'Intervall', 'HT', 1, 12, 12, {fein: 1}),
  prozent('melinoe.sparkle', 'Funkeln', 1, 0.3),
  p('melinoe.size', 'Größe', '×', 0.5, 2, 1.2),
  prozent('melinoe.width', 'Breite', 2, 1.2),
  ms('melinoe.predelayMs', 'Vorlauf', 0, 500, 30),
  hz('melinoe.highCutHz', 'Höhen', 1000, 20000, 12000, {fein: 10}),
  tiefe('melinoe.duckDb', 'Pumpt', 24),
  p('melinoe.freeze', 'Freeze', '', 0, 1, 0, {fein: 1}),
  p('melinoe.levelDb', 'Pegel', 'dB', -60, 6, 0, {fein: 0.1, mitte: 0}),
  ms('duck.attackMs', 'Ansprung', 0.5, 50, 2, {kurve: 'log', fein: 0.1}),
  ms('duck.holdMs', 'Halten\u2060', 0, 200, 15),
  ms('duck.releaseMs', 'Loslassen', 10, 1000, 190, {kurve: 'log'}),
  p('duck.curve', 'Kurve', '', -1, 1, 0.3, {mitte: 0}),
  prozent('duck.velocity', 'Anschlag', 1, 0),
  tiefe('duckReturnDb', 'Räume', 30),
  tiefe('weich.raumDb', 'Raum', 24),
  tiefe('weich.delayDb', 'Echo', 24),
  tiefe('weich.glanzDb', 'Glanz', 24),
  ms('weich.anstiegMs', 'Anstieg', 1, 200, 20, {kurve: 'log'}),
  ms('weich.rueckkehrMs', 'Loslassen', 50, 3000, 400, {kurve: 'log', fein: 10}),
  ...Object.values(CLUB_REGLER),
  p('clubfilter.bissDb', 'Biss', 'dB', 0, 24, 6, {fein: 0.1}),
  hz('hp.hz', 'Hochpass', 0, 2000, 0, {kurve: 'quadratisch', wort: w => w < 0.5 ? 'aus' : hzText(w)}),
  p('limit.boostDb', 'Schub', 'dB', 0, 18, 0, {fein: 0.1}),
  p('glue.thresholdDb', 'Kleber', 'dB', -60, 0, -18, {fein: 0.1}),
  p('sat.driveDb', 'Wärme', 'dB', 0, 18, 0, {fein: 0.1}),
  p('tilt.lowDb', 'Tiefen', 'dB', -6, 6, 0, {fein: 0.1, mitte: 0}),
  p('tilt.highDb', 'Höhen', 'dB', -6, 6, 0, {fein: 0.1, mitte: 0}),
  p('limit.ceilingDbtp', 'Decke', 'dB', -6, -0.1, -1, {fein: 0.1}),
].map(r => [r.id, r])));

/** Die drei Grundklänge der Summe, soweit die Seite ihre Regler zeigt (`dsp/summenkette.rs`). */
export const SUMME_PRESETS = Object.freeze({
  sauber: {'glue.thresholdDb': -16, 'sat.driveDb': 5, 'tilt.lowDb': 0, 'tilt.highDb': 1, 'limit.boostDb': 7, 'limit.ceilingDbtp': -1},
  dicht: {'glue.thresholdDb': -20, 'sat.driveDb': 8, 'tilt.lowDb': 0.5, 'tilt.highDb': 1.5, 'limit.boostDb': 4, 'limit.ceilingDbtp': -1},
  hart: {'glue.thresholdDb': -18, 'sat.driveDb': 10, 'tilt.lowDb': 1, 'tilt.highDb': 1.5, 'limit.boostDb': 5, 'limit.ceilingDbtp': -1},
});
const SUMMENBAUSTEINE = new Set(['glue', 'sat', 'tilt', 'limit']);
export const istSummenregler = kennung => SUMMENBAUSTEINE.has(String(kennung).split('.')[0]);

/** Fertige Räume des Glanzes: Kennung → Werte. Ein Griff stellt alle in einer Tat. */
export const GLANZ_VORLAGEN = Object.freeze([
  {id: 'sternenstaub', name: 'Sternenstaub', bild: 'glanz', werte: {'melinoe.size': 1.1, 'melinoe.decaySeconds': 5.5, 'melinoe.shimmer': 0.7,
    'melinoe.intervalSemitones': 12, 'melinoe.sparkle': 0.8, 'melinoe.width': 1.4, 'melinoe.predelayMs': 30, 'melinoe.highCutHz': 12000, 'melinoe.duckDb': 6}},
  {id: 'nebelweit', name: 'Nebelweit', bild: 'nebel', werte: {'melinoe.size': 1.9, 'melinoe.decaySeconds': 12, 'melinoe.shimmer': 0.25,
    'melinoe.intervalSemitones': 7, 'melinoe.sparkle': 0.3, 'melinoe.width': 1.6, 'melinoe.predelayMs': 30, 'melinoe.highCutHz': 6500, 'melinoe.duckDb': 9}},
  {id: 'ewigefahne', name: 'Ewige Fahne', bild: 'ewig', werte: {'melinoe.size': 2, 'melinoe.decaySeconds': 30, 'melinoe.shimmer': 0.85,
    'melinoe.intervalSemitones': 12, 'melinoe.sparkle': 0.3, 'melinoe.width': 1.5, 'melinoe.predelayMs': 140, 'melinoe.highCutHz': 12000, 'melinoe.duckDb': 12}},
]);

/** Die Tiefen des Weichens, in der Reihenfolge der Rückwege, und fertige Stellungen. */
export const WEICH_TIEFEN = Object.freeze(['weich.raumDb', 'weich.delayDb', 'weich.glanzDb']);
const weich = (raum, delay, glanz, anstieg, rueckkehr) => Object.freeze({'weich.raumDb': raum, 'weich.delayDb': delay, 'weich.glanzDb': glanz,
  'weich.anstiegMs': anstieg, 'weich.rueckkehrMs': rueckkehr});
export const WEICH_REZEPTE = Object.freeze([
  {name: 'Zart', werte: weich(4, 3, 5, 40, 700)}, {name: 'Klar', werte: weich(9, 9, 9, 20, 400)},
  {name: 'Aufatmen', werte: weich(12, 12, 15, 15, 1200)}, {name: 'Echo in den Pausen', werte: weich(3, 20, 6, 10, 250)},
  {name: 'Freie Bahn', werte: weich(18, 24, 24, 8, 300)},
]);

/** Was eine Spur im Mix trägt, und ihre Live-Kennung am Draht (`seqMixRegler`). */
export const SPUR_VORGABE = Object.freeze({pegelDb: 0, pan: 0, breite: 1, raum: 0, delay: 0, glanz: 0, duckDb: 0, duckLaenge: 1, stumm: false, solo: false, fuehrt: false});
export const LIVE_KENNUNG = Object.freeze({raum: 'send.raum', delay: 'send.delay', glanz: 'send.glanz', duckDb: 'duck.depthDb', duckLaenge: 'duck.length',
  pan: 'spur.pan', breite: 'spur.breite', weite: 'spur.weite', pegelDb: 'spur.pegelDb', fuehrt: 'spur.fuehrt', vorbei: 'spur.vorbei'});
export const SPUR_REGLER = Object.freeze({
  pegelDb: p('pegelDb', 'Pegel', 'dB', -60, 6, 0, {fein: 0.1, mitte: 0}),
  pan: p('pan', 'Pan', '', -1, 1, 0, {mitte: 0}),
  breite: prozent('breite', 'Breite', 2, 1, {mitte: 1}),
  raum: prozent('raum', 'Raum', 1, 0), delay: prozent('delay', 'Echo', 1, 0), glanz: prozent('glanz', 'Glanz', 1, 0),
  duckDb: tiefe('duckDb', 'Pumpen', 30),
  duckLaenge: p('duckLaenge', 'Pumplänge', '×', 0.25, 4, 1, {kurve: 'log', mitte: 1, wort: w => `${komma(w, 2)}\u00a0×`}),
});
export const RUECKWEGE = Object.freeze(['raum', 'delay', 'glanz']);
/** Pumpen an ohne vorherige Tiefe: hörbar, ohne zu schnappen. */
export const PUMPEN_AN_DB = 9;

// ── Der Klangzug einer Spur: EQ und Filter
/** Drei Bänder (0 zu, 0,5 neutral, 1 = +6 dB) und der Filter (−1 Tiefpass über 0 bis +1 Hochpass), wie `channel` sie trägt. */
export const KLANG_REGLER = Object.freeze({
  tief: p('tief', 'Tiefen', 'dB', 0, 1, 0.5, {mitte: 0.5, fein: 0.001}), mitte: p('mitte', 'Mitten', 'dB', 0, 1, 0.5, {mitte: 0.5, fein: 0.001}),
  hoch: p('hoch', 'Höhen', 'dB', 0, 1, 0.5, {mitte: 0.5, fein: 0.001}), filter: p('filter', 'Filter', 'Hz', -1, 1, 0, {mitte: 0, fein: 0.001}),
});
export const BAENDER = Object.freeze(['tief', 'mitte', 'hoch']);
const BAND_DRAHT = Object.freeze({tief: 'low', mitte: 'mid', hoch: 'high'});
export function klangwerte(spur) {
  const k = spur?.channel ?? {}, eq = Array.isArray(k.eq) ? k.eq : [], zahl = (w, v) => Number.isFinite(w) ? w : v;
  return {tief: zahl(eq[0], 0.5), mitte: zahl(eq[1], 0.5), hoch: zahl(eq[2], 0.5), filter: zahl(k.filter?.position, 0)};
}
/** Was der Zug eines Geräts zeigt: die Spur, die am weitesten von neutral steht. */
export function klangAnzeige(feld, werte) {
  const neutral = KLANG_REGLER[feld].vorgabe;
  return werte.reduce((a, w) => Math.abs(w - neutral) > Math.abs(a - neutral) ? w : a, neutral);
}
/** Ein Griff am Zug: alle Spuren gehen denselben Weg, ihre Abstände bleiben. `alt`: Liste von `[spurId, wert]`. */
export function klangGriff(feld, alt, ziel) {
  const {min, max} = KLANG_REGLER[feld], zeigt = klangAnzeige(feld, alt.map(([, w]) => w));
  return new Map(alt.map(([id, w]) => [id, runde(klemme(w + ziel - zeigt, min, max), 3)]));
}
/** Die Verstärkung einer Bandstellung in dB, wie `dsp::knopf_zu_gain` sie rechnet: unten ist wirklich zu. */
export const bandDb = w => w >= 0.5 ? 12 * (w - 0.5) : w <= 0 ? -Infinity : 40 * Math.log10(2 * w);
/** Betriebsart (`lp`, `hp`, `bp`, `aus`) und Eckfrequenz des Filters (`dsp::sweep::abbildung`): die Mitte ist neutral. Eine
 * feste Filterart nutzt den ganzen Weg. */
export function filterLage(w, art = 'sweep') {
  if (art !== 'sweep') return {art, hz: 20 * 1000 ** ((w + 1) / 2)};
  if (Math.abs(w) < 0.02) return {art: 'aus', hz: 0};
  const t = (Math.abs(w) - 0.02) / 0.98;
  return w < 0 ? {art: 'lp', hz: 20000 * 0.001 ** t} : {art: 'hp', hz: 20 * 1000 ** t};
}
/** Die Stellung zu einer Eckfrequenz, die Umkehrung davon. `seite`: −1 der Tiefpass, 1 der Hochpass. */
export function filterStellung(hz, art = 'sweep', seite = -1) {
  const x = klemme(Math.log(hz / 20) / Math.log(1000), 0, 1), t = seite < 0 ? 1 - x : x;
  return art !== 'sweep' ? 2 * x - 1 : t < 0.004 ? 0 : seite * (0.02 + 0.98 * t);
}
/** Die Zahl unter dem Fader, solange die Hand am Klangzug ist. */
export function klangText(feld, w, art = 'sweep') {
  if (feld !== 'filter') {
    const db = bandDb(w), rund = Math.round(db * 10) / 10;
    return db === -Infinity ? '−∞' : `${rund > 0 ? '+' : rund < 0 ? '−' : ''}${Math.abs(rund).toFixed(1).replace('.', ',')}`;
  }
  const f = filterLage(w, art);
  return f.art === 'aus' ? 'aus' : hzText(f.hz);
}
/** Der Pegel des Klangzugs bei `hz` in dB: Trennung bei 250 und 2500 Hz mit 24 dB je Oktave, dahinter der Filter. */
export function klangDb({tief, mitte, hoch, filter}, hz, art = 'sweep') {
  const g = w => 10 ** (bandDb(w) / 20), a = (hz / 250) ** 4, b = (hz / 2500) ** 4;
  let v = (g(tief) + a * (g(mitte) + b * g(hoch)) / (1 + b)) / (1 + a);
  const f = filterLage(filter, art);
  if (f.art !== 'aus') {
    const x = (hz / f.hz) ** 2, nenner = Math.sqrt(1 + x * x);
    v *= f.art === 'lp' ? 1 / nenner : f.art === 'hp' ? x / nenner : Math.sqrt(2 * x) / nenner;
  }
  return 20 * Math.log10(v + 1e-9);
}
/** Die Kurve des Klangzugs in einem Feld von 100 × 100: 30 Hz bis 18 kHz, in der Mitte 0 dB, oben +6, unten −24 dB. Die
 * Bänder liegen damit an ihren wirklichen Trennstellen (33 % und 69 % der Breite). */
const KURVE_HZ = Object.freeze(Array.from({length: 25}, (_, i) => 30 * 600 ** (i / 24)));
export const klangHoehe = db => 50 - (db >= 0 ? Math.min(1, db / 6) * 42 : Math.max(-1, db / 24) * 44);
export const klangKurve = (werte, art = 'sweep') => KURVE_HZ.map((hz, i) => [Math.round(i * 1000 / 24) / 10, Math.round(klangHoehe(klangDb(werte, hz, art)) * 10) / 10]);

// ── Lesen ───────────────────────────────────────────────────────────────────

const deckVon = (projekt, besitzer) => projekt?.decks?.find(d => d?.address === String(besitzer).toLowerCase().charCodeAt(0) - 97) ?? null;
const istGlobal = besitzer => !besitzer || besitzer === 'global';
export { bpmVon, zustandVon };
/** Der Mix eines Sequenzers; er steht in dessen Zustand. */
export const mixVon = (projekt, besitzer = 'global') => zustandVon(projekt, besitzer)?.mix ?? {};
/**
 * Eine Spur unter dem Namen, den das Rack zeigt: ihr eigener, sonst der ihres Klangs; steht sie allein in ihrem Gerät, heißt sie
 * wie das Gerät (`geraet`). Im Dokument heißt eine unbenannte Spur „global 1“, die eines Geräts wie ihre Rolle, und dabei bleibt
 * es: `rohName` trägt diesen Namen, denn nach ihm entscheidet die Engine.
 */
const benannt = new WeakMap();
function wieImRack(projekt, spur, geraet = null) {
  const da = benannt.get(spur); if (da?.geraet === geraet) return da.s;
  const sampleName = sampleNameVon(projekt, spur), name = geraet ?? seqSchrittName({...spur, sampleName});
  const s = name === spur.name && !sampleName ? spur : {...spur, name, sampleName, rohName: spur.name};
  benannt.set(spur, {geraet, s}); return s;
}
/** Die Spuren eines Sequenzers in Rackreihenfolge, mit den Namen des Racks. */
export function spurenVon(projekt, besitzer = 'global') {
  const ids = istGlobal(besitzer) ? projekt?.globalSequencer?.trackIds : deckVon(projekt, besitzer)?.trackIds;
  const nach = new Map((projekt?.tracks ?? []).map(t => [t.id, t])), spuren = (ids ?? []).map(id => nach.get(id)).filter(t => t?.content?.kind === 'instrument');
  // Allein ist eine Spur wie in `rackReihen`: Ihr Gerät hat hier keine zweite.
  const geraete = spurGeraete(geraeteListe(projekt, istGlobal(besitzer) ? 'global' : `deck:${besitzer}`)), zahl = new Map();
  for (const t of spuren) { const g = geraete.get(t.id)?.geraet.id; if (g) zahl.set(g, (zahl.get(g) ?? 0) + 1); }
  return spuren.map(t => { const g = geraete.get(t.id)?.geraet; return wieImRack(projekt, t, g && zahl.get(g.id) === 1 ? g.name : null); });
}

/** Der Wert eines Tafelreglers, wie die Engine ihn auflöst: Dokument, sonst Summenpreset, sonst Vorgabe; der Rückweg des
 * Pumpens folgt ohne eigenen Wert dem Tempo (0,45 Schläge). */
export function reglerWert(projekt, besitzer, kennung) {
  const mix = mixVon(projekt, besitzer);
  if (kennung === 'duckReturnDb') return mix.duckReturnDb ?? 0;
  const eigen = mix.regler?.[kennung];
  if (Number.isFinite(eigen)) return eigen;
  if (istSummenregler(kennung)) return SUMME_PRESETS[mix.summe?.preset]?.[kennung] ?? REGLER[kennung]?.vorgabe ?? 0;
  if (kennung === 'duck.releaseMs') return Math.max(10, Math.min(1000, 0.45 * 60000 / bpmVon(projekt, besitzer)));
  return REGLER[kennung]?.vorgabe ?? 0;
}

/** Wo die zwei Regale der Klangneigung ansetzen (`dsp/summenkette.rs`). Der Mixer stellt sie nicht; ein Preset und das Projekt
 * können sie versetzen. */
export function neigungsEcken(projekt, besitzer) {
  const mix = mixVon(projekt, besitzer), hart = mix.summe?.preset === 'hart';
  return {tiefHz: mix.regler?.['tilt.lowHz'] ?? (hart ? 80 : 90), hochHz: mix.regler?.['tilt.highHz'] ?? (hart ? 8000 : 9000)};
}
/** Ein Regal der Summe bei `hz` in dB: dieselben Formeln wie `regal` in `summenkette.rs`, Steilheit 1, bei 48 kHz. */
function regalDb(hz, ecke, db, hoch) {
  const a = 10 ** (db / 40), w = 2 * Math.PI * ecke / 48000, cs = Math.cos(w), k = Math.sqrt(a) * Math.sin(w) * Math.SQRT2, v = hoch ? -1 : 1, x = 2 * Math.PI * hz / 48000;
  const betrag = (n0, n1, n2) => Math.hypot(n0 + n1 * Math.cos(x) + n2 * Math.cos(2 * x), n1 * Math.sin(x) + n2 * Math.sin(2 * x));
  return 20 * Math.log10(a * betrag(a + 1 - v * (a - 1) * cs + k, 2 * v * (a - 1 - v * (a + 1) * cs), a + 1 - v * (a - 1) * cs - k)
    / betrag(a + 1 + v * (a - 1) * cs + k, -2 * v * (a - 1 + v * (a + 1) * cs), a + 1 + v * (a - 1) * cs - k));
}
/** Die Klangneigung der Summe bei `hz` in dB: beide Regale zusammen. */
export const neigungDb = (hz, {tief, hoch, tiefHz = 90, hochHz = 9000}) => regalDb(hz, tiefHz, tief, false) + regalDb(hz, hochHz, hoch, true);

/** Die eine Zahl am Regler „Breite“ aus den zwei Werten im Dokument: Über 100 % ist es die Weite. */
export const breiteZahl = m => m?.weite > 0 ? 1 + m.weite : m?.breite ?? 1;
/** Und die zwei selbst, wie sie am Draht heißen: Sie sendet, wer den Klang stellt und keinen Regler zeigt. */
export const breitePaar = m => ({breite: m?.breite ?? 1, weite: m?.weite ?? 0});
/** Alles, was die Seite an einer Spur zeigt; `breite` ist die Zahl am Regler, `weite` die im Dokument. */
export function spurwerte(projekt, besitzer, spur) {
  const m = mixVon(projekt, besitzer).spuren?.[spur.id] ?? {}, k = spur.channel ?? {};
  return {pegelDb: m.pegelDb ?? 0, pan: k.pan ?? 0, breite: breiteZahl(m), weite: m.weite ?? 0, raum: m.raum ?? 0, delay: m.delay ?? 0,
    glanz: m.glanz ?? 0, duckDb: m.duckDb ?? 0, duckLaenge: m.duckLaenge ?? 1, stumm: k.mute === true, solo: k.solo === true, fuehrt: m.fuehrt === true};
}

// ── Clubfilter: wer stehen bleibt

const klangName = spur => spur.content?.instrument?.name ?? '';
/** Ohne eigene Wahl ist es die Kick: was so klingt, so heißt oder mit seinem Anschlag das Pumpen auslöst — dieselbe Regel
 * wie `laeuft_vorbei` in `projekt/seqmix.rs`. Die Engine liest den Namen im Dokument, also zählt er auch hier. */
const vonAlleinVorbei = (mix, spur) => ['kick', 'drumkick', 'vcokick'].includes(klangName(spur)) || /kick/i.test(spur.rohName ?? spur.name ?? '') || mix.duckQuelle === spur.id;
/** Ob eine Spur am Clubfilter vorbeiläuft. */
export function laeuftVorbei(projekt, besitzer, spur) {
  const mix = mixVon(projekt, besitzer), eigen = mix.spuren?.[spur.id]?.vorbei;
  return typeof eigen === 'boolean' ? eigen : vonAlleinVorbei(mix, spur);
}
/** Die Klanggruppe einer Spur: die Familie ihres Geräts, sonst die ihres Klangs. */
export function klangGruppe(spur) {
  const familie = familieVon(spur), klang = klangName(spur);
  if (familie) return familie === 'acid' ? 'bass' : familie;
  if (/^(kick|snare|hihat|clap|tom|rim|cowbell|metalhat|noise)$/.test(klang)) return 'trommeln';
  return /^(epiano|pad|lead|pluck)$/.test(klang) ? 'synth' : null;
}
/** Was man meistens will, als eine Taste. Das Grollen gehört zur Trommel und zum Bass. */
export const VORBEI_REZEPTE = Object.freeze([
  Object.freeze({name: 'Kick', nimmt: () => false}),
  Object.freeze({name: 'Kick und Bass', nimmt: s => klangGruppe(s) === 'bass' || klangName(s) === 'kickrumble'}),
  Object.freeze({name: 'Schlagzeug', nimmt: s => klangGruppe(s) === 'trommeln'}),
  Object.freeze({name: 'nichts', nimmt: null})]);
/** Die Spuren, die gerade stehen bleiben, und die, die ein Rezept stehen lässt. */
export const vorbeiJetzt = (projekt, besitzer) => new Set(spurenVon(projekt, besitzer).filter(s => laeuftVorbei(projekt, besitzer, s)).map(s => s.id));
export function vorbeiMenge(projekt, besitzer, {nimmt}) {
  const mix = mixVon(projekt, besitzer);
  return new Set(nimmt ? spurenVon(projekt, besitzer).filter(s => vonAlleinVorbei(mix, s) || nimmt(s)).map(s => s.id) : []);
}
/** Der Weg zu einer Menge: was ins Dokument kommt (`null`: wieder von allein) und was sich live ändert. */
export function vorbeiWerte(projekt, besitzer, menge) {
  const mix = mixVon(projekt, besitzer), dokument = new Map(), live = new Map();
  for (const s of spurenVon(projekt, besitzer)) {
    const soll = menge.has(s.id), neu = soll === vonAlleinVorbei(mix, s) ? null : soll;
    if ((mix.spuren?.[s.id]?.vorbei ?? null) !== neu) dokument.set(s.id, neu);
    if (laeuftVorbei(projekt, besitzer, s) !== soll) live.set(s.id, soll ? 1 : 0);
  }
  return {dokument, live};
}
/** Das Rezept, das gerade gilt, oder `null`. */
export function vorbeiRezept(projekt, besitzer) {
  const da = vorbeiJetzt(projekt, besitzer), gleich = r => { const m = vorbeiMenge(projekt, besitzer, r); return m.size === da.size && [...m].every(id => da.has(id)); };
  return (da.size ? VORBEI_REZEPTE.find(gleich) : VORBEI_REZEPTE.at(-1)) ?? null;
}
const GRUPPEN_NAME = {trommeln: 'Schlagzeug', bass: 'Bass', synth: 'Synths', stimme: 'Stimmen', instrument: 'Instrumente', uebergang: 'Übergänge'};
/** Alle Spuren in Gruppen: je Gerät mit mehreren Spuren eine, die übrigen nach ihrem Klang. */
export function vorbeiGruppen(projekt, besitzer) {
  const nach = new Map(spurenVon(projekt, besitzer).map(s => [s.id, s])), geraete = [], freie = new Map([...Object.keys(GRUPPEN_NAME), null].map(k => [k, []]));
  for (const z of zuegeVon(projekt, besitzer)) {
    if (z.spuren.length > 1) geraete.push({name: z.name, spuren: z.spuren.map(s => ({id: s.id, name: s.name, spur: nach.get(s.id)}))});
    else { const spur = nach.get(z.spuren[0].id); freie.get(klangGruppe(spur)).push({id: spur.id, name: z.name, spur}); }
  }
  return [...geraete, ...[...freie].filter(([, s]) => s.length).map(([k, spuren]) => ({name: GRUPPEN_NAME[k] ?? 'Weitere', spuren}))];
}

/** Die Züge der Seite: je Gerät einer (mit seinen Spuren), je Spur ohne Gerät einer; Reihenfolge wie das Rack.
 * `nr` ist die Stimmennummer ab 0 — der Platz in `seqPegel.stimmen`. */
export function zuegeVon(projekt, besitzer = 'global') {
  const spuren = spurenVon(projekt, besitzer);
  const zuordnung = spurGeraete(geraeteListe(projekt, istGlobal(besitzer) ? 'global' : `deck:${besitzer}`));
  const zuege = [], nachGeraet = new Map();
  spuren.forEach((spur, nr) => {
    const teil = zuordnung.get(spur.id), eintrag = {id: spur.id, name: spur.name, nr, rolle: teil?.rolle ?? null};
    if (!teil) { zuege.push({id: spur.id, art: 'spur', geraet: null, name: spur.name, spuren: [eintrag]}); return; }
    let zug = nachGeraet.get(teil.geraet.id);
    if (!zug) {
      zug = {id: teil.geraet.id, art: 'geraet', geraet: teil.geraet, name: teil.geraet.name, spuren: []};
      nachGeraet.set(teil.geraet.id, zug); zuege.push(zug);
    }
    zug.spuren.push(eintrag);
  });
  return zuege;
}

/**
 * Wie das Studio jede Spur außerhalb des Racks nennt, je Kennung: ihr Name, bei einem Gerät dessen Name, und hat es mehrere
 * Spuren, dahinter die der Spur.
 */
export const spurNamen = (projekt, besitzer = 'global') => new Map(zuegeVon(projekt, besitzer)
  .flatMap(z => z.spuren.map(s => [s.id, z.art === 'spur' || z.spuren.length === 1 ? z.name : `${z.name} · ${s.name}`])));

/** Wohin die Reihe rollt, damit ein Zug ganz zu sehen ist: `links` ist die Rollstelle, `breite` das Fenster, `druck` die
 * gedruckte Spalte, die links stehen bleibt; der Zug liegt bei `x` und ist `b` breit. Sein Nachbar kommt mit ins Bild. `null`:
 * Er steht schon ganz da. */
export function rollZiel({links, breite, druck, x, b}) {
  if (x >= links + druck && x + b <= links + breite) return null;
  return Math.max(0, x < links + druck ? x - druck - b : x + 2 * b - breite);
}

// ── Rechnen ─────────────────────────────────────────────────────────────────

const runde = (wert, stellen = 4) => { const f = 10 ** stellen, w = Math.round(wert * f) / f; return w === 0 ? 0 : w; };
const klemme = (w, min, max) => Math.max(min, Math.min(max, w));

/** Was der Zug eines Geräts für einen Wert zeigt: den größten seiner Spuren, beim Pan die Mitte. */
export function anzeigeWert(art, werte) {
  if (!werte.length) return SPUR_VORGABE[art];
  if (art === 'pan') return runde(werte.reduce((a, b) => a + b, 0) / werte.length);
  return Math.max(...werte);
}

/** Ein Griff am Zug: die neuen Werte je Spur aus den alten (`alt`: Liste von `[spurId, wert]`) und dem gezeigten Ziel.
 * Die Verhältnisse im Gerät bleiben: Sends und Pumpen im Verhältnis, Pegel und Pan im Abstand; Breite und Pumplänge gelten
 * allen. */
export function griffWerte(art, alt, ziel) {
  const r = SPUR_REGLER[art], w = klemme(ziel, r.min, r.max), zeigt = anzeigeWert(art, alt.map(([, x]) => x));
  const stellen = art === 'pegelDb' || art === 'duckDb' ? 2 : 4;
  return new Map(alt.map(([id, x]) => {
    if (alt.length === 1 || art === 'breite' || art === 'duckLaenge') return [id, runde(w, stellen)];
    if (art === 'pegelDb' || art === 'pan') return [id, runde(klemme(x + w - zeigt, r.min, r.max), stellen)];
    return [id, runde(zeigt > 0 ? klemme(x * w / zeigt, r.min, r.max) : w, stellen)];
  }));
}

/** Ob eine Spur unter Stumm und Solo klingt (wie `projekt/seqmix.rs`: Solo zählt über alle eingeschalteten Spuren). */
export function tore(projekt, besitzer = 'global') {
  const spuren = spurenVon(projekt, besitzer), solo = spuren.some(t => t.enabled !== false && t.channel?.solo === true);
  return new Map(spuren.map(t => [t.id, t.channel?.mute !== true && (!solo || t.channel?.solo === true)]));
}

/**
 * Was ein Zug über Stumm oder Solo trifft: die Spuren aller Züge vom ersten bis zu dem unter dem Zeiger, jede einmal
 * (ein aufgeklapptes Gerät steht neben seinen eigenen Spuren), und das Wort für den Verlauf.
 */
export function wischWahl(zuege, start, jetzt) {
  const von = Math.min(start, jetzt), bis = Math.max(start, jetzt), teil = zuege.slice(von, bis + 1), ids = [...new Set(teil.flatMap(z => z.spuren.map(s => s.id)))];
  return {von, bis, ids, name: teil.length > 1 ? `${ids.length} Spuren` : teil[0]?.name ?? ''};
}

// ── Draht ───────────────────────────────────────────────────────────────────

/** Je Adresse und gleichem Wert ein Befehl `seqMixRegler`; die weiteren Stimmen stehen in `stimmen`. */
function maskenbefehle(projekt, regler, werte) {
  const befehle = new Map();
  for (const [spur, wert] of werte) {
    const a = adresseVonSpur(projekt, spur);
    if (!a) continue;
    const schluessel = `${a.seqDeck ?? ''}|${wert}`, stimme = stimmwahl(a.stimme), da = befehle.get(schluessel);
    if (da) (da.stimmen ??= []).push(stimme);
    else befehle.set(schluessel, {type: 'seqMixRegler', id: neueId(), regler, wert, stimme, seqDeck: a.seqDeck});
  }
  return [...befehle.values()];
}
/** Die Live-Befehle eines Griffs an einem Zug. Auf drei Stellen gerundet: gleiche Werte bleiben ein Befehl. */
export const griffBefehle = (projekt, art, werte) => maskenbefehle(projekt, LIVE_KENNUNG[art],
  new Map([...werte].map(([id, w]) => [id, runde(w, 3)])));
/** Die Live-Befehle eines Griffs am Klangzug: je Spur einer, denn EQ und Filter kennen keine Stimmenliste. */
export function klangBefehle(projekt, feld, werte) {
  const nach = new Map((projekt?.tracks ?? []).map(t => [t.id, t])), befehle = [];
  for (const [id, wert] of werte) {
    const a = adresseVonSpur(projekt, id); if (!a) continue;
    const grund = {id: neueId(), stimme: stimmwahl(a.stimme), seqDeck: a.seqDeck ?? null};
    befehle.push(feld === 'filter' ? {type: 'seqVoiceFilter', ...grund, stellung: wert, guete: klemme(nach.get(id)?.channel?.filter?.resonance ?? Math.SQRT1_2, 0.5, 4)}
      : {type: 'seqVoiceEq', ...grund, band: BAND_DRAHT[feld], wert, isolator: true});
  }
  return befehle;
}
/** Die Live-Befehle, die Stumm und Solo hörbar machen: nur Spuren, deren Tor sich ändert. */
export function torBefehle(projekt, vorher, nachher) {
  return maskenbefehle(projekt, 'spur.tor', new Map([...nachher].filter(([id, auf]) => vorher.get(id) !== auf).map(([id, auf]) => [id, auf ? 1 : 0])));
}
const draht = besitzer => istGlobal(besitzer) ? null : String(besitzer).toLowerCase();
/** Ein Tafelregler live. `duckReturnDb` ist am Draht `duck.depthDb` ohne Stimme. */
export const reglerBefehl = (besitzer, kennung, wert) => ({type: 'seqMixRegler', id: neueId(),
  regler: kennung === 'duckReturnDb' ? 'duck.depthDb' : kennung, wert, seqDeck: draht(besitzer)});
/**
 * Der Clubfilter geht auf der nächsten Eins an diesen Ort: Die Engine zählt den Takt auf den Frame genau. Ein weiterer
 * Befehl für die Stellung hebt das Warten auf.
 */
export const filterZurEins = (besitzer, wert = 0) => ({...reglerBefehl(besitzer, 'clubfilter.position', wert), start: 'takt'});
export const pegelFrage = besitzer => ({type: 'seqPegel', id: neueId(), seqDeck: draht(besitzer)});

// ── Die Tat ─────────────────────────────────────────────────────────────────

const kopf = (besitzer, name) => ({tat: 'seqMix', ...(istGlobal(besitzer) ? {} : {seqDeck: draht(besitzer)}), ...(name ? {name} : {})});
/** Spurwerte (`Map spurId → wert`) als Rumpf der Tat. */
export const spurRumpf = (besitzer, name, art, werte) => ({...kopf(besitzer, name),
  spuren: Object.fromEntries([...werte].map(([id, w]) => [id, {[art]: w}]))});
/**
 * Ein Rumpf aus Tafelreglern, `duckReturnDb`, Schlüsselspur oder Summe. `fahrtenAus`: Bahnen, die mit dem Wert der Hand
 * ausgehen.
 */
export function mixRumpf(besitzer, felder) {
  const {duckReturnDb, ...regler} = felder.regler ?? {};
  const rumpf = {...kopf(besitzer, felder.name)};
  if (Object.keys(regler).length) rumpf.regler = regler;
  if (duckReturnDb !== undefined) rumpf.duckReturnDb = duckReturnDb;
  if ('duckQuelle' in felder) rumpf.duckQuelle = felder.duckQuelle;
  if (felder.summe) rumpf.summe = felder.summe;
  if (felder.fahrtenAus?.length) rumpf.fahrtenAus = [...new Set(felder.fahrtenAus)];
  return rumpf;
}

const MIX_LEER = Object.freeze({duckReturnDb: 0, summe: {aktiv: false}});
const istLeer = m => !Object.keys(m.regler ?? {}).length && !Object.keys(m.spuren ?? {}).length && !m.duckQuelle
  && !m.duckReturnDb && !m.summe?.aktiv && !m.summe?.preset && !(m.summe?.fassung > 1);

/** Ersetzt den Mix im Dokument; ein leerer Mix steht nicht darin (wie in der Engine). */
function mitMix(projekt, besitzer, mix) {
  const setze = z => { const {mix: _alt, ...rest} = z; return istLeer(mix) ? rest : {...rest, mix}; };
  if (istGlobal(besitzer)) return {...projekt, globalSequencer: {...projekt.globalSequencer, state: setze(projekt.globalSequencer.state)}};
  const d = deckVon(projekt, besitzer);
  return {...projekt, decks: projekt.decks.map(x => x === d ? {...x, sequencer: setze(x.sequencer)} : x)};
}

/** Die Rechnung der Tat auf dem Dokument, wie `projekt/seqmix/tat.rs` sie macht. */
export function mixAnwenden(projekt, rumpf) {
  const besitzer = rumpf.seqDeck ?? 'global';
  if (!zustandVon(projekt, besitzer)) return null;
  const mix = {...MIX_LEER, ...mixVon(projekt, besitzer)};
  let tracks = projekt.tracks;
  if (rumpf.spuren) {
    const spuren = {...(mix.spuren ?? {})}, kanal = new Map();
    for (const [id, werte] of Object.entries(rumpf.spuren)) {
      const zug = {raum: 0, delay: 0, duckDb: 0, ...(spuren[id] ?? {})}, k = {};
      for (const [feld, w] of Object.entries(werte)) {
        if (feld === 'pan') k.pan = w; else if (feld === 'stumm') k.mute = w; else if (feld === 'solo') k.solo = w; else zug[feld] = w;
      }
      if (zug.glanz === 0) delete zug.glanz;
      if (zug.breite === 1) delete zug.breite;
      if (zug.weite === 0) delete zug.weite;
      if (zug.duckLaenge === 1) delete zug.duckLaenge;
      if (zug.pegelDb === 0) delete zug.pegelDb;
      if (!zug.fuehrt) delete zug.fuehrt;
      if (zug.vorbei === null) delete zug.vorbei;
      if (!zug.raum && !zug.delay && !zug.duckDb && !zug.fuehrt && ['glanz', 'breite', 'weite', 'pegelDb', 'duckLaenge', 'vorbei'].every(f => zug[f] === undefined)) delete spuren[id];
      else spuren[id] = zug;
      if (Object.keys(k).length) kanal.set(id, k);
    }
    if (Object.keys(spuren).length) mix.spuren = spuren; else delete mix.spuren;
    if (kanal.size) tracks = tracks.map(t => kanal.has(t.id) ? {...t, channel: {...t.channel, ...kanal.get(t.id)}} : t);
  }
  let regler = {...(mix.regler ?? {})};
  if (rumpf.summe) {
    mix.summe = {...mix.summe, ...rumpf.summe};
    if ('preset' in rumpf.summe) {
      if (rumpf.summe.preset === null) delete mix.summe.preset;
      regler = Object.fromEntries(Object.entries(regler).filter(([k]) => !istSummenregler(k)));
    }
    if (mix.summe.fassung === 1) delete mix.summe.fassung;
  }
  for (const [k, w] of Object.entries(rumpf.regler ?? {})) if (w === null) delete regler[k]; else regler[k] = w;
  if (Object.keys(regler).length) mix.regler = regler; else delete mix.regler;
  if ('duckQuelle' in rumpf) { if (rumpf.duckQuelle === null) delete mix.duckQuelle; else mix.duckQuelle = rumpf.duckQuelle; }
  if (rumpf.duckReturnDb !== undefined) mix.duckReturnDb = rumpf.duckReturnDb;
  return mitMix(tracks === projekt.tracks ? projekt : {...projekt, tracks}, besitzer, mix);
}

/** Die Vorwegnahme für den Schreibweg: vor der Quittung die eigene Rechnung, danach genau das, was die Engine
 * geschrieben hat (`mix` und `kanal` der Antwort) — ohne das Projekt neu zu lesen. */
export function mixLokal(rumpf) {
  const aus = bahnenAusLokal(rumpf.fahrtenAus);
  const lokal = (stand, daten) => {
    const projekt = aus(stand);
    if (!daten) return mixAnwenden(projekt, rumpf) ?? projekt;
    if (!daten.mix || typeof daten.mix !== 'object') return null;
    const kanal = daten.kanal ?? {};
    const tracks = Object.keys(kanal).length ? projekt.tracks.map(t => kanal[t.id]
      ? {...t, channel: {...t.channel, pan: kanal[t.id].pan, mute: kanal[t.id].stumm, solo: kanal[t.id].solo}} : t) : projekt.tracks;
    return zustandVon(projekt, rumpf.seqDeck ?? 'global')
      ? mitMix(tracks === projekt.tracks ? projekt : {...projekt, tracks}, rumpf.seqDeck ?? 'global', daten.mix) : null;
  };
  lokal.ausAntwort = true;
  return lokal;
}

/** Ob die Tat überhaupt etwas ändert: Die Engine sagt sonst „Am Mix ändert sich dadurch nichts.“ */
export function aendertMix(projekt, rumpf) {
  const neu = mixAnwenden(projekt, rumpf);
  if (!neu) return false;
  const besitzer = rumpf.seqDeck ?? 'global';
  if (neu.tracks !== projekt.tracks) {
    for (const [i, t] of neu.tracks.entries()) {
      const a = projekt.tracks[i].channel ?? {}, b = t.channel ?? {};
      if ((a.pan ?? 0) !== (b.pan ?? 0) || (a.mute === true) !== (b.mute === true) || (a.solo === true) !== (b.solo === true)) return true;
    }
  }
  return stabil({...MIX_LEER, ...mixVon(neu, besitzer)}) !== stabil({...MIX_LEER, ...mixVon(projekt, besitzer)});
}
/** JSON mit sortierten Schlüsseln: Die Reihenfolge der Felder ist kein Unterschied. */
const stabil = w => JSON.stringify(w, (_k, v) => v && typeof v === 'object' && !Array.isArray(v)
  ? Object.fromEntries(Object.entries(v).sort(([a], [b]) => a < b ? -1 : 1)) : v);

// ── Bilder: die Kurven hinter den Anzeigen ───────────────────────────────────────

/** Pegel linear → Anteil der Leiste 0…1: 0 dB bei 5/6, Boden bei −54 dB (dieselbe Teilung wie die Faderskala). */
export function pegelAnteil(linear) {
  if (!(linear > 0)) return 0;
  return faderAnteil(20 * Math.log10(linear));
}
/** Der Rückfall jeder Pegelanzeige: hinauf sofort, hinab in der Zeit der Engine (140 ms). So fällt sie zwischen zwei Antworten
 * weiter, statt in Stufen zu stehen. `dt` in Sekunden. */
export const pegelFall = (alt, neu, dt) => neu >= alt ? neu : Math.max(neu, alt * Math.exp(-dt / 0.14));
/** Faderweg: 0…1 mit mehr Weg um 0 dB (−60 dB unten, 0 dB bei 0,78, +6 dB oben), Umkehrung in `faderDb`. */
const FADER = Object.freeze([[-60, 0], [-40, 0.14], [-24, 0.34], [-12, 0.54], [-6, 0.66], [0, 0.8], [6, 1]]);
export function faderAnteil(db) {
  if (db <= FADER[0][0]) return 0;
  for (let i = 1; i < FADER.length; i++) {
    const [d0, a0] = FADER[i - 1], [d1, a1] = FADER[i];
    if (db <= d1) return a0 + (a1 - a0) * (db - d0) / (d1 - d0);
  }
  return 1;
}
export function faderDb(anteil) {
  const a = klemme(anteil, 0, 1);
  for (let i = 1; i < FADER.length; i++) {
    const [d0, a0] = FADER[i - 1], [d1, a1] = FADER[i];
    if (a <= a1) return d0 + (d1 - d0) * (a - a0) / (a1 - a0);
  }
  return 6;
}
/** Wie weit die Pumpkurve `ms` nach dem Auslöser zu ist: 0 offen, 1 ganz unten. Dieselbe Rechnung wie `dsp/ducker.rs`: ein
 * Kosinusbogen hinein, Halten, ein gekrümmter Rückweg (die 1,5 ms Glättung dahinter sieht man im Bild nicht). */
export function pumpHoehe({attackMs, holdMs, releaseMs, curve}, ms) {
  if (ms < attackMs) return 0.5 - 0.5 * Math.cos(Math.PI * klemme(ms / attackMs, 0, 1));
  const t = klemme((ms - attackMs - holdMs) / releaseMs, 0, 1), k = 6 * klemme(curve, -1, 1);
  return 1 - (Math.abs(k) < 1e-3 ? t : (1 - Math.exp(-k * t)) / (1 - Math.exp(-k)));
}
/** Wie lange ein Schlag im gezeigten Muster dieses Sequenzers dauert. */
export const schlagMsVon = (projekt, besitzer) => 60000 / bpmVon(projekt, besitzer);
/** Die Kurve einer Spur mit eigener Pumplänge: Halten und Loslassen mal `laenge`, zusammen höchstens vier Schläge. */
export function pumpForm(kurve, laenge, schlagMs) {
  const z = Math.min(laenge, 4 * schlagMs / (kurve.holdMs + kurve.releaseMs));
  return laenge === 1 ? kurve : {...kurve, holdMs: kurve.holdMs * z, releaseMs: kurve.releaseMs * z};
}
/** Ein Zug im Bild des Pumpens: Das Ende der Kurve folgt der Hand waagerecht (Länge), ihr Boden senkrecht (Tiefe). `mass` ist die
 * gezeichnete Fläche in Pixeln, ein Schlag breit und 30 dB hoch. Bei 1 rastet die Länge ein, außer mit `frei`. */
export function pumpZug({laenge, tiefe}, dx, dy, {breite, hoehe}, kurve, schlagMs, frei = false) {
  const l = laenge + dx / breite * schlagMs / (kurve.holdMs + kurve.releaseMs), {duckLaenge: rl, duckDb: rt} = SPUR_REGLER;
  return {laenge: runde(klemme(!frei && Math.abs(l - 1) < 0.05 ? 1 : l, rl.min, rl.max), 2), tiefe: runde(klemme(tiefe + dy / hoehe * 30, rt.min, rt.max), 1)};
}
/** Wie tief ein Schlag der Stärke `staerke` (1…127, ab 100 voll) das Pumpen zieht, wenn es dem Anschlag folgt. */
export const pumpGipfel = (anschlag, staerke) => { const v = Math.min(1, staerke / 100); return 1 - anschlag * (1 - v * Math.sqrt(v)); };
/** Das erste Pumpen eines Stücks folgt dem Anschlag: Ein leiser Geisterkick zieht dann nicht alles weg. Ein Stück, in dem schon
 * etwas daran gestellt ist, behält seinen Klang (`null`). */
export function anschlagNeu(mix) {
  const gestellt = mix.duckQuelle || mix.duckReturnDb || Object.keys(mix.regler ?? {}).some(k => k.startsWith('duck.'))
    || Object.values(mix.spuren ?? {}).some(s => s?.duckDb > 0);
  return gestellt ? null : {'duck.velocity': 1};
}
/** Der Gewinn bei einer Kurvenhöhe: Er fällt gerade mit der Höhe, nicht das Dezibel. Für Pumpen und Weichen dasselbe. */
const absenkung = (tiefeDb, hoehe) => 1 - (1 - 10 ** (-tiefeDb / 20)) * klemme(hoehe, 0, 1);
/** Eine gemessene Kurvenhöhe als Absenkung in dB (0 offen, positiv nach unten). Ohne Tiefe senkt nichts. */
export const absenkungDb = (tiefeDb, hoehe) => tiefeDb > 0 ? -20 * Math.log10(absenkung(tiefeDb, hoehe)) : 0;
/** Die Pumpkurve über einen Schlag: Verstärkung 0…1 (1 offen) an der Stelle `ms` nach dem Auslöser, bei `tiefeDb`. */
export const pumpKurve = (kurve, tiefeDb, ms, gipfel = 1) => absenkung(tiefeDb, gipfel * pumpHoehe(kurve, ms));
/** Ein Rückweg beim Weichen: Verstärkung 0…1 an der Stelle `ms` einer Phrase, die bei null beginnt und `dauerMs` klingt —
 * dieselbe Rechnung wie `dsp/weichen.rs` (Einpol, neunzig Prozent des Wegs in der gestellten Zeit). */
export function weichKurve({anstiegMs, rueckkehrMs}, tiefeDb, dauerMs, ms) {
  const an = t => 1 - 10 ** (-t / anstiegMs), h = ms <= 0 ? 0 : ms < dauerMs ? an(ms) : an(dauerMs) * 10 ** (-(ms - dauerMs) / rueckkehrMs);
  return absenkung(tiefeDb, h);
}
/** Die Echos eines Anschlags im Takt: `[{beat, staerke, seite}]`, Seite −1 links, 1 rechts, 0 Mitte. */
export function echoPunkte({timeBeats, feedback, mode}, beats = 4) {
  const punkte = [];
  for (let n = 1, s = 1; n * timeBeats <= beats + 1e-6 && s > 0.02 && punkte.length < 64; n++, s *= feedback) {
    punkte.push({beat: n * timeBeats, staerke: s, seite: mode >= 0.5 ? (n % 2 ? -1 : 1) : 0});
  }
  return punkte;
}

/** Ein Wert als Text für die große Anzeige der Seite: „−3,0 dB“, „37 %“, „L 20“, „Mitte“, „1/8 P“. */
export function wertText(regler, wert, formatiere) {
  if (regler.id === 'pan') {
    const n = Math.round(Math.abs(wert) * 100);
    return n === 0 ? 'Mitte' : `${wert < 0 ? 'L' : 'R'} ${n}`;
  }
  if (regler.alsProzent) return `${Math.round(wert * 100)} %`;
  if (regler.einheit === 'dB' && wert <= -60) return 'still';
  return formatiere(regler, wert);
}

// ── Eine Zahl tippen

/** Ein Regler des Zugs als Zahl mit Einheit; `liesSpur` liest dieselbe Schreibweise zurück. */
export const spurText = (art, w, filterart = 'sweep') => art in KLANG_REGLER
  ? `${klangText(art, w, filterart)}${art === 'filter' ? '' : '\u00a0dB'}` : wertText(SPUR_REGLER[art], w, katalogText);
const BAND_DB = Object.freeze({einheit: 'dB', min: -60, max: 6, vorgabe: 0, kurve: 'lin', stufen: null, fein: 0.1});
const ECKE_HZ = Object.freeze({name: 'Filter', einheit: 'Hz', min: 20, max: 20000, vorgabe: 1000, kurve: 'log', stufen: null, fein: 1});
const gelesen = (wert, satz = null) => ({ok: true, wert, satz});
/** Eine getippte Zahl für einen Regler des Zugs, Antwort wie `liesEingabe`. `jetzt` ist seine Stellung: Eine Frequenz bleibt auf
 * der Seite des Filters, auf der er steht, und meint aus der Mitte heraus den Tiefpass. */
export function liesSpur(art, text, filterart = 'sweep', jetzt = 0) {
  const roh = String(text ?? '').trim(), stille = /^(?:still|zu|[-\u2212\u2013]?\s*\u221e)(?:\s*dB)?$/i.test(roh);
  if (art === 'pan') {
    const m = /^(l|links|r|rechts)?\s*([+\-\u2212\u2013]?)\s*(\d+(?:[.,]\d+)?)\s*%?\s*(l|links|r|rechts)?$/i.exec(roh);
    if (/^mitte$/i.test(roh)) return gelesen(0);
    if (!m) return {ok: false, satz: roh ? `„${roh}“ ist keine Lage: etwa L 20 oder R 35` : 'Kein Wert eingegeben'};
    const seite = (m[1] ?? m[4])?.toLowerCase()[0], links = seite ? seite === 'l' : !!m[2] && m[2] !== '+', n = Number(m[3].replace(',', '.'));
    return gelesen((links ? -1 : 1) * Math.min(1, n / 100), n > 100 ? `auf ${links ? 'L' : 'R'} 100 begrenzt` : null);
  }
  if (art === 'pegelDb') return stille || /^aus$/i.test(roh) ? gelesen(-60) : liesEingabe(SPUR_REGLER.pegelDb, roh);
  if (art === 'filter') {
    const ruhe = {sweep: 0, lp: 1, hp: -1}[filterart];
    if (/^aus$/i.test(roh) && ruhe !== undefined) return gelesen(ruhe);
    const r = liesEingabe(ECKE_HZ, roh);
    return r.ok ? {...r, wert: runde(filterStellung(r.wert, filterart, jetzt > 0 ? 1 : -1), 3)} : r;
  }
  if (art in KLANG_REGLER) {
    const r = stille ? gelesen(-60) : liesEingabe({...BAND_DB, name: KLANG_REGLER[art].name}, roh);
    return r.ok ? {...r, wert: r.wert <= -60 ? 0 : runde(r.wert >= 0 ? 0.5 + r.wert / 12 : 10 ** (r.wert / 40) / 2, 3)} : r;
  }
  const regler = SPUR_REGLER[art];
  if (!regler.alsProzent) return liesEingabe(regler, roh);
  const r = liesEingabe({...regler, einheit: '%', min: 0, max: regler.max * 100, vorgabe: regler.vorgabe * 100, mitte: null, fein: 1}, roh);
  return r.ok ? {...r, wert: r.wert / 100} : r;
}

/**
 * EQ und Filter stehen erst nach dem Klangsichern im Projekt; bis dahin gilt der Wert der Hand. Er verfällt, sobald
 * das Projekt etwas anderes trägt als beim Griff (gesichert, von anderer Stelle gestellt) oder im Studio kein Klang
 * mehr offen ist: Nach Strg+Z trägt das Projekt wieder den alten Wert.
 */
export function klangHandwerte(klangOffen = () => true) {
  const hand = new Map();
  return {
    merken(spur, feld, alt, neu) { const k = `${spur} ${feld}`, da = hand.get(k); hand.set(k, {alte: [...(da ? [...da.alte, da.neu] : []), alt].slice(-16), neu}); },
    /** Setzt die geltenden Handwerte in `werte` ein und gibt es zurück. */
    anwenden(spur, werte) {
      for (const feld of Object.keys(werte)) {
        const k = `${spur} ${feld}`, h = hand.get(k);
        if (!h) continue;
        if (klangOffen() && h.alte.some(x => Math.abs(x - werte[feld]) < 1e-5)) werte[feld] = h.neu; else hand.delete(k);
      }
      return werte;
    },
    leeren() { hand.clear(); },
  };
}
