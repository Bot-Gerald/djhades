/**
 * Das Bild eines Spureffekts im Effektfenster von Deck und Schnitt: derselbe Maler wie in der Effektkette des Studios,
 * und das Bild ist auch hier der Griff — waagerecht der eine, senkrecht der andere Wert.
 */
import { effektBild } from './seq-effektkette-bilder.js';
import { spureffekt } from './spureffekte.js';
import { FEIN } from './rad-regel.js';

const klemme = (w, a, b) => Math.max(a, Math.min(b, w));

/**
 * @param {{art: string, werte: object, stelle: (feld: string, wert: number, fertig: boolean) => void, ort: () => object}} o
 *   `werte` flach (Mischung und Parameter), `stelle` bekommt jeden Wert im Zug und den letzten beim Loslassen.
 */
export function baueSpurbild({art, werte, stelle, ort}) {
  const t = spureffekt(art), host = document.createElement('div'), canvas = document.createElement('canvas');
  host.className = 'fx-bild fx-bild-spur fx-glas'; canvas.className = 'fx-bild-leinwand'; canvas.setAttribute('aria-hidden', 'true'); host.append(canvas);
  const bild = effektBild(canvas, art);
  let jetzt = {...werte}, gefahren = null, wunsch = 0, z = null;
  const bestelle = () => { wunsch ||= requestAnimationFrame(() => { wunsch = 0; bild.zeichne(gefahren ? {...jetzt, ...gefahren} : jetzt, ort()); }); };
  const beobachter = new ResizeObserver(bestelle); beobachter.observe(canvas);

  /** Welches Feld eine Achse stellt: Bei einem Paar entscheidet, ob die Zeit im Takt steht. */
  const feldVon = achse => { const p = t.paare?.[achse]; return p ? (jetzt[p.takt] > 0 ? p.takt : p.frei) : achse; };
  function nach(feld, w, d) {
    const r = t.regler.find(x => x.feld === feld);
    if (r.stufen) { const s = r.stufen, i = s.reduce((a, x, k) => (Math.abs(x[0] - w) < Math.abs(s[a][0] - w) ? k : a), 0); return s[klemme(i + Math.round(d * s.length * 1.25), 0, s.length - 1)][0]; }
    return klemme(Math.round((r.log ? w * (r.max / r.min) ** d : w + (r.max - r.min) * d) / r.schritt) * r.schritt, r.min, r.max);
  }
  canvas.addEventListener('pointerdown', e => {
    if (e.button !== 0) return; e.preventDefault(); canvas.setPointerCapture(e.pointerId);
    z = {x: e.clientX, y: e.clientY, weg: [0, 0], achsen: t.modul.bild.map(a => a && feldVon(a)).map(feld => feld && {feld, von: jetzt[feld]}), zieht: false};
  });
  canvas.addEventListener('pointermove', e => {
    if (!z) return; const fein = e.shiftKey ? FEIN : 1, r = canvas.getBoundingClientRect();
    z.weg[0] += (e.clientX - z.x) / Math.max(100, r.width) * fein; z.weg[1] -= (e.clientY - z.y) / Math.max(80, r.height) * fein; z.x = e.clientX; z.y = e.clientY;
    if (!z.zieht && Math.hypot(z.weg[0] * r.width, z.weg[1] * r.height) < 3) return;
    z.zieht = true;
    z.achsen.forEach((a, i) => { if (!a) return; const w = nach(a.feld, a.von, z.weg[i]); if (w !== jetzt[a.feld]) { a.beruehrt = true; jetzt[a.feld] = w; stelle(a.feld, w, false); } });
    bestelle();
  });
  const los = gut => { if (!z) return; const war = z; z = null; for (const a of war.achsen) if (a?.beruehrt) { if (!gut) jetzt[a.feld] = a.von; stelle(a.feld, jetzt[a.feld], true); } bestelle(); };
  canvas.addEventListener('pointerup', () => los(true)); canvas.addEventListener('pointercancel', () => los(false));

  return {
    el: host,
    /** Ein Wert, den ein Regler daneben gestellt hat. */
    setze(neu) { Object.assign(jetzt, neu); bestelle(); },
    /** Im Lauf: was die Fahrten gerade spielen, oder null. */
    lauf(neu) { gefahren = z ? null : neu; bestelle(); },
    weg() { beobachter.disconnect(); cancelAnimationFrame(wunsch); },
  };
}
