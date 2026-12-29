/** Eine echte Startflanke je Deck; der erste Bericht nach Verbindung startet keine Aufnahme. */
export function aufnahmeAutostart() {
  let vorher = null, wartet = null;
  return {
    reset() { vorher = null; wartet = null; },
    // Eine Annahme kann vor dem ersten aktualisierten Audiobericht eintreffen.
    // Erfolg bleibt bis aufnahmeLaeuft gesperrt; nur eine eigene Absage gibt sofort frei.
    antwort(e) { if (wartet !== null && e.id === wartet && e.type === 'error') wartet = null; },
    pruefe(decks, aktiv, aufnahmeLaeuft) {
      const jetzt = new Map((decks ?? []).filter(d => d?.deck).map(d => [d.deck, d.laeuft === true]));
      const flanke = vorher !== null && [...jetzt].some(([deck, laeuft]) => laeuft && vorher.get(deck) === false);
      vorher = jetzt;
      if (aufnahmeLaeuft) wartet = null;
      return aktiv && !aufnahmeLaeuft && wartet === null && flanke;
    },
    gesendet(id) { wartet = id; },
  };
}
