/**
 * Was das Mausrad über einem Regler tut: die eine Stelle dafür.
 *
 * Mit Strg, oder mitten in einem Zug mit gedrückter Taste, stellt es den Regler unter dem Zeiger, und die Seite wird dabei
 * nicht größer.
 *
 * Ein Touchpad schickt sein Kneifen als viele kleine Strg-Räder.
 */
const SCHRITT = 100, RASTE_AB = 50, PAUSE_MS = 400;

/** Mit Umschalt stellt jede Hand gleich fein, ein Zehntel des Wegs: am Knopf, am Fader, im Bild, in der Bahn. */
export const FEIN = 0.1;

/** Will die Hand mit diesem Rad etwas stellen? Sonst gehört es der Fläche darunter. */
export const stelltMitRad = (e) => !!e.ctrlKey || (e.buttons ?? 0) !== 0;

/** Sammelt den Weg des Rads. Antwortet mit ganzen Schritten: aufwärts positiv, 0 solange der Weg nicht reicht. */
export function erstelleRadweg() {
  let rest = 0, zuletzt = 0, ziel = null;
  return (e, wohin = null) => {
    // Chrome macht aus Umschalt+Rad ein waagerechtes Rad; die Feinstufe soll trotzdem wirken.
    const roh = e.deltaY || (e.shiftKey ? e.deltaX : 0) || 0, weg = -roh * (e.deltaMode === 1 ? 33 : 1);
    const jetzt = e.timeStamp ?? 0;
    if (wohin !== ziel || jetzt - zuletzt > PAUSE_MS || weg * rest < 0) rest = 0;
    ziel = wohin; zuletzt = jetzt;
    if (Math.abs(weg) >= RASTE_AB) { rest = 0; return Math.sign(weg) * Math.max(1, Math.round(Math.abs(weg) / SCHRITT)); }
    rest += weg;
    const schritte = Math.trunc(rest / SCHRITT);
    rest -= schritte * SCHRITT;
    return schritte;
  };
}

/** Strg+Plus und Minus bleiben. */
export function ohneSeitenzoom(flaeche) {
  flaeche.addEventListener('wheel', (e) => { if (e.ctrlKey) e.preventDefault(); }, { passive: false });
}
