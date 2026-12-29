// Ein Kontext wird über die vorhandenen Anzeigen verarbeitet. Wiederholte
// Metadaten sind ein Abgleich und keine neue Lade-/Startquittung.
export function kontextEreignisse(nachricht, gesehen) {
  const snapshot = nachricht.type === 'kontext';
  const eingang = snapshot ? nachricht.ereignisse : [nachricht];
  if (!Array.isArray(eingang)) return [];
  const aus = [];
  for (const e of eingang) {
    if (!e || typeof e !== 'object') continue;
    // Der Container darf ausschließlich lesende Zustandsmeldungen tragen.
    if (snapshot && !['trackLoaded', 'seqZeitlinie', 'status'].includes(e.type)) continue;
    const schluessel = e.type === 'trackLoaded' ? `track:${e.deck}`
      : e.type === 'seqZeitlinie' ? `seq:${e.adresse}` : null;
    if (schluessel) {
      // Quittungsnummer und Ursprung gehören nicht zur Metadatenidentität.
      const { id, sessionId, ...inhalt } = e;
      const text = JSON.stringify(inhalt);
      const vorher = gesehen.get(schluessel);
      const folge = e.type === 'trackLoaded' ? e.track?.generation : e.transportRevision;
      const aelter = Number.isSafeInteger(folge) && Number.isSafeInteger(vorher?.folge) && folge < vorher.folge;
      if (snapshot && (vorher?.text === text || aelter)) continue;
      // Eine späte direkte Antwort muss ihren Empfänger noch erreichen, darf
      // aber den bereits neueren Metadatenabgleich nicht zurücksetzen.
      if (!aelter) gesehen.set(schluessel, { text, folge });
    }
    aus.push(snapshot && e.type !== 'status' ? { ...e, id: 0, sessionId: undefined } : e);
  }
  return aus;
}
