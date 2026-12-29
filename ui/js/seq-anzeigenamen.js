/** Kennungen bleiben im Auftrag; im Bild stehen Name oder Musterplatz. */
export function seqPatternName(id, muster = []) {
  const platz = muster.findIndex(m => m.id === id);
  if (platz < 0) return 'Muster unbekannt';
  const name = muster[platz].name?.trim() ?? '';
  return name && !seqErzeugterMustername(name) ? name : `Muster ${platz + 1}`;
}

/** Den erzeugten Namen eines namenlosen Musters („global 2“) tragen gespeicherte Projekte weiter,
   darum entscheidet die Anzeige und nicht das Datenformat. */
export function seqErzeugterMustername(name) {
  return /^(global|deck:\d+|library:\S+) \d+$/.test(String(name ?? '').trim());
}
