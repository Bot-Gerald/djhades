/**
 * Arbeit mit gesperrten Knöpfen, ohne dass der Fokus auf <body> fällt.
 *
 * Wird ein Knopf gesperrt, während er den Fokus hat, legt der Browser den Fokus auf
 * <body>.
 *
 * `fokusParken(ausloeser, platz)` legt den Fokus für die Dauer der Arbeit auf einen
 * ruhigen Platz in der Nähe (die Karte oder den Dialog, `tabIndex = -1`) und gibt
 * eine Funktion zurück, die ihn danach zurückbringt.
 *
 * @param {HTMLElement|null|undefined} ausloeser der Knopf, der die Arbeit begann
 * @param {HTMLElement|null|undefined} platz ein Behälter, der den Fokus solange hält
 * @returns {() => void}
 */
export function fokusParken(ausloeser, platz) {
  const dok = globalThis.document;
  const hatte = !!ausloeser && dok?.activeElement === ausloeser;
  if (hatte && platz?.focus) {
    if (!platz.hasAttribute?.('tabindex')) platz.tabIndex = -1;
    platz.focus({preventScroll: true});
  }
  return () => {
    if (!hatte) return;
    const jetzt = dok?.activeElement;
    if (jetzt && jetzt !== platz && jetzt !== dok.body) return;
    if (ausloeser.isConnected && !ausloeser.disabled) ausloeser.focus({preventScroll: true});
    else if (platz?.isConnected && jetzt !== platz) platz.focus({preventScroll: true});
  };
}
