// Ob ein Bild im Studio zu sehen ist. Verborgen hört und zeichnet es nicht.

/** Element → seine Hörer `{ gezeigt, sehen }`; an einem Bild können mehrere hängen (die Wand und ein Knopf ohne eigenen Platz). */
const hoerer = new WeakMap();
let waechter = null;
function beobachte(element) {
  if (typeof IntersectionObserver !== 'function') return;
  waechter ??= new IntersectionObserver((liste) => {
    // Je Element zählt die letzte Meldung.
    for (const [ziel, ja] of new Map(liste.map((x) => [x.target, x.isIntersecting]))) {
      // In einer verborgenen Fläche ist nichts zu melden, bis sie gezeigt wird (`flaecheSichtbar`).
      const ruht = !ja && istVerborgen(ziel);
      if (ruht) waechter.unobserve(ziel);
      for (const h of hoerer.get(ziel) ?? []) { if (h.gezeigt) h.sehen(ja); if (ruht) h.gezeigt = false; }
    }
  });
  // Neu beobachtet meldet der Browser noch einmal, was wirklich zu sehen ist (ein zugeklapptes Dock).
  waechter.unobserve(element);
  waechter.observe(element);
}

/** Die Flächen, die ruhen können: Reiter des Docks, Gerätrahmen und darin die Instrumente der Rollen, die gerade keiner sieht. Nicht jedes
 *  `hidden`, denn die Tafel des Studios trägt es auch, wenn es von der Kopfleiste aus offen steht. */
const RUHT = '.seq-dockflaeche[hidden], .geraet-fenster[hidden], .gi[hidden]';
/** Liegt das Element in einer verborgenen Fläche? Gefragt wird das Merkmal, nie das Maß: Danach zu fragen ließe den Browser die
 *  verborgene Seite setzen. */
export const istVerborgen = (element) => Boolean(element.closest?.(RUHT));

/** Eine Fläche wird gezeigt oder verborgen: Ihre Bilder malen noch in demselben Bild der Seite. Der Browser sagte es erst danach, und
 *  so lange stünde da, was sie zuletzt gezeigt haben. Was darin noch einmal verborgen ist, bleibt still. */
export function flaecheSichtbar(flaeche, ja) {
  for (const e of flaeche.querySelectorAll?.('[data-sicht]') ?? []) {
    const alle = hoerer.get(e);
    if (!alle?.size) continue;
    const zeigt = ja && !istVerborgen(e);
    for (const h of alle) { h.gezeigt = zeigt; h.sehen(zeigt); }
    if (zeigt) beobachte(e); else waechter?.unobserve(e);
  }
}

/**
 * @param {HTMLElement} element das Bild
 * @param {HTMLElement} eltern sein Platz, beim Bauen schon in der Fläche
 * @param {(ja: boolean) => void} sehen gerufen bei jeder Meldung, die erste kommt vom Browser nach dem Setzen
 * @returns {{ schlaeft: boolean, weg: () => void }} `schlaeft`: Die Fläche ist verborgen, das Bild beginnt ohne Ton und Stift
 */
export function sichtVon(element, eltern, sehen) {
  const h = { gezeigt: !istVerborgen(eltern), sehen }, alle = hoerer.get(element) ?? new Set();
  hoerer.set(element, alle.add(h));
  if (element.dataset) element.dataset.sicht = '';
  if (h.gezeigt) beobachte(element);
  return { schlaeft: !h.gezeigt, weg() { alle.delete(h); if (!alle.size) { hoerer.delete(element); waechter?.unobserve(element); } } };
}
