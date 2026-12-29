// Führt eine Fahrt des Stücks diesen Regler gerade? Die eine Regel für jeden, der im Lauf an ihm dreht.
import { CLUB_REGLER } from './clubfilter-fahrt.js';
import { fahrtKurve } from './geraet-fahrtwert.js';

const TAKT = 3840;

/** Die laufende Kette des Sequenzers mit dieser Kennung; leer, wenn sie aus ist. */
function ketteVon(projekt, ziel) {
  const z = projekt?.globalSequencer?.id === ziel ? projekt.globalSequencer.state : projekt?.decks?.find((d) => d?.id === ziel)?.sequencer;
  return z?.chainEnabled ? z.chain ?? [] : [];
}
const laenge = (projekt, g) => (projekt.patterns?.find((m) => m.id === g.patternId)?.length?.tick ?? 0) * (g.repeats ?? 1);

/** Je Fahrt der Datei ihre Punkte in der Form von `fahrtWertBei`, einmal je Fassung. */
const BAHNEN = new WeakMap();
function bahnVon(fahrt) {
  let b = BAHNEN.get(fahrt);
  if (!b) BAHNEN.set(fahrt, b = { pegel: false, punkte: fahrt.points.map((q) => ({ t: q.at?.tick ?? 0, wert: q.value, kurve: fahrtKurve(q.curve) })) });
  return b;
}

/** Die Fahrt des Stücks, die `kennung` am Ziel `ziel` an der Stelle `lage` führt: `{ bahn, tick }` für `fahrtWertBei`, sonst `null`. */
export function kettenfahrt(projekt, ziel, kennung, lage) {
  if (!CLUB_REGLER[kennung] || !Number.isInteger(lage?.glied)) return null;
  const g = ketteVon(projekt, ziel)[lage.glied], fahrt = g?.sweeps?.find((f) => f.parameter === kennung);
  return fahrt?.points?.length ? { bahn: bahnVon(fahrt), tick: (lage.anteil ?? 0) * laenge(projekt, g) } : null;
}

/** Die Sequenzer, an denen der Ablauf gerade eine Fahrt des Filters malt. */
const GEMALT = new Set();
export const stueckMalt = (ziel, ja) => { if (ja) GEMALT.add(ziel); else GEMALT.delete(ziel); };

/** Die Regel fürs Loslassen: Führt hier eine Fahrt des Stücks, schreibt der Griff nichts und schaltet nichts aus. */
export const kettenfahrtFuehrt = (projekt, ziele, kennung, lage) =>
  ziele.some((ziel) => (GEMALT.has(ziel) && !!CLUB_REGLER[kennung]) || kettenfahrt(projekt, ziel, kennung, lage) !== null);

/** Führt sie hier oder ab der nächsten Eins? Was erst dann käme („Mitte auf 1“), fiele ihr sonst ins Wort. */
export function kettenfahrtFuehrtGleich(projekt, ziel, kennung, lage) {
  if (kettenfahrt(projekt, ziel, kennung, lage)) return true;
  const kette = ketteVon(projekt, ziel), g = kette[lage?.glied];
  if (!g || (1 - (lage.anteil ?? 0)) * laenge(projekt, g) > TAKT) return false;
  for (let k = 1; k <= kette.length; k++) {
    const glied = (lage.glied + k) % kette.length;
    if (kette[glied].repeats !== 0) return kettenfahrt(projekt, ziel, kennung, { glied, anteil: 0 }) !== null;
  }
  return false;
}
