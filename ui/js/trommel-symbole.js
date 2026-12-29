// Die Symbole der Trommelstimmen, je Art eines: selbst gezeichnet auf dem 16er-Raster des Symbolsatzes
// (`symbole.js`), Farbe `currentColor`. Die Hats nehmen die vorhandenen Bilder `hatzu` und `hatoffen`.
import { symbol } from './symbole.js';
import { artVon } from './trommel-modell.js';

const NS = 'http://www.w3.org/2000/svg';
const BILDER = Object.freeze({
  kick: ['M8 2.5a5.5 5.5 0 100 11 5.5 5.5 0 000-11z', 'M8 6.2a1.8 1.8 0 100 3.6 1.8 1.8 0 000-3.6z', 'M3.4 12.2L2 14.5M12.6 12.2L14 14.5'],
  grollen: ['M1.5 6.5c1.6-3.4 3.2-3.4 4.4 0s2.8 3.4 4.4 0 2.8-3.4 4.2-.4', 'M1.5 11.5c1.6-2 3.2-2 4.4 0s2.8 2 4.4 0 2.8-2 4.2-.2'],
  snare: ['M2 7.5h12v4.5a1 1 0 01-1 1H3a1 1 0 01-1-1z', 'M2 10.2h12', 'M4 1.8l4.2 5M13 2.2L9.6 6.8'],
  clap: ['M4.5 13.5L2.8 9.2a1 1 0 011.8-.9l1 2.2', 'M5.6 10.5L4.4 5.6a1 1 0 011.9-.5l1 3.6L6.9 3.6a1 1 0 012-.2l.6 5 .7-3.6a1 1 0 012 .3l-.9 5.4c-.3 2-1.8 3-3.6 3H4.5', 'M12.5 2.2l1-1M14 4.5h1.2'],
  tom: ['M2.5 5a5.5 2 0 1011 0 5.5 2 0 10-11 0z', 'M2.5 5v6c0 1.1 2.5 2 5.500 2s5.500-.9 5.500-2V5'],
  rim: ['M2.500 9a5.500 2.500 0 1011 0 5.500 2.500 0 10-11 0z', 'M3 2.500l9.500 6'],
  glocke: ['M5.500 3.500h5l2 9.500h-9z', 'M6.500 3.500L8 1.800l1.500 1.700'],
  becken: ['M1.500 6.500C4 4.800 6 4.300 8 4.300s4 .5 6.500 2.200c-2.500.8-4.500 1-6.500 1s-4-.2-6.500-1z', 'M8 7.500v6M5.500 14h5', 'M8 4.300V2.800'],
  hand: ['M3.5 3.8a4.500 1.600 0 109 0 4.500 1.600 0 10-9 0z', 'M3.500 3.800c0 3.600 1.700 5 1.700 9.700M12.500 3.800c0 3.600-1.700 5-1.700 9.700', 'M5.200 13.500h5.600'],
  shaker: ['M5 2.500h6v11H5z', 'M5 5.500h6M5 10.500h6', 'M2.500 6v4M13.500 6v4'],
  schellen: ['M8 2.500a5.500 5.500 0 100 11 5.500 5.500 0 000-11z', 'M6.800 2.600h2.400M6.800 13.400h2.400M2.600 6.800v2.400M13.400 6.800v2.400'],
  holz: ['M2 6.500h12v4H2z', 'M4.500 8.500h7', 'M10.500 5l3-2.500'],
  amboss: ['M1.500 5.500h12.500l-2 2.500H9.500v2.500H12v2.500H4.500v-2.500H7V8C4 8 2.200 7.200 1.500 5.500z'],
  gong: ['M8 4a5 5 0 100 10A5 5 0 008 4z', 'M8 7.600a1.400 1.400 0 100 2.800 1.400 1.400 0 000-2.800z', 'M2.500 1.800h11M5 1.800l.9 2.800M11 1.800l-.9 2.800'],
});

/** Zu welchem Bild ein Schlag der echten Aufnahmen gehört, an seinem Namen (`sample.hit`). */
const SCHLAGBILD = Object.freeze([
  [/gong/i, 'gong'], [/schelle|zimbel/i, 'schellen'], [/shaker|cabasa/i, 'shaker'], [/amboss|brems|metall/i, 'amboss'],
  [/glocke|agogo|triangel|schale/i, 'glocke'], [/holz|hölzer|schlitz|guiro|ratsche/i, 'holz'], [/klatschen|peitsche/i, 'clap'],
  [/conga|tumba|quinto|bongo|darbuka|rahmen|kisten/i, 'hand'],
]);
export const schlagBild = (name) => SCHLAGBILD.find(([muster]) => muster.test(name))?.[1] ?? 'hand';

/** Das Symbol einer Rolle; bei einer echten Aufnahme das ihres Schlags (`schlag`: sein Name). */
export function trommelSymbol(rolle, groesse = 16, schlag = null) {
  const art = schlag ? schlagBild(schlag) : artVon(rolle);
  return art === 'hat' ? symbol(/open/i.test(rolle ?? '') ? 'hatoffen' : 'hatzu', groesse) : trommelBild(art, groesse);
}

/** Das Bild einer Art (`kick`, `snare`, `hand` …). */
export function trommelBild(art, groesse = 16) {
  const svg = document.createElementNS(NS, 'svg');
  for (const [k, v] of Object.entries({ class: 'sym', viewBox: '0 0 16 16', width: String(groesse), height: String(groesse), 'aria-hidden': 'true', focusable: 'false' })) svg.setAttribute(k, v);
  for (const d of BILDER[art] ?? BILDER.kick) {
    const p = document.createElementNS(NS, 'path');
    for (const [k, v] of Object.entries({ d, fill: 'none', stroke: 'currentColor', 'stroke-width': '1.4', 'stroke-linecap': 'round', 'stroke-linejoin': 'round' })) p.setAttribute(k, v);
    svg.append(p);
  }
  return svg;
}
