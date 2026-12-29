// Ein vorhandener Editor adressiert Global oder genau ein Deck.
import { DECK_KUERZEL } from './protocol.js';

const DECK_BEFEHLE = new Set([
  'seqSave', 'seqLoad', 'seqStart', 'seqStop', 'seqBpm', 'seqAngleichen', 'seqClip', 'seqStep',
  'seqClear', 'seqFill', 'seqCopy', 'seqNote', 'seqSlot', 'seqSlotCopy', 'seqChainStep',
  'seqChainLength', 'seqStepNote', 'seqStepGate', 'seqStepVelocity',
  'seqStepRatchet', 'seqChoke', 'seqKlang', 'seqKlangParam', 'seqPreset', 'seqNoteAn',
  'seqNoteAus', 'seqAutomation', 'seqSwing', 'seqHumanize', 'seqVoices',
  // seqSpielweise traegt sein seqDeck selbst; steht hier, damit ein Aufruf ohne
  // Adresse im Deck-Editor nicht still verworfen wird. seqZeitlinieAktivieren/-Stopp
  // gehoeren nicht hierher: sie tragen ihre Adresse immer, ein zweites Feld wiese
  // die Engine ab (deny_unknown_fields).
  'seqSpielweise', 'seqStimmeGain', 'seqVoiceEq', 'seqVoiceFilter', 'seqVoiceSend', 'seqFx',
  'seqClipTonhoehe',
  // Geräteknöpfe: Die Engine kennt `seqDeck` an seqGeraetParam; ohne diesen Eintrag verwürfe der Deck-Editor
  // jeden Zug still. Die Knöpfe geben ihre Adresse selbst mit, das hier ist der Rückweg.
  'seqGeraetParam',
]);

export function adressiereSeq(befehl, deck) {
  if (!befehl || !deck || !befehl.type?.startsWith('seq')) return befehl;
  if (befehl.type === 'seqList') return befehl;
  if (Object.hasOwn(befehl, 'seqDeck')) return befehl;
  if (!DECK_KUERZEL.includes(deck)) return null;
  return DECK_BEFEHLE.has(befehl.type) ? { ...befehl, seqDeck: deck } : null;
}

export function seqEditorStatus(bericht, deck) {
  return deck
    ? bericht?.decks?.find((d) => d.deck === deck)?.sequenzer ?? null
    : bericht?.sequenzer ?? null;
}

/**
 * Slices aus dem Schnitt.
 *
 * Der Schnitt legt Ausschnitte auf Stimmen der Engine (`seqClipAusschnitt`). Das
 * Projekt des Sequenzers erfährt davon nichts; ohne diesen Merker lüde sein Öffnen
 * den Klang des Projekts über sie.
 */
const sliceSchluessel = (adresse) => `hades-seq-slices-${adresse || 'global'}`;

export function sliceGemerkt(adresse) {
  try {
    const liste = JSON.parse(localStorage.getItem(sliceSchluessel(adresse)) ?? 'null');
    const gut = Array.isArray(liste) ? liste.filter((z) => Number.isInteger(z?.nr) && z.nr >= 0
      && [z.anfang, z.laenge, z.abtastrate].every(Number.isSafeInteger)) : [];
    return gut.length ? gut : null;
  } catch { return null; }
}

/** Je Stimme gilt der jüngste Ausschnitt; frühere anderer Stimmen bleiben. */
export function sliceMerken(adresse, eintraege) {
  const neu = new Map((sliceGemerkt(adresse) ?? []).map((z) => [z.nr, z]));
  for (const z of eintraege) neu.set(z.nr, { nr: z.nr, anfang: z.anfang, laenge: z.laenge, abtastrate: z.abtastrate });
  let gespeichert=false;
  try { localStorage.setItem(sliceSchluessel(adresse), JSON.stringify([...neu.values()])); gespeichert=true; } catch { /* Private Ablage. */ }
  // storage meldet sich nur in anderen Fenstern. Das offene Studio dieser
  // Seite erhält dieselbe Änderung ausdrücklich, ohne auf Neuladen zu warten.
  if (gespeichert&&typeof globalThis.CustomEvent === 'function') globalThis.dispatchEvent?.(
    new CustomEvent('hades-seq-slices', {detail:{adresse:adresse || 'global'}}));
  return gespeichert;
}

/** Stellt alte Merker nur dann wieder her, wenn der letzte eigene Wert noch gilt. */
export function sliceMerkerRueckwegStand(aktuell, vorher, eigeneNachwerte) {
  const werte=new Map((Array.isArray(aktuell)?aktuell:[]).map(z=>[z.nr,{...z}]));
  const alt=new Map((Array.isArray(vorher)?vorher:[]).map(z=>[z.nr,{...z}]));
  const gleich=(a,b)=>!!a&&!!b&&['nr','anfang','laenge','abtastrate'].every(k=>a[k]===b[k]);
  const wiederhergestellt=[],konflikt=[];
  for(const eigen of eigeneNachwerte||[]) {
    if(!gleich(werte.get(eigen.nr),eigen)){konflikt.push(eigen.nr);continue;}
    if(alt.has(eigen.nr))werte.set(eigen.nr,alt.get(eigen.nr));
    else werte.delete(eigen.nr);
    wiederhergestellt.push(eigen.nr);
  }
  return {eintraege:[...werte.values()],wiederhergestellt,konflikt};
}

/** CAS-geschuetzte lokale Gegenbuchung fuer die vom Schnitt gesetzten Stimmen. */
export function sliceMerkerZurueck(adresse, vorher, eigeneNachwerte) {
  const ergebnis=sliceMerkerRueckwegStand(sliceGemerkt(adresse),vorher,eigeneNachwerte);
  let gespeichert=true;
  try {
    if(ergebnis.wiederhergestellt.length) {
      if(ergebnis.eintraege.length)localStorage.setItem(sliceSchluessel(adresse),JSON.stringify(ergebnis.eintraege));
      else localStorage.removeItem(sliceSchluessel(adresse));
    }
  } catch { gespeichert=false; }
  if(gespeichert&&ergebnis.wiederhergestellt.length&&typeof globalThis.CustomEvent==='function')
    globalThis.dispatchEvent?.(new CustomEvent('hades-seq-slices',{detail:{adresse:adresse||'global'}}));
  return {...ergebnis,gespeichert};
}

export function sliceVergessen(adresse) {
  try { localStorage.removeItem(sliceSchluessel(adresse)); } catch { /* Private Ablage. */ }
}

export function deckSequenzerAktivieren(id, deck) {
  return DECK_KUERZEL.includes(deck)
    ? { type: 'deckInhalt', id, deck, inhalt: 'sequenzer' }
    : null;
}
