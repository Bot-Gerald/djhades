/**
 * Fahrten auf Effektregler. In der Oberfläche heißt ein Effektregler `fx/<Effekt>/<Regler>` und läuft damit durch
 * denselben Weg wie ein Geräteregler: mitschreiben, behalten, Schleife, Fahrt ausschalten. Im Projekt ist es eine Bahn
 * mit `effectId` und `parameter`.
 */
import { effektName, effektParameter } from './schnitt-fx-modell.js';

/**
 * An einem Befehl, der nur zum Vergleichen hinausgeht. Ein Symbol kommt nicht auf den Draht; die Engine lehnt jedes Feld ab, das sie nicht
 * kennt.
 */
export const VERGLEICH = Symbol('Vergleich');

const FEST = ['beats', 'length'];
export const fxKennung = (effektId, feld) => `fx/${effektId}/${feld}`;
/** `{ effektId, feld }` einer Effektkennung, oder null für einen Geräteregler. */
export function fxAus(kennung) {
  if (typeof kennung !== 'string' || !kennung.startsWith('fx/')) return null;
  const ende = kennung.lastIndexOf('/');
  return ende > 3 ? { effektId: kennung.slice(3, ende), feld: kennung.slice(ende + 1) } : null;
}
export const fxEffekt = (projekt, spurId, fx) => projekt?.tracks?.find((t) => t.id === spurId)?.channel?.effects?.find((e) => e.id === fx?.effektId) ?? null;
/** Der gespeicherte Wert eines Effektreglers. */
export function fxWert(projekt, spurId, fx) {
  const e = fxEffekt(projekt, spurId, fx), w = ['mix', 'damping'].includes(fx?.feld) ? e?.[fx.feld] : e?.parameters?.[fx?.feld];
  return Number.isFinite(w) ? w : undefined;
}
/** Der Regler wie im Gerätekatalog beschrieben, oder null, wenn er nicht fahren kann. */
export function fxParam(projekt, spurId, fx) {
  const e = fxEffekt(projekt, spurId, fx), d = effektParameter(e?.kind)?.find((x) => x.feld === fx.feld);
  if (!d || d.fest || d.typ === 'auswahl' || FEST.includes(d.feld)) return null;
  const vorgabe = fxWert(projekt, spurId, fx) ?? d.min;
  return { id: fxKennung(fx.effektId, fx.feld), name: `${effektName(e.kind)} ${d.wort}`, einheit: d.einheit, min: d.min, max: d.max, vorgabe,
    kurve: d.log || (d.einheit === 'Hz' && d.min > 0) ? 'log' : 'lin', mitte: null, fein: d.schritt,
    stufen: d.typ === 'schalter' ? [{ wert: 0, name: 'aus' }, { wert: 1, name: 'an' }] : null };
}
