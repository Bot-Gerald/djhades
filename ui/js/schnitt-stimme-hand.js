// „Aglaope“: die Hand in der gesungenen Zeile.
//
//   Ton ziehen    rauf und runter: rastet auf die Leiter, mit Alt frei, mit Umschalt frei und fein; Escape nimmt den Zug zurück
//   Doppelklick   stellt einen gezogenen Ton zurück
//   Klick         die Hörprobe beginnt dort; neben den Tönen und waagerecht gezogen wandert die Stelle mit
//   Rad           holt die Zeile am Zeiger näher, auch mit Strg wie auf der Zeitachse, mit Umschalt schiebt es sie; im Streifen
//                 darunter zieht man den Ausschnitt
import { FEIN } from './rad-regel.js';
import { sichtSchub, sichtZoom } from './sichtfenster.js';

/** Unter so viel Weg ist es ein Klick. */
const WEG_PX = 4;
/** Näher holt das Rad nicht, in Sekunden. */
const NAH_S = 1;

/**
 * `haus`: `bereit()`, `lage()` (`melodieLage` des letzten Bilds), `tonBei(x, y)`, `ziel(nr)` in Halbtönen, `sicht()`, `rahmen()`; dazu,
 * was geschieht: `unter(nr)`, `fasse(nr)`, `ziehe(nr, ton, frei)`, `los()`, `verwirf()`, `zurueck(nr)`, `stelle(s)`, `stelleLos()`,
 * `zeige(sicht)`.
 */
export function ruesteMelodieHand(bild, haus, signal) {
  const s = { signal };
  let hand = null, unter = -1;
  const ort = (e) => { const r = bild.getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top]; };
  const zeigeUnter = (nr) => { if (nr === unter) return; unter = nr; bild.style.cursor = nr < 0 ? '' : 'ns-resize'; haus.unter(nr); };
  const schiebe = (x) => { const v = haus.sicht(), mitte = (v.von + v.bis) / 2; haus.zeige(sichtSchub(v, haus.lage().sGanz(x) - mitte, haus.rahmen())); };

  bild.addEventListener('pointerdown', (e) => {
    const lage = haus.lage();
    if (e.button || hand || !lage || !haus.bereit()) return;
    const [x, y] = ort(e), nr = haus.tonBei(x, y);
    bild.setPointerCapture(e.pointerId);
    if (lage.streifen && y >= lage.streifen.y - 2) { hand = { art: 'sicht', zeiger: e.pointerId }; schiebe(x); return; }
    hand = { art: nr < 0 ? 'stelle' : 'offen', zeiger: e.pointerId, nr, x, y };
    if (nr < 0) haus.stelle(lage.s(x)); else haus.fasse(nr);
  }, s);

  bild.addEventListener('pointermove', (e) => {
    const [x, y] = ort(e);
    if (!hand) { zeigeUnter(haus.lage() && haus.bereit() ? haus.tonBei(x, y) : -1); return; }
    if (e.pointerId !== hand.zeiger) return;
    if (hand.art === 'offen') {
      const dx = Math.abs(x - hand.x), dy = Math.abs(y - hand.y);
      if (dy >= WEG_PX && dy >= dx) Object.assign(hand, { art: 'ton', roh: haus.ziel(hand.nr) }); else if (dx >= WEG_PX) hand.art = 'stelle'; else return;
    }
    if (hand.art === 'stelle') haus.stelle(haus.lage().s(x));
    else if (hand.art === 'sicht') schiebe(x);
    else {
      // Fein geht es von dem Ton aus, der gerade klingt, nicht von der Stelle der Hand daneben.
      if (e.shiftKey && !hand.fein) hand.roh = haus.ziel(hand.nr);
      hand.fein = e.shiftKey;
      hand.roh += (hand.y - y) / haus.lage().je * (e.shiftKey ? FEIN : 1);
      hand.y = y;
      haus.ziehe(hand.nr, hand.roh, e.altKey || e.shiftKey);
    }
  }, s);

  const schluss = (abbruch) => {
    const { art, x, nr } = hand;
    hand = null;
    if (art === 'ton') { if (abbruch) haus.verwirf(); else haus.los(nr); }
    else if (art !== 'sicht' && !abbruch) { if (art === 'offen') haus.stelle(haus.lage().s(x)); haus.stelleLos(); }
  };
  for (const art of ['pointerup', 'pointercancel', 'lostpointercapture']) bild.addEventListener(art, (e) => { if (hand && (e.pointerId ?? hand.zeiger) === hand.zeiger) schluss(art === 'pointercancel'); }, s);
  bild.addEventListener('pointerleave', () => { if (!hand) zeigeUnter(-1); }, s);
  bild.addEventListener('dblclick', (e) => { const nr = haus.lage() && haus.bereit() ? haus.tonBei(...ort(e)) : -1; if (nr >= 0) haus.zurueck(nr); }, s);
  // Vor dem Fenster, sonst schlösse Escape es mitten im Zug.
  window.addEventListener('keydown', (e) => { if (e.key === 'Escape' && hand?.art === 'ton') { e.preventDefault(); e.stopPropagation(); schluss(true); } }, { signal, capture: true });

  bild.addEventListener('wheel', (e) => {
    if (!haus.lage() || !haus.bereit()) return;
    e.preventDefault();
    e.stopPropagation();
    if (hand) return;
    const quer = Math.abs(e.deltaX) > Math.abs(e.deltaY), weg = quer ? e.deltaX : e.deltaY, v = haus.sicht(), r = haus.rahmen();
    // Ein Touchpad schickt viele kleine Wege: Jeder zählt nach seiner Länge, eine Raste am Mausrad ist einer von hundert.
    const teil = Math.max(-1.5, Math.min(1.5, weg * (e.deltaMode === 1 ? 33 : 1) / 100));
    haus.zeige(e.shiftKey || quer ? sichtSchub(v, teil * 0.12 * (v.bis - v.von), r) : sichtZoom(v, 1.25 ** teil, haus.lage().s(ort(e)[0]), r, NAH_S));
  }, { signal, passive: false });
}
