/**
 * Die Spurfolge der Schnittfläche — wohin eine Spur wandert, wenn eine andere ihren Platz wechselt.
 *
 * ## Wo die Reihenfolge lebt
 *
 * Im Modell der Fläche ist der Platz in `spuren[]` die Spurnummer; ein Clip sagt `spur: 2` und meint den dritten
 * Platz.
 */

/** Wie eine Spur heisst, die niemand benannt hat — dieselbe Vorgabe wie `spurSauber` im Modell. */
export function spurVorgabeName(platz) {
  return `Spur ${platz + 1}`;
}

/**
 * Die gezogene Spur landet auf `nach`; alle zwischen den beiden Plätzen rücken um eins in die Lücke, die übrigen
 * bleiben. Was kein ganzzahliger Platz ist (`null` für „keine Spur gewählt“), kommt unverändert zurück.
 */
export function spurPlatzNach(i, von, nach) {
  if (!Number.isInteger(i)) return i;
  if (i === von) return nach;
  if (von < nach && i > von && i <= nach) return i - 1;
  if (von > nach && i >= nach && i < von) return i + 1;
  return i;
}

/**
 * Stellt im kanonischen Dokument die Audiospur von Platz `von` auf Platz `nach`.
 *
 * Gezählt werden die Plätze der Fläche, also die Audiospuren des Hauptarrangements ohne Deck — dieselbe Auswahl wie
 * die Sicht der Engine (`export_cut_v2`) und wie `spurIdVon` der Automation. Deck- und Instrumentspuren, die in
 * `trackIds` dazwischenstehen, behalten ihre Stelle: Umgestellt wird nur innerhalb der Stellen, an denen Audiospuren
 * stehen.
 *
 * @returns {{doc: object|null, klage: string|null, spurId?: string, name?: string, nameVorher?: string, plaetze?: number}}
 * `klage` sagt in einem Halbsatz, warum es nicht geht; dann ist `doc` `null`. `nameVorher` und `plaetze` (so viele
 * Audiospuren zählt das Dokument) sind der Beleg, an dem der Aufrufer prüft, dass sein Platz dieselbe Spur meint
 */
export function spurfolgeImDokument(doc, von, nach) {
  const wurzel = Array.isArray(doc?.arrangements)
    ? doc.arrangements.find((a) => a?.id === doc.rootArrangementId)
    : null;
  if (!wurzel || !Array.isArray(wurzel.trackIds) || !Array.isArray(doc.tracks)) {
    return { doc: null, klage: 'das Projekt hat kein lesbares Hauptarrangement' };
  }
  const spurVon = (id) => doc.tracks.find((t) => t?.id === id);
  const stellen = [];
  wurzel.trackIds.forEach((id, stelle) => {
    const t = spurVon(id);
    if (t && (t.deckId === null || t.deckId === undefined) && t.content?.kind === 'audio') stellen.push(stelle);
  });
  const gibtEs = (i) => Number.isInteger(i) && i >= 0 && i < stellen.length;
  if (!gibtEs(von)) return { doc: null, klage: `Spur ${Number(von) + 1} steht im gesicherten Projekt nicht` };
  if (!gibtEs(nach)) return { doc: null, klage: `Platz ${Number(nach) + 1} gibt es im gesicherten Projekt nicht` };
  if (von === nach) return { doc: null, klage: 'die Spur steht schon dort' };
  const vorher = stellen.map((stelle) => wurzel.trackIds[stelle]);
  const nachher = [...vorher];
  const [gezogen] = nachher.splice(von, 1);
  nachher.splice(nach, 0, gezogen);
  const neu = JSON.parse(JSON.stringify(doc));
  const ziel = neu.arrangements.find((a) => a?.id === neu.rootArrangementId);
  stellen.forEach((stelle, platz) => { ziel.trackIds[stelle] = nachher[platz]; });
  vorher.forEach((id, alterPlatz) => {
    const neuerPlatz = nachher.indexOf(id);
    if (neuerPlatz === alterPlatz) return;
    const t = neu.tracks.find((x) => x?.id === id);
    if (t && t.name === spurVorgabeName(alterPlatz)) t.name = spurVorgabeName(neuerPlatz);
  });
  const name = neu.tracks.find((x) => x?.id === gezogen)?.name ?? '';
  return { doc: neu, klage: null, spurId: gezogen, name, nameVorher: spurVon(gezogen)?.name ?? '', plaetze: stellen.length };
}
