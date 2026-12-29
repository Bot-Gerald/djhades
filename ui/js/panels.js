// Das Pult besteht aus Panels.
//
//   Die freie Anordnung ist ein Modus.

import { ziehe } from './ziehen.js';
import { welle3dGriff } from './welle3d-oeffnen.js';
import { symbol } from './symbole.js';
import {
  vorgabeBlatt, wandereVonAlt, zuCss, kachelCss, blattPruefen, klemmeKachel,
  MINDESTBREITE, mindestBahnen, kachelEinsortieren, kachelHinlegen,
  kachelSetzen, linieSchieben, kanteSchieben, linieEinfuegen, linieEntfernen, bahnArt,
  verdichten, leereZeilenWeg, ZEILE_GEWICHT, ZEILE_HOEHE, ZEILEN_MAX,
  fassungWandern, PULT_HOEHE,
  deckzeilenAngleichen,
  kachelBreite, mindestKachelbreite, begrenzeKantenSchub,
  nachbarKette, kanteSchiebenMitNachbarn,
} from './blatt.js';
import { lupe } from './pult-lupe.js';
import { LAYOUT_ARCHIV, layoutArchivLesen } from './layout-archiv.js';

/**
 * Die Breite des Blattes, wie sie bei Zoom 100 % wäre.
 *
 * Herausgezoomt füllt das Pult weiter das Fenster — `main` ist in CSS-px das `1/z`-Fache
 * breit. Die Zeilenform wählt die Breite des Fensters, nicht die Zoomstufe.
 *
 * @param {HTMLElement} haupt
 */
function breiteBeiHundert(haupt) {
  // Erst der Faktor, dann die Messung: Über 100 % stellt der Ruf die Seite auf die Breite von
  // 100 %, falls sie es noch nicht ist — gemessen wird danach.
  //
  // `wirdRaster`: Beim Start ordnet `starte` die Decks, bevor `anwenden` den Modus an den `body`
  // schreibt.
  const wirdRaster = !EINZELFENSTER && layout.modus !== LAYOUTMODUS.FREI
    && layout.tafelmodus === TAFELMODUS.NEBENEINANDER && !document.body.dataset.vollansicht;
  const faktor = lupe ? lupe.faktor(wirdRaster) : 1;
  return haupt.getBoundingClientRect().width * faktor;
}

/**
 * Die Panels des Pults, in der Reihenfolge, in der sie im Menü stehen.
 *
 * `wahl` ist ein Selektor auf ein Element, das es beim Start schon gibt.
 * `zone` sagt, wo das Panel wohnt — davon hängt ab, wie es versteckt wird:
 * ein Pult-Panel ist eine Rasterspalte, eine Tafel eine ganze Zeile.
 */
/** Ein Deck-Panel aus seinem Kürzel. Der Buchstabe ist der Kanalindex. */
function deckPanel(kuerzel) {
  return {
    id: `deck-${kuerzel}`,
    titel: `Deck ${kuerzel.toUpperCase()}`,
    wahl: `#deck-${kuerzel}-platz`,
    zone: 'pult',
    fenster: { b: 700, h: 800 },
  };
}

/**
 * Wie viele Zwölftel der Breite eine Tafel im Nebeneinander belegt.
 *
 * Zwölf, weil die Zahl sich durch 2, 3, 4 und 6 teilen lässt: halbe,
 * drittel und viertel Zeilen gehen alle glatt auf. Zehn könnte kein
 * Drittel, sechzehn kein Drittel und kein Sechstel.
 */
const SPANN_MAX = 12;

/**
 * Die Breiten, die ein Knopfdruck anfährt — als Zwölftel.
 *
 * Keine feste Schrittweite, sondern eine Auswahl sinnvoller Bruchteile:
 * Viertel, Drittel, Hälfte, Zweidrittel, Dreiviertel, ganz. Eine Schrittweite von
 * 1 böte auch 5/12 und 7/12 an — Breiten, die zu nichts passen und mit denen sich
 * keine Zeile mehr glatt füllen lässt.
 */
const SPANN_STUFEN = Object.freeze([3, 4, 6, 8, 9, 12]);

/**
 * Verschiebt die Breite einer Tafel um `richtung` Stufen.
 *
 * Landet auf der nächsten Stufe der Liste, nicht auf Wert plus n: Steht die
 * Tafel auf einem Wert, den ein älteres Layout hinterlassen hat (etwa 5),
 * rastet sie beim ersten Druck auf die nächste gültige Stufe ein, statt auf
 * einem weiteren krummen Wert zu landen.
 *
 * @param {string} id
 * @param {number} richtung −1 oder +1
 */
function aendereSpann(id, richtung) {
  const jetzt = layout.spann[id] ?? SPANN_MAX;
  // Der Index der ersten Stufe, die mindestens so breit ist wie der
  // aktuelle Wert. Bei einem krummen Wert ist das die nächstgrössere.
  let i = SPANN_STUFEN.findIndex((s) => s >= jetzt);
  if (i < 0) i = SPANN_STUFEN.length - 1;
  // Nach unten: Ist der aktuelle Wert selbst eine Stufe, geht es eine
  // tiefer; ist er krumm, rastet er auf die kleinere darunter ein.
  const ziel = richtung < 0 && SPANN_STUFEN[i] !== jetzt ? i - 1 : i + richtung;
  const neu = SPANN_STUFEN[Math.min(Math.max(ziel, 0), SPANN_STUFEN.length - 1)];
  if (neu === jetzt) return;
  layout.spann[id] = neu;
  schreibe();
  anwenden();
  beiAenderung();
}

/** Die Panels, die es immer gibt — Mixer, Master und die Tafeln. */
const FESTE_PANELS = Object.freeze([
  { id: 'mixer', titel: 'Mixer', wahl: '.pult > .mixer', zone: 'pult', fenster: { b: 420, h: 800 } },
  // Der Master ist ein eigenes Panel.
  { id: 'master', titel: 'Master', wahl: '.pult > .master', zone: 'pult', fenster: { b: 380, h: 700 } },
  // `spann`: Sequenzer und Arrangement tragen eine Zeitachse über sechzehn
  // Schritte beziehungsweise die ganze Kette — sie brauchen die volle
  // Breite. Die vier anderen sind Listen und Formulare und stehen zu zweit.
  { id: 'bibliothek', titel: 'Bibliothek', wahl: '#tafel-bibliothek', zone: 'tafel', spann: 6, fenster: { b: 1000, h: 700 } },
  { id: 'sequenzer', titel: 'Sequenzer', wahl: '#tafel-sequenzer', zone: 'tafel', spann: 12, fenster: { b: 900, h: 700 } },
  { id: 'technik', titel: 'Technik', wahl: '#tafel-technik', zone: 'tafel', spann: 6, fenster: { b: 800, h: 700 } },
  { id: 'vergleich', titel: 'Vergleich', wahl: '#tafel-vergleich', zone: 'tafel', spann: 6, fenster: { b: 1100, h: 520 } },
  { id: 'arrangement', titel: 'Arrangement', wahl: '#tafel-arrangement', zone: 'tafel', spann: 12, fenster: { b: 1200, h: 560 } },
  { id: 'pinnwand', titel: 'Pinnwand', wahl: '#tafel-pinnwand', zone: 'tafel', spann: 6, fenster: { b: 900, h: 620 } },
  { id: 'einstellungen', titel: 'Einstellungen', wahl: '#tafel-einstellungen', zone: 'tafel', spann: 6, fenster: { b: 900, h: 620 } },
]);

/**
 * Wie viel der Pultbreite der Mixer bekommt - neun von sechzig Bahnen.
 *
 * ```
 *   Kanalzug 528 px   Mixer 238 px   Master 290 px
 * ```
 *
 * Bei 1585 px Blattbreite ist eine Bahn 26,4 px, neun Bahnen also 238 px.
 */
const MIXER_ANTEIL = 9 / 60;

/**
 * Und der Master elf.
 *
 * Seine Grenze ist keine Breiten-, sondern eine Hoehenfrage: Unter 290 px bricht
 * `.master-aus` um, der Summenpegel rutscht unter den Effekt-Slot, und die Karte
 * braucht 927 statt 847 px - bei 872 px Pultzeile sind das 55 px zu viel.
 */
const MASTER_ANTEIL = 11 / 60;

/**
 * Ab dieser Blattbreite (CSS-px bei 100 %) steht ein Zweikanalpult, das nicht in eine Zeile passt,
 * als „A · Mixer · B“ mit dem Master darunter. Darunter bleibt es zweizeilig: Bei 1280 px trägt
 * jedes Deck noch 512 px, der Mixer 256.
 */
const ZWEIKANAL_MITTE_AB = 1280;

/**
 * Die Kürzel der Kanäle, die die Engine gerade führt.
 *
 * Wird von `index.js` über [`setzeDecks`] nachgezogen — aus dem Statusbericht,
 * nicht aus einer Vermutung. Die Oberfläche rät nie, wie viele Kanäle es gibt.
 *
 * @type {string[]}
 */
let deckKuerzel = ['a', 'b'];

/**
 * Alle Panels in der Reihenfolge, in der sie im Menü stehen.
 *
 * Die linke Deck-Hälfte, der Mixer, die rechte Hälfte, dann die Tafeln —
 * dieselbe Reihenfolge, in der sie auch im Pult liegen. Ein Menü, das
 * anders sortiert ist als das, was man sieht, kostet jedes Mal einen
 * Suchvorgang.
 */
export function panelListe() {
  const links = Math.ceil(deckKuerzel.length / 2);
  const [mixer, master, ...tafeln] = FESTE_PANELS;
  return [
    ...deckKuerzel.slice(0, links).map(deckPanel),
    mixer,
    master,
    ...deckKuerzel.slice(links).map(deckPanel),
    ...tafeln,
  ];
}

/**
 * Die Panels, wie sie beim Laden aussehen.
 */
export const PANELS = Object.freeze(panelListe());

/**
 * Läuft dieses Fenster als Einzelfenster für genau ein Panel?
 *
 * Ein `window.open` liefert ein echtes Fenster des Betriebssystems, das man auf
 * einen zweiten Schirm ziehen kann. Es lädt dieselbe Oberfläche von derselben
 * Engine, holt sich sein eigenes Token und seine eigene WebSocket-Sitzung und
 * zeigt dann nur ein Panel.
 *
 * @type {string|null}
 */
const EINZELFENSTER = (() => {
  try {
    const wunsch = new URLSearchParams(window.location.search).get('panel');
    if (!wunsch) return null;
    // Gegen ein Muster geprüft, nicht gegen die Liste: Beim Laden dieses
    // Moduls weiss noch niemand, wie viele Kanäle die Engine führt — ein
    // Fenster für Deck C wäre sonst beim Öffnen ungültig und beim Melden
    // des Status plötzlich gültig.
    if (/^deck-[a-p]$/.test(wunsch)) return wunsch;
    return FESTE_PANELS.some((p) => p.id === wunsch) ? wunsch : null;
  } catch {
    return null;
  }
})();

export const LAYOUTMODUS = Object.freeze({
  /** Feste Anordnung. Nie Überlappung, nie Lücke. Der Startzustand. */
  RASTER: 'raster',
  /** Jedes Panel an eigenen Koordinaten, wie Fenster auf dem Schreibtisch. */
  FREI: 'frei',
});

export const TAFELMODUS = Object.freeze({
  /** Eine Tafel, gewählt über das Reiterband. */
  REITER: 'reiter',
  /** Beliebig viele Tafeln nebeneinander. */
  NEBENEINANDER: 'nebeneinander',
});

/**
 * Welche Leiste über den Tafeln steht.
 *
 * `BLATT` ist die Blattleiste — ein Chip je Kachel, die auf dem Blatt liegt, eine
 * Ablage für alles andere, Anordnen und Rückgängig. Sie gilt nur, solange die
 * Tafeln nebeneinander liegen.
 */
export const LEISTE = Object.freeze({
  REITER: 'reiter',
  BLATT: 'blatt',
});

/**
 * Fassung der Momentaufnahme eines benannten Layouts.
 *
 * Ohne Feld: Modus, Tafelmodus, Sichtbarkeit, freie Lagen, Pultvorlage. Fassung 2
 * trägt dazu das Blatt samt Deckliste, die Spannweiten und die Leiste.
 */
export const LAYOUT_FASSUNG = 2;

/**
 * Welche Drei-Reihen-Vorlage das Pult nimmt.
 *
 * `AUTO` ist die Vorgabe und heisst: Die Breite entscheidet — ab 1960 px 7-2-7,
 * darunter 6-4-6, nie 4×4.
 */
export const PULTVORLAGE = Object.freeze({
  AUTO: 'auto',
});

const SPEICHERSCHLUESSEL = 'hades-layout';

/**
 * Wo das Blatt liegt.
 *
 * Neben `hades-layout`, nicht darin. Eine Wanderung, die den alten Schlüssel
 * überschreibt, hätte keinen zweiten Versuch.
 */
const BLATT_SCHLUESSEL = 'hades-blatt';

/**
 * Das Blatt: ein Raster, auf dem jede Kachel ein Rechteck ist.
 *
 * @type {object | null}
 */
let blatt = null;

// Rückweg einer Kanalwahl im selben Tab. Ein echter Eingriff ins Blatt verwirft
// die Merker, damit keine spätere Rückkehr ihn überschreibt.
const channelLayouts = new Map();
let changingChannels = false;

/**
 * `panels.js` hat keine Statuszeile — die gehört `index.js`. Ohne diesen
 * Haken wäre ein abgelehnter Zug stumm, und stumm ist schlimmer als
 * abgelehnt: Man zieht noch einmal und noch einmal.
 *
 * @type {((satz: string) => void) | null}
 */
let beiMeldung = null;

/**
 * Was der Anordnen-Knopf auslöst.
 *
 * `panels.js` kennt die Blattleiste nicht — sie kennt umgekehrt `panels`.
 * Ein Import in beide Richtungen wäre ein Kreis, und Kreise zwischen
 * Modulen sind der Anfang von „welches lädt zuerst".
 *
 * @type {(() => boolean) | null}
 */
let beiAnordnen = null;

/** Meldet, was der Anordnen-Knopf tun soll. Gibt zurück, ob er jetzt an ist. */
export function setzeAnordner(fn) {
  if (typeof fn === 'function') beiAnordnen = fn;
}

export function setzeMelder(fn) {
  if (typeof fn === 'function') beiMeldung = fn;
}

/**
 * Der Vorgabezustand — und zugleich das, was "Zurücksetzen" wiederherstellt.
 *
 * Im Reitermodus entscheidet das Reiterband, welche Tafel wirklich zu sehen ist —
 * `sichtbar` heisst dort "steht zur Wahl".
 */
/**
 * Welche Tafel beim ersten Start offen steht.
 *
 * Eine, nicht alle sechs: Alle sechs offen ergäben fast drei Bildschirme, durch
 * die man beim ersten Start scrollt, bevor man einen Track geladen hat.
 */
const START_TAFEL = 'bibliothek';

function tafelnSichtbar() {
  let n = 0;
  for (const p of panelListe()) {
    if (p.zone === 'tafel' && layout.sichtbar[p.id]) n += 1;
  }
  return n;
}

function vorgabe() {
  const sichtbar = {};
  const spann = {};
  for (const p of panelListe()) {
    sichtbar[p.id] = p.zone !== 'tafel' || p.id === START_TAFEL;
    if (p.spann) spann[p.id] = p.spann;
  }
  return {
    modus: LAYOUTMODUS.RASTER,
    // Nebeneinander ist die Vorgabe: Ohne Reiter verdeckt keine Tafel die andere. Der
    // Reitermodus bleibt wählbar.
    tafelmodus: TAFELMODUS.NEBENEINANDER,
    sichtbar,
    /** Koordinaten je Panel, nur im freien Modus benutzt. */
    frei: {},
    /** Breite je Tafel in Zwölfteln, nur im Nebeneinander benutzt. */
    spann,
    pultVorlage: PULTVORLAGE.AUTO,
    /** Reiterband oder Blattleiste; Vorgabe ist das Reiterband. */
    leiste: LEISTE.REITER,
  };
}

/** @type {{ tafelmodus: string, sichtbar: Record<string, boolean> }} */
let layout = vorgabe();

/** Gefundene Elemente, einmal beim Start aufgelöst. @type {Map<string, HTMLElement>} */
const elemente = new Map();

/**
 * Zweitfenster, die dieses Fenster geöffnet hat. @type {Map<string, Window>}
 *
 * Absichtlich flüchtig: Nach einem Neuladen des Hauptfensters ist die Tabelle
 * leer, und ein Klick öffnet dann ein weiteres Fenster. Der Alternative — die
 * Fenster über `localStorage` zu verfolgen — taugt weniger.
 */
const offeneFenster = new Map();

/** Wird von `index.js` gesetzt, damit ein Panel-Wechsel neu zeichnen lässt. */
let beiAenderung = () => {};

/**
 * Ob [`starte`] schon gelaufen ist.
 *
 * `index.js` baut seine Decks auf, bevor es dieses Modul startet — es muss das
 * sogar, weil alles Weitere in `index.js` die Decks braucht.
 */
let gestartet = false;

/**
 * Kommt aus `hello.maxKanaele` — die Oberfläche rät sie nicht.
 */
let kanalGrenze = 2;

/** Wird von `index.js` gesetzt: schickt den Wunsch an die Engine. */
let kanalWunsch = () => {};

/**
 * Trägt die Obergrenze aus dem `hello` ein.
 * @param {number} max
 */
export function setzeKanalgrenze(max) {
  const zahl = Number.isFinite(max) ? Math.trunc(max) : 0;
  if (zahl < 1) return;
  if (zahl === kanalGrenze) return;
  kanalGrenze = zahl;
  if (gestartet) menueNeuBauen();
}

/**
 * Sagt, wohin der Kanalwunsch geht.
 * @param {(anzahl: number) => void} fn
 */
export function beiKanalwunsch(fn) {
  if (typeof fn === 'function') kanalWunsch = fn;
}

/** Wird von `index.js` gesetzt: öffnet die Einstellungsseite. */
let einstellungenOeffnen = () => {};

/**
 * Sagt, was der Knopf „Einstellungen öffnen“ im Panel-Menü tut.
 * @param {() => void} fn
 */
export function beiEinstellungen(fn) {
  if (typeof fn === 'function') einstellungenOeffnen = fn;
}

// ── Speichern und Lesen ──────────────────────────────────────────────────
//
// Beides in try/catch: Im privaten Modus wirft schon das Lesen. Ein Pult,
// das sich seine Anordnung nicht merken kann, ist ärgerlich — eines, das
// deshalb gar nicht startet, ist kaputt.

/**
 * Trägt einen gelesenen Zustand in ein Ziel ein — und nur, was gültig ist.
 *
 * Zwei Aufrufer: die Ablage beim Start und ein benanntes Layout. Beide lesen
 * dasselbe Format aus derselben Quelle, also prüft es dieselbe Funktion.
 *
 * @param {any} gelesen Roh aus JSON.
 * @param {{modus: string, tafelmodus: string, sichtbar: Record<string, boolean>,
 * frei: Record<string, {x: number, y: number, b: number, h: number}>}} ziel
 */
function uebernimm(gelesen, ziel) {
  // Nur bekannte Werte übernehmen. Eine ältere oder verbogene Fassung
  // darf das Pult nicht in einen Zustand bringen, den es nicht kennt.
  if (!gelesen || typeof gelesen !== 'object') return;
  if (Object.values(TAFELMODUS).includes(gelesen.tafelmodus)) {
    ziel.tafelmodus = gelesen.tafelmodus;
  }
  if (Object.values(LAYOUTMODUS).includes(gelesen.modus)) ziel.modus = gelesen.modus;
  if (Object.values(LEISTE).includes(gelesen.leiste)) ziel.leiste = gelesen.leiste;
  // Die Pultvorlage. Geprüft wird die Form, nicht eine Liste: `auto` oder `S-m-S`
  // mit ganzen Zahlen.
  if (typeof gelesen.pultVorlage === 'string'
      && (gelesen.pultVorlage === PULTVORLAGE.AUTO
        || /^\d+-\d+-\d+$/.test(gelesen.pultVorlage))) {
    ziel.pultVorlage = gelesen.pultVorlage;
  }
  if (gelesen.frei && typeof gelesen.frei === 'object') {
    for (const [id, k] of Object.entries(gelesen.frei)) {
      // Nur was vollständig und eine Zahl ist. Ein halb gelesener
      // Eintrag legte ein Panel auf `NaN` — und dort ist es weg.
      if (k && ['x', 'y', 'b', 'h'].every((f) => Number.isFinite(k[f]))) {
        ziel.frei[id] = { x: k.x, y: k.y, b: k.b, h: k.h };
        // Die Marke der freien Anordnung: ein Platz, den die Rechnung vergab, kein Wunsch.
        if (k.auto === true) ziel.frei[id].auto = true;
      }
    }
  }
  if (gelesen.sichtbar && typeof gelesen.sichtbar === 'object') {
    for (const p of panelListe()) {
      const wert = gelesen.sichtbar[p.id];
      if (typeof wert === 'boolean') ziel.sichtbar[p.id] = wert;
    }
  }
  if (gelesen.spann && typeof gelesen.spann === 'object') {
    for (const p of panelListe()) {
      // Nur Tafeln haben eine Spannweite, und nur ganze Zahlen von 1 bis 12
      // ergeben eine. Eine 0 liesse die Tafel verschwinden, eine 13 sie über
      // die Zeile hinausragen — beides sähe aus wie ein Fehler im Raster.
      if (p.zone !== 'tafel') continue;
      const wert = gelesen.spann[p.id];
      if (Number.isInteger(wert) && wert >= 1 && wert <= SPANN_MAX) {
        ziel.spann[p.id] = wert;
      }
    }
  }
}

function lies() {
  try {
    const roh = localStorage.getItem(SPEICHERSCHLUESSEL);
    if (roh) uebernimm(JSON.parse(roh), layout);
  } catch {
    // Privater Modus, abgeschaltete Speicherung oder Schrott in der Ablage.
    // Dann eben die Vorgabe — die ist immer gültig.
  }
}

/**
 * Die letzten Blattstände — Rückgängig.
 *
 * Ein Ring und keine Liste: Ist er voll, fällt der älteste heraus.
 *
 * @type {object[]}
 */
const verlauf = [];

/** Die gewählte Stelle im Verlauf. −1 heisst: am aktuellen Stand. */
let verlaufZeiger = -1;

/**
 * Höchstzahl gemerkter Stände.
 *
 * Hundert, denn auch jede Sichtbarkeitsänderung legt einen ab: Es kostet sieben
 * Plätze, alle Tafeln unten auszublenden — und das Wiedereinschalten noch einmal
 * sieben.
 */
const VERLAUF_MAX = 100;

/**
 * Merkt den Stand vor einer Änderung.
 */
/**
 * Ein Stand ist Blatt und Layout — nicht nur das Blatt.
 *
 * Für die meisten Züge genügte das Blatt: Eine Kachel verschieben ändert kein
 * Layout. `zuruecksetzen` aber setzt beides zurück.
 */
function standJetzt() {
  return {
    blatt: JSON.parse(JSON.stringify(blatt)),
    layout: JSON.parse(JSON.stringify(layout)),
  };
}

/** Setzt einen gemerkten Stand ein — beide Hälften. */
function standSetzen(stand) {
  blatt = JSON.parse(JSON.stringify(stand.blatt));
  layout = JSON.parse(JSON.stringify(stand.layout));
}

function verlaufMerken() {
  if (!blatt) return;
  // Wer nach einem Rückgängig etwas Neues tut, schneidet die Zukunft ab.
  if (verlaufZeiger >= 0) {
    verlauf.length = verlaufZeiger + 1;
    verlaufZeiger = -1;
  }
  verlauf.push(standJetzt());
  while (verlauf.length > VERLAUF_MAX) verlauf.shift();
}

/**
 * Einen Schritt zurück.
 *
 * @returns {boolean} ob es etwas zurückzunehmen gab
 */
export function rueckgaengig() {
  if (!verlauf.length) {
    beiMeldung?.('nichts rückgängig zu machen');
    return false;
  }
  // Beim ersten Zurück den aktuellen Stand ans Ende legen, damit
  // Wiederherstellen einen Weg vorwärts hat.
  if (verlaufZeiger < 0) {
    verlauf.push(standJetzt());
    verlaufZeiger = verlauf.length - 1;
  }
  if (verlaufZeiger <= 0) {
    beiMeldung?.('das war der älteste gemerkte Stand');
    return false;
  }
  verlaufZeiger -= 1;
  standSetzen(verlauf[verlaufZeiger]);
  // `schreibe` dazu: Das Layout gehört mit zum Stand, und es liegt in einem eigenen
  // Speicher.
  schreibe();
  anwenden();
  blattAnwenden();
  blattSchreiben();
  beiAenderung();
  if (gestartet) menueNeuBauen();
  beiMeldung?.(`rückgängig — noch ${verlaufZeiger} Schritt(e) zurück`);
  return true;
}

/** Einen Schritt vor. */
export function wiederherstellen() {
  if (verlaufZeiger < 0 || verlaufZeiger >= verlauf.length - 1) {
    beiMeldung?.('nichts wiederherzustellen');
    return false;
  }
  verlaufZeiger += 1;
  standSetzen(verlauf[verlaufZeiger]);
  schreibe();
  anwenden();
  blattAnwenden();
  blattSchreiben();
  beiAenderung();
  if (gestartet) menueNeuBauen();
  beiMeldung?.('wiederhergestellt');
  return true;
}

/** Nur zum Messen: wie viele Stände gemerkt sind. */
export function verlaufTiefe() {
  return verlauf.length;
}

/**
 * Holt das Blatt — aus dem Speicher, sonst durch Wanderung.
 *
 * Ein Blatt, das die Prüfung nicht besteht, wird verworfen, nicht
 * geflickt. Ein halb gültiges Raster ist schlimmer als die Vorgabe: Man
 * sieht ihm nicht an, was daran noch stimmt.
 */
/**
 * Gleicht die Gewichte teilender Zeilen an.
 *
 * In einem Grid ohne definierte Höhe ist das Gewicht ein Multiplikator: `1fr`
 * neben `100fr` heisst, die zweite bekommt das Hundertfache.
 */
function zeilenAngleichen(b) {
  const teilend = (b.zeilen || []).filter((z) => z && z.art === 'teilt');
  if (teilend.length < 2) return b;

  const werte = teilend.map((z) => Number(z.wert) || 0).filter((w) => w > 0);
  if (werte.length < 2) return b;

  const klein = Math.min(...werte);
  const gross = Math.max(...werte);
  if (gross / klein < 20) return b;

  console.warn(
    `Blattzeilen mit unplausibler Spanne angeglichen (${klein} bis ${gross}) `
    + '- gemischte Einheiten aus einer aelteren Fassung.',
  );
  return {
    ...b,
    zeilen: b.zeilen.map((z) => (z && z.art === 'teilt'
      ? { ...z, wert: ZEILE_GEWICHT }
      : z)),
  };
}

/** Macht aus jeder teilenden Zeile eine inhaltshohe. */
function zeilenInPixeln(b) {
  if (!b || !Array.isArray(b.zeilen) || !b.zeilen.some((z) => z && z.art === 'teilt')) return b;
  return {
    ...b,
    zeilen: b.zeilen.map((z) => (z && z.art === 'teilt' ? { art: 'inhalt', wert: ZEILE_HOEHE } : z)),
  };
}

function blattLesen() {
  const tafeln = panelListe().filter((p) => p.zone === 'tafel').map((p) => p.id);
  try {
    const roh = localStorage.getItem(BLATT_SCHLUESSEL);
    if (roh) {
      const gelesen = JSON.parse(roh);
      const klagen = blattPruefen(gelesen);
      // `fassungWandern` vor `zeilenAngleichen`: Es macht aus der alten
      // Pultzeilen-Vorgabe (`fest 872`) eine inhaltshohe Zeile. Ein gezogener Wert
      // bleibt dabei stehen — die Regel steht bei `BLATT_FASSUNG` in `blatt.js`.
      if (klagen.length === 0) return zeilenInPixeln(zeilenAngleichen(fassungWandern(gelesen)));
      // Nicht schweigen: Ein verworfenes Layout ohne Meldung sieht aus wie
      // ein vergessenes.
      console.warn('Gespeichertes Blatt verworfen:', klagen.join(' | '));
    }
  } catch {
    // Privater Modus oder Schrott in der Ablage.
  }
  try {
    return wandereVonAlt({
      layout,
      pult: localStorage.getItem('hades-pult') ?? '',
      reiter: localStorage.getItem('hades-reiter') ?? '',
      panels: panelListe(),
    });
  } catch {
    return vorgabeBlatt(tafeln, tafeln[0] ?? 'bibliothek');
  }
}

/** Legt das Blatt ab — unter denselben Bedingungen wie das Layout. */
function blattSchreiben() {
  if (inSuchDarstellung) return;
  if (vorVollansicht || EINZELFENSTER || !blatt) return;
  if (!changingChannels) channelLayouts.clear();
  try {
    localStorage.setItem(BLATT_SCHLUESSEL, JSON.stringify(blatt));
  } catch {
    // siehe `schreibe()`
  }
}

/**
 * Trägt das Blatt ins DOM: zwei Zeichenketten ans Raster, ein `grid-area`
 * je Kachel.
 *
 * Das ist die einzige Stelle, an der das Modell das DOM berührt. `blatt.js` selbst
 * kennt kein Element und misst darum nichts.
 */
/**
 * Sorgt dafür, dass jedes sichtbare Panel einen Platz im Blatt hat —
 * und jedes unsichtbare keinen belegt.
 *
 * Ein Panel, das eingeschaltet wird, aber keinen Eintrag in `plaetze` hat, bekommt
 * von `blattAnwenden` also gar nichts — und dann platziert CSS Grid es selbst, in
 * die erste Zelle, die es für frei hält.
 */
function sorgeFuerPlatz() {
  if (!blatt || EINZELFENSTER) return false;
  let geaendert = false;

  const pultZeilen = new Set(
    Object.entries(blatt.plaetze)
      .filter(([k]) => k === 'mixer' || k === 'master' || k.startsWith('deck-'))
      .map(([, pz]) => pz.y),
  );

  for (const panel of panelListe()) {
    const id = panel.id;
    const sichtbar = !!layout.sichtbar[id];
    const hatPlatz = !!blatt.plaetze[id] && !blatt.aus[id];

    if (sichtbar && !hatPlatz) {
      // Zuerst der alte Platz — er steht noch da.
      //
      // Beim Ausschalten wird nur `blatt.aus[id]` gesetzt; `blatt.plaetze[id]` bleibt
      // erhalten.
      const frueher = blatt.plaetze[id];

      // Die Zeile ist weggefallen — also bekommt sie eine neue.
      //
      // Zwei, die sich eine Zeile teilen, verlieren sie nur gemeinsam.
      if (frueher?.zeileWeg) {
        const untenVomPult = pultZeilen.size ? Math.max(...pultZeilen) + 1 : 0;
        const y = Math.min(
          Math.max(frueher.y, untenVomPult),
          blatt.zeilen.length,
        );
        if (blatt.zeilen.length < ZEILEN_MAX) {
          blatt.zeilen.splice(y, 0, { art: 'inhalt', wert: ZEILE_HOEHE });
          for (const [k, pz] of Object.entries(blatt.plaetze)) {
            if (k === id) continue;
            if (pz.y === y && pz.zeileWeg) {
              const nachbar = { ...pz };
              delete nachbar.zeileWeg;
              blatt.plaetze[k] = nachbar;
            } else if (pz.y >= y) {
              blatt.plaetze[k] = { ...pz, y: pz.y + 1 };
            }
          }
          const platz = { ...frueher, y };
          delete platz.zeileWeg;
          blatt.plaetze[id] = platz;
          delete blatt.aus[id];
          geaendert = true;
          continue;
        }
        // Kein Platz mehr fuer eine Zeile: Marke weg, normaler Weg.
        const ohne = { ...frueher };
        delete ohne.zeileWeg;
        blatt.plaetze[id] = ohne;
      }

      const passt = !!frueher
        && frueher.y < blatt.zeilen.length
        && frueher.x + frueher.b <= blatt.spalten.length;
      const stoert = passt && Object.entries(blatt.plaetze).some(
        ([k, pz]) => k !== id && !blatt.aus[k] && !blatt.schwebt[k]
          && pz.y === frueher.y
          && pz.x < frueher.x + frueher.b && frueher.x < pz.x + pz.b,
      );
      if (passt && !stoert) {
        delete blatt.aus[id];
        geaendert = true;
        continue;
      }

      // Eine Tafel über die volle Breite bekommt ihre Zeile zurück.
      const volleBreite = !!frueher && frueher.b >= blatt.spalten.length;
      if (volleBreite && frueher.y <= blatt.zeilen.length) {
        const y = frueher.y;
        blatt.zeilen.splice(y, 0, { art: 'inhalt', wert: ZEILE_HOEHE });
        for (const [k, pz] of Object.entries(blatt.plaetze)) {
          if (k !== id && pz.y >= y) blatt.plaetze[k] = { ...pz, y: pz.y + 1 };
        }
        blatt.plaetze[id] = { ...frueher, y };
        delete blatt.aus[id];
        geaendert = true;
        continue;
      }

      // Einen freien Platz suchen — Zeile für Zeile, unter dem Pult.
      //
      // In Anteilen rechnen, nicht in Bahnen.
      const zwoelftel = panel.zone === 'tafel'
        ? Math.max(1, Math.min(12, panel.spann ?? 6))
        : 3;
      const ausAnteil = Math.round(blatt.spalten.length * zwoelftel / 12);
      // Und nie unter die Mindestbreite: Eine Tafel, die schmaler ist als
      // ihr Inhalt, hat dasselbe Problem in klein.
      const haupt = document.querySelector('main');
      const px = haupt instanceof HTMLElement ? breiteBeiHundert(haupt) : 0;
      const breit = Math.max(
        mindestBahnen(id, px, blatt.spalten.length),
        Math.min(blatt.spalten.length, Math.max(1, ausAnteil)),
      );
      let gesetzt = false;
      for (let y = 0; y < blatt.zeilen.length && !gesetzt; y += 1) {
        if (pultZeilen.has(y)) continue;
        const belegt = Object.entries(blatt.plaetze)
          .filter(([k, pz]) => k !== id && !blatt.aus[k] && !blatt.schwebt[k] && pz.y === y);
        let x = 0;
        for (const [, pz] of belegt.sort((a, b) => a[1].x - b[1].x)) {
          if (pz.x >= x + breit) break;
          x = Math.max(x, pz.x + pz.b);
        }
        if (x + breit <= blatt.spalten.length) {
          blatt.plaetze[id] = { x, y, b: breit, h: 1 };
          delete blatt.aus[id];
          gesetzt = true;
        }
      }
      if (!gesetzt) {
        // Lieber eine Zeile mehr als eine Kachel, die auf einer anderen liegt.
        blatt.zeilen.push({ art: 'inhalt', wert: ZEILE_HOEHE });
        blatt.plaetze[id] = { x: 0, y: blatt.zeilen.length - 1, b: breit, h: 1 };
        delete blatt.aus[id];
      }
      geaendert = true;
    } else if (!sichtbar && blatt.plaetze[id] && !blatt.aus[id]) {
      // Unsichtbar, aber die Zelle noch belegt: freigeben. Der Platz
      // selbst bleibt stehen — er ist der Weg zurück.
      blatt.aus[id] = true;
      geaendert = true;
    }
  }

  // Und die Zeilen wegräumen, die dabei leer geworden sind.
  //
  // Eine Zeile, die durch Ausblenden leer wird, ist genauso wenig gewollt wie eine,
  // die durch Wegziehen leer wird.
  if (geaendert) {
    const vorher = blatt.zeilen.length;
    blatt = leereZeilenWeg(blatt);
    if (blatt.zeilen.length !== vorher) geaendert = true;

    // Und die Randluecken schliessen, die dabei entstehen.
  }

  return geaendert;
}

/**
 * Ob die Bibliothek gerade am Fensterboden angeheftet ist. `getAttribute` statt
 * `hasAttribute`: Die Modellproben bauen die Wurzel als Attrappe ohne `hasAttribute`.
 */
function bibliothekAngeheftet() {
  return document.documentElement?.getAttribute?.('data-bib-dock') != null;
}

/**
 * Die Spalten der Tafeln neben der angehefteten Bibliothek: Liegen in ihrer Zeile zwei oder mehr
 * Tafeln, teilen sie sich die volle Breite nach ihrem Anteil im Blatt und in ihrer Reihenfolge.
 * Eine einzelne bekommt die Zeile ohnehin (`alleinDrin`). Nur für Zeilen, in denen jede Kachel
 * genau eine Zeile hoch ist — sonst bleibt die Lage aus dem Blatt.
 *
 * @returns {Map<string, string>} Kachel → `grid-column`; leer, wenn nichts zu verteilen ist.
 */
function spaltenNebenDock(b) {
  const neu = new Map();
  const bib = b.plaetze.bibliothek;
  if (!bib || b.aus.bibliothek || b.schwebt.bibliothek) return neu;
  const gesamt = b.spalten.length;
  for (let y = bib.y; y < bib.y + bib.h; y += 1) {
    const zeile = Object.entries(b.plaetze).filter(([id, p]) => id !== 'bibliothek'
      && !b.aus[id] && !b.schwebt[id] && p.y <= y && y < p.y + p.h);
    if (zeile.length < 2 || zeile.some(([, p]) => p.h !== 1)) continue;
    zeile.sort((l, r) => l[1].x - r[1].x);
    const summe = zeile.reduce((s, [, p]) => s + p.b, 0);
    let bisher = 0;
    let start = 0;
    for (const [id, p] of zeile) {
      bisher += p.b;
      const ende = Math.min(gesamt, Math.max(start + 1, Math.round((bisher / summe) * gesamt)));
      neu.set(id, `${start + 1} / span ${Math.max(1, ende - start)}`);
      start = ende;
    }
  }
  return neu;
}

function blattAnwenden() {
  if (!blatt || EINZELFENSTER) return;
  if (voruebergehendePanels.size && !inSuchDarstellung) {
    // Echte dauerhafte Sichtänderungen zuerst in ihrem dauerhaften Blatt halten.
    sorgeFuerPlatz();
    return mitSuchDarstellung(blattAnwenden);
  }
  const haupt = document.querySelector('main');
  if (!(haupt instanceof HTMLElement)) return;

  // Zuerst die Lücke zwischen `layout.sichtbar` und `blatt.plaetze`
  // schliessen — sonst platziert CSS Grid selbst, und zwar auf schon
  // belegte Zellen.
  sorgeFuerPlatz();

  // Decks einer Zeile sind gleich breit.
  //
  // Hier und nicht nur beim Laden: Ein Deck kommt auch beim Aufdrehen der Kanalzahl
  // dazu, und `sorgeFuerPlatz` legt es eine Zeile darueber ab.
  blatt = deckzeilenAngleichen(blatt);

  // Und keine leere Zeile stehen lassen.
  blatt = leereZeilenWeg(blatt);

  // Erst aufraeumen, dann setzen: Eine Spur, deren Kachel zurueck im
  // Raster liegt, waere ein Knopf, der auf nichts zeigt - und er laege
  // ueber der Kachel, die er zurueckholen soll.
  spurenAufraeumen();

  // Wer liegt allein in seiner Zeile?
  //
  // Eine Tafel steht mit ihrer Sollbreite in Zwoelfteln in der Panelliste - die
  // Bibliothek mit 6, also der halben Breite, damit eine zweite Tafel daneben passt.
  const angeheftet = bibliothekAngeheftet();
  const dockSpalten = angeheftet ? spaltenNebenDock(blatt) : null;
  const belegung = new Map();
  for (const [id, p] of Object.entries(blatt.plaetze)) {
    if (blatt.aus[id] || blatt.schwebt[id]) continue;
    if (angeheftet && id === 'bibliothek') continue;
    for (let y = p.y; y < p.y + p.h; y += 1) {
      belegung.set(y, (belegung.get(y) ?? 0) + 1);
    }
  }

  const css = zuCss(blatt);
  haupt.style.setProperty('--blatt-spalten', css.spalten);
  haupt.style.setProperty('--blatt-zeilen', css.zeilen);

  // Im freien Modus gehoeren die Fensterkoordinaten `layout.frei`.
  //
  // Das Blatt wird weiter gepflegt (es ist der Weg zurueck ins Raster), aber Lage,
  // Groesse und `position` einer Kachel fasst es dort nicht an.
  const freiModus = layout.modus === LAYOUTMODUS.FREI;
  for (const [id, platz] of Object.entries(blatt.plaetze)) {
    const el = elemente.get(id) ?? document.getElementById(`deck-${id.slice(5)}-platz`);
    if (!(el instanceof HTMLElement)) continue;
    if (blatt.aus[id]) {
      el.style.removeProperty('grid-area');
      continue;
    }
    if (freiModus) continue;
    if (blatt.schwebt[id]) {
      delete el.dataset.zeileFest;
      // Eine schwebende Kachel liegt an Fensterkoordinaten und nimmt im
      // Raster keinen Platz mehr ein. Ihr Platz in `plaetze` bleibt
      // stehen - er ist der Weg zurueck.
      el.style.removeProperty('grid-column');
      el.style.removeProperty('grid-row');
      // Hier wird geklemmt, nicht nur beim Loesen.
      //
      // `kachelLoesen` klemmt die Koordinaten einmal, beim Setzen.
      spurSetzen(id);
      if (zeigeSchwebend(el, blatt.frei[id])) {
        // Der Inhalt scrollt IM Panel. Ein schwebendes Panel bekommt hier
        // eine feste Hoehe - passt der Inhalt nicht, laeuft er sonst
        // heraus und legt sich ueber die Nachbarn.
        el.style.overflow = 'auto';
      }
      continue;
    }
    // Zurueck im Raster: Die Fensterkoordinaten muessen weg, sonst
    // bliebe eine feste Breite mitten im Raster stehen - und das sieht
    // aus wie ein Fehler.
    for (const w of ['position', 'left', 'top', 'width', 'height', 'z-index', 'overflow']) {
      el.style.removeProperty(w);
    }
    const a = kachelCss(platz);
    // Allein in der Zeile heisst: die Zeile gehoert ihr.
    //
    // Das steht im DOM und nicht im Blatt.
    const alleinDrin = platz.h === 1
      && belegung.get(platz.y) === 1
      && platz.b < blatt.spalten.length
      && !(angeheftet && id === 'bibliothek');
    // In der Vollansicht ordnet das CSS an. Inline gewinnt gegen jede Regel - die
    // Werte aus dem 60-Bahnen-Blatt wuerden das Raster implizit wieder aufblasen.
    if (istVollansicht()) {
      el.style.removeProperty('grid-column');
      el.style.removeProperty('grid-row');
    } else {
      el.style.gridColumn = alleinDrin ? '1 / -1' : (dockSpalten?.get(id) ?? a.gridColumn);
      el.style.gridRow = a.gridRow;
    }
    // Eine feste Zeile rollt, statt ueberzulaufen. Die Marke schaltet im CSS
    // `min-height: 0`, `align-self: stretch` und das Rollen in der Kachel ein.
    const nurFest = !istVollansicht() && platz.h > 0
      && blatt.zeilen.slice(platz.y, platz.y + platz.h).every((z) => z?.art === 'fest');
    if (nurFest) el.dataset.zeileFest = 'ja';
    else delete el.dataset.zeileFest;
  }
  // Mit `typeof`: Modelltests führen einzelne Funktionen dieses Moduls aus dem
  // Quelltext aus, ohne die Leiste.
  if (typeof leisteMelden === 'function') leisteMelden();
}

/**
 * Legt eine Kachel auf einen Platz — der eine Weg, das Blatt zu ändern.
 *
 * `false` heisst: Der Zug hätte das Blatt über seine Grenzen getrieben, und die
 * alte Anordnung steht unverändert. Der Aufrufer sagt es in der Statuszeile; ein
 * stiller Fehlschlag wäre schlimmer als ein abgelehnter Zug.
 */
export function kachelLegen(id, platz) {
  verlaufMerken();
  if (!blatt) return false;
  // Die gemessene Blattbreite MITGEBEN: Nur damit kann `klemmeKachel` die
  // Mindestbreite dieser Kachelart in Bahnen umrechnen und den Zug anhalten, bevor
  // die Kachel zu schmal wird. Ohne sie faellt sie auf "mindestens eine Bahn"
  // zurueck.
  const haupt = document.querySelector("main");
  const breite = haupt instanceof HTMLElement ? breiteBeiHundert(haupt) : 0;
  const neu = kachelSetzen(blatt, id, klemmeKachel(blatt, platz, id, breite), breite);
  if (!neu) return false;
  // Und die Zeilen wegraeumen, die dabei leer geworden sind.
  //
  // `kachelHinlegen` tut das - der Ziehgriff geht dort durch.
  blatt = leereZeilenWeg(neu);
  blattAnwenden();
  blattSchreiben();
  beiAenderung();
  return true;
}

/**
 * Diese Geste ist immer verlustfrei: Die zwei Nachbarn tauschen
 * Gewicht, ihre Summe bleibt, und keine Kachel bewegt sich. Sie ändert
 * Pixel, nie Zellen — deshalb braucht sie keinen Auflöser und kann nicht
 * scheitern.
 *
 * @param {'x'|'y'} achse
 * @param {number} k Index der linken/oberen Bahn.
 * @param {number} delta Gewicht, das von `k+1` nach `k` wandert.
 * @param {boolean} [einrasten] Mit Alt aus.
 */
export function linieZiehen(achse, k, delta, einrasten = true) {
  verlaufMerken();
  if (!blatt) return;
  blatt = linieSchieben(blatt, achse, k, delta, einrasten);
  blattAnwenden();
  blattSchreiben();
  beiAenderung();
}

/**
 * Teilt eine Bahn in zwei — und sichtbar passiert nichts.
 *
 * Die Gewichte der beiden neuen ergeben zusammen das alte, und jede Kachel, die
 * die geteilte Bahn überspannte, wird eine Bahn breiter.
 */
export function linieTeilen(achse, k) {
  verlaufMerken();
  if (!blatt) return;
  blatt = linieEinfuegen(blatt, achse, k);
  blattAnwenden();
  blattSchreiben();
  beiAenderung();
  const zahl = achse === 'x' ? blatt.spalten.length : blatt.zeilen.length;
  beiMeldung?.(achse === 'x' ? `${zahl} Spalten` : `${zahl} Zeilen`);
}

/**
 * Verschmilzt zwei Bahnen. Anders als das Teilen ist das nicht verlustfrei.
 */
export function linieEntfernenAn(achse, k) {
  verlaufMerken();
  if (!blatt) return;
  blatt = linieEntfernen(blatt, achse, k);
  blattAnwenden();
  blattSchreiben();
  beiAenderung();
  const zahl = achse === 'x' ? blatt.spalten.length : blatt.zeilen.length;
  beiMeldung?.(achse === 'x' ? `${zahl} Spalten` : `${zahl} Zeilen`);
}

/**
 * Setzt die Art einer Bahn: waechst mit (`teilt`) oder bleibt so (`fest`).
 *
 * Es gibt bewusst keine dritte Art.
 */
/**
 * Stellt die Art einer Bahn um — oder eines ganzen Abschnitts.
 *
 * `bis` ist die erste Bahn dahinter und steht vorgabegemäss auf `k + 1`, also auf
 * einer einzelnen Bahn. Der Grund für den Bereich: Das Lineal zeigt Abschnitte
 * (siehe `kanten`), ein Feld kann 24 Bahnen tragen.
 */
export function bahnArtSetzen(achse, k, art, bis = k + 1) {
  verlaufMerken();
  if (!blatt) return;
  for (let i = k; i < bis; i++) blatt = bahnArt(blatt, achse, i, art);
  blattAnwenden();
  blattSchreiben();
  beiAenderung();
}

/**
 * Löst eine einzelne Kachel aus dem Raster.
 *
 * Der freie Modus ist alles oder nichts: Entweder schwebt jedes Panel an eigenen
 * Koordinaten, oder keines.
 */
export function kachelLoesen(id) {
  // Im freien Modus gibt es nichts herauszulösen — dort schwebt
  // bereits alles.
  //
  // Das Herauslösen ist eine Operation am Blatt: Es setzt `blatt.schwebt[id]` und
  // ruft `blattAnwenden()`.
  if (layout.modus === LAYOUTMODUS.FREI) return false;
  if (!blatt || !blatt.plaetze[id] || blatt.schwebt[id]) return false;
  const el = elemente.get(id) ?? document.getElementById(`${id}-platz`);
  if (!(el instanceof HTMLElement)) return false;

  const r = el.getBoundingClientRect();
  // Rückholen ist auch im Panel-Menü erreichbar; der Kopfgriff wechselt sein
  // Zeichen.
  verlaufMerken();
  blatt.frei[id] = klemmeFrei({
    x: Math.round(r.left),
    y: Math.round(r.top),
    b: Math.round(r.width),
    h: Math.round(r.height),
  });
  blatt.schwebt[id] = true;
  // `anwenden()` zuerst, `blattAnwenden()` danach.
  //
  // `anwenden()` geht im Rasterzweig durch `loeseFrei(el)` und raeumt genau die
  // Koordinaten weg, die `blattAnwenden()` gerade gesetzt hat.
  anwenden();
  blattAnwenden();
  blattSchreiben();
  beiAenderung();
  beiMeldung?.(`${id} schwebt — der Platz im Raster bleibt frei`);
  return true;
}

/**
 * Die Spur, die eine geloeste Kachel an ihrem Platz hinterlaesst.
 *
 * Ohne sie schiene die Kachel nach dem Herausloesen verschwunden.
 */
function spurSetzen(id) {
  const haupt = document.querySelector('main');
  const platz = blatt?.plaetze?.[id];
  if (!(haupt instanceof HTMLElement) || !platz) return;

  let s = haupt.querySelector(`[data-schwebt-spur="${id}"]`);
  if (!(s instanceof HTMLElement)) {
    s = document.createElement('button');
    s.type = 'button';
    s.className = 'kachel-spur';
    s.dataset.schwebtSpur = id;
    s.addEventListener('click', () => {
      kachelEinfuegen(id);
    });
    haupt.append(s);
  }
  const titel = panelListe().find((x) => x.id === id)?.titel ?? id;
  s.textContent = `${titel} schwebt — zurückholen`;
  s.title = `${titel} liegt frei über der Oberfläche. `
    + 'Klicken legt es wieder an diesen Platz.';
  s.style.gridColumn = `${platz.x + 1} / span ${platz.b}`;
  s.style.gridRow = `${platz.y + 1} / span ${platz.h}`;
}

function spurenAufraeumen() {
  const haupt = document.querySelector('main');
  if (!(haupt instanceof HTMLElement)) return;
  for (const s of haupt.querySelectorAll('[data-schwebt-spur]')) {
    const id = s.getAttribute('data-schwebt-spur') ?? '';
    if (!blatt?.schwebt?.[id]) s.remove();
  }
}

/** Legt eine schwebende Kachel auf ihren Platz zurück. */
export function kachelEinfuegen(id) {
  // Im freien Modus gehören die Koordinaten layout.frei, nicht dem Blatt.
  if (layout.modus === LAYOUTMODUS.FREI) return false;
  if (!blatt || !blatt.schwebt[id]) return false;
  const wieder = kachelSetzen(blatt, id, blatt.plaetze[id]);
  if (!wieder) {
    beiMeldung?.(`${id} passt nicht zurück ins Raster`);
    return false;
  }
  verlaufMerken();
  blatt = wieder;
  anwenden();
  blattAnwenden();
  blattSchreiben();
  beiAenderung();
  beiMeldung?.(`${id} liegt wieder im Raster`);
  return true;
}

/** Ob eine Kachel gerade schwebt. */
export function kachelSchwebt(id) {
  return Boolean(blatt?.schwebt[id]);
}

/** Die Bahnen der Achse — für die Blattleiste, die sie zeichnet. */
export function bahnen(achse) {
  if (!blatt) return [];
  return (achse === 'x' ? blatt.spalten : blatt.zeilen).map((b) => ({ ...b }));
}

/**
 * Die Linien, an denen wirklich eine Kachelkante liegt.
 *
 * Das Lineal braucht sie, weil bei 60 Bahnen ein Feld je Bahn zu schmal fuer seine
 * Beschriftung waere.
 *
 * @param {'x'|'y'} achse
 * @returns {number[]} Aufsteigende Marken, immer mit 0 und der Bahnenzahl.
 */
/**
 * Ab wie vielen Bahnen eine Achse als fein gilt.
 *
 * Zwölf, weil zwölf Felder auf einer 1821 px breiten Leiste noch je 152 px
 * bekommen — bequem für die 52 px, die „wächst mit" braucht.
 *
 * Zwölf ist ausserdem die Einteilung, in der die Tafeln ihre Breite
 * angeben — dieselbe Zahl, derselbe Grund: Sie teilt sich durch 2, 3, 4
 * und 6.
 */
const FEIN_AB = 12;

export function kanten(achse) {
  if (!blatt) return [];
  const n = (achse === 'x' ? blatt.spalten : blatt.zeilen).length;
  if (!n) return [];
  if (n < FEIN_AB) return Array.from({ length: n + 1 }, (_, i) => i);
  const marken = new Set([0, n]);
  for (const [id, platz] of Object.entries(blatt.plaetze || {})) {
    // Dasselbe Muster wie im Auflöser: Was schwebt oder aus ist, liegt
    // nicht im Raster und hat dort auch keine Kante.
    if (blatt.schwebt?.[id] || blatt.aus?.[id]) continue;
    const a = achse === 'x' ? platz.x : platz.y;
    const spanne = achse === 'x' ? platz.b : platz.h;
    if (a > 0 && a < n) marken.add(a);
    if (a + spanne > 0 && a + spanne < n) marken.add(a + spanne);
  }
  return [...marken].sort((p, q) => p - q);
}

/**
 * Wie viele Zeigerpixel ein Pixel des Rasters gerade misst.
 *
 * Eine Zeilenhoehe im Blatt ist ein CSS-Pixel des Rasters (`main`). Ein Zug kommt
 * in CSS-Pixeln des Fensters an.
 *
 * @returns {number} Darstellung je Layoutpixel, 1 wenn nichts skaliert.
 */
export function zeilenSkala() {
  const haupt = document.querySelector('main');
  if (!(haupt instanceof HTMLElement) || haupt.offsetHeight < 1) return 1;
  const s = haupt.getBoundingClientRect().height / haupt.offsetHeight;
  // `offsetHeight` ist gerundet: Ohne Skalierung weicht das Verhaeltnis um
  // ein Zehntausendstel von 1 ab, und jede Zeilenhoehe bekaeme Nachkommastellen.
  if (!Number.isFinite(s) || s <= 0.05 || Math.abs(s - 1) < 0.01) return 1;
  return s;
}

/**
 * Schiebt eine Kachelkante — mehrere Bahnen je Seite.
 *
 * Der Unterschied zu `linieZiehen` und warum er nötig ist, steht bei
 * `kanteSchieben` in `blatt.js`.
 */
export function kanteZiehen(achse, von, k, bis, delta, einrasten = true) {
  verlaufMerken();
  if (!blatt) return;
  blatt = kanteSchieben(blatt, achse, von, k, bis, delta, einrasten);
  blattAnwenden();
  blattSchreiben();
  beiAenderung();
}

/**
 * Legt die Pultzeile neu an — n Decks und der Mixer, gleichmässig.
 */
/**
 * Die Reihenfolge im Pult: Decks, in der Mitte Mixer und Master.
 *
 * A | Mixer | Master | B — die Anordnung eines echten Pults, in der Reihenfolge
 * des Signalwegs: erst der Uebergang zwischen den Decks, dann die Summe.
 *
 * Der Mixer bestimmt die Mitte, der Master haengt sich an ihn.
 */
function folgeMitMixer(decks) {
  const folge = [...decks];
  folge.splice(Math.ceil(decks.length / 2), 0, 'mixer', 'master');
  return folge;
}

/**
 * Wie viele Spalten braucht der Mittelblock mindestens?
 *
 * Mixer und Master liegen darin nebeneinander. Ihre Mindestbreiten sind gemessen
 * und wachsen nicht mit der Kanalzahl.
 */
const BLOCK_SPALTEN_MIN = 2;

/**
 * Die Aufteilung des Mittelblocks auf Mixer und Master.
 *
 * Dieselbe Zahl wie im einzeiligen Pult (`MIXER_ANTEIL` 9/60, `MASTER_ANTEIL`
 * 11/60). Der Master ist die breitere von beiden — seine Mindestbreite ist 290 px
 * gegen 238.
 */
const MIXER_IM_BLOCK = 9 / 20;

/**
 * Sucht die Drei-Reihen-Vorlage für `n` Decks: `S` Decks oben, `m` Decks
 * plus Mittelblock in der Mitte, `S` Decks unten — bei sechzehn Kanälen
 * also 6-4-6 oder 7-2-7.
 *
 * Die Vorlagen ergeben sich, sie sind nicht gesetzt: Bei `S` Spalten und drei
 * Zeilen tragen oben und unten je `S` Decks, in der Mitte bleiben `m = n − 2S`.
 *
 * Damit die Mitte symmetrisch ist und der Block zwischen den Decks steht, muss `m`
 * gerade und mindestens zwei sein; der Block bekommt `S − m` Spalten und braucht
 * davon mindestens `BLOCK_SPALTEN_MIN`.
 *
 * @param {number} n Zahl der Decks.
 * @returns {{ spalten: number, mitte: number, block: number }[]}
 * Alle Vorlagen für diese Deckzahl, von der schmalsten zur breitesten.
 * Leer heisst: Es gibt keine — dann gilt der alte Zeilenplan unverändert
 * (bei zwei, vier und acht Kanälen ist das immer so).
 */
export function dreiReihenVorlagen(n) {
  const moeglich = [];
  for (let s = 2; s <= n; s += 1) {
    const m = n - 2 * s;
    if (m < 2 || m % 2 !== 0) continue;
    if (s - m < BLOCK_SPALTEN_MIN) continue;
    moeglich.push({ spalten: s, mitte: m, block: s - m });
  }
  return moeglich;
}

/**
 * Der Name einer Vorlage, so wie er auf dem Schalter steht: `7-2-7`.
 *
 * @param {{ spalten: number, mitte: number }} v
 * @returns {string}
 */
export function vorlagenName(v) {
  return `${v.spalten}-${v.mitte}-${v.spalten}`;
}

/**
 * Wählt die Vorlage für `n` Decks aus.
 *
 * @param {number} n Zahl der Decks.
 * @param {number} passen Wie viele Decks in ihrer Mindestbreite nebeneinander passen.
 * @param {string} [wunsch] Was der Mensch im Panel-Menü gewählt hat.
 * @returns {{ spalten: number, mitte: number, block: number } | null}
 */
function dreiReihenVorlage(n, passen, wunsch = PULTVORLAGE.AUTO) {
  const moeglich = dreiReihenVorlagen(n);
  if (!moeglich.length) return null;
  // Eine ausdrückliche Wahl schlägt die Breite.
  //
  // Sie kann unterschreiten, und das ist Absicht: Wer bei 1366 px 7-2-7 wählt,
  // bekommt Decks unter ihrer Mindestbreite — und sie sagen es selbst.
  if (wunsch !== PULTVORLAGE.AUTO) {
    const gewaehlt = moeglich.find((v) => vorlagenName(v) === wunsch);
    if (gewaehlt) return gewaehlt;
  }
  // Die breiteste Vorlage, die noch in die Mindestbreiten passt — und
  // wenn keine passt, die schmalste, die es gibt. Kein Rückfall auf 4×4.
  const passend = moeglich.filter((v) => v.spalten <= passen);
  return passend.length ? passend[passend.length - 1] : moeglich[0];
}

/**
 * Steht die Pultzeile schon so, dass man sie in Ruhe lassen kann?
 *
 * Wahr, wenn jedes gemeldete Deck und der Mixer einen Platz haben, alle
 * Pultkacheln ihre Zeilen lückenlos von Rand zu Rand füllen, jede ihre
 * Mindestbreite hält und keine fremde Kachel in einer Pultzeile liegt.
 *
 * Anders gesagt: wenn nichts zu reparieren ist.
 */
function pultStehtSchon(decks) {
  if (!blatt) return false;
  // Jede Deckkachel, die im Blatt liegt — auch eine, deren Kanal noch nicht gemeldet
  // ist.
  const imBlatt = Object.keys(blatt.plaetze).filter((id) => id.startsWith('deck-'));
  const teile = [...new Set([...decks, ...imBlatt, 'mixer', 'master'])];
  const eigen = [];
  for (const id of teile) {
    const p = blatt.plaetze[id];
    const liegt = p && !blatt.aus?.[id] && !blatt.schwebt?.[id];
    if (!liegt) {
      // Ein gemeldetes Deck, der Mixer und der Master müssen liegen.
      // Eine nur im Blatt bekannte Deckkachel darf fehlen, ausgeblendet
      // sein oder schweben — dann zählt sie hier einfach nicht mit.
      if (decks.includes(id) || id === 'mixer' || id === 'master') return false;
      continue;
    }
    if (p.y >= blatt.zeilen.length) return false;
    eigen.push([id, p]);
  }

  const haupt = document.querySelector('main');
  const px = haupt instanceof HTMLElement ? breiteBeiHundert(haupt) : 0;
  const n = blatt.spalten.length;

  const zeilen = new Map();
  for (const [id, p] of eigen) {
    // Zu schmal geworden — etwa weil das Fenster kleiner ist als beim letzten Mal.
    // Dann ist Neuordnen genau richtig.
    if (px > 0 && kachelBreite(blatt, id, px) < mindestKachelbreite(id) - 0.5) return false;
    if (!zeilen.has(p.y)) zeilen.set(p.y, []);
    zeilen.get(p.y).push(p);
  }
  for (const reihe of zeilen.values()) {
    reihe.sort((a, b) => a.x - b.x);
    let x = 0;
    for (const p of reihe) {
      if (p.x !== x) return false;
      x += p.b;
    }
    if (x !== n) return false;
  }
  for (const [id, p] of Object.entries(blatt.plaetze)) {
    if (teile.includes(id) || blatt.aus?.[id] || blatt.schwebt?.[id]) continue;
    if (zeilen.has(p.y)) return false;
  }
  return true;
}

/**
 * Ob der nächste `ordneDecks`-Lauf eine stehende Anordnung umbauen darf.
 *
 * Gesetzt nur von `setzePultVorlage`. `ordneDecks` löscht ihn beim Eintritt
 * wieder.
 */
let pultErzwungen = false;

/**
 * Setzt die Pultvorlage.
 *
 * `auto` gibt die Entscheidung an die Breite zurück, ein Name wie `7-2-7` erzwingt
 * diese Vorlage, solange es sie für die aktuelle Deckzahl gibt.
 *
 * @param {string} wert `auto` oder ein Vorlagenname aus `vorlagenName`.
 */
export function setzePultVorlage(wert) {
  const gueltig = wert === PULTVORLAGE.AUTO
    || dreiReihenVorlagen(deckKuerzel.length).some((v) => vorlagenName(v) === wert);
  if (!gueltig) return;
  if (wert === layout.pultVorlage) return;
  layout.pultVorlage = wert;
  verlaufMerken();
  schreibe();
  pultErzwungen = true;
  ordneDecks();
  // Dieselbe Kette wie nach einer Kanaländerung: Ohne `blattAnwenden`
  // trügen die Kacheln ihr altes `grid-area` weiter, ohne `blattSchreiben`
  // stünde beim nächsten Laden wieder die alte Anordnung.
  anwenden();
  blattAnwenden();
  blattSchreiben();
  menueSpiegeln();
}

export function ordneDecks() {
  if (!blatt) return;
  const decks = deckKuerzel.map((k) => `deck-${k}`);
  if (!decks.length) return;

  // Ein stehendes Pult wird nicht neu geordnet.
  //
  // Diese Funktion läuft bei jedem Start, direkt nach `blattLesen()` — und legte die
  // Pultzeile sonst jedes Mal neu an.
  const erzwungen = pultErzwungen;
  pultErzwungen = false;
  if (!erzwungen && pultStehtSchon(decks)) return;

  // ── Wie viele passen in eine Reihe? ────────────────────────────────
  //
  // Sechzehn Decks in einer Reihe wären 18 Bahnen auf ~1900 px, also 105 px je Deck.
  const haupt = document.querySelector('main');
  const breite = haupt instanceof HTMLElement ? breiteBeiHundert(haupt) : 0;

  // Der Mixer zählt doppelt — er bekommt zwei Bahnen.
  const passen = breite > 0
    ? Math.max(3, Math.floor(breite / MINDESTBREITE.deck))
    : decks.length + 2;

  // ── Der Zeilenplan: gleich viele Decks in jeder Zeile ──────────────
  //
  // Ungleich volle Zeilen ergäben zwei Breiten in einem Bild — und mit ihnen zwei
  // Profile: 317 px fällt unter die 340er Container-Query, dort stehen die sechs
  // Drehregler in 2×3; ab 366 px stehen sie in einer Reihe.
  //
  // Wo `dreiReihenVorlage` eine Vorlage findet (bei sechzehn Decks 6-4-6 oder
  // 7-2-7), gilt sie; nur wo sie keine findet, greift die Rechnung unten weiter.
  const einheiten = decks.length + 3;
  const einzeilig = einheiten <= passen;

  // Ab 1280 px Blatt steht das Zweikanalpult als „A · Mixer · B“, der Master allein darunter. „Vier
  // in einer Reihe“ (A · Mixer · Master · B) geht unter fünf Mindestbreiten nicht auf: Mit den
  // Anteilen des einzeiligen Pults fallen Mixer (202,6 px) und Master (247,7 px) unter ihre
  // Mindestbreiten 238 und 290 — der Master bricht dann um (927 statt 847 px, `MASTER_ANTEIL`).
  const zweikanalMitte = !einzeilig && decks.length === 2 && breite >= ZWEIKANAL_MITTE_AB;

  // ── Drei Reihen mit gemeinsamem Spaltenraster
  //
  // Sobald das Pult umbricht, wird zuerst gefragt, ob es für diese Deckzahl eine
  // Vorlage gibt: `S` Decks oben, `m` Decks plus Mittelblock in der Mitte, `S` Decks
  // unten. Bei sechzehn Kanälen ist das 7-2-7 (ab 1960 px) oder 6-4-6 (darunter) —
  // nie 4×4.
  const vorlage = (einzeilig || zweikanalMitte)
    ? null
    : dreiReihenVorlage(decks.length, passen, layout.pultVorlage);

  // So wenige Deckzeilen wie möglich — und eine mehr, wenn dadurch alle gleich viele
  // Decks tragen. Bei 1920 px passen sechs Decks nebeneinander; sechzehn bräuchten
  // also drei Zeilen, und das wäre 6/5/5.
  let deckReihen = 1;
  if (vorlage) {
    deckReihen = 3;
  } else if (!einzeilig) {
    deckReihen = Math.max(1, Math.ceil(decks.length / passen));
    if (decks.length % deckReihen !== 0
        && deckReihen + 1 <= decks.length
        && decks.length % (deckReihen + 1) === 0) {
      deckReihen += 1;
    }
  }

  // Geht es auch dann nicht glatt auf (dreizehn Kanäle etwa), bleibt der
  // Rest nach Hare-Niemeyer bei den vorderen Zeilen. Dann unterscheiden
  // sich zwei Zeilen um ein Deck und damit um eine Breite — das ist der
  // Rest, den diese Regel nicht wegnimmt, und er trifft keine der
  // Kanalzahlen, die das Pult in der Vorgabe anbietet (2, 4, 8, 16).
  const jeDeckReihe = vorlage
    ? [vorlage.spalten, vorlage.mitte, vorlage.spalten]
    : (() => {
      const grund = Math.floor(decks.length / deckReihen);
      let rest = decks.length - grund * deckReihen;
      return Array.from({ length: deckReihen }, () => {
        const extra = rest > 0 ? 1 : 0;
        rest -= extra;
        return grund + extra;
      });
    })();

  // Nach wie vielen Deckzeilen die Mixerzeile kommt. Der Mixer bleibt
  // damit in der Mitte des Pults, genau wie ihn `folgeMitMixer` in der
  // einzeiligen Vorgabe zwischen die Decks setzt.
  const mixerNach = (einzeilig || vorlage) ? -1 : Math.ceil(deckReihen / 2);

  // Die breiteste Zeile in Einheiten — daraus wird unten die feine
  // Teilung. Drei ist der Boden: Mixer (2) plus Master (1).
  const bahnen = vorlage
    ? vorlage.spalten
    : (einzeilig ? einheiten : Math.max(3, ...jeDeckReihe));

  /**
   * Gerechnet wird in Einheiten — eine Kachel, ein Platz. Eine Zeile, die weniger
   * Einheiten trägt als die breiteste, wird weiter unten auf die volle Breite
   * gedehnt. Das betrifft nur die Mixerzeile (drei von vier Einheiten bei sechzehn
   * Kanälen) und Kanalzahlen, die nicht glatt aufgehen.
   *
   * @returns {{ plaetze: object, reihen: number }}
   */
  const auslegen = () => {
    const plaetze = {};
    if (vorlage) {
      const { spalten: S, mitte: m, block } = vorlage;
      // Neun zu elf wie im einzeiligen Pult, und mindestens eine Einheit
      // je Karte — bei zwei Block-Einheiten wird daraus eins zu eins.
      const mixerB = Math.max(1, Math.min(block - 1,
        Math.round(block * MIXER_IM_BLOCK)));
      for (let k = 0; k < S; k += 1) {
        plaetze[decks[k]] = { x: k, y: 0, b: 1, h: 1 };
        plaetze[decks[S + m + k]] = { x: k, y: 2, b: 1, h: 1 };
      }
      let x = 0;
      const halb = m / 2;
      for (let k = 0; k < halb; k += 1) {
        plaetze[decks[S + k]] = { x, y: 1, b: 1, h: 1 };
        x += 1;
      }
      plaetze.mixer = { x, y: 1, b: mixerB, h: 1 };
      x += mixerB;
      plaetze.master = { x, y: 1, b: block - mixerB, h: 1 };
      x += block - mixerB;
      for (let k = 0; k < halb; k += 1) {
        plaetze[decks[S + halb + k]] = { x, y: 1, b: 1, h: 1 };
        x += 1;
      }
      return { plaetze, reihen: 3 };
    }
    if (zweikanalMitte) {
      // A · Mixer · B, der Master darunter über die ganze Breite.
      plaetze[decks[0]] = { x: 0, y: 0, b: 1, h: 1 };
      plaetze.mixer = { x: 1, y: 0, b: 1, h: 1 };
      plaetze[decks[1]] = { x: 2, y: 0, b: 1, h: 1 };
      plaetze.master = { x: 0, y: 1, b: 3, h: 1 };
      return { plaetze, reihen: 2 };
    }
    if (einzeilig) {
      let x = 0;
      for (const id of folgeMitMixer(decks)) {
        const b = id === 'mixer' ? Math.min(2, bahnen) : 1;
        plaetze[id] = { x, y: 0, b, h: 1 };
        x += b;
      }
      return { plaetze, reihen: 1 };
    }

    const mitte = (y) => {
      plaetze.mixer = { x: 0, y, b: Math.min(2, bahnen), h: 1 };
      plaetze.master = { x: Math.min(2, bahnen), y, b: 1, h: 1 };
    };
    let naechstes = 0;
    let y = 0;
    for (let r = 0; r < deckReihen; r += 1) {
      if (r === mixerNach) { mitte(y); y += 1; }
      for (let k = 0; k < jeDeckReihe[r]; k += 1) {
        plaetze[decks[naechstes]] = { x: k, y, b: 1, h: 1 };
        naechstes += 1;
      }
      y += 1;
    }
    if (mixerNach >= deckReihen) { mitte(y); y += 1; }
    return { plaetze, reihen: y };
  };

  // ── Jede Einheit in mehrere Bahnen teilen ──────────────────────────
  //
  // Mit einer Bahn je Einheit wäre eine Bahn bei 1600 px Blattbreite 400 px breit.
  // Ein Zug von 399 px änderte nichts — die Kachel rastete auf denselben Platz
  // zurück.
  const FEIN_ZIEL = 60;
  const faktor = Math.max(1, Math.round(FEIN_ZIEL / bahnen));
  const feineBahnen = bahnen * faktor;

  // Die alte Zahl merken, bevor sie überschrieben wird — die Tafeln
  // weiter unten rechnen ihre Spannweite daraus um.
  const alteBahnen = Math.max(1, blatt.spalten.length);

  // Ungerundet: `zuCss` rundet auf zwei Stellen, und 100/60 = 1,6667
  // wäre als 1,67 in der Summe 100,2 statt 100. Bei `fr`-Spuren zählt
  // ohnehin nur das Verhältnis, aber eine Zahl, die sich zu 100 addiert,
  // ist beim Nachrechnen weniger verwirrend.
  blatt.spalten = Array.from({ length: feineBahnen },
    () => ({ art: 'teilt', wert: 100 / feineBahnen }));

  // ── erst platzieren, dann die Zeilen anlegen ───────────────────────
  //
  // Erst wird gelegt, dann gezählt. `auslegen` rechnet in Einheiten - eine Kachel,
  // ein Platz.
  const fein = auslegen();
  const pultPlaetze = {};
  for (const [id, pz] of Object.entries(fein.plaetze)) {
    pultPlaetze[id] = { ...pz, x: pz.x * faktor, b: pz.b * faktor };
  }
  const reihen = fein.reihen;

  // ── Jede angefangene Reihe fuellen — auf der feinen Ebene ──────────
  //
  // Warum hier und nicht in `auslegen`: Dort wird in Einheiten gerechnet, und eine
  // Einheit ist unteilbar. Bei acht Kanaelen bleiben fuenf Einheiten je Reihe; vier
  // Decks darauf zu verteilen ergibt 2/1/1/1, egal nach welchem Verfahren.
  if (reihen > 1) {
    const jeReihe = new Map();
    for (const [id, pz] of Object.entries(pultPlaetze)) {
      if (!jeReihe.has(pz.y)) jeReihe.set(pz.y, []);
      jeReihe.get(pz.y).push(id);
    }
    for (const [, ids] of jeReihe) {
      ids.sort((a, b) => pultPlaetze[a].x - pultPlaetze[b].x);
      const eigenB = ids.map((id) => pultPlaetze[id].b);
      const summe = eigenB.reduce((s, b) => s + b, 0);
      if (summe <= 0 || summe >= feineBahnen) continue;
      // Proportional, und der unteilbare Rest an die, der am meisten
      // fehlt (Hare-Niemeyer). Ein „Rest an die erste" macht genau die
      // doppelt breite Kachel, um die es hier geht.
      const roh = eigenB.map((b) => (b * feineBahnen) / summe);
      const ganz = roh.map((v) => Math.max(1, Math.floor(v)));
      let rest = feineBahnen - ganz.reduce((s, b) => s + b, 0);
      const nachKomma = roh
        .map((v, i) => ({ i, frac: v - Math.floor(v) }))
        .sort((a, b) => b.frac - a.frac);
      for (let k = 0; rest > 0 && k < nachKomma.length * 8; k += 1) {
        ganz[nachKomma[k % nachKomma.length].i] += 1;
        rest -= 1;
      }
      let x = 0;
      ids.forEach((id, i) => {
        pultPlaetze[id] = { ...pultPlaetze[id], x, b: ganz[i] };
        x += ganz[i];
      });
    }
  }

  // ── Mixer und Master bekommen ihren festen Anteil ──
  if (reihen === 1 && faktor > 1 && decks.length >= 1) {
    // Zweimal acht Bahnen in der Mitte, nicht einmal zwoelf.
    //
    // Die Decks geben dafuer je vier Bahnen ab: 20 statt 24, 528 statt 634 px.
    const mixerB = Math.max(1, Math.round(feineBahnen * MIXER_ANTEIL));
    const masterB = Math.max(1, Math.round(feineBahnen * MASTER_ANTEIL));
    const jeDeck = Math.floor((feineBahnen - mixerB - masterB) / decks.length);
    const jeDeckPx = breite > 0 ? breite * jeDeck / feineBahnen : Infinity;

    if (jeDeck >= 1 && jeDeckPx >= MINDESTBREITE.deck) {
      let x = 0;
      const folge = folgeMitMixer(decks);
      folge.forEach((id, i) => {
        // Die letzte Kachel nimmt den Rundungsrest, damit die Zeile
        // exakt aufgeht und rechts keine Bahn liegen bleibt.
        const b = i === folge.length - 1
          ? feineBahnen - x
          : (id === 'mixer' ? mixerB : (id === 'master' ? masterB : jeDeck));
        pultPlaetze[id] = { x, y: 0, b, h: 1 };
        x += b;
      });
    }
  }

  // Der Master steht aus `auslegen` allein in der zweiten Zeile.
  if (zweikanalMitte && breite > 0) {
    const bahnPx = breite / feineBahnen;
    const mixerMin = Math.max(Math.round(feineBahnen * MIXER_ANTEIL), Math.ceil(MINDESTBREITE.mixer / bahnPx));
    const jeDeck = Math.floor((feineBahnen - mixerMin) / 2);
    const mixerB = feineBahnen - 2 * jeDeck;
    pultPlaetze[decks[0]] = { x: 0, y: 0, b: jeDeck, h: 1 };
    pultPlaetze.mixer = { x: jeDeck, y: 0, b: mixerB, h: 1 };
    pultPlaetze[decks[1]] = { x: jeDeck + mixerB, y: 0, b: jeDeck, h: 1 };
  }

  // Genug Zeilen für das Pult schaffen. Die Tafeln darunter wandern
  // entsprechend mit — siehe die Schleife weiter unten.
  const bisherigePultZeilen = new Set(
    Object.entries(blatt.plaetze)
      .filter(([k]) => (k === 'mixer' || k === 'master' || k.startsWith('deck-'))
        && !blatt.aus[k] && !blatt.schwebt[k])
      .map(([, pz]) => pz.y),
  ).size;
  const zusatz = Math.max(0, reihen - Math.max(1, bisherigePultZeilen));
  for (let i = 0; i < zusatz; i += 1) {
    // Dieselbe Art wie Zeile 0, nicht hart `fest`.
    //
    // Zwei Wahrheiten über dieselbe Zeilenart darf es nicht geben; die erste Zeile ist
    // die Wahrheit, alle weiteren Pultzeilen folgen ihr.
    const kopf = blatt.zeilen[0];
    blatt.zeilen.splice(1, 0, {
      art: kopf?.art === 'fest' ? 'fest' : 'inhalt',
      wert: kopf?.wert ?? PULT_HOEHE,
    });
  }
  if (zusatz > 0) {
    for (const [k, pz] of Object.entries(blatt.plaetze)) {
      if (pz.y > 0) blatt.plaetze[k] = { ...pz, y: pz.y + zusatz };
    }
  }

  // Und jetzt die Pultkacheln eintragen — nach der Zeilenverschiebung,
  // damit sie nicht selbst mitverschoben werden.
  for (const [id, pz] of Object.entries(pultPlaetze)) {
    blatt.plaetze[id] = pz;
    delete blatt.aus[id];
  }

  // Die Tafeln liegen darunter und müssen mitwachsen.
  for (const id of Object.keys(blatt.plaetze)) {
    if (id === 'mixer' || id === 'master' || decks.includes(id)) continue;
    const p = blatt.plaetze[id];
    // `< reihen` und nicht `=== 0`: Das Pult kann mehrere Zeilen haben. Mit `p.y ===
    // 0` wären die Tafeln in Zeile 1 und 2 als Pultzeilen durchgerutscht und nicht
    // mitgewachsen.
    if (p.y < reihen) continue;
    // Gegen die alte Bahnenzahl rechnen, nicht gegen die neue.
    //
    // Jede Einheit zerfällt in mehrere Bahnen: Eine Tafel über die volle Breite (b = 4
    // von 4) wäre sonst danach vier von sechzig Bahnen — sieben Prozent statt hundert.
    const anteil = p.b / alteBahnen;
    p.b = Math.max(1, Math.min(feineBahnen, Math.round(anteil * feineBahnen)));
    p.x = Math.max(0, Math.min(feineBahnen - p.b,
      Math.round((p.x / alteBahnen) * feineBahnen)));
  }

  blattAnwenden();
  blattSchreiben();
  beiAenderung();
  if (decks.length > 2) {
    beiMeldung?.(reihen > 1
      ? `${decks.length} Decks in ${reihen} Reihen — mehr passen nebeneinander nicht`
      : `${decks.length} Decks — die Pultzeile ist neu verteilt`);
  }
}

/** Nur zum Messen: das Blatt, wie es gerade ist. */

export function blattStand() {
  return blatt ? JSON.parse(JSON.stringify(blatt)) : null;
}

function schreibe() {
  if (inSuchDarstellung) return;
  // Die Vollansicht ist ein Blick, kein Arbeitsmodus. Würde sie abgelegt, startete
  // HADES beim nächsten Mal herausgezoomt.
  if (vorVollansicht) return;
  // Ein Einzelfenster merkt sich nichts. Täte es das, überschriebe es das Layout des
  // Hauptfensters.
  if (EINZELFENSTER) return;
  if (!changingChannels) channelLayouts.clear();
  try {
    localStorage.setItem(SPEICHERSCHLUESSEL, JSON.stringify(layout));
  } catch {
    // siehe oben
  }
}

// ── Der Panel-Kopf ───────────────────────────────────────────────────────

/**
 * Baut den schmalen Kopf über einem Panel: Name links, Griffe rechts.
 *
 * Der Kopf ist bewusst leise — 20 px, kleine Versalien, gedämpfte Farbe. Er soll
 * das Panel benennen, nicht mit ihm konkurrieren.
 *
 * @param {{id: string, titel: string}} panel
 * @returns {HTMLElement}
 */
/**
 * Beschriftet den Löse-Griff nach seinem Zustand.
 *
 * Zwei Zustände, zwei Sätze — und beide sagen, was der Klick tut, nicht
 * was gerade ist. „Herauslösen" gegen „Zurücklegen": Ein Knopf, der
 * seinen Zustand beschreibt, lässt offen, was er bewirkt.
 */
function beschrifteLoesen(knopf, panel) {
  const schwebt = kachelSchwebt(panel.id);
  const was = schwebt ? 'zurück ins Raster legen' : 'herauslösen — schwebt über dem Pult';
  const satz = `${panel.titel ?? panel.id} ${was}`;
  knopf.setAttribute('aria-label', satz);
  knopf.title = satz;
  // Das Bild sagt, was der Klick tut: `frei` löst, `raster` legt zurück.
  griffSymbol(knopf, schwebt ? 'raster' : 'frei');
  knopf.setAttribute('aria-pressed', String(schwebt));
  knopf.disabled = layout.modus === LAYOUTMODUS.FREI;
}

/**
 * Setzt das Symbol eines Panelgriffs — nur, wenn es wechselt.
 *
 * @param {HTMLElement} knopf
 * @param {string} name Name aus `symbole.js`
 */
function griffSymbol(knopf, name) {
  if (knopf.dataset.griffSymbol === name) return;
  knopf.dataset.griffSymbol = name;
  knopf.replaceChildren(symbol(name, 16));
}

function kopfBauen(panel) {
  const kopf = document.createElement('div');
  kopf.className = 'panel-kopf';
  kopf.dataset.panelKopf = panel.id;

  const name = document.createElement('span');
  name.className = 'panel-name';
  name.textContent = panel.titel;
  kopf.append(name);

  const griffe = document.createElement('div');
  griffe.className = 'panel-griffe';

  // Breite der Kachel. Nur Tafeln, nur im Hauptfenster: Ein Einzelfenster
  // hat kein Raster, in dem eine Spannweite etwas bedeuten könnte, und ein
  // Deck ist keine Kachel, sondern eine Spalte des Pults.
  if (!EINZELFENSTER && panel.zone === 'tafel') {
    for (const [richtung, zeichen, wort] of [
      [-1, 'minus', 'schmaler'],
      [1, 'plus', 'breiter'],
    ]) {
      const knopf = document.createElement('button');
      knopf.type = 'button';
      knopf.className = 'panel-griff panel-griff-spann';
      knopf.dataset.panelSpann = String(richtung);
      griffSymbol(knopf, zeichen);
      knopf.setAttribute('aria-label', `${panel.titel} ${wort} machen`);
      knopf.title = `${panel.titel} ${wort} — wirkt, wenn die Tafeln nebeneinander liegen`;
      knopf.addEventListener('click', () => aendereSpann(panel.id, richtung));
      griffe.append(knopf);
    }
  }

  // Die 3D-Ansicht dieses Decks: ein eigenes Fenster mit dem Track als Landschaft und der Zeitachse darunter.
  // Auch im Einzelfenster eines Decks — anders als ⇱ und ⧉ lagert der Griff nichts aus, er öffnet eine andere
  // Ansicht.
  const deckKuerzel = /^deck-([a-p])$/.exec(panel.id)?.[1];
  if (deckKuerzel) griffe.append(welle3dGriff(deckKuerzel));

  // Im Einzelfenster gibt es nichts auszulagern — es ist schon ausgelagert.
  if (!EINZELFENSTER) {
  // Herausloesen.
  //
  // Ein eigener Griff neben dem Fenster-Griff, und die beiden sind nicht dasselbe:
  // `⧉` oeffnet ein Betriebssystem-Fenster auf dem zweiten Schirm, `⇱` laesst die
  // Kachel hier schweben, ueber dem Pult.
  const loesen = document.createElement('button');
  loesen.type = 'button';
  loesen.className = 'panel-griff panel-griff-loesen';
  loesen.dataset.panelLoesen = panel.id;
  loesen.addEventListener('click', () => {
    if (kachelSchwebt(panel.id)) kachelEinfuegen(panel.id);
    else kachelLoesen(panel.id);
    beschrifteLoesen(loesen, panel);
  });
  beschrifteLoesen(loesen, panel);
  griffe.append(loesen);

    const raus = document.createElement('button');
    raus.type = 'button';
    raus.className = 'panel-griff';
    raus.dataset.panelFenster = panel.id;
    raus.setAttribute('aria-label', `${panel.titel} in eigenem Fenster öffnen`);
    raus.title = `${panel.titel} in eigenem Fenster öffnen — für den zweiten Schirm`;
    griffSymbol(raus, 'export');
    raus.addEventListener('click', () => fensterOeffnen(panel));
    griffe.append(raus);
  }

  const aus = document.createElement('button');
  aus.type = 'button';
  aus.className = 'panel-griff';
  aus.dataset.panelAus = panel.id;
  // Sichtbar ist nur ein Symbol; die Ansage muss den Namen tragen,
  // sonst hört ein Screenreader sechsmal "Schliessen".
  if (EINZELFENSTER) {
    aus.setAttribute('aria-label', 'Dieses Fenster schliessen');
    aus.title = 'Dieses Fenster schliessen';
    aus.addEventListener('click', () => window.close());
  } else {
    aus.setAttribute('aria-label', `${panel.titel} ausblenden`);
    aus.title = `${panel.titel} ausblenden`;
    aus.addEventListener('click', () => {
      // Ein eigener Schritt im Verlauf.
      //
      // Hier und nicht in `setzeSichtbar` selbst: Die Funktion läuft auch in Schleifen
      // („alles an") und beim Aufräumen.
      verlaufMerken();
      setzeSichtbar(panel.id, false);
    });
  }
  griffSymbol(aus, 'x');
  griffe.append(aus);

  kopf.append(griffe);
  return kopf;
}

/**
 * Öffnet ein Panel in einem eigenen Fenster des Betriebssystems.
 *
 * Der Fenstername ist fest je Panel (`hades-mixer`). Das ist Absicht: Ein zweiter
 * Klick holt das vorhandene Fenster nach vorn, statt ein zweites zu öffnen.
 *
 * @param {{id: string, titel: string, fenster: {b: number, h: number}}} panel
 */
function fensterOeffnen(panel) {
  // Zuerst nachsehen, ob es dieses Fenster schon gibt. Auf den Fensternamen allein
  // ist kein Verlass: Mit einer `windowFeatures`-Zeichenkette öffnet Chrome beim
  // zweiten Klick ein zweites Fenster, statt das gleichnamige nach vorn zu holen.
  const vorhanden = offeneFenster.get(panel.id);
  if (vorhanden && !vorhanden.closed) {
    vorhanden.focus();
    return;
  }

  const ziel = new URL(window.location.href);
  ziel.search = `?panel=${encodeURIComponent(panel.id)}`;
  ziel.hash = '';

  const { b, h } = panel.fenster;
  const neu = window.open(
    ziel.toString(),
    `hades-${panel.id}`,
    `popup=yes,width=${b},height=${h}`,
  );
  if (neu) {
    offeneFenster.set(panel.id, neu);
    neu.focus();
  } else {
    // Ein blockiertes Fenster ist kein stiller Fall.
    const warnung = document.getElementById('warnung');
    if (warnung) {
      warnung.textContent =
        `Das Fenster für „${panel.titel}" wurde vom Browser blockiert. ` +
        'Im eigenen HADES-Fenster tritt das nicht auf.';
      warnung.hidden = false;
    }
  }
}

// ── Anwenden ─────────────────────────────────────────────────────────────

/**
 * Setzt die Spalten des Pults aus den sichtbaren Panels zusammen.
 *
 * Sind alle drei da, wird die Regel aus dem CSS gar nicht angefasst: Dort
 * hängen die Breiten an `--pult-a` / `--pult-m` / `--pult-b`, und genau die
 * verschieben die Splitter. Eine Inline-Regel würde sie tot legen.
 */
function pultRastern() {
  const pult = document.querySelector('.pult');
  if (!(pult instanceof HTMLElement)) return;

  // Gelesen wird die DOM-Reihenfolge, nicht eine Liste von Namen.
  const kinder = [...pult.children].filter((el) => el instanceof HTMLElement);

  /** @param {HTMLElement} el */
  const istSichtbar = (el) => {
    const id = el.dataset.panel;
    // Der Splitter trägt kein `data-panel` — über ihn entscheidet unten die
    // Nachbarschaft, nicht das Layout.
    if (!id) return null;
    return !!layout.sichtbar[id];
  };

  // Erst die Panels durchgehen und merken, welche wirklich stehen.
  const folge = kinder.map((el) => ({
    el,
    id: el.dataset.panel || null,
    splitter: el.classList.contains('splitter'),
    sichtbar: istSichtbar(el),
  }));

  // Ein Splitter lebt nur, wenn links und rechts von ihm ein sichtbares
  // Panel steht. Sonst hätte er nichts zu teilen und bliebe als toter
  // Strich in der Tabulatorreihenfolge stehen.
  for (const [i, teil] of folge.entries()) {
    if (!teil.splitter) continue;
    const links = folge.slice(0, i).reverse().find((t) => !t.splitter);
    const rechts = folge.slice(i + 1).find((t) => !t.splitter);
    teil.sichtbar = !!(links?.sichtbar && rechts?.sichtbar);
    teil.el.classList.toggle('panel-aus', !teil.sichtbar);
    teil.el.tabIndex = teil.sichtbar ? 0 : -1;
  }

  const decks = folge.filter((t) => t.id?.startsWith('deck-') && t.sichtbar);
  const mixerDa = folge.some((t) => t.id === 'mixer' && t.sichtbar);
  const masterDa = folge.some((t) => t.id === 'master' && t.sichtbar);

  // Der klassische Fall bleibt unangetastet: genau zwei Decks und der Mixer, alle
  // sichtbar. Dann regiert das CSS mit `--pult-a/-m/-b`, und genau daran ziehen die
  // Splitter.
  const klassisch =
    deckKuerzel.length === 2 &&
    decks.length === 2 &&
    mixerDa &&
    masterDa &&
    folge.every((t) => t.splitter || t.sichtbar);
  if (klassisch) {
    pult.style.removeProperty('grid-template-columns');
    return;
  }

  const spalten = [];
  for (const teil of folge) {
    if (!teil.sichtbar) continue;
    if (teil.splitter) {
      spalten.push('1px');
    } else if (teil.id === 'mixer' || teil.id === 'master') {
      // Der Mixer bleibt nur schmal, solange ein Deck daneben steht — dann ist „schmal"
      // eine Aussage über ein Verhältnis.
      spalten.push(decks.length > 0 ? 'minmax(230px, 0.5fr)' : '1fr');
    } else {
      spalten.push('1fr');
    }
  }
  // Alles aus: dann bleibt das Pult leer, aber die Regel muss gültig sein.
  pult.style.gridTemplateColumns = spalten.length ? spalten.join(' ') : 'none';
}

/**
 * Sagt dem Panel-System, welche Kanäle die Engine gerade führt.
 *
 * Wird von `index.js` gerufen, sobald sich die Länge von `status.decks[]`
 * ändert — aus dem Bericht, nicht aus einer Vermutung. Neue Decks
 * bekommen ihren Kopf, verschwundene ihren Eintrag aus dem Layout.
 *
 * @param {string[]} kuerzel
 */
export function setzeDecks(kuerzel) {
  const neu = [...kuerzel];
  if (neu.join() === deckKuerzel.join()) return;

  const layoutKey = (decks) => `${layout.pultVorlage}:${decks.join()}`;
  const rememberChannels = gestartet && blatt && !vorVollansicht && !inSuchDarstellung && !EINZELFENSTER;
  if (!rememberChannels) channelLayouts.clear();
  const restored = rememberChannels ? channelLayouts.get(layoutKey(neu)) : null;
  // Beim Start kann das Blatt bereits sechzehn Decks kennen, während der
  // erste Bericht noch zwei nennt. Das ist kein Zweikanalstand zum Merken.
  if (rememberChannels && Object.keys(blatt.plaetze)
    .filter((id) => id.startsWith('deck-')).every((id) => deckKuerzel.includes(id.slice(5)))) {
    channelLayouts.set(layoutKey(deckKuerzel), JSON.parse(JSON.stringify({
      blatt, sichtbar: Object.fromEntries(Object.entries(layout.sichtbar).filter(([id]) => id.startsWith('deck-'))),
    })));
  }

  changingChannels = true;
  try {
    const vorher = new Set(deckKuerzel);
    deckKuerzel = neu;

    // Weggefallene Decks aus dem Layout nehmen. Bliebe ihr Eintrag stehen,
    // erbte ein späterer Kanal mit demselben Kürzel die alte Sichtbarkeit —
    // und wäre unsichtbar, ohne dass jemand ihn ausgeblendet hätte.
    for (const alt of vorher) {
      if (neu.includes(alt)) continue;
      delete layout.sichtbar[`deck-${alt}`];
      elemente.delete(`deck-${alt}`);
      // Ein Platz, den die freie Anordnung vergeben hat, geht mit dem Deck. Bliebe er,
      // faende das Deck bei der Rueckkehr die Lage einer anderen Kanalzahl vor.
      if (layout.frei[`deck-${alt}`]?.auto) delete layout.frei[`deck-${alt}`];
      // Und seinen Platz im Blatt.
      //
      //     Erwartung: nach dem Zurueckschalten auf 2 Kanaele hat das Pult genau drei
      //     Kacheln.
      if (blatt) {
        delete blatt.plaetze[`deck-${alt}`];
        delete blatt.aus[`deck-${alt}`];
        delete blatt.frei[`deck-${alt}`];
        delete blatt.schwebt[`deck-${alt}`];
      }
    }

    // Neue Decks in den Sichtbarkeits-Zustand aufnehmen.
    for (const panel of panelListe()) {
      if (!panel.id.startsWith('deck-')) continue;
      if (layout.sichtbar[panel.id] === undefined) layout.sichtbar[panel.id] = true;
    }

    // Vor dem Start nur merken. `starte()` richtet gleich alles ein — geschähe es hier
    // auch, hätte jedes Deck zwei Köpfe und die Kopfleiste zwei Panel-Menüs.
    if (!gestartet) return;

    for (const panel of panelListe()) {
      if (panel.id.startsWith('deck-')) richteEin(panel);
    }
    // Die Pultzeile neu verteilen: Ein neu dazugekommenes Deck hat im Blatt keinen
    // Platz, und ohne Platz greift das Auto-Placement von CSS Grid.
    if (restored) {
      blatt = JSON.parse(JSON.stringify(restored.blatt));
      Object.assign(layout.sichtbar, restored.sichtbar);
    } else {
      ordneDecks();
    }
    // Im freien Modus legt die Anordnung ihre eigenen Plaetze fuer die neue Kanalzahl
    // neu — in einer Rechnung, damit alte und neue Plaetze nicht aus zweien stammen.
    // Wunschlagen bleiben stehen.
    if (layout.modus === LAYOUTMODUS.FREI && !EINZELFENSTER) freieStartanordnung();
    // Das Menü muss neu gebaut werden — es hat jetzt andere Zeilen.
    menueNeuBauen();
    schreibe();
    anwenden();
    // Und das Blatt eintragen — auch wenn `ordneDecks` nichts geändert hat.
    //
    // `anwenden()` rührt das Blatt nicht an (der Kommentar bei `setzeSichtbar` sagt
    // es), und `ordneDecks` trägt es nur ein, wenn es wirklich neu geordnet hat.
    blattAnwenden();
    blattSchreiben();
  } finally {
    changingChannels = false;
  }
}

/**
 * Trägt den Layout-Zustand in die Oberfläche ein.
 *
 * Sichtbarkeit läuft über die Klasse `panel-aus`, nicht über das
 * `hidden`-Attribut: `[hidden]` ist nur `display: none` mit der schwächsten
 * Spezifität, und jede eigene Klassenregel schlägt es.
 */
/**
 * Nötig, weil im Nebeneinander kein Knopf mehr `aria-selected` trägt: Dort ist
 * das Band eine Schalterleiste, und ein `role="button"` mit `aria-selected` wäre
 * ungültige ARIA.
 */
let letzterReiter = '';

/**
 * Die gewählte Tafel — aus dem Band, sonst aus dem Merker.
 *
 * Zuerst das Band: Beim Start hat `zeigeReiter` es bereits gesetzt, und
 * dann ist es die Wahrheit. Erst wenn dort nichts steht (Nebeneinander hat
 * `aria-selected` abgeräumt), zählt der Merker.
 *
 * @returns {string} Panel-Id ohne `tafel-`, oder '' wenn es kein Band gibt.
 */
function reiterWahl() {
  const knopf = document.querySelector('.reiter-knopf[aria-selected="true"]');
  const id = knopf?.getAttribute('aria-controls')?.replace(/^tafel-/, '');
  return id || letzterReiter;
}

// Suchsicht ist eine lokale Darstellung, kein zweites dauerhaftes Layout.
const voruebergehendePanels = new Map();
let inSuchDarstellung = false;
function mitSuchDarstellung(fn) {
  const dauerhaftesLayout = layout, dauerhaftesBlatt = blatt;
  layout = { ...layout, sichtbar:{...layout.sichtbar}, frei:JSON.parse(JSON.stringify(layout.frei)) };
  blatt = blatt ? JSON.parse(JSON.stringify(blatt)) : null;
  for (const id of voruebergehendePanels.keys()) if (id in layout.sichtbar) layout.sichtbar[id] = true;
  inSuchDarstellung = true;
  try { return fn(); }
  finally { layout = dauerhaftesLayout; blatt = dauerhaftesBlatt; inSuchDarstellung = false; }
}

/** Eine spätere ausdrückliche Sichtwahl übernimmt nur ihren betroffenen Suchbesitz. */
export function uebernimmVoruebergehendeSicht(id) {
  if (voruebergehendePanels.has(id)) setzeSichtbar(id, true);
}

/** Öffnet über das Panelmodell. Rücknahme betrifft nur diesen unveränderten Suchbesitz. */
export function zeigeVoruebergehend(id) {
  if (!(id in layout.sichtbar) || layout.sichtbar[id]) return () => {};
  const token = {};
  const besitz = voruebergehendePanels.get(id) ?? new Set();
  besitz.add(token);
  voruebergehendePanels.set(id, besitz);
  anwenden();
  blattAnwenden();
  return () => {
    const jetzt = voruebergehendePanels.get(id);
    if (!jetzt?.has(token)) return;
    jetzt.delete(token);
    if (jetzt.size === 0) voruebergehendePanels.delete(id);
    anwenden();
    blattAnwenden();
  };
}

export function anwenden() {
  if (voruebergehendePanels.size && !inSuchDarstellung) return mitSuchDarstellung(anwenden);
  const frei = layout.modus === LAYOUTMODUS.FREI;
  const nebeneinander = layout.tafelmodus === TAFELMODUS.NEBENEINANDER;
  document.body.dataset.layoutmodus = layout.modus;

  // Jetzt lesen, nicht später.
  const gewaehlteTafel = reiterWahl();
  if (gewaehlteTafel) letzterReiter = gewaehlteTafel;

  if (frei && panelListe().some((p) => elemente.has(p.id) && !layout.frei[p.id])) freieStartanordnung();

  for (const panel of panelListe()) {
    const el = elemente.get(panel.id);
    if (!el) continue;

    // Im freien Modus liegt jedes Panel an eigenen Koordinaten. Im Raster
    // werden sie wieder weggenommen - stehen bliebe sonst eine feste
    // Breite mitten im Raster, und das sieht aus wie ein Fehler.
    if (frei) {
      // Ein Panel ohne Koordinaten gibt es normalerweise nicht - aber ein neu
      // dazugekommener Kanal hat noch keine. Dann rechnet dieselbe Anordnung wie beim
      // Umschalten, nicht ein zweiter Satz Notwerte daneben.
      wendeFreiAn(panel, el);
      const kopf = el.querySelector(':scope > .panel-kopf');
      if (kopf instanceof HTMLElement) machZiehbar(panel, kopf);
    } else {
      loeseFrei(el);

    // Im Blatt ist der Kopf ebenfalls ein Ziehgriff - nur bewegt er die
    // Kachel von Rasterplatz zu Rasterplatz statt an freie Koordinaten.
    // `machKachelZiehbar` haengt sich nur einmal je Kopf ein und prueft
    // bei jedem Zug selbst, ob das Blatt gerade gilt.
    const blattKopf = el.querySelector(':scope > .panel-kopf');
    if (blattKopf instanceof HTMLElement) {
      machKachelZiehbar(panel.id, blattKopf);
      // Und er muss erreichbar sein. Ohne `tabIndex` kommt der Tabulator
      // nie hin, und die Pfeiltasten, die `machKachelZiehbar` gerade
      // eingehängt hat, hört niemand.
      if (blattKopf.tabIndex !== 0) {
        blattKopf.tabIndex = 0;
        blattKopf.setAttribute('role', 'group');
        blattKopf.setAttribute(
          'aria-label',
          `${panel.titel}: mit den Pfeiltasten verschieben`,
        );
      }
    }
    }

    // Die Spannweite steht immer am Element, nicht nur im Nebeneinander:
    // Das CSS liest sie ohnehin nur dort, und ein Wert, der beim
    // Moduswechsel erst gesetzt werden müsste, wäre eine Gelegenheit, ihn
    // zu vergessen.
    if (panel.zone === 'tafel') {
      // Eine Kachel, die allein steht, füllt die Zeile.
      //
      // Sonst stünde die Bibliothek beim Start auf ihren sechs Zwölfteln und ließe die
      // rechte Schirmhälfte leer.
      const breite = tafelnSichtbar() <= 1
        ? SPANN_MAX
        : (layout.spann[panel.id] ?? panel.spann ?? SPANN_MAX);
      el.style.setProperty('--spann', String(breite));
    }

    if (panel.zone === 'tafel' && !nebeneinander) {
      // Im Reitermodus gehört die Sichtbarkeit dem Reiterband. Panels
      // mischt sich nicht ein — zwei Herren an einem Schalter wären ein
      // Fehler, den man erst im Betrieb sieht.
      el.classList.remove('panel-aus');
      // `layout.sichtbar` gilt auch hier — sonst steht eine ausgeblendete Tafel weiter
      // da, nur weil das Band sie noch als gewählt führt.
      if (gewaehlteTafel) {
        el.hidden = gewaehlteTafel !== panel.id || !layout.sichtbar[panel.id];
      }
      continue;
    }

    const zeigen = layout.sichtbar[panel.id];
    el.classList.toggle('panel-aus', !zeigen);
    if (panel.zone === 'tafel') {
      // Nur noch der Nebeneinander-Fall: Der Reitermodus ist oben schon
      // abgebogen. Hier setzt Panels `hidden` selbst, weil das Band es
      // sonst beim nächsten Klick wieder anfasst.
      el.hidden = !zeigen;
    }
  }

  pultRastern();

  document.body.dataset.tafelmodus = layout.tafelmodus;
  // Dasselbe an der Wurzel, für die zwei Regeln, die `html` selbst stylen (Höhe, Rollen,
  // Rollbalkenrand, `index.css`).
  const wurzel = document.documentElement;
  if (wurzel && wurzel.dataset.tafelmodus !== layout.tafelmodus) wurzel.dataset.tafelmodus = layout.tafelmodus;

  // Das Reiterband ergibt im Nebeneinander-Modus keinen Sinn mehr als
  // Auswahl — es wird zur Schalterleiste. Sichtbar bleibt es: Es ist der
  // schnellste Weg, eine Tafel zu holen.
  const band = document.querySelector('.reiter');
  if (band) band.setAttribute('role', nebeneinander ? 'group' : 'tablist');

  for (const knopf of document.querySelectorAll('.reiter-knopf')) {
    const tafelId = knopf.getAttribute('aria-controls');
    const panel = panelListe().find((p) => `tafel-${p.id}` === tafelId);
    if (!panel) continue;

    if (nebeneinander) {
      knopf.setAttribute('role', 'button');
      knopf.removeAttribute('aria-selected');
      knopf.setAttribute('aria-pressed', String(!!layout.sichtbar[panel.id]));
      // Kein Tablist mehr, also auch kein wanderndes tabindex: Jeder
      // Schalter ist einzeln erreichbar.
      knopf.tabIndex = 0;
    } else {
      knopf.setAttribute('role', 'tab');
      knopf.removeAttribute('aria-pressed');
      if (gewaehlteTafel) {
        knopf.setAttribute('aria-selected', String(gewaehlteTafel === panel.id));
      }
      // Das wandernde tabindex des Reiterbands wiederherstellen — aus dem
      // Zustand, den `zeigeReiter` hinterlassen hat. So braucht dieses
      // Modul die Funktion nicht zu kennen.
      knopf.tabIndex = knopf.getAttribute('aria-selected') === 'true' ? 0 : -1;
    }

    // Der Fussreiter „Einstellungen“ nur bei sichtbarer Tafel. Die Tafel ist nur eine Tür mit
    // einem Knopf.
    if (panel.id === 'einstellungen') {
      const verbergen = !layout.sichtbar.einstellungen && knopf.getAttribute('aria-selected') !== 'true';
      if (knopf.hidden !== verbergen) knopf.hidden = verbergen;
    }
  }

  if (typeof leisteMelden === 'function') leisteMelden();
  menueSpiegeln();

  // Kachel-Packing: erst die Beobachtung stellen, dann einmal messen.
  //
  // Das Messen kommt nach allem anderen und nach einem Bild.

  beiAenderung();
}

// ── Öffentliche Schalter ─────────────────────────────────────────────────

/**
 * Blendet ein Panel ein oder aus.
 * @param {string} id
 * @param {boolean} zeigen
 */
export function setzeSichtbar(id, zeigen) {
  if (!(id in layout.sichtbar)) return;
  voruebergehendePanels.delete(id);
  layout.sichtbar[id] = !!zeigen;

  // Eine Tafel einzublenden, während das Reiterband regiert, kann nichts
  // bewirken — der Reiter würde sie im nächsten Zug wieder zuklappen.
  // Statt das stillschweigend zu schlucken, wechselt das Pult in den
  // Modus, in dem der Wunsch erfüllbar ist.
  const panel = panelListe().find((p) => p.id === id);
  const imReiter = panel?.zone === 'tafel' && layout.tafelmodus === TAFELMODUS.REITER;
  if (imReiter && zeigen) {
    const schonOffen = document.querySelector('.reiter-knopf[aria-selected="true"]');
    const gehoertDazu = schonOffen?.getAttribute('aria-controls') === `tafel-${id}`;
    if (!gehoertDazu) layout.tafelmodus = TAFELMODUS.NEBENEINANDER;
  }

  // Gibt es keine nächste, bleibt die Wahl, wo sie ist — dann ist `sichtbar` das
  // einzige, was sich ändert, und der Reitermodus zeigt weiter genau eine Tafel.
  let nachfolger = null;
  if (imReiter && !zeigen) {
    const gewaehlt = document.querySelector('.reiter-knopf[aria-selected="true"]');
    if (gewaehlt?.getAttribute('aria-controls') === `tafel-${id}`) {
      nachfolger = panelListe().find(
        (p) => p.zone === 'tafel' && p.id !== id && layout.sichtbar[p.id],
      ) ?? null;
      // Keine andere Tafel übrig: Dann bleibt diese sichtbar — eine leere
      // Fläche unter dem Pult wäre kein Zustand, den jemand gewollt hat.
      if (!nachfolger) layout.sichtbar[id] = true;
    }
  }

  schreibe();
  anwenden();
  // Und das Blatt: `anwenden()` allein rührt es nicht an. Ohne diese
  // Zeile bliebe ein frisch eingeschaltetes Panel ohne Blattplatz und
  // fiele dem CSS-Auto-Placement zu.
  blattAnwenden();
  blattSchreiben();

  // Erst nach `anwenden()`: Der Klick geht durch `zeigeReiter` in `index.js`, und
  // das liest den eben gesetzten Zustand.
  if (nachfolger) {
    document
      .querySelector(`.reiter-knopf[aria-controls="tafel-${nachfolger.id}"]`)
      ?.click();
  }
}

/**
 * Kleinstmasse eines frei liegenden Panels.
 *
 * Ein Panel unter 160 x 80 px zeigt nichts mehr und laesst sich kaum noch
 * greifen. Die Zahlen sind die Untergrenze, ab der der Kopf mit seinen
 * beiden Griffen (je 24 px, WCAG 2.5.8) noch hineinpasst.
 */
const FREI_MIN_B = 160;
const FREI_MIN_H = 80;

/**
 * Wie viel von einem Panel mindestens im Fenster bleiben muss.
 *
 * Sonst schiebt man es einmal zu weit und kommt nie wieder heran — es gibt
 * keine Taskleiste, die es zurueckholt. `Vorgabe` im Menue holt zwar alles
 * zurueck, aber das wirft auch alles andere weg.
 */
const FREI_RAND = 48;

/**
 * Legt die Startanordnung des freien Modus fest.
 *
 * Nicht aus den Rasterpositionen: Die sind nur im Raster gute Positionen.
 */
/**
 * Legt die Panels im freien Modus aus.
 *
 * Warum der Schalter einmal nötig schien, gemessen:
 *
 * Die Zeile `if (layout.frei[panel.id]) continue` überspringt jedes
 * Panel, das schon Koordinaten hat — und das ist im Normalfall richtig:
 * Wer ein Fenster von Hand hingeschoben hat, will es dort wiederfinden.
 *
 * @param {{ bedarf?: number }} [opt] `bedarf`: die gemessene Inhaltshöhe der
 *   Pultkacheln.
 */
function freieStartanordnung({ bedarf = 0 } = {}) {
  // Jeder Platz, den diese Rechnung vergibt, traegt die Marke `auto`. Nur solche
  // Plaetze rechnet sie neu.
  const B = Math.max(640, window.innerWidth);
  const H = Math.max(480, window.innerHeight);
  const rand = 12;
  // `obenFrei()` misst, was wirklich klebt und sichtbar ist - im Einzelfenster gibt
  // es kein Reiterband, und ein weggeblendetes soll keinen Platz beanspruchen.
  const kopf = obenFrei() || 52;

  const liste = panelListe();
  const pult = liste.filter((p) => p.zone === 'pult');
  const tafeln = liste.filter((p) => p.zone !== 'pult');

  // ── Obere Haelfte: die Pult-Panels nebeneinander ───────────────────
  //
  // Nicht gekachelt wie die Tafeln darunter: Das ergaebe mehr Ueberlappungen.
  const MIND_H = 180;
  const proReihe = Math.max(1, Math.min(
    pult.length,
    Math.floor((B - rand) / (MINDESTBREITE.deck + rand)),
  ));
  const pultReihen = Math.max(1, Math.ceil(pult.length / proReihe));

  const halbe = Math.round((H - kopf) * 0.5) - rand;
  const gebraucht = pultReihen * (MIND_H + rand);
  const hoechstens = Math.round((H - kopf) * 0.8);
  const pultBlockH = Math.min(hoechstens, Math.max(halbe, gebraucht));

  // Die Obergrenze gewinnt gegen die Untergrenze.
  //
  // `MIND_H` ist gross genug, um ein Deck ohne Kanalzug zu fassen (520).
  const pultH0 = Math.min(
    hoechstens,
    Math.max(
      MIND_H,
      Math.floor((pultBlockH - rand * (pultReihen - 1)) / pultReihen),
    ),
  );
  // `pultH0` ist die Rechnung aus festen Zahlen; sie ist die Untergrenze. Darueber
  // wird nur so viel genommen, dass unter dem Pult der Kopf einer Tafel im Bild
  // bleibt (FREI_RAND, dasselbe Mass, das `klemmeFrei` jeder Kachel im Fenster
  // laesst), wenn eine Tafel zu sehen ist.
  const tafelReserve = tafeln.some((p) => layout.sichtbar[p.id]) ? FREI_RAND : 0;
  const pultMax = Math.floor((H - kopf - rand - tafelReserve - rand * pultReihen) / pultReihen);
  // `pultMax` ist zugleich die Obergrenze fuer `pultH0`: Bei 1366 x 768 und sechzehn
  // Decks stehen vier Kacheln je Reihe, also fuenf Reihen zu 180 px — 960 px in
  // einem Fenster von 716. Lieber niedrigere Kacheln, die alle greifbar sind; nie
  // unter FREI_MIN_H.
  const pultH = Math.max(FREI_MIN_H, Math.min(Math.max(pultH0, bedarf), pultMax));
  const pultB = Math.floor((B - rand * (proReihe + 1)) / proReihe);

  /**
   * Liegt dieser Kasten auf einem Panel, das schon einen Platz hat?
   *
   * Der freie Modus hat keine strukturelle Sicherung — `klemmeFrei()` prüft nur die
   * Fensterkanten, nie die Nachbarn. Solange alle Plätze aus einer Rechnung kommen,
   * macht das nichts: Die Rechnung legt sie nebeneinander.
   */
  const belegt = Object.entries(layout.frei)
    .filter(([id, a]) => !a.auto && layout.sichtbar[id] && elemente.has(id))
    .map(([, a]) => a);
  const ueberlappt = (k) => belegt.some((a) => a.x < k.x + k.b - 4 && k.x < a.x + a.b - 4
    && a.y < k.y + k.h - 4 && k.y < a.y + a.h - 4);
  const bedeckt = (k) => belegt.reduce((summe, a) => summe
    + Math.max(0, Math.min(a.x + a.b, k.x + k.b) - Math.max(a.x, k.x))
    * Math.max(0, Math.min(a.y + a.h, k.y + k.h) - Math.max(a.y, k.y)), 0);
  /** Legt eine Kachel auf ihren Platz im Raster `plaetze` — nie eine Wunschlage. */
  const legen = (panel, plaetze, i) => {
    const bisher = layout.frei[panel.id];
    if (bisher && !bisher.auto) return;
    let k = plaetze[i];
    // Kein freier Platz mehr (eine Wunschlage liegt quer ueber mehreren):
    // dann der, der am wenigsten bedeckt — nie deckungsgleich mit einem
    // Platz, den diese Rechnung schon vergeben hat.
    if (layout.sichtbar[panel.id] && ueberlappt(k)) {
      k = plaetze.find((p) => !ueberlappt(p))
        ?? plaetze.reduce((best, p) => (bedeckt(p) < bedeckt(best) ? p : best), k);
    }
    layout.frei[panel.id] = { ...k, auto: true };
    if (layout.sichtbar[panel.id]) belegt.push(k);
  };
  const pultPlaetze = [];
  for (let i = 0; i < Math.max(pult.length, proReihe * pultReihen); i += 1) {
    pultPlaetze.push({
      x: rand + (i % proReihe) * (pultB + rand),
      y: kopf + rand + Math.floor(i / proReihe) * (pultH + rand),
      b: pultB,
      h: pultH,
    });
  }
  for (const [i, panel] of pult.entries()) legen(panel, pultPlaetze, i);

  // ── Untere Haelfte: die Tafeln, GEKACHELT statt gestapelt ──────────
  const pultBlock = pultReihen * (pultH + rand);
  const platzH = H - (kopf + rand + pultBlock) - rand;
  // Die Spaltenzahl muss auch nach unten passen, nicht nur zur Seite.
  const reihenPassen = Math.max(1, Math.floor((platzH + rand) / (180 + rand)));
  const spaltenBreite = Math.max(1, Math.floor(B / 420));
  // Gezaehlt werden die sichtbaren Tafeln, und sie bekommen die ersten Plaetze.
  // Unsichtbare liegen dahinter; werden sie spaeter eingeblendet, holt `klemmeFrei`
  // sie ins Bild.
  const tafelnSichtbar = tafeln.filter((p) => layout.sichtbar[p.id]);
  const tafelnFolge = [...tafelnSichtbar, ...tafeln.filter((p) => !layout.sichtbar[p.id])];
  const tafelZahl = Math.max(1, tafelnSichtbar.length);
  const spalten = Math.max(
    1,
    Math.min(
      tafeln.length,
      Math.max(spaltenBreite, Math.ceil(tafelZahl / reihenPassen)),
    ),
  );
  const reihen = Math.max(1, Math.ceil(tafelZahl / spalten));
  const tafelB = Math.floor((B - rand * (spalten + 1)) / spalten);
  // Weniger als 180 px Platz: dann so viel, wie da ist (mindestens FREI_MIN_H),
  // statt mit 180 px unter die Fensterkante zu ragen.
  const tafelPlatz = Math.floor((platzH - rand * (reihen - 1)) / reihen);
  const tafelH = tafelPlatz >= 180 ? tafelPlatz : Math.max(FREI_MIN_H, tafelPlatz);
  const startY = kopf + rand + pultBlock;

  // Auch die Tafeln mit der Marke `auto` legt diese Rechnung neu: Sie
  // haengen am Pultblock. Blieben sie stehen, laege nach dem Wechsel von
  // zwei auf sechzehn Kanaele die Bibliothek mitten in den Deckreihen.
  const tafelPlaetze = tafelnFolge.map((_, i) => ({
    x: rand + (i % spalten) * (tafelB + rand),
    y: startY + Math.floor(i / spalten) * (tafelH + rand),
    b: tafelB,
    h: tafelH,
  }));
  for (const [i, panel] of tafelnFolge.entries()) legen(panel, tafelPlaetze, i);
  if (!bedarf) freiNachmessenPlanen();
}

/**
 * Nicht schon in `freieStartanordnung`: Die Deckkarte waehlt ihre Gliederung nach
 * der Kachelbreite (`deck-gliederung.js`, ein ResizeObserver). Die neue Breite
 * kennt sie erst ein Bild nach dem Anwenden. Darum zwei Bilder warten.
 */
let freiNachmessenOffen = false;
function freiNachmessenPlanen() {
  if (freiNachmessenOffen || typeof requestAnimationFrame !== 'function') return;
  freiNachmessenOffen = true;
  requestAnimationFrame(() => requestAnimationFrame(() => {
    freiNachmessenOffen = false;
    if (layout.modus !== LAYOUTMODUS.FREI || istVollansicht() || EINZELFENSTER) return;
    let bedarf = 0;
    let jetzt = 0;
    for (const panel of panelListe()) {
      if (panel.zone !== 'pult' || !layout.sichtbar[panel.id]) continue;
      const k = layout.frei[panel.id];
      const el = elemente.get(panel.id);
      if (!k || !k.auto || !(el instanceof HTMLElement)) continue;
      jetzt = Math.max(jetzt, k.h);
      const alt = el.style.height;
      el.style.height = 'auto';
      bedarf = Math.max(bedarf, Math.ceil(el.getBoundingClientRect().height));
      el.style.height = alt;
    }
    if (bedarf <= jetzt + 1) return;
    freieStartanordnung({ bedarf });
    schreibe();
    anwenden();
  }));
}

/**
 * Setzt den Layout-Modus.
 *
 * @param {string} modus
 */
export function setzeModus(modus) {
  if (!Object.values(LAYOUTMODUS).includes(modus)) return;
  if (modus === layout.modus) return;
  if (modus === LAYOUTMODUS.FREI) {
    // `freieStartanordnung()` rechnet mit `obenFrei() || 52`, und `klemmeFrei()`
    // klemmt später gegen dieselbe Funktion.
    document.body.dataset.layoutmodus = modus;
    // Nur rechnen, wenn einer Kachel ein Platz fehlt: Wer vom Raster zurueckkommt,
    // findet die freien Lagen, die er verlassen hat — auch die von der Rechnung
    // gelegten.
    if (panelListe().some((p) => !layout.frei[p.id])) freieStartanordnung();
  }
  layout.modus = modus;
  schreibe();
  anwenden();
  // Zurueck im Raster traegt das Blatt die Kacheln wieder ein: Im freien Modus fasst
  // `blattAnwenden` sie nicht an, und ein Deck, das dort dazukam, haette sonst kein
  // `grid-area`.
  if (modus !== LAYOUTMODUS.FREI) blattAnwenden();
}

/**
 * Haelt ein Panel im Fenster und ueber den Kleinstmassen.
 *
 * @param {{x: number, y: number, b: number, h: number}} k
 */
/**
 * Wo endet der Bereich, den die klebenden Leisten für sich beanspruchen?
 *
 * Kopfleiste und Reiterband liegen `position: sticky` am oberen Rand.
 * Eine frei liegende Kachel davor verdeckt sie — und weil beide
 * Bedienelemente tragen (Themenwahl, Panelmenü, die sechs Reiter), ist
 * das kein Schönheitsfehler, sondern eine Sackgasse.
 *
 * @returns {number} Unterkante in Pixeln, 0 wenn nichts klebt.
 */
function obenFrei() {
  let unten = 0;
  for (const wahl of ['.topleiste', '.reiter']) {
    const e = document.querySelector(wahl);
    if (!(e instanceof HTMLElement)) continue;
    // Nur was wirklich klebt: Im Einzelfenster gibt es kein Reiterband,
    // und ein weggeblendetes soll keinen Platz beanspruchen.
    const s = getComputedStyle(e);
    if (s.position !== 'sticky') continue;
    // Und nur, was oben klebt.
    //
    // Ein Reiterband kann auch unten kleben (`bottom: 0`, `top: auto`).
    if (s.top === 'auto') continue;
    const r = e.getBoundingClientRect();
    if (r.height <= 2) continue;
    // Und nur, wenn sie gerade klebt.
    //
    // Ein `sticky`-Element, das noch nicht an seiner Klebekante angekommen ist, steht
    // im Fluss - bei einer langen Seite also weit unter dem Fenster.
    const klebt = parseFloat(s.top);
    if (Number.isFinite(klebt) && r.top > klebt + 2) continue;
    unten = Math.max(unten, r.bottom);
  }
  return Math.round(unten);
}

function klemmeFrei(k) {
  const b = Math.max(FREI_MIN_B, Math.round(k.b));
  const h = Math.max(FREI_MIN_H, Math.round(k.h));
  const maxX = Math.max(0, window.innerWidth - FREI_RAND);
  // Nach oben nur bis unter die klebenden Leisten: Dort liegen Kopfleiste
  // und Reiterband, und ein Panel davor macht sie unbedienbar.
  const minY = obenFrei();
  // Die Fensterkante gewinnt gegen die Obergrenze.
  //
  // Eine Kachel hinter einer Leiste ist unschoen; eine unterhalb des Fensters ist
  // weg - und auf `position: fixed` scrollt sie auch nicht ins Bild.
  const maxY = Math.max(0, window.innerHeight - FREI_RAND);
  return {
    x: Math.min(maxX, Math.max(FREI_RAND - b, Math.round(k.x))),
    y: Math.max(0, Math.min(maxY, Math.max(Math.min(minY, maxY), Math.round(k.y)))),
    b,
    h,
  };
}

/**
 * Zeigt eine schwebende Kachel des Blatts an ihrer Lage — geklemmt ans Fenster,
 * ohne den Wunsch in `blatt.frei` zu aendern.
 *
 * Drei Rufer: `blattAnwenden`, der Zug am Kopf (Maus und Pfeile) und der
 * `resize`-Hoerer.
 *
 * @param {HTMLElement} el
 * @param {{x: number, y: number, b: number, h: number} | undefined} roh
 */
function zeigeSchwebend(el, roh) {
  if (!roh) return false;
  const k = klemmeFrei(roh);
  el.style.position = 'fixed';
  el.style.left = `${k.x}px`;
  el.style.top = `${k.y}px`;
  el.style.width = `${k.b}px`;
  el.style.height = `${k.h}px`;
  el.style.zIndex = '40';
  return true;
}

/** Traegt die Koordinaten eines Panels ins DOM ein. */
function wendeFreiAn(panel, el) {
  const k = layout.frei[panel.id];
  if (!k) return;
  // Geklemmt wird die Anzeige, nicht der Wunsch.
  const g = klemmeFrei(k);
  el.style.left = `${g.x}px`;
  el.style.top = `${g.y}px`;
  el.style.width = `${g.b}px`;
  el.style.height = `${g.h}px`;
  // Der Inhalt scrollt IM Panel. Ein schwebendes Panel bekommt hier eine
  // feste Hoehe — passt der Inhalt nicht, laeuft er sonst heraus und
  // legt sich ueber die Nachbarn.
  el.style.overflow = 'auto';
  // Der Kopf ist im freien Modus ein Bedienelement: Er traegt die
  // Pfeiltasten (WCAG 2.1.1). Hier gesetzt und nicht in `machZiehbar`, weil
  // die dort nur einmal je Panel laeuft, der Modus aber hin und her geht.
  const kopf = el.querySelector(':scope > .panel-kopf');
  if (kopf instanceof HTMLElement && kopf.tabIndex !== 0) {
    kopf.tabIndex = 0;
    kopf.setAttribute('role', 'group');
    kopf.setAttribute('aria-label',
      `${panel.titel ?? panel.id} verschieben — Pfeiltasten, mit Umschalt fein, mit Alt die Grösse`);
  }
}

/**
 * Holt frei liegende Panels zurueck ins Bild, wenn das Fenster kleiner wird.
 *
 * Entprellt, weil `resize` waehrend des Ziehens am Fensterrand pro Bild
 * feuert und jeder Durchgang in den Speicher schreibt.
 *
 * Im Raster gibt es nur die schwebenden Kacheln des Blatts zu klemmen.
 */
let klemmZeitgeber = 0;
window.addEventListener('resize', () => {
  if (istVollansicht()) return;
  const imFreien = layout.modus === LAYOUTMODUS.FREI;
  if (!imFreien && !(blatt && Object.values(blatt.schwebt ?? {}).some(Boolean))) return;
  clearTimeout(klemmZeitgeber);
  klemmZeitgeber = setTimeout(() => {
    if (layout.modus !== LAYOUTMODUS.FREI) {
      // Raster: nur die schwebenden Kacheln, nur anzeigen.
      for (const [id, an] of Object.entries(blatt?.schwebt ?? {})) {
        const el = elemente.get(id);
        if (an && el instanceof HTMLElement && !blatt.aus?.[id]) zeigeSchwebend(el, blatt.frei[id]);
      }
      return;
    }
    // Nur anzeigen, nicht schreiben: Die Wunschlage bleibt, das Fenster bestimmt nur,
    // wo sie gerade zu sehen ist.
    for (const panel of panelListe()) {
      const el = elemente.get(panel.id);
      if (!el || !layout.frei[panel.id]) continue;
      wendeFreiAn(panel, el);
    }
  }, 120);
});

/** Nimmt die Koordinaten wieder weg — fuer die Rueckkehr ins Raster. */
function loeseFrei(el) {
  for (const eigenschaft of ['left', 'top', 'width', 'height', 'overflow']) {
    el.style.removeProperty(eigenschaft);
  }
  // Im Raster gibt es nichts zu verschieben. Bliebe der Tabstopp stehen,
  // waere er ein Halt, an dem die Pfeiltasten nichts tun - schlimmer als
  // keiner, weil er Bedienbarkeit verspricht.
  const kopf = el.querySelector(':scope > .panel-kopf');
  if (kopf instanceof HTMLElement) {
    kopf.removeAttribute('tabindex');
    kopf.removeAttribute('role');
  }
  // `dataset.ziehbar` bleibt absichtlich stehen. Es ist die Sperre gegen
  // doppelte Listener in `machZiehbar`; wer es hier loescht, haengt beim
  // naechsten Wechsel in den freien Modus alles ein zweites Mal an, und
  // jeder Tastendruck bewegt das Panel dann um zwei Schritte.
}

/**
 * Macht einen Kopf ziehbar und haengt einen Griff zum Skalieren an.
 *
 * Pointer Events mit `setPointerCapture` (UI-Regel): Ohne das reisst das
 * Ziehen ab, sobald der Zeiger das Panel verlaesst — und genau das tut er
 * beim Verschieben staendig.
 *
 * @param {{id: string}} panel
 * @param {HTMLElement} kopf
 */
const TASTE_SCHRITT = 16;

/** Feiner Schritt mit gedrueckter Umschalttaste - wie im Sequenzer-Raster. */
const TASTE_FEIN = 4;

/**
 * Macht eine Kachel im Blatt ziehbar.
 *
 * Der Unterschied zu `machZiehbar` darunter: Das hier bewegt eine Kachel von
 * Rasterplatz zu Rasterplatz, nicht an freie Pixelkoordinaten. Die Position bleibt
 * ein ganzzahliger Index — frei ziehen, rastend ablegen.
 */
function machKachelZiehbar(id, kopf) {
  if (kopf.dataset.blattZiehbar === 'ja') return;
  kopf.dataset.blattZiehbar = 'ja';

  kopf.addEventListener('keydown', (e) => {
    if (e.key !== 'Enter' || !(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey) return;
    if (e.target !== kopf) return;
    const knopf = kopf.querySelector('[data-panel-loesen]');
    if (!(knopf instanceof HTMLButtonElement) || knopf.disabled) return;
    e.preventDefault();
    knopf.click();
  });

  /** Gilt das Blatt gerade? Im freien Modus und im Einzelfenster nicht. */
  const imBlatt = () => Boolean(
    blatt
    && !EINZELFENSTER
    && layout.modus !== LAYOUTMODUS.FREI
    && layout.tafelmodus === TAFELMODUS.NEBENEINANDER
    && blatt.plaetze[id]
    && !blatt.aus[id]
    && !blatt.schwebt[id],
  );

  /**
   * Die Breite einer Bahn in Pixeln.
   *
   * Näherung über den Durchschnitt, nicht die einzelne Bahn: Die Bahnen
   * sind ungleich (40/10/10/40), und welche gerade unter dem Finger ist,
   * ändert sich während des Zuges. Für die Maus ist der Durchschnitt genau
   * genug — man zielt ohnehin auf eine Kachel, nicht auf einen Pixel —,
   * und für die Tastatur ist er exakt richtig: ein Druck, eine Bahn.
   */
  /**
   * In welcher Rasterzeile liegt ein Punkt?
   *
   * Nicht gerechnet, sondern gemessen: Die Zeilen sind ungleich hoch (872 px, 756
   * px, 42 px sind gemessene Werte), und ein Durchschnitt läge fast immer daneben.
   */
  /**
   * An welche Stelle einer Reihe käme die Kachel?
   *
   * Dieselbe Rechnung wie in `kachelEinsortieren` — bewusst doppelt und
   * bewusst hier: Die Vorschau braucht sie, um zu erkennen, ob sich
   * etwas ändern würde, bevor sie das Blatt neu rechnet. Ein Aufruf von
   * `kachelEinsortieren` bei jedem Mausschritt wäre der teure Weg zur
   * selben Antwort.
   */
  const einfuegestelle = (zeile, bahn, eigeneId) => {
    if (!blatt) return 0;
    const reihe = Object.keys(blatt.plaetze)
      .filter((k) => k !== eigeneId
        && !blatt.aus[k] && !blatt.schwebt[k]
        && blatt.plaetze[k].y === zeile)
      .sort((a, b) => blatt.plaetze[a].x - blatt.plaetze[b].x);
    for (let i = 0; i < reihe.length; i += 1) {
      const q = blatt.plaetze[reihe[i]];
      if (bahn < q.x + q.b / 2) return i;
    }
    return reihe.length;
  };

  const zeileBeiY = (y, haupt) => {
    // Die Zeilen kommen aus dem Raster, nicht aus den Kacheln darin.
    const rows = getComputedStyle(haupt).gridTemplateRows;
    const hoehen = rows.split(' ').map(parseFloat).filter((n) => Number.isFinite(n));
    if (!hoehen.length) return blatt?.plaetze[id]?.y ?? 0;

    const oben = haupt.getBoundingClientRect().top;
    // Die Fuge zwischen zwei Zeilen zählt zur oberen — sonst gäbe es
    // Punkte, die zu keiner Zeile gehören.
    const fuge = parseFloat(getComputedStyle(haupt).rowGap) || 0;

    let kante = oben;
    for (let i = 0; i < hoehen.length; i += 1) {
      const unten = kante + hoehen[i] + (i < hoehen.length - 1 ? fuge : 0);
      if (y < unten) return i;
      kante = unten;
    }
    // Unterhalb der letzten Zeile: dort hin, wo der Zeiger steht.
    return hoehen.length - 1;
  };

  const bahnBreite = () => {
    const haupt = document.querySelector('main');
    if (!(haupt instanceof HTMLElement) || !blatt) return 100;
    return Math.max(24, haupt.getBoundingClientRect().width / blatt.spalten.length);
  };

  /**
   * Nimmt die Kachel aus dem Raster — sie folgt jetzt dem Zeiger.
   *
   * Beim Ziehen wird die Kachel genommen wie das Fenster einer App, und alles andere
   * passt sich sofort an, ohne Verzögerung oder Platzhalter.
   *
   * Zeigen ist besser als ankündigen.
   */
  const nimmAuf = (el, mass = null) => {
    // Das Mass wird einmal beim Aufnehmen genommen und dann festgehalten.
    const r = mass ?? el.getBoundingClientRect();
    el.classList.add('blatt-genommen');
    el.style.width = `${Math.round(r.width)}px`;
    el.style.height = `${Math.round(r.height)}px`;
    el.style.left = `${Math.round(r.left)}px`;
    el.style.top = `${Math.round(r.top)}px`;
    return { l: r.left, o: r.top, width: r.width, height: r.height };
  };

  const legAb = (el) => {
    el.classList.remove('blatt-genommen');
    el.style.width = '';
    el.style.height = '';
    el.style.left = '';
    el.style.top = '';
    el.style.transform = '';
  };

  // Der Zustand eines laufenden Zuges. Er lebt hier und nicht im
  // Ziehgriff, weil `vorschau` und `ablegen` ihn beide brauchen.
  let zug = null;

  ziehe(kopf, {
    aktiv: imBlatt,
    // Nicht auf den Griffen: Dort wird geschlossen, ausgelagert oder die
    // Breite geändert.
    nicht: '.panel-griff',
    // Einheit Eins: Ein Zeigerpixel ist ein Schritt. Die Kachel soll dem Zeiger
    // folgen, nicht in Bahnen springen.
    einheit: 1,
    lies: () => (imBlatt() ? { dx: 0, dy: 0 } : null),
    // Die ZEIGERPOSITION mitnehmen. `alt`: Alt beim Ablegen loest die Kachel dort, wo
    // sie losgelassen wird.
    bewege: (p, dx, dy, e) => ({
      dx, dy, zx: e?.clientX, zy: e?.clientY, alt: Boolean(e?.altKey) && e?.type !== 'keydown',
    }),
    vorschau: (p, laeuft) => {
      const el = elemente.get(id);
      if (!(el instanceof HTMLElement) || !blatt) return;

      if (!laeuft) {
        // Zug vorbei oder mit Esc abgebrochen. Beides räumt auf; ob das
        // Blatt behalten wird, entscheidet `ablegen` — und das läuft bei
        // Esc gar nicht.
        if (zug) {
          if (!zug.abgelegt) { blatt = zug.blattVorher; blattAnwenden(); }
          legAb(el);
          document.body.classList.remove('blatt-zieht-gerade');
          zug = null;
        }
        return;
      }

      if (!zug) {
        // Erster Schritt: Kachel aus dem Raster nehmen. Der Rest des
        // Blattes merkt sich seinen Anfangszustand, damit Esc zurückkann.
        const auf = nimmAuf(el);
        zug = {
          ...auf,
          mass: { left: auf.l, top: auf.o, width: auf.width, height: auf.height },
          blattVorher: JSON.parse(JSON.stringify(blatt)),
          zuletzt: '',
          abgelegt: false,
          // Die Zielrechnung unten setzt die linke Kante auf die Bahn
          // unter dem Zeiger (`kachelHinlegen`: `x = round(zielBahn)`).
          // Ohne diesen Versatz springt die Kachel also so weit nach
          // rechts, wie man rechts von ihrer Kante angefasst hat.
          griffX: Number.isFinite(p.zx) ? (p.zx - (p.dx ?? 0)) - auf.l : null,
        };
        // Die anderen bekommen ihre Animation erst jetzt — sonst gleitet
        // beim Laden der Seite die halbe Oberfläche an ihren Platz.
        document.body.classList.add('blatt-zieht-gerade');
      }

      // Die Kachel hängt am Zeiger. `transform` statt `left/top`: Es
      // läuft auf dem Compositor und erzwingt kein Neu-Layout bei jedem
      // Bild — bei 22 Kacheln ist das der Unterschied zwischen flüssig
      // und ruckelnd.
      el.style.transform = `translate(${p.dx}px, ${p.dy}px)`;

      // Mit Alt ordnet sich nichts um: Die Kachel wird beim Loslassen schweben, ihr
      // Platz im Raster bleibt. Hat der Zug davor ohne Alt schon umgeordnet, geht das
      // Raster auf den Stand vom Zugbeginn zurueck — sichtbar, bevor man loslaesst.
      if (p.alt) {
        if (zug.zuletzt !== 'alt') {
          zug.zuletzt = 'alt';
          blatt = JSON.parse(JSON.stringify(zug.blattVorher));
          blattAnwenden();
          nimmAuf(el, zug.mass);
          el.style.transform = `translate(${p.dx}px, ${p.dy}px)`;
        }
        return;
      }

      // Und wo würde sie hingehören? Nicht die Kachelmitte fragen,
      // sondern den Zeiger: Er steht im Zwischenraum, in den eingefügt
      // werden soll.
      const haupt = document.querySelector('main');
      if (!(haupt instanceof HTMLElement)) return;
      const hr = haupt.getBoundingClientRect();

      // ── Das Ziel ist, wohin der Zeiger zeigt ────────────────────────
      //
      //     Die Kachelmitte ist etwas anderes als der Zeiger, und zwar um so mehr, je
      //     grösser die Kachel ist.
      const zx = Number.isFinite(p.zx) ? p.zx : zug.l + p.dx + el.offsetWidth / 2;
      const zy = Number.isFinite(p.zy) ? p.zy : zug.o + p.dy + 40;

      // Und der Zeiger allein reicht nicht — es zählt, wo man gepackt hat.
      //
      // `kachelHinlegen` setzt die linke Kante auf die übergebene Bahn.
      const versatz = Number.isFinite(zug.griffX) ? zug.griffX : 0;
      const bahn = ((zx - versatz - hr.left) / Math.max(1, hr.width)) * blatt.spalten.length;
      const zeile = zeileBeiY(zy, haupt);

      // Nur neu ordnen, wenn sich das Ziel geändert hat. Ohne diese
      // Bremse rechnet jeder Mausschritt das Blatt neu, und die
      // Nachbarn zittern.
      const marke = `${Math.round(bahn)}|${zeile}`;
      if (marke === zug.zuletzt) return;
      zug.zuletzt = marke;

      const versuch = kachelHinlegen(zug.blattVorher, id, zeile, bahn);
      if (blattPruefen(versuch).length) return;
      blatt = versuch;
      blattAnwenden();
      // Die gezogene Kachel wieder herausnehmen — `blattAnwenden` hat ihr
      // gerade eine Rasterposition gegeben, aber sie hängt am Zeiger.
      // Mit dem gemerkten Mass, nicht neu gemessen - sonst schrumpft die
      // Kachel auf die Breite ihres neuen Rasterplatzes.
      nimmAuf(el, zug.mass);
      el.style.transform = `translate(${p.dx}px, ${p.dy}px)`;
    },
    ablegen: (p) => {
      const el = elemente.get(id);

      // ── Ohne laufenden Zeigerzug: die Tastatur ──────────────────────
      //
      // `ziehen.js` behandelt einen Tastendruck als vollständigen Zug:
      //
      //     vorschau(neu, false);
      //     ablegen(neu);
      if (!zug) {
        if (!blatt || !p) return;
        const jetzt = blatt.plaetze[id];
        if (!jetzt) return;
        const dx = Math.sign(p.dx ?? 0);
        const dy = Math.sign(p.dy ?? 0);
        if (!dx && !dy) return;
        const versuch = kachelHinlegen(blatt, id, jetzt.y + dy, jetzt.x + dx);
        if (blattPruefen(versuch).length) return;
        if (JSON.stringify(versuch.plaetze) === JSON.stringify(blatt.plaetze)) return;
        verlaufMerken();
        blatt = versuch;
        blattAnwenden();
        blattSchreiben();
        beiAenderung();
        const np = blatt.plaetze[id];
        beiMeldung?.(`${id}: Bahn ${np.x + 1}, Zeile ${np.y + 1}`);
        return;
      }

      zug.abgelegt = true;
      if (el instanceof HTMLElement) legAb(el);
      document.body.classList.remove('blatt-zieht-gerade');

      // ── Alt beim Ablegen: lösen, wo sie liegt
      if (p?.alt && p.dx !== undefined && el instanceof HTMLElement && layout.modus !== LAYOUTMODUS.FREI) {
        const lage = {
          x: Math.round(zug.l + p.dx),
          y: Math.round(zug.o + p.dy),
          b: Math.round(zug.width),
          h: Math.round(zug.height),
        };
        blatt = JSON.parse(JSON.stringify(zug.blattVorher));
        zug = null;
        verlaufMerken();
        blatt.frei[id] = klemmeFrei(lage);
        blatt.schwebt[id] = true;
        anwenden();
        blattAnwenden();
        blattSchreiben();
        beiAenderung();
        beiMeldung?.(`${id} schwebt — der Platz im Raster bleibt frei`);
        return;
      }

      const gleich = JSON.stringify(blatt) === JSON.stringify(zug.blattVorher);
      zug = null;
      if (gleich) return;
      // Das Blatt steht schon richtig — der Zug hat live gewirkt. Hier
      // wird nur noch festgeschrieben.
      verlaufMerken();
      blattAnwenden();
      blattSchreiben();
      beiAenderung();
    },
    schritt: 16,
    fein: 4,
  });

  // ── Die schwebende Kachel verschieben
  //
  // `imBlatt` schliesst eine schwebende Kachel aus, und `machZiehbar` hängt nur im
  // freien Modus am Kopf.
  //
  // Derselbe Griff, ein zweiter Auftrag: Er gilt genau dann, wenn der erste nicht
  // gilt — die Kachel schwebt.
  const schwebtHier = () => Boolean(
    blatt
    && !EINZELFENSTER
    && layout.modus !== LAYOUTMODUS.FREI
    && layout.tafelmodus === TAFELMODUS.NEBENEINANDER
    && blatt.plaetze[id]
    && !blatt.aus[id]
    && blatt.schwebt[id]
    && blatt.frei[id],
  );
  const zeigeHier = (k) => {
    const el = elemente.get(id);
    if (el instanceof HTMLElement) zeigeSchwebend(el, k);
  };
  ziehe(kopf, {
    aktiv: schwebtHier,
    nicht: '.panel-griff',
    // Der Zug beginnt dort, wo die Kachel ZU sehen ist (geklemmt), wie im freien
    // Modus.
    lies: () => (schwebtHier() ? klemmeFrei(blatt.frei[id]) : null),
    bewege: (k, dx, dy) => ({ ...k, x: k.x + dx, y: k.y + dy }),
    vorschau: (k, laeuft, info) => {
      if (!schwebtHier()) return;
      zeigeHier(info?.abgebrochen ? blatt.frei[id] : k);
    },
    ablegen: (k, info) => {
      if (!schwebtHier() || info?.bewegt === false) return;
      const neu = klemmeFrei(k);
      const alt = blatt.frei[id];
      if (alt && alt.x === neu.x && alt.y === neu.y && alt.b === neu.b && alt.h === neu.h) {
        zeigeHier(alt);
        return;
      }
      verlaufMerken();
      blatt.frei[id] = neu;
      zeigeHier(neu);
      blattSchreiben();
      beiAenderung();
    },
    schritt: TASTE_SCHRITT,
    fein: TASTE_FEIN,
  });

  // Die Kanten: Breite und Hoehe in Bahnen, nicht in Pixeln.
  //
  // Im freien Modus gibt es dafuer eine Ecke unten rechts, die Pixel zieht.
  const el = elemente.get(id);
  if (el instanceof HTMLElement && !el.querySelector(':scope > .blatt-kante')) {
    for (const seite of ['rechts', 'unten']) {
      const feld = seite === 'rechts' ? 'b' : 'h';
      const kante = document.createElement('div');
      kante.className = `blatt-kante blatt-kante-${seite}`;
      kante.setAttribute('aria-hidden', 'true');
      el.append(kante);

      // Der Zustand vor dem Zug — diese Kachel und alle Nachbarn an der
      // Kante. Nach dem ersten Live-Schritt sind sie sonst weg, und ein
      // abgebrochener Zug (Esc) hätte nichts, wohin er zurückkann.
      let vorZug = null;

      ziehe(kante, {
        aktiv: imBlatt,
        // Einheit Eins: Ein Zeigerpixel ist ein Schritt. `ziehe()` rechnet in ganzen
        // Einheiten; ist die Einheit 380 px breit, gibt es zwischen zwei Werten nichts.
        einheit: 1,
        lies: () => (imBlatt() ? { weg: 0 } : null),
        bewege: (p, dx, dy) => ({ weg: p.weg + (seite === 'rechts' ? dx : dy) }),
        vorschau: (p, laeuft, info) => {
          if (!blatt) return;
          if (info?.abgebrochen) {
            if (vorZug) {
              blatt = vorZug.blatt;
              blattAnwenden();
            }
            vorZug = null;
            document.body.classList.remove('blatt-zieht-gerade');
            return;
          }
          // Live. Nicht „zeigen, was passieren würde" — es passiert.
          if (!vorZug) {
            vorZug = {
              blatt: JSON.parse(JSON.stringify(blatt)),
            };
            // Dieselbe Marke wie beim Kachelzug — sie sperrt die Textauswahl (siehe
            // `body.blatt-zieht-gerade` im CSS).
            if (laeuft) document.body.classList.add('blatt-zieht-gerade');
          }
          // Immer vom Ausgang rechnen: Nach einem Anschlag bleibt die Kante
          // dort, bis der Zeiger wieder im zulässigen Bereich steht. Das
          // bewahrt auch die freie Ausgangslage bei Esc und beim Tastaturzug.
          blatt = JSON.parse(JSON.stringify(vorZug.blatt));
          if (!kanteLive(id, seite, p.weg)) blattAnwenden();
        },
        ablegen: () => {
          document.body.classList.remove('blatt-zieht-gerade');
          if (!blatt || !vorZug) return;
          const gleich = JSON.stringify(blatt) === JSON.stringify(vorZug.blatt);
          if (gleich) { vorZug = null; return; }
          // Der Zug hat live schon gewirkt. Hier wird nur noch FESTGESCHRIEBEN.
          if (blattPruefen(blatt).length) {
            blatt = vorZug.blatt;
            blattAnwenden();
            beiMeldung?.(`${id}: passt so nicht — die Anordnung bleibt, wie sie war`);
            vorZug = null;
            return;
          }
          // `verlaufMerken` nach der Prüfung: Ein zurückgenommener Zug
          // soll keinen Schritt im Rückgängig-Verlauf kosten.
          const nachZug = blatt;
          blatt = vorZug.blatt;
          verlaufMerken();
          blatt = nachZug;
          blattSchreiben();
          beiAenderung();
          vorZug = null;
        },
        // Tastatur: ein Druck ist ein sichtbarer Schritt, kein Pixel.
        // Sonst müsste man 380-mal drücken, um eine Bahn zu queren.
        schritt: 16,
        fein: 4,
      });
    }
  }
}

function machZiehbar(panel, kopf) {
  if (kopf.dataset.ziehbar === 'ja') return;
  kopf.dataset.ziehbar = 'ja';

  // Der Tabstopp wird nicht hier gesetzt, sondern in `wendeFreiAn` - diese
  // Funktion laeuft nur einmal je Panel (siehe `dataset.ziehbar`), der
  // Modus wechselt aber beliebig oft.

  // Verschieben und Skalieren - Maus, Finger und Tastatur in einem Aufruf.
  //
  // Wer den einen anmeldet, hat den anderen schon.
  const imFreien = () => layout.modus === LAYOUTMODUS.FREI;
  // Der Zug beginnt dort, wo die Kachel ZU sehen ist. Wer zieht, legt damit eine
  // neue Wunschlage ohne die Marke `auto`.
  const lies = () => (layout.frei[panel.id] ? klemmeFrei(layout.frei[panel.id]) : null);
  const zeichne = (k) => {
    const el = elemente.get(panel.id);
    if (!el) return;
    layout.frei[panel.id] = klemmeFrei(k);
    wendeFreiAn(panel, el);
  };
  const sichern = (k) => {
    zeichne(k);
    // Erst beim Loslassen speichern: Waehrend des Ziehens waeren das
    // sechzig Schreibvorgaenge je Sekunde.
    schreibe();
    beiAenderung();
  };

  ziehe(kopf, {
    lies,
    // Alt macht aus dem Verschieben ein Groessern - dieselbe Zahl, andere
    // Felder. Das Ziehmodul hat dazu keine Meinung; es reicht das Ereignis
    // durch und laesst hier entscheiden.
    bewege: (k, dx, dy, e) => (e.altKey
      ? { ...k, b: k.b + dx, h: k.h + dy }
      : { ...k, x: k.x + dx, y: k.y + dy }),
    vorschau: zeichne,
    ablegen: sichern,
    aktiv: imFreien,
    // Nicht auf den Griffen: Dort wird geschlossen oder ausgelagert.
    nicht: '.panel-griff',
    schritt: TASTE_SCHRITT,
    fein: TASTE_FEIN,
  });

  // Der Griff zum Skalieren, unten rechts. Derselbe Mechanismus, andere Felder.
  const el = elemente.get(panel.id);
  if (!el || el.querySelector(':scope > .panel-ecke')) return;
  const ecke = document.createElement('div');
  ecke.className = 'panel-ecke';
  ecke.setAttribute('aria-hidden', 'true');
  ziehe(ecke, {
    lies,
    bewege: (k, dx, dy) => ({ ...k, b: k.b + dx, h: k.h + dy }),
    vorschau: zeichne,
    ablegen: sichern,
    aktiv: imFreien,
    schritt: TASTE_SCHRITT,
    fein: TASTE_FEIN,
  });
  el.append(ecke);
}

/** @param {string} modus */
export function setzeTafelmodus(modus) {
  if (!Object.values(TAFELMODUS).includes(modus)) return;
  layout.tafelmodus = modus;
  // Im Einzelmodus regiert das Reiterband — eine gemerkte Blattleiste bliebe dort
  // eine Behauptung ohne Wirkung.
  if (modus === TAFELMODUS.REITER) layout.leiste = LEISTE.REITER;
  schreibe();
  anwenden();
}

// ── Die Blattleiste
//
// Ein Chip je Kachel, die auf dem Blatt liegt, in der Reihenfolge, in der sie dort
// liegt; dahinter die Ablage für alles andere. Die Sichtbarkeit kommt allein aus
// dem Blatt (`plaetze` ohne `aus`): Was die Leiste zeigt, ist genau das, was
// `blattAnwenden` legt.

/** Wird von `kachelleiste.js` gesetzt: zeichnet die Leiste neu. */
let leistenZeichner = () => {};

/** @param {() => void} fn */
export function setzeLeistenZeichner(fn) {
  if (typeof fn === 'function') leistenZeichner = fn;
}

/** Ob die Blattleiste gerade gilt: gewählt und die Tafeln nebeneinander. */
export function leisteAktiv() {
  return layout.leiste === LEISTE.BLATT
    && layout.tafelmodus === TAFELMODUS.NEBENEINANDER
    && !EINZELFENSTER;
}

function leisteMelden() {
  const aktiv = leisteAktiv() ? LEISTE.BLATT : LEISTE.REITER;
  if (document.body && document.body.dataset.leiste !== aktiv) document.body.dataset.leiste = aktiv;
  try {
    leistenZeichner();
  } catch (e) {
    console.warn('Blattleiste nicht gezeichnet:', e);
  }
}

/**
 * Wählt die Leiste. Die Blattleiste legt die Tafeln nebeneinander, weil sie
 * nur dort etwas bedeutet; zurück geht es mit „Reiterband“ oder „einzeln“.
 * Ein Schritt im Rückgängig-Ring.
 *
 * @param {string} wert `LEISTE.REITER` oder `LEISTE.BLATT`
 */
export function setzeLeiste(wert) {
  if (!Object.values(LEISTE).includes(wert) || EINZELFENSTER) return false;
  if (wert === layout.leiste && (wert === LEISTE.REITER || leisteAktiv())) return true;
  verlaufMerken();
  layout.leiste = wert;
  if (wert === LEISTE.BLATT) layout.tafelmodus = TAFELMODUS.NEBENEINANDER;
  schreibe();
  anwenden();
  blattAnwenden();
  blattSchreiben();
  return true;
}

/**
 * Was die Blattleiste zeigt — nur aus dem Blatt gelesen.
 *
 * @returns {{aktiv: boolean, liegt: {id: string, titel: string, schwebt: boolean}[],
 *            ablage: {id: string, titel: string}[]}}
 */
export function kachelleisteStand() {
  const titel = new Map(panelListe().map((p) => [p.id, p.titel]));
  const da = (id) => elemente.has(id) && titel.has(id);
  if (!blatt) return { aktiv: leisteAktiv(), liegt: [], ablage: [] };
  const liegend = Object.keys(blatt.plaetze)
    .filter((id) => da(id) && !blatt.aus[id])
    .sort((a, b) => {
      const p = blatt.plaetze[a];
      const q = blatt.plaetze[b];
      return (p.y - q.y) || (p.x - q.x) || a.localeCompare(b);
    });
  const liegt = liegend.map((id) => ({ id, titel: titel.get(id), schwebt: !!blatt.schwebt[id] }));
  const aufDemBlatt = new Set(liegend);
  const ablage = panelListe()
    .filter((p) => da(p.id) && !aufDemBlatt.has(p.id))
    .map((p) => ({ id: p.id, titel: p.titel }));
  return { aktiv: leisteAktiv(), liegt, ablage };
}

/** Das Element einer Kachel, für Fokus und Rollen. */
export function kachelElement(id) {
  return elemente.get(id) ?? null;
}

/**
 * Ob eine Kachel in der Ablage liegt (ausgeblendet). Dieselbe Quelle wie die
 * Ablage der Blattleiste (`kachelAblegen` setzt `sichtbar` auf aus) und wie
 * „panel-aus“ im Reiterband. Eine unbekannte Kachel liegt nicht ab.
 * @param {string} id
 */
export function kachelAbgelegt(id) {
  return Object.prototype.hasOwnProperty.call(layout.sichtbar, id) && !layout.sichtbar[id];
}

/**
 * Legt eine Kachel in die Ablage (das × am Chip). Ein Schritt im Ring.
 * @param {string} id
 */
export function kachelAblegen(id) {
  if (!blatt || !(id in layout.sichtbar) || !layout.sichtbar[id]) return false;
  verlaufMerken();
  setzeSichtbar(id, false);
  return true;
}

/**
 * Holt eine Kachel aus der Ablage auf ihre gemerkte Zelle — ist die belegt,
 * auf die erste freie (das tut `sorgeFuerPlatz`). Ein Schritt im Ring.
 * @param {string} id
 */
export function kachelHolen(id) {
  if (!blatt || !(id in layout.sichtbar)) return false;
  if (layout.sichtbar[id] && blatt.plaetze[id] && !blatt.aus[id]) return true;
  verlaufMerken();
  setzeSichtbar(id, true);
  return true;
}

/**
 * In welcher Rasterzeile von `main` liegt ein Punkt? Aus `gridTemplateRows`
 * gemessen wie im Kachelgriff (`machKachelZiehbar`, `zeileBeiY`) — die
 * Zeilen sind ungleich hoch, ein Durchschnitt läge daneben.
 */
function rasterZeileBei(haupt, y) {
  const hoehen = getComputedStyle(haupt).gridTemplateRows
    .split(' ').map(parseFloat).filter((n) => Number.isFinite(n));
  if (!hoehen.length) return 0;
  const fuge = parseFloat(getComputedStyle(haupt).rowGap) || 0;
  let kante = haupt.getBoundingClientRect().top;
  for (let i = 0; i < hoehen.length; i += 1) {
    const unten = kante + hoehen[i] + (i < hoehen.length - 1 ? fuge : 0);
    if (y < unten) return i;
    kante = unten;
  }
  return hoehen.length - 1;
}

/**
 * Liegt sie in der Ablage, kommt sie dabei aufs Blatt. Derselbe Einsortierweg wie
 * der Kachelgriff (`kachelHinlegen`) — nie eine Überlappung, nie eine Lücke. Ein
 * Schritt im Rückgängig-Ring.
 *
 * @param {string} id
 * @param {number} x Bildschirmpunkt (clientX)
 * @param {number} y Bildschirmpunkt (clientY)
 * @returns {boolean} ob die Kachel liegt
 */
export function kachelAnStelle(id, x, y) {
  if (!blatt || !leisteAktiv() || layout.modus === LAYOUTMODUS.FREI) return false;
  if (!(id in layout.sichtbar) || !elemente.has(id)) return false;
  const haupt = document.querySelector('main');
  if (!(haupt instanceof HTMLElement)) return false;
  const rahmen = haupt.getBoundingClientRect();
  if (x < rahmen.left || x > rahmen.right || y < rahmen.top || y > rahmen.bottom) return false;
  verlaufMerken();
  if (!layout.sichtbar[id] || !blatt.plaetze[id] || blatt.aus[id]) {
    layout.sichtbar[id] = true;
    schreibe();
    anwenden();
    blattAnwenden();
  }
  const zeile = rasterZeileBei(haupt, y);
  const bahn = Math.max(0, (x - rahmen.left) / Math.max(24, rahmen.width / blatt.spalten.length));
  const versuch = kachelHinlegen(blatt, id, zeile, bahn);
  if (!blattPruefen(versuch).length) blatt = leereZeilenWeg(versuch);
  else beiMeldung?.('Dort passt die Kachel nicht hin — sie liegt auf ihrem freien Platz.');
  blattAnwenden();
  blattSchreiben();
  beiAenderung();
  return true;
}

/** Sagt, ob das Reiterband gerade die Tafeln bestimmt. */
export function reiterRegiert() {
  return layout.tafelmodus === TAFELMODUS.REITER;
}

/** Schaltet eine Tafel um — der Ersatz für „Reiter wählen" im Nebeneinander. */
export function tafelUmschalten(tafelId, vomMenschen = true) {
  const id = tafelId.replace(/^tafel-/, '');

  // Ein programmatischer Aufruf zeigt und führt hin — er schaltet nie ab.
  if (!vomMenschen) {
    if (!layout.sichtbar[id]) {
      setzeSichtbar(id, true);
      requestAnimationFrame(() => {
        elemente.get(id)?.scrollIntoView({ block: 'start' });
      });
      return;
    }
    const offen = elemente.get(id);
    if (offen && !imBild(offen)) offen.scrollIntoView({ block: 'start' });
    return;
  }

  // Ein Klick auf die Leiste heisst „zeig mir das" — in jedem Zustand.
  //
  // In einem Reiterband ist „an und im Bild" ein sinnvoller Zustand zum Umschalten,
  // weil immer genau eine Tafel liegt.
  const el = elemente.get(id);
  if (!layout.sichtbar[id]) {
    setzeSichtbar(id, true);
    requestAnimationFrame(() => {
      elemente.get(id)?.scrollIntoView({ block: 'start' });
    });
    return;
  }
  if (el && !imBild(el)) {
    el.scrollIntoView({ block: 'start' });
    return;
  }
  // An und im Bild: Der Klick führt den Fokus dorthin, statt die Tafel wegzunehmen.
  if (el) {
    const ziel = el.querySelector(':scope > .panel-kopf') ?? el;
    if (ziel instanceof HTMLElement) {
      if (ziel.tabIndex < 0) ziel.tabIndex = -1;
      ziel.focus({ preventScroll: true });
    }
  }
}

/**
 * Ob ein Element mit nennenswertem Teil im Fenster steht.
 *
 * Gemessen wird das Rechteck, nicht ein Attribut — `[hidden]` ist nur
 * `display: none` mit der schwächsten Spezifität, und „im Dokument" heisst
 * nicht „zu sehen".
 *
 * @param {HTMLElement} el
 */
function imBild(el) {
  const r = el.getBoundingClientRect();
  if (r.width < 1 || r.height < 1) return false;
  const hoehe = window.innerHeight || document.documentElement.clientHeight;
  // Ein Streifen von 40 px reicht nicht: Wer den Namen anklickt, will die
  // Tafel lesen, nicht ihre Oberkante sehen.
  const sichtbar = Math.min(r.bottom, hoehe) - Math.max(r.top, 0);
  return sichtbar > Math.min(200, r.height * 0.5);
}

/** Zeigt alles, was es gibt. */
export function alleZeigen() {
  for (const p of panelListe()) layout.sichtbar[p.id] = true;
  layout.tafelmodus = TAFELMODUS.NEBENEINANDER;
  schreibe();
  anwenden();
}

/** Übernimmt den bereits geprüften Bereichsreset/Rückweg, ohne die gespeicherten Werte neu zu schreiben. */
export function einstellungsAnsichtLesen() {
  channelLayouts.clear();
  layout = vorgabe();
  lies();
  blatt = blattLesen();
  ordneDecks();
  anwenden();
  blattAnwenden();
  if (gestartet) menueNeuBauen();
}

/**
 * Baut auch das Menü neu. Benannte Anordnungen bleiben beim Ansichtsreset
 * erhalten.
 */
export function zuruecksetzen() {
  // Zuerst merken, dann ändern — und zwar vor der ersten Zeile.
  //
  // Sonst holte Rückgängig danach die Bahnen zurück und den Modus nicht.
  verlaufMerken();
  layout = vorgabe();
  // Und das Blatt mit.
  //
  // Ein Zustand, in dem nach „Alles auf Vorgabe" noch Kacheln schweben, ist kein Vorgabezustand.
  blatt = wandereVonAlt({ layout, pult: '', reiter: '', panels: panelListe() });
  ordneDecks();
  blattAnwenden();
  blattSchreiben();
  schreibe();
  anwenden();
  if (gestartet) menueNeuBauen();
}

/**
 * Die Kante zwischen Kacheln — als Splitter, live.
 *
 * Zieht man zwischen zwei Bereichen die Linie, wird der eine schmaler und der
 * andere breiter, und zwar sofort an allen Kacheln, nicht als Vorschau.
 *
 * @param {string} id Die Kachel, an deren Kante gezogen wird.
 * @param {'rechts'|'unten'} seite
 * @param {number} pixel Wie weit die Kante wandern soll, in Pixeln.
 * @returns {boolean} ob die Kante sich bewegt hat.
 */
function kanteLive(id, seite, pixel) {
  if (!blatt) return false;
  // `'x'` und `'y'`, nicht `'spalten'`/`'zeilen'`. `reihe()` in blatt.js schreibt
  // `achse === 'x' ? blatt.spalten : blatt.zeilen` — jeder andere Wert landet stumm
  // bei den Zeilen.
  const achse = seite === 'rechts' ? 'x' : 'y';
  const feld = seite === 'rechts' ? 'spalten' : 'zeilen';
  const a = blatt.plaetze[id];
  if (!a) return false;

  // Welche Linie? Die rechte Kante von A liegt hinter Bahn `x + b - 1`.
  const k = seite === 'rechts' ? a.x + a.b - 1 : a.y + a.h - 1;
  const bahnen = blatt[feld];
  if (k < 0 || k >= bahnen.length - 1) return false;

  // Pixel in Gewichtseinheiten umrechnen. Die Bahnen sind Anteile einer
  // Summe (`{art:'teilt', wert}`) — ein Pixel ist also so viel Gewicht,
  // wie sein Anteil an der Gesamtbreite ist.
  const haupt = document.querySelector('main');
  if (!(haupt instanceof HTMLElement)) return false;
  const r = haupt.getBoundingClientRect();
  const ganz = seite === 'rechts' ? r.width : r.height;
  if (ganz < 1) return false;
  const summe = bahnen.reduce((s, t) => s + (t.art === 'teilt' ? t.wert : 0), 0) || 100;
  // Zeilen sind Pixel: Der Zug geht als Pixel des Rasters hinein, dieselbe Zahl wie
  // vom Lineal. Spalten bleiben Anteile.
  let delta = seite === 'rechts' ? (pixel / ganz) * summe : pixel / zeilenSkala();
  if (Math.abs(delta) < 0.01) return false;

  // Abschnitte schieben, nicht eine einzelne Linie.
  //
  // Bei 60 Bahnen hat Bahn 23 ein Sechzigstel der Breite und ist nach 1,67
  // Prozentpunkten bei ihrem Kleinstmass — die Kante steht dann, und zwar für immer.
  const grenze = k + 1;
  const von = seite === 'rechts' ? a.x : a.y;

  // Der rechte Abschnitt ist der Nachbar, nicht die nächste Marke.
  //
  // Eine halbbreite Tafel irgendwo weiter unten setzt bei 60 Bahnen eine Marke auf
  // 30 — mitten in den Mixer, der von 24 bis 36 reicht.
  let bis = 0;
  for (const [fremd, pz] of Object.entries(blatt.plaetze)) {
    if (fremd === id || blatt.aus?.[fremd] || blatt.schwebt?.[fremd]) continue;
    const quer = seite === 'rechts' ? pz.y : pz.x;
    const laengs = seite === 'rechts' ? pz.x : pz.y;
    const spanne = seite === 'rechts' ? pz.b : pz.h;
    if (quer !== (seite === 'rechts' ? a.y : a.x)) continue;
    if (laengs !== grenze) continue;
    bis = laengs + spanne;
    break;
  }
  // Kein direkter Nachbar: bis zur nächsten Marke, wie das Lineal. Das ist die
  // schwächere Antwort, aber eine begrenzte.
  if (!bis) bis = kanten(achse).find((q) => q > grenze) ?? bahnen.length;

  // `einrasten: false` — das ist der fliessende Teil: Jede Breite lässt sich einstellen, nicht nur bestimmte Stufen,
  // und der Inhalt passt sich an. Die letzte zulässige Breite erreichen, statt den ganzen großen Zeigerschritt
  // abzulehnen.
  const kette = seite === 'rechts' && delta > 0 ? nachbarKette(blatt, id) : [];
  const neuesBlatt = kette.length > 1 && kette[0] === bis
    ? kanteSchiebenMitNachbarn(blatt, von, k, kette, delta, ganz).blatt
    : kanteSchieben(blatt, achse, von, k, bis,
      seite === 'rechts' ? begrenzeKantenSchub(blatt, von, k, bis, delta, ganz) : delta, false);
  if (JSON.stringify(neuesBlatt[feld]) === JSON.stringify(bahnen)) return false;

  // Mindestbreiten werden vor dem Schieben geklemmt. Für Zeilen gibt es keine
  // gemessene Mindesthöhentabelle.
  blatt = neuesBlatt;
  blattAnwenden();
  return true;
}

/**
 * Verteilt die sichtbaren Tafeln gleichmässig — auf Befehl.
 *
 * Strg + Alt + G, „gleich".
 */
export function ordneTafeln() {
  if (!blatt) return false;
  const tafeln = panelListe()
    .filter((t) => t.zone === 'tafel' && layout.sichtbar[t.id])
    .map((t) => t.id);
  if (!tafeln.length) return false;

  const bahnen = blatt.spalten.length;
  const haupt = document.querySelector('main');
  const breite = haupt instanceof HTMLElement ? breiteBeiHundert(haupt) : 0;

  // Wie viele passen nebeneinander, ohne unter die Mindestbreite zu
  // fallen? Und davon: die grösste Zahl, die die Bahnen glatt teilt.
  const passen = breite > 0
    ? Math.max(1, Math.floor(breite / MINDESTBREITE.tafel))
    : bahnen;
  let proZeile = 1;
  for (let n = 1; n <= Math.min(bahnen, tafeln.length, passen); n += 1) {
    if (bahnen % n === 0) proZeile = n;
  }

  const spanne = bahnen / proZeile;
  // Unter dem Pult beginnen. Zeile 0 gehört den Decks und dem Mixer.
  const ersteZeile = 1;
  const noetig = ersteZeile + Math.ceil(tafeln.length / proZeile);
  while (blatt.zeilen.length < noetig) {
    blatt.zeilen.push({ art: 'inhalt', wert: ZEILE_HOEHE });
  }

  tafeln.forEach((id, i) => {
    blatt.plaetze[id] = {
      x: (i % proZeile) * spanne,
      y: ersteZeile + Math.floor(i / proZeile),
      b: spanne,
      h: 1,
    };
    delete blatt.aus[id];
  });

  blattAnwenden();
  blattSchreiben();
  beiAenderung();
  beiMeldung?.(
    `${tafeln.length} Tafeln gleich verteilt — ${proZeile} nebeneinander`,
  );
  return true;
}

/**
 * Zusammenschieben: Kacheln nach oben, Zeilen bis an beide Ränder füllen.
 *
 * Strg + Alt + V. Das V steht für „verdichten".
 *
 * @returns {boolean} Ob etwas geändert wurde.
 */
export function zusammenschieben() {
  if (!blatt) return false;

  const vorher = JSON.stringify(blatt.plaetze) + JSON.stringify(blatt.zeilen);
  const neu = verdichten(blatt);
  const nachher = JSON.stringify(neu.plaetze) + JSON.stringify(neu.zeilen);

  if (vorher === nachher) {
    beiMeldung?.('Schon zusammengeschoben — nichts liegt brach');
    return false;
  }

  verlaufMerken();
  blatt = neu;
  blattAnwenden();
  blattSchreiben();
  beiAenderung();

  // Sagen, was passiert ist, nicht dass etwas passiert ist.
  const zeilenVorher = JSON.parse(vorher.slice(vorher.indexOf('['))).length;
  const gespart = zeilenVorher - neu.zeilen.length;
  beiMeldung?.(gespart > 0
    ? `Zusammengeschoben — ${gespart} Zeile${gespart === 1 ? '' : 'n'} weniger`
    : 'Zusammengeschoben — die Zeilen füllen jetzt die ganze Breite');
  return true;
}

/**
 * Der Notausgang — alles zurück, ohne einen einzigen Klick.
 *
 * Strg + Alt + 0. Die Null steht für „auf null zurück".
 */
export function notausgang() {
  zuruecksetzen();
  // Und die herausgeloesten Fenster dazu. Ein Panel, das in einem
  // zweiten Betriebssystem-Fenster liegt, hat im Hauptfenster keine
  // Spur, und wer das Fenster nicht als solches erkennt, kommt nie
  // wieder an sein Panel (der Griff macht dann nur `focus()`).
  for (const [id, w] of offeneFenster) {
    try {
      if (w && !w.closed) w.close();
    } catch {
      // Ein Fenster, das sich nicht schliessen laesst, darf den
      // Notausgang nicht aufhalten - er ist die letzte Rettung.
    }
    offeneFenster.delete(id);
  }
  return true;
}

/** Nur zum Messen: der aktuelle Zustand, als Kopie. */
export function zustand() {
  // Wertkopien, keine geteilten Gegenstände.
  const kopie = (wert) => JSON.parse(JSON.stringify(wert ?? {}));
  return {
    fassung: LAYOUT_FASSUNG,
    modus: layout.modus,
    tafelmodus: layout.tafelmodus,
    leiste: layout.leiste,
    sichtbar: kopie(layout.sichtbar),
    frei: kopie(layout.frei),
    spann: kopie(layout.spann),
    // Das Blatt gehört seit Fassung 2 dazu: Zeilen, Bahnen, Plätze, Ablage.
    blatt: blatt ? kopie(blatt) : null,
    decks: [...deckKuerzel],
    // Die Pultvorlage gehört in die Momentaufnahme.
    pultVorlage: layout.pultVorlage,
  };
}

// ── Benannte Layouts ─────────────────────────────────────────────────────
//
// Ein Layout ist eine Momentaufnahme dessen, was das Panel-Menü sonst einzeln
// verstellt: welche Panels zu sehen sind, wo sie liegen, wie die Tafeln verteilt
// sind. Ein Name davor, und man wechselt in einem Zug zwischen "Auflegen" und
// "Basteln".

const LAYOUTS_SCHLUESSEL = LAYOUT_ARCHIV;

/** Mehr Plätze braucht niemand — und die Ablage bleibt klein. */
const MAX_LAYOUTS = 12;

/** So lang, dass ein Name in die Liste passt, ohne sie zu sprengen. */
const MAX_NAME = 24;

function layoutsLesen() {
  try {
    const roh = layoutArchivLesen(localStorage);
    return archivSaeubern(roh ? JSON.parse(roh) : null);
  } catch {
    return {};
  }
}

/** Die Grenzen des Archivs — für die Ablage und für ein aus dem Datenordner geholtes. */
function archivSaeubern(gelesen) {
  if (!gelesen || typeof gelesen !== 'object' || Array.isArray(gelesen)) return {};
  // Dieselben Grenzen wie beim Schreiben — sonst gelten sie nur für
  // Layouts, die diese Oberfläche selbst angelegt hat. Eine von Hand
  // verdorbene Ablage oder eine aus einer älteren Fassung trüge sonst
  // hunderte Einträge mit beliebig langen Namen ins Auswahlfeld, und
  // `MAX_LAYOUTS` wäre ein Versprechen, das nur beim Anlegen gilt.
  const sauber = {};
  for (const [name, wert] of Object.entries(gelesen)) {
    if (Object.keys(sauber).length >= MAX_LAYOUTS) break;
    if (typeof name !== 'string' || !name.trim() || name.length > MAX_NAME) continue;
    if (!wert || typeof wert !== 'object' || Array.isArray(wert)) continue;
    sauber[name] = wert;
  }
  return sauber;
}

function layoutsSchreiben(alle) {
  try {
    localStorage.setItem(LAYOUTS_SCHLUESSEL, JSON.stringify(alle));
    return true;
  } catch {
    // Privater Modus oder volle Ablage. Dann bleibt es beim Bestehenden - und das muss
    // der Aufrufer erfahren.
    return false;
  }
}

/** Die Namen der gespeicherten Layouts, alphabetisch. */
export function layoutNamen() {
  return Object.keys(layoutsLesen()).sort((a, b) => a.localeCompare(b, 'de'));
}

/**
 * Speichert den aktuellen Zustand unter einem Namen.
 *
 * @param {string} name
 * @returns {{ok: boolean, name: string, grund: string}}
 */
export function layoutSpeichern(name) {
  const sauber = String(name ?? '').trim().slice(0, MAX_NAME);
  if (!sauber) return { ok: false, name: '', grund: 'Ein Layout braucht einen Namen.' };
  const alle = layoutsLesen();
  const neu = !(sauber in alle);
  if (neu && Object.keys(alle).length >= MAX_LAYOUTS) {
    return {
      ok: false,
      name: sauber,
      grund: `Voll — ${MAX_LAYOUTS} Layouts sind das Höchste. Erst eines löschen.`,
    };
  }
  alle[sauber] = zustand();
  if (!layoutsSchreiben(alle)) {
    return {
      ok: false,
      name: sauber,
      grund: 'nicht gespeichert — Ablage voll oder gesperrt (privater Modus?)',
    };
  }
  return { ok: true, name: sauber, grund: neu ? 'gespeichert' : 'überschrieben' };
}

/**
 * Lädt ein gespeichertes Layout.
 * @param {string} name
 */
export function layoutLaden(name) {
  const gespeichert = layoutsLesen()[name];
  if (!gespeichert) return false;
  layoutRueckweg = { art: 'laden', name, wert: zustand() };
  anordnungAnwenden(gespeichert);
  return true;
}

/**
 * Der Rückweg der benannten Anordnungen. `null` heisst: nichts zurückzunehmen.
 * @type {{art: 'laden'|'loeschen', name: string, wert: object}|null}
 */
let layoutRueckweg = null;

/** Was der Rückweg gerade zurückbrächte, oder `null` — für den Knopf im Panel-Menü und die Einstellungsseite. */
export function layoutRueckwegStand() {
  return layoutRueckweg ? { art: layoutRueckweg.art, name: layoutRueckweg.name } : null;
}

/**
 * Nimmt das letzte Laden oder Löschen zurück. Ein Schreibfehler lässt den Rückweg stehen.
 * @returns {{ok: boolean, grund: string}}
 */
export function layoutRueckwegAnwenden() {
  const r = layoutRueckweg;
  if (!r) return { ok: false, grund: 'Nichts zurückzunehmen.' };
  if (r.art === 'laden') {
    layoutRueckweg = null;
    anordnungAnwenden(r.wert);
    return { ok: true, grund: 'Die Anordnung vor „' + r.name + '“ ist zurück.' };
  }
  if (r.art === 'holen') {
    if (!layoutsSchreiben(r.wert)) return { ok: false, grund: 'Die Layouts von vorher nicht zurückgeschrieben — Ablage gesperrt (privater Modus?).' };
    if (typeof r.zurueck === 'function') r.zurueck();
    layoutRueckweg = null;
    return { ok: true, grund: 'Layouts und Pinnwand von vor dem Holen sind zurück.' };
  }
  const alle = layoutsLesen();
  if (!(r.name in alle) && Object.keys(alle).length >= MAX_LAYOUTS) {
    return { ok: false, grund: `Voll — ${MAX_LAYOUTS} Layouts sind das Höchste. Erst eines löschen.` };
  }
  alle[r.name] = r.wert;
  if (!layoutsSchreiben(alle)) return { ok: false, grund: `„${r.name}" nicht zurückgeholt — Ablage gesperrt (privater Modus?).` };
  layoutRueckweg = null;
  return { ok: true, grund: `„${r.name}" ist wieder abgelegt.` };
}

/** Wendet eine gespeicherte Anordnung an — für `layoutLaden` und seinen Rückweg. */
function anordnungAnwenden(gespeichert) {
  // Von der Vorgabe aus, nicht vom laufenden Zustand. Ein Panel, von dem man nichts
  // weiss und das man nicht sieht, ist schlimmer als eines zu viel — und beim
  // nächsten Deck-Zuwachs wäre genau das passiert.
  const ziel = vorgabe();
  uebernimm(gespeichert, ziel);
  // Eine andere Zeilenform muss auch gelegt werden.
  //
  // Der Grund steht in `ordneDecks` — ein stehendes Pult wird nicht neu geordnet,
  // und nach dem Laden steht eines.
  const vorlageNeu = ziel.pultVorlage !== layout.pultVorlage;
  // Das Laden ist ein Schritt im Rückgängig-Ring.
  verlaufMerken();
  const gespeichertesBlatt = layoutBlatt(gespeichert);
  layout = ziel;
  if (gespeichertesBlatt) blatt = gespeichertesBlatt;
  schreibe();
  // Ein mitgeführtes Blatt ist die Anordnung der Decks — `ordneDecks` würde
  // die gespeicherten Kantenbreiten durch die gerechneten ersetzen.
  if (vorlageNeu && !gespeichertesBlatt) {
    pultErzwungen = true;
    ordneDecks();
  }
  anwenden();
  if (vorlageNeu || gespeichertesBlatt) {
    blattAnwenden();
    blattSchreiben();
  }
  // Kein `menueNeuBauen` hier: Der Aufrufer im Menü schreibt danach seine
  // Quittung in die Meldezeile — ein neu gebautes Menü hätte sie verloren.
  // `anwenden()` spiegelt die Schalter schon (`menueSpiegeln`).
  beiAenderung();
}

/**
 * Das Blatt aus einer gespeicherten Momentaufnahme — oder `null`.
 *
 * `null` heisst: Das Layout trägt keines (Fassung 1), es gehört zu einer anderen
 * Deckliste, oder es besteht die Prüfung nicht. Eine andere Deckliste wird nie
 * „angepasst“: Die Kanalzahl gehört der Engine, und ein halb passendes Blatt wäre
 * schlimmer als keines.
 *
 * @param {any} gespeichert
 * @returns {object|null}
 */
function layoutBlatt(gespeichert) {
  if (!gespeichert || typeof gespeichert !== 'object') return null;
  const roh = gespeichert.blatt;
  if (!roh || typeof roh !== 'object' || !Array.isArray(gespeichert.decks)) return null;
  if (gespeichert.decks.join() !== deckKuerzel.join()) {
    beiMeldung?.(`Das Blatt dieses Layouts gilt für ${gespeichert.decks.length} Decks — `
      + 'Tafeln und Sichtbarkeit übernommen, die Kacheln bleiben, wo sie sind.');
    return null;
  }
  try {
    const kopie = JSON.parse(JSON.stringify(roh));
    if (blattPruefen(kopie).length) return null;
    return zeilenInPixeln(zeilenAngleichen(fassungWandern(kopie)));
  } catch {
    return null;
  }
}

/**
 * Löscht ein gespeichertes Layout.
 *
 * Gibt wie `layoutSpeichern` ein Ergebnisobjekt zurück statt eines blossen
 * Booleans.
 *
 * @param {string} name
 * @returns {{ok: boolean, grund: string}}
 */
export function layoutLoeschen(name) {
  const alle = layoutsLesen();
  if (!(name in alle)) return { ok: false, grund: `„${name}" ist nicht abgelegt.` };
  const wert = alle[name];
  delete alle[name];
  if (!layoutsSchreiben(alle)) {
    return {
      ok: false,
      grund: `„${name}" nicht gelöscht — Ablage gesperrt (privater Modus?).`,
    };
  }
  layoutRueckweg = { art: 'loeschen', name, wert };
  return { ok: true, grund: `„${name}" gelöscht.` };
}

// ── Sicherung im Datenordner
//
// Das Archiv lebt weiter im Browserspeicher — das ist der Arbeitsplatz. Der
// Datenordner der Engine ist die ausdrückliche Sicherung daneben: zwei Knöpfe im
// Panel-Menü, nie ein stilles Schreiben.

/** @type {{sichern: () => Promise<{ok: boolean, grund: string}>, holen: () => Promise<{ok: boolean, grund: string}>}|null} */
let sicherungsweg = null;

/** Meldet den Weg in den Datenordner an (aus `index.js`). */
export function setzeSicherungsweg(weg) {
  if (weg && typeof weg.sichern === 'function' && typeof weg.holen === 'function') sicherungsweg = weg;
}

/** Das Archiv der benannten Layouts als Wertkopie — das, was gesichert wird. */
export function layoutArchivStand() {
  return JSON.parse(JSON.stringify(layoutsLesen()));
}

/**
 * Ersetzt das Archiv durch ein geholtes, mit denselben Grenzen wie die Ablage.
 * @returns {{ok: boolean, grund: string, anzahl: number}}
 */
export function layoutArchivErsetzen(neu, zurueck = null) {
  const vorher = layoutsLesen();
  const sauber = archivSaeubern(neu);
  if (!layoutsSchreiben(sauber)) {
    return { ok: false, grund: 'Nicht übernommen — Ablage voll oder gesperrt (privater Modus?).', anzahl: 0 };
  }
  layoutRueckweg = { art: 'holen', name: 'Datenordner', wert: vorher, zurueck };
  return { ok: true, grund: '', anzahl: Object.keys(sauber).length };
}

// ── Vollansicht ──────────────────────────────────────────────────────────
//
// Alles soll zugleich sichtbar sein können, wie an einem echten Mischpult. "Alles
// zeigen" erfüllt die eine Hälfte davon: Es blendet jedes Panel ein.

/** Weiter herunter nicht: Darunter ist es kein Blick mehr, sondern ein Fleck. */
const VOLL_MIN_ZOOM = 0.4;

/** Der Zustand vor der Vollansicht — und zugleich der Schalter dafür. */
let vorVollansicht = null;

/** Zählt die Aufträge an `nachpassenWennDasBildSteht`; nur der letzte gilt. */
let nachpassRunde = 0;

/** Ob die Vollansicht gerade läuft. */
export function istVollansicht() {
  return vorVollansicht !== null;
}

/**
 * Das grösste Missverhältnis: Wie viel mehr Platz braucht das, was am
 * schlechtesten passt?
 *
 * Gemessen wird an den Kästen, die `overflow` tragen — `main`, die
 * Pultspalten und die Panels selbst. `scrollHeight > clientHeight` heisst
 * schlicht: Es passt nicht.
 *
 * @returns {number} 1 = alles passt, 1,6 = einer braucht 60 % mehr Höhe
 */
function groesstesMissverhaeltnis() {
  let noetig = 1;
  /** @param {Element | null | undefined} el */
  const messen = (el) => {
    if (!(el instanceof HTMLElement) || el.clientHeight <= 0) return;
    if (el.scrollHeight > el.clientHeight) {
      noetig = Math.max(noetig, el.scrollHeight / el.clientHeight);
    }
  };
  messen(document.querySelector('main'));
  for (const el of document.querySelectorAll('.pult > :not(.splitter)')) messen(el);
  for (const el of elemente.values()) messen(el);
  return noetig;
}

/**
 * Welche Panels auch nach dem Zoomen noch nicht ganz hineinpassen.
 *
 * Gibt die TITEL zurück, nicht die Ids: Der Streifen nennt sie,
 * und „bibliothek" ist kein Wort, das auf dem Schirm steht.
 *
 * @returns {string[]}
 */
function passtNichtGanz() {
  const eng = [];
  for (const p of panelListe()) {
    const el = elemente.get(p.id);
    if (!(el instanceof HTMLElement) || el.clientHeight <= 0) continue;
    // Ein Prozent Unschärfe, wie bei der Zoomschleife: Ein halber Pixel
    // Rundung ist kein abgeschnittenes Panel.
    if (el.scrollHeight > el.clientHeight * 1.01) eng.push(p.titel);
  }
  // Und die Ansicht selbst. Bei neun Panels auf 768 px Höhe reicht auch die
  // Zoomgrenze nicht, und dann rollt der Rahmen — das gehört genauso
  // gesagt wie ein einzelnes Panel.
  const m = document.querySelector('main');
  if (m instanceof HTMLElement && m.scrollHeight > m.clientHeight * 1.01) {
    eng.push('die Ansicht selbst');
  }
  return eng;
}

/**
 * Zoomt so weit heraus, bis nichts mehr scrollen muss.
 *
 * Eine Variable, zwei Wirkungen, die immer zusammenpassen — zwei getrennte Regler
 * wären zwei Gelegenheiten, auseinanderzulaufen.
 */
function passeEin() {
  let z = 1;
  const setzen = (f) => {
    z = f;
    if (f === 1) document.documentElement.style.removeProperty('--voll-zoom');
    else document.documentElement.style.setProperty('--voll-zoom', String(f));
  };
  setzen(1);
  for (let runde = 0; runde < 4; runde++) {
    const r = groesstesMissverhaeltnis();
    // Ein Prozent Unschärfe: Sonst dreht die Schleife wegen eines halben
    // Pixels Rundung noch eine Runde und macht das Bild grundlos kleiner.
    if (r <= 1.01) break;
    const neu = Math.max(VOLL_MIN_ZOOM, z / r);
    if (neu >= z) break;
    setzen(neu);
    if (z <= VOLL_MIN_ZOOM) break;
  }
  return z;
}

/** Der Streifen, der sagt, was das hier ist und wie man herauskommt. */
function hinweisBauen() {
  const streifen = document.createElement('div');
  streifen.className = 'voll-hinweis';
  streifen.id = 'voll-hinweis';
  streifen.setAttribute('role', 'status');

  const text = document.createElement('span');
  text.id = 'voll-hinweis-text';
  streifen.append(text);

  const zurueck = document.createElement('button');
  zurueck.type = 'button';
  zurueck.className = 'panelmenue-knopf';
  zurueck.id = 'voll-zurueck';
  zurueck.textContent = 'zurück';
  zurueck.addEventListener('click', () => vollansicht(false));
  streifen.append(zurueck);

  document.body.append(streifen);
  return streifen;
}

/**
 * Schaltet die Vollansicht ein oder aus.
 *
 * Beim Einschalten wird alles sichtbar. Man soll sehen, was es gibt, nicht was man
 * gerade gewählt hat.
 *
 * @param {boolean} [an]
 */
export function vollansicht(an) {
  if (EINZELFENSTER) return;
  const soll = an ?? !istVollansicht();
  if (soll === istVollansicht()) return;

  if (soll) {
    // Ein Blick darf auch die Blattplätze, Gewichte, Höhen und schwebenden
    // Kacheln nicht verändern. Das Einblenden aller Tafeln kann all dies
    // über sorgeFuerPlatz verändern; deshalb beide Hälften tief sichern.
    vorVollansicht = { ...standJetzt(), decks: [...deckKuerzel], reiter: reiterWahl() };
    if (blatt) blatt.schwebt = {};
    for (const p of panelListe()) layout.sichtbar[p.id] = true;
    layout.tafelmodus = TAFELMODUS.NEBENEINANDER;
    layout.modus = LAYOUTMODUS.RASTER;
    document.body.dataset.vollansicht = 'ja';
    // Die Zahl der Tafeln ist bekannt, also wird sie gesagt.
    document.documentElement.style.setProperty(
      '--voll-tafeln',
      String(panelListe().filter((p) => p.zone === 'tafel').length),
    );
    anwenden();
    // Und das Blatt neu anwenden.
    blattAnwenden();
    vollStreifenSagen(passeEin());
    nachpassenWennDasBildSteht();
    window.addEventListener('resize', beiGroessenwechsel);
    return;
  }

  nachpassRunde++;
  const vorher = vorVollansicht;
  vorVollansicht = null;
  document.documentElement.style.removeProperty('--voll-zoom');
  document.documentElement.style.removeProperty('--voll-tafeln');
  window.removeEventListener('resize', beiGroessenwechsel);

  // Den Fokus retten, bevor der Streifen verschwindet.
  //
  // Wer den Knopf „zurück" mit der Tastatur auslöst, hält den Fokus auf einem
  // Element, das gleich aus dem Baum genommen wird — danach liegt er auf `<body>`,
  // und das nächste Tab beginnt wieder ganz oben im Dokument.
  const streifen = document.getElementById('voll-hinweis');
  if (streifen?.contains(document.activeElement)) {
    const griff = document.querySelector('.panelmenue-griff');
    if (griff instanceof HTMLElement) griff.focus();
  }
  streifen?.remove();
  delete document.body.dataset.vollansicht;

  if (vorher) {
    // Von der Vorgabe AUS, nicht roh aus dem Schnappschuss — dieselbe Regel
    // wie beim Laden eines benannten Layouts, und aus demselben Grund.
    const ziel = vorgabe();
    uebernimm(vorher.layout, ziel);
    layout = ziel;
    blatt = vorher.blatt;
    letzterReiter = vorher.reiter;
    if (blatt && vorher.decks.join() !== deckKuerzel.join()) {
      // Die Kanalzahl gehört der Engine und kehrt nicht mit dem Blick
      // zurück. Alte Deckplätze entfernen, neue im aktuellen Pult anlegen.
      const aktiv = new Set(deckKuerzel.map((k) => `deck-${k}`));
      for (const feld of ['plaetze', 'frei', 'schwebt', 'aus']) {
        for (const id of Object.keys(blatt[feld])) {
          if (id.startsWith('deck-') && !aktiv.has(id)) delete blatt[feld][id];
        }
      }
      ordneDecks();
    }
  }
  anwenden();
  // Vollansicht entfernt Inline-Rasterplätze. Nach dem Ausgang müssen sie zurück,
  // sonst verteilt CSS die Kacheln selbst in implizite Spalten.
  if (layout.modus !== LAYOUTMODUS.FREI) blattAnwenden();
}

/**
 * Der Streifen sagt den Faktor und was nicht passt — nach jedem Einpassen.
 *
 * Der Streifen sagt auch, was nicht gelungen ist. Neun Panels auf 768 px Höhe
 * gehen nicht auf, und der Zoom hat mit 40 % eine Grenze — darunter ist es kein
 * Blick mehr, sondern ein Fleck.
 *
 * @param {number} z der Faktor aus `passeEin()`
 */
function vollStreifenSagen(z) {
  const streifen = document.getElementById('voll-hinweis') ?? hinweisBauen();
  const text = streifen.querySelector('#voll-hinweis-text');
  if (!text) return;
  const eng = passtNichtGanz();
  const wie = z < 1 ? `auf ${Math.round(z * 100)} % verkleinert` : 'ohne Verkleinern';
  const rest = eng.length === 0
    ? 'Alles passt.'
    : `${eng.join(', ')} ${eng.length === 1 ? 'rollt' : 'rollen'} weiter.`;
  text.textContent = `Vollansicht — alles auf einmal, ${wie}. ${rest} `
    + 'Zum Bedienen zurückschalten.';
}

/**
 * Passt ein zweites Mal ein, wenn das Bild nach dem Zoom steht.
 *
 * `passeEin()` misst synchron. Was danach noch umbaut, sieht es nicht: Die
 * Deckkarten gliedern sich über einen `ResizeObserver` nach der neuen Kachelbreite
 * (`deck-gliederung.js`), und Beobachter anderer Module laufen erst nach diesem
 * Aufruf.
 */
function nachpassenWennDasBildSteht() {
  // Eine Runde je Auftrag: Ein späterer Auftrag oder das Verlassen des
  // Blicks macht einen noch ausstehenden wertlos.
  const runde = ++nachpassRunde;
  requestAnimationFrame(() => requestAnimationFrame(() => {
    if (runde === nachpassRunde && istVollansicht()) vollStreifenSagen(passeEin());
  }));
}

/** Ein anderes Fenster braucht einen anderen Faktor — und einen neuen Satz. */
function beiGroessenwechsel() {
  if (!istVollansicht()) return;
  vollStreifenSagen(passeEin());
  nachpassenWennDasBildSteht();
}

// Esc führt heraus — dieselbe Taste wie überall sonst. Bewusst am Fenster
// und nicht am Streifen: Der Fokus liegt beim Ansehen nirgends bestimmtes.
window.addEventListener('keydown', (ereignis) => {
  if (ereignis.key === 'Escape' && istVollansicht()) vollansicht(false);
});

// ── Das Menü in der Kopfleiste ───────────────────────────────────────────

/** Hält die Kästchen im Menü mit dem Zustand gleich. */
function menueSpiegeln() {
  // Der Rückweg bleibt auch erreichbar, wenn die schwebende Kachel ihre
  // Rasterspur verdeckt. Alle Griffe lesen denselben Zustand.
  for (const panel of panelListe()) {
    const knopf = elemente.get(panel.id)?.querySelector('[data-panel-loesen]');
    if (knopf) beschrifteLoesen(knopf, panel);
  }
  let schwebende = 0;
  for (const knopf of document.querySelectorAll('[data-panel-rueckholen]')) {
    const zeigen = layout.modus !== LAYOUTMODUS.FREI && kachelSchwebt(knopf.dataset.panelRueckholen);
    knopf.hidden = !zeigen;
    knopf.style.display = zeigen ? '' : 'none';
    if (zeigen) schwebende += 1;
  }
  const rueckwege = document.querySelector('[data-panel-rueckwege]');
  if (rueckwege) {
    rueckwege.hidden = schwebende === 0;
    rueckwege.style.display = schwebende ? '' : 'none';
  }
  for (const kasten of document.querySelectorAll('[data-panel-schalter]')) {
    const id = kasten.getAttribute('data-panel-schalter');
    if (kasten instanceof HTMLInputElement && id) kasten.checked = !!layout.sichtbar[id];
  }
  // `button[...]` und nicht `[...]`: Denselben Namen trägt auch der `<body>`, dort
  // als Haken für das CSS (`body[data-tafelmodus="nebeneinander"]`). Ohne die
  // Einschränkung bekäme das ganze Dokument ein `aria-pressed="true"` — ein
  // Attribut, das nur an einem Umschaltknopf etwas bedeutet.
  for (const knopf of document.querySelectorAll('button[data-tafelmodus]')) {
    const modus = knopf.getAttribute('data-tafelmodus');
    knopf.setAttribute('aria-pressed', String(modus === layout.tafelmodus));
  }
  for (const knopf of document.querySelectorAll('button[data-layoutmodus]')) {
    const modus = knopf.getAttribute('data-layoutmodus');
    knopf.setAttribute('aria-pressed', String(modus === layout.modus));
  }
  // Die Leiste: gedrückt ist, was gerade gilt, nicht was gemerkt ist.
  for (const knopf of document.querySelectorAll('button[data-leiste]')) {
    const wert = knopf.getAttribute('data-leiste');
    knopf.setAttribute('aria-pressed', String(wert === (leisteAktiv() ? LEISTE.BLATT : LEISTE.REITER)));
  }
  // Die Pultvorlage. `button[...]` aus demselben Grund wie oben.
  for (const knopf of document.querySelectorAll('button[data-pultvorlage]')) {
    const wert = knopf.getAttribute('data-pultvorlage');
    knopf.setAttribute('aria-pressed', String(wert === layout.pultVorlage));
  }
}

/**
 * Hängt das Panel-Menü in die Kopfleiste.
 *
 * `<details>` statt eines selbstgebauten Aufklappers: Der Browser bringt
 * Tastatur, Fokus und Zuklappen mit, und es ist eine Zeile statt fünfzig.
 * Genau dafür ist das Element da.
 */
function menueBauen() {
  const leiste = document.querySelector('header.topleiste');
  if (!leiste) return;

  // Ein vorhandenes Menü zuerst weg.
  //
  // `menueNeuBauen()` räumt selbst auf, `starte()` nicht.
  document.getElementById('panelmenue')?.remove();

  const menue = document.createElement('details');
  menue.className = 'panelmenue';
  menue.id = 'panelmenue';

  const griff = document.createElement('summary');
  griff.className = 'panelmenue-griff';
  // Ein Symbol statt des Wortes: Die Kopfleiste spricht in Bildern, der Name
  // steht für Sprachausgabe und Maus im Etikett.
  griff.replaceChildren(symbol('raster', 16));
  griff.setAttribute('aria-label', 'Panels');
  griff.title = 'Panels';
  menue.append(griff);

  const tafel = document.createElement('div');
  tafel.className = 'panelmenue-tafel';

  const liste = document.createElement('div');
  liste.className = 'panelmenue-liste';
  liste.setAttribute('role', 'group');
  liste.setAttribute('aria-label', 'Sichtbare Panels');

  for (const panel of panelListe()) {
    const zeile = document.createElement('label');
    zeile.className = 'panelmenue-zeile';

    const kasten = document.createElement('input');
    kasten.type = 'checkbox';
    kasten.dataset.panelSchalter = panel.id;
    kasten.checked = !!layout.sichtbar[panel.id];
    kasten.addEventListener('change', () => {
      // Dieselbe Geste, derselbe Grund wie beim Schliessen-Knopf.
      verlaufMerken();
      setzeSichtbar(panel.id, kasten.checked);
    });

    const text = document.createElement('span');
    text.textContent = panel.titel;

    zeile.append(kasten, text);
    liste.append(zeile);
  }
  tafel.append(liste);

  const rueckwege = document.createElement('div');
  rueckwege.className = 'panelmenue-reihe';
  rueckwege.dataset.panelRueckwege = 'ja';
  rueckwege.setAttribute('role', 'group');
  rueckwege.setAttribute('aria-label', 'Schwebende Panels zurückholen');
  for (const panel of panelListe()) {
    const knopf = document.createElement('button');
    knopf.type = 'button';
    knopf.className = 'panelmenue-knopf';
    knopf.dataset.panelRueckholen = panel.id;
    knopf.textContent = `${panel.titel} zurückholen`;
    knopf.addEventListener('click', () => {
      // Der eigene Knopf verschwindet beim Zurückholen.
      if (document.activeElement === knopf) griff.focus();
      kachelEinfuegen(panel.id);
    });
    rueckwege.append(knopf);
  }
  tafel.append(rueckwege);

  // Die Einstellungsseite ist kein Panel, sondern eine Ebene über dem Pult. Das
  // Menü, in dem man die Panels sucht, ist ein Ort, an dem man auch die
  // Einstellungen sucht — darum steht der Weg dorthin hier, nicht nur am Zahnrad.
  const einstellungenZeile = document.createElement('div');
  einstellungenZeile.className = 'panelmenue-reihe';
  const einstellungen = document.createElement('button');
  einstellungen.type = 'button';
  einstellungen.className = 'panelmenue-knopf';
  einstellungen.id = 'panel-einstellungen';
  einstellungen.textContent = 'Einstellungen öffnen';
  einstellungen.title = 'Die Einstellungsseite (Strg + Komma)';
  einstellungen.addEventListener('click', () => {
    // Das Menü schliesst sich, und der Fokus wandert VORHER auf den Griff:
    // Ein Element im zugeklappten `<details>` wird nicht gerendert, der Fokus
    // fiele auf `<body>`, und die Seite wüsste nicht, wohin sie ihn zurückgibt.
    if (menue.contains(document.activeElement)) griff.focus();
    menue.open = false;
    einstellungenOeffnen();
  });
  einstellungenZeile.append(einstellungen);
  tafel.append(einstellungenZeile);

  // Wo die Panels liegen.
  //
  // Zwei Knöpfe statt eines Umschalters, aus demselben Grund wie überall:
  // Ein Umschalter müsste sagen, was er ist oder was er tut, und beides
  // zugleich ist zweideutig.
  const lagegruppe = document.createElement('div');
  lagegruppe.className = 'panelmenue-modus';
  lagegruppe.setAttribute('role', 'group');
  lagegruppe.setAttribute('aria-label', 'Wo die Panels liegen');

  const lageTitel = document.createElement('span');
  lageTitel.className = 'panelmenue-titel';
  lageTitel.textContent = 'Lage';
  lagegruppe.append(lageTitel);

  for (const [modus, wort, erklaerung] of [
    [LAYOUTMODUS.RASTER, 'Raster', 'Feste Anordnung — nie Überlappung, nie Lücke'],
    [LAYOUTMODUS.FREI, 'frei', 'Jedes Panel am Kopf verschieben, an der Ecke unten rechts grösser ziehen'],
  ]) {
    const knopf = document.createElement('button');
    knopf.type = 'button';
    knopf.className = 'panelmenue-knopf';
    knopf.dataset.layoutmodus = modus;
    knopf.textContent = wort;
    knopf.title = erklaerung;
    knopf.addEventListener('click', () => setzeModus(modus));
    lagegruppe.append(knopf);
  }
  tafel.append(lagegruppe);

  // Steht im Panel-Menü und nicht in der Technik-Tafel, weil es dieselbe
  // Frage ist wie „welche Panels sehe ich" — nur eine Stufe davor. Ein Ort
  // für Entscheidungen, nicht sieben.
  if (kanalGrenze > 1) {
    const kanalzeile = document.createElement('div');
    kanalzeile.className = 'panelmenue-modus';

    const kanalTitel = document.createElement('label');
    kanalTitel.className = 'panelmenue-titel';
    kanalTitel.htmlFor = 'panel-kanaele';
    kanalTitel.textContent = 'Kanäle';
    kanalzeile.append(kanalTitel);

    const wahl = document.createElement('select');
    wahl.id = 'panel-kanaele';
    wahl.className = 'panelmenue-wahl';
    for (let n = 1; n <= kanalGrenze; n++) {
      const o = document.createElement('option');
      o.value = String(n);
      o.textContent = String(n);
      wahl.append(o);
    }
    wahl.value = String(deckKuerzel.length);
    // `change` und nicht `input`: Mit den Pfeiltasten durch die Liste zu
    // gehen würde sonst bei jedem Zwischenschritt Decks entladen.
    wahl.addEventListener('change', () => kanalWunsch(Number(wahl.value)));
    kanalzeile.append(wahl);

    const hinweis = document.createElement('p');
    hinweis.className = 'panelmenue-hinweis';
    hinweis.textContent =
      'Weniger Kanäle entladen Decks samt Track und Hotcues.';
    kanalzeile.append(hinweis);

    tafel.append(kanalzeile);
  }

  // Welche Zeilenform das Pult nimmt.
  //
  // 7/2/7 ist eine wählbare Variante.
  const pultVorlagen = dreiReihenVorlagen(deckKuerzel.length);
  if (pultVorlagen.length > 1) {
    const vorlagenzeile = document.createElement('div');
    vorlagenzeile.className = 'panelmenue-modus';
    vorlagenzeile.setAttribute('role', 'group');
    vorlagenzeile.setAttribute('aria-label', 'Zeilenform des Pults');

    const vorlagenTitel = document.createElement('span');
    vorlagenTitel.className = 'panelmenue-titel';
    vorlagenTitel.textContent = 'Pult';
    vorlagenzeile.append(vorlagenTitel);

    const stellungen = [
      [PULTVORLAGE.AUTO, 'automatisch', 'Die Breite entscheidet'],
      ...pultVorlagen.map((v) => [
        vorlagenName(v),
        vorlagenName(v),
        `Oben und unten ${v.spalten} Decks, in der Mitte ${v.mitte} plus Mixer und Master`,
      ]),
    ];
    for (const [wert, wort, erklaerung] of stellungen) {
      const knopf = document.createElement('button');
      knopf.type = 'button';
      knopf.className = 'panelmenue-knopf';
      knopf.dataset.pultvorlage = wert;
      knopf.textContent = wort;
      knopf.setAttribute('aria-label', `Zeilenform ${wort}: ${erklaerung}`);
      knopf.addEventListener('click', () => setzePultVorlage(wert));
      vorlagenzeile.append(knopf);
    }

    const vorlagenHinweis = document.createElement('p');
    vorlagenHinweis.className = 'panelmenue-hinweis';
    vorlagenHinweis.textContent =
      'Oben und unten gleich viele Decks, in der Mitte Mixer und Master. '
      + 'Eine gewählte Form gilt auch, wenn die Decks dafür schmaler werden — '
      + 'sie sagen es dann selbst im Kachelkopf.';
    vorlagenzeile.append(vorlagenHinweis);

    tafel.append(vorlagenzeile);
  }

  // Zwei Zustände, deshalb zwei Knöpfe nebeneinander statt eines Umschalters: Ein
  // Umschalter müsste sagen, was er ist oder was er tut, und beides zugleich ist
  // zweideutig (derselbe Grund wie beim Thema-Knopf).
  const modusgruppe = document.createElement('div');
  modusgruppe.className = 'panelmenue-modus';
  modusgruppe.setAttribute('role', 'group');
  modusgruppe.setAttribute('aria-label', 'Tafeln unter dem Pult');

  const modusTitel = document.createElement('span');
  modusTitel.className = 'panelmenue-titel';
  modusTitel.textContent = 'Tafeln';
  modusgruppe.append(modusTitel);

  for (const [modus, wort, erklaerung] of [
    [TAFELMODUS.REITER, 'einzeln', 'Eine Tafel, gewählt über das Reiterband'],
    [TAFELMODUS.NEBENEINANDER, 'nebeneinander', 'Alle gewählten Tafeln gleichzeitig'],
  ]) {
    const knopf = document.createElement('button');
    knopf.type = 'button';
    knopf.className = 'panelmenue-knopf';
    knopf.dataset.tafelmodus = modus;
    knopf.textContent = wort;
    knopf.title = erklaerung;
    knopf.addEventListener('click', () => setzeTafelmodus(modus));
    modusgruppe.append(knopf);
  }
  tafel.append(modusgruppe);

  // Welche Leiste über den Tafeln steht. Zwei Knöpfe wie beim Tafelmodus; Vorgabe
  // ist das Reiterband.
  const leistengruppe = document.createElement('div');
  leistengruppe.className = 'panelmenue-modus';
  leistengruppe.setAttribute('role', 'group');
  leistengruppe.setAttribute('aria-label', 'Leiste über den Tafeln');
  const leistenTitel = document.createElement('span');
  leistenTitel.className = 'panelmenue-titel';
  leistenTitel.textContent = 'Leiste';
  leistengruppe.append(leistenTitel);
  for (const [wert, wort, erklaerung] of [
    [LEISTE.REITER, 'Reiterband', 'Die Knöpfe der sieben Bereiche'],
    [LEISTE.BLATT, 'Blattleiste', 'Ein Chip je Kachel auf dem Blatt, dahinter die Ablage; Chips lassen sich aufs Blatt ziehen'],
  ]) {
    const knopf = document.createElement('button');
    knopf.type = 'button';
    knopf.className = 'panelmenue-knopf';
    knopf.dataset.leiste = wert;
    knopf.textContent = wort;
    knopf.title = erklaerung;
    knopf.addEventListener('click', () => setzeLeiste(wert));
    leistengruppe.append(knopf);
  }
  tafel.append(leistengruppe);

  // Benannte Layouts.
  const layoutgruppe = document.createElement('div');
  layoutgruppe.className = 'panelmenue-modus panelmenue-layouts';
  layoutgruppe.setAttribute('role', 'group');
  layoutgruppe.setAttribute('aria-label', 'Benannte Layouts');

  const layoutTitel = document.createElement('span');
  layoutTitel.className = 'panelmenue-titel';
  layoutTitel.textContent = 'Layouts';
  layoutgruppe.append(layoutTitel);

  const meldung = document.createElement('p');
  meldung.className = 'panelmenue-hinweis';
  meldung.id = 'panel-layout-meldung';
  // `role="status"` und nicht `alert`: Es ist eine Quittung, keine Warnung.
  meldung.setAttribute('role', 'status');

  const wahl = document.createElement('select');
  wahl.id = 'panel-layout-wahl';
  wahl.className = 'panelmenue-wahl';
  wahl.setAttribute('aria-label', 'Gespeichertes Layout laden');

  const nameFeld = document.createElement('input');
  nameFeld.type = 'text';
  nameFeld.id = 'panel-layout-name';
  nameFeld.className = 'panelmenue-name';
  nameFeld.maxLength = MAX_NAME;
  nameFeld.placeholder = 'Name';
  nameFeld.setAttribute('aria-label', 'Name des Layouts');

  /** Füllt die Liste aus der Ablage und hält den Platzhalter oben. */
  const wahlFuellen = () => {
    const namen = layoutNamen();
    const platzhalter = document.createElement('option');
    platzhalter.value = '';
    platzhalter.textContent = namen.length ? 'laden …' : 'noch keines';
    wahl.replaceChildren(platzhalter);
    for (const n of namen) {
      const o = document.createElement('option');
      o.value = n;
      o.textContent = n;
      wahl.append(o);
    }
    wahl.disabled = namen.length === 0;
    wahl.value = '';
  };
  wahlFuellen();

  wahl.addEventListener('change', () => {
    const gewaehlt = wahl.value;
    if (!gewaehlt) return;
    const ok = layoutLaden(gewaehlt);
    // Der Name bleibt im Feld stehen: Wer ein Layout lädt, verstellt meist
    // etwas und speichert es unter demselben Namen zurück.
    nameFeld.value = gewaehlt;
    meldung.textContent = ok
      ? `„${gewaehlt}" geladen.`
      : `„${gewaehlt}" gibt es nicht mehr.`;
    wahlFuellen();
  });

  const speichern = document.createElement('button');
  speichern.type = 'button';
  speichern.className = 'panelmenue-knopf';
  speichern.id = 'panel-layout-speichern';
  speichern.textContent = 'speichern';
  speichern.title = 'Die jetzige Anordnung unter diesem Namen ablegen';
  speichern.addEventListener('click', () => {
    const ergebnis = layoutSpeichern(nameFeld.value);
    meldung.textContent = ergebnis.ok
      ? `„${ergebnis.name}" ${ergebnis.grund}.`
      : ergebnis.grund;
    if (ergebnis.ok) wahlFuellen();
  });

  const loeschen = document.createElement('button');
  loeschen.type = 'button';
  loeschen.className = 'panelmenue-knopf';
  loeschen.id = 'panel-layout-loeschen';
  loeschen.textContent = 'löschen';
  loeschen.title = 'Das Layout mit diesem Namen aus der Ablage nehmen';
  loeschen.addEventListener('click', () => {
    const name = nameFeld.value.trim();
    if (!name) {
      meldung.textContent = 'Zum Löschen erst ein Layout laden oder den Namen eintippen.';
      return;
    }
    meldung.textContent = layoutLoeschen(name).grund;
    wahlFuellen();
    rueckwegZeigen();
  });

  // Der Rückweg von Laden und Löschen: ein Knopf, der sagt, was er zurückbringt.
  const rueckwegKnopf = document.createElement('button');
  rueckwegKnopf.type = 'button';
  rueckwegKnopf.className = 'panelmenue-knopf';
  rueckwegKnopf.id = 'panel-layout-rueckweg';
  rueckwegKnopf.hidden = true;
  const rueckwegZeigen = () => {
    const r = layoutRueckwegStand();
    const text = !r ? '' : r.art === 'laden' ? 'vorige Anordnung zurück'
      : r.art === 'holen' ? 'Ablage vor dem Holen zurück' : `„${r.name}" zurückholen`;
    if (rueckwegKnopf.textContent !== text) rueckwegKnopf.textContent = text;
    rueckwegKnopf.hidden = !r;
  };
  rueckwegKnopf.addEventListener('click', () => {
    meldung.textContent = layoutRueckwegAnwenden().grund;
    wahlFuellen();
    rueckwegZeigen();
  });
  wahl.addEventListener('change', rueckwegZeigen);

  // Die ausdrückliche Sicherung im Datenordner der Engine: alle benannten Layouts
  // und die Pinnwand-Karten in einer Datei, und zurück.
  const sicherungsKnopf = (id, wort, erklaerung, tat) => {
    const k = document.createElement('button');
    k.type = 'button';
    k.className = 'panelmenue-knopf';
    k.id = id;
    k.textContent = wort;
    k.title = erklaerung;
    k.addEventListener('click', async () => {
      if (!sicherungsweg) {
        meldung.textContent = 'Der Datenordner ist von hier nicht erreichbar.';
        return;
      }
      k.disabled = true;
      meldung.textContent = 'Datenordner …';
      try {
        const ergebnis = await sicherungsweg[tat]();
        meldung.textContent = ergebnis.grund;
      } catch (fehler) {
        meldung.textContent = `Datenordner nicht erreicht: ${fehler?.message ?? fehler}`;
      } finally {
        k.disabled = false;
      }
      wahlFuellen();
      rueckwegZeigen();
    });
    return k;
  };
  const imOrdner = sicherungsKnopf('panel-layout-sichern-ordner', 'im Datenordner sichern',
    'Alle benannten Layouts und die Pinnwand in den Datenordner der Engine schreiben (ersetzt die vorige Sicherung)',
    'sichern');
  const ausOrdner = sicherungsKnopf('panel-layout-holen-ordner', 'aus dem Datenordner holen',
    'Layouts und Pinnwand aus dem Datenordner übernehmen — die Ablage von vorher bleibt als Rückweg',
    'holen');

  layoutgruppe.append(wahl, nameFeld, speichern, loeschen, rueckwegKnopf, imOrdner, ausOrdner, meldung);
  tafel.append(layoutgruppe);

  const reihe = document.createElement('div');
  reihe.className = 'panelmenue-reihe';

  const alles = document.createElement('button');
  alles.type = 'button';
  alles.className = 'panelmenue-knopf';
  alles.id = 'panel-alles';
  alles.textContent = 'Alles zeigen';
  alles.title = 'Jedes Panel gleichzeitig — wie an einem echten Mischpult';
  alles.addEventListener('click', () => alleZeigen());

  // Vollansicht. Neben „Alles zeigen", weil beide dieselbe Frage beantworten — nur
  // beantwortet diese sie ganz: eingeblendet und zu sehen.
  const voll = document.createElement('button');
  voll.type = 'button';
  voll.className = 'panelmenue-knopf';
  voll.id = 'panel-vollansicht';
  voll.textContent = 'Vollansicht';
  voll.title = 'Jedes Panel gleichzeitig, verkleinert bis alles hineinpasst — Esc führt zurück';
  voll.addEventListener('click', () => {
    vollansicht(true);
    const menue = document.getElementById('panelmenue');
    // Und der Fokus wandert VORHER auf den Griff.
    if (menue instanceof HTMLDetailsElement) {
      if (menue.contains(document.activeElement)) griff.focus();
      menue.open = false;
    }
  });

  const zurueck = document.createElement('button');
  zurueck.type = 'button';
  zurueck.className = 'panelmenue-knopf';
  zurueck.id = 'panel-vorgabe';
  zurueck.textContent = 'Vorgabe';
  zurueck.title = 'Zurück zur Anordnung, mit der HADES startet';
  zurueck.addEventListener('click', () => zuruecksetzen());

  // Der Weg in den Anordnen-Modus.
  //
  // Ein eigener Knopf und kein Dauerzustand: Das Lineal, die Kachelrahmen und die
  // Zellenangaben sind Werkzeug, nicht Pult.
  const ordnen = document.createElement('button');
  ordnen.type = 'button';
  ordnen.className = 'panelmenue-knopf';
  ordnen.id = 'panel-anordnen';
  ordnen.textContent = 'Anordnen';
  ordnen.title = 'Lineal und Rahmen einblenden — hier bestimmst du das Raster';
  ordnen.setAttribute('aria-pressed', String(document.body.dataset.anordnen === 'true'));
  ordnen.addEventListener('click', () => {
    const an = beiAnordnen?.() ?? false;
    ordnen.setAttribute('aria-pressed', String(an));
  });

  reihe.append(alles, voll, ordnen, zurueck);
  tafel.append(reihe);
  menue.append(tafel);

  const thema = leiste.querySelector('.thema-knopf');
  if (thema) leiste.insertBefore(menue, thema);
  else leiste.append(menue);

  // Klick nach draussen schliesst. `<details>` macht das von sich aus
  // nicht, und ein Menü, das offen stehen bleibt, verdeckt das Pult.
  document.addEventListener('pointerdown', (ereignis) => {
    if (!menue.open) return;
    if (ereignis.target instanceof Node && menue.contains(ereignis.target)) return;
    menue.open = false;
  });
  menue.addEventListener('keydown', (ereignis) => {
    if (ereignis.key === 'Escape') {
      menue.open = false;
      griff.focus();
    }
  });

  // Ein frisch gebautes Menue traegt noch kein `aria-pressed`: Die Knoepfe oben
  // bekommen es nicht beim Bauen, sondern von `menueSpiegeln`.
  menueSpiegeln();
}

// ── Start ────────────────────────────────────────────────────────────────

/**
 * Meldet ein Panel an: Element merken, Kopf anhängen.
 *
 * Idempotent. Ein Deck, das schon einen Kopf trägt, bekommt keinen zweiten —
 * `setzeDecks` läuft bei jeder Änderung der Kanalzahl über alle Decks, und
 * ohne diese Prüfung hätte Deck A nach drei Wechseln vier Köpfe.
 *
 * @param {{id: string, titel: string, wahl: string}} panel
 */
function richteEin(panel) {
  const el = document.querySelector(panel.wahl);
  if (!(el instanceof HTMLElement)) return;
  elemente.set(panel.id, el);
  el.dataset.panel = panel.id;
  if (!el.querySelector(':scope > .panel-kopf')) {
    el.prepend(kopfBauen(panel));
  }
  // Die Karte sagt selbst, dass sie einen Kopf trägt.
  el.classList.add('mit-panelkopf');
}

/**
 * Ein Wiedererkennungszeichen für ein Element im Panel-Menü.
 *
 * Nicht die Position in der Reihe. Die `data-`-Attribute dagegen sind der Zustand
 * selbst und überstehen den Neubau.
 *
 * @param {Element | null} el
 * @returns {string} leer, wenn das Element nichts Wiedererkennbares trägt
 */
function menueMarke(el) {
  if (!(el instanceof HTMLElement)) return '';
  if (el.id) return '#' + el.id;
  const merkmale = Object.entries(el.dataset)
    .map(([schluessel, wert]) => schluessel + '=' + wert)
    .sort()
    .join(',');
  return merkmale ? el.tagName + '[' + merkmale + ']' : '';
}

/**
 * Baut das Menü neu, nachdem sich die Kanalzahl geändert hat.
 *
 * Neu bauen statt nachpflegen: Das Menü ist eine Liste aus dem Zustand, und
 * eine Liste aus dem Zustand baut man neu. Nachpflegen hiesse, jede
 * Änderung zweimal zu beschreiben — einmal im Zustand und einmal im DOM.
 */
function menueNeuBauen() {
  if (EINZELFENSTER) return;
  const offen = document.getElementById('panelmenue');
  const warOffen = offen instanceof HTMLDetailsElement && offen.open;
  const hatteFokus = offen instanceof HTMLElement && offen.contains(document.activeElement);
  const marke = hatteFokus ? menueMarke(document.activeElement) : '';
  offen?.remove();
  menueBauen();
  const neu = document.getElementById('panelmenue');
  if (!(neu instanceof HTMLDetailsElement)) return;
  if (warOffen) neu.open = true;
  if (!hatteFokus) return;

  // Ein zugeklapptes `details` versteckt seinen Inhalt; ein `focus()` darauf
  // ginge ins Leere. Dann ist der Griff das Ziel.
  const ziel = warOffen && marke
    ? [...neu.querySelectorAll('*')].find((e) => menueMarke(e) === marke)
    : null;
  const summary = neu.querySelector('summary');
  if (ziel instanceof HTMLElement) ziel.focus();
  else if (summary instanceof HTMLElement) summary.focus();
}

/**
 * Baut das Panel-System auf.
 *
 * Muss laufen, nachdem `index.js` die Decks montiert hat.
 *
 * @param {() => void} [aenderungsmelder] Wird nach jeder Änderung gerufen.
 */
export function starte(aenderungsmelder) {
  if (typeof aenderungsmelder === 'function') beiAenderung = aenderungsmelder;
  gestartet = true;

  for (const panel of panelListe()) richteEin(panel);

  if (EINZELFENSTER) {
    // Ein Einzelfenster hat einen Auftrag und merkt sich nichts. Weder `lies()` noch
    // `schreibe()` laufen — sonst überschriebe das Zweitfenster das Layout des
    // Hauptfensters, und beim nächsten Start wäre dort nur noch der Mixer.
    for (const p of panelListe()) layout.sichtbar[p.id] = p.id === EINZELFENSTER;
    layout.tafelmodus = TAFELMODUS.NEBENEINANDER;
    // Ein Einzelfenster zeigt genau ein Panel und ist selbst schon frei
    // platzierbar - vom Fenstermanager des Betriebssystems. Ein freier
    // Modus darin waere ein Fenster im Fenster.
    layout.modus = LAYOUTMODUS.RASTER;
    document.body.dataset.einzelfenster = EINZELFENSTER;

    // Der Fenstertitel ist die Beschriftung auf der Taskleiste. Ohne ihn
    // heissen fünf Fenster gleich, und man sucht das richtige durch
    // Anklicken.
    const panel = panelListe().find((p) => p.id === EINZELFENSTER);
    if (panel) document.title = `${panel.titel} — DJ HADES`;

    // Kein Panel-Menü: Wer hier Panels umschaltet, verstellt ein Fenster,
    // das für genau eines gedacht ist.
    anwenden();
    return;
  }

  lies();

  blatt = blattLesen();
  // Wer mit vier Kanaelen aufhoert und neu startet, faende sonst dieselbe Unordnung
  // wieder vor.
  ordneDecks();
  blattAnwenden();
  blattSchreiben();
  menueBauen();

  // Der Notausgang. Am `window` und in der Erfassungsphase (`true`).
  window.addEventListener('keydown', (e) => {
    if (!e.ctrlKey || !e.altKey) return;
    // Strg+Alt+G raeumt die Tafeln auf. Dieselbe Erfassungsphase wie der Notausgang,
    // aus demselben Grund.
    if (e.key === 'g' || e.key === 'G') {
      e.preventDefault();
      ordneTafeln();
      return;
    }
    // Strg+Alt+V schiebt zusammen, ohne die Anordnung wegzuwerfen.
    // Dieselbe Erfassungsphase, derselbe Grund.
    if (e.key === 'v' || e.key === 'V') {
      e.preventDefault();
      zusammenschieben();
      return;
    }
    if (e.key !== '0') return;
    e.preventDefault();
    notausgang();
    // Keine Textmeldung: Das sichtbare Umspringen der ganzen Anordnung ist
    // die Antwort, und zwar eine unuebersehbare. Ein Satz daneben waere
    // Laerm ueber etwas, das man gerade selbst gesehen hat.
  }, true);
  // Die Bibliothek wird angeheftet oder geloest: `bib-dock.js` meldet beides als
  // Ereignis am Dokument - ein Ereignis statt eines Imports, dieses Modul kennt das
  // Anheften sonst nicht. Die Tafeln ihrer Zeile nehmen dann die Breite, die sie
  // freigibt, oder geben sie zurueck (`blattAnwenden`, nur Darstellung).
  document.addEventListener?.('hades-bib-dock-lage', () => blattAnwenden());
  anwenden();
}
