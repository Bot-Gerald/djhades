// Reine Rechnung ohne DOM, ohne Zeitgeber und ohne Wirkung beim Import: Die Seite reicht den Stand der Web-Lock-Sperren
// (`navigator.locks.query()`), ihren Bildzähler und die rAF-Zeitstempel herein und bekommt zurück, wie viele Fenster gerade
// zeichnen, mit welchem Teiler sie selbst zeichnet und ob in diesem Vsync ein Bild entsteht. Alle Fenster teilen einen
// GPU-Prozess und eine Grafikkarte: Zeichnen drei Fenster spielender Decks jedes Vsync, fehlt dem Pult die Zeit.

/** Der Anfang des Namens der Aktiv-Sperre; dahinter steht genau ein Deck `a` bis `p`. */
export const AKTIV_PRAEFIX = 'welle3d-aktiv-';
/** Ab so vielen aktiven Fenstern zeichnet jedes nur jedes zweite Vsync. */
export const GLEICHTAKT_AB = 2;
/** So viele gezeichnete Bühnenbilder in der letzten Sekunde machen ein Fenster aktiv. */
export const AKTIV_BILDER = 8;
/** So lange hält ein Fenster die Sperre nach seinem letzten aktiven Takt. */
export const AKTIV_NACHLAUF_MS = 2000;
/** So lange läuft ein Fenster nach einer Bedienung voll. */
export const BEDIENUNG_MS = 1500;

/** Der Name der Aktiv-Sperre eines Decks. */
export function aktivName(deck) {
  return `${AKTIV_PRAEFIX}${deck}`;
}

/** Ist `name` eine Aktiv-Sperre: das Präfix und dahinter genau ein Buchstabe `a` bis `p`? */
function istAktivName(name) {
  return typeof name === 'string' && name.startsWith(AKTIV_PRAEFIX) && /^[a-p]$/.test(name.slice(AKTIV_PRAEFIX.length));
}

/**
 * Wie viele Fenster gerade aktiv sind: die verschiedenen gehaltenen Aktiv-Sperren im Stand von `navigator.locks.query()`.
 * Wartende Anfragen (`pending`) zählen nicht, jeder andere Name auch nicht; ohne verwertbare Antwort 0.
 *
 * @param {{held?: Array<{name?: string}>} | null | undefined} stand
 */
export function zaehleAktive(stand) {
  const gehalten = Array.isArray(stand?.held) ? stand.held : [];
  const namen = new Set();
  for (const sperre of gehalten) if (istAktivName(sperre?.name)) namen.add(sperre.name);
  return namen.size;
}

/**
 * Der Teiler dieses Fensters: 2 (jedes zweite Vsync), wenn mindestens `GLEICHTAKT_AB` Fenster aktiv sind, dieses selbst
 * aktiv ist und niemand es gerade bedient; sonst 1.
 *
 * @param {{aktive: number, selbstAktiv: boolean, bedienung: boolean}} lage
 */
export function teilerFuer({ aktive, selbstAktiv, bedienung } = {}) {
  if (bedienung || !selbstAktiv || !(aktive >= GLEICHTAKT_AB)) return 1;
  return 2;
}

/**
 * Zeichnet das Fenster in diesem Vsync? Ja beim Teiler 1, ohne letztes gezeichnetes Bild, ohne messbaren Vsync.
 *
 * @param {{t: number, letztesT: number, teiler: number, vsyncMs: number}} lage `t` und `letztesT` sind rAF-Zeitstempel
 */
export function zeichnenJetzt({ t, letztesT, teiler, vsyncMs }) {
  if (!(teiler > 1) || !(letztesT > 0) || !Number.isFinite(vsyncMs)) return true;
  const abstand = t - letztesT;
  return !Number.isFinite(abstand) || abstand >= (teiler - 0.5) * vsyncMs;
}

/** Hat das Fenster in der letzten Sekunde mindestens `AKTIV_BILDER` Bühnenbilder gezeichnet? */
export function istAktiv(bilderJetzt, bilderVorEinerSekunde) {
  return bilderJetzt - bilderVorEinerSekunde >= AKTIV_BILDER;
}
