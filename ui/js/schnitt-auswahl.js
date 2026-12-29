/**
 * Die Auswahl der Schnittfläche — eine Quelle der Wahrheit, ohne DOM.
 *
 * Hier stehen die Regeln: Was macht ein Klick, was macht Strg, was macht Umschalt,
 * was macht ein Rahmen.
 *
 * Alles als reine Funktionen über einem einfachen Zustand — kein `document`, kein
 * `Set` im Modul, keine Zeichnung.
 */

/**
 * Die Gesten der Auswahl — die eine Tabelle, aus der jeder Hilfetext kommt.
 *
 * Eine Hilfe, die ein Modifizierer falsch nennt, schickt jeden, der ihr glaubt,
 * zur falschen Taste.
 *
 * Die Kürzelkarte und die Sätze in `schnitt.js` lesen von hier — es gibt keine
 * zweite Fassung, die veralten könnte.
 */
export const AUSWAHL_GESTEN = [
  { schluessel: 'ersetzen', taste: 'Klick', modifier: {}, was: 'Nur diesen Clip wählen' },
  {
    schluessel: 'umschalten',
    taste: 'Strg + Klick',
    modifier: { strg: true },
    was: 'Einen Clip dazuwählen oder abwählen',
  },
  {
    schluessel: 'bereich',
    taste: 'Umschalt + Klick',
    modifier: { umschalt: true },
    was: 'Alles vom Anker bis hierher wählen — ein Rechteck aus Spuren und Zeit',
  },
  { schluessel: 'rahmen', taste: 'Rahmen ziehen', modifier: {}, was: 'Alles im Rahmen wählen' },
  {
    schluessel: 'rahmenPlus',
    taste: 'Strg + Rahmen ziehen',
    modifier: { strg: true },
    was: 'Alles im Rahmen zur Auswahl dazunehmen',
  },
  { schluessel: 'alle', taste: 'Strg + A', modifier: { strg: true }, was: 'Alle Clips wählen' },
  { schluessel: 'leeren', taste: 'Esc', modifier: {}, was: 'Die Auswahl aufheben' },
];

/** Die Zeile einer Geste — oder `undefined`. */
export function auswahlGeste(schluessel) {
  return AUSWAHL_GESTEN.find((g) => g.schluessel === schluessel);
}

/** Der leere Zustand — nichts gewählt, kein Anker. */
export function leeren() {
  return { ids: [], anker: null };
}

/** Doppelte weg, Reihenfolge bleibt. */
function eindeutig(ids) {
  const gesehen = new Set();
  const raus = [];
  for (const id of ids) {
    if (typeof id !== 'string' || !id || gesehen.has(id)) continue;
    gesehen.add(id);
    raus.push(id);
  }
  return raus;
}

/**
 * Nimmt entgegen, was hereinkommt, und macht daraus einen gültigen Zustand.
 *
 * Nachsichtig an der Grenze, streng im Innern. Der Aufrufer reicht auch
 * `null`, ein `Set` oder ein Feld mit Löchern herein; ab hier ist es ein
 * Feld aus Zeichenketten mit einem Anker, der wirklich darin steht.
 */
function sauber(zustand) {
  const roh = zustand && zustand.ids ? [...zustand.ids] : [];
  const ids = eindeutig(roh);
  const anker = zustand && typeof zustand.anker === 'string' && ids.includes(zustand.anker)
    ? zustand.anker
    : (ids[0] ?? null);
  return { ids, anker };
}

/**
 * @param {{ids:string[], anker:string|null}} zustand
 * @param {Array<{id:string}>} clips Was es gibt.
 */
export function beschneiden(zustand, clips) {
  const da = new Set((clips || []).map((c) => c && c.id));
  const jetzt = sauber(zustand);
  const ids = jetzt.ids.filter((id) => da.has(id));
  return {
    ids,
    anker: ids.includes(jetzt.anker) ? jetzt.anker : (ids[0] ?? null),
  };
}

/** Uebertraegt eine bestehende Auswahl nur ueber explizite, eindeutige Clip-Aliase. */
export function clipAliaseUebernehmen(zustand, aliase, clips) {
  const jetzt = sauber(zustand);
  const liste = Array.isArray(clips) ? clips : [];
  const zielZaehler = new Map();
  for (const clip of liste) {
    if (typeof clip?.id === 'string') zielZaehler.set(clip.id, (zielZaehler.get(clip.id) || 0) + 1);
  }
  const zeilen = Array.isArray(aliase) ? aliase : [];
  const altZaehler = new Map();
  const neuZaehler = new Map();
  for (const eintrag of zeilen) {
    if (typeof eintrag?.legacyId !== 'string' || !eintrag.legacyId
      || typeof eintrag?.canonicalId !== 'string' || !eintrag.canonicalId) continue;
    altZaehler.set(eintrag.legacyId, (altZaehler.get(eintrag.legacyId) || 0) + 1);
    neuZaehler.set(eintrag.canonicalId, (neuZaehler.get(eintrag.canonicalId) || 0) + 1);
  }
  const zuordnung = new Map();
  for (const eintrag of zeilen) {
    if (typeof eintrag?.legacyId !== 'string' || typeof eintrag?.canonicalId !== 'string') continue;
    if (altZaehler.get(eintrag.legacyId) !== 1 || neuZaehler.get(eintrag.canonicalId) !== 1
      || zielZaehler.get(eintrag.canonicalId) !== 1) continue;
    zuordnung.set(eintrag.legacyId, eintrag.canonicalId);
  }
  const ids = jetzt.ids.map((id) => zielZaehler.get(id) === 1 ? id : (zuordnung.get(id) || id));
  const anker = jetzt.anker
    ? (zielZaehler.get(jetzt.anker) === 1 ? jetzt.anker : (zuordnung.get(jetzt.anker) || jetzt.anker))
    : null;
  return beschneiden({ ids, anker }, liste);
}

/**
 * Der Umschalt-Bereich: ein Rechteck aus Anker und Ziel, in Spuren und
 * in der Zeit.
 *
 * @param {Array<{id:string, spur:number, startTakt:number, laengeTakte:number}>} clips
 * @param {string} vonId Der Anker.
 * @param {string} bisId Das angeklickte Ziel.
 * @returns {string[]} Kennungen, nach Spur und Startzeit geordnet.
 */
export function bereich(clips, vonId, bisId) {
  const liste = clips || [];
  const a = liste.find((c) => c && c.id === vonId) || null;
  const b = liste.find((c) => c && c.id === bisId) || null;
  if (!a || !b) return b ? [b.id] : [];
  const spurVon = Math.min(a.spur, b.spur);
  const spurBis = Math.max(a.spur, b.spur);
  const taktVon = Math.min(a.startTakt, b.startTakt);
  const taktBis = Math.max(a.startTakt + a.laengeTakte, b.startTakt + b.laengeTakte);
  return liste
    .filter((c) => c && c.spur >= spurVon && c.spur <= spurBis
      && c.startTakt < taktBis && c.startTakt + c.laengeTakte > taktVon)
    .slice()
    .sort((x, y) => (x.spur - y.spur) || (x.startTakt - y.startTakt))
    .map((c) => c.id);
}

/**
 * Ein Klick auf eine Kachel — oder mit `id === null` ins Leere.
 *
 * | Geste | Wirkung |
 * |---|---|
 * | Klick | nur dieser, er wird Anker |
 * | Strg-Klick | umschalten; kommt einer dazu, wird er der Anker |
 * | Umschalt-Klick | Bereich vom Anker bis hierher, der Anker bleibt stehen |
 * | Klick ins Leere | leeren |
 *
 * Strg nimmt auch den letzten weg. Ein Klick ins Leere und die Esc-Taste leeren
 * ausdrücklich; ein Strg-Klick, der trotzdem hängen bleibt, wäre die Ausnahme, die
 * man sich merken muss.
 */
export function klick(zustand, id, taste = {}, clips = []) {
  const jetzt = sauber(zustand);
  if (typeof id !== 'string' || !id) return leeren();

  if (taste.umschalt && jetzt.anker) {
    const ids = bereich(clips, jetzt.anker, id);
    if (!ids.length) return { ids: [id], anker: id };
    return { ids, anker: jetzt.anker };
  }

  if (taste.strg) {
    if (jetzt.ids.includes(id)) {
      const ids = jetzt.ids.filter((x) => x !== id);
      return { ids, anker: ids.includes(jetzt.anker) ? jetzt.anker : (ids[0] ?? null) };
    }
    return { ids: [...jetzt.ids, id], anker: id };
  }

  return { ids: [id], anker: id };
}

/**
 * Das Ergebnis eines Auswahlrahmens.
 *
 * Ohne Strg ersetzt er, mit Strg ergänzt er. Der Anker bleibt
 * stehen, solange er noch drin ist — wer mit Strg dazuzieht, verschiebt
 * nicht nebenbei, was „teilen" meint.
 *
 * @param {{ids:string[], anker:string|null}} zustand Der Stand vor dem Aufziehen.
 * @param {string[]} ids Was der Rahmen berührt.
 */
export function marquee(zustand, ids, taste = {}) {
  const jetzt = sauber(zustand);
  const getroffen = eindeutig(ids || []);
  if (!taste.strg) {
    return { ids: getroffen, anker: getroffen[0] ?? null };
  }
  const zusammen = eindeutig([...jetzt.ids, ...getroffen]);
  return {
    ids: zusammen,
    anker: zusammen.includes(jetzt.anker) ? jetzt.anker : (zusammen[0] ?? null),
  };
}

/** Strg+A: alles, was da ist. */
export function alle(zustand, clips) {
  const jetzt = sauber(zustand);
  const ids = eindeutig((clips || []).map((c) => c && c.id));
  return { ids, anker: ids.includes(jetzt.anker) ? jetzt.anker : (ids[0] ?? null) };
}

/** Die Gegenmenge. */
export function umkehren(zustand, clips) {
  const jetzt = sauber(zustand);
  const drin = new Set(jetzt.ids);
  const ids = eindeutig((clips || []).map((c) => c && c.id)).filter((id) => !drin.has(id));
  return { ids, anker: ids.includes(jetzt.anker) ? jetzt.anker : (ids[0] ?? null) };
}

/** Der eine Clip, den alles meint, was genau einen braucht. */
export function anker(zustand) {
  return sauber(zustand).anker;
}

/**
 * Was in der Standzeile steht: „3 Clips gewählt · 2 Spuren".
 *
 * Die Spurenzahl steht dabei, weil sie die Frage beantwortet, die man bei
 * einem Rahmen wirklich hat: Habe ich nur diese eine Bahn erwischt oder
 * schon die darunter? Bei einer Spur bleibt sie weg — sie wäre dann keine
 * Auskunft, sondern Füllung.
 */
export function zaehlText(zustand, clips) {
  const jetzt = beschneiden(zustand, clips);
  const n = jetzt.ids.length;
  if (!n) return 'Nichts gewählt';
  const drin = new Set(jetzt.ids);
  const spuren = new Set(
    (clips || []).filter((c) => c && drin.has(c.id)).map((c) => c.spur),
  );
  const kern = `${n} Clip${n === 1 ? '' : 's'} gewählt`;
  return spuren.size > 1 ? `${kern} · ${spuren.size} Spuren` : kern;
}
