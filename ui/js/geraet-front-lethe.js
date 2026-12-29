// Die Front von Lethe, dem einstimmigen Synthesizer.
//
// Der Reglerteil kommt aus `geraet-instrument.js`: neun Module mit eigenem Display, links Oszillator und Mischer, groß in der Mitte das
// Filter, rechts Filterhülle, Hüllkurve, LFO, Spiel, Schmutz und Ausgang.
import { frontAcid } from './geraet-front-acid.js';
import { baueInstrument } from './geraet-instrument.js';
import { LFO_JE_TAKT } from './geraet-modulbild.js';

/** Der Vierpol wohnt im Anzeigemodul; hier bleibt er für Test und Aufrufer erreichbar. */
export { vierpolBetrag } from './geraet-anzeige.js';

/**
 * Die Abschnitte: Abschnittsfarbe, Kopfsymbol, Bildart (`geraet-anzeige.js`), Knöpfe in Lesefolge, höchstens ein
 * Hauptknopf; `schalter` ist eine Stufe oder eine Liste, sie steht im Kopf.
 */
export const LETHE_ABSCHNITTE = Object.freeze([
  { kennung: 'oszillator', name: 'Oszillator', farbe: 'quelle', symbol: 'stimmung', bild: 'oszillator',
    schalter: ['lethe.phaseMode', 'lethe.oscillator'],
    bildText: 'Oszilloskop ab dem Anschlag: Puls mit seiner Breite, gestrichelt Oszillator 2, verdichtet vom Tonhub',
    regler: ['lethe.tuneSemitones', 'lethe.pulseWidth', 'lethe.osc2Semitones', 'lethe.pitchEnvSemitones',
      'lethe.pitchEnvSeconds'] },
  { kennung: 'mischer', name: 'Mischer', farbe: 'quelle', symbol: 'fader', bild: 'mischung', schalter: 'lethe.subMode',
    bildText: 'Wellenform der Mischung über vier Perioden',
    regler: ['lethe.sawLevel', 'lethe.pulseLevel', 'lethe.swarm', 'lethe.osc2Level', 'lethe.subLevel', 'lethe.noiseLevel'] },
  // Was den Ton schmutzig macht, in einem Feld: der Riss mit seinem Hub, die Rückführung vor das Filter, das Alter.
  { kennung: 'schmutz', name: 'Schmutz', farbe: 'quelle', symbol: 'riss', bild: 'oszillator',
    bildText: 'Eine Periode des Grundtons mit den Rissen der Folgewelle',
    regler: ['lethe.syncSemitones', 'lethe.syncEnvSemitones', 'lethe.feedback', 'lethe.age'] },
  { kennung: 'filter', name: 'Filter', farbe: 'filter', symbol: 'tiefpass', bild: 'filter', haupt: 'filter.baseHz',
    schalter: ['lethe.filterSlope', 'lethe.bassHold'], bildText: 'Filterkurve, gestrichelt auf der Spitze der Hüllkurve',
    regler: ['filter.baseHz', 'filter.resonance', 'lethe.envOctaves', 'filter.keyTrack', 'lethe.driveDb'] },
  { kennung: 'filterhuelle', name: 'Filterhülle', farbe: 'filter', symbol: 'huellkurvetiefe', bild: 'adsr',
    schalter: 'lethe.filterEnvMode', bildText: 'Hüllkurve des Filters: folgt der Lautstärke oder läuft eigen',
    regler: ['lethe.filterAttackSeconds', 'lethe.filterDecaySeconds', 'lethe.filterSustain',
      'lethe.filterReleaseSeconds'] },
  { kennung: 'huellkurve', name: 'Hüllkurve', farbe: 'zeit', symbol: 'huellkurve', bild: 'adsr',
    schalter: 'lethe.vcaMode', bildText: 'Hüllkurve: Anstieg, Abfall, Halten, Ausklang',
    regler: ['lethe.attackSeconds', 'lethe.decaySeconds', 'lethe.sustain', 'lethe.releaseSeconds'] },
  { kennung: 'lfo', name: 'LFO', farbe: 'zeit', symbol: 'sinus', bild: 'lfo', schalter: ['lethe.lfoRestart', 'lethe.lfoWave'],
    bildText: 'Schwingung des LFO; mit Nachfedern klingt sie nach jedem Anschlag aus',
    regler: ['lethe.lfoRateHz', 'lethe.lfoSync', 'lethe.lfoDamping', 'lethe.lfoPitch', 'lethe.pwmDepth', 'lethe.lfoFilter'] },
  { kennung: 'spiel', name: 'Spiel', farbe: 'dynamik', symbol: 'klaviatur', bild: 'gleiten',
    schalter: 'lethe.glideMode', bildText: 'Gleiten von einem Ton zum nächsten',
    regler: ['lethe.glideSeconds', 'lethe.accent', 'lethe.velocityAmount', 'pegelDb'] },
]);

/** Bild je Stufe (Kennung aus dem Katalog): Symbol und, wo nötig, die Oktave als Kurzwort. */
const STUFE_BILD = Object.freeze({
  oct1: ['rechteck', '−1'], oct2: ['rechteck', '−2'], pulse2: ['puls', '−2'], sine1: ['sinus', '−1'], sine0: ['sinus', '0'],
  env: ['huellkurve'], gate: ['tor'],
  triangle: ['dreieck'], square: ['rechteck'], random: ['zufall'], noise: ['rauschen'],
  off: ['sprung'], legato: ['gebunden'], always: ['gleiten'],
  // Club-Bass: Startphase der Oszillatoren und Steilheit des Filters.
  free: ['zufall'], deg0: ['sinus', '0°'], deg90: ['sinus', '90°'], deg180: ['sinus', '180°'], deg270: ['sinus', '270°'],
  // Dieselben Phasen bei jeder Note.
  note0: ['anschlag', '0°'], note90: ['anschlag', '90°'], note180: ['anschlag', '180°'], note270: ['anschlag', '270°'],
  db24: ['tiefpass', '24'], db12: ['tiefpass', '12'],
  // Filterhülle: folgt der Lautstärke oder läuft eigen.
  amp: ['fader'], own: ['huellkurvetiefe'],
  // Welle: zwei oder vier geglättete Werte je Sprung.
  roh: ['saege', 'roh'], fein: ['saege', 'fein'],
});

/** Bild je Stufe eines Reglers, wo die Kennung allein nicht reicht. */
const STUFEN_JE = Object.freeze({ 'lethe.bassHold': { aus: ['bassfaellt'], an: ['basshaelt'] },
  'lethe.lfoRestart': { free: ['schleife'], note: ['anschlag'], bar: ['takt'] } });

/** Welche Rolle jeder Regler im Bild seines Moduls spielt (`geraet-modulbild.js`). */
const BILD = Object.freeze({
  oszillator: { bild: 'oszillator', aus: null, r: { stimmung: 'lethe.tuneSemitones', breite: 'lethe.pulseWidth', start: 'lethe.phaseMode', intervall: 'lethe.osc2Semitones',
    tonhub: 'lethe.pitchEnvSemitones', tonzeit: 'lethe.pitchEnvSeconds' } },
  schmutz: { bild: 'riss', r: { abstand: 'lethe.syncSemitones', hub: 'lethe.syncEnvSemitones', rueck: 'lethe.feedback', alter: 'lethe.age' } },
  mischer: { bild: 'quellen', r: { quellen: [
    { id: 'lethe.sawLevel', form: 'saege' }, { id: 'lethe.pulseLevel', form: 'puls', breite: 'lethe.pulseWidth' },
    { id: 'lethe.swarm', form: 'saege', tempo: (w) => 2 ** ((6 + 20 * w('lethe.swarm')) / 1200) },
    { id: 'lethe.osc2Level', form: 'saege', tempo: (w) => 2 ** (w('lethe.osc2Semitones') / 12) },
    { id: 'lethe.subLevel', sub: 'lethe.subMode' }, { id: 'lethe.noiseLevel', form: 'rauschen' }] } },
  // Unter der Kurve ein Streifen am Takt: Ecke und Ton, wie sie sich bewegen.
  filter: { bild: 'federfilter' },
  filterhuelle: { bild: 'huelle', aus: (w) => Math.abs(w('lethe.envOctaves')) < 0.01, r: { a: 'lethe.filterAttackSeconds', d: 'lethe.filterDecaySeconds', s: 'lethe.filterSustain', r: 'lethe.filterReleaseSeconds',
    stand: 'filter', an: (w) => Math.round(w('lethe.filterEnvMode')) === 1 } },
  huellkurve: { bild: 'huelle', r: { a: 'lethe.attackSeconds', d: 'lethe.decaySeconds', s: 'lethe.sustain', r: 'lethe.releaseSeconds', tor: 'lethe.vcaMode' } },
  lfo: { bild: 'lfo', tempo: { paare: [['lethe.lfoRateHz', 'lethe.lfoSync']], je: LFO_JE_TAKT }, aus: (w) => ['lethe.lfoPitch', 'lethe.pwmDepth', 'lethe.lfoFilter'].every((id) => w(id) < 0.001), r: { rate: 'lethe.lfoRateHz', form: 'lethe.lfoWave', takt: 'lethe.lfoSync', neustart: 'lethe.lfoRestart',
    feder: 'lethe.lfoDamping', tiefen: ['lethe.lfoPitch', 'lethe.pwmDepth', 'lethe.lfoFilter'] } },
  spiel: { bild: 'spiel', r: { gleiten: 'lethe.glideSeconds', art: 'lethe.glideMode', akzent: 'lethe.accent', anschlag: 'lethe.velocityAmount' } },
});

const pulsRuht = (w, faehrt) => (w('lethe.pulseLevel') > 0 || faehrt('lethe.pulseLevel') ? '' : 'Wirkt, sobald „Puls“ im Mischer aufgedreht ist.');

/** Der Plan des Instruments (`geraet-instrument.js`): links, was klingt, groß in der Mitte das Filter, rechts, was es bewegt. */
export const LETHE_PLAN = Object.freeze({
  kennung: 'lethe', modell: 'lethe', hub: 'lethe.envOctaves',
  wand: [[['oszillator'], ['mischer']], 'filter', [['filterhuelle', 'huellkurve'], ['lfo', 'spiel', 'ausgang']]],
  haupt: ['filter.baseHz', 'filter.resonance', 'lethe.envOctaves'],
  gruppen: ['oszillator', 'mischer', 'schmutz', 'filter', 'filterhuelle', 'huellkurve', 'lfo', 'spiel']
    .map((k) => ({ ...LETHE_ABSCHNITTE.find((a) => a.kennung === k), ...BILD[k] })),
  stufeBild: STUFE_BILD,
  stufenJe: STUFEN_JE,
  // Oszillator 2 und Puls stehen ab Werk auf null, gleiten muss man wählen (`lethe.rs`): So lange tun diese Regler nichts.
  ruht: {
    'lethe.osc2Semitones': (w, faehrt) => (w('lethe.osc2Level') > 0 || faehrt('lethe.osc2Level') ? '' : 'Wirkt, sobald „Osz 2“ im Mischer aufgedreht ist.'),
    'lethe.pulseWidth': (w, faehrt) => pulsRuht(w, faehrt), 'lethe.pwmDepth': (w, faehrt) => pulsRuht(w, faehrt),
    'lethe.glideSeconds': (w) => (Math.round(w('lethe.glideMode')) > 0 ? '' : 'Wirkt, sobald oben ein Gleiten gewählt ist.'),
  },
  // Die Gruppe steht darüber; am Knopf reicht, was er in ihr tut.
  namen: { 'lethe.filterAttackSeconds': 'Anstieg', 'lethe.filterDecaySeconds': 'Abfall', 'lethe.filterSustain': 'Halten',
    'lethe.filterReleaseSeconds': 'Ausklang', 'lethe.lfoSync': 'Tempo', 'lethe.lfoPitch': 'Ton',
    'lethe.lfoFilter': 'Filter', 'lethe.syncEnvSemitones': 'Riss-Hub',
    'lethe.feedback': 'Feedback' },
});

/**
 * Die Front von Lethe: der eigene Reglerteil über Schrittfeld und Werkzeugzeile von Charon.
 * @param {HTMLElement} huelle
 * @param {object} ctx wie `frontAcid`
 */
export function frontLethe(huelle, ctx) {
  return frontAcid(huelle, ctx, {
    klasse: 'gf-lethe',
    regler: (platz, hilfen) => baueInstrument(platz, ctx, LETHE_PLAN, hilfen),
  });
}
