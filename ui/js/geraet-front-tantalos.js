// Die Front von Tantalos, dem Bass aus einer gespannten Saite.
//
// Links, was die Note bewegt: der Zug, mit dem der Ton hochschnellt, und die Feder, die im Takt nachschwingt.
import { frontAcid } from './geraet-front-acid.js';
import './geraet-bild-saite.js';
import { baueInstrument } from './geraet-instrument.js';

/** Der Plan des Instruments (`geraet-instrument.js`). */
export const TANTALOS_PLAN = Object.freeze({
  kennung: 'tantalos', modell: 'tantalos', hub: 'tantalos.spring',
  wand: [[['zug'], ['feder']], 'saite', 'filter', [['ausgang']]],
  haupt: ['tantalos.tensionSemitones', 'tantalos.spring', 'tantalos.pluck', 'filter.baseHz'],
  gruppen: [
    { kennung: 'zug', name: 'Zug', symbol: 'abklingen', bild: 'saitenzug', regler: ['tantalos.tensionSemitones', 'tantalos.relaxSeconds'] },
    { kennung: 'feder', name: 'Feder', symbol: 'feder', bild: 'saitenfeder', aus: (w) => w('tantalos.spring') < 0.001, regler: ['tantalos.spring', 'tantalos.springSync'] },
    { kennung: 'saite', name: 'Saite', symbol: 'tafelsaite', bild: 'saite', regler: ['tantalos.pluck', 'tantalos.decaySeconds', 'tantalos.sustain', 'tantalos.width'] },
    { kennung: 'filter', name: 'Filter', symbol: 'tiefpass', bild: 'saitenfilter', regler: ['filter.baseHz', 'filter.resonance', 'tantalos.driveDb'] },
  ],
  ruht: { 'tantalos.springSync': (w, faehrt) => (w('tantalos.spring') > 0 || faehrt('tantalos.spring') ? '' : 'Wirkt, sobald „Federn“ aufgedreht ist.') },
  // Die Gruppe steht darüber; am Knopf reicht, was er in ihr tut.
  namen: { 'tantalos.springSync': 'Tempo' },
});

/**
 * Die Front von Tantalos: der eigene Reglerteil über Schrittfeld und Werkzeugzeile von Charon.
 * @param {HTMLElement} huelle
 * @param {object} ctx wie `frontAcid`
 */
export function frontTantalos(huelle, ctx) {
  return frontAcid(huelle, ctx, { klasse: 'gf-tantalos', regler: (platz, hilfen) => baueInstrument(platz, ctx, TANTALOS_PLAN, hilfen) });
}
