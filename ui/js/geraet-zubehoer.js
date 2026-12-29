// Die Anmeldestelle für Zubehör eines Geräts: was über oder unter jeder Gerätefront steht, ohne dass die Front
// davon weiß (Schnappschüsse mit Morph-Feld, Würfel ...).
//
// eintrag: { id, reihe, passt(geraet, artInfo), bauen(ziel, kontext) } -> { weg() }
// kontext: { geraet, artInfo, katalog, schreibweg, sende, werte() } wie die Fronten ihn bekommen.

const zubehoer = new Map();

export function zubehoerAnmelden(eintrag) {
  if (!eintrag?.id || typeof eintrag.bauen !== 'function') throw new TypeError('Zubehör braucht id und bauen()');
  zubehoer.set(eintrag.id, Object.freeze({ reihe: 100, passt: () => true, ...eintrag }));
  return () => zubehoer.delete(eintrag.id);
}

export function zubehoerFuer(geraet, artInfo = null) {
  return [...zubehoer.values()].filter((z) => z.passt(geraet, artInfo)).sort((a, b) => a.reihe - b.reihe);
}
