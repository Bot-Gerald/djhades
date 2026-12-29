/**
 * Wohin ein Zug landet — gefragt, bevor der Zeiger loslässt.
 *
 * Dieselbe Rechnung wie beim Ablegen.
 */
import {
  verschiebenKlage, clipVerschieben, kollisionsKlage, kollisionsText,
  clipsKopieren, clipsEinfuegen, einfuegenKlage, raste,
} from './schnitt-modell.js';

/** Der Satz, wenn ein einzelner Clip nicht abgelegt werden kann und das Modell keinen eigenen Grund nennt. */
export const ZU_TIEF_SATZ = 'So tief nicht — hoechstens die halbe Laenge darf ueberlappen';

/** Der Satz, wenn eine Zug-Kopie dort nicht hinpasst und das Modell keinen eigenen Grund nennt. */
export const KOPIE_KEIN_PLATZ_SATZ = 'Die Kopie passt dort nicht — dort liegt schon etwas';

/** Der Satz, wenn die Zug-Kopie genau auf dem Original läge. */
export const KOPIE_AUF_ORIGINAL_SATZ = 'Die Kopie läge genau auf dem Original — weiter ziehen';

/** Die Vorsilbe der Kennungen, die eine Vorschau der Zug-Kopie würfeln würde — sie erreichen nie das Modell. */
const VORSCHAU_BASIS = '__zugziel';

/**
 * Das Urteil über einen Zug.
 *
 * @param {object} m Die Fläche vor dem Zug.
 * @param {{ids: string[], dTakt: number, dSpur: number, kopie?: boolean,
 *          einzeln?: {id: string, spur: number, startTakt: number}|null}} auftrag
 *   `ids` die festgehaltenen Ziele, `dTakt`/`dSpur` das gemeinsame Delta (gerastet und an der Gruppe begrenzt —
 *   `gruppenDelta`), `einzeln` die Ziellage, wenn genau ein Clip zieht (dann gilt `clipVerschieben` mit seiner
 *   Kollisionsregel, wie beim Ablegen).
 * @returns {{geht: boolean, klage: string|null, bewegt: boolean, lage: {startTakt: number, spur: number}|null,
 *           gerueckt: string|null, clips: number, spuren: number}}
 *   `lage` nur für einen einzelnen Clip (auch als Kopie): wo das Modell ihn wirklich hinlegt. `gerueckt` der Satz,
 *   wenn die Kollisionsregel ihn dabei an eine Kante rückt. `spuren`: auf wie vielen Spuren die Ziele landen.
 */
export function zugUrteil(m, auftrag) {
  const ids = [...new Set(Array.isArray(auftrag?.ids) ? auftrag.ids : [])];
  const dTakt = Number(auftrag?.dTakt) || 0;
  const dSpur = Number(auftrag?.dSpur) || 0;
  const kopie = auftrag?.kopie === true;
  const clips = Array.isArray(m?.clips) ? m.clips.filter((c) => ids.includes(c.id)) : [];
  const spuren = new Set(clips.map((c) => c.spur + dSpur)).size;
  const urteil = { geht: true, klage: null, bewegt: dTakt !== 0 || dSpur !== 0, lage: null, gerueckt: null, clips: clips.length, spuren };
  if (!clips.length) return { ...urteil, geht: false, klage: 'es ist nichts gewählt' };

  if (kopie) {
    if (!urteil.bewegt) return { ...urteil, geht: false, klage: KOPIE_AUF_ORIGINAL_SATZ };
    // Wie `ablegeKopie`: die linke Kante und die oberste Spur der Ablage, um das Delta verschoben.
    const vorlage = clipsKopieren(m, ids);
    const zielTakt = raste(Math.min(...clips.map((c) => c.startTakt)) + dTakt, 0);
    const zielSpur = Math.min(...clips.map((c) => c.spur)) + dSpur;
    const neu = vorlage ? clipsEinfuegen(m, vorlage, zielTakt, zielSpur, VORSCHAU_BASIS) : null;
    if (!neu) {
      return { ...urteil, geht: false, klage: (vorlage && einfuegenKlage(m, vorlage, zielTakt, zielSpur, VORSCHAU_BASIS)) || KOPIE_KEIN_PLATZ_SATZ };
    }
    if (clips.length === 1) {
      const gesetzt = neu.clips.find((c) => c.id === `${VORSCHAU_BASIS}0`);
      if (gesetzt) urteil.lage = { startTakt: gesetzt.startTakt, spur: gesetzt.spur };
      urteil.gerueckt = kollisionsText(neu);
    }
    return urteil;
  }

  // Wer nicht bewegt, ändert nichts — und wird auch nicht beurteilt.
  if (!urteil.bewegt) return urteil;

  if (clips.length === 1 && auftrag?.einzeln) {
    // Der einzelne Clip geht den Weg des Ablegens (`clipVerschieben`, frei — gerastet ist schon): samt der
    // Kollisionsregel, die ihn an eine Kante rücken oder ablehnen kann.
    const { id, spur, startTakt } = auftrag.einzeln;
    const versuch = clipVerschieben(m, id, spur, startTakt, 0);
    if (!versuch) {
      const liegend = clips[0];
      const klage = kollisionsKlage(m, { ...liegend, spur, startTakt: Math.max(0, startTakt) }) || ZU_TIEF_SATZ;
      return { ...urteil, geht: false, klage };
    }
    const gesetzt = versuch.clips.find((c) => c.id === id);
    if (gesetzt) urteil.lage = { startTakt: gesetzt.startTakt, spur: gesetzt.spur };
    urteil.gerueckt = kollisionsText(versuch);
    return urteil;
  }

  // Die Gruppe: dasselbe Urteil wie das Ablegen (`verschiebenKlage` ist die Rechnung von `clipsVerschieben`).
  const klage = verschiebenKlage(m, ids, dTakt, dSpur);
  return klage ? { ...urteil, geht: false, klage } : urteil;
}
