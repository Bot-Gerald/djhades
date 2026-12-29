// Was man hört, wenn eine Fahrt einen Regler führt. Die Anzeige soll zeigen, was wirklich klingt.
import { PEGELBAHNEN, bahnenImMuster } from './geraet-musterklang.js';

/** Subticks je Tick in `{ tick, subTick }` (wie `MusicalTime` der Engine). */
const SUBTICKS_JE_TICK = 4294967296;
/** Krümmung der exponentiellen Kurve, wie `EXP_KRUEMMUNG` in `fahrten.rs` und `projekt/automation.rs`. */
const EXP_KRUEMMUNG = 4;

/** Das Kurvenwort eines Punkts wie `Kurve::aus` der Engine: `linear`, `gehalten` oder `exponentiell`. */
export function fahrtKurve(wort) {
  if (['gehalten', 'hold', 'step', 'halten'].includes(wort)) return 'gehalten';
  if (['exponentiell', 'exponential', 'exp'].includes(wort)) return 'exponentiell';
  return 'linear';
}

/** Ein Zeitpunkt `{ tick, subTick }` in Ticks; ein fehlender oder kaputter ist NaN. */
function ticksVon(zeit) {
  const tick = Number(zeit?.tick);
  const sub = Number(zeit?.subTick ?? 0);
  return Number.isFinite(tick) && Number.isFinite(sub) ? tick + sub / SUBTICKS_JE_TICK : NaN;
}

/** Der Wert einer Strecke von `von` nach `bis` beim Anteil `t`. */
export function streckenWert(kurve, von, bis, t, log = false) {
  if (t >= 1) return bis;
  const u = Math.max(0, t);
  const form = kurve === 'gehalten' ? 0 : kurve === 'exponentiell' ? Math.expm1(EXP_KRUEMMUNG * u) / Math.expm1(EXP_KRUEMMUNG) : u;
  // Am Anfang der Strecke genau ihr Wert (der Umweg über log2 gäbe 99,99999999999997 statt 100).
  if (form === 0) return von;
  if (log && von > 0 && bis > 0) {
    const a = Math.log2(von);
    return 2 ** (a + (Math.log2(bis) - a) * form);
  }
  return von + (bis - von) * form;
}

/**
 * Die eingeschaltete Bahn im Muster `musterId`, die den Regler `kennung` der Spur `spurId` führt (beim Pegel die
 * Pegelbahn), vorbereitet für `fahrtWertBei`: `{ id, pegel, punkte: [{ t, wert, kurve }] }` in der Reihenfolge der Zeit;
 * ohne eine solche null. Je Muster gibt es höchstens eine Bahn je Ziel (Validierung der Engine).
 */
export function fahrtBahn(projekt, spurId, kennung, musterId) {
  const [id] = bahnenImMuster(projekt, [spurId], kennung, musterId);
  if (!id) return null;
  const bahn = projekt.automation.find((b) => b.id === id);
  const punkte = (bahn?.points ?? [])
    .map((q) => ({ t: ticksVon(q.at), wert: Number(q.value), kurve: fahrtKurve(q.curve) }))
    .filter((q) => Number.isFinite(q.t) && Number.isFinite(q.wert))
    .sort((a, b) => a.t - b.t);
  if (!punkte.length) return null;
  return { id, pegel: kennung === 'pegelDb' || PEGELBAHNEN.includes(bahn.parameter), punkte };
}

/**
 * Der Wert, den die Bahn beim Tick `tick` des klingenden Musters spielt, in der Einheit des Knopfs `param` (Katalog:
 * `kurve`, `stufen`, `min`): ein Geräteregler über seine Strecken, der Pegel in dB aus dem letzten Punkt. Null, wenn
 * es keinen Wert gibt (keine Bahn, keine Stelle, ein Pegel vor seinem ersten Punkt).
 */
export function fahrtWertBei(bahn, param, tick) {
  const punkte = bahn?.punkte;
  if (!punkte?.length || !Number.isFinite(tick)) return null;
  if (bahn.pegel) {
    let faktor = null;
    for (const q of punkte) {
      if (q.t > tick) break;
      faktor = q.wert;
    }
    if (faktor === null) return null;
    const boden = Number.isFinite(param?.min) ? param.min : -60;
    return faktor > 0 ? Math.max(boden, 20 * Math.log10(faktor)) : boden;
  }
  const letzter = punkte[punkte.length - 1];
  let w;
  if (tick < punkte[0].t) w = punkte[0].wert;
  else if (tick >= letzter.t) w = letzter.wert;
  else {
    let i = 0;
    while (i + 1 < punkte.length && punkte[i + 1].t <= tick) i++;
    const a = punkte[i];
    const b = punkte[i + 1];
    w = streckenWert(a.kurve, a.wert, b.wert, b.t > a.t ? (tick - a.t) / (b.t - a.t) : 1, param?.kurve === 'log');
  }
  return Array.isArray(param?.stufen) && param.stufen.length > 0 ? Math.round(w) : w;
}
