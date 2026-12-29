/**
 * Die Hand am Bild des Pumpens: Sie zieht die kräftige Spur, waagerecht ihre Länge, senkrecht ihre Tiefe, zusammen eine Tat. Pumpt
 * noch keine Spur, gilt der Griff der anderen Bilder (`sonst`). Ohne DOM beim Import.
 */
import { formatiere } from './geraet-katalog.js';
import { greife, lasse, liveZug } from './live-zug.js';
import { SPUR_REGLER, anzeigeWert, griffBefehle, griffWerte, pumpZug, spurRumpf, spurenVon, spurwerte, wertText } from './seq-mixer-modell.js';

const ARTEN = Object.freeze(['duckLaenge', 'duckDb']);

/**
 * @param {{canvas: HTMLElement, hand: HTMLElement, sonst: object, mass: () => {breite: number, hoehe: number},
 *   vorn: () => {z: object, grund: object, schlagMs: number}|null, stelleZug: (z: object, werte: object|null) => void,
 *   projekt: () => object, adresse: () => string, sende: Function, melde: Function, tat: Function}} o  `vorn` nennt die kräftige
 *   Spur mit der gemeinsamen Kurve, `stelleZug` zeigt die Werte an ihrem Zug (`null`: die Hand ist weg)
 * @returns {{beginnt: Function, zieht: Function, endet: Function, bricht: Function}} die Taten für `griff`
 */
export function pumpGriff({canvas, hand, sonst, mass, vorn, stelleZug, projekt, adresse, sende, melde, tat}) {
  const satz = canvas.title; let z = null, alt = null;
  const neu = w => ({duckLaenge: griffWerte('duckLaenge', alt.duckLaenge, w.laenge), duckDb: griffWerte('duckDb', alt.duckDb, w.tiefe)});
  const lz = liveZug({element: canvas, sende, beiFehler: melde, live: w => Object.entries(neu(w)).flatMap(([art, werte]) => griffBefehle(projekt(), art, werte)),
    ende: w => { const n = neu(w), rumpf = spurRumpf(adresse(), z.name, 'duckDb', n.duckDb); for (const [id, l] of n.duckLaenge) rumpf.spuren[id].duckLaenge = l; void tat(rumpf); }});
  const setze = w => {
    stelleZug(z, {duckLaenge: w.laenge, duckDb: w.tiefe});
    hand.textContent = `${wertText(SPUR_REGLER.duckLaenge, w.laenge, formatiere)} · ${wertText(SPUR_REGLER.duckDb, w.tiefe, formatiere)}`;
  };
  const los = () => { for (const art of ARTEN) lasse(z.el[art]); stelleZug(z, null); hand.textContent = ''; };
  canvas.addEventListener('pointerenter', () => { const v = vorn(); canvas.title = v ? `Ziehen: „${v.z.name}“ pumpt nach rechts länger, nach unten tiefer` : satz; });
  return {
    beginnt: e => {
      const v = vorn(); z = v?.z ?? null; if (!z) return sonst.beginnt(e);
      const p = projekt(), spuren = spurenVon(p, adresse()).filter(t => z.spuren.some(s => s.id === t.id)); alt = {};
      for (const art of ARTEN) { greife(z.el[art]); alt[art] = spuren.map(t => [t.id, spurwerte(p, adresse(), t)[art]]); }
      const a = {laenge: anzeigeWert('duckLaenge', alt.duckLaenge.map(([, x]) => x)), tiefe: anzeigeWert('duckDb', alt.duckDb.map(([, x]) => x))};
      return {a, w: a, mass: mass(), kurve: v.grund, schlagMs: v.schlagMs};
    },
    zieht: (s, dx, dy, e) => { if (!z) return sonst.zieht(s, dx, dy, e); s.w = pumpZug(s.a, dx, dy, s.mass, s.kurve, s.schlagMs, e.altKey); setze(s.w); lz.wert(s.w); },
    endet: s => { if (!z) return sonst.endet(s); los(); lz.ende(s.w); },
    bricht: s => { if (!z) return sonst.bricht(s); if (s) { setze(s.a); lz.abbrechen(s.a); } los(); },
  };
}
