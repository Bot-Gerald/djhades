// Die 3D-Ansicht eines Decks — der Einstieg der Seite welle3d.html. Exportiert nichts.

import { verbinde, token, Zustand } from './websocket.js';
import { ruesteEinwurf } from './datei-einwurf.js';
import {
  seek, beatJump, titelMarke, neueId, HOTCUE_FARBEN, HOTCUE_SCHRIFT, Ereignis, PROTOKOLL_VERSION,
} from './protocol.js';
import { deckRaster } from './deck-tempo.js';
import { hole as holeWelle } from './wellenform.js';
import { WELLEN_PALETTEN, aktuelleWellenPalette } from './wellenpalette.js';
import { ruesteSymbole, fuelleSymbole } from './symbole.js';
import { erstelleHoerPult, gehoerterKopf } from './hoer-uhr.js';
import { ziehe } from './ziehen.js';
import { zoomFaktorAusRad } from './schnitt-sicht.js';
import { kamera, projiziere } from './welle3d-mathe.js';
import {
  HALTE_MS, SCHAERFE_MS, wirksameRate, neuerAnker, kopfBei, taktRaster, taktVon, taktText, rasteAufTakt, spanneGrenzen,
  klemmeSicht, zoomeSpanne, blaettern, radAlsSekunden, sichtFuerKopf, sprungPlan, druckTat, quittung, taktUndSchlag,
} from './welle3d-zeit.js';
import {
  ZEILEN, EBENE_SPALTEN, stueckPlan, spaltenJeStufe, ebenenPlan, morphWert, Spaltenspeicher,
} from './welle3d-daten.js';
import { erzeugeAbrufer, ZEITLIMIT_MS } from './welle3d-abruf.js';
import {
  KASTEN, BLICKE, BODEN_STUFEN, BODEN_VORGABE, PHRASE_TAKTE, klemmeKamera, bodenByte, hoeheAusByte, fovFuer,
  zeileFuerHz, bandZeilen, bandNamen, dbTicks, waende, gitterPlan, gratPlan, jetztPlan, markenPacken,
  rasterUniforms, beschriftung,
} from './welle3d-szene.js';
import {
  sAnPx, pxAnS, klammer, treffer, achsZug, linealTicks, verdichteMittel, strukturHoehen, bassJeTakt, bassVerlauf,
  bassSatz, tastenSchritt, ladestreifen, HWF1_BYTE_JE_DB,
} from './welle3d-achse.js';
import { erzeugeZeichner } from './welle3d-gl.js';
import { Glaettspeicher, ausschlagAmKopf, AUSSCHLAG_STUETZEN, verlaufAusPalette } from './welle3d-glatt.js';
import { Q_STUFEN, neuerRegler, regle, istSoftware, bildtakt } from './welle3d-qualitaet.js';
import {
  AKTIV_NACHLAUF_MS, BEDIENUNG_MS, aktivName, zaehleAktive, teilerFuer, zeichnenJetzt, istAktiv,
} from './welle3d-takt.js';
import { zeichneOverlay, rendereUebersicht, zeichneZeitachse } from './welle3d-zeichnen2d.js';
import { WELLE3D_KANAL, ABRUF_SPERRE, sperrName } from './welle3d-oeffnen.js';
import {
  WELT as WELLEN_WELT, BLICKE_WELLE, GESTALT, LICHT_WELLE, GLANZ_LICHT, DUNST_ANTEIL, Wellenspeicher, wellenKamera,
  horizontNdcY, farbWeichZeilen, fahnenPunkt, wellenBeschriftung, mische,
} from './welle3d-welle.js';
import {
  FELD, PHYSIK, DARSTELLUNG, SCHRITTE_MAX, QUELLEN, QUELLE_WERTE, neueSchwingung, planeBild, bandGrenzen, pegelBei, phaseVon,
  verstaerkung, pulsBeschriftung,
} from './welle3d-schwingen.js';
import { erzeugeSchichten, BLICKE_SCHICHTEN } from './welle3d-schichten-seite.js';
import { erzeugeKugel, BLICKE_KUGEL } from './welle3d-kugel.js';
import {
  BLICKE_GALAXIE, Ebenenrechner, neueGalaxie, planeGalaxie, galaxieKamera, klemmeGalaxieKamera, galaxieBild,
  galaxieLegende, galaxieDiagnose, ebenenFarben,
} from './welle3d-galaxie.js';
import { erzeugeGalaxie } from './welle3d-galaxie-gl.js';
import { zeichneLegende } from './welle3d-galaxie-legende.js';
import { hellFarbe, hellHex } from './welle3d-thema.js';

// Das Deck kommt aus der Adresse — als erste Anweisung des Moduls: Ohne Browser (node, die Probe der
// Modulbindungen) bricht der Import hier ab, bevor eine Sperre, ein Kanal oder ein Zeitgeber entsteht.
const DECK = deckAusAdresse(location.search);
const NAME = DECK ? DECK.toUpperCase() : '';

// ── Konstanten ─────────────────────────────────────────────────────────────────────────────────

/** Licht fest von links oben vorn, normiert. */
const LICHT = normiert([-0.35, 0.85, 0.4]);

/** Gerätepixel je CSS-Pixel höchstens: Bühne 1,5 (Füllrate der iGPU), Schrift und Zeitachse 2. */
const DPR_BUEHNE = 1.5;
const DPR_FLAECHE = 2;

/** Höhe der Trackübersicht in der Zeitachse (Lineal 18 + Übersicht 52 + Marken 16 + Streifen 4 + Rand 6). */
const UEBERSICHT_PX = 52;

const TAKT_MS = 250;            // DOM-Texte und Diagnose: höchstens 4-mal je Sekunde
const AKTIV_TAKTE = 1000 / TAKT_MS + 1; // Bildzahl jetzt und vor einer Sekunde (Gleichtakt, welle3d-takt.js)
const SOFTWARE_MS = 100;        // ohne Grafikbeschleunigung höchstens 10 Bilder je Sekunde
const LEER_FRIST_MS = 300;      // hatTrack fällt: so lange auf ein neues trackLoaded warten
const PFAD_FRIST_MS = 10000;    // ohne Antwort auf titelMarke einmal neu fragen
const SATZ_NACHLAUF_MS = 4000;  // wie lange ein Ergebnis in der Satzzeile stehen bleibt
const HORIZONT_VOR_S = 180;
const HORIZONT_NACH_S = 540;
const TITELMARKEN_MAX = 5;

// Stil „Landschaft“: die Glättung läuft in Häppchen auf eigenen Aufgaben, nicht im Bild (ein ganzes Stück kostet rund 6
// ms); der Ausschlag am Kopf hebt die Fläche, solange das Deck läuft.
const GLATT_HAEPPCHEN = 128;    // Spalten je Aufgabe (rund 1,8 ms)
const AUSSCHLAG_HUB = 0.12;          // Hub in Kastenhöhen bei vollem Ausschlag
const AUSSCHLAG_VERSTAERKUNG = 4;    // sanfte Sättigung tanh(4 · a): ein Kick 10 dB über dem Mittel hebt rund 0,06 H
const AUSSCHLAG_BREITE = 0.012;      // Breite des Ausschlags um den Kopf als Anteil der Spanne (Gauß)
const AUSSCHLAG_BREITE_MIN_S = 0.06;
const GLUT_GRUND = 0.12;             // Leuchten um den Kopf, auch im Stand (der Shader nimmt davon ein gutes Viertel)
const GLUT_AUSSCHLAG = 0.9;          // Leuchten je Ausschlag
const PULS_RUHIG = 0.3;              // Puls bei „weniger Bewegung“: Anteil des Anstoßes der Quellen

/**
 * Die fünf Stile des Zeichners als Nummer im Bildobjekt (welle3d-gl.js); beim Namen alle Stile, die ihre Programme selbst
 * bauen — drei im Zeichner, Schichten, Kugel und Galaxie in ihren eigenen Modulen.
 */
const STIL_NUMMER = Object.freeze({ flaeche: 0, linien: 1, landschaft: 2, welle: 3, puls: 4 });
const STIL_NAMEN = Object.freeze({
  landschaft: 'Landschaft', welle: 'Welle', puls: 'Puls', schichten: 'Schichten', kugel: 'Kugel', galaxie: 'Galaxie',
});

/**
 * Die Ansichten ohne Zeitstrahl: Sie zeigen den Klang am Kopf, nicht die Zeit — auf der Bühne stehen weder Kopf noch
 * Sicht, keine Fähnchen und kein Kopfpfeil, und eine Zeitspanne gilt dort nicht (die Sicht wandert nur für Zeitachse und
 * Abruf mit). Die Kugel misst jede Ebene in ihrem eigenen Fenster: Dort gilt auch der Boden nicht.
 */
const OHNE_ZEITSTRAHL = new Set(['puls', 'schichten', 'kugel', 'galaxie']);
const OHNE_BODEN = new Set(['kugel']);

/** Warum die Zeitspanne im Stil `s` nicht gilt — dieselbe Form in jeder Ansicht ohne Zeitstrahl; '' wo sie gilt. */
const spanneGrund = (s = stil) => (OHNE_ZEITSTRAHL.has(s)
  ? `„${STIL_NAMEN[s]}“ zeigt den Klang am Kopf — eine Zeitspanne gilt hier nicht.` : '');
/** Warum der Boden im Stil `s` nicht gilt; '' wo er gilt. */
const bodenGrund = (s = stil) => (OHNE_BODEN.has(s)
  ? `„${STIL_NAMEN[s]}“ misst jede Ebene in ihrem eigenen Fenster — der Boden gilt hier nicht.` : '');

/** Die Hilfe der Bühne je Art des Stils — mit Zeitstrahl wie in welle3d.html, ohne ihn die Rad-Regel aus radBuehne. */
const HILFE_ZEITSTRAHL = 'Ziehen dreht, Rad blättert, Strg und Rad ändern die Spanne. In der Zeitachse wählt ein Klick '
  + 'die Stelle, Enter springt; läuft das Deck, springt erst das zweite Enter.';
const HILFE_AM_KOPF = 'Ziehen dreht. Diese Ansicht zeigt den Klang am Kopf: Rad und Strg und Rad bewirken auf der Bühne '
  + 'nichts, die Zeitachse blättert mit dem Rad. Dort wählt ein Klick die Stelle, Enter springt; läuft das Deck, springt '
  + 'erst das zweite Enter.';

/** Die Blicke je Welt (Kasten, Wasser, Regal, Kugel, Galaxie): dieselben drei Knöpfe, eigene Winkel. */
const BLICK_TABELLEN = Object.freeze({
  welle: BLICKE_WELLE, schichten: BLICKE_SCHICHTEN, kugel: BLICKE_KUGEL, galaxie: BLICKE_GALAXIE,
});

/** Raster-Uniforms, wenn es kein Raster gibt: `an` ist 0, der Rest wird nicht gelesen. */
const RASTER_AUS = Object.freeze({ an: 0, taktRelS: 0, beatS: 1, bpb: 4, phraseRelS: 0, phraseS: 1, gewissBisRelS: 1e6 });

/** Ein Deck ohne Bericht (vor dem ersten Status): acht leere Hotcues wie im Protokoll, sonst nichts. */
const KEIN_DECK = Object.freeze({ hatTrack: false, laeuft: false, hotcues: Object.freeze(new Array(8).fill(null)) });

/** Rückfallfarben, falls das Stylesheet nichts sagt — dieselben Werte wie index.css (dunkel). */
const ERSATZ = Object.freeze({
  display: '#010409', grund: '#010409', rand: '#30363d', kante: '#6e7681', schrift: '#c9d1d9',
  gedaempft: '#8b949e', kopf: '#d29922', ziel: '#5ba4cf', schlecht: '#f85149',
});

// ── Elemente ───────────────────────────────────────────────────────────────────────────────────

const holeEl = (id) => document.getElementById(id);
const el = {
  haupt: holeEl('welle3d'),
  buehne: holeEl('welle3d-buehne'),
  schrift: holeEl('welle3d-schrift'),
  meldung: holeEl('welle3d-meldung'),
  zeitachse: holeEl('welle3d-zeitachse'),
  achse: holeEl('welle3d-achse'),
  satz: holeEl('welle3d-satz'),
  hilfe: holeEl('welle3d-hilfe'),
  deck: holeEl('welle3d-deck'),
  titel: holeEl('welle3d-titel'),
  stelle: holeEl('welle3d-stelle'),
  zeit: holeEl('welle3d-zeit'),
  bpm: holeEl('welle3d-bpm'),
  tonart: holeEl('welle3d-tonart'),
  laden: holeEl('welle3d-laden'),
  spanne: holeEl('welle3d-spanne'),
  boden: holeEl('welle3d-boden'),
  mitlaufen: holeEl('welle3d-mitlaufen'),
  springen: holeEl('welle3d-springen'),
  stilFlaeche: holeEl('welle3d-stil-flaeche'),
  stilLinien: holeEl('welle3d-stil-linien'),
  stilLandschaft: holeEl('welle3d-stil-landschaft'),
  stilWelle: holeEl('welle3d-stil-welle'),
  stilPuls: holeEl('welle3d-stil-puls'),
  stilSchichten: holeEl('welle3d-stil-schichten'),
  stilKugel: holeEl('welle3d-stil-kugel'),
  stilGalaxie: holeEl('welle3d-stil-galaxie'),
  gl: holeEl('welle3d-gl'),
  blickSchraeg: holeEl('welle3d-blick-schraeg'),
  blickFlach: holeEl('welle3d-blick-flach'),
  blickAnflug: holeEl('welle3d-blick-anflug'),
  spanneWeniger: holeEl('welle3d-spanne-weniger'),
  spanneMehr: holeEl('welle3d-spanne-mehr'),
};
const satzLinks = document.createElement('span');
const satzRechts = document.createElement('span');

// ── Zustand der Seite (modullokal, nichts davon ist global) ────────────────────────────────────

// Verbindung
let verbindung = null;
let verbunden = false;
let jeVerbunden = false;
let verbindungsSatz = '';
let hallos = 0;
let protokollFalsch = false;
let alteEngine = false;
let besetzt = false;
let kanal = null;

// Der Bericht des eigenen Decks und die Kopfuhr
let bericht = null;
let berichtMs = 0;
/** Welche Stelle man jetzt hört: am Bluetooth-Kopfhörer rund 200 ms hinter der gerechneten. */
const hoerPult = erstelleHoerPult(wirksameRate);
let ersterBericht = false;
let deckFehlt = false;
let analyseWartend = null;
let anker = null;
let leerFristBis = 0;
let markenStand = '';

// Der Track
let track = null;
let generation = null;
let rate = 0;
let frames = 0;
let dauerS = 0;
let hzMax = 0;
let raster = null;
let pfad = null;
let pfadFrage = null;
let pfadFehlt = false;
let pruefeNachHello = false;
let keineDatei = null;
const generationen = new Map();
let fremdGeladenUm = null;
let abgleichNachHallo = false;

// Die Daten der Landschaft
let plan = null;
let stand = null;
let speicher = null;
let spalten = null;
let zuLang = false;
let uploads = [];
let wiederherstellung = [];
let abrufer = null;
let abrufAktiv = false;
let abrufDiag = { abruf: 'frei', anfragen: 0, abrufMax: 0 };
let fokusSchluessel = '';
let nachHelloNeu = false;
let kuerzerSchon = false;
let fassungWechsel = [];
let dateiLaufend = false;
let datenSatz = '';
let kaputtSatz = '';
// Die geglätteten Flächen der Stile „Landschaft“ (Glaettspeicher) und „Welle“ (Wellenspeicher), ihre ausstehenden
// Häppchen und Uploads in den zweiten Atlas (RG8: R die Landschaft, G die Welle)
let glattSpeicher = null;
let wellen = null;
let glattWarte = [];
let glattZeitgeber = 0;
let glattMaxMs = 0;
let uploadsGlatt = [];
let rgFeld = new Uint8Array(0);
let stileFertig = false;
const ausschlagFeld = new Float32Array(AUSSCHLAG_STUETZEN);
let verlaufFeld = null;
let verlaufSchluessel = '';

// Die Übersicht der Zeitachse (HWF1): je Pixel das Mittel der drei Bänder, daraus die Höhen der Strukturkarte
let welle = null;
let welleUrl = '';
let welleAbbruch = null;
let welleFehlt = false;
let verdichtet = null;
let verdichtetBreite = 0;
let strukturHoehenFeld = null;
let uebersicht = null;
let uebersichtSchluessel = '';
let uebersichtStand = 0;
let paletteStand = 0;
let linealMerk = { schluessel: '', ticks: [] };
// Der Bass je Takt (HWF1 tief und Raster): wo er geht und wiederkommt — einmal je Track und Raster gerechnet.
let bass = null;
let bassSchluessel = '';

// Sicht und Bedienung
let sicht = { anfangS: 0, spanneS: 30 };
let grenzen = { minS: 6, maxS: 240, vorgabeS: 30 };
let spanneVonHand = false;
let mitlaufen = true;
let blick = 'schraeg';
let stil = 'flaeche';
let bodenDb = BODEN_VORGABE;
let winkel = { azimutGrad: BLICKE.schraeg.azimutGrad, neigungGrad: BLICKE.schraeg.neigungGrad };
let ruhig = false;

// Die schwingende Fläche (Stil „Puls“): der Zustand ihrer Anregung, die Quellen des laufenden Bilds und dessen Plan,
// den baueBild genau einmal verbraucht (welle3d-schwingen.js).
let schwingung = neueSchwingung();
const pulsQuellen = new Float32Array(SCHRITTE_MAX * QUELLEN * QUELLE_WERTE);
const pulsProbe = new Float64Array(3);
let pulsGrenzen = null;
let pulsPlan = null;
let pulsSchritte = 0;

// Die Ansicht „Schichten“ (welle3d-schichten-seite.js): eigener Canvas, eigener Kontext, eigener Zustand.
let schichten = null;
let schichtenFertig = false;

// Die Klangkugel (Stil „Kugel“, welle3d-kugel.js): Ebenen am Kopf, ihr Zeichner auf dem Kontext der Seite, ihre
// Beschriftung. Spanne und Boden gelten dort nicht (spanneGrund, bodenGrund).
const kugel = erzeugeKugel();

// Die Galaxie (welle3d-galaxie.js, -gl.js, -legende.js).
let galaxie = null;
let ebenen = null;
let galaxieZustand = neueGalaxie();
let galaxieFarben = null;
let galaxieFarbenStand = -1;

// Ziel und Sprung
let zielS = null;
let zielGeneration = null;
let scharf = false;
let scharfZeitgeber = 0;
let scharfAnzeigeGeplant = false;
let sprung = null;
let kurzSatz = null;

// Grafik
let zeichner = null;
let glZustand = '';
let glInfo = null;
let verluste = [];
let software = false; // Software-WebGL (Warp, SwiftShader): unterste Stufe, gedrosselt
let aufbauMs = null; // Dauer des Kontextaufbaus beim Start, für `data-aufbau-ms`
let bildMaxMs = 0;
let buehneGr = null;
let achseGr = null;
let pufferGr = null;
let schriftGr = null;
let achsPufferGr = null;
let kam = null;
let kamSchluessel = '';
let farben = null;
let farbenStand = 0;
let letztesGitter = null;
let ctxSchrift = null;
let ctxAchse = null;

// Die eine Zeichenschleife und die Qualitätsregelung
let rafId = 0;
let drosselZeitgeber = 0;
let letztesGlMs = 0;
let szeneSchmutzig = true;
let achseSchluessel = '';
let letzterKopf = Number.NaN;
let vorigesGezeichnet = false;
let letztesT = 0;
let qStufe = 0;
let qRegler = neuerRegler();
let qRuheBis = 0;
const abstaende = [];
const jsZeiten = [];
let bilder = 0;
let lastMs = 0;
let fuellLastMs = 0;
let rafProt = null;
// Der letzte Stilwechsel: wann, das erste Bild danach (JS-Zeit) und der längste Bildabstand in der Sekunde danach.
let wechselMs = 0;
let wechselBildMs = null;
let wechselAbstandMs = 0;
// Der Gleichtakt mehrerer Fenster (welle3d-takt.js): der eigene Teiler und wie viele Fenster gerade zeichnen; die
// Aktiv-Sperre (bis wann sie gilt, ihre Freigabe, eine laufende Anfrage) und die laufende Zählung; das Ende der letzten
// Bedienung; die Abstände aller rAF-Rückrufe, auch der ausgelassenen (daraus der Vsync); die Bildzahl je Takt.
let teiler = 1;
let aktiveFenster = 0;
let aktivBis = 0;
let aktivFreigabe = null;
let aktivAngefragt = false;
let abfrageLaeuft = false;
let bedienungBis = 0;
const rafAbstaende = [];
let letzterRafT = 0;
const bilderJeTakt = [];

// Gesten
let druck = null;
let buehneZug = false;
let achseZug = false;
let buehneZugBewegt = false;
let achseZugBewegt = false;

// Ausgabe
let letzterFehler = '';
const diagStand = new Map();
const textStand = new Map();
const attrStand = new Map();
let letzterPfeil = '';

async function starte() {
  // Die Satzzeile: links der Satz, rechts der Ladeanteil (aus welle3d.html übernommen) und der Satz zum Raster.
  el.satz.replaceChildren(satzLinks, el.laden, satzRechts);
  if (!DECK) {
    zeigeMeldung('Diese Seite braucht ein Deck (deck=a bis p).');
    diag('data-zustand', 'kein-deck');
    return;
  }
  document.title = `3D · Deck ${NAME} — DJ HADES`;
  el.deck.textContent = NAME;
  diag('data-deck', DECK);

  // Eine Engine ohne die Route liefert die Datei roh aus: Dann steht dort kein Token, sondern der
  // Platzhalter. Verglichen wird mit der Form eines echten Tokens, nicht mit dem Platzhalter.
  if (!/^[0-9a-f]{32}$/.test(token())) {
    alteEngine = true;
    zeigeMeldung(meldungText('alte-engine'));
    diag('data-zustand', 'alte-engine');
    return;
  }

  // Der Kanal trägt nur die Meldung „da“ an den Griff im Pult.
  kanal = typeof BroadcastChannel === 'function' ? new BroadcastChannel(WELLE3D_KANAL) : null;
  besetzt = await fenstersperre();
  if (besetzt) {
    zeigeMeldung(meldungText(''));
    setTimeout(() => window.close(), 1500);
    return;
  }

  ruesteSymbole();
  fuelleSymbole(document);

  liesFarben();
  beobachteThema();
  const bewegung = window.matchMedia('(prefers-reduced-motion: reduce)');
  ruhig = bewegung.matches;
  bewegung.addEventListener('change', (e) => { ruhig = e.matches; schmutzig(); });

  ctxSchrift = el.schrift.getContext('2d');
  ctxAchse = el.achse.getContext('2d');
  legeZeichnerAn(holeEl('welle3d-gl'));
  // Verliert „Schichten“ ihren eigenen Kontext oder bekommt ihn zurück, plant die Seite ein Bild (auch im Stand).
  schichten = erzeugeSchichten(holeEl('welle3d-schichten'), { beiAenderung: schmutzig });
  beobachteGroessen();

  verbindung = verbinde({ beiEreignis, beiZustand });

  legeAbruferAn();
  ruesteBuehne();
  ruesteZeitachse();
  ruesteKnoepfe();
  ruesteTasten();
  ruestePruefung();
  ruesteSeite();

  setInterval(takt, TAKT_MS);
  takt();
  plane();
}

/** `a` bis `p` aus `?deck=…`, sonst null. */
function deckAusAdresse(suche) {
  const wert = new URLSearchParams(suche).get('deck');
  return wert && /^[a-p]$/.test(wert) ? wert : null;
}

/**
 * Ein Fenster je Deck: Die Sperre hält eine nie endende Promise — sie fällt mit dem Dokument. Auflösung
 * mit `true` heisst: Ein anderes Fenster hält sie schon.
 */
function fenstersperre() {
  return new Promise((entschieden) => {
    if (!navigator.locks?.request) {
      kanal?.postMessage({ art: 'da', deck: DECK });
      entschieden(false);
      return;
    }
    navigator.locks.request(sperrName(DECK), { ifAvailable: true }, (lock) => {
      if (!lock) { entschieden(true); return 'besetzt'; }
      kanal?.postMessage({ art: 'da', deck: DECK });
      entschieden(false);
      return new Promise(() => {});
    }).catch(() => entschieden(false));
  });
}

// ── Farben, Thema, Palette ─────────────────────────────────────────────────────────────────────

/**
 * Die Displayfarben — der einzige Stilzugriff der Seite. Gerufen beim Start, bei jedem Themenwechsel
 * und bei einer neuen Wellenpalette. Zwei Fassungen: als `[r, g, b]` für die Grafikkarte und als
 * Farbtext für die 2D-Zeichnung.
 */
function liesFarben() {
  const stilwerte = getComputedStyle(document.documentElement);
  const lese = (name, ersatz) => {
    const v = stilwerte.getPropertyValue(name).trim();
    return /^#(?:[0-9a-f]{3}|[0-9a-f]{6})$/i.test(v) ? v : ersatz;
  };
  const palette = WELLEN_PALETTEN[aktuelleWellenPalette()] ?? WELLEN_PALETTEN.original;
  const dunkel = {
    display: lese('--display', ERSATZ.display),
    grund: lese('--wf-grund', ERSATZ.grund),
    rand: lese('--wf-rand', ERSATZ.rand),
    kante: lese('--wf-kante', ERSATZ.kante),
    schrift: lese('--wf-schrift', ERSATZ.schrift),
    gedaempft: lese('--wf-gedaempft', ERSATZ.gedaempft),
    kopf: lese('--wf-hell', ERSATZ.kopf),
    ziel: lese('--w3-ziel', ERSATZ.ziel),
    schlecht: lese('--schlecht', ERSATZ.schlecht),
    band: [...palette],
  };
  const hell = document.documentElement.dataset.thema === 'hell';
  const gl = {};
  for (const [name, wert] of Object.entries(dunkel)) gl[name] = name === 'band' ? wert.map(rgb) : rgb(wert);
  // Der Dunst am Horizont des Stils „Welle“: gemischt aus zwei Displayfarben, nicht gelesen.
  gl.dunst = mische(gl.grund, gl.rand, DUNST_ANTEIL);
  gl.hell = hell;
  const flach = {};
  for (const [name, wert] of Object.entries(dunkel)) {
    flach[name] = !hell ? wert : name === 'band' ? wert.map(hellHex) : hellHex(wert);
  }
  // Die Hotcues behalten in beiden Erscheinungsbildern die Farbe ihrer Pads: Die Umkehr ist ihre eigene Umkehrung, darum
  // bekommt die Grafikkarte im hellen die schon umgekehrte Farbe.
  const hotcue = HOTCUE_FARBEN.map(rgb).map((c) => (hell ? hellFarbe(c) : c));
  farben = {
    flach,
    gl,
    schrift: stilwerte.getPropertyValue('--zahl').trim() || 'monospace',
    marken: { ...gl, hotcue },
  };
  farbenStand += 1;
  schmutzig();
}

function beobachteThema() {
  // Das Thema wechselt im Pult: `storage` kommt in jedem anderen Fenster derselben Herkunft an.
  window.addEventListener('storage', (e) => {
    if (e.key !== 'hades-thema' && e.key !== null) return;
    if (e.key !== null && e.newValue === 'hell') document.documentElement.dataset.thema = 'hell';
    else delete document.documentElement.dataset.thema;
  });
  new MutationObserver(() => liesFarben())
    .observe(document.documentElement, { attributes: true, attributeFilter: ['data-thema'] });
  window.addEventListener('hades-wellenpalette', () => { paletteStand += 1; liesFarben(); });
}

// ── Grafik: Zeichner, Größen, Kontextverlust ───────────────────────────────────────────────────

function legeZeichnerAn(canvas) {
  let ergebnis;
  const beginn = performance.now();
  try {
    ergebnis = erzeugeZeichner(canvas, { beiVerlust, beiZurueck });
  } catch (fehler) {
    ergebnis = { ok: false, grund: 'fehler', text: String(fehler?.message ?? fehler) };
  }
  aufbauMs = performance.now() - beginn;
  if (!ergebnis?.ok) {
    zeichner = null;
    glInfo = null;
    glZustand = ergebnis?.grund === 'fehlt' ? 'fehlt' : 'fehler';
    if (glZustand === 'fehler') letzterFehler = kurz(ergebnis?.text || 'Die 3D-Grafik ließ sich nicht aufbauen.');
    stoppeAbruf();
    schmutzig();
    return;
  }
  zeichner = ergebnis.zeichner;
  glZustand = 'webgl2';
  glInfo = zeichner.info();
  galaxie = erzeugeGalaxie(canvas);
  pufferGr = null;
  // Software-WebGL rechnet auf den Kernen, die Decoder, Streaming und Analyse der Engine brauchen: unterste Stufe,
  // höchstens 10 Bilder je Sekunde, keine Regelung — und die Satzzeile sagt es.
  software = istSoftware(glInfo.renderer);
  if (software) { qStufe = Q_STUFEN.length - 1; qRegler = neuerRegler(qStufe); }
  if (spalten && speicher && !zuLang) {
    if (zeichner.atlasAnlegen(spalten)) alleWiederherstellen();
    else { zuLang = true; speicher = null; vergissGlaettung(); stoppeAbruf(); }
  }
  stileFertig = false;
  schmutzig();
}

function beiVerlust() {
  const jetzt = performance.now();
  verluste = verluste.filter((t) => jetzt - t < 60000);
  verluste.push(jetzt);
  glZustand = verluste.length >= 3 ? 'ausgesetzt' : 'verloren';
  wiederherstellung = [];
  if (glZustand === 'ausgesetzt') { letzterFehler = '3D ausgesetzt (Grafiktreiber)'; gibGrafikAuf(); }
  schmutzig();
}

/** Der Kontext ist zurück: Atlas neu, die CPU-Kopie zurück — und kein neuer Abruf. */
function beiZurueck(ergebnis) {
  if (glZustand === 'ausgesetzt' || !zeichner) return;
  if (ergebnis && ergebnis.ok === false) {
    glZustand = 'fehler';
    letzterFehler = kurz(ergebnis.text || 'Die 3D-Grafik ließ sich nicht neu aufbauen.');
    gibGrafikAuf();
    schmutzig();
    return;
  }
  glZustand = 'webgl2';
  glInfo = zeichner.info();
  pufferGr = null;
  if (spalten && speicher && !zuLang && zeichner.atlasAnlegen(spalten)) alleWiederherstellen();
  // Die Programme der drei weiteren Stile sind mit dem Kontext gegangen: Der Takt baut sie wieder im Hintergrund.
  stileFertig = false;
  qRuheBis = performance.now() + 1000;
  schmutzig();
}

/**
 * Die Grafik ist aufgegeben. Ohne seine Hörer ruft niemand mehr `preventDefault`: Der Browser gibt den Kontext nicht
 * zurück, und nichts baut Programme und Atlas neu, nur um sie wegzuwerfen. Der Satz steht über `glZustand`; die Zeitachse
 * arbeitet weiter.
 */
function gibGrafikAuf() {
  stoppeAbruf();
  uploads = [];
  uploadsGlatt = [];
  wiederherstellung = [];
  try { kugel.verwerfen(); } catch { /* der Kontext ist ohnehin weg */ }
  try { galaxie?.verwerfen(); } catch { /* der Kontext ist ohnehin weg */ }
  galaxie = null;
  try { zeichner?.verwerfen(); } catch { /* der Kontext ist ohnehin weg */ }
  zeichner = null;
}

/**
 * Die ganze CPU-Kopie neu hochladen, höchstens vier Ebenen je Bild — mit dem zweiten Atlas der Stile „Landschaft“
 * und „Welle“. Was der gewählte Stil zeigt, kommt zuerst; was noch aussteht, kommt mit den Häppchen.
 */
function alleWiederherstellen() {
  uploads = [];
  uploadsGlatt = [];
  wiederherstellung = [];
  const zweiter = Boolean(glattSpeicher || wellen);
  const glattZuerst = stil === 'landschaft' || stil === 'welle';
  if (zweiter && glattZuerst) reiheEbenenEin({ glatt: true });
  reiheEbenenEin({});
  if (zweiter && !glattZuerst) reiheEbenenEin({ glatt: true });
  qRuheBis = performance.now() + 1000;
}

/** Jede Ebene aller Stufen in die Wiederherstellung — die des Atlas oder (`art.glatt`) die des zweiten Atlas. */
function reiheEbenenEin(art) {
  for (let k = 0; k < spalten.length; k += 1) {
    for (let c = 0; c < spalten[k]; c += EBENE_SPALTEN) {
      wiederherstellung.push({ stufe: k, spalteVon: c, anzahl: Math.min(EBENE_SPALTEN, spalten[k] - c), ...art });
    }
  }
}

const glBereit = () => Boolean(zeichner) && glZustand === 'webgl2';
const grafikNutzbar = () => Boolean(zeichner) && (glZustand === 'webgl2' || glZustand === 'verloren');

function beobachteGroessen() {
  const beobachter = new ResizeObserver((eintraege) => {
    for (const e of eintraege) {
      const css = e.contentBoxSize?.[0];
      const geraet = e.devicePixelContentBoxSize?.[0];
      const b = css ? css.inlineSize : e.contentRect.width;
      const h = css ? css.blockSize : e.contentRect.height;
      const dpr = window.devicePixelRatio || 1;
      const gr = {
        b, h,
        gb: geraet ? geraet.inlineSize : Math.round(b * dpr),
        gh: geraet ? geraet.blockSize : Math.round(h * dpr),
      };
      if (e.target === el.buehne) buehneGr = gr;
      else if (e.target === el.zeitachse) achseGr = gr;
    }
    qRuheBis = performance.now() + 1000;
    schmutzig();
  });
  for (const ziel of [el.buehne, el.zeitachse]) {
    try { beobachter.observe(ziel, { box: 'device-pixel-content-box' }); } catch { beobachter.observe(ziel); }
  }
}

/** Rückpuffer zu einer CSS-Größe: Gerätepixel, gedeckelt, mal Skala. `dpr` ist Puffer je CSS-Pixel. */
function puffer(gr, deckel, skala = 1) {
  const dpr = gr.b > 0 ? gr.gb / gr.b : 1;
  if (dpr <= deckel && skala === 1) return { b: Math.max(1, gr.gb), h: Math.max(1, gr.gh), dpr };
  const s = Math.min(dpr, deckel) * skala;
  return { b: Math.max(1, Math.round(gr.b * s)), h: Math.max(1, Math.round(gr.h * s)), dpr: s };
}

/**
 * Die Kamera des Bildes.
 */
function kameraJetzt() {
  if (stil === 'schichten') return schichten.kamera(winkel, buehneGr);
  const welle = stil === 'welle';
  const galaxieStil = stil === 'galaxie';
  const b = blickTabelle()[blick];
  // Jeder Blick hat im Kasten seinen eigenen Öffnungswinkel (welle3d-szene.js, `BLICKE`); wer frei dreht, behält ihn.
  // Die Galaxie nimmt ihren aus ihrer eigenen Blicktabelle.
  const fov = fovFuer(blick);
  const art = welle ? `${b.vorlauf},${b.seite}` : galaxieStil ? `g${b.fovGrad}` : fov;
  const schluessel = `${art},${winkel.azimutGrad},${winkel.neigungGrad},${buehneGr.b},${buehneGr.h}`;
  if (schluessel !== kamSchluessel) {
    const lage = {
      azimutGrad: winkel.azimutGrad, neigungGrad: winkel.neigungGrad, breitePx: buehneGr.b, hoehePx: buehneGr.h,
    };
    kam = welle
      ? wellenKamera({ ...lage, vorlauf: b.vorlauf, seite: b.seite })
      : galaxieStil ? galaxieKamera({ ...lage, fovGrad: b.fovGrad })
        : kamera({ ...lage, fovYRad: fov, kasten: KASTEN });
    kamSchluessel = schluessel;
  }
  return kam;
}

/**
 * Die Blicke des Stils (BLICK_TABELLEN): In „Welle“, „Schichten“, „Kugel“ und „Galaxie“ dieselben Knöpfe mit eigenen
 * Winkeln, denn die Welt liegt dort anders; alle übrigen Stile stehen im Kasten.
 */
const blickTabelle = (s = stil) => BLICK_TABELLEN[s] ?? BLICKE;

// ── Verbindung und Ereignisse ──────────────────────────────────────────────────────────────────

function beiZustand(z, satz) {
  if (z === Zustand.VERBUNDEN) {
    verbunden = true;
    jeVerbunden = true;
    verbindungsSatz = '';
  } else {
    verbunden = false;
    // Der Satz von websocket.js trägt den Grund eines Close 1013 schon vorn.
    if (z === Zustand.GETRENNT) verbindungsSatz = satz ? `Keine Verbindung zur Engine · ${satz}` : 'Keine Verbindung zur Engine';
    else if (satz) verbindungsSatz = satz;
  }
  schmutzig();
}

function beiEreignis(e) {
  // Ein Fehler hier darf die Verbindung nicht treffen: websocket.js reicht die übrigen Ereignisse derselben
  // Nachricht und nach `hello` den Kontextabgleich erst nach diesem Aufruf weiter.
  try {
    switch (e?.type) {
      case Ereignis.HALLO: beiHallo(e); return;
      case Ereignis.STATUS: beiStatus(e); return;
      case Ereignis.TRACK_GELADEN: beiTrackGeladen(e); return;
      case 'titelMarken': beiTitelMarken(e); return;
      case Ereignis.FEHLER: beiFehler(e); return;
      default: return;
    }
  } catch (fehler) {
    letzterFehler = kurz(String(fehler?.message ?? fehler));
  }
}

function beiHallo(e) {
  hallos += 1;
  hoerPult.leeren();
  if (e.protocolVersion !== PROTOKOLL_VERSION) {
    protokollFalsch = true;
    letzterFehler = `Die Engine spricht Protokoll ${e.protocolVersion}, diese Seite ${PROTOKOLL_VERSION}.`;
    stoppeAbruf();
    schmutzig();
    return;
  }
  protokollFalsch = false;
  abgleichNachHallo = true;
  // Nach einem Abriss den Pfad neu lesen; gleicher Pfad, gleiche Frames und Rate → Daten behalten.
  if (hallos > 1 && track) pruefeNachHello = true;
  // Ein 404 (Token erneuert?) hat den Abruf beendet; er beginnt nach dem nächsten hello neu.
  if (nachHelloNeu && track && pfad) { nachHelloNeu = false; datenSatz = ''; starteAbruf(); }
  abrufer?.anstossen();
  schmutzig();
}

function beiStatus(e) {
  const jetzt = performance.now();
  const wartend = e.wellen?.haushalt?.getrennt?.klassen?.analyse?.wartend?.jetzt;
  analyseWartend = Number.isFinite(wartend) ? wartend : null;
  ersterBericht = true;
  abgleichNachHallo = false;
  const d = Array.isArray(e.decks) ? e.decks.find((x) => x && x.deck === DECK) : undefined;
  if (!d) {
    // Die Kanalzahl ist kleiner geworden. Kommt es zurück, meldet ein trackLoaded seinen Inhalt neu.
    if (!deckFehlt) { deckFehlt = true; if (track) entladen(); schmutzig(); }
    bericht = null;
    return;
  }
  deckFehlt = false;
  // Die Flanke, nicht der Wert: `hatTrack` läuft dem `trackLoaded` nach.
  if (bericht?.hatTrack && !d.hatTrack && track) leerFristBis = jetzt + LEER_FRIST_MS;
  bericht = d;
  berichtMs = jetzt;
  hoerPult.bericht(e, null, jetzt);
  anker = neuerAnker(anker, d, jetzt);
  const schluessel = markenSchluessel(d);
  if (schluessel !== markenStand) { markenStand = schluessel; schmutzig(); }
  pruefeQuittung(jetzt);
  plane();
}

function markenSchluessel(d) {
  const marken = Array.isArray(d.titelMarken) ? d.titelMarken.map((m) => `${m.id}:${m.s}:${m.name}`).join(',') : '';
  return [
    Array.isArray(d.hotcues) ? d.hotcues.join(',') : '', d.cueS, d.loopAn, d.loopVonS, d.loopBisS,
    d.loopBasis?.beats, marken, d.laeuft, d.hatTrack,
  ].join('|');
}

function beiTrackGeladen(e) {
  const t = e.track;
  if (!t || typeof t !== 'object') return;
  if (e.deck !== DECK) { merkeFremdesLaden(e.deck, t.generation); return; }
  leerFristBis = 0;
  const anders = pruefeNachHello && (Number(t.frames) !== frames || Number(t.abtastrate) !== rate);
  if (!track || t.generation !== generation || anders) {
    pruefeNachHello = false;
    neuerTrack(t);
    return;
  }
  // Dieselbe Generation: nur Raster und Welle nachziehen.
  track = t;
  if (Number.isFinite(t.dauerS) && t.dauerS > 0) dauerS = t.dauerS;
  setzeRaster();
  if ((t.wellenformUrl || '') !== welleUrl) holeUebersicht();
  if (pruefeNachHello) { pruefeNachHello = false; fragePfad(); }
  schmutzig();
}

/**
 * Ein fremdes Deck hat neu geladen: Der Abrufer lässt einer Ladeanalyse dort den Vortritt. Der Abgleich
 * gleich nach `hello` (die Engine nennt dann jeden belegten Kanal) ist kein Laden.
 */
function merkeFremdesLaden(deck, gen) {
  const alt = generationen.get(deck);
  generationen.set(deck, gen);
  if (!abgleichNachHallo && alt !== gen) fremdGeladenUm = performance.now();
}

function beiTitelMarken(e) {
  if (!pfadFrage || e.id !== pfadFrage.id) return;
  const frage = pfadFrage;
  pfadFrage = null;
  if (frage.generation !== generation) { fragePfad(); return; }
  if (typeof e.pfad !== 'string' || !e.pfad) { pfadFehlt = true; schmutzig(); return; }
  pfadErhalten(e.pfad);
}

function beiFehler(e) {
  if (pfadFrage && e.id === pfadFrage.id) {
    pfadFrage = null;
    keineDatei = e.message || 'Für diesen Deckinhalt gibt es kein Datei-Spektrum';
    letzterFehler = keineDatei;
    stoppeAbruf();
    schmutzig();
    return;
  }
  if (sprung && e.id === sprung.id) {
    sprung.stand = 'abgewiesen';
    sprung.text = e.message || 'Die Engine hat den Sprung abgewiesen.';
    sprung.endeMs = performance.now();
    letzterFehler = sprung.text;
    schmutzig();
  }
}

// ── Track, Pfad, Daten ─────────────────────────────────────────────────────────────────────────

function neuerTrack(t) {
  stoppeAbruf();
  welleAbbruch?.abort();
  track = t;
  generation = t.generation;
  rate = Number(t.abtastrate) || 0;
  frames = Number(t.frames) || 0;
  dauerS = Number.isFinite(t.dauerS) && t.dauerS > 0 ? t.dauerS : (rate > 0 ? frames / rate : 0);
  hzMax = Math.floor(rate / 2);
  schwingung = neueSchwingung();
  pulsGrenzen = null;
  galaxieZustand = neueGalaxie();
  zielS = null;
  zielGeneration = null;
  entschaerfe();
  sprung = null;
  mitlaufen = true;
  keineDatei = null;
  pfad = null;
  pfadFrage = null;
  pfadFehlt = false;
  nachHelloNeu = false;
  kuerzerSchon = false;
  fassungWechsel = [];
  dateiLaufend = false;
  datenSatz = '';
  kaputtSatz = '';
  spanneVonHand = false;
  setzeRaster();
  sicht = klemmeSicht({ anfangS: 0, spanneS: vorgabeSpanne() }, dauerS);
  baueDaten();
  welle = null;
  welleUrl = '';
  welleFehlt = false;
  verdichtet = null;
  strukturHoehenFeld = null;
  uebersicht = null;
  bass = null;
  bassSchluessel = '';
  holeUebersicht();
  fragePfad();
  schmutzig();
}

function entladen() {
  stoppeAbruf();
  welleAbbruch?.abort();
  track = null;
  generation = null;
  plan = null;
  stand = null;
  speicher = null;
  wellen = null;
  spalten = null;
  zuLang = false;
  uploads = [];
  wiederherstellung = [];
  vergissGlaettung();
  schichten?.neueDaten(0, 0);
  raster = null;
  schwingung = neueSchwingung();
  pulsGrenzen = null;
  galaxieZustand = neueGalaxie();
  pfad = null;
  pfadFrage = null;
  keineDatei = null;
  zielS = null;
  zielGeneration = null;
  entschaerfe();
  sprung = null;
  mitlaufen = true;
  welle = null;
  welleUrl = '';
  verdichtet = null;
  strukturHoehenFeld = null;
  uebersicht = null;
  bass = null;
  bassSchluessel = '';
  schmutzig();
}

function setzeRaster() {
  raster = track ? taktRaster(deckRaster(track), track) : null;
  grenzen = spanneGrenzen(raster, dauerS);
  const spanneS = spanneVonHand ? klemme(sicht.spanneS, grenzen.minS, grenzen.maxS) : vorgabeSpanne();
  sicht = klemmeSicht({ anfangS: sicht.anfangS, spanneS }, dauerS);
}

/**
 * Die Spanne, solange sie niemand verstellt hat: im Stil „Welle“ die Hälfte der Vorgabe (8 statt 16 Takte) — die Wogen
 * werden doppelt so groß; bei 16 Takten drängten sich 64 Kämme zum Horizont.
 */
function vorgabeSpanne() {
  if (stil !== 'welle') return grenzen.vorgabeS;
  return klemme(grenzen.vorgabeS / 2, grenzen.minS, grenzen.maxS);
}

/** Stückplan, Spaltenspeicher und Atlas für die Frames des Tracks. */
function baueDaten() {
  uploads = [];
  wiederherstellung = [];
  kaputtSatz = '';
  ebenen = null;
  zuLang = false;
  vergissGlaettung();
  if (!(rate > 0) || !(frames > 0)) { plan = null; stand = null; speicher = null; spalten = null; return; }
  plan = stueckPlan(frames, rate);
  stand = new Uint8Array(plan.eintraege.length);
  spalten = spaltenJeStufe(plan.spalten);
  zuLang = ebenenPlan(plan.spalten) === null;
  speicher = zuLang ? null : new Spaltenspeicher(plan.spalten, rate);
  if (!zuLang && glBereit() && !zeichner.atlasAnlegen(spalten)) { zuLang = true; speicher = null; }
  // Die geglätteten Flächen der Stile „Landschaft“ und „Welle“ entstehen mit jedem Stück (glaetteSpaeter): Wählt jemand
  // den Stil, ist schon alles da, und kein Bild wartet auf eine Rechnung.
  glattSpeicher = speicher ? new Glaettspeicher(plan.spalten, rate) : null;
  wellen = speicher ? new Wellenspeicher(plan.spalten, rate) : null;
  schichten?.neueDaten(speicher ? plan.spalten : 0, rate);
  achseSchluessel = '';
}

/** Die geglätteten Flächen sind mit ihrem Track vorbei: beide Speicher und die ausstehenden Häppchen weg. */
function vergissGlaettung() {
  glattSpeicher = null;
  wellen = null;
  glattWarte = [];
  uploadsGlatt = [];
  if (glattZeitgeber) clearTimeout(glattZeitgeber);
  glattZeitgeber = 0;
}

/**
 * Ein neues Stück auch für die Stile „Landschaft“ und „Welle“ rechnen.
 */
function glaetteSpaeter(spalteVon, anzahl) {
  if (glattSpeicher) {
    for (let v = spalteVon; v < spalteVon + anzahl; v += GLATT_HAEPPCHEN) {
      glattWarte.push({ art: 'landschaft', von: v, bis: Math.min(spalteVon + anzahl, v + GLATT_HAEPPCHEN) });
    }
  }
  if (wellen) glattWarte.push({ art: 'welle', von: spalteVon, bis: spalteVon + anzahl });
  if (glattWarte.length && !glattZeitgeber) glattZeitgeber = setTimeout(glaetteHaeppchen, 0);
}

function glaetteHaeppchen() {
  glattZeitgeber = 0;
  const auftrag = glattWarte.shift();
  if (auftrag && speicher) {
    const beginn = performance.now();
    try {
      let bereiche = [];
      if (auftrag.art === 'landschaft' && glattSpeicher) {
        // Jedes Häppchen macht seinen Bereich mit dem Stand der Rohdaten von jetzt stimmig (welle3d-glatt.js) — die
        // Reihenfolge der Häppchen und der Stücke spielt keine Rolle.
        bereiche = glattSpeicher.aktualisiere(auftrag.von, auftrag.bis - auftrag.von, speicher.stufe(0));
      } else if (auftrag.art === 'welle' && wellen) {
        // Die Welle rechnet von links nach rechts und läuft hinter dem Stück weiter, bis ihre Halter stehen
        // (welle3d-welle.js): höchstens ein Häppchen je Aufgabe, der Rest kommt gleich als nächster Auftrag.
        const teil = wellen.setzeTeil(speicher.stufe(0), auftrag.von, auftrag.bis - auftrag.von, GLATT_HAEPPCHEN);
        bereiche = teil.bereiche;
        if (teil.weiterAb >= 0) glattWarte.unshift({ art: 'welle', von: teil.weiterAb, bis: auftrag.bis });
      }
      if (bereiche.length) { uploadsGlatt.push(bereiche); schmutzig(); }
    } catch (fehler) {
      letzterFehler = kurz(String(fehler?.message ?? fehler));
    }
    glattMaxMs = Math.max(glattMaxMs, performance.now() - beginn);
  }
  if (glattWarte.length) glattZeitgeber = setTimeout(glaetteHaeppchen, 0);
}

function fragePfad() {
  if (!verbunden || !track || !verbindung) return;
  const id = neueId();
  const versuche = pfadFrage && pfadFrage.generation === generation ? pfadFrage.versuche + 1 : 1;
  pfadFrage = { id, generation, gesendetMs: performance.now(), versuche };
  verbindung.sende(titelMarke(id, { deck: DECK }, 'lesen'));
}

function pfadErhalten(neu) {
  if (pfad === null) { pfad = neu; starteAbruf(); return; }
  if (neu === pfad) {
    // Derselbe Pfad nach einem Abriss: Die Daten bleiben, der Abrufer wird geweckt.
    if (abrufAktiv) abrufer?.anstossen(); else starteAbruf();
    return;
  }
  stoppeAbruf();
  baueDaten();
  pfad = neu;
  starteAbruf();
}

function legeAbruferAn() {
  abrufer = erzeugeAbrufer({
    hole: holeSpektrum,
    sperre: abrufSperre,
    warte,
    jetzt: () => performance.now(),
    zufall: () => Math.random(),
    sichtbar: () => document.visibilityState !== 'hidden',
    verbunden: () => verbunden,
    analyseWartend: () => analyseWartend,
    fremdGeladenUm: () => fremdGeladenUm,
    melde: beiAbruf,
  });
}

function starteAbruf() {
  if (!abrufer || !pfad || !plan || !stand || zuLang || dateiLaufend || keineDatei || !grafikNutzbar()) return;
  abrufer.starte({ pfad, token, plan, stand, rate });
  abrufAktiv = true;
  fokusSchluessel = '';
  abrufer.setzeFokus(fokus(performance.now()));
}

function stoppeAbruf() {
  if (abrufer && abrufAktiv) abrufer.stoppe();
  abrufAktiv = false;
  // stoppe() meldet nichts mehr.
  const s = abrufer?.stand();
  if (s && typeof s === 'object' && 'abruf' in s) abrufDiag = { abruf: s.abruf, anfragen: s.anfragen, abrufMax: s.abrufMax };
}

/** Was der Abrufer zuerst holen soll: Sicht, Ziel, Hotcues und Cue. */
function fokus(jetzt) {
  const marken = [];
  for (const s of bericht?.hotcues ?? []) if (Number.isFinite(s)) marken.push(s);
  if (Number.isFinite(bericht?.cueS)) marken.push(bericht.cueS);
  return { kopfS: kopfJetzt(jetzt), sicht: { ...sicht }, zielS, marken };
}

/** Eine Anfrage an `/spektrogramm`: Status 0 bei Netzfehler und Zeitlimit, ein Abbruch des Aufrufers fliegt durch. */
async function holeSpektrum(url, signal) {
  const zeitlimit = AbortSignal.timeout(ZEITLIMIT_MS);
  const beide = signal ? AbortSignal.any([signal, zeitlimit]) : zeitlimit;
  try {
    const antwort = await fetch(url, { cache: 'no-store', signal: beide });
    const fassung = antwort.headers.get('x-hades-quellen-fassung');
    if (antwort.status === 200) return { status: 200, text: '', puffer: await antwort.arrayBuffer(), fassung };
    return { status: antwort.status, text: await antwort.text(), puffer: null, fassung };
  } catch (fehler) {
    if (signal?.aborted) throw fehler;
    return { status: 0, text: String(fehler?.message ?? fehler), puffer: null, fassung: null };
  }
}

/** Global seriell über alle 3D-Fenster der Herkunft (Web Locks, FIFO); ohne Sperren fensterlokal seriell. */
let lokaleKette = Promise.resolve();
function abrufSperre(signal, arbeit) {
  if (navigator.locks?.request) return navigator.locks.request(ABRUF_SPERRE, { signal }, arbeit);
  const lauf = lokaleKette.then(() => {
    if (signal?.aborted) throw signal.reason ?? new DOMException('abgebrochen', 'AbortError');
    return arbeit(null);
  });
  lokaleKette = lauf.then(() => {}, () => {});
  return lauf;
}

/** Warten, abbrechbar: Ein Abbruch weist ab wie fetch und die Sperre. */
function warte(ms, signal) {
  return new Promise((weiter, abbruch) => {
    if (signal?.aborted) { abbruch(signal.reason); return; }
    const zeitgeber = setTimeout(() => {
      signal?.removeEventListener('abort', beiAbbruch);
      weiter();
    }, ms);
    function beiAbbruch() { clearTimeout(zeitgeber); abbruch(signal.reason); }
    signal?.addEventListener('abort', beiAbbruch, { once: true });
  });
}

/** Meldungen des Abrufers. Ein Fehler hier bleibt hier — er darf den Lauf des Abrufers nicht treffen. */
function beiAbruf(e) {
  try {
    verarbeiteAbruf(e);
  } catch (fehler) {
    letzterFehler = kurz(String(fehler?.message ?? fehler));
  }
}

function verarbeiteAbruf(e) {
  switch (e?.art) {
    case 'stueck': {
      const eintrag = plan?.eintraege[e.nr];
      if (!eintrag || !speicher) return;
      const bereiche = speicher.setzeEintrag(eintrag, e.bild?.zellen ?? e.bild);
      ebenen?.vergiss(eintrag.spalteVon, eintrag.spalten);
      if (Array.isArray(bereiche) && bereiche.length) uploads.push(bereiche);
      schichten?.stueck(speicher.stufe(0), eintrag.spalteVon, eintrag.spalten);
      glaetteSpaeter(eintrag.spalteVon, eintrag.spalten);
      schmutzig();
      return;
    }
    case 'kaputt': {
      const eintrag = plan?.eintraege[e.nr];
      kaputtSatz = eintrag ? `Spektrum ab ${mss(eintrag.vonS)} passt nicht zum Raster` : 'Ein Stück des Spektrums passt nicht zum Raster';
      letzterFehler = kaputtSatz;
      schmutzig();
      return;
    }
    case 'geaendert': quelleGeaendert(); return;
    case 'kuerzer': dateiKuerzer(e); return;
    case 'unlesbar':
      abrufAktiv = false;
      nachHelloNeu = true;
      datenSatz = e.text ? `Spektrum nicht lesbar: ${kurz(e.text)}` : 'Spektrum nicht lesbar';
      letzterFehler = datenSatz;
      schmutzig();
      return;
    case 'belegt':
      // Die Quelle ist gerade belegt (423); der Abrufer wartet selbst und meldet den Satz einmal je Lauf.
      // Er steht 4 s in der Satzzeile (nicht dauerhaft: der Abruf geht weiter) und als letzter Satz in der Diagnose.
      letzterFehler = e.text ? kurz(e.text) : 'Die Datei ist gerade belegt — das Spektrum folgt.';
      hinweis(letzterFehler);
      schmutzig();
      return;
    case 'stand':
      abrufDiag = {
        abruf: e.abruf ?? abrufDiag.abruf,
        anfragen: e.anfragen ?? abrufDiag.anfragen,
        abrufMax: e.abrufMax ?? abrufDiag.abrufMax,
      };
      return;
    default:
  }
}

/** Andere Fassung der Quelle: Speicher verwerfen, Pfad und Plan neu — höchstens zweimal in 60 s. */
function quelleGeaendert() {
  stoppeAbruf();
  const jetzt = performance.now();
  fassungWechsel = fassungWechsel.filter((t) => jetzt - t < 60000);
  fassungWechsel.push(jetzt);
  if (fassungWechsel.length > 2) {
    dateiLaufend = true;
    datenSatz = 'Die Datei ändert sich laufend';
    letzterFehler = datenSatz;
    schmutzig();
    return;
  }
  baueDaten();
  pfad = null;
  fragePfad();
  schmutzig();
}

function dateiKuerzer(e) {
  abrufAktiv = false;
  abrufer?.stoppe();
  if (kuerzerSchon || !(e.letzterFrame > 0)) {
    datenSatz = 'Die Datei ist kürzer, als die Engine meldete — das Spektrum endet früher.';
    letzterFehler = datenSatz;
    schmutzig();
    return;
  }
  kuerzerSchon = true;
  frames = Math.min(frames, e.letzterFrame);
  baueDaten();
  starteAbruf();
  schmutzig();
}

function holeUebersicht() {
  welleAbbruch?.abort();
  welle = null;
  verdichtet = null;
  strukturHoehenFeld = null;
  uebersicht = null;
  bass = null;
  bassSchluessel = '';
  welleFehlt = false;
  welleUrl = track?.wellenformUrl || '';
  // Eine leere Adresse heisst: Die Welle folgt mit einem späteren trackLoaded derselben Generation.
  if (!welleUrl) return;
  const abbruch = new AbortController();
  welleAbbruch = abbruch;
  const gen = generation;
  holeWelle(welleUrl, { trackGeneration: gen, signal: abbruch.signal })
    .then((w) => {
      if (abbruch.signal.aborted || gen !== generation) return;
      welle = w;
      uebersichtSchluessel = '';
      schmutzig();
    })
    .catch(() => {
      if (abbruch.signal.aborted || gen !== generation) return;
      welleFehlt = true;
      schmutzig();
    });
}

/**
 * Wo der Bass geht und wiederkommt (welle3d-achse.js, `bassVerlauf`) — gerechnet aus der ganzen HWF1-Welle und dem
 * Raster, einmal je Track, Welle und Raster (ein paar Millisekunden, nie je Bild). Ohne Welle, ohne Raster oder mit
 * unsicherem Raster: null — dann sagt die Seite nichts über den Bass, statt zu raten.
 */
function bassJetzt() {
  if (!welle || !raster || raster.unsicher || !(dauerS > 0) || !(welle.abtastrate > 0) || !(welle.stride > 0)) return null;
  const schluessel = `${generation},${welle.buckets},${raster.intervalS},${raster.ersterTaktS},${raster.beatsPerBar},${dauerS}`;
  if (schluessel !== bassSchluessel) {
    const jeTakt = bassJeTakt(welle.werte, welle.buckets, welle.stride / welle.abtastrate, raster, dauerS);
    bass = { ...bassVerlauf(jeTakt), jeTakt };
    bassSchluessel = schluessel;
  }
  return bass;
}

// ── Kopf, Sicht, Ziel, Sprung ──────────────────────────────────────────────────────────────────

function kopfJetzt(jetzt = performance.now()) {
  if (anker) return kopfBei(anker, jetzt);
  return Number.isFinite(bericht?.positionS) ? bericht.positionS : 0;
}

/** Der Kopf für alles Gezeichnete. Befehle (`sprungPlanJetzt`, `taktAnfangAmKopf`) und der Abruf rechnen mit `kopfJetzt`. */
function kopfGehoert(jetzt = performance.now()) {
  return gehoerterKopf(hoerPult, DECK, jetzt, { gerechnetS: kopfJetzt(jetzt), berichtMs, halteMs: HALTE_MS, dauerS });
}

/** Läuft das Deck, ohne dass man es schon hört, oder rollt es aus? Dann braucht der Kopf weiter Bilder. */
const tonUnterwegs = (jetzt) => jetzt - berichtMs <= HALTE_MS && hoerPult.position(DECK, jetzt) !== null
  && (wirksameRate(bericht) > 0 || hoerPult.rollt(jetzt, DECK));

const kopfInSicht = (kopfS) => kopfS >= sicht.anfangS && kopfS <= sicht.anfangS + sicht.spanneS;

function schleifeJetzt() {
  return bericht?.loopAn && Number.isFinite(bericht.loopVonS) && Number.isFinite(bericht.loopBisS)
    ? { von: bericht.loopVonS, bis: bericht.loopBisS }
    : null;
}

/** Ein Ziel ist gerastet, wenn es auf einem Taktanfang eines sicheren Rasters liegt; sonst ist es frei. */
function zielIstFrei() {
  if (zielS === null || !raster || raster.unsicher) return true;
  return Math.abs(rasteAufTakt(raster, zielS) - zielS) > 1e-6;
}

function sprungPlanJetzt(scharfAnnahme, kopfS = kopfJetzt()) {
  const jetzt = performance.now();
  return sprungPlan({
    deck: bericht, raster, kopfS, zielS, zielFrei: zielIstFrei(), dauerS, verbunden,
    berichtAlterMs: berichtMs ? jetzt - berichtMs : Infinity,
    scharf: scharfAnnahme, generationGleich: zielGeneration === generation,
  });
}

/** Die Landestelle: nur bei laufendem Deck mit Raster und gerastetem Ziel — derselbe Plan wie der Sprung. */
function landungJetzt() {
  if (zielS === null || !bericht?.laeuft) return null;
  const p = sprungPlanJetzt(true);
  return p.art === 'beatJump' ? p.landungS : null;
}

/**
 * Ein Druck auf Enter (mit seinem Tastenereignis) oder auf den Knopf (ohne). Erst der Riegel `druckTat`: Eine
 * Tastenwiederholung und ein Druck, während ein gesendeter Sprung noch auf seine Quittung wartet, tun nichts — auch
 * keinen Satz, denn der Satz des laufenden Sprungs steht schon in der Satzzeile.
 */
function springen(ereignis = null) {
  const p = sprungPlanJetzt(scharf);
  const t = druckTat({ wiederholung: Boolean(ereignis?.repeat), sprung, jetztMs: performance.now(), plan: p });
  if (t.tat === 'nichts') return;
  if (t.tat === 'hinweis') {
    if (t.grund === 'track-gewechselt') { zielS = null; zielGeneration = null; }
    hinweis(t.text);
    if (p.art === 'gesperrt') schmutzig();
    return;
  }
  if (t.tat === 'schaerfen') { schaerfe(); return; }
  const id = neueId();
  const befehl = p.art === 'beatJump' ? beatJump(id, DECK, p.beats) : seek(id, DECK, p.positionS);
  if (!verbindung?.sende(befehl)) { hinweis('Nicht gesendet — keine Verbindung zur Engine.'); return; }
  entschaerfe();
  sprung = {
    plan: p, id, art: p.art, beats: p.art === 'beatJump' ? p.beats : null,
    gesendetMs: performance.now(), bereitAnzahlVorher: Number(bericht?.bereitAnzahl) || 0,
    stand: 'springt', text: 'springt …', wartezeitMs: null, endeMs: 0,
  };
  schmutzig();
}

/** Die Quittung kommt aus dem Status. Kein Wiederholen. */
function pruefeQuittung(jetzt) {
  if (!sprung || sprung.stand !== 'springt' || !bericht) return;
  const q = quittung({
    plan: sprung.plan, gesendetMs: sprung.gesendetMs, jetztMs: jetzt, deck: bericht,
    bereitAnzahlVorher: sprung.bereitAnzahlVorher,
  });
  if (q.stand === 'gesprungen') {
    sprung.stand = 'gesprungen';
    sprung.wartezeitMs = q.wartezeitMs;
    sprung.text = q.text;
    sprung.endeMs = jetzt;
    zielS = null;
    zielGeneration = null;
    mitlaufen = true;
    schmutzig();
  } else if (q.stand === 'unbestaetigt') {
    sprung.stand = 'unbestaetigt';
    sprung.text = q.text;
    sprung.endeMs = jetzt;
    schmutzig();
  } else if (q.text) {
    sprung.text = q.text;
  }
}

function schaerfe() {
  scharf = true;
  clearTimeout(scharfZeitgeber);
  scharfZeitgeber = setTimeout(() => { entschaerfe(); schmutzig(); }, SCHAERFE_MS);
  zeigeSchaerfung();
  schmutzig();
}

function entschaerfe() {
  if (scharfZeitgeber) clearTimeout(scharfZeitgeber);
  scharfZeitgeber = 0;
  if (scharf) zeigeSchaerfung();
  scharf = false;
}

/**
 * Die Schärfung zeigt sich sofort, an und aus — nicht erst im nächsten Takt (bis 250 ms später). Sonst stünde nach dem
 * Ablauf noch „Noch einmal: springt im Lauf“ am Knopf, während der nächste Druck nur wieder schärft, und der erste Druck
 * hätte bis zu einem Takt lang keine Antwort. Als Mikroaufgabe nach dem laufenden Ereignis: Wer entschärft, setzt danach
 * noch Ziel, Sprung oder Sicht, und die Anzeige soll deren neuen Stand zeigen.
 */
function zeigeSchaerfung() {
  if (scharfAnzeigeGeplant) return;
  scharfAnzeigeGeplant = true;
  queueMicrotask(() => {
    scharfAnzeigeGeplant = false;
    try {
      const jetzt = performance.now();
      zeigeTexte(jetzt);
      schreibeDiagnose(jetzt);
    } catch (fehler) {
      letzterFehler = kurz(String(fehler?.message ?? fehler));
    }
  });
}

/**
 * Ein Ziel per Taste setzen. Schiebt es die Taste aus der Sicht, zieht die Sicht mit (das Ziel steht dann bei
 * 10 % bzw. 90 %), und Mitlaufen geht aus.
 */
function setzeZiel(s) {
  if (!track || !(dauerS > 0) || !Number.isFinite(s)) return;
  // Ein Taktschritt hinter das Trackende landet auf dem letzten Taktanfang im Track (wie achsZug beim Klick),
  // nicht ungerastet auf dem Ende — ein seek dorthin hielte das Deck an.
  const neu = s > dauerS && raster ? (letzterTaktanfang() ?? dauerS) : klemme(s, 0, dauerS);
  zielS = neu;
  zielGeneration = generation;
  entschaerfe();
  const a = sicht.anfangS;
  const e = a + sicht.spanneS;
  if (neu < a || neu > e) {
    const anfangS = neu < a ? neu - 0.1 * sicht.spanneS : neu - 0.9 * sicht.spanneS;
    sicht = klemmeSicht({ anfangS, spanneS: sicht.spanneS }, dauerS);
    mitlaufen = false;
  }
  schmutzig();
}

function zielWeg() {
  zielS = null;
  zielGeneration = null;
  entschaerfe();
}

function taktAnfangAmKopf() {
  const k = kopfJetzt();
  if (!raster) return k;
  const taktS = raster.beatsPerBar * raster.intervalS;
  return Math.max(raster.ersterTaktS, raster.ersterTaktS + Math.floor(taktVon(raster, k)) * taktS);
}

// ── Die eine Zeichenschleife ───────────────────────────────────────────────────────────────────

function plane() {
  if (rafId || drosselZeitgeber) return;
  // Ohne Grafikbeschleunigung höchstens alle SOFTWARE_MS ein Bild: Die Landschaft rechnet dann auf der CPU.
  const rest = software ? letztesGlMs + SOFTWARE_MS - performance.now() : 0;
  if (rest > 0) {
    drosselZeitgeber = setTimeout(() => { drosselZeitgeber = 0; plane(); }, rest);
    return;
  }
  rafId = requestAnimationFrame(bild);
}

function schmutzig() {
  szeneSchmutzig = true;
  achseSchluessel = '';
  plane();
}

function bild(t) {
  rafId = 0;
  // Der Gleichtakt (welle3d-takt.js): Jeder rAF-Rückruf misst den Vsync, auch ein ausgelassener. Beim Teiler 2 entsteht
  // nur jedes zweite Bild; ein ausgelassener Vsync plant nur den nächsten und lässt alles Übrige unberührt — Kopf, Pläne
  // (der Puls verbraucht seinen genau einmal), Hochladen und die Bildabstände (letztesT, vorigesGezeichnet).
  const rafAbstand = t - letzterRafT;
  if (letzterRafT > 0 && rafAbstand > 0 && rafAbstand < 100) merke(rafAbstaende, rafAbstand);
  letzterRafT = t;
  if (teiler > 1 && !zeichnenJetzt({ t, letztesT, teiler, vsyncMs: bildtakt(rafAbstaende) })) { plane(); return; }
  const beginn = performance.now();
  let weiter = false;
  let gezeichnet = false;
  try {
    const kopfS = kopfGehoert(beginn);
    const bewegt = kopfS !== letzterKopf;
    letzterKopf = kopfS;
    if (bewegt || tonUnterwegs(beginn)) weiter = true;
    // Die Ansichten ohne Zeitstrahl (OHNE_ZEITSTRAHL) zeigen weder Kopf noch Sicht: Die Sicht wandert dort nur für
    // Zeitachse und Abruf mit, gezeichnet wird, wenn ihr Plan es verlangt — die Fläche schwingt (planePuls), der Klang am
    // Kopf ändert sich (planeSchichtenBild, planeKugelBild) oder die Galaxie bewegt sich (planeGalaxieJetzt). Alle klingen
    // aus, auch wenn das Deck steht, und schlafen danach.
    const pulsStil = stil === 'puls';
    const ohneZeitstrahl = OHNE_ZEITSTRAHL.has(stil);
    if (track && mitlaufen && dauerS > 0) {
      const neu = sichtFuerKopf({
        kopfS, spanneS: sicht.spanneS, vorlauf: blickTabelle()[blick].vorlauf, dauerS, schleife: schleifeJetzt(),
        ruhig, alteSicht: sicht,
      });
      if (neu && (neu.anfangS !== sicht.anfangS || neu.spanneS !== sicht.spanneS)) { sicht = neu; if (!ohneZeitstrahl) szeneSchmutzig = true; }
    }
    if (bewegt && !ohneZeitstrahl && kopfInSicht(kopfS)) szeneSchmutzig = true;
    // Was am Kopf mitläuft, steht auch ohne Zeitstrahl neu: im Puls die Taktuhr, auch wenn die Fläche gerade ruht; in der
    // Kugel die Vorschau dessen, was kommt, auch wenn sie ruht und der Kopf im Stand springt.
    if (bewegt && track && ((pulsStil && raster) || stil === 'kugel')) szeneSchmutzig = true;
    // Die Stelle in der Kopfleiste wechselt mit jedem Schlag: hier, nicht erst im nächsten Takt der Seite (bis 250 ms
    // später — bei 137 BPM mehr als ein halber Schlag). text() schreibt nur, wenn sich der Text ändert.
    if (bewegt) text(el.stelle, stelleKopf(kopfS));
    // Liegt der Kopf außerhalb, steht nur der Pfeil am Kastenrand neu — wenn sich seine Stelle ändert.
    const pfeil = track && !ohneZeitstrahl && !kopfInSicht(kopfS) ? stelleText(kopfS) : '';
    if (pfeil !== letzterPfeil) { letzterPfeil = pfeil; szeneSchmutzig = true; }
    if (pulsStil && planePuls(beginn, kopfS)) szeneSchmutzig = true;
    if (pulsStil && !schwingung.ruht) weiter = true;
    if (stil === 'schichten' && planeSchichtenBild(beginn, kopfS)) szeneSchmutzig = true;
    if (stil === 'schichten' && schichten.wach()) weiter = true;
    if (stil === 'kugel' && planeKugelBild(beginn, kopfS)) szeneSchmutzig = true;
    if (stil === 'kugel' && !kugel.ruht()) weiter = true;
    if (stil === 'galaxie' && planeGalaxieJetzt(beginn, kopfS)) szeneSchmutzig = true;
    if (stil === 'galaxie' && !galaxieZustand.ruht) weiter = true;
    if (ladeHoch()) { szeneSchmutzig = true; weiter = true; }
    const flaeche = Boolean(buehneGr && buehneGr.b > 0 && buehneGr.h > 0);
    if (szeneSchmutzig && flaeche && farben) {
      szeneSchmutzig = false;
      gezeichnet = zeichneSzene(beginn, kopfS);
    }
    zeichneAchse(kopfS);
    if (gezeichnet && (lastMs > 0 || fuellLastMs > 0)) {
      // Prüflast, nur zum Messen der Regelung: `last` rechnet je Bild fest so lange wie verlangt (eine Last, gegen die
      // keine Stufe hilft), `fuelllast` so lange mal der Fläche des Ausschnitts (wie eine überforderte Füllrate: Eine
      // tiefere Stufe hilft).
      const skala = Q_STUFEN[qStufe].skala;
      const ende = performance.now() + lastMs + fuellLastMs * skala * skala;
      while (performance.now() < ende) { /* warten */ }
    }
    if (gezeichnet) {
      bilder += 1;
      letztesGlMs = beginn;
      if (vorigesGezeichnet && letztesT > 0) merke(abstaende, t - letztesT);
      // Nach einem Stilwechsel: das erste Bild (JS-Zeit) und der längste Abstand der folgenden Sekunde (Diagnose).
      if (wechselMs && beginn - wechselMs < 1000) {
        if (wechselBildMs === null) wechselBildMs = performance.now() - beginn;
        if (vorigesGezeichnet && letztesT > 0) wechselAbstandMs = Math.max(wechselAbstandMs, t - letztesT);
      }
      letztesT = t;
      merke(jsZeiten, performance.now() - beginn);
      regleQualitaet(performance.now());
    }
    // Weiter nur, wenn es etwas zu zeichnen gibt: Eine Bühne ohne Fläche wartet auf den ResizeObserver (er ruft
    // schmutzig()), Daten ohne nutzbare Grafik warten auf die Wiederherstellung (beiZurueck) — keine Runde mit Bildrate,
    // die nichts zeichnet.
    if ((szeneSchmutzig && flaeche) || ((uploads.length || wiederherstellung.length) && glBereit())) weiter = true;
  } catch (fehler) {
    // Ein Fehler hält die Schleife an; das nächste Ereignis plant wieder. Kein Bild 60-mal je Sekunde mit demselben Fehler.
    letzterFehler = kurz(String(fehler?.message ?? fehler));
    weiter = false;
  }
  vorigesGezeichnet = gezeichnet && weiter;
  bildMaxMs = Math.max(bildMaxMs, performance.now() - beginn);
  if (weiter) plane();
}

/**
 * Je Bild höchstens ein Plan-Eintrag (alle Stufen) und ein Häppchen der geglätteten Flächen — oder vier Ebenen der
 * Wiederherstellung.
 */
function ladeHoch() {
  if (!glBereit() || !speicher) return false;
  if (wiederherstellung.length) {
    for (let i = 0; i < 4 && wiederherstellung.length; i += 1) schreibe(wiederherstellung.shift());
    qRuheBis = performance.now() + 1000;
    return true;
  }
  let geschrieben = false;
  if (uploads.length) {
    for (const bereich of uploads.shift()) schreibe(bereich);
    geschrieben = true;
  }
  if (uploadsGlatt.length) {
    for (const bereich of uploadsGlatt.shift()) schreibeGlatt(bereich);
    geschrieben = true;
  }
  if (geschrieben) qRuheBis = performance.now() + 1000;
  return geschrieben;
}

function schreibe({ stufe, spalteVon, anzahl, glatt }) {
  if (!(anzahl > 0)) return;
  if (glatt) { schreibeGlatt({ stufe, spalteVon, anzahl }); return; }
  const bytes = speicher.stufe(stufe);
  zeichner.atlasSchreiben(stufe, spalteVon, anzahl, bytes.subarray(spalteVon * ZEILEN, (spalteVon + anzahl) * ZEILEN));
}

/**
 * Ein Bereich in den zweiten Atlas, Zeile für Zeile verschränkt: R aus der geglätteten Landschaft, G aus der Welle —
 * 0 („fehlt“), wo eine von beiden noch nichts hat. Das Arbeitsfeld wächst bei Bedarf und wird sonst wiederverwendet.
 */
function schreibeGlatt({ stufe, spalteVon, anzahl }) {
  const n = Math.min(anzahl, spalten[stufe] - spalteVon);
  if (!(n > 0) || (!glattSpeicher && !wellen)) return;
  const zellen = n * ZEILEN;
  if (rgFeld.length < 2 * zellen) rgFeld = new Uint8Array(2 * zellen);
  const r = glattSpeicher ? glattSpeicher.stufe(stufe).subarray(spalteVon * ZEILEN, spalteVon * ZEILEN + zellen) : null;
  const g = wellen ? wellen.stufe(stufe).subarray(spalteVon * ZEILEN, spalteVon * ZEILEN + zellen) : null;
  for (let i = 0; i < zellen; i += 1) {
    rgFeld[2 * i] = r ? r[i] : 0;
    rgFeld[2 * i + 1] = g ? g[i] : 0;
  }
  zeichner.glattSchreiben(stufe, spalteVon, n, rgFeld.subarray(0, 2 * zellen));
}

/**
 * Der Plan der schwingenden Fläche für dieses Bild (welle3d-schwingen.js): Schritte und Quellen aus dem Klang am Kopf.
 * Angeregt wird nur, solange das Deck wirklich spielt. `true`, wenn die Fläche neu gezeichnet werden muss.
 */
function planePuls(jetzt, kopfS) {
  const laeuft = Boolean(track && bericht?.laeuft && !bericht.amEnde && !bericht.wartetAufQuelle);
  const p = planeBild(schwingung, { jetztMs: jetzt, kopfS, laeuft, pegelBei: pegelAmKopf, phaseBei: pulsPhase }, pulsQuellen);
  if (p.schritte === 0 && !p.leeren) return false;
  // Weniger Bewegung: Der Anstoß der Quellen sinkt auf PULS_RUHIG — wie die Landschaft ihren Ausschlag dann abschaltet,
  // schwingt die Fläche hier nur leise (ganz still sagte sie nichts mehr über den Klang).
  if (ruhig) for (let i = 3; i < p.schritte * QUELLEN * QUELLE_WERTE; i += QUELLE_WERTE) pulsQuellen[i] *= PULS_RUHIG;
  pulsPlan = p;
  pulsSchritte += p.schritte;
  return true;
}

function pegelAmKopf(s, ziel) {
  if (!speicher || !spalten || zuLang || !(rate > 0)) return null;
  pulsGrenzen ??= bandGrenzen(hzMax);
  return pegelBei(speicher.stufe(0), spalten[0], rate, s, pulsGrenzen, bodenDb, ziel) ? ziel : null;
}

const pulsPhase = (s) => phaseVon(raster, s);

/** Der Plan der Ansicht „Schichten“ für dieses Bild: der Klang am Kopf in vier Ebenen. `true` heißt neu zeichnen. */
function planeSchichtenBild(jetzt, kopfS) {
  const laeuft = Boolean(track && bericht?.laeuft && !bericht.amEnde && !bericht.wartetAufQuelle);
  const bytes = speicher && spalten && !zuLang && rate > 0 ? speicher.stufe(0) : null;
  return schichten.plane({ jetztMs: jetzt, kopfS, laeuft, bytes, bodenDb, raster, ruhig, schleife: schleifeJetzt() });
}

/**
 * Der Plan der Klangkugel für dieses Bild (welle3d-kugel-ebenen.js): dieselbe Quelle wie der Puls. `true`, wenn neu
 * gezeichnet werden muss.
 */
function planeKugelBild(jetzt, kopfS) {
  const laeuft = Boolean(track && bericht?.laeuft && !bericht.amEnde && !bericht.wartetAufQuelle);
  const da = Boolean(speicher && spalten && !zuLang && rate > 0);
  return kugel.plane({
    bytes: da ? speicher.stufe(0) : null, C: da ? spalten[0] : 0, rate, kopfS, laeuft, jetztMs: jetzt, raster, ruhig, schleife: schleifeJetzt(),
  });
}

/** Ein Bild der Klangkugel in den Puffer der Seite (welle3d-kugel-gl.js); `true`, wenn gezeichnet. */
function zeichneKugel(pb, kopfS, jetzt) {
  letztesGitter = null;
  return kugel.zeichne(el.gl, {
    pb, winkel, blick, buehne: buehneGr, farbenGl: farben.gl, kopfS, jetztMs: jetzt, ruhig, raster, qStufe,
  });
}

/**
 * Ein Bild der Galaxie planen (welle3d-galaxie.js) — derselbe Weg wie der Puls. Der Rechner der Ebenen entsteht mit den
 * Daten des Tracks. `true`, wenn die Bühne neu gezeichnet werden muss.
 */
function planeGalaxieJetzt(jetzt, kopfS) {
  const bytes = speicher && spalten && !zuLang && rate > 0 ? speicher.stufe(0) : null;
  if (bytes && !ebenen) ebenen = new Ebenenrechner(spalten[0], rate, hzMax);
  return planeGalaxie(galaxieZustand, {
    jetztMs: jetzt, kopfS, laeuft: Boolean(track && bericht?.laeuft && !bericht.amEnde && !bericht.wartetAufQuelle),
    rechner: bytes ? ebenen : null, bytes, bodenDb, bpm: bericht?.effektiveBpm, raster, ruhig, schleife: schleifeJetzt(),
  });
}

/**
 * Die Ebenenfarben aus der Wellenpalette — neu nur, wenn Thema oder Palette neue Farben brachten. Die Grafikkarte rechnet
 * mit denen des dunklen Displays; die Legende bekommt sie im hellen Erscheinungsbild gewandelt, wie die Bühne sie zeigt.
 */
function galaxieFarbenJetzt() {
  if (!galaxieFarben || galaxieFarbenStand !== farbenStand) {
    const f = ebenenFarben(farben.gl.band);
    const css = {};
    for (const [name, wert] of Object.entries(f.css)) css[name] = farben.gl.hell ? hellHex(wert) : wert;
    galaxieFarben = { linear: f.linear, css };
    galaxieFarbenStand = farbenStand;
  }
  return galaxieFarben;
}

/** Das Bildobjekt der Galaxie für den Ausschnitt `pb` der Stufe (welle3d-galaxie-gl.js). */
function galaxieBildJetzt(k, pb) {
  letztesGitter = null;
  return galaxieBild(galaxieZustand, {
    kam: k, pufferPx: [pb.b, pb.h], dprSkala: pb.dpr, farben: galaxieFarbenJetzt().linear, grund: farben.gl.grund,
    qStufe, ruhig, raster, hell: farben.gl.hell,
  });
}

/**
 * Ein Bild der Bühne: Landschaft (wenn die Grafik steht) und die Schrift darüber. Gibt zurück, ob GL zeichnete.
 * Der Puffer hat immer die volle Größe; die Qualitätsstufe wählt nur den Ausschnitt, in den gezeichnet und aus dem
 * hochskaliert wird (welle3d-gl.js) — ein Stufenwechsel legt nichts neu an.
 */
function zeichneSzene(jetzt, kopfS) {
  const k = kameraJetzt();
  let gl = false;
  if (stil === 'schichten') {
    const q = Q_STUFEN[qStufe];
    gl = schichten.zeichne(k, puffer(buehneGr, DPR_BUEHNE), puffer(buehneGr, DPR_BUEHNE, q.skala), q, farben.gl);
  } else if (glBereit()) {
    const q = Q_STUFEN[qStufe];
    const voll = puffer(buehneGr, DPR_BUEHNE);
    if (!pufferGr || pufferGr.b !== voll.b || pufferGr.h !== voll.h) {
      zeichner.groesse(voll.b, voll.h);
      pufferGr = voll;
      qRuheBis = jetzt + 1000;
    }
    if (stil === 'kugel') gl = zeichneKugel(puffer(buehneGr, DPR_BUEHNE, q.skala), kopfS, jetzt);
    else if (stil === 'galaxie') gl = Boolean(galaxie?.zeichne(galaxieBildJetzt(k, puffer(buehneGr, DPR_BUEHNE, q.skala))));
    else {
      zeichner.zeichne(baueBild(k, puffer(buehneGr, DPR_BUEHNE, q.skala), kopfS, q));
      gl = true;
    }
  }
  zeichneSchrift(k, kopfS, gl);
  return gl;
}

/** Das Bildobjekt: der Vertrag mit dem Zeichner, je Bild aus den reinen Plänen gebaut. */
function baueBild(k, pb, kopfS, q) {
  if (stil === 'welle') return baueWellenBild(k, pb, kopfS, q);
  // Der Puls braucht vom Spektrum nur den Kopf (planePuls); Landschaft, Grate, Kopfscheibe, Raster und die
  // Pegel- und Frequenzlinien des Kastens stehen dort nicht — ihre Achsen sind nicht die der Fläche.
  const pulsStil = stil === 'puls';
  const pulsFlaeche = pulsStil
    ? {
      schritte: pulsPlan ? pulsPlan.schritte : 0, leeren: Boolean(pulsPlan?.leeren), quellen: pulsQuellen,
      bremse: pulsPlan ? pulsPlan.bremse : 1, feld: FELD, physik: PHYSIK, form: DARSTELLUNG,
    }
    : null;
  pulsPlan = null;
  const daten = Boolean(track && speicher && spalten && !zuLang && rate > 0) && !pulsStil;
  const gitter = daten ? gitterPlan({ sicht, rate, spalten, nMax: q.nMax }) : null;
  letztesGitter = gitter;
  const jetzt = gitter ? jetztPlan({ kopfS, sicht, rate, stufe: gitter.stufe, spalten }) : null;
  const grat = gitter && stil === 'linien'
    ? gratPlan({ sicht, rate, spalten0: spalten[0], pxJeSekundeVorn: pxJeSekundeVorn(k) })
    : null;
  const hz = hzMax > 20 ? hzMax : 24000;
  const dbListe = pegelStil() ? dbTicks(bodenDb, 24) : [];
  const hzListe = hzMax > 20 ? bandNamen(hzMax).grenzen : [];
  const rel = kopfS - sicht.anfangS;
  const schleife = schleifeJetzt();
  return {
    pufferPx: [pb.b, pb.h],
    dprSkala: pb.dpr,
    mvp: k.mvp,
    auge: k.auge,
    nebel: [k.nebelNah, k.nebelFern],
    kasten: KASTEN,
    licht: LICHT,
    stil: STIL_NUMMER[stil] ?? 0,
    landschaft: stil === 'landschaft' && gitter ? landschaftJetzt(kopfS, hz) : null,
    saum: q.saum,
    // Der Ausschnitt der Qualitätsstufe (1 bei Q0): Die Grate im Stil „Linien“ messen ihren Mindestabstand daran.
    stufenSkala: q.skala,
    bodenByte: bodenByte(bodenDb),
    farben: farben.gl,
    bandZeilen: bandZeilen(hz),
    gitter,
    grat,
    jetzt,
    puls: pulsFlaeche,
    // Der echte Wert auch außerhalb der Sicht: Steht der Kopf rechts von ihr (zurückgeblättert), ist die ganze
    // Sicht Vergangenheit. Kopfscheibe und Jetzt-Band blendet der Zeichner selbst aus (0 ≤ kopfRelS ≤ spanneS).
    kopfRelS: track && !pulsStil ? rel : -1e6,
    spanneS: sicht.spanneS,
    raster: raster && !pulsStil ? rasterUniforms(raster, sicht.anfangS) : RASTER_AUS,
    schleife: schleife ? [schleife.von - sicht.anfangS, schleife.bis - sicht.anfangS, 1] : [-1e6, -1e6, 0],
    kaputt: kaputtInSicht(),
    marken: markenPacken({
      deck: bericht ?? KEIN_DECK, zielS, landungS: landungJetzt(), titelMarken: bericht?.titelMarken ?? [],
      sichtAnfangS: sicht.anfangS, kopfS, farben: farben.marken,
    }),
    waende: waende(k.auge, KASTEN),
    dbY: feld(dbListe.map((d) => d.y), 8),
    dbN: pulsStil ? 0 : Math.min(dbListe.length, 8),
    hzZ: feld(hzListe.map((h) => h.z), 10),
    hzN: pulsStil ? 0 : Math.min(hzListe.length, 10),
  };
}

/**
 * Was der Stil „Landschaft“ je Bild braucht: der Ausschlag am Kopf (nur, solange das Deck läuft, der Kopf in der Sicht liegt
 * und niemand weniger Bewegung verlangt hat) und der Farbverlauf der Palette über die Tiefe (neu nur bei anderer Palette
 * oder anderer Rate).
 */
function landschaftJetzt(kopfS, hz) {
  const ausschlag = Boolean(bericht?.laeuft) && !ruhig && kopfInSicht(kopfS) && Boolean(speicher);
  if (ausschlag) {
    ausschlagAmKopf({ roh0: speicher.stufe(0), C: spalten[0], rate, kopfS, bodenByte: bodenByte(bodenDb), ziel: ausschlagFeld });
    // Kleine Ausschläge sichtbar machen, große begrenzen: Ein Kick über einem Bass, der durchläuft, ragt nur wenige dB
    // über sein Mittel, ein Einsatz aus der Stille dagegen um 60 dB.
    for (let i = 0; i < ausschlagFeld.length; i += 1) ausschlagFeld[i] = Math.tanh(AUSSCHLAG_VERSTAERKUNG * ausschlagFeld[i]);
  } else {
    ausschlagFeld.fill(0);
  }
  const schluessel = `${farbenStand},${hz}`;
  if (schluessel !== verlaufSchluessel || !verlaufFeld) {
    verlaufFeld = verlaufAusPalette(farben.gl.band, bandZeilen(hz));
    verlaufSchluessel = schluessel;
  }
  return {
    ausschlag: ausschlagFeld,
    ausschlagHub: ausschlag ? AUSSCHLAG_HUB : 0,
    ausschlagBreiteS: Math.max(AUSSCHLAG_BREITE_MIN_S, AUSSCHLAG_BREITE * sicht.spanneS),
    glutGrund: GLUT_GRUND,
    glutAusschlag: ausschlag ? GLUT_AUSSCHLAG : 0,
    verlauf: verlaufFeld,
  };
}

/**
 * Das Bildobjekt des Stils „Welle“: dasselbe Gitter (dieselbe Adressierung, gelesen aus der Wellentextur), dazu die
 * Welt, die Gestalt der Wellen, Lichter, Dunst und der Horizont. Kein Kasten, keine Grate, kein Jetzt-Band: Die
 * Gegenwart zeichnet der Wassershader selbst als Kante auf der Fläche.
 */
function baueWellenBild(k, pb, kopfS, q) {
  const daten = Boolean(track && speicher && wellen && spalten && !zuLang && rate > 0);
  const gitter = daten ? gitterPlan({ sicht, rate, spalten, nMax: q.nMax }) : null;
  letztesGitter = gitter;
  const hz = hzMax > 20 ? hzMax : 24000;
  const bz = bandZeilen(hz);
  const schleife = schleifeJetzt();
  return {
    pufferPx: [pb.b, pb.h],
    dprSkala: pb.dpr,
    mvp: k.mvp,
    auge: k.auge,
    nebel: [k.nebelNah, k.nebelFern],
    welt: WELLEN_WELT,
    welle: { ...GESTALT, horizontY: horizontNdcY(k.mvp), glanzLicht: GLANZ_LICHT, dunst: farben.gl.dunst },
    licht: LICHT_WELLE,
    stil: STIL_NUMMER.welle,
    saum: q.saum,
    bodenByte: bodenByte(bodenDb),
    farben: farben.gl,
    bandZeilen: { tiefMitte: bz.tiefMitte, mitteHoch: bz.mitteHoch, weich: farbWeichZeilen(hz) },
    gitter,
    kopfRelS: track ? kopfS - sicht.anfangS : -1e6,
    spanneS: sicht.spanneS,
    raster: raster ? rasterUniforms(raster, sicht.anfangS) : RASTER_AUS,
    schleife: schleife ? [schleife.von - sicht.anfangS, schleife.bis - sicht.anfangS, 1] : [-1e6, -1e6, 0],
    kaputt: kaputtInSicht(),
    marken: markenPacken({
      deck: bericht ?? KEIN_DECK, zielS, landungS: landungJetzt(), titelMarken: bericht?.titelMarken ?? [],
      sichtAnfangS: sicht.anfangS, kopfS, farben: farben.marken,
    }),
  };
}

/** Pixel je Sekunde an der Vorderkante in Bildmitte, aus zwei projizierten Punkten. */
function pxJeSekundeVorn(k) {
  const L = KASTEN.laenge;
  const T = KASTEN.tiefe;
  const a = projiziere(k.mvp, L / 2, 0, T, buehneGr.b, buehneGr.h);
  const b = projiziere(k.mvp, L / 2 + L / sicht.spanneS, 0, T, buehneGr.b, buehneGr.h);
  return Math.hypot(b.x - a.x, b.y - a.y);
}

/** Der erste nicht lesbare Plan-Eintrag in der Sicht, relativ zum Sichtanfang. */
function kaputtInSicht() {
  if (!plan || !stand) return [-1e6, -1e6];
  const a = sicht.anfangS;
  const e = a + sicht.spanneS;
  for (let i = 0; i < plan.eintraege.length; i += 1) {
    const x = plan.eintraege[i];
    if (stand[i] === 3 && x.bisS > a && x.vonS < e) return [x.vonS - a, x.bisS - a];
  }
  return [-1e6, -1e6];
}

function zeichneSchrift(k, kopfS, gl) {
  const pb = puffer(buehneGr, DPR_FLAECHE);
  if (!schriftGr || schriftGr.b !== pb.b || schriftGr.h !== pb.h) {
    el.schrift.width = pb.b;
    el.schrift.height = pb.h;
    schriftGr = pb;
  }
  if (stil === 'schichten') { schichten.schrift(ctxSchrift, k, buehneGr, pb.dpr, farben.flach, farben.schrift, gl && Boolean(track)); return; }
  if (stil === 'kugel') {
    kugel.schrift(ctxSchrift, { dpr: pb.dpr, buehne: buehneGr, farben: farben.flach, familie: farben.schrift, mitTrack: Boolean(track), winkel, blick, raster });
    return;
  }
  const mitInhalt = gl && Boolean(track);
  const hz = hzMax > 20 ? hzMax : 24000;
  // Die Ansichten ohne Zeitstrahl haben keine Zeit- und Frequenzachse auf der Bühne: keine Achsen, keine Fähnchen, kein
  // Kopfpfeil (Schichten und Kugel beschriften sich oben selbst).
  const pulsStil = stil === 'puls';
  const galaxieStil = stil === 'galaxie';
  const ohneZeit = OHNE_ZEITSTRAHL.has(stil);
  let etiketten = [];
  let uhr = null;
  if (mitInhalt && stil === 'welle') {
    etiketten = wellenBeschriftung({
      sicht, raster, mvp: k.mvp, breitePx: buehneGr.b, hoehePx: buehneGr.h, hzMax: hz,
      vorlauf: blickTabelle()[blick].vorlauf, abstandPx: 8,
    });
  } else if (mitInhalt && pulsStil) {
    const p = pulsBeschriftung({
      mvp: k.mvp, breitePx: buehneGr.b, hoehePx: buehneGr.h, kasten: KASTEN, ruhe: DARSTELLUNG.ruhe,
      stelle: taktUndSchlag(raster, kopfS, PHRASE_TAKTE), bassSatz: bassSatzJetzt(kopfS),
    });
    etiketten = p.etiketten;
    uhr = p.uhr;
  } else if (mitInhalt && !ohneZeit) {
    // Pegelzahlen nur, wo die Höhe misst (Fläche, Linien), und nicht frontal im Anflug.
    etiketten = beschriftung({
      sicht, raster, mvp: k.mvp, breitePx: buehneGr.b, hoehePx: buehneGr.h, hzMax: hz,
      bodenDb, kasten: KASTEN, auge: k.auge, abstandPx: 8, pegel: pegelStil() && blick !== 'anflug',
    });
  }
  zeichneOverlay(ctxSchrift, {
    etiketten,
    fahnen: mitInhalt && !ohneZeit ? fahnen(k, kopfS) : [],
    pfeil: mitInhalt && !ohneZeit ? kopfPfeil(kopfS) : null,
    meldung: !mitInhalt ? null : pulsStil ? pulsMeldung(kopfS) : galaxieStil ? galaxieMeldung() : ladeMeldung(),
    uhr,
  }, farben.flach, farben.schrift, pb.dpr);
  if (galaxieStil && mitInhalt) {
    const legende = galaxieLegende(galaxieZustand, { css: galaxieFarbenJetzt().css, mitTrack: Boolean(track) });
    zeichneLegende(ctxSchrift, legende, farben.flach, farben.schrift, pb.dpr);
  }
}

/** „lädt …“ über der Galaxie, solange am Kopf kein Spektrum liegt: Ohne es gibt es keine Ebene. */
function galaxieMeldung() {
  return plan && speicher && !galaxieZustand.daten ? 'lädt …' : null;
}

/** Fläche und Linien messen (Höhe = dB); Landschaft, Welle und Puls gestalten — dort steht kein Pegel. */
const pegelStil = () => stil === 'flaeche' || stil === 'linien';

/** Die Stelle des Kopfes für die Kopfleiste: „T 7.3“ (Takt.Schlag) mit Raster, sonst leer. */
function stelleKopf(kopfS) {
  if (!track || !raster) return '';
  return taktUndSchlag(raster, kopfS, PHRASE_TAKTE)?.text ?? '';
}

/** Der Satz zum Bass am Kopf („Bass zurück in 6 Takten · T 105“) oder ''. */
function bassSatzJetzt(kopfS) {
  const verlauf = bassJetzt();
  return verlauf && raster ? bassSatz(verlauf, taktVon(raster, kopfS)) : '';
}

/** „lädt …“ über dem Puls, solange am Kopf kein Spektrum liegt: Ohne es stößt nichts die Fläche an. */
function pulsMeldung(kopfS) {
  if (!plan || !speicher) return null;
  return pegelAmKopf(kopfS, pulsProbe) ? null : 'lädt …';
}

/** Fähnchen an der vorderen Bodenkante: Hotcues, Cue, Loop, die nächsten Titelmarken, das Ziel. */
function fahnen(k, kopfS) {
  if (!bericht) return [];
  const aus = [];
  const f = farben.flach;
  const setze = (s, inhalt, farbe, schriftfarbe) => {
    const rel = s - sicht.anfangS;
    if (!(rel >= 0 && rel <= sicht.spanneS)) return;
    // Im Kasten an der vorderen Bodenkante, im Stil „Welle“ an der linken Kante des Wassers.
    const w = stil === 'welle' ? fahnenPunkt(rel, sicht.spanneS) : [(rel / sicht.spanneS) * KASTEN.laenge, 0, KASTEN.tiefe];
    const p = projiziere(k.mvp, w[0], w[1], w[2], buehneGr.b, buehneGr.h);
    if (p.sichtbar) aus.push({ x: p.x, y: p.y, text: inhalt, farbe, schriftfarbe });
  };
  (Array.isArray(bericht.hotcues) ? bericht.hotcues : []).forEach((s, i) => {
    if (Number.isFinite(s)) setze(s, String(i + 1), HOTCUE_FARBEN[i], HOTCUE_SCHRIFT[i]);
  });
  if (Number.isFinite(bericht.cueS)) setze(bericht.cueS, 'C', f.schrift, f.display);
  const schleife = schleifeJetzt();
  if (schleife) setze(schleife.von, loopText(), f.kopf, f.display);
  for (const m of naechsteTitelmarken(kopfS)) setze(m.s, String(m.name ?? ''), f.gedaempft, f.display);
  // Wo in der Sicht der Bass geht oder wiederkommt: ein Fähnchen in der Bassfarbe am Taktanfang.
  const verlauf = bassJetzt();
  if (verlauf && raster) {
    const taktS = raster.beatsPerBar * raster.intervalS;
    for (const w of verlauf.wechsel) {
      setze(raster.ersterTaktS + w.takt * taktS, w.art === 'ein' ? 'Bass ein' : 'Bass weg', f.band[0], null);
    }
  }
  if (zielS !== null) setze(zielS, zielText(), f.ziel, f.display);
  return aus;
}

function naechsteTitelmarken(kopfS) {
  const a = sicht.anfangS;
  const e = a + sicht.spanneS;
  return (Array.isArray(bericht?.titelMarken) ? bericht.titelMarken : [])
    .filter((m) => Number.isFinite(m?.s) && m.s >= a && m.s <= e)
    .sort((x, y) => Math.abs(x.s - kopfS) - Math.abs(y.s - kopfS))
    .slice(0, TITELMARKEN_MAX);
}

function kopfPfeil(kopfS) {
  if (kopfInSicht(kopfS)) return null;
  const satz = `Kopf ${stelleText(kopfS)}`;
  return kopfS < sicht.anfangS ? { seite: 'links', text: `◂ ${satz}` } : { seite: 'rechts', text: `${satz} ▸` };
}

/** „lädt …“ über der Landschaft, wenn in der Sicht mehr als ein Zehntel fehlt. */
function ladeMeldung() {
  if (!plan || !stand) return null;
  const a = sicht.anfangS;
  const e = a + sicht.spanneS;
  let fehlt = 0;
  for (let i = 0; i < plan.eintraege.length; i += 1) {
    if (stand[i] === 2 || stand[i] === 3) continue;
    const x = plan.eintraege[i];
    const von = Math.max(a, x.vonS);
    const bis = Math.min(e, x.bisS);
    if (bis > von) fehlt += bis - von;
  }
  return fehlt > 0.1 * sicht.spanneS ? 'lädt …' : null;
}

/** Die Zeitachse — nur, wenn sich ein Gerätepixel ändert. */
function zeichneAchse(kopfS) {
  if (!achseGr || achseGr.b <= 0 || achseGr.h <= 0 || !farben) return;
  const pb = puffer(achseGr, DPR_FLAECHE);
  const breite = Math.max(1, Math.round(achseGr.b));
  if (welle) {
    // Die Strukturkarte: je Pixel das Mittel der drei Bänder mit dem Kontrast des Tracks, drei Silhouetten in
    // den Palettenfarben — einmal je Track, Breite und Palette, nie je Bild.
    const schluessel = `${breite},${pb.dpr},${paletteStand},${farbenStand},${generation}`;
    if (schluessel !== uebersichtSchluessel) {
      if (!verdichtet || verdichtetBreite !== breite) {
        verdichtet = verdichteMittel(welle.werte, welle.buckets, breite);
        verdichtetBreite = breite;
        strukturHoehenFeld = strukturHoehen(verdichtet);
      }
      uebersicht = rendereUebersicht(strukturHoehenFeld, breite, UEBERSICHT_PX, farben.flach.band, pb.dpr, uebersicht);
      uebersichtSchluessel = schluessel;
      uebersichtStand += 1;
    }
  }
  const p = achsPlan(kopfS, breite, achseGr.h);
  const r = (x) => (Number.isFinite(x) ? Math.round(x * pb.dpr) : '-');
  const schluessel = [
    pb.b, pb.h, farbenStand, uebersichtStand, track ? generation : '-', r(p.kopfPx),
    r(p.klammer?.vonPx), r(p.klammer?.bisPx), r(p.zielPx), r(p.landungPx), r(p.cuePx),
    p.loop ? `${r(p.loop.vonPx)}:${r(p.loop.bisPx)}` : '-', p.marken.map((m) => `${r(m.px)}${m.text}`).join('.'),
    stand ? stand.join('') : '', linealMerk.schluessel, r(p.rasterGewissBisPx),
  ].join('|');
  if (schluessel === achseSchluessel) return;
  if (!achsPufferGr || achsPufferGr.b !== pb.b || achsPufferGr.h !== pb.h) {
    el.achse.width = pb.b;
    el.achse.height = pb.h;
    achsPufferGr = pb;
  }
  zeichneZeitachse(ctxAchse, p, farben.flach, farben.schrift, pb.dpr);
  achseSchluessel = schluessel;
}

function achsPlan(kopfS, breite, hoehe) {
  const da = Boolean(track) && dauerS > 0;
  const px = (s) => (da && Number.isFinite(s) ? sAnPx(s, dauerS, breite) : null);
  const marken = [];
  if (da && bericht) {
    (Array.isArray(bericht.hotcues) ? bericht.hotcues : []).forEach((s, i) => {
      if (Number.isFinite(s)) marken.push({ px: px(s), farbe: HOTCUE_FARBEN[i], text: String(i + 1) });
    });
    for (const m of Array.isArray(bericht.titelMarken) ? bericht.titelMarken : []) {
      if (Number.isFinite(m?.s)) marken.push({ px: px(m.s), farbe: farben.flach.gedaempft, text: '' });
    }
  }
  const linealSchluessel = da ? `${dauerS},${breite},${raster ? `${raster.intervalS},${raster.ersterTaktS},${raster.beatsPerBar}` : '-'}` : '';
  if (linealSchluessel !== linealMerk.schluessel) {
    linealMerk = { schluessel: linealSchluessel, ticks: da ? linealTicks(dauerS, breite, raster) : [] };
  }
  const schleife = da ? schleifeJetzt() : null;
  return {
    uebersicht: da ? uebersicht : null,
    breitePx: breite,
    hoehePx: hoehe,
    kopfPx: da ? px(kopfS) : null,
    klammer: da ? klammer(sicht, dauerS, breite) : null,
    marken,
    cuePx: da ? px(bericht?.cueS) : null,
    zielPx: zielS === null ? null : px(zielS),
    landungPx: px(landungJetzt()),
    loop: schleife ? { vonPx: px(schleife.von), bisPx: px(schleife.bis) } : null,
    lineal: linealMerk.ticks,
    ladestreifen: da && plan && stand ? ladestreifen(plan, stand, dauerS, breite, rate) : [],
    rasterGewissBisPx: raster && Number.isFinite(raster.gewissBisS) ? px(raster.gewissBisS) : null,
    // Ein Satz in der Übersicht, wenn sie fehlt.
    hinweis: da && welleFehlt ? 'Übersicht fehlt' : null,
  };
}

// ── Qualität ───────────────────────────────────────────────────────────────────────────────────

/**
 * Nach jedem gezeichneten Bild ein Schritt des Reglers (welle3d-qualitaet.js): bezogen auf den Bildtakt, abwärts nur
 * bei anhaltender Überlast und nur, wenn es hilft, aufwärts nach ruhiger Zeit. Ein Wechsel ändert nur den Ausschnitt.
 */
function regleQualitaet(jetzt) {
  if (software) return;
  // Der Teiler des Gleichtakts und der Vsync: Beim Teiler 2 ist ein Bild je zwei Vsyncs keine Überlast. Beim Teiler 1
  // gilt der Vsync nicht (welle3d-qualitaet.js) und wird darum gar nicht erst gerechnet.
  const { regler, wechsel } = regle(qRegler, {
    jetzt, abstaende, verborgen: document.hidden, ruhe: jetzt < qRuheBis,
    teiler, vsyncMs: teiler > 1 ? bildtakt(rafAbstaende) : Number.NaN,
  });
  qRegler = regler;
  if (!wechsel) return;
  qStufe = regler.stufe;
  abstaende.length = 0;
  jsZeiten.length = 0;
  szeneSchmutzig = true;
}

// ── Gesten

function fokusAuf(ziel) {
  setTimeout(() => ziel.focus({ preventScroll: true }), 0);
}

function ruesteBuehne() {
  const b = el.buehne;
  b.draggable = false;
  b.addEventListener('dragstart', (e) => e.preventDefault());
  b.addEventListener('contextmenu', (e) => e.preventDefault());
  // Ziehen dreht und neigt; ein Pfeil auf der fokussierten Bühne ist derselbe Weg (ziehe(): 16 Schritte,
  // mit Umschalt 4). Umschalt als Feinzug gilt nur für den Zeiger — die Tastatur ist schon fein.
  ziehe(b, {
    schwelle: 3,
    lies: () => {
      buehneZug = true;
      window.getSelection()?.removeAllRanges();
      return { azimutGrad: winkel.azimutGrad, neigungGrad: winkel.neigungGrad };
    },
    bewege: (z, dx, dy, e) => {
      const fein = e?.pointerType !== undefined && e.shiftKey ? 0.25 : 1;
      const klemmeBlick = stil === 'galaxie' ? klemmeGalaxieKamera : klemmeKamera;
      return klemmeBlick({ azimutGrad: z.azimutGrad - dx * 0.3 * fein, neigungGrad: z.neigungGrad + dy * 0.25 * fein });
    },
    vorschau: (z, laeuft, info) => {
      winkel = { azimutGrad: z.azimutGrad, neigungGrad: z.neigungGrad };
      if (!laeuft) {
        buehneZug = false;
        if (info?.abgebrochen) fokusAuf(b);
      }
      schmutzig();
    },
    ablegen: (z, info) => {
      buehneZug = false;
      buehneZugBewegt = Boolean(info?.bewegt);
      if (info?.bewegt) { winkel = { azimutGrad: z.azimutGrad, neigungGrad: z.neigungGrad }; schmutzig(); }
      fokusAuf(b);
    },
  });
  // Doppelklick = Vorgabe (Projektregel); die zwei Klicks davor tun nichts. Ein Zug, dessen Druck als
  // zweiter Klick zählt, ist kein Doppelklick.
  b.addEventListener('dblclick', () => { if (!buehneZugBewegt) setzeBlick('schraeg'); });
  b.addEventListener('wheel', radBuehne, { passive: false });
}

function radBuehne(e) {
  // Alles unter der Bühne gehört ihr; ohne Abfangen zoomte Strg + Rad die ganze Seite.
  e.preventDefault();
  if (!track || !(dauerS > 0)) return;
  // Die Rad-Regel der Ansichten ohne Zeitstrahl: Ihre Bühne hat keine Zeit, also blättert das Rad dort nicht (es schaltete
  // sonst still das Mitlaufen aus), und Strg + Rad verstellt keine Spanne — beides sagt den Grund wie die Knöpfe.
  // Blättern bleibt auf der Zeitachse (radAchse).
  if (spanneGrund()) { hinweis(spanneGrund()); return; }
  if (e.ctrlKey) {
    // zoomeSpanne nimmt einen Zoomfaktor wie zoomFaktorAusRad (größer 1 hinein, die Spanne wird enger).
    const ankerS = mitlaufen ? kopfGehoert() : sicht.anfangS + sicht.spanneS / 2;
    sicht = zoomeSpanne(sicht, zoomFaktorAusRad(e.deltaY, e.deltaMode), ankerS, grenzen, dauerS);
    spanneVonHand = true;
  } else {
    sicht = blaettern(sicht, radAlsSekunden(e.deltaY, e.deltaX, e.deltaMode, sicht.spanneS), dauerS);
    mitlaufen = false;
  }
  schmutzig();
}

function ruesteZeitachse() {
  const a = el.achse;
  const z = el.zeitachse;
  a.draggable = false;
  a.addEventListener('dragstart', (e) => e.preventDefault());
  z.addEventListener('contextmenu', (e) => e.preventDefault());
  // Die Druckstelle vor ziehe(): `lies()` bekommt kein Ereignis. Der einzige Layoutzugriff der Seite.
  a.addEventListener('pointerdown', (e) => {
    if (e.button !== 0) return;
    const rechteck = a.getBoundingClientRect();
    druck = { px: e.clientX - rechteck.left, alt: e.altKey, breite: rechteck.width };
  });
  ziehe(a, {
    schwelle: 4,
    lies: () => {
      if (!druck || !track || !(dauerS > 0) || !(druck.breite > 0)) return null;
      window.getSelection()?.removeAllRanges();
      achseZug = true;
      return {
        art: treffer(druck.px, sicht, dauerS, druck.breite), startPx: druck.px, sicht0: { ...sicht },
        ziel0: zielS, zielGeneration0: zielGeneration, mitlaufen0: mitlaufen, alt: druck.alt, breite: druck.breite,
        ergebnis: null,
      };
    },
    bewege: (s, dx, _dy, e) => {
      const alt = Boolean(e?.altKey);
      return { ...s, alt, ergebnis: achsZug(s, dx, { dauerS, breitePx: s.breite, grenzen, raster, alt }) };
    },
    vorschau: (s, laeuft, info) => {
      if (info?.abgebrochen) {
        // Escape, pointercancel, Capture weg, blur, pagehide: alles wie vor dem Zug.
        sicht = s.sicht0;
        zielS = s.ziel0;
        zielGeneration = s.zielGeneration0;
        mitlaufen = s.mitlaufen0;
      } else if (s.ergebnis) {
        sicht = s.ergebnis.sicht;
        if (s.art === 'aussen' && Number.isFinite(s.ergebnis.zielS)) {
          zielS = s.ergebnis.zielS;
          zielGeneration = generation;
          entschaerfe();
        }
        mitlaufen = false;
      }
      if (!laeuft) {
        achseZug = false;
        if (info?.abgebrochen) { druck = null; fokusAuf(z); }
      }
      schmutzig();
    },
    ablegen: (s, info) => {
      achseZug = false;
      achseZugBewegt = Boolean(info?.bewegt);
      // Ein Druck unter 4 px ist ein Klick: Ziel wählen, gerastet auf den nächsten Taktanfang, Alt frei; liegt es
      // außerhalb der Sicht, holt sie es heran (bei 25 %). Für achsZug ist ein Klick ein Zug „außen“ ohne Weg —
      // dieselbe Regel wie beim Ziehen des Ziels.
      if (!info?.bewegt) {
        // Gegen die Sicht von jetzt.
        const r = achsZug({ ...s, art: 'aussen', sicht0: { ...sicht } }, 0, { dauerS, breitePx: s.breite, grenzen, raster, alt: s.alt });
        if (Number.isFinite(r.zielS)) {
          zielS = r.zielS;
          zielGeneration = generation;
          entschaerfe();
          if (r.sicht.anfangS !== sicht.anfangS || r.sicht.spanneS !== sicht.spanneS) { sicht = r.sicht; mitlaufen = false; }
          schmutzig();
        }
      }
      druck = null;
      fokusAuf(z);
    },
  });
  z.addEventListener('dblclick', () => {
    if (achseZugBewegt || !track) return;
    zielWeg();
    mitlaufen = true;
    schmutzig();
  });
  z.addEventListener('wheel', radAchse, { passive: false });
}

function radAchse(e) {
  e.preventDefault();
  if (!track || !(dauerS > 0) || !achseGr) return;
  if (e.ctrlKey && spanneGrund()) { hinweis(spanneGrund()); return; }
  if (e.ctrlKey) {
    const ankerS = klemme(pxAnS(e.offsetX, dauerS, achseGr.b), 0, dauerS);
    sicht = zoomeSpanne(sicht, zoomFaktorAusRad(e.deltaY, e.deltaMode), ankerS, grenzen, dauerS);
    spanneVonHand = true;
  } else {
    sicht = blaettern(sicht, radAlsSekunden(e.deltaY, e.deltaX, e.deltaMode, sicht.spanneS), dauerS);
  }
  mitlaufen = false;
  schmutzig();
}

// ── Kopfleiste ─────────────────────────────────────────────────────────────────────────────────

function ruesteKnoepfe() {
  el.stilFlaeche.addEventListener('click', () => setzeStil('flaeche'));
  el.stilLinien.addEventListener('click', () => setzeStil('linien'));
  el.stilLandschaft.addEventListener('click', () => setzeStil('landschaft'));
  el.stilWelle.addEventListener('click', () => setzeStil('welle'));
  el.stilPuls.addEventListener('click', () => setzeStil('puls'));
  el.stilSchichten.addEventListener('click', () => setzeStil('schichten'));
  el.stilKugel.addEventListener('click', () => setzeStil('kugel'));
  el.stilGalaxie.addEventListener('click', () => setzeStil('galaxie'));
  el.blickSchraeg.addEventListener('click', () => setzeBlick('schraeg'));
  el.blickFlach.addEventListener('click', () => setzeBlick('flach'));
  el.blickAnflug.addEventListener('click', () => setzeBlick('anflug'));
  el.spanneWeniger.addEventListener('click', () => spanneStufe(2));
  el.spanneMehr.addEventListener('click', () => spanneStufe(0.5));
  el.boden.addEventListener('change', () => setzeBoden(Number(el.boden.value)));
  el.mitlaufen.addEventListener('click', () => setzeMitlaufen(!mitlaufen));
  el.springen.addEventListener('click', () => springen());
}

function setzeStil(neu) {
  // Zwischen Kasten, Wasser, Regal („Schichten“), Kugel und Galaxie liegt die Welt anders: Der gewählte Blick gilt dort
  // mit seinen eigenen Winkeln — jede Welt hat ihre eigene Blicktabelle.
  const andereWelt = blickTabelle(neu) !== blickTabelle(stil);
  const alteVorgabe = vorgabeSpanne();
  // Wer zum Puls wechselt, sieht die Fläche ruhig beginnen: Das Feld wird beim ersten Bild geleert.
  if (neu === 'puls' && stil !== 'puls') schwingung = neueSchwingung();
  // Die Galaxie beginnt mit dem Klang, der jetzt am Kopf liegt (der erste Wert gilt sofort).
  if (neu === 'galaxie' && stil !== 'galaxie') galaxieZustand = neueGalaxie();
  if (neu !== stil) { wechselMs = performance.now(); wechselBildMs = null; wechselAbstandMs = 0; }
  stil = neu;
  // Sofort, nicht erst im Takt: welle3d.css zeigt danach den Canvas des Stils („Schichten“ hat einen eigenen).
  diag('data-stil', stil);
  if (andereWelt) {
    const b = blickTabelle()[blick];
    winkel = { azimutGrad: b.azimutGrad, neigungGrad: b.neigungGrad };
  }
  // Eine Spanne, die niemand verstellt hat, folgt der Vorgabe des Stils; eine von Hand gestellte bleibt.
  if (track && !spanneVonHand && vorgabeSpanne() !== alteVorgabe) {
    sicht = klemmeSicht({ anfangS: sicht.anfangS, spanneS: vorgabeSpanne() }, dauerS);
  }
  zeigeKnoepfe();
  schmutzig();
}

function setzeBlick(neu) {
  blick = neu;
  const b = blickTabelle()[neu];
  winkel = { azimutGrad: b.azimutGrad, neigungGrad: b.neigungGrad };
  zeigeKnoepfe();
  schmutzig();
}

function setzeMitlaufen(an) {
  mitlaufen = an;
  zeigeKnoepfe();
  schmutzig();
}

/** Die Spanne um den Zoomfaktor `faktor` (2 enger, 0,5 weiter — wie zoomeSpanne), geklemmt; Anker ist der Kopf, sonst die Sichtmitte. */
function spanneStufe(faktor) {
  // Ohne Zeitstrahl gilt keine Spanne: Knopf und Taste sagen den Grund in der Satzzeile, statt nichts zu tun.
  const grund = spanneGrund();
  if (grund) { hinweis(grund); return; }
  if (!track || !(dauerS > 0)) return;
  const ankerS = mitlaufen ? kopfGehoert() : sicht.anfangS + sicht.spanneS / 2;
  sicht = zoomeSpanne(sicht, faktor, ankerS, grenzen, dauerS);
  spanneVonHand = true;
  schmutzig();
}

function setzeBoden(db) {
  // Wo der Boden nicht gilt, springt die Auswahl zurück, und die Satzzeile sagt den Grund.
  const grund = bodenGrund();
  if (grund) { el.boden.value = String(bodenDb); hinweis(grund); return; }
  if (!Number.isFinite(db)) return;
  const geklemmt = klemme(db, BODEN_STUFEN[0], BODEN_STUFEN[BODEN_STUFEN.length - 1]);
  bodenDb = BODEN_STUFEN.reduce((best, x) => (Math.abs(x - geklemmt) < Math.abs(best - geklemmt) ? x : best), BODEN_STUFEN[0]);
  if (el.boden.value !== String(bodenDb)) el.boden.value = String(bodenDb);
  schmutzig();
}

function zeigeKnoepfe() {
  attr(el.stilFlaeche, 'aria-pressed', String(stil === 'flaeche'));
  attr(el.stilLinien, 'aria-pressed', String(stil === 'linien'));
  attr(el.stilLandschaft, 'aria-pressed', String(stil === 'landschaft'));
  attr(el.stilWelle, 'aria-pressed', String(stil === 'welle'));
  attr(el.stilPuls, 'aria-pressed', String(stil === 'puls'));
  attr(el.stilSchichten, 'aria-pressed', String(stil === 'schichten'));
  attr(el.stilKugel, 'aria-pressed', String(stil === 'kugel'));
  attr(el.stilGalaxie, 'aria-pressed', String(stil === 'galaxie'));
  // Die eine Sperre: In den Ansichten ohne Zeitstrahl gilt keine Zeitspanne, in der Kugel auch kein Boden. Die Knöpfe
  // sind dort gesperrt, statt nichts zu bewirken; warum, sagt ihre Beschreibung und beim Versuch die Satzzeile
  // (spanneGrund, bodenGrund).
  const grundSpanne = spanneGrund();
  for (const knopf of [el.spanneWeniger, el.spanneMehr]) {
    attr(knopf, 'aria-disabled', grundSpanne || !track ? 'true' : null);
    attr(knopf, 'aria-description', grundSpanne || null);
  }
  const grundBoden = bodenGrund();
  attr(el.boden, 'aria-disabled', grundBoden ? 'true' : null);
  attr(el.boden, 'aria-description', grundBoden || null);
  // Die Hilfe der Bühne (aria-describedby) sagt, was Rad und Strg + Rad im gewählten Stil tun.
  text(el.hilfe, grundSpanne ? HILFE_AM_KOPF : HILFE_ZEITSTRAHL);
  attr(el.blickSchraeg, 'aria-pressed', String(blick === 'schraeg'));
  attr(el.blickFlach, 'aria-pressed', String(blick === 'flach'));
  attr(el.blickAnflug, 'aria-pressed', String(blick === 'anflug'));
  attr(el.mitlaufen, 'aria-pressed', String(mitlaufen));
}

// ── Tastatur: Eine Tabelle

/** Welche Zusatztasten eine Zeile zulässt. AltGr meldet Strg und Alt zugleich ([ und ] auf deutscher Tastatur). */
const ZUSATZ = Object.freeze({
  schritt: (e) => !e.altKey && !e.metaKey,
  ohne: (e) => !e.ctrlKey && !e.altKey && !e.metaKey,
  altgr: (e) => !e.metaKey && e.ctrlKey === e.altKey,
  immer: () => true,
});

/**
 * Taste → je Ort (Bühne, Zeitachse, überall) eine Tat. Die Pfeile der fokussierten Bühne stehen nicht hier:
 * Sie gehören dem Tastaturweg von ziehe() und kommen am Dokument nicht an.
 */
const TASTEN = Object.freeze({
  ArrowLeft: { zusatz: 'schritt', zeitachse: (e) => zielSchritt('ArrowLeft', e) },
  ArrowRight: { zusatz: 'schritt', zeitachse: (e) => zielSchritt('ArrowRight', e) },
  PageUp: { zusatz: 'schritt', zeitachse: (e) => zielSchritt('PageUp', e) },
  PageDown: { zusatz: 'schritt', zeitachse: (e) => zielSchritt('PageDown', e) },
  Home: { zusatz: 'ohne', buehne: () => setzeBlick('schraeg'), zeitachse: () => zielAnRand(false) },
  End: { zusatz: 'ohne', buehne: () => setzeBlick('schraeg'), zeitachse: () => zielAnRand(true) },
  1: { zusatz: 'ohne', ueberall: () => setzeBlick('schraeg') },
  2: { zusatz: 'ohne', ueberall: () => setzeBlick('flach') },
  3: { zusatz: 'ohne', ueberall: () => setzeBlick('anflug') },
  '+': { zusatz: 'ohne', ueberall: () => spanneStufe(0.5) },
  '-': { zusatz: 'ohne', ueberall: () => spanneStufe(2) },
  f: { zusatz: 'ohne', ueberall: () => setzeMitlaufen(!mitlaufen) },
  '[': { zusatz: 'altgr', ueberall: () => setzeBoden(bodenDb - 12) },
  ']': { zusatz: 'altgr', ueberall: () => setzeBoden(bodenDb + 12) },
  Enter: { zusatz: 'ohne', buehne: (e) => springen(e), zeitachse: (e) => springen(e) },
  Escape: { zusatz: 'immer', ueberall: () => escapeStufe() },
});

function ruesteTasten() {
  document.addEventListener('keydown', (e) => {
    if (e.defaultPrevented || e.isComposing) return;
    const ziel = e.target;
    if (ziel instanceof Element && ziel.closest('input, textarea, select, [contenteditable]')) return;
    // Ein gehaltenes Enter ist kein zweiter Druck: Seine Wiederholungen schärfen nicht und springen nicht.
    // preventDefault auch am Knopf — dort löste sonst jede Wiederholung einen Klick aus (gemessen in Chrome 156: 1
    // Druck und 3 Wiederholungen sind 4 Klicks, mit preventDefault 1). Numpad-Enter heißt ebenfalls „Enter“.
    if (e.repeat && e.key === 'Enter') { e.preventDefault(); return; }
    // Ein Knopf behält seine eigenen Tasten: Enter und Leertaste drücken ihn.
    if (ziel instanceof HTMLButtonElement && (e.key === 'Enter' || e.key === ' ')) return;
    const eintrag = TASTEN[e.key.length === 1 ? e.key.toLowerCase() : e.key];
    if (!eintrag || !ZUSATZ[eintrag.zusatz](e)) return;
    const ort = ziel instanceof Node && el.buehne.contains(ziel) ? 'buehne'
      : ziel instanceof Node && el.zeitachse.contains(ziel) ? 'zeitachse' : 'sonst';
    const tat = eintrag[ort] ?? eintrag.ueberall;
    if (!tat) return;
    e.preventDefault();
    tat(e);
  });
}

/** Pfeile und Bild-Tasten in der Zeitachse rücken das Ziel; der erste Pfeil ohne Ziel geht vom Takt am Kopf aus. */
function zielSchritt(taste, e) {
  if (!track || !(dauerS > 0)) return;
  const schritt = tastenSchritt(taste, { shift: e.shiftKey, strg: e.ctrlKey }, raster);
  if (!Number.isFinite(schritt)) return;
  setzeZiel((zielS ?? taktAnfangAmKopf()) + schritt);
}

function zielAnRand(ende) {
  if (!track || !(dauerS > 0)) return;
  if (!ende) { setzeZiel(0); return; }
  if (!raster) { setzeZiel(Math.max(0, dauerS - 1)); return; }
  setzeZiel(letzterTaktanfang() ?? Math.max(0, dauerS - 1));
}

/** Der letzte Taktanfang vor dem Trackende (mit Raster), sonst null. */
function letzterTaktanfang() {
  if (!raster || !(dauerS > 0)) return null;
  const taktS = raster.beatsPerBar * raster.intervalS;
  if (!(taktS > 0) || raster.ersterTaktS >= dauerS) return null;
  const letzter = raster.ersterTaktS + Math.floor((dauerS - raster.ersterTaktS) / taktS) * taktS;
  return letzter >= dauerS ? letzter - taktS : letzter;
}

/** Escape, eine Wirkung je Druck: (Zug abbrechen macht ziehe()) → entschärfen → Ziel weg → Mitlaufen an. */
function escapeStufe() {
  if (scharf) entschaerfe();
  else if (zielS !== null) zielWeg();
  else if (!mitlaufen) mitlaufen = true;
  else return;
  zeigeKnoepfe();
  schmutzig();
}

// ── Prüfereignis und Seite ─────────────────────────────────────────────────────────────────────

/** `welle3d-pruefen`: synchron beantwortet, ohne globale Variable. */
function ruestePruefung() {
  document.addEventListener('welle3d-pruefen', (e) => {
    const d = e.detail && typeof e.detail === 'object' ? e.detail : {};
    if (d.luecken) diag('data-luecken', speicher ? String(speicher.luecken()) : '');
    if (Array.isArray(d.spitzen)) diag('data-spitzen-hz', d.spitzen.map(spitzeText).join(','));
    if (Array.isArray(d.pixel)) diag('data-pixel', lesePixelJetzt(d.pixel));
    // In „Schichten“ gilt der Prüfweg für deren eigenen Kontext.
    const kontextZiel = stil === 'schichten' ? schichten : zeichner;
    if (d.kontext === 'verlieren') kontextZiel?.verliere();
    else if (d.kontext === 'wiederherstellen') kontextZiel?.stelleHer();
    if (typeof d.last === 'number' && Number.isFinite(d.last)) { lastMs = klemme(d.last, 0, 200); schmutzig(); }
    if (typeof d.fuelllast === 'number' && Number.isFinite(d.fuelllast)) { fuellLastMs = klemme(d.fuelllast, 0, 200); schmutzig(); }
    if (d.rafProtokoll === 'start') starteRafProtokoll();
    else if (d.rafProtokoll === 'stop') stoppeRafProtokoll();
  });
}

function spitzeText(bereich) {
  if (!speicher || !Array.isArray(bereich)) return '';
  const r = speicher.spitzeHz(Number(bereich[0]), Number(bereich[1]), hzMax);
  if (r === 'still') return 'still';
  return Number.isFinite(r) ? String(Math.round(r)) : '';
}

/**
 * Zeichnet sofort ein Bild und liest im selben Task (der Rückpuffer bleibt sonst nicht stehen). Gelesen wird der Puffer
 * der Seite in voller Größe — dorthin hat der Zeichner den Ausschnitt der Stufe skaliert.
 */
function lesePixelJetzt(punkte) {
  if (!zeichner || !buehneGr || !farben) return '';
  try {
    const q = Q_STUFEN[qStufe];
    const voll = puffer(buehneGr, DPR_BUEHNE);
    if (glBereit()) {
      if (!pufferGr || pufferGr.b !== voll.b || pufferGr.h !== voll.h) { zeichner.groesse(voll.b, voll.h); pufferGr = voll; }
      while (ladeHoch()) { /* ausstehende Daten zuerst, damit das Bild trifft, was schon da ist */ }
      if (stil === 'kugel') zeichneKugel(puffer(buehneGr, DPR_BUEHNE, q.skala), kopfGehoert(), performance.now());
      else if (stil === 'galaxie') galaxie?.zeichne(galaxieBildJetzt(kameraJetzt(), puffer(buehneGr, DPR_BUEHNE, q.skala)));
      else zeichner.zeichne(baueBild(kameraJetzt(), puffer(buehneGr, DPR_BUEHNE, q.skala), kopfGehoert(), q));
    }
    const geraet = punkte.map((p) => [Math.round(Number(p?.[0]) * voll.dpr), Math.round(Number(p?.[1]) * voll.dpr)]);
    const werte = zeichner.lesePixel(geraet) ?? [];
    return werte.map((f) => (Array.isArray(f) ? f.join(',') : '')).join(';');
  } catch (fehler) {
    letzterFehler = kurz(String(fehler?.message ?? fehler));
    return '';
  }
}

/** Eine eigene rAF-Schleife, die nur Abstände misst — unabhängig vom Zeichnen. */
function starteRafProtokoll() {
  if (rafProt) cancelAnimationFrame(rafProt.id);
  rafProt = { letzt: 0, max: 0, id: 0 };
  const schritt = (t) => {
    if (!rafProt) return;
    if (rafProt.letzt) rafProt.max = Math.max(rafProt.max, t - rafProt.letzt);
    rafProt.letzt = t;
    rafProt.id = requestAnimationFrame(schritt);
  };
  rafProt.id = requestAnimationFrame(schritt);
}

function stoppeRafProtokoll() {
  if (!rafProt) return;
  cancelAnimationFrame(rafProt.id);
  diag('data-raf-max-ms', (Math.round(rafProt.max * 10) / 10).toString());
  rafProt = null;
}

function ruesteSeite() {
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'hidden') { lasseAktivLos(); return; }
    abrufer?.anstossen();
    schmutzig();
  });
  window.addEventListener('pagehide', () => { lasseAktivLos(); stoppeAbruf(); welleAbbruch?.abort(); });
  window.addEventListener('pageshow', (e) => { if (e.persisted) { starteAbruf(); schmutzig(); } });
  // Gehört wird vor allen anderen und passiv — abgefangen und verhindert wird nichts.
  const bedient = (e) => {
    if (e.type === 'pointermove' && !e.buttons) return;
    const jetzt = performance.now();
    bedienungBis = jetzt + BEDIENUNG_MS;
    if (teiler !== 1) { setzeTeiler(1, jetzt); plane(); }
  };
  for (const art of ['pointerdown', 'pointermove', 'pointerup', 'wheel', 'keydown']) {
    window.addEventListener(art, bedient, { capture: true, passive: true });
  }
}

// ── Gleichtakt mehrerer Fenster (welle3d-takt.js) ──────────────────────────────────────────────

/**
 * Im Takt der Seite (4 Hz): Wer in der letzten Sekunde genug Bühnenbilder gezeichnet hat, hält seine Aktiv-Sperre (mit
 * Nachlauf); je Takt zählt höchstens eine Abfrage die Aktiv-Sperren aller Fenster dieser Herkunft — ihr Ergebnis gilt ab
 * dem nächsten Takt —, und daraus folgt der Teiler. Software-WebGL nimmt nie die Sperre, ohne Web Locks bleibt der
 * Teiler 1.
 */
function regleGleichtakt(jetzt) {
  const locks = navigator.locks;
  if (typeof locks?.request !== 'function' || typeof locks.query !== 'function') return;
  bilderJeTakt.push(bilder);
  if (bilderJeTakt.length > AKTIV_TAKTE) bilderJeTakt.shift();
  if (!software && !document.hidden && istAktiv(bilder, bilderJeTakt[0])) aktivBis = jetzt + AKTIV_NACHLAUF_MS;
  if (jetzt < aktivBis) halteAktivSperre(locks);
  else gibAktivFrei();
  if (!abfrageLaeuft) {
    abfrageLaeuft = true;
    const gezaehlt = (zahl) => { aktiveFenster = zahl; abfrageLaeuft = false; };
    try {
      locks.query().then((stand) => gezaehlt(zaehleAktive(stand)), () => gezaehlt(0));
    } catch {
      gezaehlt(0);
    }
  }
  setzeTeiler(teilerFuer({ aktive: aktiveFenster, selbstAktiv: jetzt < aktivBis, bedienung: jetzt < bedienungBis }), jetzt);
}

/**
 * Die Aktiv-Sperre anfordern, wenn sie weder gehalten noch angefragt ist. Erhalten hält sie eine Promise, deren Auflöser in
 * `aktivFreigabe` liegt (wie die Fenstersperre).
 */
function halteAktivSperre(locks) {
  if (aktivFreigabe || aktivAngefragt) return;
  aktivAngefragt = true;
  const fertig = () => { aktivAngefragt = false; };
  try {
    locks.request(aktivName(DECK), { ifAvailable: true }, (lock) => {
      fertig();
      if (!lock || !(performance.now() < aktivBis)) return undefined;
      return new Promise((frei) => { aktivFreigabe = frei; });
    }).catch(fertig);
  } catch {
    fertig();
  }
}

function gibAktivFrei() {
  const frei = aktivFreigabe;
  aktivFreigabe = null;
  if (frei) frei();
}

/** Verborgen oder weg: Die Aktiv-Sperre fällt sofort, der Nachlauf endet, die Bildzahl je Takt fängt neu an. */
function lasseAktivLos() {
  aktivBis = 0;
  bilderJeTakt.length = 0;
  gibAktivFrei();
}

/** Ein neuer Teiler gilt ab dem nächsten Bild; die Abstände sammeln sich neu, wie nach einem Stufenwechsel. */
function setzeTeiler(neu, jetzt) {
  if (neu === teiler) return;
  teiler = neu;
  abstaende.length = 0;
  jsZeiten.length = 0;
  qRuheBis = jetzt + 1000;
}

// ── Takt: DOM-Texte, Fristen, Diagnose (4 Hz) ──────────────────────────────────────────────────

function takt() {
  try {
    const jetzt = performance.now();
    if (leerFristBis && jetzt >= leerFristBis) {
      leerFristBis = 0;
      if (!bericht?.hatTrack) entladen();
    }
    if (pfadFrage && jetzt - pfadFrage.gesendetMs > PFAD_FRIST_MS) {
      if (pfadFrage.versuche < 2) fragePfad();
      else { pfadFrage = null; pfadFehlt = true; letzterFehler = pfadFehltSatz(); }
    }
    pruefeQuittung(jetzt);
    if (abrufer && abrufAktiv) {
      const f = fokus(jetzt);
      abrufer.setzeFokus(f);
      const schluessel = `${Math.round(f.sicht.anfangS)},${Math.round(f.sicht.spanneS)},${f.zielS},${f.marken.join(',')}`;
      if (schluessel !== fokusSchluessel) { fokusSchluessel = schluessel; abrufer.anstossen(); }
      const s = abrufer.stand();
      if (s && typeof s === 'object' && 'abruf' in s) abrufDiag = { abruf: s.abruf, anfragen: s.anfragen ?? abrufDiag.anfragen, abrufMax: s.abrufMax ?? abrufDiag.abrufMax };
    }
    // Was ein Stil braucht, entsteht im Hintergrund, sobald das erste Bild steht: die Programme der drei weiteren Stile
    // des Zeichners samt vorgewärmtem Feld des Pulses (welle3d-gl.js), der eigene Kontext von „Schichten“, die Programme
    // der Kugel und die der Galaxie mit ihrem Puffer. Wer umschaltet, wartet auf keinen Shader und kein Anlegen.
    if (!stileFertig && glBereit() && bilder > 0) stileFertig = zeichner.stileVorbereiten(FELD);
    if (schichten && !schichtenFertig && bilder > 0) schichtenFertig = schichten.vorbereiten();
    if (glBereit() && bilder > 0) kugel.vorbereiten(el.gl);
    if (glBereit() && bilder > 0) galaxie?.vorbereiten();
    regleGleichtakt(jetzt);
    zeigeTexte(jetzt);
    schreibeDiagnose(jetzt);
  } catch (fehler) {
    letzterFehler = kurz(String(fehler?.message ?? fehler));
  }
}

function zeigeTexte(jetzt) {
  const kopfS = kopfGehoert(jetzt);
  const zustand = seitenZustand();
  text(el.titel, track?.name ?? '');
  text(el.stelle, stelleKopf(kopfS));
  text(el.zeit, track ? `${mss(kopfS)} / ${mss(dauerS)} · −${mss(Math.max(0, dauerS - kopfS))}` : '');
  const bpm = bericht?.effektiveBpm;
  text(el.bpm, track ? (Number.isFinite(bpm) && bpm > 0 ? `${zahlDe(bpm, 1)} BPM` : '— BPM') : '');
  const tonart = track?.analyse?.tonart;
  text(el.tonart, tonart?.camelot ?? '');
  attr(el.tonart, 'aria-label', tonart?.name ? `Tonart ${tonart.name}` : null);
  text(el.spanne, spanneText());
  const anteil = ladeAnteil(kopfS);
  const laedtNoch = anteil !== null && anteil < 1 && zustand === 'laedt';
  text(el.laden, laedtNoch ? `Spektrum ${Math.floor(anteil * 100)} %` : '');
  attr(el.laden, 'hidden', laedtNoch ? null : '');

  // Der Springen-Knopf zeigt, was ein Druck täte; geschärft, was der zweite tut. Ohne gewählte Stelle heißt er nur
  // „Springen“.
  const ansicht = sprungPlanJetzt(true);
  const gesperrt = ansicht.art === 'gesperrt' || ansicht.art === 'schon-da';
  attr(el.springen, 'aria-disabled', gesperrt ? 'true' : 'false');
  attr(el.springen, 'aria-pressed', scharf ? 'true' : null);
  text(el.springen, scharf ? 'Noch einmal: springt im Lauf' : ansicht.grund === 'kein-ziel' ? 'Springen' : ansicht.text);
  // Die Sperre der Spanne (Puls, Schichten, Kugel, Galaxie; ohne Track) setzt zeigeKnoepfe am Ende dieses Takts.

  // Für den Screenreader ändert sich nur, was jemand tut: Der Wert der Zeitachse ist das Ziel (ohne Ziel „kein Ziel“,
  // nicht der laufende Kopf), der Name der Bühne nennt Deck, Spanne und Blick (nicht den Kopf). Die laufende Zeit, das
  // Tempo und der Ladeanteil sagen sich nicht selbst an (aria-live="off" in welle3d.html).
  attr(el.zeitachse, 'aria-valuemax', String(Math.round(dauerS)));
  attr(el.zeitachse, 'aria-valuenow', String(zielS === null ? 0 : Math.round(zielS * 10) / 10));
  attr(el.zeitachse, 'aria-valuetext', !track ? '' : zielS !== null ? zielText() : 'kein Ziel gewählt');
  attr(el.buehne, 'aria-label', buehnenName());

  const [links, rechts] = satzTexte(jetzt, kopfS);
  text(satzLinks, links);
  text(satzRechts, rechts);
  zeigeMeldung(besetzt ? meldungText('') : meldungText(zustand));
  zeigeKnoepfe();
}

function seitenZustand() {
  if (!DECK) return 'kein-deck';
  if (alteEngine || protokollFalsch) return 'alte-engine';
  if (!verbunden) return jeVerbunden ? 'getrennt' : 'verbinde';
  if (!ersterBericht) return 'verbinde';
  if (deckFehlt) return 'kein-deck';
  if (!track) return 'leer';
  if (keineDatei) return 'keine-datei';
  if (zuLang) return 'zu-lang';
  return horizontFertig(kopfJetzt()) ? 'bereit' : 'laedt';
}

function meldungText(zustand) {
  if (besetzt) return `Die 3D-Ansicht von Deck ${NAME} ist schon offen. Dieses Fenster schließt sich.`;
  switch (zustand) {
    case 'verbinde': return 'Verbinde mit der Engine …';
    case 'getrennt': return verbindungsSatz || 'Keine Verbindung zur Engine';
    case 'leer': return `Kein Track auf Deck ${NAME}`;
    case 'kein-deck': return `Deck ${NAME} gibt es gerade nicht`;
    case 'keine-datei': return 'Für diesen Deckinhalt gibt es kein Datei-Spektrum';
    case 'zu-lang': return 'Diese Datei ist für die 3D-Ansicht zu lang.';
    case 'alte-engine':
      return protokollFalsch
        ? 'Diese Engine spricht eine andere Protokollfassung — bitte die Engine aus dem neuen Paket starten.'
        : 'Diese Engine kennt die 3D-Seite noch nicht — bitte die Engine aus dem neuen Paket starten.';
    default:
  }
  if (stil === 'schichten') return schichten?.meldung() ?? '';
  if (glZustand === 'fehlt') return 'Diese Ansicht braucht WebGL 2 — dieses Fenster bietet es nicht. Die Zeitachse funktioniert.';
  if (glZustand === 'fehler') return 'Die 3D-Grafik ließ sich nicht aufbauen. Die Zeitachse funktioniert.';
  if (glZustand === 'verloren') return 'Grafik wird neu aufgebaut …';
  if (glZustand === 'ausgesetzt') return '3D ausgesetzt (Grafiktreiber)';
  // Die Stile mit eigenen Programmen bauen sie selbst — Landschaft, Welle und Puls im Zeichner, Kugel und Galaxie in
  // ihren Modulen auf demselben Kontext: Scheitert einer, bleibt er leer, und die anderen gehen weiter. „Schichten“ hat
  // einen eigenen Kontext und sagt es oben selbst.
  const stilName = STIL_NAMEN[stil];
  const gescheitert = stil === 'kugel' ? kugel.info().zustand === 'fehler'
    : stil === 'galaxie' ? !galaxie || galaxie.info().zustand === 'fehler'
      : zeichner?.info().stile?.[stil] === 'fehler';
  if (stilName && glZustand === 'webgl2' && gescheitert) {
    return `Der Stil „${stilName}“ ließ sich auf dieser Grafikkarte nicht aufbauen. Fläche und Linien funktionieren.`;
  }
  return '';
}

/** Links, was gerade gilt (Sprung, Schärfung, Fehler, Ziel); rechts, wie sicher das Raster ist. */
function satzTexte(jetzt, kopfS) {
  let links = '';
  if (kurzSatz && jetzt < kurzSatz.bisMs) links = kurzSatz.text;
  else if (sprung && (sprung.stand === 'springt' || jetzt - sprung.endeMs < SATZ_NACHLAUF_MS)) links = sprung.text;
  else if (scharf) links = 'Noch einmal: springt im Lauf';
  else if (fehlerSatz()) links = fehlerSatz();
  else if (track && zielS !== null) links = `${zielText()} — ${zielWirkung()}`;
  // Ohne Ziel sagt die Zeile, wann der Bass geht oder wiederkommt — die Frage, die ein DJ zuerst stellt. Erst
  // ohne Bass-Wechsel voraus steht der Hinweis zur Zeitachse.
  else if (track && bassSatzJetzt(kopfS)) links = bassSatzJetzt(kopfS);
  else if (track) links = 'Ein Klick in die Zeitachse wählt eine Stelle.';
  const rechts = [];
  if (software && glBereit()) rechts.push('Ohne Grafikbeschleunigung — 3D gedrosselt');
  if (track && !raster) rechts.push('Kein Beatgrid — Sprünge frei');
  else if (raster?.unsicher) rechts.push('Raster unsicher');
  else if (raster?.quelle === 'analyse' && Number.isFinite(track?.analyseFensterS)) rechts.push(`Raster aus den ersten ${track.analyseFensterS} s`);
  if (track && welleFehlt) rechts.push('Übersicht fehlt');
  return [links, rechts.join(' · ')];
}

function zielWirkung() {
  const p = sprungPlanJetzt(true);
  if (p.art === 'beatJump') return 'Enter springt im Takt';
  if (p.art === 'seek') return bericht?.laeuft ? 'Enter springt frei — nicht im Takt' : 'Enter springt (Deck steht)';
  return p.text;
}

function fehlerSatz() {
  if (keineDatei) return keineDatei;
  if (pfadFehlt) return pfadFehltSatz();
  return datenSatz || kaputtSatz || '';
}

const pfadFehltSatz = () => 'Die Engine nennt die Datei dieses Tracks nicht — kein Spektrum.';

function hinweis(satz) {
  kurzSatz = { text: satz, bisMs: performance.now() + SATZ_NACHLAUF_MS };
}

/** Der Name der Bühne: was sich nur durch eine Tat ändert — Deck, Spanne, Blick, Mitlaufen. */
function buehnenName() {
  if (!track) return `Deck ${NAME}, 3D-Ansicht, kein Track`;
  const blickName = { schraeg: 'schräg', flach: 'flach', anflug: 'Anflug' }[blick] ?? blick;
  if (stil === 'puls') return `Deck ${NAME}, 3D-Ansicht als schwingende Fläche, Blick ${blickName}`;
  if (stil === 'schichten') return `Deck ${NAME}, 3D-Ansicht in vier Schichten (Bass, Beat, Melodie, Höhen), Blick ${blickName}`;
  if (stil === 'kugel') return `Deck ${NAME}, 3D-Ansicht als Klangkugel aus Bass, Beat, Melodie und Höhen am Kopf, Blick ${blickName}`;
  if (stil === 'galaxie') return `Deck ${NAME}, 3D-Ansicht als Galaxie der Klangebenen am Kopf, Blick ${blickName}`;
  return `Deck ${NAME}, 3D-Ansicht über ${spanneText()}, Blick ${blickName}${mitlaufen ? ', läuft mit' : ''}`;
}

function spanneText() {
  if (raster) {
    const takte = Math.round(sicht.spanneS / (raster.beatsPerBar * raster.intervalS));
    return takte === 1 ? '1 Takt' : `${takte} Takte`;
  }
  return `${Math.round(sicht.spanneS)} s`;
}

const stelleText = (s) => (raster ? taktText(raster, s) : mss(s));

function zielText() {
  if (zielS === null) return '';
  return raster ? `Ziel ${taktText(raster, zielS)} · ${mss(zielS)}` : `Ziel ${mssZehntel(zielS)}`;
}

/** „Loop 1 Takt“, „Loop 2 Takte“, „Loop 2 Schläge“, „Loop ½ Schlag“ — mit Einheit; „Loop 4“ sagte nicht, wovon. */
function loopText() {
  const beats = bericht?.loopBasis?.beats;
  if (!Number.isFinite(beats) || !(beats > 0)) return 'Loop';
  const bpb = raster?.beatsPerBar ?? 4;
  const takte = beats / bpb;
  if (takte >= 1 && Math.abs(takte - Math.round(takte)) < 1e-9) {
    return `Loop ${Math.round(takte)} ${Math.round(takte) === 1 ? 'Takt' : 'Takte'}`;
  }
  const bruch = { 0.5: '½', 0.25: '¼', 0.125: '⅛', 0.0625: '1/16' }[beats];
  if (bruch) return `Loop ${bruch} Schlag`;
  const zahl = zahlDe(beats, beats % 1 ? 2 : 0);
  return `Loop ${zahl} ${beats === 1 ? 'Schlag' : 'Schläge'}`;
}

/** Anteil der Plan-Einträge im Horizont, die da sind (Stand 2); null ohne Plan. */
function ladeAnteil(kopfS) {
  if (!plan || !stand || plan.eintraege.length === 0) return null;
  let n = 0;
  let da = 0;
  for (let i = 0; i < plan.eintraege.length; i += 1) {
    if (!imHorizont(plan.eintraege[i], kopfS)) continue;
    n += 1;
    if (stand[i] === 2) da += 1;
  }
  return n ? da / n : 1;
}

function horizontFertig(kopfS) {
  if (!plan || !stand) return false;
  for (let i = 0; i < plan.eintraege.length; i += 1) {
    if (stand[i] !== 2 && stand[i] !== 3 && imHorizont(plan.eintraege[i], kopfS)) return false;
  }
  return true;
}

const imHorizont = (x, kopfS) => x.bisS > kopfS - HORIZONT_VOR_S && x.vonS < kopfS + HORIZONT_NACH_S;

/** Die Felder an `main#welle3d`: geschrieben, nie gelesen; nur, was sich geändert hat. */
function schreibeDiagnose(jetzt) {
  const kopfS = kopfJetzt(jetzt);
  diag('data-deck', DECK ?? '');
  diag('data-zustand', seitenZustand());
  diag('data-gl', glZustand);
  diag('data-gl-renderer', glInfo?.renderer ?? '');
  diag('data-gl-software', software ? '1' : '0');
  // Die Proben des festen Puffers stehen erst nach dem ersten Bild fest: live gefragt, nicht aus dem Aufbau.
  const info = zeichner ? zeichner.info() : null;
  diag('data-msaa', info ? (info.msaa ? '1' : '0') : '');
  diag('data-stil', stil);
  diag('data-blick', blick);
  diag('data-mitlaufen', mitlaufen ? '1' : '0');
  diag('data-boden-db', String(bodenDb));
  diag('data-spanne-s', fix(sicht.spanneS, 3));
  diag('data-sicht', `${fix(sicht.anfangS, 3)},${fix(sicht.anfangS + sicht.spanneS, 3)}`);
  diag('data-kopf-s', track ? fix(kopfS, 3) : '');
  diag('data-kopf-bericht-s', Number.isFinite(bericht?.positionS) ? fix(bericht.positionS, 3) : '');
  diag('data-kopf-alter-ms', berichtMs ? String(Math.round(jetzt - berichtMs)) : '');
  diag('data-raster', raster ? String(raster.quelle) : 'keins');
  diag('data-ziel-s', zielS === null ? '' : fix(zielS, 3));
  diag('data-scharf', scharf ? '1' : '0');
  diag('data-sprung', sprung?.stand ?? 'keiner');
  diag('data-sprung-art', sprung?.art ?? '');
  diag('data-sprung-beats', Number.isFinite(sprung?.beats) ? String(sprung.beats) : '');
  diag('data-wartezeit-ms', Number.isFinite(sprung?.wartezeitMs) ? String(sprung.wartezeitMs) : '');
  const gesamt = plan ? plan.eintraege.length : 0;
  let geladen = 0;
  if (stand) for (const s of stand) if (s === 2) geladen += 1;
  diag('data-stuecke', `${geladen}/${gesamt}`);
  diag('data-stuecke-gesamt', String(gesamt));
  diag('data-abruf', String(abrufDiag.abruf ?? 'frei'));
  diag('data-anfragen', String(abrufDiag.anfragen ?? 0));
  diag('data-abruf-max', String(abrufDiag.abrufMax ?? 0));
  diag('data-stufe', letztesGitter ? String(letztesGitter.stufe) : '');
  diag('data-morph', letztesGitter && Number.isFinite(letztesGitter.morph) ? fix(letztesGitter.morph, 3) : '');
  diag('data-qualitaet', `Q${qStufe}`);
  diag('data-qualitaet-grund', qRegler.grund);
  diag('data-skala', String(Q_STUFEN[qStufe].skala));
  diag('data-bilder', String(bilder));
  // Der Gleichtakt: der eigene Teiler (1 jedes Vsync, 2 jedes zweite), die gezählten aktiven Fenster samt diesem und der
  // gemessene Vsync (leer, solange keiner gemessen ist).
  diag('data-takt-teiler', String(teiler));
  diag('data-fenster-aktiv', String(aktiveFenster));
  diag('data-vsync-ms', fix(bildtakt(rafAbstaende), 2));
  diag('data-bildabstand-p95-ms', abstaende.length ? fix(perzentil(abstaende, 0.95), 1) : '');
  // Anteil der Bildabstände über 25 ms (in Prozent, über dieselben jüngsten Bilder wie das p95).
  diag('data-bildabstand-ueber25', abstaende.length ? fix((100 * abstaende.filter((a) => a > 25).length) / abstaende.length, 1) : '');
  // Die Programme der drei weiteren Stile (`landschaft=bereit,welle=baut,…`), der erste Satz eines gescheiterten und
  // der zweite Atlas; dazu die Häppchen der geglätteten Flächen (offen, längstes in ms).
  diag('data-stil-bau', info?.stile ? Object.entries(info.stile).map(([n, z]) => `${n}=${z}`).join(',') : '');
  diag('data-stil-fehler', info?.stilFehler ? Object.values(info.stilFehler).find(Boolean) ?? '' : '');
  diag('data-glatt-atlas', info ? (info.glatt ? '1' : '0') : '');
  diag('data-glatt-offen', String(glattWarte.length + uploadsGlatt.length));
  diag('data-glatt-max-ms', fix(glattMaxMs, 1));
  diag('data-stil-wechsel', wechselMs ? `${wechselBildMs === null ? '' : fix(wechselBildMs, 1)},${fix(wechselAbstandMs, 1)}` : '');
  diag('data-puls-schritte', String(pulsSchritte));
  diag('data-puls-ruht', schwingung.ruht ? '1' : '0');
  diag('data-puls-energie', fix(schwingung.energie, 2));
  // Die Gewöhnung je Band (tief, mitte, hoch): wie stark jedes Band gerade anstößt.
  diag('data-puls-verstaerkung', [0, 1, 2].map((b) => fix(verstaerkung(schwingung, b), 2)).join(','));
  // Die Ansichten am Kopf, nach einer Regel: ihr Zustand je Bild nur, solange sie gelten (sonst leer — er stünde still);
  // der Stand ihres Baus immer, denn er entsteht im Hintergrund. „Schichten“: je Ebene Pegel/Anteil, Ringe, Einsätze,
  // Vorschau, dazu ihr eigener Zeichner.
  diag('data-schichten', schichten && stil === 'schichten' ? schichten.diagnose() : '');
  diag('data-schichten-gl', schichten ? schichten.zustand() : '');
  diag('data-kugel', stil === 'kugel' ? kugel.diagnose() : '');
  for (const [name, wert] of Object.entries(galaxieDiagnose(galaxieZustand))) diag(`data-galaxie-${name}`, stil === 'galaxie' ? wert : '');
  const galaxieInfo = galaxie ? galaxie.info() : null;
  diag('data-galaxie-bau', galaxieInfo ? galaxieInfo.zustand : '');
  diag('data-galaxie-teilchen', galaxieInfo ? String(galaxieInfo.teilchen) : '');
  diag('data-galaxie-hdr', galaxieInfo ? (galaxieInfo.hdr ? '1' : '0') : '');
  diag('data-js-ms-p95', jsZeiten.length ? fix(perzentil(jsZeiten, 0.95), 2) : '');
  // Wo der Bass geht und wiederkommt (Art, Takt ab 1 und Sekunde, an einem Clubtrack „weg@90@155.93,ein@101@175.20,…“) und je Takt sein
  // Abstand zum Bezug in ganzen dB (das Messbild hinter den Wechseln); leer ohne Welle oder Raster.
  const verlauf = bassJetzt();
  const taktS = raster ? raster.beatsPerBar * raster.intervalS : 0;
  diag('data-bass', verlauf && raster
    ? verlauf.wechsel.map((w) => `${w.art}@${w.takt + 1}@${fix(raster.ersterTaktS + w.takt * taktS, 2)}`).join(',') : '');
  diag('data-bass-db', verlauf ? Array.from(verlauf.jeTakt, (w) => (Number.isFinite(w) ? String(Math.round((w - verlauf.bezug) / HWF1_BYTE_JE_DB)) : '')).join(',') : '');
  diag('data-kamera', `${fix(winkel.azimutGrad, 2)},${fix(winkel.neigungGrad, 2)}`);
  diag('data-ref-1k', referenz(1000, kopfS));
  diag('data-ref-4k', referenz(4000, kopfS));
  diag('data-fehler', letzterFehler);
  diag('data-aufbau-ms', aufbauMs === null ? '' : String(Math.round(aufbauMs)));
  diag('data-bild-max-ms', String(Math.round(bildMaxMs)));
}

/**
 * Wo die Landschaft am Kopf für eine Frequenz steht, projiziert in CSS-Pixel der Bühne: dieselbe
 * Stufe und Mischung wie das Jetzt-Band, Höhe aus demselben Byte wie im Shader.
 */
function referenz(hz, kopfS) {
  // Im Stil „Welle“ liegt die Fläche anders und ist gestaltet, „Schichten“, Kugel und Galaxie haben keine: kein
  // Bezugspunkt dieser Messung. (Im Puls fehlt das Gitter: Dort endet sie an letztesGitter.)
  if (stil === 'welle' || stil === 'schichten' || stil === 'kugel' || stil === 'galaxie') return '';
  if (!letztesGitter || !speicher || !kam || !buehneGr || !(hzMax > hz) || !kopfInSicht(kopfS)) return '';
  const jp = jetztPlan({ kopfS, sicht, rate, stufe: letztesGitter.stufe, spalten });
  if (!jp) return '';
  const zeile = Math.min(ZEILEN - 1, Math.max(0, Math.floor(zeileFuerHz(hz, hzMax))));
  const stufen = [0, 1, 2, 3].map((k) => speicher.stufe(k));
  const k = letztesGitter.stufe;
  const m = Number.isFinite(letztesGitter.morph) ? letztesGitter.morph : 0;
  const b = (1 - jp.w) * morphWert(stufen, k, jp.spalte, zeile, m) + jp.w * morphWert(stufen, k, jp.spalte + 1, zeile, m);
  const h = hoeheAusByte(b, bodenDb);
  const x = ((kopfS - sicht.anfangS) / sicht.spanneS) * KASTEN.laenge;
  const p = projiziere(kam.mvp, x, h * KASTEN.hoehe, ((zeile + 0.5) * KASTEN.tiefe) / ZEILEN, buehneGr.b, buehneGr.h);
  return p.sichtbar ? `${fix(p.x, 1)},${fix(p.y, 1)}` : '';
}

// ── Kleine Helfer ──────────────────────────────────────────────────────────────────────────────

function diag(name, wert) {
  if (diagStand.get(name) === wert) return;
  diagStand.set(name, wert);
  el.haupt.setAttribute(name, wert);
}

function text(knoten, wert) {
  if (textStand.get(knoten) === wert) return;
  textStand.set(knoten, wert);
  knoten.textContent = wert;
}

function attr(knoten, name, wert) {
  const schluessel = knoten.id + '|' + name;
  if (attrStand.get(schluessel) === wert) return;
  attrStand.set(schluessel, wert);
  if (wert === null) knoten.removeAttribute(name);
  else knoten.setAttribute(name, wert);
}

function zeigeMeldung(satz) {
  text(el.meldung, satz);
  attr(el.meldung, 'hidden', satz ? null : '');
}

function merke(liste, wert) {
  liste.push(wert);
  if (liste.length > 120) liste.shift();
}

function perzentil(werte, p) {
  const sortiert = [...werte].sort((a, b) => a - b);
  return sortiert[Math.min(sortiert.length - 1, Math.max(0, Math.ceil(p * sortiert.length) - 1))];
}

function klemme(x, unten, oben) {
  return Math.min(oben, Math.max(unten, x));
}

function feld(werte, n) {
  const f = new Float32Array(n);
  for (let i = 0; i < Math.min(n, werte.length); i += 1) f[i] = werte[i];
  return f;
}

function normiert(v) {
  const l = Math.hypot(v[0], v[1], v[2]);
  return [v[0] / l, v[1] / l, v[2] / l];
}

/** `#rrggbb` oder `#rgb` als `[r, g, b]` in 0…1. */
function rgb(hex) {
  let h = String(hex).replace('#', '');
  if (h.length === 3) h = h.split('').map((c) => c + c).join('');
  const n = Number.parseInt(h, 16);
  return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255];
}

/** m:ss, ab einer Stunde h:mm:ss. */
function mss(s) {
  const ganz = Math.max(0, Math.floor(Number(s) || 0));
  const h = Math.floor(ganz / 3600);
  const m = Math.floor((ganz % 3600) / 60);
  const sek = String(ganz % 60).padStart(2, '0');
  return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${sek}` : `${m}:${sek}`;
}

/** m:ss,d — die Stelle ohne Raster. */
function mssZehntel(s) {
  const zehntel = Math.max(0, Math.round((Number(s) || 0) * 10));
  return `${mss(Math.floor(zehntel / 10))},${zehntel % 10}`;
}

const zahlDe = (x, stellen) => x.toFixed(stellen).replace('.', ',');
const fix = (x, stellen) => (Number.isFinite(x) ? x.toFixed(stellen) : '');
const kurz = (satz) => (satz.length > 300 ? `${satz.slice(0, 299)}…` : satz);

// Eine Datei, die hier landet, öffnete der Browser sonst in einem zweiten Fenster.
ruesteEinwurf();
// Erst jetzt, da jede Deklaration des Moduls steht. Scheitert der Aufbau, steht der Grund an der Seite.
starte().catch((fehler) => {
  letzterFehler = kurz(String(fehler?.message ?? fehler));
  diag('data-fehler', letzterFehler);
  zeigeMeldung('Die 3D-Ansicht ließ sich nicht aufbauen.');
});
