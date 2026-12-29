// Die Oberkante jeder Deckkarte im ungerollten Dokument — als `--deck-oben` für das Stylesheet.
//
// Die Bedienelemente liegen im Fenster; die Fenstergrenze geht vor der gemeinsamen Kartenkante.

// Auch der Master wird hier gemessen: Er endet nicht an der Fensterkante und wird darum bei Bedarf eng gesetzt
// (`data-master-eng` an `.pult`, Funktion `masterEng` unten).

import { pultVerdeckt } from './pult-sicht.js';

/**
 * Ab dieser Breite (bei 100 %) steht der Master als flacher Streifen: seine festen Spalten samt einem Verlauf von 110 px.
 * Die Spalten stehen in `pult-platte.css`.
 */
const STREIFEN_AB = 1080;
const STREIFEN = 'data-master-streifen';
const NAME = '--deck-oben';
const NAME_ZEILE = '--deck-zeile';
const NAME_MIXER = '--mixer-oben';
const GRENZE = 'data-fenstergrenze';
const MASTER_ENG = 'data-master-eng';
/** Was am Master als Bedienelement zählt, wenn sein Fuss gesucht wird. */
const BEDIENELEMENTE = 'button, summary, input, select';

let groesse = null;
let lage = null;
let fensterHorcht = false;

const sichtbar = (e) => e.getClientRects().length > 0;
const zeile = (kachel) => getComputedStyle(kachel).gridRowStart;
const setze = (karte, name, text) => {
  // Nur schreiben, was sich geändert hat: Ein Schreiben ohne Änderung wäre ein Layout ohne Anlass.
  if (karte.style.getPropertyValue(name) === text) return;
  if (text) karte.style.setProperty(name, text);
  else karte.style.removeProperty(name);
};
const markiere = (karte, an) => {
  if (karte.hasAttribute(GRENZE) !== an) karte.toggleAttribute(GRENZE, an);
};

/** Die Fensterhöhe bei 100 % in CSS-px — dieselbe Rechnung wie `100vh * var(--lupe-z, 1)` im Stylesheet. */
function fensterHoehe() {
  const z = Number.parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--lupe-z'));
  return window.innerHeight * (Number.isFinite(z) && z > 0 ? z : 1);
}

/**
 * Den Streifen nennt das Stylesheet nur in der Stufe „leiste“ (`--bib-dock-streifen`); eine offene Tafel („rest“,
 * „halb“) zählt dort nicht, das Blatt endet über ihr mit eigenem Polster.
 */
function fensterKante() {
  const dock = document.getElementById('tafel-bibliothek');
  const streifen = document.documentElement.getAttribute('data-bib-dock') === 'leiste' && dock && sichtbar(dock)
    ? Math.max(0, window.innerHeight - dock.getBoundingClientRect().top) : 0;
  return fensterHoehe() - streifen;
}

/**
 * Deck und Mixer enden an der Fensterkante (oben); der Master nicht — seine Höhe ist sein Inhalt, und der ist bei zwei
 * Decks 110,9 px (1600 × 900) bis 171,8 px (1366 × 768) höher als das Deck daneben. `data-master-eng` an `.pult` lässt
 * das Stylesheet den Master kompakt setzen: Messfeld im Profil der sieben Decks, Griffzeile mit Symbolen in einer Reihe,
 * engere Fugen — alles, was er sonst hat, bleibt bedienbar.
 *
 * Rückkopplungsfrei, weil beide Zustände gemessen werden.
 */
function masterEng(fenster) {
  const kante = fensterKante();
  for (const master of document.querySelectorAll('.pult > .master')) {
    const pult = master.parentElement;
    // Der Fuss ist die Unterkante des untersten sichtbaren Bedienelements der Karte. Was in einer
    // geschlossenen Klappe oder `hidden` liegt, hat keine Client-Rects und zählt nicht; fehlt jedes
    // Bedienelement, gilt die Unterkante der Karte.
    const fussUnten = () => {
      let unten = -Infinity;
      for (const feld of master.querySelectorAll(BEDIENELEMENTE)) {
        if (!sichtbar(feld)) continue;
        const u = feld.getBoundingClientRect().bottom;
        if (u > unten) unten = u;
      }
      return (Number.isFinite(unten) ? unten : master.getBoundingClientRect().bottom) + window.scrollY;
    };
    let eng = false;
    if (sichtbar(master) && !pult.hasAttribute('data-viele-decks')) {
      if (pult.hasAttribute(MASTER_ENG)) pult.removeAttribute(MASTER_ENG);
      const oben = master.getBoundingClientRect().top + window.scrollY;
      if (oben < fenster / 2 && fussUnten() > kante + 1) {
        pult.setAttribute(MASTER_ENG, '');
        eng = fussUnten() <= kante + 1;
      }
    }
    if (pult.hasAttribute(MASTER_ENG) !== eng) pult.toggleAttribute(MASTER_ENG, eng);
  }
}

/**
 * Über die volle Breite ist der Master ein flacher Streifen. Eine Kachel kann ihre eigene Breite im Stylesheet nicht
 * abfragen, darum ein Merkmal am Pult. Es ändert die Höhe der Kachel, nie ihre Breite; gemessen wird nur die Breite.
 */
function masterStreifen() {
  const lupe = fensterHoehe() / window.innerHeight;
  for (const master of document.querySelectorAll('.pult > .master')) {
    const pult = master.parentElement, r = master.getBoundingClientRect();
    const breit = !pult.hasAttribute('data-viele-decks') && document.body.dataset.einzelfenster === undefined && r.width * lupe >= STREIFEN_AB;
    const wert = !breit ? null : r.top + window.scrollY < window.innerHeight / 2 ? 'oben' : 'unten';
    if (pult.getAttribute(STREIFEN) === wert) continue;
    if (wert === null) pult.removeAttribute(STREIFEN);
    else pult.setAttribute(STREIFEN, wert);
  }
}

function messe() {
  if (pultVerdeckt(messe)) return;
  // Zuerst: Der Streifen ändert die Höhe der Masterzeile und damit, wo alles darunter beginnt.
  masterStreifen();
  const bindend = new Set(
    [...document.querySelectorAll('.pult > .mixer, .pult > .master')].filter(sichtbar).map(zeile),
  );
  const fenster = fensterHoehe();
  /** @type {Map<string, HTMLElement[]>} Die Karten je Pultzeile, die die Grenze tragen. */
  const jeZeile = new Map();
  for (const karte of document.querySelectorAll('.pult > * > .deck')) {
    let text = '';
    let nachgeben = false;
    const z = zeile(karte.parentElement);
    if (bindend.has(z) && sichtbar(karte)) {
      const oben = karte.getBoundingClientRect().top + window.scrollY;
      text = `${Math.round(oben * 10) / 10}px`;
      nachgeben = !karte.closest('.pult')?.hasAttribute('data-viele-decks') && oben < fenster / 2;
      if (!jeZeile.has(z)) jeZeile.set(z, []);
      jeZeile.get(z).push(karte);
    } else {
      setze(karte, NAME_ZEILE, '');
    }
    setze(karte, NAME, text);
    markiere(karte, nachgeben);
  }

  // Der Mixer endet, wo die Deckkarten seiner Zeile enden. Sein Crossfader steht am Fuss der
  // Karte und soll auf der Höhe der Kanalfader liegen; die Deckkarten enden aber an der
  // Fensterkante, nicht an der Unterkante der Zeile (oben).
  for (const mixer of document.querySelectorAll('.pult > .mixer')) {
    const da = sichtbar(mixer);
    const mit = da && jeZeile.has(zeile(mixer));
    const pult = mixer.parentElement;
    setze(pult, NAME_MIXER,
      mit ? `${Math.round((mixer.getBoundingClientRect().top + window.scrollY) * 10) / 10}px` : '');
    const allein = da && !mit;
    if (pult.hasAttribute('data-mixer-allein') !== allein) pult.toggleAttribute('data-mixer-allein', allein);
  }

  // Die gemeinsame Höhe. Allein in ihrer Zeile braucht eine Karte keine; sonst: erst die alte Zahl
  // weg, dann messen (ein Layout), dann die neue an alle.
  const ohneWelle = document.body.dataset.zoneWellen === 'aus';
  for (const karten of jeZeile.values()) {
    if (karten.length < 2 || ohneWelle) {
      for (const karte of karten) setze(karte, NAME_ZEILE, '');
      continue;
    }
    const vorher = karten.map((karte) => karte.style.getPropertyValue(NAME_ZEILE));
    for (const karte of karten) karte.style.removeProperty(NAME_ZEILE);
    const hoehen = karten.map((karte) => karte.getBoundingClientRect().height);
    const hoch = Math.max(...hoehen);
    // Brauchen alle dasselbe (auf ein halbes Pixel), bleibt die Variable weg.
    const text = hoch - Math.min(...hoehen) > 0.5 ? `${Math.round(hoch * 10) / 10}px` : '';
    karten.forEach((karte, i) => {
      if (text) karte.style.setProperty(NAME_ZEILE, text);
      else if (vorher[i]) karte.style.removeProperty(NAME_ZEILE);
    });
  }

  // Zuletzt: Der Master sieht die Zeile, wie sie nach allem Obigen steht.
  masterEng(fenster);
}

/**
 * Beobachtet, was die Oberkante der Deckkarten bewegt, und misst sie einmal sofort.
 */
export function beobachteDeckOberkanten() {
  groesse?.disconnect();
  lage?.disconnect();
  groesse = new ResizeObserver(messe);
  lage = new MutationObserver(messe);
  for (const fest of document.querySelectorAll('.topleiste, main, .pult > .mixer, .pult > .master')) {
    groesse.observe(fest);
  }
  // Alles, was vor dem Blatt im Fluss steht (Kopfleiste, Warnung, Verbindungshinweis): Es schiebt
  // die Karten, ohne dass das Blatt seine Grösse ändert.
  for (let davor = document.querySelector('main')?.previousElementSibling; davor; davor = davor.previousElementSibling) {
    groesse.observe(davor);
  }
  // Der Zonenschalter „Wellen“: Mit ihm fällt die gemeinsame Höhe weg und kommt wieder (oben).
  lage.observe(document.body, { attributes: true, attributeFilter: ['data-zone-wellen'] });
  // Die Leiste der angehefteten Bibliothek verschiebt die Kante, an der die Griffzeile des Masters ins Bild kommen muss
  // (`fensterKante`): Ein Stufenwechsel meldet sich als Attribut an der Wurzel, nicht als Grösse eines Beobachteten.
  lage.observe(document.documentElement, { attributes: true, attributeFilter: ['data-bib-dock', 'data-bib-dock-fuss'] });
  // Wird eine Kachel im Blatt umgesetzt, aus- oder eingeblendet oder herausgelöst, wechselt sie die
  // Zeile oder verschwindet aus ihr — und damit, ob Mixer und Decks die Grenze tragen. `class` und
  // `hidden` (die Zustände stehen als Klassen an der Kachel), `style`.
  for (const kachel of document.querySelectorAll('.pult > *')) {
    lage.observe(kachel, { attributes: true, attributeFilter: ['style', 'class', 'hidden'] });
  }
  for (const karte of document.querySelectorAll('.pult > * > .deck')) {
    groesse.observe(karte.parentElement);
    // Was den Bedarf der Karte ändert: jeder ihrer Blöcke ausser der Wellenzone. Mit dem Rand
    // gemessen (`border-box`): Ein Block, der nur sein Polster ändert, ändert den Bedarf auch — die
    // Vorgabe (`content-box`) meldet das nicht.
    for (const block of karte.children) {
      if (!block.classList.contains('wellen')) groesse.observe(block, { box: 'border-box' });
    }
  }
  // Ob eine Karte in der oberen Hälfte des ersten Bildes beginnt, hängt an der Fensterhöhe. Ein
  // Fensterzug ändert sie, ohne dass hier etwas seine Grösse ändern muss (die Pultzeile ist oft
  // höher als das Fenster).
  if (!fensterHorcht) {
    fensterHorcht = true;
    window.addEventListener('resize', messe);
  }
  messe();
}
