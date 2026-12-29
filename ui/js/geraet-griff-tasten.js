// Die Griffe eines Bilds mit der Tastatur. Sonst steht unter jedem Griff ein Knopf, den sie erreicht; die Punkte der gezeichneten Kick
// haben keinen.
import { FEIN } from './rad-regel.js';

/** Ein Druck schiebt so weit (px). */
const SCHRITT = 4;
const WEG = Object.freeze({ ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] });

/**
 * @param {HTMLElement} platz das Bild
 * @param {object} o
 * @param {string} o.name wie es heißt
 * @param {() => object[]} o.griffe seine Griffe; mit `wort` nennt einer sich selbst, `linie` heißt hier der dahinter
 * @param {{ schiebe: Function, zurueck: Function }} o.hand
 * @param {() => boolean} o.darf
 * @param {(griff: object|null) => void} o.zeige der gewählte leuchtet
 * @param {AbortSignal} o.signal
 */
export function ruesteGriffTasten(platz, { name, griffe, hand, darf, zeige, signal }) {
  let wahl = 0;
  const punkte = () => griffe().filter((g) => g.wort);
  const nenne = (g) => platz.setAttribute('aria-label', g ? `${name}, ${g.wort}` : name);
  function waehle(schritt = 0) {
    const da = punkte();
    if (!da.length) return null;
    wahl = (wahl + schritt + da.length) % da.length;
    nenne(da[wahl]);
    zeige(da[wahl]);
    return da[wahl];
  }
  platz.addEventListener('focus', () => { if (platz.matches(':focus-visible')) waehle(); }, { signal });
  platz.addEventListener('blur', () => zeige(null), { signal });
  platz.addEventListener('keydown', (e) => {
    if (e.ctrlKey || e.metaKey || !darf()) return;
    const weg = WEG[e.key], g = weg || e.key === 'Delete' ? waehle() : null;
    if (e.key === 'Enter') waehle(e.shiftKey ? -1 : 1);
    else if (e.key === 'Delete' && g) hand.zurueck(g);
    else if (weg && g) {
      const ziel = e.altKey ? griffe().find((q) => q.kennung === g.danach) : g, je = SCHRITT * (e.shiftKey ? FEIN : 1);
      if (ziel) hand.schiebe(ziel, e.altKey ? 0 : weg[0] * je, weg[1] * je);
    } else return;
    e.preventDefault();
    e.stopPropagation();
    waehle();
  }, { signal });
  return {
    /** Nach jedem Bild: Nur wo es etwas zu schieben gibt, hält die Tabulatortaste an. */
    stelle(an) {
      const da = platz.tabIndex === 0;
      if (an === da) return;
      if (an) { platz.tabIndex = 0; platz.setAttribute('role', 'group'); nenne(null); } else { platz.removeAttribute('tabindex'); platz.removeAttribute('role'); platz.removeAttribute('aria-label'); }
    },
  };
}
