// „Die App ist neuer als diese Seite“.
//
// Nach einem Paketwechsel verbindet sich eine offen gebliebene Seite von selbst mit der neuen Engine.
import { paketKennung } from './laufzeit-diagnose.js';

export const PAKET_SATZ = 'Die App ist neuer als diese Seite.';

/** Ohne Kennung (kein Paket, keine Antwort) gibt es keine Aussage. */
export const paketGewechselt = (erste, jetzt) => Boolean(erste && jetzt && erste !== jetzt);

/** Merkt das erste Paket und meldet jeden Wechsel des Befunds genau einmal. `merke` nimmt eine Antwort von `/laufzeit`. */
export function erstellePaketwaechter(melde = () => {}) {
  let erste = '', veraltet = false;
  return {
    veraltet: () => veraltet,
    merke(laufzeit) {
      const jetzt = paketKennung(laufzeit);
      if (!jetzt) return;
      erste ||= jetzt;
      if (paketGewechselt(erste, jetzt) === veraltet) return;
      veraltet = !veraltet;
      melde(veraltet);
    },
  };
}

/** Blendet den Streifen ein und aus. Er steht mit `hidden` fest im HTML von Pult und Schnitt. */
export function zeigeStreifen(an, blatt = document) {
  const streifen = blatt.getElementById('paket-hinweis');
  if (!streifen) return;
  if (an && !streifen.firstChild) {
    const taste = blatt.createElement('button');
    taste.type = 'button';
    taste.className = 'knopf knopf-schmal';
    taste.textContent = 'Neu laden';
    // Liegt der Schnitt als Reiter im Hauptfenster, sind beide alt.
    taste.addEventListener('click', () => (globalThis.top ?? globalThis).location.reload());
    streifen.append(`${PAKET_SATZ} `, taste);
  }
  streifen.hidden = !an;
}

const waechter = erstellePaketwaechter((an) => zeigeStreifen(an));
export const merkePaket = (laufzeit) => waechter.merke(laufzeit);
/** Holt sie selbst (Schnitt), einmal je Verbindung. */
export async function pruefePaket() {
  try {
    const antwort = await fetch('/laufzeit', { cache: 'no-store', signal: AbortSignal.timeout(10000) });
    if (antwort.ok) merkePaket(await antwort.json());
  } catch { /* Ohne Antwort keine Aussage. */ }
}
export const seiteVeraltet = () => waechter.veraltet();
