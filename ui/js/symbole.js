// Der Symbolsatz der Oberfläche — selbst gezeichnet, kein fremdes Icon-Set.

const NS = 'http://www.w3.org/2000/svg';

/** Kantenlänge des Rasters, auf das alle Symbole gezeichnet sind. */
export const SYMBOL_RASTER = 16;

const LINIE = { fill: 'none', stroke: 'currentColor', 'stroke-width': '1.5', 'stroke-linecap': 'round', 'stroke-linejoin': 'round' };
const FLAECHE = { fill: 'currentColor' };

/** Kurzschreibweisen: ein Strichpfad, eine gefüllte Fläche. */
const strich = (d, mehr = {}) => ['path', { d, ...LINIE, ...mehr }];
const flaeche = (d) => ['path', { d, ...FLAECHE }];
const kreis = (cx, cy, r, gefuellt = false) => ['circle', { cx: String(cx), cy: String(cy), r: String(r), ...(gefuellt ? FLAECHE : LINIE) }];
const kasten = (x, y, w, h, rx = 1.5, gefuellt = false) =>
  ['rect', { x: String(x), y: String(y), width: String(w), height: String(h), rx: String(rx), ...(gefuellt ? FLAECHE : LINIE) }];

/** Eine Ellipse als Pfad (der Satz kennt nur path, circle und rect). */
const oval = (cx, cy, rx, ry) => strich(`M${cx - rx} ${cy}a${rx} ${ry} 0 10${2 * rx} 0a${rx} ${ry} 0 10${-2 * rx} 0z`);

const gestrichelt = (x, y, w, h, rx = 1.5) =>
  ['rect', { x: String(x), y: String(y), width: String(w), height: String(h), rx: String(rx), ...LINIE, 'stroke-dasharray': '2 2' }];

/** Die Teile des Kopfhörers — `kopfhoerer` und `kopfhoereraus` zeichnen dasselbe Gerät. */
const KOPFHOERER = [strich('M2.5 10V8a5.5 5.5 0 0111 0v2'), kasten(1.5, 9.5, 3.2, 4.5, 1, true), kasten(11.3, 9.5, 3.2, 4.5, 1, true)];

/**
 * Name → Liste von `[element, attribute]`.
 *
 * Die Namen sind die Bedeutung, nicht das Bild: `stumm` und nicht
 * „lautsprecher-kreuz“. Wer das Bild tauscht, fasst keinen Aufrufer an.
 */
export const SYMBOL_DATEN = Object.freeze({
  // ── Transport ─────────────────────────────────────────────────────────
  spiel: [flaeche('M4 2.5v11l9.5-5.5z')],
  pause: [kasten(3.5, 3, 3, 10, 0.8, true), kasten(9.5, 3, 3, 10, 0.8, true)],
  halt: [kasten(3.5, 3.5, 9, 9, 1, true)],
  anfang: [strich('M3.5 3v10', { 'stroke-width': '1.8' }), flaeche('M13 3v10L5.5 8z')],
  // Zwei Halbbögen mit je einer Spitze.
  schleife: [strich('M2.5 7.5v-1A2.5 2.5 0 015 4h7.5'), strich('M10.5 2l2 2-2 2'), strich('M13.5 8.5v1A2.5 2.5 0 0111 12H3.5'), strich('M5.5 10l-2 2 2 2')],
  aufnahme: [kreis(8, 8, 6), kreis(8, 8, 2.8, true)],

  // ── Werkzeuge des Schnitts ────────────────────────────────────────────
  zeiger: [flaeche('M3 1.5l9.5 7-4.2.7 2.4 4.6-1.8.9-2.4-4.6L3 13z')],
  stift: [strich('M11.2 1.6l3.2 3.2-8.6 8.6-4 .8.8-4z'), strich('M9.6 3.2l3.2 3.2')],
  klinge: [strich('M2 12.5L10.5 4l3.5 3.5L9 12.5z'), strich('M8 1v14', { 'stroke-dasharray': '2 2' })],
  // Ein Schnipsel nach dem anderen: die Klinge, darunter der Weg weiter.
  klingefolge: [strich('M2 9L8.5 2.2l3 3L7.5 9z'), strich('M2 12.8h11.5'), strich('M11 10.3l2.5 2.5-2.5 2.5')],
  stumm: [flaeche('M2 6h3l3.5-3v10L5 10H2z'), strich('M11 6l4 4M15 6l-4 4')],
  schieben: [kasten(1.5, 3.5, 13, 9), strich('M4.5 8h7M6.5 6L4.5 8l2 2M9.5 6l2 2-2 2')],
  lupe: [kreis(6.8, 6.8, 4.6), strich('M10.4 10.4L14.5 14.5', { 'stroke-width': '1.8' })],
  magnet: [strich('M3 2v6a5 5 0 0010 0V2h-3v6a2 2 0 01-4 0V2z'), strich('M3 5h3M10 5h3')],
  hand: [strich('M5 8V3.5a1 1 0 012 0V7m0-4.5a1 1 0 012 0V7m0-3.5a1 1 0 012 0V8m0-2.5a1 1 0 012 0v4a4.5 4.5 0 01-4.5 4.5h-1A4 4 0 014 12.2L2.3 9.3a1 1 0 011.7-1L5 9.5', { 'stroke-width': '1.3' })],
  // Einrasten: der Griff bleibt gehalten, bis man ihn löst.
  schloss: [kasten(3.5, 7.5, 9, 6, 1, true), strich('M5.5 7.5V5a2.5 2.5 0 015 0v2.5')],

  // ── Bearbeiten ────────────────────────────────────────────────────────
  zurueck: [strich('M6 3L2 7l4 4', { 'stroke-width': '1.6' }), strich('M2.5 7H10a4 4 0 010 8H7', { 'stroke-width': '1.6' })],
  vor: [strich('M10 3l4 4-4 4', { 'stroke-width': '1.6' }), strich('M13.5 7H6a4 4 0 000 8h3', { 'stroke-width': '1.6' })],
  kopie: [kasten(5, 5, 9, 9), strich('M11 5V3.5A1.5 1.5 0 009.5 2h-6A1.5 1.5 0 002 3.5v6A1.5 1.5 0 003.5 11H5')],
  // Name: ein Blatt mit einer Unterschrift (Umbenennen im Ablauf).
  name: [kasten(3, 1.8, 10, 12.4), strich('M5.6 5h4.8M5.6 7.6h4.8'), strich('M5.6 11.6c1-1.6 1.7-1.6 1.9-.4s1 .9 1.6-.1 1-.5 1.3.3')],
  weg: [strich('M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.6 9h5.8l.6-9')],
  plus: [strich('M8 3v10M3 8h10', { 'stroke-width': '1.7' })],
  minus: [strich('M3 8h10', { 'stroke-width': '1.7' })],
  // Mehr: drei Punkte — der Knopf des Werkzeugbandes, hinter dem die Gruppen liegen, für die in der Zeile kein Platz mehr ist.
  mehr: [kreis(3, 8, 1.3, true), kreis(8, 8, 1.3, true), kreis(13, 8, 1.3, true)],
  x: [strich('M4 4l8 8M12 4l-8 8', { 'stroke-width': '1.6' })],
  haken: [strich('M3 8.5l3.2 3.2L13 4.8', { 'stroke-width': '1.8' })],
  // Dunkel zuerst, dann heller: ein voller und ein offener Kreis, dazwischen die Richtung.
  dunkelhell: [kreis(3.4, 8, 2.5, true), strich('M7.3 8h1.6M7.7 6.2L9.4 8 7.7 9.8', { 'stroke-width': '1.3' }), kreis(12.9, 8, 2, false)],
  suche: [kreis(7, 7, 4.5), strich('M10.5 10.5L14 14', { 'stroke-width': '1.6' })],
  neu: [strich('M13 8a5 5 0 11-1.6-3.7M13 2.5V5h-2.5')],
  auf: [strich('M4 10l4-4 4 4', { 'stroke-width': '1.7' })],
  ab: [strich('M4 6l4 4 4-4', { 'stroke-width': '1.7' })],
  links: [strich('M10 4L6 8l4 4', { 'stroke-width': '1.7' })],
  rechts: [strich('M6 4l4 4-4 4', { 'stroke-width': '1.7' })],
  export: [strich('M8 2v8M5 5l3-3 3 3'), strich('M2.5 9.5v3A1.5 1.5 0 004 14h8a1.5 1.5 0 001.5-1.5v-3')],
  ordner: [strich('M2 4.5A1.5 1.5 0 013.5 3h3l1.5 2h4.5A1.5 1.5 0 0114 6.5v5a1.5 1.5 0 01-1.5 1.5h-9A1.5 1.5 0 012 11.5z')],

  // ── Bereiche und Geräte ───────────────────────────────────────────────
  audio: [flaeche('M2 6h3l3.5-3v10L5 10H2z'), strich('M11 5.6a3.4 3.4 0 010 4.8M13 3.6a6.2 6.2 0 010 8.8')],
  ansicht: [kasten(1.5, 2.5, 13, 9), strich('M5.5 14h5M8 11.5V14')],
  bedienung: [kreis(8, 8, 6), strich('M8 8V4', { 'stroke-width': '1.7' })],
  klang: [strich('M1.5 8h2l1.3-4.5 2.2 9 2.2-7 1.3 4.5 1-2h3')],
  agent: [strich('M2.5 4A1.5 1.5 0 014 2.5h8A1.5 1.5 0 0113.5 4v5.5A1.5 1.5 0 0112 11H8l-3 2.7V11H4a1.5 1.5 0 01-1.5-1.5z'), strich('M5.5 6.8h5')],
  kopfhoerer: [...KOPFHOERER],
  box: [kasten(3.5, 1.5, 9, 13), kreis(8, 10, 2.4), kreis(8, 4.8, 0.9, true)],
  mikro: [kasten(5.7, 1.5, 4.6, 8, 2.3), strich('M3.5 7.5a4.5 4.5 0 009 0M8 12v2.5')],
  // Was am Rechner klingt: der Bildschirm (`ansicht`), darin ein Ausschlag.
  rechner: [kasten(1.5, 2.5, 13, 9), strich('M5.5 14h5M8 11.5V14'), strich('M4.8 8V6M8 9.2V4.8M11.2 8V6')],
  uhr: [kreis(8, 8, 6), strich('M8 4.5V8l2.3 1.8')],
  schutz: [strich('M8 1.7l5.3 2v3.8c0 3-2.1 5.5-5.3 6.7-3.2-1.2-5.3-3.7-5.3-6.7V3.7z')],
  welle: [strich('M2 8h1M5 5v6M8 2.5v11M11 5.5v5M14 7v2', { 'stroke-width': '1.6' })],
  // Die 3D-Ansicht eines Decks: ein schräger Boden, darauf ein Gebirgskamm. Der Kamm steigt aus der Hinterkante
  // auf, sein Tal hält Abstand zu ihr.
  landschaft: [strich('M1.5 14.5L4.5 11.5H14.5L11.5 14.5z'), strich('M4.5 11.5L7 5.5l2 3L11.5 2.5 14.5 11.5')],
  decks: [kreis(5, 8, 3.2), kreis(11, 8, 3.2), kreis(5, 8, 0.7, true), kreis(11, 8, 0.7, true)],
  // Eine gesungene Zeile als Töne: Balken, die steigen und fallen.
  melodie: [strich('M1.8 11.6h2.6M5.4 8h2.6M9 4.4h2.6M12.4 8h1.8', { 'stroke-width': '2.2' })],
  noten: [strich('M6 12V3.5l7-1.5v8.5'), kreis(4.3, 12, 1.7, true), kreis(11.3, 10.5, 1.7, true)],
  // Der Sequenzer: ein Schrittmuster aus zwei Spuren zu vier Schritten — ein gesetzter Schritt ist ein Balken, ein
  // leerer ein Punkt (oben 1 und 3, unten 2 und 4). Es steht in der Kopfleiste neben dem Schnitt, dessen Bild Clips
  // auf Spuren sind.
  sequenzer: [
    kasten(1.5, 2.5, 2.5, 4.5, 0.6, true), kreis(6.25, 4.75, 1, true), kasten(8.5, 2.5, 2.5, 4.5, 0.6, true), kreis(13.25, 4.75, 1, true),
    kreis(2.75, 11.25, 1, true), kasten(5, 9, 2.5, 4.5, 0.6, true), kreis(9.75, 11.25, 1, true), kasten(12, 9, 2.5, 4.5, 0.6, true),
  ],

  // ── Das Werkzeugband des Schnitts
  // Jede Bedeutung hat ihr eigenes Bild. Teilen am Abspielkopf: ein Clip, in der Mitte
  // geteilt, darüber der Kopf.
  teilenkopf: [flaeche('M5.5 1.5h5L8 5z'), strich('M8 5v9.5', { 'stroke-width': '1.3' }), strich('M6.5 7.5H3a1 1 0 00-1 1v4a1 1 0 001 1h3.5'), strich('M9.5 7.5H13a1 1 0 011 1v4a1 1 0 01-1 1H9.5')],
  einfuegen: [strich('M6 3H4.5A1.5 1.5 0 003 4.5v8A1.5 1.5 0 004.5 14h7a1.5 1.5 0 001.5-1.5v-8A1.5 1.5 0 0011.5 3H10'), kasten(6, 1.5, 4, 3, 1), strich('M5.5 8h5M5.5 10.5h3')],
  // Doppeln: der Clip und gleich dahinter sein gestrichelter Zwilling.
  doppeln: [kasten(1.5, 4, 7, 8), gestrichelt(8.5, 4, 6, 8)],
  verbinden: [strich('M8 3.5v9'), strich('M2 8h4M4 5.5L6.5 8 4 10.5'), strich('M14 8h-4M12 5.5L9.5 8l2.5 2.5')],
  // Wegnehmen, die Spur rückt nach: die Lücke (gestrichelt) und der Pfeil, der den Rest heranzieht.
  nachruecken: [gestrichelt(1.5, 4, 5, 8), strich('M14.5 8h-5M12 5.5L9.5 8l2.5 2.5')],
  nachrueckenalle: [gestrichelt(1.5, 2, 4.5, 4.5), strich('M14.5 4.25H10M12 2.25L10 4.25l2 2'), gestrichelt(1.5, 9.5, 4.5, 4.5), strich('M14.5 11.75H10M12 9.75l-2 2 2 2')],
  marke: [strich('M4 14.5V2'), flaeche('M4 2.5h8.5L10 5.5l2.5 3H4z')],
  markeweg: [strich('M4 14.5V2M4 2.5h8.5L10 5.5l2.5 3H4'), strich('M9 11l4 4M13 11l-4 4')],
  region: [strich('M2.5 4v8M13.5 4v8'), flaeche('M4 6.5h8v3H4z')],
  regionmarken: [flaeche('M6.5 1.5h3L8 4.5z'), strich('M2.5 6.5v8M13.5 6.5v8M2.5 11h11')],
  // Tempo angleichen: eine Welle, die sich auf das Raster legt.
  warp: [strich('M1.5 8C2.9 3 4.7 3 6 8C7.3 13 9.1 13 10.5 8C11.4 4.8 12.6 4.8 14.5 8')],
  // Die Spurhöhe: je höher die Spur, desto weniger und dicker die Streifen.
  kompakt: [kasten(2, 2, 12, 2.2, 0.6, true), kasten(2, 5.2, 12, 2.2, 0.6, true), kasten(2, 8.4, 12, 2.2, 0.6, true), kasten(2, 11.6, 12, 2.2, 0.6, true)],
  normal: [kasten(2, 2.5, 12, 3, 0.6, true), kasten(2, 6.5, 12, 3, 0.6, true), kasten(2, 10.5, 12, 3, 0.6, true)],
  gross: [kasten(2, 2.5, 12, 5.5, 0.8, true), kasten(2, 9, 12, 5.5, 0.8, true)],
  // Zoom: auf die Auswahl (Pfeil zwischen zwei Kanten), auf die Marke (Fadenkreuz), aufs ganze Stück (vier Ecken).
  zoomauswahl: [strich('M2 3v10M14 3v10'), strich('M4.5 8h7M6.5 5.5L4 8l2.5 2.5M9.5 5.5L12 8l-2.5 2.5')],
  zoommarke: [kreis(8, 8, 4.5), kreis(8, 8, 1.2, true), strich('M8 1v3M8 12v3M1 8h3M12 8h3')],
  stueck: [strich('M2 6V2h4M14 6V2h-4M2 10v4h4M14 10v4h-4')],
  // Die Bühne des Studios: ein Kern und zwei nachlaufende Arme.
  galaxie: [kreis(8, 8, 1.6, true), strich('M7.4 4.8C8.0 4.9 9.7 4.5 10.5 5.1C11.4 5.7 12.5 7.0 12.6 8.2C12.8 9.4 12.4 11.4 11.3 12.5C10.2 13.5 7.1 14.1 6.3 14.5'), strich('M8.6 11.2C8.0 11.1 6.3 11.5 5.5 10.9C4.6 10.3 3.5 9.0 3.4 7.8C3.2 6.6 3.6 4.6 4.7 3.5C5.8 2.5 8.9 1.9 9.7 1.5')],
  // Abschnitte: gruppieren, auflösen, verknüpft wiederholen, eigenständig kopieren.
  abschnitt: [gestrichelt(1.5, 2.5, 13, 11), kasten(4, 6, 3.5, 4, 0.6, true), kasten(9, 6, 3.5, 4, 0.6, true)],
  aufloesen: [strich('M6 2.5H3.5A1.5 1.5 0 002 4v8a1.5 1.5 0 001.5 1.5H6'), strich('M10 2.5h2.5A1.5 1.5 0 0114 4v8a1.5 1.5 0 01-1.5 1.5H10'), kasten(7, 6, 2, 4, 0.5, true)],
  verknuepfen: [kasten(1.5, 5.5, 8, 5, 2.5), kasten(6.5, 5.5, 8, 5, 2.5)],
  abschnittkopie: [gestrichelt(2, 2, 12, 12), strich('M8 5.5v5M5.5 8h5')],

  // ── Der Inspektor der Schnittseite
  // Eine Fläche mit einer Spalte rechts: der Griff im Band, der ihn auf- und zuklappt.
  inspektor: [kasten(1.5, 2.5, 13, 11), strich('M9.5 2.5v11'), strich('M11.5 6h1.5M11.5 8.5h1.5')],
  // Die Abschnitte des Inspektors: Slices = ein Clip in drei Stücke geteilt, Spektrum = Frequenzbalken, Stems = Schichten übereinander.
  // Abschnitte und Pegel haben ihre Bilder schon (`abschnitt`, `fader`).
  slices: [kasten(1.5, 4.5, 3.8, 7, 0.8), kasten(6.1, 4.5, 3.8, 7, 0.8), kasten(10.7, 4.5, 3.8, 7, 0.8)],
  spektrum: [kasten(1.6, 8, 2.2, 5.5, 0.4, true), kasten(5.2, 3.5, 2.2, 10, 0.4, true), kasten(8.8, 6, 2.2, 7.5, 0.4, true), kasten(12.4, 9.5, 2.2, 4, 0.4, true)],
  stems: [strich('M8 2.5L14 5.5 8 8.5 2 5.5z'), strich('M2 8.5l6 3 6-3'), strich('M2 11.5l6 3 6-3')],
  // Einfrieren in der Spur-Ansicht: ein Eiskristall, sechs Arme.
  frost: [strich('M8 1.8v12.4M2.6 4.9l10.8 6.2M13.4 4.9L2.6 11.1'), strich('M6.3 2.9L8 4.4l1.7-1.5M6.3 13.1L8 11.6l1.7 1.5')],

  // ── Einstellungsseite
  // Jedes Symbol steht neben seinem Wort: Zeile, Bereich und Schalter tragen den
  // Namen, das Bild begleitet.
  zahnrad: [
    strich('M6.74 2.95L6.84 1.1H9.16L9.26 2.95L10.68 3.54L12.06 2.3L13.7 3.94L12.46 5.32L13.05 6.74L14.9 6.84V9.16L13.05 9.26L12.46 10.68L13.7 12.06L12.06 13.7L10.68 12.46L9.26 13.05L9.16 14.9H6.84L6.74 13.05L5.32 12.46L3.94 13.7L2.3 12.06L3.54 10.68L2.95 9.26L1.1 9.16V6.84L2.95 6.74L3.54 5.32L2.3 3.94L3.94 2.3L5.32 3.54Z', { 'stroke-width': '1.4' }),
    kreis(8, 8, 2.2),
  ],
  // Ein ausgelenktes Pendel; der leere Ring ist die gerade Stelle.
  schwung: [strich('M2 2.2h12M8 2.2l3.4 8.2'), kreis(12.2, 12.2, 2, true), kreis(5.6, 12.6, 1.1)],
  // Die Sprache: eine Weltkugel mit Längen- und Breitengrad.
  welt: [kreis(8, 8, 6.2), strich('M1.8 8h12.4M8 1.8c2.2 1.7 3.2 3.8 3.2 6.2S10.2 12.5 8 14.2M8 1.8C5.8 3.5 4.8 5.6 4.8 8s1 4.5 3.2 6.2')],
  sonne: [kreis(8, 8, 2.8), strich('M8 1.5v1.7M8 12.8v1.7M1.5 8h1.7M12.8 8h1.7M3.4 3.4l1.2 1.2M11.4 11.4l1.2 1.2M12.6 3.4l-1.2 1.2M4.6 11.4l-1.2 1.2')],
  mond: [strich('M13.2 10.1A5.6 5.6 0 0 1 5.9 2.8a5.6 5.6 0 1 0 7.3 7.3z')],
  pads: [kasten(2, 2, 5, 5, 1), kasten(9, 2, 5, 5, 1), kasten(2, 9, 5, 5, 1), kasten(9, 9, 5, 5, 1)],
  ausgang: [strich('M1.8 6h2.8L8.4 2.8v10.4L4.6 10H1.8z'), strich('M10.8 5.7a3.3 3.3 0 010 4.6M12.9 3.8a6 6 0 010 8.4')],
  fader: [strich('M5 2v12M11 2v12'), kasten(2.8, 9, 4.4, 2.6, 0.8, true), kasten(8.8, 4.4, 4.4, 2.6, 0.8, true)],
  raster: [kasten(2, 2, 12, 12, 1.5), strich('M8 2v12M2 8h12')],
  frei: [strich('M8 1.5v13M1.5 8h13M6 3.5L8 1.5l2 2M6 12.5l2 2 2-2M3.5 6L1.5 8l2 2M12.5 6l2 2-2 2')],
  farbe: [kreis(8, 8, 6.2), kreis(5.2, 6.8, 1, true), kreis(8.2, 4.6, 1, true), kreis(11, 7, 1, true)],
  block: [kasten(1.8, 4.5, 12.4, 7, 1.2), strich('M5 4.5v7M8 4.5v7M11 4.5v7')],
  warnung: [strich('M8 2.2L14.2 13.3H1.8z'), strich('M8 6.4v3.2'), kreis(8, 11.4, 0.7, true)],
  kurve: [strich('M2.5 2v11.5H14'), strich('M3.5 12.5C7 12.5 9 10 13.5 3')],
  filter: [strich('M1.8 2.8h12.4L9.4 8.3v4.9L6.6 14.4V8.3z')],
  eq: [kasten(2, 8, 3, 6, 0.8), kasten(6.5, 2.5, 3, 11.5, 0.8), kasten(11, 5.5, 3, 8.5, 0.8)],
  blitz: [flaeche('M9.2 1.4L3.6 9h3.9l-.9 5.6L12.4 7H8.5z')],

  // ── Die Bibliothek am Fensterboden
  // Die Nadel: Umriss = liegt lose im Raster, gefüllt = angeheftet. Form und Füllung, nie die
  // Farbe allein.
  nadel: [strich('M9.5 2L14 6.5l-2 .6-2.6 2.6.3 3-1.2 1.2-6-6 1.2-1.2 3 .3 2.6-2.6z', { 'stroke-width': '1.3' }), strich('M5.5 10.5L2 14')],
  nadelfest: [flaeche('M9.5 2L14 6.5l-2 .6-2.6 2.6.3 3-1.2 1.2-6-6 1.2-1.2 3 .3 2.6-2.6z'), strich('M5.5 10.5L2 14')],
  dockleiste: [kasten(2, 2.5, 12, 11, 1.5), flaeche('M3.6 10.6h8.8v1.8H3.6z')],
  // Als eigenes Fenster herauslösen: ein offener Rahmen, aus dem der Pfeil nach außen zeigt.
  herausloesen: [strich('M7 3.5H4A1.5 1.5 0 002.5 5v7A1.5 1.5 0 004 13.5h7a1.5 1.5 0 001.5-1.5V9'), strich('M9.5 2.5h4v4M13 3L7.8 8.2')],
  dockrest: [kasten(2, 2.5, 12, 11, 1.5), flaeche('M3.6 8.2h8.8v4.2H3.6z')],
  dockhalb: [kasten(2, 2.5, 12, 11, 1.5), flaeche('M3.6 5.6h8.8v6.8H3.6z')],

  // ── Das Pult
  // Jedes Symbol unten steht für genau eine Aussage und neben seinem Wort (Reiter,
  // Knopf) oder in einem Anzeigeelement, das sein Wort im Namen für die Vorlesung
  // trägt.
  frage: [kreis(8, 8, 6.2), strich('M6.1 6.4a1.9 1.9 0 113.8 0c0 1.2-1.9 1.5-1.9 2.9'), kreis(8, 11.6, 0.75, true)],
  // Kopfhörer ohne Gerät: dieselben Teile wie `kopfhoerer`, durchgestrichen.
  kopfhoereraus: [...KOPFHOERER, strich('M2 2L14 14', { 'stroke-width': '1.6' })],
  // Ablage: „hier hinein“ — das leere Deck. Das Gegenstück zu `export`, dort zeigt der Pfeil aus der Schale.
  ablage: [strich('M8 1.8v7.7M5 6.5l3 3 3-3'), strich('M2.5 9.5v3A1.5 1.5 0 004 14h8a1.5 1.5 0 001.5-1.5v-3')],
  // Der Statuspunkt der Kopfleiste: drei Formen für die drei Zustände der Verbindung zur Engine —
  // Haken, gestrichelter Kreis, Kreuz. Die Farbe kommt dazu, sie trägt nie allein.
  verbunden: [kreis(8, 8, 6.2), strich('M5 8.3l2.1 2.1 3.9-4.4', { 'stroke-width': '1.7' })],
  verbindet: [['circle', { cx: '8', cy: '8', r: '6', ...LINIE, 'stroke-dasharray': '3.2 3.1' }]],
  getrennt: [kreis(8, 8, 6.2), strich('M5.6 5.6l4.8 4.8M10.4 5.6l-4.8 4.8', { 'stroke-width': '1.7' })],

  // ── Die Beatgeräte
  // Gerät: ein Kasten mit zwei Reglern oben und vier Schritten unten — eine Trommelmaschine, kein Band.
  geraet: [kasten(1.5, 2.5, 13, 11, 1.5), kreis(5, 6.2, 1.5), kreis(9.5, 6.2, 1.5), kasten(3.4, 9.6, 1.8, 1.8, 0.4, true), kasten(6.0, 9.6, 1.8, 1.8, 0.4, true), kasten(8.6, 9.6, 1.8, 1.8, 0.4, true), kasten(11.2, 9.6, 1.8, 1.8, 0.4, true)],
  // Ideen: ein Akkord im Tonkreis.
  ideen: [kreis(8, 8, 6.3), strich('M8 1.7L13.4 11.2 2.6 11.2z', { 'stroke-width': '1.3' }), kreis(8, 1.9, 1.5, true)],
  // Anspielen: das Dreieck von `spiel` als Umriss — es spielt ein Instrument an und startet nichts.
  anspielen: [strich('M4.5 3v10l8.5-5z')],
  // Preset: eine Karte mit drei liegenden Reglern in gemerkter Stellung. Liegend und gerahmt, damit es nicht
  // wie `fader` (stehende Schieber ohne Rahmen) aussieht.
  preset: [kasten(1.5, 2, 13, 12, 1.5), strich('M4 5.5h8M4 8h8M4 10.5h8', { 'stroke-width': '1.2' }), kreis(6, 5.5, 1.3, true), kreis(10, 8, 1.3, true), kreis(7.5, 10.5, 1.3, true)],
  // Einklappen: ein Strich am Boden — das Fenster wird zu seiner Kopfzeile.
  einklappen: [strich('M3.5 12.5h9', { 'stroke-width': '1.8' })],
  // Akzent: das Akzentzeichen der Notenschrift (>) über dem Schlag; ein Dreieck mit Strich wäre `Auswerfen`.
  akzent: [strich('M3.5 2.5L12.5 5.5 3.5 8.5', { 'stroke-width': '1.7' }), kreis(8, 12, 2, true)],
  // Gleiten: ein Bogen von Ton zu Ton ohne neuen Anschlag.
  gleiten: [kreis(3, 11, 1.4, true), kreis(13, 5, 1.4, true), strich('M3 11C6.5 11 9.5 5 13 5')],
  // Halten: ein Ton, der über die Schritte weiterläuft.
  halten: [kreis(3, 8, 1.4, true), strich('M3 8h10', { 'stroke-width': '1.8' }), strich('M13 5.5v5')],

  // Wellen, Filter, Hüllkurve, Takt, Vorlage, Füllen, Ansichten der Trommel, Gerätekopf und Piano-Roll-Werkzeuge.
  // Je Name steht nur ein Eintrag: Doppelte Schlüssel überschriebe das Literal still.
  saege: [strich('M1.5 12.5L7.75 3.5V12.5L14 3.5V12.5')],
  rechteck: [strich('M1.5 12.5V3.5H8V12.5H14.5V3.5')],
  sinus: [strich('M1.5 8C3.4 1.7 6.1 1.7 8 8S12.6 14.3 14.5 8')],
  dreieck: [strich('M1.5 8L4.75 3.5L11.25 12.5L14.5 8')],
  // Eine Bewegung in Stufen.
  treppe: [strich('M1.5 13H4.75V9.75H8V6.5H11.25V3.25H14.5')],
  // Bewegung (Chorus, Phaser …): dieselbe Welle zweimal, um eine halbe Länge versetzt — links gegen rechts.
  versatz: [strich('M1.5 8C3.4 2.6 6.1 2.6 8 8S12.6 13.4 14.5 8', { 'stroke-width': '1.5' }), strich('M1.5 8C3.4 13.4 6.1 13.4 8 8S12.6 2.6 14.5 8', { 'stroke-width': '0.9' })],
  rauschen: [strich('M1.5 8.5L3 5L4.5 11L6 3.5L7.5 12L9 6L10.5 10.5L12 4.5L13.5 9.5L14.5 7', { 'stroke-width': '1.3' })],
  stimmung: [strich('M5.5 1.5V7a2.5 2.5 0 005 0V1.5'), strich('M8 9.5V14.5')],
  tiefpass: [strich('M1.5 5.5H8C10.2 5.5 11.4 8 12.3 10.5L13.5 13.5')],
  hochpass: [strich('M2.5 13.5L3.7 10.5C4.6 8 5.8 5.5 8 5.5H14.5')],
  bandpass: [strich('M1.5 13.5C4.5 13.5 5.5 4 8 4S11.5 13.5 14.5 13.5')],
  resonanz: [strich('M1.5 9H6C7.8 9 8.3 3 9.6 3S11.3 8 12.2 10.8L13.2 13.5')],
  tonfolge: [kasten(1.5, 10, 13, 4.5, 0.8), strich('M5.8 10v4.5M10.2 10v4.5', { 'stroke-width': '1.2' }), strich('M3 7.5L12.5 2.5'), strich('M9.5 2.5h3v3')],
  kanalfilter: [strich('M1.5 5H4C5.2 5 5.8 7.5 6.5 11.5'), strich('M9.5 11.5C10.2 7.5 10.8 5 12 5H14.5')],
  huellkurve: [strich('M1.5 13.5L4 3L7 7.5H10.5L14.5 13.5')],
  abklingen: [strich('M1.5 13.5L2.8 2.8C5 2.8 6.5 11.5 14.5 12.8')],
  huellkurvetiefe: [strich('M1.5 13.5L2.8 5C4.6 5 6.2 12 11 13'), strich('M12.5 2v7M10.7 3.8l1.8-1.8 1.8 1.8M10.7 7.2l1.8 1.8 1.8-1.8')],
  tempo: [strich('M4.5 14.5L6.8 2h2.4l2.3 12.5z'), strich('M8 11.5L11.5 4.5'), strich('M3.5 14.5h9')],
  anschlag: [strich('M3 14.5h10'), strich('M8 14.5V7'), kreis(8, 4.6, 2.3, true)],
  wirbel: [kasten(1.5, 3.5, 13, 9, 1.5), strich('M5 6.5v3M8 6.5v3M11 6.5v3', { 'stroke-width': '1.6' })],
  // Der Aufbau vor der Eins: die Rampe und die Linie, auf die sie zuläuft.
  aufbau: [strich('M1.5 13L10.5 4.5V13z'), strich('M14 2.5v11', { 'stroke-width': '1.6' })],
  klappen: [strich('M5 3v10', { 'stroke-width': '2' }), strich('M9.5 6v7'), strich('M12.5 9v4', { 'stroke-width': '1.1' })],
  nebenraster: [strich('M8 3l5 5-5 5-5-5z')],
  hoehen: [strich('M1.5 11H6.5C8.5 11 9.5 5 11.5 5H14.5')],
  mitten: [strich('M1.5 11C5 11 6 4.5 8 4.5S11 11 14.5 11')],
  baesse: [strich('M1.5 5H4.5C6.5 5 7.5 11 9.5 11H14.5')],
  hatoffen: [strich('M2 6.5C4 4.5 12 4.5 14 6.5'), strich('M2 9.5C4 11.5 12 11.5 14 9.5'), kreis(8, 4.6, 0.9, true), strich('M8 11v3.5')],
  hatzu: [strich('M2 8C4 5.5 12 5.5 14 8C12 10.5 4 10.5 2 8z'), kreis(8, 5.7, 0.9, true), strich('M8 10v4.5')],
  // Die beiden Becken der Trommelgeräte: das Crash schräg und angeschlagen, das Ride flach mit großer Glocke.
  beckencrash: [strich('M1.8 9.4C3.4 5.4 10 2.6 13.4 3.8C12 7.8 5.2 10.8 1.8 9.4z'), kreis(7.1, 5.9, 1, true), strich('M8.6 8.3V14.5M12.4 9.4l2 1.2M11 11.4l1.2 1.9')],
  beckenride: [strich('M1.5 9C4 7 12 7 14.5 9C12 10.8 4 10.8 1.5 9z'), strich('M5.4 7.6C5.8 4.4 10.2 4.4 10.6 7.6'), strich('M8 10.4v4.1')],
  klaviatur: [kasten(1.5, 3, 13, 10, 1), strich('M5.8 8.5V13M10.2 8.5V13', { 'stroke-width': '1.2' }), kasten(4.6, 3, 2.4, 5.5, 0.4, true), kasten(9, 3, 2.4, 5.5, 0.4, true)],
  vorlage: [strich('M3 1.5h6.5L13 5v9.5H3z'), strich('M9.5 1.5V5H13'), kasten(5, 7.5, 2, 2, 0.3, true), kasten(9, 7.5, 2, 2, 0.3, true), kasten(7, 11, 2, 2, 0.3, true)],
  fuellen: [kasten(1.5, 4, 4, 8, 0.8, true), gestrichelt(6.75, 4, 3.5, 8, 0.8), gestrichelt(11, 4, 3.5, 8, 0.8)],
  jederzweite: [kasten(1.5, 4, 2.5, 8, 0.6, true), kreis(6.25, 8, 1, true), kasten(8.5, 4, 2.5, 8, 0.6, true), kreis(13.25, 8, 1, true)],
  takt: [strich('M2 2.5v11M14 2.5v11'), kreis(5.75, 8, 1.5, true), kreis(10.25, 8, 1.5, true)],
  schrittaufnahme: [kreis(5.5, 8, 3.5, true), strich('M10.5 8h4M12.5 6l2 2-2 2')],
  wechselauf: [strich('M1.5 8h7.5M6.2 5l3 3-3 3'), strich('M13 2.5v11', { 'stroke-width': '1.8' })],
  einspur: [strich('M1.5 3h13M1.5 13h13', { 'stroke-width': '1' }), kasten(1.5, 6, 2.5, 4, 0.5, true), kasten(5, 6, 2.5, 4, 0.5, true), kasten(8.5, 6, 2.5, 4, 0.5, true), kasten(12, 6, 2.5, 4, 0.5, true)],
  allespuren: [2, 6.7, 11.4].flatMap((y) => [1.5, 5, 8.5, 12].map((x) => kasten(x, y, 2.5, 2.6, 0.4, true))),
  sichern: [strich('M2.5 2.5h8.5l2.5 2.5v8.5H2.5z'), kasten(5, 2.5, 5.5, 3.5, 0.5), kasten(4.5, 9, 7, 4.5, 0.6)],
  geraetbass: [kasten(1.5, 2.5, 13, 11, 1.5), kreis(4.8, 6.5, 1.2), kreis(8, 6.5, 1.2), kreis(11.2, 6.5, 1.2), strich('M4 10.5h8', { 'stroke-width': '1.8' })],
  radierer: [strich('M6 13.5L1.8 9.3a1 1 0 010-1.4L8.8 1a1 1 0 011.4 0l4.2 4.2a1 1 0 010 1.4L8 13.5z'), strich('M5.3 4.5l6.2 6.2'), strich('M8 13.5h6.5')],
  mitlaufen: [strich('M5 1.5v13'), flaeche('M3 1.5h4L5 4z'), strich('M8.5 8h6M12.5 6l2 2-2 2')],
  // Schnitt: die Nahansicht unter der Zeitachse, die dB-Linien im Clip, zwei Clips, die sich knapp überlappen.
  nahansicht: [strich('M1.5 2.75h13', { 'stroke-width': '1.2' }), kasten(1.5, 5.5, 13, 8.5, 1), strich('M4.5 8.8v1.9M7 7.8v3.9M9.5 8.4v2.7M12 9.1v1.3', { 'stroke-width': '1.3' })],
  pegellinien: [strich('M4 6v4M6.7 4v8M9.4 5.2v5.6M12 6.8v2.4', { 'stroke-width': '1.4' }), strich('M1.5 2.2h13M1.5 13.8h13', { 'stroke-width': '1.1', 'stroke-dasharray': '1.6 1.6' })],
  ueberlappen: [kasten(1.5, 3, 7.5, 6, 0.8, true), kasten(7, 7, 7.5, 6, 0.8)],
  verlauf: [strich('M3 8a5 5 0 101.6-3.7M3 2.5V5h2.5'), strich('M8 5.5V8l1.8 1.3')],
  quantisieren: [strich('M3.5 2v12M12.5 2v12', { 'stroke-width': '1' }), kasten(3.5, 6, 4.5, 4, 0.6, true), strich('M14.5 8h-4.5M11.5 6.5L10 8l1.5 1.5')],
  // Spielweise einer Stimme als Notenbalken der Rolle: poly drei Töne zugleich (versetzt gestapelt), mono ein Ton,
  // legato zwei Töne, die Kante an Kante ineinander übergehen; Glide ist `gleiten`.
  poly: [kasten(1.5, 2.5, 9, 2.6, 0.6, true), kasten(4.5, 6.7, 10, 2.6, 0.6, true), kasten(1.5, 10.9, 7, 2.6, 0.6, true)],
  mono: [kasten(1.5, 6.2, 13, 3.6, 0.8, true)],
  legato: [kasten(1.5, 9.5, 6.5, 2.6, 0.6, true), kasten(8, 4, 6.5, 2.6, 0.6, true), strich('M8 6.5v3.5', { 'stroke-width': '1.2' })],

  // ── Pult und Deck
  // Jedes muss sich von `schleife` (Rundschleife = Loop an/aus), `verbinden`, `decks` und `schutz` unterscheiden, in
  // 16 wie in 24 px.
  cue: [strich('M3 2v12', { 'stroke-width': '1.8' }), strich('M6.5 3.5v9l7-4.5z')],
  // Sync: zwei gegenläufige KREISbögen (wie das Sync-Zeichen vieler Geräte); `schleife` ist die eckige Rundschleife.
  sync: [strich('M2.5 8A5.5 5.5 0 0 1 13.2 6.2'), strich('M14.2 4.2L13.2 6.2 11.2 5.2'), strich('M13.5 8A5.5 5.5 0 0 1 2.8 9.8'), strich('M1.8 11.8L2.8 9.8 4.8 10.8')],
  // Key-Lock: ein Schloss, in dem eine Note steht — das Tempo ändert sich, die Tonhöhe bleibt verschlossen.
  keylock: [strich('M5 7.5V5.5a3 3 0 016 0v2'), kasten(2.5, 7.5, 11, 7, 1.2), kreis(7, 12.2, 1.25, true), strich('M8.25 12.2V9.2l1.8.9', { 'stroke-width': '1.2' })],
  // Slip: Der Track läuft unten gerade weiter, während oben eine Schleife hüpft.
  slip: [strich('M1.5 12.5h13'), strich('M3 9.5C4 3 9 3 10 9.5'), strich('M7.8 7.6L10 9.8l2-2.4')],
  // Loop In und Loop Out: die öffnende und die schliessende Klammer, der Pfeil zeigt jeweils in die Schleife hinein.
  // Spiegelgleich — nebeneinander ergeben sie „[→ ←]“.
  loopein: [strich('M6.5 2.5H3.5v11h3', { 'stroke-width': '1.7' }), strich('M6.5 8h7M11 5.5l2.5 2.5-2.5 2.5')],
  loopaus: [strich('M9.5 2.5h3v11h-3', { 'stroke-width': '1.7' }), strich('M9.5 8h-7M5 5.5L2.5 8 5 10.5')],
  // Tap: eine Fingerkuppe von oben, links und rechts der Kuppe je ein kurzer Aufschlagbogen — das Tempo im Takt antippen.
  tap: [strich('M6 1.5V9a2 2 0 004 0V1.5', { 'stroke-width': '1.6' }), strich('M7.2 6.2h1.6', { 'stroke-width': '1.2' }),
    strich('M3.6 8.2C2.6 9.6 2.6 11.4 3.6 12.8'), strich('M12.4 8.2C13.4 9.6 13.4 11.4 12.4 12.8')],
  // Kette: drei Muster als Blöcke in einer Folge, der Pfeil darunter gibt die Richtung. Das Kettenglied zeigt
  // `decks`, darum hier keine Glieder.
  kette: [kasten(1.5, 3, 3.5, 5, 0.6, true), kasten(6.25, 3, 3.5, 5, 0.6, true), kasten(11, 3, 3.5, 5, 0.6, true), strich('M2 12.5h11.5M11.5 10.5l2 2-2 2')],
  // Musterfolge: zwei Musterkacheln, ein Bogen führt von der ersten zur nächsten. `kette` ist die Effektkette einer Spur.
  musterfolge: [kasten(1.2, 7.4, 5.6, 6.4, 0.9), kasten(9.2, 7.4, 5.6, 6.4, 0.9, true), strich('M4 4.9C4.6 1.6 11 1.6 11.9 4.6M9.7 3.5l2.3 1.4 1.4-2.2')],
  // Ablauf: Bahnen mit Blöcken, das ganze Stück von links nach rechts. Gerüst: Es wächst Stufe um Stufe.
  ablauf: [kasten(1.2, 2.3, 5.4, 2.8, 0.6, true), kasten(8.8, 2.3, 6, 2.8, 0.6, true), kasten(4.2, 6.6, 7.2, 2.8, 0.6, true),
    kasten(1.2, 10.9, 3.6, 2.8, 0.6, true), kasten(7, 10.9, 7.8, 2.8, 0.6, true)],
  geruest: [strich('M1.5 13.5V10.4H5.6V6.9H9.7V3.4H14.5V13.5z'), strich('M5.6 10.4v3.1M9.7 6.9v6.6', { 'stroke-width': '1.1' })],
  // Vokal: ein Mund. Chance: ein Würfel mit drei Augen (`zufall` ist die Zufallswelle eines LFO).
  vokal: [strich('M1.4 8C3.8 4.6 6 3.7 8 5c2-1.3 4.2-.4 6.6 3-2 4-4.2 5-6.6 5S3.4 12 1.4 8z'), strich('M4.4 8.1C6.6 9.5 9.4 9.5 11.6 8.1', { 'stroke-width': '1.2' })],
  chance: [kasten(2.2, 2.2, 11.6, 11.6, 2), kreis(5.3, 5.3, 1.1, true), kreis(8, 8, 1.1, true), kreis(10.7, 10.7, 1.1, true)],

  // ── Charon Drive
  // Drive: ein Verstärkerdreieck, in ihm eine kleine Welle mit abgeschnittenen Kuppen — der Verstärker treibt sie in
  // die Begrenzung. Ein- und Ausgangsstrich am Dreieck.
  drive: [strich('M3 1.5v13L13.5 8z', { 'stroke-width': '1.4' }), strich('M0.8 8H3M13.5 8h1.7', { 'stroke-width': '1.4' }),
    strich('M4.2 8L4.8 6.3H5.9L7 9.7H7.8L8.3 8', { 'stroke-width': '1.2', 'stroke-linejoin': 'miter' })],
  // Die drei Kennlinien selbst.
  kennweich: [strich('M1.5 13C8.5 13 7.5 3 14.5 3', { 'stroke-width': '1.6' })],
  // Kennlinien der Summe (Mixer): gerade, mit Knie, mit Deckel — Eingang nach rechts, Ausgang nach oben.
  kurvegerade: [strich('M2.5 2v11.5H14', { 'stroke-width': '1' }), strich('M2.5 13.5L13 3', { 'stroke-width': '1.5' })],
  kurveknie: [strich('M2.5 2v11.5H14', { 'stroke-width': '1' }), strich('M2.5 13.5L7 9C8.6 7.4 10.4 6.6 13.5 6', { 'stroke-width': '1.5' })],
  kurvehart: [strich('M2.5 2v11.5H14', { 'stroke-width': '1' }), strich('M2.5 13.5L8.5 7.5H13.5', { 'stroke-width': '1.5', 'stroke-linejoin': 'miter' })],
  kennhart: [strich('M1.5 13H5.5L10.5 3H14.5', { 'stroke-width': '1.6', 'stroke-linejoin': 'miter' })],
  kennasym: [strich('M1.5 9.5H6.5C9 9.5 8.5 3 14.5 3', { 'stroke-width': '1.6', 'stroke-linejoin': 'miter' })],
  // ── Charon Kern und Akzent-Sog
  // Die zwei Kerne der Leiter als Buchstaben: H für die Leiter `hades`, D für den Diodenleiter (`diode`).
  kernhades: [strich('M4 3V13M12 3V13M4 8H12', { 'stroke-width': '1.6' })],
  kerndiode: [strich('M4.5 3V13M4.5 3H7.5C10.6 3 12 5.4 12 8S10.6 13 7.5 13H4.5', { 'stroke-width': '1.6' })],
  // Der Akzent-Sog über drei Akzente: bei `kurz` fällt jeder zurück, bei `treppe` baut er sich treppenartig auf.
  sogkurz: [strich('M1.5 13.5L2.5 4.5L5.5 13.5L6.5 4.5L9.5 13.5L10.5 4.5L13.5 13.5')],
  sogtreppe: [strich('M1.5 14L3 8L5.5 11.5L7 5L9.5 9L11 2L14.5 7')],
  // ── Lethe
  puls: [strich('M1.5 12.5V3.5H3.5V12.5H14.5V3.5')],
  zufall: [strich('M1.5 10H4.5V4.5H8V11.5H11V6.5H14.5')],
  // Feder: eine Schwingung, die nach dem Anschlag kleiner wird.
  feder: [strich('M1.5 8C2.4 0.9 4 0.9 4.9 8S7.4 13.2 8.3 8S10.6 4.5 11.4 8S13.5 9.7 14.5 8')],
  // Gate: der Verstärker folgt dem Tastendruck, ein Rechteck statt einer Hüllkurve.
  tor: [strich('M1.5 13H4V3.5H12V13H14.5')],
  // Gleitarten: „aus“ springt von Ton zu Ton, „gebunden“ gleitet nur aus einem gehaltenen Ton; „immer“ ist `gleiten`.
  sprung: [kreis(3.5, 11.5, 1.5, true), kreis(12.5, 4.5, 1.5, true), strich('M5 11.5H8V4.5H11')],
  gebunden: [strich('M1.5 11.5H6.5C9.5 11.5 9.5 4.5 13 4.5H14.5', { 'stroke-width': '2' })],

  // ── Weitere Symbole
  // Auswerfen (Deck-Transport): Dreieck über einem Balken, wie an jedem Laufwerk.
  auswerfen: [flaeche('M8 3l5.5 6h-11z'), kasten(2.5, 11, 11, 2, 0.5, true)],
  // Vergleich (Deckkopf): zwei Beatraster übereinander, das untere versetzt — die dritte Spur eines anderen Decks.
  vergleich: [strich('M2 5h12M2 11h12'), strich('M4 3.5v3M8 3.5v3M12 3.5v3'), strich('M5.5 9.5v3M9.5 9.5v3M13.5 9.5v3')],
  // Analyse (leere Tonart, Messknopf der Bibliothek): Welle mit Lupe — „noch nicht gemessen, jetzt messen“.
  analyse: [strich('M1.5 8h1M4 5.5v5M6.5 4v8', { 'stroke-width': '1.4' }), kreis(11, 7, 3), strich('M13.2 9.2l2 2')],
  // Spuren (Pultkopf → Schnittseite): Clips auf Spuren am Abspielkopf.
  spuren: [flaeche('M2 4h5v3H2zM9 9h5v3H9zM2 9h5v3H2z'), strich('M1 2v12', { 'stroke-width': '1.2' })],
  // Tastatur (Panelmarke: Tastenkürzel wirken auf dieses Deck).
  tastatur: [kasten(1.5, 4, 13, 8, 1.2), strich('M4 7h1M7 7h1M10 7h1M4 9.5h8', { 'stroke-width': '1.3' })],
  // Teilen (Tat im Schnitt, Taste T): Klinge über einem Clip mit dem Einfügestrich. `klinge` bleibt dem Werkzeug.
  teilen: [kasten(1.5, 8, 13, 6, 1), strich('M8 1.5v13', { 'stroke-dasharray': '1.5 1.5' }), strich('M4.5 2.5l3 3')],
  // Crossfader-Kurven (Mixer): alle drei im selben Rahmen x 2–14, y 4–12,5. Mix = volles Plateau in der Mitte,
  // Club = gleiche Leistung (Bögen kreuzen über der Mitte), Cut = harter Schnitt nahe den Enden.
  xfmix: [strich('M2 4h6l6 8.5'), strich('M2 12.5L8 4h6')],
  xfclub: [strich('M2 4C7.5 4 11.5 7.5 14 12.5'), strich('M2 12.5C4.5 7.5 8.5 4 14 4')],
  xfcut: [strich('M2 4h10.5v8.5'), strich('M3.5 12.5V4H14')],
  // Echo: drei nach rechts abnehmende Bögen (Höhe 11, 7, 4) — anders als `audio`, dessen Bögen nach aussen wachsen.
  echo: [strich('M3.5 2.5a6.5 6.5 0 010 11'), strich('M8 4.5a4 4 0 010 7'), strich('M12 6a2.2 2.2 0 010 4')],
  // Hall: ein Raum als Rahmen, darin die abklingende Antwort als vier kürzer werdende Striche.
  hall: [kasten(1.5, 2.5, 13, 11, 2), strich('M4.5 5v6M7 6v4M9.5 7v2M12 7.6v0.8', { 'stroke-width': '1.4' })],
  // Spureffekte. Clubfilter: die Kurve mit ihrer Spitze, darunter der eine Regler mit seiner Mitte.
  clubfilter: [strich('M1.5 5.5H4.5C6.6 5.5 7 1.8 8.4 1.8S10.4 5 11.2 7.4L12 9.5'), strich('M1.5 13.2h13', { 'stroke-width': '1.2' }), kreis(8, 13.2, 1.9, true)],
  // Zurück in die Mitte: von beiden Seiten auf die Mittellinie.
  ohnekick: [kreis(8, 8, 5.4), kreis(8, 8, 1.7, true), strich('M2.4 13.6L13.6 2.4', { 'stroke-width': '1.4' })],
  mitte: [strich('M8 2v12', { 'stroke-width': '1.3' }), strich('M1.5 8h4M3.9 5.9L6 8l-2.1 2.1M14.5 8h-4M12.1 5.9L10 8l2.1 2.1', { 'stroke-width': '1.5' })],
  // Bandecho: zwei Spulen, dazwischen läuft das Band über den Kopf.
  bandecho: [kreis(4.4, 5.8, 3.1), kreis(11.6, 5.8, 3.1), kreis(4.4, 5.8, 0.8, true), kreis(11.6, 5.8, 0.8, true), strich('M2.2 8L5 13.2h6L13.8 8', { 'stroke-width': '1.3' })],
  // Verstärker: der Kasten mit seiner Reglerreihe und dem Lautsprecher darunter.
  verstaerker: [kasten(2, 1.5, 12, 13, 1.5), strich('M2 5h12', { 'stroke-width': '1.2' }), strich('M4.6 3.3h.1M7.1 3.3h.1M9.6 3.3h.1', { 'stroke-width': '1.6' }), kreis(8, 9.8, 3.1), kreis(8, 9.8, 0.9, true)],
  // Frequenzschieber: drei Teiltöne, jeder um dieselbe Strecke nach rechts versetzt.
  frequenzschieber: [strich('M2.5 13.5V3M6.8 13.5V6M11.1 13.5V9', { 'stroke-width': '1.1', 'stroke-dasharray': '1.6 1.4' }), strich('M4.6 13.5V3M8.9 13.5V6M13.2 13.5V9', { 'stroke-width': '1.8' })],
  // Körnerwolke: ein Schwarm kurzer Stücke, dicht in der Mitte, lose am Rand.
  koernerwolke: [strich('M5.2 6.2h2.6M7.6 9.4h3M3.6 9.8h1.8M9.8 6.4h2', { 'stroke-width': '2' }), strich('M2 6.6h.6M7 2.9h1.4M11.6 3.4h.6M13.4 9.2h.7M5.4 13h1.6M10.2 12.6h1.2', { 'stroke-width': '1.4' })],
  // Spurzahl im Vergleich (1 bis 3 Beatgrid-Spuren), gestrichelt wie ein Beatraster — drei Balken sind kein Menü.
  spuren1: [strich('M1.5 8h13', { 'stroke-dasharray': '2.5 1.5' })],
  spuren2: [strich('M1.5 5.5h13M1.5 10.5h13', { 'stroke-dasharray': '2.5 1.5' })],
  spuren3: [strich('M1.5 3.5h13M1.5 8h13M1.5 12.5h13', { 'stroke-dasharray': '2.5 1.5' })],
  // Laden: ein Pfeil von links oben in einen Plattenteller (Bibliothekszeile, Pinnwandkarte, „Zuletzt geladen“).
  laden: [kreis(10, 10, 4.75), strich('M10 9.25v1.5'), strich('M1.75 1.75l4.5 4.5M2.75 6.25h3.5v-3.5')],
  // Limiter (Ausgang-Griff im Master): die Welle bleibt unter einer Decke, ihre Spitzen abgeflacht knapp darunter.
  limiter: [strich('M1.5 3.5h13', { 'stroke-width': '1.8' }), strich('M2 12C3.5 12 3.8 5.5 5.3 5.5h1.8c1.5 0 1.8 6.5 3.3 6.5s1.8-6.5 3.3-6.5')],
  // Gerätebilder, die Fronten, Fensterkopf und Rack beim Namen rufen.
  geraetsynth: [kasten(1.5, 2.5, 13, 11, 1.5), kreis(4.8, 5.8, 1), kreis(8, 5.8, 1), kreis(11.2, 5.8, 1), strich('M3.5 8.5h9v3.5h-9zM6.5 8.5v3.5M9.5 8.5v3.5', { 'stroke-width': '1.2' })],
  geraetfx: [kasten(1.5, 2.5, 13, 11, 1.5), strich('M3.5 11L11.5 5.5', { 'stroke-width': '1.3' }), strich('M8.5 5.2h3.3v3.3', { 'stroke-width': '1.3' })],
  // ── Familien und Geräte
  // Der Katalog der Engine nennt die Namen (`familien[].symbol`, `geraetearten[].bild`); hier ist nur gezeichnet. Eine
  // Familie zeigt, was klingt, ein Gerät sein Zeichen aus der Unterwelt: Kerberos drei Köpfe als drei Trommeln, Hypnos
  // die Mondsichel, Thanatos die Sense, Charon der Kahn mit seiner Stange, Lethe der Tropfen des Vergessens, Makaria
  // die Sonne über den Feldern, Styx die Strömung, aus der es aufsteigt.
  familietrommeln: [strich('M2 7.2c0-1.3 2.7-2.3 6-2.3s6 1 6 2.3-2.7 2.3-6 2.3-6-1-6-2.3z', { 'stroke-width': '1.4' }), strich('M2 7.2v4.4c0 1.3 2.7 2.3 6 2.3s6-1 6-2.3V7.2', { 'stroke-width': '1.4' }), strich('M8.4 6.8L13.4 1.6', { 'stroke-width': '1.7' })],
  familiebass: [kreis(4.7, 6.1, 1.6, true), strich('M3.6 5.6C4 3.4 5.7 2.2 7.6 2.2c2.4 0 4 1.7 4 4.2 0 3.7-3.4 6-8.3 7.6', { 'stroke-width': '1.6' }), kreis(14.2, 4.6, 1, true), kreis(14.2, 8, 1, true)],
  familiesynth: [kasten(1.5, 2.5, 13, 11, 1.5), kreis(4.8, 5.8, 1), kreis(8, 5.8, 1), kreis(11.2, 5.8, 1), strich('M3.5 8.5h9v3.5h-9zM6.5 8.5v3.5M9.5 8.5v3.5', { 'stroke-width': '1.2' })],
  familiestimme: [kreis(5.6, 5.2, 2.6), strich('M1.4 14c0-3 1.8-4.8 4.2-4.8S9.8 11 9.8 14'), strich('M11 3.4a3.4 3.4 0 010 3.8M13.2 1.9a6.4 6.4 0 010 6.8', { 'stroke-width': '1.4' })],
  familieinstrument: [kreis(5.3, 10.7, 3.8), kreis(5.3, 10.7, 1.1, true), strich('M8 8L12.9 3.1M11.4 1.6l3 3', { 'stroke-width': '1.7' })],
  familieuebergang: [strich('M1.8 13L14.2 3v10z')],
  familieflaeche: [strich('M1.5 13C4.5 13 4.5 4.5 8 4.5s3.5 8.5 6.5 8.5z')],
  familieeinfach: [kreis(8, 8, 6), strich('M4.5 8c1.2-3.2 2.3-3.2 3.5 0s2.3 3.2 3.5 0')],
  familieeffekt: [strich('M8 1.6L14.4 8 8 14.4 1.6 8z'), flaeche('M8 5L11 8 8 11 5 8z')],
  geraetkerberos: [kreis(8, 4.6, 3), kreis(4.2, 11.2, 3), kreis(11.8, 11.2, 3), kreis(8, 4.6, 0.9, true), kreis(4.2, 11.2, 0.9, true), kreis(11.8, 11.2, 0.9, true)],
  geraethypnos: [strich('M9.8 2.2a6 6 0 104 8.6A5 5 0 019.8 2.2z'), kreis(13.4, 3.6, 1, true), kreis(12.4, 7, 0.7, true)],
  geraetthanatos: [flaeche('M11.4 2.4C8.4.9 4.2 1.9 1.6 5.6c3-1.6 6-1.5 8.6-.7z'), strich('M11.4 2.4L4.9 14.4', { 'stroke-width': '1.6' }), strich('M7.6 9.4l2.8 1.5')],
  geraetcharon: [strich('M1.4 9.2h13.2c-.9 3-3.1 4.6-6.6 4.6S2.3 12.2 1.4 9.2z'), strich('M4.4 11.4L7.2 1.6', { 'stroke-width': '1.3' }), kreis(10.6, 3.9, 1.4, true), strich('M10.6 6.4v2.4', { 'stroke-width': '2.2' })],
  geraetlethe: [strich('M8 1.6c2.5 3.2 4.6 5.6 4.6 8.2a4.6 4.6 0 01-9.2 0C3.4 7.2 5.5 4.8 8 1.6z'), strich('M5.6 10.3c.8-.9 1.6-.9 2.4 0s1.6.9 2.4 0', { 'stroke-width': '1.3' })],
  geraetelysion: [strich('M3.8 10.4a4.2 4.2 0 018.4 0'), strich('M1.5 10.4h13M4.5 13.6h7'), strich('M8 1.8v2.4M2.9 4.4l1.7 1.7M13.1 4.4l-1.7 1.7')],
  geraetstyx: [strich('M8 8.2V1.9M5.3 4.5L8 1.9l2.7 2.6'), strich('M1.5 10.8c1.1-1.3 2.2-1.3 3.25 0s2.15 1.3 3.25 0 2.15-1.3 3.25 0 2.15 1.3 3.25 0', { 'stroke-width': '1.4' }), strich('M1.5 14c1.1-1.3 2.2-1.3 3.25 0s2.15 1.3 3.25 0 2.15-1.3 3.25 0 2.15 1.3 3.25 0', { 'stroke-width': '1.4' })],
  // ── Phlegethon, der Feuerfluss
  // Die Flamme über dem Strom; die gestaffelten Linien einer Wellentafel; je Tafel eine Form, an der man sie erkennt.
  geraetphlegethon: [strich('M8.2 1.4c.5 2.4 3.3 3.3 3.3 6.1a3.5 3.5 0 01-7 0c0-1.4.8-2.4 1.6-3.1.2 1 .7 1.5 1.3 1.6.7-1.5.8-3.1.8-4.6z'), strich('M1.5 13.8c1.1-1.3 2.2-1.3 3.25 0s2.15 1.3 3.25 0 2.15-1.3 3.25 0 2.15 1.3 3.25 0', { 'stroke-width': '1.4' })],
  wellentafel: [strich('M4.5 5c1.2-3 2.4-3 3.4 0s2.2 3 3.2 0 2.2-3 3.4 0', { 'stroke-width': '1.1' }), strich('M3 8.6c1.2-3 2.4-3 3.4 0s2.2 3 3.2 0 2.2-3 3.4 0', { 'stroke-width': '1.3' }), strich('M1.5 12.2c1.2-3 2.4-3 3.4 0s2.2 3 3.2 0 2.2-3 3.4 0', { 'stroke-width': '1.6' })],
  tafelgrund: [strich('M1.5 12L6 4v8h3V4h3.5v8h2')],
  tafelformant: [strich('M1.5 13C3 13 3.4 3.5 5 3.5S6.8 11 8.2 11s1.5-4.5 2.8-4.5S12.6 13 14.5 13')],
  tafelorgel: [strich('M3 2v6.5M6.3 2v10M9.6 2v4.5M12.9 2v8', { 'stroke-width': '1.2' }), kasten(1.9, 8, 2.2, 2.4, 0.5, true), kasten(5.2, 11.4, 2.2, 2.4, 0.5, true), kasten(8.5, 6, 2.2, 2.4, 0.5, true), kasten(11.8, 9.4, 2.2, 2.4, 0.5, true)],
  tafelglas: [strich('M4 2h8l-1 5.4a3 3 0 01-6 0z'), strich('M8 10.4v3.4M5.3 13.8h5.4')],
  tafelsaite: [strich('M2 3v10M14 3v10', { 'stroke-width': '1.8' }), strich('M2 8L5.6 4.2 14 8', { 'stroke-width': '1.2' })],
  tafelfm: [strich('M1.2 8c1.3-6.5 2.9-6.5 4.2 0s1.9 6.5 2.9 0 1.3-6.5 2 0 .9 6.5 1.5 0 .7-6.5 1.2 0 .6 4.5 1 0', { 'stroke-width': '1.3' })],
  tafelfaltung: [strich('M1.5 8L4 3l1.6 5.2L8 5.6l2.4 4.8L12 5.8 14.5 13', { 'stroke-width': '1.4' })],
  tafelknurren: [strich('M1.5 5l1.8 5.5L5 4l2 8.5L8.8 3l2 8.5 1.6-6 2.1 6', { 'stroke-width': '1.4' })],
  tafelkanten: [strich('M1.5 13H4.8V9.8H8V6.4H11.2V3H14.5')],
  tafelglut: [kreis(4, 11.5, 1.8, true), kreis(9.2, 9.4, 1.3, true), kreis(5.6, 6, 1, true), kreis(12.6, 5.2, 1.1, true), kreis(9.4, 2.9, 0.7, true), kreis(13, 12.4, 0.8, true)],
  saegefall: [strich('M2 12.5V3.5L8.25 12.5V3.5L14.5 12.5')],
  // Bass halten: dieselbe Filterkurve mit Resonanz, einmal sinkt links der Bass ab, einmal bleibt er stehen.
  bassfaellt: [strich('M1.5 11.5H5.5C7.6 11.5 8.2 2.8 9.6 2.8S11.4 8 12.2 10.8L13.2 13.8')],
  basshaelt: [strich('M1.5 6H5.5C7.4 6 8.2 2.8 9.6 2.8S11.4 8 12.2 10.8L13.2 13.8'), strich('M1.5 13.8H8', { 'stroke-width': '1.2', 'stroke-dasharray': '1.4 1.6' })],
  // Riss: eine Welle, die mitten im Lauf neu beginnt.
  riss: [strich('M1.2 12.5L5.4 3.5V12.5L9.6 3.5V12.5L11.8 7.8V12.5L14.8 6')],
  kamm: [strich('M1.5 3h13', { 'stroke-width': '1.8' }), strich('M3 3v10M6.3 3v10M9.7 3v10M13 3v10', { 'stroke-width': '1.3' })],
  // Styx: die sechs Rollen der Übergänge. Riser und Downlifter als Gabeln wie in der Notenschrift (lauter, leiser),
  // der Sweep als Bogen, Ton-Riser und Drop als Glissando mit Notenkopf am Ziel, der Impact als Einschlag mit
  // Strahlen.
  umkehren: [strich('M2.5 5h10.5M10.2 2.2L13 5l-2.8 2.8'), strich('M13.5 11H3M5.8 8.2L3 11l2.8 2.8')],
  fxriser: [strich('M14 3L2 8L14 13')],
  fxdown: [strich('M2 3L14 8L2 13')],
  fxsweep: [strich('M2 13.5C5 1.5 11 1.5 14 13.5')],
  fxtonriser: [strich('M2 12.5C6 12.5 8.5 5.5 10.8 4.2'), kreis(12.5, 3.8, 1.7, true)],
  fxdrop: [strich('M2 3.5C6 3.5 8.5 10.5 10.8 11.8'), kreis(12.5, 12.2, 1.7, true)],
  fximpact: [kreis(8, 8, 2.2, true), strich('M8 1.5v2.5M8 12v2.5M1.5 8H4M12 8h2.5M3.4 3.4l1.8 1.8M10.8 10.8l1.8 1.8M12.6 3.4l-1.8 1.8M5.2 10.8l-1.8 1.8')],
  // ── Mixerseite
  // Der Mixer: drei Faderbahnen mit Kappen in verschiedener Höhe.
  mixer: [strich('M3.5 2v12M8 2v12M12.5 2v12', { 'stroke-width': '1.3' }), kasten(1.9, 8.8, 3.2, 2.4, 0.7, true), kasten(6.4, 4, 3.2, 2.4, 0.7, true), kasten(10.9, 7, 3.2, 2.4, 0.7, true)],
  // Der Glanz: ein großer Stern mit zwei kleinen Funken.
  glanz: [flaeche('M7 2.2L8.3 6.7L12.8 8L8.3 9.3L7 13.8L5.7 9.3L1.2 8L5.7 6.7z'), flaeche('M12.6 1.4L13.1 2.9L14.6 3.4L13.1 3.9L12.6 5.4L12.1 3.9L10.6 3.4L12.1 2.9z'), kreis(13, 12.6, 0.9, true)],
  // Der Raum: ein Kern und zwei Hüllen, nach außen dünner.
  raum: [kreis(8, 8, 1.7, true), kreis(8, 8, 4), strich('M8 1.4a6.6 6.6 0 010 13.2M8 1.4a6.6 6.6 0 000 13.2', { 'stroke-width': '1.1', 'stroke-dasharray': '1.6 2' })],
  // Das Pumpen: Die Verstärkung fällt am Schlag und kommt im Bogen zurück.
  pumpen: [strich('M1.5 3.5H3L3.6 12.5C5.2 6.5 7 3.8 8.5 3.5L9.1 12.5C10.7 6.5 12.5 3.8 14.5 3.5')],
  // Solo: eine Stimme im Licht, die übrigen nur angedeutet.
  solo: [kreis(8, 8, 3, true), strich('M8 1.5v1.6M8 12.9v1.6M1.5 8h1.6M12.9 8h1.6M3.4 3.4l1.1 1.1M11.5 11.5l1.1 1.1M12.6 3.4l-1.1 1.1M4.5 11.5l-1.1 1.1', { 'stroke-width': '1.4' })],
  // Stereo: ein Fächer aus der Mitte.
  breite: [strich('M8 13.5L2 4.5M8 13.5L14 4.5'), strich('M2 4.5a8.4 8.4 0 0112 0', { 'stroke-width': '1.2' }), kreis(8, 13, 1.2, true)],
  // Nebel und die Fahne ohne Ende (Vorlagen des Glanzes).
  nebel: [strich('M2 5.5c1.6-1.6 3.2-1.6 4.8 0s3.2 1.6 7.2 0M2 8.8c2.4 1.6 4 1.6 5.6 0s3.2-1.6 6.4 0M3.5 12c1.6-1.2 3-1.2 4.6 0s2.6 1 4.4 0', { 'stroke-width': '1.4' })],
  // Ein Anschlag, dessen Fahne nicht endet.
  ewig: [strich('M2 13V3.2C3.6 7 5.6 8.4 9 8.7'), kreis(11.6, 8.9, 0.8, true), kreis(14.3, 9, 0.8, true)],
  // Makaria: ein Fächer verstimmter Sägen über den Tasten.
  geraetfaecher: [kasten(1.5, 2.5, 13, 11, 1.5), strich('M3.6 9L6 5v4L8.4 5v4L10.8 5v4L12.4 6.4', { 'stroke-width': '1.3' }), strich('M4 11.3h8', { 'stroke-width': '1.4' })],
  // Thanatos: eine große Trommel mit ihrem Schlag.
  geraetkick: [kasten(1.5, 2.5, 13, 11, 1.5), kreis(8, 8, 3.4), kreis(8, 8, 1.2, true)],
  // Klang je Muster: der Klangpuls von `klang` über vier Schritten eines Musters — „dieses Muster hat seinen eigenen
  // Klang“; über einer durchgehenden Linie ist es der Grundklang, der in allen Mustern ohne eigenen gilt.
  musterklang: [strich('M1.5 5h2l1.1-3 1.8 6 1.8-4.5 1.1 3 .8-1.5h4.4'),
    kasten(1.5, 10.5, 2.4, 3, 0.5, true), kasten(5.2, 10.5, 2.4, 3, 0.5, true), kasten(8.9, 10.5, 2.4, 3, 0.5, true), kasten(12.6, 10.5, 2.4, 3, 0.5, true)],
  grundklang: [strich('M1.5 5h2l1.1-3 1.8 6 1.8-4.5 1.1 3 .8-1.5h4.4'), strich('M1.5 12.5h13', { 'stroke-width': '1.8' })],
  // Aglaope: ein singender Mund; die Kunststimmen daneben — Mund aus Bandstreifen, Mund aus Atempunkten, Mund als Gitter.
  stimme: [strich('M1.5 7.5C3.5 4.5 5.8 3.2 8 4.6 10.2 3.2 12.5 4.5 14.5 7.5 13 11.5 10.5 13.3 8 13.3S3 11.5 1.5 7.5z'), flaeche('M4 7.8c2.6-1 5.4-1 8 0-1 2.3-2.4 3.2-4 3.2S5 10.1 4 7.8z')],
  stimmvocoder: [strich('M2 6.5v3M4.4 4.5v7M6.8 3v10M9.2 3v10M11.6 4.5v7M14 6.5v3', { 'stroke-width': '1.5' })],
  stimmhauch: [strich('M1.5 7.5C3.5 4.5 5.8 3.2 8 4.6 10.2 3.2 12.5 4.5 14.5 7.5 13 11.5 10.5 13.3 8 13.3S3 11.5 1.5 7.5z', { 'stroke-dasharray': '1 2.1' }), strich('M5 8.5h6', { 'stroke-dasharray': '1 2' })],
  stimmautomat: [kasten(1.5, 4, 13, 8.5, 1), strich('M4 7h8v3H4zM6.7 7v3M9.3 7v3', { 'stroke-width': '1.2' })],

  // ── Der Chor (Threnos) und die Geräte auf derselben Maschine ──────────
  // Drei Gestalten im Halbkreis, die mittlere singt.
  geraetthrenos: [kreis(8, 4.6, 2.1, true), strich('M4.4 14c0-3.8 1.3-5.6 3.6-5.6s3.6 1.8 3.6 5.6'), kreis(2.9, 6.8, 1.4), kreis(13.1, 6.8, 1.4), strich('M.9 13.6c0-2.3.6-3.6 1.8-3.9M15.1 13.6c0-2.3-.6-3.6-1.8-3.9')],
  // Hekate, die Dreigestaltige: drei Chöre an den Ecken, die in der Mitte ein Klang werden.
  geraethekate: [strich('M8 9.4V5.2M8 9.4l-3.9 2.3M8 9.4l3.9 2.3'), kreis(8, 3.1, 2, true), kreis(2.9, 12.5, 2, true), kreis(13.1, 12.5, 2, true)],
  // Kokytos, der Fluss des Wehklagens: eine Stimme als Welle, darunter ihre Stücke als Tasten.
  geraetkokytos: [strich('M1.2 5.4c1.1 0 1.2-3.2 2.3-3.2S4.7 8 5.8 8s1.2-6 2.3-6 1.2 6 2.3 6 1.2-5.2 2.3-5.2 1 2.6 2.1 2.6', { 'stroke-width': '1.3' }), kasten(1.5, 10.2, 3.7, 4, 0.6, true), kasten(6.15, 10.2, 3.7, 4, 0.6, true), kasten(10.8, 10.2, 3.7, 4, 0.6, true)],
  // Tantalos: die Saite schwingt zwischen ihren zwei Stegen.
  geraettantalos: [strich('M1.8 4.2v7.6M14.2 4.2v7.6', { 'stroke-width': '1.8' }), strich('M1.8 8C5.2 1.6 10.8 1.6 14.2 8'), strich('M1.8 8C5.2 14.4 10.8 14.4 14.2 8', { 'stroke-width': '1.1' }), strich('M1.8 8C5.2 5.4 10.8 5.4 14.2 8', { 'stroke-width': '1' })],
  // Empusa: zwei Zähne über einer Schwingung. Der Biss allein: die Zähne in der Kurve, die sie aufreißen.
  geraetempusa: [strich('M1.6 2.6h12.8'), flaeche('M3.6 2.6h3.4L5.3 9zM9 2.6h3.4L10.7 9z'), strich('M1.5 12.4c1.1-2 2.2-2 3.25 0s2.15 2 3.25 0 2.15-2 3.25 0 2.15 2 3.25 0', { 'stroke-width': '1.4' })],
  biss: [strich('M1.6 3.4h12.8M3.4 3.4l2.2 6 2.2-6M8.2 3.4l2.2 6 2.2-6'), strich('M1.6 13h12.8', { 'stroke-width': '1.3', 'stroke-dasharray': '2 2' })],
  // Wie ein Schnipsel seine Tonhöhe bekommt: auf dem Band läuft er schneller, gedehnt behält er seine Länge.
  spule: [kreis(4.6, 7, 3), kreis(11.4, 7, 3), kreis(4.6, 7, 0.9, true), kreis(11.4, 7, 0.9, true), strich('M4.6 10h6.8', { 'stroke-width': '1.3' })],
  strecken: [kasten(5.2, 4, 5.6, 8, 0.6), strich('M3.6 8H1M2.5 6.3L.9 8l1.6 1.7M12.4 8H15M13.5 6.3L15.1 8l-1.6 1.7')],
  // Die echten Instrumente: Schallloch der Geige, Schalltrichter, Plektrum, Gong, Tasten.
  geraetklotho: [strich('M11 3.2c-1-1.7-3.9-1.3-3.9 1.4 0 2.6 2.4 4.2 2.4 6.7 0 2.7-2.9 3.2-4 1.5'), kreis(11.1, 3.7, 1, true), kreis(5.4, 12.3, 1, true), strich('M6.3 8h4', { 'stroke-width': '1.3' })],
  geraetmisenos: [strich('M1.4 6.4h6.1c2.8 0 4.7-1.4 6.7-3.6v10.4c-2-2.2-3.9-3.6-6.7-3.6H1.4'), strich('M4 4.2v7.6M6.6 4.2v7.6', { 'stroke-width': '1.4' })],
  geraettisiphone: [strich('M8 14.3C5 11.5 2.6 8.3 2.6 5.5 2.6 3.2 4.9 2 8 2s5.4 1.2 5.4 3.5c0 2.8-2.4 6-5.4 8.8z'), strich('M6.2 5.4h3.6', { 'stroke-width': '1.3' })],
  geraetasphodelos: [strich('M2.4 1.8v2.4M13.6 1.8v2.4M2.4 2.6h11.2'), kreis(8, 9.2, 5), kreis(8, 9.2, 1.4, true)],
  geraetelpenor: [kasten(1.6, 2.8, 12.8, 10.6, 1.2), strich('M5.9 8.2v5.2M10.1 8.2v5.2', { 'stroke-width': '1.2' }), flaeche('M4.6 2.8h2.6v5.6H4.6zM8.8 2.8h2.6v5.6H8.8z')],
  // Die Mundform des Vokals: U klein und rund, O rund, A weit offen, E breit, I ein Schlitz.
  // Artikulation: gehalten (steht lange), kurz (Kasten), Einwurf (Spitze, die ausklingt), natürlich (atmet ein).
  singlang: [strich('M1 13C2.2 5.5 3.4 4.5 5 4.5h7.5c1.2 0 1.8 3 2.5 8.5'), strich('M5.5 9.5h6', { 'stroke-dasharray': '1.5 1.6' })],
  singkurz: [strich('M1 13h1.5V4.5H6V13h3.5V4.5H13V13h2')],
  singruf: [strich('M1.5 13L4 2.5c.8 5.8 3.4 9.4 10.5 10.5'), strich('M8 3.5l1.6-1.6M9.6 6.2l2.4-.9')],
  singatem: [strich('M1 12.5c3 0 3.4-8 7-8s4 8 7 8'), strich('M3.5 6C4 4 5.5 2.4 8 2.2')],
  // Große Griffe
  koerper: [kreis(8, 4, 2.2), strich('M3.2 14c0-4.2 1.6-6.2 4.8-6.2s4.8 2 4.8 6.2')],
  vokalfahrt: [oval(3.6, 8, 1.7, 2), strich('M6.6 8h2.2M7.8 6.7L9.1 8 7.8 9.3'), oval(12.2, 8, 2.6, 4)],
  // Drei Sänger, der vordere groß: ein Chor aus echten Stimmen (Kokytos, „Chor“).
  chor: [kreis(8, 4.8, 2.1), strich('M3.9 14c0-3.2 1.7-4.8 4.1-4.8s4.1 1.6 4.1 4.8', { 'stroke-width': '1.4' }), kreis(2.3, 6.4, 1.5, true), strich('M.9 12.2c0-1.4.5-2.2 1.4-2.5', { 'stroke-width': '1.4' }), kreis(13.7, 6.4, 1.5, true), strich('M15.1 12.2c0-1.4-.5-2.2-1.4-2.5', { 'stroke-width': '1.4' })],
  // Klangbänke: drei Spieler im Halbkreis; ein Ton, der erst ruhig steht und dann schwingt.
  spieler: [kreis(8, 4.2, 1.9), kreis(3.2, 7.6, 1.5), kreis(12.8, 7.6, 1.5), strich('M2 13.8c1.8-2.6 10.2-2.6 12 0')],
  vibrato: [strich('M1 8h3.4c.9 0 .9-2.2 1.7-2.2S7 10.6 7.9 10.6 8.8 4 9.8 4s1 8 2 8 1-4 3.2-4', { 'stroke-width': '1.4' })],
});

/** Alle Namen, in der Reihenfolge der Tabelle. */
export const SYMBOLE = Object.freeze(Object.keys(SYMBOL_DATEN));

const SPRITE_ID = 'hades-symbole';

/**
 * Hängt das Sprite einmal in das Dokument. Mehrfach rufen ist erlaubt und
 * kostet nichts — jedes Modul, das Symbole braucht, ruft es selbst.
 *
 * @param {Document} [doc]
 * @returns {SVGSVGElement} das Sprite
 */
export function ruesteSymbole(doc = document) {
  // Ein Dokument ohne `body` trägt kein Sprite: Das ist das leere Dokument eines
  // `<template>`, solange eine Kachel noch im Fragment der Vorlage liegt (ihr
  // `ownerDocument`). Dann gehört das Sprite in das Dokument der Seite — die
  // `<use>`-Verweise lösen nach dem Einhängen dort auf.
  if (!doc.body && typeof document !== 'undefined' && doc !== document && document.body) doc = document;
  const vorhanden = doc.getElementById(SPRITE_ID);
  if (vorhanden) return vorhanden;
  const sprite = doc.createElementNS(NS, 'svg');
  sprite.id = SPRITE_ID;
  sprite.setAttribute('width', '0');
  sprite.setAttribute('height', '0');
  sprite.setAttribute('aria-hidden', 'true');
  // Unsichtbar, aber nicht `display: none` — Chrome zeichnet Verläufe und
  // Masken aus einem nicht dargestellten SVG nicht; die Klasse steht im CSS.
  sprite.setAttribute('class', 'sym-sprite');
  for (const name of SYMBOLE) {
    const symbol = doc.createElementNS(NS, 'symbol');
    symbol.id = `sym-${name}`;
    symbol.setAttribute('viewBox', `0 0 ${SYMBOL_RASTER} ${SYMBOL_RASTER}`);
    for (const [tag, attribute] of SYMBOL_DATEN[name]) {
      const teil = doc.createElementNS(NS, tag);
      for (const [schluessel, wert] of Object.entries(attribute)) teil.setAttribute(schluessel, wert);
      symbol.append(teil);
    }
    sprite.append(symbol);
  }
  doc.body.prepend(sprite);
  return sprite;
}

/**
 * Ein Symbol als `<svg>` — rein dekorativ (`aria-hidden`), der Knopf trägt
 * seinen Namen selbst.
 *
 * @param {string} name einer aus `SYMBOLE`
 * @param {number} [groesse] Kantenlänge in CSS-Pixeln
 * @param {Document} [doc]
 * @returns {SVGSVGElement}
 */
export function symbol(name, groesse = 16, doc = document) {
  if (!Object.hasOwn(SYMBOL_DATEN, name)) throw new Error(`Unbekanntes Symbol „${name}“`);
  ruesteSymbole(doc);
  const bild = doc.createElementNS(NS, 'svg');
  bild.setAttribute('class', 'sym');
  bild.setAttribute('width', String(groesse));
  bild.setAttribute('height', String(groesse));
  bild.setAttribute('viewBox', `0 0 ${SYMBOL_RASTER} ${SYMBOL_RASTER}`);
  bild.setAttribute('aria-hidden', 'true');
  bild.setAttribute('focusable', 'false');
  const verweis = doc.createElementNS(NS, 'use');
  verweis.setAttribute('href', `#sym-${name}`);
  bild.append(verweis);
  return bild;
}

/**
 * Füllt statisches Markup: Jedes Element mit `data-sym="name"` bekommt sein
 * Symbol als erstes Kind (`data-sym-groesse` wählt die Kantenlänge). So steht
 * im HTML ein Wort und kein Pfad.
 *
 * Ein unbekannter Name wird übersprungen und gezählt statt geworfen: Ein
 * Tippfehler in einem Knopf darf nicht die Seite stilllegen.
 *
 * @param {ParentNode} [wurzel]
 * @returns {{gefuellt: number, unbekannt: string[]}}
 */
export function fuelleSymbole(wurzel = document) {
  const doc = wurzel.ownerDocument ?? wurzel;
  let gefuellt = 0;
  const unbekannt = [];
  for (const ziel of wurzel.querySelectorAll('[data-sym]')) {
    if (ziel.querySelector(':scope > svg.sym')) continue;
    const name = ziel.dataset.sym;
    if (!Object.hasOwn(SYMBOL_DATEN, name)) {
      unbekannt.push(name);
      continue;
    }
    ziel.prepend(symbol(name, Number(ziel.dataset.symGroesse) || 16, doc));
    gefuellt += 1;
  }
  return { gefuellt, unbekannt };
}
