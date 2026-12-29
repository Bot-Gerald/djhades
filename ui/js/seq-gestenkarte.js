/**
 * Gestenkarte des Studios: Was Rack, Piano Roll und Studio mit Maus und Tasten können, gesammelt an einer Stelle.
 *
 * Gebaut im Baustein der Pult-Kürzelkarte (`.kuerzel-karte`, `.kuerzel-kopf`, `.karte-titel`), aber als echtes
 * `<dialog>` mit `showModal()`: Fokusfalle, Esc und die stillgelegte Fläche darunter bringt der Browser mit. Drei
 * Spalten: links das Rack, rechts das Studio, in der Mitte der Bereich, der unten gerade offen ist.
 */
import { symbol } from './symbole.js';
import { tasten } from './tasten-system.js';
import { ARBEITSBEREICH_TASTE } from './arbeitsbereich.js';
import { zifferFrei } from './ort-regeln.js';
import { KREIS_TASTE } from './seq-kreis-modell.js';

const bereich = (id, name, sym, ...reiter) => Object.freeze({ id, name, symbol: sym, reiter: Object.freeze(reiter) });

/**
 * Die Bereiche der Karte. Der erste und der letzte haben ihre eigene Spalte, die übrigen teilen sich die mittlere, in der
 * Reihenfolge des Docks. `reiter` nennt die Dockreiter, für die ein Bereich gilt: Ist einer davon offen, steht er vorn.
 */
export const BEREICHE = Object.freeze([
  bereich('rack', 'Rack', 'pads'),
  bereich('ablauf', 'Ablauf', 'ablauf', 'ablauf'),
  bereich('regler', 'Regler', 'geraet', 'geraet', 'ideen', 'effekte', 'schwung'),
  bereich('klaenge', 'Klänge', 'klang', 'klaenge'),
  bereich('rolle', 'Noten', 'noten', 'noten'),
  bereich('fahrten', 'Fahrten', 'kurve', 'fahrten'),
  bereich('mixer', 'Mixer', 'mixer', 'mixer'),
  bereich('griffe', 'Griffe', 'hand', 'griffe'),
  bereich('studio', 'Studio', 'sequenzer'),
]);
/** Was die mittlere Spalte zeigt, solange unten nichts offen ist. */
const VORGABE = 'rolle';
/** Der Bereich zu einem Dockreiter, sonst `null`. */
export const bereichZu = (reiter) => BEREICHE.find((b) => b.reiter.includes(reiter))?.id ?? null;

const geste = (wo, sym, wort, taste) => Object.freeze({ bereich: wo, symbol: sym, wort, taste });
/** Der Wechsel des Orts ist eine Zeile. Wo Strg + Ziffer frei ist (`zifferFrei`), nennt sie alle drei; im Browser gehört die Taste den
 * Registerkarten, dort steht der Wechsel zwischen Pult und Studio. */
const ZUM_PULT = geste('studio', 'decks', 'Pult', ARBEITSBEREICH_TASTE);
export const ORTE_GESTE = geste('studio', 'spuren', 'Orte', 'Strg + 1 … 3');

/** Was die Maus tut, mit oder ohne Zusatztaste davor. Alles Übrige ist eine Taste. */
export const MAUSGESTEN = Object.freeze(['Klick', 'Doppelklick', 'Rechtsklick', 'Rechts ziehen', 'Halten\u2060', 'Ziehen', 'Rad', 'Quer ziehen', 'Kante ziehen', 'Teil ziehen',
  'Rahmen ziehen', 'Taktzahlen ziehen', 'M / S ziehen', 'Klick auf S', 'Klick im Lineal']);

/**
 * Jede Zeile der Karte: `bereich` (aus `BEREICHE`), `symbol` (Name aus `symbole.js`), `wort` (Kurzwort, höchstens 12
 * Zeichen) und `taste`: Zusatztasten mit „ + “ davor, dann eine aus `MAUSGESTEN` oder eine Taste wie in der
 * Pult-Kürzelkarte. Mehrere Tasten trennt ein Leerzeichen, zwei Wege zum selben Ziel trennt „ oder “.
 */
export const GESTEN = Object.freeze([
  geste('rack', 'stift', 'Setzen', 'Klick'),
  geste('rack', 'fuellen', 'Malen', 'Ziehen'),
  geste('rack', 'radierer', 'Löschen', 'Rechtsklick'),
  geste('rack', 'anschlag', 'Anschlag', 'Alt + Ziehen'),
  geste('rack', 'kopie', 'Reihe legen', 'Umschalt + Ziehen'),
  geste('rack', 'akzent', 'Akzent', 'X'),
  geste('rack', 'anschlag', 'Leise', 'L'),
  geste('rack', 'zeiger', 'Langer Ton', 'Klick'),
  geste('rack', 'nebenraster', 'Freie Note', 'Klick'),
  geste('rack', 'anspielen', 'Anspielen', 'Halten\u2060'),
  geste('rack', 'tonfolge', 'Ton (Charon)', 'Alt + Rad'),
  geste('rack', 'zeiger', 'Zelle wählen', '← → ↑ ↓'),
  geste('rack', 'anschlag', 'Anschlag ±1', 'Umschalt + ↑ ↓'),
  geste('rack', 'region', 'Takte wählen', 'Taktzahlen ziehen'),
  geste('rack', 'kopie', 'Kopieren', 'Strg + C'),
  geste('rack', 'einfuegen', 'Einfügen', 'Strg + V'),
  geste('rack', 'stumm', 'Mehrere', 'M / S ziehen'),
  geste('rack', 'lupe', 'Zoom', 'Strg + Rad'),
  geste('rack', 'eq', 'Pegelbalken', 'Strg + Rad'),

  geste('rolle', 'stift', 'Zeichnen', 'W'),
  geste('rolle', 'zeiger', 'Auswählen', 'E'),
  geste('rolle', 'radierer', 'Radieren', 'R'),
  geste('rolle', 'rechts', 'Länge', 'Kante ziehen'),
  geste('rolle', 'zoomauswahl', 'Rahmen', 'Rahmen ziehen'),
  geste('rolle', 'schieben', 'Verschieben', '← → ↑ ↓'),
  geste('rolle', 'rechts', 'Länge', 'Umschalt + ← →'),
  geste('rolle', 'auf', 'Oktave', 'Umschalt + ↑ ↓'),
  geste('rolle', 'quantisieren', 'Quantisieren', 'Q'),
  geste('rolle', 'akzent', 'Akzent', 'X'),
  geste('rolle', 'anschlag', 'Anschlag', 'Quer ziehen'),
  geste('rolle', 'gleiten', 'Gleiten', 'B'),
  geste('rolle', 'plus', 'Neue Note', 'Enter'),
  geste('rolle', 'weg', 'Löschen', 'Entf'),
  geste('rolle', 'kopie', 'Kopieren', 'Strg + C'),
  geste('rolle', 'kopie', 'Kopie ziehen', 'Strg + Ziehen'),
  geste('rolle', 'einfuegen', 'Einfügen', 'Strg + V'),
  geste('rolle', 'doppeln', 'Doppeln', 'Strg + D'),
  geste('rolle', 'mehr', 'Menü', 'Rechtsklick'),

  geste('ablauf', 'stumm', 'Feld an/aus', 'Klick'),
  geste('ablauf', 'fuellen', 'Felder malen', 'Ziehen'),
  geste('ablauf', 'schieben', 'Umstellen', 'Teil ziehen'),
  geste('ablauf', 'rechts', 'Wiederholen', 'Kante ziehen oder + −'),
  geste('ablauf', 'name', 'Name', 'Doppelklick oder F2'),
  geste('ablauf', 'weg', 'Herausnehmen', 'Entf'),
  geste('ablauf', 'spiel', 'Ab hier', 'Klick im Lineal'),
  geste('ablauf', 'clubfilter', 'Filterfahrt', 'Ziehen'),
  geste('ablauf', 'hand', 'Perle fahren', 'Ziehen'),
  geste('ablauf', 'x', 'Abbrechen', 'Esc'),

  geste('regler', 'hand', 'Stellen', 'Ziehen'),
  geste('regler', 'lupe', 'Fein', 'Umschalt + Ziehen'),
  geste('regler', 'auf', 'Schrittweise', '↑ ↓ oder Strg + Rad'),
  geste('regler', 'neu', 'Grundstand', 'Doppelklick oder Entf'),
  geste('regler', 'tastatur', 'Zahl tippen', 'Enter'),
  geste('regler', 'haken', 'Behalten', 'B'),
  geste('regler', 'feder', 'Schwingen', 'Rechts ziehen'),
  geste('regler', 'mehr', 'Menü', 'Rechtsklick'),
  geste('regler', 'x', 'Abbrechen', 'Esc'),

  geste('klaenge', 'kopfhoerer', 'Anhören', 'Klick'),
  geste('klaenge', 'zeiger', 'Blättern', '← → ↑ ↓'),
  geste('klaenge', 'haken', 'Behalten', 'Enter'),
  geste('klaenge', 'plus', 'Neue Spur', 'Umschalt + Enter'),
  geste('klaenge', 'zurueck', 'Verwerfen', 'Esc'),

  geste('fahrten', 'stift', 'Malen', 'Ziehen'),
  geste('fahrten', 'kurvegerade', 'Gerade', 'Umschalt + Ziehen'),
  geste('fahrten', 'raster', 'Ohne Raster', 'Alt + Ziehen'),
  geste('fahrten', 'plus', 'Punkt setzen', 'Klick oder Enter'),
  geste('fahrten', 'weg', 'Punkt weg', 'Rechtsklick oder Entf'),
  geste('fahrten', 'zeiger', 'Punkt wählen', '← →'),
  geste('fahrten', 'auf', 'Punkt heben', '↑ ↓'),
  geste('fahrten', 'kurve', 'Form', 'K'),
  geste('fahrten', 'lupe', 'Zoom', 'Strg + Rad'),
  geste('fahrten', 'x', 'Abbrechen', 'Esc'),

  geste('mixer', 'hand', 'Stellen', 'Ziehen'),
  geste('mixer', 'lupe', 'Fein', 'Umschalt + Ziehen'),
  geste('mixer', 'auf', 'Schrittweise', '↑ ↓ oder Strg + Rad'),
  geste('mixer', 'neu', 'Grundstand', 'Doppelklick oder Entf'),
  geste('mixer', 'tastatur', 'Zahl tippen', 'Enter'),
  geste('mixer', 'mehr', 'Menü', 'Rechtsklick'),
  geste('mixer', 'kopfhoerer', 'Nur diese', 'Strg + Klick auf S'),
  geste('mixer', 'x', 'Abbrechen', 'Esc'),

  geste('griffe', 'hand', 'Greifen', 'Halten\u2060'),
  geste('griffe', 'wirbel', 'Stottern', '1 … 6'),
  geste('griffe', 'umkehren', 'Rückwärts', '7'),
  geste('griffe', 'spule', 'Bandstopp', '8'),
  geste('griffe', 'spule', 'Anlauf\u2060\u2060', '9'),
  geste('griffe', 'tor', 'Takttor', 'Q'),
  geste('griffe', 'raster', 'Zerlegen', 'W'),
  geste('griffe', 'hochpass', 'Höhenflug', 'E'),
  geste('griffe', 'tiefpass', 'Tauchgang', 'R'),
  geste('griffe', 'echo', 'Echo-Wurf', 'T'),
  geste('griffe', 'auf', 'Stärke', '↑ ↓'),
  geste('griffe', 'x', 'Alles los', 'Esc'),

  geste('studio', 'spiel', 'Start/Stopp', 'Leertaste'),
  geste('studio', 'fximpact', 'Drop halten', '0'),
  geste('studio', 'schleife', 'Kreis', KREIS_TASTE),
  geste('studio', 'schleife', 'Kreisklammer', 'Strg + Rad'),
  geste('studio', 'block', 'Muster', '1 … 8'),
  geste('studio', 'pads', 'Besetzung', 'Umschalt + 1 … 8'),
  geste('studio', 'pads', 'Nur solange', 'Halten\u2060'),
  geste('studio', 'musterfolge', 'An die Kette', 'Strg + Klick'),
  geste('studio', 'stumm', 'Stumm', 'M'),
  geste('studio', 'kopfhoerer', 'Allein', 'S'),
  geste('studio', 'suche', 'Klang suchen', 'K'),
  geste('studio', 'sichern', 'Sichern', 'Strg + S'),
  geste('studio', 'verlauf', 'So war es', 'Umschalt + B'),
  geste('studio', 'zurueck', 'Zurück', 'Strg + Z'),
  geste('studio', 'vor', 'Vor', 'Strg + Y'),
  geste('studio', 'anfang', 'Anfang', 'Pos1'),
  geste('studio', 'galaxie', 'Galaxie groß', 'F'),
  ZUM_PULT,
  geste('studio', 'frage', 'Gesten', '?'),
]);

/**
 * Zerlegt `taste` in ihre Wege: je Weg die Zusatztasten, dazu entweder die Mausgeste oder die Tasten. Eine Reihe wie
 * „1 … 8“ bleibt ein Stück.
 */
export function wege(taste) {
  return taste.split(' oder ').map((weg) => {
    const mods = weg.split(' + '), kern = mods.pop();
    if (MAUSGESTEN.includes(kern)) return { mods, maus: kern, tasten: [] };
    return { mods, maus: null, tasten: /^\S+ … \S+$/.test(kern) ? [kern] : kern.split(' ') };
  });
}

/** Je Wurzel eine Karte: Ein zweiter Ruf gibt dieselbe Schnittstelle zurück, statt einen zweiten Dialog anzulegen. */
const karten = new WeakMap();
let laufnummer = 0;

/**
 * Legt beim ersten Ruf ein `<dialog class="kuerzel-karte seq-gestenkarte">` in `wurzel` an (die Studiokarte).
 * `oeffne(reiter)` = `showModal()`, vorn der Bereich des offenen Dockreiters, Fokus auf „Schließen“; Esc, „Schließen“ und
 * ein Klick neben die Karte schließen, danach kehrt der Fokus zum Auslöser zurück. Ohne `showModal` (Node-Proben) baut
 * sie nichts und liefert Stummel.
 *
 * @param {Element} wurzel
 * @returns {{oeffne(reiter?: string|null): void, schliesse(): void, offen(): boolean, bereich(): string, zerstoere(): void}}
 */
export function ruesteGestenkarte(wurzel) {
  const stummel = { oeffne() {}, schliesse() {}, offen: () => false, bereich: () => VORGABE, zerstoere() {} };
  const doc = wurzel?.ownerDocument ?? globalThis.document;
  if (!wurzel || !doc || typeof doc.createElement !== 'function') return stummel;
  const vorhanden = karten.get(wurzel);
  if (vorhanden) return vorhanden;
  const dlg = doc.createElement('dialog');
  if (typeof dlg.showModal !== 'function') return stummel;

  const el = (tag, klasse = '', text = null) => {
    const e = doc.createElement(tag);
    if (klasse) e.className = klasse;
    if (text !== null) e.textContent = text;
    return e;
  };
  /** Ein Symbol aus `symbole.js`; ohne SVG-Dokument (Modellproben) ein leerer Platzhalter. */
  const bild = (name, groesse = 16) => (typeof doc.createElementNS === 'function' ? symbol(name, groesse, doc) : el('span', 'sym'));

  const nr = ++laufnummer;
  dlg.className = 'kuerzel-karte seq-gestenkarte';
  dlg.setAttribute('aria-labelledby', `seq-gestenkarte-titel-${nr}`);
  const kopf = el('div', 'kuerzel-kopf');
  const titel = el('h2', 'karte-titel', 'Gesten');
  titel.id = `seq-gestenkarte-titel-${nr}`;
  const zu = el('button', 'knopf knopf-still seq-gestenkarte-zu');
  zu.type = 'button';
  zu.append(bild('x'));
  zu.setAttribute('aria-label', 'Schließen (Esc)');
  zu.title = 'Schließen (Esc)';
  kopf.append(titel, zu);

  /** Tasten als Kappen, was die Maus tut als Wort daneben. */
  const zeile = (g) => {
    const z = el('li', 'seq-geste'), wie = el('span', 'seq-geste-wie');
    wege(tasten(g.taste)).forEach((w, i) => {
      if (i) wie.append(el('span', 'seq-geste-oder', 'oder'));
      wie.append(...[...w.mods, ...w.tasten].map((k) => el('kbd', '', k)));
      if (w.maus) wie.append(el('span', 'seq-geste-maus', w.maus));
    });
    z.append(bild(g.symbol), el('span', 'seq-geste-wort', g.wort), wie);
    return z;
  };
  const ziffern = zifferFrei(doc.defaultView ?? {});
  const listeVon = (b) => {
    const liste = el('ul', 'seq-gesten-liste');
    liste.append(...GESTEN.filter((g) => g.bereich === b.id).map((g) => zeile(g === ZUM_PULT && ziffern ? ORTE_GESTE : g)));
    return liste;
  };
  const eigeneSpalte = (b) => {
    const spalte = el('section', 'seq-gesten-spalte'), spaltenKopf = el('h3', 'seq-gesten-kopf');
    spalte.dataset.bereich = b.id;
    spaltenKopf.id = `seq-gesten-${b.id}-${nr}`;
    spaltenKopf.append(bild(b.symbol), el('span', '', b.name));
    spalte.setAttribute('aria-labelledby', spaltenKopf.id);
    spalte.append(spaltenKopf, listeVon(b));
    return spalte;
  };

  // Die mittlere Spalte: ein Zeichen je Bereich, der gewählte mit seinem Namen. Alle Listen liegen übereinander, darum
  // behält die Karte ihre Höhe, gleich welcher Bereich vorn steht.
  const mitte = el('section', 'seq-gesten-spalte'), reiter = el('div', 'seq-gesten-reiter'), stapel = el('div', 'seq-gesten-stapel');
  reiter.setAttribute('role', 'tablist');
  reiter.setAttribute('aria-label', 'Bereich');
  let vorn = VORGABE;
  const faecher = BEREICHE.slice(1, -1).map((b) => {
    const knopf = el('button', 'seq-gesten-knopf'), fach = el('div', 'seq-gesten-fach');
    knopf.type = 'button';
    knopf.id = `seq-gesten-${b.id}-${nr}`;
    knopf.title = b.name;
    knopf.setAttribute('role', 'tab');
    knopf.setAttribute('aria-label', b.name);
    knopf.append(bild(b.symbol), el('span', '', b.name));
    knopf.addEventListener('click', () => zeige(b.id));
    fach.dataset.bereich = b.id;
    fach.setAttribute('role', 'tabpanel');
    fach.setAttribute('aria-labelledby', knopf.id);
    fach.append(listeVon(b));
    return { id: b.id, knopf, fach };
  });
  function zeige(id) {
    vorn = id;
    for (const f of faecher) {
      f.knopf.setAttribute('aria-selected', String(f.id === id));
      f.knopf.tabIndex = f.id === id ? 0 : -1;
      f.fach.dataset.vorn = String(f.id === id);
    }
  }
  reiter.addEventListener('keydown', (e) => {
    const seite = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
    if (!seite) return;
    e.preventDefault();
    e.stopPropagation();
    const f = faecher[(faecher.findIndex((x) => x.id === vorn) + seite + faecher.length) % faecher.length];
    zeige(f.id);
    f.knopf.focus({ preventScroll: true });
  });
  reiter.append(...faecher.map((f) => f.knopf));
  stapel.append(...faecher.map((f) => f.fach));
  mitte.append(reiter, stapel);
  zeige(VORGABE);

  const spalten = el('div', 'seq-gesten-spalten');
  spalten.append(eigeneSpalte(BEREICHE[0]), mitte, eigeneSpalte(BEREICHE.at(-1)));
  dlg.append(kopf, spalten);
  wurzel.append(dlg);

  // Wohin der Fokus beim Schließen zurückgeht.
  let ausloeser = null;
  dlg.addEventListener('close', () => {
    const ziel = ausloeser;
    ausloeser = null;
    if (ziel && ziel !== doc.body && ziel.isConnected && typeof ziel.focus === 'function') ziel.focus({ preventScroll: true });
  });
  zu.addEventListener('click', () => dlg.close());
  // Ein Klick neben die Karte trifft den Dialog selbst (der Grund ist sein `::backdrop`); ein Klick auf seinen
  // Innenrand trifft ihn ebenfalls, liegt aber im Rechteck und schließt darum nicht.
  dlg.addEventListener('click', (e) => {
    if (e.target !== dlg) return;
    const r = dlg.getBoundingClientRect();
    if (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom) dlg.close();
  });

  const schnittstelle = {
    oeffne(offenerReiter = null) {
      if (dlg.open) return;
      zeige(bereichZu(offenerReiter) ?? vorn);
      ausloeser = doc.activeElement;
      dlg.showModal();
      zu.focus({ preventScroll: true });
    },
    schliesse() {
      if (dlg.open) dlg.close();
    },
    offen: () => dlg.open,
    bereich: () => vorn,
    zerstoere() {
      ausloeser = null;
      if (dlg.open) dlg.close();
      dlg.remove();
      karten.delete(wurzel);
    },
  };
  karten.set(wurzel, schnittstelle);
  return schnittstelle;
}
