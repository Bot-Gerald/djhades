// Ersatz für `requestIdleCallback`, wo der Browser es nicht hat (Safari). Lädt auf jeder Seite vor allen anderen Modulen und tut nichts,
// wenn es das schon gibt.
const BILD_MS = 1000 / 60;

export function ersetzeLeerlauf(fenster) {
  if (typeof fenster.requestIdleCallback === 'function') return false;
  const wartet = new Map(), kanal = new fenster.MessageChannel(), jetzt = () => fenster.performance.now();
  let nummer = 0, bestellt = false, ende = 0;
  function rufe(id, didTimeout) {
    const { tat, uhr } = wartet.get(id);
    wartet.delete(id); fenster.clearTimeout(uhr);
    try { tat({ didTimeout, timeRemaining: () => (didTimeout ? 0 : Math.max(0, ende - jetzt())) }); } catch (fehler) { fenster.reportError(fehler); }
  }
  function bestelle() {
    if (bestellt || !wartet.size) return;
    bestellt = true;
    fenster.requestAnimationFrame((beginn) => { ende = beginn + BILD_MS; kanal.port2.postMessage(0); });
  }
  // Die Nachricht kommt nach dem Malen an. Eine Uhr mit 0 ms nicht immer: Verschachtelt wartet sie 4 ms.
  kanal.port1.onmessage = () => {
    bestellt = false;
    let erster = true;
    // Was erst jetzt bestellt wird, kommt ins nächste Bild.
    for (const id of [...wartet.keys()]) if (wartet.has(id) && (erster || ende - jetzt() > 1)) { erster = false; rufe(id, false); }
    bestelle();
  };
  fenster.requestIdleCallback = (tat, { timeout = 0 } = {}) => {
    const id = nummer += 1;
    wartet.set(id, { tat, uhr: timeout > 0 ? fenster.setTimeout(() => { if (wartet.has(id)) rufe(id, true); }, timeout) : 0 });
    bestelle();
    return id;
  };
  fenster.cancelIdleCallback = (id) => { fenster.clearTimeout(wartet.get(id)?.uhr); wartet.delete(id); };
  return true;
}

if (typeof document !== 'undefined' && typeof window !== 'undefined' && typeof MessageChannel === 'function') ersetzeLeerlauf(window);
