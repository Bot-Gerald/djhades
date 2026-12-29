// Das Deckband der Schnittseite.
//
// Dieselben Decks, eine andere Ansicht: Was man hier mit Sequenzern und Decks
// tut, gilt auch im Pult.

import {
  DECK_KUERZEL, Grenzen, deckName, play, pause, stop, setDeckGain, seqStart, seqStop,
} from './protocol.js';
// Ein `seq*`-Befehl ohne Adresse trifft den globalen Sequenzer. Hier ist
// immer genau ein Deck gemeint, also geht jeder durch dieselbe Tuer wie im
// Pult — eine zweite Stelle, die `seqDeck` von Hand anhaengt, waere die
// zweite Wahrheit darueber, welcher Sequenzer gemeint ist.
import { adressiereSeq } from './seq-adresse.js';
// Dieselbe Dezibel-Schreibweise und dieselbe Skala wie ueberall. `dbText`
// schreibt deutsches Komma und echtes Minus, `Pegelanzeige` rechnet linear nach
// Anteil.
import { dbText, Pegelanzeige } from './pegel.js';
// Dieselbe Deckliste fuer die Piano-Roll. Sie braucht fuer ihr Ziel-Menue
// genau die Decks, die dieses Band schon zaehlt — und die Laenge von `decks[]` ist
// die Kanalzahl.
import { pianoRollDecks } from './piano-roll.js';

/** Woran sich das Band erinnert: auf oder zu. */
const SCHLUESSEL = 'hades-schnitt-decks';

const PLAY_ZEICHEN = '\u25B6'; // Dreieck nach rechts
const PAUSE_ZEICHEN = '\u275A\u275A'; // zwei Balken
const STOPP_ZEICHEN = '\u25A0'; // Quadrat

const el = {
  band: document.getElementById('schnitt-decks'),
  zeilen: document.getElementById('schnitt-decks-zeilen'),
  knopf: document.getElementById('schnitt-decks-knopf'),
};

/** Deck-Kuerzel → die Elemente seiner Zeile. Gebaut in `baueZeilen`. */
const zeilen = new Map();

/** Deck-Kuerzel → Name und Dauer aus `trackLoaded`. */
const tracks = new Map();

/** Was `ruesteDecks` hereingibt: Senden und Nummernvergabe. */
let haken = null;

/**
 * Sekunden als `m:ss`.
 *
 * Eine eigene kleine Funktion und kein Import: Die Schnittseite rechnet
 * sonst in Takten, und die Zeitanzeige des Abspielkopfs hat ein anderes
 * Format (Takt und Sekunde nebeneinander). Vier Zeilen sind billiger als
 * eine geteilte Funktion mit zwei Bedeutungen.
 *
 * @param {number} sekunden
 */
function zeit(sekunden) {
  const s = Number.isFinite(sekunden) && sekunden > 0 ? sekunden : 0;
  const min = Math.floor(s / 60);
  const rest = Math.floor(s % 60);
  return `${min}:${String(rest).padStart(2, '0')}`;
}

/** Schickt einen fertigen Befehl, sofern die Verbindung schon steht. */
function schicke(mach) {
  if (!haken) return;
  const befehl = mach(haken.naechsteId());
  if (befehl) haken.sende(befehl);
}

/**
 * Baut eine Zeile — einmal je Kanal, nie je Bericht.
 *
 * @param {string} deck Kuerzel `a` … `p`
 */
function baueZeile(deck) {
  const name = deckName(deck);
  const wurzel = document.createElement('div');
  wurzel.className = 'schnitt-decks-zeile';
  wurzel.dataset.deck = deck;

  const kuerzel = document.createElement('span');
  kuerzel.className = 'schnitt-decks-kuerzel';
  kuerzel.textContent = name;
  wurzel.append(kuerzel);

  // `aria-label` und kein `title`: Eine Sprechblase ueber einem Knopf, den man
  // alle paar Sekunden drueckt, verdeckt genau die Zeile, die man lesen will.
  const spielen = document.createElement('button');
  spielen.type = 'button';
  spielen.className = 'ansicht-knopf schnitt-decks-knopf-klein';
  spielen.textContent = PLAY_ZEICHEN;
  spielen.setAttribute('aria-label', `Deck ${name} abspielen oder anhalten`);
  // Eine Kennung fuer die Probe. Ein Attributwert aus Buchstaben laesst sich ohne
  // Anfuehrungszeichen selektieren.
  spielen.dataset.rolle = 'play';
  spielen.addEventListener('click', () => {
    const laeuft = wurzel.dataset.laeuft === 'true';
    schicke((id) => (laeuft ? pause(id, deck) : play(id, deck)));
  });
  wurzel.append(spielen);

  const stopp = document.createElement('button');
  stopp.type = 'button';
  stopp.className = 'ansicht-knopf schnitt-decks-knopf-klein';
  stopp.textContent = STOPP_ZEICHEN;
  stopp.setAttribute('aria-label', `Deck ${name} anhalten und an den Anfang`);
  stopp.dataset.rolle = 'stopp';
  stopp.addEventListener('click', () => schicke((id) => stop(id, deck)));
  wurzel.append(stopp);

  // Der Deck-Sequenzer. Sichtbar nur, solange das Deck auf `sequenzer` steht - ein
  // Knopf fuer etwas, das gerade nicht existiert, waere ein Griff ohne Gegenstand.
  const seq = document.createElement('span');
  seq.className = 'schnitt-decks-seq';
  seq.hidden = true;
  const seqText = document.createElement('span');
  seqText.className = 'schnitt-decks-seq-text';
  seqText.textContent = 'Muster 1';
  const seqKnopf = document.createElement('button');
  seqKnopf.type = 'button';
  seqKnopf.className = 'ansicht-knopf schnitt-decks-knopf-klein';
  seqKnopf.textContent = PLAY_ZEICHEN;
  seqKnopf.setAttribute('aria-label', `Sequenzer von Deck ${name} starten oder anhalten`);
  seqKnopf.dataset.rolle = 'seq';
  seqKnopf.addEventListener('click', () => {
    const laeuft = seq.dataset.laeuft === 'true';
    schicke((id) => adressiereSeq(laeuft ? seqStop(id) : seqStart(id), deck));
  });
  seq.append(seqText, seqKnopf);
  wurzel.append(seq);

  const titel = document.createElement('span');
  titel.className = 'schnitt-decks-titel';
  titel.textContent = 'leer';
  wurzel.append(titel);

  const uhr = document.createElement('span');
  uhr.className = 'schnitt-decks-zeit';
  uhr.textContent = '0:00 / 0:00';
  wurzel.append(uhr);

  // Derselbe Balken wie im Pult: `.pegel` samt `.pegel-rms` und
  // `.pegel-spitze` stehen in `index.css`, das diese Seite ohnehin laedt.
  const pegel = document.createElement('div');
  pegel.className = 'pegel schnitt-decks-pegel';
  const rms = document.createElement('div');
  rms.className = 'pegel-rms';
  const spitze = document.createElement('div');
  spitze.className = 'pegel-spitze';
  pegel.append(rms, spitze);
  wurzel.append(pegel);

  const fader = document.createElement('input');
  fader.type = 'range';
  // `schieber` aus dem Haus, nicht ein eigener Regler. Bahn, Kappe und
  // Fokusring kommen damit aus `index.css` — ein „schoenerer" Fader nur fuer
  // diese Zeile haette ein anderes Anfassgefuehl als jeder andere im Projekt.
  fader.className = 'schieber schnitt-decks-fader';
  fader.min = String(Grenzen.GAIN_DB_MIN);
  fader.max = String(Grenzen.GAIN_DB_MAX);
  fader.step = '0.1';
  fader.value = '0';
  fader.setAttribute('aria-label', `Kanalfader Deck ${name}, Dezibel`);
  const db = document.createElement('span');
  db.className = 'schnitt-decks-db';
  db.textContent = dbText(0);
  fader.addEventListener('input', () => {
    const wert = Number(fader.value);
    db.textContent = dbText(wert);
    schicke((id) => setDeckGain(id, deck, wert));
  });
  wurzel.append(fader, db);

  return {
    wurzel,
    titel,
    uhr,
    spielen,
    fader,
    db,
    seq,
    seqText,
    seqKnopf,
    anzeige: new Pegelanzeige({ rms, spitze, zahl: null, clip: null }),
  };
}

/**
 * Stellt so viele Zeilen her, wie der Bericht Kanaele traegt.
 *
 * Die Laenge von `decks[]` ist die Kanalzahl — es gibt kein eigenes Feld
 * dafuer, und ein geratener Startwert waere ein Glaube.
 *
 * @param {string[]} decks
 */
function baueZeilen(decks) {
  if (!el.zeilen) return;
  const gleich = decks.length === zeilen.size
    && decks.every((d) => zeilen.has(d));
  if (gleich) return;
  zeilen.clear();
  el.zeilen.replaceChildren();
  for (const deck of decks) {
    const zeile = baueZeile(deck);
    zeilen.set(deck, zeile);
    el.zeilen.append(zeile.wurzel);
  }
}

/**
 * Ob das Band offen ist. Ohne Speicherstand: zu.
 *
 * Wer das Band schon einmal geöffnet („auf“) oder geschlossen („zu“) hat, behält seinen gespeicherten Stand.
 */
function istAuf() {
  try {
    return localStorage.getItem(SCHLUESSEL) === 'auf';
  } catch {
    // Privater Modus oder abgeschaltete Speicherung — dann eben zu.
    return false;
  }
}

/**
 * Klappt das Band auf oder zu.
 *
 * Zugeklappt nimmt es der Zeitachse keinen einzigen Pixel — `hidden` nimmt den
 * ganzen Abschnitt aus dem Fluss, und der Griff dafuer steht im Werkzeugband, das
 * seine 28 px ohnehin schon hat.
 *
 * @param {boolean} auf
 * @param {boolean} merken
 */
function schalte(auf, merken = true) {
  if (el.band) el.band.hidden = !auf;
  if (el.knopf) {
    el.knopf.setAttribute('aria-expanded', String(auf));
    el.knopf.setAttribute(
      'aria-label',
      auf ? 'Deckband einklappen' : 'Deckband ausklappen — dieselben Decks wie im Pult',
    );
  }
  if (!merken) return;
  try {
    localStorage.setItem(SCHLUESSEL, auf ? 'auf' : 'zu');
  } catch {
    // Wie oben: kein Grund fuer einen Fehler, nur fuer ein kuerzeres Gedaechtnis.
  }
}

el.knopf?.addEventListener('click', () => {
  schalte(el.knopf.getAttribute('aria-expanded') !== 'true');
  el.knopf.blur();
});

schalte(istAuf(), false);

/**
 * Nimmt einen Statusbericht entgegen — zehnmal je Sekunde.
 *
 * @param {{decks?: Array<Record<string, unknown>>}} bericht
 */
export function zeigeDecks(bericht) {
  const liste = Array.isArray(bericht?.decks) ? bericht.decks : [];
  const kuerzel = liste.map((d) => String(d.deck ?? ''));
  baueZeilen(kuerzel);
  // Zehnmal je Sekunde gerufen; `pianoRollDecks` baut nur, wenn sich die
  // Liste wirklich geaendert hat - wie `baueZeilen` darueber.
  pianoRollDecks(kuerzel);
  for (const d of liste) {
    const zeile = zeilen.get(String(d.deck ?? ''));
    if (!zeile) continue;
    const laeuft = d.laeuft === true;
    zeile.wurzel.dataset.laeuft = String(laeuft);
    zeile.spielen.textContent = laeuft ? PAUSE_ZEICHEN : PLAY_ZEICHEN;
    zeile.spielen.setAttribute('aria-pressed', String(laeuft));

    const track = tracks.get(String(d.deck ?? ''));
    // `hatTrack` kommt aus dem Callback und laeuft `trackLoaded` nach. Der Name ist
    // deshalb die fuehrende Quelle: Wer ihn hat, hat einen Track.
    const titel = track?.name ? String(track.name) : '';
    if (zeile.titel.textContent !== (titel || 'leer')) {
      zeile.titel.hadesName = !!titel; zeile.titel.textContent = titel || 'leer';
      zeile.titel.dataset.leer = String(!titel);
    }
    const dauer = Number(d.dauerS) || 0;
    const stand = `${zeit(Number(d.positionS) || 0)} / ${zeit(dauer)}`;
    if (zeile.uhr.textContent !== stand) zeile.uhr.textContent = stand;

    zeile.anzeige.aktualisiere(
      /** @type {{spitze: number, rms: number, gehalten: number}|null} */
      (d.pegel ?? null),
    );

    // Der Regler wird nicht gezogen, waehrend jemand ihn haelt. Der Bericht traegt
    // den Kanalfader ohnehin nicht (er steht in `einstellungen.mischung`).

    const seq = d.inhalt === 'sequenzer' ? d.sequenzer : null;
    zeile.seq.hidden = !seq;
    if (seq) {
      const seqLaeuft = seq.laeuft === true;
      zeile.seq.dataset.laeuft = String(seqLaeuft);
      zeile.seqKnopf.textContent = seqLaeuft ? PAUSE_ZEICHEN : PLAY_ZEICHEN;
      zeile.seqKnopf.setAttribute('aria-pressed', String(seqLaeuft));
      // `platz` ist der bearbeitete Platz, `klingt` der, der gerade laeuft.
      // Ohne Kette sind beide gleich; steht eine Kette, sagt die Zeile
      // beides — eine Zahl allein waere hier zweideutig.
      const platz = (Number(seq.platz) || 0) + 1;
      const klingt = (Number(seq.klingt) || 0) + 1;
      const text = klingt === platz ? `Muster ${platz}` : `Muster ${platz} · klingt ${klingt}`;
      if (zeile.seqText.textContent !== text) zeile.seqText.textContent = text;
    }
  }
}

/**
 * Merkt sich, was auf einem Deck liegt.
 *
 * Die Engine schickt `trackLoaded` nach `hello` unaufgefordert fuer
 * jedes belegte Deck (mit `id: 0`). Ohne das kennt ein Fenster, das sich
 * spaeter verbindet, den laufenden Track nicht — und genau das ist dieses
 * Fenster.
 *
 * @param {string} deck
 * @param {{name?: string, dauerS?: number}|null} track
 */
export function merkeTrack(deck, track) {
  const k = String(deck || '');
  if (!k) return;
  if (track && track.name) tracks.set(k, { name: String(track.name) });
  else tracks.delete(k);
}

/**
 * Uebernimmt die Kanalfader aus `einstellungen` oder `mischungGeaendert`.
 *
 * Nicht, waehrend jemand den Regler haelt.
 *
 * @param {{deckGainDb?: number[]}|null} mischung
 */
export function zeigeMischung(mischung) {
  const werte = Array.isArray(mischung?.deckGainDb) ? mischung.deckGainDb : null;
  if (!werte) return;
  for (const [deck, zeile] of zeilen) {
    // Ueber die Reihenfolge der Map zu zaehlen waere dieselbe Zahl mit einem zweiten
    // Bezugsrahmen — und der waere falsch, sobald ein Kanal fehlt.
    const wert = Number(werte[DECK_KUERZEL.indexOf(deck)]);
    if (!Number.isFinite(wert)) continue;
    if (document.activeElement === zeile.fader) continue;
    zeile.fader.value = String(wert);
    zeile.db.textContent = dbText(wert);
  }
}

/**
 * Haengt das Band an die Verbindung der Schnittseite.
 *
 * Zwei Haken und kein Zustand: Das Band schickt ueber `sende` und holt sich seine
 * Nummern ueber `naechsteId`. Ein eigener Zaehler waere eine zweite Nummernfolge
 * auf derselben Verbindung.
 *
 * @param {{sende: (befehl: object) => void, naechsteId: () => number}} h
 */
export function ruesteDecks(h) {
  haken = h;
}
