// Welche Art Bild die Zeichenschleife des Pults zeichnet.
//
// Rein: kein DOM, kein Zeitgeber, keine Wirkung beim Import.

/** Spätestens nach so vielen Millisekunden kommt ein volles Bild, solange ohnehin gezeichnet wird. */
export const VOLLBILD_SPAETESTENS_MS = 250;

/**
 * @param {{schmutzig: boolean, bedient?: boolean, zeichnetOhnehin: boolean, studioSpielt?: boolean, jetzt: number,
 * letztesVoll: number}} lage `bedient`: Eine Bedienung wartet auf ihr volles Bild. `zeichnetOhnehin`: Ein Deck
 * läuft oder der Sequenzer; `studioSpielt`: Das Sequenzer-Studio ist zu sehen und spielt eine Zeitlinie. Dessen
 * Lauf steht nicht in `sequenzer.laeuft`, das nur den Sechzehn-Schritt-Takt kennt: Ohne das Feld rückten Rack und
 * Piano Roll nur mit den Berichten (10 Hz). `jetzt` und `letztesVoll` in Millisekunden derselben Uhr
 * (`performance.now()`).
 * @returns {'voll'|'schlank'|'keins'}
 */
export function bildArt({ schmutzig, bedient = false, zeichnetOhnehin, studioSpielt = false, jetzt, letztesVoll }) {
  if (schmutzig) return 'voll';
  if (!zeichnetOhnehin && !studioSpielt && !bedient) return 'keins';
  return jetzt - letztesVoll >= VOLLBILD_SPAETESTENS_MS ? 'voll' : 'schlank';
}

/**
 * Wie schnell die Position eines Decks zwischen zwei Berichten fortläuft, in Dateisekunden je Sekunde:
 * 0 ohne Track, im Stand, am Ende und beim Warten auf Material, sonst `1 + p / 100`. `p` ist die Grenze,
 * wenn das Deck an ihr begrenzt ist, sonst der gewünschte Pitch (nicht endlich: 0).
 *
 * Dieselbe Regel wie `wirksameRate` in `welle3d-zeit.js` (die Kopfuhr der 3D-Ansicht), ohne deren Import:
 * Das Pult soll nicht an der 3D-Seite hängen.
 *
 * @param {object|null|undefined} deck Deckobjekt des Statusberichts
 * @returns {number}
 */
export function wirksameDeckRate(deck) {
  if (!deck?.hatTrack || !deck.laeuft || deck.amEnde || deck.wartetAufQuelle) return 0;
  const p = deck.pitchGrenze?.begrenzt ? deck.pitchGrenze.maxProzent : deck.pitchProzent;
  return Math.max(0, 1 + (Number.isFinite(p) ? p : 0) / 100);
}
