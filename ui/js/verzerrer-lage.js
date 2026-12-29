/**
 * Zwei Spuren übereinander, eine sauber, eine durch den Verzerrer.
 *
 * Der Verzerrer kommt 39 Frames später und dreht um seine Körpergrenze die Phase. Allein hört man das nicht.
 */
import { neuerEffekt } from './effektfolge-modell.js';
import { effektRezeptTat } from './schnitt-fx-modell.js';
import { seqBesitzer } from './seq-projekt.js';

/** Wie viele Verzerrer die Engine in dieser Spur rechnet. */
const verzerrerIn = (t) => (t.channel?.effects ?? []).filter((e) => e.kind === 'distortionChain' && e.enabled !== false && e.bypassed !== true && e.mix > 0).length;
const klangVon = (t) => `${t.content?.instrument?.name}|${t.content?.instrument?.sampleSourceId ?? ''}`;

let zuletzt = {projekt: null, adresse: '', spur: '', lage: null};

/**
 * Die Spur, die mit dieser zusammen klingt und dabei weniger Verzerrer trägt, oder null. Verglichen wird nur gleicher Klang
 * mit gleichen Noten: Zwei verschiedene Klänge laufen ohnehin nicht im selben Takt der Welle. Gezählt werden die Muster, in
 * denen beide spielen; dort müssen sechs Zehntel der kleineren Spur übereinanderliegen.
 */
export function saubereLage(projekt, adresse, spurId) {
  if (zuletzt.projekt === projekt && zuletzt.adresse === adresse && zuletzt.spur === spurId) return zuletzt.lage;
  zuletzt = {projekt, adresse, spur: spurId, lage: suche(projekt, adresse, spurId)};
  return zuletzt.lage;
}

function suche(projekt, adresse, spurId) {
  let besitzer; try { besitzer = seqBesitzer(projekt, adresse); } catch { return null; }
  const ich = besitzer.spuren.find((t) => t.id === spurId), meine = ich ? verzerrerIn(ich) : 0;
  if (!meine) return null;
  const andere = new Map(besitzer.spuren.filter((t) => t !== ich && t.enabled !== false && klangVon(t) === klangVon(ich) && verzerrerIn(t) < meine)
    .map((t) => [t.id, {spur: t, hier: 0, moeglich: 0, gemeinsam: 0}]));
  if (!andere.size) return null;
  for (const m of besitzer.muster) {
    const meineNoten = new Set();
    for (const n of m.notes) if (n.trackId === spurId) meineNoten.add(`${n.start.tick}|${n.pitch}`);
    if (!meineNoten.size) continue;
    for (const n of m.notes) { const a = andere.get(n.trackId); if (!a) continue; a.hier++; if (meineNoten.has(`${n.start.tick}|${n.pitch}`)) a.gemeinsam++; }
    for (const a of andere.values()) { a.moeglich += Math.min(meineNoten.size, a.hier); a.hier = 0; }
  }
  const beste = [...andere.values()].sort((a, b) => b.gemeinsam - a.gemeinsam)[0];
  return beste.gemeinsam >= 2 && beste.gemeinsam >= 0.6 * beste.moeglich ? beste.spur : null;
}

/** Der Effekt für die saubere Spur: derselbe Verzerrer ohne Zerrung, mit derselben Körpergrenze. */
export function lageEffekt(verzerrer) {
  const effekt = neuerEffekt('distortionChain'), rein = effektRezeptTat(effekt, 'unverzerrt');
  return {...effekt, mix: rein.mix, parameters: {...rein.parameters, splitHz: verzerrer.parameters.splitHz}};
}
