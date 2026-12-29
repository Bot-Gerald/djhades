/**
 * Die Hand am Mixer des Studios: ziehen, klicken, Tasten und Rad für alles, was dort kein Drehknopf ist (Fader, Zellen der
 * Tabelle, Bänder des EQ, die Bilder der Rückwege). Drehknöpfe haben ihre eigene Hand (`drehregler.js`), die Regel des Rads
 * ist für beide dieselbe.
 */
import { greife, lasse } from './live-zug.js';
import { FEIN, erstelleRadweg, stelltMitRad } from './rad-regel.js';

/** Eine Fläche, die man zieht: relativ statt springend, Umschalt zieht fein, Doppelklick und Entf stellen die Vorgabe,
 * Pfeile gehen schrittweise, die Eingabetaste öffnet die Zahl (`eingabe`). `beginnt(e)` gibt den Zugzustand,
 * `zieht(z, dx, dy)` bekommt den Weg in Pixeln. */
export function griff(el, {beginnt, zieht, endet, bricht, klick, vorgabe, schritt, eingabe}) {
  let z = null, zeiger = -1, x = 0, y = 0, wegX = 0, wegY = 0, bewegt = false;
  const schluss = (e, gut) => {
    if (zeiger === -1 || e.pointerId !== zeiger) return;
    const zustand = z, war = bewegt; zeiger = -1; z = null;
    delete el.dataset.zieht; lasse(el);
    if (el.hasPointerCapture?.(e.pointerId)) el.releasePointerCapture(e.pointerId);
    if (!gut) bricht?.(zustand); else if (war) endet(zustand); else { bricht?.(zustand); klick?.(e); }
  };
  el.addEventListener('pointerdown', e => {
    if (e.button !== 0 || zeiger !== -1) return;
    e.preventDefault(); e.stopPropagation(); el.focus({preventScroll: true});
    zeiger = e.pointerId; x = e.clientX; y = e.clientY; wegX = wegY = 0; bewegt = false;
    greife(el); el.setPointerCapture(e.pointerId); el.dataset.zieht = 'true'; z = beginnt(e);
  });
  el.addEventListener('pointermove', e => {
    if (e.pointerId !== zeiger) return;
    if (e.buttons === 0 && e.pointerType === 'mouse') { schluss(e, true); return; }
    const f = e.shiftKey ? FEIN : 1; wegX += (e.clientX - x) * f; wegY += (e.clientY - y) * f; x = e.clientX; y = e.clientY;
    if (!bewegt && Math.hypot(wegX, wegY) < 3) return;
    bewegt = true; zieht(z, wegX, wegY, e);
  });
  el.addEventListener('pointerup', e => schluss(e, true));
  el.addEventListener('pointercancel', e => schluss(e, false));
  if (vorgabe) el.addEventListener('dblclick', e => { e.preventDefault(); vorgabe(); });
  el.addEventListener('keydown', e => {
    if (e.key === 'Escape' && zeiger !== -1) { e.preventDefault(); e.stopPropagation(); schluss({pointerId: zeiger}, false); return; }
    if ((e.key === 'Delete' || e.key === 'Backspace') && vorgabe) { e.preventDefault(); e.stopPropagation(); vorgabe(); return; }
    if (e.key === 'Enter' && eingabe) { e.preventDefault(); e.stopPropagation(); if (zeiger === -1) eingabe(); return; }
    if ((e.key === 'Enter' || e.key === ' ') && klick) { e.preventDefault(); e.stopPropagation(); klick(e); return; }
    const r = {ArrowUp: [0, 1], ArrowDown: [0, -1], ArrowRight: [1, 0], ArrowLeft: [-1, 0]}[e.key];
    if (r && schritt) { e.preventDefault(); e.stopPropagation(); schritt(r[0], r[1], e.shiftKey); }
  });
  if (!schritt) return;
  const radweg = erstelleRadweg();
  el.addEventListener('wheel', e => {
    if (!stelltMitRad(e)) return;
    // Auch wenn der Weg noch für keinen Schritt reicht: Sonst vergrößerte der Browser die Seite.
    e.preventDefault(); e.stopPropagation(); if (zeiger !== -1) return;
    const n = radweg(e); if (n) schritt(0, n, e.shiftKey);
  }, {passive: false});
}
