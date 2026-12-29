import { KANALFADER_MIN_DB } from './faderkurve.js';

/** Nur die bewusste Öffnungsflanke eines geladenen, angehaltenen Decks. */
export function faderStartNoetig(an, vorherDb, nachherDb, deck) {
  return an === true && Number.isFinite(vorherDb) && Number.isFinite(nachherDb)
    && vorherDb <= KANALFADER_MIN_DB && nachherDb > KANALFADER_MIN_DB
    && deck?.hatTrack === true && deck?.laeuft === false;
}
