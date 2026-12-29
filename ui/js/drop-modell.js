// Der Drop ohne Seite: dieselben Regeln wie `engine/src/audio/dsp/griffe/drop.rs`, damit die Anzeige zwischen zwei Berichten der
// Engine nicht raten muss, und das Bild der Fläche.

/** Vier Takte Spannung, ein Feld je Schlag. */
export const FELDER = 16;
const TAKT = 4;
/** Nach frühestens so vielen Schlägen ist die Spannung voll, und so nah darf die Eins beim Loslassen sein (`AUFBAU`, `FRIST`). */
export const AUFBAU = 12.5, FRIST = 1 / 16;

const einsNach = (lage, frueh) => Math.ceil((lage + frueh) / TAKT - 1e-6) * TAKT;

/** Wie viele der sechzehn Schläge schon vorbei sind, wenn jemand `lage` Schläge nach einer Eins drückt. */
export const anfangBei = (lage) => FELDER - (einsNach(lage, AUFBAU) - lage);

export const restBei = (lage) => einsNach(lage, FRIST) - lage;

/** Wo der Kopf steht, 0 bis 16. Ist die Spannung voll, kreist er im letzten Takt: Man sieht weiter, wann die Eins kommt. */
export const kopfBei = (schlaege) => (schlaege < FELDER ? Math.max(0, schlaege) : FELDER - TAKT + (schlaege % TAKT));

/** Die Lage im Takt, 0 bis 4. */
export const lageBei = (schlaege) => ((schlaege % TAKT) + TAKT) % TAKT;

/**
 * Setzt ein Muster, das eben bestellt ist, erst nach der Eins ein, die in `restMs` kommt? `antwort.restTakte` nennt die Engine, solange
 * es wartet; fehlt es, klingt das Muster schon. Ganz ohne Antwort (`null`) zählt, dass sie rund 85 ms voraus schreibt.
 */
export const kommtSpaeter = (antwort, restMs, schlagMs) => (antwort ? (antwort.restTakte ?? 0) * TAKT * schlagMs > restMs + 2 * schlagMs : restMs < 120);

/**
 * Stärke an der Stelle `y` der Fläche: Die obere Hälfte ist voll, darunter wird es bis zur Kante schwächer.
 * @param {number} y
 * @param {number} oben Oberkante
 * @param {number} hoch Höhe
 */
export function staerkeBei(y, oben, hoch) {
  const tief = ((y - oben) / Math.max(1, hoch) - 0.5) * 2;
  return Math.round((1 - 0.7 * Math.min(1, Math.max(0, tief))) * 100) / 100;
}

/** Stützstellen je Feld. */
const STUETZEN = 24;

/** Höhe des Bildes am Schlag `x`: Der Wirbel verdichtet sich, Rauschen steigt darunter, der letzte Schlag ist still. */
function hoehe(x) {
  if (x >= FELDER - 1) return 0.015;
  const hiebe = x < 8 ? 1 : x < 12 ? 2 : x < 14 ? 4 : 8;
  const anteil = x / (FELDER - 1);
  const s = (x * hiebe) % 1;
  return Math.max((0.34 + 0.6 * anteil ** 1.3) * Math.exp(-2.6 * s), 0.04 + 0.46 * anteil ** 2.2);
}

function umriss(anzahl, breite, hoch, h) {
  const mitte = hoch / 2, oben = [], unten = [];
  for (let i = 0; i <= anzahl; i += 1) {
    const x = (i / anzahl * breite).toFixed(1), w = h(i / anzahl) * mitte;
    oben.push(`${x} ${(mitte - w).toFixed(1)}`);
    unten.push(`${x} ${(mitte + w).toFixed(1)}`);
  }
  return `M${oben.join('L')}L${unten.reverse().join('L')}z`;
}

/** Die sechzehn Felder als geschlossener Pfad. */
export const spannungPfad = (breite, hoch) => umriss(FELDER * STUETZEN, breite, hoch, (t) => hoehe(Math.min(t * FELDER + 0.001, FELDER)));

/** Der Einschlag daneben: voll da, dann lange weg. */
export const einschlagPfad = (breite, hoch) => umriss(STUETZEN, breite, hoch, (t) => Math.exp(-2.4 * t));
