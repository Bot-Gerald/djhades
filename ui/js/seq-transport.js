/**
 * Der Transportknopf des Studios als reine Entscheidung.
 *
 * Stopp geht immer. Start darf auf das Sichern warten; scheitert es, startet er trotzdem und lädt den Klang
 * aus der Datei.
 */

/** Was ein Klick auf den Transportknopf tut: Läuft eine Zeitlinie, hält er sie an, sonst startet er. */
export function seqTransportWahl({ spielend = false } = {}) {
  return spielend ? 'stopp' : 'start';
}

/**
 * Ob der Transportknopf gesperrt ist. Im Lauf nie, solange die Engine erreichbar ist: kein Auftrag, kein Entwurf, keine
 * Geste, kein fremder Stand und keine offene Aufnahme hält den Stopp auf (eine laufende Studioaufnahme wird vom Stopp
 * zum Entwurf, `seq-freie-aufnahme.js`). Start dagegen wartet auf alles, was sonst verloren ginge.
 */
export function seqTransportGesperrt({ spielend = false, verbunden = true, bedienbar = false, beschaeftigt = false,
  passend = false, fremd = false, entwurf = false, geste = false, aufnahmeOffen = false } = {}) {
  if (spielend) return !verbunden;
  return !bedienbar || beschaeftigt || !passend || fremd || entwurf || geste || aufnahmeOffen;
}

/**
 * Führt einen Transportgriff aus.
 * - `stopp`: erst `stoppen()` (seqStop und seqZeitlinieStopp), danach `nachher()` (das Sichern planen). Das Sichern
 *   wird hier nie gerufen: Es läuft hinterher über den Zeitgeber des Editors und kann den Stopp nicht aufhalten.
 */
export async function seqTransportGriff({ wahl, stoppen, klangSichern = async () => {}, starten = async () => {}, nachher = () => {} }) {
  if (wahl === 'stopp') {
    try { await stoppen(); } finally { nachher(); }
    return { tat: 'stopp', klangFehler: null };
  }
  let klangFehler = null;
  try { await klangSichern(); } catch (e) { klangFehler = e ?? Error('Klang nicht gesichert'); }
  await starten({ klangLaden: klangFehler !== null, fehler: klangFehler });
  return { tat: 'start', klangFehler };
}
