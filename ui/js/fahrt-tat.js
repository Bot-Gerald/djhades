// Die eine Tat für Fahrten. Editor, „Behalten“, Fahrtschleife, „Schleife beenden“ und die Kopie in ein anderes Muster formen
// denselben Rumpf.
import { tickVonZeit } from './fahrt-abschnitt.js';

/** Beide Vermerke als eigene Fassung: `laengen` und `vorher`, je Kennung einer Bahn. */
export const vermerke = (projekt) => ({
  laengen: { ...projekt?.extensions?.fahrtschleifen }, vorher: { ...projekt?.extensions?.fahrtVorher },
});

/** Die Kennungen, die ein anderes Muster benutzt. */
export const anderswo = (projekt, musterId) => new Set(projekt.patterns.flatMap((m) => (m.id === musterId ? [] : m.automationIds ?? [])));

const gleichePunkte = (a, b) => a === b || a.length === b.length && a.every((q, i) => tickVonZeit(q.at) === tickVonZeit(b[i].at)
  && q.value === b[i].value && q.curve === b[i].curve);

/** `extensions` mit diesen Vermerken; einer ohne Bahn in `automation` fällt weg, ein leerer Schlüssel entfällt. */
function mitVermerken(extensions, laengen, vorher, automation) {
  const da = new Set(automation.map((b) => b.id));
  const { fahrtschleifen: _laengen, fahrtVorher: _vorher, ...andere } = extensions ?? {};
  for (const [name, liste] of [['fahrtschleifen', laengen], ['fahrtVorher', vorher]]) {
    const gilt = Object.entries(liste).filter(([id]) => da.has(id));
    if (gilt.length) andere[name] = Object.fromEntries(gilt);
  }
  return andere;
}

/** Wendet den Rumpf auf ein Projekt an und gibt ein neues zurück. */
export function fahrtLokal({ muster, setzen = [], weg = [], schleifen = {}, vorher = {} }) {
  const anwenden = (p) => {
    if (!p?.patterns?.some((m) => m.id === muster)) return null;
    const fremd = anderswo(p, muster), raus = new Set(weg), neu = new Map(setzen.map((b) => [b.id, b]));
    const automation = [], alt = vermerke(p);
    for (const b of p.automation ?? []) {
      if (raus.has(b.id) && !fremd.has(b.id)) continue;
      const n = neu.get(b.id);
      if (n && !gleichePunkte(b.points ?? [], n.points)) delete alt.laengen[b.id];
      neu.delete(b.id);
      automation.push(n ?? b);
    }
    automation.push(...neu.values());
    const heraus = { ...p, automation, patterns: p.patterns.map((m) => {
      if (m.id !== muster) return m;
      const ids = (m.automationIds ?? []).filter((id) => !raus.has(id));
      return { ...m, automationIds: [...ids, ...setzen.map((b) => b.id).filter((id) => !ids.includes(id))] };
    }) };
    if (p.extensions?.fahrtschleifen || p.extensions?.fahrtVorher || Object.keys({ ...schleifen, ...vorher }).length) heraus.extensions = mitVermerken(p.extensions, { ...alt.laengen, ...schleifen }, { ...alt.vorher, ...vorher }, automation);
    return heraus;
  };
  // Der Schreibweg braucht danach keinen eigenen Stand zu lesen: Die Quittung der Engine nennt die Änderung selbst.
  anwenden.ausAntwort = true;
  return anwenden;
}
