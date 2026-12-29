// Der Zufall je Note: dieselbe Rechnung wie `engine/src/projekt/planung/wurf.rs`. Darum zeigt die Oberfläche schon im Stand,
// in welcher Runde eine Note klingt, und „Runde behalten“ schreibt genau die Noten, die man gehört hat.

/** Ab hier klingt eine Note immer. */
export const SICHER = 100;
/** Die Runden, die man wählen kann; `null` heißt jede. */
export const RUNDEN_WAHL = Object.freeze([null, [1, 2], [2, 2], [1, 4], [2, 4], [3, 4], [4, 4], [8, 8]]);

export const chanceVon = note => note?.chance ?? SICHER;
/** Kann eine Runde diese Note auslassen? */
export const hatZufall = note => chanceVon(note) < SICHER || !!note?.runde;
/** „2:4“ heißt: in der zweiten von je vier Runden. Leer, wenn die Note keine Runde nennt. */
export const rundeText = note => (note?.runde ? `${note.runde.a}:${note.runde.b}` : '');
/** Leer, wenn die Note immer klingt. */
export const zufallSatz = note => `${chanceVon(note) < SICHER ? `, ${chanceVon(note)} Prozent` : ''}${note?.runde ? `, Runde ${note.runde.a} von ${note.runde.b}` : ''}`;
/** Der Strich im gestrichelten Rand einer solchen Note, von sechs Pixeln: der Anteil der Runden, in denen sie klingt. */
export const strichLaenge = (chance, b = 1) => Math.max(1, Math.min(5, Math.round(chance / SICHER / (b || 1) * 6)));

/** Kennung und Saat zu einer Zahl. */
function kern(id, saat) {
  let h = 0x811C9DC5;
  for (let i = 0; i < id.length; i++) h = Math.imul(h ^ id.charCodeAt(i), 0x01000193);
  return Math.imul(h, 0xC2B2AE3D) ^ Math.imul(saat >>> 0, 0x9E3779B1);
}

/** `chance` und `a:b` stehen einzeln, damit auch ein Bild ohne Note fragen kann. */
export function trifft(id, chance, a, b, saat, runde) {
  if (b > 1 && runde % b + 1 !== a) return false;
  if (chance >= SICHER) return true;
  let z = kern(id, saat) ^ Math.imul(runde, 0x85EBCA77);
  z ^= z >>> 15; z = Math.imul(z, 0x2C1B3C6D);
  z ^= z >>> 12; z = Math.imul(z, 0x297A2D39);
  z ^= z >>> 15;
  // Beide Seiten passen ganzzahlig in eine Zahl: kein Rundungsfehler gegenüber der Engine.
  return (z >>> 0) * 100 < chance * 4294967296;
}
export const klingt = (note, saat, runde) => trifft(note.id, chanceVon(note), note.runde?.a ?? 1, note.runde?.b ?? 1, saat, runde);

/**
 * Die Note mit anderer Chance oder Runde. Was „immer“ heißt, steht nicht im Projekt. Die Felder stehen in der Reihenfolge
 * der Engine am Ende.
 */
export function mitZufall(note, neu) {
  const {chance: alteChance, runde: alteRunde, ...rest} = note;
  const chance = Math.round(neu.chance ?? alteChance ?? SICHER), runde = neu.runde === undefined ? alteRunde : neu.runde;
  return {...rest, ...(chance < SICHER ? {chance: Math.max(1, chance)} : {}), ...(runde ? {runde: {a: runde.a, b: runde.b}} : {})};
}

export const festeRunde = (noten, saat, runde) => noten.filter(n => klingt(n, saat, runde))
  .map(n => (hatZufall(n) ? mitZufall(n, {chance: SICHER, runde: null}) : n));

/** Eine neue Saat, 32 Bit wie in der Engine. */
export const neueSaat = () => crypto.getRandomValues(new Uint32Array(1))[0];

/** Chance relativ (`d`), absolut (`wert`) oder je Note (`werte`: Kennung → Chance), 1 bis 100. Nur geänderte Noten. */
export function chanceAendern(noten, {d = 0, wert = null, werte = null} = {}) {
  const raus = [];
  for (const n of noten) {
    const alt = chanceVon(n), chance = Math.min(SICHER, Math.max(1, Math.round(werte?.get(n.id) ?? wert ?? alt + d)));
    if (chance !== alt) raus.push(mitZufall(n, {chance}));
  }
  return raus;
}
/** Setzt die Runde (`[a, b]`, `null` = jede). Nur geänderte Noten. */
export function rundeAendern(noten, wahl) {
  const soll = wahl ? wahl.join(':') : '';
  return noten.filter(n => rundeText(n) !== soll).map(n => mitZufall(n, {runde: wahl ? {a: wahl[0], b: wahl[1]} : null}));
}
