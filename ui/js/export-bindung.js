/** Vollstaendiger Klangauftrag statt eines vergaenglichen Verweises. */
function geordnet(wert) {
  if (Array.isArray(wert)) return wert.map(geordnet);
  if (wert && typeof wert === 'object') return Object.fromEntries(
    Object.keys(wert).sort().map(k => [k, geordnet(wert[k])]));
  return wert;
}
export function klangSignatur(auftrag) {
  return JSON.stringify(geordnet(auftrag));
}
export function vorhoerBindung() {
  let signatur = null;
  return {
    merke(auftrag) { signatur = klangSignatur(auftrag); },
    pruefe(auftrag) {
      return signatur !== null && signatur !== klangSignatur(auftrag)
        ? 'Der vorgehörte Stand wurde geändert. Bereich und Klangziel erneut vorhören, dann exportieren.' : '';
    },
    get vorhanden() { return signatur !== null; },
  };
}

/** Ein Kantenweg, fuer Maus und Tastatur gleich; kreuzende Grenzen bleiben am Mindestabstand. */
export function bereichKante(bereich, kante, takt, ende) {
  const min = 1 / 16;
  if (!(ende >= min) || !Number.isFinite(takt)) return bereich;
  return kante === 'von'
    ? { vonTakt: Math.max(0, Math.min(takt, bereich.bisTakt - min)), bisTakt: bereich.bisTakt }
    : { vonTakt: bereich.vonTakt, bisTakt: Math.min(ende, Math.max(takt, bereich.vonTakt + min)) };
}

/** Nur bekannte, freie Decks anbieten. Ein laufendes oder belegtes Deck bleibt ausdruecklich geschuetzt. */
export function freieExportDecks(decks) {
  return (decks ?? []).filter(d => d && typeof d.deck === 'string' && d.hatTrack === false && d.laeuft !== true);
}
