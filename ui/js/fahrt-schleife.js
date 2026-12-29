// Eine Fahrtschleife füllt ihr Muster, auch wenn es länger wird.
//
// Im Projekt steht sie ausgerollt da, als gewöhnliche Bahn; nur ihr Vermerk (`fahrtschleifen`, `fahrt-tat.js`) nennt die Länge eines
// Umlaufs.
import { nurPunkte, punkteVon, tickVonZeit } from './fahrt-abschnitt.js';
import { PUNKTE_MAX } from './fahrt-grenzen.js';
import { alsBewegungen } from './fahrt-rechnung.js';
import { vermerke } from './fahrt-tat.js';
import { erkenne, laengeSperre, umlaufSperre } from './regler-bewegung.js';

const wann = (q) => tickVonZeit(q.at);

/** Die Punkte der Schleife `bahn` für ein Muster, das von `von` auf `bis` Ticks wächst: vorn dieselben, dahinter Umlauf um Umlauf. */
function ausgerollt(bahn, weite, von, bis) {
  const punkte = [...(bahn.points ?? [])].sort((a, b) => wann(a) - wann(b)), kern = punkte.filter((q) => wann(q) < weite);
  if (!kern.length) return punkte;
  const heraus = punkte.filter((q) => wann(q) < von), haelt = (q) => nurPunkte(bahn) || q.curve === 'gehalten';
  // Eine Bahn, die auch ein längeres Muster spielt, reicht schon weiter.
  const ende = Math.max(bis, wann(punkte.at(-1)));
  let nr = Math.max(-1, ...punkte.map((q) => Number(/:(\d+)$/.exec(q.id)?.[1] ?? -1)));
  for (let ab = Math.floor(von / weite) * weite; ab <= ende; ab += weite) for (const q of kern) {
    const t = ab + wann(q), davor = heraus.at(-1);
    // Auf dem Ende und dahinter steht nur, worauf die letzte Strecke noch zuläuft.
    if (t < von || davor && (wann(davor) >= ende || t >= ende && haelt(davor))) continue;
    heraus.push({ ...q, id: `${bahn.id}:${++nr}`, at: { ...q.at, tick: q.at.tick + ab } });
  }
  return heraus;
}

/**
 * Warum die Schleife `bahn` mit Umläufen von `weite` Ticks nicht in ein Muster von `laenge` Ticks passt: der Satz des Menüs am Regler, mit
 * der Länge, die geht, davor die Spur; leer: Sie passt. Welche Kurve der Regler hat, sagt hier niemand: Es gilt die, in der eine
 * Form zu erkennen ist. Eine von Hand gedrehte Bewegung behält ihre Punkte, wenn sie länger wird.
 */
export function schleifenSperre(projekt, bahn, weite, laenge) {
  const w = punkteVon(bahn).map((q) => q.w), min = Math.min(...w), max = Math.max(...w);
  let satz = null;
  for (const [kurve, unten, oben] of [['log', min / 8, max * 8], ['lin', 2 * min - max, 2 * max - min]]) {
    if (satz !== null || kurve === 'log' && !(min > 0)) continue;
    const param = { id: bahn.parameter, min: unten, max: oben, kurve, stufen: null }, [s] = alsBewegungen([{ spur: bahn.targetId, bahn, weite }], param), f = erkenne(s.periode, weite, param);
    if (f) satz = laengeSperre(f.form, weite, laenge, { param, b: f.b, z: f.z });
  }
  satz ??= umlaufSperre(weite, laenge, () => punkteVon(bahn).filter((q) => q.t < weite).length);
  const spur = projekt.tracks?.find((t) => t.id === bahn.targetId)?.name ?? 'Der Clubfilter';
  return satz && `${spur} schwingt: ${satz}`;
}

/**
 * Die Bahnen des Projekts, wenn das Muster `musterId` auf `laenge` Ticks wächst: Seine Schleifen laufen in den neuen Takten weiter. Passt
 * eine nicht, ein Fehler mit dem Satz, der weiterhilft; geändert ist dann nichts.
 */
export function schleifenFuellen(projekt, musterId, laenge) {
  const bahnen = projekt.automation, muster = projekt.patterns?.find((m) => m.id === musterId), von = tickVonZeit(muster?.length), { laengen } = vermerke(projekt);
  if (!bahnen || !(laenge > von)) return bahnen;
  const hier = new Set((muster.automationIds ?? []).filter((id) => laengen[id] > 0));
  return bahnen.map((b) => {
    if (!hier.has(b.id)) return b;
    const points = ausgerollt(b, laengen[b.id], von, laenge);
    if (!nurPunkte(b) && points.length > PUNKTE_MAX) throw Error(schleifenSperre(projekt, b, laengen[b.id], laenge) || `Eine Fahrt hätte ${points.length} Punkte, höchstens ${PUNKTE_MAX} sind möglich.`);
    return { ...b, points };
  });
}
