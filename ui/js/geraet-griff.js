// Die Hand auf einem Bild: Sie fasst den nächsten Griff und stellt seine Regler, über dieselben Knöpfe wie unten am Pult (`hand`,
// geraet-regler.js). Darum klingt jeder Zug sofort, und am Ende steht eine Tat und ein Rückgängig-Schritt, auch wenn ein Griff zwei Regler
// zugleich führt.
import { anteilZuWert, runde, wertZuAnteil } from './geraet-katalog.js';
import { gemeinsameTat } from './geraet-regler.js';
import { FEIN, erstelleRadweg, stelltMitRad } from './rad-regel.js';

const klemme = (w, a, b) => Math.min(b, Math.max(a, w));
/** Darunter ist es kein Zug, sondern ein Klick; ein Griff kann mit `ruhe` mehr verlangen. */
const RUHE_PX = 2;
/** So lange ruht die Hand nach dem Rad, bis geschrieben wird. */
const SCHREIB_MS = 350;
/** Ab diesem Weg (und einem Viertel des anderen) gilt ein Zug auch in dieser Richtung, wo erst ein deutlicher zählt. */
const WACH_PX = 6;
/** Darunter (Anteil des Reglerwegs) hat sich ein Wert nicht bewegt. */
const UNBEWEGT = 1e-4;

/**
 * @param {HTMLElement} flaeche worauf gegriffen wird
 * @param {object} o
 * @param {(x: number, y: number) => object|null} o.finde der Griff an dieser Stelle (CSS-Pixel der Fläche)
 * @param {(id: string) => object|undefined} o.knopf der Knopf eines Reglers (`baueKnopf`)
 * @param {() => boolean} o.darf
 * @param {(id: string) => number} o.preset
 * @param {(x: number, y: number) => string|null} [o.rad] der Regler des Rads
 * @param {(g: object, s: object, e: PointerEvent) => void} [o.beginn]
 * @param {(g: object, s: object, e: Event) => void} [o.bewegt]
 * @param {(g: object, geaendert: boolean) => void} [o.ende]
 * @param {(g: object|null, x: number, y: number) => void} [o.nah] der Zeiger steht über der Fläche, ohne zu greifen
 * @param {AbortSignal} o.signal
 */
export function ruesteGriffe(flaeche, { finde, knopf, darf, preset, rad = () => null, beginn, bewegt, ende, nah, signal }) {
  const s = { signal };
  let start = null;
  const amZeiger = (e) => {
    const r = flaeche.getBoundingClientRect(), lupe = r.width ? flaeche.clientWidth / r.width : 1;
    return [(e.clientX - r.left) * lupe, (e.clientY - r.top) * lupe];
  };
  const wert = (id) => knopf(id).wert();
  const faehrt = (id) => knopf(id)?.element?.dataset?.fahrt === 'true';
  function stelle(paare) {
    for (const [id, w] of paare) {
      const k = knopf(id);
      if (!k) continue;
      const neu = runde(k.param, klemme(w, k.param.min, k.param.max));
      if (start && !start.beruehrt.has(id)) {
        const i = start.g.ids.indexOf(id);
        if (i >= 0 && Math.abs(wertZuAnteil(k.param, neu) - wertZuAnteil(k.param, runde(k.param, start.w[i]))) < UNBEWEGT) continue;
        start.beruehrt.add(id);
      }
      k.hand.zug(neu);
    }
  }
  function schliesse(abbruch) {
    const { g, w, zog, beruehrt } = start, ids = [...beruehrt];
    start = null;
    g.ende?.();
    const vor = (id) => { const i = g.ids.indexOf(id); return i >= 0 ? w[i] : wert(id); };
    if (zog && abbruch) {
      stelle(ids.map((id) => [id, vor(id)]));
      for (const id of ids) knopf(id).hand.abbruch(vor(id));
    } else if (zog) gemeinsameTat(() => { for (const id of ids) knopf(id).hand.ende(wert(id)); });
    ende?.(g, zog);
  }

  flaeche.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || start || !darf()) return;
    const [x, y] = amZeiger(e), g = finde(x, y);
    if (!g) return;
    e.preventDefault();
    try { flaeche.setPointerCapture(e.pointerId); } catch { /* der Zeiger ist schon weg */ }
    const w = g.ids.map(wert), trennt = g.ids.length > 1 && (g.getrennt || g.ids.some(faehrt));
    start = { g, w, a: g.ids.map((id, i) => wertZuAnteil(knopf(id).param, w[i])), x, y, letztX: x, letztY: y, dx: 0, dy: 0, zeiger: e.pointerId, zog: false,
      // Der gerade Weg der Hand je Achse, ob die Achse schon gilt, und welche Regler sie berührt hat.
      wegX: 0, wegY: 0, wach: !trennt && !g.seitwaerts, wachX: !trennt, wachY: false, beruehrt: new Set() };
    g.beginn?.(start);
    beginn?.(g, start, e);
  }, s);
  flaeche.addEventListener('pointermove', (e) => {
    const [x, y] = amZeiger(e);
    if (!start) { nah?.(finde(x, y), x, y); return; }
    if (e.pointerId !== start.zeiger) return;
    const je = e.shiftKey ? FEIN : 1, wx = x - start.letztX, wy = y - start.letztY;
    start.dx += wx * je;
    start.dy += wy * je;
    start.wegX += wx;
    start.wegY += wy;
    start.letztX = x;
    start.letztY = y;
    if (!start.zog && (start.g.ruhe ? Math.hypot(start.wegX, start.wegY) < start.g.ruhe : Math.hypot(start.dx, start.dy) < RUHE_PX)) return;
    if (!start.wach) {
      // Eine Achse, die eben erst gilt, beginnt hier: Der Wert springt nicht um den Weg davor.
      const quer = (weg, anderer) => Math.abs(weg) >= Math.max(WACH_PX, Math.abs(anderer) / 4);
      if (!start.wachX && quer(start.wegX, start.wegY)) { start.wachX = true; start.dx = 0; }
      if (!start.wachY && quer(start.wegY, start.wegX)) {
        start.wachY = true; start.dy = 0;
        if (start.g.seitwaerts && Math.abs(start.wegX) < WACH_PX) { start.wachX = false; start.dx = 0; }
      }
      if (!start.wachX && !start.wachY) return;
    }
    start.zog = true;
    stelle(start.g.rechne(start, start.wach || start.wachX ? start.dx : 0, start.wach || start.wachY ? start.dy : 0, e));
    bewegt?.(start.g, start, e);
  }, s);
  for (const art of ['pointerup', 'pointercancel', 'lostpointercapture']) {
    flaeche.addEventListener(art, (e) => { if (start && e.pointerId === start.zeiger) schliesse(art === 'pointercancel'); }, s);
  }
  flaeche.addEventListener('pointerleave', () => { if (!start) nah?.(null, -1, -1); }, s);
  /** Ein Griff geht zurück auf das Preset. */
  function zurueck(g) {
    const vor = g.zurueck?.() ?? (g.preset ?? g.ids).map((id) => [id, preset(id)]);
    if (!vor.length) return;
    stelle(vor);
    gemeinsameTat(() => { for (const [id, w] of vor) knopf(id)?.hand.ende(w); });
  }
  flaeche.addEventListener('dblclick', (e) => {
    const g = darf() ? finde(...amZeiger(e)) : null;
    if (!g) return;
    zurueck(g);
    bewegt?.(g, null, e);
  }, s);
  window.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || !start) return;
    e.preventDefault();
    e.stopPropagation();
    schliesse(true);
  }, { signal, capture: true });

  // Die Tasten (`geraet-griff-tasten.js`): ein Druck ist ein kleiner Zug, geschrieben wird eine Tat, wenn sie ruhen.
  const geschoben = new Set();
  let schiebUhr = 0;
  function schreibeGeschobenes() {
    clearTimeout(schiebUhr);
    const ids = [...geschoben];
    geschoben.clear();
    if (ids.length) gemeinsameTat(() => { for (const id of ids) knopf(id)?.hand.ende(wert(id)); });
  }
  function schiebe(g, dx, dy) {
    if (start) return;
    const w = g.ids.map(wert), a = g.ids.map((id, i) => wertZuAnteil(knopf(id).param, w[i])), { x, y } = g.punkt, s = { g, w, a, x, y, letztX: x + dx, letztY: y + dy };
    g.beginn?.(s);
    for (const [id, neu] of g.rechne(s, dx, dy)) {
      const p = knopf(id).param, soll = runde(p, klemme(neu, p.min, p.max));
      if (Math.abs(wertZuAnteil(p, soll) - a[g.ids.indexOf(id)]) < UNBEWEGT) continue;
      stelle([[id, soll]]);
      geschoben.add(id);
    }
    g.ende?.();
    clearTimeout(schiebUhr);
    schiebUhr = setTimeout(schreibeGeschobenes, SCHREIB_MS);
  }

  // Das Rad: jeder Schritt klingt sofort, geschrieben wird eine Tat, wenn die Hand ruht.
  const nachher = new Map();
  function stups(id, delta) {
    const k = knopf(id), p = k?.param;
    if (!p) return;
    k.hand.zug(runde(p, anteilZuWert(p, klemme(wertZuAnteil(p, k.wert()) + delta, 0, 1))));
    clearTimeout(nachher.get(k));
    nachher.set(k, setTimeout(() => { nachher.delete(k); k.hand.ende(k.wert()); }, SCHREIB_MS));
  }
  const radweg = erstelleRadweg();
  flaeche.addEventListener('wheel', (e) => {
    if (!stelltMitRad(e)) return;
    const [x, y] = amZeiger(e), id = darf() ? rad(x, y) : null;
    if (!id || !knopf(id)) return;
    e.preventDefault();
    e.stopPropagation();
    const schritte = start ? 0 : radweg(e, id);
    if (!schritte) return;
    stups(id, schritte * (e.shiftKey ? 0.005 : 0.025));
    bewegt?.({ kennung: null, ids: [id] }, null, e);
  }, { signal, passive: false });

  return {
    /** Greift die Hand gerade? */
    greift: () => start !== null,
    stups, schiebe, zurueck,
    /** Vor dem Abbau: Was noch in der Hand liegt, wird geschrieben. */
    weg() {
      if (start) schliesse(false);
      schreibeGeschobenes();
      for (const [k, uhr] of nachher) { clearTimeout(uhr); k.hand.ende(k.wert()); }
      nachher.clear();
    },
  };
}
