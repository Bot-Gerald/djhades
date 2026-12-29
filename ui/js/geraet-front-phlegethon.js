// Die Front von Phlegethon, dem Synth aus zwei Wellentafeln.
//
// Oben der Klangweg: beide Tafeln, Einklang, Unterton und die zwei Filter.
import { frontAcid } from './geraet-front-acid.js';
import { VOKAL_NAMEN } from './geraet-bild-wellentafel.js';
import { baueInstrument } from './geraet-instrument.js';
import { LFO_JE_TAKT } from './geraet-modulbild.js';
import { liveWert, spurWert } from './geraet-regler.js';

/** Symbol je Wellentafel, in der Reihenfolge des Katalogs. */
const TAFELBILD = Object.freeze({
  Grundformen: ['tafelgrund'], Resonanz: ['resonanz'], Vokale: ['stimme'], Formanten: ['tafelformant'], Orgelzüge: ['tafelorgel'],
  Glas: ['tafelglas'], Saiten: ['tafelsaite'], 'FM-Reihe': ['tafelfm'], Faltung: ['tafelfaltung'], Knurren: ['tafelknurren'],
  Kanten: ['tafelkanten'], Glut: ['tafelglut'],
});
const WELLEN = Object.freeze({ sine: ['sinus'], triangle: ['dreieck'], saw: ['saegefall'], ramp: ['saege'], square: ['rechteck'], random: ['zufall'], spring: ['feder'] });

const biegtNicht = (w) => (Math.round(w('phlegethon.warpMode')) > 0 ? '' : 'Wirkt, sobald an Tafel A eine Biegeart gewählt ist.');

/** Der Plan des Instruments (`geraet-instrument.js`). */
export const PHLEGETHON_PLAN = Object.freeze({
  kennung: 'phlegethon', modell: 'phlegethon', hub: 'filter.envOctaves',
  wand: ['tafela', [['tafelb', 'unterton'], ['einklang', 'filter2']], 'filter', [['verstaerker', 'bewegung', 'lfo1'], ['spiel', 'lfo2', 'ausgang']]],
  haupt: ['phlegethon.position1', 'phlegethon.warp', 'filter.baseHz'],
  gruppen: [
    { kennung: 'tafela', name: 'Tafel A', symbol: 'wellentafel', bild: 'wellentafel', breit: 1.7, r: { tafel: 'phlegethon.table1', lage: 'phlegethon.position1', biegt: true },
      schalter: ['phlegethon.table1', 'phlegethon.warpMode'], regler: ['phlegethon.position1', 'phlegethon.warp'] },
    { kennung: 'tafelb', name: 'Tafel B', symbol: 'wellentafel', bild: 'wellentafel', aus: (w) => w('phlegethon.mix') < 0.001, r: { tafel: 'phlegethon.table2', lage: 'phlegethon.position2', intervall: 'phlegethon.osc2Semitones', mischung: 'phlegethon.mix' },
      schalter: 'phlegethon.table2', regler: ['phlegethon.position2', 'phlegethon.osc2Semitones', 'phlegethon.mix'] },
    { kennung: 'einklang', name: 'Einklang', symbol: 'geraetfaecher', bild: 'wellenchor', aus: (w) => Math.round(w('phlegethon.unison')) === 0, schalter: 'phlegethon.unison', regler: ['pitch.transposeSemitones', 'phlegethon.detune', 'phlegethon.width'] },
    { kennung: 'unterton', name: 'Unterton', symbol: 'baesse', bild: 'wellenboden', aus: (w) => w('phlegethon.subLevel') < 0.001 && w('phlegethon.noiseLevel') < 0.001, schalter: 'phlegethon.subMode',
      regler: ['phlegethon.subLevel', 'phlegethon.noiseLevel'] },
    { kennung: 'filter', name: 'Filter', symbol: 'tiefpass', bild: 'wellenfilter', breit: 1.7, schalter: 'phlegethon.filterMode',
      regler: ['filter.baseHz', 'filter.resonance', 'filter.envOctaves', 'filter.keyTrack', 'phlegethon.driveDb'] },
    { kennung: 'filter2', name: 'Filter 2', symbol: 'filter', bild: 'wellenfilter2', aus: (w) => Math.round(w('phlegethon.filter2Mode')) === 0, schalter: 'phlegethon.filter2Mode',
      regler: ['phlegethon.filter2Position', 'phlegethon.filter2Amount'] },
    { kennung: 'verstaerker', name: 'Verstärker', symbol: 'huellkurve', bild: 'huelle', r: { a: 'amp.attackSeconds', d: 'amp.decaySeconds', s: 'amp.sustain', r: 'amp.releaseSeconds' },
      regler: ['amp.attackSeconds', 'amp.decaySeconds', 'amp.sustain', 'amp.releaseSeconds'] },
    { kennung: 'bewegung', name: 'Bewegung', symbol: 'huellkurvetiefe', bild: 'huelle',
      aus: (w) => ['phlegethon.movePosition', 'phlegethon.moveWarp', 'filter.envOctaves'].every((id) => Math.abs(w(id)) < 0.001),
      r: { a: 'phlegethon.moveAttackSeconds', d: 'phlegethon.moveDecaySeconds', s: 'phlegethon.moveSustain', stand: 'filter', ziele: ['phlegethon.movePosition', 'phlegethon.moveWarp'] },
      regler: ['phlegethon.moveAttackSeconds', 'phlegethon.moveDecaySeconds', 'phlegethon.moveSustain', 'phlegethon.movePosition', 'phlegethon.moveWarp'] },
    { kennung: 'lfo1', name: 'LFO 1', symbol: 'sinus', bild: 'wellenlfo', aus: (w) => Math.abs(w('phlegethon.lfo1Position')) < 0.001, schalter: 'phlegethon.lfo1Wave',
      tempo: { paare: [['phlegethon.lfo1RateHz', 'phlegethon.lfo1Sync']], je: LFO_JE_TAKT },
      r: { rate: 'phlegethon.lfo1RateHz', takt: 'phlegethon.lfo1Sync', form: 'phlegethon.lfo1Wave', tiefe: 'phlegethon.lfo1Position', jetzt: true },
      regler: ['phlegethon.lfo1RateHz', 'phlegethon.lfo1Sync', 'phlegethon.lfo1Position'] },
    { kennung: 'lfo2', name: 'LFO 2', symbol: 'dreieck', bild: 'wellenlfo', aus: (w) => Math.abs(w('phlegethon.lfo2Depth')) < 0.001, schalter: ['phlegethon.lfo2Target', 'phlegethon.lfo2Wave'],
      tempo: { paare: [['phlegethon.lfo2RateHz', 'phlegethon.lfo2Sync']], je: LFO_JE_TAKT },
      r: { rate: 'phlegethon.lfo2RateHz', takt: 'phlegethon.lfo2Sync', form: 'phlegethon.lfo2Wave', tiefe: 'phlegethon.lfo2Depth' },
      regler: ['phlegethon.lfo2RateHz', 'phlegethon.lfo2Sync', 'phlegethon.lfo2Depth'] },
    { kennung: 'spiel', name: 'Spiel', symbol: 'klaviatur', bild: 'wellenspiel', schalter: 'phlegethon.voiceMode',
      r: { gleiten: 'glide.seconds', art: 'phlegethon.voiceMode', anschlag: 'phlegethon.velocity', filter: 'phlegethon.velocityFilter', tafel: 'phlegethon.velocityPosition' },
      regler: ['glide.seconds', 'phlegethon.velocity', 'phlegethon.velocityFilter', 'phlegethon.velocityPosition'] },
    { kennung: 'ausgang', name: 'Ausgang', symbol: 'ausgang', bild: 'ausgang', regler: ['phlegethon.outputDriveDb', 'raum', 'pegelDb'] },
  ],
  stufeBild: Object.freeze({
    lp24: ['tiefpass', '24'], lp12: ['tiefpass', '12'], bp12: ['bandpass', '12'], hp24: ['hochpass', '24'],
    sine1: ['sinus', '−1'], square1: ['rechteck', '−1'], sine2: ['sinus', '−2'], square2: ['rechteck', '−2'],
    poly: ['poly'], mono: ['mono'], legato: ['gebunden'],
  }),
  stufenJe: Object.freeze({
    'phlegethon.table1': TAFELBILD, 'phlegethon.table2': TAFELBILD,
    'phlegethon.warpMode': { off: ['kurvegerade'], bend: ['kurve'], sync: ['sync'], mirror: ['umkehren'], fm: ['tafelfm'] },
    'phlegethon.unison': Object.fromEntries(['1', '2', '3', '4', '5', '6', '7'].map((n) => [n, [n === '1' ? 'mono' : 'poly', n]])),
    'phlegethon.filter2Mode': { off: ['sprung'], combSeries: ['kamm', '→'], combParallel: ['kamm', '+'], vowelSeries: ['stimme', '→'], vowelParallel: ['stimme', '+'] },
    'phlegethon.lfo1Wave': WELLEN, 'phlegethon.lfo2Wave': WELLEN,
    'phlegethon.lfo2Target': { filter: ['tiefpass'], warp: ['kurve'], pitch: ['stimmung'], volume: ['fader'], filter2: ['filter'] },
  }),
  // Mehrstimmig springt jeder Ton auf seine Höhe, und ohne Biegeart rechnet die Tafel gerade (`phlegethon.rs`).
  ruht: {
    'glide.seconds': (w) => (Math.round(w('phlegethon.voiceMode')) > 0 ? '' : 'Wirkt einstimmig oder gebunden.'),
    'phlegethon.warp': (w) => biegtNicht(w), 'phlegethon.moveWarp': (w) => biegtNicht(w),
  },
  // Die Gruppe steht darüber; am Knopf reicht, was er in ihr tut.
  namen: {
    'phlegethon.position1': 'Lage', 'phlegethon.position2': 'Lage', 'phlegethon.osc2Semitones': 'Intervall', 'phlegethon.detune': 'Cent',
    'phlegethon.subLevel': 'Sub',
    'phlegethon.filter2Position': 'Lage', 'phlegethon.filter2Amount': 'Anteil',
    'phlegethon.moveAttackSeconds': 'Anstieg', 'phlegethon.moveDecaySeconds': 'Abfall', 'phlegethon.moveSustain': 'Halten', 'phlegethon.movePosition': 'Tafel', 'phlegethon.moveWarp': 'Biegung',
    'phlegethon.lfo1RateHz': 'Tempo', 'phlegethon.lfo1Sync': 'Tempo', 'phlegethon.lfo1Position': 'Tafel', 'phlegethon.lfo2RateHz': 'Tempo', 'phlegethon.lfo2Sync': 'Tempo', 'phlegethon.lfo2Depth': 'Tiefe',
    'phlegethon.velocityFilter': 'Filter', 'phlegethon.velocityPosition': 'Tafel', 'phlegethon.outputDriveDb': 'Druck',
  },
});

/** Die Lage des Vokalfilters als Buchstabe, zwischen zweien als Paar („O–A“). */
export function vokalAn(w) {
  const s = 4 * Math.min(1, Math.max(0, w)), i = Math.round(s);
  return Math.abs(s - i) < 0.2 ? VOKAL_NAMEN[i] : `${VOKAL_NAMEN[Math.floor(s)]}–${VOKAL_NAMEN[Math.ceil(s)]}`;
}

/**
 * Die Front von Phlegethon: der eigene Reglerteil über Schrittfeld und Werkzeugzeile von Charon.
 * @param {HTMLElement} huelle
 * @param {object} ctx wie `frontAcid`
 */
export function frontPhlegethon(huelle, ctx) {
  const regler = (platz, hilfen) => {
    const wert = (id) => { const sp = hilfen.spurId(); return sp ? liveWert(sp, id) ?? spurWert(ctx.schreibweg?.projekt?.(), sp, id) : undefined; };
    // Als Vokal nennt Filter 2 den Buchstaben, den man hört; als Kamm bleibt die Lage eine Zahl.
    const lage = (w) => (Math.round(wert('phlegethon.filter2Mode') ?? 0) > 2 ? vokalAn(w) : `${Math.round(100 * w)}\u00a0%`);
    return baueInstrument(platz, ctx, { ...PHLEGETHON_PLAN, worte: { 'phlegethon.filter2Position': lage } }, hilfen);
  };
  return frontAcid(huelle, ctx, { klasse: 'gf-phlegethon', regler });
}
