/**
 * Die Werkzeugwahl der Schnittfläche.
 */

import { symbol } from './symbole.js';

/**
 * Die Werkzeuge in der Reihenfolge der Leiste. `taste` steht im Titel,
 * `satz` in der Standzeile, sobald das Werkzeug gewählt ist — er sagt, was
 * ein Klick jetzt tut.
 */
export const WERKZEUGE = Object.freeze([
  {
    id: 'zeiger', wort: 'Zeiger', taste: '1', symbol: 'zeiger',
    satz: 'Zeiger — Clips wählen, verschieben und an den Kanten kürzen · Alt: frei · Strg: Kopie',
  },
  {
    id: 'klinge', wort: 'Klinge', taste: '2', symbol: 'klinge',
    satz: 'Klinge — ein Klick teilt den Clip unter dem Zeiger am Raster · Alt: frei · Umschalt: alle Spuren',
  },
  {
    id: 'schieben', wort: 'Schieben', taste: '3', symbol: 'schieben',
    satz: 'Schieben — der Inhalt wandert im Clip, die Kanten bleiben stehen',
  },
  {
    id: 'lupe', wort: 'Lupe', taste: '4', symbol: 'lupe',
    satz: 'Lupe — ein Klick zoomt hinein, Alt + Klick heraus',
  },
  {
    id: 'stumm', wort: 'Stumm', taste: '5', symbol: 'stumm',
    satz: 'Stumm — ein Klick schaltet den Clip aus oder wieder an; sein Pegel bleibt erhalten',
  },
].map(Object.freeze));

/** Das Werkzeug beim Laden — immer der Zeiger: Niemand soll eine Sitzung mit der Klinge in der Hand beginnen. */
export const WERKZEUG_VORGABE = 'zeiger';

/** Der Eintrag zu einer Kennung, oder `null`. */
export function werkzeugVon(id) {
  return WERKZEUGE.find((w) => w.id === id) ?? null;
}

/**
 * Welches Werkzeug ein Tastendruck meint — die Ziffern 1 bis 4, oben oder am
 * Ziffernblock, ohne jede Zusatztaste.
 *
 * `e.code` und nicht `e.key`: Auf einer Tastatur, deren Ziffernreihe erst mit
 * Umschalt Ziffern liefert, bliebe `key` ein Satzzeichen. Die Lage der Taste
 * ist gemeint, nicht ihr Zeichen.
 *
 * @returns {string|null}
 */
export function werkzeugAusTaste(e) {
  if (!e || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return null;
  const treffer = /^(?:Digit|Numpad)([1-9])$/.exec(String(e.code ?? ''));
  if (!treffer) return null;
  return WERKZEUGE.find((w) => w.taste === treffer[1])?.id ?? null;
}

/**
 * Baut die Werkzeugwahl: je Werkzeug ein Knopf mit Symbol.
 *
 * `aria-pressed` und kein Radio: Die Knöpfe stehen in einer Leiste voller
 * Knöpfe, und die Pfeiltasten gehören auf dieser Seite der Marke. Die Taste
 * ist der schnelle Weg, der Klick der sichtbare.
 *
 * @param {(id: string) => void} beiWahl
 * @param {((text: string|null) => void)|null} [beiHinweis] Zeigt einen Satz flüchtig; `null` nimmt ihn zurück.
 * @returns {HTMLElement}
 */
export function baueWerkzeugwahl(beiWahl, beiHinweis = null) {
  const gruppe = document.createElement('div');
  gruppe.className = 'schnitt-wz-wahl';
  gruppe.setAttribute('role', 'group');
  gruppe.setAttribute('aria-label', 'Werkzeug');
  for (const w of WERKZEUGE) {
    const knopf = document.createElement('button');
    knopf.type = 'button';
    knopf.className = 'schnitt-wz';
    knopf.dataset.werkzeug = w.id;
    knopf.setAttribute('aria-pressed', String(w.id === WERKZEUG_VORGABE));
    knopf.setAttribute('aria-keyshortcuts', w.taste);
    knopf.setAttribute('aria-label', `${w.satz}, Taste ${w.taste}`);
    knopf.title = `${w.wort} (Taste ${w.taste})`;
    knopf.append(symbol(w.symbol, 16));
    knopf.addEventListener('click', () => beiWahl(w.id));
    if (beiHinweis) {
      const sagen = () => beiHinweis(`${w.satz} (Taste ${w.taste})`);
      const schweigen = () => beiHinweis(null);
      knopf.addEventListener('pointermove', sagen);
      knopf.addEventListener('focus', sagen);
      knopf.addEventListener('pointerleave', schweigen);
      knopf.addEventListener('blur', schweigen);
    }
    gruppe.append(knopf);
  }
  return gruppe;
}

/** Zeigt an den Knöpfen, welches Werkzeug gewählt ist. */
export function zeigeWerkzeug(id, wurzel = document) {
  for (const knopf of wurzel.querySelectorAll('.schnitt-wz')) {
    knopf.setAttribute('aria-pressed', String(knopf.dataset.werkzeug === id));
  }
}
