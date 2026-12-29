// Die 3D-Ansicht eines Decks öffnen: der Griff im Panelkopf und der Weg zum eigenen Fenster.
//
// Ein Fenster je Deck.

import { symbol } from './symbole.js';

/** Der Kanal, auf dem sich die 3D-Fenster melden: `{art: 'da' | 'vorn', deck}`. */
export const WELLE3D_KANAL = 'welle3d';

/** Die Sperre der Abrufe von `/spektrogramm`: über alle 3D-Fenster eine Anfrage zugleich, der Reihe nach. */
export const ABRUF_SPERRE = 'welle3d-abruf';

/** So lange gilt ein zweiter Klick auf denselben Griff als derselbe Wunsch. */
const KLICKSPERRE_MS = 1500;
/** So lange wartet der Griff auf die Meldung des neuen Fensters. */
const MELDUNG_MS = 3000;
/** Wunschmasse des Fensters und was davon zum Rand des Schirms frei bleibt. */
const FENSTER_BREITE = 1280;
const FENSTER_HOEHE = 760;
const SCHIRM_RAND = 80;
/** Unter dieses Mass geht der Wunsch nie, auch auf einem Schirm, der kein verwertbares Mass meldet. */
const FENSTER_MINDEST = 240;
/** Fiel die Sperre (Fenster zu oder neu geladen), sieht der Griff nach so langer Zeit noch einmal nach. */
const NACHSEHEN_MS = 1500;

/**
 * Die Sperre, die das 3D-Fenster eines Decks hält, solange es lebt.
 *
 * @param {string} kuerzel Deck `a` bis `p`
 */
export function sperrName(kuerzel) {
  return `welle3d-fenster-${kuerzel}`;
}

/**
 * Die Adresse der 3D-Ansicht eines Decks, aufgelöst gegen die Seite, auf der der Griff sitzt — im Pult wie im
 * Einzelfenster eines Decks (`/?panel=deck-a`) dieselbe.
 *
 * @param {string} kuerzel Deck `a` bis `p`
 * @param {string} basis eine absolute Adresse derselben Engine
 */
export function seitenAdresse(kuerzel, basis) {
  return new URL(`welle3d.html?deck=${kuerzel}`, basis).href;
}

/**
 * Die Merkmale für `window.open`: ein Popup ohne Öffner, `min(1280, verfügbar − 80)` mal
 * `min(760, verfügbar − 80)` CSS-px.
 *
 * @param {{availWidth?: number, availHeight?: number} | null | undefined} schirm `window.screen`
 */
export function fensterMerkmale(schirm) {
  const breite = mass(schirm?.availWidth, FENSTER_BREITE);
  const hoehe = mass(schirm?.availHeight, FENSTER_HOEHE);
  return `popup=yes,noopener,width=${breite},height=${hoehe}`;
}

/** Das Wunschmass einer Richtung: ohne verwertbare Angabe die Vorgabe, sonst geklemmt und ganzzahlig. */
function mass(verfuegbar, vorgabe) {
  if (!Number.isFinite(verfuegbar)) return vorgabe;
  return Math.max(FENSTER_MINDEST, Math.min(vorgabe, Math.floor(verfuegbar) - SCHIRM_RAND));
}

/**
 * Eine `WeakMap` an der Umwelt statt einer Tabelle des Moduls: Jeder Test bringt seine eigene Uhr mit und
 * beginnt ohne Vorgeschichte, und im Pult gehört zu jedem Griff genau eine Umwelt.
 */
const KLICKBUECHER = new WeakMap();

function klickBuch(umwelt) {
  let buch = KLICKBUECHER.get(umwelt);
  if (!buch) {
    buch = { zuletzt: new Map(), wartet: new Set() };
    KLICKBUECHER.set(umwelt, buch);
  }
  return buch;
}

/** Hält irgendein Dokument dieser Herkunft die Sperre? Ohne Web Locks oder bei einer Absage: nein. */
async function sperreGehalten(locks, name) {
  if (!locks) return false;
  try {
    const stand = await locks.query();
    return (stand?.held ?? []).some((sperre) => sperre.name === name);
  } catch {
    // `InvalidStateError` (Dokument nicht voll aktiv) oder `SecurityError`: Dann gibt es keine Sperre, auf
    // die man sich stützen könnte. Ein zweites Fenster schliesst sich selbst (Fenstersperre der Seite).
    return false;
  }
}

/**
 * Öffnet die 3D-Ansicht eines Decks — oder stellt fest, dass sie schon offen ist.
 *
 * 1. Ein zweiter Klick auf dasselbe Deck binnen 1,5 s, oder solange das Öffnen noch auf die Meldung des
 *    Fensters wartet, ist derselbe Wunsch: `'gesperrt'`.
 * 2. Hält ein Fenster die Sperre des Decks: `'schon-offen'`, kein zweites Fenster.
 * 3. Sonst öffnet `umwelt.oeffne` die Seite: `'geoeffnet'`, und wenn sich das Fenster nicht meldet,
 *    `'blockiert'`.
 *
 * @param {string} kuerzel Deck `a` bis `p`
 * @param {{oeffne: Function, locks: {query: Function, request?: Function} | null, kanal: Function,
 * jetzt: Function, warte: Function, schirm: object | null, basis: string}} umwelt
 * @returns {Promise<'geoeffnet' | 'schon-offen' | 'blockiert' | 'gesperrt'>}
 */
export async function oeffneWelle3d(kuerzel, umwelt) {
  const buch = klickBuch(umwelt);
  const jetzt = umwelt.jetzt();
  const zuletzt = buch.zuletzt.get(kuerzel);
  if (buch.wartet.has(kuerzel) || (zuletzt !== undefined && jetzt - zuletzt < KLICKSPERRE_MS)) return 'gesperrt';
  buch.zuletzt.set(kuerzel, jetzt);

  buch.wartet.add(kuerzel);
  let kanal = null;
  try {
    if (await sperreGehalten(umwelt.locks, sperrName(kuerzel))) return 'schon-offen';
    kanal = umwelt.kanal();
    const gemeldet = new Promise((fertig) => {
      kanal.addEventListener('message', (ereignis) => {
        const daten = ereignis?.data;
        if (daten?.art === 'da' && daten.deck === kuerzel) fertig(true);
      });
    });
    // Der Hörer steht vor dem Öffnen: Ein schnelles Fenster meldet sich sonst, bevor jemand zuhört.
    umwelt.oeffne(seitenAdresse(kuerzel, umwelt.basis), '_blank', fensterMerkmale(umwelt.schirm));
    if (await Promise.race([gemeldet, umwelt.warte(MELDUNG_MS).then(() => false)])) return 'geoeffnet';
  } catch {
  } finally {
    // Nach `close` kommt keine Nachricht mehr an; eine schon gesendete erreicht die anderen trotzdem.
    try {
      kanal?.close();
    } catch {
      // Ein Kanal, der sich nicht schliessen lässt, ist ohnehin keiner mehr.
    }
    buch.wartet.delete(kuerzel);
  }
  return 'blockiert';
}

/**
 * Der Zustand am Griff — er bleibt stehen, bis sich etwas ändert.
 *
 * @param {{setAttribute: Function, removeAttribute: Function}} knopf
 * @param {string} kuerzel Deck `a` bis `p`
 * @param {'offen' | 'stumm' | 'zu'} zustand
 */
export function zeigeGriffZustand(knopf, kuerzel, zustand) {
  const deck = kuerzel.toUpperCase();
  knopf.setAttribute('aria-pressed', zustand === 'offen' ? 'true' : 'false');
  if (zustand === 'zu') knopf.removeAttribute('data-welle3d-fenster');
  else knopf.setAttribute('data-welle3d-fenster', zustand);
  let ansage = `3D-Ansicht von Deck ${deck} öffnen`;
  if (zustand === 'offen') ansage = `3D-Ansicht von Deck ${deck} ist offen`;
  else if (zustand === 'stumm') ansage = `3D-Ansicht von Deck ${deck} öffnen — das Fenster hat sich nicht gemeldet`;
  knopf.setAttribute('aria-label', ansage);
}

/** Je Griff höchstens eine Wache auf das Ende seines Fensters. */
const WACHEN = new WeakSet();

/**
 * Wartet auf das Ende des Fensters eines Decks und stellt den Griff dann auf „zu“. Die Anfrage derselben Sperre im
 * Modus `shared` wird erst gewährt, wenn das Fenster seine exklusive Sperre loslässt — es schliesst oder stirbt —, und
 * gleich wieder freigegeben (der Rückruf tut nichts). Ein neu geladenes Fenster hält die Sperre gleich wieder: Darum
 * sieht der Griff nach `NACHSEHEN_MS` noch einmal nach.
 */
function wacheUeberFenster(knopf, kuerzel, umwelt) {
  if (WACHEN.has(knopf) || typeof umwelt.locks?.request !== 'function') return;
  WACHEN.add(knopf);
  let ende;
  try {
    ende = Promise.resolve(umwelt.locks.request(sperrName(kuerzel), { mode: 'shared' }, () => undefined));
  } catch {
    WACHEN.delete(knopf);
    return;
  }
  ende.then(async () => {
    WACHEN.delete(knopf);
    zeigeGriffZustand(knopf, kuerzel, 'zu');
    await umwelt.warte(NACHSEHEN_MS);
    if (await sperreGehalten(umwelt.locks, sperrName(kuerzel))) {
      zeigeGriffZustand(knopf, kuerzel, 'offen');
      wacheUeberFenster(knopf, kuerzel, umwelt);
    }
  }, () => { WACHEN.delete(knopf); });
}

/**
 * Der Griff „3D“ im Kopf eines Decks: ein 24-px-Knopf mit dem Symbol `landschaft`. Er zeigt, ob das Fenster seines
 * Decks offen ist (`zeigeGriffZustand`) — auch nach einem Neuladen des Pults, denn beim Bau fragt er die Sperre.
 *
 * @param {string} kuerzel Deck `a` bis `p`
 * @param {object} [umwelt] die Welt draussen, Vorgabe `browserUmwelt()`
 * @returns {HTMLButtonElement}
 */
export function welle3dGriff(kuerzel, umwelt = browserUmwelt()) {
  const knopf = document.createElement('button');
  knopf.type = 'button';
  knopf.className = 'panel-griff panel-griff-welle3d';
  knopf.setAttribute('data-panel-welle3d', kuerzel);
  zeigeGriffZustand(knopf, kuerzel, 'zu');
  knopf.append(symbol('landschaft', 16));
  const offen = () => { zeigeGriffZustand(knopf, kuerzel, 'offen'); wacheUeberFenster(knopf, kuerzel, umwelt); };
  knopf.addEventListener('click', () => {
    oeffneWelle3d(kuerzel, umwelt).then((ergebnis) => {
      if (ergebnis === 'geoeffnet' || ergebnis === 'schon-offen') offen();
      else if (ergebnis === 'blockiert') zeigeGriffZustand(knopf, kuerzel, 'stumm');
    });
  });
  sperreGehalten(umwelt.locks, sperrName(kuerzel)).then((gehalten) => { if (gehalten) offen(); });
  return knopf;
}

/**
 * Die echte Umwelt: `window.open`, `navigator.locks`, `BroadcastChannel`, Uhr.
 *
 * Nichts davon wird hier schon benutzt — die Umwelt reicht nur die Griffe weiter. Der Kanal entsteht je Klick
 * neu und wird danach geschlossen.
 */
export function browserUmwelt() {
  return {
    oeffne: (url, name, merkmale) => window.open(url, name, merkmale),
    locks: globalThis.navigator?.locks ?? null,
    kanal: () => new BroadcastChannel(WELLE3D_KANAL),
    jetzt: () => performance.now(),
    warte: (ms) => new Promise((fertig) => {
      setTimeout(fertig, ms);
    }),
    schirm: globalThis.screen ?? null,
    basis: globalThis.location?.href,
  };
}
