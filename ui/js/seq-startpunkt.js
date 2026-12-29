import { kettenLage, kettenVersatz } from './seq-abspielkopf.js';

/*
 * Der Startpunkt des Sequenzer-Studios.
 *
 * Eine Stelle im gezeigten Muster, in Sechzehnteln ab 0, an der „Start“ beginnt.
 */

/** Rastet eine Stelle im Lineal (Sechzehntel, frei) auf das Raster (`raster` Sechzehntel je Stufe): auf die
 * nächste Linie, wie eine Stelle im Lineal der Schnittseite, und nie hinter die letzte Stufe vor dem Musterende
 * (`schritte`). `null`, wenn eine der Zahlen nicht taugt. */
export function seqStartpunktRasten(schritt, raster, schritte) {
  if (!Number.isFinite(schritt) || !(raster > 0) || !(schritte > 0)) return null;
  const letzte = Math.max(0, Math.ceil(schritte / raster) * raster - raster);
  return Math.max(0, Math.min(letzte, Math.round(schritt / raster) * raster));
}

/** Die Stelle in der Zählung des Lineals: Takt.Viertel ab 1 („2.3“), zwischen den Vierteln mit dem Sechzehntel
 * dahinter („2.3.2“, ein halbes als „2.3.2,5“). */
export function seqStartpunktText(schritt) {
  const takt = Math.floor(schritt / 16), imTakt = schritt - takt * 16;
  const viertel = Math.floor(imTakt / 4), rest = imTakt - viertel * 4;
  const kopf = `${takt + 1}.${viertel + 1}`;
  return rest === 0 ? kopf : `${kopf}.${String(+(rest + 1).toFixed(3)).replace('.', ',')}`;
}

/**
 * Wo „Start“ auf der Zeitachse des Plans beginnt, in Takten zu vier Vierteln: das `abTakt` von
 * `seqZeitlinieAktivieren`. `folge` ist, was die Engine spielt, ausgelegt wie für `kettenLage` - die Kette oder das
 * eine spielende Muster als Kette aus einem Glied; `muster` ist das gezeigte Muster, `ppq` die Ticks je Viertel.
 *
 * Antwort `{takt, grund}`.
 */
export function seqStartTakt(schritt, { ppq, folge, muster }) {
  if (!Number.isFinite(schritt) || schritt < 0 || !(ppq > 0)) return { takt: null, grund: null };
  const versatz = kettenVersatz(folge, muster);
  if (versatz === null) return { takt: null, grund: 'fehlt' };
  const laenge = folge.find(g => g.muster === muster && g.wiederholungen > 0).laenge;
  const tick = schritt * ppq / 4;
  if (!(tick < laenge)) return { takt: null, grund: 'hinten' };
  const ziel = versatz + tick;
  return { takt: ziel > 0 ? ziel / (ppq * 4) : null, grund: null };
}

/**
 * Wo es nach einem Halt weitergeht, den niemand gedrückt hat. Muster und Kette laufen im Kreis, gezählt wird darum im
 * letzten Umlauf. `null` ohne gültige Folge oder Stelle.
 */
export function seqWeiterTakt(tick, { ppq, folge }) {
  if (!(ppq > 0) || !kettenLage(folge, tick)) return null;
  const gesamt = folge.reduce((summe, g) => summe + g.laenge * g.wiederholungen, 0);
  return Math.floor((tick % gesamt) / (ppq * 4));
}
