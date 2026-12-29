// Die Bibliothek am Fensterboden angeheftet.

import { pultVerdeckt } from './pult-sicht.js';
import { symbol } from './symbole.js';

const SCHLUESSEL = 'hades-bib-dock';
const STUFEN = Object.freeze(['leiste', 'rest', 'halb']);

/** Darunter ist der Rest kein Platz für eine Liste (Kopf, Suchzeile, Spaltenkopf, zwei Zeilen). */
const REST_MINDESTENS = 168;

/** Schmaler ist das Suchfeld neben Reitern und Griffen keines mehr: Dann stehen zwei Zeilen. */
const SUCHE_MINDESTENS = 260;

/** Was die Griffe rechts in der Leiste brauchen, in rem — dasselbe Mass wie `right` im Stylesheet. */
const GRIFFE_REM = 15.5;

const STUFEN_WORT = Object.freeze({
  leiste: 'als Leiste: eine Zeile am Fensterboden',
  rest: 'füllt den Platz unter dem Pult',
  halb: 'auf halbe Fensterhöhe',
});

// Beim Laden des Moduls gelesen und nicht später: `panels.js` legt sein Blatt beim Start ab, auch
// ohne dass jemand etwas angefasst hat — danach sähe jeder Start aus wie einer mit Anordnung.
const hatteAnordnung = (() => {
  try {
    return localStorage.getItem('hades-blatt') !== null || localStorage.getItem('hades-layout') !== null;
  } catch {
    return false;
  }
})();

/** @type {{ an: boolean, stufe: string }} */
let zustand = { an: !hatteAnordnung, stufe: 'rest' };
/** Vom Suchfeld aufgezogen — geliehen, nicht gewählt, und darum nie gespeichert. */
let offen = false;

let tafel = null;
let nadel = null;
let stufenGruppe = null;
let kopfName = null;
let ausserhalb = null;
let melde = null;

function lese() {
  try {
    const roh = localStorage.getItem(SCHLUESSEL);
    if (!roh) return null;
    const gelesen = JSON.parse(roh);
    return {
      an: gelesen?.an === true,
      stufe: STUFEN.includes(gelesen?.stufe) ? gelesen.stufe : 'rest',
    };
  } catch {
    return null;
  }
}

function schreibe() {
  try {
    localStorage.setItem(SCHLUESSEL, JSON.stringify(zustand));
  } catch {
    // Privater Modus oder volle Ablage.
  }
}

/** Ob die Anordnung das Anheften zulässt — das Raster mit den Tafeln nebeneinander, sonst nichts. */
function modusPasst() {
  const b = document.body.dataset;
  if (b.einzelfenster !== undefined) return false;
  if (b.layoutmodus !== 'raster' || b.tafelmodus !== 'nebeneinander') return false;
  if (b.vollansicht === 'ja' || b.anordnen === 'true') return false;
  return true;
}

/** Ob die Tafel da ist und im Raster liegt. */
function tafelLiegt() {
  if (tafel.hidden || tafel.classList.contains('panel-aus')) return false;
  // Eine herausgelöste Kachel schwebt an eigenen Koordinaten (`panels.js` schreibt sie ins
  // `style`-Attribut).
  if (tafel.style.position === 'fixed') return false;
  return true;
}

/**
 * Was beim Start gilt: der abgelegte Zustand, sonst die Vorgabe.
 *
 * Ein Tab kann die Vorgabe für sich abstellen (`sessionStorage`, `hades-bib-dock` = `aus`): Er
 * heftet dann nicht von selbst an und legt auch nichts ab. Die Nadel gilt trotzdem: Wer sie
 * drückt, legt seinen Zustand ab, und der geht vor.
 */
function bestimme() {
  const gelesen = lese();
  if (gelesen) return gelesen;
  let tabAus = false;
  try {
    tabAus = sessionStorage.getItem(SCHLUESSEL) === 'aus';
  } catch {
    // Kein Sitzungsspeicher: Dann gilt die Vorgabe.
  }
  if (tabAus) return { an: false, stufe: 'rest' };
  const vorgabe = { an: !hatteAnordnung, stufe: 'rest' };
  zustand = vorgabe;
  schreibe();
  return vorgabe;
}

/** Der Platz zwischen dem Ende des Blattinhalts und der Fusszeile, in Pixeln. */
function restHoehe(fuss) {
  const haupt = document.querySelector('main');
  if (!haupt) return 0;
  const polster = parseFloat(getComputedStyle(haupt).paddingBottom) || 0;
  const ende = haupt.getBoundingClientRect().bottom + window.scrollY - polster;
  return Math.floor(window.innerHeight - fuss - ende);
}

function setzeAttribut(el, name, wert) {
  if (wert === null) {
    if (el.hasAttribute(name)) el.removeAttribute(name);
  } else if (el.getAttribute(name) !== wert) {
    el.setAttribute(name, wert);
  }
}

function setzeMass(name, wert) {
  const stil = document.documentElement.style;
  if (wert === null) {
    if (stil.getPropertyValue(name)) stil.removeProperty(name);
  } else if (stil.getPropertyValue(name) !== wert) {
    stil.setProperty(name, wert);
  }
}

/**
 * Wie breit die Reiter sind: vom linken Rand der Reiterleiste bis zur rechten Kante des letzten
 * sichtbaren Reiters.
 */
function reiterBreite() {
  const reiter = document.querySelector('.reiter');
  if (!reiter) return 0;
  let rechts = 0;
  for (const knopf of reiter.querySelectorAll('.reiter-knopf')) {
    if (knopf.getClientRects().length) rechts = Math.max(rechts, knopf.getBoundingClientRect().right);
  }
  return rechts > 0 ? Math.ceil(rechts - reiter.getBoundingClientRect().left) : 0;
}

/**
 * Die Leiste als eine Zeile: Die Reiter stehen in ihr statt darunter (37 statt 69 px am
 * Fensterboden). Nur, solange daneben ein Suchfeld von brauchbarer Breite bleibt.
 */
function stelleEineZeile(leiste) {
  const wurzel = document.documentElement;
  let breite = 0;
  if (leiste) {
    breite = reiterBreite();
    const griffe = GRIFFE_REM * (parseFloat(getComputedStyle(wurzel).fontSize) || 16);
    if (breite <= 0 || wurzel.clientWidth - breite - griffe < SUCHE_MINDESTENS) breite = 0;
  }
  setzeMass('--bib-dock-reiter', breite ? `${breite}px` : null);
  setzeAttribut(wurzel, 'data-bib-dock-eins', breite ? 'ja' : null);
}

function stufenKnopf(stufe) {
  const knopf = document.createElement('button');
  knopf.type = 'button';
  knopf.className = 'panel-griff bib-dock-stufe';
  knopf.dataset.bibDockStufe = stufe;
  knopf.setAttribute('aria-label', `Bibliothek ${STUFEN_WORT[stufe]}`);
  knopf.append(symbol(`dock${stufe}`, 16));
  knopf.addEventListener('click', () => {
    zustand = { an: true, stufe };
    offen = false;
    schreibe();
    anwenden();
    melde?.(`Bibliothek ${STUFEN_WORT[stufe]}`);
  });
  return knopf;
}

/** Hängt Nadel und Höhenwahl in den Kopf der Tafel — einmal, und wieder, falls er neu gebaut wird. */
function kopfRuesten() {
  const kopf = tafel.querySelector(':scope > .panel-kopf');
  const griffe = kopf?.querySelector(':scope > .panel-griffe');
  if (!kopf || !griffe) return null;
  if (nadel && griffe.contains(nadel)) return kopf;

  stufenGruppe = document.createElement('div');
  stufenGruppe.className = 'bib-dock-stufen';
  stufenGruppe.setAttribute('role', 'group');
  stufenGruppe.setAttribute('aria-label', 'Höhe der angehefteten Bibliothek');
  for (const stufe of STUFEN) stufenGruppe.append(stufenKnopf(stufe));

  nadel = document.createElement('button');
  nadel.type = 'button';
  nadel.id = 'bib-nadel';
  nadel.className = 'panel-griff bib-dock-nadel';
  nadel.append(symbol('nadel', 16), symbol('nadelfest', 16));
  nadel.addEventListener('click', () => {
    zustand = { an: !zustand.an, stufe: zustand.stufe };
    offen = false;
    schreibe();
    anwenden();
    melde?.(zustand.an ? 'Bibliothek am Fensterboden angeheftet' : 'Bibliothek liegt wieder im Raster');
  });

  griffe.prepend(stufenGruppe, nadel);

  // Angeheftet ist der Kopf kein Ziehgriff der Kachel. Der Druck wird darum abgefangen, bevor
  // `panels.js` ihn sieht — kein eigener Zug beginnt hier, also braucht es auch keinen der
  // Ausgänge einer Geste.
  kopf.addEventListener('pointerdown', (ereignis) => {
    if (!angeheftet()) return;
    if (ereignis.target instanceof Element && ereignis.target.closest('button')) return;
    ereignis.stopImmediatePropagation();
  }, true);
  // Und die Pfeiltasten verschieben keine Kachel, sondern stellen die Höhe.
  kopf.addEventListener('keydown', (ereignis) => {
    if (!angeheftet() || ereignis.target !== kopf) return;
    if (!ereignis.key.startsWith('Arrow')) return;
    ereignis.stopImmediatePropagation();
    const schritt = ereignis.key === 'ArrowUp' ? 1 : ereignis.key === 'ArrowDown' ? -1 : 0;
    if (!schritt) return;
    ereignis.preventDefault();
    const ziel = STUFEN[Math.max(0, Math.min(STUFEN.length - 1, STUFEN.indexOf(zustand.stufe) + schritt))];
    if (ziel === zustand.stufe) return;
    zustand = { an: true, stufe: ziel };
    offen = false;
    schreibe();
    anwenden();
    melde?.(`Bibliothek ${STUFEN_WORT[ziel]}`);
  }, true);
  return kopf;
}

function angeheftet() {
  return document.documentElement.hasAttribute('data-bib-dock');
}

/**
 * Solange die Liste geliehen offen ist, schliessen der erste Griff ausserhalb und Escape sie
 * wieder. Beide Hörer hängen am Dokument und nur für diese Zeit (ein `AbortController` je Leihe).
 * Escape am Dokument und nicht an der Tafel.
 */
function horcheAusserhalb(an) {
  if (!an) {
    ausserhalb?.abort();
    ausserhalb = null;
    return;
  }
  if (ausserhalb) return;
  ausserhalb = new AbortController();
  document.addEventListener('pointerdown', (ereignis) => {
    const ziel = ereignis.target;
    if (ziel instanceof Element && ziel.closest('#tafel-bibliothek, .reiter')) return;
    offen = false;
    anwenden();
  }, { capture: true, passive: true, signal: ausserhalb.signal });
  document.addEventListener('keydown', (ereignis) => {
    if (ereignis.key !== 'Escape') return;
    offen = false;
    anwenden();
  }, { signal: ausserhalb.signal });
}

/** Gemeldet wird nur ein Wechsel. */
let gemeldet = false;

/**
 * Meldet jedes An- und Abheften. `panels.js` legt dann die Tafeln der Zeile über die Breite, die
 * die angeheftete Bibliothek freigibt, oder gibt sie ihr zurück. Ein Ereignis statt eines Imports:
 * `panels.js` kennt dieses Modul nicht, und so bleibt es.
 */
function meldeLage() {
  const jetzt = angeheftet();
  if (jetzt === gemeldet) return;
  gemeldet = jetzt;
  document.dispatchEvent(new CustomEvent('hades-bib-dock-lage', { detail: { angeheftet: jetzt } }));
}

function anwenden() {
  if (pultVerdeckt(anwenden)) return;
  lageAnwenden();
  meldeLage();
}

function lageAnwenden() {
  if (!tafel) return;
  const kopf = kopfRuesten();
  const wurzel = document.documentElement;
  const passt = modusPasst();
  const kann = passt && tafelLiegt();
  if (nadel) {
    nadel.hidden = !kann;
    nadel.setAttribute('aria-pressed', String(zustand.an));
    nadel.setAttribute(
      'aria-label',
      zustand.an ? 'Bibliothek vom Fensterboden lösen' : 'Bibliothek am Fensterboden anheften',
    );
  }
  if (stufenGruppe) {
    for (const knopf of stufenGruppe.children) {
      knopf.setAttribute('aria-pressed', String(knopf.dataset.bibDockStufe === zustand.stufe));
    }
  }

  if (!kann || !zustand.an) {
    offen = false;
    horcheAusserhalb(false);
    // Ist nur die Tafel weg (ausgeblendet oder herausgelöst), bleibt die Fusszeile am Boden:
    // Wer „Bibliothek“ dort ausschaltet, soll sie an derselben Stelle wieder einschalten
    // können — sonst spränge die Leiste unter dem Zeiger ans Seitenende.
    setzeAttribut(wurzel, 'data-bib-dock', null);
    setzeAttribut(wurzel, 'data-bib-dock-fuss', passt && zustand.an ? 'ja' : null);
    setzeAttribut(wurzel, 'data-bib-dock-offen', null);
    setzeMass('--bib-dock-rest', null);
    stelleEineZeile(false);
    if (kopf && kopfName !== null) {
      kopf.setAttribute('aria-label', kopfName);
      kopfName = null;
    }
    return;
  }

  // Erst anheften, dann messen: Der Rest ist der Platz, den das Blatt ohne die Tafel lässt.
  setzeAttribut(wurzel, 'data-bib-dock-fuss', 'ja');
  if (!wurzel.hasAttribute('data-bib-dock')) wurzel.setAttribute('data-bib-dock', 'leiste');
  let stufe = zustand.stufe;
  if (stufe === 'rest') {
    // Die volle Fusszeile, nicht `--bib-dock-fuss`: Das ist in der einzeiligen Leiste 0.
    const fuss = parseFloat(getComputedStyle(wurzel).getPropertyValue('--bib-dock-fuss-voll')) || 0;
    const rest = restHoehe(fuss);
    if (rest >= REST_MINDESTENS) setzeMass('--bib-dock-rest', `${rest}px`);
    else {
      setzeMass('--bib-dock-rest', null);
      stufe = 'leiste';
    }
  } else {
    setzeMass('--bib-dock-rest', null);
  }
  setzeAttribut(wurzel, 'data-bib-dock', stufe);
  // Geliehen offen ist nur, was nicht schon halb hoch ist.
  if (stufe === 'halb') offen = false;
  setzeAttribut(wurzel, 'data-bib-dock-offen', offen ? 'ja' : null);
  horcheAusserhalb(offen);
  stelleEineZeile(stufe === 'leiste' && !offen);

  if (kopf) {
    if (kopfName === null) kopfName = kopf.getAttribute('aria-label') ?? '';
    kopf.setAttribute('aria-label', 'Bibliothek, am Fensterboden angeheftet: Pfeil hoch und Pfeil runter stellen die Höhe');
  }
}

/** Leiht der Liste die halbe Höhe: beim Suchen, nach dem Einlesen und wenn in der Leiste niemand sähe, was eben hereinkam. */
export function bibDockOeffnen() {
  if (!angeheftet() || offen) return;
  offen = true;
  anwenden();
}

/** Geladen ist geladen: Der nächste Griff geht ans Deck, und das soll frei liegen. Gerufen wird das beim Laden selbst, also für
 * jeden Weg: Knopf, Doppelklick, Eingabetaste und Ziehen aufs Deck. */
export function bibDockGeladen() {
  if (!offen) return;
  offen = false;
  anwenden();
}

/**
 * Richtet das Anheften ein. Nach `panels.starte()` rufen: Erst dann stehen der Kopf der Tafel und
 * die Schalter am `body`, an denen sich entscheidet, ob angeheftet werden darf.
 *
 * @param {{ melde?: (satz: string) => void }} [wahl]
 */
export function richteBibDockEin(wahl = {}) {
  tafel = document.getElementById('tafel-bibliothek');
  if (!tafel) return;
  melde = wahl.melde ?? null;

  zustand = bestimme();

  const suche = document.getElementById('bib-suche');
  suche?.addEventListener('focusin', bibDockOeffnen);
  suche?.addEventListener('input', bibDockOeffnen);

  // Wer in der Leiste einen Ordner einliest, sähe sonst nur, dass das Ordnerfeld dem Suchfeld
  // weicht: Die Liste geht mit dem Einlesen auf und zeigt, was kommt — samt der Meldung des
  // Zählers („18 neu …“), die im Listenkasten steht.
  document.getElementById('bib-scan')?.addEventListener('click', bibDockOeffnen);
  document.getElementById('bib-ordner')?.addEventListener('keydown', (ereignis) => {
    if (ereignis.key === 'Enter') bibDockOeffnen();
  });

  // Was das Anheften erlaubt oder verbietet, steht an `body` und an der Tafel; das eigene
  // Attribut hängt an der Wurzel und wird hier nicht beobachtet.
  const lage = new MutationObserver(anwenden);
  lage.observe(document.body, {
    attributes: true,
    // `data-leiste`: Mit der Blattleiste gibt es keine Reiter, die in der Leiste stehen könnten —
    // die einzeilige Form muss beim Wechsel neu entschieden werden.
    attributeFilter: ['data-layoutmodus', 'data-tafelmodus', 'data-vollansicht', 'data-anordnen', 'data-leiste'],
  });
  lage.observe(tafel, { attributes: true, attributeFilter: ['class', 'hidden', 'style'] });

  // Der Rest ändert sich mit dem Fenster und mit allem, was das Blatt höher oder kürzer macht.
  // Ein Bild später und nicht im Beobachter selbst.
  let wartet = 0;
  const spaeter = () => {
    if (wartet) return;
    wartet = requestAnimationFrame(() => {
      wartet = 0;
      anwenden();
    });
  };
  const haupt = document.querySelector('main');
  const groesse = new ResizeObserver(spaeter);
  if (haupt) groesse.observe(haupt);
  // Ein Reiter wird breiter (die Marke an „Technik“) oder verschwindet: Dann rückt das Suchfeld
  // der einzeiligen Leiste nach. Beobachtet werden die Knöpfe — ihre Breite schaltet niemand hier.
  for (const knopf of document.querySelectorAll('.reiter-knopf')) groesse.observe(knopf);
  window.addEventListener('resize', spaeter);

  // Ein zweites Fenster derselben Herkunft hat die Nadel gestellt.
  window.addEventListener('storage', (ereignis) => {
    if (ereignis.key !== null && ereignis.key !== SCHLUESSEL) return;
    zustand = bestimme();
    offen = false;
    anwenden();
  });

  anwenden();
}
