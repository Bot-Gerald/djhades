// Der Schreiber des gemessenen Schlags: Aus den Messbildern einer Trommelspur (`abgriff.js`) schreibt er den letzten Schlag
// ab seinem Einsatz mit, Tal und Spitze je Zeitscheibe, dazu das Lauteste jedes Bandes. Er bleibt stehen, bis der nächste
// kommt.
import { BAENDER, HUELLE } from './abgriff.js';

/** Ein neuer Einsatz: Der Ausschlag springt über das 1,9-Fache dessen, was gerade noch klingt, frühestens nach 45 ms. */
const EINSATZ_SPRUNG = 1.9, EINSATZ_AB = 0.012, EINSATZ_PAUSE_MS = 45, NACHKLANG_MS = 30;
/** Weiter schreibt er nie: Das längste Zeitfenster ist zehn Sekunden. */
const BIS_MS = 10000;

const klemme = (x, a, b) => Math.min(b, Math.max(a, x));

export function erstelleSchlagSchreiber() {
  const baender = new Float32Array(BAENDER);
  const stand = { t: [], tal: [], oben: [], spitze: 0, seit: Infinity, baender };
  let klingtNach = 0, zuletzt = 0, jeBild = 1000 / 60;
  function leere() {
    stand.t.length = stand.tal.length = stand.oben.length = 0;
    stand.spitze = 0;
    stand.seit = Infinity;
    klingtNach = 0;
    baender.fill(0);
  }
  return {
    stand,
    leere,
    /** Nimmt ein Messbild; `true`, wenn danach etwas Neues dasteht. */
    nimm(d, jetzt) {
      if (d.huelleS === 0) return false;
      // Das Bild nennt, wie lang seine Hülle ist. Eine ältere Engine tut das nicht: Dann gilt der mittlere Abstand der letzten Bilder.
      jeBild += (klemme(jetzt - zuletzt, 4, 70) - jeBild) * (zuletzt ? 0.15 : 0);
      zuletzt = jetzt;
      const je = (d.huelleS > 0 ? d.huelleS * 1000 : jeBild) / HUELLE, werte = d.huelleFein ?? d.huelle, faktor = d.da ? (d.huelleFein ? 1 : 1 / 127) : 0;
      let neues = false;
      for (let i = 0; i < HUELLE; i += 1) {
        const tal = werte[2 * i] * faktor, oben = werte[2 * i + 1] * faktor, hoch = Math.max(oben, -tal);
        if (hoch > EINSATZ_AB && hoch > EINSATZ_SPRUNG * klingtNach && !(stand.seit < EINSATZ_PAUSE_MS)) {
          leere();
          stand.seit = 0;
        }
        klingtNach = Math.max(hoch, klingtNach * Math.exp(-je / NACHKLANG_MS));
        if (stand.seit > BIS_MS) { if (stand.seit < Infinity) stand.seit += je; continue; }
        stand.t.push(stand.seit);
        stand.tal.push(tal);
        stand.oben.push(oben);
        stand.spitze = Math.max(stand.spitze, hoch);
        stand.seit += je;
        neues = true;
      }
      if (neues && d.da) for (let i = 0; i < BAENDER; i += 1) baender[i] = Math.max(baender[i], d.spektrum[i]);
      return neues;
    },
  };
}
