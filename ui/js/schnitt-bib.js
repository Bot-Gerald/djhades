/**
 * Die Bibliothekssäule des Schnitts — eine Liste zum Hinlegen, keine
 * Verwaltung.
 *
 * Hier steht die Säule: fragen, sortieren, zeichnen, den Zug anmelden.
 *
 * Hier steht nicht, was beim Ablegen geschieht.
 */

import { libList } from './protocol.js';
import { token } from './websocket.js';
// Die Ordnung steht in einem eigenen Modul — sie ist reine Rechnung über einer
// Liste und wird ohne Browser geprüft. Das Hauptfenster benutzt dasselbe Modul;
// zwei Sortierfunktionen für dieselbe Liste wären zwei Ordnungen.
import {
  ORDNUNGEN, sortiereBibliothek, dauerText, bpmText,
} from './bib-ordnung.js';

/** Die Haken zur Aussenwelt. `null`, solange nicht gerüstet. */
let haken = null;

/** Die Elemente der Säule. Einmal gesucht, nicht bei jedem Zeichnen. */
let el = null;

/** @type {Array<{pfad:string,name:string,titel?:string,dauerS?:number}>} */
let eintraege = [];

/** Läuft gerade eine Aufnahmen-Abfrage? Gegen den Doppelklick auf „neu lesen". */
let aufnahmenLaeuft = false;

/**
 * Wonach die Liste geordnet ist.
 *
 * Der Befehl an die Engine ist `libList(id, suche, null)` — die Säule wirft die
 * Ordnung eines anderen Fensters nicht um.
 *
 * Titel aufsteigend als Vorgabe, weil das die Ordnung ist, in der man einen
 * Namen sucht.
 */
let ordnung = { nach: 'titel', absteigend: false };

/**
 * Baut die vier Spaltenköpfe — aus `ORDNUNGEN`, nicht aus dem HTML.
 *
 * Vier Wörter an zwei Orten wären zwei Wahrheiten: eine als Beschriftung,
 * eine als Sortierschlüssel.
 */
function baueKoepfe() {
  if (!el?.bibKopf) return;
  el.bibKopf.textContent = '';
  for (const o of ORDNUNGEN) {
    const knopf = document.createElement('button');
    knopf.type = 'button';
    knopf.className = 'schnitt-bib-sort';
    knopf.dataset.sort = o.schluessel;
    knopf.dataset.wort = o.wort;
    knopf.addEventListener('click', () => sortiereNach(o.schluessel));
    el.bibKopf.append(knopf);
  }
  zeigeKoepfe();
}

/**
 * Setzt Pfeil, Zustand und Ansage je Kopf.
 *
 * Der Pfeil steht IM Text, nicht daneben. Ein farbiger Rand wäre keine
 * Aussage (WCAG 1.4.1), und ein Vorleser liest den Knopf vor — „BPM,
 * absteigend geordnet" ist eine.
 */
function zeigeKoepfe() {
  if (!el?.bibKopf) return;
  for (const knopf of el.bibKopf.querySelectorAll('.schnitt-bib-sort')) {
    const nach = knopf.dataset.sort;
    const wort = knopf.dataset.wort;
    const aktiv = nach === ordnung.nach;
    knopf.textContent = aktiv
      ? `${wort} ${ordnung.absteigend ? '\u2193' : '\u2191'}`
      : wort;
    knopf.setAttribute('aria-pressed', String(aktiv));
    knopf.setAttribute('aria-label', aktiv
      ? `Nach ${wort} geordnet, ${ordnung.absteigend ? 'absteigend' : 'aufsteigend'}.`
        + ' Noch einmal dreht die Richtung.'
      : `Nach ${wort} ordnen`);
  }
}

/**
 * Ein Klick auf einen Kopf.
 *
 * Dieselbe Spalte noch einmal dreht die Richtung — der übliche Griff. Eine
 * andere Spalte fängt aufsteigend an: Wer nach BPM ordnet, sucht meist den
 * langsamsten, nicht den schnellsten.
 */
function sortiereNach(nach) {
  if (ordnung.nach === nach) ordnung = { nach, absteigend: !ordnung.absteigend };
  else ordnung = { nach, absteigend: false };
  zeigeKoepfe();
  zeichneBibliothek();
  const wort = ORDNUNGEN.find((o) => o.schluessel === nach)?.wort ?? nach;
  haken.standZeile.hinweis =
    `Nach ${wort} geordnet, ${ordnung.absteigend ? 'absteigend' : 'aufsteigend'}`;
}

/**
 * Fragt die Bibliothek ab.
 *
 * Derselbe Befehl wie im Hauptfenster, ohne Filter und ohne Sortierwahl:
 * Wer hier sucht, sucht etwas zum Hinlegen, nicht zum Verwalten.
 */
export function frageBibliothek() {
  if (!haken) return;
  haken.sende((id) => libList(id, el.suche?.value ?? '', null));
}

/**
 * Ein Auskunftsweg, kein Testgeruest. Die Probe vergleicht die Zahlen in
 * der Zeile gegen die Antwort der Engine; ohne diesen Zugang muesste sie
 * entweder ein zweites Mal fragen (und bekaeme eine andere Antwort) oder die
 * Zahlen aus der Zeile gegen sich selbst halten.
 */
export function bibEintraege() {
  return eintraege.slice();
}

/** Nimmt die Antwort der Engine entgegen und malt neu. */
export function setzeEintraege(liste) {
  eintraege = Array.isArray(liste) ? liste : [];
  zeichneBibliothek();
}

/**
 * Eine Trefferzeile: Titel oben, die Zahlen darunter.
 *
 * Zwei Zeilen und nicht vier Spalten. Die Säule ist 212 px breit; vier Spalten
 * nebeneinander hiessen vier gekappte Wörter.
 */
function baueZeile(e) {
  const zeile = document.createElement('li');
  zeile.className = 'schnitt-bib-zeile';
  zeile.dataset.pfad = e.pfad;
  zeile.tabIndex = 0;

  const titel = document.createElement('span');
  titel.className = 'schnitt-bib-titel';
  titel.hadesName = true; titel.textContent = e.titel || e.name || e.pfad;
  zeile.append(titel);

  const bpm = bpmText(e.bpm);
  const tonart = typeof e.camelot === 'string' ? e.camelot.trim() : '';
  const dauer = dauerText(e.dauerS);
  const werte = document.createElement('span');
  werte.className = 'schnitt-bib-werte';
  for (const [klasse, text] of [['bpm', bpm], ['tonart', tonart], ['dauer', dauer]]) {
    const feld = document.createElement('span');
    feld.className = `schnitt-bib-wert schnitt-bib-${klasse}`;
    feld.textContent = text;
    werte.append(feld);
  }
  zeile.append(werte);

  const datei = (e.pfad || '').split(/[\\/]/).pop();
  const teile = [titel.textContent];
  if (bpm) teile.push(`${bpm} BPM`);
  if (tonart) teile.push(tonart);
  if (dauer) teile.push(dauer);
  if (datei && datei !== titel.textContent) teile.push(datei);
  zeile.setAttribute('aria-label', teile.join(', '));

  haken.aufSpurZiehen(zeile, e);
  // Ein Klick wählt die Zeile — für „Quelle zuordnen“; ohne einen Clip mit fehlender Quelle tut er nichts. Mit der Tastatur
  // genauso (Enter, Leertaste).
  zeile.addEventListener('click', () => haken.zeileGewaehlt?.(e));
  zeile.addEventListener('keydown', (ereignis) => {
    if (ereignis.key !== 'Enter' && ereignis.key !== ' ') return;
    if (haken.zeileGewaehlt?.(e) === true) ereignis.preventDefault();
  });
  return zeile;
}

function zeichneBibliothek() {
  if (!el?.bibListe) return;
  el.bibListe.textContent = '';
  for (const e of sortiereBibliothek(eintraege, ordnung.nach, ordnung.absteigend)) {
    el.bibListe.append(baueZeile(e));
  }
  // Leer ist nicht dasselbe wie erfolglos.
  const gesucht = (el.suche?.value ?? '').trim().length > 0;
  if (eintraege.length > 0) {
    el.bibStand.textContent = `${eintraege.length} Titel — auf eine Spur ziehen`;
  } else if (gesucht) {
    el.bibStand.textContent = 'nichts gefunden';
  } else {
    el.bibStand.textContent = 'Die Bibliothek ist leer — im Pult einen Ordner einlesen';
  }

  // Der Leerhinweis der Fläche richtet sich nach der Säule.
  //
  // Ein Satz, kein Absatz: Der Leerzustand ist ein Symbol und eine Handlung.
  haken.leerhinweis(eintraege.length > 0
    ? 'Einen Titel von links auf eine Spur ziehen'
    : 'Im Pult einen Ordner einlesen, dann Titel auf eine Spur ziehen');
}

// ── Die Aufnahmen
//
// Eine zweite Quelle, kein zweiter Bibliotheksindex. Wer eben einen Mix
// mitgeschnitten hat, will ihn schneiden.

/**
 * Schreibt einen Satz mit Ordner in eine Zeile: Der Pfad kürzt sich in der Mitte, der letzte Ordner bleibt lesbar, und ganz steht
 * er im `title`.
 */
function zeigeOrdnerzeile(wort, ordner) {
  const pfad = String(ordner ?? '');
  const letzter = Math.max(pfad.lastIndexOf('\\'), pfad.lastIndexOf('/'));
  const teile = [['wort', wort], ['anfang', letzter > 0 ? pfad.slice(0, letzter) : ''], ['ende', letzter > 0 ? pfad.slice(letzter) : pfad]];
  el.aufnahmenStand.replaceChildren(...teile.filter(([, text]) => text).map(([art, text]) => {
    const teil = document.createElement('span');
    teil.className = `schnitt-pfad-${art}`;
    teil.textContent = text;
    return teil;
  }));
  el.aufnahmenStand.dataset.pfad = 'ja';
  el.aufnahmenStand.title = pfad;
}

/**
 * Malt die Aufnahmenliste. Dieselbe Zeile wie in der Bibliothek und
 * derselbe Zug (`aufSpurZiehen`) — eine zweite Zugart für dasselbe Ziel
 * wäre eine zweite Stelle, an der das Rasten auseinanderläuft.
 */
function zeichneAufnahmen(liste, ordner = '', zustand = 'gelesen') {
  if (!el?.aufnahmenListe || !el.aufnahmenStand) return;
  el.aufnahmenListe.textContent = '';
  // Nicht sortiert. Der Ordner ändert sich, während aufgenommen wird;
  // eine Liste, die sich unter der Hand umsortiert, wäre beim Ziehen ein
  // Griff daneben — dieselbe Begründung, aus der „neu lesen" ein Knopf ist
  // und kein Automatismus.
  for (const e of liste) el.aufnahmenListe.append(baueZeile(e));
  // Leer ist eine Auskunft, kein Schweigen — dieselbe Regel wie bei der
  // Bibliothek darunter: Eine Liste ohne Zeilen und ohne Satz sieht aus wie
  // eine, die nicht geladen hat.
  //
  // Und „leer" ist nicht „kaputt".
  if (zustand === 'unlesbar') {
    zeigeOrdnerzeile('Nicht lesbar · ', ordner);
  } else if (liste.length > 0) {
    delete el.aufnahmenStand.dataset.pfad;
    el.aufnahmenStand.removeAttribute('title');
    el.aufnahmenStand.textContent =
      `${liste.length} ${liste.length === 1 ? 'Aufnahme' : 'Aufnahmen'} — auf eine Spur ziehen`;
  } else {
    // Der Pfad steht dabei, damit er weiß, wohin aufgenommen wird.
    zeigeOrdnerzeile('Noch keine · ', ordner);
  }
  // Der `title` steht nur, wo der Pfad gekürzt ist (`zeigeOrdnerzeile`) — also genau dann, wenn darunter keine Aufnahme
  // liegt, die eine Sprechblase verdecken könnte.
}

/** Holt die Liste. Ein Fehler wird gesagt, nicht verschluckt. */
export async function frageAufnahmen() {
  if (!el?.aufnahmenListe || aufnahmenLaeuft) return;
  aufnahmenLaeuft = true;
  if (el.aufnahmenNeu) el.aufnahmenNeu.disabled = true;
  try {
    const antwort = await fetch(`/aufnahmen?token=${encodeURIComponent(token())}`);
    if (!antwort.ok) throw new Error(`HTTP ${antwort.status}`);
    const daten = await antwort.json();
    zeichneAufnahmen(
      Array.isArray(daten?.aufnahmen) ? daten.aufnahmen : [],
      String(daten?.ordner ?? ''),
      String(daten?.zustand ?? 'gelesen'),
    );
  } catch (fehler) {
    // Der Statuscode geht ins Laufprotokoll, nicht auf den Schirm. Ein 404 heisst
    // hier nicht „der Ordner fehlt" — der Ordner ist der Engine egal, sie antwortet
    // auch für einen fehlenden mit 200.
    console.warn('Aufnahmenliste nicht abrufbar:', fehler.message);
    el.aufnahmenListe.textContent = '';
    if (el.aufnahmenStand) {
      el.aufnahmenStand.textContent = 'Aufnahmen nicht abrufbar';
      // Der Statuscode geht ins Laufprotokoll (`console.warn` oben), nicht
      // in eine Sprechblase.
    }
  } finally {
    aufnahmenLaeuft = false;
    if (el.aufnahmenNeu) el.aufnahmenNeu.disabled = false;
  }
}

/**
 * Rüstet die Säule.
 *
 * @param {{ sende: (bauen: (id: number) => object) => void, aufSpurZiehen: (zeile: HTMLElement, eintrag: object) => void,
 *   standZeile: { hinweis: string }, leerhinweis: (text: string) => void, zeileGewaehlt?: (eintrag: object) => boolean }}
 *   h `zeileGewaehlt` meldet den Klick (oder Enter, Leertaste) auf eine Zeile — für „Quelle zuordnen“ — und antwortet mit
 *   `true`, wenn die Wahl angenommen wurde (dann behält die Taste ihre Standardwirkung nicht).
 */
export function ruesteBib(h) {
  haken = h;
  el = {
    suche: document.getElementById('schnitt-suche'),
    bibListe: document.getElementById('schnitt-bib-liste'),
    bibKopf: document.getElementById('schnitt-bib-kopf'),
    bibStand: document.getElementById('schnitt-bib-stand'),
    aufnahmenListe: document.getElementById('schnitt-aufnahmen-liste'),
    aufnahmenStand: document.getElementById('schnitt-aufnahmen-stand'),
    aufnahmenNeu: document.getElementById('schnitt-aufnahmen-neu'),
  };
  baueKoepfe();
  el.suche?.addEventListener('input', () => frageBibliothek());
  el.aufnahmenNeu?.addEventListener('click', () => frageAufnahmen());
}
