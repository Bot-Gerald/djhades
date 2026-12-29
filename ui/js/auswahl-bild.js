// Bilder in Auswahlfeldern: Jede Option trägt ihr Zeichen, die geschlossene Taste zeigt das der gewählten.
//
// Das `select` bleibt ein `select`: Wert, `change`, Tastatur und Vorlesetext sind dieselben.

import { symbol } from './symbole.js';

/** Die vier Filtertypen: der Sweep fällt nach beiden Seiten, die anderen zeigen ihren Durchlass. */
export const FILTER_BILDER = Object.freeze({ sweep: 'kanalfilter', lp: 'tiefpass', hp: 'hochpass', bp: 'bandpass' });

/**
 * Setzt je Option ein Symbol vor das Wort. Ein zweiter Aufruf ändert nichts.
 *
 * @param {HTMLSelectElement|null|undefined} feld
 * @param {Readonly<Record<string, string>>} bilder Wert der Option → Name aus `symbole.js`
 * @param {number} [groesse] Kantenlänge in px
 */
export function bebildere(feld, bilder, groesse = 12) {
  if (!feld || !globalThis.CSS?.supports?.('appearance', 'base-select') || feld.dataset.bebildert === 'ja') return;
  feld.dataset.bebildert = 'ja';
  const doc = feld.ownerDocument;
  for (const option of feld.options) if (Object.hasOwn(bilder, option.value)) option.prepend(symbol(bilder[option.value], groesse, doc));
  // Erst jetzt die Taste: `selectedcontent` klont die gewählte Option beim Einsetzen und danach bei jeder neuen Wahl.
  const taste = doc.createElement('button');
  taste.type = 'button';
  taste.append(doc.createElement('selectedcontent'));
  feld.prepend(taste);
}
