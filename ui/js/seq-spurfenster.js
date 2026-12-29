/** Begrenztes Rack-Fenster; Auswahl und Spielkopf gehören weiter dem Modell. */
/** Eine flache und eine hohe Zeile. */
export const SEQ_ROW_HEIGHT = 24, SEQ_ROW_HOCH = 48;
/** So viele Zeilen liegen über und unter dem sichtbaren Teil bereit. */
export const SEQ_ROW_UEBERHANG = 8;

/**
 * `spielt` sagt je Zeile, ob sie irgendwo im Stück Noten hat: Diese Zeilen teilen sich den Platz, den das Rollfenster
 * (`hoehe`, darin `rand` für Lineal und Fuß) über das flache Maß hinaus bietet, in Stufen von vier Pixeln. Wer nie spielt,
 * bleibt flach; hat das Stück noch keine Note, bekommen alle gleich viel.
 */
export function zeilenHoehen(spielt, hoehe, rand = 0) {
  const hoch = spielt.some(Boolean) ? spielt : spielt.map(() => true), zahl = hoch.filter(Boolean).length;
  const platz = hoehe - rand - SEQ_ROW_HEIGHT * (hoch.length - zahl), px = Math.max(SEQ_ROW_HEIGHT, Math.min(SEQ_ROW_HOCH, 4 * Math.floor(platz / zahl / 4)));
  return hoch.map(ja => ja ? px : SEQ_ROW_HEIGHT);
}

/** Die Zeilen untereinander: `oben[i]` ist die Oberkante der Zeile i, `oben[anzahl]` das Ende der letzten. */
export function zeilenLage(hoehen) {
  const anzahl = hoehen.length, oben = new Int32Array(anzahl + 1);
  for (let i = 0; i < anzahl; i++) oben[i + 1] = oben[i] + hoehen[i];
  return {anzahl, oben, ende: oben[anzahl], hoch: i => oben[i + 1] - oben[i],
    /** Die Zeile, in der `y` liegt; darüber die erste, darunter `anzahl`. */
    bei(y) {
      let von = 0, bis = anzahl;
      while (von < bis) { const m = (von + bis) >> 1; if (oben[m + 1] > y) bis = m; else von = m + 1; }
      return von;
    }};
}

/**
 * Welche Zeilen gebaut sind.
 *
 * Ein Band mit Überhang: Über und unter dem sichtbaren Teil liegen je
 * `SEQ_ROW_UEBERHANG` Zeilen bereit, und neu gebaut wird erst, wenn der sichtbare
 * Teil das gebaute Band verlässt.
 */
export function seqRowWindow(lage, top = 0, height = 400, vorher = null) {
  const {anzahl, oben} = lage;
  const sichtStart = lage.bei(Math.max(0, top));
  const sichtEnde = Math.min(anzahl, Math.max(sichtStart, lage.bei(Math.max(0, top) + Math.max(0, height) - 1)) + 1);
  if (vorher && vorher.lage === lage && vorher.start <= sichtStart && sichtEnde <= vorher.end) return vorher;
  const start = Math.max(0, sichtStart - SEQ_ROW_UEBERHANG);
  const end = Math.min(anzahl, sichtEnde + SEQ_ROW_UEBERHANG);
  return {start, end, lage, before: oben[start], after: lage.ende - oben[end]};
}
