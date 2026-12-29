// Der Stift über der Tonfahrt der Kick: was der Druck auf An und Aus mitstellt.
//
// Punkte und Strich stellen dieselben Knöpfe, aus denen ohne Stift die Fahrt entsteht: Tiefe, Schnalz, Dauer, Ton.
import { alsWerte, aufDerFahrt } from './geraet-bild-tonkurve.js';
import { runde } from './geraet-katalog.js';
import { traegtMusterKlang } from './geraet-musterklang.js';
import { fahrtAuf } from './geraet-regler.js';
import { fundamentFahrt } from './klangprobe.js';
import { BOGEN, HOEHE, ZEICHNEN, ZEIT, stelleZeit, zuHalbton } from './tonkurve.js';
import { schlagModell } from './trommel-modell.js';

const DAUER = 'vcokick.sweepMs';
/** Die sechs Knöpfe der Tonfahrt, in der Reihenfolge der Platte. */
export const FAHRTKNOEPFE = Object.freeze(['vcokick.tuneHz', 'vcokick.sweepSemitones', DAUER, 'vcokick.sweepCurve', 'vcokick.snapSemitones', 'vcokick.snapMs']);
/** Die Regler der gezeichneten Linie: drei Punkte und vier Bögen. */
export const LINIE = Object.freeze([...ZEIT, ...HOEHE, ...BOGEN]);
/** Weicht die Linie nirgends weiter von der Fahrt ab, die ihre Knöpfe ohne Stift ergeben (HT), hat noch niemand gezeichnet. */
const UNBERUEHRT = 0.35;

// ── Das Gedächtnis ──────────────────────────────────────────────────────────────────────────────────────────────
const SCHLUESSEL = 'hades-kick-stift', HOECHSTENS = 120;
let hier = [];
/** `[{ ort, spur, preset, davor, gezeichnet }]`, das jüngste hinten. Ohne Speicher gilt, was dieses Fenster weiß. */
function gemerkt() {
  try {
    const da = JSON.parse(globalThis.localStorage?.getItem(SCHLUESSEL) ?? 'null');
    if (Array.isArray(da)) hier = da.filter((x) => x && typeof x === 'object');
  } catch { /* gesperrt oder unlesbar */ }
  return hier;
}
/** @typedef {{ projekt?: object, geraet?: object, spur?: string, muster?: string|null }} Kick um welche Kick es geht; ohne `spur` wird nichts gemerkt */
const platzVon = ({ projekt, geraet, spur, muster }) => ({ ort: [projekt?.id, spur, traegtMusterKlang(projekt) ? muster : ''].join('|'), spur, preset: `${geraet?.preset?.quelle}|${geraet?.preset?.kennung}` });
function merke(kick, seiten) {
  if (!kick.spur) return;
  const platz = platzVon(kick);
  hier = [...gemerkt().filter((x) => x.ort !== platz.ort), { ...platz, ...seiten }].slice(-HOECHSTENS);
  try { globalThis.localStorage?.setItem(SCHLUESSEL, JSON.stringify(hier)); } catch { /* voll oder gesperrt */ }
}
/** Was für diese Kick gemerkt ist und `passt`, sonst das jüngste ihrer Spur. */
function hole(kick, passt) {
  if (!kick.spur) return null;
  const { ort, spur, preset } = platzVon(kick), da = gemerkt().filter((x) => x.spur === spur && x.preset === preset && passt(x));
  return da.find((x) => x.ort === ort) ?? da.at(-1) ?? null;
}

/** Die Dauer, die der Kick des Startstücks beim Tempo von jetzt gehört; keiner anderen. */
const dauerImTempo = ({ projekt, spur }) => (spur && projekt?.extensions?.fundament?.kick === spur ? fundamentFahrt(projekt.globalSequencer?.state?.tempoBpm) : undefined);
/** Geht die Dauer noch mit dem Tempo, fehlt sie: Zurück kommt dann die, die das Tempo verlangt. */
function stellung(kick, lies, mehr = []) {
  const soll = dauerImTempo(kick), mitTempo = soll !== undefined && [soll, kick.projekt.extensions.fundament.fahrtMs].includes(lies(DAUER));
  return Object.fromEntries([...FAHRTKNOEPFE, ...mehr].filter((id) => !(mitTempo && id === DAUER)).map((id) => [id, lies(id)]));
}

// ── Der Druck ───────────────────────────────────────────────────────────────────────────────────────────────────
/**
 * Was der Druck auf den Stift mitstellt, auf dem Raster der Regler; Knöpfe nur, wo sich etwas ändert.
 *
 * Wer schon gezeichnet hat, bekommt seine Kick zurück. Aus: Die Kick davor kommt zurück, die Linie bleibt für das nächste Mal stehen.
 * @param {boolean} an
 * @param {(id: string) => number} wert was man gerade hört
 * @param {(id: string) => object|null} param
 * @param {Kick & { gespeichert?: (id: string) => number }} [kick] `gespeichert`: der Wert ohne Fahrt; er zählt, wo etwas gemerkt wird
 */
export function stiftStellt(an, wert, param, { gespeichert = wert, ...kick } = {}) {
  const lies = gespeichert, gleich = (id, a, b) => runde(param(id), a) === runde(param(id), b), aufRaster = (id, w) => [id, runde(param(id), w)];
  const ton = (w, stufe) => schlagModell('kick', (id) => (id === ZEICHNEN ? stufe : param(id) ? w(id) : undefined)).ton;
  const leer = LINIE.every((id) => gleich(id, lies(id), param(id).vorgabe)), seite = an ? 'gezeichnet' : 'davor';
  // Die Knöpfe einer Zeichnung gehören zu ihrer Linie: Liegt eine andere da, stellen sie nichts.
  const da = hole(kick, (x) => x[seite] && (!an || LINIE.every((id) => gleich(id, x.gezeichnet[id], lies(id)))));
  const soll = da && !(an && leer) ? { [DAUER]: dauerImTempo(kick), ...da[seite] } : {};
  const knoepfe = Object.fromEntries(FAHRTKNOEPFE.filter((id) => Number.isFinite(soll[id]) && !gleich(id, soll[id], lies(id))).map((id) => aufRaster(id, soll[id])));
  if (an) {
    merke(kick, { davor: stellung(kick, lies), gezeichnet: leer ? null : da?.gezeichnet ?? null });
    return leer ? Object.fromEntries(Object.entries(alsWerte(aufDerFahrt(ton(wert, 1)))).map(([id, w]) => aufRaster(id, w))) : knoepfe;
  }
  const { hz, fahrt, dauer } = ton(lies, 1);
  let weit = 0;
  for (let k = 0; k < 96; k += 1) { const t = stelleZeit(k, 96) * dauer; weit = Math.max(weit, Math.abs(zuHalbton(hz(t) / fahrt(t)))); }
  // Auch wer einen Punkt fahren lässt, hat gezeichnet: Sein Regler zurück auf der Vorgabe schaltete die Fahrt aus.
  const gezeichnet = !leer && (Object.keys(knoepfe).length > 0 || weit > UNBERUEHRT || LINIE.some((id) => fahrtAuf(kick.projekt, kick.spur, id)));
  merke(kick, { davor: da?.davor ?? null, gezeichnet: gezeichnet ? stellung(kick, lies, LINIE) : null });
  return leer || gezeichnet ? knoepfe : { ...knoepfe, ...Object.fromEntries(LINIE.map((id) => [id, param(id).vorgabe])) };
}
/**
 * Eine fertige Form legt sich auf die Kick und schaltet den Stift dabei ein. Die Knöpfe der Zeichnung, die dabei verschwindet, bleiben
 * gemerkt, bis „aus“ die Form an ihre Stelle setzt: Strg + Z bringt ihre Linie wieder, und der Stift findet sie.
 */
export function vorDerForm(lies, kick) {
  if (!(lies(ZEICHNEN) >= 0.5)) merke(kick, { davor: stellung(kick, lies), gezeichnet: hole(kick, (x) => x.ort === platzVon(kick).ort)?.gezeichnet ?? null });
}
