/**
 * Zurück und Vor, ohne das Projekt neu zu lesen.
 *
 * Die Engine nennt in ihrer Quittung, was sich am Dokument geändert hat; hier wird daraus der neue Stand. Die Form und
 * das Gegenstück in Rust stehen in `engine/src/projekt/aenderung.rs`; beide Seiten prüfen sich an derselben
 * Vertragsdatei.
 */

const FORT = Symbol('fort');
const istObjekt = x => x !== null && typeof x === 'object' && !Array.isArray(x);
const absage = satz => Error(`Die Änderung passt nicht zu diesem Stand: ${satz}`);

function aufWert(alt, vorhanden, knoten) {
  const arten = istObjekt(knoten) ? Object.keys(knoten) : [];
  if (arten.length !== 1) throw absage('Ein Knoten trägt genau eine Art.');
  if (arten[0] === 'wert') return knoten.wert;
  if (!vorhanden) throw absage(`„${arten[0]}“ auf etwas, das es hier nicht gibt.`);
  switch (arten[0]) {
    case 'fehlt': return FORT;
    case 'felder': return aufObjekt(alt, knoten.felder);
    case 'liste': return aufListe(alt, knoten.liste);
    default: throw absage(`unbekannter Knoten „${arten[0]}“.`);
  }
}

function aufObjekt(alt, felder) {
  if (!istObjekt(alt) || !istObjekt(felder)) throw absage('Felder ohne Objekt.');
  const aus = {...alt};
  for (const [name, knoten] of Object.entries(felder)) {
    // Eine Zuweisung an diesen Namen träfe den Prototyp statt eines Felds.
    if (name === '__proto__') throw absage('ein Feldname, den es nicht geben darf.');
    const neu = aufWert(alt[name], Object.hasOwn(alt, name), knoten);
    if (neu === FORT) delete aus[name]; else aus[name] = neu;
  }
  return aus;
}

/** Erst fort, was `weg` nennt, dann ändern, dann einsetzen: Ein neuer Eintrag nennt den Platz, an dem er danach steht. */
function aufListe(alt, liste) {
  if (!Array.isArray(alt) || !istObjekt(liste)) throw absage('Einträge ohne Liste.');
  const weg = new Set(liste.weg ?? []), aendern = new Map(Object.entries(liste.aendern ?? {}));
  const bleibt = [];
  for (const eintrag of alt) {
    const id = eintrag?.id;
    if (typeof id !== 'string') throw absage('ein Eintrag ohne Kennung.');
    if (weg.delete(id)) continue;
    const knoten = aendern.get(id);
    if (knoten === undefined) { bleibt.push(eintrag); continue; }
    aendern.delete(id);
    const neu = aufWert(eintrag, true, knoten);
    if (neu === FORT) throw absage('Ein Eintrag verschwindet nur über „weg“.');
    bleibt.push(neu);
  }
  if (weg.size || aendern.size) throw absage('Es nennt Einträge, die hier fehlen.');
  const {anzahl, neu = [], folge} = liste;
  // Die Länge danach ist die Kontrolle: Ein Stand mit einem Eintrag zu viel oder zu wenig fällt auf.
  if (anzahl !== bleibt.length + neu.length) throw absage('die Länge der Liste stimmt nicht.');
  const aus = [];
  let n = 0, b = 0;
  while (aus.length < anzahl) {
    if (n < neu.length && neu[n][0] === aus.length) aus.push(neu[n++][1]);
    else if (b < bleibt.length) aus.push(bleibt[b++]);
    else throw absage('Ein neuer Eintrag hat keinen Platz.');
  }
  if (!folge) return aus;
  const nachId = new Map(aus.map(e => [e?.id, e]));
  const geordnet = folge.map(id => {
    const eintrag = nachId.get(id);
    if (!nachId.delete(id)) throw absage('Die Reihenfolge nennt einen Eintrag, der hier fehlt.');
    return eintrag;
  });
  if (nachId.size) throw absage('Die Reihenfolge nennt nicht alle Einträge.');
  return geordnet;
}

/** Der neue Stand aus `projekt` und dem Feld `aenderung` der Quittung. `projekt` bleibt unberührt. */
export function aenderungAnwenden(projekt, aenderung) {
  if (!istObjekt(aenderung?.felder)) throw absage('Es fehlen die Felder.');
  return aufObjekt(projekt, aenderung.felder);
}
