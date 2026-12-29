/**
 * Das Ziel-Deck der Pulttasten.
 *
 * Die Tasten `1 … 8`, `C`, `O`, `Y`, Komma und Punkt brauchen ein Deck, auf das sie wirken. Eines
 * Tastenpaares je Deck bräuchte es bei sechzehn Decks einunddreißig Belegungen; ein Ziel braucht eine.
 */

/** Wie weit der Pitch-Bend das Tempo verschiebt, in Prozent des Originaltempos. */
export const BEND_PROZENT = 4;

export const BEND_HOECHSTENS_MS = 4000;

/**
 * @param {string} [vorgabe] das Deck, bevor jemand eines gewählt hat
 * @returns {{ aktuell: () => string, setze: (deck: string|null|undefined) => boolean,
 *   beiAenderung: (fn: (deck: string) => void) => () => void }}
 */
export function erzeugeZiel(vorgabe = 'a') {
  let deck = vorgabe;
  const hoerer = new Set();
  return {
    aktuell: () => deck,
    /** @returns {boolean} ob sich das Ziel geändert hat */
    setze(neu) {
      if (!neu || neu === deck) return false;
      deck = neu;
      for (const fn of hoerer) fn(deck);
      return true;
    },
    beiAenderung(fn) {
      hoerer.add(fn);
      return () => hoerer.delete(fn);
    },
  };
}

/** Das Deck, in dessen Karte `ziel` liegt, oder `null`. */
export function deckAusZiel(ziel) {
  const karte = ziel?.closest?.('.deck[data-deck]');
  return karte ? karte.dataset.deck : null;
}

/**
 * Das Tempo, das ein Bend setzt: das Basistempo plus oder minus `BEND_PROZENT`.
 * Das Basistempo bleibt unverändert beim Deck; beim Loslassen geht genau dieser Wert zurück.
 * @param {number} basis Prozent gegenüber dem Original
 * @param {number} richtung -1 langsamer, +1 schneller
 */
export function bendTempo(basis, richtung) {
  return basis + (richtung < 0 ? -BEND_PROZENT : BEND_PROZENT);
}
