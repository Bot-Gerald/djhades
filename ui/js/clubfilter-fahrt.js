// Der Clubfilter als Ziel einer Fahrt. Er sitzt über der ganzen Musik: Seine Bahn gehört keiner Spur, ihr Ziel ist der
// Sequenzer selbst.
import { griffText } from './spureffekte.js';

/** So heißt das Ziel dort, wo sonst der Name einer Spur steht. */
export const CLUB_NAME = 'Clubfilter';
const regler = (id, name, min, vorgabe, mehr) => Object.freeze({ id, name, einheit: '', min, max: 1, vorgabe, kurve: 'lin', mitte: null, stufen: null, fein: 0.01, ...mehr });
/** Die zwei Regler, die eine Fahrt führt. Der Biss steht fest: Er ist Klangfarbe, keine Bewegung. */
export const CLUB_REGLER = Object.freeze({
  'clubfilter.position': regler('clubfilter.position', 'Filter', -1, 0, { mitte: 0, fein: 0.001, wort: (w) => griffText(w) }),
  'clubfilter.resonanz': regler('clubfilter.resonanz', 'Resonanz', 0, 0.5, { alsProzent: true }),
});

/** Der Sequenzer mit dieser Kennung: `{ seqDeck, regler }`, `seqDeck` ist `null` am globalen; `null`, wenn sie eine Spur meint. */
export function clubZiel(projekt, id) {
  if (!id) return null;
  if (projekt?.globalSequencer?.id === id) return { seqDeck: null, regler: projekt.globalSequencer.state?.mix?.regler };
  const d = projekt?.decks?.find((x) => x?.id === id && Number.isInteger(x.address));
  return d ? { seqDeck: String.fromCharCode(97 + d.address), regler: d.sequencer?.mix?.regler } : null;
}
/** Die Kennung des Sequenzers an dieser Adresse (`global` oder `a` bis `p`), sonst `null`. */
export function clubKennung(projekt, besitzer = 'global') {
  if (!besitzer || besitzer === 'global') return projekt?.globalSequencer?.id ?? null;
  return projekt?.decks?.find((d) => d?.address === String(besitzer).toLowerCase().charCodeAt(0) - 97)?.id ?? null;
}
/** Der gespeicherte Wert; `undefined`, wenn Ziel und Kennung keinen Clubfilter meinen. */
export function clubWert(projekt, id, kennung) {
  const p = CLUB_REGLER[kennung], z = p && clubZiel(projekt, id);
  return z ? z.regler?.[kennung] ?? p.vorgabe : undefined;
}
