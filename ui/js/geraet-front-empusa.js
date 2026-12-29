// Die Front von Empusa, dem Synth, der beißt.
//
// Von links nach rechts der Weg des Klangs: die Schwingung, die Körper und Zahn verbiegen, der Biss, der ihre Teiltöne mit jedem Anschlag
// aufreißt, das Filter, das er mitnimmt, am Ende der Verlauf eines Tons.
import { frontAcid } from './geraet-front-acid.js';
import './geraet-bild-phase.js';
import { ZAEHNE } from './empusa-modell.js';
import { baueInstrument } from './geraet-instrument.js';

/** Ganz rechts fällt nichts mehr: Der Regler sagt es, statt eine Zeit zu nennen. */
const steht = (ab) => (wert) => (wert >= ab ? 'steht' : null);

/** Der Plan des Instruments (`geraet-instrument.js`). */
export const EMPUSA_PLAN = Object.freeze({
  kennung: 'empusa', modell: 'empusa', hub: 'empusa.bite',
  wand: ['schwingung', 'biss', 'filter', [['verlauf'], ['ausgang']]],
  haupt: ['empusa.tooth', 'empusa.body', 'empusa.bite', 'filter.baseHz'],
  gruppen: [
    { kennung: 'schwingung', name: 'Schwingung', symbol: 'tafelfm', bild: 'phasenwelle', regler: ['empusa.tooth', 'empusa.body', 'empusa.rough', 'empusa.width'] },
    { kennung: 'biss', name: 'Biss', symbol: 'biss', bild: 'phasenbiss', regler: ['empusa.bite', 'empusa.biteSeconds', 'empusa.rebite'] },
    { kennung: 'filter', name: 'Filter', symbol: 'tiefpass', bild: 'phasenfilter', regler: ['filter.baseHz', 'filter.resonance'] },
    { kennung: 'verlauf', name: 'Verlauf', symbol: 'huellkurve', bild: 'phasenverlauf', regler: ['empusa.decaySeconds', 'empusa.shotSemitones', 'glide.seconds'] },
  ],
  // Der Zahn landet immer auf einem Zahn; mit Umschalt steht er dazwischen, und zwei klingen zugleich.
  rasten: { 'empusa.tooth': ZAEHNE },
  worte: { 'empusa.biteSeconds': steht(3.95), 'empusa.decaySeconds': steht(7.9) },
  // Die Gruppe steht darüber; am Knopf reicht, was er in ihr tut.
  namen: { 'empusa.biteSeconds': 'Zeit' },
});

/**
 * Die Front von Empusa: der eigene Reglerteil über Schrittfeld und Werkzeugzeile von Charon.
 * @param {HTMLElement} huelle
 * @param {object} ctx wie `frontAcid`
 */
export function frontEmpusa(huelle, ctx) {
  return frontAcid(huelle, ctx, { klasse: 'gf-empusa', regler: (platz, hilfen) => baueInstrument(platz, ctx, EMPUSA_PLAN, hilfen) });
}
