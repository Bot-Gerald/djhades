// Rhythmusideen für Schlagspuren: sechzehn Figuren, Würfeln mit Gewicht je Stimme, Drehen, und die Reihe, die im Takt schon
// steht. Eine Reihe ist dieselbe wie in der Malspur: je Schritt der Anschlag, 0 ist Pause.
import { tickVon } from './geraet-noten.js';
import { TAKT, reiheAus, verteilt, wuerfel } from './noten-rechnen.js';

/** Vier Spalten nach Stimme, mit Rolle, Wort und Schlag für das Zeichen. Jede Figur passt überall hin; die Spalte sagt nur, wo sie herkommt. */
export const SCHLAGSPALTEN = Object.freeze([['kick', 'Kick'], ['snare', 'Snare'], ['hatClosed', 'Hat'], ['percussion', 'Percussion', 'Conga']]);
/** Zeile für Zeile, vier je Zeile. */
export const SCHLAGFIGUREN = Object.freeze([
  ['viertel', 'Viertel', 'X...X...X...X...'], ['zweivier', 'Zwei und vier', '....X.......X...'], ['offbeat', 'Offbeat', '..X...X...X...X.'], ['dreidreizwei', '3 + 3 + 2', 'X..x..x.X..x..x.'],
  ['auftakt', 'Auftakt', 'X...X...X...X..x'], ['geister', 'Geister', '....X..o.o..X..o'], ['achtel', 'Achtel', 'X.x.X.x.X.x.X.x.'], ['clave', 'Clave', 'X..x..x...x.x...'],
  ['gebrochen', 'Gebrochen', 'X..x......X..x..'], ['halbezeit', 'Halbe Zeit', '........X.......'], ['sechzehntel', 'Sechzehntel', 'XoxoXoxoXoxoXoxo'], ['fuenfer', 'Fünfer', verteilt(5, 16)],
  ['galopp', 'Galopp', 'X.xxX.xxX.xxX.xx'], ['wirbel', 'Wirbel', [44, 50, 56, 62, 68, 74, 80, 86, 90, 96, 102, 107, 112, 117, 122, 127]], ['rollend', 'Rollend', '.oxX.oxX.oxX.oxX'], ['siebener', 'Siebener', verteilt(7, 16)],
].map(([id, name, r]) => Object.freeze({ id, name, reihe: Object.freeze(typeof r === 'string' ? reiheAus(r) : r) })));

/** Zu welcher Spalte gehört die Stimme? Nach ihrem Klang, sonst nach ihrem Namen. */
export function schlagSpalte(klang, name = '') {
  const t = `${klang ?? ''} ${name}`.toLowerCase();
  return /kick/.test(t) ? 0 : /snare|clap|rim/.test(t) ? 1 : /hat|cymbal|becken|crash|ride|shaker/.test(t) ? 2 : 3;
}

/** Wie gern ein Schlag auf einem Sechzehntel des Takts sitzt, je Spalte. */
const GEWICHT = Object.freeze([
  [14, 0.3, 1, 1.6, 10, 0.3, 1.6, 2, 12, 0.6, 2.2, 1.6, 10, 0.5, 1.6, 3],
  [0.4, 0.4, 0.8, 1.2, 16, 0.6, 1, 2.2, 0.6, 1.6, 1.6, 1, 16, 0.8, 1.4, 2.4],
  [2, 1.4, 8, 1.8, 2, 1.4, 8, 1.8, 2, 1.4, 8, 1.8, 2, 1.4, 8, 2.6],
  [6, 1, 1.6, 5, 1.6, 1, 5, 1.6, 3, 1, 3.5, 3.5, 1.6, 1.6, 5, 2],
]);
/** Eine neue Reihe mit `zahl` Schlägen auf `schritte` Schritten: Die Saat würfelt, das Gewicht der Stimme lenkt. */
export function wuerfleSchlag({ saat, schritte = 16, zahl = 4, spalte = 0 }) {
  const zufall = wuerfel(saat * 7919 + spalte), g = GEWICHT[spalte] ?? GEWICHT[3], n = Math.max(1, Math.min(schritte, zahl));
  // Gewichtet ziehen ohne Zurücklegen: der Exponent macht aus gleichen Zahlen eine Rangfolge nach Gewicht.
  const rang = Array.from({ length: schritte }, (_, i) => ({ i, g: g[i % 16], w: zufall() ** (1 / g[i % 16]) })).sort((a, b) => b.w - a.w || a.i - b.i);
  const reihe = Array(schritte).fill(0), stark = Math.max(...g);
  for (const { i, g: gi } of rang.slice(0, n)) reihe[i] = gi >= stark * 0.6 ? 124 : gi >= stark * 0.2 ? 96 : 62;
  return reihe;
}

/** Die ganze Reihe um `um` Schritte später, im Kreis. */
export const dreheReihe = (reihe, um) => reihe.map((_, i) => reihe[(((i - um) % reihe.length) + reihe.length) % reihe.length]);

/** Was im Takt ab `von` schon steht, als Reihe aus sechzehn Schritten; `null`, wenn dort nichts steht. */
export function reiheDerNoten(noten, von = 0) {
  const reihe = Array(16).fill(0);
  for (const n of noten) {
    const i = Math.round((tickVon(n.start) - von) / (TAKT / 16));
    if (i >= 0 && i < 16) reihe[i] = Math.max(reihe[i], n.velocity);
  }
  return reihe.some(Boolean) ? reihe : null;
}

/** Der Ton, auf dem die Spur schlägt: der häufigste, den sie schon spielt, sonst ihr Grundton, sonst 36. */
export function schlagTon(spur, noten) {
  const zahl = new Map();
  for (const n of noten) zahl.set(n.pitch, (zahl.get(n.pitch) ?? 0) + 1);
  const [ton] = [...zahl].sort((a, b) => b[1] - a[1])[0] ?? [];
  const grund = spur?.content?.instrument?.rootNote;
  return ton ?? (Number.isInteger(grund) ? grund : 36);
}
