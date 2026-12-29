// Eine Aufnahme wählen: Das Fenster mit Suche, eigenen Aufnahmen und Bibliothek gehört der Pultseite
// (`index.js`, dieselbe Wahl wie bei den Sample-Knöpfen des Racks). Ein Gerät im Studio bittet hier darum.
let oeffner = null;

/** Die Pultseite meldet ihr Fenster an. */
export function setzeAufnahmewahl(fn) { oeffner = fn; }
export const aufnahmewahlDa = () => oeffner !== null;
export function aufnahmeTitel(name) {
  const t = /^kokytos-\d{4}-(\d\d)-(\d\d)-(\d\d)-(\d\d)-\d\d(-mikro|-rechner)?$/.exec(String(name).replace(/\.wav$/i, ''));
  return t ? `${t[5] === '-rechner' ? 'Vom Rechner' : 'Aufnahme'} ${t[2]}.${t[1]}., ${t[3]}:${t[4]}` : String(name);
}
/** Ob die Suche diese Aufnahme meint: jedes Wort steht im Dateinamen oder in dem, was die Liste zeigt. */
export function aufnahmePasst(name, suche) {
  const text = `${name} ${aufnahmeTitel(name)}`.toLowerCase();
  return String(suche).toLowerCase().split(/\s+/).every((wort) => text.includes(wort));
}
/** @param {{ knopf: HTMLElement, titel: string, waehle: (wahl: { pfad: string, name: string, bpm: number, eigene?: boolean }) => void }} bitte */
export const waehleAufnahme = (bitte) => oeffner?.(bitte);
