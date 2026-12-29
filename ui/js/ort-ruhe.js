// Ein verborgener Ort ruht wie ein verborgenes Fenster.
//
// Von Pult, Studio und Schnitt sieht man immer nur einen.

/** @param {Window} fenster
   @returns {{ruht: () => boolean, setze: (ja: boolean) => boolean}} */
export function ruesteRuhe(fenster) {
  const dok = fenster.document;
  const bild = fenster.requestAnimationFrame.bind(fenster), absage = fenster.cancelAnimationFrame.bind(fenster);
  const leser = (name) => Object.getOwnPropertyDescriptor(fenster.Document.prototype, name).get;
  const verborgen = leser('hidden'), lage = leser('visibilityState');
  /** Nummer → wartender Rückruf. Sie ist negativ: Kein Bild des Browsers heißt so, und wahr ist sie trotzdem (`if (bild)`). */
  const wartet = new Map();
  const geweckt = new Map();
  let ruht = false, nummer = 0, steht = [];
  // Nur, was endlos läuft: Ein Übergang, der mit dem Wechsel beginnt, soll ankommen. Die Linie unter den Reitern ist so einer.
  const endlos = (a) => a.playState === 'running' && a.effect?.getTiming().iterations === Infinity;
  const halteAn = () => { for (const a of (dok.getAnimations?.() ?? []).filter(endlos)) { a.pause(); steht.push(a); } };
  // Was erst in der Ruhe zu blinken beginnt, hält auch.
  dok.addEventListener('animationstart', () => { if (ruht) halteAn(); }, true);

  fenster.requestAnimationFrame = (tat) => {
    if (!ruht) return bild(tat);
    nummer -= 1;
    wartet.set(nummer, tat);
    return nummer;
  };
  fenster.cancelAnimationFrame = (nr) => {
    if (wartet.delete(nr)) return;
    const n = geweckt.get(nr);
    geweckt.delete(nr);
    absage(n ?? nr);
  };
  Object.defineProperty(dok, 'hidden', { configurable: true, get: () => ruht || verborgen.call(dok) });
  Object.defineProperty(dok, 'visibilityState', { configurable: true, get: () => (ruht ? 'hidden' : lage.call(dok)) });

  return {
    ruht: () => ruht,
    /** Legt den Ort still oder weckt ihn. */
    setze(ja) {
      if (ja === ruht) return false;
      ruht = ja;
      if (!ja) {
        for (const [nr, tat] of wartet) geweckt.set(nr, bild((zeit) => { geweckt.delete(nr); tat(zeit); }));
        wartet.clear();
        for (const a of steht) if (a.playState === 'paused') a.play();
        steht = [];
      } else halteAn();
      // Ist das ganze Fenster verborgen, hat sich für niemanden etwas geändert.
      if (!verborgen.call(dok)) dok.dispatchEvent(new fenster.Event('visibilitychange', { bubbles: true }));
      return true;
    },
  };
}

const kann = typeof window !== 'undefined' && typeof document !== 'undefined' && window.document === document
  && typeof window.requestAnimationFrame === 'function' && !!Object.getOwnPropertyDescriptor(window.Document?.prototype ?? {}, 'hidden')?.get;
/** Die Ruhe dieser Seite; ohne Browser (Proben) `null`. */
export const ortRuhe = kann ? ruesteRuhe(window) : null;
