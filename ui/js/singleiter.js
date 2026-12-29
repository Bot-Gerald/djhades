// Leitern und Harmonien, wie der Stimmkern sie rechnet (`analyze/stimme/kern.rs`): für Kokytos und für das Stimmfenster im
// Schnitt. Rechnet ohne Browser; Töne sind MIDI mit Bruchteil.
/** Die Leitern in der Reihenfolge des Stimmkerns (`LEITERN` in `kern.rs`). */
export const SINGLEITERN = Object.freeze([[0, 2, 3, 5, 7, 8, 10], [0, 2, 4, 5, 7, 9, 11], [0, 2, 3, 5, 7, 8, 11], [0, 1, 3, 5, 7, 8, 10], [0, 2, 3, 5, 7, 9, 10], [0, 3, 5, 7, 10], [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]]);
/** Die Harmonien in der Reihenfolge des Stimmkerns (`HARMONIEN`), in Schritten der Leiter; die erste Stimme ist die Aufnahme. */
export const SINGHARMONIEN = Object.freeze([[0], [0, 2], [0, 4], [0, 2, 4], [0, 2, 4, -7], [0, -7, 7], [0, 2, -3, -7], [0, -5]]);
/** Harmonien laufen in sieben Stufen: je Leiter die, aus der sie zählen (`MUTTER`). */
export const MUTTERLEITERN = Object.freeze([0, 1, 2, 3, 4, 0, 0]);
/** Der Ton `schritte` Stufen neben `ton`, wie der Stimmkern ihn rechnet (`harmonieton` in `kern.rs`). */
export function harmonieton(leiter, grund, ton, schritte) {
  if (schritte % 7 === 0) return ton + schritte / 7 * 12;
  const l = SINGLEITERN[MUTTERLEITERN[leiter] ?? 0], okt = Math.floor((ton - grund + 0.01) / 12), rest = ton - grund - okt * 12;
  let i = 0;
  l.forEach((s, k) => { if (Math.abs(rest - s) < Math.abs(rest - l[i])) i = k; });
  const k = i + schritte;
  return grund + okt * 12 + Math.floor(k / 7) * 12 + l[((k % 7) + 7) % 7];
}
/** Der nächste Ton der Leiter; an `alt`, dem laufenden, hält der Kern ein wenig fest (0: keiner). */
export function leiterton(stufen, grund, n, alt = 0) {
  const okt = Math.floor((n - grund) / 12) * 12 + grund;
  let best = Infinity, ziel = Math.round(n);
  for (const s of [...stufen, 12, stufen.at(-1) - 12]) { const d = Math.abs(n - okt - s); if (d < best) { best = d; ziel = okt + s; } }
  return alt > 0 && Math.abs(n - alt) < best + 0.3 ? alt : ziel;
}
