// Die Front von Makaria, der Supersaw für Leads, Plucks, Pads und Stabs.
//
// Der Reglerteil kommt aus `geraet-instrument.js`: Module mit eigenem Display, links die sieben Sägen über ihrer Verstimmung und dieselben
// Stimmen im Stereobild, groß in der Mitte das Filter, rechts die beiden Hüllen, das Vibrato und der Ausgang.
import { frontAcid } from './geraet-front-acid.js';
import { baueInstrument } from './geraet-instrument.js';
export { faecherPunkte, verstimmung } from './geraet-anzeige.js';

/**
 * Die sechs Abschnitte: Abschnittsfarbe, Kopfsymbol, Bildart (`geraet-anzeige.js`), Knöpfe in Lesefolge,
 * höchstens ein Hauptknopf. Jede Kennung der Tafel `supersawpoly` steht in genau einem Abschnitt.
 */
export const ELYSION_ABSCHNITTE = Object.freeze([
  { kennung: 'saegen', name: 'Sägen', farbe: 'quelle', symbol: 'saege', bild: 'faecher', ansicht: 'verstimmung',
    schalter: 'elysion.layer', haupt: 'elysion.detune',
    bildText: 'Die sieben Sägen über ihrer Verstimmung in Cent, die mittlere nach der Mischung',
    regler: ['elysion.detune', 'elysion.mix', 'elysion.layerLevel', 'elysion.transposeSemitones'] },
  { kennung: 'filter', name: 'Filter', farbe: 'filter', symbol: 'tiefpass', bild: 'filter',
    schalter: 'elysion.filterMode', haupt: 'filter.baseHz',
    bildText: 'Filterkurve, gestrichelt auf der Spitze der Hüllkurve',
    regler: ['elysion.open', 'filter.baseHz', 'filter.resonance', 'elysion.envOctaves', 'filter.keyTrack', 'elysion.lowCutHz'] },
  { kennung: 'filterhuelle', name: 'Filterhülle', farbe: 'zeit', symbol: 'huellkurvetiefe', bild: 'adsr',
    bildText: 'Hüllkurve des Filters: Anstieg, Abfall, Halten, Ausklang',
    regler: ['elysion.filterAttackSeconds', 'elysion.filterDecaySeconds', 'elysion.filterSustain',
      'elysion.envVelocity'] },
  { kennung: 'verstaerker', name: 'Verstärker', farbe: 'zeit', symbol: 'huellkurve', bild: 'adsr',
    bildText: 'Hüllkurve des Verstärkers: Anstieg, Abfall, Halten, Ausklang',
    regler: ['elysion.attackSeconds', 'elysion.decaySeconds', 'elysion.sustain', 'elysion.releaseSeconds'] },
  { kennung: 'vibrato', name: 'Vibrato', farbe: 'zeit', symbol: 'vibrato', bild: 'lfo',
    bildText: 'Form des Vibratos (Dreieck) über drei Perioden',
    regler: ['elysion.lfoRateHz', 'elysion.vibratoCents', 'elysion.vibratoDelaySeconds'] },
  { kennung: 'spiel', name: 'Bühne', farbe: 'dynamik', symbol: 'breite', bild: 'faecher', ansicht: 'breite',
    bildText: 'Die sieben Sägen über ihrer Lage im Stereobild, links bis rechts',
    regler: ['elysion.width', 'elysion.velocity', 'elysion.age', 'pegelDb'] },
]);

/** Bild je Stufe (Kennung aus dem Katalog): Symbol und das Kurzwort am Knopf. */
const STUFE_BILD = Object.freeze({
  off: ['sprung'], down12: ['saege', '−12'], up7: ['saege', '+7'], up12: ['saege', '+12'], up19: ['saege', '+19'],
  lp24: ['tiefpass', '24'], lp12: ['tiefpass', '12'], bp12: ['bandpass', '12'],
  hp24: ['hochpass', '24'], hp12: ['hochpass', '12'],
});

/** Welche Rolle jeder Regler im Bild seines Moduls spielt (`geraet-modulbild.js`). */
const BILD = Object.freeze({
  saegen: { bild: 'faecher', r: { verstimmung: 'elysion.detune', mischung: 'elysion.mix', schicht: 'elysion.layer', schichtpegel: 'elysion.layerLevel', lage: 'elysion.transposeSemitones' } },
  filter: { bild: 'filter' },
  filterhuelle: { bild: 'huelle', aus: (w) => Math.abs(w('elysion.envOctaves')) < 0.01, r: { a: 'elysion.filterAttackSeconds', d: 'elysion.filterDecaySeconds', s: 'elysion.filterSustain', dynamik: 'elysion.envVelocity', stand: 'filter' } },
  verstaerker: { bild: 'huelle', r: { a: 'elysion.attackSeconds', d: 'elysion.decaySeconds', s: 'elysion.sustain', r: 'elysion.releaseSeconds' } },
  vibrato: { bild: 'vibrato', aus: (w) => w('elysion.vibratoCents') < 0.05, r: { tempo: 'elysion.lfoRateHz', tiefe: 'elysion.vibratoCents', anstieg: 'elysion.vibratoDelaySeconds' } },
  spiel: { bild: 'buehne', r: { breite: 'elysion.width', anschlag: 'elysion.velocity', alter: 'elysion.age' } },
});

/** Der Plan des Instruments (`geraet-instrument.js`). */
export const ELYSION_PLAN = Object.freeze({
  kennung: 'elysion', modell: 'elysion', hub: 'elysion.envOctaves',
  wand: [[['saegen'], ['spiel']], 'filter', [['filterhuelle', 'verstaerker'], ['vibrato', 'ausgang']]],
  haupt: ['elysion.detune', 'elysion.open', 'filter.baseHz'],
  // Die Bühne steht unter den Sägen: Beide zeigen dieselben sieben Stimmen.
  gruppen: ['saegen', 'spiel', 'filter', 'filterhuelle', 'verstaerker', 'vibrato'].map((k) => ({ ...ELYSION_ABSCHNITTE.find((a) => a.kennung === k), ...BILD[k] })),
  stufeBild: STUFE_BILD,
  ruht: { 'elysion.layerLevel': (w) => (Math.round(w('elysion.layer')) > 0 ? '' : 'Wirkt, sobald oben eine Schicht gewählt ist.') },
  namen: { 'elysion.envVelocity': 'Dynamik', 'elysion.vibratoCents': 'Tiefe', 'elysion.transposeSemitones': 'Lage', 'elysion.layerLevel': 'Schicht' },
});

/**
 * Die Front von Makaria: der eigene Reglerteil über Schrittfeld und Werkzeugzeile von Charon.
 * @param {HTMLElement} huelle
 * @param {object} ctx wie `frontAcid`
 */
export function frontElysion(huelle, ctx) {
  return frontAcid(huelle, ctx, {
    klasse: 'gf-elysion',
    regler: (platz, hilfen) => baueInstrument(platz, ctx, ELYSION_PLAN, hilfen),
  });
}
