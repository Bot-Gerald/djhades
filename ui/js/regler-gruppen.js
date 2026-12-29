// Die Reglergruppen eines Klangs, so wie seine Gerätefront sie zeigt. Name, Zeichen und Reihenfolge stehen nur in den Plänen der
// Fronten; wer dieselben Regler noch einmal aufzählt („Neue Fahrt“), fragt hier.
import { CHARON_PLAN } from './geraet-front-acid.js';
import { ELYSION_PLAN } from './geraet-front-elysion.js';
import { EMPUSA_PLAN } from './geraet-front-empusa.js';
import { HEKATE_PLAN } from './geraet-front-hekate.js';
import { SPIELARTEN, klangbankPlan } from './geraet-front-klangbank.js';
import { KOKYTOS_PLAN } from './geraet-front-kokytos.js';
import { LETHE_PLAN } from './geraet-front-lethe.js';
import { PHLEGETHON_PLAN } from './geraet-front-phlegethon.js';
import { STYX_PLAN } from './geraet-front-styx.js';
import { TANTALOS_PLAN } from './geraet-front-tantalos.js';
import { THRENOS_PLAN } from './geraet-front-threnos.js';

const JE_KLANG = Object.freeze({
  acidladder: CHARON_PLAN, monoota: LETHE_PLAN, supersawpoly: ELYSION_PLAN, wavepoly: PHLEGETHON_PLAN, tuttipoly: HEKATE_PLAN,
  slicepoly: KOKYTOS_PLAN, tensionstring: TANTALOS_PLAN, phasepoly: EMPUSA_PLAN, fxsweep: STYX_PLAN.fxsweep, fxtone: STYX_PLAN.fxtone, fximpact: STYX_PLAN.fximpact,
});

/**
 * Der Plan der Front dieses Klangs; `null`, wo es keinen gibt (eine Trommel hat wenige Regler).
 * Alle Klangbänke teilen eine Klangart: Dort sagt `art`, welches Gerät es ist.
 */
export function planVon(klangart, art = null) {
  if (klangart !== 'bankpoly') return JE_KLANG[klangart] ?? null;
  return art === 'choir' ? THRENOS_PLAN : Object.hasOwn(SPIELARTEN, art ?? '') ? klangbankPlan(art) : null;
}

/** Was dieser Klang an Reglern hat: ohne die, die sein Plan als wirkungslos nennt. */
export const mitWirkung = (regler, plan) => (plan?.ohne ? regler.filter((p) => !plan.ohne.includes(p.id)) : regler);

/** Verteilt `regler` auf die Gruppen des Plans, jeden einmal. Was keine nennt, steht am Schluss unter „Mehr“; eine leere fällt weg. */
export function nachGruppen(regler, plan) {
  const offen = new Map(regler.map((p) => [p.id, p]));
  const nimm = (id) => { const p = offen.get(id); offen.delete(id); return p; };
  const teile = plan.gruppen.map((g) => ({ name: g.name, symbol: g.symbol, regler: [...(g.regler ?? []), ...[g.schalter ?? []].flat()].map(nimm).filter(Boolean) }));
  return [...teile, { name: 'Mehr', symbol: 'mehr', regler: [...offen.values()] }].filter((t) => t.regler.length);
}
