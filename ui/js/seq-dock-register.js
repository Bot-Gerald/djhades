// Die Anmeldestelle des Studio-Docks.
//
// Wer einen Reiter mitbringt (Gerät, Noten, Fahrten, Mixer, Griffe), meldet ihn hier an, statt den Rahmen `seq-arbeitsplatz.js` zu ändern.

const reiter = new Map();
const hoerer = new Set();

const melde = (id) => { for (const h of hoerer) h(id); };

export function dockReiterAnmelden(eintrag) {
  if (!eintrag?.id || typeof eintrag.bauen !== 'function') throw new TypeError('Ein Reiter braucht id und bauen()');
  reiter.set(eintrag.id, Object.freeze({ reihe: 100, ...eintrag }));
  melde(eintrag.id);
  return () => { if (reiter.delete(eintrag.id)) melde(eintrag.id); };
}

export function dockReiter() {
  return [...reiter.values()].sort((a, b) => a.reihe - b.reihe);
}

export function dockReiterBeobachten(h) {
  hoerer.add(h);
  return () => hoerer.delete(h);
}
