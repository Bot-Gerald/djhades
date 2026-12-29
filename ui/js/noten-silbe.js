// Welche Silbe einer Aufnahme eine Note singt, ohne dass jede sie selbst nennen muss. `note.silbe` zählt ab 1 wie am Pult.

/** So nah beieinander (Ticks) ist es ein Anschlag. */
export const EIN_ANSCHLAG = 40;
const stelle = (n) => n.start.tick + (n.start.subTick ?? 0) / 4294967296;

/** Die Silben einer Spur in der Folge der Zeit, je Einsatz eine: `[[Tick, Silbe], …]`; leer, wenn keine Note eine trägt. */
export function silbenReihe(noten, spur) {
  const reihe = noten.filter((n) => n.silbe > 0 && n.trackId === spur).map((n) => [stelle(n), n.silbe]).sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  return reihe.filter((e, i) => i === 0 || e[0] !== reihe[i - 1][0]);
}

/** Die Silbe einer Note, ab 1: ihre eigene, sonst die geerbte; 0, wenn das Gerät entscheidet. */
export function silbeVon(note, reihe) {
  if (note.silbe > 0) return note.silbe;
  if (!reihe.length) return 0;
  const start = stelle(note);
  let i = reihe.length;
  while (i > 0 && reihe[i - 1][0] > start) i -= 1;
  const davor = reihe[i - 1], danach = reihe[i];
  if (davor && danach && danach[0] - start <= EIN_ANSCHLAG && danach[0] - start < start - davor[0]) return danach[1];
  return (davor ?? danach)[1];
}

/** Dieselbe Note mit anderer Silbe; `null` oder 0 nimmt sie weg. Ohne Änderung dieselbe Note. */
export function mitSilbe(note, silbe) {
  if ((note.silbe ?? 0) === (silbe || 0)) return note;
  const { silbe: _weg, ...rest } = note;
  return silbe > 0 ? { ...rest, silbe: Math.min(64, Math.round(silbe)) } : rest;
}
