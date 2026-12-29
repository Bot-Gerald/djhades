// Das Muster für den Rechenkern: je Note zwölf Bytes. Was das Programm aus einer Note macht, macht es auch hier: Ein Wirbel wird zu
// mehreren Schlägen (`append_note` in `engine/src/projekt/planung/compiler.rs`), und bei Kokytos nennt eine Note ihre Silbe.
import { silbenReihe, silbeVon } from '../programm/js/noten-silbe.js';

/** Ein Wirbel füllt höchstens einen Schritt (Ticks), und mehr Noten nimmt der Kern nicht (`EREIGNISSE` in `studio.rs`). */
const SCHRITT = 240, HOECHSTENS = 8192;

/**
 * `noten` im Format des Dokuments, `nr`: Kennung einer Spur → ihr Platz im Kern. Je Eintrag Tick, Länge (0: der Klang endet selbst), Spur,
 * Ton, Stärke, Silbe. Auf demselben Tick geht es nach der Spur, wie in der Engine: Davon hängt ab, welche Hat die andere abschneidet.
 */
export function packe(noten, nr) {
  const silben = new Map(), aus = [];
  for (const n of noten) {
    const spur = nr.get(n.trackId);
    if (spur === undefined) continue;
    if (!silben.has(spur)) silben.set(spur, silbenReihe(noten, n.trackId));
    const einmal = n.mode === 'oneShot', ab = n.start.tick, dauer = Math.max(1, n.duration.tick), fenster = Math.min(dauer, SCHRITT);
    const schlaege = Math.max(1, Math.round(n.ratchet ?? 1)), silbe = silbeVon(n, silben.get(spur));
    for (let q = 0; q < schlaege; q += 1) {
      const von = ab + Math.floor(fenster * q / schlaege), bis = q + 1 < schlaege ? ab + Math.floor(fenster * (q + 1) / schlaege) : ab + dauer;
      aus.push([von, einmal ? 0 : Math.max(1, bis - von), spur, n.pitch, n.velocity, silbe]);
    }
  }
  aus.sort((a, b) => a[0] - b[0] || a[2] - b[2]);
  if (aus.length > HOECHSTENS) aus.length = HOECHSTENS;
  const v = new DataView(new ArrayBuffer(12 * aus.length));
  aus.forEach(([tick, laenge, ...rest], i) => {
    v.setUint32(12 * i, tick, true); v.setUint32(12 * i + 4, laenge, true);
    rest.forEach((x, k) => v.setUint8(12 * i + 8 + k, x));
  });
  return v.buffer;
}
