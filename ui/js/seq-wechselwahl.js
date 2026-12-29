// Wann ein gedrücktes Muster einsetzt: sofort an derselben Stelle, oder auf der nächsten vollen 1, 4, 8 oder 16 mit seinem
// ersten Takt. Ein Knopf hinter den acht Kacheln; die Wahl merkt sich der Browser.
import { symbol } from './symbole.js';

export const WECHSEL = Object.freeze([0, 1, 4, 8, 16]);
const SCHLUESSEL = 'hades-studio-wechseltakte';

/** Der gemerkte Wert, sonst „sofort“. */
export function wechselLesen(ablage = globalThis.localStorage) {
  try { const n = Number(ablage?.getItem(SCHLUESSEL)); return WECHSEL.includes(n) ? n : 0; } catch { return 0; }
}
export const naechsterWechsel = (n, seite = 1) => WECHSEL[(Math.max(0, WECHSEL.indexOf(n)) + seite + WECHSEL.length) % WECHSEL.length];
export const wechselSatz = (n) => (n === 0 ? 'Musterwechsel im Lauf: sofort, an derselben Stelle'
  : n === 1 ? 'Musterwechsel im Lauf: auf dem nächsten Takt, von vorn' : `Musterwechsel im Lauf: auf den nächsten vollen ${n} Takten, von vorn`);

/** @returns {{ knopf: HTMLButtonElement, takte: () => number }} */
export function erstelleWechselwahl({ ablage = globalThis.localStorage } = {}) {
  let takte = wechselLesen(ablage);
  const knopf = Object.assign(document.createElement('button'), { type: 'button', className: 'seq-wechselwahl' }), zahl = document.createElement('span');
  // Das Wort steht erst, wo die Zeile Platz hat (`seq-dock.css`).
  const wort = Object.assign(document.createElement('span'), { className: 'seq-wechselwahl-wort' });
  const sofort = symbol('blitz', 16), warten = symbol('wechselauf', 16);
  knopf.append(sofort, warten, zahl, wort);
  function zeige() {
    knopf.dataset.takte = String(takte); zahl.textContent = takte ? String(takte) : '';
    wort.textContent = takte === 0 ? 'sofort' : takte === 1 ? 'Takt' : 'Takte';
    knopf.title = `${wechselSatz(takte)}. Klick: weiter, Rechtsklick: zurück`;
    knopf.setAttribute('aria-label', wechselSatz(takte));
  }
  function stelle(seite) {
    takte = naechsterWechsel(takte, seite); zeige();
    try { ablage?.setItem(SCHLUESSEL, String(takte)); } catch {  }
  }
  knopf.addEventListener('click', () => stelle(1));
  knopf.addEventListener('contextmenu', (e) => { e.preventDefault(); e.stopPropagation(); stelle(-1); });
  knopf.addEventListener('keydown', (e) => {
    const seite = { ArrowRight: 1, ArrowUp: 1, ArrowLeft: -1, ArrowDown: -1 }[e.key];
    if (seite) { e.preventDefault(); e.stopPropagation(); stelle(seite); }
  });
  zeige();
  return { knopf, takte: () => takte };
}
