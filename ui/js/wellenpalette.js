/** Wählbare Bandfarben. Keine Änderung an Audio oder Analyse. */
export const WELLEN_PALETTE_SCHLUESSEL = 'hades-wellen-palette';
export const WELLEN_PALETTEN = Object.freeze({
  original: Object.freeze(['#4a6fa5', '#c98a45', '#ece8dd']),
  spektrum: Object.freeze(['#b5524a', '#6f9f72', '#6f97cc']),
});
export function wellenPalette(wert) {
  return Object.hasOwn(WELLEN_PALETTEN, wert) ? wert : 'original';
}
let aktuell = 'original';
export let wellenPaletteRevision = 0;
export function aktuelleWellenPalette() { return aktuell; }
export function setzeWellenPalette(wert, wurzel = globalThis.document?.documentElement) {
  const neu = wellenPalette(wert);
  if (neu === aktuell) return;
  aktuell = neu;
  wellenPaletteRevision++;
  ['--wf-tief', '--wf-mitte', '--wf-hoch'].forEach((name, i) => {
    // Die bisherige Palette bleibt im Stylesheet; Rückkehr entfernt nur unsere Wahl.
    if (neu === 'original') wurzel?.style.removeProperty(name);
    else wurzel?.style.setProperty(name, WELLEN_PALETTEN[neu][i]);
  });
  globalThis.window?.dispatchEvent(new Event('hades-wellenpalette'));
}
if (typeof window !== 'undefined') {
  try { setzeWellenPalette(localStorage.getItem(WELLEN_PALETTE_SCHLUESSEL)); } catch { /* Vorgabe bei gesperrter Ablage. */ }
  window.addEventListener('storage', e => {
    if (e.key === WELLEN_PALETTE_SCHLUESSEL || e.key === null) setzeWellenPalette(e.newValue);
  });
}
