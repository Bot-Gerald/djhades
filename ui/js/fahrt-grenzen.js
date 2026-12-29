// Die Grenzen der Engine für Fahrten (`engine/src/projekt/planung/bindung.rs`, geprüft in `projekt/validation.rs`). Ohne
// eigene Importe: `effekt-fahrt.js`, `fahrt-rechnung.js` und `seq-fahrt-modell.js` brauchen sie alle und lesen einander.

/** So viele Punkte trägt eine Fahrt höchstens, am Gerät wie am Effekt (`FAHRT_PUNKTE_MAX`). */
export const PUNKTE_MAX = 2048;
/** So viele eingeschaltete Fahrten trägt ein Muster, je für Geräte und für Effekte (`FAHRT_BAHNEN_JE_MUSTER_MAX`). */
export const BAHNEN_MAX = 32;
