/**
 * Die Pinnwand — Zeilen und Spalten, in die man Tracks legt.
 *
 * Man sammelt einzelne Tracks in Zeilen und Spalten, um daraus einen neuen
 * zusammenzustellen.
 */

import { gemerkteMiniatur, verdichte, hole, merkeMiniatur } from './wellenform.js';
import { quelleStand, quelleNeuBeobachten, beiQuellenwechsel, quellenSichtBinden, quelleBesitzGilt } from './quellen-fassung.js';
import { token } from './websocket.js';
import { symbol } from './symbole.js';

const SCHLUESSEL = 'hades-pinnwand';

/** Vorgabe: sechs Fächer nebeneinander, vier untereinander. */
export const SPALTEN = 6;
export const ZEILEN = 4;

/** @type {{v: number, karten: Array<{pfad: string, name: string, x: number, y: number}>}} */
let wand = { v: 1, karten: [] };

/** @type {HTMLElement | null} */
let flaeche = null;

let gewaehlt = null;

let beiMeldung = null;

/** Meldet, wohin Sätze gehen. */
export function setzeMelder(fn) {
  if (typeof fn === 'function') beiMeldung = fn;
}

// ── Speicher ─────────────────────────────────────────────────────────

function lesen() {
  try {
    const roh = localStorage.getItem(SCHLUESSEL);
    if (!roh) return { v: 1, karten: [] };
    return pruefeWand(JSON.parse(roh));
  } catch {
    return { v: 1, karten: [] };
  }
}

/**
 * Prüft eine Wand aus dem Speicher oder aus dem Datenordner — derselbe Weg für
 * beide, damit eine geholte Wand nichts darf, was eine gelesene nicht darf.
 */
function pruefeWand(d) {
  try {
    if (!d || !Array.isArray(d.karten)) return { v: 1, karten: [] };
    // Jede Karte prüfen, statt dem Speicher zu glauben. Ein Eintrag ohne
    // Pfad wäre eine Karte, die nichts zeigt und nichts kann.
    const karten = d.karten
      .filter((k) => k && typeof k.pfad === 'string' && k.pfad)
      .map((k) => ({
        pfad: k.pfad,
        name: typeof k.name === 'string' && k.name ? k.name : k.pfad,
        x: klemme(k.x, SPALTEN),
        y: klemme(k.y, ZEILEN),
        // Ältere Wände haben sie nicht - dann bleiben sie leer.
        bpm: typeof k.bpm === 'string' ? k.bpm : '',
        tonart: typeof k.tonart === 'string' ? k.tonart : '',
        dauer: typeof k.dauer === 'string' ? k.dauer : '',
      }));
    return { v: 1, karten };
  } catch {
    return { v: 1, karten: [] };
  }
}

/** Die Wand als Wertkopie — für die Sicherung im Datenordner. */
export function wandStand() {
  return JSON.parse(JSON.stringify(wand));
}

/**
 * Ersetzt die Wand durch eine geholte, geprüft wie beim Lesen.
 */
export function wandErsetzen(neu) {
  const vorher = wandStand();
  wand = pruefeWand(neu);
  gewaehlt = null;
  schreiben();
  zeichne();
  return vorher;
}

function schreiben() {
  try {
    localStorage.setItem(SCHLUESSEL, JSON.stringify(wand));
  } catch {
    // Ein voller oder gesperrter Speicher darf die Oberfläche nicht anhalten.
  }
}

function klemme(n, max) {
  const z = Math.round(Number(n));
  if (!Number.isFinite(z)) return 0;
  return Math.max(0, Math.min(max - 1, z));
}

// ── Modell ───────────────────────────────────────────────────────────

/** Liegt in diesem Fach schon etwas? */
function belegt(x, y, ausser = null) {
  return wand.karten.some((k) => k !== ausser && k.x === x && k.y === y);
}

/**
 * Das nächste freie Fach ab (x, y), zeilenweise gesucht.
 *
 * Warum nicht ablehnen, wenn das Fach belegt ist? Ein Zug, der wortlos nichts tut,
 * sieht aus wie ein Fehler.
 *
 * @returns {{x: number, y: number} | null} `null`, wenn die Wand voll ist.
 */
function naechstesFreies(x, y, ausser = null) {
  if (!belegt(x, y, ausser)) return { x, y };
  for (let i = 0; i < SPALTEN * ZEILEN; i += 1) {
    const px = (x + i) % SPALTEN;
    const py = (y + Math.floor((x + i) / SPALTEN)) % ZEILEN;
    if (!belegt(px, py, ausser)) return { x: px, y: py };
  }
  return null;
}

/**
 * Legt einen Track in ein Fach.
 *
 * @returns {boolean} Ob es geklappt hat.
 */
export function anheften(pfad, name, x, y, kennzahlen = {}) {
  if (!pfad) return false;
  const platz = naechstesFreies(klemme(x, SPALTEN), klemme(y, ZEILEN));
  if (!platz) {
    beiMeldung?.('Die Pinnwand ist voll');
    return false;
  }
  // BPM, Tonart und Dauer wandern mit.
  //
  // Eine
  // Karte, die nur den Dateinamen zeigt, ist eine Zettelnotiz; erst mit
  // BPM und Tonart sieht man auf einen Blick, was zusammenpasst.
  quelleNeuBeobachten(pfad);
  wand.karten.push({
    pfad,
    name: name || pfad,
    x: platz.x,
    y: platz.y,
    bpm: String(kennzahlen.bpm || ''),
    tonart: String(kennzahlen.tonart || ''),
    dauer: String(kennzahlen.dauer || ''),
  });
  schreiben();
  zeichne();
  beiMeldung?.(`„${name || pfad}" an die Pinnwand geheftet`);
  return true;
}

/** Nimmt eine Karte wieder ab. */
export function abnehmen(pfad, x, y) {
  const vorher = wand.karten.length;
  wand.karten = wand.karten.filter((k) => !(k.pfad === pfad && k.x === x && k.y === y));
  if (wand.karten.length === vorher) return false;
  schreiben();
  zeichne();
  beiMeldung?.('Von der Pinnwand genommen');
  return true;
}

/** Alles ab. */
export function leeren() {
  if (!wand.karten.length) return false;
  const n = wand.karten.length;
  wand.karten = [];
  schreiben();
  zeichne();
  beiMeldung?.(`${n} Karte${n === 1 ? '' : 'n'} abgenommen`);
  return true;
}

/** Was liegt gerade an der Wand? Kopie, damit niemand von aussen hineinfasst. */
export function karten() {
  return wand.karten.map((k) => ({ ...k }));
}

// ── Darstellung ──────────────────────────────────────────────────────

/**
 * Welches Fach liegt unter diesem Punkt?
 *
 * Gerechnet aus dem Rechteck der Fläche, nicht aus `elementFromPoint`:
 * Über einem Fach kann eine Karte liegen, und dann wäre die Antwort die
 * Karte statt das Fach darunter.
 *
 * @returns {{x: number, y: number} | null}
 */
export function fachBei(klientX, klientY) {
  if (!flaeche) return null;
  const r = flaeche.getBoundingClientRect();
  if (klientX < r.left || klientX > r.right || klientY < r.top || klientY > r.bottom) {
    return null;
  }
  return {
    x: klemme(Math.floor(((klientX - r.left) / r.width) * SPALTEN), SPALTEN),
    y: klemme(Math.floor(((klientY - r.top) / r.height) * ZEILEN), ZEILEN),
  };
}

/** Die Fläche selbst — für Zielhervorhebung beim Ziehen. */
export function element() {
  return flaeche;
}

const wellenVersucht = new WeakSet();
function aktualisiereWelle(karte, pfad) {
  karte.querySelector('.pin-welle')?.remove();
  const welle = verdichte(gemerkteMiniatur(pfad), 48);
  if (welle) {
    const NS = 'http://www.w3.org/2000/svg';
    const svg = document.createElementNS(NS, 'svg');
    svg.setAttribute('class', 'pin-welle');
    svg.setAttribute('viewBox', '0 0 ' + welle.length + ' 10');
    svg.setAttribute('preserveAspectRatio', 'none');
    svg.setAttribute('aria-hidden', 'true');
    for (let i = 0; i < welle.length; i++) {
      const h = Math.max(1, Number(welle[i]) / 9 * 10);
      const r = document.createElementNS(NS, 'rect');
      for (const [k,v] of Object.entries({x:i, y:(10-h)/2, width:0.7, height:h})) r.setAttribute(k, String(v));
      svg.append(r);
    }
    karte.append(svg);
  }
  const besitz = quelleStand(pfad);
  if (wellenVersucht.has(besitz)) return;
  wellenVersucht.add(besitz);
  hole('/wellenform-datei?pfad=' + encodeURIComponent(pfad) + '&token=' + encodeURIComponent(token()))
    .then(d => {
      if (!quelleBesitzGilt({stand:besitz})) return;
      merkeMiniatur(pfad, d);
      // Nur die Welle ersetzen: Karten, Auswahl und Tastaturfokus bleiben erhalten.
      for (const e of flaeche?.querySelectorAll('.pin-karte') ?? []) {
        if (e.dataset.pfad === pfad) aktualisiereWelle(e, pfad);
      }
    }).catch(() => {});
}
beiQuellenwechsel(pfad => requestAnimationFrame(() => {
  for (const e of flaeche?.querySelectorAll('.pin-karte') ?? []) {
    if (quelleStand(e.dataset.pfad).pfad === pfad) aktualisiereWelle(e, e.dataset.pfad);
  }
}));

function zeichne() {
  quellenSichtBinden('pinnwand', wand.karten.map(k => k.pfad));
  if (!flaeche) return;

  const stuecke = [];

  // Erst die leeren Fächer, damit man sieht, wohin man legen kann. Eine
  // Pinnwand ohne sichtbare Fächer ist eine leere Fläche, und auf eine
  // leere Fläche legt niemand etwas.
  for (let y = 0; y < ZEILEN; y += 1) {
    for (let x = 0; x < SPALTEN; x += 1) {
      const fach = document.createElement('div');
      fach.className = 'pin-fach';
      fach.style.gridColumn = String(x + 1);
      fach.style.gridRow = String(y + 1);
      fach.dataset.x = String(x);
      fach.dataset.y = String(y);
      fach.setAttribute('aria-hidden', 'true');
      stuecke.push(fach);
    }
  }

  for (const k of wand.karten) {
    const karte = document.createElement('article');
    karte.className = 'pin-karte';
    karte.style.gridColumn = String(k.x + 1);
    karte.style.gridRow = String(k.y + 1);
    karte.dataset.pfad = k.pfad;
    karte.dataset.x = String(k.x);
    karte.dataset.y = String(k.y);
    karte.tabIndex = 0;
    // Die Position gehört in den Namen: Wer die Wand mit der Tastatur
    // abgeht, hört sonst sechs Titel ohne zu wissen, wo sie liegen.
    karte.setAttribute('role', 'group');
    karte.setAttribute('aria-label',
      `${k.name}, Spalte ${k.x + 1} Zeile ${k.y + 1}`);

    const titel = document.createElement('span');
    titel.className = 'pin-titel';
    titel.textContent = k.name;
    // Bei sechs Faechern auf ~700 px bleiben 106 px je Karte - "kick_1…"
    // ist alles, was hineinpasst. Der volle Name gehoert trotzdem
    // erreichbar zu sein, und ein `title` kostet keinen Platz.
    titel.title = k.name;

    const ab = document.createElement('button');
    ab.type = 'button';
    ab.className = 'pin-ab';
    // Das Symbol `x` der Familie statt des Zeichens „×“. Mit `typeof`: Modellproben fuehren
    // dieses Modul ohne seine Importe aus.
    if (typeof symbol === 'function') ab.append(symbol('x', 14));
    else ab.textContent = '×';
    ab.title = 'Von der Pinnwand nehmen';
    ab.setAttribute('aria-label', `„${k.name}" von der Pinnwand nehmen`);

    karte.append(titel, ab);

    // Die Kennzahlen unter dem Titel.
    //
    // BPM und Tonart sind das, was beim Zusammenstellen zählt: Zwei Tracks mit 128 BPM
    // und benachbarten Camelot-Zahlen passen, zwei mit 90 und 174 nicht.
    aktualisiereWelle(karte, k.pfad);

    const werte = [k.bpm, k.tonart, k.dauer].filter(Boolean);
    if (werte.length) {
      const zahlen = document.createElement('span');
      zahlen.className = 'pin-zahlen';
      zahlen.textContent = werte.join(' · ');
      // Für eine Vorlesung ausgeschrieben: „128 · 8A · 0:25" sagt
      // vorgelesen nichts.
      const teile = [];
      if (k.bpm) teile.push(`${k.bpm} BPM`);
      if (k.tonart) teile.push(`Tonart ${k.tonart}`);
      if (k.dauer) teile.push(`Dauer ${k.dauer}`);
      zahlen.setAttribute('aria-label', teile.join(', '));
      karte.append(zahlen);
      // Und in die Beschriftung der ganzen Karte, damit die Vorlesung sie
      // nicht zweimal liest.
      karte.setAttribute('aria-label',
        `${k.name}, ${teile.join(', ')}, Spalte ${k.x + 1} Zeile ${k.y + 1}`);
    }

    stuecke.push(karte);
  }

  flaeche.replaceChildren(...stuecke);

  // Leer oder nicht steht an der Wand selbst: `data-leer` an `section.pinnwand` schaltet im
  // Stylesheet Leerbild und Fuss um.
  const n = wand.karten.length;
  const sektion = flaeche.parentElement;
  if (sektion?.dataset && sektion.dataset.leer !== (n ? 'nein' : 'ja')) sektion.dataset.leer = n ? 'nein' : 'ja';
  const zahl = sektion?.querySelector('.pin-zahl');
  if (zahl) {
    if (n) {
      // Zu sehen „2 von 24“, vorgelesen „2 von 24 Fächern belegt“.
      const rest = document.createElement('span');
      rest.className = 'visuell-versteckt';
      rest.textContent = ' Fächern belegt';
      zahl.replaceChildren(`${n} von ${SPALTEN * ZEILEN}`, rest);
    } else {
      zahl.replaceChildren();
    }
  }
}

// ── Gesten ───────────────────────────────────────────────────────────

/**
 * Hängt die Pinnwand an ihr Element.
 *
 * @param {HTMLElement} ziel Die Rasterfläche.
 */
export function starte(ziel) {
  if (!(ziel instanceof HTMLElement)) return;
  flaeche = ziel;
  wand = lesen();
  zeichne();

  // Abnehmen per Knopf.
  flaeche.addEventListener('click', (e) => {
    const ab = e.target instanceof Element ? e.target.closest('.pin-ab') : null;
    if (!ab) return;
    const karte = ab.closest('.pin-karte');
    if (!(karte instanceof HTMLElement)) return;
    e.preventDefault();
    abnehmen(karte.dataset.pfad, Number(karte.dataset.x), Number(karte.dataset.y));
  });

  // Auswählen per Klick — und merken, worauf sich die Tastatur bezieht.
  flaeche.addEventListener('pointerdown', (e) => {
    const karte = e.target instanceof Element ? e.target.closest('.pin-karte') : null;
    if (!(karte instanceof HTMLElement)) return;
    gewaehlt = {
      pfad: karte.dataset.pfad,
      x: Number(karte.dataset.x),
      y: Number(karte.dataset.y),
    };
  });

  // Mit der Tastatur verschieben. WCAG 2.1.1: Was die Maus kann, muss die
  // Tastatur auch können.
  flaeche.addEventListener('keydown', (e) => {
    const karte = e.target instanceof Element ? e.target.closest('.pin-karte') : null;
    if (!(karte instanceof HTMLElement)) return;

    const x = Number(karte.dataset.x);
    const y = Number(karte.dataset.y);
    const pfad = karte.dataset.pfad;

    if (e.key === 'Delete' || e.key === 'Backspace') {
      e.preventDefault();
      abnehmen(pfad, x, y);
      return;
    }

    const wohin = {
      ArrowLeft: [-1, 0], ArrowRight: [1, 0],
      ArrowUp: [0, -1], ArrowDown: [0, 1],
    }[e.key];
    if (!wohin) return;

    e.preventDefault();
    const zx = klemme(x + wohin[0], SPALTEN);
    const zy = klemme(y + wohin[1], ZEILEN);
    if (zx === x && zy === y) return;
    verschiebe(pfad, x, y, zx, zy);

    // Den Fokus mitnehmen: Nach dem Neuzeichnen ist das alte Element weg,
    // und ohne diese Zeile landet der Fokus am Seitenanfang. Wer eine
    // Karte über vier Fächer schiebt, drückte sonst viermal Tab dazwischen.
    const neu = flaeche.querySelector(
      `.pin-karte[data-x="${zx}"][data-y="${zy}"]`,
    );
    if (neu instanceof HTMLElement) neu.focus();
  });
}

/**
 * Schiebt eine Karte in ein anderes Fach.
 *
 * Ist das Ziel belegt, tauschen die beiden. Das ist die Geste, die
 * man von einer Pinnwand erwartet: Zwei Zettel wechseln den Platz, statt
 * dass einer wortlos abgelehnt wird oder auf ein drittes Fach ausweicht.
 */
export function verschiebe(pfad, x, y, zx, zy) {
  const karte = wand.karten.find((k) => k.pfad === pfad && k.x === x && k.y === y);
  if (!karte) return false;

  const dort = wand.karten.find((k) => k !== karte && k.x === zx && k.y === zy);
  if (dort) {
    dort.x = x;
    dort.y = y;
  }
  karte.x = zx;
  karte.y = zy;

  schreiben();
  zeichne();
  if (gewaehlt && gewaehlt.pfad === pfad) gewaehlt = { pfad, x: zx, y: zy };
  return true;
}
