// Die Einstellungsseite des Pults.

import { EINSTELLUNGS_SEITEN, EINSTELLUNGS_ZIELE, einstellungsGuete, einstellungsTreffer } from './einstellungen-katalog.js';
import { Pegelanzeige } from './pegel.js';
import { symbol } from './symbole.js';
import { SCHNITT_FELDER, baueSchnittEinstellungsZeile } from './einstellungen-schnitt-felder.js';
import { erstelleZeilenRueckweg, rueckwegKnopfText } from './einstellungen-rueckweg.js';
import { verweisFuer, vorschlagFuer } from './einstellungen-verweise.js';
import { bauePlatzZeilen, platzBericht } from './einstellungen-platz.js';

const SEITEN = [...EINSTELLUNGS_SEITEN, { id: 'schnitt', name: 'Schnitt', symbol: 'klinge' },
  { id: 'speicherplatz', name: 'Speicherplatz', symbol: 'sichern' }];

/**
 * Die Zeile „was läuft“ einer Gerätekachel: Vorspann und Lampe je Zustand aus `wegBild`
 * (technik-bild.js). Der Text selbst kommt aus `geraeteZeile` (einstellungen-geraete.js), also aus
 * dem Statusbericht, nie aus der Wahl in der Liste.
 */
export const AKTIV_VORSPANN = Object.freeze({ an: 'Läuft: ', warnung: 'Läuft: ', fehler: 'Läuft nicht: ', aus: 'Aus', unbekannt: 'Unbekannt: ' });
export const AKTIV_LAMPE = Object.freeze({ an: 'gut', warnung: 'warnung', fehler: 'schlecht', aus: 'neutral', unbekannt: 'unbekannt' });

/** Der Satz einer Kachelzeile — reine Rechnung, damit die Probe ihn ohne Browser kennt. */
export function aktivSatz(bild) {
  if (!bild) return '';
  // Nur „Aus“: Was gewählt ist („kein Vorhören“, „kein Monitor“, „kein Eingang“), sagt die Liste direkt darunter.
  if (bild.zustand === 'aus') return 'Aus';
  if (bild.zustand === 'unbekannt') return 'Unbekannt: keine Verbindung zur Engine';
  return (AKTIV_VORSPANN[bild.zustand] ?? '') + bild.text;
}

/** Kompatibilität der reinen Suchrechnung mit älteren Zeileninventaren. */
const SCHNITT_ZEILE = Object.freeze({
  id: 'schnitt', bereich: 'bedienung', rang: 90, typ: 'aktion', symbol: 'klinge',
  name: 'Schnitt', untertitel: 'Raster, Zoom, Vorlauf, Slices',
});

/**
 * Ein kurzer Satz rechts neben der Bereichsüberschrift, wo der Bereich etwas
 * vorab sagen muss: Die Klangvorgaben gelten nur für Decks, die erst kommen
 * (laufende Decks übernehmen sie erst mit „Auf Vorgabe“ im Kanalzug).
 */
const KOPFHINWEIS = Object.freeze({ klang: 'Gilt für neue Decks' });

/** Zahl mit deutschem Komma. */
export function zahlText(n, stellen = 1) {
  return Number(n).toFixed(stellen).replace('.', ',');
}

/**
 * Die zwei Anzeigezeilen des Audio-Bereichs. Sie lesen nur den Statusbericht
 * (`status.audio`), nichts davon ist einstellbar: Die Puffergrösse wählt das Gerät,
 * nicht die Oberfläche. Eine Zahl mit Balken oder Punkt, nie ein Satz — der Punkt
 * sagt, ob eine Messung da ist, der Balken, wie viel von 100 ms die Verzögerung
 * ausmacht.
 */
export const ANZEIGEN = Object.freeze({
  puffer: {
    felder: [['frames', 'punkt'], ['ms', 'zahl']],
    lies(audio) {
      if (!audio) return { frames: { text: '—', zustand: 'unbekannt' }, ms: { text: '' } };
      return {
        frames: { text: audio.pufferFrames + ' Frames', zustand: 'gut' },
        ms: { text: zahlText(audio.periodeMs, 1) + ' ms' },
      };
    },
  },
  latenz: {
    felder: [['latenz', 'balken'], ['aussetzer', 'punkt']],
    lies(audio) {
      const ms = audio?.ausgabelatenzMs ?? 0;
      // `xruns` meldet die Tonkiste nur am Eingang; ob die Ausgabe leerlief, zählt der Callback selbst.
      const x = audio?.takt?.luecken2 ?? audio?.xruns ?? 0;
      return {
        latenz: ms > 0 ? { text: zahlText(ms, 1) + ' ms', anteil: ms / 100 } : { text: '—', anteil: 0 },
        aussetzer: audio
          ? { text: x === 1 ? '1 Aussetzer' : x + ' Aussetzer', zustand: x > 0 ? 'schlecht' : 'gut' }
          : { text: '—', zustand: 'unbekannt' },
      };
    },
  },
});

/**
 * Welche Zeilen die Seite zeigt — reine Rechnung, ohne DOM.
 *
 * Ohne Suchtext gilt der gewählte Bereich. Mit Suchtext zählt der Katalog (Name, Untertitel, Stichwörter, Bereich), über alle
 * Bereiche.
 *
 * @param {{id: string, bereich: string}[]} zeilen alle gebauten Zeilen
 * @param {string} suche
 * @param {string} bereich der gewählte Bereich
 * @param {(text: string, bereich: string) => {id: string, seite?: string, bereich: string}[]} [treffer]
 * @param {(ziel: object, text: string) => number} [guete] wie nah das Suchwort am Ziel liegt (kleiner ist naeher)
 * @returns {{gefiltert: boolean, sichtbar: Set<string>, zaehler: Map<string, number>, schnitt: object[], naehe: Map<string, number>}}
 * `naehe`: je sichtbarer Zeile die Naehe ihres besten Ziels. Die Sammelzeile Schnitt traegt die ihres besten Schnitt-Ziels.
 */
export function sichtbareZeilen(zeilen, suche, bereich, treffer = einstellungsTreffer, guete = einstellungsGuete) {
  const text = String(suche ?? '').trim();
  const zaehler = new Map();
  const naehe = new Map();
  if (!text) {
    const sichtbar = new Set(zeilen.filter((z) => z.bereich === bereich).map((z) => z.id));
    return { gefiltert: false, sichtbar, zaehler, schnitt: [], naehe };
  }
  // Auch die tatsaechlich gebauten Namen und Feldbeschriftungen muessen auffindbar
  // sein.
  const gefunden = [...new Map([...treffer(text, ''),
    ...einstellungsTreffer(text, '', zeilen.map(z => z.z).filter(Boolean).map(z => ({ ...z, bereich: z.suchBereich ?? z.bereich }))),
  ].map(z => [z.id, z])).values()];
  const ids = new Set(gefunden.map((z) => z.id));
  const schnitt = gefunden.filter((z) => z.seite === 'schnitt');
  if (schnitt.length && zeilen.some(z => z.id === SCHNITT_ZEILE.id)) ids.add(SCHNITT_ZEILE.id);
  const sichtbar = new Set(zeilen.filter((z) => ids.has(z.id)).map((z) => z.id));
  for (const z of zeilen) if (sichtbar.has(z.id)) zaehler.set(z.bereich, (zaehler.get(z.bereich) ?? 0) + 1);
  for (const z of gefunden) {
    const id = z.seite === 'schnitt' && !zeilen.some(zeile => zeile.id === z.id) ? SCHNITT_ZEILE.id : z.id;
    const g = guete(z, text);
    if (!naehe.has(id) || g < naehe.get(id)) naehe.set(id, g);
  }
  return { gefiltert: true, sichtbar, zaehler, schnitt, naehe };
}

/**
 * Hält fest, wo ein ausgeliehenes Element herkam.
 *
 * Eine Kommentarmarke an der alten Stelle und nicht „der nächste Nachbar“: Der
 * Nachbar kann selbst gerade unterwegs sein.
 *
 * @param {Document} doc
 */
export function erstelleLeihgaben(doc) {
  const marken = new Map();
  return {
    leihe(element, ziel) {
      if (!element || !ziel || marken.has(element) || !element.parentNode) return false;
      const marke = doc.createComment('ausgeliehen');
      element.replaceWith(marke);
      ziel.append(element);
      marken.set(element, marke);
      return true;
    },
    zurueck() {
      for (const [element, marke] of marken) {
        if (marke.isConnected) marke.replaceWith(element);
        else element.remove();
      }
      marken.clear();
    },
    anzahl: () => marken.size,
  };
}

/**
 * @param {Document} dokument
 * @param {object} haken was die Seite von aussen braucht
 * @param {() => ({verbunden: boolean, audio: object|null})} haken.audio
 * @param {Record<string, object>} haken.zeilen Beschreibung je Katalog-ID
 * @param {(ziel: string|null, suche: string) => void} haken.schnittOeffnen
 * @param {() => (HTMLElement|null)} [haken.fokusFallback] wohin der Fokus beim Schliessen geht, wenn er vorher nirgends war
 */
export function ruesteEinstellungsSeite(dokument, haken = {}) {
  if (!dokument.querySelector('link[data-schnitt-einstellungen]')) {
    const stil = dokument.createElement('link');
    stil.rel = 'stylesheet'; stil.href = 'css/einstellungen-schnitt.css';
    stil.dataset.schnittEinstellungen = '';
    dokument.head?.append(stil);
  }
  const fenster = dokument.defaultView;
  const zeilenHaken = haken.zeilen ?? {};
  const leihgaben = erstelleLeihgaben(dokument);

  const h = (tag, klasse, text) => {
    const e = dokument.createElement(tag);
    if (klasse) e.className = klasse;
    if (text !== undefined) e.textContent = text;
    return e;
  };
  const sym = (name, groesse = 16) => symbol(name, groesse, dokument);
  /** Nur schreiben, wenn sich etwas geändert hat: Der Bericht kommt zehnmal je Sekunde. */
  const setzText = (e, text) => { if (e && e.textContent !== text) e.textContent = text; };
  const setzAttr = (e, name, wert) => { if (e && e.getAttribute(name) !== wert) e.setAttribute(name, wert); };

  // ── Das Gerüst ──────────────────────────────────────────────────────────
  const wurzel = h('div', 'einst-seite');
  wurzel.id = 'einst-seite';
  wurzel.hidden = true;
  wurzel.setAttribute('role', 'dialog');
  wurzel.setAttribute('aria-modal', 'true');
  wurzel.setAttribute('aria-labelledby', 'einst-titel');

  const fensterEl = h('div', 'einst-fenster');
  const leiste = h('nav', 'einst-leiste');
  leiste.setAttribute('aria-label', 'Bereiche der Einstellungen');
  const titel = h('h2', 'einst-titel', 'Einstellungen');
  titel.id = 'einst-titel';

  const suchBox = h('div', 'einst-suche');
  const suchSymbol = sym('suche', 14);
  const feld = h('input');
  feld.type = 'search';
  feld.id = 'einst-seite-suche';
  feld.placeholder = 'Suchen …';
  feld.autocomplete = 'off';
  feld.spellcheck = false;
  feld.setAttribute('aria-label', 'Einstellungen durchsuchen');
  feld.dataset.einstSeiteSuche = '';
  suchBox.append(suchSymbol, feld);

  const bereichsListe = h('div', 'einst-bereiche');
  bereichsListe.setAttribute('role', 'group');
  bereichsListe.setAttribute('aria-label', 'Bereich');
  const bereichsKnoepfe = new Map();
  for (const b of SEITEN) {
    const k = h('button', 'einst-bereich');
    k.type = 'button';
    k.dataset.bereich = b.id;
    const name = h('span', 'einst-bereich-name', b.name);
    const zaehler = h('small', 'einst-bereich-zahl');
    zaehler.hidden = true;
    k.append(sym(b.symbol, 18), name, zaehler);
    // Ein anderer Bereich räumt die Standzeile ab.
    k.addEventListener('click', () => { feld.value = ''; setzText(stand, ''); waehle(b.id); fokusAufBereich(k); });
    bereichsListe.append(k);
    bereichsKnoepfe.set(b.id, { knopf: k, zaehler });
  }
  const taste = h('p', 'einst-taste');
  taste.append(h('span', '', 'Schließen'), h('kbd', '', 'Esc'));
  leiste.append(titel, suchBox, bereichsListe, taste);

  const inhalt = h('section', 'einst-inhalt');
  const kopf = h('header', 'einst-kopf');
  const bereichsTitel = h('h3', 'einst-bereichstitel');
  bereichsTitel.id = 'einst-bereichstitel';
  const kopfStand = h('span', 'einst-kopfstand');
  kopfStand.hidden = true;
  const kopfPunkt = h('i', 'einst-punkt');
  kopfPunkt.setAttribute('aria-hidden', 'true');
  const kopfText = h('span');
  kopfStand.append(kopfPunkt, kopfText);
  const zu = h('button', 'einst-zu');
  zu.type = 'button';
  zu.id = 'einst-schliessen';
  zu.setAttribute('aria-label', 'Einstellungen schließen');
  zu.append(sym('x', 14));
  kopf.append(bereichsTitel, kopfStand, zu);

  const liste = h('div', 'einst-liste');
  liste.id = 'einst-liste';
  const leer = h('p', 'einst-leer', 'Keine Einstellung gefunden.');
  leer.hidden = true;
  leer.setAttribute('role', 'status');
  leer.dataset.einstLeer = '';
  // Suchwörter ohne Treffer: wo das Gesuchte wohnt, oder „Meinten Sie …?“. Ein eigenes Element neben
  // dem Leersatz.
  const hilfe = h('div', 'einst-leer-hilfe');
  hilfe.hidden = true;
  hilfe.dataset.einstVerweis = '';
  const hilfeSatz = h('p', 'einst-leer-satz');
  const hilfeKnopf = h('button', 'knopf knopf-still einst-leer-knopf');
  hilfeKnopf.type = 'button';
  hilfeKnopf.dataset.einstVerweisKnopf = '';
  hilfe.append(hilfeSatz, hilfeKnopf);
  /** Was der Knopf unter dem Leersatz tut, oder `null`. */
  let hilfeTat = null;
  hilfeKnopf.addEventListener('click', () => hilfeTat?.());
  // Der Fuss: Meldungen, die der Code schon schreibt (`role="status"`), ziehen
  // hierher und zeigen sich nur in ihrem Bereich — der Stand der Klangvorgaben
  // („Nur in dieser Sitzung“), die Rückmeldung des Zurücksetzens.
  const fuss = h('div', 'einst-fuss');
  const stand = h('p', 'einst-stand');
  stand.id = 'einst-seite-stand';
  stand.setAttribute('role', 'status');
  stand.setAttribute('aria-live', 'polite');
  inhalt.append(kopf, liste, leer, hilfe, fuss, stand);
  fensterEl.append(leiste, inhalt);
  wurzel.append(fensterEl);
  dokument.body.append(wurzel);

  // ── Die Zeilen ──────────────────────────────────────────────────────────
  /** Name, Symbol und Untertitel — jede Zeile beginnt gleich. */
  function rahmen(z) {
    const r = h('div', 'einst-zeile');
    r.dataset.einstZeile = z.id;
    r.dataset.typ = z.typ;
    r.dataset.bereich = z.bereich;
    r.setAttribute('role', 'group');
    const sy = h('span', 'einst-sym');
    sy.append(sym(z.symbol, 18));
    const text = h('div', 'einst-text');
    const name = h('b', 'einst-name', z.name);
    name.id = 'einst-name-' + z.id;
    text.append(name);
    // Ein Untertitel steht nur da, wo er etwas sagt, das Name und Bedienelement nicht sagen.
    if (z.untertitel) text.append(h('small', 'einst-untertitel', z.untertitel));
    r.setAttribute('aria-labelledby', name.id);
    const bed = h('div', 'einst-bedienung');
    r.append(sy, text, bed);
    return { wurzel: r, bedienung: bed, name, text };
  }

  /**
   * Kleiner Knopf „Vorgabe“: nur bedienbar, solange der Wert abweicht.
   *
   * @returns {{knopf: HTMLButtonElement, zeige: () => void}}
   */
  function vorgabeKnopf(z, vorgabe) {
    const k = h('button', 'einst-vorgabe');
    k.type = 'button';
    // Nicht `data-vorgabe-fuer`: Das gehört den Vorgabefeldern der Klangvorgaben
    // (`[data-vorgabe-fuer="boost"]` …), und ein gleicher Name mit anderem Wert
    // träfe jeden Selektor, der sie alle meint.
    k.dataset.einstVorgabe = z.id;
    // Ein Symbol statt des Wortes „Vorgabe“ in jeder Zeile; das Wort steht nur im seltenen Rückwegzustand („Zurücksetzen
    // rückgängig“). Der Name für die Sprachausgabe bleibt `aria-label`.
    const wort = h('span', '', '');
    k.append(sym('neu', 14), wort);
    const rueckweg = vorgabe.merke && vorgabe.stelle ? erstelleZeilenRueckweg(vorgabe) : null;
    function zeige() {
      let lage = 'vorgabe';
      try { lage = rueckweg ? rueckweg.lage() : (vorgabe.ist() ? 'steht' : 'vorgabe'); } catch { lage = 'vorgabe'; }
      const t = rueckwegKnopfText(lage, z.name);
      setzText(wort, t.text);
      setzAttr(k, 'aria-label', t.ansage);
      if (k.disabled !== t.gesperrt) k.disabled = t.gesperrt;
      const rueck = lage === 'rueckweg' ? 'ja' : 'nein';
      if (k.dataset.rueckweg !== rueck) k.dataset.rueckweg = rueck;
    }
    k.addEventListener('click', () => {
      const ergebnis = rueckweg ? rueckweg.druecke() : (vorgabe.setze(), 'nichts');
      if (ergebnis === 'gesetzt') setzText(stand, z.name + ': Vorgabe gesetzt · „Zurücksetzen rückgängig“ holt den Stand davor zurück.');
      else if (ergebnis === 'zurueck') setzText(stand, z.name + ': der Stand vor der Vorgabe ist zurück.');
      zeichne();
      zeige();
    });
    zeige();
    return { knopf: k, zeige };
  }

  /** Eine Exklusivwahl (Radiogruppe) aus Knöpfen: Sonne|Mond, Raster|frei. */
  function segment(z, hk) {
    const { wurzel: r, bedienung } = rahmen(z);
    const gruppe = h('div', 'einst-segment');
    gruppe.setAttribute('role', 'radiogroup');
    gruppe.setAttribute('aria-labelledby', 'einst-name-' + z.id);
    const knoepfe = hk.optionen.map((o) => {
      const k = h('button', 'einst-seg');
      k.type = 'button';
      k.setAttribute('role', 'radio');
      k.dataset.wert = o.wert;
      if (o.symbol) k.append(sym(o.symbol, 14)); // eine Sprache steht mit ihrem Namen da, ohne Bild
      k.append(h('span', '', o.name));
      k.addEventListener('click', () => { hk.setze(o.wert); zeichne(); });
      k.addEventListener('keydown', (ev) => {
        const schritt = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[ev.key];
        const ende = { Home: 0, End: knoepfe.length - 1 }[ev.key];
        if (schritt === undefined && ende === undefined) return;
        ev.preventDefault();
        const i = knoepfe.indexOf(k);
        const ziel = ende ?? (i + schritt + knoepfe.length) % knoepfe.length;
        hk.setze(hk.optionen[ziel].wert);
        zeichne();
        knoepfe[ziel].focus();
      });
      gruppe.append(k);
      return k;
    });
    bedienung.append(gruppe);
    // Der Stand ist der Wert der Gruppe; wo er mehr ist (die Wellenansicht je Deck), nennt der Haken
    // `merke` und `stelle` selbst.
    const vg = hk.vorgabe ? vorgabeKnopf(z, {
      ist: () => hk.lies() === hk.vorgabe,
      setze: () => hk.setze(hk.vorgabe),
      merke: hk.merke ?? (() => hk.lies()),
      stelle: hk.stelle ?? ((wert) => hk.setze(wert)),
    }) : null;
    if (vg) bedienung.append(vg.knopf);
    return {
      wurzel: r,
      bedienung,
      zeichne() {
        const jetzt = hk.lies();
        // Steht keine Option an (die Wellenansicht der Decks, wenn sie auseinanderliegen), ist die erste die Station
        // der Gruppe: Sonst fiele sie aus der Tabulatorkette.
        const keine = !hk.optionen.some((o) => o.wert === jetzt);
        knoepfe.forEach((k, i) => {
          const an = hk.optionen[i].wert === jetzt;
          setzAttr(k, 'aria-checked', String(an));
          const station = an || (keine && i === 0);
          if (k.tabIndex !== (station ? 0 : -1)) k.tabIndex = station ? 0 : -1;
        });
        vg?.zeige();
      },
    };
  }

  /** Mehrere unabhängige Schalter nebeneinander: die drei Zonen des Pults. */
  function schalter(z, hk) {
    const { wurzel: r, bedienung } = rahmen(z);
    const gruppe = h('div', 'einst-segment einst-schalter-reihe');
    gruppe.setAttribute('role', 'group');
    gruppe.setAttribute('aria-labelledby', 'einst-name-' + z.id);
    const knoepfe = hk.optionen.map((o) => {
      const k = h('button', 'einst-seg');
      k.type = 'button';
      k.dataset.wert = o.id;
      k.append(sym(o.symbol, 14), h('span', '', o.name));
      k.addEventListener('click', () => { hk.setze(o.id, !hk.lies(o.id)); zeichne(); });
      gruppe.append(k);
      return k;
    });
    bedienung.append(gruppe);
    const vg = hk.vorgabe ? vorgabeKnopf(z, {
      ist: () => hk.optionen.every((o) => Boolean(hk.lies(o.id))),
      setze: () => { for (const o of hk.optionen) hk.setze(o.id, true); },
      merke: () => hk.optionen.map((o) => [o.id, Boolean(hk.lies(o.id))]),
      stelle: (stand) => { for (const [id, an] of stand) hk.setze(id, an); },
    }) : null;
    if (vg) bedienung.append(vg.knopf);
    return {
      wurzel: r,
      zeichne() {
        knoepfe.forEach((k, i) => {
          const an = hk.lies(hk.optionen[i].id);
          setzAttr(k, 'aria-pressed', String(an));
        });
        vg?.zeige();
      },
    };
  }

  /** Eine Auswahlliste, deren Wert die Engine bestätigt: die Zahl der Decks. */
  function auswahl(z, hk) {
    const { wurzel: r, bedienung } = rahmen(z);
    const wahl = h('select', 'einst-auswahl');
    wahl.id = 'einst-wahl-' + z.id;
    wahl.setAttribute('aria-labelledby', 'einst-name-' + z.id);
    bedienung.append(wahl);
    let gebaut = '';
    let gelesen = null;
    wahl.addEventListener('change', () => hk.setze(wahl.value));
    return {
      wurzel: r,
      verborgen: () => !hk.moeglich(),
      zeichne() {
        const optionen = hk.optionen();
        const schluessel = optionen.map((o) => o.wert).join('|');
        if (schluessel !== gebaut) {
          gebaut = schluessel;
          wahl.replaceChildren(...optionen.map((o) => {
            const e = h('option', '', o.name);
            e.value = o.wert;
            return e;
          }));
          gelesen = null;
        }
        // Nur nachziehen, wenn sich der bestätigte Wert ändert: Wer gerade
        // gewählt hat, soll seine Wahl sehen, bis die Engine antwortet.
        const jetzt = String(hk.lies());
        if (jetzt !== gelesen) { gelesen = jetzt; wahl.value = jetzt; }
      },
    };
  }

  /** Ein Gerät als Kachel: Symbol, Name, die Wahl selbst, ein Pegelbalken. */
  function kachel(z, hk) {
    const r = h('div', 'einst-zeile einst-kachel');
    r.dataset.einstZeile = z.id;
    r.dataset.typ = z.typ;
    r.dataset.bereich = z.bereich;
    r.setAttribute('role', 'group');
    const kopfZeile = h('div', 'einst-kachel-kopf');
    const rund = h('span', 'einst-rund');
    rund.append(sym(z.symbol, 20));
    const text = h('div', 'einst-text');
    const name = h('b', 'einst-name', z.name);
    name.id = 'einst-name-' + z.id;
    text.append(name, h('small', 'einst-untertitel', z.untertitel));
    // Was auf diesem Weg wirklich läuft — aus dem Statusbericht, nie aus der Wahl.
    let aktiv = null;
    if (hk.aktiv) {
      const zeile = h('p', 'einst-kachel-aktiv');
      zeile.dataset.einstAktiv = z.id;
      zeile.id = 'einst-aktiv-' + z.id;
      const lampe = h('i', 'einst-punkt');
      lampe.setAttribute('aria-hidden', 'true');
      const satz = h('span', 'einst-kachel-aktiv-satz');
      const zahlen = h('span', 'einst-kachel-aktiv-zahlen');
      const hinweis = h('small', 'einst-kachel-aktiv-hinweis');
      hinweis.hidden = true;
      zeile.append(lampe, satz, zahlen);
      text.append(zeile, hinweis);
      r.setAttribute('aria-describedby', zeile.id);
      aktiv = { zeile, lampe, satz, zahlen, hinweis };
    }
    r.setAttribute('aria-labelledby', name.id);
    kopfZeile.append(rund, text);
    const wahl = h('div', 'einst-kachel-wahl');
    r.append(kopfZeile, wahl);
    const fest = hk.dauer ? (hk.element?.() ?? null) : null;
    if (hk.dauer) {
      if (!fest) return null;
      wahl.append(fest);
    }
    let anzeige = null;
    if (hk.pegel) {
      const balken = h('div', 'pegel einst-pegel');
      balken.setAttribute('aria-hidden', 'true');
      const rms = h('div', 'pegel-rms');
      const spitze = h('div', 'pegel-spitze');
      balken.append(rms, spitze, h('div', 'pegel-null'));
      r.append(balken);
      anzeige = new Pegelanzeige({ rms, spitze, zahl: null, clip: null });
    }
    return {
      wurzel: r,
      leihe: hk.dauer ? [] : [{ element: hk.element, ziel: wahl }],
      zeichne() {
        if (anzeige) anzeige.aktualisiere(hk.pegel() ?? null);
        if (!aktiv) return;
        const bild = hk.aktiv();
        setzAttr(aktiv.zeile, 'data-zustand', bild?.zustand ?? 'unbekannt');
        setzAttr(aktiv.lampe, 'data-zustand', AKTIV_LAMPE[bild?.zustand] ?? 'unbekannt');
        setzText(aktiv.satz, aktivSatz(bild));
        setzText(aktiv.zahlen, bild?.zahlen ?? '');
        if (aktiv.zahlen.hidden !== !bild?.zahlen) aktiv.zahlen.hidden = !bild?.zahlen;
        const satz = String(bild?.hinweis ?? '');
        setzText(aktiv.hinweis, satz);
        if (aktiv.hinweis.hidden !== !satz) aktiv.hinweis.hidden = !satz;
      },
    };
  }

  /**
   * Bedienelemente, die schon da sind: Sie ziehen in die Zeile.
   *
   *  - `element()` (eines oder mehrere) leiht: Die Elemente stehen nur so
   *    lange auf der Seite, wie sie offen ist, und kehren an ihren Platz zurück
   *    (Technik-Tafel, Master). Die Marke hält ihren Platz.
   *  - `elemente()` mit `dauer: true` zieht für immer um: Es gibt keinen Ort, an den
   *    sie zurückkehren müssten. Sie behalten ID, Hörer und `data-*`; ohne sie gibt
   *    es die Zeile nicht.
   *  - `zusatz()` liefert Meldesätze, die unter dem Untertitel stehen (der Grund,
   *    warum eine Wahl gesperrt ist; die Rückmeldung eines Zurücksetzens).
   */
  function geliehen(z, hk) {
    const { wurzel: r, bedienung, text } = rahmen(z);
    if (hk.klasse) bedienung.classList.add(hk.klasse);
    const vg = hk.vorgabe ? vorgabeKnopf(z, hk.vorgabe) : null;
    const leihe = [];
    let nachLeihen = null;
    if (hk.dauer) {
      const da = (hk.elemente?.() ?? []).filter(Boolean);
      if (!da.length) return null;
      for (const e of da) bedienung.append(e);
      for (const e of (hk.zusatz?.() ?? []).filter(Boolean)) text.append(e);
      if (vg) bedienung.append(vg.knopf);
    } else {
      leihe.push({ element: hk.element, ziel: bedienung });
      if (hk.zusatz) leihe.push({ element: hk.zusatz, ziel: text });
      nachLeihen = () => { if (vg) bedienung.append(vg.knopf); };
    }
    return {
      wurzel: r,
      bedienung,
      leihe,
      nachLeihen,
      zeichne() { vg?.zeige(); },
    };
  }

  /** Zwei Zahlen aus dem Statusbericht, als Zahl mit Balken oder Punkt. */
  function anzeigeZeile(z, hk) {
    const { wurzel: r, bedienung } = rahmen(z);
    const werte = h('div', 'einst-messer');
    const teile = {};
    for (const [schluessel, art] of hk.felder) {
      const wert = h('span', 'einst-wert');
      wert.dataset.einstWert = schluessel;
      if (art === 'balken') {
        const bahn = h('span', 'einst-bahn');
        bahn.setAttribute('aria-hidden', 'true');
        const fuell = h('i');
        bahn.append(fuell);
        werte.append(bahn);
        teile[schluessel] = { wert, fuell, art };
      } else if (art === 'punkt') {
        const p = h('i', 'einst-punkt');
        p.setAttribute('aria-hidden', 'true');
        werte.append(p);
        teile[schluessel] = { wert, punkt: p, art };
      } else {
        teile[schluessel] = { wert, art };
      }
      werte.append(wert);
    }
    bedienung.append(werte);
    return {
      wurzel: r,
      zeichne() {
        const a = haken.audio?.() ?? { verbunden: false, audio: null };
        const gelesenWerte = hk.lies(a.verbunden ? a.audio : null);
        for (const [schluessel, t] of Object.entries(teile)) {
          const g = gelesenWerte[schluessel];
          setzText(t.wert, g.text);
          if (t.fuell) t.fuell.style.setProperty('--fuellung', (Math.max(0, Math.min(1, g.anteil ?? 0)) * 100).toFixed(1) + '%');
          if (t.punkt) setzAttr(t.punkt, 'data-zustand', g.zustand ?? 'unbekannt');
        }
      },
    };
  }

  /** Ein Knopf, der etwas öffnet: der Schnitt. */
  function aktion(z, hk) {
    const { wurzel: r, bedienung, name } = rahmen(z);
    const k = h('button', 'knopf knopf-still einst-aktion');
    k.type = 'button';
    k.dataset.einstAktion = z.id;
    k.append(sym(hk.symbol ?? z.symbol, 14), h('span', '', hk.text));
    k.addEventListener('click', () => hk.tu());
    bedienung.append(k);
    return { wurzel: r, name, knopf: k, zeichne() {} };
  }

  const BAUER = { segment, schalter, auswahl, kachel, geliehen, anzeige: anzeigeZeile, aktion };

  // Welche Katalog-Zeilen es gibt und wer sie baut. Eine Zeile ohne Haken wird
  // nicht gebaut — ein Bedienelement, das nichts bedient, gibt es nicht.
  const zeilen = [];
  const ordnung = new Map(SEITEN.map((b, i) => [b.id, i]));
  const beschreibung = (id) => zeilenHaken[id] ?? ANZEIGEN[id];
  const ziele = EINSTELLUNGS_ZIELE.filter((z) => z.seite === 'pult' && z.typ && beschreibung(z.id))
    .sort((a, b) => (ordnung.get(a.bereich) - ordnung.get(b.bereich)) || (a.rang - b.rang));
  for (const z of ziele) {
    const hk = beschreibung(z.id);
    const art = hk.art ?? (z.form === 'kachel' ? 'kachel' : (hk.element || hk.elemente ? 'geliehen' : z.typ));
    const bau = BAUER[art];
    if (!bau) continue;
    const zeile = bau(z, hk);
    if (!zeile) continue;
    // `verborgen` darf auch der Haken nennen (eine Zeile, deren Bedienelement es gerade nicht gibt).
    zeilen.push({ id: z.id, bereich: z.bereich, z, ...zeile, ...(zeile.verborgen || !hk.verborgen ? {} : { verborgen: hk.verborgen }) });
  }
  // Jede Schnitt-Wahl hat ihre eigene Zeile; sie benutzt dieselbe Browser-Ablage.
  for (const definition of SCHNITT_FELDER) {
    const katalog = EINSTELLUNGS_ZIELE.find(z => z.id === definition.id);
    zeilen.push(baueSchnittEinstellungsZeile(dokument, definition, katalog, rahmen, text => setzText(stand, text), haken.schnittOeffnen));
  }
  zeilen.sort((a, b) => (ordnung.get(a.bereich) - ordnung.get(b.bereich)) || ((a.z.rang ?? 0) - (b.z.rang ?? 0)));
  // Der letzte Bereich, darum steht er schon in seiner Ordnung.
  if (haken.token) {
    zeilen.push(...bauePlatzZeilen({
      dokument, z: EINSTELLUNGS_ZIELE.find((z) => z.id === 'speicherplatz'), bereich: 'speicherplatz', rahmen, h, sym,
      hole: (loeschen) => platzBericht(haken.token(), loeschen), neuZeigen: () => sicht(),
    }));
  }

  // Bereichsüberschriften zwischen den Zeilen: nur sichtbar, solange gesucht wird.
  const gruppen = new Map();
  for (const b of SEITEN) {
    const g = h('h4', 'einst-gruppe', b.name);
    g.hidden = true;
    gruppen.set(b.id, g);
  }
  let letzterBereich = null;
  for (const zeile of zeilen) {
    if (zeile.bereich !== letzterBereich) { liste.append(gruppen.get(zeile.bereich)); letzterBereich = zeile.bereich; }
    liste.append(zeile.wurzel);
    zeile.wurzel.hidden = true;
  }
  const zeilenNachId = new Map(zeilen.map((z) => [z.id, z]));
  /**
   * Die Zeilen in der Reihenfolge, in der sie gerade im Bild stehen. Ohne Suche ist es die gebaute (Bereich, dann Rang);
   * mit Suche zuerst die Zeile, deren Wort dem Suchwort am naechsten liegt - sonst nahme Enter die erste im Bereich, nicht
   * die beste.
   */
  let anzeigeOrdnung = zeilen;
  let ordnungsSchluessel = '';
  const grundIndex = new Map(zeilen.map((z, i) => [z.id, i]));

  const fussStuecke = [];
  for (const f of haken.fuss ?? []) {
    const e = f.element?.();
    if (!e) continue;
    const huelle = h('div', 'einst-fuss-stueck');
    huelle.dataset.bereich = f.bereich;
    huelle.hidden = true;
    huelle.append(e);
    fuss.append(huelle);
    fussStuecke.push({ huelle, bereich: f.bereich });
  }

  // ── Zustand der Seite ───────────────────────────────────────────────────
  let bereich = SEITEN[0].id;
  let blickSchluessel = null;
  let offen = false;
  let herkunft = null;
  /** Wahr, wenn ein anderes Fenster (die Schnittseite) diese Seite geöffnet hat. */
  let fremderEinstieg = false, danach = null;
  const stillgelegt = [];

  function waehle(id) {
    if (!bereichsKnoepfe.has(id)) return;
    bereich = id;
    fensterEl.dataset.bereich = bereich;
    sicht();
  }
  function fokusAufBereich(k) { k.focus({ preventScroll: true }); }

  /** Zeigt und versteckt Zeilen, Überschriften, Zähler und den Leerhinweis. */
  function sicht() {
    const s = sichtbareZeilen(zeilen, feld.value, bereich);
    let sichtbarGesamt = 0;
    for (const zeile of zeilen) {
      const verborgen = typeof zeile.verborgen === 'function' ? zeile.verborgen() : false;
      const zeigen = s.sichtbar.has(zeile.id) && !verborgen;
      if (zeile.wurzel.hidden === zeigen) zeile.wurzel.hidden = !zeigen;
      if (zeigen) sichtbarGesamt += 1;
    }
    for (const [id, g] of gruppen) {
      const hat = s.gefiltert && zeilen.some((zeile) => zeile.bereich === id && !zeile.wurzel.hidden);
      if (g.hidden === hat) g.hidden = !hat;
    }
    for (const [id, { knopf, zaehler }] of bereichsKnoepfe) {
      // Ein Bereich ohne eine einzige Zeile gibt es nicht: ein Knopf, der auf
      // eine leere Seite führt, wäre eine Attrappe.
      const hat = zeilen.some((zeile) => zeile.bereich === id && !(typeof zeile.verborgen === 'function' && zeile.verborgen()));
      if (knopf.hidden === hat) knopf.hidden = !hat;
      const gewaehlt = !s.gefiltert && id === bereich;
      if (gewaehlt) setzAttr(knopf, 'aria-current', 'true'); else knopf.removeAttribute('aria-current');
      const n = s.zaehler.get(id) ?? 0;
      zaehler.hidden = !s.gefiltert || n === 0;
      setzText(zaehler, String(n));
      knopf.classList.toggle('einst-bereich-leer', s.gefiltert && n === 0);
    }
    const aktuell = SEITEN.find((b) => b.id === bereich);
    setzText(bereichsTitel, s.gefiltert
      ? (sichtbarGesamt === 1 ? '1 Treffer' : sichtbarGesamt + ' Treffer')
      : aktuell.name);
    kopfStand.hidden = s.gefiltert || !(bereich === 'audio' || KOPFHINWEIS[bereich]);
    kopfPunkt.hidden = bereich !== 'audio';
    for (const f of fussStuecke) {
      const zeigen = !s.gefiltert && f.bereich === bereich;
      if (f.huelle.hidden === zeigen) f.huelle.hidden = !zeigen;
    }
    leer.hidden = !(s.gefiltert && sichtbarGesamt === 0);
    zeigeHilfe(leer.hidden ? '' : feld.value);
    fensterEl.dataset.suche = s.gefiltert ? 'ja' : 'nein';
    fensterEl.dataset.treffer = String(sichtbarGesamt);
    if (!leer.hidden) setzText(stand, '');
    ordneAn(s);
    // Ein neuer Bereich oder Suchauftrag beginnt bei seiner ersten Zeile. Die
    // Rollposition des vorherigen Inhalts verdeckte sonst die besten Treffer.
    const blick = JSON.stringify([bereich, feld.value.trim(),
      anzeigeOrdnung.filter(z => !z.wurzel.hidden).map(z => z.id)]);
    if (blick !== blickSchluessel) { liste.scrollTop = 0; blickSchluessel = blick; }
    zeichne();
  }

  /**
   * Unter dem Leersatz: wo das Gesuchte wohnt (`verweisFuer`) oder „Meinten Sie …?“
   * (`vorschlagFuer`). Leerer Text räumt ab.
   */
  function zeigeHilfe(text) {
    const verweis = text ? verweisFuer(text) : null;
    const vorschlag = text && !verweis ? vorschlagFuer(text) : null;
    let satz = '', knopf = '', tat = null;
    if (verweis) {
      satz = verweis.satz;
      if (verweis.ziel && verweis.knopf) { knopf = verweis.knopf; tat = () => fuehreVerweis(verweis.ziel); }
    } else if (vorschlag) {
      satz = 'Meinten Sie „' + vorschlag + '“?';
      knopf = vorschlag;
      tat = () => { feld.value = vorschlag; sicht(); feld.focus({ preventScroll: true }); };
    }
    hilfeTat = tat;
    setzText(hilfeSatz, satz);
    setzText(hilfeKnopf, knopf);
    if (hilfeKnopf.hidden !== !knopf) hilfeKnopf.hidden = !knopf;
    if (hilfe.hidden !== !satz) hilfe.hidden = !satz;
    const ziel = verweis?.ziel ?? (vorschlag ? 'vorschlag' : '');
    if (hilfe.dataset.ziel !== ziel) hilfe.dataset.ziel = ziel;
  }

  /** Ein Verweis führt zu einer Zeile dieser Seite oder — über `haken.verweis` — aus ihr hinaus. */
  function fuehreVerweis(ziel) {
    if (ziel.startsWith('zeile:')) {
      const zeile = zeilenNachId.get(ziel.slice(6));
      if (!zeile) return;
      feld.value = '';
      waehle(zeile.bereich);
      const e = zeile.wurzel.querySelector('button:not(:disabled), input:not(:disabled), select:not(:disabled)');
      (e ?? zeile.wurzel).focus({ preventScroll: true });
      zeile.wurzel.scrollIntoView({ block: 'nearest' });
      return;
    }
    if (typeof haken.verweis !== 'function') return;
    schliessen();
    haken.verweis(ziel);
  }

  /**
   * Stellt Ueberschriften und Zeilen in die Reihenfolge der Suche. Die Bereiche folgen ihrer besten sichtbaren Zeile,
   * die Zeilen eines Bereichs ihrer Naehe; bei Gleichstand bleibt es, wie gebaut. Es werden nur Knoten umgehaengt - die
   * geliehenen Bedienelemente bleiben in ihren Zeilen.
   */
  function ordneAn(s) {
    const weit = Number.MAX_SAFE_INTEGER;
    const naehe = (zeile) => (s.gefiltert && s.sichtbar.has(zeile.id) ? (s.naehe.get(zeile.id) ?? weit) : weit);
    const gruppenZeilen = new Map(SEITEN.map((b) => [b.id, []]));
    for (const zeile of zeilen) gruppenZeilen.get(zeile.bereich).push(zeile);
    const bereiche = SEITEN.map((b) => b.id);
    if (s.gefiltert) {
      for (const liste2 of gruppenZeilen.values()) liste2.sort((a, b) => (naehe(a) - naehe(b)) || (grundIndex.get(a.id) - grundIndex.get(b.id)));
      const bestes = (id) => Math.min(weit, ...gruppenZeilen.get(id).map(naehe));
      bereiche.sort((a, b) => (bestes(a) - bestes(b)) || (ordnung.get(a) - ordnung.get(b)));
    }
    const folge = bereiche.flatMap((id) => [id, ...gruppenZeilen.get(id).map((z) => z.id)]);
    const schluessel = folge.join('|');
    if (schluessel === ordnungsSchluessel) return;
    ordnungsSchluessel = schluessel;
    anzeigeOrdnung = bereiche.flatMap((id) => gruppenZeilen.get(id));
    const knoten = [];
    for (const id of bereiche) {
      const rest = gruppenZeilen.get(id);
      if (!rest.length) continue;
      knoten.push(gruppen.get(id), ...rest.map((z) => z.wurzel));
    }
    liste.append(...knoten);
  }

  /** Liest den Zustand aller Zeilen neu: nach jeder Änderung und bei jedem Bild. */
  function zeichne() {
    if (!offen) return;
    for (const zeile of zeilen) {
      try { zeile.zeichne?.(); } catch (fehler) { setzText(stand, 'Anzeige gestört: ' + (fehler?.message ?? fehler)); }
    }
    if (!kopfStand.hidden && bereich === 'audio') {
      const a = haken.audio?.() ?? { verbunden: false, audio: null };
      const laeuft = a.verbunden && a.audio;
      const khz = a.audio ? a.audio.abtastrate / 1000 : 0;
      setzText(kopfText, laeuft ? 'läuft · ' + zahlText(khz, Number.isInteger(khz) ? 0 : 1) + ' kHz' : 'getrennt');
      setzAttr(kopfStand, 'data-zustand', laeuft ? 'gut' : 'schlecht');
    } else if (!kopfStand.hidden) {
      setzText(kopfText, KOPFHINWEIS[bereich]);
      setzAttr(kopfStand, 'data-zustand', 'neutral');
    }
  }

  function umgebungStill(an) {
    if (an) {
      for (const k of dokument.body.children) {
        if (k === wurzel || k.inert) continue;
        k.inert = true;
        stillgelegt.push(k);
      }
    } else {
      for (const k of stillgelegt) k.inert = false;
      stillgelegt.length = 0;
    }
  }

  function leihen() {
    for (const zeile of zeilen) {
      for (const l of zeile.leihe ?? []) {
        // `element()` liefert eines oder mehrere; ein fehlendes wird übersprungen.
        for (const e of [l.element?.() ?? null].flat()) leihgaben.leihe(e, l.ziel);
      }
      zeile.nachLeihen?.();
    }
  }

  /**
   * Öffnet die Seite.
   *
   * `fremd`: Ein anderes Fenster hat dieses geöffnet, um eine Einstellung zu
   * zeigen (`?einstZiel=…` aus der Schnittseite). Schliessen führt dann dorthin
   * zurück: Das Fenster macht sich zu und gibt dem Ausgangsfenster den Fokus.
   *
   * @param {{bereich?: string, ziel?: string, suche?: string, fremd?: boolean, vonSelbst?: boolean, danach?: () => void}} [wahl]
   */
  function oeffnen(wahl = {}) {
    if (offen) { if (!wahl.vonSelbst) { feld.focus(); feld.select(); } return; }
    herkunft = dokument.activeElement;
    fremderEinstieg = Boolean(wahl.fremd);
    danach = wahl.danach ?? null;
    try {
      leihen();
      wurzel.hidden = false;
      offen = true;
      dokument.dispatchEvent(new fenster.Event('hades-einstellungen-oeffnen'));
      umgebungStill(true);
      const ziel = wahl.ziel ? zeilenNachId.get(wahl.ziel) : null;
      feld.value = wahl.suche ?? '';
      waehle(ziel?.bereich ?? wahl.bereich ?? bereich);
      setzText(stand, wahl.ziel && !ziel ? 'Diese Einstellung gibt es hier nicht.' : '');
      if (ziel) {
        for (const z of zeilen) z.wurzel.classList.toggle('einst-treffer', z === ziel);
        // Das erste Bedienelement, das sich bedienen lässt. Gibt es keines — die
        // Geräte-Wahlen sind gesperrt, solange die Engine noch nichts gemeldet
        // hat —, bekommt die Zeile selbst den Fokus: Sie ist benannt (`role=group`),
        // und der Fokus soll dort liegen, wo das Ziel ist, nicht im Suchfeld.
        const e = ziel.wurzel.querySelector('button:not(:disabled), input:not(:disabled), select:not(:disabled)');
        if (e) e.focus({ preventScroll: true });
        else { ziel.wurzel.tabIndex = -1; ziel.wurzel.focus({ preventScroll: true }); }
        ziel.wurzel.scrollIntoView({ block: 'nearest' });
      } else {
        for (const z of zeilen) z.wurzel.classList.remove('einst-treffer');
        feld.focus({ preventScroll: true });
        if (feld.value) feld.select();
      }
    } catch (fehler) {
      schliessen();
      throw fehler;
    }
  }

  function schliessen() {
    if (!offen && !leihgaben.anzahl()) return;
    const mitFokus = wurzel.contains(dokument.activeElement);
    offen = false;
    umgebungStill(false);
    wurzel.hidden = true;
    leihgaben.zurueck();
    feld.value = '';
    blickSchluessel = null;
    // War er nirgends (Strg + Komma auf einer leeren Fläche), auf den Anker, den der
    // Aufrufer nennt — das Zahnrad: Der Fokus fällt nicht ins Leere.
    const zurueckZu = herkunft?.isConnected && herkunft !== dokument.body ? herkunft : (haken.fokusFallback?.() ?? null);
    if (zurueckZu?.isConnected && zurueckZu.getClientRects().length > 0 && (mitFokus || dokument.activeElement === dokument.body)) {
      zurueckZu.focus({ preventScroll: true });
    }
    herkunft = null;
    if (fremderEinstieg) {
      fremderEinstieg = false;
      const ausgang = fenster?.opener;
      if (ausgang && !ausgang.closed) { ausgang.focus(); fenster.close(); }
    }
    const weiter = danach;
    danach = null;
    weiter?.();
  }

  // ── Bedienung ───────────────────────────────────────────────────────────
  feld.addEventListener('input', () => sicht());
  // Aus dem Suchfeld in die Treffer: Enter oder Pfeil nach unten stellt den
  // Fokus auf das erste Bedienelement der ersten sichtbaren Zeile, die eines hat
  // (eine Anzeigezeile hat keines). Ohne das lägen vier Tabstopps dazwischen.
  feld.addEventListener('keydown', (ev) => {
    if (ev.key !== 'Enter' && ev.key !== 'ArrowDown') return;
    for (const zeile of anzeigeOrdnung) {
      if (zeile.wurzel.hidden) continue;
      const ziel = zeile.wurzel.querySelector('button:not(:disabled), input:not(:disabled), select:not(:disabled)');
      if (!ziel) continue;
      ev.preventDefault();
      ziel.focus({ preventScroll: true });
      zeile.wurzel.scrollIntoView({ block: 'nearest' });
      return;
    }
    // Keine Zeile: dann auf den Knopf unter dem Leersatz (Verweis oder Vorschlag), wenn es einen gibt.
    if (!hilfe.hidden && !hilfeKnopf.hidden) {
      ev.preventDefault();
      hilfeKnopf.focus({ preventScroll: true });
    }
  });
  zu.addEventListener('click', () => schliessen());
  // Escape in der Erfassungsphase, wie bei der Kürzelkarte: `panels.js` hört
  // dieselbe Taste am Fenster ab (Vollansicht verlassen) — ein Druck soll nur
  // diese Ebene schliessen.
  dokument.addEventListener('keydown', (ev) => {
    if (!offen || ev.key !== 'Escape') return;
    ev.stopPropagation();
    ev.preventDefault();
    schliessen();
  }, true);
  // Alles andere bleibt auf der Seite: Ein Buchstabe auf einem Knopf ist sonst ein
  // Tastenkürzel hinter ihr (Q startet Deck A, Leertaste den Sequenzer). Tab bleibt
  // frei, und der Browser behält seine eigenen Strg-Befehle, weil hier — bis auf
  // eine Ausnahme — nie `preventDefault` steht.
  wurzel.addEventListener('keydown', (ev) => {
    if (ev.key === 'Tab') return;
    if ((ev.ctrlKey || ev.metaKey) && !ev.altKey && !ev.shiftKey && ev.key === ',') {
      ev.preventDefault();
      feld.focus();
      feld.select();
    }
    ev.stopPropagation();
  });
  // Ein Klick neben das Fenster schliesst, wie bei jedem Dialog.
  wurzel.addEventListener('pointerdown', (ev) => {
    if (ev.target === wurzel) schliessen();
  });

  return {
    wurzel,
    oeffnen,
    schliessen,
    zeichne,
    waehle,
    offen: () => offen,
    suche(text) { feld.value = text; sicht(); },
    zeile: (id) => zeilenNachId.get(id)?.wurzel ?? null,
    /** Die Spalte mit dem Bedienelement einer Zeile — der Anker für ihre Bilder. */
    bedienung: (id) => zeilenNachId.get(id)?.bedienung ?? null,
    zeilenIds: () => zeilen.map((z) => z.id),
    fenster,
  };
}
