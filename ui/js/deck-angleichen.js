// „Angleichen“ am Trim: Ein Titel kommt so laut ins Pult wie das, was gerade klingt.
//
// Gemessen wird die Datei über `/schnitt-lautheit`, nicht das laufende Signal: Dann zählen EQ, Fader und die Stelle im Titel
// nicht mit.

/** So lang ist das Fenster in Sekunden; mehr misst die Engine bei 48 kHz nicht am Stück (`ANALYSE_FENSTER_FRAMES_MAX`). */
export const MESS_S = 90;
/** Das Ziel ohne ein anderes Deck: `ZIEL_LUFS_VORGABE` der Engine. Fast jeder Clubtitel liegt darüber, wird also leiser gestellt;
 * zwei so gestellte Decks haben zusammen noch Luft. */
export const ZIEL_LUFS = -14;
/** Nach oben höchstens so viel: Ein leiser Titel hat trotzdem volle Spitzen. Nach unten gilt die Grenze der Engine. */
export const HOCH_DB = 6, TIEF_DB = -12;

/** Die Mitte des Titels: Am Anfang steht oft ein leises Intro. */
export function messBereich(dauerS) {
  const von = Math.max(0, (dauerS - MESS_S) / 2) || 0;
  return { vonS: von, bisS: von + (dauerS > 0 ? Math.min(MESS_S, dauerS) : MESS_S) };
}

/** Lautheit der Titelmitte in LUFS; wirft mit einem Satz, wenn es keine gibt. */
export async function messeTitel({ pfad, dauerS }, { holen, token }) {
  const { vonS, bisS } = messBereich(dauerS);
  const antwort = await holen(`/schnitt-lautheit?pfad=${encodeURIComponent(pfad)}&von_s=${vonS}&bis_s=${bisS}&token=${encodeURIComponent(token)}`);
  if (!antwort.ok) throw new Error(`Messen ging nicht (${antwort.status})`);
  const { integriertLufs } = await antwort.json();
  if (!Number.isFinite(integriertLufs)) throw new Error('Zu leise zum Messen');
  return integriertLufs;
}

/**
 * Der Trim, mit dem `titel` so laut ist wie `anderes` samt dessen Trim, ohne anderes Deck `ZIEL_LUFS`.
 * @param {{ titel: {pfad: string, dauerS: number}, anderes?: {name: string, pfad: string|null, dauerS: number, trimDb: () => number}|null, messe: Function }} w
 * @returns {Promise<{db: number, satz: string}>}
 */
export async function angleichTrim({ titel, anderes = null, messe }) {
  // Lässt sich das andere Deck nicht messen, wäre jeder feste Wert geraten: Dann bleibt der Trim.
  if (anderes && !anderes.pfad) throw new Error(`Deck ${anderes.name} lässt sich nicht messen: Titel aus der Bibliothek laden`);
  const ist = await messe(titel);
  const ziel = anderes ? await messe(anderes) + anderes.trimDb() : ZIEL_LUFS;
  const roh = ziel - ist, db = Math.round(Math.max(TIEF_DB, Math.min(HOCH_DB, roh)) * 10) / 10;
  const grenze = roh > HOCH_DB ? ', lauter geht nicht' : roh < TIEF_DB ? ', leiser geht nicht' : '';
  return { db, satz: `${anderes ? `Angeglichen an Deck ${anderes.name}` : `Angeglichen auf −${-ZIEL_LUFS} LUFS`}${grenze}` };
}
