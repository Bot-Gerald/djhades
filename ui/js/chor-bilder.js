// Die Klangfarbe ist das Leistungsspektrum der gehaltenen Aufnahmen der eigenen Klangbank, je Vokal und Ebene (leise,
// laut) über alle Tonhöhen gemittelt, über ein Drittel Oktave geglättet. Darauf liegen dieselben Filter, die der Klang
// durchläuft (`probenspiel.rs`, `forme`): Körper, Hochpass 12 dB, Tiefpass 24 dB mit Resonanz.

const klemme = (w, a = 0, b = 1) => Math.min(b, Math.max(a, w));

/** Die Vokale auf dem Weg der Färbung (`sample.color`). */
export const VOKALE = Object.freeze([
  { kennung: 'u', wort: 'U', wert: 0 }, { kennung: 'o', wort: 'O', wert: 0.25 }, { kennung: 'a', wort: 'A', wert: 0.5 },
  { kennung: 'e', wort: 'E', wert: 0.75 }, { kennung: 'i', wort: 'I', wert: 1 },
]);
/** „A“ oder „A → E“, wenn die Stimme dazwischen steht. */
export function vokalWort(farbe) {
  const t = klemme(farbe) * 4;
  const i = Math.min(3, Math.floor(t));
  const rest = t - i;
  if (rest < 0.12) return VOKALE[i].wort;
  if (rest > 0.88) return VOKALE[i + 1].wort;
  return `${VOKALE[i].wort} → ${VOKALE[i + 1].wort}`;
}

/** Gemessene Klangfarbe in dB unter der Spitze, 64 Punkte von 80 Hz bis 12 kHz (logarithmisch), je Vokal leise und laut. */
const FARBEN = [
  // U
  [[-41, -39, -37, -19, -13, -10, -10, -9, -9, -8, -8, -7, -5, -3, -1, -1, -1, 0, 0, 0, -1, -1, -1, -1, -1, -1, -1, -1, -2, -3, -8, -9, -9, -10, -11, -14, -18, -23, -25, -30, -28, -24, -21, -18, -17, -17, -18, -22, -25, -30, -35, -38, -38, -35, -34, -34, -36, -37, -37, -37, -38, -39, -41, -43],
   [-42, -39, -37, -19, -13, -10, -10, -9, -9, -8, -8, -7, -5, -3, -1, -1, -1, 0, 0, 0, -1, -1, -1, -1, -1, -1, -1, -1, -2, -3, -7, -8, -8, -8, -10, -12, -16, -20, -22, -26, -24, -19, -15, -11, -9, -9, -11, -14, -18, -22, -28, -32, -31, -28, -27, -27, -28, -29, -29, -29, -30, -31, -32, -34]],
  // O
  [[-49, -48, -47, -32, -26, -23, -23, -21, -21, -21, -20, -19, -17, -14, -11, -10, -9, -7, -5, -5, -5, -3, -3, -2, -1, 0, 0, 0, -1, -2, -4, -6, -7, -9, -11, -12, -14, -18, -20, -28, -31, -28, -23, -18, -16, -15, -16, -19, -23, -28, -33, -36, -40, -41, -41, -41, -42, -42, -43, -45, -46, -47, -48, -49],
   [-49, -48, -47, -32, -26, -23, -23, -22, -21, -21, -20, -19, -16, -14, -11, -10, -9, -7, -5, -5, -5, -4, -3, -2, -1, -1, 0, 0, 0, -2, -4, -5, -6, -7, -9, -10, -12, -15, -18, -25, -27, -24, -19, -13, -11, -10, -11, -13, -16, -20, -26, -30, -33, -34, -34, -34, -34, -35, -36, -37, -38, -38, -39, -40]],
  // A
  [[-49, -47, -45, -28, -23, -20, -19, -19, -18, -18, -17, -16, -15, -13, -10, -9, -9, -7, -6, -6, -6, -5, -4, -2, -1, -1, 0, 0, 0, -1, -2, -3, -3, -3, -4, -5, -8, -11, -14, -20, -24, -24, -21, -17, -14, -14, -14, -16, -19, -22, -27, -31, -33, -33, -33, -34, -35, -36, -38, -38, -39, -39, -41, -44],
   [-49, -47, -46, -28, -23, -20, -20, -19, -19, -18, -18, -17, -15, -13, -11, -10, -9, -7, -6, -6, -6, -5, -4, -3, -2, -1, -1, 0, 0, -1, -2, -2, -2, -2, -3, -4, -6, -9, -12, -17, -20, -19, -16, -11, -8, -7, -8, -10, -12, -16, -21, -24, -26, -27, -27, -28, -28, -29, -30, -30, -30, -31, -33, -35]],
  // E
  [[-51, -47, -44, -27, -22, -20, -19, -19, -18, -18, -17, -16, -14, -12, -10, -9, -9, -7, -5, -4, -4, -3, -3, -1, 0, 0, 0, 0, -1, -3, -6, -8, -9, -11, -12, -12, -12, -11, -11, -12, -14, -14, -13, -11, -10, -11, -13, -17, -19, -23, -27, -30, -31, -31, -31, -33, -35, -37, -38, -37, -37, -37, -39, -41],
   [-51, -48, -44, -28, -23, -20, -20, -19, -19, -18, -17, -16, -14, -12, -10, -9, -9, -7, -5, -5, -5, -4, -3, -2, 0, 0, 0, 0, -1, -2, -5, -7, -8, -10, -10, -10, -9, -9, -9, -9, -10, -10, -9, -6, -5, -5, -7, -10, -13, -16, -21, -24, -25, -24, -25, -26, -28, -29, -30, -29, -29, -29, -30, -32]],
  // I
  [[-41, -39, -36, -17, -12, -9, -8, -7, -7, -7, -6, -6, -5, -3, -1, -1, 0, 0, 0, 0, -1, -2, -2, -2, -2, -3, -3, -3, -4, -6, -19, -19, -19, -19, -19, -19, -19, -21, -20, -18, -13, -9, -7, -6, -7, -9, -11, -14, -16, -20, -25, -27, -28, -28, -28, -29, -31, -32, -33, -33, -33, -34, -35, -37],
   [-43, -39, -35, -17, -12, -9, -9, -8, -7, -7, -7, -6, -5, -3, -1, -1, 0, 0, 0, 0, -1, -1, -1, -2, -2, -2, -3, -3, -4, -6, -18, -18, -17, -17, -16, -16, -16, -18, -17, -15, -10, -5, -2, -1, -1, -3, -5, -8, -10, -14, -18, -21, -22, -22, -22, -23, -24, -25, -25, -25, -25, -26, -27, -29]],
];
const PUNKTE = 64;
const HZ_VON = 80;
const HZ_SPANNE = Math.log2(12000 / 80);
const DB_OBEN = 9;
const DB_UNTEN = -42;

function gelesen(kurve, i) {
  const x = klemme(i, 0, PUNKTE - 1);
  const a = Math.min(PUNKTE - 2, Math.floor(x));
  return kurve[a] + (kurve[a + 1] - kurve[a]) * (x - a);
}

/** Die gemessene Farbe eines Vokals in dB unter seiner Spitze: `farbe` 0..1 von U bis I, `kraft` 0..1 von leise bis laut. */
export function vokalFarbeDb(hz, farbe, kraft) {
  const i = Math.log2(Math.max(1, hz) / HZ_VON) / HZ_SPANNE * (PUNKTE - 1);
  return gemessen(i, farbe, kraft) - 5 * Math.abs(i - klemme(i, 0, PUNKTE - 1));
}
function gemessen(i, farbe, kraft) {
  const t = klemme(farbe) * 4, v = Math.min(3, Math.floor(t)), laut = klemme(kraft);
  const eine = (n) => { const [l, f] = FARBEN[n], a = gelesen(l, i); return a + (gelesen(f, i) - a) * laut; };
  return eine(v) + (eine(v + 1) - eine(v)) * (t - v);
}

/** Pegel in dB bei `hz` für die Reglerwerte `w`; `oktaven` verschiebt den Tiefpass (Hülle). Ein großer Körper klingt tiefer:
 *  Die Engine nimmt die Aufnahme eines höheren Tons und spielt sie tiefer ab (`lage` in `probenspiel.rs`). */
export function klangfarbeDb(hz, w, oktaven = 0) {
  const i = (Math.log2(hz / HZ_VON) + (w.groesse ?? 0) / 12) / HZ_SPANNE * (PUNKTE - 1);
  let db = gemessen(i, w.farbe, w.kraft);
  const tief = 1 / (1 + (hz / 280) ** 2);
  db += 20 * Math.log10((1 + 0.9 * (w.waerme ?? 0) * tief) * (1 - 0.17 * (w.waerme ?? 0)));
  const x = (hz / (w.tiefpass * 2 ** oktaven)) ** 2;
  const k = 0.7653669 * 0.18 ** klemme(w.resonanz ?? 0);
  db -= 10 * Math.log10(((1 - x) ** 2 + k * k * x) * ((1 - x) ** 2 + 3.414214 * x));
  const y = (hz / Math.max(1, w.hochpass)) ** 2;
  db += 10 * Math.log10((y * y) / ((1 - y) ** 2 + 2 * y));
  return db;
}

/** Der Ton (MIDI), an dem Männer und Frauen gleich laut sind, und die Besetzung, die ihn dorthin legt. */
export const grenzeAus = (cast) => 62 - 45 * cast;
export const castAus = (grenze) => klemme((62 - grenze) / 45, -1, 1);
/** Wie viel an diesem Ton die Frauen singen (0..1), der Rest gehört den Männern. */
export function frauenAnteil(ton, cast) {
  const x = klemme((ton - grenzeAus(cast) + 4) / 8);
  return x * x * (3 - 2 * x);
}
