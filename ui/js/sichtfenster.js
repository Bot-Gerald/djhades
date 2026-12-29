// Der sichtbare Ausschnitt einer langen Zeile (Aufnahme, Melodie): hinein und heraus am Zeiger, seitlich weiter. Rechnet ohne
// Browser, in der Einheit der Zeile; `rahmen` ist das Äußerste.
const klemme = (w, a, b) => Math.min(b, Math.max(a, w));

/** Die Sicht nach einem Zug am Rad: `faktor` unter 1 geht hinein, `halt` bleibt stehen, kürzer als `kleinst` wird sie nicht. */
export function sichtZoom({ von, bis }, faktor, halt, rahmen, kleinst) {
  const weit = klemme((bis - von) * faktor, Math.min(kleinst, rahmen.bis - rahmen.von), rahmen.bis - rahmen.von);
  const links = klemme(halt - (halt - von) / (bis - von) * weit, rahmen.von, rahmen.bis - weit);
  return { von: links, bis: links + weit };
}
export function sichtSchub({ von, bis }, weg, rahmen) {
  const links = klemme(von + weg, rahmen.von, rahmen.bis - (bis - von));
  return { von: links, bis: links + bis - von };
}
