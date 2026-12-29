// Suchziele sind vorhandene Bedienelemente, keine zweite Konfiguration.
export const EINSTELLUNGS_BEREICHE = Object.freeze({
  audio: 'Audio', ansicht: 'Ansicht', bedienung: 'Bedienung', aufnahme: 'Aufnahme', klang: 'Klangvorgaben',
});
// Besitzer und Ablage sind Inventardaten, keine zweite Konfiguration.
const metadaten = {
  wellenpalette: ['wellenpalette.js', 'hades-wellen-palette', 'Blau-Orange', 'Sofort in allen Fenstern'],
  'fader-start': ['index.js / fader-start.js', 'hades-fader-start', 'Aus', 'Nächste Öffnungsflanke am Kanalfader'],
  sprache: ['sprache.js', 'hades-sprache', 'Wie der Rechner', 'Die Seite lädt neu'],
  "ausgabe": [
    "Gerätedienst",
    "Engine-Gerätewahl",
    "Vom Gerät gemeldet",
    "Mit Übernehmen"
  ],
  "cue": [
    "Gerätedienst",
    "Engine-Gerätewahl",
    "Vom Gerätedienst",
    "Mit Übernehmen"
  ],
  "booth": [
    "Gerätedienst",
    "Engine-Gerätewahl",
    "Vom Gerätedienst",
    "Mit Übernehmen"
  ],
  "mikrofon": [
    "Gerätedienst",
    "Engine-Gerätewahl",
    "Vom Gerätedienst",
    "Mit Übernehmen"
  ],
  "puffer": [
    "Gerätedienst",
    "Keine UI-Vorgabe",
    "Vom Gerät gemeldet",
    "Anzeige"
  ],
  "latenz": [
    "AudioStatus",
    "Nicht gespeichert",
    "Laufende Messung",
    "Anzeige"
  ],
  "aufnahme-quelle": [
    "index.js",
    "Laufende Sitzung",
    "Master",
    "Nächste Aufnahme"
  ],
  "aufnahme-auto": [
    "index.js",
    "hades-aufnahme-auto",
    "Aus",
    "Sofort"
  ],
  "aufnahme-name": [
    "index.js",
    "Laufende Sitzung",
    "Leer",
    "Nächste Aufnahme"
  ],
  "thema": [
    "index.js",
    "hades-thema",
    "Dunkel",
    "Sofort"
  ],
  "deckfarbe": [
    "index.js",
    "hades-deckfarbe",
    "Blau",
    "Sofort"
  ],
  "layout": [
    "panels.js",
    "hades-layout / hades-blatt / hades-pult / hades-reiter",
    "Raster",
    "Sofort"
  ],
  "deckansicht": [
    "index.js / Deck",
    "hades-deckansicht",
    "Beides",
    "Sofort"
  ],
  "bib-dock": [
    "bib-dock.js",
    "hades-bib-dock",
    "Angeheftet, solange noch keine Anordnung gespeichert ist",
    "Sofort"
  ],
  "layout-datei": [
    "panels.js",
    "hades-archiv / hades-layouts",
    "Keine benannten Anordnungen",
    "Beim Laden"
  ],
  "zonen": [
    "index.js",
    "hades-zonen",
    "Alle Zonen",
    "Sofort"
  ],
  "zoom": ["pult-lupe.js", "hades-zoom-anpassen", "Aus — die Karten behalten ihre Form", "Sofort"],
  "seq-mitlaufen": ["seq-arbeitsplatz.js", "hades-seq-mitlaufen", "An", "Sofort"],
  "eq": [
    "index.js / Deck",
    "hades-vorgabe-pult",
    "250 Hz / 2500 Hz",
    "Neue Decks; bestehende über Auf Vorgabe"
  ],
  "eq-anschlag": [
    "index.js / Deck",
    "hades-vorgabe-pult",
    "+6 dB / −26 dB",
    "Neue Decks; bestehende über Auf Vorgabe"
  ],
  "filter": [
    "index.js / Deck",
    "hades-vorgabe-pult",
    "Sweep / Güte 0,707",
    "Neue Decks; bestehende über Auf Vorgabe"
  ],
  "fader": [
    "faderkurve.js / Deck",
    "hades-vorgabe-pult",
    "Linear",
    "Neue Decks; bestehende über Auf Vorgabe"
  ],
  "ausgangsklang": [
    "master.js",
    "Engine-Mischung",
    "Transparent",
    "Laufendes Pult"
  ],
  "kanaele": [
    "index.js / panels.js",
    "Engine-Deckanlage",
    "2 Decks",
    "Sofort"
  ],
  "schnitt-raster": [
    "schnitt-werkzeuge.js",
    "hades-schnitt-rasten",
    "Auto — folgt dem Zoom",
    "Nächste Bearbeitung"
  ],
  "schnitt-nahansicht": [
    "schnitt-nahansicht.js",
    "hades-schnitt-nahansicht",
    "Aus",
    "Sofort"
  ],
  "schnitt-vorlauf": [
    "schnitt.js",
    "hades-schnitt-vorlauf",
    "2 Takte",
    "Umschalt + Leertaste"
  ],
  "schnitt-mitlaufen": [
    "schnitt.js",
    "hades-schnitt-mitlaufen",
    "An",
    "Sofort"
  ],
  "schnitt-kollision": [
    "schnitt-werkzeuge.js / schnitt-modell.js",
    "hades-schnitt-kollision",
    "An die Kante rücken",
    "Nächstes Ablegen"
  ],
  "schnitt-taktweite": ["schnitt.js", "hades-schnitt-zoom", "120 px je Takt (mittel)", "Sofort"],
  "schnitt-saeule": ["schnitt.js", "hades-schnitt-saeule", "Aufgeklappt", "Sofort"],
  "schnitt-inspektor": ["schnitt-inspektor.js", "hades-schnitt-inspektor", "Aufgeklappt", "Sofort"],
  "schnitt-decks": ["schnitt-decks.js", "hades-schnitt-decks", "Zugeklappt", "Sofort"],
  "schnitt-spektrum": ["schnitt-spektrum.js", "hades-schnitt-spektrum", "Aus", "Sofort"],
  "schnitt-pegelgitter": ["schnitt.js", "hades-schnitt-pegelgitter", "Aus", "Sofort"],
  "notenklappe": ["piano-roll.js", "hades-piano-roll", "Zugeklappt", "Sofort"],
  "schnitt-zeitformat": ["schnitt.js", "hades-schnitt-zeitformat", "Takte", "Sofort"],
  "schnitt-slices": ["schnitt-werkzeuge.js", "hades-schnitt-slices", "50 % / 30 ms / Nulldurchgang aus", "Nächster Vorschlag oder Schnitt"],
  "notenansicht": ["piano-roll.js", "hades-piano-roll-sicht", "Skala aus / Vergleichsmuster aus", "Sofort"],
  "speicherplatz": [
    "einstellungen-platz.js",
    "Nicht gespeichert",
    "Löscht nie von selbst",
    "Erst nach der Rückfrage"
  ],
  "ruecksetzen": [
    "einstellungen-speicher.js / index.js",
    "hades-einstellungen-rueckweg",
    "Ansicht",
    "Erst mit Zurücksetzen"
  ]
};
const adressen = {
  'schnitt-taktweite': ['[data-weite="60"]', '[data-weite="120"]', '[data-weite="240"]'],
  'schnitt-zeitformat': ['[data-zeitformat="takte"]', '[data-zeitformat="zeit"]'],
  'schnitt-slices': ['#schnitt-slice-empf', '#schnitt-slice-abstand', '#schnitt-slice-null'],
  notenansicht: ['#piano-roll-skala-ton', '#piano-roll-skala-art', '#piano-roll-ghost', '#piano-roll-bild'],
  eq: ['[data-vorgabe-fuer="trenn-tief"]', '[data-vorgabe-fuer="trenn-hoch"]'],
  'eq-anschlag': ['[data-vorgabe-fuer="boost"]', '[data-vorgabe-fuer="cut"]'],
  filter: ['[data-vorgabe-fuer="filter-typ"]', '[data-vorgabe-fuer="guete"]'],
  layout: ['button[data-layoutmodus="raster"]', 'button[data-layoutmodus="frei"]'],
};
export function einstellungsBereich(bereich) { return bereich === 'geraete' || bereich === 'puffer' ? 'audio' : bereich; }

// ── Die Einstellungsseite des Pults
// Aus diesen Angaben entsteht die Seite: Symbol, kurzer Name, Untertitel und
// die Art des Bedienelements je Ziel. Der Katalog bleibt eine Tabelle — wer ein
// Ziel dazubaut, trägt es hier ein und baut keine Karte von Hand.
const seitenDaten = {
  // Ohne Untertitel
  wellenpalette: { typ: 'segment', symbol: 'welle', name: 'Wellenfarben', untertitel: '', rang: 27 },
  // Langform im Suchziel unten.
  'fader-start': { typ: 'segment', symbol: 'spiel', name: 'Fader-Start', untertitel: '', rang: 20 },
  ausgabe: { typ: 'auswahl', form: 'kachel', symbol: 'box', name: 'Hauptausgabe', untertitel: 'Kanal 1/2', rang: 10 },
  cue: { typ: 'auswahl', form: 'kachel', symbol: 'kopfhoerer', name: 'Kopfhörer', untertitel: 'Vorhören\u2060', rang: 20 },
  booth: { typ: 'auswahl', form: 'kachel', symbol: 'box', name: 'Booth', untertitel: 'Kabine', rang: 30 },
  mikrofon: { typ: 'auswahl', form: 'kachel', symbol: 'mikro', name: 'Mikrofon', untertitel: 'Eingang', rang: 40 },
  puffer: { typ: 'anzeige', symbol: 'block', name: 'Blockgröße', untertitel: '', rang: 50 },
  latenz: { typ: 'anzeige', symbol: 'uhr', name: 'Latenz', untertitel: 'Verzögerung', rang: 60 },
  'aufnahme-quelle': { typ: 'segment', symbol: 'aufnahme', name: 'Quelle', untertitel: '', rang: 10 },
  'aufnahme-auto': { typ: 'schalter', symbol: 'blitz', name: 'Automatisch starten', untertitel: 'Sobald ein Deck spielt', rang: 20 },
  'aufnahme-name': { typ: 'text', symbol: 'stift', name: 'Dateiname', untertitel: 'Nächste Aufnahme', rang: 30 },
  sprache: { typ: 'segment', symbol: 'welt', name: 'Sprache', untertitel: '', rang: 5 },
  thema: { typ: 'segment', symbol: 'sonne', name: 'Erscheinungsbild', untertitel: '', rang: 10 },
  zonen: { typ: 'schalter', symbol: 'ansicht', name: 'Zonen', untertitel: '', rang: 20 },
  deckansicht: { typ: 'segment', symbol: 'welle', name: 'Wellenansicht', untertitel: 'Je Deck', rang: 25 },
  layout: { typ: 'segment', symbol: 'raster', name: 'Anordnung', untertitel: '', rang: 30 },
  'layout-datei': { typ: 'auswahl', symbol: 'ordner', name: 'Benannte Anordnung', untertitel: '', rang: 35 },
  'bib-dock': { typ: 'schalter', symbol: 'nadel', name: 'Bibliothek anheften', untertitel: 'Am Fensterboden', rang: 45 },
  deckfarbe: { typ: 'farbe', symbol: 'farbe', name: 'Deck-Farbe', untertitel: 'Für Deck B', rang: 40 },
  zoom: { typ: 'schalter', symbol: 'lupe', name: 'Beim Zoomen anpassen', untertitel: 'Aus: Bauform bleibt', rang: 50 },
  // Ohne Untertitel (Wortgrenze der Seite): Name und Segment sagen es, die Langform steht im Suchziel.
  'seq-mitlaufen': { typ: 'segment', symbol: 'ansicht', name: 'Studio mitlaufen', untertitel: '', rang: 55 },
  eq: { typ: 'regler', symbol: 'eq', name: 'Bandgrenzen', untertitel: '', rang: 10 },
  'eq-anschlag': { typ: 'regler', symbol: 'klang', name: 'Anhebung und Absenkung', untertitel: '', rang: 20 },
  filter: { typ: 'regler', symbol: 'filter', name: 'Filter', untertitel: 'Typ, Resonanz', rang: 30 },
  fader: { typ: 'auswahl', symbol: 'kurve', name: 'Faderkurve', untertitel: '', rang: 40 },
  ausgangsklang: { typ: 'auswahl', symbol: 'schutz', name: 'Ausgangsklang', untertitel: 'Limiter', rang: 50 },
  kanaele: { typ: 'auswahl', symbol: 'decks', name: 'Zahl der Decks', untertitel: 'Weniger entlädt Decks', rang: 10 },
  ruecksetzen: { typ: 'aktion', symbol: 'neu', name: 'Bereich zurücksetzen', untertitel: '', rang: 30 },
  speicherplatz: { typ: 'aktion', symbol: 'weg', name: 'Nicht mehr gebraucht', untertitel: 'Eigenes bleibt', rang: 40 },
};

/**
 * Die Bereiche der Seite, in ihrer Reihenfolge. Die Schnittseite führt
 * `EINSTELLUNGS_BEREICHE` weiter mit „Klangvorgaben“; hier heisst der Bereich
 * kurz „Klang“, weil ein Wort neben dem Symbol steht.
 */
export const EINSTELLUNGS_SEITEN = Object.freeze([
  Object.freeze({ id: 'audio', name: 'Audio', symbol: 'audio' }),
  Object.freeze({ id: 'ansicht', name: 'Ansicht', symbol: 'ansicht' }),
  Object.freeze({ id: 'bedienung', name: 'Bedienung', symbol: 'bedienung' }),
  Object.freeze({ id: 'aufnahme', name: 'Aufnahme', symbol: 'aufnahme' }),
  Object.freeze({ id: 'klang', name: 'Klang', symbol: 'klang' }),
]);

const ziel = (id, bereich, titel, suchworte, selektor, ort, hinweis, seite = 'pult') => Object.freeze({ id, bereich, titel, suchworte, selektor, ort, hinweis, seite, ...(seitenDaten[id] ?? {}), meta: Object.freeze({ besitzer: metadaten[id][0], gespeichert: metadaten[id][1], standard: metadaten[id][2], wirksam: metadaten[id][3], geltung: hinweis, adressen: Object.freeze(adressen[id] ?? [selektor]) }) });
export const EINSTELLUNGS_ZIELE = Object.freeze([
  // „ausgang“ steht bei den drei Ausgabegeräten: Wer sein Ausgabegerät sucht und „Ausgang“ tippt, bekäme sonst
  // nur den Ausgangsklang des Masters — den falschen Regler.
  ziel('ausgabe', 'audio', 'Hauptausgabe wählen', 'audio soundkarte lautsprecher interface wasapi endpunkt ausgang gerät geräte', '#geraeteliste', 'technik', 'Gerätewahl · Wechsel erst mit Übernehmen'),
  ziel('cue', 'audio', 'Kopfhörer / Cue wählen', 'vorhören kopfhoerer pfl audio ausgang gerät geräte headphones headphone', '#cue-geraeteliste', 'technik', 'Gerätewahl · Wechsel erst mit Übernehmen'),
  ziel('booth', 'audio', 'Booth / Monitor wählen', 'kabine lautsprecher audio ausgang gerät geräte', '#booth-geraeteliste', 'technik', 'Gerätewahl · Wechsel erst mit Übernehmen'),
  ziel('mikrofon', 'audio', 'Mikrofon wählen', 'mic eingang input aufnehmen gerät geräte', '#mic-geraeteliste', 'technik', 'Gerätewahl · Wechsel erst mit Übernehmen'),
  ziel('puffer', 'audio', 'Puffergröße und Blockgröße ansehen', 'buffer puffer samples frames block latency knackser aussetzer', '#puffer-hinweis', 'technik', 'Gemeldete Gerätewerte · hier keine Pufferwahl'),
  ziel('latenz', 'audio', 'Latenz und Aussetzer ansehen', 'verzoegerung verzögerung blockzeit periode xruns last', '#latenz', 'technik', 'Laufende Messung der Audio-Ausgabe'),
  ziel('aufnahme-quelle', 'aufnahme', 'Aufnahmequelle wählen', 'record recording master mikrofon beides', '#rec-quelle-master', 'technik', 'Gilt für die nächste Aufnahme'),
  ziel('aufnahme-auto', 'aufnahme', 'Aufnahme automatisch starten', 'record recording start deck automatisch autostart', '#einst-aufnahme-auto', 'einstellungen', 'Für diesen Browser gespeichert · sofort wirksam'),
  ziel('aufnahme-name', 'aufnahme', 'Aufnahme benennen', 'datei name record wav', '#rec-name', 'technik', 'Gilt für die nächste Aufnahme'),
  ziel('wellenpalette', 'ansicht', 'Wellenfarben wählen', 'welle farbschema palette spektrum rgb', '[data-einst-zeile="wellenpalette"]', 'einstellungen', 'Für diesen Browser gespeichert · alle Fenster · nur Darstellung'),
  ziel('fader-start', 'bedienung', 'Fader-Start einschalten', 'kanalfader starten öffnen oeffnen autostart', '[data-einst-zeile="fader-start"]', 'einstellungen', 'Aus als Vorgabe · Öffnen startet geladene, angehaltene Decks'),
  ziel('sprache', 'ansicht', 'Sprache wählen', 'language english englisch deutsch german übersetzung', '[data-einst-zeile="sprache"]', 'einstellungen', 'Für diesen Browser gespeichert · die Seite lädt neu, die Musik läuft weiter'),
  ziel('thema', 'ansicht', 'Hell oder dunkel', 'farbe theme aussehen kontrast thema farbschema', '#thema-knopf', 'kopf', 'Für diesen Browser gespeichert · sofort sichtbar'),
  ziel('deckfarbe', 'ansicht', 'Deck-Farbe wählen', 'blau teal violett farbe', 'input[name="deckfarbe"]', 'einstellungen', 'Für diesen Browser gespeichert · sofort sichtbar'),
  ziel('layout', 'ansicht', 'Pult-Anordnung: Raster oder frei', 'panels fenster lage layout', 'button[data-layoutmodus="raster"]', 'panels', 'Für diesen Browser gespeichert · sofort sichtbar'),
  ziel('layout-datei', 'ansicht', 'Benannte Anordnung laden', 'panels fenster layout speichern laden löschen loeschen', '#panel-layout-wahl', 'panels', 'Gespeicherte Ansichten in diesem Browser'),
  // Die Originalfelder je Deck stehen auf der Einstellungsseite; daneben stellt die Sammelwahl alle Decks um und zeigt
  // „gemischt“, wenn sie auseinanderliegen.
  ziel('deckansicht', 'ansicht', 'Wellenansicht der Decks: beides, Übersicht oder Nahansicht', 'welle wellen wellenform deck decks beides nahansicht vergleich', 'select[data-rolle="ansicht"]', 'einstellungen', 'Je Deck oder gemeinsam auf dieser Seite · für diesen Browser gespeichert'),
  // Die Nadel der Bibliothek: dieselbe Funktion wie der Knopf im Kopf der Tafel.
  ziel('bib-dock', 'ansicht', 'Bibliothek am Fensterboden anheften', 'nadel dock leiste unten tafel suche fuss fuß', '#bib-nadel', 'panels', 'Für diesen Browser gespeichert · sofort sichtbar · nur im Raster'),
  ziel('zonen', 'ansicht', 'Wellen, Pads und Kanalzug zeigen', 'zonen wave wellenform übersicht uebersicht', 'button[data-zone="wellen"]', 'kopf', 'Für diesen Browser gespeichert · sofort sichtbar'),
  // Im Pult baut der Seitenzoom herausgezoomt nichts um: Jede Karte füllt ihre Kachel und behält ihre
  // Bauform; dieser Schalter ist der Rückweg. Eine Zeile des Pults.
  ziel('zoom', 'ansicht', 'Beim Zoomen anpassen', 'zoom lupe strg rad vergroessern vergrößern verkleinern massstab maßstab umbrechen umbauen bauform karten', '#einst-zoom-anpassen', 'einstellungen', 'Für diesen Browser gespeichert · sofort wirksam'),
  // Die Zeile stellt den Schalter in der Reiterzeile des Studios. Bewusst ohne das Wort „Sequenzer“: Es führt als
  // Verweis zum Sequenzer selbst (einstellungen-verweise.js), und ein Treffer hier nähme diesen Knopf weg.
  ziel('seq-mitlaufen', 'ansicht', 'Studio-Kopf im Bild halten', 'mitlaufen mitfuehren mitführen folgen abspielkopf studio channel rack piano roll seite blaettern blättern umblaettern umblättern', '[data-einst-zeile="seq-mitlaufen"]', 'einstellungen', 'Studio · für diesen Browser gespeichert · sofort wirksam'),
  ziel('eq', 'klang', 'EQ-Trennfrequenzen als Vorgabe', 'bass mitten hoehen höhen equalizer isolator', '[data-vorgabe-fuer="trenn-tief"]', 'einstellungen', 'Vorgabe für neue Decks · laufende Regler bleiben stehen'),
  ziel('eq-anschlag', 'klang', 'EQ-Anhebung und Absenkung als Vorgabe', 'boost cut anschlag equalizer', '[data-vorgabe-fuer="boost"]', 'einstellungen', 'Vorgabe für neue Decks · laufende Regler bleiben stehen'),
  ziel('filter', 'klang', 'Filtertyp und Resonanz als Vorgabe', 'sweep hp lp bp guete güte', '[data-vorgabe-fuer="filter-typ"]', 'einstellungen', 'Vorgabe für neue Decks · laufende Regler bleiben stehen'),
  ziel('fader', 'klang', 'Kanalfader-Kurve als Vorgabe', 'blende fader linear logarithmisch scharf', '[data-vorgabe-fuer="fader-kurve"]', 'einstellungen', 'Vorgabe für neue Decks · laufende Regler bleiben stehen'),
  ziel('ausgangsklang', 'klang', 'Ausgangsklang und Qualität', 'master limiter transparent saturator clipper drive oversampling übersteuern', '#master-ausgang-modus', 'master', 'Klangregler des Masters · Änderungen wirken im laufenden Pult'),
  ziel('kanaele', 'bedienung', 'Anzahl der Decks', 'kanäle kanaele mixer pult zwei vier acht sechzehn', '#panel-kanaele', 'panels', 'Weniger Kanäle entlädt wegfallende Decks'),
  // Das Ziel ist der Rasterknopf.
  ziel('schnitt-raster', 'bedienung', 'Schnitt-Raster und Rasten', 'magnet gitter takt sechzehntel snap auto stufe', '#schnitt-raster-knopf', 'schnitt', 'Schnitt · eine Rasterstufe: Auto, Takt bis 1/32 oder Aus', 'schnitt'),
  ziel('schnitt-nahansicht', 'ansicht', 'Schnitt-Nahansicht zeigen', 'nahe welle detail zoom', '#schnitt-nahansicht', 'schnitt', 'Schnitt · für diesen Browser gespeichert · sofort sichtbar', 'schnitt'),
  ziel('schnitt-vorlauf', 'bedienung', 'Schnitt mit Vorlauf abspielen', 'anlauf start takte', '#schnitt-vorlauf', 'schnitt', 'Schnitt · für diesen Browser gespeichert · Umschalt + Leertaste', 'schnitt'),
  ziel('schnitt-mitlaufen', 'ansicht', 'Schnitt-Kopf im Bild halten', 'scroll folgen abspielkopf', '#schnitt-mitlaufen', 'schnitt', 'Schnitt · für diesen Browser gespeichert · sofort wirksam', 'schnitt'),
  ziel('schnitt-kollision', 'bedienung', 'Schnitt-Überlappung beim Ablegen', 'kollision nachbar absagen kante rücken ruecken', '#schnitt-kollision', 'schnitt', 'Schnitt · für diesen Browser gespeichert · nächstes Ablegen', 'schnitt'),
  ziel('schnitt-taktweite', 'ansicht', 'Schnitt-Taktweite und Zoom', 'eng mittel weit ausschnitt timeline', '[data-weite="120"]', 'schnitt', 'Schnitt · für diesen Browser gespeichert · sofort sichtbar', 'schnitt'),
  ziel('schnitt-saeule', 'ansicht', 'Schnitt-Bibliothekssäule ein- oder aufklappen', 'bibliothek säule saule seitenleiste platz', '#schnitt-saeule-knopf', 'schnitt', 'Schnitt · für diesen Browser gespeichert · sofort sichtbar', 'schnitt'),
  ziel('schnitt-zeitformat', 'ansicht', 'Schnitt-Zeitformat: Takte oder Zeit', 'lineal minuten sekunden zeitanzeige', '[data-zeitformat="takte"]', 'schnitt', 'Schnitt · für diesen Browser gespeichert · sofort sichtbar', 'schnitt'),
  // Jede zeigt auf ihren eigenen Schalter.
  ziel('schnitt-inspektor', 'ansicht', 'Schnitt-Inspektor ein- oder ausklappen', 'eigenschaften seitenleiste rechts clip spur projekt taste i', '#schnitt-inspektor-knopf', 'schnitt', 'Schnitt · für diesen Browser gespeichert · sofort sichtbar · Taste I', 'schnitt'),
  ziel('schnitt-decks', 'ansicht', 'Schnitt-Deckband ein- oder ausklappen', 'decks pult transport band spielen', '#schnitt-decks-knopf', 'schnitt', 'Schnitt · für diesen Browser gespeichert · sofort sichtbar', 'schnitt'),
  ziel('schnitt-spektrum', 'ansicht', 'Schnitt-Spektrum zeigen', 'spektrogramm frequenz ebene dämpfen daempfen rauschen', '#schnitt-spektrum-an', 'schnitt', 'Schnitt · für diesen Browser gespeichert · sofort sichtbar', 'schnitt'),
  ziel('schnitt-pegelgitter', 'ansicht', 'dB-Gitter in den Schnitt-Clips', 'pegel pegelgitter dbfs db gitter linien übersteuerung uebersteuerung clipwelle', '#schnitt-pegelgitter', 'schnitt', 'Schnitt · für diesen Browser gespeichert · sofort sichtbar', 'schnitt'),
  ziel('notenklappe', 'ansicht', 'Piano-Roll ein- oder ausklappen', 'noten klaviatur muster roll editor', '#schnitt-rolle-knopf', 'schnitt', 'Piano-Roll · für diesen Browser gespeichert · sofort sichtbar', 'schnitt'),
  ziel('schnitt-slices', 'bedienung', 'Slices: Empfindlichkeit, Abstand und Nulldurchgang', 'schnitt transienten einsätze einsaetze nullrasten', '#schnitt-slice-empf', 'schnitt', 'Schnitt · für diesen Browser gespeichert · nächster Vorschlag oder Schnitt', 'schnitt'),
  ziel('notenansicht', 'ansicht', 'Notenansicht: Skala, Vergleichsmuster und Zoom', 'piano roll sicht ghost ausschnitt rollen', '#piano-roll-skala-ton', 'schnitt', 'Piano-Roll · für diesen Browser gespeichert · Zoom mit Strg + Rad, Ausschnitt mit Rad', 'schnitt'),
  ziel('ruecksetzen', 'bedienung', 'Einen Einstellungsbereich zurücksetzen', 'reset vorgabe werkseinstellung rückgängig rueckgaengig wiederherstellen', '#einst-bereich', 'einstellungen', 'Bereich wählen · Zurücksetzen hat einen Rückweg'),
  // Ohne „Dateien“ und „Ausgaben“: Das eine führt zur Bibliothek (einstellungen-verweise.js), das andere zur Hauptausgabe.
  ziel('speicherplatz', 'bedienung', 'Speicherplatz frei machen', 'platte festplatte laufwerk voll gb gigabyte aufräumen aufraeumen löschen loeschen eingefroren freeze hörproben getrennt', '[data-einst-zeile="speicherplatz"]', 'einstellungen', 'Zählt zuerst · löscht nur, was kein Stück mehr braucht'),
]);
export function suchText(wert) {
  return String(wert ?? '').toLocaleLowerCase('de').normalize('NFD').replace(/[\u0300-\u036f]/g, '').replace(/ß/g, 'ss').replace(/ae/g, 'a').replace(/oe/g, 'o').replace(/ue/g, 'u');
}
/**
 * Wie nah ein Suchtext an einem Ziel liegt - kleiner ist naeher (0 = bestes).
 *
 * Je Suchwort zaehlt die beste Stufe, die es erreicht (Woerter, an Leer- und Bindestrichen getrennt):
 * 0  ganzes Wort im Gegenstand des Ziels - im Namen der Zeile oder im Titel vor dem Doppelpunkt
 * 1  ganzes Wort im Rest: hinter dem Doppelpunkt (dort stehen die Werte der Einstellung), im Untertitel, im Bereichsnamen
 * 2  Wortanfang irgendwo in Titel, Name oder Untertitel
 * 3  nur ueber die Suchwoerter gefunden
 * Die Summe ordnet die Treffer. Gleiche Summen behalten ihre Reihenfolge.
 */
// Gesucht wird in beiden Sprachen, geordnet nach dem, was auf dem Schirm steht.
const schirm = (t) => globalThis.hadesSprache?.text(t ?? '') ?? t ?? '', beides = (t) => globalThis.hadesSprache?.suche(t ?? '') ?? t ?? '';
export function einstellungsGuete(ziel, text = '') {
  const worte = suchText(text).trim().split(/\s+/).filter(Boolean);
  if (!worte.length) return 0;
  const teile = (s) => suchText(s).split(/[^a-z0-9]+/).filter(Boolean);
  const titel = String(schirm(ziel.titel));
  const doppelpunkt = titel.indexOf(':');
  const gegenstand = teile((doppelpunkt < 0 ? titel : titel.slice(0, doppelpunkt)) + ' ' + schirm(ziel.name));
  const rest = teile((doppelpunkt < 0 ? '' : titel.slice(doppelpunkt + 1)) + ' ' + schirm(ziel.untertitel) + ' ' + schirm(EINSTELLUNGS_BEREICHE[ziel.bereich]));
  const alle = [...gegenstand, ...rest];
  let summe = 0;
  for (const w of worte) summe += gegenstand.includes(w) ? 0 : rest.includes(w) ? 1 : alle.some(t => t.startsWith(w)) ? 2 : 3;
  return summe;
}
export function einstellungsTreffer(text = '', bereich = '', katalog = EINSTELLUNGS_ZIELE) {
  bereich = einstellungsBereich(bereich);
  const worte = suchText(text).trim().split(/\s+/).filter(Boolean);
  const gefunden = katalog.filter(z => (!bereich || z.bereich === bereich) && worte.every(w =>
    suchText([z.titel, z.suchworte, EINSTELLUNGS_BEREICHE[z.bereich], z.name, z.untertitel].map(beides).join(' ')).includes(w)));
  if (!worte.length) return gefunden;
  // Nach Naehe geordnet, bei Gleichstand wie im Katalog (die Sortierung allein waere nicht fuer jede Maschine stabil).
  return gefunden.map((z, i) => ({ z, i, g: einstellungsGuete(z, text) })).sort((a, b) => (a.g - b.g) || (a.i - b.i)).map(e => e.z);
}
