// Die Werkzeugzeile der Gerätefenster: Symbolknopf, Umschalter, Blätterer, Vorlagenbild und die Malwerkzeuge. Bilder statt
// Wörter: Jeder Knopf trägt ein Symbol aus `symbole.js`, sein Name steht in `aria-label` und `title`.
import { symbol } from './symbole.js';

/** Die Malwerkzeuge der Trommelfront in ihrer Reihenfolge; `stift` (Schlag) ist die Vorgabe. */
export const MALWERKZEUGE = Object.freeze(['stift', 'akzent', 'wirbel', 'radierer']);

/** Ob ein Malwerkzeug auch im Malzug (gezogene Maus über mehrere Zellen) wirkt. Akzent und Wirbel wirken nur per Klick. */
export const wirktImZug = (werkzeug) => werkzeug === 'stift' || werkzeug === 'radierer';

/** Die Wirbelzahl nach einem erneuten Klick auf den Wirbelknopf: 2 → 3 → 4 → 2. */
export function naechsteWirbelzahl(zahl) {
  const n = Math.round(Number(zahl) || 2);
  return n >= 4 || n < 2 ? 2 : n + 1;
}

/** Der Wert des Blätterers: „n/m“ (Takt 1 von 2 → „1/2“). */
export function blaettererText(n, von) {
  return `${n}/${von}`;
}

/**
 * Was ein Malwerkzeug an einer Trommelzelle tut.
 * @param {'stift'|'akzent'|'wirbel'|'radierer'} werkzeug
 * @param {{ noteId?: string|null, frei?: boolean, akzent?: boolean, ratchet?: number }} zelle wie `trommelZellen` sie liefert
 * @param {{ zug?: boolean, setzen?: boolean, wirbel?: number }} [lage] `zug`: Teil eines Malzugs, `setzen`: Richtung des Zugs
 * @returns {{ tat: 'nichts'|'setzen'|'loeschen'|'akzent'|'akzentSetzen'|'wirbel'|'wirbelSetzen'|'wirbelAus'|'gesperrt', zahl?: number }}
 */
export function werkzeugHandlung(werkzeug, zelle, { zug = false, setzen = true, wirbel = 2 } = {}) {
  const schlag = Boolean(zelle?.noteId) && !zelle?.frei;
  const frei = Boolean(zelle?.frei);
  if (zug && !wirktImZug(werkzeug)) return { tat: 'nichts' };
  if (werkzeug === 'radierer') return schlag || frei ? { tat: 'loeschen' } : { tat: 'nichts' };
  if (werkzeug === 'akzent' || werkzeug === 'wirbel') {
    if (frei) return { tat: 'gesperrt' };
    if (werkzeug === 'akzent') return { tat: schlag ? 'akzent' : 'akzentSetzen' };
    const zahl = Math.min(4, Math.max(2, Math.round(Number(wirbel) || 2)));
    if (!schlag) return { tat: 'wirbelSetzen', zahl };
    return (Number(zelle.ratchet) || 1) === zahl ? { tat: 'wirbelAus', zahl: 1 } : { tat: 'wirbel', zahl };
  }
  // Stift: Klick schaltet; im Zug zählt die Richtung des ersten Schritts, freie Noten bleiben dort unberührt.
  if (zug) {
    if (frei || schlag === setzen) return { tat: 'nichts' };
    return { tat: setzen ? 'setzen' : 'loeschen' };
  }
  return { tat: schlag || frei ? 'loeschen' : 'setzen' };
}

/** Die drei Zeilen des Vorlagenbilds: Kick · Snare, Clap, Rim, Toms · Hats und Becken. Andere Rollen (Cowbell …) zeigt es nicht. */
export function vorlagenZeile(rolle) {
  const r = String(rolle ?? '').toLowerCase();
  if (/kick|bassdrum|^bd/.test(r)) return 0;
  if (/snare|clap|rim|tom/.test(r)) return 1;
  if (/hat|ride|crash|cymbal/.test(r)) return 2;
  return -1;
}

/**
 * Die Punktmatrix einer Vorlage: 3 Zeilen × 16 Spalten, `true` = Schlag. Schritte hinter 16 falten auf den
 * Takt, damit eine Vorlage über mehrere Takte dasselbe Bild trägt wie ihr erster Takt.
 * @param {{ noten?: { rolle: string, schritt: number }[] }} vorlage
 * @returns {boolean[][]}
 */
export function vorlagenBild(vorlage) {
  const bild = [0, 1, 2].map(() => Array(16).fill(false));
  for (const n of vorlage?.noten ?? []) {
    const zeile = vorlagenZeile(n.rolle);
    const s = Math.round(Number(n.schritt));
    if (zeile < 0 || !Number.isFinite(s) || s < 1) continue;
    bild[zeile][(s - 1) % 16] = true;
  }
  return bild;
}

// ── DOM-Bausteine ────────────────────────────────────────────────────────────────────────────────

const NS = 'http://www.w3.org/2000/svg';

/** Name eines Knopfs setzen: `aria-label` für Vorleser, `title` für die Maus. */
export function benenne(knopf, name) {
  if (knopf.getAttribute('aria-label') !== name) knopf.setAttribute('aria-label', name);
  if (knopf.title !== name) knopf.title = name;
}

/** Ein Symbolknopf 24 × 24 (Klasse `.gf-werkzeug`): Bild statt Wort, Name in `aria-label` und `title`. */
export function symbolKnopf(eltern, name, beschriftung, klasse = '') {
  const b = document.createElement('button');
  b.type = 'button';
  b.className = `gf-werkzeug gf-symbolknopf ${klasse}`.trim();
  benenne(b, beschriftung);
  b.append(symbol(name, 16));
  eltern.append(b);
  return b;
}

/**
 * Sichtbar gesperrt, aber anklickbar: Der Klick nennt den Grund (statt `disabled`, das jeden Klick schluckt).
 * @param {HTMLButtonElement} knopf
 * @param {string|null} grund Satz oder null (frei)
 * @param {string} name Name des Knopfs ohne Grund
 */
export function sperre(knopf, grund, name) {
  const wert = grund ? 'true' : 'false';
  if (knopf.getAttribute('aria-disabled') !== wert) knopf.setAttribute('aria-disabled', wert);
  knopf.dataset.grund = grund ?? '';
  benenne(knopf, grund ? `${name} (${grund})` : name);
}

/**
 * Ein Umschalter aus Symbolknöpfen, genau einer gedrückt (`aria-pressed`).
 * @param {HTMLElement} eltern
 * @param {{ beschriftung: string, eintraege: { wert: string, symbol: string, beschriftung: string }[], wert: string,
 *           beiWahl: (wert: string) => void, klasse?: string }} o
 */
export function umschalter(eltern, { beschriftung, eintraege, wert, beiWahl, klasse = '' }) {
  const box = document.createElement('div');
  box.className = `gf-umschalter gf-symbolgruppe ${klasse}`.trim();
  box.setAttribute('role', 'group');
  box.setAttribute('aria-label', beschriftung);
  const knoepfe = new Map();
  for (const e of eintraege) {
    const b = symbolKnopf(box, e.symbol, e.beschriftung);
    b.dataset.wert = e.wert;
    b.addEventListener('click', () => beiWahl(e.wert));
    knoepfe.set(e.wert, b);
  }
  eltern.append(box);
  const setze = (w) => {
    for (const [k, b] of knoepfe) {
      const an = String(k === w);
      if (b.getAttribute('aria-pressed') !== an) b.setAttribute('aria-pressed', an);
    }
  };
  setze(wert);
  return { element: box, knoepfe, setze };
}

/**
 * Ein Blätterer `‹ Symbol Wert ›` fester Breite: Die Pfeile springen beim Blättern nicht.
 * @param {HTMLElement} eltern
 * @param {{ symbolName: string, beschriftung: string, zurueck: string, vor: string, beiRichtung: (r: number) => void,
 *           klasse?: string }} o
 * @returns {{ element: HTMLElement, zurueck: HTMLButtonElement, vor: HTMLButtonElement, wert: HTMLElement,
 *             zeige: (text: string, o: { amAnfang: boolean, amEnde: boolean, satz: string }) => void }}
 */
export function blaetterer(eltern, { symbolName, beschriftung, zurueck: zurueckName, vor: vorName, beiRichtung, klasse = '' }) {
  const box = document.createElement('div');
  box.className = `gf-blaetterer ${klasse}`.trim();
  box.setAttribute('role', 'group');
  box.setAttribute('aria-label', beschriftung);
  const zurueck = symbolKnopf(box, 'links', zurueckName, 'gf-pfeil');
  const feld = document.createElement('span');
  feld.className = 'gf-blaetterer-feld';
  feld.title = beschriftung;
  feld.append(symbol(symbolName, 16));
  const wert = document.createElement('span');
  wert.className = 'gf-blaetterer-wert';
  wert.setAttribute('aria-live', 'polite');
  feld.append(wert);
  box.append(feld);
  const vor = symbolKnopf(box, 'rechts', vorName, 'gf-pfeil');
  box.append(vor);
  zurueck.addEventListener('click', () => beiRichtung(-1));
  vor.addEventListener('click', () => beiRichtung(1));
  eltern.append(box);
  let gezeigt = '';
  return {
    element: box, zurueck, vor, wert,
    zeige(text, { amAnfang, amEnde, satz }) {
      if (text !== gezeigt) {
        gezeigt = text;
        wert.textContent = text;
        wert.setAttribute('aria-label', satz);
        feld.title = satz;
      }
      zurueck.disabled = amAnfang;
      vor.disabled = amEnde;
    },
  };
}

/** Das Vorlagenbild als SVG: 16 × 3 Punkte zu 3 px mit 1 px Lücke, Schläge in der Gerätefarbe (CSS `.gf-vorlage-punkt`). */
export function vorlagenSvg(vorlage, doc = document) {
  const bild = vorlagenBild(vorlage);
  const svg = doc.createElementNS(NS, 'svg');
  svg.setAttribute('class', 'gf-vorlage-bild');
  svg.setAttribute('width', '63');
  svg.setAttribute('height', '11');
  svg.setAttribute('viewBox', '0 0 63 11');
  svg.setAttribute('aria-hidden', 'true');
  svg.setAttribute('focusable', 'false');
  bild.forEach((zeile, y) => zeile.forEach((an, x) => {
    const r = doc.createElementNS(NS, 'rect');
    r.setAttribute('x', String(x * 4));
    r.setAttribute('y', String(y * 4));
    r.setAttribute('width', '3');
    r.setAttribute('height', '3');
    r.setAttribute('class', an ? 'gf-vorlage-punkt' : (x % 4 === 0 ? 'gf-vorlage-leer gf-vorlage-viertel' : 'gf-vorlage-leer'));
    svg.append(r);
  }));
  return svg;
}
