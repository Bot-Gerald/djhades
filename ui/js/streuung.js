// Die Streuung hinter Körnung, Sternen, Funken und ruhigem Rauschen: Zu einer Stelle gehört immer derselbe Zufallswert von
// 0 bis unter 1, auf jeder Grafik und in jedem Browser derselbe.
//
// Eigene Rechnung: zweimal die hohen Bits auf die niedrigen legen und malnehmen, alles in 32 Bit.
export const FAKTOREN = Object.freeze([0xadefc9df, 0xadcbcb1d, 0xe40c020d]);

/** Mischt 32 Bit so durch, dass jedes Eingangsbit jedes Ausgangsbit umwerfen kann. */
export function misch(h) {
  let x = h >>> 0;
  x = Math.imul(x ^ (x >>> 16), FAKTOREN[1]);
  x = Math.imul(x ^ (x >>> 15), FAKTOREN[2]);
  return (x ^ (x >>> 16)) >>> 0;
}

/** Der Zufallswert zur ganzen Zahl `i`, 0 bis unter 1. */
export const streuwert = (i) => (misch(Math.imul(i, FAKTOREN[0]) + 1) >>> 8) / 16777216;
