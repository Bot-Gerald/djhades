// Reiner Schutz vor einem veralteten oder fremden Vergleichsauftrag.
import { DECK_KUERZEL } from './protocol.js';

// Nur die wirkliche Auswahl aktiver Karten melden. Verborgene gespeicherte
// Vorgaben sind kein angewendeter Vergleich und bleiben in der Ablage.
export function vergleichSichtAus(aktiveDecks, leseWahl) {
  return DECK_KUERZEL.map(k => {
    if (!aktiveDecks.includes(k)) return null;
    const v = leseWahl(k);
    return v !== k && aktiveDecks.includes(v) ? v : null;
  });
}

export function vergleichAuftragPasst(ereignis, sitzung, stand, aktiveDecks, jetzt = Date.now()) {
  const a = ereignis?.auftrag;
  if (ereignis?.sitzung !== sitzung || !Number.isSafeInteger(a?.nr) || a.nr <= 0) return false;
  if (!Number.isSafeInteger(a.gueltigBisMs) || jetzt >= a.gueltigBisMs) return false;
  if (!Array.isArray(a.basis) || a.basis.length !== 16 || stand.length !== 16) return false;
  if (!a.basis.every((v, i) => v === stand[i])) return false;
  return aktiveDecks.includes(a.deck)
    && (a.vergleich === null || (a.vergleich !== a.deck && aktiveDecks.includes(a.vergleich)));
}
