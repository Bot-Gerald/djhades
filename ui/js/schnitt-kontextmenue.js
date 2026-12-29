/**
 * Das Kontextmenü der Schnittfläche.
 *
 * Es steht an der Stelle des Browsermenüs („Zurück“, „Neu laden“, „Speichern
 * unter“) und sagt, was man mit dem Clip tun kann.
 */

import { symbol } from './symbole.js';
import { tasten } from './tasten-system.js';

/**
 * @typedef {object} MenueEintrag
 * @property {string} wort Was dasteht (höchstens drei, vier Wörter).
 * @property {string} [taste] Die Taste, die dasselbe tut.
 * @property {string} [symbol] Name aus dem Symbolsatz.
 * @property {() => void} tut Was ein Klick auslöst.
 * @property {string} [grund] Warum der Eintrag gerade nicht geht — er ist dann
 *   gesperrt, bleibt aber lesbar und sagt den Grund (`title`).
 * @property {boolean} [trenner] Eine Linie über diesem Eintrag.
 */

/**
 * Baut das Menü einmal und gibt zurück, womit man es zeigt.
 *
 * @param {object} [mehr]
 * @param {() => void} [mehr.beiSchluss] Läuft, wenn das Menü zugeht — die
 *   Fläche gibt dort den Fokus zurück.
 * @returns {{element: HTMLElement, zeige: (x: number, y: number, eintraege: MenueEintrag[], name?: string, rueckgabe?: () => void) => void, schliesse: () => void}}
 */
export function baueKontextmenue(mehr = {}) {
  const feld = document.createElement('div');
  feld.id = 'schnitt-kontext';
  feld.className = 'schnitt-kontext';
  feld.setAttribute('popover', '');
  feld.setAttribute('role', 'menu');
  document.body.append(feld);

  const knoepfe = () => [...feld.querySelectorAll('button:not(:disabled)')];
  /** Wohin der Fokus geht, wenn dieses Menü zugeht: der Aufrufer weiss es besser als die Fläche. */
  let rueckgabe = null;
  const schliesse = () => { if (feld.matches(':popover-open')) feld.hidePopover(); };

  // Das offene Menü behält seine Tasten (wie das Rasterfeld): Die Pfeile wandern durch die Einträge statt die
  // Marke der Fläche zu rücken, und Escape schließt das Menü, statt die Auswahl zu leeren.
  feld.addEventListener('keydown', (e) => {
    e.stopPropagation();
    const liste = knoepfe();
    const i = liste.indexOf(document.activeElement);
    const geh = (n) => { e.preventDefault(); liste[(n + liste.length) % liste.length]?.focus(); };
    if (e.key === 'ArrowDown') geh(i + 1);
    else if (e.key === 'ArrowUp') geh(i < 0 ? liste.length - 1 : i - 1);
    else if (e.key === 'Home') geh(0);
    else if (e.key === 'End') geh(liste.length - 1);
    else if (e.key === 'Escape') { e.preventDefault(); schliesse(); }
  });
  feld.addEventListener('toggle', (e) => {
    if (e.newState === 'open') return;
    if (feld.matches(':popover-open')) return;
    const eigene = rueckgabe;
    rueckgabe = null;
    if (eigene) eigene();
    else mehr.beiSchluss?.();
  });
  // Ein Rechtsklick IM Menü öffnet nicht das Menü des Browsers darüber.
  feld.addEventListener('contextmenu', (e) => e.preventDefault());

  function zeige(x, y, eintraege, name = 'Clip', rueckgabeNeu = null) {
    schliesse();
    rueckgabe = rueckgabeNeu;
    feld.replaceChildren();
    feld.setAttribute('aria-label', name);
    for (const eintrag of eintraege) {
      const knopf = document.createElement('button');
      knopf.type = 'button';
      knopf.className = 'schnitt-kontext-eintrag';
      knopf.setAttribute('role', 'menuitem');
      if (eintrag.trenner) knopf.dataset.trenner = 'true';
      const bild = document.createElement('span');
      bild.className = 'schnitt-kontext-bild';
      if (eintrag.symbol) bild.append(symbol(eintrag.symbol, 16));
      const wort = document.createElement('span');
      wort.className = 'schnitt-kontext-wort';
      wort.textContent = eintrag.wort;
      knopf.append(bild, wort);
      if (eintrag.taste) {
        const taste = document.createElement('kbd');
        taste.textContent = tasten(eintrag.taste);
        knopf.append(taste);
      }
      if (eintrag.grund) {
        knopf.disabled = true;
        knopf.title = eintrag.grund;
      }
      knopf.addEventListener('click', () => {
        schliesse();
        eintrag.tut();
      });
      feld.append(knopf);
    }
    feld.style.setProperty('left', `${Math.max(4, x)}px`);
    feld.style.setProperty('top', `${Math.max(4, y)}px`);
    feld.showPopover();
    // Erst jetzt hat es eine Größe: ganz ins Fenster, lieber nach links und nach oben als abgeschnitten.
    const r = feld.getBoundingClientRect();
    if (r.right > window.innerWidth - 4) feld.style.setProperty('left', `${Math.max(4, window.innerWidth - r.width - 4)}px`);
    if (r.bottom > window.innerHeight - 4) feld.style.setProperty('top', `${Math.max(4, window.innerHeight - r.height - 4)}px`);
    knoepfe()[0]?.focus();
  }

  return { element: feld, zeige, schliesse };
}
