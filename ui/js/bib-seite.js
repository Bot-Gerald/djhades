// Die Seitenleiste der Bibliothek.

import { ordnerAbfrage } from './bib-ordnung.js';
import { symbol } from './symbole.js';

/** Wie viele Aufnahmen und Zuletzt-Einträge die Leiste höchstens zeigt — die neuesten. */
export const SEITE_HOECHSTENS = 5;

let letzterStand = '';

/**
 * @typedef {{ text: string, zahl?: string|number, unter?: string, wort?: string,
 *   tat: () => void, schluessel: string, aus?: boolean }} Eintrag
 */

/**
 * Ein Symbol aus der Familie (`symbole.js`). Die Modellprobe baut die Leiste mit einem Dokument ohne
 * SVG: Dort bleibt das Bild weg, alles andere ist gleich.
 */
function bild(doc, name, groesse = 14) {
  return typeof doc.createElementNS === 'function' ? symbol(name, groesse, doc) : null;
}

function knopf(doc, e) {
  const k = doc.createElement('button');
  k.type = 'button';
  k.className = 'bib-seite-knopf';
  k.dataset.schluessel = e.schluessel;
  if (e.plus) {
    // Der Knopf einer leeren Gruppe: Plus vor dem Kurzwort, beide links. Ohne die Zeile
    // verteilte `justify-content: space-between` sie auf die beiden Ränder.
    const plus = bild(doc, 'plus');
    if (plus) {
      k.append(plus);
      k.style.justifyContent = 'flex-start';
    }
  }
  const text = doc.createElement('span');
  text.className = 'bib-seite-text';
  text.hadesName = /^(?:zuletzt|playlist|kiste|tag|ordner|aufnahme|beat):/.test(e.schluessel) && !/^ordner:(?:dazu|erst)$/.test(e.schluessel); // eigene Namen bleiben (js/sprache.js), die zwei Knöpfe nicht
  text.textContent = e.text;
  if (e.unter) {
    // Eine zweite, gedämpfte Zeile: bei einer Smart-Kiste die Frage.
    k.classList.add('bib-seite-knopf-zwei');
    const unter = doc.createElement('span');
    unter.className = 'bib-seite-unter';
    unter.textContent = e.unter;
    text.append(unter);
  }
  k.append(text);
  if (e.decks) {
    // Die Decks, auf denen der Titel liegt, als Deckplaketten — derselbe Baustein wie in der
    // Trefferliste statt einer Zahl am Rand („A B“).
    const wo = doc.createElement('span');
    wo.className = 'bib-seite-decks';
    // Zwei Plaketten (ein Titel auf A und B) mit Abstand nebeneinander; CSSOM, kein `style`-Attribut (CSP).
    if (wo.style) {
      wo.style.display = 'flex';
      wo.style.gap = 'var(--s1)';
      wo.style.flex = 'none';
    }
    for (const buchstabe of String(e.decks).split(/\s+/).filter(Boolean)) {
      const plakette = doc.createElement('span');
      plakette.className = 'deck-plakette';
      plakette.dataset.deck = buchstabe.toLowerCase();
      plakette.textContent = buchstabe.toUpperCase();
      wo.append(plakette);
    }
    k.append(wo);
  } else if (e.zahl !== undefined && e.zahl !== '') {
    const z = doc.createElement('span');
    z.className = 'bib-seite-zahl';
    z.textContent = String(e.zahl);
    k.append(z);
  }
  // Was der Klick tut, wenn es nicht aus dem Text folgt.
  if (e.wort) k.setAttribute('aria-label', e.wort);
  if (e.aus) k.disabled = true;
  k.addEventListener('click', () => e.tat());
  return k;
}

/**
 * Eine Gruppe: Überschrift mit Symbol, Einträge — oder, wenn es keine gibt, der eine Knopf, der sie
 * füllt (Plus und Kurzwort). Einen Satz trägt eine leere Gruppe nur noch, wenn er einen Fehler meldet
 * (Aufnahmeordner nicht lesbar): Das ist kein Leerzustand, sondern etwas, das man wissen muss.
 *
 * @param {Document} doc
 * @param {string} name `data-gruppe`, für Probe und Stylesheet
 * @param {string} titel
 * @param {string} sym Symbol der Gruppe aus `symbole.js`
 * @param {Eintrag[]} eintraege
 * @param {{ satz?: string, knopf?: Eintrag }|null} leer
 */
function gruppe(doc, name, titel, sym, eintraege, leer) {
  const g = doc.createElement('div');
  g.className = 'bib-seite-gruppe';
  g.dataset.gruppe = name;
  const kopf = doc.createElement('h3');
  kopf.className = 'bib-seite-titel';
  const zeichen = bild(doc, sym);
  if (zeichen) {
    // Symbol und Wort in einer Zeile: `.sym` ist ein Block (index.css), ohne Flex stünde das Wort
    // darunter. CSSOM und kein `style`-Attribut — die CSP lässt nur das zu.
    kopf.style.display = 'flex';
    kopf.style.alignItems = 'center';
    kopf.style.gap = 'var(--s1)';
    kopf.append(zeichen);
  }
  const wort = doc.createElement('span');
  wort.textContent = titel;
  kopf.append(wort);
  g.append(kopf);
  for (const e of eintraege) g.append(knopf(doc, e));
  if (eintraege.length === 0 && leer) {
    if (leer.satz) {
      const p = doc.createElement('p');
      p.className = 'bib-seite-satz';
      p.textContent = leer.satz;
      g.append(p);
    }
    if (leer.knopf) {
      const k = knopf(doc, { ...leer.knopf, plus: true });
      k.classList.add('bib-seite-tun');
      g.append(k);
    }
  }
  return g;
}

/** „3:12“ aus Sekunden; leer ohne Wert. */
function kurzeDauer(s) {
  const z = Number(s);
  if (!Number.isFinite(z) || z <= 0) return '';
  const ganz = Math.round(z);
  return `${Math.floor(ganz / 60)}:${String(ganz % 60).padStart(2, '0')}`;
}

/**
 * Zeichnet die Leiste — nur, wenn sich ihr Bild geändert hat.
 *
 * @param {HTMLElement} seite `#bib-seite`
 * @param {{
 *   gesamt: number,
 *   unbewertet: number|null,
 *   ohneAnalyse: number|null,
 *   analyse: { laeuft: boolean, fertig: number, gesamt: number|null }|null,
 *   zuletzt: Array<{ pfad: string, name: string, suche?: string, decks: string }>,
 *   playlists: Array<{ name: string, anzahl: number }>,
 *   kisten: Array<{ name: string, abfrage: string }>,
 *   tags: string[],
 *   ordner: Array<{ pfad: string, name: string, anzahl: number }>,
 *   aufnahmen: { liste: Array<{ pfad: string, name: string, dauerS?: number, bekannt: boolean }>, ordner: string, zustand: string }|null,
 *   beats: Array<{ pfad: string, name: string, dauerS?: number }>,
 * }} d
 * @param {{
 *   springe: (abfrage: string, playlist: string, kiste?: string) => void,
 *   markiereTreffer: (wofuer: 'playlist'|'tags') => void,
 *   zurSuche: () => void,
 *   ordnerOeffnen: () => void,
 *   einlesen: (pfad: string) => void,
 *   analysieren: () => void,
 *   zurAufnahme: () => void,
 *   zumSequenzer: () => void,
 * }} h
 */
export function zeichneSeite(seite, d, h) {
  if (!seite) return;
  const stand = JSON.stringify(d);
  if (stand === letzterStand && seite.childElementCount > 0) return;
  letzterStand = stand;
  const doc = seite.ownerDocument;
  const fokus = seite.contains(doc.activeElement) ? doc.activeElement?.dataset?.schluessel ?? null : null;

  const teile = [];

  // -- Sammlung ------------------------------------------------------------
  const sammlung = [
    { schluessel: 'sammlung:alle', text: 'Alle Tracks', zahl: d.gesamt, tat: () => h.springe('', ''),
      wort: `Alle Tracks, ${d.gesamt}: Suche und Playlist zurücksetzen` },
  ];
  if (d.gesamt > 0 && d.unbewertet !== null) {
    sammlung.push({ schluessel: 'sammlung:unbewertet', text: 'Unbewertet', zahl: d.unbewertet,
      tat: () => h.springe('rating:0', ''), wort: `${d.unbewertet} Tracks ohne Sterne zeigen` });
  }
  if (d.analyse?.laeuft) {
    const bis = d.analyse.gesamt ?? '…';
    sammlung.push({ schluessel: 'sammlung:analyse', text: 'Analyse läuft', zahl: `${d.analyse.fertig}/${bis}`,
      tat: () => {}, aus: true, wort: `Die Stapelanalyse läuft: ${d.analyse.fertig} von ${bis}` });
  } else if (d.gesamt > 0 && d.ohneAnalyse !== null) {
    sammlung.push(d.ohneAnalyse > 0
      ? { schluessel: 'sammlung:analyse', text: 'Analysieren', zahl: d.ohneAnalyse, tat: () => h.analysieren(),
        wort: `${d.ohneAnalyse} Tracks ohne Tempo oder Tonart analysieren` }
      : { schluessel: 'sammlung:analyse', text: 'Alles analysiert', zahl: '✓', tat: () => {}, aus: true,
        wort: 'Alle Tracks haben Tempo und Tonart' });
  }
  teile.push(gruppe(doc, 'sammlung', 'Sammlung', 'ablage', sammlung, null));

  // -- Zuletzt geladen ------------------------------------------------------ Ohne Eintrag
  // steht nur der Titel: Laden geht in der Zeile über die Deckplakette, ein Knopf hier hätte
  // kein Ziel. Das Gruppenbild ist `laden` (Pfeil in einen Plattenteller) statt `verlauf`:
  // „zuletzt geladen“, dasselbe Bild wie vor den Deckplaketten.
  teile.push(gruppe(doc, 'zuletzt', 'Zuletzt geladen', 'laden',
    d.zuletzt.map((z) => ({
      schluessel: `zuletzt:${z.pfad}`, text: z.name, decks: z.decks,
      tat: () => h.springe(z.suche || z.name, ''),
      wort: z.decks ? `${z.name}, liegt auf Deck ${z.decks}: in der Liste zeigen` : `${z.name}: in der Liste zeigen`,
    })),
    null));

  // -- Playlists ------------------------------------------------------------
  teile.push(gruppe(doc, 'playlists', 'Playlists', 'noten',
    d.playlists.map((p) => ({
      schluessel: `playlist:${p.name}`, text: p.name, zahl: p.anzahl,
      tat: () => h.springe('', p.name), wort: `Playlist „${p.name}“ mit ${p.anzahl} Tracks`,
    })),
    { knopf: { schluessel: 'playlists:anlegen', text: 'Playlist', tat: () => h.markiereTreffer('playlist'),
        wort: 'Alle Treffer markieren und als Playlist speichern' } }));

  // -- Smart-Kisten ---------------------------------------------------------
  teile.push(gruppe(doc, 'kisten', 'Smart-Kisten', 'filter',
    d.kisten.map((k) => ({
      schluessel: `kiste:${k.name}`, text: k.name, unter: k.abfrage,
      tat: () => h.springe(k.abfrage, '', k.name), wort: `Smart-Kiste „${k.name}“, Frage: ${k.abfrage}`,
    })),
    { knopf: { schluessel: 'kisten:anlegen', text: 'Kiste', tat: () => h.zurSuche(),
        wort: 'Ins Suchfeld: eine Frage tippen und als Smart-Kiste merken' } }));

  // -- Schlagworte ----------------------------------------------------------
  teile.push(gruppe(doc, 'tags', 'Schlagworte', 'marke',
    d.tags.map((t) => ({
      schluessel: `tag:${t}`, text: t, tat: () => h.springe(`tag:${t}`, ''), wort: `Alles mit dem Schlagwort „${t}“`,
    })),
    { knopf: { schluessel: 'tags:anlegen', text: 'Schlagwort', tat: () => h.markiereTreffer('tags'),
        wort: 'Alle Treffer markieren und Schlagworte setzen' } }));

  // -- Ordner ---------------------------------------------------------------
  const ordner = d.ordner.map((o) => ({
    schluessel: `ordner:${o.pfad}`, text: o.name, zahl: o.anzahl,
    tat: () => h.springe(ordnerAbfrage(o.pfad), ''), wort: `Ordner ${o.pfad}, ${o.anzahl} Tracks: nur diese zeigen`,
  }));
  if (ordner.length > 0) {
    ordner.push({ schluessel: 'ordner:dazu', text: 'Ordner einlesen …', tat: () => h.ordnerOeffnen(),
      wort: 'Einen weiteren Ordner einlesen' });
  }
  teile.push(gruppe(doc, 'ordner', 'Ordner', 'ordner', ordner,
    { knopf: { schluessel: 'ordner:erst', text: 'Ordner', tat: () => h.ordnerOeffnen(),
      wort: 'Ordner einlesen' } }));

  // -- Aufnahmen ------------------------------------------------------------
  const auf = d.aufnahmen;
  teile.push(gruppe(doc, 'aufnahmen', 'Aufnahmen', 'aufnahme',
    (auf?.liste ?? []).map((a) => ({
      schluessel: `aufnahme:${a.pfad}`, text: a.name, zahl: kurzeDauer(a.dauerS),
      tat: () => (a.bekannt ? h.springe(a.name, '') : h.einlesen(auf.ordner)),
      wort: a.bekannt ? `Aufnahme ${a.name}: in der Liste zeigen` : `Aufnahme ${a.name}: den Aufnahmeordner in die Bibliothek einlesen`,
    })),
    // Solange die Liste gelesen wird (`null`), steht nur der Titel; ein Fehler bleibt ein Satz.
    auf === null
      ? null
      : auf.zustand === 'unlesbar' || auf.zustand === 'fehler'
        ? { satz: auf.zustand === 'fehler' ? 'Aufnahmen nicht abrufbar.' : `Aufnahmeordner nicht lesbar — ${auf.ordner}` }
        : { knopf: { schluessel: 'aufnahmen:los', text: 'Aufnahme', tat: () => h.zurAufnahme(),
            wort: 'Zur Aufnahme: eine Aufnahme benennen und starten' } }));

  // -- Beats ----------------------------------------------------------------
  teile.push(gruppe(doc, 'beats', 'Beats', 'sequenzer',
    d.beats.map((b) => ({
      schluessel: `beat:${b.pfad}`, text: b.name, zahl: kurzeDauer(b.dauerS),
      tat: () => h.springe(b.name, ''), wort: `Beat ${b.name}: in der Liste zeigen`,
    })),
    { knopf: { schluessel: 'beats:los', text: 'Beat', tat: () => h.zumSequenzer(),
        wort: 'Zum Sequenzer: ein Muster als Beat in die Bibliothek rechnen' } }));

  seite.replaceChildren(...teile);
  if (fokus) {
    for (const k of seite.querySelectorAll('button')) {
      if (k.dataset.schluessel === fokus) { k.focus(); break; }
    }
  }
}
