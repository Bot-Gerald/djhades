// Die Seite legt im Browser nichts ab. Was die Module des Programms sich merken wollen (Lage der Fenster, welches Mikrofon, eigene Klänge),
// steht hier und gilt, solange die Seite offen ist.
const zettel = new Map();
export const fluechtig = {
  getItem: (name) => zettel.get(name) ?? null,
  setItem(name, wert) { zettel.set(name, String(wert)); },
  removeItem(name) { zettel.delete(name); },
};
