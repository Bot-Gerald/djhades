/**
 * Verlustfreie Wanderung der benannten Anordnungen. Ein vorhandenes neues Archiv hat
 * Vorrang. Der alte Schlüssel bleibt als Sicherung.
 */
export const LAYOUT_ARCHIV = 'hades-archiv';
export function layoutArchivLesen(speicher) {
  const neu = speicher.getItem(LAYOUT_ARCHIV);
  if (neu !== null) return neu;
  const alt = speicher.getItem('hades-layouts');
  if (alt !== null) {
    // Erst die Struktur prüfen, dann unverändert kopieren; nichts zusammenführen oder löschen.
    const wert = JSON.parse(alt);
    if (!wert || typeof wert !== 'object' || Array.isArray(wert)) throw Error('Ungültiges Layoutarchiv');
    try {
      speicher.setItem(LAYOUT_ARCHIV, alt);
      if (speicher.getItem(LAYOUT_ARCHIV) !== alt) throw Error('Archiv nicht übernommen');
    } catch { /* Lesen bleibt auch mit gesperrter Ablage möglich. */ }
  }
  return alt;
}
