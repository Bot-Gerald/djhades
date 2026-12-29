import { Ladelauf, Ladeanzeige, grafikBand, grafikAntwort } from './grafik-laden.js';
import {erstelleEinstellungsSitzung} from './einstellungen-speicher.js';
import { browserFensterSpeicher } from './schnitt-fensterspeicher.js';
import { SCHNITT_FELDER, leseSchnittWahl } from './einstellungen-schnitt-felder.js';
import { schnittKontextAnbieten } from './einstellungen-schnitt-kontext.js';
const schnittFensterSpeicher = browserFensterSpeicher();
import {ruesteAufnahmeEmpfang} from './aufnahme-schnitt.js';
import { analyseMaterialClip, analyseQuellstand } from './analyse-material.js';
import { quellenCacheSchluessel, quellenAbruf, quelleAntwort, quelleBesitzGilt, beiQuellenwechsel, quellenwechselImModell, quellenSichtBinden, quelleStand, quelleNeuBeobachten, quellenFassung } from './quellen-fassung.js';
import { vorhoerBindung, freieExportDecks } from './export-bindung.js';
import { kanonischerKlangstand } from './projekt-klangstand.js';
import { nachziehenPlan } from './schnitt-nachziehen.js';
import { sekundenAnTakt, taktAnSekunde, taktSpanneSekunden, sekundenSpanneTakte } from './schnitt-uhr.js';
import { erstelleKopfBild } from './schnitt-kopf-bild.js';
import { ruesteWarpMarker } from './schnitt-warp-ui.js';
import { warpAktiveFelder, warpAbbildung, warpKontextVon, warpQuelleBei, warpTaktBeiQuelle, warpBildStuecke } from './schnitt-warp-modell.js';
import { ruesteEbenen } from './schnitt-ebenen.js';
import { ebeneTatPruefen } from './schnitt-ebenen-modell.js';
import { sammleMusterclips, baueMusterspuren } from './schnitt-musterclips.js';
import { ruesteSampleTransfer } from './schnitt-sample-ui.js';
/**
 * Was hier steht: das Fenster, das Lineal, die Spuren und die Anzeige
 * dessen, was im Speicher liegt.
 *
 * Kürzen an der Kante, der Bounce zu einer WAV-Datei und der Weg von dort auf ein
 * Deck oder in die Bibliothek.
 *
 * Auswahl, Schnittmarke, Teilen und Löschen.
 */

import {
  SCHLUESSEL, RASTER_FEIN, TAKTE_MAX, lesen, schreiben, dauerTakte, SCHLAEGE_JE_TAKT,
  // Was die Fläche an gültigen, aber ungewöhnlichen Daten bemerkt — in Zahlen, für die
  // Standzeile.
  standHinweise,
  // Der Reparaturbericht: was die Fläche an Clips nicht lesen oder nicht zeigen kann, und die
  // ausdrückliche Tat, den Rohstand zu verwerfen.
  reparaturBericht, reparaturVerwerfen,
  // Die Kollisionsregel: „An die Kante rücken“ oder „Absagen“ — und der Satz, der jedes Rücken sagt
  // (Clip, Nachbar, Weg in ms), und der Grund einer Absage.
  setzeKollisionsregel, kollisionsregelLesen, kollisionsText, kollisionsKlage,
  // Eine eingefrorene Spur klingt nur über ihren Stem: Bearbeiten heisst Auftauen. Und ihre Regler sind
  // gedämpft und gesperrt, mit einem Satz.
  spurEingefroren, eingefrorenSatz, eingefrorenReglerSatz,
  clipSetzen, clipVerschieben, clipKuerzen, clipKuerzenLinks, clipWeg, clipTeilen,
  raste, tempoSetzen, tempoSauber, sekundenInTakte,
  // Die Mindestlaenge ist eine Zeit (12 ms) und keine Rasterstufe -
  // `laengeMinTakte(tempo)` rechnet sie um, `teilKlage` sagt, warum ein Schnitt
  // nicht geht, statt den Knopf still grau zu machen.
  laengeMinTakte, LAENGE_MIN_S, REGION_MIN_TAKTE, teilKlage,
  // Die kleinste Ueberlappung, die das Modell als Absicht liest, in Takten fuer
  // dieses Tempo - eine Zeit, der Crossfade-Knopf darf nichts Kuerzeres verlangen.
  beruehrungMinTakte,
  spurSetzen, spurStumm, spurSolo, soloAlleAus, hoerbar, masterSetzen,
  spurHinzu, spurWeg, SPUREN_MAX,
  // Eine Spur an einen anderen Platz stellen — der Weg der ungesicherten Fläche.
  spurVerschieben, spurUmzugZwischen,
  // Die Verschachtelungsgrenze — die Flaeche nennt sie vor der Aktion, statt die
  // Absage der Engine zu uebersetzen.
  TIEFE_MAX,
  SPUR_FARBEN, NAME_MAX,
  clipPegel, clipBlende,
  // Der Name eines Clips.
  clipUmbenennen, clipEigenschaften,
  // Was ein Clip spielt, und ob der Regler es trifft: der gespeicherte Pegel bis
  // +24 dB, der lineare Faktor fuer die Engine daraus, und die Frage, ob er ueber
  // der Skala des Reglers liegt.
  clipDbGespielt, clipUeberSkala, clipGain,
  DB_MIN, DB_MAX, PAN_MIN, PAN_MAX,
  wirksameFades,
  clipsVerbinden, verbindenKlage, verbindenNahtBlenden, clipSlip, clipsRipple, rippleKlage,
  // Kopieren und Einfuegen auf eine andere Spur.
  clipsKopieren, clipsEinfuegen, einfuegenKlage,
  // Eine Gruppe als Transaktion: gemeinsames Delta mit gemeinsamer Begrenzung,
  // und eine Zielfunktion fuer das Teilen, aus der Vorschau, Knopfzustand und
  // Schnitt gelesen werden.
  clipsVerschieben, verschiebenKlage, gruppeBegrenzen, teilenPlan, TEIL_WIRKUNGEN,
  // Die Naht des letzten Schnitts: „Schnitt hören" meint genau sie.
  schnittHoerplan,
  markeSetzen, markeWeg, markeBenennen, takteInSekunden, kopfAnzeige,
  // Regionen - benannte Abschnitte der Flaeche.
  regionSetzen, regionWeg, regionBenennen, regionKanten, regionBei, regionKlage,
  REGION_NAME_MAX,
  MARKE_NAME_MAX, SPUR_HOEHE_MIN, SPUR_HOEHE_MAX, SPUR_HOEHE_VORGABE, SPUR_HOEHE_NEU,
  clipGitter, ankerVersatzTakte, gridSchlaege, clipAnkerSetzen,
  // Der Tempo-Angleich je Clip.
  warpLage, clipDehnung, clipQuelleSpanneS, clipWarpSetzen,
  // Die waehlbare Blendenkurve.
  clipKurve, kurvenwert, blendeAnzeige, KURVEN, KURVE_AUTO,
  // Isolator und Filter je Spur.
  spurKette, ketteNeutral, FILTER_ARTEN, BAND_NEUTRAL,
  // Der Schnappschuss einer Spur beim Einfrieren und was sie an nicht gezeigten Clips hält.
  spurSchnappschuss, spurNichtDargestellt,
  // Welche nicht gezeigten Clips klingen: die, die die Engine rechnet, gehen mit hinaus.
  durchgereichteFuerKlang,
  // Wie ein Schritt der Fläche heisst, in den Wörtern der Engine.
  schrittName,
  // Was ein Ripple täte, vor dem Auslösen: die entfernte Zeit und wohin die Folgeclips rücken.
  rippleVorschau, clipAnzeigeName,
} from './schnitt-modell.js';
import {dateivorschauSteuerung,dateivorschauStandText} from './dateivorschau-stand.js';
import {spieltEtwas} from './datei-hoeren.js';
import {masterRenderFelder,masterAuftragGueltig} from './schnitt-master-stand.js';
import {abschnittAnStelle} from './schnitt-abschnitt-ziel.js';
// Wohin ein Zug landet, vor dem Loslassen: dieselben Modellfunktionen wie das Ablegen.
import { zugUrteil } from './schnitt-zugziel.js';
// Die Werkzeuge stehen in einer eigenen Datei. `schnitt.js` zeichnet; was
// rastet, verbindet und Marken sucht, rechnet - und rechnen laesst sich ohne
// Browser pruefen.
import {
  leseMagnete, schreibeMagnete, rasteAuf, schnappstellen, laengenTeilung,
  naechsteStelle, baueRastenleiste, zeigeMagnete, rasterStufe,
  setzeRasterStufe, schalteMagnet, loeseMagnete,
  // Slice-Werkzeuge: Einstellung, Einsaetze im Clip und der naechste Nulldurchgang.
  // Alles reine Rechnung, also drueben und nicht hier.
  leseSliceWahl, schreibeSliceWahl, einsaetzeImClip, nullDurchgang,
  // Die Kollisionsregel liegt wie die Magnete im Speicher der Oberfläche.
  leseKollisionsregel, schreibeKollisionsregel,
} from './schnitt-werkzeuge.js';
// Das Werkzeugband. Dieselbe Arbeitsteilung wie bei der Exportkarte: Das Band
// kennt weder Modell noch Zeichnung, es bekommt eine Tabelle von Rueckrufen und
// einen Zustandsschnappschuss.
import { ruesteBand, zeigeBand, klappenInsBild, SPUR_HOEHEN } from './schnitt-band.js';
import { symbol } from './symbole.js';
// Der Inspektor: die Spalte rechts, die zeigt und stellt, was gewählt ist.
import {
  ruesteInspektor, ruesteAbschnitte, zeige as zeigeInspektor, schalteInspektor, oeffneInspektor, fokussiereName, inspektorOffen,
} from './schnitt-inspektor.js';
// `dbText` aus `pegel.js`, nicht `toFixed(1)` an dieser Stelle. Die Fläche
// schreibt Dezibel wie der Rest der Oberfläche: deutsches Komma, echtes
// Minuszeichen, und am Skalenende ein „−∞ dB" statt einer Zahl, die nach einem
// Fehler aussieht.
import { dbText, dbZuAnteil } from './pegel.js';
import { verbinde, Zustand, token, beobachteEreignisse } from './websocket.js';
import { ruesteEinwurf } from './datei-einwurf.js';
import { pruefePaket } from './paket-hinweis.js';
import { schnittZug, schnittSpurLive, schnittBasisWerte, traegtWerte } from './schnitt-live.js';
import {
  libList, libScan, loadTrack, schnittRendern, schnittSpielen, schnittWerte,
  schnittTransport, schnittEntladen, Ereignis, schnittAnnahmeAus, schnittQuittierungsstand,
  schnittMasterAuftrag, schnittVorhoeren, dateivorschauStop, musterVorhoeren,
  // Einen laufenden Export abbrechen — mit der Nummer der Engine.
  exportAbbrechen,
  // Holt `einstellungen.mischung` — die Kanalfader stehen nicht im Statusbericht,
  // und das Deckband zeigt sie.
  getSettings,
  // Die zwei Befehle der Ereigniszeitlinie. Sie stehen hier und nicht in
  // `piano-roll.js`.
  seqZeitlinieAktivieren, seqZeitlinieStopp,
  // Das Muster aus den Einsaetzen geht ueber die vorhandenen Sequenzerbefehle hinaus -
  // ein eigener Befehl dafuer waere eine zweite Stelle, an der ein Muster entsteht.
  seqSlot, seqClear, seqStep, SEQ_STIMMEN, SEQ_SCHRITTE, SEQ_SLOTS,
} from './protocol.js';
import { ziehe } from './ziehen.js';
import { baueSchnittTitelmarken } from './schnitt-titelmarken.js';
import {
  ZOOM_BODEN, zoomFaktorAusRad, zoomGrenzen, zoomUmAnker, zoomUmMitte, uebersichtFenster, uebersichtGriff,
  uebersichtZug as uebersichtZugRechne, randRollen, spurHoeheStufe, linealTeilung, linienAlleTakte,
  autoRasterTeilung, rasterLinienWeite, stelleKurz,
} from './schnitt-sicht.js';
// Die Werkzeugwahl: Tabelle, Knoepfe und Tastenabbildung stehen drueben; was ein Werkzeug tut, steht hier an
// den Zeigerhoerern der Spuren (Abschnitt „Die Werkzeuge“ weiter unten).
import {
  WERKZEUG_VORGABE, werkzeugVon, werkzeugAusTaste, baueWerkzeugwahl, zeigeWerkzeug,
} from './schnitt-werkzeugwahl.js';
import { baueKontextmenue } from './schnitt-kontextmenue.js';
import {istSchnittTaste,schnittTasteFinden,schnittTastenHilfe} from './schnitt-befehle.js';
import { schreibeKappen, tasten } from './tasten-system.js';
// Die Bibliothekssaeule wohnt nebenan. Sie fragt die Engine, malt Zeilen und
// meldet einen Zug an; was beim Ablegen geschieht, bleibt hier - das ist eine
// Frage an Spuren, Takte und Rasten.
import { ruesteBib, frageBibliothek, frageAufnahmen, setzeEintraege } from './schnitt-bib.js';
// Was die Bibliothek über die Quelle des gewählten Clips weiss (Tempo, Tonart, Handarbeit) — der Speicher hinter dem
// Quell-Abschnitt des Inspektors. Eigene Fragen an die Bibliothek, eigene Antworten; die Säule bleibt in Ruhe.
import { baueQuellinfo } from './schnitt-quellinfo.js';
// Die Auswahl ist eine Zustandsmaschine, und sie steht woanders. Was ein
// Klick, ein Strg-Klick, ein Umschalt-Klick und ein Rahmen bedeuten, entscheidet
// `schnitt-auswahl.js`.
import {
  leeren as auswahlLeeren,
  klick as auswahlKlick,
  marquee as auswahlMarquee,
  alle as auswahlAlle,
  beschneiden as auswahlBeschneiden,
  clipAliaseUebernehmen as auswahlClipAliaseUebernehmen,
  zaehlText as auswahlZaehlText,
  // Die Tabelle der Gesten: Aus ihr kommt jeder Hilfetext.
  auswahlGeste,
} from './schnitt-auswahl.js';
// Der Drehregler kommt aus dem Haus, nicht aus dieser Datei. Ein eigener
// Panoramaknopf wäre eine zweite Ziehlogik mit einem anderen Anfassgefühl im
// selben Programm.
import { ruesteDrehregler, zeichneDrehregler } from './drehregler.js';
import './wertblase.js';
import './hinweisblase.js';
import { gemerkteMiniatur, merkeMiniatur, bandFarbe , hole as holeWellenform } from './wellenform.js';
// Die Palette gehört in den Schlüssel der fertigen Clipbilder.
import { wellenPaletteRevision } from './wellenpalette.js';
// Die Nahansicht. Sie zeichnet ein eigenes Bild und fasst nichts hier an - darum
// ein Haken mit `zustand()` und drei Aufrufe, kein zweiter Zugriff auf das Modell.
import {
  ruesteNahansicht, zeigeNahansicht, nahansichtAn, nahansichtVergessen,
} from './schnitt-nahansicht.js';
// Das Spektrum. Dieselbe Arbeitsteilung wie bei der Nahansicht, in deren
// Leiste es zeichnet: eine Momentaufnahme heraus, und fuer die drei Knoepfe drei
// Handgriffe zurueck.
import { ruesteSpektrum, spektrumAuffrischen, zeigeSpektrum } from './schnitt-spektrum.js';
import { ruesteVergleich, vergleichAuffrischen, vergleichVerwerfen, vergleichKopfSetzen } from './schnitt-vergleich.js';
// Die Stems. Dieselbe Arbeitsteilung wie beim Spektrum darueber: eine
// Momentaufnahme des gewaehlten Clips heraus, und fuer das Ergebnis genau einen
// Handgriff zurueck.
import { ruesteStems, stemsAuffrischen } from './schnitt-stems.js';
import { oeffneStimme, ruesteStimme, stimmeAuffrischen, stimmeWeicht } from './schnitt-stimme.js';
import { stemSpuren, instrumentTeile } from './schnitt-stem-spuren.js';
// Das Deckband. Diese Seite hängt an derselben Engine wie das Pult und bekommt
// denselben Statusbericht.
import {
  ruesteDecks, zeigeDecks, merkeTrack, zeigeMischung,
} from './schnitt-decks.js';
// Die Projekte liegen bei der Engine, nicht im Browserprofil. Was dort steht,
// holt sich seine Zugriffe auf diese Datei als Haken (`ruesteProjekte` ganz unten) -
// ein Import in die Gegenrichtung waere ein Kreis zwischen zwei Modulen.
import {
  // Melden und Fragen sind zwei Funktionen: `meldeAenderung` zählt eine Änderung
  // und stellt die Autosicherung, `projektUngesichert` ist die reine Frage.
  ruesteProjekte, meldeAenderung, projektUngesichert, projektKonflikt,
  // Auf welchem Stand die Fläche sitzt — der Beleg, den das Einfrieren beim Klick bindet
  // und bei der Ankunft des Stems prüft.
  projektStand, sichereProjektStand,
  // Taten der Engine am offenen Projekt.
  beginneTat, uebernimmTatStand, quittiereTat,
  // Ein Schritt der Engine-Historie — der eine Weg für Rolle, Bahn und Karte.
  verlaufFahren,
  // „Beide behalten“ für Rolle und Bahn: ihre nicht geschriebene Fassung als Kopie anbieten.
  bieteFassungAlsKopieAn,
  // Was die Engine über ihre Historie zuletzt gesagt hat: Tiefe und Name des neuesten Schrittes — für die eine
  // Rückgängig-Aktion. `verlaufFahrbar` ist die reine Frage, ob `verlaufFahren` jetzt anfinge.
  verlaufSpitze, frischeVerlaufSpitze, verlaufFahrbar,
  // Eine Tat der Engine, die selbst schreibt, meldet ihre Tiefe (Frage beim Absenden, Antwort danach).
  beginneTatFrage, meldeTatAntwort,
  merkeQuelle, quelleFehlt,
  merkeInhaltsQuelle, fremderInhalt,
  // Welchen Stand des offenen Projekts ein Fenster dieses Profils als gesichert ausgewiesen hat.
  GESICHERT_SCHLUESSEL, gesicherterStand,
  // Welches Projekt gerade offen ist — die Piano-Roll schreibt in genau dieses. Sie
  // fragt nicht selbst nach, weil es sonst zwei Antworten auf dieselbe Frage gäbe.
  projektName,
  // Der Kopf nennt neben dem Stand der Fläche, wenn in der Rolle Noten offen sind.
  projektKopfAuffrischen,
} from './schnitt-projekte.js';
// Eine fehlende Quelle zuordnen: Der Block in der Bibliothekssäule; er rechnet nichts, sondern ruft `ersetze`.
import { ruesteQuelle, quelleAuffrischen, quelleGewaehlt, quelleVorhoerStand } from './schnitt-quelle.js';
import { SpurenDom } from './schnitt-spuren-dom.js';
// Die reine Frage, ob ein anderes Fenster die eigene Fläche ersetzen darf.
import {
  speicherUebernahme, setzeSitzung, sitzungsTeil, erwarteSitzung, sitzungAbwarten, reiheFuer,
  // Die Sitzung dieses Fensters — der Export, den es bestellt hat, trägt sie.
  sitzung as fensterSitzung, pfadSchluessel,
  // Was zwei Fassungen der Wiederherstellung unterscheidet - der Haken `unterschied` rechnet es.
  fassungsUnterschied,
} from './projekt-zustand.js';
// Die Piano-Roll. Dieselbe Arbeitsteilung wie beim Deckband und bei der
// Nahansicht: Sie zeichnet ihr eigenes Bild, fasst weder Modell noch Fläche an und
// bekommt ihre Zugriffe als Haken.
import {
  ruestePianoRoll, pianoRollZeitlinie, pianoRollFehler, pianoRollSendeweg,
  pianoRollUngesichert, pianoRollNeuLesen, pianoRollProjektBereit, pianoRollQuelleOeffnen, pianoRollVorhoerStand,
  pianoRollEinstellungsStand, pianoRollEinstellungen,
} from './piano-roll.js';
// Die Automationsbahn und der Freeze-Knopf. Dieselbe Arbeitsteilung wie bei
// der Piano-Roll: Das Modul zeichnet seine eigene Bahn, fasst weder Modell noch
// Verbindung an und bekommt seine Zugriffe als Haken.
import {
  ruesteAutomation, baueAutomationsgriff, baueAutomationsbahn, automationsklappenAnordnen,
  automationFertig, automationFehler, automationVergessen, automationZieht, automationEingefroren,
  automationUngueltig, automationNeuLesen,
  // Zieht eine Spur um, zieht die offene Bahn mit.
  automationSpurVerschoben,
  // Die Pegelfahrt klingt: `nutzlast()` trägt sie, der Export wartet auf die Bahnen.
  automationFahrt, automationBereit, automationAlleLaden,
  // Die Hand an der Pegelfahrt: ihre Strecke geht mit hinaus, der Schreiber wird gezeigt.
  automationHand, automationSchreiber, automationTransportEnde, automationTransportBeginn, automationTransportAbbruch,
  // Der Rücksprung einer Schleife im Take: jeder bestätigte Bericht des laufenden Kopfes.
  automationKopfBericht,
  // Der Inspektor zeigt und stellt den Modus einer Spur — über denselben Weg wie die Klappe im Kopf.
  automationModus, automationModusSetzen, AUTOMATION_MODI,
  // … und friert sie ein oder taut sie auf: derselbe Weg wie der Knopf in der Klappe „A“ des Kopfes.
  automationFrostSchalten, automationFrostLaeuft,
} from './schnitt-automation.js';
// Die Spurfolge: wohin ein Platz wandert und wie das gesicherte Projekt umgestellt wird.
import { spurPlatzNach, spurfolgeImDokument } from './schnitt-spurfolge.js';
import {
  liesAusschnitt, zeichneSpalten, zeichneGrid, zeichneTicks, bahnenVon, Deckelspeicher, bildSchluessel,
  liesSamples, zeichneSamples, pxJeSample, PYRAMIDE_BASIS_FRAMES,
} from './schnitt-welle.js';
// Die Exportkarte. Dieselbe Arbeitsteilung wie bei den Projekten: Sie sammelt
// Wuensche, den Auftrag baut `nutzlast()` hier - sonst gaebe es zwei Stellen, an
// denen ein Bounce entsteht.
import {
  ruesteExport,
  schalteKarte as schalteExportKarte,
  zeigeFortschritt as exportFortschritt,
  zeigeErgebnis as exportErgebnis,
  zeigeFehler as exportFehler,
  zeigeExportStand, zeigeVorhoerStand,
  bereichVorgeben as exportBereichVorgeben,
} from './schnitt-export.js';
import { kopieAdresse as exportKopieAdresse } from './export-ergebnis-stand.js';
// Der Zeitbereich: die Rechnung ohne DOM — an beiden Kanten teilen, dann kopieren, leeren, die Zeit herausnehmen
// oder verschieben. Jede Funktion liefert ein Modell für ein `aendere()` oder den Grund der Absage.
import {
  bereichOrdnen, bereichInhalt, bereichKopieren, bereichLoeschen, bereichVerschieben,
} from './schnitt-zeitbereich.js';
// Wem gehört ein Export? Die Zuordnung ohne DOM — eigener Auftrag (Sitzung und Befehlsnummer) gegen fremde Aufträge, die
// Phasen des Abbruchs.
import {
  Phase as ExportPhase, neuerStand as neuerExportStand, eigenerStart as exportEigenerStart,
  eigenerAbbruch as exportEigenerAbbruch, eigenerAbbruchZurueck as exportEigenerAbbruchZurueck,
  fremderAbbruch as exportFremderAbbruch, fremderAbbruchZurueck as exportFremderAbbruchZurueck,
  nimmEreignis as exportNimmEreignis, nimmStatus as exportNimmStatus, altesEnde as exportAltesEnde,
  eigenAbbrechbar, verbindungGerissen as exportVerbindungGerissen,
} from './schnitt-export-stand.js';
// Die Einfügestelle heißt, wie der Inspektor einen Ort nennt: Takt.Schlag.Sechzehntel — eine Schreibweise.
import { positionText, stueckTonart } from './schnitt-inspektor-modell.js';

/** So viele Takte werden mindestens gezeichnet, auch wenn nichts liegt. */
const TAKTE_MIN = 32;

/** Wie viele Takte über das Ende hinaus, damit man weiterlegen kann. */
const TAKTE_LUFT = 8;

const el = {
  lineal: document.getElementById('schnitt-lineal'),
  spuren: document.getElementById('schnitt-spuren'),
  leer: document.getElementById('schnitt-leer'),
  vergleich: document.getElementById('schnitt-vergleich'),
  stand: document.getElementById('schnitt-stand'),
  markeStand: document.getElementById('schnitt-marke-stand'),
  markeFeld: document.getElementById('schnitt-marke-feld'),
  flaeche: document.querySelector('.schnitt-flaeche'),
  suche: document.getElementById('schnitt-suche'),
  bibListe: document.getElementById('schnitt-bib-liste'),
  bibStand: document.getElementById('schnitt-bib-stand'),
  aufnahmenListe: document.getElementById('schnitt-aufnahmen-liste'),
  aufnahmenStand: document.getElementById('schnitt-aufnahmen-stand'),
  aufnahmenNeu: document.getElementById('schnitt-aufnahmen-neu'),
  tempo: document.getElementById('schnitt-tempo'),
  rendern: document.getElementById('schnitt-rendern'),
  danach: document.getElementById('schnitt-danach'),
  inBibliothek: document.getElementById('schnitt-in-bibliothek'),
  sichern: document.getElementById('schnitt-sichern'),
  oeffnen: document.getElementById('schnitt-oeffnen'),
  datei: document.getElementById('schnitt-datei'),
  masterFader: document.getElementById('schnitt-master-fader'),
  masterDb: document.getElementById('schnitt-master-db'),
  soloAus: document.getElementById('schnitt-solo-aus'),
  // Der Reparaturbericht.
  reparatur: document.getElementById('schnitt-reparatur'),
  reparaturGriff: document.getElementById('schnitt-reparatur-griff'),
  reparaturKopf: document.getElementById('schnitt-reparatur-kopf'),
  reparaturListe: document.getElementById('schnitt-reparatur-liste'),
  reparaturKopfDurch: document.getElementById('schnitt-reparatur-kopf-durch'),
  reparaturListeDurch: document.getElementById('schnitt-reparatur-liste-durch'),
  reparaturKnopf: document.getElementById('schnitt-reparatur-verwerfen'),
  // Die Kollisionsregel.
  kollision: document.getElementById('schnitt-kollision'),
};

/** So lange hat ein Bedienhinweis Vorrang vor dem Grundtext (ms). */
const HINWEIS_MS = 2000;

/**
 * Die Standzeile - ein Besitzer, zwei Sprecher.
 */
let vorhoerStandSatz='';
let vorhoerStandWartet=false; // Ein Hinweis darf die Vorschaukennung nur bis zu seiner Frist verdecken.
const standZeile = {
  /** Bis wann ein Hinweis Vorrang hat, in `performance.now()`-Millisekunden. */
  bis: 0,
  /**
   * Ein Bedienhinweis.
   */
  set hinweis(text) {
    this.letzter = String(text);
    this.nr += 1;
    if (!el.stand) return;
    // Eine echte Meldung schlaegt einen fluechtigen Hinweis: Was jetzt
    // dasteht, soll beim Verlassen des Knopfes nicht wieder verschwinden.
    this.vorher = null;
    el.stand.textContent = text;
    this.bis = performance.now() + HINWEIS_MS;
    if (vorhoerStandSatz) vorhoerStandWartet = true;
  },
  /**
   * Der zuletzt gesetzte Hinweis im Wortlaut. `hinweis` ist ein Setzer ohne Leser: Wer `standZeile.hinweis` liest, bekommt
   * immer `undefined`. Wer den Satz einer Tat weitersagen will, liest ihn hier.
   */
  letzter: '',
  nr: 0,
  /** Was vor einem fluechtigen Hinweis dastand — `null`, wenn keiner laeuft. */
  vorher: null,
  /**
   * Ein fluechtiger Hinweis: der Tastenhinweis eines Bandknopfes, solange der
   * Zeiger darauf steht.
   *
   * Er verdraengt nichts dauerhaft. `null` heisst „zurueck".
   */
  fluechtig(text) {
    if (!el.stand) return;
    if (text === null) {
      if (this.vorher === null) return;
      el.stand.textContent = this.vorher.text;
      this.bis = this.vorher.bis;
      this.vorher = null;
      return;
    }
    if (this.vorher === null) this.vorher = { text: el.stand.textContent, bis: this.bis };
    el.stand.textContent = text;
    this.bis = performance.now() + HINWEIS_MS;
    if (vorhoerStandSatz) vorhoerStandWartet = true;
  },
  /** Was ohne Hinweis dort steht: der Modellstand, die Antwort der Engine. */
  grund(text) {
    if (!el.stand || performance.now() < this.bis) return;
    el.stand.textContent = vorhoerStandSatz ? text+' · '+vorhoerStandSatz : text;
  },
  /** Der Zeitgeber, der nach dem Satz eines Schrittes den Grundtext zurückholt. */
  holer: 0,
  /**
   * Holt den Grundtext zurück, wenn der Vorrang des Hinweises vorbei ist — nur für den Satz eines Schrittes („Rückgängig: …“,
   * „Wiederholt: …“).
   *
   * Der Satz lügt nicht, aber er ist ein Ereignis, kein Stand: Wer ihn nach einer Minute liest, erfährt weder die Zahl der Clips noch die Länge,
   * die der Schritt geändert hat.
   *
   * Eine Uhr nur hier und nicht für jeden Hinweis: Meldungen wie „Fertig: mix.wav“ sollen stehen, bis es etwas anderes zu sagen gibt (siehe
   * oben, die Absicht dieses Besitzers).
   */
  grundNachFrist() {
    window.clearTimeout(this.holer);
    this.holer = window.setTimeout(() => {
      this.holer = 0;
      if (performance.now() < this.bis) return;
      zeichneStand();
    }, HINWEIS_MS + 60);
  },
};

/** Wie lang ein frisch abgelegter Clip ist, solange die Dauer fehlt. */
const LAENGE_VORGABE = 4;

// Die Kollisionsregel steht, bevor irgendein Clip gesetzt wird. Gelesen wird sie wie die Magnete aus dem
// Speicher der Oberfläche; ohne Eintrag gilt „An die Kante rücken“.
setzeKollisionsregel(leseKollisionsregel());

/**
 * Eine frische Fläche: die Vorgabe des Modells, aber mit kompakten Spuren.
 *
 * 36 px sind eine Zeile im Kopf — Streifen, Nummer, Name, M und S; Pegel, Panorama, Isolator, Filter und Automation einer
 * Spur stehen im Inspektor. So stehen zwölf und mehr Spuren im Bild.
 */
function frischeFlaeche() {
  let m = lesen(null);
  for (let i = 0; i < m.spuren.length; i += 1) m = spurSetzen(m, i, { hoehe: SPUR_HOEHE_NEU }) ?? m;
  return m;
}

/** @type {{v:number, spuren:Array, tempo:number, masterDb:number, clips:Array}} */
/** Die titelgebundenen Marken der Clips. Früh gebunden, gefüllt, sobald die Verbindung steht. */
let titelmarken = null;
let modell = (() => {
  const gespeichert = leseSpeicher();
  // Ein leerer Eintrag ist keiner (`lesen` behandelt ihn wie `null`).
  return gespeichert ? lesen(gespeichert) : frischeFlaeche();
})();

/**
 * Woran gerastet wird - eine Rasterstufe und drei Magnete, einzeln schaltbar.
 *
 * `stufe` ist `'auto'`, eine Teilung je Takt oder 0; dazu die drei Modellmagnete.
 */
let magnete = leseMagnete();

/**
 * Das Werkzeug in der Hand - `zeiger`, `klinge`, `schieben` oder `lupe`. Ein
 * Zustand der Sitzung und nirgends gemerkt: Jedes Laden beginnt mit dem Zeiger.
 * Geaendert wird er nur ueber `setzeWerkzeug`.
 */
let werkzeug = WERKZEUG_VORGABE;

/**
 * Welche Clips gewählt sind, und wo die Schnittmarke steht.
 *
 * Beides entsteht aus einem Klick. Wer einen Clip anklickt, wählt ihn und
 * setzt zugleich die Marke dorthin, wo er hingeklickt hat — geteilt wird genau da.
 */
const gewaehlt = new Set();

let auswahlAnker = null;

/**
 * Welche Zeiger halten gerade eine Geste auf der Flaeche?
 *
 * Sie zaehlt jede — Verschieben, Kante kuerzen, Pegel, Blende,
 * Spurhoehe, Auswahlrahmen. Eingetragen wird ein Zeiger an einer einzigen
 * Stelle, dem Fang-Hoerer `textauswahlSperren`, der vor allen anderen
 * laeuft.
 */
const gestenZeiger = new Set();

/** Wurde waehrend einer Geste ein Neubau verschluckt? Dann wird er nachgeholt. */
let neubauOffen = false;

/**
 * Die Vorschau der Spurhöhe beim Drehen mit Alt+Rad (`spurHoeheMitRad`).
 *
 * `ziel` ist die Höhe, die gerade im Bild steht und noch nicht im Modell — `null`,
 * wenn keine Vorschau läuft.
 */
const hoeheRad = { weg: 0, ziel: null, zeitgeber: 0 };

/**
 * Die Spuren füllen die freie Höhe.
 *
 * Acht Spuren zu 36 px liessen die untere Hälfte der Fläche leer. Solange niemand eine Höhe gewählt hat (alle stehen auf der
 * Vorgabe `SPUR_HOEHE_NEU`), teilen sie sich darum den Platz: 36 bis 88 px, ganze Pixel, neu gerechnet bei Fenstergröße, Zahl
 * der Spuren, Nahansicht, Piano-Roll und allem anderen, was der Fläche Höhe nimmt.
 */
const HOEHE_FUELLEN_MAX = 88;
const KOMPAKT_SCHLUESSEL = 'hades-schnitt-kompakt';
let kompaktGewaehlt = (() => { try { return localStorage.getItem(KOMPAKT_SCHLUESSEL) === 'ja'; } catch { return false; } })();
let fuellHoehe = SPUR_HOEHE_NEU;
let fuellZeitgeber = 0;

function merkeKompakt(an) {
  if (kompaktGewaehlt === an) return;
  kompaktGewaehlt = an;
  try {
    if (an) localStorage.setItem(KOMPAKT_SCHLUESSEL, 'ja');
    else localStorage.removeItem(KOMPAKT_SCHLUESSEL);
  } catch { /* nur diese Sitzung merkt es */ }
}

const alleAuf = (px, m = modell) => m.spuren.every((sp) => sp.hoehe === px);

/** Ob die Spuren gerade die Fläche füllen, statt eine gewählte Höhe zu haben. */
function fuellt() {
  return !kompaktGewaehlt && modell.spuren.length > 0 && alleAuf(SPUR_HOEHE_NEU);
}

/** Die Höhe, in der Spur `i` im Bild steht: die gewählte aus dem Modell oder die Füllhöhe. */
function sichtHoehe(i) {
  return fuellt() ? fuellHoehe : modell.spuren[i]?.hoehe ?? SPUR_HOEHE_VORGABE;
}

/**
 * Das Modell mit einer geänderten Höhe. Füllen die Spuren gerade die Fläche, werden die Höhen der übrigen dabei fest, wie sie
 * im Bild stehen.
 */
function mitSpurhoehe(i, px) {
  let m = modell;
  if (fuellt()) {
    for (let s = 0; s < m.spuren.length; s += 1) if (s !== i) m = spurSetzen(m, s, { hoehe: fuellHoehe }) ?? m;
  }
  const neu = spurSetzen(m, i, { hoehe: px });
  if (neu && alleAuf(SPUR_HOEHE_NEU, neu)) merkeKompakt(true);
  return neu;
}

/** Wie hoch eine Spur sein darf, damit alle zusammen die Fläche füllen und nichts rollt. */
function rechneFuellHoehe() {
  const n = modell.spuren.length;
  if (!n || !el.flaeche?.clientHeight) return fuellHoehe;
  const spuren = el.spuren.getBoundingClientRect();
  const oben = spuren.top - el.flaeche.getBoundingClientRect().top + el.flaeche.scrollTop - el.flaeche.clientTop;
  // Was in der Spurliste keine Spur ist: Musterspuren und die Knopfzeile „+ Spur“ (32 px, vor dem ersten Bau). Eine aufgeklappte
  // Automationsbahn zählt nicht dazu: Sonst schrumpften beim Aufklappen alle Spuren, der Kopf fiele in seine einzeilige Stufe,
  // und der eben gedrückte Knopf „A“ wäre weg.
  let daneben = spuren.height;
  const zeilen = el.spuren.querySelectorAll('.schnitt-spur, .schnitt-auto-reihe');
  for (const zeile of zeilen) daneben -= zeile.getBoundingClientRect().height;
  if (!zeilen.length) daneben = 32;
  // Der Leerhinweis steht in der Knopfzeile, in niedrigen Fenstern über den Spuren: Beides nimmt nichts. Gemessen wird er
  // trotzdem — bekommt er eine eigene Zeile, rollt die Fläche nicht.
  let leer = 0;
  if (el.leer && !el.leer.hidden) {
    const stil = getComputedStyle(el.leer);
    if (stil.position !== 'absolute') leer = el.leer.offsetHeight + parseFloat(stil.marginTop) + parseFloat(stil.marginBottom);
  }
  const frei = el.flaeche.clientHeight - oben - daneben - leer;
  return Math.max(SPUR_HOEHE_NEU, Math.min(HOEHE_FUELLEN_MAX, Math.floor(frei / n)));
}

/** Zieht die Füllhöhe nach, ohne eine Zeile neu zu bauen; die Wellenbilder folgen, sobald das Fenster steht. */
function fuelleHoehe() {
  if (!fuellt()) return;
  // Mitten in einer Geste bleibt die Zeile unter dem Zeiger, wie sie ist; der nachgeholte Neubau rechnet neu.
  if (gesteLaeuftJetzt()) { neubauOffen = true; return; }
  const hoehe = rechneFuellHoehe();
  if (hoehe === fuellHoehe) return;
  fuellHoehe = hoehe;
  for (const zeile of el.spuren.querySelectorAll('.schnitt-spur')) zeigeSpurHoehe(zeile, hoehe);
  uebersichtAnfordern();
  clearTimeout(fuellZeitgeber);
  fuellZeitgeber = setTimeout(() => zeichneSpuren(), 120);
}

/**
 * Der Zeitbereich: eine Auswahl aus Zeit — Anfang und Ende in Takten, über alle Spuren.
 *
 * `bereich` ist, was gilt (`{von, bis}` oder `null`); `zug` ist, was während eines Zugs im Bild steht und noch nicht
 * gilt (`{von, bis, art}`), sonst `null`. Zustand der Oberfläche wie die Auswahl und die Schleife: nicht im
 * Modell, nicht gesichert, nicht im Verlauf — nur die Taten darauf sind Schritte.
 */
const zeitbereich = { bereich: null, zug: null };

/**
 * Was eine Tat am Zeitbereich mit ihm selbst getan hat — je Schritt im Verlauf.
 *
 * Jeder andere Wechsel lässt ihn, wo er ist. Derselbe Vergleich wie `ohneEngineSchritt`: „steht die Fläche genau auf
 * diesem Text“.
 *
 * @type {Array<{vor: string, nach: string, vorher: {von: number, bis: number}|null,
 * nachher: {von: number, bis: number}|null, name: string}>}
 */
const zeitbereichSchritte = [];
const ZEITBEREICH_SCHRITTE_MAX = 32;

function gesteLaeuftJetzt() {
  // Der Zug an einem Automationspunkt zaehlt mit. Er laeuft nicht ueber
  // `textauswahlSperren`, weil er in einer eigenen Zeile neben der Spur stattfindet
  // — ohne diese Zeile ersetzte der naechste Statusbericht den Knopf unter dem
  // Zeiger, und der Zug waere tot.
  return gestenZeiger.size > 0 || automationZieht() || hoeheRad.ziel !== null;
}

/** Der Auswahlzustand, wie ihn `schnitt-auswahl.js` erwartet. */
function auswahlStand() {
  return { ids: [...gewaehlt], anker: auswahlAnker };
}

/**
 * Übernimmt einen Zustand aus `schnitt-auswahl.js` in die Menge.
 *
 * Viele Stellen in dieser Datei fragen `gewaehlt.has`, `gewaehlt.size` oder laufen
 * darüber. Der Zustand ist die Wahrheit, die Menge ist ihre Form hier.
 */
function setzeAuswahl(z) {
  gewaehlt.clear();
  for (const id of z.ids) gewaehlt.add(id);
  auswahlAnker = z.anker;
}

/** Der Anker der Auswahl — für alles, was genau einen Clip meint. */
function ersterGewaehlter() {
  if (typeof auswahlAnker === 'string' && gewaehlt.has(auswahlAnker)) return auswahlAnker;
  for (const id of gewaehlt) return id;
  return null;
}

/** Ist dieser Clip gewählt? Nimmt auch `null`/`undefined` entgegen. */
function istGewaehlt(id) {
  return typeof id === 'string' && gewaehlt.has(id);
}

/**
 * Eine zweite Wahl neben der der Clips, und die Clips gehen vor. Der Spurkopf hebt die Auswahl der Clips nie auf (wer
 * M drückt, will „teilen“ und „löschen“ nicht verlieren, siehe den Zeigerhörer der Fläche); solange Clips gewählt sind,
 * zeigt der Inspektor den Clip, und die Standzeile sagt es. Ein Klick auf einen Clip oder ins Leere der Fläche nimmt die
 * Spur wieder weg; Esc hebt zuerst die Auswahl der Clips auf, dann die der Spur.
 */
let gewaehlteSpur = null;

/** Zeigt die Wahl an den Köpfen, ohne sie neu zu bauen — ein Neubau zöge M, S oder den Fader unter dem Zeiger weg. */
function zeigeSpurwahl() {
  for (const kopf of el.spuren?.querySelectorAll('.schnitt-spur-kopf') ?? []) {
    const an = String(Number(kopf.closest('.schnitt-spur')?.dataset.spur) === gewaehlteSpur);
    if (kopf.dataset.gewaehlt !== an) kopf.dataset.gewaehlt = an;
  }
}

/** Wählt eine Spur: der Kopf zeigt es, der Inspektor zeigt ihren Kanalzug. */
function waehleSpur(i) {
  if (gewaehlteSpur === i) return;
  gewaehlteSpur = i;
  zeigeSpurwahl();
  zeigeInspektor();
  // Nur wo es etwas zu erklären gibt.
  if (gewaehlt.size && inspektorOffen()) {
    standZeile.hinweis = `Spur ${i + 1} gewählt — der Inspektor zeigt den gewählten Clip, Esc zeigt die Spur`;
  }
}

function spurWahlWeg() {
  if (gewaehlteSpur === null) return;
  gewaehlteSpur = null;
  zeigeSpurwahl();
  // Einen Atemzug später: Der Aufrufer wählt meist gleich einen Clip, und der Inspektor soll einmal zeigen, nicht zweimal.
  queueMicrotask(zeigeInspektor);
}

/**
 * Führt Fader, Zahl und Panorama im Kopf einer Spur nach, ohne ihn neu zu bauen — für die Vorschau aus dem
 * Inspektor. Derselbe Stand wie nach einem Zug am Kopf selbst: Wert, Beschriftung, `aria-valuetext`.
 */
function zeigeKopfwerte(i) {
  const kopf = el.spuren?.querySelector(`.schnitt-spur[data-spur="${i}"] .schnitt-spur-kopf`);
  const s = modell.spuren[i];
  if (!kopf || !s) return;
  const fader = kopf.querySelector('[data-rolle="fader"]');
  if (fader) {
    fader.value = String(s.db);
    fader.setAttribute('aria-valuetext', dbText(s.db));
  }
  const zahl = kopf.querySelector('.schnitt-spur-db');
  if (zahl) zahl.textContent = dbText(s.db);
  const pan = kopf.querySelector('[data-rolle="pan"]');
  if (pan) {
    pan.value = String(s.pan);
    pan.setAttribute('aria-valuetext', panGesprochen(s.pan));
  }
  const panWert = kopf.querySelector('.schnitt-spur-pan-wert');
  if (panWert) panWert.textContent = panText(s.pan);
  const huelle = kopf.querySelector('.schnitt-spur-pan');
  if (huelle) zeichneDrehregler([huelle]);
}

/** Wählt genau diesen einen — der Normalfall eines Klicks. */
function waehleNur(id) {
  gewaehlt.clear();
  auswahlAnker = null;
  if (typeof id === 'string' && id) {
    gewaehlt.add(id);
    auswahlAnker = id;
  }
}

/**
 * Leert die Auswahl — die eine Stelle, an der das geschieht.
 *
 * `gewaehlt.clear()` allein liesse den Anker auf einem Clip stehen, den
 * niemand mehr gewählt hat. `ersterGewaehlter()` fängt das zwar ab, aber
 * eine Wahrheit, die an zwei Stellen aufgeräumt werden muss, wird an einer
 * davon vergessen.
 */
function leereAuswahl() {
  gewaehlt.clear();
  auswahlAnker = null;
}

/**
 * Die Ziele jedes Befehls: die gewählten Clips, die es im Modell gibt, in der
 * Reihenfolge der Fläche.
 *
 * Auswahl = Hervorhebung = Befehlsziel heisst: eine Funktion, die alle fragen.
 */
function zielIds() {
  return modell.clips.filter((c) => gewaehlt.has(c.id)).map((c) => c.id);
}

/**
 * Wie man einen Clip zur Auswahl dazunimmt — aus der Tabelle der Gesten, nie von
 * Hand geschrieben.
 */
function dazuwaehlenSatz() {
  return `${auswahlGeste('umschalten').taste} nimmt einen dazu`;
}

/**
 * Der Wirkbereich des Teilens — sichtbar im Band, nicht gemerkt.
 *
 * `auswahl` (Vorgabe), `spur` oder `alle`; die Regeln stehen bei `teilenPlan` im
 * Modell. Er gehört der Sitzung und wird nicht gespeichert: Ein Schalter „alle
 * Spuren", der still an bliebe, wäre dieselbe Falle wie ein dauerhaftes Ripple
 * über alle Spuren — wer ihn vor drei Tagen gesetzt hat, teilt heute sein ganzes
 * Arrangement (vgl. `loescheMitNachruecken`).
 */
let teilWirkung = TEIL_WIRKUNGEN[0];

/**
 * Der letzte Schnitt, den S oder T ausgeführt hat: seine Stelle und die Kennungen seiner neuen
 * rechten Stücke — mehr nicht. Welche Nähte es dort gibt und wie sie klingen sollen, wird
 * jedes Mal aus der Fläche abgeleitet (`schnittHoerplan`). Gehört der Sitzung und fällt mit dem
 * Verlauf, wenn ein anderes Projekt die Fläche übernimmt.
 *
 * @type {{stelle: number, neue: string[]}|null}
 */
let letzterTeilschnitt = null;

/**
 * Wo geteilt wird — oder `null`, solange niemand hingeklickt hat.
 *
 * `null` und nicht `0`. Eine Null ist eine Stelle: Takt 0, der linke Rand.
 */
let marke = null;

/**
 * Die Bahn der Marke, oder `null`.
 */
let markeSpur = null;

function leseSpeicher() {
  try {
    return schnittFensterSpeicher.getItem(SCHLUESSEL);
  } catch {
    // Privater Modus. Dann eben mit der Vorgabe.
    return null;
  }
}

// ── Rückgängig / Wiederholen
//
// Jede dauerhafte Änderung geht durch `schreibeSpeicher()` — die Züge erst beim
// Ablegen, die Regler erst beim Loslassen. Genau dort liegt der Haken:
// Unterscheidet sich der neue Stand vom letzten, wandert der letzte in den
// Verlauf.
const VERLAUF_MAX = 100;
const verlauf = [];
let zukunft = [];
let letzterStand = null;
/**
 * Steht die Fläche genau auf diesem Text, ist ihr oberster Schritt kein Schritt der Engine, und Weg A (`naechsterSchritt`) gilt nicht — Strg+Z
 * geht lokal. Gesetzt vom Knopf, gelöscht mit dem Verlauf (`verlaufLeeren`); ein späterer Stand gleich diesem hat denselben obersten Schritt,
 * also stimmt der Vergleich. Hier oben deklariert, weil `verlaufLeeren` schon beim Laden des Moduls laufen kann (sonst ein Zugriff vor der
 * Deklaration).
 */
let ohneEngineSchritt = null;
let verlaufStill = false;

/**
 * `mitKopf`: ob die Änderung danach zum Abspielkopf geht (`nachziehen`). Nur das Behalten eines Live-Reglers sagt nein
 * — sein Wert ist dort schon, über `schnittBasisWerte`. Als Ereignishörer bekommt die Funktion ein Ereignis und geht
 * wie immer zum Kopf.
 */
function schreibeSpeicher(mitKopf = true) {
  const stand = schreiben(modell);
  if (!verlaufStill && letzterStand !== null && stand !== letzterStand) {
    verlauf.push(letzterStand);
    if (verlauf.length > VERLAUF_MAX) verlauf.shift();
    zukunft = [];
    // Das Band erst jetzt zeigen. `zeichne()` ruft `zeigeBand()`, bevor diese Funktion den
    // Eintrag anlegt.
    letzterStand = stand;
    zeigeBand();
  }
  letzterStand = stand;
  try {
    // Erst der Absender, dann der Inhalt. Ein anderes Fenster sieht die beiden
    // `storage`-Ereignisse in dieser Reihenfolge und weiss beim Inhalt schon, zu
    // welchem Projekt er gehoert.
    merkeInhaltsQuelle();
    schnittFensterSpeicher.setItem(SCHLUESSEL, stand);
  } catch {
    // siehe oben
  }
  // Und ab hier auch zur Engine: entprellt auf zwei Sekunden, und nur, wenn
  // ueberhaupt ein Projekt offen ist. Das ist eine Meldung — wer fragen will, ob
  // etwas aussteht, ruft `projektUngesichert()`.
  meldeAenderung();
  // Und zum Abspielkopf — hier und nirgends sonst.
  //
  // `schreibeSpeicher()` ist die Stelle, durch die laut dem Kommentar oben jede
  // dauerhafte Änderung geht — dann muss die Zusicherung „Änderung wirkt sofort"
  // auch hier hängen und nicht an einem von zwanzig Aufrufwegen.
  if (mitKopf !== false) nachziehen();
}

// ── Das Zeitformat des Lineals
//
// Eine Einstellung der Ansicht, kein Teil des Dokuments — wie die Taktweite und die Magnete.
const ZEITFORMAT_SCHLUESSEL = 'hades-schnitt-zeitformat';
let zeitformat = 'takte';
try {
  if (localStorage.getItem(ZEITFORMAT_SCHLUESSEL) === 'zeit') zeitformat = 'zeit';
} catch {
  // Privater Modus: dann gilt die Vorgabe, und die Wahl nur für diese Sitzung.
}

/** „0:08“, „1:05“, „0:07,2“ — Minuten, Sekunden, und die Zehntel nur, wo sie nicht null sind. */
function zeitText(sekunden) {
  const s = Math.max(0, Number(sekunden) || 0);
  const zehntel = Math.round(s * 10);
  const min = Math.floor(zehntel / 600);
  const rest = (zehntel - min * 600) / 10;
  const ganz = Math.floor(rest);
  const bruch = Math.round((rest - ganz) * 10);
  return `${min}:${String(ganz).padStart(2, '0')}${bruch ? `,${bruch}` : ''}`;
}

/** Stellt das Format ein, zeigt es an den Knöpfen und zeichnet das Lineal neu. */
function setzeZeitformat(format, merken = true) {
  zeitformat = format === 'zeit' ? 'zeit' : 'takte';
  for (const k of document.querySelectorAll('[data-zeitformat]')) {
    k.setAttribute('aria-pressed', String(k.dataset.zeitformat === zeitformat));
  }
  if (merken) {
    try {
      localStorage.setItem(ZEITFORMAT_SCHLUESSEL, zeitformat);
    } catch {
      // siehe oben
    }
  }
  zeichneLineal();
  standZeile.hinweis = zeitformat === 'zeit'
    ? 'Das Lineal zeigt Minuten und Sekunden — die Stellen im Dokument sind dieselben'
    : 'Das Lineal zeigt Takte';
}

function takte() {
  return Math.max(TAKTE_MIN, Math.ceil(dauerTakte(modell)) + TAKTE_LUFT);
}

/**
 * Zeichnet das Lineal.
 *
 * Die Zahl steht links am Strich, nicht mittig zwischen zwei Strichen:
 * Ein Takt beginnt an seinem Strich, und die Beschriftung gehört dorthin,
 * wo die Sache anfängt.
 */
function zeichneLineal() {
  const n = takte();
  const stuecke = [];
  const inZeit = zeitformat === 'zeit';
  for (let t = 0; t < n; t += 1) {
    // Die Beschriftung ist das Einzige, was das Format ändert: Takt 5 steht im Zeitformat als „0:08“, die Stelle ist dieselbe. Eine
    // Dauer, die nicht ganze Sekunden misst (133 bpm), nennt die Zehntel — gerundet wird nur die Anzeige.
    const beschriftung = inZeit ? zeitText(takteInSekunden(t, modell)) : String(t + 1);
    // Jeder vierte Takt trägt Gewicht — dieselbe Vierergruppe, in der auch
    // der Sequenzer zählt.
    //
    // Das Lineal trägt kein `aria-hidden`, weil die Marken darin liegen: Ein
    // fokussierbarer Knopf in einem `aria-hidden`-Baum ist für einen Screenreader ein
    // Ziel, das es nicht gibt.
    stuecke.push(
      `<span class="schnitt-takt" aria-hidden="true" data-schwer="${t % 4 === 0}">${beschriftung}</span>`,
    );
  }
  el.lineal.dataset.format = zeitformat;
  // Der Fokus am Zeitbereich überlebt den Neubau. Die Zeile darunter wirft alle Kinder des Lineals hinaus — auch
  // das Band mit Reiter und Kanten —, und zwei Zeilen später hängt es wieder darin: dasselbe Element, aber der Fokus
  // ist an `body` gefallen.
  const bereichFokus = el.zeitbereichBand && document.activeElement instanceof HTMLElement
    && el.zeitbereichBand.contains(document.activeElement) ? document.activeElement : null;
  el.lineal.innerHTML = stuecke.join('');
  // Welche Kästen ihre Zahl zeigen, hängt an der Taktweite — nach jedem Bau
  // neu, und bei jedem Zoomschritt, der die Stufe wechselt (`zeigeTeilung`).
  beschrifteLineal();
  zeichneMarken();
  // Das Band des Zeitbereichs vor den beiden Köpfen: Sie liegen im Bild darüber.
  if (el.zeitbereichBand) el.lineal.append(el.zeitbereichBand);
  // Nur, solange ein Bereich gilt: Ist er mit der Tat vergangen (Zeit herausnehmen), geht der Fokus an die Fläche —
  // ein Griff, der gleich verschwindet, hielte ihn keinen Augenblick, und an `body` hört keine Pfeiltaste zu.
  if (bereichFokus) {
    if (zeitbereich.bereich) bereichFokus.focus({ preventScroll: true });
    else flaecheFokussieren();
  }
  if (el.kopfMarke) el.lineal.append(el.kopfMarke);
  if (el.stelleKopf) el.lineal.append(el.stelleKopf);
  // Die Schleifenleiste ist genau so breit wie das Lineal.
  if (el.loopLeiste) el.loopLeiste.style.width = `calc(${n} * var(--takt))`;
  // Und das Regionenband ebenso, aus demselben Grund.
  if (el.regionenBand) el.regionenBand.style.width = `calc(${n} * var(--takt))`;
  zeigeSchleife();
  zeichneRegionen();
}

/**
 * Die Marken als Fähnchen im Lineal.
 *
 * Ein Knopf und kein Strich. Ein Strich wäre nicht anklickbar, nicht antabbar
 * und hätte keinen Ort für den Namen; ein Knopf springt beim Klick dorthin, sagt
 * beim Vorlesen, wie er heisst, und trägt den Strich als linke Kante.
 */
function zeichneMarken() {
  for (const k of modell.marken ?? []) {
    const fahne = document.createElement('button');
    fahne.type = 'button';
    fahne.className = 'schnitt-marken-fahne';
    fahne.dataset.takt = String(k.takt);
    fahne.style.left = `calc(${k.takt} * var(--takt))`;
    fahne.textContent = k.name || '';
    const wo = `Takt ${taktText(k.takt + 1)}`;
    fahne.setAttribute('aria-label', k.name ? `Marke ${k.name}, ${wo}` : `Marke bei ${wo}`);
    // `pointerdown` und nicht `click`: Das Lineal hört selbst auf den Klick und setzte
    // den Kopf sonst ein zweites Mal, auf die Stelle unter dem Zeiger.
    fahne.addEventListener('pointerdown', (e) => {
      e.stopPropagation();
      e.preventDefault();
      springe(k.takt);
    });
    fahne.addEventListener('click', (e) => e.stopPropagation());
    fahne.addEventListener('dblclick', (e) => {
      e.stopPropagation();
      benenneMarke(k.takt);
    });
    el.lineal.append(fahne);
  }
}

/**
 * Benennt die Marke an dieser Stelle — mit einem Feld an Ort und Stelle.
 *
 * Kein `prompt()`. Der Browser bringt einen mit, und er ist der bequemste Weg
 * zu einem Dialog, der aussieht wie aus einem fremden Programm, den Ablauf anhält
 * und in manchen Einbettungen gar nicht erscheint.
 */
function benenneMarke(takt) {
  const fahne = el.lineal?.querySelector(`.schnitt-marken-fahne[data-takt="${takt}"]`);
  if (!fahne) return;
  const k = (modell.marken ?? []).find((x) => x.takt === takt);
  if (!k) return;
  const feld = document.createElement('input');
  feld.type = 'text';
  feld.className = 'schnitt-marken-feld';
  feld.value = k.name;
  feld.maxLength = MARKE_NAME_MAX;
  feld.setAttribute('aria-label', `Name der Marke bei Takt ${taktText(takt + 1)}`);
  feld.style.left = fahne.style.left;
  let fertig = false;
  const schliesse = (uebernehmen) => {
    if (fertig) return;
    fertig = true;
    const wort = feld.value;
    feld.remove();
    if (uebernehmen) aendere(markeBenennen(modell, takt, wort));
    else zeichne();
  };
  feld.addEventListener('keydown', (e) => {
    // Die Tasten dieser Fläche gelten hier nicht — wer tippt, teilt nicht.
    e.stopPropagation();
    if (e.key === 'Enter') { e.preventDefault(); schliesse(true); }
    if (e.key === 'Escape') { e.preventDefault(); schliesse(false); }
  });
  feld.addEventListener('blur', () => schliesse(true));
  fahne.after(feld);
  feld.focus();
  feld.select();
}

// ── Das Regionenband
//
// Eine Region ist eine Strecke mit einem Namen — der Unterschied zur
// Marke (ein Punkt), zur Schleife (ein Transportzustand, den es einmal gibt
// und der nicht gesichert wird) und zur Auswahl (die Kanten der Clips, nicht
// den Abschnitt: Ein Refrain, der mit zwei Takten Stille beginnt, fängt für
// die Auswahl zwei Takte zu spät an).
//
// Das Band ist eine eigene Bahn zwischen Übersicht und Schleifenleiste.
el.regionenBand = document.getElementById('schnitt-regionen');

/** Was gerade am Band gezogen wird — sonst `art: null`. */
const regionZug = {
  art: null, // 'neu' | 'ganz' | 'links' | 'rechts'
  von: 0, // vonTakt der angefassten Region
  start: null, // ihre Strecke beim Anfassen
  anker: 0, // Takt beim Anfassen
  jetzt: 0,
  bewegt: false,
  knopf: null, // ihr DOM-Knopf, damit der Zug live sichtbar ist
  vorschau: null, // das gestrichelte Rechteck beim Anlegen
};

/** Der Takt unter dem Zeiger im Band — gerastet wie überall, Alt hebt auf. */
function taktImBand(e) {
  const rand = el.regionenBand.getBoundingClientRect();
  const roh = Math.max(0, (e.clientX - rand.left) / taktBreite());
  if (e.altKey) return Math.max(0, raste(roh, 0));
  return Math.max(0, rasteAuf(roh, magnete, schnappstellen(modell, magnete)));
}

/**
 * Setzt Ort und Breite eines Bandkindes.
 *
 * In `calc(… * var(--takt))` und nicht in Pixeln. Der Schleifenbogen rechnet
 * in Pixeln und steht nach einem Zoomschritt so lange daneben, bis der nächste
 * Statusbericht ihn richtigstellt — zehnmal je Sekunde, also unsichtbar.
 */
function legeAufTakte(element, vonTakt, bisTakt) {
  element.style.left = `calc(${vonTakt} * var(--takt))`;
  element.style.width = `calc(${Math.max(0, bisTakt - vonTakt)} * var(--takt))`;
}

/** Die Clips, die in diese Region hineinragen. */
function clipsInRegion(r) {
  return modell.clips.filter(
    (c) => c.startTakt < r.bisTakt && c.startTakt + c.laengeTakte > r.vonTakt,
  );
}

/**
 * Zeichnet die Regionen als Knöpfe.
 *
 * Knöpfe und keine Rechtecke — dieselbe Antwort wie bei den Marken: Ein
 * Rechteck wäre nicht anklickbar, nicht antabbar und hätte keinen Ort für
 * den Namen.
 */
function zeichneRegionen() {
  const band = el.regionenBand;
  if (!band) return;
  band.textContent = '';
  for (const r of modell.regionen ?? []) {
    const knopf = document.createElement('button');
    knopf.type = 'button';
    knopf.className = 'schnitt-region';
    knopf.dataset.von = String(r.vonTakt);
    legeAufTakte(knopf, r.vonTakt, r.bisTakt);
    knopf.textContent = r.name;
    const wo = `Takt ${taktText(r.vonTakt + 1)} bis ${taktText(r.bisTakt + 1)}`;
    knopf.setAttribute('aria-label', `Region ${r.name}, ${wo}`);
    for (const seite of ['links', 'rechts']) {
      const griff = document.createElement('span');
      griff.className = 'schnitt-region-griff';
      griff.dataset.seite = seite;
      // `aria-hidden`: Der Knopf sagt in seinem Label schon alles; ein
      // zweites Ziel im Vorlesebaum wäre eine Stelle ohne eigene Auskunft.
      griff.setAttribute('aria-hidden', 'true');
      knopf.append(griff);
    }
    knopf.addEventListener('dblclick', (e) => {
      e.stopPropagation();
      benenneRegion(r.vonTakt);
    });
    // `Entf` wirkt auf dem Knopf, nicht global. Global ist die Taste schon zweimal
    // vergeben (Clip löschen, Ripple-Delete); eine dritte Bedeutung, die davon
    // abhinge, wo der Kopf gerade steht, wäre eine zu viel.
    knopf.addEventListener('keydown', (e) => {
      if (e.key !== 'Delete' && e.key !== 'Backspace') return;
      e.preventDefault();
      e.stopPropagation();
      aendere(regionWeg(modell, r.vonTakt));
      standZeile.hinweis = `Region "${r.name}" weg`;
      el.regionenBand?.querySelector('.schnitt-region')?.focus();
    });
    band.append(knopf);
  }
}

/**
 * Ein Klick auf die Region: an ihren Anfang springen und ihre Clips wählen.
 *
 * Beides zusammen, und daraus folgt die Wirkung von `L` ohne einen zweiten
 * Auswahlzustand. Der Kopf steht danach in der Region, also nimmt `L` genau ihre
 * Grenzen — nicht die Kanten ihrer Clips.
 */
function regionAnfassen(r) {
  setzeAuswahl(auswahlMarquee(auswahlLeeren(), clipsInRegion(r).map((c) => c.id), {}));
  zeigeAuswahl();
  springe(r.vonTakt);
  const anzahl = clipsInRegion(r).length;
  standZeile.hinweis = `Region "${r.name}" — ${anzahl} ${anzahl === 1 ? 'Clip' : 'Clips'} gewählt, L schleift sie`;
}

/**
 * Benennt die Region an dieser Stelle — mit einem Feld an Ort und Stelle.
 *
 * Kein `prompt()`, aus demselben Grund wie bei `benenneMarke`: Ein fremder Dialog
 * hält den Ablauf an und erscheint in mancher Einbettung gar nicht.
 */
function benenneRegion(vonTakt) {
  const knopf = el.regionenBand?.querySelector(`.schnitt-region[data-von="${vonTakt}"]`);
  if (!knopf) return;
  const r = (modell.regionen ?? []).find((x) => x.vonTakt === vonTakt);
  if (!r) return;
  const feld = document.createElement('input');
  feld.type = 'text';
  feld.className = 'schnitt-region-feld';
  feld.value = r.name;
  feld.maxLength = REGION_NAME_MAX;
  feld.setAttribute('aria-label', `Name der Region ab Takt ${taktText(vonTakt + 1)}`);
  feld.style.left = knopf.style.left;
  let fertig = false;
  const schliesse = (uebernehmen) => {
    if (fertig) return;
    fertig = true;
    const wort = feld.value;
    feld.remove();
    // Ein leerer Name wird nicht übernommen, sondern lässt den alten
    // stehen: `regionBenennen` liefert dafür `null`, und `aendere`
    // verschluckt das still. Ein leerer Kasten im Band sagt nichts.
    if (uebernehmen) aendere(regionBenennen(modell, vonTakt, wort));
    else zeichne();
  };
  feld.addEventListener('keydown', (e) => {
    e.stopPropagation();
    if (e.key === 'Enter') { e.preventDefault(); schliesse(true); }
    if (e.key === 'Escape') { e.preventDefault(); schliesse(false); }
  });
  feld.addEventListener('blur', () => schliesse(true));
  knopf.after(feld);
  feld.focus();
  feld.select();
}

el.regionenBand?.addEventListener('pointerdown', (e) => {
  if (e.button !== 0) return;
  const ziel = e.target instanceof Element ? e.target : null;
  const knopf = ziel?.closest('.schnitt-region');
  const griff = ziel?.closest('.schnitt-region-griff');
  e.preventDefault();
  el.regionenBand.setPointerCapture(e.pointerId);
  const t = taktImBand(e);
  regionZug.anker = t;
  regionZug.jetzt = t;
  regionZug.bewegt = false;
  regionZug.knopf = knopf ?? null;
  if (knopf) {
    const von = Number(knopf.dataset.von);
    const r = (modell.regionen ?? []).find((x) => x.vonTakt === von);
    if (!r) { regionZug.art = null; return; }
    regionZug.art = griff ? griff.dataset.seite : 'ganz';
    regionZug.von = von;
    regionZug.start = { vonTakt: r.vonTakt, bisTakt: r.bisTakt };
    knopf.dataset.zieht = 'true';
    return;
  }
  regionZug.art = 'neu';
  regionZug.start = null;
  const vorschau = document.createElement('div');
  vorschau.className = 'schnitt-region-zug';
  legeAufTakte(vorschau, t, t);
  el.regionenBand.append(vorschau);
  regionZug.vorschau = vorschau;
});

/** Wohin der laufende Zug die Strecke legt — ohne das Modell anzufassen. */
function regionZugStrecke() {
  if (regionZug.art === 'neu') {
    return {
      vonTakt: Math.min(regionZug.anker, regionZug.jetzt),
      bisTakt: Math.max(regionZug.anker, regionZug.jetzt),
    };
  }
  const s = regionZug.start;
  if (!s) return null;
  if (regionZug.art === 'links') {
    return { vonTakt: Math.min(regionZug.jetzt, s.bisTakt), bisTakt: s.bisTakt };
  }
  if (regionZug.art === 'rechts') {
    return { vonTakt: s.vonTakt, bisTakt: Math.max(regionZug.jetzt, s.vonTakt) };
  }
  // Die ganze Region: beide Kanten um dieselbe Strecke, Länge bleibt.
  const weg = raste(regionZug.jetzt - regionZug.anker, 0);
  const von = Math.max(0, raste(s.vonTakt + weg, 0));
  return { vonTakt: von, bisTakt: raste(von + (s.bisTakt - s.vonTakt), 0) };
}

el.regionenBand?.addEventListener('pointermove', (e) => {
  if (!regionZug.art) return;
  const t = taktImBand(e);
  if (t !== regionZug.jetzt) regionZug.bewegt = true;
  regionZug.jetzt = t;
  const strecke = regionZugStrecke();
  if (!strecke) return;
  const wohin = regionZug.art === 'neu' ? regionZug.vorschau : regionZug.knopf;
  if (wohin) legeAufTakte(wohin, strecke.vonTakt, strecke.bisTakt);
});

el.regionenBand?.addEventListener('pointerup', (e) => {
  if (!regionZug.art) return;
  const art = regionZug.art;
  const strecke = regionZugStrecke();
  regionZug.art = null;
  regionZug.vorschau?.remove();
  regionZug.vorschau = null;
  if (regionZug.knopf) delete regionZug.knopf.dataset.zieht;
  // Den Knopf loslassen, nicht nur sein Attribut. `zeichne()` baut das Band neu.
  regionZug.knopf = null;
  el.regionenBand.releasePointerCapture(e.pointerId);

  if (art === 'neu') {
    // Ein Klick ohne Zug ist kein Bereich — er tut nichts. Einen Abschnitt
    // aus einem Klick zu erfinden wäre geraten.
    if (!strecke || strecke.bisTakt - strecke.vonTakt < REGION_MIN_TAKTE) {
      zeichne();
      return;
    }
    // `zeichne()` zuerst, dann die Meldung. Umgekehrt herum wäre sie sofort wieder
    // weg: `zeichne()` ruft `zeichneStand()`, und das schreibt „N Clips, M Takte" in
    // dieselbe Zeile.
    const klage = regionKlage(modell, strecke.vonTakt, strecke.bisTakt);
    if (klage) {
      zeichne();
      standZeile.hinweis = `Hier geht keine Region: ${klage}`;
      return;
    }
    const neu = regionSetzen(modell, strecke.vonTakt, strecke.bisTakt);
    if (!neu) {
      zeichne();
      standZeile.hinweis = 'Die Fläche trägt keine weitere Region';
      return;
    }
    aendere(neu);
    benenneRegion(strecke.vonTakt);
    return;
  }

  const r = (modell.regionen ?? []).find((x) => x.vonTakt === regionZug.von);
  if (!r) { zeichne(); return; }
  // Ein Klick ohne Zug ist ein Klick: hinspringen und die Clips wählen.
  if (!regionZug.bewegt) {
    zeichne();
    regionAnfassen(r);
    return;
  }
  const klage = strecke ? regionKlage(modell, strecke.vonTakt, strecke.bisTakt, r.vonTakt) : 'kein Zug';
  if (klage) {
    // Abgelehnt und nicht geklemmt. `zeichne()` stellt die Kachel an ihren alten
    // Ort zurück.
    zeichne();
    standZeile.hinweis = `Geht nicht: ${klage}`;
    return;
  }
  const neu = regionKanten(modell, r.vonTakt, strecke.vonTakt, strecke.bisTakt);
  if (!neu) { zeichne(); return; }
  aendere(neu);
});

el.regionenBand?.addEventListener('pointercancel', () => {
  regionZug.art = null;
  regionZug.vorschau?.remove();
  regionZug.vorschau = null;
  if (regionZug.knopf) delete regionZug.knopf.dataset.zieht;
  regionZug.knopf = null;
  zeichne();
});

/**
 * `R`: eine Region über die gewählten Clips.
 *
 * Von der linken Kante der ersten bis zur rechten der letzten — dieselbe
 * Spanne, die `zoomeAufAuswahl` und `L` benutzen. Danach steht das
 * Namensfeld offen; wer Esc drückt, behält „Region N".
 */
function regionAusAuswahl() {
  const b = auswahlBereich();
  if (!b) {
    standZeile.hinweis = 'Erst Clips wählen — R legt die Region über die Auswahl';
    return;
  }
  const klage = regionKlage(modell, b.vonTakt, b.bisTakt);
  if (klage) {
    standZeile.hinweis = `Hier geht keine Region: ${klage}`;
    return;
  }
  const neu = regionSetzen(modell, b.vonTakt, b.bisTakt);
  if (!neu) {
    standZeile.hinweis = 'Die Fläche trägt keine weitere Region';
    return;
  }
  aendere(neu);
  benenneRegion(b.vonTakt);
}

/**
 * `Umschalt`+`R`: eine Region zwischen den beiden Marken um den Kopf.
 */
function regionAusMarken() {
  const t = befehlsStelle()?.takt ?? null;
  if (t === null) {
    standZeile.hinweis = 'Keine Stelle — erst abspielen oder in eine Spur klicken';
    return;
  }
  const marken = modell.marken ?? [];
  const eps = 1e-6;
  let vor = null;
  for (const k of marken) if (k.takt <= t + eps) vor = k;
  const nach = marken.find((k) => k.takt > t + eps);
  if (!vor || !nach) {
    standZeile.hinweis = 'Dafür braucht es eine Marke vor und eine nach dem Kopf';
    return;
  }
  const klage = regionKlage(modell, vor.takt, nach.takt);
  if (klage) {
    standZeile.hinweis = `Hier geht keine Region: ${klage}`;
    return;
  }
  const neu = regionSetzen(modell, vor.takt, nach.takt, vor.name);
  if (!neu) {
    standZeile.hinweis = 'Die Fläche trägt keine weitere Region';
    return;
  }
  aendere(neu);
  benenneRegion(vor.takt);
}

/**
 * Übernimmt ein neues Modell, zeichnet und sichert.
 *
 * `null` heisst „das Modell hat abgelehnt" und wird still verschluckt: Die
 * Spurfunktionen liefern es nur für eine Spur, die es gar nicht gibt.
 */
function aendere(neu, spurenErhalten = false) {
  if (!neu) return;
  quellenwechselImModell(modell, neu);
  modell = neu;
  zeichne(spurenErhalten ? 'schalter' : null);
  // `schreibeSpeicher()` zieht selbst nach.
  schreibeSpeicher();
}

/**
 * Wo im Spurkopf der Fokus gerade steht — Spurnummer und Rolle.
 *
 * Ohne das ist jeder Kopfknopf nach einem Klick unbedienbar. `zeichneSpuren()`
 * baut jede Zeile neu; das alte Element verlässt das Dokument, und der Fokus fällt
 * an `body`.
 */
function kopfFokus() {
  const a = document.activeElement;
  const kopf = a instanceof Element ? a.closest('.schnitt-spur-kopf') : null;
  if (!kopf || !(a instanceof HTMLElement) || !a.dataset.rolle) return null;
  const spur = kopf.closest('.schnitt-spur')?.dataset.spur;
  return spur === undefined ? null : { spur, rolle: a.dataset.rolle };
}

function stelleKopfFokusHer(wo) {
  const ziel = el.spuren?.querySelector(
    `.schnitt-spur[data-spur="${wo.spur}"] [data-rolle="${wo.rolle}"]`,
  );
  if (ziel instanceof HTMLElement) ziel.focus({ preventScroll: true });
}

/**
 * Dasselbe für die Knopfzeile unter den Spuren.
 *
 * Sie braucht eine eigene Fassung, weil sie kein Spurkopf ist und
 * keine Spurnummer hat — `kopfFokus()` liefert für sie `null`, und ohne
 * das hier fiele der Fokus nach jedem `+ Spur` auf die gewählte Kachel.
 * Wer zwei Spuren anlegen will, müsste sich nach der ersten neu dorthin
 * tabben.
 */
function zahlFokus() {
  const a = document.activeElement;
  if (!(a instanceof HTMLElement) || !a.closest('.schnitt-spurzahl')) return null;
  return a.dataset.rolle ?? null;
}

/**
 * Setzt ihn zurück — und weicht aus, wenn das Ziel gesperrt ist.
 *
 * Wer die vorletzte Spur wegnimmt, sperrt damit den Minusknopf (eine
 * Spur muss bleiben). Der Fokus auf einem gesperrten Knopf wäre eine
 * Sackgasse, also geht er auf den Nachbarn.
 */
function stelleZahlFokusHer(rolle) {
  const zeile = el.spuren?.querySelector('.schnitt-spurzahl');
  if (!zeile) return;
  const ziel = zeile.querySelector(`[data-rolle="${rolle}"]:not(:disabled)`)
    ?? zeile.querySelector('button:not(:disabled)');
  // `preventScroll` aus demselben Grund wie bei `fokussiereGewaehlten`: Diese Rückgabe läuft nach jedem Neubau.
  if (ziel instanceof HTMLElement) ziel.focus({ preventScroll: true });
}

/**
 * Baut einen Schalter für den Spurkopf — M oder S.
 *
 * Der Zustand hängt an `aria-pressed`, und das ist kein Beiwerk: Es ist
 * zugleich die Ansage an einen Screenreader und der Haken, an dem die
 * CSS-Regel für „gefüllt und fett" hängt. Ein zweites Attribut daneben
 * wäre eine zweite Wahrheit über denselben Zustand.
 */
function baueSchalter(zeichen, klasse, rolle, an, beschriftung, beiKlick) {
  const knopf = document.createElement('button');
  knopf.type = 'button';
  knopf.className = `schnitt-ms ${klasse}`;
  knopf.dataset.rolle = rolle;
  knopf.textContent = zeichen;
  knopf.setAttribute('aria-pressed', String(an));
  knopf.setAttribute('aria-label', beschriftung);
  knopf.addEventListener('click', beiKlick);
  return knopf;
}

/**
 * Wie ein Panoramawert abgelesen wird — kurz für das Auge.
 *
 * `Mitte` und nicht `0`. Die Mitte ist eine Stellung und keine Zahl; wer eine
 * 0 liest, sucht nach der Einheit.
 */
function panText(pan) {
  const p = Math.round(pan * 100);
  if (p === 0) return 'Mitte\u2060\u2060'; // schmal: im Englischen „C“
  return p < 0 ? `L ${-p}` : `R ${p}`;
}

/** Dasselbe zum Vorlesen — ganze Wörter statt einer Abkürzung. */
function panGesprochen(pan) {
  const p = Math.round(pan * 100);
  if (p === 0) return 'Mitte';
  return p < 0 ? `links ${-p}` : `rechts ${p}`;
}

/**
 * Welche Klappen gerade offen stehen — Spurnummern.
 *
 * Ansicht, nicht Fläche. `zeichneSpuren()` baut jeden Kopf neu; ohne dieses
 * Gedächtnis schnappte die Klappe bei jeder Modelländerung zu, also bei jedem
 * Reglerzug darin.
 */
const eqOffen = new Set();

/** Die drei Bänder der Spurkette, in der Reihenfolge des Isolators. */
const EQ_BAENDER = [['tief', 'Tief'], ['mitte', 'Mitte\u2060'], ['hoch', 'Hoch']];

/** Die vier Filterarten, wie sie auf der Frontplatte stehen. */
const EQ_ARTEN = [['sweep', 'Sweep'], ['lp', 'LP'], ['hp', 'HP'], ['bp', 'BP']];

/**
 * Die Klappe „EQ + Filter" im Spurkopf.
 *
 * Bauart wie am Sequenzer: drei Bandregler mit Kill, ein Filterregler mit
 * Typwahl, zugeklappt per Vorgabe. Dieselben Klassen aus `index.css`
 * (`.seq-zug-band`, `.seq-zug-regler`, `.seq-zug-kill`, `.seq-zug-typ`) — ein
 * eigener Stil für denselben Griff wäre eine zweite Sprache für dieselbe Sache.
 */
function baueKette(i, spur) {
  const zug = document.createElement('details');
  zug.className = 'schnitt-spur-eq';
  zug.open = eqOffen.has(i);
  zug.addEventListener('toggle', () => {
    if (zug.open) eqOffen.add(i);
    else eqOffen.delete(i);
  });

  const griff = document.createElement('summary');
  griff.className = 'schnitt-spur-eq-griff';
  griff.dataset.rolle = 'eq';
  griff.textContent = 'EQ';
  zug.append(griff);

  // Der Punkt am Griff, und er ist kein Zierrat. Die Klappe ist zu per Vorgabe.
  const zeigeMarke = () => {
    const gestellt = !ketteNeutral(modell.spuren[i]?.kette);
    zug.dataset.gestellt = String(gestellt);
    const text = `Isolator und Filter der Spur ${i + 1}`
      + (gestellt ? ' — gestellt' : ' — neutral')
      // Eine eingefrorene Spur: Die Kette steckt im Stem.
      + (spurEingefroren(modell, i) ? ', eingefroren — steckt im Stem' : '');
    griff.setAttribute('aria-label', text);
  };
  zeigeMarke();

  const feld = document.createElement('div');
  feld.className = 'seq-zug-feld schnitt-spur-eq-feld';

  /** Setzt einen Teil der Kette — ohne Neuzeichnen, siehe oben. */
  const setze = (teil) => {
    const neu = spurKette(modell, i, teil);
    if (!neu) return;
    modell = neu;
    zeigeMarke();
  };

  for (const [schluessel, name] of EQ_BAENDER) {
    const kasten = document.createElement('div');
    kasten.className = 'seq-zug-band';
    const schild = document.createElement('span');
    schild.className = 'seq-zug-schild';
    schild.textContent = name;
    kasten.append(schild);

    // Tausendstel als ganze Zahlen, wie am Sequenzer: Die Rastung des
    // Mausrads richtet sich an `step` aus, und ein `step="0.001"` haette
    // sie verloren.
    const regler = document.createElement('input');
    regler.type = 'range';
    regler.className = 'schieber seq-zug-regler';
    regler.min = '0';
    regler.max = '1000';
    regler.step = '1';
    regler.value = String(Math.round(spur.kette.isolator[schluessel] * 1000));
    regler.dataset.rolle = `eq-${schluessel}`;
    regler.setAttribute('aria-label', `${name}band der Spur ${i + 1}`);

    const kill = document.createElement('button');
    kill.type = 'button';
    kill.className = 'seq-zug-kill';
    kill.textContent = 'Kill';
    kill.dataset.rolle = `kill-${schluessel}`;
    kill.setAttribute('aria-label', `${name}band der Spur ${i + 1} abschalten`);

    // Der Screenreader soll „Kill" oder „−40 %" sagen, nicht „370".
    // Ohne `aria-valuetext` liest er die nackte Tausendstelzahl vor.
    const beschrifte = (u) => {
      const text = u === 0 ? 'Kill' : `${Math.round(u * 200 - 100)} %`;
      regler.setAttribute('aria-valuetext', text);
      kill.setAttribute('aria-pressed', String(u === 0));
    };
    beschrifte(spur.kette.isolator[schluessel]);

    // Hören beim Ziehen, Behalten beim Loslassen: die ganze Kette der Spur, aus dem Modell gelesen.
    const bandZug = () => spurLive(`spur-${i}-kette-${schluessel}`, regler, () => ({ spur: i, kette: modell.spuren[i]?.kette }));
    const stelle = (u, sichern) => {
      regler.value = String(Math.round(u * 1000));
      setze({ isolator: { [schluessel]: u } });
      beschrifte(u);
      if (sichern) bandZug().ende(u);
    };
    regler.addEventListener('input', () => {
      const u = Number(regler.value) / 1000;
      setze({ isolator: { [schluessel]: u } });
      beschrifte(u);
      bandZug().wert(u);
    });
    // Zweimal gesichert, wie beim Panorama: ueber die Tastatur kommt
    // `change`, beim Ziehen mit der Maus nicht immer. Der Zug behält einen Wert nur einmal.
    const bandEnde = () => bandZug().ende(Number(regler.value) / 1000);
    regler.addEventListener('change', bandEnde);
    regler.addEventListener('pointerup', bandEnde);
    regler.addEventListener('dblclick', () => stelle(BAND_NEUTRAL, true));
    kill.addEventListener('click', () => {
      stelle(Number(regler.value) === 0 ? BAND_NEUTRAL : 0, true);
    });

    kasten.append(regler, kill);
    feld.append(kasten);
  }

  // Der Filter: derselbe Griff wie am Deck, Mitte neutral.
  const filterkasten = document.createElement('div');
  filterkasten.className = 'seq-zug-band';
  const filterschild = document.createElement('span');
  filterschild.className = 'seq-zug-schild';
  filterschild.textContent = 'Filter';
  filterkasten.append(filterschild);

  const filter = document.createElement('input');
  filter.type = 'range';
  filter.className = 'schieber schieber-mitte seq-zug-regler';
  filter.min = '-1000';
  filter.max = '1000';
  filter.step = '1';
  filter.value = String(Math.round(spur.kette.filter.wert * 1000));
  filter.dataset.rolle = 'eq-filter';
  filter.setAttribute('aria-label', `Filter der Spur ${i + 1}`);

  const typ = document.createElement('select');
  typ.className = 'seq-zug-typ';
  typ.dataset.rolle = 'eq-typ';
  typ.setAttribute('aria-label', `Filterart der Spur ${i + 1}`);
  for (const [wert, text] of EQ_ARTEN) {
    const wahl = document.createElement('option');
    wahl.value = wert;
    wahl.textContent = text;
    typ.append(wahl);
  }
  typ.value = FILTER_ARTEN.includes(spur.kette.filter.art) ? spur.kette.filter.art : 'sweep';

  const beschrifteFilter = (u) => {
    const text = Math.abs(u) < 0.02 && typ.value === 'sweep'
      ? 'neutral'
      : `${Math.round(u * 100)} %`;
    filter.setAttribute('aria-valuetext', text);
  };
  beschrifteFilter(spur.kette.filter.wert);

  // Die Filterfahrt hört man beim Ziehen — derselbe Zug wie an den Bändern, eigener Schlüssel.
  const filterZug = () => spurLive(`spur-${i}-kette-filter`, filter, () => ({ spur: i, kette: modell.spuren[i]?.kette }));
  filter.addEventListener('input', () => {
    const u = Number(filter.value) / 1000;
    setze({ filter: { wert: u } });
    beschrifteFilter(u);
    filterZug().wert(u);
  });
  const filterEnde = () => filterZug().ende(Number(filter.value) / 1000);
  filter.addEventListener('change', filterEnde);
  filter.addEventListener('pointerup', filterEnde);
  filter.addEventListener('dblclick', () => {
    filter.value = '0';
    setze({ filter: { wert: 0 } });
    beschrifteFilter(0);
    filterZug().ende(0);
  });
  typ.addEventListener('change', () => {
    setze({ filter: { art: typ.value } });
    beschrifteFilter(Number(filter.value) / 1000);
    spurLive(`spur-${i}-kette-typ`, typ, () => ({ spur: i, kette: modell.spuren[i]?.kette })).ende(typ.value);
  });

  filterkasten.append(filter, typ);
  feld.append(filterkasten);
  zug.append(feld);

  // Eine eingefrorene Spur: Die Kette steckt im Stem. Die Engine nimmt für die Spur die neutrale Stufe — ein
  // Zug an diesen Reglern klänge nicht, und nach dem Auftauen gälte er auf einmal für die Originale.
  if (spurEingefroren(modell, i)) {
    zug.dataset.unwirksam = 'ja';
    const hinweis = document.createElement('p');
    hinweis.className = 'schnitt-spur-eq-hinweis';
    hinweis.textContent = eingefrorenReglerSatz(modell, i);
    feld.prepend(hinweis);
    for (const bedienelement of feld.querySelectorAll('input, button, select')) bedienelement.disabled = true;
  }
  return zug;
}

/**
 * Welche Stufe der Spurkopf zeigt: `klein` bis 60 px (eine Zeile: Streifen, Nummer, Name, M, S), `mittel` bis 95 px (zwei
 * Zeilen, dazu Fader, Pan, EQ und Automation), `gross` darüber (drei Zeilen, dazu die Zahl in dB). Das Stilblatt blendet je
 * Stufe aus, was nicht passt — im Baum bleiben alle neun Bedienelemente. Die Zahlen sind die Höhen, bei denen die Zeilen
 * noch ohne Überlauf in den Kopf passen.
 */
function kopfStufe(hoehe) {
  if (hoehe <= 60) return 'klein';
  return hoehe < 96 ? 'mittel' : 'gross';
}

/**
 * Baut den Kopf einer Spur — den Kanalzug.
 *
 * Sieben Bedienelemente in der Reihenfolge, in der man sie mit Tab
 * erreicht: Nummer (und damit Farbe), Name, EQ-Klappe, M, S, Fader,
 * Panorama.
 */
/**
 * Ob ein Spurkopf bei dieser Höhe sein dichtes Raster braucht.
 *
 * Eine Stelle für die Zahl, weil zwei sie brauchen: der Bau des Kopfs und jede
 * Vorschau einer Höhe (`zeigeSpurHoehe`).
 */
function kopfDicht(hoehe) {
  return hoehe < 90;
}

/**
 * Zeigt eine Spurhöhe an einer Zeile, ohne sie neu zu bauen — für die
 * Vorschau während eines Zugs am Höhengriff und beim Drehen mit Alt+Rad.
 *
 * Die Variable allein reicht nicht. Die Zeile hat `min-height:
 * var(--spur-hoehe)`, und der Kopf bestimmt mit seinem Raster die wirkliche Höhe.
 */
function zeigeSpurHoehe(zeile, hoehe) {
  if (!zeile) return;
  zeile.style.setProperty('--spur-hoehe', `${hoehe}px`);
  const kopf = zeile.querySelector('.schnitt-spur-kopf');
  if (!kopf) return;
  kopf.dataset.dicht = String(kopfDicht(hoehe));
  // Und die Stufe des Spurkopfs (klein, mittel, gross).
  kopf.dataset.stufe = kopfStufe(hoehe);
}

// ── Spuren umordnen
//
// Ein Griff am linken Rand des Kopfes, über seine ganze Höhe — dort, wo der Farbstreifen der Spur steht und seine
// Luft daneben. Er nimmt sich kein Feld im Raster des Kopfes (alle sind belegt) und ist in jeder Stufe da, auch in der
// einzeiligen von 36 px.

/** Auf welchem Platz landete die Spur `von`, liesse man sie auf dieser Höhe des Fensters los? */
function spurzugZiel(y, von) {
  let ziel = 0;
  el.spuren.querySelectorAll('.schnitt-spur').forEach((zeile, platz) => {
    if (platz === von) return;
    const r = zeile.getBoundingClientRect();
    // Die Mitte der Zeile ist die Grenze: Erst wer sie überschritten hat, hat die Spur überholt.
    if (y > r.top + r.height / 2) ziel += 1;
  });
  return ziel;
}

/**
 * Zeigt den Zug: die gezogene Spur gedämpft, eine Linie an der Kante, an der sie landete, und der Satz dazu in der
 * Fußzeile. Mit `laeuft === false` verschwindet alles davon — nach dem Ablegen wie nach einem Abbruch.
 */
function zeigeSpurzug(p, laeuft) {
  for (const zeile of el.spuren.querySelectorAll('.schnitt-spur[data-zug]')) delete zeile.dataset.zug;
  let linie = document.getElementById('schnitt-spurzug-linie');
  if (!laeuft) {
    linie?.remove();
    return;
  }
  const zeilen = el.spuren.querySelectorAll('.schnitt-spur');
  if (zeilen[p.von]) zeilen[p.von].dataset.zug = 'quelle';
  const name = modell.spuren[p.von]?.name ?? '';
  const zielZeile = zeilen[p.nach];
  if (p.nach === p.von || !zielZeile) {
    linie?.remove();
    standZeile.hinweis = `„${name}“ bleibt auf Platz ${p.von + 1}`;
    return;
  }
  // Nach unten gezogen landet sie unter der Zeile, die jetzt dort steht, nach oben gezogen über ihr.
  const r = zielZeile.getBoundingClientRect();
  const kante = p.nach > p.von ? r.bottom : r.top;
  const k = rollKanten();
  if (kante < k.oben - 1 || kante > k.unten + 1) {
    // Die Kante liegt unter dem Lineal oder der Master-Zeile: Eine Linie dort stünde auf einem anderen Bedienteil.
    linie?.remove();
  } else {
    if (!linie) {
      linie = document.createElement('div');
      linie.id = 'schnitt-spurzug-linie';
      linie.className = 'schnitt-spurzug-linie';
      linie.setAttribute('aria-hidden', 'true');
      // Am `body` und fest im Fenster: Die Linie reicht über Kopf und Bahn, und kein Rollbereich schneidet sie ab.
      document.body.append(linie);
    }
    const f = el.flaeche.getBoundingClientRect();
    linie.style.top = `${Math.round(kante)}px`;
    linie.style.left = `${Math.round(f.left)}px`;
    linie.style.width = `${Math.round(el.flaeche.clientWidth)}px`;
  }
  standZeile.hinweis = `„${name}“ von Platz ${p.von + 1} auf Platz ${p.nach + 1} — loslassen legt ab, Esc bricht ab`;
}

/** Was die Oberfläche je Platz hält, zieht mit: die gewählte Spur, die Zielspur der Einfügestelle, die offenen Bahnen. */
function spurVerweiseNachfuehren(von, nach) {
  gewaehlteSpur = spurPlatzNach(gewaehlteSpur, von, nach);
  markeSpur = spurPlatzNach(markeSpur, von, nach);
  automationSpurVerschoben(von, nach);
}

function fokussiereSpurzug(platz) {
  const griff = el.spuren?.querySelector(`.schnitt-spur[data-spur="${platz}"] [data-rolle="zug"]`);
  if (griff instanceof HTMLElement) griff.focus({ preventScroll: false });
}

/** Der Weg der ungesicherten Fläche: ein neues Modell, ein Schritt im Verlauf. */
function verschiebeSpurLokal(von, nach) {
  const neu = spurVerschieben(modell, von, nach);
  if (!neu) return false;
  spurVerweiseNachfuehren(von, nach);
  aendere(neu);
  return true;
}

/**
 * Der Weg des gesicherten Projekts: die Folge im Dokument der Engine umstellen und die Fläche neu laden.
 *
 * Lesen, umstellen, schreiben, laden — und an jeder Stelle fragen, ob es noch dasselbe ist. Ungesichertes wird
 * zuerst abgelegt (die Geste soll nicht an den zwei Sekunden der Autosicherung scheitern).
 *
 * @returns {Promise<boolean>} ob die Spur umgezogen ist
 */
async function spurfolgeTat(name, von, nach) {
  const wort = 'Spur verschieben';
  const nein = (satz) => {
    standZeile.hinweis = satz;
    return false;
  };
  if (projektUngesichert()) {
    try {
      await sichereProjektStand();
    } catch (fehler) {
      return nein(`${wort} geht erst nach dem Sichern: ${fehler?.message ?? fehler}`);
    }
  }
  const tat = beginneTat(name);
  if (!tat) {
    return nein(projektKonflikt()
      ? `${wort} geht erst, wenn der Konflikt in der Projektkarte entschieden ist — bei der Engine liegt ein anderer Stand`
      : `${wort} geht erst nach dem Sichern — die Fläche hat ungesicherte Änderungen`);
  }
  const erwartet = { plaetze: modell.spuren.length, name: modell.spuren[von]?.name ?? '' };
  try {
    // Eine Tat der Engine ist ein Schritt dieses Fensters: Sie beginnt nicht vor dem `hello`.
    await sitzungAbwarten();
    const gelesen = await fetch(abschnittAdresse(name, null, 'kanonisch'));
    if (gelesen.status === 404 || gelesen.status === 422) return verschiebeSpurLokal(von, nach);
    if (!gelesen.ok) return nein(`${wort} ging nicht: die Engine antwortet ${gelesen.status}`);
    const revision = gelesen.headers.get('x-hades-revision') || '';
    const plan = spurfolgeImDokument(await gelesen.json(), von, nach);
    if (plan.klage) return nein(`${wort} ging nicht: ${plan.klage}`);
    if (plan.plaetze !== erwartet.plaetze || plan.nameVorher !== erwartet.name) {
      return nein(`${wort} ging nicht: Im gesicherten Projekt steht auf Platz ${von + 1} eine andere Spur als hier — `
        + 'die Fläche neu öffnen, dann noch einmal');
    }
    const frage = beginneTatFrage(name);
    const antwort = await fetch(abschnittAdresse(name, revision, 'kanonisch'), {
      method: 'PUT',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(plan.doc),
    });
    const text = await antwort.text();
    if (!antwort.ok) {
      let satz = text;
      try {
        const fehler = JSON.parse(text);
        if (fehler && typeof fehler.message === 'string') satz = fehler.message;
      } catch {
        // Dann eben der Rohtext.
      }
      return nein(antwort.status === 409
        ? `${wort} ging nicht: bei der Engine liegt ein anderer Stand`
        : `${wort} ging nicht: ${satz}`);
    }
    meldeTatAntwort(text, name, frage);
    // Vor dem Laden: Die Fläche zeichnet sich dabei neu, und die Marke der gewählten Spur, die Zielspur und die
    // offenen Bahnen sollen dann schon bei ihrer Spur stehen.
    spurVerweiseNachfuehren(von, nach);
    const geladen = await ladeFlaecheNeu(name, wort, tat,
      { behalteAuswahl: true, behalteBahnen: true, meldeErfolg: false });
    if (!geladen) {
      // Die Datei ist umgestellt, die Fläche nicht (neue Arbeit, ein anderes Projekt): Die Verweise gehen zurück,
      // den Grund hat `ladeFlaecheNeu` schon gesagt.
      spurVerweiseNachfuehren(nach, von);
      return false;
    }
    // Die Bahnen hängen an der Kennung und sind mit umgezogen — gelesen werden sie für die neuen Plätze.
    await automationNeuLesen();
    zeichne();
    return true;
  } catch (fehler) {
    return nein(`${wort} ging nicht: ${fehler?.message ?? fehler}`);
  }
}

/** Läuft gerade ein Umzug bei der Engine? Ein zweiter wartete auf einen Stand, den der erste gleich ersetzt. */
let spurzugUnterwegs = false;

/**
 * Stellt die Spur `von` auf den Platz `nach` — der eine Eingang für Zug und Pfeiltaste.
 *
 * Eine eingefrorene Spur zieht um wie jede andere: Ihr Stem und ihre Originale hängen an ihr, nicht an ihrem
 * Platz, und am Klang ändert die Reihenfolge nichts.
 */
async function verschiebeSpur(von, nach) {
  if (von === nach || spurzugUnterwegs) return;
  const name = modell.spuren[von]?.name ?? '';
  const projekt = projektName();
  spurzugUnterwegs = true;
  let ok = false;
  try {
    ok = projekt === null ? verschiebeSpurLokal(von, nach) : await spurfolgeTat(projekt, von, nach);
  } finally {
    spurzugUnterwegs = false;
  }
  if (!ok) return;
  const neuerName = modell.spuren[nach]?.name ?? name;
  standZeile.hinweis = `„${neuerName}“ steht jetzt auf Platz ${nach + 1} von ${modell.spuren.length}`
    + (projekt === null ? '' : ' — gesichert, Strg+Z stellt sie zurück');
  // Einen Zug später: `aendere()` und `ladeFlaecheNeu` bauen die Köpfe neu und stellen den Fokus an den alten Platz.
  setTimeout(() => fokussiereSpurzug(nach), 0);
}

/** Baut den Griff, an dem eine Spur umzieht. */
function baueSpurzug(i, spur) {
  const griff = document.createElement('button');
  griff.type = 'button';
  griff.className = 'schnitt-spur-zug';
  griff.dataset.rolle = 'zug';
  // Kein `title`: Der Name sagt, was der Griff tut und wie es mit der Tastatur geht.
  griff.setAttribute('aria-label',
    `Spur ${i + 1} „${spur.name}“ verschieben — ziehen, oder Pfeil hoch und Pfeil runter`);
  ziehe(griff, {
    einheit: 1,
    // Ein Pfeildruck ist ein Platz; Umschalt ändert daran nichts (feiner als ein Platz gibt es nicht).
    schritt: 1,
    fein: 1,
    schwelle: 4,
    // Solange ein Umzug bei der Engine läuft, beginnt kein zweiter.
    aktiv: () => !spurzugUnterwegs && modell.spuren.length > 1,
    lies: () => ({ von: i, nach: i }),
    bewege: (p, dx, dy, e) => {
      const letzter = modell.spuren.length - 1;
      // Die Tastatur zählt Plätze, der Zeiger sagt, wo er steht.
      const nach = e instanceof KeyboardEvent ? p.von + Math.sign(dy) : spurzugZiel(e.clientY, p.von);
      return { von: p.von, nach: Math.min(letzter, Math.max(0, nach)) };
    },
    vorschau: (p, laeuft, info) => {
      zeigeSpurzug(p, laeuft);
      if (info?.abgebrochen) standZeile.hinweis = `„${modell.spuren[p.von]?.name ?? ''}“ bleibt auf Platz ${p.von + 1}`;
    },
    ablegen: (p, info) => {
      zeigeSpurzug(p, false);
      if (info && info.bewegt === false) {
        // Ein Druck ohne Weg verschiebt nichts — er sagt, wie es geht. Ausser die Spurwahl hat selbst etwas zu sagen:
        // Der Druck liegt im Kopf und hat die Spur gewählt (`waehleSpur`), und zeigt der Inspektor trotzdem den gewählten
        // Clip, erklärt die Standzeile das.
        if (!(gewaehlt.size && inspektorOffen())) {
          standZeile.hinweis = `Spur ${i + 1} verschieben: am Griff nach oben oder unten ziehen, oder Pfeil hoch und runter`;
        }
        setTimeout(() => fokussiereSpurzug(i), 0);
        return;
      }
      if (p.nach === p.von) {
        setTimeout(() => fokussiereSpurzug(i), 0);
        return;
      }
      void verschiebeSpur(p.von, p.nach);
    },
    // Senkrecht am Rand rollen: Bei vielen hohen Spuren liegt das Ziel ausserhalb des Fensters.
    rollen: (() => {
      const r = flaecheRollen();
      return r ? { ...r, waagerecht: false } : null;
    })(),
  });
  return griff;
}

function baueKopf(i, spur) {
  const kopf = document.createElement('div');
  kopf.className = 'schnitt-spur-kopf';

  // Der Farbbalken. Zierde, kein Träger: Dieselbe Farbe steht als Zahl im
  // Knopf daneben, und wer sie nicht unterscheidet, liest sie dort ab.
  const balken = document.createElement('div');
  balken.className = 'schnitt-spur-farbe';
  balken.setAttribute('aria-hidden', 'true');
  // Der Kopf sagt, wie eng seine Zeile ist. Das CSS macht daraus ein dichtes
  // Raster; die Zahl, an der es kippt, steht in `kopfDicht`.
  kopf.dataset.dicht = String(kopfDicht(sichtHoehe(i)));
  kopf.dataset.stufe = kopfStufe(sichtHoehe(i));
  // Ein Klick irgendwo im Kopf wählt die Spur — auch auf M, S, den Namen oder den Fader: Wer die Spur anfasst, meint
  // sie, und der Inspektor zeigt ihren Kanalzug.
  kopf.dataset.gewaehlt = String(gewaehlteSpur === i);
  kopf.addEventListener('pointerdown', (e) => {
    if (e.button === 0) waehleSpur(i);
  });
  kopf.append(balken);
  // Der Griff zum Umordnen liegt auf dem Streifen und seiner Luft: das erste Ziel der Tabulatorkette
  // des Kopfes, über seine ganze Höhe, ohne ein Feld des Rasters zu nehmen.
  kopf.append(baueSpurzug(i, spur));

  const zeile1 = document.createElement('div');
  zeile1.className = 'schnitt-spur-kopfzeile';

  // Der Nummernknopf schaltet die Farbe weiter. Ein Knopf, der nur eine Zahl zeigt,
  // wäre Zierrat mit Tabulatorstop.
  const nummer = document.createElement('button');
  nummer.type = 'button';
  nummer.className = 'schnitt-spur-nummer';
  nummer.dataset.rolle = 'nummer';
  nummer.textContent = String(i + 1);
  const farbtext = `Farbe ${spur.farbe + 1} von ${SPUR_FARBEN}`;
  nummer.setAttribute('aria-label', `Spur ${i + 1}, ${farbtext} — weiterschalten`);
  nummer.addEventListener('click', () => {
    aendere(spurSetzen(modell, i, { farbe: (spur.farbe + 1) % SPUR_FARBEN }));
  });
  zeile1.append(nummer);

  // Ein echtes Textfeld, kein Bearbeitungsmodus. Ein Modus, in dem T
  // und Entf etwas anderes bedeuten als „teilen" und „löschen", ist auf
  // dieser Fläche gefährlich; ein `input` fängt seine Tasten selbst ab,
  // solange der Fokus darin steht.
  const name = document.createElement('input');
  name.type = 'text';
  name.className = 'schnitt-spur-name';
  name.dataset.rolle = 'name';
  name.value = spur.name;
  name.maxLength = NAME_MAX;
  name.setAttribute('aria-label', `Name der Spur ${i + 1}`);
  // `change` deckt Enter und Verlassen ab, und zwar nur bei echter
  // Änderung — zwei Hörer für dieselbe Übernahme wären zwei Gelegenheiten,
  // sie doppelt auszuführen.
  name.addEventListener('change', () => {
    // Leer fällt auf „Spur N" zurück; `spurSauber` entscheidet das, nicht
    // diese Zeile.
    aendere(spurSetzen(modell, i, { name: name.value }));
  });
  name.addEventListener('keydown', (e) => {
    if (e.key !== 'Enter') return;
    // `blur()` uebernimmt (das ist es, was `change` ausloest) - und danach geht der
    // Fokus zurueck auf die Flaeche. Einen Zug spaeter, weil `change` die Spurkoepfe
    // neu baut.
    name.blur();
    setTimeout(fokusZurueck, 0);
  });
  zeile1.append(name);
  // Die Klappe steht in Zeile 1 und nicht in einer vierten Zeile. Das Kopfraster
  // hat drei Zeilen und drei Spalten, und alle neun Felder sind belegt.
  zeile1.append(baueKette(i, spur));
  // Die zweite Klappe in derselben Zeile: Automation. Aus demselben Grund wie
  // die EQ-Klappe daneben.
  zeile1.append(baueAutomationsgriff(i));
  kopf.append(zeile1);

  const schalter = document.createElement('div');
  schalter.className = 'schnitt-spur-schalter';
  schalter.append(
    baueSchalter('M', 'schnitt-ms-stumm', 'stumm', spur.stumm,
      `Spur ${i + 1} stumm schalten`,
      () => aendere(spurStumm(modell, i), true)),
    // Alt macht das Solo exklusiv. Ohne Alt ist es additiv: Derselbe Klick nimmt sich
    // dann selbst zurück.
    baueSchalter('S', 'schnitt-ms-solo', 'solo', spur.solo,
      `Spur ${i + 1} solo — mit Alt nur diese`,
      (e) => aendere(spurSolo(modell, i, e.altKey === true), true)),
  );

  // Die abgelesene Zahl am rechten Ende derselben Zeile. Sie steht neben
  // dem Fader und nicht darunter: Wer zieht, schaut auf die Kappe, und
  // die Zahl soll im selben Blick liegen.
  const zahl = document.createElement('span');
  zahl.className = 'schnitt-spur-db';
  // `aria-hidden`, weil der Fader denselben Wert schon als `aria-valuetext`
  // ansagt. Ohne das stünde er zweimal in der Vorlesereihenfolge.
  zahl.setAttribute('aria-hidden', 'true');
  schalter.append(zahl);
  kopf.append(schalter);

  // Zeile 3: der Fader. `schieber` bringt das Aussehen aus dem Haus mit,
  // `schieber-rast` setzt die Rastmarke auf 0 dB statt in die Mitte.
  const fader = document.createElement('input');
  fader.type = 'range';
  fader.className = 'schieber schieber-rast schnitt-spur-fader';
  fader.dataset.rolle = 'fader';
  fader.min = String(DB_MIN);
  fader.max = String(DB_MAX);
  // Ein Zehntel Dezibel — genau die Auflösung, die das Modell speichert.
  // Ein feinerer Schritt ergäbe Werte, die beim Sichern verschwinden.
  fader.step = '0.1';
  fader.value = String(spur.db);
  fader.setAttribute('aria-label', `Pegel der Spur ${i + 1}`);
  // Der Screenreader soll „−6,0 dB" sagen, nicht „minus sechs". Ohne
  // `aria-valuetext` liest er die nackte Zahl vor, und die Einheit ist bei
  // einem Regler von −60 bis +6 gerade die Auskunft, auf die es ankommt.
  const beschrifte = (db) => {
    const text = dbText(db);
    zahl.textContent = text;
    fader.setAttribute('aria-valuetext', text);
  };
  beschrifte(spur.db);

  // `input` ohne Neuzeichnen — das ist keine Bequemlichkeit. `zeichneSpuren()` baut jede
  // Zeile neu; genau das Element, an dem der Zeiger gerade hängt, verschwände dabei mitten im
  // Zug.
  const faderZug = () => spurLive(`spur-${i}-db`, fader, () => ({ spur: i, db: modell.spuren[i]?.db }));
  fader.addEventListener('input', () => {
    const neu = spurSetzen(modell, i, { db: Number(fader.value) });
    if (!neu) return;
    modell = neu;
    beschrifte(modell.spuren[i].db);
    faderZug().wert(modell.spuren[i].db);
  });
  fader.addEventListener('change', () => faderZug().ende(modell.spuren[i]?.db));

  // Doppelklick zurück auf 0 dB — der Hausgriff, den Pitch, Filter und
  // jedes EQ-Band schon tragen. Hier darf neu gezeichnet werden: Der Zug
  // ist vorbei, und `aendere` setzt den Reglerwert beim Neubau mit.
  fader.addEventListener('dblclick', () => {
    aendere(spurSetzen(modell, i, { db: 0 }));
  });
  kopf.append(fader);

  // ── Spalte 3: das Panorama
  //
  // Beschriftung oben, Knopf in der Mitte, abgelesener Wert unten — die
  // Anordnung des Isolators auf der Hauptseite, und deshalb dieselben
  // Klassen: `.eq-name` für die Kleinbeschriftung, `.dreh.dreh-mitte`
  // für den bipolaren Knopf. Ein eigener Stil für denselben Griff wäre
  // eine zweite Sprache für dieselbe Sache.
  const panName = document.createElement('span');
  panName.className = 'eq-name schnitt-spur-pan-name';
  panName.setAttribute('aria-hidden', 'true');
  panName.textContent = 'Pan';
  kopf.append(panName);

  const panHuelle = document.createElement('div');
  // `dreh-mitte`: Der Bogen läuft aus der Mitte heraus, nicht vom
  // Anschlag. Bei einem bipolaren Regler ist die Mitte der Nullpunkt,
  // und ein Bogen, der dort anfängt, zeigt die Auslenkung statt der
  // Stellung.
  panHuelle.className = 'dreh dreh-mitte schnitt-spur-pan';
  const zeiger = document.createElement('span');
  zeiger.className = 'zeiger';
  zeiger.setAttribute('aria-hidden', 'true');
  panHuelle.append(zeiger);

  const pan = document.createElement('input');
  pan.type = 'range';
  pan.dataset.rolle = 'pan';
  pan.min = String(PAN_MIN);
  pan.max = String(PAN_MAX);
  // Ein Hundertstel — genau die Auflösung, die das Modell speichert.
  pan.step = '0.01';
  pan.value = String(spur.pan);
  pan.setAttribute('aria-label', `Panorama der Spur ${i + 1}`);
  panHuelle.append(pan);

  const panWert = document.createElement('span');
  panWert.className = 'schnitt-spur-pan-wert';
  // `aria-hidden` wie bei der Dezibelzahl: Der Regler sagt denselben Wert
  // schon als `aria-valuetext` an.
  panWert.setAttribute('aria-hidden', 'true');

  const beschriftePan = (wert) => {
    panWert.textContent = panText(wert);
    pan.setAttribute('aria-valuetext', panGesprochen(wert));
  };
  beschriftePan(spur.pan);
  kopf.append(panHuelle, panWert);

  // Das Ziehen kommt aus `drehregler.js`.
  ruesteDrehregler(pan);
  // Hören beim Drehen, Behalten beim Loslassen.
  const panZug = () => spurLive(`spur-${i}-pan`, pan, () => ({ spur: i, pan: modell.spuren[i]?.pan }));
  const panEnde = () => panZug().ende(modell.spuren[i]?.pan);
  // Und das Aussehen folgt dem Wert. Direkt gerufen und nicht aus einer
  // Zeichenschleife: Diese Seite hat keine, und sie braucht auch keine —
  // `zeichneDrehregler` schreibt `--anteil` ohnehin nur bei Änderung.
  zeichneDrehregler([panHuelle]);

  pan.addEventListener('input', () => {
    const neu = spurSetzen(modell, i, { pan: Number(pan.value) });
    if (!neu) return;
    // Wie beim Fader: Kein Neuzeichnen der Fläche. `zeichneSpuren()` baut
    // jede Zeile neu, und das Element unter dem Zeiger verschwände mitten
    // im Zug.
    modell = neu;
    beschriftePan(modell.spuren[i].pan);
    zeichneDrehregler([panHuelle]);
    panZug().wert(modell.spuren[i].pan);
  });

  // Zweimal gesichert, und das ist keine Nachlässigkeit. `drehregler.js` wehrt
  // das native Verhalten des Feldes ab und setzt den Wert selbst; dabei entsteht ein
  // `input`-Ereignis, aber nie ein `change`.
  pan.addEventListener('change', panEnde);
  pan.addEventListener('pointerup', panEnde);

  pan.addEventListener('dblclick', () => {
    aendere(spurSetzen(modell, i, { pan: 0 }));
  });

  // ── Die Unterkante zieht die Spurhoehe
  //
  // Ein eigenes Element und kein Rand des Kopfes. `ziehe()`
  // unterscheidet die beiden ueber `nicht`, und ein Griff, den man sehen
  // kann, ist einer, den man findet - dieselbe Begruendung wie beim
  // Kuerzungsgriff an der Clipkante.
  const hoeheGriff = document.createElement('div');
  hoeheGriff.className = 'schnitt-hoehe-griff';
  hoeheGriff.dataset.rolle = 'hoehe';
  hoeheGriff.tabIndex = 0;
  hoeheGriff.setAttribute('role', 'slider');
  hoeheGriff.setAttribute('aria-label', `Hoehe der Spur ${i + 1}`);
  hoeheGriff.setAttribute('aria-valuemin', String(SPUR_HOEHE_MIN));
  hoeheGriff.setAttribute('aria-valuemax', String(SPUR_HOEHE_MAX));
  const zeigeHoehe = (px) => {
    hoeheGriff.setAttribute('aria-valuenow', String(px));
    hoeheGriff.setAttribute('aria-valuetext', `${px} Pixel`);
  };
  zeigeHoehe(sichtHoehe(i));
  hoeheGriff.addEventListener('dblclick', () => {
    aendere(mitSpurhoehe(i, SPUR_HOEHE_VORGABE));
  });
  ziehe(hoeheGriff, {
    einheit: 1,
    schritt: 16,
    fein: 4,
    lies: () => ({ hoehe: sichtHoehe(i) }),
    bewege: (p, dx, dy) => ({
      hoehe: Math.round(Math.min(SPUR_HOEHE_MAX, Math.max(SPUR_HOEHE_MIN, p.hoehe + dy))),
    }),
    vorschau: (p) => {
      // Kein Neuzeichnen. `zeichneSpuren()` baut jede Zeile neu, und der Griff unter
      // dem Zeiger verschwaende mitten im Zug - dieselbe Falle wie beim Spurfader.
      zeigeSpurHoehe(kopf.closest('.schnitt-spur'), p.hoehe);
      zeigeHoehe(p.hoehe);
    },
    ablegen: (p, info) => {
      // Ein blosses Anfassen des Griffs aendert keine Hoehe und speichert nichts.
      if (info && info.bewegt === false) return;
      const neu = mitSpurhoehe(i, p.hoehe);
      if (!neu) return;
      modell = neu;
      zeigeHoehe(modell.spuren[i].hoehe);
      schreibeSpeicher();
      uebersichtAnfordern();
    },
  });
  kopf.append(hoeheGriff);

  // Eine eingefrorene Spur: Pegel und Panorama stecken im Stem.
  //
  // M und S bleiben bedienbar — Stumm gilt auch auf einer eingefrorenen Spur.
  if (spurEingefroren(modell, i)) {
    kopf.dataset.unwirksam = 'ja';
    fader.disabled = true;
    pan.disabled = true;
    fader.setAttribute('aria-label', `Pegel der Spur ${i + 1} — eingefroren, steckt im Stem`);
    pan.setAttribute('aria-label', `Panorama der Spur ${i + 1} — eingefroren, steckt im Stem`);
    // Die gedämpften Regler nehmen keinen Zeiger an (`pointer-events: none` im CSS), der Druck landet also am
    // Kopf. Ein gesperrtes Formularfeld bekommt in Chrome keine Mausereignisse, auf die man sich verlassen
    // könnte.
    kopf.addEventListener('pointerdown', (e) => {
      const satz = eingefrorenReglerSatz(modell, i);
      if (!satz) return;
      for (const ziel of [fader, panHuelle, panWert, zahl]) {
        const r = ziel.getBoundingClientRect();
        if (e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top && e.clientY <= r.bottom) {
          standZeile.hinweis = satz;
          return;
        }
      }
    });
  }
  return kopf;
}

/**
 * Baut die Knopfzeile unter der letzten Spur — Spuren anlegen und wegnehmen.
 *
 * Sie steht unten und nicht in der Kopfleiste. Angehängt wird unten,
 * weggenommen wird unten.
 */
function baueSpurzahl() {
  const anzahl = modell.spuren.length;
  const letzte = anzahl - 1;
  const imWeg = modell.clips.filter((c) => c.spur === letzte).length;

  const zeile = document.createElement('div');
  zeile.className = 'schnitt-spurzahl';

  const kasten = document.createElement('div');
  kasten.className = 'schnitt-spurzahl-kopf';

  const plus = document.createElement('button');
  plus.type = 'button';
  plus.className = 'schnitt-spurzahl-knopf';
  // Eine Kennung, obwohl das Element bei jedem Zeichnen neu entsteht. Es gibt genau
  // eine Knopfzeile.
  plus.id = 'schnitt-spur-hinzu';
  plus.dataset.rolle = 'spur-hinzu';
  plus.textContent = '+ Spur';
  plus.disabled = anzahl >= SPUREN_MAX;
  plus.setAttribute('aria-label', plus.disabled
    ? `Mehr als ${SPUREN_MAX} Spuren gibt es nicht — die Fläche wäre nicht mehr zu überblicken`
    : `Unten eine Spur anhängen (${anzahl} von ${SPUREN_MAX})`);
  // Kein `aria-label` aus dem `title`.
  plus.addEventListener('click', () => aendere(spurHinzu(modell)));

  const minus = document.createElement('button');
  minus.type = 'button';
  minus.className = 'schnitt-spurzahl-knopf';
  minus.id = 'schnitt-spur-weg';
  minus.dataset.rolle = 'spur-weg';
  // Ein echtes Minuszeichen, kein Bindestrich — dieselbe Schreibweise wie
  // bei jeder Dezibelzahl der Fläche (`dbText` aus `pegel.js`).
  minus.textContent = '− Spur';
  minus.disabled = anzahl <= 1 || imWeg > 0;
  if (anzahl <= 1) {
    minus.setAttribute('aria-label', 'Die letzte Spur bleibt — eine Fläche ohne Spur hat keinen Ort für einen Clip');
  } else if (imWeg > 0) {
    minus.setAttribute('aria-label', `Spur ${anzahl} trägt noch ${imWeg} Clip${imWeg === 1 ? '' : 's'}`
      + ' — erst wegnehmen, dann die Spur.');
  } else {
    minus.setAttribute('aria-label', `Die unterste Spur (Spur ${anzahl}) wegnehmen — sie ist leer`);
  }
  // Kein `aria-label` aus dem `title`.
  minus.addEventListener('click', () => aendere(spurWeg(modell)));

  // Der Zählerstand. `aria-hidden`, weil beide Knöpfe die Zahl schon in
  // ihrer Beschriftung tragen — zweimal vorgelesen wäre einmal zu viel.
  const stand = document.createElement('span');
  stand.className = 'schnitt-spurzahl-stand';
  stand.setAttribute('aria-hidden', 'true');
  stand.textContent = `${anzahl}/${SPUREN_MAX}`;

  kasten.append(plus, minus, stand);
  zeile.append(kasten);
  return zeile;
}

const spurenDom = new SpurenDom();

// Musterclips auf der Zeitachse: je Instrumentenspur eine lesende Zeile unter den Spuren, mit Kachel, Verweis auf
// das Muster und sichtbarer Schleife. Die Fläche hält nur Audio (ihre Sicht zeigt die Audiospuren des
// Hauptarrangements); die Lage kommt aus der Ebenensicht des gesicherten Stands und wird je Revision einmal gelesen.
let ebenenTafel = null;
const musterLage = { schluessel: null, daten: null, nr: 0 };
async function ebeneLesen(name, pfad) {
  const r = await fetch(abschnittAdresse(name, null, 'ebene') + '&pfad=' + encodeURIComponent(JSON.stringify(pfad)));
  if (!r.ok) throw Error(await r.text());
  return { revision: r.headers.get('x-hades-revision'), daten: await r.json() };
}
function musterLageSetzen(nr, daten) {
  if (nr !== musterLage.nr) return;
  const neu = daten && daten.clips.length ? daten : null;
  if (JSON.stringify(neu) === JSON.stringify(musterLage.daten)) return;
  musterLage.daten = neu;
  zeichneSpuren();
}
/** Liest die Musterclips neu, sobald Name oder Revision des gesicherten Stands wechseln — gezeichnet wird danach, nie mittendrin. */
function musterclipsAuffrischen() {
  const s = projektStand();
  const schluessel = s.name && s.revision ? `${s.name}\n${s.revision}` : null;
  if (schluessel === musterLage.schluessel) return;
  musterLage.schluessel = schluessel;
  const nr = ++musterLage.nr;
  if (!schluessel) { Promise.resolve().then(() => musterLageSetzen(nr, null)); return; }
  sammleMusterclips((pfad) => ebeneLesen(s.name, pfad)).then((d) => musterLageSetzen(nr, d), () => musterLageSetzen(nr, null));
}

/** Zeichnet die Spuren samt ihren Clips; Zoom/Spurschalter erhalten ihre Griffe. */
function zeichneSpuren(erhalten = null) {
  // Kein Neubau unter dem Zeiger. Der Statusbericht kommt zehnmal je Sekunde;
  // ein `replaceChildren` mitten im Zug ersetzt die Kachel, die man gerade haelt,
  // das Capture stirbt, und von acht Bewegungsschritten kommt einer an.
  if (gesteLaeuftJetzt()) { neubauOffen = true; return; }
  neubauOffen = false;
  if ((erhalten === 'zoom' || erhalten === 'schalter') && spurenDom.aktualisieren(modell, el.spuren, hoerbar)) {
    // Virtualisiert: Was ins Fenster kommt, wird angehängt, was weit draussen liegt, abgehängt — die übrigen Kacheln
    // und alle Köpfe bleiben dieselben Elemente.
    if (virt.an) { virt.modell = modell; if (erhalten === 'zoom') { liesZeichenLage(); virtNachziehen(); } }
    if (erhalten === 'zoom') {
      // Die Geometrie folgt bereits --takt. Nur sichtbare Bilder und
      // Blendendiagramme neu zeichnen; Griffhörer und Fokus bleiben.
      for (const pfad of quellenKacheln.keys()) quellenBilderOffen.add(pfad);
      zeichneQuellenBilder();
      zeigeZeitbereich();
      if (el.stelleKopf) zeigeStelle();
      if (werkzeug === 'klinge' && klingeZeiger) zeigeKlinge(klingeZeiger);
    }
    return;
  }
  if (gewaehlteSpur !== null && gewaehlteSpur >= modell.spuren.length) gewaehlteSpur = null;
  // Dasselbe für die Zielspur der Einfügestelle.
  if (markeSpur !== null && markeSpur >= modell.spuren.length) markeSpur = null;
  quellenBilderOffen.clear();
  quellenKacheln.clear();
  // Eine Spur mehr oder weniger, ein anderes Stück: Die Füllhöhe steht fest, bevor die erste Zeile gebaut wird.
  if (fuellt()) fuellHoehe = rechneFuellHoehe();
  const n = takte();
  // Die Zoomgrenze wandert mit der Länge der Fläche: Wer tief zoomt und dann
  // einen Clip weit hinten ablegt, hätte sonst eine Bahn jenseits dessen, was Blink
  // noch layouten kann. Nachgezogen wird hier, weil hier die neue Länge feststeht.
  if (taktBreite() > zoomMax()) setzeTaktBreite(zoomMax());
  // Einmal je Durchgang statt einmal je Kachel — siehe `zeichenLage`.
  liesZeichenLage();
  const hatteFokus = el.spuren.contains(document.activeElement);
  const warImKopf = kopfFokus();
  const warAnDerZahl = zahlFokus();
  // Ab `VIRTUELL_AB_CLIPS` Clips nur das Sichtfenster — samt einem Fenster Rand je Seite, der Auswahl und dem Clip
  // mit dem Fokus. Gefragt wird vor dem Abräumen, solange der Fokus noch an seiner Kachel hängt.
  const virtuell = modell.clips.length >= VIRTUELL_AB_CLIPS;
  const bleiben = virtuell ? bleibendeClips() : null;
  const bereich = virtuell ? virtBereich() : null;
  virt.an = virtuell; virt.modell = modell; virt.zeilen = []; virt.gebaut = bereich; virt.offen = [];
  el.spuren.textContent = '';

  for (let s = 0; s < modell.spuren.length; s += 1) {
    const spur = modell.spuren[s];
    const zeile = document.createElement('div');
    zeile.className = 'schnitt-spur';
    zeile.dataset.spur = String(s);
    // Die Farbe der Spur gilt für ihren Kopf und für jede Kachel darin — eine Variable an der Zeile, nicht dieselbe Farbe an
    // zwei Stellen. `--spur-koerper` ist dieselbe Farbe gedämpft: der Körper der Kachel (Titelleiste = `--spur-farbe`), als
    // fester Hexwert je Farbe im Stilblatt, damit die gezeichnete Füllung als `rgb()` abfragbar bleibt — `color-mix` kommt
    // aus `getComputedStyle` als `color(srgb …)` zurück.
    for (const teil of ['farbe', 'schirm', 'koerper']) zeile.style.setProperty(`--spur-${teil}`, `var(--spur-${teil}-${spur.farbe})`);
    // Die Hoehe steht am ZEILENelement, nicht an der Seite. Sie gilt je Spur
    // (Modellfeld `hoehe`), und `--spur-hoehe` vererbt sich von hier an Kopf und Bahn.
    zeile.style.setProperty('--spur-hoehe', `${sichtHoehe(s)}px`);
    // Der abgeleitete Zustand, nicht der geschaltete. Eine Spur, die
    // nur wegen fremdem Solo schweigt, hat ihren eigenen M-Knopf aus —
    // ohne diese Zeile sähe sie aus wie jede andere.
    zeile.dataset.hoerbar = String(hoerbar(modell, s));
    // Eingefroren wird sichtbar: eine Schraffur ueber der Bahn.
    zeile.dataset.frost = String(automationEingefroren(s) || spurEingefroren(modell, s));

    zeile.append(baueKopf(s, spur));

    const bahn = document.createElement('div');
    bahn.className = 'schnitt-spur-bahn';
    // Die Breite in Takten, damit die Fläche waagerecht rollt statt zu
    // stauchen. `calc` und nicht Pixel: Die Taktweite ändert sich.
    bahn.style.width = `calc(${n} * var(--takt))`;

    // Wo zwei Clips einander überlappen, liegt der später beginnende
    // oben — er ist der, der hereinkommt, und auf seiner Fläche wird das
    // gekreuzte Fadepaar gezeichnet. Ohne die Sortierung entschiede die
    // Reihenfolge im Modell, also die Reihenfolge der Ablage: Wer den
    // hinteren Clip zuerst gelegt hätte, sähe das Kreuz unter dem Nachbarn
    // verschwinden.
    for (const g of (Array.isArray(modell.gruppen) ? modell.gruppen : [])) {
      if (g.spur !== s) continue;
      const kachel = document.createElement('div');
      kachel.className = 'schnitt-gruppe';
      kachel.dataset.gruppe = g.id;
      kachel.tabIndex = 0;
      kachel.setAttribute('role', 'button');
      kachel.style.left = `calc(${g.startTakt} * var(--takt))`;
      kachel.style.width = `calc(${g.laengeTakte} * var(--takt))`;
      const beschriftung = document.createElement('span');
      beschriftung.className = 'schnitt-gruppe-name';
      beschriftung.textContent = g.verknuepft ? `${g.name} ⇄` : g.name;
      kachel.append(beschriftung);
      const inhalt = `${g.innereSpuren} ${g.innereSpuren === 1 ? 'Spur' : 'Spuren'}`
        + `, ${g.innereClips} ${g.innereClips === 1 ? 'Clip' : 'Clips'}`;
      // Kein `title` — der Satz steht am Namen der Kachel und beim Klick in der
      // Standzeile.
      kachel.setAttribute('aria-label', `${g.name} — Abschnitt mit ${inhalt}`
        + (g.verknuepft ? ', verknüpft (Änderungen drinnen gelten für alle)' : ', eigenständig')
        + (g.wiederholungen > 1 ? `, ${g.wiederholungen}× wiederholt` : '')
        + '. Auflösen, verknüpft wiederholen oder kopieren im Werkzeugband.');
      kachel.addEventListener('keydown', (e) => {
        if (e.key !== 'Enter' && e.key !== ' ') return;
        e.preventDefault();
        e.stopPropagation();
        leereAuswahl();
        setzeMarke(g.startTakt + g.laengeTakte / 2, true, g.spur, false);
        standZeile.hinweis = kachel.getAttribute('aria-label');
      });
      // Ein Klick tut hier nichts am Dokument — er sagt, was hier liegt.
      // Wortlos wäre schlimmer als nichts (dieselbe Regel wie im Band).
      kachel.addEventListener('click', () => {
        standZeile.hinweis = kachel.getAttribute('aria-label');
      });
      bahn.append(kachel);
    }

    const dieser = modell.clips
      .filter((k) => k.spur === s)
      .sort((x, y) => x.startTakt - y.startTakt);
    // Der Stem einer eingefrorenen Spur ist gesperrt: Er zeigt, was die Spur klingt, und lässt sich nicht
    // ziehen, kürzen, wählen oder löschen — Bearbeiten heisst Auftauen. Die Kachel sagt es (`data-eingefroren`,
    // Schraffur im CSS), und ein Druck darauf sagt es in der Standzeile.
    const gesperrt = spurEingefroren(modell, s);
    const kacheln = new Map();
    for (const c of dieser) {
      // Virtualisiert: nur im Bereich um das Sichtfenster, dazu Auswahl und Fokus.
      if (virtuell && !bleiben.has(c.id) && !imBereich(c, bereich)) continue;
      const kachel = baueClipKachel(c, gesperrt);
      bahn.append(kachel);
      kacheln.set(c.id, kachel);
    }
    if (virtuell) virt.zeilen.push({ bahn, dieser, gesperrt, kacheln });

    // Die Schnittmarke, eine je Bahn — siehe `.schnitt-marke` im CSS.
    //
    // Nur wenn überhaupt etwas liegt.
    if (marke !== null && modell.clips.length) baueMarke(bahn);

    zeile.append(bahn);
    el.spuren.append(zeile);
    // Die Automationsbahn ist eine SCHWESTER der Spurzeile, kein drittes Kind darin:
    // Die Zeile ist ein `flex` aus klebendem Kopf und Bahn, und eine dritte Kachel
    // verschoebe jede Rechnung mit `--spur-hoehe`. Zu ist sie gar nicht da — null
    // Pixel.
    const autoReihe = baueAutomationsbahn(zeile, s, n);
    if (autoReihe) el.spuren.append(autoReihe);
  }

  // Die Musterzeilen stehen unter den Spuren und über der Knopfzeile: Sie sind keine Spuren der Fläche, also zählt
  // `+ Spur`/`− Spur` sie nicht.
  musterclipsAuffrischen();
  el.spuren.append(...baueMusterspuren(musterLage.daten, n, {
    jeTakt: SCHLAEGE_JE_TAKT,
    oeffnen: (c) => { void ebenenTafel?.oeffnen(c.pfad, c.id); },
    melden: (satz) => { standZeile.hinweis = satz; },
  }));
  // Die Knopfzeile schliesst die Spurenliste ab — unter der letzten Spur,
  // weil dort angehängt und dort weggenommen wird.
  el.spuren.append(baueSpurzahl());
  if (el.kopfLinie) el.spuren.append(el.kopfLinie);
  // Der Schleier des Zeitbereichs liegt über allen Bahnen und ist mit ihnen eben weggebaut worden.
  if (el.zeitbereichSchleier) {
    el.spuren.append(el.zeitbereichUrsprung, el.zeitbereichSchleier);
    zeigeZeitbereich();
  }
  // Die Köpfe sind neu gebaut: Die Zielspur der Einfügestelle steht wieder an ihrem.
  if (el.stelleKopf) zeigeStelle();
  // Und die Vorschaulinie der Klinge kommt wieder. Sie hängt in einer Bahn, und die ist eben neu gebaut
  // worden.
  if (werkzeug === 'klinge' && klingeZeiger) zeigeKlinge(klingeZeiger);
  // Dasselbe für das Landebild eines Zugs aus der Bibliothek: Am Rand rollt die Fläche im Zug mit, 120 ms danach
  // bauen die Spuren neu. `el.wurfZug` ist ein Feld und keine `let`-Variable, weil diese Funktion schon beim Laden
  // läuft, bevor die Zeile weiter unten erreicht ist.
  if (el.wurfZug) zeigeWurf(zielUnter(el.wurfZug.x, el.wurfZug.y), el.wurfZug.eintrag, el.wurfZug.frei);

  // Jede Kachel wird bei jedem Zeichnen neu gebaut; die alte verlaesst das Dokument,
  // und mit ihr geht der Fokus an `body`. Das trifft nicht nur eigene Handlungen:
  // Trifft die nachgeladene Wellenform ein, ruft `holeWelle` ebenfalls `zeichne()` -
  // eine halbe Sekunde nach dem Klick, ohne dass jemand etwas getan haette.
  automationsklappenAnordnen();
  zeigeAbschnittZiel();
  if (warImKopf) stelleKopfFokusHer(warImKopf);
  // Und die Knopfzeile vor der Kachel. Wer gerade eine Spur angelegt
  // hat, will die nächste anlegen — nicht plötzlich auf einem Clip stehen.
  else if (warAnDerZahl) stelleZahlFokusHer(warAnDerZahl);
  else if (hatteFokus) fokussiereGewaehlten();
  spurenDom.merken(modell, el.spuren);
}

// ── Virtualisierung der Fläche
//
// Ab `VIRTUELL_AB_CLIPS` Clips baut die Fläche nur, was im Sichtfenster liegt, samt einem Fenster Rand je Seite,
// und dazu den Anker der Auswahl, die Auswahl (bis `AUSWAHL_GEBAUT_MAX`) und den Clip mit dem Fokus. Spurköpfe,
// Automationsbahnen und Marken werden nie ausgelassen — nur Clipkacheln.
const VIRTUELL_AB_CLIPS = 256;
const AUSWAHL_GEBAUT_MAX = 64;
const virt = { an: false, modell: null, zeilen: [], gebaut: null, offen: [] };

/** Der Taktbereich, der gebaut sein soll: das Sichtfenster und je ein Fenster links und rechts. */
function virtBereich() {
  // Taktweite und `scrollLeft` frisch gelesen, nicht aus `zeichenLage`: Ein Zoom stellt `--takt` und die Rollstellung
  // sofort um, `zeichenLage` folgt erst mit dem Neuzeichnen 150 ms später. Mit der alten Taktweite und der neuen
  // Rollstellung hängte das Rollereignis des Zooms sichtbare Kacheln ab und baute sie neu.
  const tb = Math.max(1e-6, taktBreite());
  const w = Math.max(400, zeichenLage.fenster);
  const links = el.flaeche ? el.flaeche.scrollLeft : zeichenLage.scroll;
  return { von: (links - w) / tb, bis: (links + 2 * w) / tb, rand: w / tb };
}

function imBereich(c, b) {
  return c.startTakt < b.bis && c.startTakt + c.laengeTakte > b.von;
}

/** Was immer gebaut wird, wo es auch liegt: Anker, Auswahl (bis zu einer Grenze) und der Clip mit dem Fokus. */
function bleibendeClips() {
  const ids = new Set();
  const anker = ersterGewaehlter();
  if (anker) ids.add(anker);
  if (gewaehlt.size <= AUSWAHL_GEBAUT_MAX) for (const id of gewaehlt) ids.add(id);
  const fokus = document.activeElement?.closest?.('.schnitt-clip');
  if (fokus && el.spuren.contains(fokus) && fokus.dataset.clip) ids.add(fokus.dataset.clip);
  return ids;
}

/**
 * Hängt Kacheln an, die ins Fenster kommen, und ab, die weit draussen liegen — nur wenn das Sichtfenster den gebauten
 * Bereich verlassen hat oder der gebaute viel grösser ist als nötig. Während einer Geste wird nur angehängt: Die
 * Kachel unter dem Zeiger bleibt, wo sie ist. Eine Kachel mit dem Fokus wird nie abgehängt.
 */
function virtNachziehen() {
  if (!virt.an || virt.modell !== modell || !virt.zeilen.length) return;
  const b = virtBereich();
  const sicht = { von: b.von + b.rand, bis: b.bis - b.rand };
  if (virt.offen.length) virtOffeneBauen((e) => imBereich(e.c, sicht));
  const g = virt.gebaut;
  if (g && sicht.von >= g.von && sicht.bis <= g.bis && g.bis - g.von <= 2 * (b.bis - b.von)) return;
  const geste = gesteLaeuftJetzt();
  const bleiben = bleibendeClips();
  virt.offen = [];
  for (const z of virt.zeilen) {
    let letzte = null;
    for (let i = 0; i < z.dieser.length; i += 1) {
      const c = z.dieser[i];
      let k = z.kacheln.get(c.id) ?? null;
      const soll = imBereich(c, b) || bleiben.has(c.id);
      if (soll && !k) {
        // Im Bild sofort, im Rand in Portionen: Ein Sprung des Bereichs baute sonst zwei Fenster Kacheln in einem
        // Bild.
        if (!imBereich(c, sicht) && !bleiben.has(c.id)) { virt.offen.push({ z, i, c }); continue; }
        k = baueClipKachel(c, z.gesperrt);
        // Dieselbe Reihenfolge wie beim Bau (nach Startzeit): Der später beginnende Clip liegt oben.
        if (letzte) letzte.after(k);
        else z.bahn.insertBefore(k, [...z.bahn.children].find((e) => !e.classList.contains('schnitt-gruppe')) ?? null);
        z.kacheln.set(c.id, k);
      } else if (!soll && k && !geste && !k.contains(document.activeElement)) {
        k.remove();
        z.kacheln.delete(c.id);
        if (c.pfad) quellenKacheln.get(pfadSchluessel(c.pfad))?.delete(c.id);
        k = null;
      }
      if (k) letzte = k;
    }
  }
  virt.gebaut = geste && g ? { von: Math.min(g.von, b.von), bis: Math.max(g.bis, b.bis) } : b;
  if (virt.offen.length) virtPortionPlanen();
}

/** Setzt eine nachgebaute Kachel an ihren Platz in der Startzeit-Ordnung: vor den nächsten gebauten Clip, sonst hinter den letzten. */
function virtEinsetzen(z, i, k) {
  for (let j = i + 1; j < z.dieser.length; j += 1) {
    const n = z.kacheln.get(z.dieser[j].id);
    if (n) { n.before(k); return; }
  }
  for (let j = i - 1; j >= 0; j -= 1) {
    const v = z.kacheln.get(z.dieser[j].id);
    if (v) { v.after(k); return; }
  }
  z.bahn.insertBefore(k, [...z.bahn.children].find((e) => !e.classList.contains('schnitt-gruppe')) ?? null);
}

/** Baut ausstehende Randkacheln, die `wahl` trifft (alle, wenn keine Wahl), höchstens bis `frist` (performance.now()). */
function virtOffeneBauen(wahl = null, frist = Infinity) {
  if (virt.modell !== modell) { virt.offen = []; return; }
  const rest = [];
  for (const e of virt.offen) {
    if ((wahl && !wahl(e)) || performance.now() > frist) { rest.push(e); continue; }
    if (e.z.kacheln.has(e.c.id) || !e.z.bahn.isConnected) continue;
    const k = baueClipKachel(e.c, e.z.gesperrt);
    virtEinsetzen(e.z, e.i, k);
    e.z.kacheln.set(e.c.id, k);
  }
  virt.offen = rest;
}

let virtPortion = 0;
/**
 * Der Rand kommt in der Leerlaufzeit des Browsers, in Portionen bis zu ihrem Ende — nicht in jedem Bild. Was ins Bild
 * kommt, baut `virtNachziehen` sofort.
 */
function virtPortionPlanen() {
  if (virtPortion) return;
  const lauf = (frist) => {
    virtPortion = 0;
    if (!virt.an || !virt.offen.length) return;
    virtOffeneBauen(null, frist);
    if (virt.offen.length) virtPortionPlanen();
  };
  virtPortion = typeof requestIdleCallback === 'function'
    ? requestIdleCallback((d) => lauf(performance.now() + Math.max(1, d.timeRemaining() - 1)), { timeout: 1000 })
    : setTimeout(() => lauf(performance.now() + 8), 50);
}

/** Baut die Kachel eines Clips samt Bild, Griffen und Hörern — beim Neubau und beim Nachziehen derselbe Weg. */
function baueClipKachel(c, gesperrt) {
  const kachel = document.createElement('div');
  kachel.className = 'schnitt-clip';
  kachel.dataset.stumm = String(c.stumm === true);
  if (c.farbe !== null && c.farbe !== undefined) {
    kachel.style.setProperty('--spur-farbe', `var(--spur-farbe-${c.farbe})`);
    kachel.style.setProperty('--spur-schirm', `var(--spur-schirm-${c.farbe})`);
    kachel.style.setProperty('--spur-koerper', `var(--spur-koerper-${c.farbe})`);
  }
  // Die Engine hat die Datei nicht lesen koennen. Der Clip bleibt liegen -
  // vielleicht ist nur ein Laufwerk nicht eingehaengt.
  if (quelleFehlt(c.pfad)) kachel.classList.add('schnitt-clip-fehlt');
  if (gesperrt) kachel.dataset.eingefroren = 'true';
  kachel.dataset.clip = c.id;
  merkeQuellenKachel(kachel, c);
  kachel.style.left = `calc(${c.startTakt} * var(--takt))`;
  kachel.style.width = `calc(${c.laengeTakte} * var(--takt))`;
  zeichneClipBild(kachel, c);
  // Die titelgebundenen Marken dieses Titels — ohne Marke kein Element. Der Stem einer eingefrorenen Spur ist eine
  // gerenderte Datei, nicht der Titel: Er trägt keine.
  if (!gesperrt) titelmarken?.zeichneIn(kachel, c);
  const beschriftung = document.createElement('span');
  beschriftung.className = 'schnitt-clip-name';
  // Der Stem heisst „Eingefroren“, nicht wie seine Datei: Er zeigt, was die Spur klingt; sein Name im Dokument
  // ist der Pfad der gerenderten WAV, und der stünde als lange, abgeschnittene Zeile in der Kachel.
  beschriftung.hadesName = !gesperrt && !c.stumm; beschriftung.textContent = gesperrt ? 'Eingefroren' : `${c.stumm ? 'Stumm · ' : ''}${clipAnzeigeName(c)}`;
  kachel.append(beschriftung);
  beschrifteKachel(kachel, c);
  // Erreichbar mit der Tastatur, damit Entf auch dort wirkt.
  kachel.tabIndex = 0;
  // Der Ring überlebt das Neuzeichnen. `zeichne()` baut alle
  // Kacheln neu; stünde die Auswahl nur am DOM, wäre sie nach jedem
  // Zug weg.
  if (istGewaehlt(c.id)) kachel.dataset.gewaehlt = 'true';

  // Der Stem einer eingefrorenen Spur hat keine Griffe: keine Kante, keine Pegellinie, keine Knöpfe, kein Zug,
  // kein Tabulatorstop. Er zeigt den Klang der Spur; ändern lässt er sich erst nach dem Auftauen.
  if (gesperrt) {
    kachel.tabIndex = -1;
    kachel.setAttribute('aria-label',
      `${kachel.getAttribute('aria-label')} — eingefroren, zum Bearbeiten erst auftauen`);
    return kachel;
  }

  // Der Griff an der rechten Kante. Ein eigenes Element und kein
  // Randbereich der Kachel: `ziehe()` unterscheidet die beiden ueber
  // `nicht`, und ein Griff, den man sehen kann, ist einer, den man
  // findet.
  const kante = document.createElement('div');
  kante.className = 'schnitt-clip-kante';
  kante.setAttribute('aria-hidden', 'true');
  kachel.append(kante);
  // Und der Griff an der linken Kante: Den Anfang eines Clips kürzt man mit einem Zug. Gleich hinter dem
  // rechten im Baum, also unter den Knöpfen, die später kommen (Anker, Warp): Die bleiben klickbar.
  const kanteLinks = document.createElement('div');
  kanteLinks.className = 'schnitt-clip-kante-links';
  kanteLinks.setAttribute('aria-hidden', 'true');
  kachel.append(kanteLinks);

  // Der Griff für den Slip: ein Streifen unten, getrennt von der Kante rechts und den Blenden oben. Er liegt vor der Pegellinie im
  // Baum — die ist am gewählten Clip anfassbar und gewinnt, wo beide zusammenfallen (ein Clip nahe −60 dB).
  const slip = document.createElement('div');
  slip.className = 'schnitt-clip-slip';
  slip.setAttribute('aria-hidden', 'true');
  kachel.append(slip);

  // Die Pegellinie — und ihre Stellung ist die Anzeige.
  //
  // Das ist die Konvention jedes Schnittprogramms: eine waagerechte Linie quer über
  // den Clip, auf der Höhe seines Pegels.
  const pegel = document.createElement('div');
  pegel.className = 'schnitt-clip-pegel';
  pegel.dataset.rolle = 'clip-pegel';
  // `role=slider`: Er ist einer — ein Wert zwischen zwei Grenzen, den
  // man zieht. Ohne die Rolle wäre die Linie für einen Screenreader
  // ein leeres `div`.
  pegel.setAttribute('role', 'slider');
  pegel.setAttribute('aria-label', `Pegel von ${clipAnzeigeName(c)}`);
  pegel.setAttribute('aria-valuemin', String(DB_MIN));
  pegel.setAttribute('aria-valuemax', String(DB_MAX));
  // Der Tabulatorstop nur am gewählten Clip. Sonst läge auf einer
  // Fläche mit dreissig Clips dreissig Mal ein Griff im Weg, den man
  // erst durchtabben muss, um zum nächsten Clip zu kommen.
  pegel.tabIndex = istGewaehlt(c.id) ? 0 : -1;
  kachel.append(pegel);

  // Der Ankerknopf — nur an Clips, die ein Gitter haben.
  //
  // Er ist Anzeige und Schalter in einem: Das Zeichen sagt, dass die Eins dieses
  // Clips rastet, der Klick schaltet es ab.
  if (clipGitter(c)) baueAnkerknopf(kachel, c);
  // Der Warp-Knopf, aus demselben Grund am selben Ort. Ohne Gitter gibt es kein
  // Tempo, das sich angleichen liesse - dann fehlt er ganz, statt grau zu behaupten,
  // es gaebe etwas zu schalten.
  if (clipGitter(c)) baueWarpknopf(kachel, c);

  machClipZiehbar(kachel, c);
  machKanteZiehbar(kante, kachel, c);
  machKanteLinksZiehbar(kanteLinks, kachel, c);
  machSlipZiehbar(slip, kachel, c);
  machPegelZiehbar(pegel, kachel, c);
  // Nach dem Bild, denn `ruesteBlenden` zeichnet in dessen SVG.
  ruesteBlenden(kachel, c);
  return kachel;
}

/**
 * Der Ankerknopf in der Kachel — Anzeige und Schalter in einem.
 *
 * Ein Knopf und kein Strich, aus demselben Grund wie bei den Marken:
 * Ein Zeichen, das nur dasteht, sagt nicht, dass man es umstellen kann, und
 * hätte keinen Weg über die Tastatur. Der Tabulatorstop liegt wie bei der
 * Pegellinie nur am gewählten Clip — sonst stünden auf einer Fläche mit
 * dreissig Clips dreissig Knöpfe im Weg.
 */
function baueAnkerknopf(kachel, clip) {
  const knopf = document.createElement('button');
  knopf.type = 'button';
  knopf.className = 'schnitt-clip-anker';
  knopf.dataset.rolle = 'clip-anker';
  const an = clip.ankerAn !== false;
  knopf.dataset.an = String(an);
  knopf.setAttribute('aria-pressed', String(an));
  // Pfeil nach unten auf die Eins: „hier sitzt Schlag 1".
  knopf.textContent = '↓1';
  knopf.setAttribute('aria-label',
    `Schlag 1 von ${clipAnzeigeName(clip)} rastet auf die Taktlinie`);
  knopf.setAttribute('aria-label', an
    ? 'Schlag 1 dieses Clips rastet auf die Taktlinie. Klick schaltet es ab.'
    : 'Dieser Clip rastet mit seiner Kante. Klick lässt wieder Schlag 1 rasten.');
  knopf.tabIndex = istGewaehlt(clip.id) ? 0 : -1;
  knopf.addEventListener('click', (e) => {
    e.stopPropagation();
    aendere(clipAnkerSetzen(modell, clip.id, clip.ankerAn === false));
  });
  // Der Zug am Clip darf hier nicht anfangen — sonst verschöbe ein
  // Klick auf den Knopf die Kachel (siehe `nicht:` in `machClipZiehbar`).
  knopf.addEventListener('pointerdown', (e) => e.stopPropagation());
  kachel.append(knopf);
}

/**
 * Was der Tempo-Angleich dieses Clips gerade tut, in einem Satz.
 *
 * Ein Ort für diesen Text, und drei lesen ihn: der Knopftitel, sein
 * `aria-label` und die Standzeile nach dem Umschalten.
 */
function warpText(clip) {
  const l = warpLage(clip, modell);
  if (l.lokal) return l.an ? (l.wirkt ? 'Lokale Warp-Marker aktiv' : 'Lokaler Warp ungültig: '+l.grund) : 'Lokale Warp-Marker ausgeschaltet und gespeichert';
  if (!l.gitter) return 'Ohne Beatgrid lässt sich nichts angleichen';
  const vz = l.prozent > 0 ? '+' : '';
  const spanne = `${String(l.clipBpm).replace('.', ',')} → `
    + `${String(modell.tempo).replace('.', ',')} BPM`
    + ` (${vz}${String(l.prozent).replace('.', ',')} %)`;
  if (l.grund === 'zu weit') {
    return `${spanne} — zu weit, über ±8 % wird nicht gedehnt`;
  }
  return l.an
    ? `Tempo angeglichen: ${spanne}`
    : `Tempo angleichen auf ${spanne}`;
}

/**
 * Der Warp-Knopf in der Kachel — Anzeige und Schalter in einem.
 *
 * Gebaut wie der Ankerknopf daneben. Er sitzt rechts neben ihm, trägt denselben
 * Tabulatorstop am gewählten Clip und dieselbe Klärung „aus heißt blass, nicht
 * unsichtbar".
 */
function baueWarpknopf(kachel, clip) {
  const l = warpLage(clip, modell);
  const knopf = document.createElement('button');
  knopf.type = 'button';
  knopf.className = 'schnitt-clip-anker schnitt-clip-warp';
  knopf.dataset.rolle = 'clip-warp';
  knopf.dataset.an = String(l.an);
  knopf.dataset.wirkt = String(l.wirkt);
  knopf.setAttribute('aria-pressed', String(l.an));
  // Der Doppelpfeil ist das Zeichen für „dehnen"; das Ausrufezeichen
  // kommt dazu, wenn der Schalter an ist und trotzdem nichts tut.
  knopf.textContent = l.an && !l.wirkt ? '↔!' : '↔';
  knopf.setAttribute('aria-label', `${clipAnzeigeName(clip)}: ${warpText(clip)}`);
  knopf.tabIndex = istGewaehlt(clip.id) ? 0 : -1;
  knopf.addEventListener('click', (e) => {
    e.stopPropagation();
    schalteWarp(clip.id);
  });
  knopf.addEventListener('pointerdown', (e) => e.stopPropagation());
  kachel.append(knopf);
}

/**
 * Legt den Tempo-Angleich eines Clips um und sagt, was das bedeutet.
 *
 * Ein Weg für Knopf und Taste — die Standzeile ist der Ort, an dem diese
 * Oberfläche spricht, und sie soll bei beiden dasselbe sagen.
 */
function schalteWarp(id) {
  const c = modell.clips.find((k) => k.id === id);
  if (!c) return;
  if (!clipGitter(c) && !c.warpKontext && !c.warpMarker?.length) {
    standZeile.hinweis = `${clipAnzeigeName(c)}: ohne Beatgrid lässt sich nichts angleichen`;
    return;
  }
  const versuch = clipWarpSetzen(modell, id, c.warp !== true);
  if (!versuch) return;
  aendere(versuch);
  const neuer = modell.clips.find((k) => k.id === id);
  standZeile.hinweis = `${clipAnzeigeName(c)}: ${warpText(neuer)}`;
}

// Grafiklaeufe gehoeren zu Quelle und Sichtrevision. Fertige Caches bleiben erhalten.
const grafikLaeufe = new Map();
let grafikSicht = 0;
let grafikLage = '';
let grafikModell = null;

function grafikSichtWechsel() {
  grafikSicht++;
  for (const [key, eintrag] of grafikLaeufe) {
    eintrag.lauf.stop(); grafikLaeufe.delete(key);
  }
}
function grafikLaeufeBereinigen() {
  for (const [key, e] of grafikLaeufe) if (!quelleBesitzGilt(e.besitz)
      || (['warten', 'fehler'].includes(e.lauf.zustand.art)
        && e.quellenKey !== quellenCacheSchluessel(e.pfad))) {
    e.lauf.stop(); grafikLaeufe.delete(key);
  }
}
beiQuellenwechsel(grafikLaeufeBereinigen);

// Gemeldet wird nur, solange der Lauf gilt — `Ladelauf` ruft sonst nicht.
function schnittGrafik(key, pfad, arbeit, uebernehmen, prioritaet = 0, meldetQuelle = false) {
  if (grafikLaeufe.has(key)) return;
  const besitz = quellenAbruf(pfad), sicht = grafikSicht;
  const eintrag = { pfad, besitz, quellenKey: quellenCacheSchluessel(pfad), lauf: new Ladelauf((zustand) => {
    if (meldetQuelle && typeof zustand?.fehler?.status === 'number') merkeQuelle(pfad, zustand.fehler.status !== 404);
    grafikLaeufeBereinigen(); quellenBilderAnfordern(pfad);
  }) };
  grafikLaeufe.set(key, eintrag);
  const gilt = () => sicht === grafikSicht && quelleBesitzGilt(besitz);
  eintrag.lauf.start((signal, aktuell) => grafikBand.hole(() => arbeit(signal, besitz),
    { signal, gilt: aktuell, prioritaet }), daten => {
      uebernehmen(daten); grafikLaeufe.delete(key);
    }, gilt);
}

function holeWelle(clip, prioritaet = 1) {
  const pfad = clip?.pfad;
  if (!pfad) return;
  const key = 'mini|' + quellenCacheSchluessel(pfad);
  schnittGrafik(key, pfad, (signal) => holeWellenform('/wellenform-datei?pfad=' + encodeURIComponent(pfad)
    + '&token=' + encodeURIComponent(token()), { signal }), daten => {
      merkeQuelle(pfad, true); merkeMiniatur(pfad, daten);
      nahansichtVergessen(pfad); quellenBilderAnfordern(pfad);
    }, prioritaet, true);
}

function wiederholeClipGrafik(pfad) {
  for (const [key, e] of grafikLaeufe) if (pfadSchluessel(e.pfad) === pfadSchluessel(pfad)) {
    e.lauf.stop(); grafikLaeufe.delete(key);
  }
  quellenBilderAnfordern(pfad);
}

function clipGrafikStand(clip) {
  return [...grafikLaeufe.values()].filter(e => pfadSchluessel(e.pfad) === pfadSchluessel(clip.pfad)
    && !['fertig', 'leer'].includes(e.lauf.zustand.art))
    .sort((a, b) => Number(b.lauf.zustand.art === 'fehler') - Number(a.lauf.zustand.art === 'fehler'))[0]?.lauf.zustand;
}

function zeigeClipLaden(kachel, clip, detail, mini) {
  const pfad = pfadSchluessel(clip.pfad);
  const offen = [...grafikLaeufe.values()].filter(e => pfadSchluessel(e.pfad) === pfad
    && !['fertig', 'leer'].includes(e.lauf.zustand.art));
  if (!offen.length || (detail && offen.every(e => e.lauf.zustand.art === 'laden'))) return;
  offen.sort((a, b) => Number(b.lauf.zustand.art === 'fehler') - Number(a.lauf.zustand.art === 'fehler'));
  const anzeige = new Ladeanzeige(kachel, () => {
    for (const [key, e] of grafikLaeufe) if (pfadSchluessel(e.pfad) === pfad) {
      e.lauf.stop(); grafikLaeufe.delete(key);
    }
    quellenBilderAnfordern(clip.pfad);
  }, mini ? 'Detailwelle · Übersicht' : 'Wellenform');
  const streifen = kachelStreifen(clip, clip.laengeTakte * zeichenLage.tb);
  // Hinter Anker und Warp. Ohne Knöpfe (kein Gitter, eingefroren) bleibt sie am Rand.
  const hinterKnoepfen = clipGitter(clip) && kachel.dataset.eingefroren !== 'true' ? 48 : 0;
  if (streifen) anzeige.element.style.left = `${streifen.von + hinterKnoepfen}px`;
  anzeige.zeige(offen[0].lauf.zustand);
}

/**
 * Zeichnet das Innere eines Clips — die Wellenform und die Blenden.
 *
 * Zwei SVG übereinander wären zwei Räume für dieselbe Fläche.
 *
 * An der Welle erkennt man, wo im Stück man ist — nicht nur, dass dort etwas
 * liegt.
 */
// ── Die Detailwelle in der Kachel
//
// Die Übersichtswelle (`.wfm`) hat eine Höhe je Bucket über den ganzen Track —
// hineingezoomt wird sie zum Brei, und einzelne Töne sind darin nicht zu erkennen.
// Die Route `/wellen-ausschnitt` liefert für einen Zeitraum bis zu 32.768 Spalten
// in der feinsten Stufe, die passt (64, 512 oder 4096 Frames je Spalte), links und
// rechts getrennt, mit RMS.
const AUSSCHNITT_SPALTEN_MAX = 32768;

/**
 * Wieviel Speicher die geholten Ausschnitte zusammen belegen dürfen.
 *
 * Der grösste Eintrag ist die grösste Anfrage: `32 + 8192·9` = 73.760 Byte.
 */
const AUSSCHNITTE_BYTES_MAX = 8 * 1024 * 1024;
const ausschnitte = new Deckelspeicher(AUSSCHNITTE_BYTES_MAX);
let spurenAngefordert = false;
let gesamteZeichnungAngefordert = false;
let spurenNeubauAngefordert = false;
const quellenBilderOffen = new Set();
// Nur die aktuell aufgebauten Kacheln, kein historischer Bild- oder Quellenbestand.
const quellenKacheln = new Map();
beiQuellenwechsel(pfad => { nahansichtVergessen(pfad); quellenBilderAnfordern(pfad); zeigeNahansicht(); zeigeSpektrum(); vergleichAuffrischen(); });

function merkeQuellenKachel(kachel, clip) {
  if (!clip.pfad) return;
  const p = pfadSchluessel(clip.pfad);
  if (!quellenKacheln.has(p)) quellenKacheln.set(p, new Map());
  quellenKacheln.get(p).set(clip.id, kachel);
}

function quellenBilderAnfordern(pfad) {
  if (!pfad) return;
  const p = pfadSchluessel(pfad);
  if (!quellenKacheln.has(p)) return;
  quellenBilderOffen.add(p);
  darstellungAnfordern();
}

// ── Eine Datei ändert sich, während die Seite offen ist
//
// Die Kachel zeichnet die Welle der Fassung, die sie geholt hat, und holt sie für diesen Stand nicht noch einmal. Die Datei kann
// draußen ersetzt werden: neu aufgenommen, neu gerendert, von einem anderen Programm überschrieben.
let quellenPruefungLaeuft = false;
async function quellenFassungenNachpruefen() {
  if (quellenPruefungLaeuft || document.visibilityState !== 'visible') return;
  quellenPruefungLaeuft = true;
  try {
    // Der Pfad, wie ihn das Modell trägt — die Kachelmappe kennt nur seinen Schlüssel.
    const pfade = new Map();
    for (const c of modell.clips) {
      const p = c.pfad ? pfadSchluessel(c.pfad) : null;
      if (p && quellenKacheln.has(p) && !pfade.has(p)) pfade.set(p, c.pfad);
    }
    for (const pfad of pfade.values()) {
      const stand = quelleStand(pfad);
      // Nie bestätigt: Die Kachel holt ohnehin, sobald sie zeichnet.
      if (stand.fassung === null) continue;
      let antwort;
      try {
        antwort = await grafikBand.hole(async () => {
          const r = await grafikAntwort(`/wellenform-datei?kopf=true&pfad=${encodeURIComponent(pfad)}&token=${encodeURIComponent(token())}`);
          await r.clone().arrayBuffer();
          return r;
        }, { prioritaet: 1 });
      } catch { continue; }
      if (!antwort.ok) continue;
      const fassung = quellenFassung(antwort.headers.get('x-hades-quellen-fassung'));
      if (fassung !== null && fassung !== stand.fassung && quelleStand(pfad) === stand) quelleNeuBeobachten(pfad);
    }
  } finally {
    quellenPruefungLaeuft = false;
  }
}
document.addEventListener('visibilitychange', () => { void quellenFassungenNachpruefen(); });
window.addEventListener('focus', () => { void quellenFassungenNachpruefen(); });

function zeichneQuellenBilder() {
  // Eine laufende Kanten-/Slip-/Blendenvorschau hat eigenen Zustand.
  if (gesteLaeuftJetzt()) return;
  const pfade = [...quellenBilderOffen];
  quellenBilderOffen.clear();
  if (!pfade.length) return;
  liesZeichenLage();
  const clips = new Map(modell.clips.map(c => [c.id, c]));
  for (const p of pfade) {
    for (const [id, kachel] of quellenKacheln.get(p) ?? []) {
      const clip = clips.get(id);
      if (!clip || !kachel.isConnected || !el.spuren.contains(kachel)
          || pfadSchluessel(clip.pfad) !== p) continue;
      // Nur Zierrat ersetzen: Griffe, Auswahl, Fokus und ihre Hörer bleiben.
      for (const bild of kachel.querySelectorAll('.schnitt-welle, .schnitt-welle-detail, .schnitt-pegelmarke, .schnitt-grid, .grafik-ladezustand')) bild.remove();
      kachel.classList.toggle('schnitt-clip-fehlt', quelleFehlt(clip.pfad));
      zeichneClipBild(kachel, clip);
      if (kachel.dataset.eingefroren !== 'true') {
        blendenZeichnen(kachel, wirksameFades(modell, id), clip.laengeTakte);
      }
    }
  }
  // Nur diese Nebenansichten lesen Welleninhalt oder Quellenlesbarkeit.
  // Lineal, Dauer, Tempo, Master und Modellwarnungen ändern sich dabei nicht.
  zeigeNahansicht();
  spektrumAuffrischen();
  quelleAuffrischen();
}

function zeichnungAnfordern() {
  gesamteZeichnungAngefordert = true;
  spurenAnfordern();
}

function spurenAnfordern() {
  spurenNeubauAngefordert = true;
  darstellungAnfordern();
}

function darstellungAnfordern() {
  if (spurenAngefordert) return;
  spurenAngefordert = true;
  requestAnimationFrame(() => {
    spurenAngefordert = false;
    const alles = gesamteZeichnungAngefordert;
    const spuren = spurenNeubauAngefordert;
    gesamteZeichnungAngefordert = false;
    spurenNeubauAngefordert = false;
    if (alles) zeichne();
    else if (spuren) zeichneSpuren();
    else zeichneQuellenBilder();
  });
}

function ausschnittSchluessel(pfad, vonS, bisS, spalten) {
  return `${quellenCacheSchluessel(pfad)}|${vonS.toFixed(3)}|${bisS.toFixed(3)}|${spalten}`;
}

function holeAusschnitt(pfad, vonS, bisS, spalten) {
  const key = ausschnittSchluessel(pfad, vonS, bisS, spalten);
  if (ausschnitte.hat(key)) return;
  schnittGrafik('detail|' + key, pfad, async (signal, besitz) => {
    const antwort = await grafikAntwort(`/wellen-ausschnitt?pfad=${encodeURIComponent(pfad)}&von_s=${vonS}&bis_s=${bisS}`
      + `&spalten=${spalten}&farbe=1&onsets=1&token=${encodeURIComponent(token())}`, { signal });
    const eintrag = liesAusschnitt(await antwort.arrayBuffer());
    if (!eintrag) throw Error('Detailwelle: ungueltiges Datenformat');
    if (!quelleAntwort(besitz, antwort)) throw Error('Detailwelle: ueberholte Quelle');
    return eintrag;
  }, eintrag => {
    merkeQuelle(pfad, true);
    ausschnitte.lege(ausschnittSchluessel(pfad, vonS, bisS, spalten), eintrag, eintrag.huelle.byteLength + 32);
    quellenBilderAnfordern(pfad);
  }, 0, true);
}

/** Die Stufen der Pyramide in Frames je Spalte (`STUFEN` in engine/src/analyze/pyramide.rs), die gröbste zuerst. */
const AUSSCHNITT_STUFEN = [4096, 512, 64];

/**
 * Wie viele Spalten die Anfrage nennt: eine Zweierpotenz, mit der die Engine die gröbste Stufe wählt, deren Spalte
 * höchstens einen Pixel breit ist.
 *
 * Die Engine nimmt aber die feinste Stufe, deren Spaltenzahl in die Anfrage passt, und die Stufen liegen um den Faktor acht
 * auseinander. Die Abtastrate steht erst in der Antwort; darum entscheidet die niedrigste übliche (44,1 kHz) über die Stufe
 * und die höchste (96 kHz) über die Zahl.
 */
function ausschnittSpalten(breitePx, sekunden) {
  const framesJePx = sekunden * 44100 / Math.max(1, breitePx);
  const stufe = AUSSCHNITT_STUFEN.find((f) => f <= framesJePx) ?? 64;
  const gebraucht = sekunden * 96000 / stufe + 2;
  let s = 128;
  while (s < gebraucht && s < AUSSCHNITT_SPALTEN_MAX) s *= 2;
  return s;
}

// ── Die Sample-Stufe: rohe Abtastwerte beim tiefsten Zoom

/**
 * Wieviel Speicher die geholten Sample-Fenster zusammen belegen dürfen.
 *
 * Ein Fenster ist `32 + Frames·4` Byte; die grösste Anfrage (65.536 Frames)
 * sind 256 KiB. 8 MiB tragen damit 32 Fenster — mehr als die Kacheln einer
 * vollen Fläche auf dieser Zoomstufe überhaupt zeigen können, denn dort ist
 * ein einziger Clip breiter als der Schirm.
 */
const SAMPLES_BYTES_MAX = 8 * 1024 * 1024;

/** Grösste Zahl Frames je Anfrage — muss zu `ANZAHL_MAX` in der Engine passen. */
const SAMPLE_ANZAHL_MAX = 65_536;

const samples = new Deckelspeicher(SAMPLES_BYTES_MAX);

function sampleSchluessel(pfad, vonFrame, anzahl) {
  return `${quellenCacheSchluessel(pfad)}|${vonFrame}|${anzahl}`;
}

/**
 * Holt ein Fenster roher Abtastwerte von der Engine.
 *
 * Eine ältere Engine kennt die Route nicht. Dann kommt 404, `liesSamples`
 * bekommt nichts, und die Kachel zeichnet weiter aus `HWP1`.
 */
function holeSamples(pfad, vonFrame, anzahl) {
  if (!(anzahl > 0)) return;
  const n = Math.min(anzahl, SAMPLE_ANZAHL_MAX);
  const key = sampleSchluessel(pfad, vonFrame, n);
  if (samples.hat(key)) return;
  schnittGrafik('samples|' + key, pfad, async (signal, besitz) => {
    const antwort = await grafikAntwort(`/wellen-samples?pfad=${encodeURIComponent(pfad)}&von_frame=${vonFrame}`
      + `&anzahl=${n}&token=${encodeURIComponent(token())}`, { signal });
    const eintrag = liesSamples(await antwort.arrayBuffer());
    if (!eintrag) throw Error('Samplewelle: ungueltiges Datenformat');
    if (!quelleAntwort(besitz, antwort)) throw Error('Samplewelle: ueberholte Quelle');
    return eintrag;
  }, eintrag => {
    samples.lege(sampleSchluessel(pfad, vonFrame, n), eintrag, eintrag.werte.byteLength + 32);
    quellenBilderAnfordern(pfad);
  });
}

/**
 * Breite eines Kachelstreifens in Pixeln.
 *
 * Warum gerastert und nicht genau das Sichtfenster. Stünde im Schlüssel die
 * Rollposition, legte jeder Pixel Bildlauf einen neuen Ausschnitt an und holte ihn
 * neu.
 */
const STREIFEN_PX = 4096;

/**
 * Welcher Streifen der Kachel gezeichnet wird — oder `null`, wenn keiner.
 *
 * Passt die ganze Kachel in einen Streifen, ist es die ganze Kachel. Sonst der
 * Streifen (höchstens zwei), in dem das Sichtfenster liegt: 8192 px sind auf jedem
 * Schirm mehr als genug, und ein Canvas darf ohnehin nur 65.535 px breit sein.
 */
function kachelStreifen(clip, breitePx) {
  if (!el.flaeche) return { von: 0, bis: breitePx };
  const links = clip.startTakt * zeichenLage.tb;
  const x0 = zeichenLage.scroll - links;
  const x1 = x0 + zeichenLage.fenster;
  if (x1 <= 0 || x0 >= breitePx) return null;
  // Auch kurze Clips laden erst im Sichtfenster. Innerhalb bleibt ihr Bild ganz.
  if (breitePx <= STREIFEN_PX) return { von: 0, bis: breitePx };

  const s0 = Math.max(0, Math.floor(x0 / STREIFEN_PX));
  let s1 = Math.floor(Math.max(0, x1 - 1) / STREIFEN_PX) + 1;
  if (s1 - s0 > 2) s1 = s0 + 2;
  return {
    von: s0 * STREIFEN_PX,
    bis: Math.min(breitePx, s1 * STREIFEN_PX),
  };
}

/**
 * Wieviel Speicher die fertigen Kachelbilder zusammen belegen dürfen.
 *
 * Ein Canvas kostet `Breite · Höhe · 4` Byte: die übliche Kachel von
 * 960×64 px sind 245 KiB, die breiteste bei `ZOOM_MAX` und acht Takten
 * (15.360 px) sind 3,75 MiB. 24 MiB tragen damit die 48 Kacheln einer
 * vollen Fläche in üblicher Breite (11,8 MiB) mit Reserve, und bei extremem
 * Zoom immer noch sechs davon — mehr sind auf einem Schirm nicht zu sehen.
 */
const BILDER_BYTES_MAX = 24 * 1024 * 1024;

/**
 * Die fertig gezeichneten Kachelbilder, nach Clip-Kennung.
 *
 * Der Anlass: `zeichneSpuren()` baut bei jeder Änderung jede Zeile neu — auch
 * beim Verschieben eines einzigen Clips, beim Wählen, beim eintreffenden
 * Statusbericht. Bei 48 Kacheln ist das eine halbe Sekunde für ein Bild, das sich
 * nicht geändert hat.
 */
const clipBilder = new Deckelspeicher(BILDER_BYTES_MAX);

/**
 * Die beiden Farben der Detailwelle, einmal je Zeichendurchgang gelesen.
 *
 * `getComputedStyle` ist ein erzwungener Stilabgleich. Und sie gehören in den
 * Bildschlüssel: Wer das Thema umschaltet, bekommt sonst die alten Bilder.
 */
let detailFarben = {
  huelle: 'rgb(255 255 255 / 0.55)',
  kern: 'rgb(255 255 255 / 0.9)',
  onset: 'rgb(236 232 221 / 0.9)',
  // Die zwei Gitterfarben stehen hier.
  gridSchlag: 'rgb(0 0 0 / 0.35)',
  gridTakt: 'rgb(0 0 0 / 0.7)',
  // Die Pegelmarken, aus demselben Grund hier.
  ueber: 'rgb(220 90 78)',
  pegelGitter: 'rgb(0 0 0 / 0.42)',
  pegelNull: 'rgb(220 90 78 / 0.85)',
};

/**
 * Taktbreite und Sichtfenster, einmal je Zeichendurchgang gelesen.
 *
 * Dieselbe Falle wie bei den Farben, nur teurer. `taktBreite()` und
 * `sichtfenster()` fragen beide `getComputedStyle`, und `zeichneClipBild` und
 * `kachelStreifen` brauchen sie je Kachel.
 */
let zeichenLage = { tb: 120, scroll: 0, fenster: 1000 };

function liesZeichenLage() {
  const stil = getComputedStyle(document.body);
  detailFarben = {
    huelle: stil.getPropertyValue('--welle-detail').trim() || 'rgb(255 255 255 / 0.55)',
    kern: stil.getPropertyValue('--welle-detail-kern').trim() || 'rgb(255 255 255 / 0.9)',
    // Und die Ticks — im selben Zug gelesen wie die zwei darueber, aus demselben
    // Grund: `getComputedStyle` je Kachel waeren 48 erzwungene Stilabgleiche fuer eine
    // Zahl, die fuer alle dieselbe ist.
    onset: stil.getPropertyValue('--wf-onset').trim() || detailFarben.onset,
    gridSchlag: stil.getPropertyValue('--clip-grid-schlag').trim() || 'rgb(0 0 0 / 0.35)',
    gridTakt: stil.getPropertyValue('--clip-grid-takt').trim() || 'rgb(0 0 0 / 0.7)',
    ueber: stil.getPropertyValue('--clip-ueber').trim() || detailFarben.ueber,
    pegelGitter: stil.getPropertyValue('--clip-pegelgitter').trim() || 'rgb(0 0 0 / 0.42)',
    pegelNull: stil.getPropertyValue('--clip-pegelgitter-null').trim() || detailFarben.pegelNull,
  };
  const f = el.flaeche ? sichtfenster() : null;
  zeichenLage = {
    tb: f ? f.tb : taktBreite(),
    scroll: el.flaeche ? el.flaeche.scrollLeft : 0,
    fenster: f ? f.breitePx : 1000,
  };
  const lage = JSON.stringify(zeichenLage);
  if (lage !== grafikLage || modell !== grafikModell) {
    grafikLage = lage; grafikModell = modell; grafikSichtWechsel();
  }
}

/**
 * Zeichnet den Ausschnitt eines Clips auf ein Canvas in der Kachel — oder
 * fordert ihn an und sagt `false`, dann malt der Aufrufer die Übersicht.
 */
function zeichneDetail(kachel, clip, breitePx) {
  const vonS = Number(clip.quelleStartS) || 0;
  // Wie viel Quelle dieser Clip verbraucht - mit Tempo-Angleich weniger (oder
  // mehr) als seine Laenge auf der Flaeche. Die eine Umrechnung steht im Modell und
  // wird hier nur gerufen.
  const bisS = vonS + clipQuelleSpanneS(clip, modell);
  if (!(bisS > vonS)) return false;
  // Das Bild ist so hoch wie seine Kachel. Die Zahl kommt aus dem Modell, nicht aus dem Layout: Zeile minus neun Pixel
  // (Rand und Luft der Kachel), in hohen Spuren minus die Titelleiste.
  const spurHoehe = sichtHoehe(clip.spur);
  const H = Math.max(20, Math.min(96, Math.round(spurHoehe - 9 - (kopfStufe(spurHoehe) === 'klein' ? 0 : 14))));

  // Nur der Streifen, der zu sehen ist. Ein Canvas darf in Chrome höchstens
  // 65.535 px messen.
  const streifen = kachelStreifen(clip, breitePx);
  if (!streifen) return false;
  const W = Math.max(1, Math.round(streifen.bis - streifen.von));

  // Welcher Teil der Quelle liegt in diesem Streifen?
  const anteil = (x) => warpQuelleBei(clip, x / Math.max(1,breitePx) * clip.laengeTakte, modell, clipDehnung(clip,modell));
  const vonStreifenS = anteil(streifen.von);
  const bisStreifenS = anteil(streifen.bis);

  // Erst die Daten, dann der Bildspeicher: Der Bildschlüssel muss die Quelle nennen.
  const spalten = ausschnittSpalten(W, bisStreifenS - vonStreifenS);
  const a = ausschnitte.hole(
    ausschnittSchluessel(clip.pfad, vonStreifenS, bisStreifenS, spalten),
  );
  if (!a) {
    holeAusschnitt(clip.pfad, vonStreifenS, bisStreifenS, spalten);
    return false;
  }

  // Reicht die Pyramide noch? Ihre feinste Stufe sind 64 Frames je Spalte.
  const vonFrame = Math.floor(vonStreifenS * a.rate);
  const bisFrame = Math.ceil(bisStreifenS * a.rate);
  const frames = bisFrame - vonFrame;
  const proSample = pxJeSample(W, frames);
  let s = null;
  // Zwei Bedingungen, und die zweite ist die schärfere. Die erste sagt, ab wann
  // die Pyramide nichts mehr zu sagen hat (1/64 px je Sample ist ihre
  // Basisauflösung).
  if (proSample > 1 / PYRAMIDE_BASIS_FRAMES && frames > 0 && frames <= SAMPLE_ANZAHL_MAX) {
    s = samples.hole(sampleSchluessel(clip.pfad, vonFrame, frames));
    if (!s) {
      holeSamples(clip.pfad, vonFrame, frames);
      // Bis die Antwort da ist, zeichnet die Pyramide weiter — grob, aber
      // ehrlich. Ein leeres Feld wäre die schlechtere Antwort.
    }
  }

  // Liegt das Bild schon fertig da? Dann hängt es sich nur um.
  const bild = clipBilder.hole(clip.id);
  const schluessel = bildSchluessel({
    pfad: clip.pfad, vonS: vonStreifenS, bisS: bisStreifenS, breite: W, hoehe: H,
    huelle: detailFarben.huelle, kern: detailFarben.kern,
    onset: detailFarben.onset,
    quelle: s ? 'samples' : 'pyramide',
    quellenStand: quellenCacheSchluessel(clip.pfad),
  }) + ((clip.warp === true && warpKontextVon(clip)) || modell.tempoKarte?.length > 1 ? JSON.stringify([warpAktiveFelder(clip).warpKontext,modell.tempoKarte,clip.startTakt]) : '')
    // Ohne die Palette im Schlüssel hängte `zeichne()` nach einem Palettenwechsel das alte Bild wieder ein.
    + `|palette${wellenPaletteRevision}`;
  if (bild && bild.schluessel === schluessel) {
    stelleCanvas(bild.canvas, streifen, breitePx);
    kachel.append(bild.canvas);
    pegelQuelleMerken(kachel, clip, { a, s, vonS: vonStreifenS, bisS: bisStreifenS, W, H, streifen, breitePx });
    return true;
  }

  const c = document.createElement('canvas');
  c.className = 'schnitt-welle-detail';
  c.width = W;
  c.height = H;
  const g = c.getContext('2d');
  if (s) {
    // Die Farbe kommt aus der nächstgröberen Stufe: `HWP1` hat die Bänder für dieselbe
    // Stelle. Ein Bandfilter über 400 Samples wäre kürzer als eine Periode von 100 Hz
    // und damit erfunden.
    zeichneSamples(g, s, {
      breite: W,
      hoehe: H,
      vonFrame,
      bisFrame,
      huelle: detailFarben.huelle,
      kern: detailFarben.kern,
      farbe: a.farbig ? bandFarbeBei(a, vonFrame, bisFrame, W) : null,
    });
  } else {
    zeichneSpalten(g, a, {
      breite: W,
      hoehe: H,
      vonS: vonStreifenS,
      bisS: bisStreifenS,
      huelle: detailFarben.huelle,
      kern: detailFarben.kern,
    });
  }
  // Und die Anschlaege darueber — auf dieses Canvas und nicht auf ein drittes:
  // Sie entstehen aus denselben Daten im selben Zug, haengen an denselben Angaben
  // wie das Bild und liegen damit im selben Speicher. Die Beatgrid-Striche kommen
  // spaeter und auf ein eigenes Canvas darueber; wo sich beide kreuzen, gewinnt der
  // Strich mit der haerteren Auskunft.
  zeichneTicks(g, a, {
    breite: W,
    hoehe: H,
    vonS: vonStreifenS,
    bisS: bisStreifenS,
    farbe: detailFarben.onset,
  });
  // Die Originalwelle wird segmentweise auf dieselbe lokale Zeit wie die Marker gelegt.
  if ((clip.warp === true && warpKontextVon(clip)) || modell.tempoKarte?.length > 1) {
    const original = document.createElement('canvas'); original.width=W; original.height=H;
    original.getContext('2d').drawImage(c,0,0); g.clearRect(0,0,W,H);
    for (const teil of warpBildStuecke(clip,modell,clipDehnung(clip,modell),streifen.von/breitePx*clip.laengeTakte,streifen.bis/breitePx*clip.laengeTakte,W)) {
      g.drawImage(original,teil.quelleX,0,teil.quelleBreite,H,teil.zielX,0,teil.zielBreite,H);
    }
  }
  clipBilder.lege(clip.id, { schluessel, canvas: c }, W * H * 4);
  stelleCanvas(c, streifen, breitePx);
  kachel.append(c);
  // Pegelmarken auf ein eigenes Canvas darüber: Sie hängen am Clippegel, das Bild nicht.
  pegelQuelleMerken(kachel, clip, { a, s, vonS: vonStreifenS, bisS: bisStreifenS, W, H, streifen, breitePx });
  return true;
}

/**
 * Stellt das Canvas an seinen Platz in der Kachel.
 *
 * `.schnitt-welle-detail` trägt im Stylesheet `inset: 0` und `width: 100%`.
 * Solange der Streifen die ganze Kachel ist, bleibt das so; sonst gewinnen
 * `left`/`width` am Element, und `right: auto` nimmt dem `inset` seine
 * zweite Hälfte — ohne das zöge die rechte Kante das Canvas wieder auf.
 */
function stelleCanvas(c, streifen, breitePx) {
  if (streifen.von === 0 && streifen.bis >= breitePx) {
    c.style.left = '';
    c.style.width = '';
    c.style.right = '';
    return;
  }
  c.style.left = `${streifen.von}px`;
  c.style.width = `${streifen.bis - streifen.von}px`;
  c.style.right = 'auto';
}

/**
 * Eine Farbfunktion über den Pixeln eines Sample-Streifens.
 *
 * Sie greift in denselben `HWP1`-Ausschnitt, der ohne die Sample-Stufe gezeichnet
 * würde, und liefert je Pixel die Farbe der Spalte, die dort liegt. Damit sieht
 * dieselbe Stelle desselben Tracks auf jeder Zoomstufe gleich aus.
 */
function bandFarbeBei(a, vonFrame, bisFrame, breite) {
  const framesJePx = (bisFrame - vonFrame) / Math.max(1, breite);
  return (x) => {
    let i = Math.floor((vonFrame + x * framesJePx - a.erstesFrame) / a.jeSpalte);
    i = Math.max(0, Math.min(a.spalten - 1, i));
    const p = i * a.schritt;
    return bandFarbe(a.baender[p + 6], a.baender[p + 7], a.baender[p + 8]);
  };
}

// ── Die Beatgrid-Striche in der Kachel
//
// Ein eigenes Canvas über dem der Detailwelle, und das ist kein Aufwand,
// sondern die Schichtung: Die Striche gehören auf die Welle, nicht in sie,
// und sie erscheinen auch dann, wenn der Wellenausschnitt noch unterwegs
// ist. Sie ins Blenden-SVG zu zeichnen wäre bei 1920 px je Takt und acht
// Spuren ein DOM aus Tausenden Knoten, die bei jedem Zug mitwandern.

/** Ab so vielen Pixeln je Strich wird gezeichnet — darunter ist es Fläche. */
const GRID_PX_MIN = 4;

/**
 * Malt die Beat-Striche eines Clips, oder sagt `false`.
 *
 * Zwei Dichtestufen, nicht eine. Liegen die Schläge zu eng, fallen sie weg und
 * die Einsen bleiben — ein Clip bei kleinem Zoom zeigt dann immer noch, wo seine
 * Takte liegen.
 */
function zeichneGridAufKachel(kachel, clip, breitePx) {
  const g = clipGitter(clip);
  if (!g) return false;
  // Nur der Streifen, der zu sehen ist - derselbe wie bei der Welle.
  //
  // Bei `ZOOM_MAX` und acht Takten sind das 15.360 x 64 px, also 3,75 MiB, und zwar
  // je Kachel und bei jedem Neuzeichnen - auch fuer Clips weit ausserhalb des
  // Fensters.
  const streifen = kachelStreifen(clip, breitePx);
  if (!streifen) return false;
  const vonS = Number(clip.quelleStartS) || 0;
  // Und hier liegt der ganze Tempo-Angleich: Die Striche rechnen in
  // QUELLsekunden, und wie viel Quelle in die Kachel passt, sagt
  // `clipQuelleSpanneS`. Mit Angleich passt weniger hinein, und genau deshalb landet
  // ein 128er Schlag auf dem 124er Lineal - `intervallS * dehnung = 60 /
  // projekt_bpm`.
  const bisS = vonS + clipQuelleSpanneS(clip, modell);
  if (!(bisS > vonS)) return false;
  const W = Math.max(1, Math.round(streifen.bis - streifen.von));

  // Welcher Teil der Quelle liegt in diesem Streifen? Dieselbe Rechnung wie
  // in `zeichneDetail` - beide muessen auf denselben Sekunden stehen, sonst
  // liegen die Striche neben ihren Anschlaegen.
  const anteil = (x) => warpQuelleBei(clip, x / Math.max(1,breitePx) * clip.laengeTakte, modell, clipDehnung(clip,modell));
  const vonStreifenS = anteil(streifen.von);
  const bisStreifenS = anteil(streifen.bis);
  if (!(bisStreifenS > vonStreifenS)) return false;

  // `intervallS / Spanne * Breite` ist ein Verhaeltnis: Spanne und Breite schrumpfen
  // zusammen, der Quotient bleibt. Der Streifen aendert also, WIEVIEL gezeichnet
  // wird, nicht die Entscheidung, OB die feinen Striche noch auseinanderliegen.
  const pxJeSchlag = (g.intervallS / (bisStreifenS - vonStreifenS)) * W;
  const nurEinsen = pxJeSchlag < GRID_PX_MIN;
  if (nurEinsen && pxJeSchlag * g.schlaegeJeTakt < GRID_PX_MIN) return false;
  let schlaege = gridSchlaege(clip, vonStreifenS, bisStreifenS);
  if (nurEinsen) schlaege = schlaege.filter((b) => b.eins);
  if (!schlaege.length) return false;

  const c = document.createElement('canvas');
  c.className = 'schnitt-grid';
  c.width = W;
  c.height = 64;
  const lokal = (clip.warp === true && warpKontextVon(clip)) || modell.tempoKarte?.length > 1;
  zeichneGrid(c.getContext('2d'), lokal ? schlaege.map(b=>({...b,s:warpTaktBeiQuelle(clip,b.s,modell,clipDehnung(clip,modell))})) : schlaege, {
    breite: W,
    hoehe: 64,
    vonS: lokal ? streifen.von/breitePx*clip.laengeTakte : vonStreifenS,
    bisS: lokal ? streifen.bis/breitePx*clip.laengeTakte : bisStreifenS,
    // Einmal je Durchgang gelesen, nicht je Kachel - siehe `detailFarben`.
    schlag: detailFarben.gridSchlag,
    takt: detailFarben.gridTakt,
  });
  // Ans richtige Stueck der Kachel - dieselbe Funktion wie beim Wellenbild.
  stelleCanvas(c, streifen, breitePx);
  kachel.append(c);
  return true;
}

// ── Pegelmarken in der Clipwelle
//
// Die Übersteuerungsmarke steht immer, das dB-Gitter nur auf Wunsch (Leitlinie: zu per Vorgabe, Haken
// `#schnitt-pegelgitter`). Beide rechnen mit dem Pegel, den der Clip spielt (`clipDbGespielt`), und mit derselben
// Kennlinie wie das Bild darunter: Die Hüllkurve trägt 48 dB auf ±127 (`quantisiere` in `pyramide.rs`), die Sample-Stufe
// zeichnet linear.
/** Die Höhen des Gitters in dBFS am Ausgang des Clips. */
const PEGEL_GITTER_DB = [0, -6, -12, -24];
/** Muss zu `DB_FENSTER` in engine/src/analyze/waveform.rs passen. */
const KENNLINIE_DB = 48;
/** Die Wahl des dB-Gitters wird für diesen Browser gemerkt. */
const PEGEL_GITTER_SCHLUESSEL = 'hades-schnitt-pegelgitter';
let pegelGitterAn = (() => { try { return localStorage.getItem(PEGEL_GITTER_SCHLUESSEL) === 'an'; } catch { return false; } })();

function pegelQuelleMerken(kachel, clip, q) {
  kachel.__pegelQuelle = q;
  kachel.__pegelStand = '';
  zeichnePegelmarke(kachel, clip);
}

/** Je Pixelspalte die vier Spitzen (links oben/unten, rechts oben/unten) der Hüllkurve und wie viele die Schwelle reissen. */
function pegelSpitzen(a, q, schwelle) {
  const W = q.W;
  const sp = new Uint8Array(W * 4);
  const d = a.huelle;
  const schritt = a.schritt;
  const frameVon = q.vonS * a.rate;
  const jePx = ((q.bisS - q.vonS) * a.rate) / W;
  let n = 0;
  for (let x = 0; x < W; x += 1) {
    const f0 = frameVon + x * jePx;
    let i0 = Math.floor((f0 - a.erstesFrame) / a.jeSpalte);
    let i1 = Math.ceil((f0 + jePx - a.erstesFrame) / a.jeSpalte);
    i0 = Math.max(0, Math.min(a.spalten - 1, i0));
    i1 = Math.max(i0 + 1, Math.min(a.spalten, i1));
    let lo = 0, lu = 0, ro = 0, ru = 0;
    for (let i = i0; i < i1; i += 1) {
      const p = i * schritt;
      if (d[p + 1] > lo) lo = d[p + 1];
      if (-d[p] > lu) lu = -d[p];
      if (d[p + 3] > ro) ro = d[p + 3];
      if (-d[p + 2] > ru) ru = -d[p + 2];
    }
    const o = x * 4;
    sp[o] = lo; sp[o + 1] = lu; sp[o + 2] = ro; sp[o + 3] = ru;
    if (lo > schwelle || lu > schwelle || ro > schwelle || ru > schwelle) n += 1;
  }
  return { sp, n };
}

/** Malt Gitter und Übersteuerung einer Kachel — oder nimmt das Canvas weg, wenn es nichts zu sagen gibt. */
function zeichnePegelmarke(kachel, clip) {
  const q = kachel.__pegelQuelle;
  const alt = kachel.querySelector(':scope > .schnitt-pegelmarke');
  if (!q) { alt?.remove(); kachel.__pegelStand = ''; return; }
  const g = clipDbGespielt(clip);
  const stand = `${g}|${pegelGitterAn}|${wellenPaletteRevision}`;
  if (kachel.__pegelStand === stand) return;
  kachel.__pegelStand = stand;
  const { a, W, H } = q;
  // Die Schwelle in Bytes der Hüllkurve: Quelle + Clippegel > 0 dBFS heisst Quelle > −g dB, auf der 48-dB-Kennlinie
  // also mehr als 127·(48 − g)/48. Bei g ≤ 0 kann kein Byte darüber liegen — dann kostet die Marke keine Schleife.
  const schwelle = (127 * (KENNLINIE_DB - g)) / KENNLINIE_DB;
  const spitzen = schwelle < 127 ? pegelSpitzen(a, q, schwelle) : null;
  const ueber = spitzen ? spitzen.n : 0;
  if (!ueber && !pegelGitterAn) { alt?.remove(); return; }
  const o = alt ?? document.createElement('canvas');
  o.className = 'schnitt-pegelmarke';
  o.width = W;
  o.height = H;
  const ctx = o.getContext('2d');
  const linear = Boolean(q.s);
  // Dieselben Nulllinien wie die Welle; die rohen Samples haben immer zwei Bahnen.
  const { mitte, oL, oR, halb } = linear ? { mitte: false, oL: H / 4, oR: (3 * H) / 4, halb: H / 4 - 1 } : bahnenVon(H);
  const anteil = (db) => (linear ? Math.pow(10, db / 20) : (db + KENNLINIE_DB) / KENNLINIE_DB);
  const gitter = [];
  if (pegelGitterAn) {
    for (const stufe of PEGEL_GITTER_DB) {
      const f = anteil(stufe - g);
      if (!(f > 0 && f <= 1)) continue;
      const d = f * halb;
      ctx.fillStyle = stufe === 0 ? detailFarben.pegelNull : detailFarben.pegelGitter;
      for (const y of mitte ? [oL - d, oR + d] : [oL - d, oL + d, oR - d, oR + d]) ctx.fillRect(0, Math.round(y - 0.5), W, 1);
      gitter.push(`${stufe}:${Math.round((oL - d) * 10000) / 10000}`);
    }
  }
  if (ueber) {
    ctx.fillStyle = detailFarben.ueber;
    const sp = spitzen.sp;
    const jeByte = halb / 127;
    for (let x = 0; x < W; x += 1) {
      const p = x * 4;
      let an = false;
      if (mitte) {
        // Eine Mitte: links nach oben, rechts nach unten, je Kanal der größere der beiden Ausschläge.
        const l = Math.max(sp[p], sp[p + 1]), r = Math.max(sp[p + 2], sp[p + 3]);
        if (l > schwelle) { an = true; ctx.fillRect(x, oL - l * jeByte, 1, (l - schwelle) * jeByte); }
        if (r > schwelle) { an = true; ctx.fillRect(x, oR + schwelle * jeByte, 1, (r - schwelle) * jeByte); }
        if (an) { ctx.fillRect(x, 0, 1, 3); ctx.fillRect(x, H - 3, 1, 3); }
        continue;
      }
      // Der Teil der Hüllkurve jenseits von 0 dBFS, je Kanal und Seite — so weit, wie er übersteht.
      if (sp[p] > schwelle) { an = true; if (!linear) ctx.fillRect(x, oL - sp[p] * jeByte, 1, (sp[p] - schwelle) * jeByte); }
      if (sp[p + 1] > schwelle) { an = true; if (!linear) ctx.fillRect(x, oL + schwelle * jeByte, 1, (sp[p + 1] - schwelle) * jeByte); }
      if (sp[p + 2] > schwelle) { an = true; if (!linear) ctx.fillRect(x, oR - sp[p + 2] * jeByte, 1, (sp[p + 2] - schwelle) * jeByte); }
      if (sp[p + 3] > schwelle) { an = true; if (!linear) ctx.fillRect(x, oR + schwelle * jeByte, 1, (sp[p + 3] - schwelle) * jeByte); }
      // Und ein Streifen am oberen und unteren Rand: Auch ein Überstand von einem Bruchteil eines Pixels ist zu sehen.
      if (an) { ctx.fillRect(x, 0, 1, 3); ctx.fillRect(x, H - 3, 1, 3); }
    }
  }
  // Mit Warp liegt die Welle stückweise anders als ihre Quelle — die Marken folgen ihr auf dieselben Stücke.
  if ((clip.warp === true && warpKontextVon(clip)) || modell.tempoKarte?.length > 1) {
    const roh = document.createElement('canvas'); roh.width = W; roh.height = H;
    roh.getContext('2d').drawImage(o, 0, 0); ctx.clearRect(0, 0, W, H);
    for (const teil of warpBildStuecke(clip, modell, clipDehnung(clip, modell), q.streifen.von / q.breitePx * clip.laengeTakte,
      q.streifen.bis / q.breitePx * clip.laengeTakte, W)) {
      ctx.drawImage(roh, teil.quelleX, 0, teil.quelleBreite, H, teil.zielX, 0, teil.zielBreite, H);
    }
  }
  o.dataset.ueber = String(ueber);
  o.dataset.gitter = pegelGitterAn ? gitter.join(';') : 'aus';
  o.dataset.pegelDb = String(g);
  stelleCanvas(o, q.streifen, q.breitePx);
  if (!alt) {
    const detail = kachel.querySelector(':scope > .schnitt-welle-detail');
    if (detail) detail.after(o);
    else kachel.append(o);
  }
}

function zeichneClipBild(kachel, clip) {
  // Ohne Detailwelle keine Pegelmarke: Sie liest dieselbe Hüllkurve wie das Bild.
  kachel.__pegelQuelle = null;
  const imBild = Boolean(kachelStreifen(clip, clip.laengeTakte * zeichenLage.tb));
  const welle = gemerkteMiniatur(clip.pfad);
  if (!welle && imBild) {
    // Nicht da? Dann holen.
    holeWelle(clip);
  }
  // Der Ausschnitt in Kachelbreite — die Übersicht nur, solange er fehlt.
  const detail = zeichneDetail(kachel, clip, clip.laengeTakte * zeichenLage.tb);
  // Und die Beat-Striche darueber - unabhaengig davon, ob die Detailwelle schon da
  // ist.
  zeichneGridAufKachel(kachel, clip, clip.laengeTakte * zeichenLage.tb);

  // Welcher Teil der Miniatur gehört zu diesem Clip?
  let von = 0;
  let bis = welle ? welle.length : 0;
  const dauer = Number(clip.dauerS);
  if (welle && Number.isFinite(dauer) && dauer > 0) {
    const clipS = clipQuelleSpanneS(clip, modell);
    const startS = Number(clip.quelleStartS) || 0;
    von = Math.max(0, Math.min(welle.length - 1, Math.floor((startS / dauer) * welle.length)));
    bis = Math.max(von + 1, Math.min(welle.length, Math.ceil(((startS + clipS) / dauer) * welle.length)));
  }
  const striche = bis - von;

  const NS = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(NS, 'svg');
  svg.setAttribute('class', 'schnitt-welle');
  // Die Breite des Koordinatenraums: mit Welle die Zahl der Stützstellen, ohne Welle 100.
  // Auch ein Clip ohne Welle hat Blenden, und sie werden in dieses SVG gezeichnet.
  const breite = welle ? Math.max(1, striche - 1) : 100;
  svg.setAttribute('viewBox', `0 0 ${breite} 10`);
  svg.setAttribute('preserveAspectRatio', 'none');
  // Zierrat für eine Vorlesung: Was der Clip ist, sagt sein Name daneben.
  svg.setAttribute('aria-hidden', 'true');

  // Eine gespiegelte Fläche, keine Balkenreihe.
  //
  // Zu erkennen sein soll die Welle, und ein Raster erkennt man nicht als
  // Wellenform.
  if (welle && !detail) {
    const oben = [];
    const unten = [];
    for (let i = von; i < bis; i += 1) {
      const h = Math.max(0.5, (Number(welle[i]) / 9) * 10);
      const x = ((clip.warp === true && warpKontextVon(clip)) || modell.tempoKarte?.length > 1) && dauer > 0
        ? Math.max(0,Math.min(breite,warpTaktBeiQuelle(clip,i/welle.length*dauer,modell,clipDehnung(clip,modell))/clip.laengeTakte*breite))
        : i - von;
      oben.push(`${x},${(10 - h) / 2}`);
      unten.unshift(`${x},${(10 + h) / 2}`);
    }
    const flaeche = document.createElementNS(NS, 'polygon');
    flaeche.setAttribute('class', 'schnitt-wellenflaeche');
    flaeche.setAttribute('points', oben.concat(unten).join(' '));
    svg.append(flaeche);
  }

  // Die vier Formen der Blenden — je Seite eine Fläche und eine Linie.
  //
  // Sie werden immer angelegt, auch bei Blende 0: `blendenZeichnen` setzt dann ein
  // leeres `points` und sie verschwinden.
  for (const seite of ['ein', 'aus']) {
    const flaeche = document.createElementNS(NS, 'polygon');
    flaeche.setAttribute('class', `schnitt-blende-flaeche schnitt-blende-flaeche-${seite}`);
    const linie = document.createElementNS(NS, 'polyline');
    linie.setAttribute('class', `schnitt-blende-linie schnitt-blende-linie-${seite}`);
    svg.append(flaeche, linie);
  }

  // Die drei Formen der Überblendung — das gekreuzte Fadepaar.
  //
  // Ein Feld, das den Bereich markiert, und zwei Linien darin: die steigende dieses
  // Clips und die fallende seines Vorgängers.
  const feld = document.createElementNS(NS, 'polygon');
  feld.setAttribute('class', 'schnitt-ueberblend-feld');
  svg.append(feld);
  for (const teil of ['saum', 'linie']) {
    for (const richtung of ['auf', 'ab']) {
      const kurve = document.createElementNS(NS, 'polyline');
      kurve.setAttribute('class',
        `schnitt-ueberblend-${teil} schnitt-ueberblend-${richtung}`);
      svg.append(kurve);
    }
  }
  kachel.append(svg);
  if (imBild) zeigeClipLaden(kachel, clip, detail, welle);
}

/**
 * Die Punkte einer Blendenkurve im Koordinatenraum des Clip-SVG.
 *
 * Sie zeichnet, was der Bounce rechnet — dieselbe Formel, aus
 * `schnitt-modell.js` importiert und dort gegen dieselben Zahlen geprüft
 * wie ihr Rust-Zwilling. Eine eigene Näherung hier wäre eine Kurve, die
 * etwas anderes behauptet, als zu hören ist.
 *
 * @param {number} x0 Wo die Kurve beginnt (SVG-Einheiten).
 * @param {number} breite Wie weit sie läuft.
 * @param {string} art Eine aus `KURVEN`.
 * @param {boolean} steigend `true` für die Kante, die hereinkommt.
 * @returns {string} Ein `points`-Attribut, Punkte nach x aufsteigend.
 */
function kurvenPunkte(x0, breite, art, steigend) {
  // Zwölf Stützstellen: Ein Sinus ist auf 120 px mit zwölf Punkten nicht
  // von einer glatten Kurve zu unterscheiden, und mehr Knoten je Clip
  // kosten bei dreissig Clips messbar. Für `linear` genügen zwei — bei
  // einer Geraden sind die elf dazwischen exakt dieselbe Linie und nur
  // DOM-Gewicht.
  const n = art === 'linear' || !art ? 1 : 12;
  const p = [];
  for (let k = 0; k <= n; k += 1) {
    const u = k / n;
    const g = kurvenwert(art, steigend ? u : 1 - u);
    const x = Math.round((x0 + u * breite) * 100) / 100;
    p.push(`${x},${Math.round((10 - g * 10) * 100) / 100}`);
  }
  return p;
}

/**
 * Zeichnet die Hüllkurven eines Clips in sein SVG.
 *
 * Das Dreieck ist die weggenommene Fläche, die Linie ist die Hüllkurve.
 * Genau so steht es in jedem Schnittprogramm, und deshalb erkennt man es
 * ohne Beschriftung: Die Linie läuft von der unteren Ecke zur oberen Kante,
 * und was darüber liegt, ist gedämpft.
 *
 * @param {HTMLElement} kachel Der Clip.
 * @param {object} fades Was `wirksameFades()` geliefert hat.
 * @param {number} laenge Länge des Clips in Takten.
 */
function blendenZeichnen(kachel, fades, laenge) {
  const svg = kachel.querySelector('.schnitt-welle');
  if (!svg || !fades || !(laenge > 0)) return;
  const breite = svg.viewBox.baseVal.width || 100;
  // Auf zwei Stellen: Der Koordinatenraum ist höchstens 1024 breit, feiner
  // als ein Hundertstel davon zeichnet kein Schirm.
  const anteil = (takte) => Math.round((breite * Math.min(takte, laenge)) / laenge * 100) / 100;
  const setz = (klasse, punkte) => {
    // `querySelectorAll`: Die beiden Überblendkurven bestehen aus je zwei
    // Formen (Saum und Mitte), die dieselben Punkte tragen.
    for (const e of svg.querySelectorAll(`.${klasse}`)) e.setAttribute('points', punkte);
  };

  // Gefragt wird die Kante, nicht die Kurvenart: Auch eine freie Kante kann equal
  // power tragen.
  const kreuzt = fades.einKante === 'ueberlappt';
  const ein = kreuzt ? 0 : fades.einTakte;
  // Die rechte Kante bleibt leer, sobald sie überlappt ist: Dort zeichnet
  // der spätere Nachbar, und er liegt darüber.
  const aus = fades.ausKante === 'ueberlappt' ? 0 : fades.ausTakte;
  const xe = anteil(ein);
  const xa = anteil(aus);

  // Die freie Kante zeigt ihre Kurve. Die Fläche ist das, was die Kurve wegnimmt.
  const linieEin = kurvenPunkte(0, xe, fades.einArt, true);
  const linieAus = kurvenPunkte(breite - xa, xa, fades.ausArt, false);
  // Die obere Ecke, dann die Kurve rückwärts — mehr braucht es nicht. Der erste
  // Punkt der umgedrehten Kurve ist die zweite obere Ecke; ihn noch einmal
  // hinzuschreiben gäbe einen doppelten Knoten.
  setz('schnitt-blende-flaeche-ein',
    ein > 0 ? `0,0 ${[...linieEin].reverse().join(' ')}` : '');
  setz('schnitt-blende-linie-ein', ein > 0 ? linieEin.join(' ') : '');
  setz('schnitt-blende-flaeche-aus',
    aus > 0 ? `${breite},0 ${[...linieAus].reverse().join(' ')}` : '');
  setz('schnitt-blende-linie-aus', aus > 0 ? linieAus.join(' ') : '');

  // Das gekreuzte Fadepaar über die Überlappung — in der gewählten Form.
  const xu = kreuzt ? anteil(fades.einTakte) : 0;
  setz('schnitt-ueberblend-feld', xu > 0 ? `0,0 ${xu},0 ${xu},10 0,10` : '');
  setz('schnitt-ueberblend-auf', xu > 0 ? kurvenPunkte(0, xu, fades.einArt, true).join(' ') : '');
  setz('schnitt-ueberblend-ab', xu > 0 ? kurvenPunkte(0, xu, fades.einArt, false).join(' ') : '');

  // Die Schraffur ist ein `div` in Pixeln, kein SVG-Muster. Das SVG steht auf
  // `preserveAspectRatio: none`, und seine `viewBox` ist je Clip verschieden breit —
  // ein Muster darin würde je Clip anders verzerrt, aus 45-Grad-Strichen würden mal
  // fast waagerechte, mal fast senkrechte mit springendem Abstand.
  let schraffur = kachel.querySelector('.schnitt-ueberblend-schraffur');
  if (xu > 0) {
    if (!schraffur) {
      schraffur = document.createElement('div');
      schraffur.className = 'schnitt-ueberblend-schraffur';
      schraffur.setAttribute('aria-hidden', 'true');
      // Vor die Kurven, nicht darüber. Sie trägt das Wiedererkennen
      // („hier überlappt etwas"), den Kontrast tragen Saum und Linie.
      kachel.prepend(schraffur);
    }
    schraffur.style.width = `${(xu / breite) * 100}%`;
  } else {
    schraffur?.remove();
  }
}

/** Sagt, was auf der Fläche liegt. */
function zeichneStand() {
  const h = standHinweise(modell);
  if (h.rest.length) {
    // Nicht schweigen. Ein verworfenes Modell ohne Meldung sieht aus wie ein
    // vergessenes — dieselbe Regel wie bei `blattLesen`.
    standZeile.grund(`${h.rest.length} Beanstandung(en): ${h.rest[0]}`);
    console.warn('Schnittfläche:', h.rest.join(' | '));
    return;
  }
  const n = modell.clips.length;
  // Abschnitte zaehlen mit. Nach dem Gruppieren liegen die Clips innen; eine
  // Standzeile, die dann „0 Clips" sagt, waere wortgenau richtig und trotzdem
  // gelogen — auf der Flaeche liegt etwas.
  const g = Array.isArray(modell.gruppen) ? modell.gruppen.length : 0;
  const abschnitte = g === 0 ? '' : `, ${g} Abschnitt${g === 1 ? '' : 'e'}`;
  const d = Array.isArray(modell.durchgereicht) ? modell.durchgereicht.length : 0;
  const grund = n === 0 && g === 0 && d === 0
    ? '0 Clips'
    : `${n} Clip${n === 1 ? '' : 's'}${abschnitte}, ${taktText(dauerTakte(modell))} Takte`;
  // Was die Fläche an gültigen, aber ungewöhnlichen Daten bemerkt, steht dabei — in einer Form:
  // die Zahl, was es ist, und was damit geschieht.
  const saetze = [];
  if (d > 0) {
    saetze.push(`${d} Clip${d === 1 ? '' : 's'} nicht dargestellt — ${d === 1 ? 'er bleibt' : 'sie bleiben'}`
      + ' in der Datei');
  }
  // Was auch die Engine nicht annähme, steht im Rohstand: Die Zeile sagt es, und die Klappe
  // „Bericht“ im Band nennt jeden Clip mit seinem Grund.
  const r = Array.isArray(modell.reparatur) ? modell.reparatur.length : 0;
  if (r > 0) {
    saetze.push(`${r} Clip${r === 1 ? '' : 's'} nicht lesbar — ${r === 1 ? 'er bleibt' : 'sie bleiben'}`
      + ' als Rohstand in der Datei (Bericht)');
  }
  if (h.zuKurz > 0) {
    const k = h.zuKurz;
    saetze.push(`${k} Clip${k === 1 ? '' : 's'} kürzer als ${Math.round(h.mindestS * 1000)} ms`
      + (k === 1 ? ` (${msText(h.kuerzesteS)})` : '')
      + ' — nur löschbar, sonst unverändert');
  }
  if (h.knapp > 0) {
    const k = h.knapp;
    saetze.push(`${k} Überlappung${k === 1 ? '' : 'en'} unter einem Sechzehntel Takt`
      + (k === 1 ? ` (${taktText(h.knappTakte)} Takte)` : '')
      + ` — ${k === 1 ? 'bleibt' : 'bleiben'} unverändert`);
  }
  standZeile.grund(saetze.length ? `${grund} · ${saetze.join(' · ')}` : grund);
}

/** Eine Zeit in Sekunden als Millisekunden mit deutschem Komma und Einheit: „10,0 ms". */
function msText(s) {
  return `${(s * 1000).toFixed(1).replace('.', ',')} ms`;
}

// ── Der Reparaturbericht

/** So viele Einträge je Liste zeigt der Bericht; der Rest steht als Zahl da. */
const BERICHT_ZEILEN = 6;

/** Füllt eine Liste des Berichts: Name und Grund als Text, nie als HTML (die Namen stehen in der Datei). */
function fuelleBerichtListe(liste, eintraege) {
  liste.replaceChildren();
  for (const e of eintraege.slice(0, BERICHT_ZEILEN)) {
    const zeile = document.createElement('li');
    const name = document.createElement('span');
    name.className = 'schnitt-reparatur-name';
    name.textContent = e.name;
    name.title = e.name;
    const grund = document.createElement('span');
    grund.className = 'schnitt-reparatur-grund';
    grund.textContent = e.grund;
    zeile.append(name, grund);
    liste.append(zeile);
  }
  const rest = eintraege.length - BERICHT_ZEILEN;
  if (rest > 0) {
    const zeile = document.createElement('li');
    const mehr = document.createElement('span');
    mehr.className = 'schnitt-reparatur-grund';
    mehr.textContent = `… und ${rest} weitere`;
    zeile.append(mehr);
    liste.append(zeile);
  }
}

/**
 * Zeigt den Reparaturbericht — oder nichts. Zwei Arten von „nicht dargestellt“ stehen
 * darin: der Rohstand (auch die Engine nähme diese Clips nicht an; sie bleiben Wort für Wort in
 * der Datei und lassen sich verwerfen) und die durchgereichten Clips (die Engine nähme sie an,
 * die Fläche kann sie nur nicht zeigen; sie bleiben Clips des Dokuments, hier wird nichts
 * verworfen).
 */
function zeichneReparatur() {
  const klappe = el.reparatur;
  if (!klappe || !el.reparaturKopf || !el.reparaturListe) return;
  const b = reparaturBericht(modell);
  const n = b.rohstand.length;
  const d = b.durchgereicht.length;
  klappe.hidden = n + d === 0;
  if (n + d === 0) {
    klappe.open = false;
    return;
  }
  const clips = (zahl) => `${zahl} Clip${zahl === 1 ? '' : 's'}`;
  if (el.reparaturGriff) {
    el.reparaturGriff.textContent = `Bericht ${n + d}`;
    el.reparaturGriff.setAttribute('aria-label',
      `Reparaturbericht: ${n} nicht lesbar, ${d} nicht dargestellt`);
  }
  el.reparaturKopf.textContent = n === 0 ? ''
    : `${clips(n)} ${n === 1 ? 'lässt' : 'lassen'} sich nicht lesen. `
      + `${n === 1 ? 'Er steht' : 'Sie stehen'} Wort für Wort im Rohstand der Datei; ein Sichern löscht ${n === 1 ? 'ihn' : 'sie'} nicht.`;
  fuelleBerichtListe(el.reparaturListe, b.rohstand);
  if (el.reparaturKopfDurch && el.reparaturListeDurch) {
    el.reparaturKopfDurch.textContent = d === 0 ? ''
      : `${clips(d)} ${d === 1 ? 'liegt' : 'liegen'} so, dass die Fläche ${d === 1 ? 'ihn' : 'sie'} nicht zeigt. `
        + `${d === 1 ? 'Er bleibt' : 'Sie bleiben'} ${d === 1 ? 'ein Clip' : 'Clips'} der Datei.`;
    fuelleBerichtListe(el.reparaturListeDurch, b.durchgereicht);
  }
  if (el.reparaturKnopf) {
    el.reparaturKnopf.hidden = n === 0;
    el.reparaturKnopf.textContent = n === 1 ? 'Rohstand verwerfen' : `Rohstand verwerfen (${n})`;
  }
}

// Verwerfen ist eine ausdrückliche Tat: Die leere Liste geht an die Engine, und ein Strg+Z der
// Fläche holt den Rohstand mit dem Stand davor zurück.
el.reparaturKnopf?.addEventListener('click', () => {
  const n = Array.isArray(modell.reparatur) ? modell.reparatur.length : 0;
  const neu = reparaturVerwerfen(modell);
  if (!neu) return;
  aendere(neu);
  // Dieser Schritt gehört nur der Fläche: Die Engine kennt keinen Schritt „Rohstand verworfen“, ihr neuester bleibt der Zug davor. Weg A
  // (`naechsterSchritt`) darf ihn deshalb nicht für den obersten Schritt der Fläche halten.
  ohneEngineSchritt = letzterStand;
  standZeile.hinweis = `Rohstand verworfen — ${n} Clip${n === 1 ? '' : 's'} nicht mehr in der Datei `
    + `(Strg+Z holt ${n === 1 ? 'ihn' : 'sie'} zurück)`;
});

// ── Die Masterleiste ─────────────────────────────────────────────────
//
// Anders als der Spurkopf wird sie nicht neu gebaut. Sie steht als festes
// Gerüst in `schnitt.html`, es gibt genau eine, und ihre Hörer hängen deshalb
// einmal am Modulanfang statt bei jedem Zeichnen neu.

/** Schreibt die Zahl neben Master und sagt sie dem Regler an. */
function beschrifteMaster(db) {
  // `dbText` aus `pegel.js` — deutsches Komma, echtes Minuszeichen, und
  // am Skalenende „−∞ dB" statt einer Zahl, die nach einem Fehler
  // aussieht. Dieselbe Schreibweise wie am Spurkopf.
  const text = dbText(db);
  if (el.masterDb) el.masterDb.textContent = text;
  if (!el.masterFader) return;
  // Der Screenreader soll „−6,0 dB" sagen, nicht „minus sechs". Ohne
  // `aria-valuetext` liest er die nackte Zahl vor, und die Einheit ist bei
  // einem Regler von −60 bis +6 gerade die Auskunft, auf die es ankommt.
  el.masterFader.setAttribute('aria-valuetext', text);
}

/**
 * Setzt Masterleiste und SOLO-Löscher auf den Stand des Modells.
 *
 * Der Löscher erscheint nur, solange irgendwo ein Solo steht —
 * dieselbe Regel, nach der `.schnitt-danach` erst nach dem Rendern
 * auftaucht. Ein Knopf, der meistens nichts zu tun hat, lehrt einen, ihn
 * zu übersehen; dieser hier hat genau dann etwas zu tun, wenn man ihn
 * sucht.
 */
function zeichneMaster() {
  if (el.masterFader) el.masterFader.value = String(modell.masterDb);
  beschrifteMaster(modell.masterDb);
  if (el.soloAus) el.soloAus.hidden = !modell.spuren.some((s) => s.solo === true);
}

// `input` ohne Neuzeichnen, `change` zum Sichern — dieselbe Aufteilung wie beim Spurfader. Der Master
// hat zwar kein Bild auf der Fläche, das mitwandern müsste, aber `zeichne()` bei jedem Zwischenwert wäre
// bei sechzehn Spuren ein kompletter Neubau der Fläche je Pixel Zugweg.
const masterZug = () => spurLive('master', el.masterFader, () => ({ masterDb: modell.masterDb }));
el.masterFader?.addEventListener('input', () => {
  modell = masterSetzen(modell, Number(el.masterFader.value));
  beschrifteMaster(modell.masterDb);
  masterZug().wert(modell.masterDb);
});
el.masterFader?.addEventListener('change', () => masterZug().ende(modell.masterDb));

// Doppelklick zurück auf 0 dB.
el.masterFader?.addEventListener('dblclick', () => {
  aendere(masterSetzen(modell, 0));
});

el.soloAus?.addEventListener('click', () => aendere(soloAlleAus(modell), true));

window.addEventListener('hades-wellenpalette', () => zeichne());

function zeichne(spurenErhalten = null) {
  quellenSichtBinden('schnitt', modell.clips.map(c => c.pfad));
  // Die Sichtbindung gibt Quellen ohne Clip frei, ohne `beiQuellenwechsel` zu rufen.
  grafikLaeufeBereinigen();
  zeichneLineal();
  zeichneSpuren(spurenErhalten);
  uebersichtAnfordern();
  zeichneStand();
  zeichneReparatur();
  zeichneMaster();
  // Der Inspektor zeigt dieselben Zahlen: Name, Lage, Pegel, Blenden des gewählten Clips — oder das Projekt.
  zeigeInspektor();
  // Das Band haengt an denselben Zahlen wie alles andere hier: wieviele
  // Clips liegen, wo die Marke steht, was in der Ablage ist. Es aus
  // `zeichne()` und `zeigeAuswahl()` zu stellen sind zwei Stellen; eine
  // dritte je Handlung waeren zwanzig, die man vergessen kann.
  zeigeBand();
  // Aus demselben Grund wie das Band eine Zeile darueber: Die Nahansicht
  // haengt an denselben Zahlen wie alles andere hier.
  zeigeNahansicht();
  spektrumAuffrischen();
  vergleichAuffrischen();
  // Und die Stems-Klappe: Sie haengt an demselben einen Clip wie die Slice-Klappe
  // und muss ihren Knopf sperren, sobald keiner mehr gewaehlt ist.
  stemsAuffrischen();
  stimmeAuffrischen();
  // Und der Block „Quelle zuordnen“: Er ist nur da, solange ein gewählter Clip eine Quelle hat, die die Engine nicht
  // lesen kann.
  quelleAuffrischen();
  // Der Leerhinweis geht auch, wenn nur Abschnitte liegen.
  el.leer.hidden = modell.clips.length > 0
    || (Array.isArray(modell.gruppen) && modell.gruppen.length > 0);
  // Der Vergleich: Geschlossen ist er ganz weg, sein Schalter steht im Band. Offen steht er nur, wenn es etwas zu vergleichen gibt
  // — eine offene Klappe bleibt offen und kommt mit dem nächsten Clip so zurück.
  if (el.vergleich) el.vergleich.hidden = !el.leer.hidden;
}

// ── Die Kopfleiste ───────────────────────────────────────────────────

for (const knopf of document.querySelectorAll('[data-weite]')) {
  knopf.addEventListener('click', () => {
    const weite = Number(knopf.dataset.weite);
    if (!Number.isFinite(weite) || weite <= 0) return;
    zoomeAufWeite(weite);
    zeichneSpuren('zoom');
  });
}

// Das Zeitformat des Lineals: zwei Knöpfe, einer gedrückt — der gemerkte Stand zeigt sich schon beim Laden.
for (const knopf of document.querySelectorAll('[data-zeitformat]')) {
  knopf.setAttribute('aria-pressed', String(knopf.dataset.zeitformat === zeitformat));
  knopf.addEventListener('click', () => setzeZeitformat(knopf.dataset.zeitformat));
}

// Die Rasterstufe stellt allein die Magnetleiste.

/**
 * Das Projekttempo.
 *
 * `change` und nicht `input`. Wer „128" tippt, tippt unterwegs „1" und „12" —
 * auf `input` würde die Fläche zweimal auf ein Tempo umgerechnet, das niemand
 * gemeint hat, und `tempoSauber` klemmte die 1 auf das Minimum 20.
 */
function tempoUebernehmen() {
  if (!el.tempo) return;
  const sauber = tempoSauber(el.tempo.value);
  // Zurückschreiben, damit das Feld zeigt, was wirklich gilt: Wer 9000
  // tippt, soll 300 sehen und nicht seine eigene Zahl.
  el.tempo.value = String(sauber);
  if (sauber === modell.tempo) return;
  const neu = tempoSetzen(modell, sauber);
  try {
    for (const c of neu.clips) if (c.warp === true && warpKontextVon(c)) warpAbbildung(c,neu,clipDehnung(c,neu));
  } catch (e) {
    el.tempo.value = String(modell.tempo);
    standZeile.hinweis = 'Tempo nicht geändert: ' + e.message;
    return;
  }
  modell = neu;
  zeichne();
  schreibeSpeicher();
}

el.tempo?.addEventListener('change', tempoUebernehmen);

/**
 * Kein Zahlenfeld dieser Seite aendert sich unter dem Rad.
 *
 * Ein `input type=number` zaehlt beim Rollen hoch und runter, solange er den Fokus
 * hat - das ist Browservorgabe, kein Code dieser Seite. Auf einem Touchpad ist das
 * kein Radstoss, sondern ein Streifer: viele Ereignisse mit kleinen Deltas.
 */
for (const feld of document.querySelectorAll('.schnitt-seite input[type="number"]')) {
  feld.addEventListener('wheel', () => {
    if (document.activeElement === feld) feld.blur();
  }, { passive: true });
}

// ── Die Verbindung zur Engine ──────────────────────────────
//
// Sie steht hier und nicht in der Saeule: Ein zweiter Sender waere eine zweite
// Nummernfolge, und die Nummern sind die Klammer zwischen Frage und Antwort.
let sampleTransfer = null;
const dateivorschau=dateivorschauSteuerung({
  neueId:()=>naechsteId++,sende:b=>sendeAnEngine?.(b)??false,stopBefehl:dateivorschauStop,
  aktuellerProjektStand:()=>{const p=projektStand();return {projekt:p.name,nr:p.nr,revision:p.revision,sicht:()=>schreiben(modell)};},
  geaendert:b=>{zeigeVorhoerStand(b);pianoRollVorhoerStand(b);quelleVorhoerStand(b);const stand=dateivorschauStandText(b),satz=stand&&['spielt','fertig'].includes(b.phase)?'Vorschau '+stand:'';if(satz!==vorhoerStandSatz||(vorhoerStandWartet&&performance.now()>=standZeile.bis)){vorhoerStandSatz=satz;vorhoerStandWartet=performance.now()<standZeile.bis;if(!vorhoerStandWartet)zeichneStand();}},
});
let warpMarkerEditor = null;
let sendeAnEngine = null;
let naechsteId = 1;
/** Die Frage an die Bibliothek nach der Quelle eines Clips: eigene Nummer, damit die Antwort der Säule nichts nimmt. */
const quellinfo = baueQuellinfo({
  sende: (bauer) => {
    if (!sendeAnEngine) return null;
    const id = naechsteId++;
    sendeAnEngine(bauer(id));
    return id;
  },
  libList,
});
// Wer aus dem Hauptfenster zurückkommt, hat dort vielleicht neu analysiert oder Tempo und Tonart von Hand gesetzt: neu fragen.
window.addEventListener('focus', () => { quellinfo.veraltet(); zeigeInspektor(); });
document.addEventListener('visibilitychange', () => { if (!document.hidden) { quellinfo.veraltet(); zeigeInspektor(); } });

/**
 * Die Nummer des Renderauftrags, der gerade läuft — und wem er gehört. `null`, wenn keiner läuft.
 *
 * Die Nummern sind die Klammer zwischen Frage und Antwort, und es gibt mehr als einen Fragenden: den Export (die Karte), das
 * Einfrieren (`schnitt-automation.js`), den Abspielkopf (`kopf.wartetAuf`), die Bibliothek (`wartetAufScan`).
 *
 * @type {number|null}
 */
let rendernAuftrag = null;

/**
 * Wem gehört ein Export — der Stand dazu: der eigene Auftrag mit seiner Nummer bei der Engine und seiner Phase (gesendet, läuft,
 * Abbruch gesendet/angenommen, abgebrochen, zu spät, fertig, Fehler) und die fremden Aufträge aus `status.exporte[]`. `rendernAuftrag`
 * bleibt der Besitzer der Befehlsnummer. Die Karte zeichnet nur, was er sagt.
 */
const exportStand = neuerExportStand();

/**
 * Wie viele Takte ist dieser Track lang?
 *
 * Gerechnet wird mit dem Tempo der Fläche, nicht dem des Tracks.
 *
 * Die Frage „wie viele Takte füllt er“ ist eine Frage an das Raster, auf dem er
 * liegt.
 */
function laengeVon(eintrag, dehnung = 1, startTakt = 0) {
  const s = Number(eintrag?.dauerS);
  if (!Number.isFinite(s) || s <= 0) return LAENGE_VORGABE;
  // Mit Tempo-Angleich wird das Stueck laenger: `dauerS` Quellsekunden sind auf
  // der Flaeche `dauerS * dehnung` Sekunden.
  const takte = sekundenInTakte(s * dehnung, modell, startTakt);
  if (takte <= 0) return LAENGE_VORGABE;
  // Auf ein Sechzehntel gerundet — feiner speichert das Modell ohnehin
  // nicht (NACHKOMMA = 4), und länger als die Fläche wäre sinnlos.
  return Math.max(1 / RASTER_FEIN, Math.min(TAKTE_MAX, raste(takte, RASTER_FEIN)));
}

/** Fertige Datei aus dem Pult: denselben Clip-/Speicher-/Undo-Weg benutzen, vorhandene Fläche erhalten. */
async function aufnahmeImSchnitt(pfad, gueltig, id) {
  if (kopf.laeuft) throw Error('Schnitt zuerst anhalten; die Aufnahme danach erneut öffnen.');
  if (gesteLaeuftJetzt()) throw Error('Den laufenden Schnittzug erst abschließen; Aufnahme danach erneut öffnen.');
  const basis = modell;
  const antwort = await fetch('/aufnahmen?token='+encodeURIComponent(token()));
  if (!antwort.ok) throw Error('Aufnahmeordner nicht abrufbar.');
  const daten = await antwort.json();
  const eintrag = Array.isArray(daten?.aufnahmen) ? daten.aufnahmen.find(e=>e.pfad===pfad) : null;
  if (!eintrag || !Number.isFinite(eintrag.dauerS) || eintrag.dauerS<=0) throw Error('Diese Aufnahme ist nicht mehr mit fertiger Länge verfügbar.');
  if (!gueltig() || modell!==basis || gesteLaeuftJetzt() || kopf.laeuft) throw Error('Öffnen abgebrochen oder Fläche inzwischen geändert; erneut versuchen.');
  const vorhanden = modell.clips.find(c=>c.pfad===pfad);
  if (vorhanden) {
    waehleNur(vorhanden.id); zeigeAuswahl(); fokussiereGewaehlten(true);
    standZeile.hinweis = 'Aufnahme bereits auf der Fläche: '+(vorhanden.name||pfad);
    return;
  }
  // Eine freie Spur statt Projektwechsel: ungesicherte Clips, Rollen und Projektbindung bleiben erhalten.
  let neu = modell, spur = neu.spuren.findIndex((s,i)=>!spurEingefroren(neu,i)&&!neu.clips.some(c=>c.spur===i));
  if (spur<0) { spur=neu.spuren.length; neu=spurHinzu(neu); }
  if (!neu) throw Error('Keine freie Spur; zuerst Platz für die Aufnahme schaffen.');
  const laenge = sekundenInTakte(eintrag.dauerS,neu,0);
  if (!Number.isFinite(laenge) || laenge>TAKTE_MAX || laenge<laengeMinTakte(neu)) throw Error('Aufnahmelänge liegt außerhalb der Schnittgrenzen; Datei bleibt unverändert.');
  const clip = {id,pfad:eintrag.pfad,name:eintrag.name||pfad,spur,startTakt:0,
    laengeTakte:laenge,dauerS:eintrag.dauerS,warp:false};
  neu = clipSetzen(neu,clip);
  if (!neu) throw Error('Die Aufnahme passt nicht auf die Schnittfläche.');
  waehleNur(clip.id);
  aendere(neu);
  standZeile.hinweis = 'Aufnahme geöffnet: '+clip.name+' · '+eintrag.dauerS.toLocaleString('de-DE',{maximumFractionDigits:1})+' s · Strg + Z nimmt das Ablegen zurück';
}
ruesteAufnahmeEmpfang({importiere:aufnahmeImSchnitt});

// ── Ziehen: von der Bibliothek auf eine Spur ─────────────────────────

/**
 * Welche Spur und welcher Takt liegen unter diesem Punkt?
 *
 * Gefragt wird das DOM, nicht gerechnet. Die Fläche rollt waagerecht,
 * die Taktweite ist einstellbar, und der Spurkopf klebt links — drei
 * Zahlen, die eine eigene Rechnung mitführen müsste und die alle drei
 * schon im Rechteck der Bahn stehen.
 */
function zielUnter(x, y) {
  const unten = document.elementFromPoint(x, y);
  const bahn = unten?.closest?.('.schnitt-spur-bahn');
  if (!bahn) return null;
  const zeile = bahn.closest('.schnitt-spur');
  const spur = Number(zeile?.dataset.spur);
  if (!Number.isFinite(spur)) return null;
  const r = bahn.getBoundingClientRect();
  const proTakt = r.width / takte();
  if (proTakt <= 0) return null;
  return { spur, takt: Math.max(0, (x - r.left) / proTakt), zeile };
}

function markiereZiel(zeile) {
  for (const z of el.spuren.querySelectorAll('.schnitt-spur')) {
    z.dataset.ziel = String(z === zeile);
  }
}

/**
 * Der Clip, der aus diesem Titel an dieser Stelle würde — die eine Rechnung für Landebild und Ablage.
 *
 * Das Gitter des Tracks reist mit. Es kommt aus der Bibliotheksantwort und wandert in den Clip, statt später
 * von dort erfragt zu werden: Eine gesicherte Fläche muss ohne Bibliotheksantwort zeichnen können — dieselbe
 * Überlegung wie bei `dauerS`.
 *
 * @param {object} eintrag Die Zeile der Bibliotheksantwort.
 * @param {{spur: number, takt: number}} ziel Aus `zielUnter`.
 * @param {boolean} frei Alt gehalten.
 */
function bibWurf(eintrag, ziel, frei) {
  const gitterFelder = {
    ankerS: Number(eintrag.ankerS),
    intervallS: Number(eintrag.intervallS),
    schlaegeJeTakt: Number(eintrag.schlaegeJeTakt),
  };
  const start = frei
    ? Math.max(0, raste(ziel.takt, 0))
    : rasteMitAnker(
      ziel.takt,
      { ...gitterFelder, quelleStartS: 0 },
      schnappstellen(modell, magnete),
    );
  // Die Dehnung, die dieser Clip bekäme — der frisch abgelegte Clip startet mit der Vorgabe aus `clipSetzen`, also an.
  const dehnung = clipDehnung({ ...gitterFelder, warp: true }, modell);
  return {
    id: `c${Date.now().toString(36)}${Math.round(start * 100)}`,
    pfad: eintrag.pfad,
    name: eintrag.titel || eintrag.name || eintrag.pfad,
    spur: ziel.spur,
    startTakt: start,
    laengeTakte: laengeVon(eintrag, dehnung, start),
    // Für die Welle: ohne die Gesamtdauer lässt sich der Ausschnitt nicht bestimmen (siehe `zeichneClipBild`).
    dauerS: Number(eintrag.dauerS) || 0,
    ...gitterFelder,
  };
}

/** Das Landebild eines Zugs aus der Bibliothek: ein Kasten in der Zielbahn, so lang wie der Clip, der entstünde. */
el.wurf = document.createElement('div');
el.wurf.className = 'schnitt-wurf';
el.wurf.setAttribute('aria-hidden', 'true');
el.wurfStelle = document.createElement('b');
el.wurfStelle.className = 'schnitt-landung';
el.wurfName = document.createElement('span');
el.wurfName.className = 'schnitt-wurf-name';
el.wurf.append(el.wurfStelle, el.wurfName);

/**
 * Zeigt das Landebild — oder nimmt es weg, wenn der Zeiger über keiner Bahn steht.
 *
 * Gezeigt wird, wo der Clip landet, nicht wo der Zeiger steht: Der Entwurf geht durch dasselbe `clipSetzen` wie
 * die Ablage. Rückt die Kollisionsregel ihn an eine Kante, steht das Landebild schon dort; lehnt das Modell ab
 * (eingefrorene Spur, kein Platz), sagt es der Kasten mit `data-frei="false"`, bevor losgelassen wird.
 *
 * @returns {boolean} Ob ein Landebild steht.
 */
function zeigeWurf(ziel, eintrag, frei) {
  const bahn = ziel?.zeile?.querySelector('.schnitt-spur-bahn');
  if (!bahn) {
    el.wurf.remove();
    return false;
  }
  const entwurf = bibWurf(eintrag, ziel, frei);
  const versuch = eingefrorenSatz(modell, ziel.spur) ? null : clipSetzen(modell, entwurf);
  const liegt = versuch?.clips.find((c) => c.id === entwurf.id) ?? entwurf;
  el.wurf.style.left = `calc(${liegt.startTakt} * var(--takt))`;
  el.wurf.style.width = `calc(${liegt.laengeTakte} * var(--takt))`;
  el.wurf.dataset.frei = String(!!versuch);
  el.wurfStelle.textContent = stelleKurz(liegt.startTakt, SCHLAEGE_JE_TAKT);
  el.wurfName.textContent = entwurf.name;
  if (el.wurf.parentElement !== bahn) bahn.append(el.wurf);
  return true;
}

/**
 * Macht eine Bibliothekszeile ziehbar.
 *
 * `ziehe()` aus `ziehen.js` unverändert — derselbe Griff wie überall, und
 * damit auch dieselbe Tastaturbedienung und dasselbe Esc.
 *
 * Alt hebt das Rasten auf, und zwar über `aktuellesRaster()`: Die Kopfleiste
 * stellt die Stufe, Alt schaltet sie für diesen einen Zug ab.
 */
function machZiehbar(zeile, eintrag) {
  let geist = null;
  // Alt kommt aus dem Zeigerereignis, nicht aus `keydown`.
  //
  // `ziehe()` reicht das Ereignis genau dafuer durch.
  let altImZug = false;

  ziehe(zeile, {
    aktiv: () => true,
    // Erst wenn der Zeiger die Fläche erreicht hat, rollt sie am Rand mit —
    // so kommt ein Titel in einem Zug auch an eine Stelle, die nicht im Bild ist.
    rollen: flaecheRollen({ erstInDerFlaeche: true }),
    lies: () => ({ x: 0, y: 0 }),
    bewege: (p, dx, dy, e) => {
      // Nicht `if (e)`. `ziehe()` reicht auch Tastaturereignisse durch, und ein
      // KeyboardEvent hat kein `clientX`.
      if (e && typeof e.altKey === 'boolean') altImZug = e.altKey;
      if (e && Number.isFinite(e.clientX)) {
        // Der Geist hängt am Zeiger. `fixed`, damit ihn kein
        // Rollcontainer abschneidet.
        if (!geist) {
          geist = document.createElement('div');
          geist.className = 'schnitt-geist';
          geist.hadesName = true; geist.textContent = eintrag.titel || eintrag.name || eintrag.pfad;
          document.body.append(geist);
        }
        geist.style.left = `${e.clientX + 12}px`;
        geist.style.top = `${e.clientY + 12}px`;
        return { x: e.clientX, y: e.clientY, zeiger: true };
      }
      return { x: p.x + dx, y: p.y + dy };
    },
    vorschau: (p, laeuft) => {
      // Der Geist und die Zielmarke gehoeren dem Zug: Endet er ohne `ablegen`, ist
      // `vorschau(…, false)` der einzige Ausgang.
      if (laeuft) {
        // Im Zug steht der Clip schon dort, wo er landet: Zielspur und Landebild aus der Lage des Zeigers. Über
        // der Fläche trägt das Landebild den Namen — der Geist am Zeiger verdeckte dort nur die Stelle, um die es
        // geht, und kommt zurück, sobald der Zeiger die Bahnen verlässt.
        if (!p.zeiger) return;
        const ziel = zielUnter(p.x, p.y);
        markiereZiel(ziel?.zeile ?? null);
        // Für den Neubau der Spuren mitten im Zug (`zeichneSpuren` stellt das Landebild daraus wieder her).
        el.wurfZug = { x: p.x, y: p.y, eintrag, frei: altImZug };
        const steht = zeigeWurf(ziel, eintrag, altImZug);
        if (geist) geist.style.display = steht ? 'none' : '';
        return;
      }
      if (geist) { geist.remove(); geist = null; }
      markiereZiel(null);
      el.wurfZug = null;
      el.wurf.remove();
    },
    ablegen: (p) => {
      if (geist) { geist.remove(); geist = null; }
      markiereZiel(null);
      el.wurfZug = null;
      el.wurf.remove();
      const ziel = zielUnter(p.x, p.y);
      if (!ziel) return;
      // Auf eine eingefrorene Spur kommt nichts: Bearbeiten heisst Auftauen — und es wird gesagt.
      const gesperrteSpur = eingefrorenSatz(modell, ziel.spur);
      if (gesperrteSpur) {
        standZeile.hinweis = gesperrteSpur;
        return;
      }

      // Dieselbe Rechnung wie das Landebild (`bibWurf`).
      const neuerClip = bibWurf(eintrag, ziel, altImZug);
      const versuch = clipSetzen(modell, neuerClip);
      if (!versuch) {
        // Nicht schweigen. Ein abgelehnter Zug ohne Meldung sieht aus wie ein Zug, der
        // nicht angekommen ist.
        standZeile.hinweis = kollisionsKlage(modell, neuerClip)
          ?? 'Dort liegt schon etwas — auf dieser Spur ist kein Platz';
        return;
      }
      modell = versuch;
      zeichne();
      schreibeSpeicher();
      sageRueckung(versuch);
    },
    schritt: 16,
    fein: 4,
  });
}

// ── Einen liegenden Clip verschieben und kürzen ───────────────

/** Wie breit ein Takt gerade gezeichnet wird, in Pixeln. */
function taktBreite() {
  const seite = document.querySelector('.schnitt-seite') || document.documentElement;
  const px = parseFloat(getComputedStyle(seite).getPropertyValue('--takt'));
  return Number.isFinite(px) && px > 0 ? px : 120;
}

/**
 * Schreibt den Titel einer Kachel — Name, Lage, Länge und Pegel.
 *
 * An einer Stelle, weil sie sich beim Ziehen der Pegellinie ändert.
 * Stünde der Text zweimal im Programm, liefe die eine Fassung der anderen
 * nach dem ersten Zug davon.
 */
function beschrifteKachel(kachel, clip) {
  // Und die Eins steht dabei, wenn sie nicht auf der Kante liegt.
  //
  // Bei eingeschaltetem Anker rastet die erste Eins des Clips auf das Gitter, nicht
  // seine linke Kante.
  const versatz = clip.ankerAn !== false ? ankerVersatzTakte(clip, modell.tempo) : null;
  const eins = versatz ? `, Eins auf Takt ${taktText(clip.startTakt + versatz + 1)}` : '';
  kachel.setAttribute('aria-label', `${clipAnzeigeName(clip)} — Takt ${taktText(clip.startTakt + 1)}${eins}, `
    + `${taktText(clip.laengeTakte)} Takte, ${clipPegelText(clip)}${clip.stumm ? ', stumm' : ''}`);
  // Die Marke für alles, was einen Pegel über der Skala anders zeigen will (Stilregel,
  // Probe); sie steht am Element, damit sie den Weg des Zuges mitgeht.
  if (clipUeberSkala(clip)) kachel.dataset.ueberSkala = 'true';
  else delete kachel.dataset.ueberSkala;
}

/**
 * Wie ein Clippegel dasteht: die Zahl — und über der Skala des Reglers der Hinweis dazu.
 *
 * Es ist der gespielte Pegel (`clipDbGespielt`), nicht die Reglerstellung: Ein Clip,
 * den die Pegel-Klappe auf +12 dB gelegt hat, steht mit dem Regler am Anschlag (+6) und
 * wird mit +12 gespielt. Die Zahl sagt das, die Stellung der Linie sagt nur „ganz oben".
 */
function clipPegelText(clip) {
  const db = clipDbGespielt(clip);
  if (db <= DB_MAX) return dbText(db);
  return `+${dbText(db)} — über der Skala (Regler bis ${dbText(DB_MAX)})`;
}

/**
 * Klemmt einen Dezibelwert auf die Skala und die Auflösung des Modells.
 *
 * Eine Zeile Doppelung, und sie ist begründet: `clipPegel` klemmt beim Ablegen
 * genauso, aber die Vorschau während des Zuges läuft nicht durch das Modell — sie
 * zeichnet sechzig Mal in der Sekunde und darf dafür kein neues Modell bauen.
 */
function pegelSauber(db) {
  return Math.round(Math.min(DB_MAX, Math.max(DB_MIN, db)) * 10) / 10;
}

/**
 * Setzt Stellung und Ansage der Pegellinie.
 *
 * `dbZuAnteil` kommt aus `pegel.js` — dieselbe Skala, auf der der
 * Spurfader und der Master stehen. `bottom` und nicht `top`: Mehr Pegel
 * ist weiter oben, und das soll auch in der Rechnung so stehen.
 */
function setzePegelWert(linie, db, text = dbText(db)) {
  // Minus ein Pixel, damit die 2 px dicke Linie MIT ihrer Mitte auf dem
  // Wert sitzt und nicht mit ihrer Unterkante.
  linie.style.bottom = `calc(${(dbZuAnteil(db) * 100).toFixed(3)}% - 1px)`;
  // `db` ist die Reglerstellung, `text` die Wahrheit: Über der Skala (+6) steht
  // die Linie am Anschlag, `aria-valuenow` bleibt in den Grenzen von `aria-valuemax`
  // — und der Text sagt, was wirklich gespielt wird.
  linie.setAttribute('aria-valuenow', String(db));
  linie.setAttribute('aria-valuetext', text);
}

/**
 * Macht die Pegellinie zum Griff — aber nur am gewählten Clip.
 *
 * Warum die Auswahl das Tor ist. Die Linie liegt quer über der ganzen Kachel;
 * wäre sie immer anfassbar, finge sie jeden Verschiebe-Zug ab, der eigentlich den
 * Clip meint — und zwar genau in der Mitte, wo man ihn packt.
 */
function machPegelZiehbar(linie, kachel, clip) {
  // Der Wert, der gerade gezeigt wird. Eigene Zeile, weil das Modell
  // nach jedem Zug ein neues Objekt ist und `clip` das alte bleibt.
  let db = clip.db;

  const zeigePegel = () => {
    const jetzt = { ...(modell.clips.find((k) => k.id === clip.id) ?? clip), db };
    setzePegelWert(linie, db, clipPegelText(jetzt));
    beschrifteKachel(kachel, jetzt);
    // Die Übersteuerungsmarke folgt der Linie, ohne die Kachel neu zu bauen.
    zeichnePegelmarke(kachel, jetzt);
  };
  zeigePegel();

  // Doppelklick zurück auf 0,0 dB — der Hausgriff, den Pitch, Filter,
  // jedes EQ-Band, der Spurfader und der Panoramaknopf schon tragen.
  linie.addEventListener('dblclick', () => {
    if (kachel.dataset.gewaehlt !== 'true') return;
    const versuch = clipPegel(modell, clip.id, 0);
    if (!versuch) return;
    modell = versuch;
    db = 0;
    zeigePegel();
    schreibeSpeicher();
    // Der Inspektor zeigt denselben Pegel als Regler und Zahl — und folgt der Linie.
    zeigeInspektor();
  });

  ziehe(linie, {
    aktiv: () => kachel.dataset.gewaehlt === 'true',
    // Pixel je Zehntel Dezibel. Als Funktion, weil die Spurhöhe sich
    // ändern kann — `ziehe()` fragt sie einmal je Zug.
    einheit: () => {
      const h = kachel.getBoundingClientRect().height;
      return h > 0 ? h / ((DB_MAX - DB_MIN) * 10) : 1;
    },
    schritt: 10,
    fein: 1,
    lies: () => ({ id: clip.id, db }),
    // `-dy`, weil der Bildschirm nach unten zählt und der Pegel nach oben.
    bewege: (p, dx, dy) => ({ ...p, db: pegelSauber(p.db - dy / 10) }),
    vorschau: (p) => {
      db = p.db;
      zeigePegel();
    },
    ablegen: (p, info) => {
      // Ein blosses Anfassen der Linie aendert keinen Pegel und speichert nichts —
      // `p.db` ist beim Klick noch der Wert vom Zugbeginn.
      if (info && info.bewegt === false) return;
      // Der Anschlag bleibt der Anschlag. Liegt der gespielte Pegel über der Skala (+12 dB
      // bei einer Linie, die oben steht), setzt erst eine Bewegung in die Skala einen Wert.
      const bisher = modell.clips.find((k) => k.id === p.id);
      if (bisher && clipUeberSkala(bisher) && p.db === bisher.db) return;
      const versuch = clipPegel(modell, p.id, p.db);
      if (!versuch) return;
      modell = versuch;
      // Zurückgelesen, nicht angenommen. `clipPegel` klemmt und rundet.
      db = versuch.clips.find((k) => k.id === p.id)?.db ?? db;
      // Kein `zeichne()`. Es baut jede Kachel neu, und der Griff unter dem Zeiger —
      // oder unter dem Tastaturfokus — verschwände mitten in der Arbeit.
      zeigePegel();
      schreibeSpeicher();
      // Der Inspektor zeigt denselben Pegel als Regler und Zahl — und folgt der Linie.
      zeigeInspektor();
    },
  });
}

/** Wie ein Taktwert dasteht — deutsches Komma, ohne Nullen am Ende. */
function taktText(t) {
  return String(Math.round(t * 10000) / 10000).replace('.', ',');
}

/**
 * Hängt die beiden Blendengriffe in die oberen Innenecken eines Clips.
 *
 * ## Oben Ecke ist Blende, Kante darunter ist Länge
 *
 * Das ist die Aufteilung, die man aus verbreiteten Schnittprogrammen blind trifft,
 * und sie ist der Grund, warum `.schnitt-clip-kante` erst bei `top: 12px` beginnt:
 * Die obersten zwölf Pixel der rechten Kante gehören der Ausblende, alles darunter
 * der Länge. Zwei Griffe übereinander mit derselben Bedeutung wären einer zu viel
 * — zwei mit verschiedener sind das Werkzeug.
 */
function ruesteBlenden(kachel, clip) {
  // Der gezeigte Stand. Eigene Zeile, weil das Modell nach jedem Zug ein
  // neues Objekt ist und `clip` das alte bleibt — dieselbe Vorsicht wie
  // bei der Pegellinie.
  const stand = {
    ein: Number(clip.einblendTakte) || 0,
    aus: Number(clip.ausblendTakte) || 0,
  };
  const griffe = {};

  /**
   * Was an dieser Kante wirklich gilt — aus dem Modell, nicht aus `clip`.
   *
   * Die eine Wahrheit, und sie liegt im Modell (`wirksameFades`).
   * Hier stünde sonst eine zweite Ableitung derselben Regel, und sie
   * liefe beim nächsten Zug gegen die des Bounce.
   */
  const wirksam = () => wirksameFades(modell, clip.id) || {
    einTakte: stand.ein, einArt: 'linear', einKante: 'frei',
    ausTakte: stand.aus, ausArt: 'linear', ausKante: 'frei',
  };

  const zeige = () => {
    const f = wirksam();
    // Der gezogene Stand schlägt beim Zeichnen den gespeicherten — sonst
    // ruckelte die Vorschau auf den alten Wert zurück. An einer
    // überlappten Kante gibt es keinen Zug, also auch nichts zu ersetzen.
    if (f.einKante === 'frei') f.einTakte = stand.ein;
    if (f.ausKante === 'frei') f.ausTakte = stand.aus;
    blendenZeichnen(kachel, f, clip.laengeTakte);
    for (const seite of ['ein', 'aus']) {
      const g = griffe[seite];
      if (!g) continue;
      const wort = seite === 'ein' ? 'Einblende' : 'Ausblende';
      // Takte, Schläge und Millisekunden aus einer Zahl. Gerechnet im Modell
      // (`blendeAnzeige`), nicht hier: Eine zweite Umrechnung von Takten in Zeit liefe
      // beim nächsten Tempowechsel gegen die des Bounce.
      const text = blendeAnzeige(stand[seite], modell, seite === 'ein' ? clip.startTakt : clip.startTakt + clip.laengeTakte - stand[seite]);
      g.setAttribute('aria-valuenow', String(stand[seite]));
      g.setAttribute('aria-valuetext', text);
      // Ein Griff, der etwas bewirkt hat, sieht anders aus als einer, der
      // noch bei 0 steht. Sonst muss man erst ziehen, um zu wissen, ob
      // schon jemand gezogen hat.
      g.dataset.gesetzt = String(stand[seite] > 0);
    }
  };

  for (const seite of ['ein', 'aus']) {
    // An einer überlappten Kante gibt es gar keinen Griff.
    //
    // Nicht einen gesperrten, nicht einen unsichtbaren — keinen.
    if (wirksam()[`${seite}Kante`] === 'ueberlappt') continue;

    const griff = document.createElement('div');
    griff.className = `schnitt-blende-griff schnitt-blende-griff-${seite}`;
    griff.dataset.rolle = `blende-${seite}`;
    // `role=slider`: Er ist einer — ein Wert zwischen zwei Grenzen, den man
    // zieht. Ohne die Rolle wäre der Griff für einen Screenreader ein
    // leeres `div`.
    griff.setAttribute('role', 'slider');
    griff.setAttribute('aria-label',
      `${seite === 'ein' ? 'Einblende' : 'Ausblende'} von ${clipAnzeigeName(clip)}`);
    griff.setAttribute('aria-valuemin', '0');
    griff.setAttribute('aria-valuemax', String(clip.laengeTakte));
    // Immer erreichbar, nicht erst nach dem Wählen. Die Pegellinie hat ihren
    // Tabulatorstop nur am gewählten Clip, weil sie quer über der ganzen Kachel liegt
    // und sonst jeden Verschiebe-Zug abfinge.
    griff.tabIndex = 0;
    griffe[seite] = griff;
    kachel.append(griff);

    // Doppelklick zurück auf 0 — der Hausgriff, den Pitch, Filter, jedes
    // EQ-Band, der Spurfader und die Pegellinie schon tragen.
    griff.addEventListener('dblclick', () => {
      stand[seite] = 0;
      ablegenBlende();
    });

    ziehe(griff, {
      // Pixel je Sechzehntel Takt. Als Funktion, weil die Taktweite sich
      // zwischen zwei Zügen ändern kann.
      einheit: () => Math.max(1, taktBreite() / RASTER_FEIN),
      schritt: 1,
      fein: 1,
      lies: () => ({ wert: stand[seite] }),
      // Nur `dx`. Eine Blende ist eine Strecke auf der Zeitachse; oben und unten
      // bedeuten hier nichts.
      bewege: (p, dx) => {
        const richtung = seite === 'ein' ? dx : -dx;
        const andere = seite === 'ein' ? stand.aus : stand.ein;
        const roh = raste(p.wert + richtung / RASTER_FEIN, RASTER_FEIN);
        return { wert: Math.max(0, Math.min(clip.laengeTakte - andere, roh)) };
      },
      vorschau: (p, laeuft) => {
        stand[seite] = p.wert;
        zeige();
        // Die Zahl steht nur, solange gezogen wird.
        if (laeuft) zeigeZug(seite);
        else zugWeg();
      },
      ablegen: (p, info) => {
        zugWeg();
        // Ein blosses Anfassen aendert keine Blende und speichert nichts: `stand` ist beim
        // Klick noch der Wert vom Zugbeginn, und `ablegenBlende` schriebe ihn als
        // „Aenderung" zurueck.
        if (info && info.bewegt === false) return;
        stand[seite] = p.wert;
        ablegenBlende();
      },
    });
  }

  /**
   * Die Zahl während des Zugs, als eigenes Element über dem Griff.
   *
   * Kein `title`. Ein Tooltip erscheint erst, wenn der Zeiger eine Weile ruht —
   * und beim Ziehen ruht er nie.
   */
  function zeigeZug(seite) {
    let z = kachel.querySelector('.schnitt-blende-zug');
    if (!z) {
      z = document.createElement('div');
      z.className = 'schnitt-blende-zug';
      // Die Zeichenschleife und der Screenreader sollen ihn nicht lesen —
      // die Zahl steht schon im `aria-valuetext` des Griffs, und zweimal
      // dieselbe Ansage wäre eine zu viel.
      z.setAttribute('aria-hidden', 'true');
      kachel.append(z);
    }
    z.textContent = blendeAnzeige(stand[seite], modell, seite === 'ein' ? clip.startTakt : clip.startTakt + clip.laengeTakte - stand[seite]);
    z.dataset.seite = seite;
  }

  /** Nimmt die Zugzahl wieder weg. */
  function zugWeg() {
    kachel.querySelector('.schnitt-blende-zug')?.remove();
  }

  /** Übernimmt den Stand ins Modell und liest zurück, was wirklich gilt. */
  function ablegenBlende() {
    const versuch = clipBlende(modell, clip.id, stand.ein, stand.aus);
    if (!versuch) {
      // `clipBlende` lehnt ab, statt zu klemmen — das ist Absicht (siehe dort).
      zeige();
      return;
    }
    modell = versuch;
    const frisch = modell.clips.find((k) => k.id === clip.id);
    if (frisch) {
      // Zurückgelesen, nicht angenommen — wie bei der Pegellinie.
      stand.ein = frisch.einblendTakte;
      stand.aus = frisch.ausblendTakte;
    }
    // Kein `zeichne()`. Es baut jede Kachel neu, und der Griff unter
    // dem Zeiger — oder unter dem Tastaturfokus — verschwände mitten in
    // der Arbeit.
    zeige();
    zeigeBlendenFelder();
    schreibeSpeicher();
  }

  zeige();
}

/**
 * Verschiebt einen liegenden Clip.
 *
 * Gerechnet wird aus dem Versatz, nicht aus der Zeigerposition — und
 * das ist die eine Entscheidung, die diese Funktion trägt.
 *
 * Beim Ziehen aus der Bibliothek ist der Zeiger der Einfügepunkt; dort ist
 * `zielUnter()` richtig.
 */
function machClipZiehbar(kachel, clip) {
  ziehe(kachel, {
    // Die Kante und die Pegellinie haben ihren eigenen Zug.
    //
    // Ohne die Pegellinie hier wäre ihr Zug tot, und zwar unsichtbar.
    nicht: '.schnitt-clip-kante, .schnitt-clip-kante-links, .schnitt-clip-slip, .schnitt-clip-pegel, .schnitt-blende-griff, .schnitt-clip-anker',
    einheit: 1,
    // Unter vier Pixeln Weg ist es ein Klick, kein Zug — die Zahl, die dieselbe
    // Fläche schon beim Auswahlrahmen und beim aufgeschobenen Zusammenfall der Auswahl
    // benutzt (`RAHMEN_SCHWELLE`).
    schwelle: RAHMEN_SCHWELLE,
    // Am Rand rollt die Fläche mit: Ein Clip lässt sich in einem Zug über das Fenster
    // hinaus tragen, und `dx` zählt den Rollweg mit.
    rollen: flaecheRollen(),
    lies: () => {
      const c = modell.clips.find((k) => k.id === clip.id);
      if (!c) return null;
      return {
        id: c.id,
        startTakt: c.startTakt,
        spur: c.spur,
        slip: false,
        slipS: 0,
        // Die Zielmenge wird beim ersten Schritt festgehalten: Nicht beim Druck — da
        // laeuft der Hoerer dieser Kachel vor dem der Flaeche, und die Auswahl, die der
        // Druck setzt, steht noch nicht. `bewege` fuellt das Feld einmal; der Zustand vom
        // Zugbeginn gehoert diesem einen Zug.
        ziele: null,
      };
    },
    // Mit dem Werkzeug „Schieben“ ist der Zug ein Slip: Der Inhalt wandert unter dem Fenster, die
    // Kanten bleiben stehen. Beim Ziehen nach rechts wandert das Band nach rechts, man sieht also
    // früheres Material — daher das Minuszeichen, und daher heisst es in jedem Schnittprogramm „slip"
    // und nicht „scroll".
    bewege: (p, dx, dy, e) => {
      if (!p.ziele) {
        p.ziele = gruppeFesthalten(p.id);
        p.bahnTop = bahnTops();
      }
      const alt = e && typeof e.altKey === 'boolean' ? e.altKey : false;
      if (werkzeug === 'schieben') {
        // Ein Flaechentakt sind `takteInSekunden(1)` Sekunden, aber nur `/ dehnung`
        // QUELLsekunden - und der Slip wandert in der Quelle.
        const quellziel = warpQuelleBei(clip,-dx/taktBreite(),modell,clipDehnung(clip,modell));
        return { ...p, slip: true, slipS: quellziel - clip.quelleStartS };
      }
      return {
        ...p,
        slip: false,
        // Alt heisst frei: Dieser eine Zug rastet nicht — `rasteWie` und `gruppenDelta` lesen das
        // Feld.
        frei: alt,
        // Strg heisst Kopie: Beim Ablegen bleiben die Originale liegen, und an der Ziellage entstehen Kopien.
        // Strg und nicht Umschalt: Umschalt+Klick spannt auf dieser Flaeche die Bereichsauswahl, und Strg
        // beim Ziehen ist unter Windows das Kopieren.
        kopie: !!(e && e.ctrlKey === true),
        // Ohne `Math.max(0, …)` hier: Die Gruppe wird als ganze begrenzt
        // (`gruppeBegrenzen`), nicht der angefasste Clip fuer sich. Die
        // Klemmung am Anker ist nie die strengere — der frueheste Clip der
        // Gruppe steht nie spaeter als er.
        startTakt: p.startTakt + dx / taktBreite(),
        // Die Zielspur kommt aus der Höhe des Zeigers, nicht aus einem Treffertest.
        spur: (e && Number.isFinite(e.clientY) ? spurUnterY(e.clientY) : null) ?? p.spur,
      };
    },
    vorschau: (p, laeuft, info) => {
      // Ein Abbruch stellt den Ausgangszustand her — nicht den gerasteten. `p` ist
      // hier der Zustand vom Zugbeginn, und seine Lage ist die freie Zahl aus dem
      // Modell.
      if (info?.abgebrochen) {
        if (p.ziele) gruppeZurueck(p.ziele);
        kachel.style.left = `calc(${p.startTakt} * var(--takt))`;
        delete kachel.dataset.zieht;
        markiereZielSpuren(null);
        spaeterNur = null;
        return;
      }
      // Nur die Kacheln bewegen, nicht die Fläche neu bauen: Ein Neubau je
      // Zeigerbewegung würde den Griff unter der Maus wegziehen.
      if (p.slip) {
        // Die Kachel rührt sich nicht — das ist der ganze Punkt. Was sich ändert, ist
        // das Innere, und das neu zu zeichnen hiesse, das Wellenbild sechzig Mal je
        // Sekunde zu holen.
        kachel.dataset.zieht = laeuft ? 'slip' : 'false';
        if (laeuft) {
          const weitere = p.ziele ? p.ziele.length - 1 : 0;
          standZeile.hinweis = `Inhalt ${p.slipS >= 0 ? '+' : '−'}`
            + `${Math.abs(p.slipS).toFixed(2)} s — die Kanten bleiben`
            + (weitere > 0 ? `; nur dieser Clip, ${weitere} weitere bleiben stehen` : '');
        }
        return;
      }
      zeigeGruppe(p, laeuft);
    },
    ablegen: (p, info) => {
      delete kachel.dataset.zieht;
      if (p.ziele) {
        gruppeZurueck(p.ziele, false);
        markiereZielSpuren(null);
      }
      // Wer nur anfasst, aendert nichts. Die Auswahl hat schon der `pointerdown` der
      // Flaeche besorgt.
      if (info && info.bewegt === false) return;
      if (p.slip) {
        ablegeSlip(p.id, p.slipS);
        return;
      }
      if (p.kopie && p.ziele) {
        ablegeKopie(p);
        return;
      }
      if (!p.ziele || p.ziele.length <= 1) {
        const zielTakt = rasteWie(p);
        const versuch = clipVerschieben(modell, p.id, p.spur, zielTakt, 0);
        if (!versuch) {
          // Zurück an den alten Platz.
          zeichne();
          // Unter der Regel „Absagen“ nennt er die knappe Überlappung in ms.
          const liegend = modell.clips.find((k) => k.id === p.id);
          standZeile.hinweis = (liegend
            && kollisionsKlage(modell, { ...liegend, spur: p.spur, startTakt: Math.max(0, zielTakt) }))
            || 'So tief nicht — hoechstens die halbe Laenge darf ueberlappen';
          return;
        }
        modell = versuch;
        zeichne();
        schreibeSpeicher();
        // Ein Rücken wird gesagt: Clip, Nachbar und Weg in ms.
        sageRueckung(versuch);
        return;
      }
      // Eine Gruppe: ein Delta, eine Transaktion. Dasselbe Delta wie im Entwurf
      // (`gruppenDelta` ist die eine Rechnung), und die Fläche übernimmt alles oder
      // nichts.
      const d = gruppenDelta(p);
      if (d.dTakt === 0 && d.dSpur === 0) {
        // Kein Schritt, wo nichts geschah: kein Speichern, kein Verlaufseintrag. Neu
        // gezeichnet wird trotzdem, wie nach jeder Ablage.
        zeichne();
        return;
      }
      const neu = clipsVerschieben(modell, d.ids, d.dTakt, d.dSpur);
      if (!neu) {
        const grund = verschiebenKlage(modell, d.ids, d.dTakt, d.dSpur);
        // Zurück an die alten Plätze — sonst bliebe der Entwurf stehen.
        zeichne();
        standZeile.hinweis = `Verschieben geht nicht — ${d.ids.length} Clips bleiben, wo sie sind: ${grund}`;
        return;
      }
      modell = neu;
      zeichne();
      schreibeSpeicher();
      standZeile.hinweis = `${d.ids.length} Clips verschoben: ${deltaText(d.dTakt, d.dSpur)}`;
    },
  });
}

// ── Die Gruppe im Zug

/**
 * Die Ziele eines Zuges: der angefasste Clip und — wenn er gewählt ist — alle
 * anderen gewählten. Festgehalten, mitsamt ihren Ausgangslagen und Kacheln: Die
 * Zielmenge steht bei Gestenbeginn fest.
 *
 * Ist der angefasste Clip nicht gewählt, bewegt sich nur er: Der Klick, der
 * ihn gleich wählt, kommt nach diesem Hörer, und eine Auswahl, die noch nicht
 * steht, kann kein Ziel sein.
 */
function gruppeFesthalten(id) {
  const ids = istGewaehlt(id) ? zielIds() : [id];
  const kacheln = new Map();
  for (const k of el.spuren.querySelectorAll('.schnitt-clip')) kacheln.set(k.dataset.clip, k);
  return ids
    .map((i) => modell.clips.find((c) => c.id === i))
    .filter(Boolean)
    .map((c) => ({ id: c.id, startTakt: c.startTakt, spur: c.spur, kachel: kacheln.get(c.id) ?? null }));
}

/** Ob gerade ein flüchtiger Satz des Einzelzugs in der Standzeile steht. Vor `gruppeZurueck`, das sie liest. */
let zugSatzSteht = false;

/** Stellt jede Kachel einer Gruppe auf ihre freie Ausgangslage — optional samt `data-zieht`. */
function gruppeZurueck(ziele, lage = true) {
  for (const z of ziele) {
    if (!z.kachel) continue;
    if (lage) z.kachel.style.left = `calc(${z.startTakt} * var(--takt))`;
    // Der Entwurf hebt die Kachel in ihre Zielspur (`translateY`); sie geht
    // mit der Lage zurück, und nach dem Ablegen baut `zeichne()` ohnehin neu.
    z.kachel.style.transform = '';
    delete z.kachel.dataset.zieht;
    delete z.kachel.dataset.kopie;
    delete z.kachel.dataset.frei;
  }
  for (const z of ziele) {
    z.bleibt?.remove();
    z.bleibt = null;
  }
  el.landung?.remove();
  // Ein Satz des Ablegens (Absage, Rücken) kommt danach als echter Hinweis und bleibt.
  if (zugSatzSteht) {
    zugSatzSteht = false;
    standZeile.fluechtig(null);
  }
}

/**
 * Welche Spur auf dieser Höhe des Fensters liegt — gefragt werden die Zeilen, nicht `elementFromPoint`: Was über der
 * Zeile schwebt (eine gezogene Kachel, eine Vorschaulinie), ändert die Antwort nicht. Frisch gemessen bei jedem Ruf,
 * weil die Fläche im Zug senkrecht mitrollen kann.
 *
 * @param {number} y `clientY`
 * @returns {number|null} `null` über und unter den Spuren — dann bleibt die Spur, die sie war.
 */
function spurUnterY(y) {
  for (const zeile of el.spuren?.querySelectorAll('.schnitt-spur') ?? []) {
    const r = zeile.getBoundingClientRect();
    if (y < r.top || y >= r.bottom) continue;
    const spur = Number(zeile.dataset.spur);
    return Number.isFinite(spur) ? spur : null;
  }
  return null;
}

/** Wo jede Spurzeile gerade steht (Oberkante) — einmal je Zug, die Zeilen bewegen sich im Zug nicht. */
function bahnTops() {
  return new Map([...el.spuren.querySelectorAll('.schnitt-spur')]
    .map((z) => [Number(z.dataset.spur), z.getBoundingClientRect().top]));
}

/**
 * Das gemeinsame Delta der Gruppe — die eine Rechnung für Entwurf und Ablage.
 *
 * Der angefasste Clip rastet wie ein einzelner (`rasteMitAnker`, seine Eins,
 * ohne die Kanten aller Ziele als Magnete: Er soll nicht an einem Clip
 * einrasten, der mitwandert). Das Delta daraus gilt dann für alle — eine
 * Rasterentscheidung — und wird an der ganzen Gruppe begrenzt.
 *
 * @returns {{ids: string[], dTakt: number, dSpur: number}}
 */
function gruppenDelta(p) {
  const ids = p.ziele.map((z) => z.id);
  const anker = p.ziele.find((z) => z.id === p.id) ?? p.ziele[0];
  const clipAnker = modell.clips.find((c) => c.id === anker.id);
  // Mit Alt frei (`p.frei`): Die Gruppe folgt dem Zeiger, begrenzt wird sie trotzdem als Ganze.
  const gerastet = p.frei
    ? raste(p.startTakt, 0)
    : rasteMitAnker(p.startTakt, clipAnker, schnappstellen(modell, magnete, new Set(ids)));
  return { ids, ...gruppeBegrenzen(modell, ids, gerastet - anker.startTakt, p.spur - anker.spur) };
}

/** Der Wortlaut eines Deltas — „2 Takte nach rechts, 1 Spur tiefer". */
function deltaText(dTakt, dSpur) {
  const teile = [];
  if (dTakt !== 0) {
    const t = Math.abs(dTakt);
    teile.push(`${taktText(t)} Takt${t === 1 ? '' : 'e'} nach ${dTakt > 0 ? 'rechts' : 'links'}`);
  }
  if (dSpur !== 0) {
    const s = Math.abs(dSpur);
    teile.push(`${s} Spur${s === 1 ? '' : 'en'} ${dSpur > 0 ? 'tiefer' : 'höher'}`);
  }
  return teile.length ? teile.join(', ') : 'nichts bewegt';
}

/** Die Spuren, auf die der Entwurf fällt, als Hintergrund — dieselbe Regel wie beim Zug aus der Bibliothek. */
function markiereZielSpuren(spuren) {
  for (const z of el.spuren.querySelectorAll('.schnitt-spur')) {
    z.dataset.ziel = String(!!spuren && spuren.has(Number(z.dataset.spur)));
  }
}

/**
 * Zeigt den Entwurf: jede Kachel der Gruppe an ihrer neuen Stelle.
 *
 * Dasselbe Delta wie beim Ablegen. Wechselt die Gruppe die Spur, bekommen die
 * Zielspuren den Hintergrund des Bibliothekszuges (`data-ziel`).
 */
function zeigeGruppe(p, laeuft) {
  const d = gruppenDelta(p);
  const anker = p.ziele.find((z) => z.id === p.id) ?? p.ziele[0];
  // Das Urteil vor dem Loslassen: Geht die Lage nicht, ist jede Kachel des Entwurfs rot (`data-frei="false"`,
  // dieselbe Form wie das Landebild aus der Bibliothek) und das Etikett sagt „geht nicht“; rückt die Kollisionsregel
  // einen einzelnen Clip an eine Kante, steht die Kachel schon an der gerückten Stelle.
  const einzeln = p.ziele.length === 1;
  const urteil = laeuft && anker ? zugUrteil(modell, {
    ids: d.ids, dTakt: d.dTakt, dSpur: d.dSpur, kopie: p.kopie,
    einzeln: einzeln ? { id: anker.id, spur: anker.spur + d.dSpur, startTakt: Math.max(0, raste(anker.startTakt + d.dTakt, 0)) } : null,
  }) : null;
  const lageEinzeln = einzeln && urteil?.geht && urteil.lage ? urteil.lage.startTakt : null;
  const spuren = new Set();
  for (const z of p.ziele) {
    if (!z.kachel || !z.kachel.isConnected) continue;
    z.kachel.style.left = `calc(${lageEinzeln ?? raste(z.startTakt + d.dTakt, 0)} * var(--takt))`;
    z.kachel.dataset.zieht = String(laeuft);
    if (urteil && (urteil.bewegt || p.kopie)) z.kachel.dataset.frei = String(urteil.geht);
    else delete z.kachel.dataset.frei;
    if (laeuft && p.kopie) z.kachel.dataset.kopie = 'true';
    else delete z.kachel.dataset.kopie;
    // Das Original bleibt sichtbar liegen. Ein Umriss an der alten Lage, nur solange der Zug eine Kopie ist.
    if (laeuft && p.kopie && !z.bleibt) {
      z.bleibt = document.createElement('div');
      z.bleibt.className = 'schnitt-clip-bleibt';
      z.bleibt.setAttribute('aria-hidden', 'true');
      z.bleibt.style.left = `calc(${z.startTakt} * var(--takt))`;
      z.bleibt.style.width = z.kachel.style.width;
      z.kachel.parentElement?.append(z.bleibt);
    } else if (!(laeuft && p.kopie) && z.bleibt) {
      z.bleibt.remove();
      z.bleibt = null;
    }
    // Die Kachel steigt in ihre Zielspur (nur im Entwurf; das Modell ändert
    // erst das Ablegen): Der Abstand der beiden Zeilen ist am Zugbeginn gemessen.
    const von = p.bahnTop?.get(z.spur);
    const nach = p.bahnTop?.get(z.spur + d.dSpur);
    const hub = laeuft && von !== undefined && nach !== undefined ? nach - von : 0;
    z.kachel.style.transform = hub ? `translateY(${hub}px)` : '';
    spuren.add(z.spur + d.dSpur);
  }
  markiereZielSpuren(laeuft && d.dSpur !== 0 ? spuren : null);
  // Das Landeetikett: Die Kachel steht im Zug schon dort, wo sie landet — das Etikett an ihrer Ecke nennt die
  // Stelle, mit einem Plus, wenn es eine Kopie wird, und „geht nicht“, wenn das Modell die Lage ablehnt. Es hängt an
  // der angefassten Kachel.
  const absage = urteil && !urteil.geht && (urteil.bewegt || p.kopie) ? urteil.klage : null;
  const zielTakt = lageEinzeln ?? Math.max(0, raste(anker ? anker.startTakt + d.dTakt : 0, 0));
  if (laeuft && anker?.kachel?.isConnected) {
    el.landung.textContent = stelleKurz(zielTakt, SCHLAEGE_JE_TAKT) + (p.kopie ? ' +' : '') + (absage ? ' – geht nicht' : '');
    el.landung.dataset.frei = String(!absage);
    if (el.landung.parentElement !== anker.kachel) anker.kachel.append(el.landung);
  } else {
    el.landung.remove();
  }
  if (laeuft && p.ziele.length > 1) {
    // Zahl, Spuren und Weg („3 Clips auf 2 Spuren“): Die Spuren sind die, auf denen die Gruppe landet.
    const n = urteil?.spuren ?? spuren.size;
    standZeile.hinweis = `${p.ziele.length} Clips auf ${n} Spur${n === 1 ? '' : 'en'}${p.kopie ? ' als Kopie' : ''}: ${deltaText(d.dTakt, d.dSpur)}`
      + (absage ? ` — so geht es nicht: ${absage}` : '');
  } else if (laeuft && p.kopie && anker) {
    standZeile.hinweis = `Kopie nach ${markeText(zielTakt)}`
      + (d.dSpur !== 0 ? `, Spur ${anker.spur + d.dSpur + 1}` : '') + ' — das Original bleibt liegen'
      + (absage ? ` — so geht es nicht: ${absage}` : (urteil?.gerueckt ? ` — beim Loslassen: ${urteil.gerueckt}` : ''));
  } else if (laeuft && einzeln) {
    // Der einzelne Clip sagt nur, wenn etwas anders kommt als gewünscht — sonst schweigt er. Flüchtig: Der Satz
    // gilt dem Zug, und mit dem Zug geht er (`gruppeZurueck`).
    const satz = absage ? `Hier ginge es nicht: ${absage}` : (urteil?.gerueckt ? `Beim Loslassen: ${urteil.gerueckt}` : null);
    if (satz) {
      standZeile.fluechtig(satz);
      zugSatzSteht = true;
    } else if (zugSatzSteht) {
      zugSatzSteht = false;
      standZeile.fluechtig(null);
    }
  }
}

/** Das Etikett an der gezogenen Kachel: wo sie landet. Ein Element für alle Züge. */
el.landung = document.createElement('b');
el.landung.className = 'schnitt-landung';
el.landung.setAttribute('aria-hidden', 'true');

/**
 * Legt eine Zug-Kopie ab (Strg beim Ziehen): Die Originale bleiben, an der Ziellage entstehen Kopien — dieselben zwei
 * Modellfunktionen wie Strg+C und Strg+V (`clipsKopieren`, `clipsEinfuegen`), also auch dieselbe Prüfung der Lage.
 * Die Kopien sind danach gewählt, wie nach dem Verdoppeln.
 */
function ablegeKopie(p) {
  const d = gruppenDelta(p);
  const quelle = modell.clips.filter((c) => d.ids.includes(c.id));
  const vorlage = clipsKopieren(modell, d.ids);
  zeichne();
  if (!vorlage || !quelle.length) return;
  if (d.dTakt === 0 && d.dSpur === 0) {
    standZeile.hinweis = 'Die Kopie läge genau auf dem Original — weiter ziehen';
    return;
  }
  const basis = `c${Date.now().toString(36)}z`;
  const zielTakt = raste(Math.min(...quelle.map((c) => c.startTakt)) + d.dTakt, 0);
  const zielSpur = Math.min(...quelle.map((c) => c.spur)) + d.dSpur;
  const neu = clipsEinfuegen(modell, vorlage, zielTakt, zielSpur, basis);
  if (!neu) {
    standZeile.hinweis = 'Die Kopie passt dort nicht — dort liegt schon etwas';
    return;
  }
  aendere(neu);
  setzeAuswahl(auswahlMarquee(auswahlLeeren(), vorlage.clips.map((_, i) => `${basis}${i}`), {}));
  zeigeAuswahl();
  const n = vorlage.clips.length;
  standZeile.hinweis = kollisionsText(neu) ?? `${n} Clip${n === 1 ? '' : 's'} kopiert — die Kopie${n === 1 ? ' ist' : 'n sind'} gewählt`;
}

/**
 * Der gezogene Clip zählt für sich selbst nicht. Stünde seine eigene Kante
 * unter den Schnappstellen, wäre die nächstgelegene immer die, auf der er ohnehin
 * liegt.
 *
 * Alt hebt das Raster für diesen einen Zug auf.
 */
function rasteWie(p) {
  if (p.frei) return Math.max(0, raste(p.startTakt, 0));
  const clip = modell.clips.find((c) => c.id === p.id);
  return rasteMitAnker(p.startTakt, clip, schnappstellen(modell, magnete, p.id));
}

/**
 * Rasten mit Clip-Anker: es rastet die Eins des Clips, nicht seine Kante.
 *
 * Hier wird nur ein anderer Punkt des Clips hingehalten: nicht die linke Kante,
 * sondern der erste Downbeat dahinter.
 */
function rasteMitAnker(rohTakt, clip, stellen) {
  const versatz = clip && clip.ankerAn !== false
    ? ankerVersatzTakte(clip, modell.tempo)
    : null;
  if (versatz === null) {
    return Math.max(0, rasteAuf(rohTakt, magnete, stellen));
  }
  // `raste(x, 0)` rundet nur auf die Speichergenauigkeit des Modells — die
  // Subtraktion soll keinen Fliesskomma-Rest hinterlassen.
  return Math.max(0, raste(rasteAuf(rohTakt + versatz, magnete, stellen) - versatz, 0));
}

/**
 * Legt einen Slip ab: Der Inhalt des Clips wandert um `slipS` Quellsekunden, die Kanten bleiben.
 */
function ablegeSlip(id, slipS) {
  const geslippt = clipSlip(modell, id, slipS);
  if (!geslippt) { zeichne(); return; }
  modell = geslippt;
  const c = modell.clips.find((k) => k.id === id);
  zeichne();
  schreibeSpeicher();
  standZeile.hinweis = `Inhalt verschoben — ab ${(c?.quelleStartS ?? 0).toFixed(2)} s `
    + 'im Stueck';
}

/**
 * Der sichtbare Griff für den Slip: ein Streifen am unteren Rand des Clips, getrennt von der Kante (Länge, rechts) und von den Blenden
 * (Ecken oben) in Lage, Bild und Zeiger.
 *
 * Wie beim Alt-Zug bewegt sich die Kachel nicht — was sich ändert, ist das Innere, und die Zeile sagt es; ein Abbruch ändert darum nichts am
 * Modell und lässt keinen Rest am Element (`data-zieht`).
 */
function machSlipZiehbar(griff, kachel, clip) {
  const quelleNachWeg = dx => warpQuelleBei(clip,-dx/taktBreite(),modell,clipDehnung(clip,modell)) - clip.quelleStartS;
  ziehe(griff, {
    einheit: 1,
    schwelle: RAHMEN_SCHWELLE,
    lies: () => {
      const c = modell.clips.find((k) => k.id === clip.id);
      return c ? { id: c.id, slipS: 0 } : null;
    },
    bewege: (p, dx) => ({ ...p, slipS: quelleNachWeg(dx) }),
    vorschau: (p, laeuft, info) => {
      if (info?.abgebrochen) {
        delete kachel.dataset.zieht;
        standZeile.hinweis = 'Slip abgebrochen — der Inhalt steht, wie er stand';
        return;
      }
      kachel.dataset.zieht = laeuft ? 'slip' : 'false';
      if (laeuft) {
        // Der Slip gilt dem angefassten Clip allein, und die Zeile sagt es, wenn mehr gewählt ist — wie beim Alt-Zug.
        const weitere = istGewaehlt(p.id) ? Math.max(0, zielIds().length - 1) : 0;
        standZeile.hinweis = `Inhalt ${p.slipS >= 0 ? '+' : '−'}${Math.abs(p.slipS).toFixed(2)} s — die Kanten bleiben`
          + (weitere > 0 ? `; nur dieser Clip, ${weitere} weitere bleiben stehen` : '');
      }
    },
    ablegen: (p, info) => {
      delete kachel.dataset.zieht;
      // Wer nur anfasst, ändert nichts.
      if (info && info.bewegt === false) return;
      ablegeSlip(p.id, p.slipS);
    },
  });
}

/**
 * Im Kantenzug bleibt das Bild stehen: Welle, Detailwelle und Beat-Striche füllen die Kachel (`width: 100 %`). Mit
 * `data-kante-zug` nehmen die drei Ebenen die Breite und die Stelle von vor dem Zug (zwei Variablen an der Kachel, die
 * Regel steht in `schnitt-werkzeuge.css`); die Kachel schneidet ab, was übersteht. Aufgedecktes bleibt leer, bis
 * abgelegt ist — erst dann wird neu gezeichnet.
 *
 * @param {HTMLElement} kachel
 * @param {number} anfang Start des Clips vor dem Zug, in Takten.
 * @param {number} startJetzt Wo die Kachel im Zug beginnt.
 */
function haltBild(kachel, anfang, startJetzt) {
  if (kachel.dataset.kanteZug !== 'true') {
    kachel.style.setProperty('--bild-breite', `${kachel.clientWidth}px`);
    kachel.dataset.kanteZug = 'true';
  }
  kachel.style.setProperty('--bild-versatz', `calc(${raste(anfang - startJetzt, 0)} * var(--takt))`);
}

/** Gibt das Bild nach dem Kantenzug wieder frei (Abbruch, oder ein Ablegen, das nicht neu zeichnet). */
function lassBild(kachel) {
  delete kachel.dataset.kanteZug;
  kachel.style.removeProperty('--bild-breite');
  kachel.style.removeProperty('--bild-versatz');
}

/**
 * Kürzt oder verlängert einen Clip an seiner rechten Kante.
 *
 * Dieselbe Delta-Rechnung wie beim Verschieben, aus demselben Grund. Die linke
 * Kante bleibt dabei liegen; sie hat ihren eigenen Griff (`machKanteLinksZiehbar`,
 * gleich darunter).
 */
function machKanteZiehbar(kante, kachel, clip) {
  ziehe(kante, {
    einheit: 1,
    // Dieselbe Schwelle wie am Clip (siehe `machClipZiehbar`): ein Druck auf
    // die Kante ist ein Klick, bis der Zeiger vier Pixel gewandert ist.
    schwelle: RAHMEN_SCHWELLE,
    // Verlängern über den Fensterrand hinaus: die Fläche rollt waagerecht mit.
    rollen: flaecheRollen({ senkrecht: false }),
    lies: () => ({ id: clip.id, laengeTakte: clip.laengeTakte, alt: false }),
    bewege: (p, dx, dy, e) => ({
      ...p,
      laengeTakte: Math.max(laengeMinTakte(modell.tempo),
        p.laengeTakte + dx / taktBreite()),
      alt: e && typeof e.altKey === 'boolean' ? e.altKey : p.alt,
    }),
    vorschau: (p, laeuft, info) => {
      // Ein Abbruch zeigt die Ausgangslaenge, nicht die gerastete — dieselbe
      // Begruendung wie beim Clipzug. Und `data-zieht` verschwindet, statt als `"false"`
      // am Element stehenzubleiben.
      if (info?.abgebrochen) {
        kachel.style.width = `calc(${p.laengeTakte} * var(--takt))`;
        delete kachel.dataset.zieht;
        lassBild(kachel);
        return;
      }
      // Erst das Bild festhalten (es misst die Kachel, wie sie vor dem Zug steht), dann die Kachel verstellen.
      if (laeuft) haltBild(kachel, 0, 0);
      kachel.style.width = `calc(${kanteRasten(p)} * var(--takt))`;
      kachel.dataset.zieht = String(laeuft);
    },
    ablegen: (p, info) => {
      delete kachel.dataset.zieht;
      lassBild(kachel);
      // Wer nur anfasst, aendert nichts.
      if (info && info.bewegt === false) return;
      // Und ein Zug, der auf die Anfangslaenge zurueckkehrt, auch nicht. Verglichen
      // wird gegen die Laenge im Modell und nicht gegen einen Anfangswert im Zugzustand:
      // `lies()` liest sie beim Druecken, und sie ist dieselbe Zahl.
      const jetzt = modell.clips.find((c) => c.id === p.id);
      if (jetzt && p.laengeTakte === jetzt.laengeTakte) return;
      const versuch = clipKuerzen(modell, p.id, kanteRasten(p), 0);
      if (!versuch) {
        zeichne();
        // Unter der Regel „Absagen“ nennt der Satz die knappe Überlappung in ms.
        standZeile.hinweis = (jetzt && kollisionsKlage(modell, { ...jetzt, laengeTakte: kanteRasten(p) }))
          || 'So lang passt er nicht — dahinter liegt schon etwas';
        return;
      }
      modell = versuch;
      zeichne();
      schreibeSpeicher();
      // Die rechte Kante rückt an den Nachbarn, nicht der Clip — und es wird gesagt.
      sageRueckung(versuch);
    },
  });
}

/**
 * Wohin die linke Kante soll: eine Stelle auf der Zeitachse, also gerastet wie ein Clipanfang — am Raster und an den
 * Modellmagneten, nur nicht an den eigenen Kanten; Alt hebt es auf. (Die rechte Kante ist eine Länge und rastet nur am
 * Gitter, `kanteRasten`.)
 */
function kanteLinksStelle(p) {
  if (p.alt) return Math.max(0, raste(p.startTakt, 0));
  return Math.max(0, rasteAuf(p.startTakt, magnete, schnappstellen(modell, magnete, p.id)));
}

/**
 * Kürzt oder verlängert einen Clip an seiner linken Kante.
 *
 * Das Ende bleibt, der Ton bleibt liegen: Die Kante deckt zu oder auf, was davor liegt. Die Vorschau fragt dieselbe
 * Funktion wie das Ablegen (`clipKuerzenLinks`): Wo die Kachel während des Zugs steht, dort liegt der Clip nach dem
 * Loslassen, samt der Grenze am Dateianfang und am Vorgänger.
 */
function machKanteLinksZiehbar(kante, kachel, clip) {
  // Was die Kante an dieser Stelle ergäbe: Lage und Länge des Clips, oder `null`, wenn das Modell absagt.
  const lage = (p) => {
    const v = clipKuerzenLinks(modell, p.id, kanteLinksStelle(p), 0);
    const c = v ? v.clips.find((k) => k.id === p.id) : null;
    return c ? { modell: v, startTakt: c.startTakt, laengeTakte: c.laengeTakte } : null;
  };
  ziehe(kante, {
    einheit: 1,
    schwelle: RAHMEN_SCHWELLE,
    rollen: flaecheRollen({ senkrecht: false }),
    lies: () => {
      const c = modell.clips.find((k) => k.id === clip.id);
      return c ? { id: c.id, startTakt: c.startTakt, anfang: c.startTakt, laenge: c.laengeTakte, alt: false } : null;
    },
    bewege: (p, dx, dy, e) => ({
      ...p,
      startTakt: p.startTakt + dx / taktBreite(),
      alt: e && typeof e.altKey === 'boolean' ? e.altKey : p.alt,
    }),
    vorschau: (p, laeuft, info) => {
      if (info?.abgebrochen) {
        kachel.style.left = `calc(${p.anfang} * var(--takt))`;
        kachel.style.width = `calc(${p.laenge} * var(--takt))`;
        delete kachel.dataset.zieht;
        lassBild(kachel);
        standZeile.hinweis = 'Abgebrochen — der Anfang steht, wie er stand';
        return;
      }
      const l = lage(p);
      if (l) {
        // Das Bild bleibt an seiner Stelle auf der Zeitachse: Die Kante deckt zu oder auf. Erst festhalten (es misst
        // die Kachel, wie sie vor dem Zug steht), dann die Kachel verstellen.
        if (laeuft) haltBild(kachel, p.anfang, l.startTakt);
        kachel.style.left = `calc(${l.startTakt} * var(--takt))`;
        kachel.style.width = `calc(${l.laengeTakte} * var(--takt))`;
        if (laeuft) standZeile.hinweis = `Anfang bei ${markeText(l.startTakt)}`;
      }
      kachel.dataset.zieht = String(laeuft);
    },
    ablegen: (p, info) => {
      delete kachel.dataset.zieht;
      lassBild(kachel);
      // Wer nur anfasst, ändert nichts.
      if (info && info.bewegt === false) return;
      const l = lage(p);
      if (!l) {
        zeichne();
        standZeile.hinweis = 'So passt der Anfang nicht — davor liegt schon etwas';
        return;
      }
      if (l.modell === modell) {
        zeichne();
        if (kanteLinksStelle(p) < p.anfang) standZeile.hinweis = 'Weiter links ist in dieser Datei nichts mehr — der Clip beginnt an ihrem Anfang';
        return;
      }
      modell = l.modell;
      zeichne();
      schreibeSpeicher();
      standZeile.hinweis = `Anfang bei ${markeText(l.startTakt)}`;
      sageRueckung(l.modell);
    },
  });
}

/**
 * Sagt ein Rücken, wenn das Modell eines vermerkt hat: Clipname, Nachbar und Weg in ms.
 */
function sageRueckung(neu) {
  const satz = kollisionsText(neu);
  if (satz) standZeile.hinweis = satz;
}

// Die Kollisionsregel ist eine Wahl: Das Feld in den Einstellungen stellt sie, das Modell liest sie bei
// jedem Zug, der einen Clip setzt, und der Speicher der Oberfläche behält sie.
if (el.kollision) {
  el.kollision.value = kollisionsregelLesen();
  el.kollision.addEventListener('change', () => {
    const regel = setzeKollisionsregel(el.kollision.value);
    schreibeKollisionsregel(regel);
    standZeile.hinweis = regel === 'absagen'
      ? 'Knappe Berührungen: „Absagen“ — ein Clip, der einen Nachbarn um weniger als eine Überblendung überlappt, wird nicht abgelegt'
      : 'Knappe Berührungen: „An die Kante rücken“ — und die Standzeile sagt, was gerückt ist';
  });
}

function kanteRasten(p) {
  // Eine Laenge rastet auf das Gitter, nie an eine fremde Clipkante.
  // "Drei Takte lang, weil dort drueben etwas anfaengt" waere keine
  // Auskunft, sondern ein Zufall - die Begruendung steht bei
  // `laengenTeilung` in `schnitt-werkzeuge.js`.
  const frei = p.alt || laengenTeilung(magnete) === 0;
  return Math.max(laengeMinTakte(modell.tempo),
    raste(p.laengeTakte, frei ? 0 : laengenTeilung(magnete)));
}

/**
 * Wer mit Tab auf einen Clip kommt, hat ihn gewählt — sichtbar, beim Ankommen, und
 * nur dann.
 *
 * Auswahl = Hervorhebung = Befehlsziel: Der Fokus entscheidet nie, was ein Befehl
 * trifft.
 *
 * Ein `focus()` aus Skript — `fokussiereGewaehlten` nach einem Klick, das
 * Zurücksetzen nach dem Neuzeichnen — wählt nichts.
 */
let tabUnterwegs = false;
// Strg + S speichert nie die Webseite; der Schnitt sichert von selbst.
window.addEventListener('keydown', (e) => {
  if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && String(e.key).toLowerCase() === 's') e.preventDefault();
}, true);
document.addEventListener('keydown', (e) => {
  if (e.key !== 'Tab') return;
  tabUnterwegs = true;
  setTimeout(() => { tabUnterwegs = false; }, 0);
}, true);

el.spuren?.addEventListener('focusin', (e) => {
  if (!tabUnterwegs || !(e.target instanceof Element)) return;
  // Mit Tab in einem Spurkopf angekommen: die Spur ist gewählt — der Tastaturweg zu ihrem Kanalzug.
  const spurZeile = e.target.closest('.schnitt-spur-kopf')?.closest('.schnitt-spur');
  if (spurZeile) {
    const nr = Number(spurZeile.dataset.spur);
    if (Number.isInteger(nr)) waehleSpur(nr);
    return;
  }
  const id = e.target.closest('.schnitt-clip')?.dataset.clip;
  if (!id || istGewaehlt(id)) return;
  waehleNur(id);
  zeigeAuswahl();
  meldeAuswahl();
});

/**
 * Entf nimmt die gewählten Clips weg — die Auswahl, nie den Clip unter dem Fokus.
 */
el.spuren?.addEventListener('keydown', (e) => {
  if (e.defaultPrevented) return;
  // Wer im Namensfeld tippt, löscht keinen Clip.
  //
  // Ohne diese Zeile hätte ein Tippfehler im Spurnamen einen Clip gelöscht.
  const ziel = e.target;
  if (ziel instanceof HTMLInputElement
      || ziel instanceof HTMLTextAreaElement
      || ziel instanceof HTMLSelectElement
      || (ziel instanceof HTMLElement && ziel.isContentEditable)) return;

  // Hier wählt nichts — das Ankommen mit Tab tut es (`focusin` darüber).
  if (e.key === 'Delete' || e.key === 'Backspace') {
    // Nichts gewählt: weiter an den Hörer des Dokuments, der es sagt.
    if (!gewaehlt.size) return;
    e.preventDefault();
    // Mit Shift rückt alles dahinter nach, mit Alt dazu über alle Spuren.
    if (e.shiftKey) loescheMitNachruecken(e.altKey);
    else loescheGewaehlten();
    return;
  }
  // T steht beim Dokument-Hoerer neben S, wo die anderen Kuerzel der Seite auch
  // stehen.
});

/**
 * Baut Strich und Griff der Schnittmarke in eine Bahn — eine Stelle für das Zeichnen und für den ersten Klick.
 *
 * Der Strich ist 2 px breit und trägt `pointer-events: none`, damit er den Klick nicht abfängt, der ihn versetzt. Ein
 * Griff aus demselben Element hätte also entweder keine Fläche oder keinen Klick durchgelassen: Der Griff ist ein eigenes
 * Element, und er muss es sein — zwölf Pixel breit, so breit, wie eine Maus trifft, ohne dass er den Ton darunter verdeckt.
 */
function baueMarke(bahn) {
  const strich = document.createElement('div');
  strich.className = 'schnitt-marke';
  strich.setAttribute('aria-hidden', 'true');
  strich.style.left = `calc(${marke} * var(--takt))`;
  const griff = document.createElement('div');
  griff.className = 'schnitt-marke-griff';
  griff.style.left = `calc(${marke} * var(--takt))`;
  griff.setAttribute('aria-hidden', 'true');
  griff.setAttribute('aria-label', 'Die Einfügestelle ziehen (Alt: frei, ohne Raster)');
  machMarkeZiehbar(griff);
  bahn.prepend(griff);
  bahn.append(strich);
}

/**
 * Sagt, was gerade gewählt ist, und schaltet die Knöpfe danach.
 *
 * Ausgegraut ist ehrlicher als wirkungslos. „teilen" ohne gewählten
 * Clip hätte nichts zu teilen; ein Knopf, der dann nichts tut, lehrt
 * einen, ihm nicht zu glauben.
 */
function zeigeAuswahl() {
  // (Ein Rahmen oder „Alle“ greift ihn, und diese Zeile lässt ihn wieder los.)
  setzeAuswahl(auswahlBeschneiden(
    auswahlStand(),
    modell.clips.filter((k) => !spurEingefroren(modell, k.spur)),
  ));
  // Eine Auswahl zur Zeit: Wer Clips wählt, hebt den Zeitbereich auf — sonst hätten Entf, Strg+C und L zwei
  // mögliche Ziele, und welches gälte, stünde nirgends. Jede Clipwahl läuft hier durch; umgekehrt leert
  // `setzeZeitbereich` die Clipauswahl.
  if (zeitbereich.bereich && gewaehlt.size) {
    zeitbereich.bereich = null;
    zeigeZeitbereich();
  }
  const c = modell.clips.find((k) => k.id === ersterGewaehlter()) || null;
  for (const kachel of el.spuren.querySelectorAll('.schnitt-clip')) {
    const an = istGewaehlt(kachel.dataset.clip);
    if (an) kachel.dataset.gewaehlt = 'true';
    else delete kachel.dataset.gewaehlt;
    // Der Griff an der Pegellinie wandert mit der Auswahl. Diese
    // Schleife läuft ohne Neubau der Kacheln; stünde der Tabulatorstop
    // nur im Bauteil, hinge er nach dem ersten Klick am falschen Clip.
    const linie = kachel.querySelector('.schnitt-clip-pegel');
    if (linie) linie.tabIndex = an ? 0 : -1;
  }
  // Beim ersten Klick entsteht die Marke hier, nicht erst beim nächsten Zeichnen: Fehlt in einer Bahn der Strich, obwohl eine
  // Marke gesetzt ist und Clips liegen, wird er (mit seinem Griff) jetzt gebaut — dieselbe Regel wie in `zeichneSpuren`.
  if (marke !== null && modell.clips.length) {
    for (const bahn of el.spuren.querySelectorAll('.schnitt-spur-bahn')) {
      if (!bahn.querySelector(':scope > .schnitt-marke')) baueMarke(bahn);
    }
  }
  // Strich und Griff: Der Griff ist kein Kind des Strichs.
  for (const teil of el.spuren.querySelectorAll('.schnitt-marke, .schnitt-marke-griff')) {
    teil.style.left = `calc(${marke} * var(--takt))`;
  }
  // Und was ausserhalb der Bahnen zur Einfügestelle gehört: ihr Kopf im Lineal, die Zielspur, die eine Linie im Stand.
  // `el.stelleKopf` als Wächter: Vor der Zeile, die ihn anlegt, gibt es den Abspielkopf dieser Datei noch nicht.
  if (el.stelleKopf) zeigeStelle();
  // Was „teilen" und „löschen" grau macht, entscheidet das Werkzeugband -
  // zusammen mit zwanzig weiteren Verben, aus einer Tabelle und nach einer Regel.
  zeigeBand();
  zeigeAbschnittZiel();
  // Die Marke ist die Mitte der Nahansicht, solange nichts laeuft - und
  // sie wird genau hier gesetzt (`setzeMarke` ruft diese Funktion).
  zeigeNahansicht();
  spektrumAuffrischen();
  vergleichAuffrischen();
  stemsAuffrischen();
  stimmeAuffrischen();
  quelleAuffrischen();
  zeigeMarkenStand();
  zeigeBlendenFelder();
  // Und die Slice-Klappe: Sie haengt an demselben einen Clip wie die Blendenfelder
  // darueber - dieselbe Stelle, dieselbe Frage.
  zeigeSliceFelder();
  // Und die Pegel-Klappe — sie haengt an demselben einen Clip wie die Slice-Klappe
  // darueber.
  zeigePegelFelder();
  // Und der Inspektor: Er zeigt genau diese Auswahl — ein Clip, mehrere oder keiner.
  zeigeInspektor();
  // Die offene Klappe weicht dem gewählten Clip aus: Was sie anfasst, soll nicht unter ihr liegen.
  klappenInsBild();
  // Zuletzt: Der Fokus gehört zur Auswahl.
  fokusAnDieAuswahlBinden();
}

/**
 * Der Tastaturfokus liegt auf einem gewählten Clip oder auf der Fläche — nie auf
 * einem Clip, den niemand (mehr) gewählt hat.
 *
 * Jede Änderung der Auswahl läuft durch `zeigeAuswahl()`, also steht die Regel
 * hier und nicht an den zehn Stellen, die wählen. Ein Fokusring auf einem Clip,
 * den kein Befehl trifft, wäre die zweite Hervorhebung neben der Auswahl.
 */
function fokusAnDieAuswahlBinden() {
  const aktiv = document.activeElement;
  const kachel = aktiv instanceof Element ? aktiv.closest('.schnitt-clip') : null;
  if (!kachel || istGewaehlt(kachel.dataset.clip)) return;
  const anker = ersterGewaehlter();
  const ziel = anker ? el.spuren?.querySelector(`.schnitt-clip[data-clip="${anker}"]`) : null;
  (ziel ?? el.spuren)?.focus({ preventScroll: true });
}

/**
 * Setzt die Schnittmarke - die eine Stelle, an der das geschieht.
 *
 * `frei` ist Alt, dieselbe Konvention wie beim Ablegen aus der Bibliothek:
 * Rasten ist die Regel, Alt ist die Ausnahme fuer diesen einen Griff.
 *
 * Und sie sagt, wenn dort nicht geteilt werden kann.
 *
 * @param {number} taktAbsolut Stelle auf der Zeitachse.
 * @param {boolean} frei Alt: ohne Raster.
 * @param {number|null} spur Die Bahn, in der geklickt wurde.
 * @param {boolean} sagWarum Bei einer Stelle ohne Schnitt einen Hinweis geben.
 */
function setzeMarke(taktAbsolut, frei, spur = markeSpur, sagWarum = true) {
  if (!Number.isFinite(taktAbsolut)) return;
  marke = frei
    ? Math.max(0, raste(taktAbsolut, 0))
    : Math.max(0, rasteAuf(taktAbsolut, magnete, schnappstellen(modell, magnete)));
  if (spur !== undefined) markeSpur = Number.isFinite(spur) ? spur : null;
  zeigeAuswahl();
  // Die Fußzeile sagt beim Setzen, wo die Stelle ist: Takt.Schlag.Sechzehntel und Zielspur. Die Klage geht auch an
  // den Aufrufer zurück: `waehle` hängt die Stelle an seinen Zähler, statt ihn zu überschreiben.
  const klage = warumKeinSchnitt();
  if (sagWarum) standZeile.hinweis = klage ?? stellenSatz();
  return klage;
}

/**
 * Warum an der Marke nicht geteilt werden kann - oder `null`.
 *
 * Fragt die Zielfunktion des Teilens (`teilenPlan`) und nicht sich selbst: Dort
 * steht die Mindestlaenge, dort steht der Nachbar, dort der Wirkbereich, und zwei
 * Rechnungen ueber dieselbe Sache laufen beim naechsten Zusatz auseinander.
 *
 * Eine Klage gibt es hier nur, wenn es Ziele gibt, die nicht gehen.
 */
function warumKeinSchnitt() {
  if (marke === null) return null;
  const plan = planAnMarke();
  return plan.ziele.length ? plan.klage : null;
}

/**
 * Der Plan fuer `T`: Schnitt an der Marke, im eingestellten Wirkbereich.
 *
 * Die Kennungen der neuen Stuecke kommen von aussen, wie bei `clipsEinfuegen`: Die
 * Vorschau rechnet mit einer Probebasis und wirft das Ergebnis weg, der Schnitt
 * mit der echten — und beide laufen durch dieselbe Funktion.
 */
function planAnMarke(idBasis = 'plan') {
  return planAnStelle(idBasis, true);
}

/**
 * Der Plan fuer `S`: Schnitt an der Einfügestelle. Ohne Auswahl gilt alles, was unter ihr liegt.
 */
function planAmKopf(idBasis = 'plan') {
  return planAnStelle(idBasis, false);
}

/** Der eine Plan hinter `S` und `T`: die Einfügestelle aus `befehlsStelle()`, der Wirkbereich aus dem Band. */
function planAnStelle(idBasis, zielspurZuerst) {
  const s = befehlsStelle();
  return teilenPlan(modell, s ? s.takt : NaN, teilWirkung, {
    auswahl: zielIds(), spur: s ? s.spur : null, bahnZuerst: zielspurZuerst, idBasis,
  });
}

/**
 * Was vor dem Befehl zu lesen ist: „2 Clips auf 2 Spuren, 1 gewaehlter
 * liegt nicht an der Stelle" — oder `null`, wenn es nicht geht (dann sagt die
 * Klage warum).
 *
 * Die Zahl ist die Zahl der Ziele, und die Ziele sind die, die der Schnitt
 * teilt: Vorschau, Knopf und Schnitt lesen dieselbe Funktion.
 */
function teilVorschau(plan) {
  if (plan.klage) return null;
  const n = plan.ziele.length;
  const s = plan.spuren.length;
  let text = `${n} Clip${n === 1 ? '' : 's'}${s > 1 ? ` auf ${s} Spuren` : ''}`;
  if (plan.ausserhalb > 0) {
    text += `, ${plan.ausserhalb} gewählt${plan.ausserhalb === 1 ? 'er liegt' : 'e liegen'} nicht an der Stelle`;
  }
  return text;
}

/** Der Wirkbereich in Worten — fuer die Standzeile nach dem Schnitt und beim Umschalten. */
function teilWirkungWort(plan) {
  if (plan.wirkung === 'alle') return 'alle Spuren';
  if (plan.wirkung === 'spur') return `Spur ${markeSpur === null ? '?' : markeSpur + 1}`;
  return plan.gewaehlt ? 'die Auswahl' : 'nichts gewählt — was unter der Stelle liegt';
}

/** Schaltet den Wirkbereich des Teilens und sagt, was das jetzt bedeutet. */
function setzeTeilWirkung(wirkung) {
  if (!TEIL_WIRKUNGEN.includes(wirkung) || wirkung === teilWirkung) return;
  teilWirkung = wirkung;
  zeigeBand();
  const plan = marke === null ? null : planAnMarke();
  const vorschau = plan ? (teilVorschau(plan) ?? plan.klage) : 'noch keine Einfügestelle — erst in eine Spur oder ins Lineal klicken';
  standZeile.hinweis = `Teilen wirkt auf ${teilWirkungWort(plan ?? { wirkung, gewaehlt: gewaehlt.size })}: ${vorschau}`;
}

/**
 * Fuehrt einen geplanten Schnitt aus — alles oder nichts — und sagt Zahl
 * und Grund.
 *
 * @param {object} plan Das Ergebnis von `planAnMarke`/`planAmKopf` mit der echten Basis.
 * @param {string} ort Wo, fuer die Standzeile („bei Takt 3,2 (…)").
 */
function schnittAusfuehren(plan, ort, auswahlLassen = false) {
  if (plan.klage) {
    standZeile.hinweis = `Teilen geht nicht: ${plan.klage}`;
    return;
  }
  const vorher = zielIds();
  const anker = ersterGewaehlter();
  // Die Klinge wählt nichts. `S` und `T` wählen beide Stücke, weil sie auf die Auswahl wirken und man mit
  // ihr weiterarbeitet.
  const ids = auswahlLassen
    ? vorher
    : [...new Set([...vorher, ...plan.ziele, ...plan.neue.map((x) => x.id)])];
  modell = plan.modell;
  letzterTeilschnitt = { stelle: plan.stelle, neue: plan.neue.map((x) => x.id) };
  setzeAuswahl({ ids, anker: anker && ids.includes(anker) ? anker : (ids[0] ?? null) });
  zeichne();
  zeigeAuswahl();
  schreibeSpeicher();
  const n = plan.ziele.length;
  const rest = plan.ausserhalb > 0
    ? `; ${plan.ausserhalb} gewählt${plan.ausserhalb === 1 ? 'er lag' : 'e lagen'} nicht an der Stelle`
    : '';
  const wirkung = plan.wirkung === 'auswahl' && plan.gewaehlt ? '' : ` (${teilWirkungWort(plan)})`;
  standZeile.hinweis = `${n} Clip${n === 1 ? '' : 's'} geteilt ${ort}${rest}${wirkung}`;
}

/** Wählt einen Clip und setzt die Marke an die angeklickte Stelle. */
function waehle(id, taktAbsolut, frei, spur) {
  waehleNur(id);
  // Der Zaehler zuerst, die Marke danach. Beide schreiben in dieselbe Zeile, und `setzeMarke` hat den wichtigeren
  // Satz: Wenn an dieser Stelle nicht geteilt werden kann, soll das dastehen und nicht "1 Clip gewaehlt".
  const klage = setzeMarke(taktAbsolut, frei, spur, false);
  if (klage) standZeile.hinweis = klage;
  else if (id) meldeAuswahl(` · ${stellenSatz()}`);
  else standZeile.hinweis = stellenSatz();
}

/**
 * Ein Klick auf die Fläche wählt und setzt die Marke.
 *
 * `pointerdown` und nicht `click`: Wer einen Clip verschiebt, klickt
 * ihn nie fertig an — `click` bliebe aus, und der Ring erschiene nicht.
 * Der Zug selbst wird davon nicht gestört; beide Hörer laufen.
 */
el.spuren?.addEventListener('pointerdown', (e) => {
  // Ein Klick in den Spurkopf hebt die Auswahl nicht auf. Und die Pegellinie
  // versetzt die Schnittmarke nicht: Sie ist ein Regler auf dem Clip, kein Klick in
  // die Zeit.
  if (e.target instanceof Element
    && e.target.closest('.schnitt-spur-kopf, .schnitt-spurzahl, .schnitt-clip-pegel,'
      + ' .schnitt-blende-griff, .schnitt-marke-griff, .schnitt-musterspur')) return;

  // Nur die linke Taste wählt.
  if (e.button !== 0) return;

  // Und hier wird die zweite Auswahl abgeschaltet — die des Browsers.
  //
  // Zwei Auswahlen zur selben Zeit, und die blaue gehört keinem Werkzeug dieser
  // Seite.
  e.preventDefault();
  loescheTextmarkierung();
  // Ein Klick auf einen Clip oder ins Leere wählt etwas anderes als die Spur.
  spurWahlWeg();

  const ziel = zielUnter(e.clientX, e.clientY);
  const kachel = e.target instanceof Element
    ? e.target.closest('.schnitt-clip') : null;
  const taste = { strg: e.ctrlKey || e.metaKey, umschalt: e.shiftKey };
  const abschnitt = e.target instanceof Element ? e.target.closest('.schnitt-gruppe') : null;
  if (abschnitt) {
    if (!taste.strg && !taste.umschalt) leereAuswahl();
    setzeMarke(ziel?.takt, e.altKey, ziel?.spur, false);
    standZeile.hinweis = abschnitt.getAttribute('aria-label');
    setTimeout(flaecheFokussieren, 0);
    return;
  }

  // Der Stem einer eingefrorenen Spur lässt sich nicht anfassen: Der Druck wählt nichts und zieht nichts —
  // er setzt die Schnittmarke wie auf leerer Fläche und sagt, warum: Bearbeiten heisst Auftauen. Ein Zug, der
  // still ins Leere ginge, sähe aus wie ein Fehler.
  if (kachel && kachel.dataset.eingefroren === 'true') {
    // Ein einfacher Klick ersetzt die Auswahl wie auf leerer Fläche. Sonst löscht Entf danach
    // den zuvor gewählten, fremden Clip.
    if (!taste.strg && !taste.umschalt) leereAuswahl();
    setzeMarke(ziel?.takt, e.altKey, ziel?.spur, false);
    const bleibt = gewaehlt.size ? ` · Auswahl bleibt: ${auswahlZaehlText(auswahlStand(), modell.clips)}` : '';
    standZeile.hinweis = (eingefrorenSatz(modell, ziel?.spur)
      ?? 'Diese Spur ist eingefroren — zum Bearbeiten erst auftauen') + bleibt;
    setTimeout(flaecheFokussieren, 0);
    return;
  }

  // Strg schaltet um, Umschalt spannt einen Bereich.
  //
  // Das ist die Belegung jedes Dateimanagers und jeder DAW.
  if (kachel?.dataset.clip && (taste.strg || taste.umschalt)) {
    setzeAuswahl(auswahlKlick(auswahlStand(), kachel.dataset.clip, taste, modell.clips));
    zeigeAuswahl();
    meldeAuswahl();
    // `fokusZurueck` und nicht `fokussiereGewaehlten`: Strg nimmt auch den letzten
    // Clip weg, und dann gibt es keinen Anker, auf den der Fokus ginge — er geht auf
    // die Fläche statt an dem abgewählten Clip zu hängen.
    setTimeout(fokusZurueck, 0);
    return;
  }

  // Strg auf leerer Fläche lässt die Auswahl stehen. Er ist der Anfang eines
  // ergänzenden Rahmens (siehe „Der Auswahlrahmen" am Dateiende); wer hier räumte,
  // hätte die Menge weggeworfen, bevor der Rahmen sie erweitern kann.
  if (!kachel && taste.strg) {
    setzeMarke(ziel?.takt, e.altKey, ziel?.spur);
    setTimeout(flaecheFokussieren, 0);
    return;
  }

  // Ein Zug auf einem bereits gewaehlten Clip behaelt die Menge.
  //
  // Und trotzdem darf ein Klick auf einen der gewaehlten auf ihn zusammenfallen.
  if (kachel?.dataset.clip && istGewaehlt(kachel.dataset.clip) && gewaehlt.size > 1) {
    spaeterNur = { id: kachel.dataset.clip, x: e.clientX, y: e.clientY, zeiger: e.pointerId };
    const klage = setzeMarke(ziel?.takt, e.altKey, ziel?.spur, false);
    if (klage) standZeile.hinweis = klage;
    else meldeAuswahl(` · ${stellenSatz()}`);
    setTimeout(fokussiereGewaehlten, 0);
    return;
  }

  // Der Kantengriff waehlt, versetzt die Marke aber nicht.
  //
  // Dasselbe Argument, mit dem Pegellinie und Blendengriff oben ganz aussteigen: Ein
  // Griff am Clip ist kein Klick in die Zeit.
  if (kachel?.dataset.clip && e.target instanceof Element
      && e.target.closest('.schnitt-clip-kante, .schnitt-clip-kante-links, .schnitt-clip-slip')) {
    waehleNur(kachel.dataset.clip);
    zeigeAuswahl();
    meldeAuswahl();
    setTimeout(fokussiereGewaehlten, 0);
    return;
  }

  waehle(kachel?.dataset.clip || null, ziel?.takt, e.altKey, ziel?.spur);
  // Der Fokus muss von Hand gesetzt werden, und zwar nach dem Ereignis.
  //
  // `ziehe()` ruft im `pointerdown` `e.preventDefault()` (ziehen.js), damit der
  // Browser beim Ziehen keinen Text markiert.
  setTimeout(kachel ? fokussiereGewaehlten : flaecheFokussieren, 0);
});

/**
 * Räumt weg, was der Browser markiert hat — die Notbremse gegen die zweite
 * Auswahl.
 *
 * Sie ist nicht überflüssig neben `user-select: none`. Eine Markierung,
 * die ausserhalb der Fläche begonnen hat (in der Bibliothekssäule, in der
 * Kopfleiste), lebt weiter, während man auf der Fläche zieht — und sie ist
 * genau das Blau, das dann neben der eigenen Auswahl steht.
 */
function loescheTextmarkierung() {
  const s = window.getSelection?.();
  if (s && !s.isCollapsed) s.removeAllRanges();
}

/**
 * Der aufgeschobene Zusammenfall der Auswahl — gemerkt im `pointerdown`,
 * eingeloest im `pointerup` desselben Zeigers. `null`, solange nichts
 * offen ist.
 *
 * @type {{id:string, x:number, y:number, zeiger:number}|null}
 */
let spaeterNur = null;

// Erst beim Loslassen faellt die Menge zusammen — und nur ohne Weg.
// Die Schwelle ist dieselbe, die den Rahmen vom Klick trennt: Wer 4 px
// gezogen hat, hat verschoben und nicht angeklickt.
window.addEventListener('pointerup', (e) => {
  const offen = spaeterNur;
  if (!offen || e.pointerId !== offen.zeiger) return;
  spaeterNur = null;
  if (Math.abs(e.clientX - offen.x) >= RAHMEN_SCHWELLE
    || Math.abs(e.clientY - offen.y) >= RAHMEN_SCHWELLE) return;
  waehleNur(offen.id);
  zeigeAuswahl();
  meldeAuswahl();
}, true);

/** Der Zettel verfaellt, wenn sein Zeiger die Geste verliert — oder das Fenster. */
function spaeterNurVerwerfen(zeiger) {
  if (spaeterNur && (zeiger === null || spaeterNur.zeiger === zeiger)) spaeterNur = null;
}
// Kein `lostpointercapture` hier: Ein Finger gibt sein implizites Capture an
// den Griff ab (siehe `beiVerlust` in `ziehen.js`), und das Ereignis waere
// dann ein Uebergabezeichen. Ein Zeiger, der das Capture verliert, laesst
// trotzdem irgendwo los — und `pointerup` kommt am Fenster immer an.
window.addEventListener('pointercancel', (e) => spaeterNurVerwerfen(e.pointerId), true);
window.addEventListener('blur', () => spaeterNurVerwerfen(null));
window.addEventListener('pagehide', () => spaeterNurVerwerfen(null));

/**
 * Sperrt die Textauswahl des Browsers — im Fangmodus, vor allen anderen.
 *
 *   - Eingabefelder bleiben unberuehrt.
 *   - Geraeumt wird immer, auch ueber einem Knopf: Eine Markierung, die
 *     woanders begonnen hat, gehoert weg, sobald man hier etwas anfasst.
 */
function textauswahlSperren(e) {
  if (e.button !== 0) return;
  if (!(e.target instanceof Element)) return;
  if (e.target.closest('input, textarea, select, [contenteditable]')) return;
  loescheTextmarkierung();
  gestenZeiger.add(e.pointerId);
  if (e.target.closest('button, [role="button"], a')) return;
  e.preventDefault();
}

/**
 * Das Ende einer Geste — im Fangmodus, also vor den Hoerern der
 * Elemente. Deren `ablegen` ruft `zeichne()`, und das soll wieder
 * zeichnen duerfen statt in den Nachholer zu wandern.
 *
 * Es endet die Geste dieses einen Zeigers — oder, mit `null`, jede: Der
 * Verlust des Fensters nimmt allen Zeigern ihren Ausgang.
 *
 * @param {number|null} zeiger `pointerId` der Geste, `null` fuer alle.
 */
function gesteEnde(zeiger) {
  if (zeiger === null) gestenZeiger.clear();
  else gestenZeiger.delete(zeiger);
  // Es laeuft noch eine, oder es gibt nichts nachzuholen.
  if (gestenZeiger.size > 0 || (!neubauOffen && !quellenBilderOffen.size)) return;
  // Nicht in diesem Zug nachzeichnen. Der `pointerup` ist noch unterwegs zu den
  // Hoerern der Elemente (die Auswahl der Flaeche, der Rahmen, andere Griffe); wer
  // jetzt `replaceChildren` ruft, haengt deren Ziel ab, bevor ihr eigenes
  // `pointerup` ankommt.
  setTimeout(() => {
    if (gesteLaeuftJetzt()) return;
    if (neubauOffen) zeichneSpuren();
    else if (quellenBilderOffen.size) darstellungAnfordern();
  }, 0);
}

for (const wo of [el.flaeche, document.getElementById('schnitt-band')]) {
  wo?.addEventListener('pointerdown', textauswahlSperren, true);
}
// Jede Geste endet am Zeiger, der sie begonnen hat — nicht an irgendeinem.
// Kein `lostpointercapture`: Bei einem Finger ist es ein Uebergabezeichen
// (siehe `beiVerlust` in `ziehen.js`), und `pointerup` bzw. `pointercancel`
// kommen am Fenster immer an.
window.addEventListener('pointerup', (e) => gesteEnde(e.pointerId), true);
window.addEventListener('pointercancel', (e) => gesteEnde(e.pointerId), true);
// Verliert das Fenster den Fokus oder verlaesst die Seite, hat keine Geste
// mehr einen Zeiger, der sie beenden koennte. `blur` ohne Fangmodus: Mit ihm
// kaemen auch die `blur` jedes Eingabefeldes hier an.
window.addEventListener('blur', () => gesteEnde(null));
window.addEventListener('pagehide', () => gesteEnde(null));

/**
 * Gibt der Fläche selbst den Tastaturfokus.
 *
 * `preventScroll`, weil die Fläche waagerecht rollt: Ohne den Zusatz zöge
 * Chrome sie beim Fokussieren an den linken Rand zurück, und der Ausschnitt
 * spränge nach jedem Klick ins Leere.
 */
function flaecheFokussieren() {
  if (!el.spuren) return;
  if (document.activeElement === el.spuren) return;
  el.spuren.focus({ preventScroll: true });
}

/**
 * Sagt in der Standzeile, was gewählt ist. Eine Zeile, keine Sprechblase.
 *
 * Und wenn ein gewählter Clip einen Pegel über der Skala des Reglers hat, sagt sie es:
 * Die Linie im Clip steht dann ganz oben und sieht aus wie jeder Clip mit +6 dB — die Zahl
 * steht nirgends im Bild, solange niemand die Klappe öffnet.
 */
function meldeAuswahl(anhang = '') {
  let text = auswahlZaehlText(auswahlStand(), modell.clips) + anhang;
  const ueber = modell.clips.filter((c) => istGewaehlt(c.id) && clipUeberSkala(c));
  if (ueber.length === 1) text += ` · Pegel ${clipPegelText(ueber[0])}`;
  else if (ueber.length > 1) text += ` · ${ueber.length} davon mit Pegel über der Skala`;
  // Ein Clip, der zu schmal zum Anfassen ist, nennt den Weg: „Zoom auf die Auswahl“ (Umschalt+Z) holt ihn groß ins Bild. Der Satz steht,
  // solange ein Hinweis steht; der Knopf (↔ an der Zeitachse) trägt es dauerhaft als Rand.
  const kurz = kurzGewaehltBreitePx();
  if (kurz > 0) text += ` · nur ${kurz} px breit: „Zoom auf die Auswahl“ (↔ an der Zeitachse, Umschalt+Z) holt ihn groß ins Bild`;
  standZeile.hinweis = text;
}

/**
 * Wie viele Pixel breit der schmalste gewählte Clip gezeichnet ist — wenn er unter `KURZ_BREITE_PX` liegt, sonst 0.
 *
 * Die Schwelle ist die der Griffe.
 */
const KURZ_BREITE_PX = 40;
function kurzGewaehltBreitePx() {
  const px = taktBreite();
  let schmalste = Infinity;
  for (const c of modell.clips) {
    if (!istGewaehlt(c.id)) continue;
    const b = c.laengeTakte * px;
    if (b < schmalste) schmalste = b;
  }
  return schmalste < KURZ_BREITE_PX ? Math.max(1, Math.round(schmalste)) : 0;
}

/**
 * Setzt den Fokus auf die gewählte Kachel — wenn es sie noch gibt.
 *
 * Sucht sie über `data-clip` neu, statt eine Referenz festzuhalten: Zwischen dem Klick und diesem Aufruf kann
 * `zeichne()` gelaufen sein und alle Kacheln ersetzt haben.
 *
 * Der Fokus rollt die Fläche nicht.
 *
 * @param {boolean} [insBild] Die Kachel dabei ins Bild rollen — für den einen Fall, in dem die Fläche sagt
 * „der liegt schon dort“ und ihn zeigen soll.
 */
function fokussiereGewaehlten(insBild = false) {
  const anker = ersterGewaehlter();
  if (!anker) return;
  const kachel = el.spuren?.querySelector(`.schnitt-clip[data-clip="${anker}"]`);
  if (kachel && document.activeElement !== kachel) kachel.focus({ preventScroll: !insBild });
}

/**
 * Gibt den Fokus dorthin zurueck, wo die Tasten dieser Flaeche wirken.
 *
 * Kein `blur()`: Damit ist der Fokusring weg, die Tabulatorkette faengt oben
 * wieder an, und der `focusin`-Hoerer der Flaeche, der beim Tabben die Kachel
 * waehlt, bekommt nichts mehr.
 */
function fokusZurueck() {
  if (ersterGewaehlter()) fokussiereGewaehlten();
  else flaecheFokussieren();
}

/**
 * Teilt an der Marke - exakt an ihrem Sample, im eingestellten Wirkbereich.
 *
 * Ohne zweites Rasten. Die Marke steht schon dort, wo sie stehen soll; ein
 * Raster hier fienge ein bewusst freigesetztes Alt-Klick-Ziel wieder ein.
 */
function teileGewaehlten() {
  if (marke === null) {
    standZeile.hinweis = 'Keine Einfügestelle — erst in eine Spur oder ins Lineal klicken';
    return;
  }
  schnittAusfuehren(planAnMarke(`c${Date.now().toString(36)}m`), `bei ${markeText(marke)}`);
}

/**
 * Die Marke in Worten: Takt.Zaehlzeit, Sekunde, Samplenummer.
 *
 * Drei Einheiten, und jede beantwortet eine andere Frage. Takt und Zaehlzeit
 * sagen, wo man musikalisch ist; die Sekunde ist, was eine Uhr zeigt; die
 * Samplenummer ist die, an der die Engine wirklich schneidet
 * (`schnitt.rs::lage_in_samples`).
 */
function markeText(takt) {
  const ganz = Math.floor(takt + 1e-9);
  const zaehl = Math.floor((takt - ganz) * SCHLAEGE_JE_TAKT + 1e-9) + 1;
  const s = takteInSekunden(takt, modell);
  if (!Number.isFinite(s)) return `${ganz + 1}.${zaehl}`;
  const sek = `${s.toFixed(3).replace('.', ',')} s`;
  const smp = kopf.rate > 0 ? ` · #${Math.round(s * kopf.rate)}` : '';
  return `${ganz + 1}.${zaehl} · ${sek}${smp}`;
}

/**
 * Liest eine getippte Stelle.
 *
 * Drei Schreibweisen, und jede ist eindeutig: `3.2` ist Takt.Zaehlzeit,
 * `4,125` oder `4.125s` sind Sekunden, `#198000` ist eine Samplenummer.
 * Der Punkt gehoert damit dem Takt und das Komma der Sekunde - dieselbe
 * Trennung, die die Anzeige daneben schon macht.
 */
function leseStelle(wort) {
  const w = String(wort ?? '').trim().replace(/\s+/g, '');
  if (!w) return null;
  if (w.startsWith('#')) {
    const n = Number(w.slice(1));
    if (!Number.isFinite(n) || n < 0 || kopf.rate <= 0) return null;
    return sekundenInTakte(n / kopf.rate, modell);
  }
  if (/s$/i.test(w) || w.includes(',')) {
    const n = Number(w.replace(/s$/i, '').replace(',', '.'));
    if (!Number.isFinite(n) || n < 0) return null;
    return sekundenInTakte(n, modell);
  }
  const teile = /^(\d+)(?:\.(\d+))?$/.exec(w);
  if (!teile) return null;
  const takt = Number(teile[1]) - 1;
  const zaehl = teile[2] === undefined ? 0 : Number(teile[2]) - 1;
  if (!(takt >= 0) || !(zaehl >= 0) || zaehl >= SCHLAEGE_JE_TAKT) return null;
  return takt + zaehl / SCHLAEGE_JE_TAKT;
}

/**
 * Die Marke als Zahl in der Kopfleiste - immer, nicht nur nach dem Klick.
 *
 * Mit dem Strich allein laesst sich eine Stelle nicht praezise setzen. Ein Strich
 * auf einem Schirm ist auf ein Pixel genau, und ein Pixel sind bei „weit" 400
 * Samples.
 */
function zeigeMarkenStand() {
  const knopf = el.markeStand;
  if (!knopf) return;
  if (marke === null) {
    knopf.hidden = true;
    return;
  }
  knopf.hidden = false;
  const klage = warumKeinSchnitt();
  const wo = markeText(marke);
  knopf.textContent = wo;
  // Kürzt die Leiste den Text, steht er ganz im `aria-label` und beim Überfahren oder Antabben in der Fußzeile (Hörer
  // gleich unter dieser Funktion).
  knopf.dataset.geht = String(!klage);
  knopf.setAttribute('aria-label', klage
    ? `Einfügestelle bei ${wo}: ${klage}. Klick gibt die Stelle als Zahl ein.`
    : `Einfügestelle bei ${wo} — wo abgespielt, eingefügt und geteilt wird. Klick gibt die Stelle `
      + 'als Zahl ein: 3.2, 4,125 s oder #198000.');
}

// Der volle Text der Marke in der Fußzeile, solange der Zeiger oder der Fokus auf ihrem Knopf steht — flüchtig, wie die
// Hinweise des Werkzeugbands: Beim Verlassen kommt zurück, was dastand.
if (el.markeStand) {
  const sagen = () => {
    if (marke !== null) standZeile.fluechtig(`Einfügestelle bei ${markeText(marke)} — ein Klick gibt die Stelle als Zahl ein`);
  };
  const schweigen = () => standZeile.fluechtig(null);
  el.markeStand.addEventListener('pointermove', sagen);
  el.markeStand.addEventListener('focus', sagen);
  el.markeStand.addEventListener('pointerleave', schweigen);
  el.markeStand.addEventListener('blur', schweigen);
}

/**
 * Die Stelle von Hand eintippen - an Ort und Stelle, kein Dialog.
 *
 * Kein `prompt()`, aus demselben Grund wie bei `benenneMarke`: Ein
 * fremdes Fenster nimmt der Seite den Fokus und laesst sich nicht messen.
 */
function markeStandEingabe() {
  const knopf = el.markeStand;
  const feld = el.markeFeld;
  if (!knopf || !feld || marke === null) return;
  const ganz = Math.floor(marke + 1e-9);
  const zaehl = Math.floor((marke - ganz) * SCHLAEGE_JE_TAKT + 1e-9) + 1;
  feld.value = `${ganz + 1}.${zaehl}`;
  knopf.hidden = true;
  feld.hidden = false;
  feld.focus();
  feld.select();
  let fertig = false;
  const schliessen = (uebernehmen) => {
    if (fertig) return;
    fertig = true;
    feld.hidden = true;
    knopf.hidden = false;
    if (uebernehmen) {
      const t = leseStelle(feld.value);
      if (t === null) {
        standZeile.hinweis = 'Das ist keine Stelle — 3.2 ist Takt.Zaehlzeit, 4,125 sind Sekunden, #198000 ein Sample';
      } else {
        setzeMarke(Math.min(TAKTE_MAX, Math.max(0, t)), true, markeSpur, false);
        standZeile.hinweis = `${stellenSatz()} · ${markeText(marke)}`;
      }
    }
    zeigeMarkenStand();
    knopf.focus();
  };
  feld.onkeydown = (e) => {
    if (e.key === 'Enter') { e.preventDefault(); schliessen(true); }
    else if (e.key === 'Escape') { e.preventDefault(); schliessen(false); }
  };
  feld.onblur = () => schliessen(true);
}

el.markeStand?.addEventListener('click', markeStandEingabe);

/**
 * Der Zettel, der waehrend des Zugs an der Marke haengt.
 *
 * Kein `title`, aus demselben Grund wie bei den Blendengriffen: Ein
 * Tooltip erscheint erst, wenn der Zeiger eine Sekunde stillsteht - beim
 * Ziehen steht er nie still.
 */
function zeigeMarkenZug(takt) {
  if (!el.markeZug) {
    el.markeZug = document.createElement('div');
    el.markeZug.className = 'schnitt-marke-zug';
    el.markeZug.setAttribute('aria-hidden', 'true');
    document.body.append(el.markeZug);
  }
  el.markeZug.textContent = markeText(takt);
  const strich = el.spuren?.querySelector('.schnitt-marke');
  const r = strich?.getBoundingClientRect();
  if (!r) return;
  el.markeZug.style.left = `${Math.round(r.left)}px`;
  el.markeZug.style.top = `${Math.round(r.top) - 26}px`;
}

function markenZugWeg() {
  el.markeZug?.remove();
  el.markeZug = null;
}

/**
 * Macht den Griff der Marke ziehbar - `ziehe()` wie jeder andere Griff.
 *
 * Alt hebt das Rasten auf, genau wie beim Setzen per Klick und beim Ablegen
 * aus der Bibliothek. Der Wert kommt dabei aus dem Zeigerereignis und nicht aus
 * einer eigenen Tastenbuchhaltung.
 */
function machMarkeZiehbar(griff) {
  ziehe(griff, {
    aktiv: () => marke !== null,
    einheit: 1,
    rollen: flaecheRollen({ senkrecht: false }),
    lies: () => ({ takt: marke ?? 0 }),
    bewege: (p, dx, dy, e) => {
      const frei = !!(e && e.altKey);
      const roh = Math.max(0, p.takt + dx / taktBreite());
      return {
        takt: frei
          ? raste(roh, 0)
          : rasteAuf(roh, magnete, schnappstellen(modell, magnete)),
      };
    },
    vorschau: (p, laeuft) => {
      marke = p.takt;
      zeigeAuswahl();
      if (laeuft) zeigeMarkenZug(p.takt);
      else markenZugWeg();
    },
    ablegen: (p) => {
      markenZugWeg();
      // `true`: Der Wert ist beim Bewegen schon gerastet worden; ein zweites Rasten hier faenge ein freies Ziel
      // wieder ein. Die Bahn, in der man den Griff fasst, wird die Zielspur: Der Griff liegt in jeder Bahn, und
      // der Druck der Fläche steigt bei ihm aus - ohne diese Zeile liesse sich die Zielspur an der Linie nicht
      // wechseln.
      const bahnSpur = Number(griff.closest('.schnitt-spur')?.dataset.spur);
      setzeMarke(p.takt, true, Number.isFinite(bahnSpur) ? bahnSpur : markeSpur, false);
      standZeile.hinweis = `${stellenSatz()} · ${markeText(marke)}`;
    },
  });
}

/**
 * Die Marke um einen Schritt - Pfeil ohne Alt.
 *
 * Drei Schrittweiten, und jede hat einen Grund: Der blosse Pfeil geht auf
 * die eingestellte Rasterstufe (das, was man sieht), Strg auf ein
 * Sechzehntel unabhaengig davon (die feinste musikalische Stufe), Umschalt
 * auf ein Sample (die feinste, die es gibt).
 *
 * Gerechnet wird in Samples und nicht in Takten, sobald es um ein
 * Sample geht: Ein Taktbruchteil hin und zurueck gerundet landet sonst auf
 * der Nachbarnummer, und der Schritt waere mal 0 und mal 2.
 */
function rueckeMarke(richtung, e) {
  if (marke === null) {
    standZeile.hinweis = 'Keine Einfügestelle — erst in eine Spur oder ins Lineal klicken';
    return;
  }
  let ziel;
  if (e.shiftKey) {
    if (kopf.rate <= 0) {
      standZeile.hinweis = 'Ohne Verbindung zur Engine gibt es keine Abtastrate';
      return;
    }
    const jetzt = Math.round(takteInSekunden(marke, modell) * kopf.rate);
    ziel = sekundenInTakte(Math.max(0, jetzt + richtung) / kopf.rate, modell);
  } else {
    const stufe = e.ctrlKey ? RASTER_FEIN : (rasterStufe(magnete) || RASTER_FEIN);
    const schritt = 1 / stufe;
    ziel = richtung > 0
      ? Math.floor(marke / schritt + 1e-6) * schritt + schritt
      : Math.ceil(marke / schritt - 1e-6) * schritt - schritt;
  }
  setzeMarke(Math.max(0, ziel), true, markeSpur, false);
  standZeile.hinweis = `${stellenSatz()} · ${markeText(marke)}`;
}

/**
 * Den Abspielkopf um einen Schritt - Pfeil MIT Alt.
 *
 * Wer die Stelle sucht, an der geschnitten wird, rueckt die Marke - der Kopf sagt
 * nur, was man hoert.
 */
function rueckeKopf(richtung, e) {
  if (!kopf.geladen && marke === null) return;
  // Im Stand ist der Kopf die Einfügestelle: Von ihr aus wird gerückt, nicht vom Kopf der Engine, der nach einem
  // Klick in eine Spur noch woanders stehen kann. Im Lauf rückt die Wiedergabe von dort, wo sie ist.
  const von = zeigerTakt();
  if (e.ctrlKey) {
    springe(naechsteKante(von, richtung));
    return;
  }
  const stufe = rasterStufe(magnete) || RASTER_FEIN;
  const schritt = e.shiftKey ? 1 : 1 / stufe;
  const ziel = richtung > 0
    ? Math.floor(von / schritt + 1e-6) * schritt + schritt
    : Math.ceil(von / schritt - 1e-6) * schritt - schritt;
  springe(Math.max(0, ziel));
}

/**
 * Wo der Zeiger steht, den man hört oder sähe: im Lauf der Abspielkopf, im Stand die Einfügestelle. Für alles, was
 * „von hier aus“ rechnet (Alt+Pfeil, Vorlauf).
 */
function zeigerTakt() {
  if (kopf.laeuft || marke === null) return kopf.takt;
  return marke;
}

/** Nimmt die gewählten Clips weg — die Ziele sind `zielIds()`, wie bei jedem Befehl. */
function loescheGewaehlten() {
  const ids = zielIds();
  if (!ids.length) return;
  for (const id of ids) modell = clipWeg(modell, id);
  leereAuswahl();
  zeichne();
  zeigeAuswahl();
  schreibeSpeicher();
}

// Die Klickhoerer von `teilen` und `loeschen` stehen in der Ruesttabelle am
// Dateiende - wie die der zwanzig anderen Verben.

// ── Die zwei Zahlenfelder für die Blenden ────────────────────────────
//
// Warum es sie neben den Griffen überhaupt gibt. Ziehen trifft einen Wert
// ungefähr; ein Profi setzt eine Blende gelegentlich exakt auf einen Takt, und
// dafür ist die Maus das falsche Werkzeug.
const blendeFelder = {};
/** Die beiden Auswahlfelder für die Kurvenform. */
const blendeKurven = {};
/** Der Kasten um beide Paare — er verschwindet ohne gewählten Clip. */
let blendeKasten = null;

(function baueBlendenFelder() {
  // Ins Werkzeugband, nicht in die Kopfleiste. Im Band sind sie ganz weg,
  // solange kein Clip gewählt ist.
  const gruppe = document.getElementById('schnitt-band-blende');
  if (!gruppe) return;
  // Eine Zeile je Kante: das ganze Wort, die Zahl in Takten mit ihrer Einheit, die Kurve.
  const kasten = document.createElement('div');
  kasten.className = 'schnitt-blende-feld';
  kasten.setAttribute('role', 'group');
  kasten.setAttribute('aria-label', 'Blenden des gewählten Clips, in Takten');
  // Leer ist der Vorgabezustand, und er wird hier gesetzt. `zeigeBlendenFelder`
  // setzt ihn auch — aber das läuft erst beim ersten `zeigeAuswahl()`, und auf einer
  // leeren Fläche klickt niemand einen Clip an.
  kasten.dataset.leer = 'ja';
  blendeKasten = kasten;
  gruppe.append(kasten);

  for (const seite of ['ein', 'aus']) {
    const wort = seite === 'ein' ? 'Einblende' : 'Ausblende';
    const feld = document.createElement('input');
    feld.type = 'number';
    feld.id = `schnitt-blende-${seite}`;
    feld.className = 'schnitt-blende-zahl';
    feld.min = '0';
    // Ein Sechzehntel — genau die Stufe, in der auch der Griff läuft und
    // die das Modell exakt speichert.
    feld.step = String(1 / RASTER_FEIN);
    feld.disabled = true;
    feld.setAttribute('aria-label', `${wort} des gewählten Clips, in Takten`);
    // `change` und nicht `input`. Wer „0,5" tippt, tippt unterwegs „0" — auf
    // `input` liefe die Blende zweimal auf einen Wert, den niemand gemeint hat.
    feld.addEventListener('change', () => blendeFeldUebernehmen(seite));
    // Eine Zeile je Kante: das Wort, die Zahl mit ihrer Einheit, die Kurve.
    const zeile = document.createElement('div');
    zeile.className = 'insp-blende-zeile';
    const bez = document.createElement('span');
    bez.className = 'insp-bez';
    bez.setAttribute('aria-hidden', 'true');
    bez.textContent = wort;
    const zahlfeld = document.createElement('span');
    zahlfeld.className = 'insp-zahlfeld';
    const einheit = document.createElement('span');
    einheit.className = 'insp-einheit';
    einheit.setAttribute('aria-hidden', 'true');
    einheit.textContent = 'Takt';
    zahlfeld.append(feld, einheit);
    blendeFelder[seite] = feld;

    // Die Kurvenwahl je Kante — ein `select` neben dem Zahlenfeld.
    const wahl = document.createElement('select');
    wahl.id = `schnitt-kurve-${seite}`;
    wahl.className = 'schnitt-blende-kurve';
    wahl.disabled = true;
    wahl.setAttribute('aria-label', `Kurve der ${wort} des gewählten Clips`);
    // Der erste Eintrag ist der Ruhezustand, und er heisst „auto". Ein
    // `select` ohne ihn hätte einen Weg zu einer festen Kurve und keinen
    // zurück — und die Vorgabe hängt davon ab, ob die Kante überlappt ist.
    for (const [wert, text] of [
      [KURVE_AUTO, 'auto'],
      ...KURVEN.map((k) => [k, { linear: 'linear', equalPower: 'gleiche Leistung', sKurve: 'S-Kurve' }[k]]),
    ]) {
      const o = document.createElement('option');
      o.value = wert;
      o.textContent = text;
      wahl.append(o);
    }
    wahl.addEventListener('change', () => kurveUebernehmen(seite));
    blendeKurven[seite] = wahl;
    zeile.append(bez, zahlfeld, wahl);
    kasten.append(zeile);
  }
}());

/** Übernimmt die gewählte Kurve — oder sagt, dass es sie nicht gibt. */
function kurveUebernehmen(seite) {
  const c = modell.clips.find((k) => k.id === ersterGewaehlter()) || null;
  if (!c) return;
  const versuch = clipKurve(modell, c.id, seite, blendeKurven[seite].value);
  if (!versuch) {
    // `clipKurve` weist ab, statt zu heilen. Hier kann das nur ein Wert
    // sein, den niemand über dieses Feld gewählt haben kann — also
    // melden und den Stand zurückholen, nicht schweigen.
    standZeile.hinweis = `Kurve "${blendeKurven[seite].value}" gibt es nicht`;
    zeigeBlendenFelder();
    return;
  }
  modell = versuch;
  zeichne();
  zeigeAuswahl();
  schreibeSpeicher();
}

/** Setzt die Felder auf den gewählten Clip — oder nimmt die Gruppe weg. */
function zeigeBlendenFelder() {
  const c = modell.clips.find((k) => k.id === ersterGewaehlter()) || null;
  const f = c ? wirksameFades(modell, c.id) : null;
  // Ohne Clip ist die Gruppe Weg, nicht grau.
  //
  // `data-leer` und nicht `[hidden]`: Das Attribut ist nur `display: none` mit der
  // schwächsten Spezifität im Haus, und jede Klassenregel schlägt es.
  if (blendeKasten) blendeKasten.dataset.leer = c ? 'nein' : 'ja';
  for (const seite of ['ein', 'aus']) {
    const feld = blendeFelder[seite];
    if (!feld) continue;
    // Auch das Zahlenfeld schweigt an einer überlappten Kante, aus
    // demselben Grund wie der Griff daneben: Dort bestimmt die
    // Überlappung, und ein Feld, dessen Wert nicht klingt, wäre eine
    // Attrappe mit Tastatur. Es zeigt stattdessen die Länge der
    // Überblendung — die Auskunft stimmt, nur stellen lässt sie sich hier
    // nicht.
    const gesperrt = f && f[`${seite}Kante`] === 'ueberlappt';
    feld.disabled = !c || Boolean(gesperrt);
    feld.setAttribute('aria-label', gesperrt
      ? 'Hier ueberlappt der Nachbar - die Ueberblendung ergibt sich aus der Lage'
      : (f ? blendeAnzeige(f[`${seite}Takte`], modell, seite === 'ein' ? c.startTakt : c.startTakt + c.laengeTakte - f[`${seite}Takte`]) : ''));
    // Leer und nicht 0, solange nichts gewählt ist: Eine 0 wäre eine
    // Auskunft über einen Clip, den es gerade nicht gibt.
    feld.value = f ? String(f[`${seite}Takte`]) : '';
    feld.max = c ? String(c.laengeTakte) : '';

    // Die Kurvenwahl bleibt an einer überlappten Kante offen — anders als das
    // Zahlenfeld daneben, und das ist kein Widerspruch. Die *Länge* der Überblendung
    // ergibt sich aus der Lage, ihre *Form* nicht: Die steht in der `einblendKurve`
    // des späteren Clips, und das ist an der Einblendkante genau dieses Feld.
    const wahl = blendeKurven[seite];
    if (!wahl) continue;
    const fremd = Boolean(gesperrt) && seite === 'aus';
    wahl.disabled = !c || fremd;
    wahl.value = fremd
      ? (f[`${seite}Art`] || KURVE_AUTO)
      : (c ? (c[`${seite}blendKurve`] ?? KURVE_AUTO) : KURVE_AUTO);
    wahl.setAttribute('aria-label', fremd
      ? 'Die Form dieser Ueberblendung gehoert dem spaeteren Clip - dort ist sie zu stellen'
      : `Kurve der ${seite === 'ein' ? 'Einblende' : 'Ausblende'}`
        + (gesperrt ? ' - sie gilt fuer beide Seiten der Ueberblendung' : ''));
  }
}

/** Übernimmt, was im Feld steht — und sagt, wenn es nicht passt. */
function blendeFeldUebernehmen(seite) {
  const c = modell.clips.find((k) => k.id === ersterGewaehlter()) || null;
  if (!c) return;
  const wunsch = raste(Number(blendeFelder[seite].value), RASTER_FEIN);
  const ein = seite === 'ein' ? wunsch : c.einblendTakte;
  const aus = seite === 'aus' ? wunsch : c.ausblendTakte;
  const versuch = clipBlende(modell, c.id, ein, aus);
  if (!versuch) {
    // Nicht schweigen und nicht heimlich klemmen. `clipBlende` weist
    // ab, was nicht passt; ein stillschweigend gestutzter Wert sähe aus,
    // als hätte es geklappt.
    standZeile.hinweis = `${ein} + ${aus} Takte Blende passen nicht in `
      + `${c.laengeTakte} Takte`;
    zeigeBlendenFelder();
    return;
  }
  modell = versuch;
  zeichne();
  zeigeAuswahl();
  schreibeSpeicher();
}

/**
 * Die Clips, die im Dokument stehen und nicht klingen, weil die Engine sie nicht rechnet — mit Namen und Grund.
 * Heute nur einer: ein Clip hinter Takt 4096, den die Engine mit `ZuLang` für die ganze Fläche abweist. Export und
 * Abspielkopf sagen es, statt ihn still wegzulassen.
 */
function klangLuecken() {
  return durchgereichteFuerKlang(modell).fehlen;
}

/** Der Satz zu den Clips ohne Klang: einer mit Namen, mehrere gezählt und der erste genannt. */
function klangLueckenSatz(luecken) {
  const erster = luecken[0];
  return luecken.length === 1
    ? `Die Fläche trägt den Clip „${erster.name}“ (${erster.grund}), den die Engine nicht rechnen kann`
    : `Die Fläche trägt ${luecken.length} Clips, die die Engine nicht rechnen kann (zuerst „${erster.name}“: ${erster.grund})`;
}

/**
 * Was die Engine von der Fläche liest — für den Bounce und den Abspielkopf.
 * Eine Übersetzung, zwei Abnehmer: Ein Feld, das nur einer bekäme, wäre
 * eine zweite Wahrheit über dieselbe Fläche.
 */
function nutzlast(ohneHand = false) {
  // Auch, was die Fläche nur hält, klingt — soweit die Engine es rechnet. Die Engine mischt jeden Clip der Liste (ihr Auftrag
  // kennt keine Lageprüfung); `durchgereichteFuerKlang` gibt sie durch dieselbe Zeile wie jeden sichtbaren Clip.
  const clips = [...modell.clips, ...durchgereichteFuerKlang(modell).klingen].map((c) => ({
    pfad: c.pfad,
    startTakt: c.startTakt,
    laengeTakte: c.laengeTakte,
    quelleStartS: c.quelleStartS ?? 0,
    // Polarität und Zeitlage: die Engine liest beide.
    polaritaet: c.polaritaet === true,
    stumm: c.stumm === true,
    versatzMs: c.versatzMs ?? 0,
    // Die Tonhöhe geht an jedem Clip hinaus, auch bei 0: Die Engine erkennt eine neutrale Naht
    // daran, dass beide Nachbarn ihre Behandlung beschreiben — fehlt das Feld an einem, ist die Naht
    // unbekannt, und jede Clipkante behält ihre 5-ms-Hülle (das Pegelloch von −25 dB beim blossen
    // Teilen). Der Schalter ist das Feld selbst; ein Teil der Clips mit Feld, der Rest ohne, ergäbe an
    // der Grenze genau die unbekannte Naht.
    tonhoeheHalbtoene: c.tonhoeheHalbtoene ?? 0,
    tonhoeheModus: c.tonhoeheModus ?? 'geschwindigkeit',
    // Das Modell hält Dezibel, der Draht hält den linearen Faktor.
    //
    // Ein zweites Pegelfeld daneben wäre eine zweite Wahrheit über denselben Wert; das
    // Feld zu entfernen wäre bei `deny_unknown_fields` ein Bruch und müsste die
    // Protokollversion heben.
    gain: clipGain(c),
    spur: c.spur,
    // In Takten, wie im Modell — hier wird nichts umgerechnet. Der Bounce kennt
    // das Tempo der Fläche und macht daraus Samples (`schnitt::huellkanten`).
    einblendTakte: c.einblendTakte ?? 0,
    ausblendTakte: c.ausblendTakte ?? 0,
    // Der Tempo-Angleich als Zahl, nicht als Schalter.
    //
    // Das Modell haelt `warp` als Wahrheitswert; die Engine bekommt den fertigen
    // Faktor.
    dehnung: clipDehnung(c, modell),
    ...warpAktiveFelder(c),
    // `null` und nicht der leere String. Im Modell heisst „nicht gewählt"
    // `KURVE_AUTO`, also `''`; auf dem Draht ist das `Option<Kurve>`, und ein leerer
    // String wäre dort ein *unbekannter Kurvenname* und damit ein abgewiesener
    // Auftrag.
    einblendKurve: c.einblendKurve || null,
    ausblendKurve: c.ausblendKurve || null,
  }));
  // Nur, was die Engine liest. Name und Farbe sind Ansicht und haben
  // im Auftrag nichts zu suchen.
  const spuren = modell.spuren.map((s, i) => {
    const fahrt = s.eingefroren === true ? null : automationFahrt(i);
    const hand = ohneHand || !fahrt ? null : automationHand(i);
    return {
      stumm: s.stumm === true,
      solo: s.solo === true,
      db: s.db,
      pan: s.pan,
      kette: s.kette,
      ...(s.eingefroren === true ? { eingefroren: true } : {}),
      ...(fahrt ? { pegelBahn: fahrt } : {}),
      ...(hand ? { pegelHand: hand } : {}),
    };
  });
  return { clips, spuren };
}

/**
 * Schickt die Fläche zum Rendern.
 *
 * Der Name kommt aus der Uhr, nicht aus einem Feld. Ein Namensfeld wäre ein
 * zweites Bedienelement für etwas, das man beim ersten Mal noch nicht weiss; die
 * Datei heisst nach dem Zeitpunkt und lässt sich im Explorer umbenennen.
 *
 * @param {object} [umfang]
 */

/** Ein benannter Master wird einmal von der Engine aufgelöst, nicht bei jedem Export neu. */
let masterAnfrage=null;
const masterBasis=()=>JSON.stringify([projektStand(),modell.tempo,modell.tempoKarte,modell.masterDb]);
async function masterStandUebernehmen(art,name) {
  if(masterAnfrage)throw Error('Ein Masterstand wird bereits vorbereitet.');
  if(!name?.trim())throw Error('Dem Masterstand zuerst einen Namen geben.');
  let auswahl={art:'aktuellesPult'};
  if(art==='projektmaster'){
    const p=await sichereProjektStand();
    auswahl={art,projekt:p.name,erwarteteRevision:p.revision,tempoBpm:modell.tempo};
  }
  const basis=masterBasis(),id=naechsteId++;
  const auftrag=await new Promise((resolve,reject)=>{
    const timer=setTimeout(()=>{if(masterAnfrage?.id===id){masterAnfrage=null;reject(Error('Keine Antwort auf den Masterstand. Erneut übernehmen.'));}},15000);
    masterAnfrage={id,basis,resolve,reject,timer};
    if((sendeAnEngine?.(schnittMasterAuftrag(id,name.trim(),auswahl))??false)===false){
      clearTimeout(timer);masterAnfrage=null;reject(Error('Masterstand nicht gesendet · Verbindung fehlt.'));
    }
  });
  if(masterBasis()!==basis)throw Error('Die Fläche wurde inzwischen geändert. Den Masterstand erneut übernehmen.');
  if(!masterAuftragGueltig(auftrag))throw Error('Die Engine lieferte keinen vollständigen Masterstand.');
  aendere({...modell,renderMaster:JSON.parse(JSON.stringify(auftrag))});
  return auftrag;
}
function masterAntwort(e) {
  if(!masterAnfrage||e.id!==masterAnfrage.id)return false;
  if(e.type!==Ereignis.FEHLER&&e.type!=='schnittMasterAuftrag')return false;
  const a=masterAnfrage;masterAnfrage=null;clearTimeout(a.timer);
  if(e.type===Ereignis.FEHLER)a.reject(Error(e.message||'Masterstand abgewiesen.'));
  else a.resolve(e.auftrag);
  return true;
}
function klangStandFelder(basis = projektStand()) {
  return kanonischerKlangstand(basis,schreiben(modell),()=>modell.spuren.flatMap((s,i)=>{
    if(s.eingefroren===true||!automationFahrt(i))return [];
    const hand=automationHand(i);
    return hand?[{spur:i,hand}]:[];
  }));
}

const exportBindung = vorhoerBindung();
let exportDecks = [];
/** Der Ausgang ist vergeben: Es läuft oder nimmt etwas auf, auch in einem stummen Takt, oder die Summe klingt noch (Ausklang, Mikrofon). */
let ausgangBelegt = false, liefSchon = false, vorschauBis = 0;
/** Startet etwas, weicht die Hörprobe der Stimme: Sie läuft im Kreis und hielte den Ausgang sonst fest. */
function ausgangLesen(status) {
  const laeuft = spieltEtwas(status);
  if (laeuft && !liefSchon) stimmeWeicht();
  liefSchon = laeuft;
  // Die Spitze misst auch eine Vorschau mit und fällt mit 300 ms: Was kurz nach ihr noch ausschlägt, ist sie selbst.
  const jetzt = performance.now();
  if (status.audio?.dateivorschau?.ausgabeAktiv) vorschauBis = jetzt + 2000;
  ausgangBelegt = laeuft || (status.master?.spitze > 0.001 && jetzt > vorschauBis);
}
const exportDeckWarten = new Map();
function exportKlangauftrag(umfang, klangFelder, clips, spuren, masterFelder) {
  return {tempo:modell.tempo, clips, spuren, quellen:clips.map(c=>quelleStand(c.pfad).fassung), masterDb:masterFelder.masterDb,
    masterAuftrag:masterFelder.masterAuftrag ?? null, klangFelder, tempoKarte:modell.tempoKarte ?? null,
    bereich:umfang.bereich ?? null, fahne:umfang.fahne === true, ziel:umfang.ziel ?? 'schnittmix'};
}
function vorhoerenSchicken(umfang={}) {
  if(!automationBereit())return {grund:'Die Pegelbahnen werden noch geladen.'};
  const l=klangLuecken();if(l.length)return {grund:klangLueckenSatz(l)};
  try {
    const klangFelder=klangStandFelder();
    if(!modell.clips.length&&!klangFelder.kanonisch)return {grund:'Die Fläche ist leer.'};
    const {clips,spuren}=nutzlast(),m=masterRenderFelder(modell,umfang.ziel);
    const name=m.masterAuftrag?.name||'Schnittmix';
    const antwort = dateivorschau.starten(id=>({...schnittVorhoeren(id,name,modell.tempo,clips,spuren,m.masterDb,{
      bereich:umfang.bereich??null,fahne:umfang.fahne===true,...(modell.tempoKarte?{tempoKarte:modell.tempoKarte}:{}),
      ...(m.masterAuftrag?{masterAuftrag:m.masterAuftrag}:{}),
    }),...klangFelder}),name);
    if (!antwort?.grund) exportBindung.merke(exportKlangauftrag(umfang,klangFelder,clips,spuren,m));
    return antwort;
  } catch(e){return {grund:e.message};}
}

/**
 * Der Vorgabename eines Exports: `schnitt-<Datum>-<Uhrzeit bis zur Sekunde>`, bei Bedarf mit einem Zähler.
 *
 * Ein gestarteter Export trägt seinen Namen darum in `exportName.vergeben` ein (`rendernSchicken`); steht der Vorschlag
 * dort schon, hängt ein Zähler an: `…-2`, `…-3`. Die Menge hängt an der Funktion statt an einer Modulvariablen, weil die
 * Modelltests diese Funktion wörtlich aus dem Quelltext holen.
 */
function exportName() {
  const jetzt = new Date();
  const zwei = (n) => String(n).padStart(2, '0');
  const basis = `schnitt-${jetzt.getFullYear()}${zwei(jetzt.getMonth() + 1)}`
    + `${zwei(jetzt.getDate())}-${zwei(jetzt.getHours())}${zwei(jetzt.getMinutes())}`
    + `${zwei(jetzt.getSeconds())}`;
  const vergeben = exportName.vergeben ??= new Set();
  let name = basis;
  for (let zaehler = 2; vergeben.has(name); zaehler += 1) name = `${basis}-${zaehler}`;
  return name;
}

/** Die Rate der fertigen Datei: ein tatsächlicher Frame über den bestehenden Quellenweg. */
async function exportDateiRate(pfad) {
  if (typeof pfad !== 'string' || !pfad) return null;
  const besitz = quellenAbruf(pfad);
  try {
    const antwort = await fetch(`/wellen-samples?pfad=${encodeURIComponent(pfad)}`
      + `&von_frame=0&anzahl=1&token=${encodeURIComponent(token())}`,
      { cache: 'no-cache', signal: AbortSignal.timeout(10000) });
    if (!antwort.ok) return null;
    const puffer = await antwort.arrayBuffer();
    if (puffer.byteLength < 36 || new DataView(puffer).getUint16(4, true) !== 1
      || !quelleAntwort(besitz, antwort)) return null;
    const daten = liesSamples(puffer);
    return quelleBesitzGilt(besitz) && daten?.anzahl === 1 && daten.erstesFrame === 0
      && Number.isInteger(daten.rate) && daten.rate > 0 ? daten.rate : null;
  } catch { return null; }
}

function rendernSchicken(umfang = {}, vorbereiteterName = null) {
  // Jede Absage hat ihren Grund und geht an die Karte zurück.
  if (!sendeAnEngine) {
    standZeile.hinweis = 'Keine Verbindung zur Engine';
    return { grund: 'Keine Verbindung zur Engine — es wurde nichts gesendet' };
  }
  let klangFelder;
  try {klangFelder=klangStandFelder();} catch(e){return {grund:e.message};}
  if (!modell.clips.length&&!klangFelder.kanonisch) {
    standZeile.hinweis = 'Nichts zu rendern — die Fläche ist leer';
    return { grund: 'Nichts zu rendern — die Fläche ist leer' };
  }
  if (rendernAuftrag !== null) {
    standZeile.hinweis = 'Es rendert schon — einen Moment';
    return { grund: 'Es rendert schon — einen Moment' };
  }
  // Der Export wartet auf die Pegelbahnen: Eine Datei ohne die Fahrt, die im Projekt steht, wäre ein stilles Teilergebnis —
  // dieselbe Regel wie bei den Clips unten. Gelesen werden die Bahnen, sobald ein Projekt offen ist; wer schneller klickt,
  // bekommt den Grund und kann es einen Augenblick später noch einmal versuchen.
  if (!automationBereit()) {
    const satz = 'Die Pegelbahnen des Projekts werden noch gelesen — einen Moment, dann noch einmal. Nichts gerendert';
    standZeile.hinweis = satz;
    return { grund: satz };
  }
  // Eine Datei ohne einen Clip des Dokuments wäre ein stilles Teilergebnis.
  const luecken = klangLuecken();
  if (luecken.length) {
    const satz = `Export geht hier nicht: ${klangLueckenSatz(luecken)} — er fehlte in der Datei. Nichts gerendert`;
    standZeile.hinweis = satz;
    return { grund: satz };
  }
  let masterFelder;
  try { masterFelder=masterRenderFelder(modell,umfang.ziel); } catch(e) { return {grund:e.message}; }
  const name = vorbereiteterName || exportName();
  const { clips, spuren } = nutzlast();
  const bindungsFehler = exportBindung.pruefe(exportKlangauftrag(umfang,klangFelder,clips,spuren,masterFelder));
  if (bindungsFehler) return {grund:bindungsFehler};
  // `masterDb` geht als Dezibel hinaus, wie `spuren[].db` und aus
  // demselben Grund: Die Umrechnung `10^(dB/20)` steht im Projekt genau
  // einmal, drüben in `audio/dsp/gain.rs`. Und er wirkt drüben einmal auf
  // die fertige Summe — nicht hier je Clip, denn dann wäre die gemeldete
  // Spitze eine über eine Datei, die niemand bekommt.
  const id = naechsteId++;
  const gesendet = sendeAnEngine({...schnittRendern(
    id, name, modell.tempo, clips, spuren, masterFelder.masterDb, {...umfang,...(masterFelder.masterAuftrag?{masterAuftrag:masterFelder.masterAuftrag}:{})},
  ),...klangFelder, ...(modell.tempoKarte ? {tempoKarte:modell.tempoKarte} : {})});
  // Abgesendet ist nicht angenommen — aber abgelehnt ist nicht gesendet: Eine Verbindung, die nicht offen ist,
  // nimmt den Befehl nicht an. Dann läuft nichts, und niemand darf „beschäftigt“ stehen bleiben.
  if (gesendet === false) {
    standZeile.hinweis = 'Nicht gesendet — die Verbindung zur Engine steht nicht';
    return { grund: 'Nicht gesendet — die Verbindung zur Engine steht nicht' };
  }
  rendernAuftrag = id;
  // Der Name ist vergeben, sobald der Auftrag draußen ist: Der nächste Vorschlag in derselben Sekunde bekommt einen Zähler,
  // statt an „Exportziel existiert bereits“ zu scheitern.
  (exportName.vergeben ??= new Set()).add(name);
  // Ab hier gehört dem Auftrag, was seine Nummer trägt — und er kann abgebrochen werden, sobald die Engine seine Nummer genannt hat.
  exportEigenerStart(exportStand, id);
  exportAnzeigen(true);
  standZeile.hinweis = `Rendert ${clips.length} Clips …`;
  setzeRendernKnopf(true);
  return { id };
}

/**
 * Der Knopf "Exportieren…" oeffnet nur die Karte — er bleibt bedienbar, solange ein Export laeuft. Eine zweite Bestellung verhindert die
 * Karte selbst (ihr Start ist gesperrt, und `rendernSchicken` sagt „Es rendert schon“). Der Knopf zeigt den Lauf stattdessen als Punkt
 * (`data-laeuft`) und im Namen fuer den Vorleser.
 */
function setzeRendernKnopf(laeuft) {
  if (!el.rendern) return;
  if (laeuft) {
    el.rendern.dataset.laeuft = 'true';
    el.rendern.setAttribute('aria-label', 'Exportieren: ein Export laeuft — die Karte zeigt den Stand und Abbrechen');
  } else {
    delete el.rendern.dataset.laeuft;
    el.rendern.setAttribute('aria-label', 'Exportieren: Bereich, Stems, Format und Cue-Sheet waehlen');
  }
}

// ── Abbruch und fremde Aufträge

/** Was die Karte zuletzt gezeigt hat — der Statusbericht kommt zehnmal in der Sekunde, und gezeichnet wird nur bei Änderung. */
let exportAnzeigeSchluessel = '';

/**
 * Zeichnet den Stand der Aufträge in die Karte. Mit `erzwingen` immer (nach einem Ereignis), sonst nur, wenn sich etwas geändert hat
 * (nach einem Statusbericht).
 */
function exportAnzeigen(erzwingen = false) {
  const e = exportStand.eigen;
  const schluessel = JSON.stringify([
    e ? [e.phase, e.exportId, Math.round(e.anteil * 100), e.hinweis] : null,
    exportStand.fremde.map((f) => [f.exportId, Math.round(f.anteil * 100), f.abbruch, f.abbruchGesendet]),
  ]);
  if (!erzwingen && schluessel === exportAnzeigeSchluessel) return;
  exportAnzeigeSchluessel = schluessel;
  zeigeExportStand(exportStand);
}

/** Die Wörter, mit denen die Standzeile ein fremdes Ende sagt — das Fenster erfährt davon, auch bei geschlossener Karte. */
function fremdEndeSatz(ende) {
  const name = String(ende.pfad ?? '').split(/[\\/]/).pop();
  if (ende.art === 'fertig') return `Ein Export aus einem anderen Fenster ist fertig${name ? `: ${name}` : ''}`;
  if (ende.art === 'fehler') return `Ein Export aus einem anderen Fenster ist gescheitert${ende.message ? `: ${ende.message}` : ''}`;
  return 'Ein Export aus einem anderen Fenster wurde abgebrochen — es bleibt keine Datei liegen';
}

/**
 * Der eigene Export ist zu Ende (gleich wie): Die Befehlsnummer gehört niemandem mehr, das Werkzeugband ist frei. Einmal — beide
 * Wege (das Ereignis an alle und die alte Antwort an die bestellende Verbindung) kommen, und der zweite findet nichts mehr zu tun.
 */
function eigenerExportEnde() {
  if (rendernAuftrag === null) return;
  rendernAuftrag = null;
  setzeRendernKnopf(false);
}

/**
 * Ist dieser Fehler das Echo eines Abbruchs, den dieses Fenster gewünscht hat? Dann ist er kein Fehler: Der Export ist
 * abgebrochen, ohne Datei; die Standzeile sagt es, die Karte zeigt „Abgebrochen“, und „Rendern fehlgeschlagen“ steht nirgends.
 *
 * @returns {boolean} `true`, wenn der Fehler hier zu Ende ist
 */
function exportAbbruchEcho(ereignis) {
  const e = exportStand.eigen;
  if (!e || e.auftrag !== ereignis.id || !e.wollteAbbruch) return false;
  if (exportAltesEnde(exportStand, 'fehler') !== 'echo') return false;
  eigenerExportEnde();
  standZeile.hinweis = 'Export abgebrochen — es bleibt keine Datei liegen';
  exportAnzeigen(true);
  return true;
}

/**
 * Ein Ereignis `export*` der Engine. Gehört es dem eigenen Auftrag (Nummer der Engine, gebunden über Sitzung und Befehlsnummer),
 * ändert es ihn; sonst ändert es nur die Liste der fremden. Das Ergebnis des eigenen Exports (seine Dateien) kommt weiter über
 * `schnittFertig` — hier endet nur ein Abbruch, denn dafür gibt es keine andere Antwort mit Dateiliste.
 */
function exportEreignis(ereignis) {
  const r = exportNimmEreignis(exportStand, ereignis, fensterSitzung());
  if (ereignis.type === Ereignis.EXPORT_GESTARTET && !r.eigen) {
    standZeile.hinweis = 'Ein Export läuft bei der Engine (aus einem anderen Fenster) — die Exportkarte zeigt ihn';
  }
  if (r.fremdEnde) standZeile.hinweis = fremdEndeSatz(r.fremdEnde);
  if (r.hinweis) standZeile.hinweis = r.hinweis;
  if (r.eigen && r.ende === ExportPhase.ABGEBROCHEN) {
    eigenerExportEnde();
    standZeile.hinweis = 'Export abgebrochen — es bleibt keine Datei liegen';
  }
  exportAnzeigen(true);
}

/** Der Knopf „Abbrechen“ der Karte: der eigene Export, mit der Nummer der Engine (nicht der des Befehls). */
function exportAbbrechenEigen() {
  if (!eigenAbbrechbar(exportStand) || !sendeAnEngine) return;
  const befehl = naechsteId++;
  const exportId = exportEigenerAbbruch(exportStand, befehl);
  if (exportId === null) return;
  if (sendeAnEngine(exportAbbrechen(befehl, exportId)) === false) {
    // Nicht gesendet: Der Export läuft weiter, und der Wunsch gilt nicht.
    exportEigenerAbbruchZurueck(exportStand);
    standZeile.hinweis = 'Abbruch nicht gesendet — die Verbindung zur Engine steht nicht';
  } else {
    standZeile.hinweis = 'Abbruch wird gesendet …';
  }
  exportAnzeigen(true);
}

/** Der Knopf „Abbrechen“ an einem fremden Auftrag: ein anderes oder früheres Fenster hat ihn bestellt, die Engine bricht ihn ab. */
function exportAbbrechenFremd(exportId) {
  if (!sendeAnEngine || !Number.isInteger(exportId)) return;
  const befehl = naechsteId++;
  if (!exportFremderAbbruch(exportStand, befehl, exportId)) return;
  if (sendeAnEngine(exportAbbrechen(befehl, exportId)) === false) {
    exportFremderAbbruchZurueck(exportStand, befehl);
    standZeile.hinweis = 'Abbruch nicht gesendet — die Verbindung zur Engine steht nicht';
  }
  exportAnzeigen(true);
}

/**
 * Der Bereich, den die gewählten Clips aufspannen — oder `null`.
 *
 * Aussen die Kanten, nicht die Mitte. Wer drei Clips wählt, meint das Stück
 * von der linken Kante des ersten bis zur rechten des letzten, auch wenn
 * dazwischen eine Lücke liegt.
 */
function auswahlBereich() {
  const teile = modell.clips.filter((c) => istGewaehlt(c.id));
  if (!teile.length) return null;
  const von = Math.min(...teile.map((c) => c.startTakt));
  const bis = Math.max(...teile.map((c) => c.startTakt + c.laengeTakte));
  return bis > von ? { vonTakt: von, bisTakt: bis } : null;
}

/** Wo die Fläche endet, in Takten — die rechte Kante des letzten Clips. */
function flaecheEnde() {
  return dauerTakte(modell);
}

// ── Der Abspielkopf
//
// Die Engine spielt die Fläche, nicht der Browser. `schnittSpielen` trägt
// dieselbe Nutzlast wie das Rendern; jede Änderung am Modell schickt sie nach
// (`nachziehen`), und die Engine wechselt zwei Blöcke voraus ohne Loch.
const kopf = {
  annahme: null,
  letzteSteuerung: null,
  vorschauAktiv: false,
  streamGeneration: 0,
  profilAngefragt: 0,
  steuerAuftraege: new Map(),
  autoTransportAuftraege: new Map(),
  autoTransportQuittung: null,
  positionBestaetigt: false,
  // Ob der Kopf gerade einen eigenen Satz in die Standzeile gelegt hat („… wartet noch“, „Vorschau am Ausgang“).
  // Nur dann holt `zeigeKopf` den Modellstand zurück — einmal, nicht mit jedem Statusbericht.
  standSatz: false,
  eigeneAnnahme: null, // ausschließlich über eigene Ready-/Transport-ID, niemals aus fremdem Status
  handZeitBasis: null, // nur die eigene weiterhin laufende Zeitbasis während eines reinen Werte-Neubaus
  letzterPcmStand: null,
  geladen: false, // die Engine hat eine Fläche im Abspielkopf …
  laeuft: false, // … und sie läuft
  takt: 0, // wo der Kopf steht, aus dem letzten Status
  // Drei Felder für „hält der Kopf an, wird er zur Einfügestelle“.
  standTakt: null,
  liefZuletzt: false,
  // Ein eigener Sprung ist unterwegs: Der erste bestätigte Stand danach gehört ihm - niemand hat den Kopf „versetzt“.
  // Eine Flagge und kein Zieltakt: Die Engine klemmt einen Sprung hinter das Ende der Fläche auf ihr Ende; die
  // Einfügestelle darf dahinter stehen (dort fügt man an), und ein Vergleich der Takte zöge sie zurück.
  sprungEigen: false,
  berichtZeit: 0, // wann dieser Bericht ankam (performance.now): Zwischen zwei Berichten laeuft der Kopf weiter (`kopfTaktJetzt`)
  wartetAuf: null, // id des offenen schnittSpielen, sonst null
  // Die id des Vollplans, der noch unterwegs ist — sonst `null`.
  //
  // Ein `schnittSpielen` läuft in der Engine als lange Arbeit daneben
  // (`tokio::spawn` in `ws.rs`, weil es dekodieren kann); ein `schnittWerte` dagegen
  // wird in der WebSocket-Schleife sofort gerechnet.
  planUnterwegs: null,
  // Welchen eigenen Projektstand der Vollplan trägt, der unterwegs ist: `{ id, name, revision, abTakt }` — oder `null` ohne
  // offenes Projekt. Nur dafür da, dass eine Absage sagen kann, ob ein eigener Schreiber ihn überholt hat.
  planStand: null,
  // Gemerkt wird nur, dass etwas ansteht; was hinausgeht, entscheidet
  // `hinaus()` beim Nachholen am dann neuesten Modell. Ohne dieses Feld wäre der
  // Griff verloren, denn niemand schickt ihn noch einmal.
  offen: false,
  // Ein Sprungwunsch, der auf die erste Fläche wartet (Klick ins Lineal,
  // Leertaste mit Vorlauf). Er wird nachgeholt, sobald sie liegt — sonst
  // verschwände er, weil `springe` in diesem Fenster keinen zweiten
  // Vollplan mehr schicken darf.
  sprungOffen: null,
  schleifeOffen: null,
  playGewuenscht: false,
  nachzieher: 0, // Zeitgeber für nachziehen()
  // Die Abtastrate aus dem Statusbericht — nur, um eine Schnittstelle in
  // Samples beziffern zu können. Ohne Bericht bleibt sie 0, und die
  // Meldung nennt dann eben keine Sample-Nummer.
  rate: 0,
};
el.play = document.getElementById('schnitt-play');
// Das Bild des Knopfes steht im HTML (zwei Symbole aus `symbole.js`, das Stilblatt zeigt je nach `aria-pressed` das
// eine oder das andere); hier steht nur, wie der Knopf heisst und in welchem Zustand er ist.
function zeigePlayKnopf(laeuft) {
  if (!el.play) return;
  el.play.setAttribute('aria-label', laeuft ? 'Pause' : 'Abspielen');
  el.play.setAttribute('aria-pressed', String(laeuft));
}
el.stopp = document.getElementById('schnitt-stopp');
el.zeit = document.getElementById('schnitt-zeit');
el.kopfLinie = document.createElement('div');
el.kopfLinie.className = 'schnitt-kopf-linie';
el.kopfLinie.hidden = true;
el.kopfMarke = document.createElement('div');
el.kopfMarke.className = 'schnitt-kopf-marke';
el.kopfMarke.hidden = true;
// Der Kopf der Einfügestelle im Lineal: ein Fünfeck, dessen Spitze auf ihre Linie in den Bahnen zeigt. Nur ein Bild
// (`pointer-events: none`) — gegriffen wird im Lineal selbst: Klick setzt die Stelle, Ziehen sucht hörbar.
el.stelleKopf = document.createElement('div');
el.stelleKopf.className = 'schnitt-stelle-kopf';
el.stelleKopf.setAttribute('aria-hidden', 'true');
el.stelleKopf.hidden = true;

/** Die Einfügestelle in Worten, wie die Fußzeile sie beim Setzen sagt: „Einfügestelle 3.1.1 · Spur 4“ (kein `title`). */
function stellenSatz() {
  if (marke === null) return 'Keine Einfügestelle';
  const spur = markeSpur === null ? 'keine Zielspur' : `Spur ${markeSpur + 1}`;
  return `Einfügestelle ${positionText(marke)} · ${spur}`;
}

/**
 * Das Bild der Einfügestelle ausserhalb der Bahnen — die Striche in den Bahnen stellt `zeigeAuswahl`.
 *
 * Im Stand ist die Stelle der Abspielkopf, und im Bild steht dann eine Linie: Die Linie des Kopfes gibt es nur,
 * solange er läuft — oder solange niemand eine Stelle gesetzt hat.
 *
 * Gerufen aus `zeigeAuswahl` (jede Änderung der Stelle läuft dort durch), aus `zeigeKopf` (jeder Bericht) und nach dem
 * Neubau des Lineals.
 */
function zeigeStelle() {
  const da = marke !== null;
  const lauf = kopf.geladen && kopf.laeuft;
  if (el.stelleKopf) {
    el.stelleKopf.hidden = !da;
    if (da) el.stelleKopf.style.left = `calc(${marke} * var(--takt))`;
  }
  // Die Zielspur an ihrem Kopf — auch bei geschlossenem Inspektor (die gewählte Spur ist etwas anderes, `data-gewaehlt`).
  for (const zeile of el.spuren?.querySelectorAll('.schnitt-spur') ?? []) {
    const kopfEl = zeile.querySelector(':scope > .schnitt-spur-kopf');
    if (!kopfEl) continue;
    const ziel = String(da && Number(zeile.dataset.spur) === markeSpur);
    if (kopfEl.dataset.stelleZiel !== ziel) kopfEl.dataset.stelleZiel = ziel;
  }
  // Die Linie der Stelle ist im Lauf gestrichelt (sie wartet), im Stand durchgezogen — das Stilblatt liest dieses Wort.
  if (el.flaeche && el.flaeche.dataset.kopfLaeuft !== String(lauf)) el.flaeche.dataset.kopfLaeuft = String(lauf);
  if (da && !lauf) {
    el.kopfLinie.hidden = true;
    el.kopfMarke.hidden = true;
    // Und die Uhr zeigt die Stelle — solange der Kopf nichts Offenes meldet („… wird vorbereitet“ gehört ihm).
    if (el.zeit && kopf.geladen && kopf.positionBestaetigt) el.zeit.textContent = kopfAnzeige(marke, modell);
  }
}

/**
 * `clips` ist der JSON-Text der Clipliste, `tempo` die Zahl daneben. Beides
 * zusammen ist der Schlüssel für die Frage „hat sich nur ein Wert geändert?". Er
 * enthält alles, was `schnittWerte` drüben nicht mitschickt.
 */
const gesendet = { clips: null, tempo: null, tempoKarte: null, kanonisch:false };

/**
 * Nichts ist mehr bestätigt — der nächste Auftrag ist wieder eine ganze
 * Fläche.
 *
 * Steht an jeder Stelle, an der die Basis ihren Halt verliert: leere
 * Fläche, fehlgeschlagener Plan, abgerissene Verbindung. Eine Basis stehen
 * zu lassen, die die Engine nie bekommen hat, hiesse, die nächsten Werte
 * gegen einen Plan zu schicken, den es dort nicht gibt.
 */
function basisVerwerfen() {
  gesendet.clips = null;
  gesendet.tempo = null;
  gesendet.tempoKarte = null;
  gesendet.kanonisch = false;
}

/**
 * Liegt in der Engine die Fläche dieser Seite?
 *
 * `kopf.geladen` sagt das nicht. Es kommt aus `status.schnitt` und heisst nur: Die Engine hält irgendeinen Plan — auch den
 * einer alten Seite oder eines anderen Fensters.
 */
function flaecheLiegt() {
  return kopf.geladen && gesendet.clips !== null;
}

/**
 * Der Takt des Kopfes jetzt: der des letzten Berichts, und solange der Kopf laeuft, von dort weitergerechnet. Ein Bericht ist bis zu
 * 100 ms alt. Ein stehender Kopf bleibt, wo er ist.
 */
/** Nur die belegte Uhr des eigenen unverändert getakteten Plans darf während seines Werte-Neubaus weiterlaufen. */
function handZeitAnnahmeGleich(a, b) {
  return Boolean(a && b && a.streamGeneration === b.streamGeneration && a.nummer === b.nummer
    && a.ladeGeneration === b.ladeGeneration && a.epoche === b.epoche);
}
function handZeitAnnahmeMerken(basis, annahme) {
  const a = schnittAnnahmeAus({ type: Ereignis.OK, annahme });
  if (basis && a) {
    if (basis.bereitAnnahme && !handZeitAnnahmeGleich(a, basis.bereitAnnahme)) basis.annahme = basis.bereitAnnahme;
    basis.bereitAnnahme = a;
  }
}
/** Ein Status ohne eigene Wire-ID ist nur durch einen bereits tatsächlich eigenen angenommenen Tuple bekannt. */
function handZeitStatusGilt(s) {
  const a = schnittAnnahmeAus({ type: Ereignis.OK, annahme: s?.annahme });
  const b = kopf.handZeitBasis;
  return Boolean(a && b && (handZeitAnnahmeGleich(a, b.annahme) || handZeitAnnahmeGleich(a, b.bereitAnnahme)));
}
function handZeitBasisGilt() {
  const b = kopf.handZeitBasis;
  return Boolean(b && b.annahme && b.streamGeneration > 0 && b.streamGeneration === kopf.streamGeneration
    && kopf.geladen && kopf.laeuft && kopf.berichtZeit > 0 && !loop.ziel
    && kopf.steuerAuftraege.size === 0 && handZeitAnnahmeGleich(kopf.annahme, kopf.eigeneAnnahme)
    && b.clips === gesendet.clips
    && b.sichtClips === JSON.stringify(modell.clips)
    && b.tempo === modell.tempo && b.tempoKarte === JSON.stringify(modell.tempoKarte ?? null));
}
function kopfTaktJetzt() {
  if (!kopf.geladen || (!kopf.positionBestaetigt && !handZeitBasisGilt()) || !kopf.laeuft || !(kopf.berichtZeit > 0)) return kopf.takt;
  const jt = sekundenJeTakt();
  if (!(jt > 0)) return kopf.takt;
  const gerechnet = taktAnSekunde(sekundenAnTakt(kopf.takt,modell) + Math.max(0, (performance.now() - kopf.berichtZeit) / 1000),modell);
  // Hinter dem Ende der Fläche gibt es keinen Kopf. Ein Bericht, der weiter hinten steht, gilt weiter (`kopf.takt`).
  const ende = flaecheEnde();
  return ende > 0 ? Math.max(kopf.takt, Math.min(gerechnet, ende)) : gerechnet;
}

/**
 * Die Uhr der Hand: der Takt des Kopfes.
 *
 * `kopfTaktJetzt` rechnet nur hoch, solange die Uhr des eigenen Plans belegt ist; schickt die Seite eine Steuerung (die Pause am
 * Ende der Fläche), fällt sie auf den Takt des letzten bestätigten Berichts zurück — und der kann eine Sekunde alt sein, weil
 * während eines Griffs dauernd Pläne unterwegs sind. Der Kopf ist aber nicht zurückgelaufen.
 */
const handUhr = { takt: 0, bericht: -1 };

/**
 * Der Kopf zwischen zwei Berichten: `left` bleibt die gemeldete Stelle, `translate` trägt, was seitdem dazukam. So rechnet niemand
 * ein Layout, und wer `left` liest, liest die Engine. Läuft nur, solange der Kopf läuft und seine Linie zu sehen ist.
 */
const kopfBild = erstelleKopfBild();
let gleitBild = 0, kopfTaktPx = 0, kopfEnde = 0;
/** Nie hinter das Ende der Fläche: Dort hält ihn die Engine (`kopfTaktJetzt`). */
const kopfBildTakt = () => {
  const takt = taktAnSekunde(kopfBild.lies(performance.now()), modell);
  return kopfEnde > 0 ? Math.max(Math.min(takt, kopfEnde), Math.min(takt, kopf.takt)) : takt;
};
function gleite() {
  gleitBild = 0;
  const an = kopf.laeuft && kopf.positionBestaetigt && !el.kopfLinie.hidden;
  const weg = an ? `${((kopfBildTakt() - kopf.takt) * kopfTaktPx).toFixed(2)}px` : '';
  el.kopfLinie.style.translate = weg;
  el.kopfMarke.style.translate = weg;
  if (!an) return;
  if (nahansichtAn()) zeigeNahansicht();
  gleitBild = requestAnimationFrame(gleite);
}

function handUhrTakt() {
  const t = kopfTaktJetzt();
  if (kopf.berichtZeit === handUhr.bericht && t < handUhr.takt) return handUhr.takt;
  handUhr.takt = t;
  handUhr.bericht = kopf.berichtZeit;
  return t;
}

/**
 * Schreibt gerade ein eigener Schreiber dieser Seite an der Datei des offenen Projekts — die Autosicherung der Fläche, ein Take,
 * ein Punkt der Bahn, die Rolle, ein Rückgängig? Alle stehen in der Reihe des Projekts.
 *
 * Die Revision, die ein Klangauftrag trägt, ist die der letzten eigenen Schreibantwort (`projektStand`).
 */
function eigeneSchreiberOffen() {
  const name = projektStand().name;
  return Boolean(name) && reiheFuer(name).offen() > 0;
}

/**
 * Führt `tat` aus, sobald kein eigener Schreiber mehr unterwegs ist — sofort und ohne Umweg, wenn keiner unterwegs ist
 * (dann ist das Ergebnis das von `tat`, kein Versprechen). Sonst stellt sich `tat` hinter die Schreiber in die Reihe des
 * Projekts und liest die Revision, wenn sie an der Reihe ist.
 *
 * Das ist kein Leihen einer fremden Revision: Gewartet wird nur auf die eigenen Schreiber, und getragen wird, was deren
 * Antwort der Fläche quittiert hat.
 */
function nachEigenenSchreibern(tat) {
  if (!eigeneSchreiberOffen()) return tat();
  return reiheFuer(projektStand().name).lauf(() => {}).then(() => nachEigenenSchreibern(tat), () => nachEigenenSchreibern(tat));
}

/** Ein Plan des Abspielkopfs, der auf die eigenen Schreiber wartet — höchstens einer je aktuellem Besitzer. */
let planWartet = null;
let planLebenslauf = 0;
function planWartenVerwerfen() {
  planLebenslauf++;
  planWartet = null;
}
/** Gemeinsamer Besitzer für wartenden Plan und Sammeltermin; die erste Fläche muss noch nicht geladen sein. */
function schnittPlanBesitzer() {
  if (!nachziehenVerbunden) return null;
  const sitzung = fensterSitzung();
  if (!Number.isInteger(sitzung) || sitzung < 0 || sitzung > 4294967295
    || !Number.isSafeInteger(kopf.streamGeneration) || kopf.streamGeneration <= 0) return null;
  return JSON.stringify([projektStand().name, sitzung, verbindung.epoche, kopf.streamGeneration, planLebenslauf]);
}

function spielenSchicken(abTakt) {
  if (!sendeAnEngine) return false;
  // Der Plan wartet auf die eigene Sicherung: Er ginge sonst mit der Revision von vor ihr hinaus.
  if (eigeneSchreiberOffen()) {
    const besitzer = schnittPlanBesitzer();
    if (besitzer === null) return false;
    if (planWartet?.besitzer === besitzer) {
      if (abTakt !== undefined) planWartet.abTakt = abTakt;
      return true;
    }
    const w = { abTakt, besitzer };
    planWartet = w;
    const weiter = () => {
      // Ein altes Writerende besitzt weder einen neueren Warteplatz noch eine andere Fläche.
      if (planWartet !== w) return;
      planWartet = null;
      if (schnittPlanBesitzer() !== w.besitzer) return;
      if (kopf.planUnterwegs !== null) kopf.offen = true;
      else if (!spielenSchicken(w.abTakt)) kopf.playGewuenscht = false;
    };
    reiheFuer(projektStand().name).lauf(() => {}).then(weiter, weiter);
    return true;
  }
  let klangFelder;
  try {klangFelder=klangStandFelder();} catch(e){standZeile.hinweis=e.message;return false;}
  if (!modell.clips.length&&!klangFelder.kanonisch) {
    // Eine leere Fläche gibt es im Abspielkopf nicht — er wird geräumt.
    if (kopf.geladen) sendeAnEngine(schnittEntladen(naechsteId++));
    basisVerwerfen();
    return false;
  }
  // Die Bahnen anstossen, wenn sie noch nicht gelesen sind: Der Abspielkopf wartet nicht — die Fahrt kommt mit dem
  // nächsten Wertebericht nach, sobald sie gelesen ist (`bahnGeaendert`).
  automationBereit();
  const { clips, spuren } = nutzlast();
  // Der Abspielkopf spielt weiter und sagt, was fehlt: Ein Clip hinter Takt 4096 würde der Engine die ganze Fläche
  // verweigern lassen. Wer nur abspielt, soll hören können; er erfährt, dass ein Clip nicht klingt.
  const luecken = klangLuecken();
  if (luecken.length) standZeile.hinweis = `${klangLueckenSatz(luecken)} — er klingt nicht mit`;
  const id = naechsteId++;
  // Ein vorhandener Sendegriff ist kein Verbindungsbeleg. Ohne tatsächlichen
  // Versand kommt keine Quittung: Dann darf hier kein offener Vollplan entstehen.
  if (!sendeSchnittAuftrag({...schnittSpielen(id, modell.tempo, clips, spuren, modell.masterDb, abTakt),
    ...klangFelder, ...(modell.tempoKarte ? {tempoKarte:modell.tempoKarte} : {})})) return false;
  kopf.wartetAuf = id;
  // Ab jetzt ist ein Vollplan unterwegs, und erst seine Antwort bestätigt die Basis unten. Die
  // Werte fahren in diesem Plan mit (`spuren`), also bleibt auch nichts nachzuschicken.
  const handZeit = abTakt === undefined && kopf.laeuft && !loop.ziel
    && kopf.steuerAuftraege.size === 0 && handZeitAnnahmeGleich(kopf.annahme, kopf.eigeneAnnahme)
    && (kopf.positionBestaetigt || handZeitBasisGilt())
    && JSON.stringify(clips) === gesendet.clips && modell.tempo === gesendet.tempo
    && JSON.stringify(modell.tempoKarte ?? null) === gesendet.tempoKarte;
  const annahme = handZeit ? (kopf.handZeitBasis?.annahme
    ?? schnittAnnahmeAus({ type: Ereignis.OK, annahme: kopf.annahme })) : null;
  kopf.handZeitBasis = handZeit ? { id, streamGeneration: kopf.streamGeneration, annahme, bereitAnnahme: null,
    clips: gesendet.clips, sichtClips: JSON.stringify(modell.clips),
    tempo: gesendet.tempo, tempoKarte: gesendet.tempoKarte } : null;
  if (handZeit) handZeitAnnahmeMerken(kopf.handZeitBasis, kopf.annahme);
  kopf.planUnterwegs = id;
  // Welchen eigenen Stand dieser Plan trägt — damit eine Absage sagen kann, ob ihn ein eigener Schreiber überholt hat.
  kopf.planStand = klangFelder.kanonisch
    ? { id, name: klangFelder.kanonisch.projekt, revision: klangFelder.kanonisch.revision, abTakt } : null;
  kopf.offen = false;
  zeigeSchnittWarten('Fläche wird vorbereitet …', handZeit);
  gesendet.clips = JSON.stringify(clips);
  gesendet.tempo = modell.tempo;
  gesendet.tempoKarte = JSON.stringify(modell.tempoKarte ?? null);
  gesendet.kanonisch = !!klangFelder.kanonisch;
  return true;
}

/**
 * Nur die Werte schicken, wenn sich nur Werte geändert haben.
 *
 * Gibt `false` zurück, wenn das nicht geht — dann muss die ganze Fläche
 * hinaus. Die Entscheidung fällt hier und nirgends sonst: Sie hängt allein
 * daran, ob die Clipliste und das Tempo noch dieselben sind wie beim
 * letzten `schnittSpielen`, und das ist genau die Frage, die die Engine
 * nicht selbst stellen kann.
 */
function werteSchicken() {
  if (!sendeAnEngine || !kopf.geladen) return false;
  // Kanonische Zusatzbusse haben keine nackte Rootspur-Indexadresse. Der gebündelte Vollplan führt ihre echten Quellen mit.
  if (gesendet.kanonisch || projektStand().name) return false;
  if (gesendet.clips === null || !modell.clips.length) return false;
  const { clips, spuren } = nutzlast();
  if (modell.tempo !== gesendet.tempo || JSON.stringify(modell.tempoKarte ?? null) !== gesendet.tempoKarte) return false;
  if (JSON.stringify(clips) !== gesendet.clips) return false;
  const id = naechsteId++;
  if (!sendeSchnittAuftrag(schnittWerte(id, spuren, modell.masterDb))) return false;
  kopf.wartetAuf = id;
  zeigeSchnittWarten('Neue Werte werden vorbereitet …');
  return true;
}

/**
 * Der eine Weg hinaus: erst der billige, sonst die ganze Fläche — und gar
 * nichts, solange ein Vollplan unterwegs ist.
 *
 * Die Sperre steht vor der Wegwahl, nicht dahinter.
 *
 * Gemerkt wird nur, dass etwas ansteht.
 */
function hinaus() {
  if (kopf.planUnterwegs !== null) {
    kopf.offen = true;
    return;
  }
  if (!werteSchicken()) spielenSchicken(undefined);
}

// ── Live-Regler: Zeigen – Hören – Behalten
//
// Ein Spurregler (Fader, Panorama, Isolator, Filter, Summenregler, Inspektor, Hand der Pegelfahrt) hört beim
// Ziehen: Je Bild geht der letzte Wert als `schnittSpurLive` in die Live-Tafel des laufenden Plans — kein Plan, kein
// Job, keine Datei. Beim Loslassen behält er genau einmal: Sichern mit Rückgängig-Schritt und `schnittBasisWerte`,
// das den Wert zur Basis des laufenden Plans macht.
const basisOffen = new Set();
/** Bis wann eine neue Annahme im Bericht aus einem eigenen Live-Wert stammen darf (Wechselstelle plus Berichtstakt). */
const LIVE_EPOCHE_MS = 800;
let liveEpocheBis = 0;
function liveEpocheMerken() { liveEpocheBis = performance.now() + LIVE_EPOCHE_MS; }
function liveEpocheEigen() { return performance.now() < liveEpocheBis; }
/** Der Zug, den der Inspektor gerade zieht (`spurVorschau`), bis `spurSichern` ihn behält. */
let inspektorZug = null;
const liveUmgebung = {
  sende: (befehl) => {
    if (!sendeAnEngine) return false;
    liveEpocheMerken();
    return sendeAnEngine(befehl) !== false;
  },
  id: () => naechsteId++,
  offen: () => !!sendeAnEngine && kopf.geladen,
  behalte: (felder) => behalteWerte(felder),
  beiFehler: (satz) => { standZeile.hinweis = satz; },
};

/** Der Zug eines Spurreglers; `schluessel` je Spur und Größe (Spurkopf und Inspektor teilen ihn). */
function spurLive(schluessel, element, felder) {
  return schnittZug(schluessel, element, felder, liveUmgebung);
}

/** Spuren, deren Hand gerade live über die Tafel klingt. */
let liveHaende = new Set();

/**
 * Die Hand der Pegelfahrt über die Live-Tafel: jede Spur mit einer haltenden Hand (eine Strecke ohne Ende) schickt je
 * Bild ihren Wert. Gibt `true` zurück, solange eine Hand live hält; dann braucht es keinen Vollplan.
 */
function haendeLive() {
  if (!liveUmgebung.offen()) {
    liveHaende = new Set();
    return false;
  }
  const jetzt = new Set();
  modell.spuren.forEach((_, i) => {
    const hand = automationHand(i);
    if (!hand || hand.bisTakt !== undefined) return;
    jetzt.add(i);
    spurLive(`spur-${i}-hand`, null, () => ({ spur: i, hand: automationHand(i)?.wert })).wert(hand.wert);
  });
  for (const i of liveHaende) {
    if (jetzt.has(i)) continue;
    const id = naechsteId++;
    basisOffen.add(id);
    liveEpocheMerken();
    if (sendeAnEngine(schnittSpurLive(id, { spur: i, handLos: true })) === false) basisOffen.delete(id);
  }
  liveHaende = jetzt;
  return jetzt.size > 0;
}

/** Behalten eines losgelassenen Werts: Sichern ohne Vollplan, die Basis über `schnittBasisWerte`. */
function behalteWerte(felder) {
  if (!liveUmgebung.offen() || kopf.planUnterwegs !== null) {
    schreibeSpeicher();
    return;
  }
  const befehl = schnittBasisWerte(naechsteId++, felder);
  schreibeSpeicher(false);
  if (!traegtWerte(befehl)) return;
  basisOffen.add(befehl.id);
  liveEpocheMerken();
  if (sendeAnEngine(befehl) === false) {
    basisOffen.delete(befehl.id);
    nachziehen();
  }
}

beobachteEreignisse((e) => {
  if (!e || !basisOffen.has(e.id) || (e.type !== Ereignis.OK && e.type !== Ereignis.FEHLER)) return false;
  basisOffen.delete(e.id);
  if (e.type === Ereignis.FEHLER) {
    standZeile.hinweis = `${e.message || 'Der Wert ließ sich nicht live behalten'} — die Fläche wird neu gerechnet`;
    nachziehen();
  }
  return true;
});

function transport(aktion, takt) {
  if (!sendeAnEngine || !kopf.geladen) return;
  if (aktion === 'play') stimmeWeicht();
  sendeSchnittTransport(aktion, takt);
}

/**
 * Die erste Fläche in den Abspielkopf legen — höchstens eine zugleich.
 *
 * Leertaste, Klick ins Lineal und Vorlauf kommen alle hier heraus, wenn noch keine
 * Fläche liegt. Ist schon eine unterwegs, wäre ein zweiter Vollplan wieder das
 * Rennen zweier Pläne.
 */
function flaecheLaden(abTakt, spielen) {
  if (kopf.planUnterwegs !== null) {
    if (spielen) kopf.playGewuenscht = true;
    if (abTakt !== undefined) kopf.sprungOffen = abTakt;
    return;
  }
  const los = spielenSchicken(abTakt);
  if (spielen) kopf.playGewuenscht = los;
}

/**
 * Leertaste und Knopf: läuft es, Pause; steht es, Play — ohne die Fläche dieser Seite in der Engine erst laden. Pause hält
 * nur an und braucht keinen Plan; Play spielt, und gespielt wird, was die Fläche zeigt.
 */
function playPause() {
  if (flaecheLiegt() || (kopf.geladen && kopf.laeuft)) {
    if (kopf.laeuft) {
      transport('pause');
      return;
    }
    // Im Stand spielt die Leertaste ab der Einfügestelle: Der Kopf wird zuerst dorthin geholt.
    kopfAnDieStelle();
    transport('play');
    return;
  }
  flaecheLaden(marke === null ? undefined : marke, true);
}

/** Wie nah Kopf und Einfügestelle liegen müssen, um als dieselbe Stelle zu gelten: ein Tausendstel Takt (2 ms bei 120 BPM). */
const STELLE_LUFT = 1e-3;

/**
 * Holt den stehenden Kopf der Engine an die Einfügestelle — vor jedem Start.
 *
 * Die Einfügestelle ist Zustand der Oberfläche; ein Klick in eine Spur schickt der Engine nichts (kein Auftrag je
 * Klick, kein Wartebild in der Uhr). Im Stand kann ihr Kopf darum woanders stehen als die Stelle — unsichtbar, denn im
 * Stand zeichnet die Oberfläche die Stelle.
 */
function kopfAnDieStelle() {
  if (marke === null) return;
  if (kopf.positionBestaetigt && Math.abs(kopf.takt - marke) < STELLE_LUFT) return;
  transport('springen', marke);
}

/**
 * Setzt die Einfügestelle und holt den Kopf dorthin — der Weg der Transportleiste: Klick ins Lineal, `Pos1`, `Ende`,
 * `Alt+Pfeil`, der Klick auf eine Marke oder eine Region. Auch im Lauf: Dort springt die Wiedergabe mit. Der Klick in
 * eine Spur und die bloßen Pfeile gehen nicht hier durch — sie lassen einen laufenden Kopf laufen.
 */
function springe(takt) {
  stelleVomTransport(takt);
  if (flaecheLiegt()) transport('springen', takt);
  else flaecheLaden(takt, false);
}

/** Die Einfügestelle an eine Stelle, die ein Transportgriff schon gerechnet hat (er rastet selbst). Die Zielspur bleibt. */
function stelleVomTransport(takt) {
  if (!Number.isFinite(takt)) return;
  marke = Math.max(0, takt);
  zeigeAuswahl();
}

// Der Sendegriff bleibt auch bei getrenntem Socket vorhanden; er ist kein Verbindungsbeleg.
let nachziehenVerbunden = false;
function nachziehenBesitzer() {
  return kopf.geladen ? schnittPlanBesitzer() : null;
}
const nachziehPlan = nachziehenPlan({ stand: kopf, besitzer: nachziehenBesitzer, hinaus });

/**
 * Ein fester 80-ms-Sammeltermin je aktuellem Besitzer: Weitere Änderungen ersetzen
 * den Modellstand, verschieben aber diesen Termin nicht. Hinaus erhält weiterhin
 * nur einen Vollplan zugleich und liest den neuesten Stand.
 */
function nachziehen() {
  nachziehPlan.anfordern();
}

/** Die bestätigte Queueannahme bleibt getrennt vom tatsächlichen Audiostand. */
function merkeSchnittAnnahme(ereignis) {
  const a = schnittAnnahmeAus(ereignis);
  if (!a) { kopf.annahme = null; return false; }
  const alt = kopf.annahme;
  if (alt && (a.streamGeneration < alt.streamGeneration || (alt.streamGeneration === a.streamGeneration && alt.nummer > a.nummer))) return false;
  kopf.annahme = a;
  kopf.letzteSteuerung = null;
  if (kopf.streamGeneration !== a.streamGeneration && kopf.profilAngefragt !== a.streamGeneration) {
    kopf.profilAngefragt = a.streamGeneration;
    sendeAnEngine?.(getSettings(naechsteId++));
  }
  return true;
}

function zeigeSchnittWarten(text, handZeitErhalten = false, regelquelleAusstehend = true) {
  if (!handZeitErhalten) kopf.handZeitBasis = null;
  kopf.positionBestaetigt = false;
  automationSchreiber([], { ausstehend: regelquelleAusstehend });
  el.kopfLinie.hidden = true;
  el.kopfMarke.hidden = true;
  if (el.zeit) {
    const alt = kopf.letzterPcmStand;
    el.zeit.textContent = text + (alt ? ' · vorige bestätigte Position: ' + (alt.frame / alt.rate).toFixed(2).replace('.', ',') + ' s' : '');
  }
  uebersichtAnfordern();
  zeigeNahansicht();
  spektrumAuffrischen();
  vergleichAuffrischen();
}

function sendeSchnittTransport(aktion, takt, von, bis) {
  // Der eigene Vor-Sprung-Takt gehört zur noch ungebrochenen Uhr, vor dem Einreihen des neuen Transports.
  const autoTakt = aktion === 'play' || aktion === 'stop' || aktion === 'pause' ? kopfTaktJetzt() : null;
  const id = naechsteId++;
  if (!sendeSchnittAuftrag(schnittTransport(id, aktion, takt, von, bis))) return false;
  kopf.steuerAuftraege.set(id, aktion);
  // Stop springt in der Engine auf 0; der vorherige Kopftakt gehört zu genau diesem Auftrag.
  if (aktion === 'play' || aktion === 'stop' || aktion === 'pause') {
    kopf.autoTransportAuftraege.set(id, { aktion, takt: autoTakt });
  } else if (aktion === 'springen' || aktion === 'scrub') {
    automationTransportAbbruch(true);
  }
  // Stopp und das Ende eines Scrubs versetzen den Kopf dagegen mit Absicht - ihnen folgt die Stelle.
  if (aktion === 'springen') kopf.sprungEigen = true;
  else if (aktion === 'stop' || aktion === 'scrubAus') kopf.sprungEigen = false;
  zeigeSchnittWarten('Steuerung wird vorbereitet …');
  return true;
}

/** Nur tatsächlich versandte Aufträge dürfen auf eine Engine-Quittung warten. */
function sendeSchnittAuftrag(befehl) {
  if (sendeAnEngine?.(befehl) === true) return true;
  standZeile.hinweis = 'Abspielen nicht möglich — keine Verbindung zur Engine. Die Schnittfläche bleibt erhalten.';
  if (el.zeit) el.zeit.textContent = 'Engine nicht verbunden';
  return false;
}

/** Takes folgen angewendeter Steuerung; eine Annahme allein schreibt nichts. */
function automationKopfUebernehmen(s) {
  const q = kopf.autoTransportQuittung;
  const gilt = q && q.streamGeneration === kopf.streamGeneration
    && kopf.annahme?.streamGeneration === q.streamGeneration && kopf.annahme.nummer >= q.nummer;
  if (!kopf.laeuft && s.laeuft === true) {
    automationTransportBeginn(gilt && q.aktion === 'play' ? q.takt : Number(s.takt));
    kopf.autoTransportQuittung = null;
  } else if (s.laeuft !== true && (kopf.laeuft || (gilt && (q.aktion === 'stop' || q.aktion === 'pause')))) {
    // Ein fremder Stop hat die Vor-Sprung-Position nicht mitgeliefert: keinen Takt erfinden.
    if (!(gilt && q.aktion === 'stop') && Number(s.takt) === 0 && kopf.takt > 0) automationTransportAbbruch(true);
    else automationTransportEnde(gilt && q.aktion === 'stop' ? q.takt : Number(s.takt));
    kopf.autoTransportQuittung = null;
  }
}

/**
 * Hält der Kopf an, wird er zur Einfügestelle — gerufen mit jedem bestätigten Bericht.
 *
 * Zwei Fälle: Nach einem Halt ist die Einfügestelle, wo er steht — die Leertaste setzt
 * dort fort, `S` teilt dort. Wird er im Stand von anderswo versetzt, folgt sie ihm.
 */
function stelleFolgtDemKopf() {
  if (kopf.laeuft) {
    kopf.liefZuletzt = true;
    kopf.standTakt = null;
    return;
  }
  const hier = kopf.takt;
  const halt = kopf.liefZuletzt;
  const versetzt = kopf.standTakt !== null && Math.abs(hier - kopf.standTakt) >= STELLE_LUFT;
  const erwartet = kopf.sprungEigen;
  kopf.sprungEigen = false;
  kopf.liefZuletzt = false;
  kopf.standTakt = hier;
  if (!halt && !versetzt) return;
  if ((erwartet && !halt) || !flaecheLiegt()) return;
  if (marke !== null && Math.abs(marke - hier) < STELLE_LUFT) return;
  marke = Math.max(0, hier);
  zeigeAuswahl();
  standZeile.hinweis = hier < STELLE_LUFT
    ? 'Am Anfang — die Einfügestelle steht jetzt bei 1.1.1'
    : `Angehalten — die Einfügestelle steht jetzt bei ${positionText(marke)}`;
}

/** Stellt Linie, Marke, Knopf und Zeitanzeige nach `status.schnitt`. */
function zeigeKopf(s, abtastrate) {
  kopf.rate = Number(abtastrate) || 0;
  if (kopf.geladen && !s) planWartenVerwerfen();
  kopf.geladen = Boolean(s);
  if (s && kopf.planUnterwegs === null && kopf.wartetAuf === null && kopf.steuerAuftraege.size === 0) {
    // Auch die Annahme einer anderen Schnittseite ist nur ein Auftrag, keine PCM.
    const a = schnittAnnahmeAus({type:Ereignis.OK, annahme:s.annahme});
    if (a && (!kopf.annahme || a.streamGeneration !== kopf.annahme.streamGeneration || a.nummer > kopf.annahme.nummer)) {
      kopf.handZeitBasis = null;
      kopf.autoTransportQuittung = null;
      merkeSchnittAnnahme({type:Ereignis.OK, annahme:a});
    }
  }
  const wirkung = schnittQuittierungsstand(kopf.annahme, s, kopf.streamGeneration);
  const offen = kopf.planUnterwegs !== null || kopf.wartetAuf !== null || kopf.steuerAuftraege.size > 0;
  automationSchreiber(s && wirkung.pcm && !offen ? s.spuren : [], { ausstehend: Boolean(s) && (offen || (wirkung.steuerung && !wirkung.pcm)) });
  if (!s) {
    nachziehPlan.verwerfen();
    kopf.positionBestaetigt = false;
    kopf.annahme = null;
    kopf.eigeneAnnahme = null;
    kopf.handZeitBasis = null;
    automationTransportAbbruch(true);
    kopf.autoTransportQuittung = null;
    kopf.laeuft = false;
    kopf.standTakt = null;
    kopf.liefZuletzt = false;
    kopf.sprungEigen = false;
    el.kopfLinie.hidden = true;
    el.kopfMarke.hidden = true;
    loop.ziel = null;
    zeigeSchleife();
    zeigePlayKnopf(false);
    if (el.zeit) el.zeit.textContent = '';
    // Ein Satz des Kopfes, der noch in der Standzeile steht, geht mit der Fläche.
    if (kopf.standSatz) {
      kopf.standSatz = false;
      zeichneStand();
    }
    zeigeStelle();
    // Auch hier: Ohne Kopf faellt die Nahansicht auf die Marke zurueck.
    zeigeNahansicht();
    spektrumAuffrischen();
    vergleichKopfSetzen(null);
    return;
  }
  // Der Kopf gilt, wenn seine Stelle belegt ist: im Lauf durch gelesene PCM, im Stand durch das angewendete Ticket und
  // die Epoche, die der Spieler kennt (`schnittQuittierungsstand`, Feld `stand`). Die Spur-Istwerte oben hängen weiter
  // allein an `pcm`: Was nicht klingt, hat keinen Istwert.
  const kopfGilt = wirkung.pcm || wirkung.stand || (wirkung.bereit && liveEpocheEigen());
  if (offen || !kopfGilt) {
    vergleichKopfSetzen(null);
    if (wirkung.steuerung && !offen) {
      automationKopfUebernehmen(s);
      kopf.laeuft = s.laeuft === true;
      if (kopf.laeuft) kopf.liefZuletzt = true;
      zeigePlayKnopf(kopf.laeuft);
      // Wer im Lauf ins Lineal hinter das Ende klickt oder `Ende` drückt, bekommt den Kopf von der Engine auf das Ende
      // geklemmt: `frame === frames`, `laeuft: true`, die Epoche des Sprungs bekannt — und `pcmEpoche` bleibt die alte,
      // weil der Callback dort keinen Block mehr liest. `pcm` wird nie wahr, `stand` gilt nur für eine Fläche, die
      // steht.
      if (kopf.laeuft && kopf.letzteSteuerung !== 'scrub' && Number(s.frames) > 0 && Number(s.frame) >= Number(s.frames)) {
        transport('pause');
      }
    }
    const text = offen ? 'Auftrag wird vorbereitet …' : wirkung.steuerung
      ? ((kopf.letzteSteuerung === 'pause' ? 'Pause übernommen' : kopf.letzteSteuerung === 'stop' ? 'Stopp übernommen' : 'Steuerung übernommen') + ' · neuer Stand wartet noch')
      : wirkung.bereit ? 'Neuer Stand bereit · wartet auf Live-Abspielkopf' : 'Audiostand noch nicht bestätigt';
    zeigeSchnittWarten(text, s.laeuft === true && handZeitBasisGilt() && handZeitStatusGilt(s), offen || wirkung.steuerung);
    zeigeStelle();
    standZeile.grund(text);
    kopf.standSatz = true;
    return;
  }
  kopf.handZeitBasis = null;
  kopf.positionBestaetigt = true;
  // Die zuletzt belegte Stelle — aus gelesener PCM oder, im Stand, aus dem
  // angewendeten Sprung. Sie ist der Rückhalt für „vorige bestätigte Position“.
  if (kopf.rate > 0 && Number.isFinite(s.frame)) kopf.letzterPcmStand = {frame:s.frame, rate:kopf.rate};
  // Die Standzeile gehört dem Modellstand — der Kopf spricht dort nur, solange etwas aussteht.
  //
  // Dass der Kopf gilt, zeigen Linie, Marke, Zeit und der Play-Knopf selbst.
  if (kopf.vorschauAktiv) {
    standZeile.grund('Live-Stand übernommen · Vorschau am Ausgang');
    kopf.standSatz = true;
  } else if (kopf.standSatz) {
    kopf.standSatz = false;
    zeichneStand();
  }
  // Die Schleife ist die der Engine, nicht die dieser Seite: Sie fällt
  // drüben, wenn die Fläche kürzer wird als ihr Ende (`spiele_schnitt`).
  const sl = s.loop;
  loop.ziel = sl && Number(sl.bis) > Number(sl.von)
    ? { von: Number(sl.von), bis: Number(sl.bis) }
    : null;
  if (loop.ziel) loop.merk = loop.ziel;
  zeigeSchleife();
  automationKopfUebernehmen(s);
  kopf.laeuft = s.laeuft === true;
  kopf.takt = Number(s.takt) || 0;
  vergleichKopfSetzen(kopf.takt);
  kopf.berichtZeit = performance.now();
  if (kopf.laeuft) {
    kopfBild.melde(sekundenAnTakt(kopf.takt, modell), kopf.berichtZeit,
      loop.ziel && { von: sekundenAnTakt(loop.ziel.von, modell), bis: sekundenAnTakt(loop.ziel.bis, modell) });
  } else kopfBild.halt();
  // Der Rücksprung einer Schleife schließt einen laufenden Take auch ohne Bewegung der Hand.
  if (kopf.laeuft) automationKopfBericht(kopf.takt, loop.ziel);
  stelleFolgtDemKopf();
  // Ende der Fläche: Die Engine liefe ins Leere weiter (der Renderer hat
  // nichts mehr, der Spieler zählte Unterlauf). Der Kopf hält an und bleibt
  // am Ende stehen - wer weiter will, springt oder drückt Home.
  if (kopf.laeuft && Number(s.frames) > 0 && Number(s.frame) >= Number(s.frames)) {
    transport('pause');
  }
  kopfTaktPx = taktBreite();
  kopfEnde = flaecheEnde();
  const x = kopf.takt * kopfTaktPx;
  // Eine eigene Linie hat der Kopf nur im Lauf — oder ohne Einfügestelle. Im Stand ist die Stelle der Kopf, und im
  // Bild steht eine Linie: ihre.
  const eigeneLinie = kopf.laeuft || marke === null;
  el.kopfLinie.hidden = !eigeneLinie;
  el.kopfLinie.style.left = `calc(var(--kopf-breite) + ${x}px)`;
  el.kopfMarke.hidden = !eigeneLinie;
  el.kopfMarke.style.left = `${x}px`;
  // Der Kopf bleibt im Bild: Läuft er aus dem Fenster, blättert die Fläche um, mit
  // einem Zehntel Vorlauf; sie zieht nicht mit.
  if (kopf.laeuft && mitlaufen() && el.flaeche) {
    const f = sichtfenster();
    const links = el.flaeche.scrollLeft;
    if (x < links || x > links + f.breitePx - 24) {
      el.flaeche.scrollLeft = Math.max(0, x - f.breitePx * 0.1);
    }
  }
  uebersichtAnfordern();
  // Und die Nahansicht, mit jedem Bericht. Das ist ihr „es laeuft mit": Sie
  // haengt an derselben Zahl wie die Kopflinie.
  zeigeNahansicht();
  if (kopf.laeuft && !gleitBild) gleitBild = requestAnimationFrame(gleite);
  spektrumAuffrischen();
  zeigePlayKnopf(kopf.laeuft);
  if (el.zeit) {
    // Die Umrechnung steht im Modell (`kopfAnzeige`), damit sie einen Test
    // ohne Browser hat und Takt und Uhr aus derselben Rechnung kommen.
    const sek = abtastrate > 0 ? (Number(s.frame) || 0) / abtastrate : 0;
    el.zeit.textContent = kopfAnzeige(kopf.takt, modell, sek);
  }
  // Zuletzt das Bild der Einfügestelle: gestrichelt im Lauf, und im Stand zeigt die Uhr sie.
  zeigeStelle();
}

el.mitlaufenFeld = document.getElementById('schnitt-mitlaufen');
const MITLAUFEN_SCHLUESSEL = 'hades-schnitt-mitlaufen';
try {
  if (el.mitlaufenFeld && localStorage.getItem(MITLAUFEN_SCHLUESSEL) === 'aus') {
    el.mitlaufenFeld.checked = false;
  }
} catch {
  // kein Speicher, dann Vorgabe: an
}
el.mitlaufenFeld?.addEventListener('change', () => {
  try {
    localStorage.setItem(MITLAUFEN_SCHLUESSEL, el.mitlaufenFeld.checked ? 'an' : 'aus');
  } catch {
    // siehe oben
  }
});

function mitlaufen() {
  return !el.mitlaufenFeld || el.mitlaufenFeld.checked;
}

// ── Vorlauf / Pre-Roll
//
// Umschalt+Leertaste startet `n` Takte vor dem Kopf. Man sucht eine Stelle und
// will sie im Anlauf hoeren, nicht aus dem Stand — und danach laeuft es weiter,
// statt an der Ausgangsstelle wieder anzuhalten.
el.vorlaufFeld = document.getElementById('schnitt-vorlauf');
const VORLAUF_SCHLUESSEL = 'hades-schnitt-vorlauf';
try {
  // Erst auf `null` prüfen, dann rechnen. `Number(null)` ist `0`, und `0` ist
  // eine gültige Taktzahl.
  const roh = localStorage.getItem(VORLAUF_SCHLUESSEL);
  const gemerkt = Number(roh);
  if (el.vorlaufFeld && roh !== null && Number.isFinite(gemerkt) && gemerkt >= 0 && gemerkt <= 16) {
    el.vorlaufFeld.value = String(gemerkt);
  }
} catch {
  // kein Speicher, dann bleibt die Vorgabe aus dem HTML (2 Takte)
}
el.vorlaufFeld?.addEventListener('change', () => {
  try {
    localStorage.setItem(VORLAUF_SCHLUESSEL, String(vorlaufTakte()));
  } catch {
    // siehe oben
  }
});

/** Der eingestellte Vorlauf in Takten, geklemmt auf 0..16. */
function vorlaufTakte() {
  const n = Number(el.vorlaufFeld?.value);
  if (!Number.isFinite(n)) return 0;
  return Math.min(16, Math.max(0, Math.round(n)));
}

/**
 * Abspielen mit Vorlauf: vom Kopf `n` Takte zurueck, dann los.
 *
 * Ohne Flaeche im Abspielkopf laedt `springe()` sie ab der Stelle — dann
 * fehlt nur das `play`, und das holt `kopf.playGewuenscht` nach, wie bei
 * der normalen Leertaste.
 */
function spieleMitVorlauf() {
  // Vom Zeiger aus: im Stand die Einfügestelle, im Lauf der Kopf. Der Sprung davor versetzt die Stelle nicht.
  const ab = Math.max(0, zeigerTakt() - vorlaufTakte());
  if (!flaecheLiegt()) {
    flaecheLaden(ab, true);
    return;
  }
  transport('springen', ab);
  if (!kopf.laeuft) transport('play');
}

el.play?.addEventListener('click', playPause);
el.stopp?.addEventListener('click', () => transport('stop'));
// ── Klick und Scrubbing im Lineal
//
// Ein Klick springt, ein Zug ist hörbar. Beides hängt am selben Zeigerzug,
// unterschieden wird erst an der Schwelle: Bis drei Pixel ist es ein Klick,
// darüber ein Scrub.
const SCRUB_SCHWELLE_PX = 3;
const SCRUB_ABSTAND_MS = 60;
const scrub = { zeiger: null, laeuft: false, zuletzt: 0, takt: 0, frei: false };

function taktImLineal(e) {
  const rand = el.lineal.getBoundingClientRect();
  return Math.max(0, (e.clientX - rand.left) / taktBreite());
}

el.lineal?.addEventListener('pointerdown', (e) => {
  if (e.button !== 0) return;
  // Umschalt gehört dem Zeitbereich: Umschalt+Zug zieht ihn auf, Umschalt+Klick spannt ihn von der
  // Einfügestelle. Der Klick und der Zug ohne Umschalt bleiben, was sie sind — Einfügestelle setzen, hörbar suchen.
  if (e.shiftKey) return;
  if (e.target instanceof Element && e.target.closest(ZEITBEREICH_GRIFFE)) return;
  e.preventDefault();
  el.lineal.setPointerCapture(e.pointerId);
  scrub.zeiger = e.clientX;
  scrub.laeuft = false;
  scrub.takt = taktImLineal(e);
  scrub.frei = e.altKey;
});
el.lineal?.addEventListener('pointermove', (e) => {
  if (scrub.zeiger === null) return;
  scrub.takt = taktImLineal(e);
  // Ohne die Fläche dieser Seite im Abspielkopf gibt es nichts zu hören — dann bleibt der Zug ein Klick und lädt beim
  // Loslassen ab dieser Stelle. Auch der Plan einer alten Seite zählt nicht.
  if (!flaecheLiegt()) return;
  if (!scrub.laeuft) {
    if (Math.abs(e.clientX - scrub.zeiger) < SCRUB_SCHWELLE_PX) return;
    scrub.laeuft = true;
    scrub.zuletzt = 0;
  }
  const jetzt = performance.now();
  if (jetzt - scrub.zuletzt < SCRUB_ABSTAND_MS) return;
  scrub.zuletzt = jetzt;
  transport('scrub', scrub.takt);
});
el.lineal?.addEventListener('pointerup', (e) => {
  if (scrub.zeiger === null) return;
  scrub.zeiger = null;
  el.lineal.releasePointerCapture(e.pointerId);
  // Der letzte Takt geht immer mit — der letzte `pointermove` kann in der
  // Drossel gehangen haben, und dann stünde der Kopf 60 ms daneben.
  //
  // Beide Enden setzen die Einfügestelle.
  if (scrub.laeuft) {
    transport('scrubAus', scrub.takt);
    stelleVomTransport(scrub.takt);
  } else {
    const frei = scrub.frei || e.altKey;
    springe(Math.max(0, frei
      ? raste(scrub.takt, 0)
      : rasteAuf(scrub.takt, magnete, schnappstellen(modell, magnete))));
  }
  standZeile.hinweis = stellenSatz();
  scrub.laeuft = false;
});
el.lineal?.addEventListener('pointercancel', () => {
  if (scrub.zeiger === null) return;
  scrub.zeiger = null;
  if (scrub.laeuft) transport('scrubAus', scrub.takt);
  scrub.laeuft = false;
});

// ── Die Schleife
//
// Die Naht liegt in der Engine, nicht hier. Diese Seite setzt nur zwei Zahlen
// in Takten; der Spieler im Callback wickelt bei `bis` selbst auf `von` zurück,
// ohne auf einen Befehl zu warten.
el.loopLeiste = document.getElementById('schnitt-loopleiste');
el.loopBrace = document.getElementById('schnitt-loop');
const loop = {
  ziel: null, // {von, bis} in Takten, wie die Engine es meldet
  merk: null, // der zuletzt gesetzte Bereich — L holt ihn zurück
  zieht: null, // {anker, jetzt} während des Zugs, sonst null
};

/** Zeichnet den Bereich — den bestätigten oder den, der gerade gezogen wird. */
function zeigeSchleife() {
  if (!el.loopBrace) return;
  const b = loop.zieht
    ? { von: Math.min(loop.zieht.anker, loop.zieht.jetzt), bis: Math.max(loop.zieht.anker, loop.zieht.jetzt) }
    : loop.ziel;
  if (!b || !(b.bis > b.von)) {
    el.loopBrace.hidden = true;
    return;
  }
  el.loopBrace.hidden = false;
  el.loopBrace.style.left = `${b.von * taktBreite()}px`;
  el.loopBrace.style.width = `${(b.bis - b.von) * taktBreite()}px`;
  el.loopBrace.dataset.zieht = String(Boolean(loop.zieht));
}

/** Der Takt unter dem Zeiger, gerastet wie überall — Alt hebt das Raster auf. */
function taktAmZeiger(e) {
  const rand = el.loopLeiste.getBoundingClientRect();
  const roh = Math.max(0, (e.clientX - rand.left) / taktBreite());
  if (e.altKey) return Math.max(0, raste(roh, 0));
  return Math.max(0, rasteAuf(roh, magnete, schnappstellen(modell, magnete)));
}

/**
 * Setzt die Schleife — und sagt in jedem Fall, was geschehen ist.
 *
 * Eine Absage, die niemand sieht, ist keine Absage.
 */
function schleifeSetzen(von, bis) {
  if (!sendeAnEngine) {
    standZeile.hinweis = 'Keine Schleife: keine Verbindung zur Engine';
    return;
  }
  if (!kopf.geladen) {
    standZeile.hinweis = 'Keine Schleife ohne Fläche im Abspielkopf — erst die Leertaste';
    return;
  }
  if (!(bis > von)) {
    standZeile.hinweis = 'Keine Schleife: der Bereich hat keine Länge';
    return;
  }
  if (!sendeSchnittTransport('loop', undefined, von, bis)) return;
  loop.merk = { von, bis };
  // Die Takte zählen wie das Lineal: bei 1 beginnend, das Modell bei 0.
  standZeile.hinweis = `Schleife Takt ${taktText(von + 1)} bis ${taktText(bis + 1)} — L schaltet sie ab`;
}

function schleifeAus() {
  if (!sendeAnEngine || !kopf.geladen) return;
  if (!sendeSchnittTransport('loopAus')) return;
  standZeile.hinweis = 'Schleife aus — L holt sie zurück';
}

/**
 * Taste L: Ist eine Schleife an, geht sie aus. Sonst kommt sie über die
 * Auswahl — und ohne Auswahl über den zuletzt gezogenen Bereich. Gibt es
 * beides nicht, passiert nichts; einen Bereich zu erfinden wäre geraten.
 */
function schalteSchleife() {
  if (loop.ziel) {
    schleifeAus();
    return;
  }
  // Der Zeitbereich zuerst: Wer ihn gezogen hat, hat gesagt, was er meint — genau seine zwei Kanten.
  if (zeitbereich.bereich) {
    zeitbereichSchleife();
    return;
  }
  // Die Region unter dem Kopf zuerst. Ein Klick auf eine Region setzt den Kopf
  // an ihren Anfang und wählt ihre Clips; ohne diesen Vorrang schleifte L danach die
  // Kanten der Clips statt der Region — und ein Refrain, der mit zwei Takten Stille
  // beginnt, fienge zwei Takte zu spät an.
  const region = kopf.geladen ? regionBei(modell, kopf.takt) : null;
  if (region) {
    schleifeSetzen(region.vonTakt, region.bisTakt);
    return;
  }
  const clips = modell.clips.filter((k) => istGewaehlt(k.id));
  const b = clips.length
    ? {
      von: Math.min(...clips.map((c) => c.startTakt)),
      bis: Math.max(...clips.map((c) => c.startTakt + c.laengeTakte)),
    }
    : loop.merk;
  // Und wenn es nichts zu schleifen gibt, wird das gesagt. Eine Schleife zu
  // erfinden wäre geraten; schweigend nichts zu tun ist aber ununterscheidbar von
  // einer Taste, die nicht ankommt.
  if (b) schleifeSetzen(b.von, b.bis);
  else standZeile.hinweis = 'Keine Schleife: erst Clips wählen oder über dem Lineal einen Bereich ziehen';
}

el.loopLeiste?.addEventListener('pointerdown', (e) => {
  if (e.button !== 0 || !kopf.geladen) return;
  e.preventDefault();
  el.loopLeiste.setPointerCapture(e.pointerId);
  const t = taktAmZeiger(e);
  loop.zieht = { anker: t, jetzt: t };
  zeigeSchleife();
});
el.loopLeiste?.addEventListener('pointermove', (e) => {
  if (!loop.zieht) return;
  loop.zieht.jetzt = taktAmZeiger(e);
  zeigeSchleife();
});
el.loopLeiste?.addEventListener('pointerup', (e) => {
  if (!loop.zieht) return;
  const von = Math.min(loop.zieht.anker, loop.zieht.jetzt);
  const bis = Math.max(loop.zieht.anker, loop.zieht.jetzt);
  loop.zieht = null;
  // Ein Klick ohne Zug ist kein Bereich — er schaltet die Schleife ab.
  // Ein Bereich ohne Länge käme drüben ohnehin als badRequest zurück.
  if (bis - von < 1 / SCHLAEGE_JE_TAKT / 2) schleifeAus();
  else schleifeSetzen(von, bis);
  zeigeSchleife();
  el.loopLeiste.releasePointerCapture(e.pointerId);
});
el.loopLeiste?.addEventListener('pointercancel', () => {
  loop.zieht = null;
  zeigeSchleife();
});

// ── Der Zeitbereich
//
// Umschalt im Lineal spannt einen Zeitbereich — er steht als Band im Lineal und als Schleier über allen Spuren,
// und Kopieren, Löschen und die Schleife meinen dann ihn. Eine Auswahl zur Zeit.

/** Was im Lineal dem Zeitbereich gehört und nicht dem Klick oder dem Scrub — die zwei Kanten und das Etikett. */
const ZEITBEREICH_GRIFFE = '.schnitt-zeitbereich-griff, .schnitt-zeitbereich-etikett';

/**
 * Ab wie vielen Pixeln ein Druck ein Zug ist — vier, die Zahl, die auf der Fläche den Rahmen vom Klick trennt
 * (`RAHMEN_SCHWELLE`). Sie steht hier ein zweites Mal, weil dieser Block beim Laden vor jener Zeile läuft: Die Züge
 * der Kacheln werden beim Zeichnen angemeldet, die des Zeitbereichs einmal, hier.
 */
const ZEITBEREICH_SCHWELLE_PX = 4;

/** Unter dieser Breite des Bandes zeigt der Reiter nur sein Zeichen (siehe `zeigeZeitbereich`). */
const ZEITBEREICH_KNAPP_PX = 108;

el.zeitbereichBand = document.createElement('div');
el.zeitbereichBand.className = 'schnitt-zeitbereich-band';
el.zeitbereichBand.hidden = true;
el.zeitbereichBand.dataset.zieht = '';
el.zeitbereichGriffe = ['links', 'rechts'].map((seite) => {
  const griff = document.createElement('button');
  griff.type = 'button';
  griff.className = 'schnitt-zeitbereich-griff';
  griff.dataset.seite = seite;
  // Ein Schieber, kein Knopf: Er stellt eine Stelle, und die Vorlesung sagt sie (`aria-valuetext` in `zeigeZeitbereich`).
  griff.setAttribute('role', 'slider');
  griff.setAttribute('aria-orientation', 'horizontal');
  griff.setAttribute('aria-label', seite === 'links' ? 'Anfang des Zeitbereichs' : 'Ende des Zeitbereichs');
  el.zeitbereichBand.append(griff);
  return griff;
});
el.zeitbereichEtikett = document.createElement('button');
el.zeitbereichEtikett.type = 'button';
el.zeitbereichEtikett.className = 'schnitt-zeitbereich-etikett';
el.zeitbereichEtikett.setAttribute('aria-haspopup', 'menu');
el.zeitbereichEtikettText = document.createElement('span');
el.zeitbereichEtikett.append(symbol('schieben', 12), el.zeitbereichEtikettText);
el.zeitbereichBand.append(el.zeitbereichEtikett);
el.zeitbereichSchleier = document.createElement('div');
el.zeitbereichSchleier.className = 'schnitt-zeitbereich-schleier';
el.zeitbereichSchleier.setAttribute('aria-hidden', 'true');
el.zeitbereichSchleier.hidden = true;
el.zeitbereichSchleier.dataset.zieht = '';
// Woher der Inhalt kommt, solange er verschoben wird. Nur im Zug am Etikett da.
el.zeitbereichUrsprung = document.createElement('div');
el.zeitbereichUrsprung.className = 'schnitt-zeitbereich-ursprung';
el.zeitbereichUrsprung.setAttribute('aria-hidden', 'true');
el.zeitbereichUrsprung.hidden = true;
// Lineal und Spuren können beim Laden schon gezeichnet sein, bevor dieser Block läuft: einmal hier anhängen —
// jeder spätere Neubau tut es selbst (`zeichneLineal`, `zeichneSpuren`).
el.lineal?.append(el.zeitbereichBand);
el.spuren?.append(el.zeitbereichUrsprung, el.zeitbereichSchleier);

/** Die Länge eines Bereichs in Worten: „2 Takte“, „1 Takt“, „0,25 Takte“. */
function zeitbereichLaenge(b) {
  const n = Math.round((b.bis - b.von) * 10000) / 10000;
  return `${taktText(n)} ${n === 1 ? 'Takt' : 'Takte'}`;
}

/** Der Bereich in einem Satz, wie die Fußzeile ihn sagt: „Zeitbereich 3.1.1 bis 5.1.1 · 2 Takte“. */
function zeitbereichSatz(b = zeitbereich.bereich) {
  if (!b) return 'Kein Zeitbereich';
  return `Zeitbereich ${positionText(b.von)} bis ${positionText(b.bis)} · ${zeitbereichLaenge(b)}`;
}

/**
 * Zeichnet den Zeitbereich — den, der gilt, oder den, der gerade gezogen wird.
 *
 * In `calc(… * var(--takt))` und nicht in Pixeln, wie das Regionenband: Beim Zoomen wandert das Bild von selbst
 * mit, ohne dass jemand es neu stellt. Ein Bild, das während eines Zugs steht, ist gestrichelt (`data-zieht`) — es
 * gilt noch nicht, wie der Schleifenbogen im Zug.
 */
function zeigeZeitbereich() {
  const band = el.zeitbereichBand;
  const schleier = el.zeitbereichSchleier;
  if (!band || !schleier) return;
  const b = zeitbereich.zug ?? zeitbereich.bereich;
  const da = !!b && b.bis > b.von;
  // Verschwindet der Bereich, während der Fokus an einer Kante oder am Reiter steht (Esc, eine Clipwahl), geht der
  // Fokus an die Fläche und nicht an `body`: Von dort gehen Tab und die Pfeiltasten weiter.
  if (!da && !band.hidden && band.contains(document.activeElement)) flaecheFokussieren();
  band.hidden = !da;
  schleier.hidden = !da;
  // Der Ursprung steht nur, solange der Inhalt verschoben wird — und nur, wenn er woanders liegt als das Ziel.
  const ursprung = el.zeitbereichUrsprung;
  const alt = zeitbereich.zug?.art === 'schieben' ? zeitbereich.bereich : null;
  if (ursprung) ursprung.hidden = !(alt && da && alt.von !== b.von);
  if (!da) return;
  const art = zeitbereich.zug ? zeitbereich.zug.art : '';
  band.dataset.zieht = art;
  schleier.dataset.zieht = art;
  legeAufTakte(band, b.von, b.bis);
  // Bis zur letzten Spur, nicht über die Knopfzeile „+ Spur“ darunter.
  const fuss = el.spuren?.querySelector(':scope > .schnitt-spurzahl');
  const unten = `${fuss ? fuss.offsetHeight : 0}px`;
  const lege = (teil, von, bis) => {
    teil.style.left = `calc(var(--kopf-breite) + ${von} * var(--takt))`;
    teil.style.width = `calc(${bis - von} * var(--takt))`;
    teil.style.bottom = unten;
  };
  lege(schleier, b.von, b.bis);
  if (ursprung && !ursprung.hidden) lege(ursprung, alt.von, alt.bis);
  // Der Reiter trägt die Länge, solange das Band breit genug ist; darunter nur sein Zeichen — er ist immer da, weil
  // er über dem Band sitzt und nichts im Lineal verdeckt. Die Schwelle lässt der Schleifenleiste Platz: Der
  // Reiter sitzt in ihrer Zeile, und mit der Länge darin ist er rund 64 px breit.
  const px = (b.bis - b.von) * taktBreite();
  el.zeitbereichEtikett.dataset.knapp = String(px < ZEITBEREICH_KNAPP_PX);
  el.zeitbereichEtikettText.textContent = zeitbereichLaenge(b);
  el.zeitbereichEtikett.setAttribute('aria-label',
    `${zeitbereichSatz(b)} — Befehle öffnen; Ziehen oder Pfeiltasten verschieben den Inhalt`);
  el.zeitbereichGriffe[0].setAttribute('aria-valuetext', positionText(b.von));
  el.zeitbereichGriffe[1].setAttribute('aria-valuetext', positionText(b.bis));
}

/**
 * Setzt den Zeitbereich — oder hebt ihn mit `null` auf.
 *
 * Die Einfügestelle steht danach an seinem Anfang: Dort spielt die Leertaste (man hört, was man gewählt hat), und
 * dort beginnt, was `Strg+V` einfügt. Im Stand über `springe` (die Fläche liegt danach im Abspielkopf — die Schleife
 * auf den Bereich geht sofort), im Lauf nur die Stelle: Wer beim Hören einen Bereich zieht, will die Wiedergabe
 * nicht springen hören.
 *
 * @param {{von: number, bis: number}|null} b
 * @param {{stelle?: boolean, sag?: boolean}} [wie] `stelle: false` lässt die Einfügestelle, wo sie ist (Kantenzug).
 */
function setzeZeitbereich(b, wie = {}) {
  zeitbereich.zug = null;
  zeitbereich.bereich = b ? { von: b.von, bis: b.bis } : null;
  if (b) {
    if (gewaehlt.size) leereAuswahl();
    if (wie.stelle !== false) {
      if (kopf.geladen && kopf.laeuft) setzeMarke(b.von, true, markeSpur, false);
      else springe(b.von);
    }
  }
  zeigeAuswahl();
  zeigeZeitbereich();
  if (wie.sag !== false) {
    standZeile.hinweis = b
      ? `${zeitbereichSatz(b)} — Entf leert, Umschalt+Entf nimmt die Zeit heraus, Strg+C kopiert, L schleift, Esc hebt auf`
      : 'Zeitbereich aufgehoben';
  }
}

/** Der Takt unter dem Zeiger im Lineal, gerastet wie überall — Alt hebt das Raster auf. */
function zeitbereichTakt(e) {
  const roh = taktImLineal(e);
  if (e.altKey) return Math.max(0, raste(roh, 0));
  return Math.max(0, rasteAuf(roh, magnete, schnappstellen(modell, magnete)));
}

/** Eine Rasterstufe in Takten — für die Pfeiltasten an Kante und Etikett (Umschalt: ein Sechzehntel). */
function zeitbereichSchritt(e) {
  const stufe = e && e.shiftKey ? RASTER_FEIN : (rasterStufe(magnete) || RASTER_FEIN);
  return 1 / stufe;
}

/** Der Druck im Lineal, der einen Zeitbereich beginnt — gemerkt in der Fangphase, gelesen von `ziehe()`. */
let zeitbereichDruck = null;
el.lineal?.addEventListener('pointerdown', (e) => {
  const eigen = e.target instanceof Element && e.target.closest(`${ZEITBEREICH_GRIFFE}, .schnitt-marken-fahne`);
  zeitbereichDruck = e.button === 0 && e.shiftKey && !eigen ? { takt: zeitbereichTakt(e) } : null;
}, true);

if (el.lineal) {
  // Über `ziehe()`: ein Zeiger, Capture, alle Ausgänge (Escape, `pointercancel`, verlorenes Capture,
  // Fensterwechsel), Rollen am Rand. Der Takt kommt aus dem Ereignis und nicht aus `dx` — das Lineal rollt mit der
  // Fläche, und seine Kante sagt jederzeit, wo der Zeiger in der Zeit steht.
  ziehe(el.lineal, {
    aktiv: () => zeitbereichDruck !== null,
    nicht: `${ZEITBEREICH_GRIFFE}, .schnitt-marken-fahne`,
    einheit: 1,
    schwelle: ZEITBEREICH_SCHWELLE_PX,
    rollen: flaecheRollen({ senkrecht: false }),
    lies: () => (zeitbereichDruck ? { anker: zeitbereichDruck.takt, jetzt: zeitbereichDruck.takt } : null),
    bewege: (p, dx, dy, e) => ({
      anker: p.anker,
      jetzt: e && typeof e.clientX === 'number' ? zeitbereichTakt(e) : p.jetzt,
    }),
    vorschau: (p, laeuft, info) => {
      if (!laeuft || info?.abgebrochen) {
        zeitbereichDruck = null;
        zeitbereich.zug = null;
        zeigeZeitbereich();
        if (info?.abgebrochen && info.bewegt) standZeile.hinweis = zeitbereich.bereich ? zeitbereichSatz() : 'Zeitbereich verworfen';
        return;
      }
      const von = Math.min(p.anker, p.jetzt);
      const bis = Math.max(p.anker, p.jetzt);
      zeitbereich.zug = { von, bis, art: 'neu' };
      zeigeZeitbereich();
      standZeile.hinweis = bis > von ? zeitbereichSatz({ von, bis }) : 'Zeitbereich: weiterziehen';
    },
    ablegen: (p, info) => {
      zeitbereichDruck = null;
      zeitbereich.zug = null;
      if (!info.bewegt) {
        // Umschalt+Klick spannt von der Einfügestelle bis hierher. Ohne Stelle gibt es keinen Anker — dann sagt
        // es die Fußzeile, statt einen Anfang zu erfinden.
        if (marke === null) {
          zeigeZeitbereich();
          standZeile.hinweis = 'Kein Zeitbereich: erst die Einfügestelle setzen — oder mit Umschalt im Lineal ziehen';
          return;
        }
        const b = bereichOrdnen(marke, p.anker);
        if (b) setzeZeitbereich(b);
        else {
          zeigeZeitbereich();
          standZeile.hinweis = 'Kein Zeitbereich: Die Stelle liegt auf der Einfügestelle';
        }
        return;
      }
      const b = bereichOrdnen(p.anker, p.jetzt);
      if (b) setzeZeitbereich(b);
      else {
        zeigeZeitbereich();
        standZeile.hinweis = 'Kein Zeitbereich: zu kurz — mindestens ein Sechzehntel';
      }
    },
  });
}

// Die zwei Kanten: derselbe Zug, dieselben Pfeiltasten. Kreuzt eine Kante die andere, ordnet `bereichOrdnen`.
for (const griff of el.zeitbereichGriffe) {
  const links = griff.dataset.seite === 'links';
  ziehe(griff, {
    aktiv: () => zeitbereich.bereich !== null,
    einheit: 1,
    rollen: flaecheRollen({ senkrecht: false }),
    lies: () => (zeitbereich.bereich ? { ...zeitbereich.bereich } : null),
    bewege: (p, dx, dy, e) => {
      const alt = links ? p.von : p.bis;
      let neu;
      if (e && e.type === 'keydown') neu = alt + Math.sign(dx) * zeitbereichSchritt(e);
      else {
        const roh = Math.max(0, alt + dx / taktBreite());
        neu = e && e.altKey ? raste(roh, 0) : rasteAuf(roh, magnete, schnappstellen(modell, magnete));
      }
      neu = Math.max(0, neu);
      return links ? { von: neu, bis: p.bis } : { von: p.von, bis: neu };
    },
    vorschau: (p, laeuft, info) => {
      if (!laeuft) {
        zeitbereich.zug = null;
        if (info?.abgebrochen) zeigeZeitbereich();
        return;
      }
      const von = Math.min(p.von, p.bis);
      const bis = Math.max(p.von, p.bis);
      zeitbereich.zug = { von, bis, art: links ? 'links' : 'rechts' };
      zeigeZeitbereich();
      standZeile.hinweis = zeitbereichSatz({ von, bis });
    },
    ablegen: (p, info) => {
      zeitbereich.zug = null;
      const b = info.bewegt ? bereichOrdnen(p.von, p.bis) : null;
      if (!b) {
        zeigeZeitbereich();
        if (info.bewegt) standZeile.hinweis = `Zu kurz — der Bereich bleibt: ${zeitbereichSatz()}`;
        return;
      }
      setzeZeitbereich(b, { stelle: false });
    },
  });
}

// Das Etikett: Zug oder Pfeiltasten verschieben den Inhalt (ein Schritt im Verlauf), ein Klick öffnet die Befehle.
ziehe(el.zeitbereichEtikett, {
  aktiv: () => zeitbereich.bereich !== null,
  einheit: 1,
  schwelle: ZEITBEREICH_SCHWELLE_PX,
  rollen: flaecheRollen({ senkrecht: false }),
  lies: () => (zeitbereich.bereich ? { ...zeitbereich.bereich, nach: zeitbereich.bereich.von, x: 0, y: 0 } : null),
  bewege: (p, dx, dy, e) => {
    let nach;
    if (e && e.type === 'keydown') nach = p.von + Math.sign(dx) * zeitbereichSchritt(e);
    else {
      const roh = Math.max(0, p.von + dx / taktBreite());
      nach = e && e.altKey ? raste(roh, 0) : rasteAuf(roh, magnete, schnappstellen(modell, magnete));
    }
    return { ...p, nach: Math.max(0, nach), x: e?.clientX ?? 0, y: e?.clientY ?? 0 };
  },
  vorschau: (p, laeuft, info) => {
    if (!laeuft) {
      zeitbereich.zug = null;
      if (info?.abgebrochen) {
        zeigeZeitbereich();
        if (info.bewegt) standZeile.hinweis = `Verschieben abgebrochen — ${zeitbereichSatz()}`;
      }
      return;
    }
    zeitbereich.zug = { von: p.nach, bis: p.nach + (p.bis - p.von), art: 'schieben' };
    zeigeZeitbereich();
    // Die Landestelle und ob es dort geht — aus derselben Rechnung wie die Tat (`bereichVerschieben`). Und ob er
    // dort überblendet: Das Modell lässt eine Lage in liegendem Material bis zur halben Länge zu und macht eine
    // Kreuzblende daraus.
    const probe = p.nach === p.von ? null : bereichVerschieben(modell, p.von, p.bis, p.nach, 'zv');
    standZeile.hinweis = probe?.klage
      ? `Inhalt nach ${positionText(p.nach)} — geht dort nicht: ${probe.klage}`
      : `Inhalt nach ${positionText(p.nach)}${probe?.ueberblendet ? ` — ${zeitbereichBlendSatz(probe.ueberblendet)}` : ''}`
        + ' — loslassen legt ab, Esc bricht ab';
  },
  ablegen: (p, info) => {
    zeitbereich.zug = null;
    if (!info.bewegt) {
      zeigeZeitbereich();
      // Einen Zug später, nicht in diesem `pointerup`: Das Menü ist ein `popover`, und der Browser schliesst ein
      // Popover, das während eines Klicks aufgeht, mit demselben Klick wieder.
      setTimeout(zeitbereichMenueAmEtikett, 0);
      return;
    }
    zeitbereichVerschieben(p.nach);
  },
});

/** Öffnet die Befehle unter dem Reiter — für den Klick und für Enter und Leertaste. */
function zeitbereichMenueAmEtikett() {
  if (!zeitbereich.bereich) return;
  const r = el.zeitbereichEtikett.getBoundingClientRect();
  // Unter dem Lineal, nicht unter dem Reiter: So bleibt der Bereich im Lineal lesbar, während das Menü offen ist.
  const lineal = el.lineal?.getBoundingClientRect();
  zeitbereichMenue(r.left, (lineal ? lineal.bottom : r.bottom) + 2);
}
// Enter und Leertaste auf dem Etikett öffnen die Befehle (der Klick mit der Maus kommt über `ablegen`).
el.zeitbereichEtikett.addEventListener('keydown', (e) => {
  if (e.key !== 'Enter' && e.key !== ' ' && e.code !== 'Space') return;
  e.preventDefault();
  e.stopPropagation();
  zeitbereichMenueAmEtikett();
});

/** Die Vorsilbe der Kennungen, die eine Tat am Zeitbereich vergibt — aus der Uhr, wie bei jedem Schnitt der Fläche. */
function zeitbereichBasis() {
  return `c${Date.now().toString(36)}z`;
}

/** `Strg+C` mit Zeitbereich: sein Inhalt in die Ablage — die Fläche bleibt, wie sie ist. */
function zeitbereichKopieren() {
  const b = zeitbereich.bereich;
  if (!b) return;
  const r = bereichKopieren(modell, b.von, b.bis, zeitbereichBasis());
  if (r.klage) {
    standZeile.hinweis = `Kopieren geht nicht: ${r.klage}`;
    return;
  }
  ablage = r.ablage;
  zeigeBand();
  standZeile.hinweis = `Zeitbereich kopiert (${zeitbereichLaenge(b)}, ${r.anzahl} Clip${r.anzahl === 1 ? '' : 's'}) — `
    + 'in eine Spur oder ins Lineal klicken, Strg+V setzt ihn dort ein';
}

/**
 * `Entf` (die Zeit bleibt als Stille) und `Umschalt+Entf` (die Zeit verschwindet, alles rückt nach) mit Zeitbereich.
 *
 * Mit Nachrücken hat der Bereich danach keine Zeit mehr: Er wird aufgehoben, und die Einfügestelle steht an der Naht.
 */
function zeitbereichLoeschen(nachruecken) {
  const b = zeitbereich.bereich;
  if (nachruecken && b && projektName()) { void zeitbereichEngineEntfernen({ ...b }); return; }
  if (!b) return;
  const r = bereichLoeschen(modell, b.von, b.bis, { nachruecken, idBasis: zeitbereichBasis() });
  if (r.klage) {
    standZeile.hinweis = `${nachruecken ? 'Zeit herausnehmen' : 'Leeren'} geht nicht: ${r.klage}`;
    return;
  }
  const laenge = zeitbereichLaenge(b);
  zeitbereichTat(r.modell, nachruecken ? null : b, nachruecken ? 'Zeit herausgenommen' : 'Zeitbereich geleert');
  const clips = `${r.weg} Clip${r.weg === 1 ? '' : 's'}`;
  standZeile.hinweis = nachruecken
    ? `${laenge} herausgenommen ab ${positionText(b.von)} (${clips} weg) — alle Spuren sind nachgerückt`
    : `Zeitbereich geleert: ${clips} weg, die Zeit bleibt`
      + (r.abschnitte ? ` — ${r.abschnitte} Abschnitt${r.abschnitte === 1 ? ' bleibt' : 'e bleiben'} liegen (erst auflösen)` : '');
}

let zeitbereichEngineLaeuft = false;
async function zeitbereichEngineEntfernen(b) {
  if (zeitbereichEngineLaeuft) return;
  zeitbereichEngineLaeuft = true;
  const name = projektName(), basis = schreiben(modell);
  try {
    if (projektUngesichert()) await sichereProjektStand();
    if (projektName() !== name || schreiben(modell) !== basis) {
      standZeile.hinweis = 'Die Fläche wurde inzwischen geändert — Zeitbereich erneut wählen.';
      return;
    }
    const vor = letzterStand;
    const ok = await abschnittTat({ tat: 'zeitEntfernen', vonTakt: b.von, bisTakt: b.bis }, 'Zeit herausnehmen',
      { behalteAuswahl: true, behalteBahnen: true, meldeErfolg: false });
    if (!ok) return;
    const gleich = zeitbereich.bereich?.von === b.von && zeitbereich.bereich?.bis === b.bis;
    const vorher = gleich ? b : zeitbereich.bereich;
    const nachher = gleich ? null : vorher;
    zeitbereichSchritte.push({ vor, nach: letzterStand, vorher, nachher, name: 'Zeit herausgenommen' });
    if (zeitbereichSchritte.length > ZEITBEREICH_SCHRITTE_MAX) zeitbereichSchritte.shift();
    if (gleich) setzeZeitbereich(null, { sag: false });
    await automationNeuLesen();
    standZeile.hinweis = 'Zeit herausgenommen — Marken, Regionen und Automation sind mitgerückt';
  } catch (fehler) { standZeile.hinweis = `Zeit herausnehmen ging nicht: ${fehler?.message ?? fehler}`; }
  finally { zeitbereichEngineLaeuft = false; }
}

/** Trägt den Inhalt des Bereichs an eine andere Stelle; der Bereich steht danach dort. */
function zeitbereichVerschieben(nach) {
  const b = zeitbereich.bereich;
  if (!b) return;
  const r = bereichVerschieben(modell, b.von, b.bis, nach, zeitbereichBasis());
  if (r.klage) {
    zeigeZeitbereich();
    standZeile.hinweis = `Verschieben geht nicht: ${r.klage}`;
    return;
  }
  zeitbereichTat(r.modell, { von: nach, bis: nach + (b.bis - b.von) }, 'Zeitbereich verschoben');
  const n = r.bewegt.length;
  standZeile.hinweis = `${n} Clip${n === 1 ? '' : 's'} von ${positionText(b.von)} nach ${positionText(nach)} verschoben`
    + (r.ueberblendet ? ` — ${zeitbereichBlendSatz(r.ueberblendet)}` : '');
}

/** „1 Stück überblendet dort mit dem, was liegt“ — der Satz zur stillen Kreuzblende am Ziel (`bereichVerschieben`). */
function zeitbereichBlendSatz(n) {
  return `${n} Stück${n === 1 ? ' überblendet' : 'e überblenden'} dort mit dem, was liegt`;
}

/**
 * Führt eine Tat am Zeitbereich aus: Ein `aendere()`, also ein Schritt im Verlauf.
 *
 * @param {object} neu Das Modell nach der Tat.
 * @param {{von: number, bis: number}|null} nachher Wo der Bereich danach steht — `null`, wenn er mit der Tat vergeht.
 * @param {string} name Wie der Schritt heisst (das Band nennt ihn vor Strg+Z).
 */
function zeitbereichTat(neu, nachher, name) {
  const vor = letzterStand;
  const vorher = zeitbereich.bereich ? { ...zeitbereich.bereich } : null;
  zeitbereich.bereich = nachher ? { von: nachher.von, bis: nachher.bis } : null;
  aendere(neu);
  if (vor !== null && letzterStand !== null && letzterStand !== vor) {
    zeitbereichSchritte.push({ vor, nach: letzterStand, vorher, nachher: zeitbereich.bereich ? { ...zeitbereich.bereich } : null, name });
    if (zeitbereichSchritte.length > ZEITBEREICH_SCHRITTE_MAX) zeitbereichSchritte.shift();
  }
  zeigeAuswahl();
  zeigeZeitbereich();
  zeigeBand();
}

/** Der Schritt am Zeitbereich, der genau zwischen diesen zwei Ständen liegt — der jüngste, oder `null`. */
function zeitbereichSchrittZwischen(vor, nach) {
  for (let i = zeitbereichSchritte.length - 1; i >= 0; i -= 1) {
    const s = zeitbereichSchritte[i];
    if (s.vor === vor && s.nach === nach) return s;
  }
  return null;
}

/**
 * Führt den Zeitbereich mit, wenn die Fläche von einem Stand auf einen anderen wechselt (Rückgängig, Wiederholen).
 *
 * Gerufen, bevor gezeichnet wird — `zeichneSpuren` zeigt ihn. Steht er wieder, ist die Clipauswahl leer: eine
 * Auswahl zur Zeit, wie überall.
 */
function zeitbereichNachWechsel(von, nach) {
  if (von === null || nach === null) return;
  const zurueck = zeitbereichSchrittZwischen(nach, von);
  const vor = zurueck ? null : zeitbereichSchrittZwischen(von, nach);
  if (!zurueck && !vor) return;
  const b = zurueck ? zurueck.vorher : vor.nachher;
  zeitbereich.zug = null;
  zeitbereich.bereich = b ? { von: b.von, bis: b.bis } : null;
  if (b) leereAuswahl();
}

/** `L` mit Zeitbereich: die Schleife genau über ihn. */
function zeitbereichSchleife() {
  const b = zeitbereich.bereich;
  if (b) schleifeSetzen(b.von, b.bis);
}

/** Übergibt den Bereich der Exportkarte: „Von Takt … bis Takt …“ ist vorgewählt und ausgefüllt. */
function zeitbereichExport() {
  const b = zeitbereich.bereich;
  if (!b) return;
  // Der Fokus geht auf die Fläche, bevor die Karte ihn sich merkt.
  flaecheFokussieren();
  exportBereichVorgeben(b.von, b.bis);
  standZeile.hinweis = `Export-Bereich übernommen: Takt ${taktText(b.von + 1)} bis ${taktText(b.bis + 1)}`;
}

/**
 * `B`: einen Zeitbereich ohne Maus anlegen — über die gewählten Clips, sonst ein Takt ab der Einfügestelle.
 * Der Fokus geht auf seine rechte Kante: Die Pfeiltasten ziehen ihn von dort auf.
 */
function zeitbereichAnlegen() {
  const aus = auswahlBereich();
  let b = aus ? bereichOrdnen(aus.vonTakt, aus.bisTakt) : null;
  if (!b) {
    if (marke === null) {
      standZeile.hinweis = 'Kein Zeitbereich: erst die Einfügestelle setzen oder Clips wählen';
      return;
    }
    b = bereichOrdnen(marke, marke + 1);
  }
  if (!b) return;
  setzeZeitbereich(b);
  setTimeout(() => el.zeitbereichGriffe[1]?.focus({ preventScroll: true }), 0);
}

/** Die Befehle am Zeitbereich als Menü — am Etikett, auf dem Rechtsklick im Lineal und in den Bahnen. */
function zeitbereichMenue(x, y) {
  const b = zeitbereich.bereich;
  if (!b) return;
  const inhalt = bereichInhalt(modell, b.von, b.bis);
  const leer = inhalt.ganz + inhalt.angeschnitten === 0;
  kontextmenue.zeige(x, y, [
    {
      wort: 'Kopieren', symbol: 'kopie', taste: 'Strg + C', tut: zeitbereichKopieren,
      grund: leer ? 'Im Bereich liegt kein Clip' : '',
    },
    {
      wort: 'Leeren — die Zeit bleibt', symbol: 'weg', taste: 'Entf', tut: () => zeitbereichLoeschen(false),
      grund: leer ? 'Im Bereich liegt kein Clip' : '',
    },
    {
      wort: 'Zeit herausnehmen — alles rückt nach', symbol: 'nachrueckenalle', taste: 'Umschalt + Entf',
      tut: () => zeitbereichLoeschen(true),
    },
    { wort: 'Schleife auf den Bereich', symbol: 'schleife', taste: 'L', trenner: true, tut: zeitbereichSchleife },
    { wort: 'Als Export-Bereich …', symbol: 'export', tut: zeitbereichExport },
    { wort: 'Bereich aufheben', symbol: 'x', taste: 'Esc', trenner: true, tut: () => setzeZeitbereich(null) },
  ], zeitbereichSatz(b));
}

// Rechtsklick im Lineal: innerhalb des Bereichs seine Befehle.
el.lineal?.addEventListener('contextmenu', (e) => {
  const b = zeitbereich.bereich;
  if (!b) return;
  const takt = taktImLineal(e);
  if (takt < b.von || takt > b.bis) return;
  e.preventDefault();
  zeitbereichMenue(e.clientX, e.clientY);
});

/**
 * Eingabearten, die kein Textfeld sind.
 *
 * In einem Textfeld heisst Strg+C „Text kopieren", und die Fläche hat sich
 * herauszuhalten. Ein Kästchen und ein Knopf-Input tragen keinen Text — dort gibt
 * es nichts zu kopieren, und die Kürzel gelten weiter.
 */
const SCHALTER_ARTEN = new Set(['checkbox', 'radio', 'button', 'submit', 'reset']);

/** Bedient sich dieses Element selbst mit Leertaste und Enter? */
function bedientSichSelbst(ziel) {
  return ziel instanceof HTMLButtonElement
    || ziel instanceof HTMLAnchorElement
    || (ziel instanceof HTMLInputElement && SCHALTER_ARTEN.has(ziel.type))
    || (ziel instanceof HTMLElement && ziel.getAttribute('role') === 'button');
}

/**
 * Nach einem Mausklick gibt ein Knopf den Fokus zurück.
 *
 * Ohne das drückt die Leertaste den zuletzt angeklickten Knopf ein zweites Mal:
 * Wer auf „Stopp" klickt und danach die Leertaste drückt, stoppt wieder, statt zu
 * spielen.
 *
 * `e.detail > 0` unterscheidet Maus von Tastatur: Ein Klick, den Leertaste
 * oder Enter auslöst, trägt `detail === 0`.
 */
document.addEventListener('click', (e) => {
  const knopf = e.target instanceof Element ? e.target.closest('button') : null;
  if (!knopf || e.detail === 0) return;
  setTimeout(() => {
    if (document.activeElement !== knopf) return;
    // In einer offenen Karte bleibt der Fokus in der Karte. Sie ist ein
    // eigener Bereich mit eigenen Knoepfen; ihn auf die Flaeche dahinter zu
    // setzen waere schlimmer als ihn stehen zu lassen.
    if (knopf.closest('.kuerzel-karte')) { knopf.blur(); return; }
    // Das schwebende FX-Fenster hat eine eigene Tab-Reihenfolge. Die globale
    // Klickregel darf seine Tasten nicht auf die Auswahl der Flaeche ziehen.
    if (knopf.closest('.schnitt-fx-editor')) return;
    // Und seine Tuer auch nicht: Sie oeffnet das Fenster, und Escape gibt ihr den Fokus zurueck (`schnitt-fx-ui.js`,
    // `schliesse`). Dieser Zeitgeber laeuft nach Eingaben, die schon anstehen.
    if (knopf.closest('.schnitt-fx-tuer')) return;
    // Und in einem offenen Feld der obersten Ebene bleibt er auf dem Schalter. Das Feld bleibt nach einem Schalter
    // offen, und Escape muss es schließen können.
    if (knopf.closest(':popover-open')) return;
    // `aria-expanded` sagt es für jeden solchen Knopf, nicht nur für diesen einen.
    if (knopf.getAttribute('aria-expanded') === 'true') return;
    // Nicht `blur()`, sondern zurueck. `blur()` setzt den Fokus auf `body`.
    fokusZurueck();
    // Und wenn es keine Flaeche gibt (andere Seite, fruehes Bild), geht der Fokus
    // wenigstens weg vom Knopf.
    if (document.activeElement === knopf) knopf.blur();
  }, 0);
});

const SCHNITT_BEFEHLE = {
  inspektor(e) {
    // I klappt den Inspektor auf und zu — dasselbe wie der Griff im Band.
    e.preventDefault();
    schalteInspektor();
  },
  spielen(e) {
    e.preventDefault();
    // Umschalt: mit Vorlauf, sonst wie immer.
    if (e.shiftKey) spieleMitVorlauf();
    else playPause();
  },
  anfang(e) {
    e.preventDefault();
    springe(0);
    standZeile.hinweis = stellenSatz();
  },
  ende(e) {
    // Ende setzt die Einfügestelle ans Ende der Fläche - das Gegenstück zu Pos1, und wie dort springt ein
    // laufender Kopf mit. In Eingabefeldern und Schiebern greift es nicht (`tippt` im Hörer darunter).
    e.preventDefault();
    springe(flaecheEnde());
    standZeile.hinweis = stellenSatz();
  },
  zoom(e) {
    // Wer eine Schnittstelle sucht, will sie gross sehen; die Auswahl sieht er
    // ohnehin.
    e.preventDefault();
    if (e.shiftKey || marke === null) zoomeAufAuswahl();
    else zoomeAufMarke();
  },
  schleife(e) {
    // L schaltet die Schleife — über dem gewählten Clip, sonst über dem zuletzt
    // gezogenen Bereich.
    e.preventDefault();
    schalteSchleife();
  },
  region(e) {
    // R legt eine Region über die Auswahl, Umschalt+R zwischen die beiden Marken um
    // den Kopf. Danach steht das Namensfeld offen.
    e.preventDefault();
    if (e.shiftKey) regionAusMarken();
    else regionAusAuswahl();
  },
  warp(e) {
    // W schaltet den Tempo-Angleich des gewaehlten Clips. W wie Warp - der Name,
    // unter dem jeder DAW-Nutzer das kennt; T (Tempo) ist an das Teilen an der Marke
    // vergeben.
    e.preventDefault();
    const id = ersterGewaehlter();
    if (id) schalteWarp(id);
  },
  teilenKopf(e) {
    // Split am Kopf: S und Strg+E wie in verbreiteten Schnittprogrammen.
    e.preventDefault();
    teileAmKopf();
  },
  teilenMarke(e) {
    // Split an der Marke - ohne Auswahl und ohne Fokus in der Flaeche.
    e.preventDefault();
    teileGewaehlten();
  },
  schnittHoeren(e) {
    // H hört den letzten Schnitt: genau seine Naht, über die gewöhnliche
    // Wiedergabe. Wie L und T gilt es auf der ganzen Seite, nicht nur mit Fokus in der
    // Fläche.
    e.preventDefault();
    hoereSchnitt();
  },
  loeschenNachruecken(e) {
    e.preventDefault();
    // Mit Zeitbereich nimmt Umschalt+Entf seine Zeit heraus — immer über alle Spuren; Alt ändert daran nichts.
    if (zeitbereich.bereich) zeitbereichLoeschen(true);
    else loescheMitNachruecken(e.altKey);
  },
  loeschen(e) {
    // Entf gilt auf der ganzen Seite, nicht nur mit Fokus in der Flaeche. Der Hoerer an `el.spuren` fangt den
    // Fall ab, in dem der Fokus auf einer Kachel liegt, und ruft dort `preventDefault`.
    if (zeitbereich.bereich) {
      e.preventDefault();
      zeitbereichLoeschen(false);
      return;
    }
    if (!gewaehlt.size) {
      standZeile.hinweis = 'Nichts gewählt — erst einen Clip anklicken';
      return;
    }
    e.preventDefault();
    loescheGewaehlten();
  },
  alle(e) {
    // Strg+A waehlt alle Clips - und nicht die ganze Seite. Ohne `preventDefault`
    // markiert Chrome jeden Text des Dokuments blau, eine zweite Auswahl neben der
    // eigenen.
    e.preventDefault();
    // `preventDefault` allein raeumt nicht auf. Es verhindert, dass Chrome jetzt
    // den ganzen Seitentext blau faerbt.
    loescheTextmarkierung();
    if (!modell.clips.length) {
      standZeile.hinweis = 'Die Fläche ist leer — nichts zu wählen';
      return;
    }
    setzeAuswahl(auswahlAlle(auswahlStand(), modell.clips));
    zeigeAuswahl();
    meldeAuswahl();
    flaecheFokussieren();
  },
  verlauf(e) {
    // Eine Aktion für Fläche und Engine: `rueckgaengigEins` nimmt den neuesten Schritt zurück, wo er liegt.
    e.preventDefault();
    if (e.shiftKey) void wiederholenEins();
    else void rueckgaengigEins();
  },
  wiederholen(e) {
    e.preventDefault();
    void wiederholenEins();
  },
  duplizieren(e) {
    // Duplicate wie in verbreiteten Schnittprogrammen: der gewählte Clip direkt hinter sich selbst.
    // preventDefault, sonst öffnet der Browser sein Lesezeichen-Fenster.
    e.preventDefault();
    dupliziereGewaehlten();
  },
  kopieren(e) {
    // `preventDefault`, damit der Browser nichts kopiert. Auf der Fläche gibt es
    // keine Textauswahl.
    e.preventDefault();
    kopiereAuswahlOderBereich();
  },
  zeitbereich(e) {
    // B legt einen Zeitbereich ohne Maus an: ueber die gewaehlten Clips, sonst ein Takt ab der Einfuegestelle.
    // Der Fokus steht danach auf seiner rechten Kante - die Pfeiltasten ziehen ihn auf.
    e.preventDefault();
    zeitbereichAnlegen();
  },
  einfuegen(e) {
    e.preventDefault();
    fuegeEin();
  },
  teilenKopfAlias(e) {
    e.preventDefault();
    teileAmKopf();
  },
  verbinden(e) {
    // Consolidate/Glue wie in verbreiteten Schnittprogrammen: die gewaehlten Clips werden einer.
    e.preventDefault();
    verbindeGewaehlte();
  },
  marke(e) {
    // M setzt die Marke am Kopf; steht dort schon eine, benennt es sie. Umschalt+M
    // nimmt sie weg.
    e.preventDefault();
    if (e.shiftKey) markeAmKopfWeg();
    else markeAmKopf();
  },
  pfeile(e) {
    // Die Pfeile ruecken die Marke, Alt+Pfeil den Kopf.
    //
    // Der Kopf dagegen hat Pos1, den Klick ins Lineal und den Klick in die Uebersicht.
    e.preventDefault();
    const richtung = e.key === 'ArrowRight' ? 1 : -1;
    if (e.altKey) rueckeKopf(richtung, e);
    else rueckeMarke(richtung, e);
  },
};

document.addEventListener('keydown', (e) => {
  if (e.defaultPrevented) return;
  // Esc schliesst die Karte immer.
  if (istSchnittTaste(e, 'escape') && kuerzelkarteOffen()) {
    e.preventDefault();
    schalteKuerzelkarte(false);
    return;
  }
  const ziel = e.target;
  const tippt = ziel instanceof HTMLTextAreaElement
    || ziel instanceof HTMLSelectElement
    || (ziel instanceof HTMLElement && ziel.isContentEditable)
    || (ziel instanceof HTMLInputElement && !SCHALTER_ARTEN.has(ziel.type));
  if (istSchnittTaste(e, 'hilfe') && !tippt) {
    e.preventDefault();
    schalteKuerzelkarte();
    return;
  }
  // Esc bricht ab, was läuft — und leert sonst die Auswahl.
  //
  // Die Reihenfolge ist die Aussage.
  if (istSchnittTaste(e, 'escape') && !tippt) {
    if (rahmenAbbrechen()) {
      e.preventDefault();
      return;
    }
    if (gewaehlt.size) {
      e.preventDefault();
      leereAuswahl();
      zeigeAuswahl();
      standZeile.hinweis = 'Auswahl aufgehoben';
      return;
    }
    // Der Zeitbereich ist die andere Auswahl: Esc hebt auch ihn auf. Beide zugleich gibt es nie.
    if (zeitbereich.bereich) {
      e.preventDefault();
      setzeZeitbereich(null);
      return;
    }
    // Keine Clips gewählt, aber eine Spur: Esc nimmt auch sie weg, und der Inspektor zeigt wieder das Projekt.
    if (gewaehlteSpur !== null) {
      e.preventDefault();
      spurWahlWeg();
      return;
    }
  }
  // Wer tippt, behält jede Taste.
  if (tippt) return;
  // Die Ziffern 1 bis 4 wählen das Werkzeug — auch wenn der Fokus nach einem Klick noch auf einem Knopf
  // steht; eine Ziffer drückt keinen Knopf.
  const neuesWerkzeug = werkzeugAusTaste(e);
  if (neuesWerkzeug) {
    e.preventDefault();
    setzeWerkzeug(neuesWerkzeug);
    return;
  }
  // Ein Knopf behält nur seine eigenen Tasten — Leertaste und Enter
  // drücken ihn, und das soll so bleiben: Wer sich mit Tab zum Play-Knopf
  // bewegt, bedient ihn dort. Alles andere ist ein Kürzel der Fläche und
  // gilt auch dann, wenn der Fokus nach einem Klick noch auf einem Knopf
  // der Kopfleiste steht.
  if (bedientSichSelbst(ziel) && (e.key === ' ' || e.code === 'Space' || e.key === 'Enter')) return;
  const befehl = schnittTasteFinden(e);
  if (befehl) SCHNITT_BEFEHLE[befehl.id](e);
});

/**
 * Teilt am Abspielkopf — im eingestellten Wirkbereich: die gewählten Clips, die
 * der Kopf überspannt (Vorgabe), die Clips der Spur der Marke oder alle.
 * Ohne Auswahl gilt, was unter dem Kopf liegt (so machen es verbreitete Schnittprogramme).
 * Frei, nicht gerastet: Der Kopf ist die Stelle, die man gehört hat.
 */
function teileAmKopf() {
  const s = befehlsStelle();
  if (!s) {
    standZeile.hinweis = 'Keine Einfügestelle — erst in eine Spur oder ins Lineal klicken';
    return;
  }
  const takt = s.takt;
  // Und die Stelle wird beziffert. Der Kopf ist frei und nicht gerastet — die
  // Zahl ist damit die einzige Auskunft darüber, ob man getroffen hat.
  schnittAusfuehren(planAmKopf(`c${Date.now().toString(36)}k`),
    `bei Takt ${taktText(takt + 1)}${stelleText(takt)}`);
}

/**
 * Eine Stelle der Fläche in Sekunden und Samples — für Meldungen, die
 * genau sein müssen.
 *
 * Die Samplezahl kommt aus derselben Rechnung wie drüben im Spieler
 * (`Abspielliste::frame`: `round(takt * je_takt)`), damit die genannte
 * Nummer die ist, an der die Engine wirklich schneidet.
 */
function stelleText(takt) {
  const s = takteInSekunden(takt, modell);
  if (!Number.isFinite(s)) return '';
  // Komma wie überall auf dieser Seite (`taktText`) — eine Zeile mit
  // „Takt 3,25 (4.500 s)" hätte zwei Zahlschreibweisen nebeneinander.
  const sek = s.toFixed(3).replace('.', ',');
  if (kopf.rate <= 0) return ` (${sek} s)`;
  return ` (${sek} s, Sample ${Math.round(s * kopf.rate)})`;
}

/**
 * Ripple-Delete: den gewählten Clip weg, das Nachrücken rechnet das Modell
 * (`clipsRipple`).
 *
 * Zwei Gesten statt eines Modus. Umschalt+Entf rückt auf der eigenen Spur
 * nach, Alt+Umschalt+Entf über alle.
 *
 * @param {boolean} [alleSpuren] Über alle Spuren nachrücken.
 */
function loescheMitNachruecken(alleSpuren = false) {
  const ids = zielIds();
  if (!ids.length) {
    standZeile.hinweis = 'Nichts gewählt — erst einen Clip anklicken';
    return;
  }
  const neu = clipsRipple(modell, ids, alleSpuren);
  if (!neu) {
    // Der Grund aus der Rechnung, nicht ein Pauschalsatz. `rippleKlage` rechnet
    // dasselbe wie `clipsRipple` und nennt den Clip, den Bereich und die Zahl der
    // weiteren.
    standZeile.hinweis = `Nachrücken geht hier nicht: ${rippleKlage(modell, ids, alleSpuren)}`;
    return;
  }
  // Die Naht, die das Nachrücken gemacht hat, ist „der letzte Schnitt“. Sonst spielte `H` / „Schnitt hören" danach die Stelle des
  // letzten Teilens.
  const vor = rippleVorschau(modell, ids, alleSpuren);
  const gerueckt = neu.clips
    .filter((c) => modell.clips.some((a) => a.id === c.id && a.startTakt !== c.startTakt))
    .map((c) => c.id);
  const nahtStelle = !vor.klage && vor.entfernt.length ? Math.min(...vor.entfernt.map((w) => w.von)) : null;
  leereAuswahl();
  aendere(neu);
  if (nahtStelle !== null && gerueckt.length) letzterTeilschnitt = { stelle: nahtStelle, neue: gerueckt };
  zeigeAuswahl();
  standZeile.hinweis = alleSpuren
    ? `${ids.length} Clip${ids.length === 1 ? '' : 's'} weg, alle Spuren rücken nach`
    : `${ids.length} Clip${ids.length === 1 ? '' : 's'} weg, die Spur rückt nach`;
}

// ── Die Vorschau des Ripples
//
// Vor dem Auslösen sehen, was geschieht. Beim Überfahren oder Tabben der beiden Knöpfe im Band zeigt die Fläche es: die entfernte
// Zeit schraffiert (je betroffener Spur, global über alle), jeden Folgeclip als gestrichelten Umriss an seiner neuen Stelle.

/** Räumt die Vorschau weg — sie ist nur DOM, nie Modell. */
function rippleVorschauWeg() {
  for (const e of el.spuren?.querySelectorAll('[data-ripple-vorschau]') ?? []) e.remove();
}

/** Zeigt, was `Umschalt+Entf` (lokal) oder `Alt+Umschalt+Entf` (alle Spuren) täte. */
function rippleVorschauZeigen(alleSpuren) {
  rippleVorschauWeg();
  const ids = zielIds();
  if (!ids.length || !el.spuren) return;
  const v = rippleVorschau(modell, ids, alleSpuren);
  if (v.klage) return;
  const bahnen = el.spuren.querySelectorAll('.schnitt-spur-bahn');
  const lege = (bahn, art, von, laenge, text) => {
    const d = document.createElement('div');
    d.className = `schnitt-ripple-${art}`;
    d.dataset.rippleVorschau = art;
    d.setAttribute('aria-hidden', 'true');
    d.style.left = `calc(${von} * var(--takt))`;
    d.style.width = `calc(${laenge} * var(--takt))`;
    if (text) d.textContent = text;
    bahn.append(d);
  };
  for (const w of v.entfernt) {
    const ziele = w.spur === null ? [...bahnen] : [bahnen[w.spur]].filter(Boolean);
    for (const bahn of ziele) lege(bahn, 'weg', w.von, w.bis - w.von);
  }
  for (const r of v.rueckt) {
    const bahn = bahnen[r.spur];
    if (bahn) lege(bahn, 'geist', r.nach, r.laenge, r.name);
  }
}

/** Räumt die Splitlinie weg — sie ist nur DOM, nie Modell. */
function splitVorschauWeg() {
  for (const e of el.spuren?.querySelectorAll('[data-split-vorschau]') ?? []) e.remove();
}

/**
 * Zeigt, wo der Schnitt täte: eine Linie an der Stelle, aber nur auf den Spuren, auf denen er etwas teilt. Wer vor dem Teilen
 * „Alle“ wählt, sieht, welche Spuren das trifft — und dass die Spur ohne Clip an dieser Stelle unberührt bleibt. Gerechnet wird sie von
 * derselben Funktion wie die Tat und die Zahl am Knopf und am selben Haken `bild` im Band wie die Ripple-Vorschau: Was die Linie zeigt,
 * ist, was der Schnitt tut, nicht eine zweite Rechnung.
 *
 * @param {'kopf'|'marke'} ort `S` am Abspielkopf oder `T` an der Marke
 */
function splitVorschauZeigen(ort) {
  splitVorschauWeg();
  if (!el.spuren) return;
  // Beide Knöpfe zeigen dieselbe Stelle; `ort` sagt nur, welcher Rückfall ohne Auswahl gilt.
  const plan = befehlsStelle() ? (ort === 'kopf' ? planAmKopf() : planAnMarke()) : null;
  if (!plan || plan.klage || !plan.spuren.length) return;
  const bahnen = el.spuren.querySelectorAll('.schnitt-spur-bahn');
  for (const spur of plan.spuren) {
    const bahn = bahnen[spur];
    if (!bahn) continue;
    const linie = document.createElement('div');
    linie.className = 'schnitt-split-linie';
    linie.dataset.splitVorschau = String(spur);
    linie.setAttribute('aria-hidden', 'true');
    linie.style.left = `calc(${plan.stelle} * var(--takt))`;
    bahn.append(linie);
  }
}

/** Der Satz zum Bild: „Clip weg (Takt 3 bis 5), 2 Clips rücken nach“ — oder warum es nicht geht. */
function rippleText(alleSpuren) {
  // Mit Zeitbereich nehmen beide Knöpfe seine Zeit heraus. Was sie dann tun, sagt ihr Name
  // (`nameMitZeitbereich` im Band); hier steht nur noch, wie viel und ab wo — ein Satz, eine Aussage.
  if (zeitbereich.bereich) {
    const b = zeitbereich.bereich;
    return `${zeitbereichLaenge(b)} ab ${positionText(b.von)}`;
  }
  const ids = zielIds();
  if (!ids.length) return null;
  const v = rippleVorschau(modell, ids, alleSpuren);
  if (v.klage) return `geht nicht: ${v.klage}`;
  const zeit = v.entfernt.map((w) => `Takt ${taktText(w.von + 1)} bis ${taktText(w.bis + 1)}`).join(', ');
  const n = v.rueckt.length;
  const rest = n === 0 ? 'nichts rückt nach' : (n === 1 ? '1 Clip rückt nach' : `${n} Clips rücken nach`);
  return `${v.weg} Clip${v.weg === 1 ? '' : 's'} weg (${zeit}${alleSpuren ? ', alle Spuren' : ''}), ${rest}`;
}

/**
 * Einen gespeicherten Stand zum Modell machen — ohne ihn selbst in den Verlauf zu schreiben.
 *
 * Die Auswahl bleibt, was es noch gibt. Rückgängig und Wiederholen sind keine Auswahlbefehle.
 */
function wechsleStand(text) {
  verlaufStill = true;
  const neu = lesen(text);
  // Nimmt der Schritt den Umzug einer Spur zurück (oder holt ihn wieder), ziehen die Verweise mit: die
  // gewählte Spur, die Zielspur der Einfügestelle und die offenen Bahnen meinen eine Spur, nicht ihren Platz.
  const umzug = spurUmzugZwischen(letzterStand, text);
  if (umzug) spurVerweiseNachfuehren(umzug.von, umzug.nach);
  quellenwechselImModell(modell, neu);
  modell = neu;
  // Der Zeitbereich wandert mit.
  zeitbereichNachWechsel(letzterStand, text);
  // Das Feld in der Kopfleiste zeigt das Tempo des Modells.
  zeigeTempo();
  zeichne();
  zeigeAuswahl();
  schreibeSpeicher();
  verlaufStill = false;
  // Das Band erst, wenn `letzterStand` gesetzt ist. `zeichne()` zeigt das Band, bevor `schreibeSpeicher()` den Stand nachträgt, und im
  // stillen Wechsel tut `schreibeSpeicher` es nicht noch einmal: „Rückgängig“ und „Wiederholen“ nennten ihren Schritt sonst gegen den
  // falschen Stand.
  zeigeBand();
}

function rueckgaengig() {
  if (!verlauf.length) {
    standZeile.hinweis = 'Nichts rückgängig zu machen';
    return;
  }
  zukunft.push(letzterStand);
  wechsleStand(verlauf.pop());
}

function wiederholen() {
  if (!zukunft.length) return;
  verlauf.push(letzterStand);
  wechsleStand(zukunft.pop());
}

// ── eine Rückgängig-Aktion
//
// Der Verlauf der Fläche (`verlauf`, Strg+Z, anonyme Stände) und die Historie der Engine (die Verlaufsliste der Projektkarte, benannte
// Schritte) sind zwei Listen: Nach einer Tat der Engine (Gruppieren, Pegel, Freeze, Quantisieren …) wirft `ladeFlaecheNeu` den Verlauf
// der Fläche weg. Eine Aktion bedient beide; sie nimmt den neuesten Schritt zurück und nennt ihn.

/** Ob der oberste Schritt der Fläche einer ist, den die Engine nicht kennt. */
function obersterSchrittOhneEngine() {
  return ohneEngineSchritt !== null && letzterStand === ohneEngineSchritt;
}

/** Der zuletzt berechnete Name — der Vergleich zweier Stände (`lesen` ×2) wird nicht bei jedem Zeichnen wiederholt. */
let schrittNameMerk = { von: null, nach: null, name: '' };

function flaechenSchrittName(von, nach) {
  // Eine Tat am Zeitbereich heisst nach der Tat: Der Vergleich der zwei Stände sieht nur ihre Zerlegung — „2
  // Clips geteilt“ nach Leeren, „2 Clips geteilt und 2 Clips hinzugefügt“ nach Verschieben. Vor dem Merkzettel
  // gefragt: `aendere()` zeigt das Band, bevor die Tat ihren Namen eingetragen hat.
  const eigen = zeitbereichSchrittZwischen(von, nach);
  if (eigen) return eigen.name;
  if (schrittNameMerk.von === von && schrittNameMerk.nach === nach) return schrittNameMerk.name;
  let name = 'Änderung der Fläche';
  try {
    name = schrittName(von, nach);
  } catch {
    // Ein Stand, den das Modell nicht lesen kann, ist kein Grund, das Band zu legen: Der Schritt geht trotzdem zurück.
  }
  schrittNameMerk = { von, nach, name };
  return name;
}

/**
 * Wo der Schritt liegt, den Strg+Z jetzt zurücknähme — und wie er heisst und ob er gesichert ist.
 *
 * `gesichert`: Ein Schritt der Engine ist es immer. Einer der Fläche ist es, wenn die Autosicherung ihn schon abgelegt hat; ohne
 * offenes Projekt gibt es nichts zu sichern („kein Projekt“).
 *
 * @returns {{ort: 'flaeche'|'engine', name: string, stand: 'gesichert'|'ausstehend'|'kein Projekt'}|null}
 */
function naechsterSchritt() {
  const offen = projektName() !== null;
  const e = verlaufSpitze();
  // Weg A: Ist der Stand der Fläche schon abgelegt, gehört ihr oberster Schritt der Engine. „Schon abgelegt“ entscheidet
  // `verlaufFahrbar` (dieselbe Frage wie beim Fahren): Hält die Fläche etwas Ungesichertes, ein Konflikt oder ungesicherte Noten der Rolle,
  // verneint sie, und es bleibt beim lokalen Schritt — der geht sofort zurück, ohne Anfrage.
  if (verlauf.length && offen && e.rueckgaengig > 0 && !obersterSchrittOhneEngine() && verlaufFahrbar('rueckgaengig').ok) {
    return { ort: 'engine', name: e.marke || 'Schritt der Engine', stand: 'gesichert' };
  }
  if (verlauf.length) {
    return {
      ort: 'flaeche',
      // Der Schritt, den die Engine nicht kennt, heisst so, wie die Zeile ihn nannte: Der Name ist der Schutz.
      name: obersterSchrittOhneEngine() ? 'Rohstand verworfen' : flaechenSchrittName(verlauf[verlauf.length - 1], letzterStand),
      stand: offen ? (projektUngesichert() ? 'ausstehend' : 'gesichert') : 'kein Projekt',
    };
  }
  if (e.offen && e.rueckgaengig > 0) {
    return { ort: 'engine', name: e.marke || 'Schritt der Engine', stand: 'gesichert' };
  }
  return null;
}

/** Dasselbe für „Wiederholen“: der Schritt, den Strg+Y vorführe. */
function naechstesWiederholen() {
  if (zukunft.length) {
    return { ort: 'flaeche', name: flaechenSchrittName(letzterStand, zukunft[zukunft.length - 1]) };
  }
  const e = verlaufSpitze();
  if (e.offen && e.wiederholen > 0) return { ort: 'engine', name: e.markeVor || 'Schritt der Engine' };
  return null;
}

/** Der eine Weg für Strg+Z, den Knopf im Band und — über den Haken — alles, was „Rückgängig“ heisst. */
async function rueckgaengigEins() {
  let n = naechsterSchritt();
  // Weiss die Seite nichts, kann die Engine trotzdem etwas wissen: Ein Weg, der eine Tat schreibt, ohne die Tiefe zu melden,
  // hinterlässt einen Schritt, den nur die Engine kennt. Vor „Nichts rückgängig zu machen“ wird sie gefragt (eine Anfrage, nur wenn
  // ein Projekt offen ist und die Fläche selbst nichts zurückzunehmen hat).
  if (!n && projektName() !== null) {
    await frischeVerlaufSpitze();
    n = naechsterSchritt();
  }
  if (!n) {
    standZeile.hinweis = 'Nichts rückgängig zu machen';
    return;
  }
  if (n.ort === 'flaeche') {
    rueckgaengig();
    standZeile.hinweis = `Rückgängig: ${n.name}`;
    standZeile.grundNachFrist();
    return;
  }
  const r = await verlaufFahren('rueckgaengig');
  standZeile.hinweis = r.ok ? `Rückgängig: ${r.schritt || n.name}` : r.satz;
  if (r.ok) standZeile.grundNachFrist();
  zeigeBand();
}

/** Das Gegenstück: Strg+Y und der Knopf „Wiederholen“. */
async function wiederholenEins() {
  let n = naechstesWiederholen();
  if (!n && projektName() !== null) {
    await frischeVerlaufSpitze();
    n = naechstesWiederholen();
  }
  if (!n) return;
  if (n.ort === 'flaeche') {
    wiederholen();
    standZeile.hinweis = `Wiederholt: ${n.name}`;
    standZeile.grundNachFrist();
    return;
  }
  const r = await verlaufFahren('wiederholen');
  standZeile.hinweis = r.ok ? `Wiederholt: ${r.schritt || n.name}` : r.satz;
  if (r.ok) standZeile.grundNachFrist();
  zeigeBand();
}

/**
 * Liest die Pegelbahnen des offenen Projekts — einen Zug später.
 *
 * Die Projektkarte setzt den Namen des Projekts erst, nachdem sie die Fläche gesetzt hat (`oeffneProjekt`: `setzeText`, dann
 * `uebernimm`); wer die Bahnen in `setzeText` selbst läse, fragte noch nach dem alten Projekt. Ein Zug später ist der Name
 * gesetzt, und das Lesen gilt dem Projekt, das die Fläche trägt.
 */
function bahnenAnstossen() {
  // Die Musterzeilen brauchen wie die Bahnen die Revision des eben geladenen Stands — sie steht erst nach `setzeText`.
  setTimeout(() => { void automationAlleLaden(); musterclipsAuffrischen(); }, 0);
}

/**
 * Wirft den Verlauf weg. Gerufen, wenn ein anderes Projekt die Flaeche uebernimmt.
 *
 * Sonst holte `Strg+Z` nach dem Oeffnen von B einen Stand von A zurueck.
 */
function verlaufLeeren(behalteBahnen = false) {
  nachziehPlan.verwerfen();
  planWartenVerwerfen();
  verlauf.length = 0;
  zukunft = [];
  letzterStand = null;
  ohneEngineSchritt = null;
  // Der letzte Teilschnitt gehört zu dieser Fläche, nicht zur nächsten.
  letzterTeilschnitt = null;
  // Und die Automation vergisst mit. Ihre Punkte gehoeren zu einem Projekt.
  if (behalteBahnen) automationUngueltig();
  else automationVergessen();
  // Das Band zeigt den leeren Verlauf: Ohne diese Zeile stünde „Rückgängig“ noch offen da.
  zeigeBand();
}

/**
 * Die gewählten Clips noch einmal, direkt hinter sich — gleiche Quelle,
 * gleiche Blenden.
 *
 * Die ganze Auswahl rückt um ihre eigene Spanne, nicht jeder Clip um
 * seine eigene Länge. Sonst landete bei zwei benachbarten Clips die Kopie
 * des ersten genau auf dem zweiten, und die Ablage schlüge fehl — die
 * Verdopplung einer Gruppe ist eine Verschiebung dieser Gruppe, nicht
 * die Summe zweier einzelner.
 */
function dupliziereGewaehlten() {
  const ids = zielIds();
  const vorlage = clipsKopieren(modell, ids);
  if (!vorlage) {
    standZeile.hinweis = 'Nichts gewählt — erst einen Clip anklicken';
    return;
  }
  const clips = modell.clips.filter((k) => ids.includes(k.id));
  const von = Math.min(...clips.map((c) => c.startTakt));
  const bis = Math.max(...clips.map((c) => c.startTakt + c.laengeTakte));
  const obersteSpur = Math.min(...clips.map((c) => c.spur));
  const basis = `c${Date.now().toString(36)}d`;
  const neu = clipsEinfuegen(modell, vorlage, von + (bis - von), obersteSpur, basis);
  if (!neu) {
    // Eine Gruppe sagt ihren Satz in ms: welcher Clip, welcher Nachbar, um wie viel — und dass sie nicht rückt.
    standZeile.hinweis = einfuegenKlage(modell, vorlage, von + (bis - von), obersteSpur, basis)
      ?? (clips.length === 1
        ? 'Dahinter ist kein Platz für die Kopie'
        : `Dahinter ist kein Platz für alle ${clips.length} Kopien — es wird alles oder nichts verdoppelt`);
    return;
  }
  aendere(neu);
  setzeAuswahl(auswahlMarquee(auswahlLeeren(), vorlage.clips.map((_, i) => `${basis}${i}`), {}));
  zeigeAuswahl();
  const n = vorlage.clips.length;
  // Rückt eine Kopie an die Kante eines Nachbarn, steht das statt der Zählung da.
  standZeile.hinweis = kollisionsText(neu) ?? `${n} Clip${n === 1 ? '' : 's'} verdoppelt — die Kopien sind gewählt`;
}

// ── Kopieren und Einfügen
//
// Was Strg+D nicht kann. Verdoppeln legt die Kopie direkt hinter das Original
// auf dieselbe Spur — der eine Fall, den man beim Bauen eines Loops braucht.
let ablage = null;

// Aus `pointermove` und nicht aus dem Tastenereignis: Ein `keydown`
// trägt keine Koordinaten. Zwei Zahlen je Mausbewegung, kein Zeichnen,
// keine Rechnung — billiger geht die Auskunft nicht.
const zeiger = { x: 0, y: 0 };
document.addEventListener('pointermove', (e) => {
  zeiger.x = e.clientX;
  zeiger.y = e.clientY;
}, { passive: true });

/** Strg+C und der Knopf im Band: der Zeitbereich, wenn einer steht — sonst die gewählten Clips. */
function kopiereAuswahlOderBereich() {
  if (zeitbereich.bereich) zeitbereichKopieren();
  else kopiereGewaehlte();
}

/** Strg+C: die gewählten Clips in die Ablage. */
function kopiereGewaehlte() {
  const neu = clipsKopieren(modell, zielIds());
  if (!neu) {
    standZeile.hinweis = 'Nichts gewählt — erst einen Clip anklicken';
    return;
  }
  ablage = neu;
  const n = ablage.clips.length;
  standZeile.hinweis = `${n} Clip${n === 1 ? '' : 's'} kopiert — Strg+V setzt sie ein`;
}

/**
 * Strg+V: die Ablage einsetzen.
 *
 * Der Takt ist der Abspielkopf, wenn eine Fläche geladen ist — sonst die Stelle
 * unter dem Zeiger. Beides gerastet, wie jeder andere Zug auch: Wer einfügt, will
 * auf einem Takt landen und nicht 1,03 daneben.
 */
function fuegeEin() {
  if (!ablage) {
    standZeile.hinweis = 'Nichts in der Ablage — erst Strg+C';
    return;
  }
  // Wohin: die Einfügestelle — ihr Takt und ihre Zielspur.
  const stelle = befehlsStelle();
  const unter = zielUnter(zeiger.x, zeiger.y);
  const erster = modell.clips.find((c) => c.id === ersterGewaehlter());
  const zielspur = stelle && Number.isInteger(stelle.spur) && stelle.spur < modell.spuren.length ? stelle.spur : null;
  // Ein kopierter Zeitbereich behält seine Spuren.
  const spur = ablage.bereich
    ? ablage.bereich.vonSpur
    : (zielspur !== null ? zielspur : (unter ? unter.spur : (erster ? erster.spur : 0)));
  const rohTakt = stelle ? stelle.takt : (unter ? unter.takt : 0);
  const takt = Math.max(0, rasteAuf(rohTakt, magnete, schnappstellen(modell, magnete)));
  const basis = `c${Date.now().toString(36)}v`;
  const neu = clipsEinfuegen(modell, ablage, takt, spur, basis);
  if (!neu) {
    // `clipsEinfuegen` ist alles oder nichts — die Absage nennt beide Gründe, weil die Oberfläche nicht
    // weiss, welcher zutraf. Ist eine der Zielspuren eingefroren, ist das der Grund: Bearbeiten
    // heisst Auftauen.
    const gesperrteSpur = ablage.clips
      .map((c) => eingefrorenSatz(modell, spur + c.spur))
      .find(Boolean);
    // Eine Gruppe sagt ihren Satz in ms und dass sie nicht rückt, wo es einen gibt.
    standZeile.hinweis = gesperrteSpur ?? einfuegenKlage(modell, ablage, takt, spur, basis)
      ?? 'Hier ist kein Platz — oder es gibt so viele Spuren nicht';
    return;
  }
  aendere(neu);
  setzeAuswahl(auswahlMarquee(auswahlLeeren(),
    ablage.clips.map((_, i) => `${basis}${i}`), {}));
  zeigeAuswahl();
  const n = ablage.clips.length;
  // Rückt ein eingefügter Clip an die Kante eines Nachbarn, steht das statt der Zählung da.
  standZeile.hinweis = kollisionsText(neu)
    ?? (ablage.bereich
      ? `Zeitbereich eingefügt bei Takt ${taktText(takt + 1)} (${n} Clip${n === 1 ? '' : 's'}, auf ${n === 1 ? 'seiner Spur' : 'ihren Spuren'})`
      : `${n} Clip${n === 1 ? '' : 's'} eingefügt auf Spur ${spur + 1}, Takt ${taktText(takt + 1)}`);
}

/**
 * Die nächste Clipkante oder Marke in `richtung`, sonst die Fläche selbst.
 *
 * Die Marken stehen mit drin, und zwar hier und nicht in einem zweiten Kürzel:
 * Strg+Pfeil heisst „zur nächsten wichtigen Stelle", und eine Marke ist eine. Ein
 * eigener Sprungbefehl daneben wäre ein zweiter Weg zu demselben Ziel — und man
 * müsste sich merken, welcher was findet.
 */
function naechsteKante(takt, richtung) {
  const kanten = [];
  for (const c of modell.clips) {
    kanten.push(c.startTakt, c.startTakt + c.laengeTakte);
  }
  for (const k of modell.marken ?? []) kanten.push(k.takt);
  // Und die Regionsgrenzen, aus demselben Grund wie die Marken einen Absatz
  // höher: Strg+Pfeil heisst „zur nächsten wichtigen Stelle", und der Anfang eines
  // benannten Abschnitts ist eine.
  for (const r of modell.regionen ?? []) kanten.push(r.vonTakt, r.bisTakt);
  kanten.push(0, dauerTakte(modell));
  const ziel = naechsteStelle(takt, richtung, kanten);
  if (ziel === null) return richtung > 0 ? takt : 0;
  return ziel;
}

// ── Marken, Verbinden, Rahmen

/**
 * Wo ein Befehl ansetzt — die eine Stelle, an der das entschieden wird.
 *
 * `bearbeiten` — Teilen, Einfügen, Region zwischen Marken: die Einfügestelle, im Stand wie im Lauf.
 * `tippen` — `M` und `Umschalt+M`: der Abspielkopf, solange er läuft, im Stand die Einfügestelle.
 *
 * @param {'bearbeiten'|'tippen'} zweck
 * @returns {{takt: number, spur: number|null}|null} `null`, solange niemand eine Stelle gesetzt hat.
 */
function befehlsStelle(zweck = 'bearbeiten') {
  if (zweck === 'tippen' && kopf.geladen && kopf.positionBestaetigt && kopf.laeuft) {
    return { takt: kopf.takt, spur: markeSpur };
  }
  if (marke === null || !Number.isFinite(marke)) return null;
  return { takt: marke, spur: markeSpur };
}

/**
 * Die Marke IN der NAEHE dieser Stelle — oder `null`.
 *
 * Der Kopf steht nie zweimal auf derselben Zahl, und das ist der ganze Grund
 * fuer diese Funktion. Eine Marke traegt ihren Takt als Kennung (`markeSetzen`);
 * der Abspielkopf dagegen laeuft weiter und meldet bei jedem Statusbericht eine
 * andere Nachkommastelle.
 */
function markeNahe(takt) {
  let beste = null;
  for (const k of modell.marken ?? []) {
    const weg = Math.abs(k.takt - takt);
    if (weg > REGION_MIN_TAKTE) continue;
    if (beste === null || weg < Math.abs(beste.takt - takt)) beste = k;
  }
  return beste;
}

/** M: Marke am Kopf setzen — oder die, die dort steht, benennen. */
function markeAmKopf() {
  const takt = befehlsStelle('tippen')?.takt ?? null;
  if (takt === null) {
    standZeile.hinweis = 'Keine Stelle — erst abspielen oder in eine Spur klicken';
    return;
  }
  const da = markeNahe(takt);
  if (da) {
    benenneMarke(da.takt);
    return;
  }
  const t = raste(takt, 0);
  const neu = markeSetzen(modell, t);
  if (!neu) {
    standZeile.hinweis = 'Hier geht keine Marke mehr — die Flaeche ist voll';
    return;
  }
  aendere(neu);
  standZeile.hinweis = `Marke bei Takt ${taktText(t + 1)} — noch einmal M benennt sie`;
}

/** Umschalt+M: die Marke am Kopf wieder weg. */
function markeAmKopfWeg() {
  const takt = befehlsStelle('tippen')?.takt ?? null;
  if (takt === null) return;
  const da = markeNahe(takt);
  const neu = da ? markeWeg(modell, da.takt) : null;
  if (!neu) {
    standZeile.hinweis = 'Hier steht keine Marke';
    return;
  }
  aendere(neu);
  standZeile.hinweis = 'Marke weg';
}

/**
 * Strg+J: die gewaehlten Clips werden einer (Glue).
 *
 * Die Meldung nennt den Grund, nicht nur das Scheitern. `verbindenKlage` im
 * Modell sagt, was im Weg steht - eine Luecke, eine fremde Datei, ein anderer
 * Pegel -, und genau das ist die Auskunft, mit der man etwas anfangen kann.
 */
function verbindeGewaehlte() {
  const ids = zielIds();
  const klage = verbindenKlage(modell, ids);
  if (klage) {
    standZeile.hinweis = ids.length < 2
      ? `Zum Verbinden zwei Clips waehlen — ${dazuwaehlenSatz()}`
      : `Verbinden geht nicht: ${klage}`;
    return;
  }
  const nahtBlenden = verbindenNahtBlenden(modell, ids);
  const neu = clipsVerbinden(modell, ids);
  if (!neu) {
    standZeile.hinweis = 'Verbinden ist gescheitert — die Lage passt nicht';
    return;
  }
  const anker = ersterGewaehlter();
  aendere(neu);
  waehleNur(anker);
  zeigeAuswahl();
  standZeile.hinweis = `${ids.length} Clips verbunden`
    + (nahtBlenden ? ' — die Blenden an der Naht sind weg' : '');
}
// ── Navigation: Strg+Rad zoomt zum Zeiger
//
// Der Takt unter der Maus bleibt unter der Maus. Das ist der ganze Unterschied
// zwischen „zoomen" und „irgendwo landen": verbreitete Schnittprogramme halten die
// Zeigerstelle fest, und wer eine kleine Stelle sucht, fährt mit dem Rad hinein,
// ohne sie zu verlieren.
const ZOOM_MIN = 24; // px je Takt — darunter ist ein Takt ein Strich

/**
 * Der tiefste Zoom, den die Fläche überhaupt zulässt — vier Pixel je Sample.
 *
 * Gerechnet: Ein Takt sind `4 · 60/BPM · Abtastrate` Frames, bei 120 BPM und 48
 * kHz also 96.000. Ein Pixel je Sample wären damit 96.000 px je Takt, vier Pixel
 * je Sample 384.000 — die Schwelle, ab der verbreitete Audioeditoren einzelne
 * Punkte zeigen.
 */
const ZOOM_MAX_ABS = 384_000;

/**
 * Wieviele Pixel die Fläche breit werden darf.
 *
 * Keine Geschmacksfrage. Die Spurbahn ist ein DOM-Element der Breite `Takte ·
 * --takt`; Blink rechnet Layout in `LayoutUnit` (1/64 px in einem `int32`, also
 * rund 33,5 Mio px) und klemmt darüber hinaus still.
 */
const LAYOUT_MAX_PX = 16_000_000;

/**
 * Der tiefste Zoom für die Fläche, wie sie gerade ist.
 *
 * Auf einer kurzen Fläche (32 Takte, die Vorgabe) sind das die vollen 384.000 px
 * je Takt und damit vier Pixel je Sample. Auf einer langen (150 Takte) 106.666.
 */
function zoomMax() {
  const n = Math.max(1, takte());
  return Math.max(ZOOM_MIN, Math.min(ZOOM_MAX_ABS, LAYOUT_MAX_PX / n));
}

/**
 * Der weiteste Zoom für die Fläche, wie sie gerade ist.
 *
 * Die Untergrenze wandert mit der Länge, wie die Obergrenze.
 */
function zoomMin() {
  if (!el.flaeche) return ZOOM_MIN;
  return zoomGrenzen(takte(), sichtfenster().breitePx, zoomMax()).min;
}

/** Der Schritt der Zoomknöpfe und der Tasten. Das Rad rechnet aus seinem Weg (`zoomFaktorAusRad`). */
const ZOOM_SCHRITT = 1.15;
let zoomZeichner = 0;

/**
 * Zeichnet die Fläche 150 ms nach dem letzten Zoomschritt nach; `zoomZeichner` ist 0, sobald nichts mehr aussteht.
 *
 * Ein Nachzeichnen je Zoom, nicht zwei. Ein Zoomschritt setzt `scrollLeft`, und dessen Rollereignis plante sonst
 * 120 ms später ein zweites `zeichneSpuren('zoom')`.
 *
 * @param {string|null} [art] `'zoom'` erhält Kacheln und Köpfe, ohne Angabe baut `zeichneSpuren` neu.
 */
function zoomNachzeichnen(art = null) {
  clearTimeout(zoomZeichner);
  zoomZeichner = setTimeout(() => { zoomZeichner = 0; zeichneSpuren(art); }, 150);
}

// Zwei Ansichtsregler bleiben bei gesperrter Ablage sichtbar nur in dieser Sitzung.
const schnittEinstellungsSitzung = erstelleEinstellungsSitzung(() => localStorage, () => zeigeSchnittEinstellungSitzung());
function zeigeSchnittEinstellungSitzung() {
  const namen = [['hades-schnitt-zoom', 'Taktweite'], ['hades-schnitt-saeule', 'Bibliothekssäule'], ['hades-schnitt-inspektor', 'Inspektor']]
    .filter(([name]) => schnittEinstellungsSitzung.nurSitzung(name)).map(([, titel]) => titel);
  let markierung = document.getElementById('schnitt-einstellungen-sitzung');
  if (!markierung && namen.length) {
    const gruppe = document.querySelector('.schnitt-ansicht-weite');
    if (!gruppe) return;
    markierung = document.createElement('small');
    markierung.id = 'schnitt-einstellungen-sitzung';
    markierung.setAttribute('role', 'status');
    gruppe.insertAdjacentElement('afterend', markierung);
  }
  if (markierung) {
    markierung.hidden = !namen.length;
    markierung.textContent = namen.length ? 'Nur in dieser Sitzung: ' + namen.join(', ') : '';
  }
}

const ZOOM_SCHLUESSEL = 'hades-schnitt-zoom';

/**
 * Löst das Raster für diese Taktweite auf und zeigt es: am Knopf der Ecke und als
 * feine Linien in Bahn und Lineal.
 *
 * Was man sieht, daran rastet man. Bei „Auto“ ist die Teilung die feinste,
 * deren Stellen noch 18 px auseinanderliegen (`autoRasterTeilung`), und genau
 * diese Stellen sind die feinen Linien.
 */
function zeigeRaster(px) {
  const auto = autoRasterTeilung(px);
  magnete = loeseMagnete(magnete, auto);
  zeigeMagnete(magnete);
  // Das Projekt im Inspektor nennt das Raster, wie der Knopf in der Ecke es nennt — bei „Auto“ hängt es am Zoom.
  zeigeInspektor();
  if (!el.flaeche) return;
  const weite = rasterLinienWeite(px, Math.max(rasterStufe(magnete), auto));
  el.flaeche.dataset.schlaege = String(weite > 0);
  // Der Schlag bleibt erkennbar, wenn das Raster feiner ist als er. Eine eigene Lage je Schlag — nur wenn
  // die Rasterlinien enger stehen als die Schläge und ein Schlag selbst Platz hat (14 px, wie bei den
  // Taktlinien).
  el.flaeche.dataset.schlagFest = String(weite > 0 && weite < px / SCHLAEGE_JE_TAKT - 0.5 && px / SCHLAEGE_JE_TAKT >= 14);
  if (weite > 0) el.flaeche.style.setProperty('--raster-weite', `${Math.round(weite * 1000) / 1000}px`);
  else el.flaeche.style.removeProperty('--raster-weite');
}

/** Stellt die Magnetstellung neu, merkt sie und zeigt sie. Der eine Weg, auf dem sie sich ändert. */
function stelleRaster(neu) {
  magnete = neu;
  schreibeMagnete(magnete);
  zeigeRaster(taktBreite());
}

/** Jeder wievielte Takt im Lineal gerade seine Zahl zeigt (1, 2, 4, 8 …). */
let linealZahlAlle = 1;

/**
 * Führt Lineal und Taktlinien der Taktweite nach.
 *
 * Nötig, weil ein langes Stück ganz ins Bild passt. Beides rechnet
 * `schnitt-sicht.js`; hier wird es gesetzt — die Linien als Variable (das CSS
 * rechnet damit), die Zahlen nur dann neu, wenn die Stufe wechselt.
 */
function zeigeTeilung(px) {
  if (!el.flaeche) return;
  el.flaeche.style.setProperty('--raster-takte', String(linienAlleTakte(px)));
  const alle = linealTeilung(px).zahlAlle;
  if (alle === linealZahlAlle) return;
  linealZahlAlle = alle;
  beschrifteLineal();
}

/**
 * Schreibt je Taktkasten des Lineals, ob er seine Zahl zeigt.
 *
 * Gewicht trägt jede vierte gezeigte Zahl — bei gewohnter Taktweite ist das jeder
 * vierte Takt, herausgezoomt Takt 1, 17, 33 …
 */
function beschrifteLineal() {
  if (!el.lineal) return;
  const alle = Math.max(1, linealZahlAlle);
  el.lineal.dataset.zahlAlle = String(alle);
  let t = 0;
  for (const kasten of el.lineal.querySelectorAll('.schnitt-takt')) {
    kasten.dataset.zahl = String(t % alle === 0);
    kasten.dataset.schwer = String(t % (alle * 4) === 0);
    t += 1;
  }
}

function setzeTaktBreite(roh, merken = true) {
  // Hier und nicht nur beim Zoomen, weil die Grenze mitwandert: Wer bei 384.000
  // px je Takt auf einer kurzen Fläche steht und dann einen Clip auf Takt 200 zieht,
  // hätte sonst eine Bahn von 76 Mio px — Blink klemmt sie still, und die Fläche
  // stünde neben dem Lineal.
  const px = Math.max(zoomMin(), Math.min(zoomMax(), roh));
  document.body.style.setProperty('--takt', `${px}px`);
  zeigeRaster(px);
  zeigeTeilung(px);
  // Der Rahmen der Übersicht hängt an der Taktweite, nicht nur am Rollen.
  // `el.uebersicht` steht erst, wenn die Leiste gerüstet ist — beim gemerkten Zoom
  // während des Ladens noch nicht.
  if (el.uebersicht) uebersichtAnfordern();
  if (merken) schnittEinstellungsSitzung.setItem(ZOOM_SCHLUESSEL, String(px));
  // Die drei Knöpfe zeigen nur, was genau getroffen ist.
  for (const k of document.querySelectorAll('[data-weite]')) {
    k.setAttribute('aria-pressed', String(Math.abs(Number(k.dataset.weite) - px) < 0.5));
  }
  // Und die beiden Zoomknöpfe im Band wissen, wann Schluss ist.
  zeigeBand();
  vergleichAuffrischen();
}

/** Zoomt um `faktor` und hält die Stelle unter `clientX` fest. */
function zoome(faktor, clientX) {
  if (!el.flaeche) return;
  const alt = taktBreite();
  const rand = el.flaeche.getBoundingClientRect();
  const stil = getComputedStyle(el.flaeche);
  const kopfBreite = parseFloat(stil.getPropertyValue('--kopf-breite')) || 0;
  const polster = parseFloat(stil.paddingLeft) || 0;
  // Wo die Maus in der Bahn steht (hinter dem Kopf), in Fensterpixeln. Ein
  // Zeiger über dem Spurkopf zoomt um die linke Kante der Bahn, nicht um
  // einen Takt, der hinter dem Kopf verborgen liegt.
  const imFenster = Math.max(0, clientX - rand.left - polster - kopfBreite);
  // Die Rechnung steht in `schnitt-sicht.js` (ohne DOM prüfbar): Der Takt
  // unter `imFenster` bleibt nach dem Zoom dort.
  const ziel = zoomUmAnker({
    taktBreite: alt, scrollLeft: el.flaeche.scrollLeft, ankerPx: imFenster, faktor,
    min: zoomMin(), max: zoomMax(),
  });
  if (ziel.taktBreite === alt) return;
  setzeTaktBreite(ziel.taktBreite);
  el.flaeche.scrollLeft = ziel.scrollLeft;
  zoomNachzeichnen('zoom');
}

/**
 * Setzt eine feste Taktweite — und hält dabei die Mitte des Fensters fest.
 *
 * Für die drei Knöpfe „eng / mittel / weit“.
 */
function zoomeAufWeite(weite) {
  const alt = taktBreite();
  if (!(alt > 0) || !Number.isFinite(weite) || weite <= 0) return;
  zoomeMitte(weite / alt);
}

let zoomMitteGemerkt = null;

/**
 * Zoomt einen Schritt und haelt dabei die Mitte des Sichtfensters fest.
 *
 * Dieselbe Rechnung wie Strg+Rad — der Takt am Anker bleibt, wo er ist —, nur mit einer gerechneten Stelle statt
 * eines Zeigers. Ein Knopf im Band hat keinen Zeiger.
 *
 * @param {number} faktor `ZOOM_SCHRITT` hinein, sein Kehrwert heraus.
 */
function zoomeMitte(faktor) {
  if (!el.flaeche) return;
  const rand = el.flaeche.getBoundingClientRect();
  const stil = getComputedStyle(el.flaeche);
  const kopfBreite = parseFloat(stil.getPropertyValue('--kopf-breite')) || 0;
  const polster = parseFloat(stil.paddingLeft) || 0;
  const alt = taktBreite();
  const ziel = zoomUmMitte({
    taktBreite: alt,
    scrollLeft: el.flaeche.scrollLeft,
    // Dieselbe Breite, mit der `zoome` rechnet: die Bahn hinter dem Spurkopf.
    fensterBreite: Math.max(0, rand.right - rand.left - polster - kopfBreite),
    faktor,
    min: zoomMin(),
    max: zoomMax(),
    gemerkt: zoomMitteGemerkt,
  });
  if (ziel.taktBreite === alt) return;
  setzeTaktBreite(ziel.taktBreite);
  el.flaeche.scrollLeft = ziel.scrollLeft;
  // Gemerkt wird, was der Browser daraus gemacht hat (er klemmt auch am rechten Ende) — nur solange die Fläche
  // genau so steht, gilt die gemeinte Mitte beim nächsten Knopfzoom weiter. `mittePx` ist die Bildstelle dieses
  // Takts.
  zoomMitteGemerkt = {
    mitteTakt: ziel.mitteTakt, mittePx: ziel.mittePx, scrollLeft: el.flaeche.scrollLeft, taktBreite: taktBreite(),
  };
  zoomNachzeichnen('zoom');
}

// Der gemerkte Zoom, bevor das erste Bild entsteht.
//
// `zeigeRaster` steht ausserhalb des `try`.
try {
  const gemerkt = parseFloat(schnittEinstellungsSitzung.getItem(ZOOM_SCHLUESSEL));
  // `setzeTaktBreite` klemmt selbst auf das, was die Fläche gerade erlaubt.
  if (Number.isFinite(gemerkt) && gemerkt >= ZOOM_BODEN && gemerkt <= ZOOM_MAX_ABS) {
    setzeTaktBreite(gemerkt);
  }
} catch {
  // siehe oben
}
zeigeRaster(taktBreite());

/**
 * Nahansicht auf die Marke: sie steht in der Mitte, ein Schlag fuellt das Fenster.
 *
 * Ein Schlag und nicht ein Takt, und die Zahl ist gerechnet: Bei 120 bpm und
 * 48 kHz sind vier Schlaege 96 000 Samples; ein Schlag auf 1200 px sind damit 20
 * Samples je Pixel. Feiner braucht es zum Zielen nicht, groeber verliert man die
 * Stelle wieder aus dem Blick.
 */
function zoomeAufMarke() {
  if (!el.flaeche || marke === null) return;
  const f = sichtfenster();
  const neu = Math.min(zoomMax(), Math.max(zoomMin(), f.breitePx * SCHLAEGE_JE_TAKT));
  setzeTaktBreite(neu);
  el.flaeche.scrollLeft = Math.max(0, marke * neu - f.breitePx / 2);
  zoomNachzeichnen();
  standZeile.hinweis = `${stellenSatz()} · ${markeText(marke)}`;
}

/**
 * Zoom auf die Auswahl: der gewählte Clip füllt das Fenster — ohne Auswahl
 * die ganze Fläche. Ein Takt Luft an jeder Seite, damit die Kanten nicht
 * am Rand kleben.
 */
function zoomeAufAuswahl() {
  if (!el.flaeche) return;
  // Ueber alle gewaehlten, nicht nur ueber den Anker: Wer drei Clips
  // gewaehlt hat und Z drueckt, will die drei sehen.
  const clips = modell.clips.filter((k) => istGewaehlt(k.id));
  let von = clips.length ? Math.min(...clips.map((k) => k.startTakt)) : 0;
  let bis = clips.length
    ? Math.max(...clips.map((k) => k.startTakt + k.laengeTakte))
    : dauerTakte(modell);
  if (!(bis > von)) return;
  const luft = Math.max(0.25, (bis - von) * 0.05);
  von = Math.max(0, von - luft);
  bis += luft;
  const f = sichtfenster();
  const neu = Math.min(zoomMax(), Math.max(zoomMin(), f.breitePx / (bis - von)));
  setzeTaktBreite(neu);
  el.flaeche.scrollLeft = von * neu;
  zoomNachzeichnen();
}

// ── Das Rad über der Fläche
//
//   Rad             senkrecht rollen   (der Browser, kein Code hier)
//   Umschalt+Rad    waagerecht rollen  (der Browser)
//   Strg+Rad        waagerecht zoomen, der Takt unter dem Zeiger bleibt
//   Alt+Rad         die Höhe aller Spuren, die Spur unter dem Zeiger bleibt
//
// Der Zoomfaktor kommt aus dem Weg des Rads, nicht aus der Zahl der
// Ereignisse.
el.flaeche?.addEventListener('wheel', (e) => {
  if (e.ctrlKey) {
    // Sonst zoomt der Browser die ganze Seite.
    e.preventDefault();
    zoome(zoomFaktorAusRad(e.deltaY, e.deltaMode), e.clientX);
    return;
  }
  if (e.altKey) {
    e.preventDefault();
    spurHoeheMitRad(e);
  }
}, { passive: false });

// Strg+Rad zoomt nie die Seite — auch nicht über Band, Säule oder Master. Am
// Dokument mit `passive: false`: Chrome behandelt Radhörer an `document` sonst als
// passiv, und `preventDefault` wirkte nicht.
document.addEventListener('wheel', (e) => {
  if (e.ctrlKey && !e.defaultPrevented) e.preventDefault();
}, { passive: false });

/**
 * Alt+Rad: die Höhe aller Spuren, eine Stufe je Rastschritt.
 *
 * Vorschau sofort, das Modell einmal. Die Höhe steht je Spur im Modell (siehe
 * `setzeAlleSpurhoehen`); ein Schritt im Verlauf je Radraster wären bei einer
 * Drehung acht.
 */
function spurHoeheMitRad(e) {
  if (!modell.spuren.length) return;
  // Ein Touchpad liefert viele kleine Werte: sammeln, bis ein Rastschritt
  // (100 Einheiten) voll ist. Ein Richtungswechsel verwirft den Rest.
  const weg = e.deltaMode === 1 ? e.deltaY * (100 / 3) : e.deltaY;
  if (hoeheRad.weg !== 0 && Math.sign(weg) !== Math.sign(hoeheRad.weg)) hoeheRad.weg = 0;
  hoeheRad.weg += weg;
  const schritte = Math.trunc(Math.abs(hoeheRad.weg) / 100);
  if (schritte === 0) return;
  // Rad nach oben (negatives deltaY) heisst grösser — wie beim Zoom.
  const richtung = hoeheRad.weg < 0 ? 1 : -1;
  hoeheRad.weg -= Math.sign(hoeheRad.weg) * schritte * 100;

  const zeileUnter = e.target instanceof Element ? e.target.closest('.schnitt-spur') : null;
  const spurUnter = zeileUnter ? Number(zeileUnter.dataset.spur) : 0;
  let hoehe = hoeheRad.ziel ?? sichtHoehe(modell.spuren[spurUnter] ? spurUnter : 0);
  const vorher = hoehe;
  for (let i = 0; i < schritte; i += 1) {
    hoehe = Math.min(SPUR_HOEHE_MAX, Math.max(SPUR_HOEHE_MIN, spurHoeheStufe(hoehe, richtung)));
  }
  if (hoehe === vorher && hoeheRad.ziel === null
    && !fuellt() && alleAuf(hoehe)) {
    // An der Grenze, und alles steht schon dort: nichts zu tun, nichts zu sagen.
    return;
  }

  // Wo die Spur unter dem Zeiger jetzt beginnt, und wie tief der Zeiger in ihr steht.
  const obenVorher = zeileUnter ? zeileUnter.getBoundingClientRect().top : 0;
  const anteil = zeileUnter && vorher > 0
    ? Math.min(1, Math.max(0, (e.clientY - obenVorher) / zeileUnter.getBoundingClientRect().height))
    : 0;
  for (const zeile of el.spuren.querySelectorAll('.schnitt-spur')) {
    zeigeSpurHoehe(zeile, hoehe);
  }
  if (zeileUnter) {
    const nachher = zeileUnter.getBoundingClientRect();
    const sollOben = e.clientY - anteil * nachher.height;
    el.flaeche.scrollTop += nachher.top - sollOben;
  }
  hoeheRad.ziel = hoehe;
  standZeile.hinweis = `Spurhöhe ${hoehe} px`;
  uebersichtAnfordern();

  clearTimeout(hoeheRad.zeitgeber);
  hoeheRad.zeitgeber = setTimeout(() => {
    const ziel = hoeheRad.ziel;
    // Erst die Vorschau beenden, dann schreiben: `setzeAlleSpurhoehen`
    // zeichnet neu, und das darf jetzt wieder.
    hoeheRad.ziel = null;
    hoeheRad.weg = 0;
    // Die Rollstellung überlebt den Neubau nicht von selbst, wenn sich die
    // Gesamthöhe ändert — sie steht aber schon richtig, also festhalten.
    const oben = el.flaeche.scrollTop;
    if (ziel !== null && (fuellt() || !alleAuf(ziel))) {
      setzeAlleSpurhoehen(ziel);
    } else if (neubauOffen) {
      zeichneSpuren();
    }
    el.flaeche.scrollTop = oben;
  }, 300);
}

/**
 * Die Kanten der sichtbaren Spurfläche in Fensterkoordinaten — für das
 * Rollen am Rand (`ziehen.js`, `rollen.kanten`).
 *
 * Nicht der Rand des Rollbereichs. Links klebt der Spurkopf, oben kleben die
 * Zeitzeilen, unten die Master-Zeile; ein Clip, der unter den Kopf gezogen wird,
 * ist schon „am Rand“.
 */
function rollKanten() {
  const rand = el.flaeche.getBoundingClientRect();
  const stil = getComputedStyle(el.flaeche);
  const kopfBreite = parseFloat(stil.getPropertyValue('--kopf-breite')) || 0;
  const polster = parseFloat(stil.paddingLeft) || 0;
  const lineal = el.lineal?.getBoundingClientRect();
  const master = document.getElementById('schnitt-master')?.getBoundingClientRect();
  return {
    links: rand.left + polster + kopfBreite,
    rechts: rand.left + el.flaeche.clientWidth,
    oben: lineal && lineal.height ? Math.max(rand.top, lineal.bottom) : rand.top,
    unten: master && master.height && master.top > rand.top && master.top < rand.bottom
      ? master.top
      : rand.top + el.flaeche.clientHeight,
  };
}

/** Kanten, an denen nichts rollt — für einen Zeiger, der die Fläche noch nicht erreicht hat. */
const KEIN_RAND = Object.freeze({ links: -1e9, rechts: 1e9, oben: -1e9, unten: 1e9 });

/**
 * Der Auftrag „am Rand rollen“ für einen Zug auf der Fläche (`ziehen.js`).
 *
 * Eine Funktion und keine Konstante.
 *
 * @param {{senkrecht?: boolean, erstInDerFlaeche?: boolean}} [mehr]
 * `senkrecht: false` für Züge entlang der Zeit (Kante, Marke);
 * `erstInDerFlaeche` für Züge, die ausserhalb beginnen (Bibliothekszeile):
 * Solange der Zeiger die Fläche nicht erreicht hat, rollt nichts — sonst
 * rollte sie schon beim Anfassen der Zeile in der Säule nach oben.
 */
function flaecheRollen(mehr = {}) {
  if (!el.flaeche) return null;
  const kanten = mehr.erstInDerFlaeche
    ? (e) => {
      const k = rollKanten();
      const drin = e && e.clientX >= k.links && e.clientX <= k.rechts + 400
        && e.clientY >= k.oben - 200 && e.clientY <= k.unten + 200;
      return drin ? k : KEIN_RAND;
    }
    : rollKanten;
  return { element: el.flaeche, kanten, tempo: randRollen, senkrecht: mehr.senkrecht !== false };
}

// ── Schwenken mit der mittleren Maustaste
//
// Drücken, ziehen: Die Fläche folgt dem Zeiger in beiden Achsen.
let schwenk = null;

function schwenkEnde(e) {
  if (!schwenk || (e && e.pointerId !== schwenk.zeiger)) return;
  const z = schwenk;
  schwenk = null;
  delete el.flaeche.dataset.schwenkt;
  try {
    el.flaeche.releasePointerCapture?.(z.zeiger);
  } catch {
    // Das Capture ist schon weg.
  }
}

el.flaeche?.addEventListener('pointerdown', (e) => {
  if (e.button !== 1 || schwenk) return;
  e.preventDefault();
  schwenk = {
    zeiger: e.pointerId, x: e.clientX, y: e.clientY,
    links: el.flaeche.scrollLeft, oben: el.flaeche.scrollTop,
  };
  gestenZeiger.add(e.pointerId);
  el.flaeche.dataset.schwenkt = 'true';
  try {
    el.flaeche.setPointerCapture(e.pointerId);
  } catch {
    // Ohne aktiven Zeiger (nachgestellte Ereignisse) gibt es kein Capture.
  }
});
el.flaeche?.addEventListener('pointermove', (e) => {
  if (!schwenk || e.pointerId !== schwenk.zeiger) return;
  el.flaeche.scrollLeft = schwenk.links - (e.clientX - schwenk.x);
  el.flaeche.scrollTop = schwenk.oben - (e.clientY - schwenk.y);
});
el.flaeche?.addEventListener('pointerup', schwenkEnde);
el.flaeche?.addEventListener('pointercancel', schwenkEnde);
el.flaeche?.addEventListener('lostpointercapture', schwenkEnde);
window.addEventListener('blur', () => schwenkEnde(null));
// Windows zeigt bei gedrückter mittlerer Taste sein eigenes Rollkreuz und
// rollt selbst; das Kompatibilitätsereignis `mousedown` ist die Stelle, an der
// man es abbestellt. `auxclick`, damit ein Mittelklick auf nichts „klickt“.
el.flaeche?.addEventListener('mousedown', (e) => {
  if (e.button === 1) e.preventDefault();
});
el.flaeche?.addEventListener('auxclick', (e) => {
  if (e.button === 1) e.preventDefault();
});

// ── Die Uebersichtsleiste
//
// Die ganze Flaeche auf Fensterbreite: jeder Clip als Balken in Spurfarbe, das
// Sichtfenster als heller Rahmen, der Kopf als Strich. Gezeichnet wird nach jeder
// Aenderung, bei jedem Rollen (per requestAnimationFrame) und mit jedem
// Statusbericht, solange der Kopf laeuft.
el.uebersicht = document.getElementById('schnitt-uebersicht');
let uebersichtAngefordert = false;

/** Sichtbare Takte und Beginn des Sichtfensters, aus dem Scroll-Container. */
function sichtfenster() {
  const stil = getComputedStyle(el.flaeche);
  const kopfBreite = parseFloat(stil.getPropertyValue('--kopf-breite')) || 0;
  const polster = parseFloat(stil.paddingLeft) || 0;
  const tb = taktBreite();
  const breitePx = Math.max(1, el.flaeche.clientWidth - polster - kopfBreite);
  return { von: el.flaeche.scrollLeft / tb, takte: breitePx / tb, breitePx, tb };
}

function zeichneUebersicht() {
  uebersichtAngefordert = false;
  const c = el.uebersicht;
  if (!c || !el.flaeche) return;
  const dpr = window.devicePixelRatio || 1;
  const w = c.clientWidth;
  const h = c.clientHeight;
  if (!w || !h) return;
  if (c.width !== Math.round(w * dpr) || c.height !== Math.round(h * dpr)) {
    c.width = Math.round(w * dpr);
    c.height = Math.round(h * dpr);
  }
  const g = c.getContext('2d');
  g.setTransform(dpr, 0, 0, dpr, 0, 0);
  g.clearRect(0, 0, w, h);
  const gesamt = takte();
  const px = w / gesamt;
  const stil = getComputedStyle(document.body);
  const zeilen = Math.max(1, modell.spuren.length);
  const zh = h / zeilen;
  for (const clip of modell.clips) {
    const farbe = clip.farbe ?? modell.spuren[clip.spur]?.farbe ?? 0;
    g.fillStyle = stil.getPropertyValue(`--spur-schirm-${farbe}`).trim() || stil.getPropertyValue('--wf-gedaempft').trim();
    g.fillRect(
      clip.startTakt * px, clip.spur * zh + 1,
      Math.max(1, clip.laengeTakte * px), Math.max(1, zh - 2),
    );
  }
  const f = sichtfenster();
  // Saum und Kern, nicht eine Farbe.
  //
  // Ein Token hilft nicht, weil die Spurfarben mitkippen.
  const saum = stil.getPropertyValue('--uebersicht-rahmen-saum').trim()
    || 'rgb(0 0 0 / 0.9)';
  const kern = stil.getPropertyValue('--uebersicht-rahmen-kern').trim()
    || 'rgb(255 255 255 / 0.9)';
  const fw = Math.max(2, f.takte * px);
  g.lineWidth = 1;
  g.strokeStyle = saum;
  g.strokeRect(f.von * px + 0.5, 0.5, fw - 1, h - 1);
  // Der Kern sitzt innen: Aussen ist die Kante gegen die Nachbarschaft,
  // innen gegen den eigenen Inhalt - und der ist heller.
  g.strokeStyle = kern;
  g.strokeRect(f.von * px + 1.5, 1.5, Math.max(1, fw - 3), Math.max(1, h - 3));
  // Die Griffenden: je ein kurzer Balken innen an beiden Kanten — das Zeichen,
  // dass man den Rahmen dort aufziehen kann. Erst ab einer Breite, in der sie nicht
  // aneinanderstossen; die Kanten sind auch ohne das Zeichen greifbar
  // (`uebersichtGriff`).
  if (fw >= 18 && h >= 12) {
    const gh = h - 12;
    g.fillStyle = saum;
    g.fillRect(f.von * px + 3, 5, 4, gh + 2);
    g.fillRect(f.von * px + fw - 7, 5, 4, gh + 2);
    g.fillStyle = kern;
    g.fillRect(f.von * px + 4, 6, 2, gh);
    g.fillRect(f.von * px + fw - 6, 6, 2, gh);
  }
  // Der Rollbalken sagt, wo er steht. `aria-valuenow` in Prozent -
  // die Rolle `scrollbar` verlangt es, und ein Vorleser liest sonst nur
  // den Namen.
  const gesamtPx = Math.max(1, gesamt * f.tb);
  c.setAttribute('aria-valuenow',
    String(Math.round(Math.min(100, Math.max(0, (f.von * f.tb / gesamtPx) * 100)))));
  // Die Einfügestelle steht auch hier - und der Kopf nur, solange er eine eigene Linie hat: im Lauf oder ohne Stelle.
  if (marke !== null) {
    // Die Leiste ist in beiden Themen ein Schirm: ihr Knochenton, nicht der der Platte.
    g.fillStyle = stil.getPropertyValue('--display-signal').trim();
    g.fillRect(marke * px - 0.5, 0, 1.5, h);
  }
  if (kopf.geladen && kopf.positionBestaetigt && (kopf.laeuft || marke === null)) {
    g.fillStyle = stil.getPropertyValue('--kopf-farbe').trim();
    g.fillRect(kopf.takt * px - 0.5, 0, 1.5, h);
  }
}

function uebersichtAnfordern() {
  if (uebersichtAngefordert) return;
  uebersichtAngefordert = true;
  requestAnimationFrame(zeichneUebersicht);
}

/** Legt das Sichtfenster mittig auf den Takt unter `clientX` der Uebersicht. */
function uebersichtSpringen(clientX) {
  const c = el.uebersicht;
  const rand = c.getBoundingClientRect();
  const takt = Math.max(0, (clientX - rand.left) / rand.width) * takte();
  const f = sichtfenster();
  el.flaeche.scrollLeft = Math.max(0, takt * f.tb - f.breitePx / 2);
}

el.flaeche?.addEventListener('scroll', uebersichtAnfordern, { passive: true });

/**
 * Beim Rollen nachzeichnen — aber erst, wenn es steht.
 *
 * Eine Kachel, die breiter ist als ein Streifen, zeichnet nur den Streifen unter
 * dem Fenster. Wer über eine Streifengrenze rollt, braucht das nächste Bild; wer
 * innerhalb eines Streifens rollt, braucht gar nichts, und `kachelStreifen`
 * liefert dann denselben Bereich — das Bild liegt im Speicher und hängt sich nur
 * um.
 */
let rollZeichner = 0;
// Nur ein waagerechtes Rollen. Streifen und Clipvergleich hängen am Zeitfenster, und das
// ändert nur `scrollLeft`.
let rollLinks = null;
el.flaeche?.addEventListener('scroll', () => {
  if (el.flaeche.scrollLeft === rollLinks) return;
  rollLinks = el.flaeche.scrollLeft;
  clearTimeout(rollZeichner);
  vergleichVerwerfen();
  // Steht ein Nachzeichnen des Zooms aus (`zoomNachzeichnen`), zeichnet es — sonst zeichnete dieselbe Fläche zweimal.
  rollZeichner = setTimeout(() => { if (!zoomZeichner) zeichneSpuren('zoom'); vergleichAuffrischen(); }, 120);
}, { passive: true });
window.addEventListener('resize', () => { uebersichtAnfordern(); vergleichAuffrischen(); });
// Virtualisiert: schon im Rollen nachziehen, nicht erst 120 ms danach — ein Bild je Schub, und nur, wenn das
// Fenster den gebauten Bereich verlässt (`virtNachziehen` prüft das zuerst).
let virtBild = 0;
el.flaeche?.addEventListener('scroll', () => {
  if (!virt.an || virtBild) return;
  virtBild = requestAnimationFrame(() => { virtBild = 0; virtNachziehen(); });
}, { passive: true });
// Das dB-Gitter in den Clips: zu per Vorgabe; gemalt wird nur das Canvas der Marken.
{
  const haken = document.getElementById('schnitt-pegelgitter');
  if (haken) haken.checked = pegelGitterAn;
}
document.getElementById('schnitt-pegelgitter')?.addEventListener('change', (e) => {
  pegelGitterAn = e.target.checked === true;
  try { localStorage.setItem(PEGEL_GITTER_SCHLUESSEL, pegelGitterAn ? 'an' : 'aus'); } catch { /* nur diese Sitzung merkt es nicht */ }
  const clips = new Map(modell.clips.map((c) => [c.id, c]));
  for (const kachel of el.spuren.querySelectorAll('.schnitt-clip')) {
    const clip = clips.get(kachel.dataset.clip);
    if (clip) zeichnePegelmarke(kachel, clip);
  }
});
// Deckband, Nahansicht und Fensterhöhe verändern den freien Platz auch ohne Fenstereignis.
if (el.flaeche && typeof ResizeObserver === 'function') {
  new ResizeObserver(() => automationsklappenAnordnen()).observe(el.flaeche);
  // Dieselbe Frage für die Füllhöhe der Spuren: Beobachtet wird die Fläche und alles darin, gerechnet nur, wenn sich eine Höhe
  // geändert hat (beim Zoomen ändern sich in jedem Bild die Breiten). Erst im nächsten Bild, weil ein Beobachter, der in seinem
  // Rückruf Beobachtetes verstellt, einen Seitenfehler meldet.
  const zuletzt = new WeakMap();
  let angemeldet = 0;
  const hoehen = new ResizeObserver((eintraege) => {
    let anders = false;
    for (const { target, contentRect } of eintraege) {
      if (zuletzt.get(target) === contentRect.height) continue;
      zuletzt.set(target, contentRect.height);
      anders = true;
    }
    if (anders && !angemeldet) angemeldet = requestAnimationFrame(() => { angemeldet = 0; fuelleHoehe(); });
  });
  for (const teil of [el.flaeche, ...el.flaeche.children]) hoehen.observe(teil);
}
/**
 * Der Zug an der Übersicht — mit allen drei Ausgängen.
 *
 * Ein Sprung ist eine Geste, die man versehentlich macht — die Leiste ist 28 px
 * hoch und klebt über der Fläche. Ohne Rückweg müsste man die Stelle von Hand
 * wiederfinden.
 */
let uebersichtZug = null;

/**
 * Wie breit die greifbare Kante des Rahmens ist, in Pixeln je Seite.
 *
 * Acht, und der Rahmen bleibt trotzdem in der Mitte greifbar: Ist er schmaler
 * als drei Kanten, teilt `uebersichtGriff` ihn in Drittel.
 */
const UEBERSICHT_KANTE_PX = 8;

/** Das Sichtfenster in Anteilen der ganzen Fläche, wie es jetzt steht. */
function uebersichtFensterJetzt() {
  const f = sichtfenster();
  return uebersichtFenster({
    scrollLeft: el.flaeche.scrollLeft, fensterBreite: f.breitePx, taktBreite: f.tb, takte: takte(),
  });
}

/** Welchen Griff die Stelle `clientX` der Übersicht trifft: `links`, `rechts`, `mitte` oder `aussen`. */
function uebersichtGriffBei(clientX) {
  const rand = el.uebersicht.getBoundingClientRect();
  if (!(rand.width > 0)) return 'aussen';
  return uebersichtGriff(
    (clientX - rand.left) / rand.width, uebersichtFensterJetzt(), UEBERSICHT_KANTE_PX / rand.width,
  );
}

function uebersichtEnde(uebernehmen) {
  if (!uebersichtZug) return false;
  const z = uebersichtZug;
  // Erst wegräumen, dann loslassen: `releasePointerCapture` löst
  // `lostpointercapture` aus, und der hängt an derselben Funktion.
  uebersichtZug = null;
  delete el.uebersicht.dataset.zieht;
  el.uebersicht.releasePointerCapture?.(z.zeiger);
  if (!uebernehmen) {
    // Ein Zug an einer Kante hat die Taktweite verändert; Escape stellt beides her.
    if (taktBreite() !== z.vorherTakt) {
      setzeTaktBreite(z.vorherTakt);
      zoomNachzeichnen();
    }
    el.flaeche.scrollLeft = z.vorher;
  } else if (!z.gezogen && z.klickSpringt) {
    // Ein Klick IN den Rahmen, ohne Zug: Er springt mittig auf die Stelle —
    // wie jeder Klick auf die Übersicht, nur erst beim Loslassen, weil der
    // Druck noch ein Zug hätte werden können.
    uebersichtSpringen(z.x0);
  }
  return z.gezogen;
}

/**
 * Der Zug an der Übersicht — der Rahmen ist ein Rollbalken mit Griffenden.
 *
 * - Neben dem Rahmen drücken: Das Fenster springt sofort mittig dorthin, und
 *   wer weiterzieht, schiebt es.
 * - Im Rahmen drücken und ziehen: Das Fenster wandert um den Zugweg.
 */
el.uebersicht?.addEventListener('pointerdown', (e) => {
  if (e.button !== 0) return;
  e.preventDefault();
  // Eine Markierung, die woanders begonnen hat, gehört weg, sobald man hier anfasst.
  const auswahl = window.getSelection?.();
  if (auswahl && !auswahl.isCollapsed) auswahl.removeAllRanges();
  el.uebersicht.setPointerCapture(e.pointerId);
  const griff = uebersichtGriffBei(e.clientX);
  uebersichtZug = {
    zeiger: e.pointerId, x0: e.clientX, gezogen: false,
    vorher: el.flaeche.scrollLeft, vorherTakt: taktBreite(),
    griff: griff === 'aussen' ? 'mitte' : griff,
    klickSpringt: griff === 'mitte',
    breite: Math.max(1, el.uebersicht.getBoundingClientRect().width),
    fenster: null,
  };
  el.uebersicht.focus({ preventScroll: true });
  // Der Klick daneben springt sofort. Er ist die häufigere der Gesten,
  // und ein Sprung, der erst beim Loslassen käme, fühlte sich zäh an.
  if (griff === 'aussen') uebersichtSpringen(e.clientX);
  // Der Ausgangsrahmen des Zugs — nach dem Sprung gemessen, damit ein
  // Weiterziehen dort ansetzt, wo das Fenster jetzt steht.
  uebersichtZug.fenster = uebersichtFensterJetzt();
});

el.uebersicht?.addEventListener('pointermove', (e) => {
  if (!uebersichtZug) {
    // Ohne Zug nur die Rückmeldung: welcher Griff unter dem Zeiger liegt
    // (das CSS macht daraus den Cursor).
    el.uebersicht.dataset.griff = uebersichtGriffBei(e.clientX);
    return;
  }
  // Ab 4 px ist es ein Zug — dieselbe Schwelle wie beim Auswahlrahmen
  // (`RAHMEN_SCHWELLE`). Darunter bleibt es ein Klick.
  if (!uebersichtZug.gezogen
    && Math.abs(e.clientX - uebersichtZug.x0) >= RAHMEN_SCHWELLE) {
    uebersichtZug.gezogen = true;
    el.uebersicht.dataset.zieht = 'true';
  }
  if (!uebersichtZug.gezogen) return;
  const z = uebersichtZug;
  const ziel = uebersichtZugRechne(z.fenster, z.griff, (e.clientX - z.x0) / z.breite, {
    fensterBreite: sichtfenster().breitePx, takte: takte(), min: zoomMin(), max: zoomMax(),
  });
  if (z.griff !== 'mitte' && Math.abs(ziel.taktBreite - taktBreite()) > 1e-6) {
    setzeTaktBreite(ziel.taktBreite);
    zoomNachzeichnen();
  }
  el.flaeche.scrollLeft = ziel.scrollLeft;
});
el.uebersicht?.addEventListener('pointerleave', () => {
  if (!uebersichtZug) delete el.uebersicht.dataset.griff;
});

el.uebersicht?.addEventListener('pointerup', () => uebersichtEnde(true));
el.uebersicht?.addEventListener('pointercancel', () => uebersichtEnde(false));
el.uebersicht?.addEventListener('lostpointercapture', () => uebersichtEnde(true));
// Kein Kontextmenü mitten im Zug: Es verschluckt das `pointerup`, und der Zug
// bliebe hängen.
el.uebersicht?.addEventListener('contextmenu', (e) => {
  if (uebersichtZug) e.preventDefault();
});

/**
 * Das Rad über der Übersicht rollt den Ausschnitt — waagerecht.
 *
 * `{ passive: false }`, sonst wirkt `preventDefault()` nicht und die Seite rollt
 * mit. Beide Achsen zählen: Ein Mausrad liefert `deltaY`, ein Touchpad-Wisch nach
 * rechts `deltaX`.
 */
el.uebersicht?.addEventListener('wheel', (e) => {
  if (!el.flaeche) return;
  e.preventDefault();
  // Mit Strg zoomt das Rad auch hier — um die Fenstermitte, weil der Zeiger
  // in der Übersicht auf das ganze Stück zeigt und nicht auf einen Takt im Bild.
  if (e.ctrlKey) {
    // Das Ereignis endet hier. Die Übersicht liegt IN der Fläche, und deren Radhörer zoomt bei Strg um den
    // Zeiger (`zoome`).
    e.stopPropagation();
    zoomeMitte(zoomFaktorAusRad(e.deltaY, e.deltaMode));
    return;
  }
  const weg = Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : e.deltaY;
  el.flaeche.scrollLeft += weg;
}, { passive: false });

/**
 * Die Tastatur: eine Bildbreite je Pfeil, mit Umschalt ein Viertel.
 *
 * Die Bildbreite ist das Mass, in dem man an einer Übersicht denkt („eine
 * Seite weiter"); das Viertel ist die feine Stufe, die Drehregler und
 * `ziehen.js` an derselben Taste anbieten. Home und Ende sind der Anfang
 * und das Ende der Fläche — ohne sie müsste man dreissigmal drücken.
 */
el.uebersicht?.addEventListener('keydown', (e) => {
  if (!el.flaeche) return;
  // Escape bricht einen laufenden Zug ab - der dritte Ausgang neben `pointerup`
  // und `pointercancel`. Er steht hier und nicht am Dokument, weil `pointerdown` den
  // Fokus auf die Leiste legt: Wer zieht, hat sie.
  if (e.key === 'Escape') {
    if (uebersichtEnde(false)) { e.preventDefault(); e.stopPropagation(); }
    return;
  }
  const f = sichtfenster();
  const schritt = f.breitePx * (e.shiftKey ? 0.25 : 1);
  let ziel = null;
  if (e.key === 'ArrowLeft') ziel = el.flaeche.scrollLeft - schritt;
  else if (e.key === 'ArrowRight') ziel = el.flaeche.scrollLeft + schritt;
  else if (e.key === 'Home') ziel = 0;
  else if (e.key === 'End') ziel = takte() * f.tb;
  if (ziel === null) return;
  e.preventDefault();
  // `stopPropagation`, weil die Fläche dieselben Tasten belegt. Ohne
  // das liefe ein Pfeil hier und beim Dokumenthörer - zwei Wirkungen auf
  // einen Druck.
  e.stopPropagation();
  el.flaeche.scrollLeft = Math.max(0, ziel);
});

// ── Die Kürzelkarte
//
// Eine Liste, ein Ort. Wer eine Taste dazubaut, trägt sie hier ein.

el.kuerzelSchirm = document.getElementById('schnitt-kuerzel-schirm');
el.kuerzelListe = document.getElementById('schnitt-tastenhilfe');
el.kuerzelSchliessen = document.getElementById('schnitt-kuerzel-schliessen');
el.kuerzelKnopf = document.getElementById('schnitt-kuerzel-knopf');
let kuerzelHerkunft = null;

if (el.kuerzelListe) {
  el.kuerzelListe.replaceChildren(...schnittTastenHilfe().map((t) => {
    const zeile = document.createElement('div');
    const kbd = document.createElement('kbd');
    kbd.textContent = tasten(t.taste);
    const was = document.createElement('span');
    was.textContent = tasten(t.was);
    zeile.append(kbd, was);
    return zeile;
  }));
}

function kuerzelkarteOffen() {
  return !!el.kuerzelSchirm && el.kuerzelSchirm.getBoundingClientRect().height > 0;
}

function schalteKuerzelkarte(an) {
  const schirm = el.kuerzelSchirm;
  if (!schirm) return;
  const soll = an === undefined ? !kuerzelkarteOffen() : !!an;
  for (const geschwister of document.body.children) {
    if (geschwister !== schirm) geschwister.inert = soll;
  }
  if (soll) {
    kuerzelHerkunft = document.activeElement;
    schirm.hidden = false;
    el.kuerzelSchliessen?.focus();
  } else {
    schirm.hidden = true;
    if (kuerzelHerkunft?.isConnected) kuerzelHerkunft.focus();
    kuerzelHerkunft = null;
  }
}

el.kuerzelSchliessen?.addEventListener('click', () => schalteKuerzelkarte(false));
el.kuerzelKnopf?.addEventListener('click', () => schalteKuerzelkarte(true));

// Der Export hat einen Umfang, und fuer vier weitere Knoepfe ist in der Kopfleiste
// neben dem Statustext kein Platz.
el.rendern?.addEventListener('click', () => schalteExportKarte(true));

// ── Sichern und Öffnen ────────────────────────────────────────────────
//
// Ohne Engine und ohne Protokoll. Der Browser kann eine Datei herunterladen
// und eine zurücklesen; eine Nachricht dafür wäre ein Rundlauf für etwas, das hier
// fertig vorliegt.

/**
 * Lädt die Fläche als JSON herunter.
 *
 * Der Name trägt Datum und Uhrzeit wie beim Bounce, damit zwei Stände
 * nebeneinander liegen können, ohne sich zu überschreiben.
 */
el.sichern?.addEventListener('click', () => {
  const jetzt = new Date();
  const zwei = (n) => String(n).padStart(2, '0');
  const name = `schnitt-${jetzt.getFullYear()}${zwei(jetzt.getMonth() + 1)}`
    + `${zwei(jetzt.getDate())}-${zwei(jetzt.getHours())}${zwei(jetzt.getMinutes())}`
    + `${zwei(jetzt.getSeconds())}.projekt.json`;
  const blob = new Blob([schreiben(modell)], { type: 'application/json' });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = name;
  a.click();
  // Wieder freigeben. Ein Objekt-URL hält den Blob im Speicher, bis die
  // Seite endet; wer oft sichert, sammelt sie sonst an.
  setTimeout(() => URL.revokeObjectURL(url), 0);
  // Der Satz nennt, was geschah, nicht das Ergebnis.
  //
  // Ein `<a download>` liefert keine Bestaetigung: Bricht der Download ab oder lehnt der Host ihn
  // ab, meldet die Flaeche trotzdem Erfolg.
  standZeile.hinweis = `Download gestartet: ${name} — er liegt im `
    + 'Download-Ordner des Browsers, nicht im Projektordner';
  el.stand.title = '';
});

el.oeffnen?.addEventListener('click', () => el.datei?.click());

el.datei?.addEventListener('change', () => {
  const datei = el.datei.files?.[0];
  if (!datei) return;
  const leser = new FileReader();
  leser.onload = () => {
    // `lesen()` wirft nicht. Es gibt bei Schrott die Vorgabe zurück — und genau
    // das wäre hier das Schlimmste, was passieren kann.
    const roh = String(leser.result ?? '');
    let gelesen = null;
    try {
      const d = JSON.parse(roh);
      if (d && Array.isArray(d.clips)) gelesen = lesen(roh);
    } catch {
      gelesen = null;
    }
    if (!gelesen) {
      standZeile.hinweis = `„${datei.name}" ist keine Schnittdatei`;
      return;
    }
    quellenwechselImModell(modell, gelesen, true);
    modell = gelesen;
    zeigeTempo();
    zeichne();
    schreibeSpeicher();
    standZeile.hinweis =
      `${datei.name} geöffnet — ${modell.clips.length} Clips bei ${modell.tempo} bpm`;
  };
  leser.onerror = () => {
    standZeile.hinweis = `„${datei.name}" liess sich nicht lesen`;
  };
  leser.readAsText(datei);
  // Zurücksetzen, damit dieselbe Datei ein zweites Mal gewählt werden kann:
  // Ohne das feuert `change` beim gleichen Namen nicht noch einmal.
  el.datei.value = '';
});

/**
 * Der zuletzt gerenderte Pfad.
 *
 * Nur im Speicher, nicht in `localStorage`: Er gilt für diese Sitzung. Wer die
 * Seite neu lädt, hat die Datei noch, aber der Weg dorthin ist der Explorer oder
 * die Bibliothek.
 */
let letzterSchnitt = null;

/**
 * `merke_analyse` (`bibliothek.rs`) sucht den Eintrag und gibt `false` zurück,
 * wenn es ihn nicht gibt. Es legt keinen an: Wie bei `merke_hotcues` fügt ein
 * blosses Laden nichts hinzu, nur das Markieren.
 */
let ordnerEingelesen = false;

/** Auf welche `libScan`-Antwort gewartet wird, und was dann geschieht. */
let wartetAufScan = null;

/**
 * Lädt den fertigen Schnitt auf ein Deck.
 *
 * Derselbe Befehl, den die Hauptseite benutzt (`loadTrack`), aus diesem
 * Fenster geschickt. Es braucht dafür keine Deckbedienung: Der Befehl geht an die
 * Engine, und die Hauptseite sieht das Ergebnis über ihren eigenen Statusbericht.
 */
function aufDeck(deck) {
  if (!sendeAnEngine || !letzterSchnitt) return;
  // Erst einlesen, dann laden — sonst fällt die Analyse auf den Boden.
  // Die Begründung steht bei `ordnerEingelesen`.
  if (!ordnerEingelesen) {
    standZeile.hinweis = `Wird eingelesen, dann auf ${deck.toUpperCase()} …`;
    einlesen(() => ladeAufDeck(deck));
    return;
  }
  ladeAufDeck(deck);
}

function ladeAufDeck(deck) {
  if (!sendeAnEngine || !letzterSchnitt) return;
  sendeAnEngine(loadTrack(naechsteId++, deck, letzterSchnitt));
  // Kurz halten, aus demselben Grund wie darunter.
  standZeile.hinweis = `Auf Deck ${deck.toUpperCase()} geladen — im Pult hörbar`;
  el.stand.title = letzterSchnitt;
}

for (const knopf of document.querySelectorAll('[data-schnitt-deck]')) {
  knopf.addEventListener('click', () => aufDeck(knopf.dataset.schnittDeck));
}

/**
 * Nimmt den Ordner der Schnitte in die Bibliothek auf.
 *
 * `libScan` auf den Ordner, nicht auf die einzelne Datei: Den Befehl gibt
 * es, er ist nachweislich idempotent (`bibliothek.rs`, `scanne()` führt ein
 * `bekannt_vorher`-Set und überspringt Bekanntes), und ein zweiter Befehl
 * für eine Datei wäre eine Protokolländerung für nichts.
 *
 * Der Ordner wird aus dem Pfad abgeleitet, den die Engine gemeldet hat — nicht
 * selbst zusammengesetzt.
 */
// `el.inBibliothek`, nicht `el['schnitt-in-bibliothek']`.
el.inBibliothek?.addEventListener('click', () => einlesen(null));

/**
 * Liest den Ordner der Schnitte ein.
 *
 * Die Antwort wird über die `id` zugeordnet, nicht über das nächste
 * `bibliothek`-Ereignis. Dieselbe Nachricht beantwortet auch jede Suche in der
 * Säule.
 *
 * @param {(() => void) | null} danach Läuft, sobald die Antwort da ist.
 */
function einlesen(danach) {
  if (!sendeAnEngine || !letzterSchnitt) return;
  const ordner = letzterSchnitt.replace(/[\\/][^\\/]+$/, '');
  const id = naechsteId++;
  wartetAufScan = { id, danach };
  sendeAnEngine(libScan(id, ordner));
  // Der Pfad gehört in den Tooltip, nicht in die Leiste: In voller Länge drückt er
  // die Knöpfe daneben aus der Kopfleiste.
  if (!danach) {
    standZeile.hinweis = 'Ordner wird eingelesen …';
    el.stand.title = ordner;
  }
}

// `verbinde` gibt das Sendeobjekt zurueck - es kommt nicht als Argument in `beiZustand`.
erwarteSitzung(true);
const verbindung = verbinde({
  beiEreignis: (ereignis) => {
    if (ereignis.type === Ereignis.STATUS) { exportDecks = ereignis.decks ?? []; ausgangLesen(ereignis); }
    const laden = exportDeckWarten.get(ereignis.id);
    if (laden && [Ereignis.TRACK_GELADEN,Ereignis.FEHLER].includes(ereignis.type)) {
      clearTimeout(laden.timer);exportDeckWarten.delete(ereignis.id);
      if (ereignis.type === Ereignis.FEHLER) laden.reject(Error(ereignis.message || 'Deckladung abgewiesen.'));
      else laden.resolve(ereignis);
    }
    if (masterAntwort(ereignis)) return;
    // Titelmarken: die Antwort auf eine eigene Frage oder ihre Absage; `hello` und `status` liest das Modul nur mit.
    if (titelmarken?.nimm(ereignis)) return;
    if (dateivorschau.empfange(ereignis)) return;
    if (sampleTransfer?.empfange(ereignis)) return;
    if (ereignis.type === Ereignis.HALLO) {
      nachziehPlan.verwerfen();
      planWartenVerwerfen();
      kopf.annahme = null;
      kopf.streamGeneration = 0;
      kopf.profilAngefragt = 0;
      kopf.steuerAuftraege.clear();
      kopf.autoTransportAuftraege.clear();
      kopf.autoTransportQuittung = null;
      automationTransportAbbruch(true);
      kopf.positionBestaetigt = false;
      kopf.letzterPcmStand = null;
      kopf.handZeitBasis = null;
      kopf.eigeneAnnahme = null;
      // Die Sitzung dieses Fensters: Jedes `hello` einer Verbindung trägt ihre Kennung; ab jetzt steht sie
      // an jedem Schreiben und an jedem Lesen des Verlaufs, und der Stapel der Engine gehört diesem Fenster
      // allein. Nach einem Reconnect ist es eine neue Kennung; ist der Stapel nicht mitgekommen, sagt es die
      // Karte.
      setzeSitzung(ereignis.sessionId, ereignis.verlaufUebernommen === true);
      void pruefePaket();
      frageBibliothek();
      // Erst hier, nicht beim Laden: `token()` ist vor dem hello-Rahmen
      // leer, und `/aufnahmen` antwortete dann mit 404 - genau der
      // Fehler, den die Route absichtlich nicht von "gibt es nicht"
      // unterscheidet.
      frageAufnahmen();
      // Die Kanalfader stehen nicht im Statusbericht — sie ändern sich nur, wenn
      // jemand einen Regler bewegt. Eine frisch verbundene Oberfläche holt sie deshalb
      // einmal hier; danach kommt `mischungGeaendert` von selbst.
      sendeAnEngine?.(getSettings(naechsteId++));
    }
    if (ereignis.type === Ereignis.OK && kopf.steuerAuftraege.has(ereignis.id)) {
      const aktion = kopf.steuerAuftraege.get(ereignis.id);
      kopf.steuerAuftraege.delete(ereignis.id);
      const auto = kopf.autoTransportAuftraege.get(ereignis.id);
      kopf.autoTransportAuftraege.delete(ereignis.id);
      if (merkeSchnittAnnahme(ereignis)) {
        const eigene = kopf.eigeneAnnahme;
        // Ein eigener Transport darf nur den nachweislich eigenen geladenen Plan fortsetzen.
        kopf.eigeneAnnahme = eigene && eigene.streamGeneration === kopf.annahme.streamGeneration
          && eigene.ladeGeneration === kopf.annahme.ladeGeneration ? kopf.annahme : null;
        kopf.letzteSteuerung = aktion;
        kopf.autoTransportQuittung = auto ? { ...auto, nummer: kopf.annahme.nummer, streamGeneration: kopf.annahme.streamGeneration } : null;
      }
      zeigeSchnittWarten('Steuerung bereit · wartet auf Live-Abspielkopf');
    }
    if (ereignis.type === Ereignis.FEHLER) {
      kopf.steuerAuftraege.delete(ereignis.id);
      kopf.autoTransportAuftraege.delete(ereignis.id);
    }
    if (ereignis.type === Ereignis.STATUS) {
      kopf.vorschauAktiv = ereignis.audio?.dateivorschau?.angewendet === true && ereignis.audio.dateivorschau.ausgabeAktiv === true;
      zeigeKopf(ereignis.schnitt, Number(ereignis.audio?.abtastrate) || 0);
      // Derselbe Bericht, zweite Frage: Was liegt auf den Decks?
      zeigeDecks(ereignis);
      // Und die dritte: Was läuft bei der Engine an Exporten? Der Bericht ist die Wahrheit über die fremden Aufträge — er
      // fehlt, solange nichts läuft; die Karte zeichnet nur, wenn sich etwas ändert.
      exportNimmStatus(exportStand, ereignis.exporte, fensterSitzung());
      exportAnzeigen();
    }
    // Die sechs Ereignisse eines Exports: an alle Verbindungen. Was dem eigenen Auftrag gehört, ändert ihn; alles andere ändert nur
    // die Liste der fremden.
    if (ereignis.type === Ereignis.EXPORT_GESTARTET || ereignis.type === Ereignis.EXPORT_FORTSCHRITT
      || ereignis.type === Ereignis.EXPORT_FERTIG || ereignis.type === Ereignis.EXPORT_FEHLER
      || ereignis.type === Ereignis.EXPORT_ABGEBROCHEN || ereignis.type === Ereignis.EXPORT_ABBRUCH) {
      exportEreignis(ereignis);
    }
    // Das Echo des Abbruchs ist kein Fehler: Nach einem Abbruchwunsch schickt die Engine der bestellenden Verbindung den Fehler
    // „Export abgebrochen“ unter der Nummer des Befehls — neben dem Ereignis an alle. Er steht vor allen anderen Besitzern.
    if (ereignis.type === Ereignis.FEHLER && exportAbbruchEcho(ereignis)) return;
    // `trackLoaded` kommt nach `hello` unaufgefordert für jedes belegte Deck, mit
    // `id: 0`.
    if (ereignis.type === Ereignis.TRACK_GELADEN) {
      merkeTrack(ereignis.deck ?? '', ereignis.track ?? null);
    }
    if (ereignis.type === Ereignis.EINSTELLUNGEN
      || ereignis.type === Ereignis.MISCHUNG_GEAENDERT) {
      const generation = ereignis.geraeteprofil?.streamGeneration;
      if (Number.isSafeInteger(generation) && generation > 0 && generation >= kopf.streamGeneration) {
        if (kopf.streamGeneration > 0 && generation !== kopf.streamGeneration) {
          planWartenVerwerfen();
          automationTransportAbbruch(true);
          kopf.autoTransportAuftraege.clear();
          kopf.autoTransportQuittung = null;
          kopf.laeuft = false;
        }
        kopf.streamGeneration = generation;
      }
      zeigeMischung(ereignis.mischung ?? null);
    }
    if (ereignis.type === Ereignis.SCHNITT_BEREIT) {
      // Nur die eigene ausstehende Quittung darf wartende Gesten oder Play auslösen.
      if (kopf.planUnterwegs !== ereignis.id && kopf.wartetAuf !== ereignis.id) return;
      if (kopf.wartetAuf === ereignis.id) kopf.wartetAuf = null;
      kopf.geladen = true;
      merkeSchnittAnnahme(ereignis);
      kopf.eigeneAnnahme = schnittAnnahmeAus(ereignis);
      const handZeit = kopf.handZeitBasis?.id === ereignis.id
        && kopf.handZeitBasis.streamGeneration === kopf.annahme?.streamGeneration;
      if (handZeit) handZeitAnnahmeMerken(kopf.handZeitBasis, kopf.annahme);
      zeigeSchnittWarten('Neuer Stand bereit · wartet auf Live-Abspielkopf', handZeit);
      // Jetzt erst ist die Basis bestätigt. Die Engine hat den Auftrag eingesetzt,
      // bevor sie diese Antwort geschrieben hat (`ws.rs`, `s.auftrag = Some(auftrag)` im
      // selben Schloss).
      if (kopf.planUnterwegs === ereignis.id) {
        kopf.planUnterwegs = null;
        // Die Schleife, die auf diese Fläche gewartet hat: zuerst, wie im geladenen Fall — Schleife, Sprung, Play.
        if (kopf.schleifeOffen) {
          const s = kopf.schleifeOffen;
          kopf.schleifeOffen = null;
          schleifeSetzen(s.von, s.bis);
          // Der Satz, der sagt, was dort zu hören ist, überschreibt „Schleife Takt … bis …“
          if (s.satz) standZeile.hinweis = s.satz;
        }
        // Erst der Sprungwunsch, der auf diese Fläche gewartet hat, dann
        // der Auftrag: Der Sprung gilt der Fläche, die gerade gekommen ist.
        if (kopf.sprungOffen !== null) {
          const ziel = kopf.sprungOffen;
          kopf.sprungOffen = null;
          transport('springen', ziel);
        }
        if (kopf.offen) {
          kopf.offen = false;
          hinaus();
        }
      }
      const q = ereignis.quellen;
      // „Takte lang", nicht „Abspielkopf: 381.9 Takte".
      standZeile.grund(`Fläche vorbereitet: ${Number(ereignis.takte).toFixed(1)} Takte lang, `
        + `${q} Quelle${q === 1 ? '' : 'n'}, ${(ereignis.bytes / 1048576).toFixed(0)} MB`);
      if (kopf.playGewuenscht && kopf.planUnterwegs === null) {
        kopf.playGewuenscht = false;
        transport('play');
      }
    }
    if (ereignis.type === Ereignis.SCHNITT_FORTSCHRITT && ereignis.id === rendernAuftrag) {
      exportFortschritt(
        ereignis.anteil,
        ereignis.spur ?? null,
        // Die gezählten Frames — additiv, eine ältere Engine schickt sie nicht, und dann
        // zeigt die Zeile nur Prozent.
        ereignis.frames,
        ereignis.framesGesamt,
      );
    }
    // Die Antwort auf `seqZeitlinieAktivieren`/`seqZeitlinieStopp` der Piano-Roll. Sie
    // filtert selbst auf ihre eigene `id` — dieselbe Nachricht beantwortet auch, was
    // das Pult daneben schickt.
    if (ereignis.type === Ereignis.SEQ_ZEITLINIE) {
      pianoRollZeitlinie(ereignis);
    }
    if (ereignis.type === Ereignis.SCHNITT_FERTIG) {
      // Ein Stem fuer das Einfrieren ist hier zu Ende.
      if (automationFertig(ereignis)) return;
      // Eine fertige Datei gibt es nur für den passenden Auftrag. Wessen Nummer es nicht ist, der ändert nichts.
      if (ereignis.id !== rendernAuftrag) return;
      rendernAuftrag = null;
      setzeRendernKnopf(false);
      // Fertig nach einem Abbruchwunsch heisst „zu spät, die Datei liegt“: Nichts ist abgebrochen.
      const zuSpaet = exportAltesEnde(exportStand, 'fertig') === 'zu-spaet';
      exportErgebnis(ereignis);
      exportAnzeigen(true);
      // Die Spitze wird gesagt, nicht verschwiegen. Über 1,0 hat es
      // übersteuert; die Engine normalisiert bewusst nicht, weil das den
      // Pegel zwischen zwei Bounces derselben Fläche ändern würde.
      const laut = ereignis.spitze > 1
        ? ` — ÜBERSTEUERT (Spitze ${ereignis.spitze.toFixed(2)}), Master auf `
          + `${dbText(modell.masterDb - 20 * Math.log10(ereignis.spitze))} senken`
        : '';
      // Nur der Dateiname, der volle Pfad in den Tooltip.
      const name = String(ereignis.pfad).split(/[\\/]/).pop();
      standZeile.hinweis =
        `${zuSpaet ? 'Zu spät abgebrochen — der Export war schon fertig' : 'Fertig'}: ${name} · ${ereignis.dauerS.toFixed(1)} s${laut}`;
      el.stand.title = ereignis.pfad;
      letzterSchnitt = ereignis.pfad;
      // Ein neuer Schnitt ist noch nicht eingelesen. Ohne diese Zeile
      // hielte die Seite nach dem zweiten Rendern den Ordner für aktuell
      // und liesse die Analyse wieder fallen.
      ordnerEingelesen = false;
      if (el.danach) el.danach.hidden = false;
    }
    // Eine Absage auf einen Befehl der Piano-Roll ist hier zu Ende.
    if (ereignis.type === Ereignis.FEHLER && pianoRollFehler(ereignis)) return;
    // Auch die Absage des Einfrierens gehört dem Einfrieren.
    if (ereignis.type === Ereignis.FEHLER && automationFehler(ereignis)) return;
    if (ereignis.type === Ereignis.FEHLER) {
      if (kopf.wartetAuf !== null && ereignis.id === kopf.wartetAuf) {
        kopf.wartetAuf = null;
        // Ein Plan, den ein eigener Schreiber überholt hat, geht noch einmal hinaus — mit dem eigenen neuen Stand.
        // Entschieden wird am Zustand, nicht am Wortlaut der Absage.
        const s = kopf.planStand;
        const jetzt = projektStand();
        const ueberholt = Boolean(s) && s.id === ereignis.id && jetzt.name === s.name
          && (eigeneSchreiberOffen() || (Boolean(jetzt.revision) && jetzt.revision !== s.revision));
        if (ueberholt && ereignis.id === kopf.planUnterwegs) {
          // Derselbe Plan noch einmal — mit seinem Starttakt. Die Basis fällt wie bei jeder Absage (die Engine hat diesen
          // Plan nie bekommen).
          kopf.planUnterwegs = null;
          kopf.offen = false;
          basisVerwerfen();
          if (!spielenSchicken(s.abTakt)) kopf.playGewuenscht = false;
        } else {
          kopf.playGewuenscht = false;
          standZeile.hinweis = `Abspielen fehlgeschlagen: ${ereignis.message ?? ''}`;
        }
      } else if (ereignis.id === rendernAuftrag) {
        // Der Fehler des Exports — und nur der: Karte, Werkzeugband und Standzeile gehören dem Auftrag, dessen
        // Nummer er trägt. Die Karte bekommt ihn auch geschlossen: Wer sie wieder öffnet, findet sonst einen Export,
        // der nie endet.
        rendernAuftrag = null;
        setzeRendernKnopf(false);
        exportAltesEnde(exportStand, 'fehler');
        standZeile.hinweis = `Rendern fehlgeschlagen: ${ereignis.message ?? ''}`;
        exportFehler(ereignis.message ?? 'Rendern fehlgeschlagen');
        exportAnzeigen(true);
      } else if (wartetAufScan && wartetAufScan.id === ereignis.id) {
        // Die Bibliothek ändert nur ihren eigenen Zustand: Ihr Scan ist gescheitert, der Export läuft weiter.
        wartetAufScan = null;
        standZeile.hinweis = `Bibliothek: ${ereignis.message ?? 'Fehler'}`;
      } else {
        // Ein Bericht, der niemandem hier gehört, lässt Karte und Werkzeugband in Ruhe — und sagt es, statt zu schweigen.
        standZeile.hinweis = `Die Engine meldet einen Fehler: ${ereignis.message ?? ''}`;
      }
      // Ein Vollplan, der nicht angekommen ist, hinterlässt keine Basis.
      //
      // Bleibt es nach einem Fehler stehen, hält die Oberfläche eine Fläche für
      // installiert, die die Engine nie bekommen hat — und schickt dagegen
      // `schnittWerte`, die dort auf den alten Auftrag treffen.
      if (kopf.planUnterwegs !== null && ereignis.id === kopf.planUnterwegs) {
        kopf.planUnterwegs = null;
        basisVerwerfen();
        kopf.sprungOffen = null;
        kopf.schleifeOffen = null;
        // Was auf diesen Plan gewartet hat, geht jetzt als ganze Fläche hinaus — einmal.
        if (kopf.offen) {
          kopf.offen = false;
          hinaus();
        }
      }
    }
    if (ereignis.type === Ereignis.BIBLIOTHEK) {
      if (quellinfo.nimm(ereignis)) {
        // Die Antwort auf die Frage des Inspektors nach einer Quelle: Sie gehört nicht der Säule.
        zeigeInspektor();
      } else {
        // Was die Säule bekommt, weiss danach auch der Inspektor (Reanalyse, Handarbeit, neue Einträge).
        quellinfo.merke(ereignis.eintraege);
        setzeEintraege(ereignis.eintraege ?? []);
        // Die Antwort auf den eigenen Scan — nicht die auf eine Suche daneben.
        if (wartetAufScan && wartetAufScan.id === ereignis.id) {
          const { danach } = wartetAufScan;
          wartetAufScan = null;
          ordnerEingelesen = true;
          if (danach) danach();
        }
        zeigeInspektor();
      }
    }
  },
  beiZustand: (zustand) => {
    nachziehenVerbunden = zustand === Zustand.VERBUNDEN;
    if (!nachziehenVerbunden) nachziehPlan.verwerfen();
    if (!nachziehenVerbunden) planWartenVerwerfen();
    if (zustand === Zustand.VERBUNDEN) {
      el.bibStand.textContent = 'verbunden';
      frageBibliothek();
    } else if (zustand === Zustand.GETRENNT) {
      sampleTransfer?.getrennt();
      kopf.annahme = null;
      kopf.streamGeneration = 0;
      kopf.profilAngefragt = 0;
      kopf.steuerAuftraege.clear();
      kopf.autoTransportAuftraege.clear();
      kopf.autoTransportQuittung = null;
      automationTransportAbbruch(true);
      kopf.positionBestaetigt = false;
      kopf.letzterPcmStand = null;
      kopf.handZeitBasis = null;
      kopf.eigeneAnnahme = null;
      kopf.geladen = false;
      kopf.laeuft = false;
      kopf.playGewuenscht = false;
      el.kopfLinie.hidden = true;
      el.kopfMarke.hidden = true;
      zeigePlayKnopf(false);
      if (el.zeit) el.zeit.textContent = 'Engine nicht verbunden';
      dateivorschau.getrennt();
      if(masterAnfrage){const a=masterAnfrage;masterAnfrage=null;clearTimeout(a.timer);a.reject(Error('Verbindung beim Übernehmen des Masterstands getrennt.'));}
      el.bibStand.textContent = 'getrennt — die Engine läuft nicht';
      // Nach einem Abriss ist nichts mehr bestätigt: Der offene Plan bekommt keine
      // Antwort mehr, und die Basis darunter gilt nicht. Ohne diese Zeilen bliebe
      // `planUnterwegs` für immer gesetzt — und dann ginge nie wieder ein Auftrag
      // hinaus, weder Werte noch Fläche.
      kopf.planUnterwegs = null;
      kopf.offen = false;
      kopf.sprungOffen = null;
      kopf.schleifeOffen = null;
      basisVerwerfen();
      if (rendernAuftrag !== null) {
        rendernAuftrag = null;
        setzeRendernKnopf(false);
        exportFehler('Die Verbindung zur Engine riss ab — der Export ist nicht bestätigt');
        standZeile.hinweis = 'Der Export ist nicht bestätigt — die Verbindung zur Engine riss ab';
      }
      // Der Export läuft in der Engine weiter: Er gehört keinem Fenster dieser Verbindung mehr, und die neue Verbindung (neue Sitzung)
      // liest ihn aus `status.exporte[]` — dann als fremden, mit „Abbrechen“. Hier gilt nichts mehr als bekannt.
      exportVerbindungGerissen(exportStand);
      exportAnzeigen(true);
    }
  },
});
sendeAnEngine = (befehl) => verbindung.sende(befehl);
titelmarken = baueSchnittTitelmarken({
  sende: (befehl) => sendeAnEngine?.(befehl) === true,
  naechsteId: () => naechsteId++,
  modell: () => modell,
  flaeche: () => el.spuren,
  taktImClip: (c, s) => warpTaktBeiQuelle(c, s, modell, clipDehnung(c, modell)),
  quelleBei: (c, t) => warpQuelleBei(c, t, modell, clipDehnung(c, modell)),
  springe: (takt) => springe(takt),
  melde: (text) => { standZeile.hinweis = text; },
  zeit: (s) => {
    const ganz = Math.max(0, Math.floor(Number(s) || 0));
    return `${Math.floor(ganz / 60)}:${String(ganz % 60).padStart(2, '0')}`;
  },
});
// Eine Änderung über MCP an einem Titel, der auf keinem Deck liegt, sieht diese Seite spätestens, wenn sie den Fokus bekommt.
window.addEventListener('focus', () => titelmarken?.allesNeu());

/** Die feinste Stufe, damit `RASTER_FEIN` nicht ungenutzt importiert wird. */
export function feinstesRaster() {
  return RASTER_FEIN;
}

/**
 * Der Speicher ist geteilt: Wer im Hauptfenster etwas ablegt, soll es hier
 * sehen. `storage` feuert nur in anderen Fenstern derselben Herkunft —
 * genau der Fall, für den dieses Fenster gebaut ist.
 */
window.addEventListener('storage', (e) => {
  // Zwei Schlüssel, zwei Aussagen: `hades-schnitt` ist der Arbeitsstand eines anderen Fensters — er steht dort bei jeder
  // Änderung, auch wenn die Sicherung danach scheitert. `hades-schnitt-gesichert` ist der Stand, den ein Fenster selbst
  // gesichert oder aus der Datei geladen hat.
  if (e.key !== SCHLUESSEL && e.key !== GESICHERT_SCHLUESSEL) return;
  const gesichert = gesicherterStand();
  const neuerStand = e.key === SCHLUESSEL ? e.newValue : gesichert;
  // Die Auskunft gehört einem anderen Projekt (oder hier ist keines offen): nichts für dieses Fenster.
  if (e.key === GESICHERT_SCHLUESSEL && neuerStand === null) return;
  // Steht schon hier: nichts zu übernehmen und nichts zu sagen.
  if (neuerStand !== null && neuerStand === letzterStand) return;
  // Nur Inhalt aus demselben Projekt. Der Schluessel ist fuer alle Projekte derselbe; wer im
  // Nachbarfenster B bearbeitet, schickt seinen Inhalt auch an das Fenster, in dem A offen ist.
  const urteil = speicherUebernahme({
    // Die Auskunft „gesichert“ trägt ihren Projektnamen selbst (`gesicherterStand` hat ihn geprüft).
    fremdesProjekt: e.key === SCHLUESSEL && fremderInhalt(),
    // Ein laufender Zug ist eigene Arbeit, auch wenn das Modell noch nichts weiss: Seine Vorschau steht
    // in der Oberfläche, und der Vergleich mit dem letzten Stand sieht sie nicht.
    geste: gesteLaeuftJetzt(),
    ungesichert: projektUngesichert(),
    entwurf: letzterStand !== null && schreiben(modell) !== letzterStand,
    projektOffen: projektName() !== null,
    standGesichert: neuerStand !== null && neuerStand === gesichert,
  });
  if (!urteil.ok) {
    if (urteil.satz) standZeile.hinweis = urteil.satz;
    return;
  }
  const neu = lesen(neuerStand);
  schnittFensterSpeicher.uebernehmen(SCHLUESSEL, neuerStand);
  quellenwechselImModell(modell, neu);
  modell = neu;
  // Ein anderes Fenster hat geschrieben: Das ist der neue Ausgangspunkt,
  // kein Schritt, den man hier rückgängig machen könnte.
  letzterStand = neuerStand;
  zeigeTempo();
  zeichne();
  // Mit offenem Projekt wird es gesagt.
  if (projektName() !== null) standZeile.hinweis = 'Ein anderes Fenster hat dieses Projekt gesichert — sein Stand steht jetzt auch hier';
});

/** Setzt das Feld auf das, was im Modell steht — nie umgekehrt. */
function zeigeTempo() {
  if (el.tempo) el.tempo.value = String(modell.tempo);
}

// ── Der Auswahlrahmen
//
// Nur auf leerer Bahn. Wer auf einer Kachel drueckt, zieht sie.
const RAHMEN_SCHWELLE = 4;
let rahmen = null;

// Die Flaeche ist fokussierbar, aber nicht in der Tabulatorkette. `-1` und
// nicht `0`: Die Kacheln darin sind die Ziele der Tabulatorkette, ihr Behaelter
// ist keines.
if (el.spuren) el.spuren.tabIndex = -1;

function rahmenRechteck(e) {
  return {
    left: Math.min(rahmen.x0, e.clientX),
    top: Math.min(rahmen.y0, e.clientY),
    right: Math.max(rahmen.x0, e.clientX),
    bottom: Math.max(rahmen.y0, e.clientY),
  };
}

function rahmenZeichnen(r) {
  if (!rahmen.kasten) {
    rahmen.kasten = document.createElement('div');
    rahmen.kasten.className = 'schnitt-rahmen';
    rahmen.kasten.setAttribute('aria-hidden', 'true');
    el.spuren.append(rahmen.kasten);
    // Ab hier ist es ein Rahmen und kein Klick mehr: Der Zeiger sagt es
    // (Kreuz statt Greifhand), und `gesteLaeuft()` haengt daran.
    el.spuren.dataset.rahmen = 'true';
  }
  const b = el.spuren.getBoundingClientRect();
  rahmen.kasten.style.left = `${r.left - b.left}px`;
  rahmen.kasten.style.top = `${r.top - b.top}px`;
  rahmen.kasten.style.width = `${r.right - r.left}px`;
  rahmen.kasten.style.height = `${r.bottom - r.top}px`;
}

/**
 * Welche Kacheln der Kasten beruehrt.
 *
 * Beruehren genuegt, Einschliessen waere zu streng. Ein Clip, der ueber
 * den Rahmenrand hinausragt, ist genau der, den man meint, wenn man quer
 * ueber eine volle Spur zieht.
 */
function rahmenTrifft(r) {
  const ids = [];
  for (const kachel of el.spuren.querySelectorAll('.schnitt-clip')) {
    const k = kachel.getBoundingClientRect();
    if (k.right < r.left || k.left > r.right || k.bottom < r.top || k.top > r.bottom) continue;
    if (kachel.dataset.clip) ids.push(kachel.dataset.clip);
  }
  return ids;
}

/** Uebernimmt, was der Kasten gerade beruehrt - live, waehrend des Zuges. */
function rahmenAnwenden(r) {
  setzeAuswahl(auswahlMarquee(rahmen.basis, rahmenTrifft(r), { strg: rahmen.strg }));
  zeigeAuswahl();
  meldeAuswahl();
}

/** Raeumt Kasten und Zeigerfang weg - der gemeinsame Teil aller drei Ausgaenge. */
function rahmenAbraeumen() {
  const zeiger = rahmen.zeiger;
  const kasten = rahmen.kasten;
  // Erst `rahmen = null`, dann loslassen. `releasePointerCapture` loest
  // `lostpointercapture` aus, und der Abbruchpfad haengt dort.
  rahmen = null;
  delete el.spuren.dataset.rahmen;
  el.spuren.releasePointerCapture?.(zeiger);
  kasten?.remove();
  return kasten !== null;
}

el.spuren?.addEventListener('pointerdown', (e) => {
  if (e.button !== 0) return;
  if (!(e.target instanceof Element)) return;
  if (e.target.closest('.schnitt-clip, .schnitt-gruppe, .schnitt-spur-kopf, .schnitt-spurzahl, .schnitt-musterspur')) return;
  rahmen = {
    x0: e.clientX,
    y0: e.clientY,
    kasten: null,
    zeiger: e.pointerId,
    strg: e.ctrlKey || e.metaKey,
    // Der Stand vor dem Aufziehen - der Bezugspunkt fuer Strg (ergaenzen)
    // und fuer den Abbruch.
    basis: auswahlStand(),
  };
  el.spuren.setPointerCapture(e.pointerId);
});

el.spuren?.addEventListener('pointermove', (e) => {
  if (!rahmen || !(e.buttons & 1)) return;
  const r = rahmenRechteck(e);
  if (!rahmen.kasten
    && (r.right - r.left) < RAHMEN_SCHWELLE && (r.bottom - r.top) < RAHMEN_SCHWELLE) return;
  rahmenZeichnen(r);
  rahmenAnwenden(r);
});

function rahmenBeenden(e) {
  if (!rahmen) return;
  const r = rahmenRechteck(e);
  // Erst lesen, dann abraeumen. `rahmenAbraeumen` wirft den Zustand weg;
  // wer danach noch `rahmen.basis` liest, liest `null`.
  const basis = rahmen.basis;
  const strg = rahmen.strg;
  const gezogen = rahmenAbraeumen();
  if (!gezogen) return;
  // Der letzte Stand geht immer mit: Zwischen dem letzten `pointermove` und
  // dem `pointerup` kann der Zeiger noch ein Stueck gewandert sein.
  setzeAuswahl(auswahlMarquee(basis, rahmenTrifft(r), { strg }));
  zeigeAuswahl();
  standZeile.hinweis = gewaehlt.size
    ? auswahlZaehlText(auswahlStand(), modell.clips)
    : 'Nichts im Rahmen';
  flaecheFokussieren();
}

function rahmenAbbrechen() {
  if (!rahmen) return false;
  const basis = rahmen.basis;
  const gezogen = rahmenAbraeumen();
  setzeAuswahl(basis);
  zeigeAuswahl();
  if (gezogen) standZeile.hinweis = 'Rahmen abgebrochen';
  return gezogen;
}

el.spuren?.addEventListener('pointerup', rahmenBeenden);
el.spuren?.addEventListener('pointercancel', rahmenAbbrechen);
el.spuren?.addEventListener('lostpointercapture', rahmenAbbrechen);

// Kein Kontextmenue mitten in einer Geste. Wer mit gedrueckter Maustaste zieht und dabei die rechte Taste
// antippt, bekaeme sonst Chromes Menue ueber den halb aufgezogenen Rahmen.
const kontextmenue = baueKontextmenue({ beiSchluss: () => setTimeout(fokusZurueck, 0) });
el.spuren?.addEventListener('contextmenu', (e) => {
  if (gesteLaeuftJetzt()) { e.preventDefault(); return; }
  // Im Zeitbereich gelten seine Befehle — auch über einem Clip: Der Bereich ist dann die Auswahl, und ein
  // Rechtsklick in das Gewählte fragt, was man damit tun kann.
  if (zeitbereich.bereich && !(e.target instanceof Element && e.target.closest('.schnitt-spur-kopf, .schnitt-spurzahl'))) {
    const ziel = zielUnter(e.clientX, e.clientY);
    if (ziel && ziel.takt >= zeitbereich.bereich.von && ziel.takt <= zeitbereich.bereich.bis) {
      e.preventDefault();
      zeitbereichMenue(e.clientX, e.clientY);
      return;
    }
  }
  // Im Spurkopf das Menü der Spur — mit der rechten Taste und mit der Menütaste. Ein Textfeld behält das Menü des
  // Browsers (Ausschneiden, Einfügen): Dort gilt der Rechtsklick dem Text.
  const kopfHier = e.target instanceof Element ? e.target.closest('.schnitt-spur-kopf') : null;
  if (kopfHier) {
    if (e.target instanceof HTMLInputElement && e.target.type === 'text') return;
    spurkopfMenue(e, kopfHier);
    return;
  }
  const kachel = e.target instanceof Element ? e.target.closest('.schnitt-clip') : null;
  if (!kachel?.dataset.clip || kachel.dataset.eingefroren === 'true') return;
  e.preventDefault();
  const id = kachel.dataset.clip;
  // Eine titelgebundene Marke unter dem Zeiger: ihr Menü, wie am Deck — umbenennen, löschen mit Zurück, die
  // Einfügestelle hierhin. Die Auswahl der Clips bleibt, wie sie ist.
  const clipHier = modell.clips.find((c) => c.id === id) ?? null;
  const strich = titelmarken?.markeBei(kachel, e.clientX) ?? null;
  if (clipHier && strich) {
    const vorher = document.activeElement instanceof HTMLElement ? document.activeElement : kachel;
    titelmarken.menue(clipHier, Number(strich.dataset.takt), e.clientX, e.clientY, Number(strich.dataset.marke), vorher);
    return;
  }
  // Der Rechtsklick wählt, was er trifft — es sei denn, es gehört schon zur Auswahl: Dann gelten Doppeln, Kopieren
  // und Löschen allen Gewählten, wie ihre Tasten.
  if (!istGewaehlt(id)) {
    waehleNur(id);
    zeigeAuswahl();
    meldeAuswahl();
  }
  // „Hier teilen“ meint die Stelle unter dem Zeiger, gerastet wie bei der Klinge (Alt: frei), und nur diesen Clip.
  // Geplant wird beim Klick auf den Eintrag neu.
  const ziel = zielUnter(e.clientX, e.clientY);
  const stelle = ziel ? klingeStelle(ziel, e) : null;
  const planHier = () => teilenPlan(modell, stelle, 'auswahl', { auswahl: [id], idBasis: `c${Date.now().toString(36)}r` });
  const klage = stelle === null ? 'hier liegt keine Stelle in der Zeit' : planHier().klage;
  const n = zielIds().length;
  const mehrere = (einer, viele) => (n > 1 ? `${n} Clips ${viele}` : einer);
  kontextmenue.zeige(e.clientX, e.clientY, [
    {
      wort: stelle === null ? 'Hier teilen' : `Hier teilen · ${stelleKurz(stelle, SCHLAEGE_JE_TAKT)}`,
      symbol: 'klinge',
      taste: 'Klinge 2',
      grund: klage ? `Teilen geht nicht: ${klage}` : '',
      tut: () => { const plan = planHier(); schnittAusfuehren(plan, `bei ${markeText(plan.stelle)}`, true); },
    },
    { wort: mehrere('Doppeln', 'doppeln'), taste: 'Strg + D', tut: dupliziereGewaehlten },
    { wort: mehrere('Kopieren', 'kopieren'), symbol: 'kopie', taste: 'Strg + C', tut: kopiereGewaehlte },
    { wort: 'Stimme formen …', symbol: 'stimme', trenner: true, grund: clipHier?.pfad ? '' : 'Der Clip hat keine Tondatei', tut: () => { oeffneStimme(); } },
    { wort: mehrere('Löschen', 'löschen'), symbol: 'weg', taste: 'Entf', trenner: true, tut: loescheGewaehlten },
    // Eine titelgebundene Marke setzen: an der Stelle der Quelle unter dem Zeiger, ungerastet — sie gehört dem Titel
    // und erscheint an jedem Clip dieses Titels und auf jedem Deck, auf dem er liegt.
    {
      wort: 'Titelmarke hier setzen …',
      trenner: true,
      grund: !clipHier?.pfad ? 'Der Clip hat keinen Titel aus einer Datei'
        : (ziel ? '' : 'Hier liegt keine Stelle in der Zeit'),
      tut: () => {
        if (clipHier && ziel) titelmarken?.menue(clipHier, ziel.takt, e.clientX, e.clientY, null, kachel);
      },
    },
  ], n > 1 ? `${n} gewählte Clips` : `Clip ${kachel.getAttribute('aria-label') ?? ''}`.trim());
});

/**
 * Das Menü einer Spur: Rechtsklick auf den Spurkopf oder die Menütaste auf einem seiner Griffe.
 *
 * Die Entität ist die Schnittspur — nicht das Deck im Pult, nicht der Titel der Bibliothek. Jeder Eintrag tut, was ein Griff im
 * Kopf oder im Inspektor schon tut, und nichts darüber hinaus: derselbe Weg, dieselbe Modellfunktion, ein Schritt im Verlauf.
 */
function spurkopfMenue(e, kopf) {
  const i = Number(kopf.closest('.schnitt-spur')?.dataset.spur);
  const spur = modell.spuren[i];
  if (!Number.isInteger(i) || !spur) return;
  e.preventDefault();
  const vorher = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  waehleSpur(i);
  // Mit der Menütaste hat das Ereignis keine Zeigerstelle (0, 0): Das Menü geht dann an den Kopf, der den Fokus hat.
  const r = kopf.getBoundingClientRect();
  const x = e.clientX || e.clientY ? e.clientX : r.left + 24;
  const y = e.clientX || e.clientY ? e.clientY : r.top + Math.min(r.height, 36);

  const anzahl = modell.spuren.length;
  const clips = modell.clips.filter((c) => c.spur === i).length;
  const letzte = i === anzahl - 1;
  const eis = spurEingefroren(modell, i);
  const nr = i + 1;
  const wieviele = `${clips} Clip${clips === 1 ? '' : 's'}`;
  let loeschenGrund = '';
  if (anzahl <= 1) loeschenGrund = 'Die letzte Spur bleibt — eine Fläche ohne Spur hat keinen Ort für einen Clip';
  else if (!letzte) {
    loeschenGrund = `Nur die unterste Spur lässt sich löschen — die Spuren dahinter rückten sonst nach. Erst nach unten schieben${clips ? ` (Spur ${nr} trägt ${wieviele})` : ''}`;
  } else if (eis) loeschenGrund = 'Die Spur ist eingefroren — erst auftauen';

  const loeschen = () => {
    const ohneClips = modell.clips.filter((c) => c.spur === i).reduce((m, c) => clipWeg(m, c.id) ?? m, modell);
    const neu = spurWeg(ohneClips);
    if (!neu) { standZeile.hinweis = `Spur ${nr} lässt sich nicht löschen`; return; }
    aendere(neu);
    standZeile.hinweis = clips
      ? `Spur ${nr} samt ${wieviele} gelöscht — Strg+Z bringt sie zurück`
      : `Spur ${nr} gelöscht — Strg+Z bringt sie zurück`;
  };
  const verschieben = (nach) => { void verschiebeSpur(i, nach); };
  const nameFeld = kopf.querySelector('[data-rolle="name"]');

  kontextmenue.zeige(x, y, [
    {
      wort: 'Kanalzug zeigen',
      tut: () => {
        waehleSpur(i);
        oeffneInspektor();
        if (gewaehlt.size) standZeile.hinweis = `Spur ${nr} gewählt — der Inspektor zeigt den gewählten Clip, Esc zeigt die Spur`;
      },
    },
    {
      wort: 'Umbenennen',
      grund: nameFeld instanceof HTMLInputElement ? '' : 'Das Namensfeld der Spur ist nicht da',
      tut: () => { if (nameFeld instanceof HTMLInputElement) { nameFeld.focus({ preventScroll: true }); nameFeld.select(); } },
    },
    {
      wort: `Farbe weiterschalten · ${(spur.farbe % SPUR_FARBEN) + 1} → ${((spur.farbe + 1) % SPUR_FARBEN) + 1} von ${SPUR_FARBEN}`,
      tut: () => aendere(spurSetzen(modell, i, { farbe: (spur.farbe + 1) % SPUR_FARBEN })),
    },
    {
      wort: spur.stumm ? 'Stumm aufheben' : 'Stumm schalten', trenner: true,
      tut: () => aendere(spurStumm(modell, i), true),
    },
    {
      wort: spur.solo ? 'Solo aufheben' : 'Solo',
      tut: () => aendere(spurSolo(modell, i, false), true),
    },
    {
      wort: 'Nach oben schieben', trenner: true,
      grund: i === 0 ? 'Spur 1 steht schon ganz oben' : '',
      tut: () => verschieben(i - 1),
    },
    {
      wort: 'Nach unten schieben',
      grund: letzte ? `Spur ${nr} steht schon ganz unten` : '',
      tut: () => verschieben(i + 1),
    },
    {
      wort: clips ? `Spur ${nr} samt ${wieviele} löschen` : `Spur ${nr} löschen`,
      symbol: 'weg', trenner: true, grund: loeschenGrund, tut: loeschen,
    },
  ], `Spur ${nr} „${spur.name}“`, () => {
    // Einen Zug später: Ein Eintrag, der den Fokus mit Absicht gesetzt hat (Umbenennen), behält ihn.
    setTimeout(() => {
      const a = document.activeElement;
      const verloren = !a || a === document.body || a === kontextmenue.element || kontextmenue.element.contains(a);
      if (!verloren) return;
      const zurueck = vorher && vorher.isConnected ? vorher : null;
      if (zurueck) zurueck.focus({ preventScroll: true });
      else fokussiereSpurzug(Math.min(i, modell.spuren.length - 1));
    }, 0);
  });
}

// Kein Bild-Ziehen des Browsers. Die Welle im Clip ist ein SVG, der
// Kopf traegt Text: Beides bietet Chrome von sich aus als Ziehgut an, und
// ein begonnener `dragstart` bricht die eigene Geste ab, ohne dass ein
// `pointerup` kommt.
el.spuren?.addEventListener('dragstart', (e) => e.preventDefault());

// ── Die Werkzeuge
//
// Die Klinge und die Lupe fangen den Druck in der Bahn ab, bevor ihn die Kachel (Zug), die Flaeche (Auswahl,
// Marke) oder der Auswahlrahmen bekommen - ein Hoerer in der Fangphase an `el.spuren`, eine Stelle statt einer
// Abfrage in jedem der drei. Das Schieben geht den Weg des Zeigers und macht aus dem Zug einen Slip (im
// Clip-Zug, `bewege`).

el.klinge = document.createElement('div');
el.klinge.className = 'schnitt-klinge-linie';
el.klinge.setAttribute('aria-hidden', 'true');
el.klinge.hidden = true;
el.klingeEtikett = document.createElement('b');
el.klinge.append(el.klingeEtikett);
/** Das letzte Zeigerereignis ueber der Bahn - damit Alt und Umschalt die Vorschau ohne Mausbewegung aendern. */
let klingeZeiger = null;

/** Stellt das Werkzeug: Zustand, Cursor der Flaeche, Knoepfe, und ein Satz, der sagt, was ein Klick jetzt tut. */
function setzeWerkzeug(id) {
  const w = werkzeugVon(id);
  if (!w) return;
  werkzeug = w.id;
  if (el.flaeche) el.flaeche.dataset.werkzeug = w.id;
  zeigeWerkzeug(w.id);
  if (w.id !== 'klinge') versteckeKlinge();
  standZeile.hinweis = w.satz;
}

/** Wo die Klinge schneidet: am Raster (und an den Modellmagneten), mit Alt frei. */
function klingeStelle(ziel, e) {
  if (e.altKey) return Math.max(0, raste(ziel.takt, 0));
  return Math.max(0, rasteAuf(ziel.takt, magnete, schnappstellen(modell, magnete)));
}

/**
 * Der Schnitt der Klinge als Plan - dieselbe Zielfunktion wie `S` und `T` (`teilenPlan`), nur mit dem Ziel unter
 * dem Zeiger statt der Auswahl: der Clip, auf dem der Zeiger steht; auf leerer Bahn die Spur; mit Umschalt alle
 * Spuren. Vorschau und Klick rufen beide diese Funktion - die Linie zeigt also genau das, was der Klick tut.
 */
function klingePlan(ziel, e, idBasis = 'plan') {
  const stelle = klingeStelle(ziel, e);
  if (e.shiftKey) return teilenPlan(modell, stelle, 'alle', { idBasis });
  // Das DOM gefragt und nicht `e.target`.
  const id = document.elementFromPoint(e.clientX, e.clientY)?.closest?.('.schnitt-clip')?.dataset.clip;
  if (id) return teilenPlan(modell, stelle, 'auswahl', { auswahl: [id], idBasis });
  return teilenPlan(modell, stelle, 'spur', { spur: ziel.spur, idBasis });
}

function versteckeKlinge() {
  klingeZeiger = null;
  if (el.klinge) el.klinge.hidden = true;
}

/**
 * Die Vorschaulinie der Klinge: dort, wo der Klick schneiden wuerde, mit der Stelle als Etikett. In der Bahn der
 * Spur unter dem Zeiger, mit Umschalt ueber alle Spuren (dann haengt sie wie die Kopflinie an `el.spuren`).
 * `data-geht` sagt, ob der Schnitt gelingt - eine Rasterstelle neben dem Clip sieht man, bevor man klickt.
 */
function zeigeKlinge(e) {
  const ziel = zielUnter(e.clientX, e.clientY);
  if (!ziel) { versteckeKlinge(); return; }
  klingeZeiger = { clientX: e.clientX, clientY: e.clientY, altKey: e.altKey === true, shiftKey: e.shiftKey === true };
  const plan = klingePlan(ziel, e);
  const alle = e.shiftKey === true;
  const traeger = alle ? el.spuren : ziel.zeile.querySelector('.schnitt-spur-bahn');
  if (!traeger) return;
  if (el.klinge.parentElement !== traeger) traeger.append(el.klinge);
  el.klinge.style.left = alle
    ? `calc(var(--kopf-breite) + ${plan.stelle} * var(--takt))`
    : `calc(${plan.stelle} * var(--takt))`;
  el.klinge.dataset.geht = String(!plan.klage);
  el.klinge.dataset.alle = String(alle);
  el.klingeEtikett.textContent = stelleKurz(plan.stelle, SCHLAEGE_JE_TAKT);
  el.klinge.hidden = false;
}

/** Der Klick der Klinge: schneiden, und die Linie gleich fuer den naechsten Schnitt stehen lassen. */
function klingeSchneidet(ziel, e) {
  const plan = klingePlan(ziel, e, `c${Date.now().toString(36)}k`);
  schnittAusfuehren(plan, `bei ${markeText(plan.stelle)}`, true);
  zeigeKlinge(e);
}

el.spuren?.addEventListener('pointerdown', (e) => {
  if (werkzeug !== 'klinge' && werkzeug !== 'lupe' && werkzeug !== 'stumm') return;
  if (e.button !== 0) return;
  // Der Spurkopf bleibt, was er ist: Kanalzug, Namen, Knoepfe - `zielUnter` kennt nur die Bahn.
  const ziel = zielUnter(e.clientX, e.clientY);
  if (!ziel || !(e.target instanceof Element) || !e.target.closest('.schnitt-spur-bahn')) return;
  e.preventDefault();
  e.stopImmediatePropagation();
  loescheTextmarkierung();
  if (werkzeug === 'stumm') {
    const id = e.target.closest('.schnitt-clip')?.dataset.clip;
    const clip = modell.clips.find(c => c.id === id);
    if (clip) {
      const neu = clipEigenschaften(modell, id, { stumm: !clip.stumm });
      if (neu) { aendere(neu); standZeile.hinweis = clip.stumm ? 'Clip wieder hörbar' : 'Clip stumm'; }
    }
  }
  else if (werkzeug === 'klinge') klingeSchneidet(ziel, e);
  else zoome(e.altKey ? 1 / 1.5 : 1.5, e.clientX);
  setTimeout(flaecheFokussieren, 0);
}, true);

el.spuren?.addEventListener('pointermove', (e) => {
  if (werkzeug === 'klinge') zeigeKlinge(e);
});
el.spuren?.addEventListener('pointerleave', versteckeKlinge);
// Alt und Umschalt aendern, wo und was geschnitten wird - die Linie zeigt es, ohne dass die Maus sich ruehrt.
for (const art of ['keydown', 'keyup']) {
  window.addEventListener(art, (e) => {
    if (werkzeug !== 'klinge' || !klingeZeiger || (e.key !== 'Alt' && e.key !== 'Shift')) return;
    zeigeKlinge({ clientX: klingeZeiger.clientX, clientY: klingeZeiger.clientY, altKey: e.altKey, shiftKey: e.shiftKey });
  });
}

// Der Satz eines Werkzeugs steht beim Überfahren in der Fußzeile.
document.getElementById('schnitt-band')?.prepend(baueWerkzeugwahl(setzeWerkzeug, (text) => standZeile.fluechtig(text)));
if (el.flaeche) el.flaeche.dataset.werkzeug = werkzeug;

// ── Die Rastenleiste
//
// Woran gerastet wird, legt man beim Schneiden alle paar Sekunden um - das ist ein Griff und keine Einstellung, die man einmal macht. Und
// damit gibt es die Rasterstufe nur an einer Stelle.
const rastenFach = document.getElementById('schnitt-zeitachse-rasten');
if (rastenFach) {
  rastenFach.append(baueRastenleiste(
    magnete,
    (schluessel) => stelleRaster(schalteMagnet(magnete, schluessel)),
    (stufe) => stelleRaster(setzeRasterStufe(magnete, stufe)),
    (text) => standZeile.fluechtig(text),
  ));
}
zeigeRaster(taktBreite());

// ── Das Werkzeugband
//
// Drei Haken, und keiner davon ist Logik. `zustand` ist ein Schnappschuss
// dessen, was auf der Flaeche liegt; `rufe` ist die Tabelle, aus der jeder Knopf
// genau die Funktion nimmt, die auch seine Taste nimmt; `melde` ist die
// Standzeile.
ruesteBib({
  sende: (bauen) => {
    if (!sendeAnEngine) return;
    sendeAnEngine(bauen(naechsteId++));
  },
  aufSpurZiehen: machZiehbar,
  standZeile,
  // Ein Symbol und ein Satz: Das Bild steht vor dem Text, `replaceChildren` nimmt beides in einem Zug.
  leerhinweis: (text) => { if (el.leer) el.leer.replaceChildren(symbol('hand', 18), text); },
  // Ein Klick auf eine Zeile wählt sie für „Quelle zuordnen“; ohne Clip mit fehlender Quelle tut er nichts.
  zeileGewaehlt: (eintrag) => quelleGewaehlt(eintrag),
});

// Eine fehlende Quelle zuordnen. Fünf Haken und keine Logik: Der Block fragt, was gewählt ist und was fehlt, und gibt am
// Ende einen neuen Modellstand zurück — `aendere` macht daraus einen Schritt im Verlauf („Quelle ersetzt“, Strg+Z).
ruesteQuelle({
  herkunftStand: () => ({ ...projektStand(), absicht: beginneTat(projektName())?.absicht ?? null,
    ungesichert: projektUngesichert(), konflikt: projektKonflikt() }),
  token,
  quellenwechsel: beiQuellenwechsel,
  regenerieren: (clip, bindung) => abschnittTat({ tat: 'tonhoeheRegenerieren', clip }, 'Tonhöhe neu erzeugen', { behalteAuswahl: true }, bindung),
  umkehrAdresse: (name, revision) => abschnittAdresse(name, revision, 'bearbeitung'),
  mitKanonischenClips,
  umkehrTat: (rumpf, bindung) => abschnittTat(rumpf, 'Umkehren', { behalteAuswahl: true, meldeErfolg: false, waehleErgebnis: true }, bindung),
  modell: () => modell,
  gewaehlteClips: () => modell.clips.filter((c) => gewaehlt.has(c.id)),
  fehlt: quelleFehlt,
  projektName,
  // Rohes Ersatzmaterial, Dateianfang bis fünf Sekunden; derselbe budgetierte Vorhörweg und Nummernzähler.
  vorhoeren: q => dateivorschau.starten(id => schnittVorhoeren(id, 'Ersatzquelle', 120, [{
    pfad: q.pfad, startTakt: 0, laengeTakte: Math.min(q.dauerS, 5) / 2, quelleStartS: 0,
    gain: 1, spur: 0, tonhoeheHalbtoene: 0, tonhoeheModus: 'geschwindigkeit',
  }]), 'Ersatzquelle'),
  vorhoerStopp: () => dateivorschau.stoppen(),
  vorhoerBild: () => dateivorschau.bild(),
  ersetze: (neu, satz) => {
    aendere(neu);
    standZeile.hinweis = satz;
  },
  melde: (satz) => { standZeile.hinweis = satz; },
});

/**
 * Setzt alle Spuren auf dieselbe Höhe.
 *
 * Das Modell, nicht eine Ansicht. Die Höhe steht je Spur im Modell und hängt am Griff im Spurkopf.
 */
function setzeAlleSpurhoehen(px, knopf = false) {
  const wort = SPUR_HOEHEN.find((h) => h.px === px)?.wort ?? `${px} px`;
  const steht = !fuellt() && alleAuf(px);
  if (steht && !knopf) {
    standZeile.hinweis = `Alle Spuren stehen schon auf ${wort}`;
    return;
  }
  const ziel = steht ? SPUR_HOEHE_NEU : px;
  merkeKompakt(!steht && px === SPUR_HOEHE_NEU);
  if (alleAuf(ziel)) {
    // „kompakt“ und die Vorgabe sind im Modell dieselbe Zahl: Es ändert sich nur das Bild.
    zeichneSpuren();
  } else {
    let neu = modell;
    for (let i = 0; i < neu.spuren.length; i += 1) neu = spurSetzen(neu, i, { hoehe: ziel });
    aendere(neu);
  }
  zeigeAuswahl();
  standZeile.hinweis = steht
    ? `Die Spuren füllen wieder die Fläche (${sichtHoehe(0)} px)`
    : `Alle ${modell.spuren.length} Spuren ${wort} (${px} px)`;
}

/**
 * Klappt die Bibliothekssäule ein — und die Fläche nimmt den Platz.
 *
 * Zugeklappt verschenkt sie keinen Platz. Die Säule ist 212 px breit und steht
 * auch dann da, wenn man eine Stunde lang keinen Titel sucht.
 */
const SAEULE_SCHLUESSEL = 'hades-schnitt-saeule';

function saeuleZeigen(zu, merken = true) {
  const seite = document.querySelector('.schnitt-seite') || document.body;
  seite.dataset.saeule = zu ? 'zu' : 'auf';
  if (el.saeuleKnopf) {
    el.saeuleKnopf.textContent = zu ? '›' : '‹';
    el.saeuleKnopf.setAttribute('aria-expanded', String(!zu));
    el.saeuleKnopf.setAttribute('aria-label', zu
      ? 'Bibliothekssäule aufklappen'
      : 'Bibliothekssäule einklappen — die Fläche bekommt 212 px dazu');
  }
  // Die Übersicht und die Kacheln rechnen mit der Fensterbreite; nach
  // dem Klappen ist sie eine andere.
  zeichne();
  if (!merken) return;
  schnittEinstellungsSitzung.setItem(SAEULE_SCHLUESSEL, zu ? 'zu' : 'auf');
}

el.saeuleKnopf = document.getElementById('schnitt-saeule-knopf');
el.saeuleKnopf?.addEventListener('click', () => {
  const seite = document.querySelector('.schnitt-seite') || document.body;
  saeuleZeigen(seite.dataset.saeule !== 'zu');
});
try {
  saeuleZeigen(schnittEinstellungsSitzung.getItem(SAEULE_SCHLUESSEL) === 'zu', false);
} catch {
  saeuleZeigen(false, false);
}

ruesteBand({
  // Der Tastenhinweis eines Knopfes, solange der Zeiger darauf steht.
  tastenhinweis: (text) => standZeile.fluechtig(text),
  zustand: () => {
    const anker = modell.clips.find((k) => k.id === ersterGewaehlter()) || null;
    const ids = zielIds();
    // `verbindenKlage` fragt das Modell, nicht die Oberflaeche: Dort steht,
    // was im Weg ist - eine Luecke, eine fremde Datei, ein anderer Pegel.
    const vklage = ids.length >= 2 ? verbindenKlage(modell, ids) : null;
    const px = taktBreite();
    // Die Plaene des Teilens werden erst gerechnet, wenn ein Knopf sie fragt, und
    // dann einmal je Schnappschuss: Das Band fragt `grund` und `vorschau` desselben
    // Knopfes, und beide lesen denselben Plan wie der Schnitt selbst. Ein Plan an
    // einer Stelle ohne Fläche im Abspielkopf wäre eine Rechnung für nichts.
    let planMarke;
    let planKopf;
    const planInfo = (plan) => ({
      anzahl: plan.ziele.length, klage: plan.klage, text: teilVorschau(plan),
    });
    return {
      auswahl: ids.length,
      // Steht ein Zeitbereich, meinen Löschen, Nachrücken und Kopieren ihn — die Knöpfe sind dann offen.
      zeitbereich: zeitbereich.bereich !== null,
      clips: modell.clips.length,
      marken: (modell.marken ?? []).length,
      marke,
      teilWirkung,
      get markePlan() {
        if (planMarke === undefined) planMarke = marke === null ? null : planInfo(planAnMarke());
        return planMarke;
      },
      get kopfPlan() {
        if (planKopf === undefined) planKopf = marke === null ? null : planInfo(planAmKopf());
        return planKopf;
      },
      stelle: befehlsStelle('tippen') !== null,
      kopfGeladen: kopf.geladen,
      // Es gibt einen Schnitt, den `H` / „Schnitt hören" spielen kann.
      letzterSchnitt: letzterTeilschnitt !== null,
      ablage: ablage ? ablage.clips.length : 0,
      // Ein Schritt, gleich wo er liegt: Der Knopf ist offen, wenn Fläche oder Engine etwas zurücknehmen können, und er
      // nennt den Schritt und seinen Stand („gesichert“ / „ausstehend“). Gerechnet wird erst, wenn jemand fragt.
      get verlauf() { return naechsterSchritt() !== null; },
      get verlaufName() { return naechsterSchritt()?.name ?? ''; },
      get verlaufStand() { return naechsterSchritt()?.stand ?? ''; },
      get zukunft() { return naechstesWiederholen() !== null; },
      get zukunftName() { return naechstesWiederholen()?.name ?? ''; },
      // Der Satz zur Vorschau des Ripples — gerechnet erst, wenn ein Knopf ihn fragt.
      rippleText: (alle) => rippleText(alle),
      schleifeAn: !!loop.ziel,
      // Ein halbes Pixel Spiel: `setzeTaktBreite` klemmt auf die Grenze,
      // und ein exakter Vergleich zweier Gleitkommazahlen sagte dann
      // „geht noch", waehrend sich nichts mehr bewegte.
      zoomRein: px < zoomMax() - 0.5,
      zoomRaus: px > zoomMin() + 0.5,
      // Wie breit der schmalste gewählte Clip gezeichnet ist, wenn er zu schmal zum Anfassen ist — sonst 0.
      kurzBreitePx: kurzGewaehltBreitePx(),
      verbindenKlage: ids.length < 2
        ? `Zum Verbinden zwei Clips wählen — ${dazuwaehlenSatz()}`
        : (vklage ? `Verbinden geht nicht: ${vklage}` : null),
      warpKlage: !anker
        ? 'Nichts gewählt — erst einen Clip anklicken'
        : (clipGitter(anker)
          ? null
          : `${clipAnzeigeName(anker)}: ohne Beatgrid lässt sich nichts angleichen`),
    };
  },

  rufe: {
    hoeheKompakt: () => setzeAlleSpurhoehen(SPUR_HOEHEN[0].px, true),
    hoeheNormal: () => setzeAlleSpurhoehen(SPUR_HOEHEN[1].px, true),
    hoeheGross: () => setzeAlleSpurhoehen(SPUR_HOEHEN[2].px, true),
    anfang: () => springe(0),
    schleife: schalteSchleife,
    teilenKopf: teileAmKopf,
    teilenMarke: teileGewaehlten,
    // Dieselbe Funktion wie hinter der Taste H.
    schnittHoeren: hoereSchnitt,
    // Der Wirkbereich des Teilens — drei Knoepfe, einer gedrueckt.
    teilWirkungAuswahl: () => setzeTeilWirkung('auswahl'),
    teilWirkungSpur: () => setzeTeilWirkung('spur'),
    teilWirkungAlle: () => setzeTeilWirkung('alle'),
    // Dieselbe Weiche wie hinter Entf, Umschalt+Entf und Strg+C: der Zeitbereich, wenn einer steht.
    loeschen: () => (zeitbereich.bereich ? zeitbereichLoeschen(false) : loescheGewaehlten()),
    loeschenNach: () => (zeitbereich.bereich ? zeitbereichLoeschen(true) : loescheMitNachruecken(false)),
    loeschenAlle: () => (zeitbereich.bereich ? zeitbereichLoeschen(true) : loescheMitNachruecken(true)),
    kopieren: kopiereAuswahlOderBereich,
    einfuegen: fuegeEin,
    verdoppeln: dupliziereGewaehlten,
    verbinden: verbindeGewaehlte,
    markeSetzen: markeAmKopf,
    markeWeg: markeAmKopfWeg,
    regionAuswahl: regionAusAuswahl,
    regionMarken: regionAusMarken,
    zoomRaus: () => zoomeMitte(1 / ZOOM_SCHRITT),
    zoomRein: () => zoomeMitte(ZOOM_SCHRITT),
    zoomAuswahl: zoomeAufAuswahl,
    zoomMarke: zoomeAufMarke,
    // Wort fuer Wort dasselbe wie hinter der Taste W.
    warp: () => {
      const id = ersterGewaehlter();
      if (id) schalteWarp(id);
    },
    // Dieselbe Aktion wie hinter Strg+Z und Strg+Y.
    rueckgaengig: () => { void rueckgaengigEins(); },
    wiederholen: () => { void wiederholenEins(); },
  },

  melde: (text) => {
    standZeile.hinweis = text;
  },

  // Das Bild zu einem Knopf, vor dem Auslösen: beim Überfahren oder Tabben zeigen, beim Verlassen weg. Das Wegnehmen mit Nachrücken zeigt die
  // entfernte Zeit und die Folgelage, das Teilen die Linie über genau die betroffenen Spuren.
  bild: (schluessel, an) => {
    if (schluessel === 'loeschenNach' || schluessel === 'loeschenAlle') {
      if (an) rippleVorschauZeigen(schluessel === 'loeschenAlle');
      else rippleVorschauWeg();
    } else if (schluessel === 'teilenKopf' || schluessel === 'teilenMarke') {
      if (an) splitVorschauZeigen(schluessel === 'teilenKopf' ? 'kopf' : 'marke');
      else splitVorschauWeg();
    }
  },
});
schreibeKappen();

// ── Abschnitte: Schnitte in Schnitten
//
// Die Fläche zeigt sie, die Engine ändert sie. Ein Unterarrangement berührt
// Arrangements, Spuren und Clips auf einmal und muss danach seine Grenzen
// einhalten (`MAX_NESTING_DEPTH`, `MAX_TRACKS_PER_ARRANGEMENT`).

function abschnittAdresse(name, erwartet, format) {
  const t = `token=${encodeURIComponent(token())}`;
  const r = erwartet ? `&erwartet=${encodeURIComponent(erwartet)}` : '';
  // Jedes Schreiben ist ein Schritt dieses Fensters, und `format=bearbeitung` liest seinen
  // Stapel. Das Lesen des Dokuments ist sitzungsunabhängig.
  const s = erwartet || format === 'bearbeitung' ? sitzungsTeil() : '';
  return `/projekt?name=${encodeURIComponent(name)}&${t}&format=${format}${r}${s}`;
}

/**
 * Vor einer Tat der Engine wird übersetzt, sonst heißt es dort „Clip fehlt“.
 */
async function mitKanonischenClips(name, rumpf) {
  const kennungen = [rumpf.clip, ...(Array.isArray(rumpf.clips) ? rumpf.clips : [])].filter((k) => typeof k === 'string');
  if (kennungen.every((k) => k.includes(':clip:'))) return rumpf;
  const antwort = await fetch(`/projekt?name=${encodeURIComponent(name)}&token=${encodeURIComponent(token())}`);
  if (!antwort.ok) return rumpf;
  const sicht = await antwort.json().catch(() => null);
  const aliase = new Map((Array.isArray(sicht?.clipAliase) ? sicht.clipAliase : []).map((z) => [z.legacyId, z.canonicalId]));
  const um = (k) => aliase.get(k) ?? k;
  return { ...rumpf, ...(typeof rumpf.clip === 'string' ? { clip: um(rumpf.clip) } : {}),
    ...(Array.isArray(rumpf.clips) ? { clips: rumpf.clips.map(um) } : {}) };
}

/** Die Schnittmarke benennt Zeit und Spur; der laufende Kopf ersetzt diesen Auftrag nicht. */
function gewaehlterAbschnitt() {
  return abschnittAnStelle(modell.gruppen, marke, marke === null ? null : markeSpur);
}

/** Dasselbe Ziel steht auf der Kachel und vor den Abschnittsaktionen. */
function zeigeAbschnittZiel() {
  const g = gewaehlterAbschnitt();
  const wort = g ? `${g.name} · Spur ${g.spur + 1}` : 'Erst den gewünschten Abschnitt anklicken';
  const text = document.getElementById('schnitt-abschnitt-ziel');
  if (text) text.textContent = g ? `Ziel: ${wort}` : wort;
  for (const kachel of el.spuren.querySelectorAll('.schnitt-gruppe')) {
    if (g && kachel.dataset.gruppe === g.id) kachel.dataset.ziel = 'true';
    else delete kachel.dataset.ziel;
  }
  for (const [id, aktion] of [
    ['schnitt-aufloesen', 'Auflösen'], ['schnitt-verknuepfen', 'Verknüpft wiederholen'],
    ['schnitt-kopieren-abschnitt', 'Eigenständig kopieren'],
  ]) {
    const knopf = document.getElementById(id);
    if (!knopf) continue;
    knopf.setAttribute('aria-label', `${aktion} — ${wort}`);
    knopf.setAttribute('aria-disabled', String(!g));
    if (!g) knopf.dataset.aus = 'true';
    else delete knopf.dataset.aus;
  }
}

// `optionen` gehen unverändert an `ladeFlaecheNeu`: Wer keinen Clip ersetzt (die Pegeltaten, ihr Rückgängig), schickt `behalteAuswahl:
// true`; Gruppieren, Auflösen und Kopieren ordnen Clips neu und leeren die Auswahl.
async function abschnittTat(rumpf, wort, optionen = {}, bindung = null) {
  const name = projektName();
  if (!name) {
    standZeile.hinweis = `${wort} geht nur im gesicherten Projekt — erst in der Projektkarte sichern, dann noch einmal`;
    return;
  }
  // Die Tat beginnt nur auf einer gesicherten Fläche.
  const tat = beginneTat(name);
  if (!tat) {
    standZeile.hinweis = projektKonflikt()
      ? `${wort} geht erst, wenn der Konflikt in der Projektkarte entschieden ist — `
        + 'bei der Engine liegt ein anderer Stand'
      : `${wort} geht erst nach dem Sichern — die Fläche hat ungesicherte Änderungen. `
        + 'Die Autosicherung legt sie ab, dann noch einmal';
    return;
  }
  // Nur die bewusste Herkunftsregeneration bindet ihren schon geprüften Stand.
  // Andere Taten gehen den gewöhnlichen Lese-/Schreibweg.
  const ableitungGilt = () => bindung === null || (['tonhoeheRegenerieren', 'ableitungRendern', 'ableitungRegenerieren'].includes(rumpf.tat)
    && rumpf.clip === bindung.clip && name === bindung.name
    && tat.nr === bindung.nr && tat.absicht === bindung.absicht && bindung.gilt());
  const ableitungAb = () => {
    standZeile.hinweis = 'Projektstand oder Auswahl hat sich geändert; die Ansicht bleibt erhalten. Herkunft erneut prüfen.';
    return false;
  };
  if (!ableitungGilt()) return ableitungAb();
  try {
    // Eine Tat der Engine ist ein Schritt dieses Fensters: Sie beginnt nicht vor dem `hello`.
    await sitzungAbwarten();
    if (!ableitungGilt()) return ableitungAb();
    const stand = await fetch(abschnittAdresse(name, null, 'bearbeitung'));
    if (!stand.ok) {
      standZeile.hinweis = `${wort} ging nicht: die Engine kennt dieses Projekt nicht kanonisch`;
      return bindung === null ? undefined : false;
    }
    const daten = await stand.json();
    const editKopf = bindung === null ? null : stand.headers.get('x-hades-edit-revision');
    if (!ableitungGilt() || (bindung !== null && (daten.revision !== bindung.revision
      || !/^(0|[1-9]\d*)$/.test(editKopf ?? '') || !Number.isSafeInteger(Number(editKopf))
      || Number(editKopf) !== bindung.editRevision))) return ableitungAb();
    // Die Tat meldet ihre Tiefe: Die Frage wird beim Absenden festgehalten, die Antwort bringt die Zahl der Schritte mit.
    const auftrag = await mitKanonischenClips(name, rumpf);
    if (!ableitungGilt()) return ableitungAb();
    const frage = beginneTatFrage(name);
    const antwort = await fetch(abschnittAdresse(name, bindung === null ? daten.revision : bindung.revision, 'bearbeitung'), {
      method: 'PUT',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(auftrag),
    });
    const text = await antwort.text();
    if (!ableitungGilt()) return ableitungAb();
    if (antwort.ok) meldeTatAntwort(text, name, frage);
    if (!antwort.ok) {
      // Die Engine antwortet mit einem ganzen Satz (`EditError.message`);
      // ihn zu übersetzen hiesse, ihn ein zweites Mal zu formulieren.
      let satz = text;
      try {
        const fehler = JSON.parse(text);
        if (fehler && typeof fehler.message === 'string') satz = fehler.message;
      } catch {
      }
      standZeile.hinweis = `${wort} ging nicht: ${satz}`;
      return bindung === null ? undefined : false;
    }
    const eigeneRevision = bindung === null ? null : antwort.headers.get('x-hades-revision');
    if (bindung !== null && !eigeneRevision) return ableitungAb();
    // Ein Clip, den die Tat angelegt hat, ist danach gewählt: Er ist das Ergebnis, an dem man weiterarbeitet.
    let ergebnisClip = null;
    if (optionen.waehleErgebnis === true) { try { ergebnisClip = JSON.parse(text).clip ?? null; } catch { ergebnisClip = null; } }
    const geladen = await ladeFlaecheNeu(name, wort, tat, bindung === null ? optionen
      : { ...optionen, ergebnisClip, annahmeGilt: ableitungGilt, erwarteteRevision: eigeneRevision });
    return geladen;
  } catch (fehler) {
    standZeile.hinweis = `${wort} ging nicht: ${fehler}`;
    if (bindung !== null) return false;
  }
}

/**
 * Holt die Fläche nach einer Strukturtat frisch von der Engine.
 *
 *  Die Engine legt
 * Kennungen an, verschiebt Clips in das Unterarrangement und rechnet die
 * Länge nach; was hier nachgebaut würde, wäre eine Vermutung darüber.
 *
 * @param {{absicht: number, nr: number, name: string}} tat der Ausweis, den
 * die Tat vor ihrem ersten Schritt aus `beginneTat` bekommen hat
 * @param {{meldeErfolg?: boolean, behalteBahnen?: boolean, behalteAuswahl?: boolean, ausfuehrlich?: boolean}} [optionen]
 *   `meldeErfolg: false` lässt den Satz „N Abschnitte auf der Fläche“ weg (ein Schritt der Historie sagt etwas anderes);
 *   `behalteBahnen: true` klappt die Automationsbahnen nicht zu; `behalteAuswahl: true` lässt die Auswahl stehen, soweit
 *   es ihre Clips im geladenen Stand noch gibt; `behalteSpur: true` leert die Auswahl der Clips, lässt aber die gewählte
 *   Spur stehen; `ausfuehrlich: true` gibt statt des Wahrheitswerts `{ok, grund}` zurück — `grund` ist `ok`, `fehler`
 *   (das Neuladen ist gescheitert: Engine nicht erreichbar oder keine Schnittfläche), `ueberholt` (eine neuere Tat hat
 *   den Stand schon geladen) oder `verworfen` (hier steht neue Arbeit oder ein anderes Projekt) — der Abgleich der Reihe
 *   braucht den Unterschied
 * @returns {Promise<boolean|{ok: boolean, grund: string}>} ob die Fläche durch den Stand der Engine
 * ersetzt wurde — `false`, wenn nicht, und dann steht der Grund in der
 * Standzeile
 */
async function ladeFlaecheNeu(name, wort, tat, optionen = {}) {
  const ausgang = (ok, grund) => (optionen.ausfuehrlich === true ? { ok, grund } : ok);
  const antwort = await fetch(abschnittAdresse(name, null, 'legacy'));
  if (!antwort.ok) {
    standZeile.hinweis = `${wort} lief, aber die Fläche liess sich nicht neu laden`;
    return ausgang(false, 'fehler');
  }
  const revision = antwort.headers.get('x-hades-revision');
  const roh = await antwort.text();
  let gelesen = null;
  try {
    const d = JSON.parse(roh);
    if (d && Array.isArray(d.clips)) gelesen = lesen(roh);
  } catch {
    gelesen = null;
  }
  if (!gelesen) {
    standZeile.hinweis = `${wort} lief, aber die Antwort war keine Schnittfläche`;
    return ausgang(false, 'fehler');
  }
  // Eine Spur, die die Engine angelegt hat, nimmt die gemeinsame Höhe der Fläche an — sonst klappten alle übrigen zusammen.
  const alteSpuren = modell.spuren ?? [];
  if (alteSpuren.length > 0 && gelesen.spuren?.length > alteSpuren.length && alteSpuren.every((s) => s.hoehe === alteSpuren[0].hoehe)) {
    gelesen = { ...gelesen, spuren: gelesen.spuren.map((s, i) => (i < alteSpuren.length ? s : { ...s, hoehe: alteSpuren[0].hoehe })) };
  }
  // Nur ein ausdrücklich gebundener Herkunftsauftrag verlangt genau seine eigene Schreibantwort.
  if ((optionen.annahmeGilt && !optionen.annahmeGilt())
    || (optionen.erwarteteRevision && revision !== optionen.erwarteteRevision)) {
    standZeile.hinweis = 'Tonhöhe lief bei der Engine, aber Projektstand oder Auswahl hat sich geändert. Die Ansicht bleibt erhalten.';
    return ausgang(false, 'verworfen');
  }
  const ergebnis = uebernimmTatStand(tat, revision, () => {
    // Der Stand, von dem die Fläche kommt — für den Zeitbereich. `verlaufLeeren` vergisst den Stand gleich.
    const standVorher = letzterStand;
    if (optionen.behalteAuswahl === true && Array.isArray(optionen.clipAliase)) {
      setzeAuswahl(auswahlClipAliaseUebernehmen(auswahlStand(), optionen.clipAliase, gelesen.clips));
    }
    const umzug = spurUmzugZwischen(standVorher, schreiben(gelesen));
    if (umzug && optionen.behalteAuswahl === true) spurVerweiseNachfuehren(umzug.von, umzug.nach);
    // Der Verlauf der Fläche zeigt auf Clips, die jetzt woanders liegen; die Engine
    // führt ihren eigenen und weiss es besser.
    verlaufLeeren(optionen.behalteBahnen === true);
    quellenwechselImModell(modell, gelesen, optionen.behalteAuswahl === true);
    modell = gelesen;
    zeitbereichNachWechsel(standVorher, schreiben(gelesen));
    // Rückgängig und Wiederholen der Engine lassen die Auswahl stehen: Gewählt bleibt, was im geladenen Stand noch liegt
    // (`zeigeAuswahl` beschneidet), und es kommt nichts dazu. Jede andere Tat der Engine (Gruppieren, Einfrieren, Auflösen …) leert sie
    // weiter: Ihre Clips liegen danach in einer anderen Ordnung, und eine Auswahl darauf wäre geraten.
    if (optionen.behalteAuswahl !== true) {
      gewaehlt.clear();
      // Einfrieren und Auftauen ersetzen die Clips einer Spur, nicht die Spur: Wer sie im Inspektor gewählt hat und dort
      // „Einfrieren“ drückt, behält sie (`behalteSpur`).
      if (optionen.behalteSpur !== true) gewaehlteSpur = null;
    }
    const ergebnis = optionen.ergebnisClip ? gelesen.clips.find((c) => c.id === optionen.ergebnisClip) : null;
    if (ergebnis) {
      gewaehlt.clear(); gewaehlt.add(ergebnis.id);
      standZeile.hinweis = `„${ergebnis.name || 'Neuer Clip'}“ liegt auf Spur ${ergebnis.spur + 1}`;
    }
    zeigeTempo();
    zeichne();
    if (optionen.behalteAuswahl === true) zeigeAuswahl();
    schreibeSpeicher();
    // Wer die Bahnen nicht behält (Abschnitt, Einfrieren, Auftauen), liest sie neu — die Fläche kann eine Spur eingefroren
    // oder aufgetaut haben, und der Klang hängt daran. Wer sie behält, liest sie in `nachVerlauf`.
    if (optionen.behalteBahnen !== true) bahnenAnstossen();
    return true;
  },antwort.headers.get('x-hades-edit-revision'));
  if (ergebnis === 'ueberholt') {
    // Hier ist nichts verloren — die Fläche zeigt das Neuere.
    standZeile.hinweis = `${wort} lief bei der Engine, aber eine neuere Tat war schneller: `
      + 'ihr Stand liegt schon auf der Fläche, diese Antwort ist von vorhin und wurde verworfen';
    return ausgang(false, 'ueberholt');
  }
  if (ergebnis !== 'ok') {
    // Die Datei hat sich geändert, die Fläche nicht — und das ist Absicht.
    standZeile.hinweis = `${wort} lief bei der Engine, aber die Fläche wurde inzwischen bearbeitet `
      + 'oder gewechselt — ihr Stand wurde NICHT durch den der Engine ersetzt. '
      + 'Beim nächsten Sichern fragt die Projektkarte, was gelten soll';
    return ausgang(false, 'verworfen');
  }
  if (optionen.meldeErfolg !== false) {
    const anzahl = (modell.gruppen ?? []).length;
    standZeile.hinweis = `${wort}: ${anzahl} ${anzahl === 1 ? 'Abschnitt' : 'Abschnitte'} auf der Fläche`;
  }
  return ausgang(true, 'ok');
}

function gruppiereAuswahl() {
  const ids = zielIds();
  if (!ids.length) {
    standZeile.hinweis = `Zum Gruppieren erst Clips wählen — ${dazuwaehlenSatz()}`;
    return;
  }
  const tiefe = (modell.gruppen ?? []).length ? 1 : 0;
  if (tiefe >= TIEFE_MAX) {
    standZeile.hinweis = `Tiefer als ${TIEFE_MAX} Ebenen gehen Abschnitte nicht ineinander`;
    return;
  }
  abschnittTat({ tat: 'gruppieren', clips: ids, name: 'Abschnitt' }, 'Gruppieren');
}

function loeseAbschnittAuf() {
  const g = gewaehlterAbschnitt();
  if (!g) {
    standZeile.hinweis = (modell.gruppen ?? []).length
      ? 'Die Marke auf den Abschnitt setzen, der aufgelöst werden soll'
      : 'Auf dieser Fläche liegt kein Abschnitt';
    return;
  }
  abschnittTat({ tat: 'aufloesen', clip: g.id }, 'Auflösen');
}

function wiederholeAbschnitt(eigen) {
  const g = gewaehlterAbschnitt();
  const wort = eigen ? 'Eigenständige Kopie' : 'Verknüpfte Wiederholung';
  if (!g) {
    standZeile.hinweis = (modell.gruppen ?? []).length
      ? `${wort}: erst die Marke auf einen Abschnitt setzen`
      : 'Auf dieser Fläche liegt kein Abschnitt';
    return;
  }
  const start = Math.min(TAKTE_MAX - g.laengeTakte, g.startTakt + g.laengeTakte);
  abschnittTat({ tat: eigen ? 'kopieren' : 'verknuepfen', clip: g.id, startTakt: start }, wort);
}

/**
 * Das ganze Stück ins Bild — Fit-to-song.
 *
 * Der Zwilling von `zoomeAufAuswahl` (Fit-to-selection): dieselbe Luft,
 * dieselbe Klemmung, nur ohne Auswahl und immer ab Takt 0.
 */
function zoomeAufStueck() {
  if (!el.flaeche) return;
  const bis = Math.max(dauerTakte(modell), 1);
  const f = sichtfenster();
  const neu = Math.min(zoomMax(), Math.max(zoomMin(), f.breitePx / (bis * 1.02)));
  setzeTaktBreite(neu);
  el.flaeche.scrollLeft = 0;
  zoomNachzeichnen();
  standZeile.hinweis = `Ganzes Stück: ${bis.toFixed(1)} von ${TAKTE_MAX} Takten`;
}

document.getElementById('schnitt-gruppieren')?.addEventListener('click', gruppiereAuswahl);
document.getElementById('schnitt-aufloesen')?.addEventListener('click', loeseAbschnittAuf);
document.getElementById('schnitt-verknuepfen')
  ?.addEventListener('click', () => wiederholeAbschnitt(false));
document.getElementById('schnitt-kopieren-abschnitt')
  ?.addEventListener('click', () => wiederholeAbschnitt(true));
document.getElementById('schnitt-zoom-stueck')?.addEventListener('click', zoomeAufStueck);

// ── Der Inspektor
//
// Die Spalte rechts, die zeigt und stellt, was gewählt ist (`schnitt-inspektor.js`). Sie fasst das Modell nie an: Jede
// Änderung kommt als Aufruf hierher und geht durch dieselbe Modellfunktion wie der vorhandene Weg — die linke Kante durch
// `clipKuerzenLinks` wie ihr Griff, die rechte durch `clipKuerzen`, der Pegel durch `clipPegel` wie die Pegellinie, der Tempo-
// Angleich durch `schalteWarp` wie sein Knopf — und durch `aendere()`: ein Schritt im Verlauf je Änderung.

/** Der Zustand des Inspektors (auf oder zu) im Speicher der Oberfläche — er gehört zum Fenster, nicht zur Fläche. */
const INSPEKTOR_SCHLUESSEL = 'hades-schnitt-inspektor';

/** Das Raster, wie der Knopf in der Ecke der Zeitachse es sagt („Auto · 1/4“) — die eine Stelle, an der der Text entsteht. */
function rasterWort() {
  return document.getElementById('schnitt-raster-ist')?.textContent ?? '';
}

/** Wohin die linke Kante soll — dieselbe Funktion wie ihr Griff (`machKanteLinksZiehbar`), nur frei statt am Raster. */
function inspektorAnfang(id, takt) {
  const c = modell.clips.find((k) => k.id === id);
  if (!c || !Number.isFinite(takt) || Math.abs(takt - c.startTakt) < 1e-6) return;
  const versuch = clipKuerzenLinks(modell, id, Math.max(0, takt), 0);
  if (!versuch) {
    standZeile.hinweis = 'So passt der Anfang nicht — davor liegt schon etwas';
    return;
  }
  if (versuch === modell) {
    standZeile.hinweis = takt < c.startTakt
      ? 'Weiter links ist in dieser Datei nichts mehr — der Clip beginnt an ihrem Anfang'
      : 'So kurz geht der Clip nicht — das Ende bleibt stehen';
    return;
  }
  aendere(versuch);
  zeigeAuswahl();
  const jetzt = versuch.clips.find((k) => k.id === id);
  standZeile.hinweis = `Anfang bei ${markeText(jetzt.startTakt)}`;
  sageRueckung(versuch);
}

/** Wohin die rechte Kante soll — als Länge, wie ihr Griff (`clipKuerzen`): Der Anfang bleibt, der Ton bleibt liegen. */
function inspektorLaenge(id, laenge) {
  const c = modell.clips.find((k) => k.id === id);
  if (!c || !Number.isFinite(laenge)) return;
  const wunsch = Math.max(laengeMinTakte(modell.tempo), laenge);
  if (Math.abs(wunsch - c.laengeTakte) < 1e-6) return;
  const versuch = clipKuerzen(modell, id, wunsch, 0);
  if (!versuch) {
    // Unter „Absagen“ nennt der Satz die knappe Überlappung in ms.
    standZeile.hinweis = kollisionsKlage(modell, { ...c, laengeTakte: wunsch })
      || 'So lang passt er nicht — dahinter liegt schon etwas';
    return;
  }
  aendere(versuch);
  zeigeAuswahl();
  const jetzt = versuch.clips.find((k) => k.id === id);
  standZeile.hinweis = `Länge ${taktText(jetzt.laengeTakte)} Takte, Ende bei ${markeText(jetzt.startTakt + jetzt.laengeTakte)}`;
  sageRueckung(versuch);
}

let kopfNeubauNachKette = 0;

ruesteInspektor({
  zustand: () => ({
    modell, ids: zielIds(), spur: gewaehlteSpur, rasterText: rasterWort(), bereich: zeitbereich.bereich,
    // Die drei Stufen der Höhe (dieselbe Tabelle wie die Knöpfe im Band) und der Modus der Automation je Spur.
    hoehen: SPUR_HOEHEN, fuellt: fuellt(), autoModus: automationModus,
    // Mehrere Clips: warum sie sich nicht verbinden lassen — dieselbe Frage ans Modell wie der Knopf im Band.
    verbindenKlage: () => { const ids = zielIds(); return ids.length >= 2 ? verbindenKlage(modell, ids) : null; },
    // Einfrieren: Ob eine Spur eingefroren ist, liest der Inspektor aus dem Modell; ob gerade gerendert wird, von hier.
    frostLaeuft: automationFrostLaeuft,
    // Quelle: was die Bibliothek über die Datei eines Clips weiss — und die Frage, wenn sie fällig ist.
    quelle: (pfad) => quellinfo.lies(pfad),
  }),
  autoModi: AUTOMATION_MODI,
  // Wie ein Panorama gelesen wird — dieselben Wörter wie im Kopf der Spur.
  worte: { pan: panText, panGesprochen },
  melde: (satz) => { standZeile.hinweis = satz; },
  // Die Übersicht und die Kacheln rechnen mit der Fensterbreite; nach dem Klappen ist sie eine andere (wie bei der Säule).
  nachGroesse: () => zeichne(),
  speicher: {
    lies: () => {
      const wert = schnittEinstellungsSitzung.getItem(INSPEKTOR_SCHLUESSEL);
      return wert === 'zu' ? false : (wert === 'auf' ? true : null);
    },
    schreibe: (offen) => { schnittEinstellungsSitzung.setItem(INSPEKTOR_SCHLUESSEL, offen ? 'auf' : 'zu'); },
  },
  rufe: {
    fokusZurueck,
    clipEigenschaften: (id, teil) => { const neu = clipEigenschaften(modell, id, teil); if (neu) aendere(neu); },
    bereichKanten: b => setzeZeitbereich(b, { stelle: false }),
    bereichKopieren: zeitbereichKopieren,
    bereichLeeren: () => zeitbereichLoeschen(false),
    bereichHerausnehmen: () => zeitbereichLoeschen(true),
    bereichSchleife: zeitbereichSchleife,
    bereichAufheben: () => setzeZeitbereich(null),
    // Das Tempo geht denselben Weg wie das Feld der Kopfleiste: Es schreibt dorthin und ruft `tempoUebernehmen`, das klemmt,
    // rechnet die Clips um und sichert.
    tempo: (wert) => {
      if (!el.tempo) return;
      el.tempo.value = String(wert);
      tempoUebernehmen();
    },
    clipName: (id, name) => {
      const versuch = clipUmbenennen(modell, id, name);
      if (!versuch || versuch === modell) return;
      aendere(versuch);
      zeigeAuswahl();
      standZeile.hinweis = `Der Clip heißt jetzt „${clipAnzeigeName(versuch.clips.find((k) => k.id === id))}“`;
    },
    clipAnfang: inspektorAnfang,
    clipEnde: (id, ende) => {
      const c = modell.clips.find((k) => k.id === id);
      if (!c) return;
      if (!(ende > c.startTakt)) {
        standZeile.hinweis = 'Das Ende liegt vor dem Anfang — erst den Anfang weiter nach links setzen';
        return;
      }
      inspektorLaenge(id, ende - c.startTakt);
    },
    clipLaenge: inspektorLaenge,
    // Während der Regler gezogen wird, zeigt der Clip es sofort (Linie und Beschriftung), ohne die Kacheln neu zu bauen — ein
    // Neubau zöge den Regler unter dem Zeiger weg; wie beim Spurfader. Das Modell nimmt den Wert gleich an, der Verlauf erst
    // beim Loslassen (`pegelSetzen`).
    pegelVorschau: (id, db) => {
      const versuch = clipPegel(modell, id, db);
      if (!versuch) return null;
      modell = versuch;
      const c = modell.clips.find((k) => k.id === id);
      const kachel = el.spuren?.querySelector(`.schnitt-clip[data-clip="${id}"]`);
      const linie = kachel?.querySelector('.schnitt-clip-pegel');
      if (linie) setzePegelWert(linie, c.db, clipPegelText(c));
      if (kachel) beschrifteKachel(kachel, c);
      return c.db;
    },
    pegelSetzen: (id, db) => {
      const bisher = modell.clips.find((k) => k.id === id);
      if (!bisher) return;
      // Der Anschlag bleibt der Anschlag: Ein Clip, dessen gespielter Pegel über der Skala liegt, behält ihn, bis jemand
      // ausdrücklich einen Wert in der Skala stellt — wie an der Pegellinie.
      if (clipUeberSkala(bisher) && pegelSauber(db) === bisher.db) return;
      const versuch = clipPegel(modell, id, db);
      if (!versuch) return;
      aendere(versuch);
      zeigeAuswahl();
      standZeile.hinweis = `Pegel ${clipPegelText(versuch.clips.find((k) => k.id === id))}`;
    },
    warp: (id) => schalteWarp(id),
    anker: (id) => {
      const c = modell.clips.find((k) => k.id === id);
      if (!c || !clipGitter(c)) return;
      aendere(clipAnkerSetzen(modell, id, c.ankerAn === false));
      zeigeAuswahl();
    },
    doppeln: dupliziereGewaehlten,
    teilen: teileGewaehlten,
    loeschen: loescheGewaehlten,

    // ── Mehrere Clips: der gemeinsame Pegel, relativ
    //
    // Der Inspektor rechnet, wohin jeder Clip soll (`pegelGemeinsam`: alle denselben Weg, die Abstände bleiben), und schickt
    // die Liste. Hier geht jeder Wert durch `clipPegel` — dieselbe Modellfunktion wie die Pegellinie und der Regler der
    // Clip-Ansicht.
    clipsPegelVorschau: (liste) => {
      let versuch = modell;
      for (const { id, db } of liste) versuch = clipPegel(versuch, id, db) ?? versuch;
      modell = versuch;
      for (const { id } of liste) {
        const c = modell.clips.find((k) => k.id === id);
        const kachel = c ? el.spuren?.querySelector(`.schnitt-clip[data-clip="${id}"]`) : null;
        const linie = kachel?.querySelector('.schnitt-clip-pegel');
        if (linie) setzePegelWert(linie, c.db, clipPegelText(c));
        if (kachel) beschrifteKachel(kachel, c);
      }
    },
    clipsPegelSetzen: (liste, weg) => {
      let versuch = modell;
      for (const { id, db } of liste) versuch = clipPegel(versuch, id, db) ?? versuch;
      aendere(versuch);
      zeigeAuswahl();
      const zahl = Math.abs(weg).toFixed(1).replace('.', ',');
      standZeile.hinweis = weg === 0
        ? 'Der Pegel bleibt — ein Clip steht schon am Anschlag, und die Abstände sollen bleiben'
        : `${liste.length} Clips ${weg > 0 ? 'lauter' : 'leiser'} um ${zahl} dB — die Abstände bleiben`;
    },
    gruppieren: gruppiereAuswahl,
    verbinden: verbindeGewaehlte,

    // ── Die Spur: dieselben Modellfunktionen wie die Griffe im Kopf der Spur
    //
    // `spurStelle` ist der Weg des Doppelklicks am Fader, des Namensfelds und des Nummernknopfs: `aendere(spurSetzen(…))`,
    // ein Schritt im Verlauf, die Köpfe werden neu gebaut. `spurVorschau` und `spurSichern` sind der Weg des Faders beim
    // Ziehen: beim `input` nur das Modell (und hier dazu der Kopf der Spur), beim Loslassen der eine Schritt.
    spurStelle: (i, teil) => aendere(spurSetzen(modell, i, teil)),
    spurVorschau: (i, teil) => {
      const neu = spurSetzen(modell, i, teil);
      if (!neu) return null;
      modell = neu;
      zeigeKopfwerte(i);
      // Hören beim Ziehen: derselbe Zug wie im Spurkopf, damit beide denselben Wert behalten.
      const feld = 'db' in teil ? 'db' : 'pan' in teil ? 'pan' : null;
      if (feld) {
        inspektorZug = { i, feld, zug: spurLive(`spur-${i}-${feld}`, null, () => ({ spur: i, [feld]: modell.spuren[i]?.[feld] })) };
        inspektorZug.zug.wert(modell.spuren[i][feld]);
      }
      return modell.spuren[i];
    },
    spurSichern: () => {
      const z = inspektorZug;
      inspektorZug = null;
      if (z) z.zug.ende(modell.spuren[z.i]?.[z.feld]);
      else schreibeSpeicher();
    },
    spurStummSchalten: (i) => aendere(spurStumm(modell, i), true),
    spurSoloSchalten: (i, nurDiese) => aendere(spurSolo(modell, i, nurDiese), true),
    // Die Spurliste der Projekt-Ansicht: Eine Zeile wählt die Spur — derselbe Weg wie der Klick auf ihren Kopf.
    spurWaehlen: (i) => {
      if (!modell.spuren[i]) return;
      waehleSpur(i);
      standZeile.hinweis = `Spur ${i + 1} gewählt — der Inspektor zeigt ihren Kanalzug, Esc zeigt wieder das Projekt`;
    },
    // Die Höhe einer Spur auf eine der drei Stufen des Bandes — `aendere()` wie der Doppelklick am Höhengriff.
    spurHoehe: (i, schluessel) => {
      const stufe = SPUR_HOEHEN.find((h) => h.schluessel === schluessel);
      if (!stufe || sichtHoehe(i) === stufe.px) return;
      aendere(mitSpurhoehe(i, stufe.px));
      standZeile.hinweis = `Spur ${i + 1} ${stufe.wort} (${stufe.px} px)`;
    },
    // Isolator und Filter: das Feld der Klappe aus dem Kopf, gebaut von derselben Funktion (`baueKette`) — dieselben
    // Regler, dieselben Hörer, derselbe Weg ins Modell und in den Speicher. Der Inspektor hängt nur das Feld ein, ohne den
    // Griff der Klappe.
    spurKetteFeld: (i) => {
      const spur = modell.spuren[i];
      const feld = spur ? baueKette(i, spur).querySelector('.schnitt-spur-eq-feld') : null;
      if (!feld) return null;
      const nach = () => {
        if (kopfNeubauNachKette) return;
        kopfNeubauNachKette = window.setTimeout(() => {
          kopfNeubauNachKette = 0;
          zeichneSpuren();
        }, 0);
      };
      for (const art of ['change', 'pointerup', 'click', 'dblclick']) feld.addEventListener(art, nach);
      return feld;
    },
    spurAutoModus: (i, modus) => automationModusSetzen(i, modus),
    // Einfrieren und Auftauen: derselbe Weg wie der Knopf in der Klappe „A“ des Kopfes. Welche Tat gemeint ist, sagt das
    // Modell der Fläche (der Stem liegt auf der Spur oder nicht) — dieselbe Frage, die der Knopf des Inspektors zeigt.
    spurFrostSchalten: (i) => automationFrostSchalten(i, spurEingefroren(modell, i)),
  },
});

// ── Der Doppelklick auf einen Clip benennt ihn
//
// Er klappt den Inspektor auf, falls er zu ist, und stellt den Fokus ins Namensfeld: Der Name ist markiert, Tippen
// überschreibt ihn, Enter übernimmt, Escape gibt den Fokus der Fläche zurück. Die Kürzelkarte nennt die Geste.
let letzterDruckAufDerFlaeche = null;
el.spuren?.addEventListener('pointerdown', (e) => {
  if (e.button === 0) letzterDruckAufDerFlaeche = { x: e.clientX, y: e.clientY };
}, true);
el.spuren?.addEventListener('dblclick', (e) => {
  if (werkzeug !== 'zeiger' || !(e.target instanceof Element)) return;
  const kachel = e.target.closest('.schnitt-clip');
  if (!kachel?.dataset.clip || kachel.dataset.eingefroren === 'true') return;
  if (e.target.closest('.schnitt-clip-pegel, .schnitt-blende-griff, .schnitt-clip-kante, .schnitt-clip-kante-links,'
    + ' .schnitt-clip-slip, .schnitt-clip-anker, button, input, select')) return;
  const druck = letzterDruckAufDerFlaeche;
  if (!druck || Math.hypot(e.clientX - druck.x, e.clientY - druck.y) > RAHMEN_SCHWELLE) return;
  if (gewaehlt.size !== 1 || !istGewaehlt(kachel.dataset.clip)) return;
  e.preventDefault();
  // Einen Zug später: Der Klick davor gibt den Fokus mit `setTimeout(…, 0)` an die Kachel zurück (siehe den Zeigerhörer der
  // Fläche) — das Namensfeld bekäme ihn sonst und verlöre ihn im selben Atemzug wieder.
  setTimeout(() => {
    if (!fokussiereName()) standZeile.hinweis = 'Der Name steht im Inspektor — Taste I öffnet ihn';
  }, 0);
});

zeigeTempo();
zeichne();
schreibeSpeicher();

// ---- Die Projekte bei der Engine ---------------------------
//
// Sechs Haken und kein Import in die Gegenrichtung.
ruesteProjekte({
  /** Die Flaeche als Text - genau das Format, das auch im localStorage steht. */
  holeText: () => schreiben(modell),

  /**
   * Was ein Text an Flaeche traegt, in Zahlen - fuer die Wahl der Wiederherstellung: Clips und Takte (als Text, wie die Standzeile sie
   * nennt), oder `null`, wenn es keine Schnittdatei ist. Reine Rechnung: aendert nichts und schreibt nichts.
   */
  vorschau: (roh) => {
    try {
      const d = JSON.parse(roh);
      if (!d || !Array.isArray(d.clips)) return null;
      const m = lesen(roh);
      return { clips: m.clips.length, takte: taktText(dauerTakte(m)) };
    } catch {
      return null;
    }
  },

  /**
   * Welche Clips zwei Texte unterscheiden — für die Wahl der Wiederherstellung, mit den Namen der Kacheln. `null`, wenn
   * einer keine Schnittdatei ist oder sich kein Clip zuordnen lässt. Reine Rechnung wie `vorschau`.
   */
  unterschied: (lokalRoh, engineRoh) => {
    try {
      const a = JSON.parse(lokalRoh);
      const b = JSON.parse(engineRoh);
      if (!a || !Array.isArray(a.clips) || !b || !Array.isArray(b.clips)) return null;
      return fassungsUnterschied(lesen(lokalRoh), lesen(engineRoh), clipAnzeigeName);
    } catch {
      return null;
    }
  },

  /**
   * Setzt die Flaeche aus einem Text. `false`, wenn es keine Schnittdatei ist.
   *
   * `lesen()` wirft nicht - es gibt bei Schrott die Vorgabe zurueck, und genau
   * das waere hier das Schlimmste.
   */
  setzeText: (roh) => {
    let gelesen = null;
    try {
      const d = JSON.parse(roh);
      if (d && Array.isArray(d.clips)) gelesen = lesen(roh);
    } catch {
      gelesen = null;
    }
    if (!gelesen) return false;
    // Ein anderes Projekt uebernimmt die Flaeche - der Verlauf des alten gehoert nicht
    // dazu.
    verlaufLeeren();
    quellenwechselImModell(modell, gelesen, true);
    modell = gelesen;
    // Der Zeitbereich gehört der Fläche von eben: Über einem anderen Projekt meinte er Takte, die niemand gewählt hat.
    zeitbereich.bereich = null;
    zeitbereich.zug = null;
    zeitbereichSchritte.length = 0;
    zeigeTempo();
    zeichne();
    schreibeSpeicher();
    // Die Pegelbahnen des Projekts, das jetzt die Fläche trägt.
    bahnenAnstossen();
    return true;
  },

  /**
   * Leert die Flaeche auf die Vorgabe - dasselbe, was ein leerer Speicher
   * ergibt.
   *
   * `gewaehlt.clear()`, nicht `gewaehlt = null`. Eine Zuweisung an die feste Auswahl
   * wäre im strict mode ein `TypeError` — geworfen in einer `async`-Funktion, also
   * unbemerkt als abgelehntes Promise.
   */
  leere: () => {
    verlaufLeeren();
    // Ein neues Projekt ist eine frische Fläche — mit kompakten Spuren.
    modell = frischeFlaeche();
    leereAuswahl();
    gewaehlteSpur = null;
    marke = null;
    markeSpur = null;
    // Und kein Zeitbereich des alten Projekts über der frischen Fläche.
    zeitbereich.bereich = null;
    zeitbereich.zug = null;
    zeitbereichSchritte.length = 0;
    zeigeTempo();
    zeichne();
    zeigeAuswahl();
    schreibeSpeicher();
    bahnenAnstossen();
  },

  neuZeichnen: (pfad) => quellenBilderAnfordern(pfad),
  clipPfade: () => modell.clips.map((c) => c.pfad),
  melde: (text) => {
    standZeile.hinweis = text;
    el.stand.title = '';
  },

  // ── Der Verlauf der Engine
  //
  // Die Fläche nach einem Schritt der Historie neu laden — mit dem Ausweis, den der Weg vor seinem
  // ersten Lesen bekommen hat.
  flaecheNeuLaden: (name, wort, ausweis, optionen) => ladeFlaecheNeu(name, wort, ausweis, optionen),
  // Die Tiefe der Engine-Historie oder der Sicherungsstand hat sich geändert: Der Rückgängig-Knopf im Band nennt den Schritt
  // neu.
  verlaufGeaendert: () => zeigeBand(),
  // Danach lesen Rolle und Bahn ihr Bild neu: Sie sehen die Datei, die die Fläche schon sieht.
  nachVerlauf: () => Promise.all([pianoRollNeuLesen(), automationNeuLesen()]).then(() => {}),
  // Ungesicherte Noten der Rolle stehen einem Schritt im Weg.
  rolleUngesichert: () => pianoRollUngesichert(),
  // Das Projekt ist beim Laden der Seite bekannt geworden: Die Rolle holt ihre Noten, wenn ihre Klappe offen ist (von
  // selbst nie über ungesicherte — `holenErlaubt`). Und die Pegelbahnen werden gelesen: Eine Fahrt, die im Projekt steht,
  // soll klingen, ohne dass jemand eine Klappe aufmacht.
  projektBereit: () => {
    void automationAlleLaden();
    return pianoRollProjektBereit();
  },
});

// ── Die Nahansicht
//
// Ein Haken, und er gibt nur Zahlen heraus. Die Nahansicht zeichnet ein Bild;
// sie waehlt nichts, sie verschiebt nichts, sie schreibt nicht ins Modell.
ruesteNahansicht({
  grafik: clip => {
    if (!gemerkteMiniatur(clip.pfad)) holeWelle(clip, 0);
    return clipGrafikStand(clip);
  },
  // Dieselbe Detailwelle wie in der Kachel, aus demselben Speicher.
  detail: (clip, vonS, bisS, breitePx) => {
    if (quelleFehlt(clip.pfad)) return null;
    const spalten = ausschnittSpalten(breitePx, bisS - vonS), a = ausschnitte.hole(ausschnittSchluessel(clip.pfad, vonS, bisS, spalten));
    if (!a) holeAusschnitt(clip.pfad, vonS, bisS, spalten);
    return a ?? null;
  },
  wiederholen: clip => wiederholeClipGrafik(clip.pfad),
  zustand: () => ({
    spuren: modell.spuren,
    clips: modell.clips,
    tempo: modell.tempo,
    ...(modell.tempoKarte?{tempoKarte:modell.tempoKarte}:{}),
    kopfGeladen: kopf.geladen && kopf.positionBestaetigt,
    kopfLaeuft: kopf.laeuft && kopf.positionBestaetigt,
    kopfTakt: kopf.laeuft && kopf.positionBestaetigt ? kopfBildTakt() : kopf.takt,
    marke,
  }),
});

ruesteVergleich({
  zustand: () => ({
    projekt: projektName(),
    tempo: modell,
    kopfTakt: kopf.geladen && kopf.positionBestaetigt ? kopf.takt : null,
    clips: [...gewaehlt].map(id => modell.clips.find(c => c.id === id)).filter(Boolean).map((c, index) => ({
      ...c,
      spurName: modell.spuren[c.spur]?.name || `Spur ${c.spur + 1}`,
      // Jede Vergleichszeile bekommt eine eigene Farbe, auch wenn zwei
      // Clips aus derselben Spur kommen.
      farbe: index % 8,
      quellenSchluessel: c.pfad ? quellenCacheSchluessel(c.pfad) : null,
    })),
  }),
  fenster: () => ({
    scrollLeft: el.flaeche?.scrollLeft || 0,
    breite: Math.max(0, (el.flaeche?.clientWidth || 0)
      - (parseFloat(getComputedStyle(el.flaeche).getPropertyValue('--kopf-breite')) || 0)),
    taktBreite: taktBreite(),
  }),
  token,
});

// ── Das Spektrum
//
// Eine Momentaufnahme des gewaehlten Clips und dieselbe Stelle wie die
// Nahansicht. Mehr braucht die Ebene nicht: Sie rechnet aus
// `quelleStartS` und `quelleSpanneS` selbst, welche Sekunde der Quelle
// unter einem Pixel liegt — dieselbe lineare Abbildung, die auch
// `zeichneWelle` in der Nahansicht benutzt.
ruesteSpektrum({
  zustand: () => {
    const c = modell.clips.find((k) => k.id === ersterGewaehlter()) || null;
    return {
      projekt: projektName(),
      mitte: nahStelle(),
      clip: c ? {
        id: c.id,
        pfad: c.pfad,
        startTakt: c.startTakt,
        laengeTakte: c.laengeTakte,
        quelleStartS: Number(c.quelleStartS) || 0,
        quelleSpanneS: clipQuelleSpanneS(c, modell),
        quelleBeiTakt: t => warpQuelleBei(c,t-c.startTakt,modell,clipDehnung(c,modell)),
        taktBeiQuelle: q => c.startTakt+warpTaktBeiQuelle(c,q,modell,clipDehnung(c,modell)),
      } : null,
    };
  },
  wechsle: (id, pfad, material=null, quellstand=null) => {
    const c = modell.clips.find((k) => k.id === id);
    if (!c) return;
    let ziel;
    try {ziel=quellstand?{...c,...quellstand,pfad}:material
      ? {...analyseMaterialClip(c,material,clipQuelleSpanneS(c,modell),modell,clipDehnung(c,modell)),pfad}:{...c,pfad};}
    catch(e) {return e.message;}
    const versuch = clipSetzen(modell, ziel);
    if (!versuch) {
      standZeile.hinweis = 'Die neue Quelle passt nicht auf den Clip';
      return 'Die neue Quelle passt nicht auf den Clip';
    }
    aendere(versuch);
    zeigeAuswahl();
    return {original:analyseQuellstand(c),ergebnis:analyseQuellstand(versuch.clips.find(k=>k.id===id))};
  },
  vorhoeren: (von, bis) => schleifeSetzen(von, bis),
  hinweis: (text) => { standZeile.hinweis = text; },
  // Die Ebene kommt ins Bild oder geht: Das Feld der offenen Klappe weicht ihr aus.
  lage: () => klappenInsBild(),
});

// ── Die Stems
//
// Zwei neue Spuren, und alles zusammen ein Rückgängig-Schritt. Die Engine
// schreibt zwei abgeleitete WAVs; hier entstehen daraus zwei Spuren mit je einem
// Clip an derselben Stelle.
ruesteStems({
  zustand: () => {
    const c = modell.clips.find((k) => k.id === ersterGewaehlter()) || null;
    return { clip: c ? { id: c.id, pfad: c.pfad,quelleStartS:c.quelleStartS,
      quelleSpanneS:clipQuelleSpanneS(c,modell) } : null,
      spurenFrei: SPUREN_MAX - modell.spuren.length };
  },
  uebernehmen: (id, d) => {
    const { klage, modell: neu } = stemSpuren(modell, id, d, [
      { pfad: d.harmonisch, wort: 'harmonisch', kurz: 'Harmonisch' },
      { pfad: d.perkussiv, wort: 'perkussiv', kurz: 'Perkussiv' },
    ], `s${Date.now().toString(36)}`);
    if (klage) return klage;
    aendere(neu);
    zeigeAuswahl();
    return '';
  },
  uebernehmenInstrumente: (id, d) => {
    const { klage, modell: neu } = stemSpuren(modell, id, d, instrumentTeile(d),
      `u${Date.now().toString(36)}`);
    if (klage) return klage;
    aendere(neu);
    zeigeAuswahl();
    return '';
  },
  hinweis: (text) => { standZeile.hinweis = text; },
});

// ── Die Stimme
//
// Derselbe Weg wie Spektrum und Stems: Das Ergebnis ist eine abgeleitete Datei, `analyseMaterialClip` legt sie auf den
// Clip, ein `aendere` macht daraus einen Rückgängig-Schritt. `basis` ist der Quellstand des Originals, wenn der Clip
// schon ein Ergebnis trägt: Dann rechnet die Engine wieder vom Original, und der neue Clip leitet sich von ihm ab.
const stimmBasis = (c, basis) => (basis ? { ...c, ...basis } : c);
ruesteStimme({
  zustand: () => {
    const c = modell.clips.find((k) => k.id === ersterGewaehlter()) || null;
    const dehnung = c ? clipDehnung(c, modell) : 1;
    return {
      spurenFrei: SPUREN_MAX - modell.spuren.length,
      // Eine Hörprobe nimmt den ganzen Ausgang. Was schon klingt, verliert ihn nicht an einen bloßen Dreh.
      musikLaeuft: kopf.laeuft || ausgangBelegt,
      projekt: projektName(),
      // Eine Funktion, weil sie die Bibliothek fragt: nur bei einem neuen Clip, nicht je Bild.
      tonart: () => stueckTonart(modell.clips, (pfad) => quellinfo.lies(pfad), c?.id),
      clip: c?.pfad ? {
        id: c.id, pfad: c.pfad, name: clipAnzeigeName(c), startTakt: c.startTakt, laengeTakte: c.laengeTakte,
        quelleStartS: Number(c.quelleStartS) || 0, quelleSpanneS: clipQuelleSpanneS(c, modell),
        quellstand: analyseQuellstand(c),
        quelleBeiTakt: (t) => warpQuelleBei(c, t - c.startTakt, modell, dehnung),
        taktBeiQuelle: (q) => c.startTakt + warpTaktBeiQuelle(c, q, modell, dehnung),
      } : null,
    };
  },
  wechsle: (id, d, basis) => {
    const jetzt = modell.clips.find((k) => k.id === id);
    if (!jetzt) return 'Der Clip ist nicht mehr da';
    const c = stimmBasis(jetzt, basis);
    let ziel;
    try { ziel = { ...analyseMaterialClip(c, d, clipQuelleSpanneS(c, modell), modell, clipDehnung(c, modell)), pfad: d.quelle }; } catch (e) { return e.message; }
    const neu = clipSetzen(modell, ziel);
    if (!neu) return 'Die geformte Stimme passt nicht auf den Clip';
    aendere(neu);
    zeigeAuswahl();
    return '';
  },
  neueSpur: (id, d, basis) => {
    const jetzt = modell.clips.find((k) => k.id === id);
    if (!jetzt) return 'Der Clip ist nicht mehr da';
    const sicht = { ...modell, clips: modell.clips.map((k) => (k.id === id ? stimmBasis(k, basis) : k)) };
    const { klage, modell: neu } = stemSpuren(sicht, id, d, [{ pfad: d.quelle, wort: 'Stimme', kurz: 'Stimme' }], `a${Date.now().toString(36)}`);
    if (klage) return klage;
    aendere({ ...neu, clips: neu.clips.map((k) => (k.id === id ? jetzt : k)) });
    zeigeAuswahl();
    return '';
  },
  vorhoeren: (q, name, fortsetzen) => dateivorschau.starten((id) => schnittVorhoeren(id, name, 120, [{
    pfad: q.pfad, startTakt: 0, laengeTakte: q.dauerS / 2, quelleStartS: q.vonS, gain: 1, spur: 0, tonhoeheHalbtoene: 0, tonhoeheModus: 'geschwindigkeit',
  }], [], 0, { fortsetzen }), name),
  stoppen: () => dateivorschau.stoppen(),
  vorhoerBild: () => dateivorschau.bild(),
  hinweis: (text) => { standZeile.hinweis = text; },
});

/**
 * Die Stelle, auf die Nahansicht und Spektrum schauen — dieselbe Regel wie
 * in `schnitt-nahansicht.js`: ein laufender Kopf vor der Marke, die Marke
 * vor einem stehenden Kopf.
 */
function nahStelle() {
  if (kopf.geladen && kopf.positionBestaetigt && kopf.laeuft) return kopf.takt;
  if (marke !== null && Number.isFinite(marke)) return marke;
  if (kopf.geladen && kopf.positionBestaetigt) return kopf.takt;
  return null;
}

// ── Die Exportkarte
//
// Vier Haken und kein Zustand. Die Karte fragt jedes Mal neu, was auf der Flaeche liegt; ein Modell, das sie sich merkte,
// waere ein zweites neben diesem — und es waere beim naechsten Klick schon alt.
ruesteExport({
  modell: () => modell,
  auswahlBereich,
  flaecheEnde,
  exportName,
  dateiRate: exportDateiRate,
  freieDecks: () => freieExportDecks(exportDecks),
  exportWelle: clip => {
    const mini=gemerkteMiniatur(clip.pfad), dauer=Number(clip.dauerS);
    if (!mini?.length || !(dauer>0)) return null;
    const von=Number(clip.quelleStartS)||0, spanne=clipQuelleSpanneS(clip,modell);
    if (!(spanne>0)) return null;
    const a=Math.max(0,Math.floor(von/dauer*mini.length));
    const b=Math.min(mini.length,Math.ceil((von+spanne)/dauer*mini.length));
    const lokal=(clip.warp===true && warpKontextVon(clip)) || modell.tempoKarte?.length>1;
    return Array.from({length:Math.max(0,b-a)},(_,n)=>{
      const sekunde=(a+n)/mini.length*dauer;
      const takt=lokal?warpTaktBeiQuelle(clip,sekunde,modell,clipDehnung(clip,modell)):(sekunde-von)/spanne*clip.laengeTakte;
      return [takt,Number(mini[a+n])/9];
    });
  },
  aufDeck: (datei, deck) => new Promise((resolve, reject) => {
    if (!freieExportDecks(exportDecks).some(d => d.deck === deck)) { reject(Error('Dieses Deck ist inzwischen belegt. Ein freies Deck wählen.')); return; }
    if (!sendeAnEngine) {reject(Error('Keine Verbindung zur Engine.'));return;}
    const id = naechsteId++;
    const timer = setTimeout(() => { exportDeckWarten.delete(id); reject(Error('Deckladung noch nicht bestätigt.')); }, 30000);
    exportDeckWarten.set(id, {resolve,reject,timer});
    if (sendeAnEngine?.(loadTrack(id,deck,datei.pfad)) === false) {
      clearTimeout(timer); exportDeckWarten.delete(id); reject(Error('Keine Verbindung zur Engine.'));
    }
  }),
  // Die Kopie einer fertigen Datei kommt von der Engine — mit dem Token dieser Seite.
  kopieAdresse: (pfad) => exportKopieAdresse(pfad, token()),
  // Der Export wartet auf die eigene Sicherung: Fällt der Klick in die Autosicherung der Fläche, trüge der Auftrag die
  // Revision von vor ihr, und die Engine wiese ihn ab.
  exportieren: (umfang, name) => nachEigenenSchreibern(() => rendernSchicken(umfang, name)),
  masterUebernehmen: masterStandUebernehmen,
  vorhoeren:vorhoerenSchicken,
  vorhoerStopp:()=>dateivorschau.stoppen(),
  abbrechen: exportAbbrechenEigen,
  fremdAbbrechen: exportAbbrechenFremd,
  zeigeStand: () => exportAnzeigen(true),
});

// ── Das Deckband
//
// Zwei Haken, und beide zeigen nach draussen. Das Band schickt über dieselbe
// Verbindung und holt sich seine Nummern aus demselben Zähler wie alles andere auf
// dieser Seite.
ruesteDecks({
  sende: (befehl) => sendeAnEngine?.(befehl),
  naechsteId: () => naechsteId++,
});

// Die Piano-Roll — der Detail-Editor unter der Zeitachse.
//
// Dieselbe Nummernfolge wie alles andere auf dieser Seite, aus demselben Grund wie
// beim Deckband.
ruestePianoRoll({
  musterVorhoeren:(w,name)=>dateivorschau.starten(id=>musterVorhoeren(id,w.projekt,w.ziel,w.editRevision,w.bereich),name),
  vorhoerStopp:()=>dateivorschau.stoppen(),
  projektName,
  token,
  neueId: () => naechsteId++,
  // Die Rolle reicht ihre Adresse als drittes Argument weiter: ohne seqDeck spielt
  // das globale Muster, mit seqDeck das des Decks.
  zeitlinieAn: (id, projekt, wahl) => sendeAnEngine?.(seqZeitlinieAktivieren(id, projekt, wahl ?? {})),
  zeitlinieAus: (id, seqDeck) => sendeAnEngine?.(seqZeitlinieStopp(id, seqDeck ?? null)),
  // Der Ausweis der Fläche und der gemeinsame Weg eines Schrittes der Historie: Wer die Datei
  // schreibt, ohne die Fläche zu ändern, quittiert seine Revision; wer zurücknimmt, fährt über
  // `verlaufFahren`, das die Fläche danach neu lädt.
  beginneTat,
  quittiereTat,
  verlaufFahren,
  fassungAlsKopie: bieteFassungAlsKopieAn,
  // Die Rolle hat Noten bekommen oder gesichert: Der Projektkopf nennt offene Noten neben dem Stand der Fläche.
  standGeaendert: () => projektKopfAuffrischen(),
  // Die Quelle fuer „Aus Audio…" Der Pfad des zuerst gewaehlten Clips, sonst
  // null.
  quellePfad: () => modell.clips.find((c) => c.id === ersterGewaehlter())?.pfad ?? null,
});

const ebenenStand=()=>({...projektStand(),ungesichert:projektUngesichert(),rolleUngesichert:pianoRollUngesichert(),konflikt:projektKonflikt()});
async function ebenenTat(body,revision){
  const basis={...ebenenStand(),revision};ebeneTatPruefen(basis,ebenenStand());
  return reiheFuer(basis.name).lauf(async lauf=>{
    ebeneTatPruefen(basis,ebenenStand());const ausweis=beginneTat(basis.name);if(!ausweis)throw Error('Die Fläche ist nicht gesichert.');
    await sitzungAbwarten();if(!lauf.gilt())throw Error('Die Sitzung wurde gewechselt.');ebeneTatPruefen(basis,ebenenStand());
    lauf.erwartet=revision;const frage=beginneTatFrage(basis.name);
    const r=await fetch(abschnittAdresse(basis.name,revision,'bearbeitung'),{method:'PUT',headers:{'content-type':'application/json'},body:JSON.stringify(body),signal:lauf.signal});
    if(!lauf.gilt())throw Error('Die Tat wurde überholt; den gesicherten Stand neu lesen.');const text=await r.text();
    if(!lauf.gilt())throw Error('Die Tat wurde überholt; den gesicherten Stand neu lesen.');
    let d;try{d=JSON.parse(text);}catch{}
    if(!r.ok)throw Error((typeof d?.message==='string'&&d.message)||text||'Die Engine hat die Tat abgelehnt (HTTP '+r.status+').');
    if(!d||typeof d!=='object'||Array.isArray(d))throw Error('Die Engine lieferte keine lesbare Bestätigung.');
    meldeTatAntwort(text,basis.name,frage);
    const geladen=await ladeFlaecheNeu(basis.name,'Abschnitt bearbeiten',ausweis,{behalteAuswahl:true,behalteBahnen:true,meldeErfolg:false});
    if(!geladen)throw Error('Die Tat ist gespeichert. Die inzwischen bearbeitete Fläche wurde behalten; vor der nächsten Tat neu abgleichen.');
    await pianoRollNeuLesen();return {...d,ok:true};
  });
}
ruesteEbenen({
  // Das Feld der Abschnitte steht im Inspektor und hat eine Kennung; es ist kein Kind der Klappe.
  wurzel:document.getElementById('schnitt-abschnitte-feld'),stand:ebenenStand,
  lesen:ebeneLesen,
  tat:ebenenTat,notenOeffnen:pianoRollQuelleOeffnen,verlauf:tat=>verlaufFahren(tat,{entwurf:()=>pianoRollUngesichert()}),
  // Die Musterkachel der Zeitachse oeffnet die Tafel an ihrer Ebene.
  merken:(tafel)=>{ebenenTafel=tafel;},
});

// ── Die Automationsbahn und der Freeze-Knopf
//
// Zehn Haken und kein Import in die Gegenrichtung — dieselbe Arbeitsteilung
// wie bei den Projekten und der Piano-Roll.
ruesteAutomation({
  projektName,
  projektUngesichert,
  // Der Stand der Fläche für das Einfrieren: beim Klick gebunden, bei der Ankunft geprüft.
  projektStand,
  // Was die Fläche an Spur `i` hält — sichtbare und durchgereichte Clips: Beim Einfrieren muss die
  // Spur, aus der gerendert wird, dieselbe sein wie die, an die der Stem geschrieben wird.
  spurInhalt: (i) => [...modell.clips, ...(Array.isArray(modell.durchgereicht) ? modell.durchgereicht : [])]
    .filter((c) => c.spur === i)
    .map((c) => ({ pfad: c.pfad, startTakt: c.startTakt, laengeTakte: c.laengeTakte })),
  // Alles, was die Spur klingen lässt: Quelle, Quelloffset, Pegel, Tonhöhe, Polarität, Zeitlage, Blenden,
  // Tempoangleich und die Verarbeitung der Spur.
  spurSchnappschuss: (i) => spurSchnappschuss(modell, i),
  // Clips, die die Fläche hält, aber nicht zeigt: Die Engine nähme sie mit den Originalen aus dem Klang — das Einfrieren
  // sagt dann vor dem Schreiben ab, auch wenn `nutzlast()` die klingenden unter ihnen mitträgt (der Stem aus unsichtbaren Clips
  // ist nicht belegt).
  spurNichtDargestellt: (i) => spurNichtDargestellt(modell, i),
  beginneTat,
  quittiereTat,
  // Der gemeinsame Weg eines Schrittes der Engine-Historie.
  verlaufFahren,
  fassungAlsKopie: bieteFassungAlsKopieAn,
  token,
  taktBreite,
  // Gerastet wird an denselben Magneten wie ein Clip.
  rasteTakt: (roh) => raste(roh, rasterStufe(magnete) || RASTER_FEIN),
  melde: (satz) => { standZeile.hinweis = satz; },
  neuZeichnen: () => { zeichne(); },
  // Eine geänderte Bahn ändert den Klang: Der Abspielkopf bekommt die Werte neu — `nutzlast()` trägt die Fahrt, und
  // `werteSchicken()` schickt `spuren[]` vollständig. Gebündelt auf 80 ms wie jede Änderung.
  bahnGeaendert: () => { if (!haendeLive()) nachziehen(); },
  // Wo der Kopf steht: Die Hand beginnt ihre Strecke dort, aus dem letzten Statusbericht — über die Uhr der Hand, die am
  // Ende der Fläche hält und zwischen zwei bestätigten Berichten nicht zurückfällt.
  kopfTakt: () => handUhrTakt(),
  // Die Schleife der Engine (in Takten) — für den Rücksprung im Take: bis zur Naht wird aufgezeichnet.
  schleife: () => loop.ziel,
  // Einfrieren und Auftauen: Die Clips der Spur sind danach andere, die gewählte Spur ist dieselbe (`behalteSpur`).
  flaecheNeuLaden: (name, wort, tat) => ladeFlaecheNeu(name, wort, tat, { behalteSpur: true }),
  // Der Stem fuer das Einfrieren. Kein zweiter Renderweg: derselbe Befehl wie
  // die Exportkarte, nur mit `stems` und ohne Bereich.
  rendernStems: (spurNr, basis) => {
    if (!sendeAnEngine) return null;
    let klangFelder;
    try { klangFelder = klangStandFelder(basis); }
    catch (e) { standZeile.hinweis = e.message; return null; }
    if (!modell.clips.length && !klangFelder.kanonisch) return null;
    const jetzt = new Date();
    const zwei = (z) => String(z).padStart(2, '0');
    const name = `frost-spur${spurNr + 1}-${jetzt.getFullYear()}${zwei(jetzt.getMonth() + 1)}`
      + `${zwei(jetzt.getDate())}-${zwei(jetzt.getHours())}${zwei(jetzt.getMinutes())}`
      + `${zwei(jetzt.getSeconds())}`;
    const { clips, spuren } = nutzlast(true);
    const id = naechsteId++;
    if (!sendeAnEngine({...schnittRendern(
      id, name, modell.tempo, clips, spuren, modell.masterDb, { stems: true, fahne: true },
    ), ...klangFelder, ...(modell.tempoKarte ? {tempoKarte:modell.tempoKarte} : {})})) return null;
    return id;
  },
});

// Der Sendeweg des Vorhoerens. Die Rolle baut ihre beiden Befehle selbst
// (`seqNoteAn` und `seqNoteAus` aus `protocol.js`); hierher gehoert nur die
// Leitung.
pianoRollSendeweg((befehl) => sendeAnEngine?.(befehl));

// ── Klangstellen präzise ausschneiden
//
// Drei Werkzeuge, eine Klappe, ein gewählter Clip.
//
// Vorschlagen fragt `/schnitt-slices` nach den Einsätzen der Quelle und legt sie
// als Marken auf die Fläche, Übernehmen teilt den Clip an allen Marken darin, und
// das dritte macht aus den Einsätzen ein Sequenzermuster.

/** Die Griffe der Klappe. Alle stehen fest in `schnitt.html`. */
const sliceEl = {
  klappe: document.getElementById('schnitt-slices'),
  empf: document.getElementById('schnitt-slice-empf'),
  abstand: document.getElementById('schnitt-slice-abstand'),
  nullrasten: document.getElementById('schnitt-slice-null'),
  vorschlagen: document.getElementById('schnitt-slice-vorschlagen'),
  uebernehmen: document.getElementById('schnitt-slice-uebernehmen'),
  stimme: document.getElementById('schnitt-slice-stimme'),
  slot: document.getElementById('schnitt-slice-slot'),
  pattern: document.getElementById('schnitt-slice-pattern'),
  ab: document.getElementById('schnitt-ausschnitt-ab'),
  dauer: document.getElementById('schnitt-ausschnitt-dauer'),
  vorhoeren: document.getElementById('schnitt-ausschnitt-vorhoeren'),
  naht: document.getElementById('schnitt-ausschnitt-naht'),
  crossfade: document.getElementById('schnitt-ausschnitt-crossfade'),
  stand: document.getElementById('schnitt-slices-stand'),
};

/** Empfindlichkeit, Mindestabstand, Nulldurchgang — im `localStorage`. */
let sliceWahl = leseSliceWahl();

/**
 * Die Einsätze gehören der Datei; welcher Clip sie zeigt, ist eine Frage
 * der Fläche. Wer denselben Track zweimal liegen hat, fragt damit nur
 * einmal.
 *
 * @type {{pfad:string, einsaetze:number[], muster:boolean[]|null,
 * abtastrate:number, fensterS:number, gekuerzt:boolean}|null}
 */
let sliceVorschlag = null;

/** Läuft gerade eine Anfrage? Gegen den doppelten Klick. */
let sliceLaeuft = false;

/**
 * Wie lang eine Überblendung wird, wenn keine Einblende gesetzt ist — 20 ms bei jedem Tempo.
 *
 * Und `beruehrungMinTakte(tempo)` ist der Boden darunter (zehn Millisekunden): Weniger liest
 * das Modell als verrutschten Zug und weist es ab.
 */
const CROSSFADE_VORGABE_S = 0.020;

const NAHT_VORLAUF_S = 0.25;

/** Wie viele Frames um eine Stelle herum nach einem Nulldurchgang gesucht wird. */
const NULL_FENSTER_FRAMES = 512;

/** Der eine Clip, den die Klappe meint — der Anker der Auswahl. */
function sliceClip() {
  return modell.clips.find((k) => k.id === ersterGewaehlter()) || null;
}

/** Sekunden je Takt beim Projekttempo — die eine Umrechnung, aus dem Modell. */
function sekundenJeTakt() {
  return takteInSekunden(1, modell);
}

/** Schreibt die Zeile unten in der Klappe. */
function sliceStand(text) {
  if (sliceEl.stand) sliceEl.stand.textContent = text;
}

/**
 * Setzt die Felder auf den gewählten Clip — oder sperrt sie.
 *
 * Gesperrt und nicht versteckt, anders als bei den Blendenfeldern im
 * Band: Die Klappe ist zu, solange niemand sie öffnet, und was darin steht,
 * verdrängt nichts. Ein Feld, das erscheint und verschwindet, wäre in einem
 * Kasten, den man ausdrücklich aufgemacht hat, die grössere Überraschung.
 */
function zeigeSliceFelder() {
  sampleTransfer?.aktualisiere();
  warpMarkerEditor?.aktualisiere();
  if (!sliceEl.klappe) return;
  const c = sliceClip();
  const hat = Boolean(c);
  for (const k of ['vorschlagen', 'uebernehmen', 'ab', 'dauer', 'vorhoeren', 'naht', 'crossfade']) {
    if (sliceEl[k]) sliceEl[k].disabled = !hat || sliceLaeuft;
  }
  if (sliceEl.pattern) {
    sliceEl.pattern.disabled = !sliceVorschlag || !sliceVorschlag.muster || sliceLaeuft;
  }
  if (!hat) {
    if (sliceEl.ab) sliceEl.ab.value = '';
    if (sliceEl.dauer) sliceEl.dauer.value = '';
    sliceStand('Kein Clip gewählt');
    return;
  }
  const ab = Number(c.quelleStartS) || 0;
  const dauer = clipQuelleSpanneS(c, modell);
  if (sliceEl.ab) sliceEl.ab.value = warpKontextVon(c) ? String(ab) : ab.toFixed(6);
  if (sliceEl.dauer) sliceEl.dauer.value = warpKontextVon(c) ? String(dauer) : dauer.toFixed(6);
  // Die Samplenummer steht dabei, weil sie die Frage beantwortet, die man bei
  // einem Schnitt wirklich hat. Eine Sekunde mit sechs Nachkommastellen ist auf 48
  // Samples genau; die Nummer ist es auf eines.
  const rate = sliceVorschlag?.abtastrate || kopf.rate;
  const nr = rate > 0
    ? ` · #${Math.round(ab * rate)} … #${Math.round((ab + dauer) * rate)}`
    : '';
  sliceStand(`${clipAnzeigeName(c)}: ab ${ab.toFixed(3)} s, ${dauer.toFixed(3)} s lang${nr}`);
}

/** Übernimmt die drei Einstellungen aus den Griffen in den Speicher. */
function sliceWahlLesen() {
  sliceWahl = {
    empfindlichkeit: sliceEl.empf ? Number(sliceEl.empf.value) / 100 : sliceWahl.empfindlichkeit,
    abstandMs: sliceEl.abstand ? Number(sliceEl.abstand.value) : sliceWahl.abstandMs,
    nullrasten: sliceEl.nullrasten ? sliceEl.nullrasten.checked === true : sliceWahl.nullrasten,
  };
  schreibeSliceWahl(sliceWahl);
  // Zurueckgelesen, nicht angenommen — dieselbe Regel wie bei der Pegellinie.
  // Und die Ansage des Reglers wird dabei mitgezogen.
  sliceWahl = leseSliceWahl();
  zeigeSliceWahl();
}

/** Und zurück: die gespeicherte Einstellung in die Griffe. */
function zeigeSliceWahl() {
  if (sliceEl.empf) {
    sliceEl.empf.value = String(Math.round(sliceWahl.empfindlichkeit * 100));
    // Der Screenreader soll „50 %" sagen, nicht „50". Ohne
    // `aria-valuetext` liest er die nackte Zahl vor — dieselbe Regel wie
    // beim Spurfader und beim Isolator.
    sliceEl.empf.setAttribute('aria-valuetext',
      `${Math.round(sliceWahl.empfindlichkeit * 100)} %`);
  }
  if (sliceEl.abstand) sliceEl.abstand.value = String(sliceWahl.abstandMs);
  if (sliceEl.nullrasten) sliceEl.nullrasten.checked = sliceWahl.nullrasten === true;
}

/**
 * Der nächste Nulldurchgang zu einer Quellstelle — oder sie selbst.
 *
 * Ein kleines Fenster und nicht die ganze Datei. `/wellen-samples` liefert bis
 * zu 65.536 Frames; gebraucht werden hier ein paar hundert um die Stelle herum.
 */
async function aufNullRasten(pfad, quelleS, rate) {
  if (!(rate > 0)) return quelleS;
  const ziel = Math.round(quelleS * rate);
  const von = Math.max(0, ziel - NULL_FENSTER_FRAMES / 2);
  try {
    const antwort = await fetch(`/wellen-samples?pfad=${encodeURIComponent(pfad)}`
      + `&von_frame=${von}&anzahl=${NULL_FENSTER_FRAMES}`
      + `&token=${encodeURIComponent(token())}`);
    if (!antwort.ok) return quelleS;
    const s = liesSamples(await antwort.arrayBuffer());
    if (!s) return quelleS;
    const frame = nullDurchgang(s.werte, s.erstesFrame, ziel, NULL_FENSTER_FRAMES / 2);
    return frame === null ? quelleS : frame / rate;
  } catch {
    // Kein Netz, keine Datei: dann bleibt die Stelle, wo sie ist.
    return quelleS;
  }
}

/**
 * Holt die Einsätze der Quelle und legt sie als Marken auf die Fläche.
 *
 * Ein `aendere()` für alle Marken. Die Marken gehen einzeln ins Modell
 * (`markeSetzen` gibt jeweils ein neues zurück), aber gezeichnet und
 * gesichert wird einmal — und damit ist der ganze Vorschlag ein Schritt
 * im Verlauf.
 */
async function slicesVorschlagen() {
  const c = sliceClip();
  if (!c) { sliceStand('Erst einen Clip wählen'); return; }
  sliceLaeuft = true;
  zeigeSliceFelder();
  sliceStand('Sucht die Einsätze …');
  try {
    const antwort = await fetch(`/schnitt-slices?pfad=${encodeURIComponent(c.pfad)}`
      + `&empfindlichkeit=${sliceWahl.empfindlichkeit}`
      + `&abstand_s=${sliceWahl.abstandMs / 1000}`
      + `&tempo=${modell.tempo}&schritte=${SEQ_SCHRITTE}`
      + `&token=${encodeURIComponent(token())}`);
    if (!antwort.ok) {
      sliceStand(`Keine Vorschläge: ${antwort.status} ${await antwort.text()}`);
      return;
    }
    const d = await antwort.json();
    sliceVorschlag = {
      pfad: c.pfad,
      einsaetze: Array.isArray(d.einsaetze) ? d.einsaetze : [],
      muster: Array.isArray(d.muster) ? d.muster : null,
      abtastrate: Number(d.abtastrate) || 0,
      fensterS: Number(d.fensterS) || 0,
      gekuerzt: d.gekuerzt === true,
    };
    let stellen = sliceVorschlag.einsaetze;
    if (sliceWahl.nullrasten) {
      // Der Reihe nach und nicht alle auf einmal.
      const gerastet = [];
      for (const s of stellen) {
        gerastet.push(await aufNullRasten(c.pfad, s, sliceVorschlag.abtastrate));
      }
      stellen = gerastet;
    }
    const rand = laengeMinTakte(modell.tempo);
    const takte = einsaetzeImClip(
      stellen, c, clipDehnung(c, modell), sekundenJeTakt(), rand, modell,
    );
    if (!takte.length) {
      sliceStand(sliceVorschlag.einsaetze.length
        ? `${sliceVorschlag.einsaetze.length} Einsätze in der Datei, aber keiner in diesem Clip`
        : 'Keine Einsätze gefunden — Empfindlichkeit höher stellen');
      return;
    }
    let neu = modell;
    let gesetzt = 0;
    for (const t of takte) {
      // `continue` und nicht `break`: `markeSetzen` lehnt auch dann ab, wenn
      // an dieser Stelle schon eine Marke steht - dann ist sie da, und der
      // naechste Einsatz ist davon unberuehrt.
      const versuch = markeSetzen(neu, raste(t, 0), `S${gesetzt + 1}`);
      if (!versuch) continue;
      neu = versuch;
      gesetzt += 1;
    }
    aendere(neu);
    zeigeAuswahl();
    // Nur sagen, was fehlt. Bei einer Datei unter dem Analysefenster ist
    // nichts gekuerzt, und ein Satz darueber waere eine Warnung ohne Anlass.
    const fenster = sliceVorschlag.gekuerzt
      ? ` (gerechnet über die ersten ${Math.round(sliceVorschlag.fensterS)} s)`
      : '';
    sliceStand(`${gesetzt} Marken gesetzt${fenster} — ziehen, umbenennen, dann Übernehmen`);
    standZeile.hinweis = `${gesetzt} Slice-Marken gesetzt`;
  } catch (fehler) {
    sliceStand(`Keine Vorschläge: ${fehler}`);
  } finally {
    sliceLaeuft = false;
    zeigeSliceFelder();
  }
}

/**
 * Teilt den gewählten Clip an allen Marken darin — ein Schritt.
 *
 * `clipTeilen` lässt dem linken Stück die alte Kennung und gibt dem rechten die
 * neue; geteilt wird deshalb von links nach rechts immer weiter am rechten
 * Stück.
 */
function slicesUebernehmen() {
  const c = sliceClip();
  if (!c) { sliceStand('Erst einen Clip wählen'); return; }
  const rand = laengeMinTakte(modell.tempo);
  const drin = (modell.marken ?? [])
    .map((k) => k.takt)
    .filter((t) => t > c.startTakt + rand && t < c.startTakt + c.laengeTakte - rand)
    .sort((a, b) => a - b);
  if (!drin.length) {
    sliceStand('Keine Marke in diesem Clip — erst Vorschlagen');
    return;
  }
  let neu = modell;
  let id = c.id;
  let geteilt = 0;
  const basis = `s${Date.now().toString(36)}`;
  for (const t of drin) {
    const neueId = `${basis}n${geteilt}`;
    const versuch = clipTeilen(neu, id, t, neueId, 0);
    if (!versuch) continue;
    neu = versuch;
    id = neueId;
    geteilt += 1;
  }
  if (!geteilt) {
    sliceStand(teilKlage(modell, c.id, drin[0]) || 'Hier lässt sich nicht teilen');
    return;
  }
  aendere(neu);
  zeigeAuswahl();
  const ausgelassen = drin.length - geteilt;
  const rest = ausgelassen > 0
    ? `; ${ausgelassen} Marke${ausgelassen === 1 ? '' : 'n'} ausgelassen (zu kurz oder in einer Blende)`
    : '';
  sliceStand(`${geteilt + 1} Slices aus "${clipAnzeigeName(c)}"${rest} — Strg+Z nimmt sie in einem Schritt zurück`);
  standZeile.hinweis = `${geteilt + 1} Slices${rest}`;
}

/**
 * Macht aus den vorgeschlagenen Einsätzen ein Sequenzermuster.
 *
 * Nur die Schritte, nicht der Klang. Welche Stimme wie klingt, steht im
 * Sequenzer; ein Befehl von hier, der ihr nebenbei eine Datei unterschiebt,
 * änderte etwas, wonach niemand gefragt hat.
 */
function slicesAlsPattern() {
  if (!sendeAnEngine) { sliceStand('Keine Verbindung zur Engine'); return; }
  const muster = sliceVorschlag?.muster;
  if (!Array.isArray(muster)) { sliceStand('Erst Vorschlagen — ohne Einsätze kein Muster'); return; }
  const stimme = sliceEl.stimme?.value ?? 'kick';
  const platz = Math.min(SEQ_SLOTS, Math.max(1, Number(sliceEl.slot?.value) || 1)) - 1;
  sendeAnEngine(seqSlot(naechsteId++, platz));
  sendeAnEngine(seqClear(naechsteId++, platz));
  let an = 0;
  for (let i = 0; i < muster.length && i < SEQ_SCHRITTE; i += 1) {
    if (!muster[i]) continue;
    sendeAnEngine(seqStep(naechsteId++, stimme, i, true));
    an += 1;
  }
  const name = SEQ_STIMMEN.find((s) => s.wert === stimme)?.name ?? stimme;
  sliceStand(`${an} Schritte auf ${name}, Platz ${platz + 1} — der Klang der Stimme bleibt`);
  standZeile.hinweis = `Pattern: ${an} Schritte auf ${name}`;
}

/** Übernimmt die Quellstelle aus dem Zahlenfeld — auf Wunsch am Nulldurchgang. */
async function ausschnittAbUebernehmen() {
  const c = sliceClip();
  if (!c || !sliceEl.ab) return;
  const wunsch = Number(sliceEl.ab.value);
  if (!Number.isFinite(wunsch) || wunsch < 0) { zeigeSliceFelder(); return; }
  let ziel = wunsch;
  if (sliceWahl.nullrasten) {
    const rate = sliceVorschlag?.abtastrate || kopf.rate;
    ziel = await aufNullRasten(c.pfad, wunsch, rate);
  }
  const versuch = clipSlip(modell, c.id, ziel - (Number(c.quelleStartS) || 0));
  if (!versuch) { zeigeSliceFelder(); return; }
  aendere(versuch);
  zeigeAuswahl();
  const gerastet = Math.abs(ziel - wunsch) > 1e-9 ? ' (auf den Nulldurchgang gerastet)' : '';
  standZeile.hinweis = `Quelle ab ${ziel.toFixed(6)} s${gerastet}`;
}

/** Übernimmt die Dauer aus dem Zahlenfeld — in QUELLsekunden, wie daneben. */
function ausschnittDauerUebernehmen() {
  const c = sliceClip();
  if (!c || !sliceEl.dauer) return;
  const s = Number(sliceEl.dauer.value);
  const jt = sekundenJeTakt();
  if (!Number.isFinite(s) || s <= 0 || !(jt > 0)) { zeigeSliceFelder(); return; }
  // Die Umkehrung von `clipQuelleSpanneS` — eine Zeile, und sie steht hier,
  // weil das Modell nur die eine Richtung braucht.
  const laenge = warpTaktBeiQuelle(c,(c.quelleStartS||0)+s,modell,clipDehnung(c,modell));
  const versuch = clipKuerzen(modell, c.id, laenge, 0);
  if (!versuch) {
    standZeile.hinweis = 'So lang passt er nicht — dahinter liegt schon etwas';
    zeigeSliceFelder();
    return;
  }
  aendere(versuch);
  zeigeAuswahl();
  // Rückt die Kante an einen Nachbarn, steht das statt der Dauer da.
  standZeile.hinweis = kollisionsText(versuch) ?? `Dauer ${s.toFixed(6)} s`;
}

/**
 * Hört einen Bereich der Fläche vor — über die vorhandene Schleife.
 *
 * Kein neuer Befehl und kein zweiter Spielweg: `schnittTransport` kann springen,
 * schleifen und spielen. Was hier steht, ist die Reihenfolge — und die Absage,
 * wenn keine Fläche im Abspielkopf liegt (`schleifeSetzen` sagt sie selbst).
 */
function hoereBereich(vonTakt, bisTakt, was, satz = null) {
  // Die Takte zählen wie das Lineal: Das Lineal beginnt bei 1, das Modell bei 0.
  const wo = `Takt ${taktText(Math.max(0, vonTakt) + 1)} bis ${taktText(bisTakt + 1)}`;
  if (!flaecheLiegt()) {
    // Schon der erste Klick spielt nur den Bereich.
    kopf.schleifeOffen = { von: Math.max(0, vonTakt), bis: bisTakt, satz };
    flaecheLaden(Math.max(0, vonTakt), true);
    standZeile.hinweis = satz ?? `${was} — die Fläche wird geladen`;
    sliceStand(`${was}: ${wo}`);
    return;
  }
  schleifeSetzen(Math.max(0, vonTakt), bisTakt);
  transport('springen', Math.max(0, vonTakt));
  if (!kopf.laeuft) transport('play');
  sliceStand(`${was}: ${wo}`);
  if (satz) standZeile.hinweis = satz;
}

/** Nur den gewählten Clip hören. */
function ausschnittVorhoeren() {
  const c = sliceClip();
  if (!c) { sliceStand('Erst einen Clip wählen'); return; }
  hoereBereich(c.startTakt, c.startTakt + c.laengeTakte, 'Ausschnitt');
}

/**
 * Die Naht an der linken Kante hören — eine Viertelsekunde davor und danach.
 *
 * Die linke Kante und nicht die rechte, weil dort der Crossfade sitzt,
 * den der Knopf daneben legt: Man hört genau die Stelle, an der man gerade
 * gearbeitet hat.
 */
function nahtVorhoeren() {
  const c = sliceClip();
  if (!c) { sliceStand('Erst einen Clip wählen'); return; }
  const jt = sekundenJeTakt();
  if (!(jt > 0)) return;
  const mitte = sekundenAnTakt(c.startTakt,modell);
  hoereBereich(taktAnSekunde(mitte-NAHT_VORLAUF_S,modell), taktAnSekunde(mitte+NAHT_VORLAUF_S,modell), 'Naht');
}

/** Wie die Standzeile eine Naht nennt (`NAHT_KLASSEN` im Modell). */
const NAHT_WORT = { innen: 'nahtlos', getrennt: 'getrennt', crossfade: 'überblendet' };

/**
 * Hört den letzten Schnitt — S/T, nicht die Auswahl von jetzt.
 *
 * Genau die Naht und genau die Spurmenge: Der Bereich ist die Stelle des Schnitts, eine
 * Viertelsekunde davor und danach (`schnittHoerplan`), und die Standzeile nennt, auf welchen
 * Spuren dort eine Naht liegt und was für eine. Gespielt wird über die gewöhnliche Wiedergabe
 * (`hoereBereich` → die Schleife der Engine): dieselbe Kette, derselbe Pegel, dasselbe Routing wie
 * beim Abspielen der ganzen Fläche und beim Export — keine Sonderkette, die anders klingen könnte.
 */
function hoereSchnitt() {
  if (!letzterTeilschnitt) {
    standZeile.hinweis = 'Kein Schnitt zum Anhören — erst mit S oder T teilen';
    return;
  }
  const jt = sekundenJeTakt();
  if (!(jt > 0)) return;
  const plan = schnittHoerplan(modell, letzterTeilschnitt, NAHT_VORLAUF_S / jt);
  if (!plan) return;
  // Der Satz steht schon fest, bevor etwas spielt: Er sagt, welche Spuren hier eine Naht haben und was für eine — auch beim ersten
  // Hören, wenn die Fläche erst geladen wird (`hoereBereich` reicht ihn an die Schleife weiter).
  const wo = `Takt ${taktText(plan.stelle + 1)} ± ${Math.round(NAHT_VORLAUF_S * 1000)} ms`;
  let satz;
  if (!plan.naehte.length) {
    satz = `Schnitt hören: ${wo} — dort liegt keine Naht mehr (zurückgenommen oder gelöscht): `
      + 'so klingt es ohne den Schnitt';
  } else {
    const spurText = (liste) => {
      const spuren = [...new Set(liste)].sort((a, b) => a - b).map((s) => s + 1);
      return spuren.length === 1 ? `Spur ${spuren[0]}` : `Spuren ${spuren.join(', ')}`;
    };
    const klassen = [...new Set(plan.naehte.map((n) => n.klasse))];
    const je = klassen
      .map((k) => `${spurText(plan.naehte.filter((n) => n.klasse === k).map((n) => n.spur))}: ${NAHT_WORT[k] ?? k}`)
      .join(' · ');
    satz = `Schnitt hören: ${wo} — ${je}`;
  }
  const mitte = sekundenAnTakt(plan.stelle,modell);
  hoereBereich(taktAnSekunde(Math.max(0,mitte-NAHT_VORLAUF_S),modell), taktAnSekunde(mitte+NAHT_VORLAUF_S,modell), 'Schnitt', satz);
}

/**
 * Lässt den Vorgänger in den gewählten Clip hineinreichen — daraus wird die
 * Überblendung.
 *
 * Der Knopf stellt eine Lage her — die Form kommt aus der Kurvenwahl, die
 * im Band schon steht.
 *
 * Der Vorgänger wird länger, der gewählte Clip rührt sich nicht.
 */
function crossfadeLegen() {
  const c = sliceClip();
  if (!c) { sliceStand('Erst einen Clip wählen'); return; }
  const jt = sekundenJeTakt();
  if (!(jt > 0)) return;
  const vor = modell.clips
    .filter((k) => k.spur === c.spur && k.startTakt < c.startTakt)
    .sort((a, b) => a.startTakt - b.startTakt)
    .pop();
  if (!vor) {
    sliceStand('Kein Vorgänger auf dieser Spur — eine Überblendung braucht zwei Clips');
    return;
  }
  const laenge = Math.max(
    beruehrungMinTakte(modell.tempo),
    Number(c.einblendTakte) > 0 ? Number(c.einblendTakte) : sekundenSpanneTakte(c.startTakt,CROSSFADE_VORGABE_S,modell),
  );
  // Wo der Vorgänger heute endet, und wie weit er hineinreichen soll.
  const schonDrin = vor.startTakt + vor.laengeTakte - c.startTakt;
  const neueLaenge = raste(vor.laengeTakte + (laenge - Math.max(0, schonDrin)), 0);
  const versuch = clipKuerzen(modell, vor.id, neueLaenge, 0);
  if (!versuch) {
    // Die Zahlen dazu, nicht nur die Absage. Höchstens die halbe Länge beider darf
    // überlappen — bei zwei kurzen Slices ist das die Grenze, an die man hier stösst.
    sliceStand(`${(laenge * jt * 1000).toFixed(0)} ms Überblendung passen nicht `
      + `zwischen "${clipAnzeigeName(vor)}" (${(vor.laengeTakte * jt * 1000).toFixed(0)} ms) `
      + `und "${clipAnzeigeName(c)}" (${(c.laengeTakte * jt * 1000).toFixed(0)} ms)`);
    return;
  }
  aendere(versuch);
  zeigeAuswahl();
  const form = blendeKurven.ein?.value || KURVE_AUTO;
  const wort = form === KURVE_AUTO ? 'gleiche Leistung (automatisch)' : form;
  sliceStand(`Überblendung ${(laenge * jt * 1000).toFixed(0)} ms, Form: ${wort}`);
  standZeile.hinweis = `Crossfade ${(laenge * jt * 1000).toFixed(0)} ms aus "${clipAnzeigeName(vor)}"`;
}

// Die Stimmenliste kommt aus `protocol.js` — eine zweite Liste hier wäre
// eine zweite Wahrheit über die Stimmen des Sequenzers.
if (sliceEl.stimme) {
  for (const s of SEQ_STIMMEN) {
    const o = document.createElement('option');
    o.value = s.wert;
    o.textContent = s.name;
    sliceEl.stimme.append(o);
  }
}

zeigeSliceWahl();
for (const griff of [sliceEl.empf, sliceEl.abstand, sliceEl.nullrasten]) {
  griff?.addEventListener('change', sliceWahlLesen);
}
sliceEl.vorschlagen?.addEventListener('click', slicesVorschlagen);
sliceEl.uebernehmen?.addEventListener('click', slicesUebernehmen);
sliceEl.pattern?.addEventListener('click', slicesAlsPattern);
// `change` und nicht `input` — dieselbe Begründung wie beim Tempofeld:
// Wer „1,25" tippt, tippt unterwegs „1"; auf `input` liefe der Clip zweimal
// auf eine Stelle, die niemand gemeint hat.
sliceEl.ab?.addEventListener('change', ausschnittAbUebernehmen);
sliceEl.dauer?.addEventListener('change', ausschnittDauerUebernehmen);
sliceEl.vorhoeren?.addEventListener('click', ausschnittVorhoeren);
sliceEl.naht?.addEventListener('click', nahtVorhoeren);
sliceEl.crossfade?.addEventListener('click', crossfadeLegen);
warpMarkerEditor = ruesteWarpMarker({
  wurzel: document.getElementById('schnitt-slices-feld'),
  zustand: () => ({ modell, ids:[...gewaehlt], projekt:projektName() }), token,
  uebernehmen:(id,clip)=>{const neu=clipSetzen(modell,{...clip,id});if(!neu)throw Error('Die Markeränderung passt nicht in das aktuelle Clipmodell.');aendere(neu);},
  verlauf:async tat=>{if(tat==='rueckgaengig')await rueckgaengigEins();else await wiederholenEins();},
});
sampleTransfer = ruesteSampleTransfer({
  wurzel: document.getElementById('schnitt-slices-feld'),
  zustand: () => ({ modell, ids: [...gewaehlt], projekt: projektName() }),
  sende: befehl => sendeAnEngine?.(befehl), neueId: () => naechsteId++, anordnen: klappenInsBild,
});
zeigeSliceFelder();

// ── Erscheinungsbild: dunkel oder hell
//
// Derselbe Schluessel wie die Hauptseite. `hades-thema` steht schon in `index.js`;
// ein zweiter Schluessel fuer dasselbe Erscheinungsbild waere eine zweite Wahrheit
// darueber — wer im Pult auf hell stellt und den Schnitt oeffnet, saehe wieder
// dunkel.
const themaKnopf = document.getElementById('schnitt-thema-knopf');
const themaWort = document.getElementById('schnitt-thema-wort');

/**
 * @param {boolean} hell
 * @param {boolean} merken
 */
function setzeThema(hell, merken = true) {
  if (hell) {
    document.documentElement.dataset.thema = 'hell';
  } else {
    delete document.documentElement.dataset.thema;
  }
  // Der Knopf nennt das Ziel, nicht den Zustand: Wer hell sieht, klickt auf
  // „Dunkel“. Deshalb auch kein `aria-pressed` — siehe schnitt.html.
  const ziel = hell ? 'Dunkel' : 'Hell';
  if (themaWort) themaWort.textContent = ziel;
  if (themaKnopf) {
    const satz = 'Zu ' + (hell ? 'dunklem' : 'hellem') + ' Erscheinungsbild wechseln';
    themaKnopf.setAttribute('aria-label', satz);
    // Der `title` steht fest in `schnitt.html` („Hell oder dunkel“): Der Knopf ist ein Zeichen in der Kopfleiste,
    // dort verdeckt eine Sprechblase nichts.
  }
  if (!merken) return;
  try {
    localStorage.setItem('hades-thema', hell ? 'hell' : 'dunkel');
  } catch {
    // Privater Modus oder abgeschaltete Speicherung — kein Grund fuer einen
    // Fehler. Der naechste Start beginnt dann eben wieder dunkel.
  }
}

if (themaKnopf) {
  themaKnopf.addEventListener('click', () => {
    const hell = document.documentElement.dataset.thema !== 'hell';
    setzeThema(hell);
    // Und danach alles neu zeichnen — das ist der Unterschied zur
    // Hauptseite.
    //
    // Dort wird beim Themenwechsel nichts neu gezeichnet:
    // Die Wellenfarben kommen aus dem `--wf-*`-Namensraum und sind vom Thema
    // entkoppelt.
    zeichne();
  });
}

// Beschriftung an den Zustand angleichen, den das `<head>`-Skript gesetzt hat.
setzeThema(document.documentElement.dataset.thema === 'hell', false);

/**
 * Das Erscheinungsbild gilt für beide Fenster, sofort.
 *
 * `hades-thema` ist der einzige Schlüssel, den Schnitt und Hauptfenster
 * teilen. Eine Einstellung, die man zweimal machen muss, ist keine gemeinsame.
 */
window.addEventListener('storage', (e) => {
  if (e.key !== 'hades-thema') return;
  // `newValue === null` heisst: Der Schluessel ist geloescht. Dann gilt wieder die
  // Vorgabe, und die ist dunkel.
  setzeThema(e.newValue === 'hell', false);
  zeichne();
});

// ── Pegel, Lautheit und Form des Clips
//
// Vier Griffe an einem Clip, und keiner von ihnen wirkt still.
//
// Messen fragt `/schnitt-lautheit` nach Lautheit (BS.1770) und Spitze (dBTP) genau
// des Ausschnitts, den dieser Clip aus seiner Quelle nimmt — und bekommt zwei
// fertige Vorschläge zurück.

/** Das Lautheitsziel, mit dem die Klappe startet — siehe `pegel.rs`. */
const PEGEL_ZIEL_LUFS = -14;

/** Das Spitzenziel in dBTP. */
const PEGEL_ZIEL_DBTP = -1;

/** Baut eine Zeile „Beschriftung + Bedienelement" der Klappe. */
function pegelZeile(text, element, einheit) {
  const zeile = document.createElement('label');
  zeile.className = 'schnitt-pegel-zeile';
  const name = document.createElement('span');
  name.textContent = text;
  zeile.append(name, element);
  if (einheit) {
    const e = document.createElement('span');
    e.setAttribute('aria-hidden', 'true');
    e.textContent = einheit;
    zeile.append(e);
  }
  return zeile;
}

/** Ein Zahlenfeld der Klappe. */
function pegelZahl(id, wert, schritt, beschriftung) {
  const el = document.createElement('input');
  el.type = 'number';
  el.id = id;
  el.step = String(schritt);
  el.value = String(wert);
  el.setAttribute('aria-label', beschriftung);
  return el;
}

/** Ein Knopf der Klappe. */
function pegelKnopf(id, text, beschriftung) {
  const el = document.createElement('button');
  el.type = 'button';
  el.className = 'ansicht-knopf';
  el.id = id;
  el.textContent = text;
  el.setAttribute('aria-label', beschriftung);
  return el;
}

/** Eine Gruppe mit Überschrift. */
function pegelGruppe(titel, kinder) {
  const g = document.createElement('div');
  g.className = 'schnitt-pegel-gruppe';
  g.setAttribute('role', 'group');
  g.setAttribute('aria-label', titel);
  const name = document.createElement('span');
  name.className = 'eq-name';
  name.setAttribute('aria-hidden', 'true');
  name.textContent = titel;
  g.append(name, ...kinder);
  return g;
}

/**
 * Baut die Klappe und hängt sie neben die Slice-Klappe ins Werkzeugband.
 *
 * Gibt `null` zurück, wenn das Band nicht da ist — dann gibt es die Klappe
 * eben nicht, statt dass beim Laden etwas wirft und die ganze Fläche
 * stillsteht (ein Fehler beim Modulladen legt die
 * ganze Oberfläche lahm).
 */
function bauePegelKlappe() {
  const nachbar = document.getElementById('schnitt-slices');
  if (!nachbar || !nachbar.parentNode) return null;
  const klappe = document.createElement('details');
  klappe.className = 'schnitt-band-klappe schnitt-pegel';
  klappe.id = 'schnitt-pegel';
  const griff = document.createElement('summary');
  griff.className = 'schnitt-band-klappe-griff';
  griff.id = 'schnitt-pegel-griff';
  griff.textContent = 'Pegel';
  griff.setAttribute('aria-label', 'Pegel, Lautheit, Polarität, Zeitlage und Tonhöhe des gewählten Clips');
  const feld = document.createElement('div');
  // Fehlt der Inspektor, bleibt es das schwebende Feld der Klappe.
  const ort = document.getElementById('insp-pegel-ort');
  feld.className = ort ? 'insp-feld schnitt-pegel-feld' : 'schnitt-band-klappe-feld schnitt-pegel-feld';
  feld.id = 'schnitt-pegel-feld';

  const messen = pegelKnopf('schnitt-pegel-messen', 'Messen',
    'Lautheit und Spitze des gewählten Clips messen');
  const lufs = document.createElement('output');
  lufs.id = 'schnitt-pegel-lufs';
  lufs.textContent = '—';
  const dbtp = document.createElement('output');
  dbtp.id = 'schnitt-pegel-dbtp';
  dbtp.textContent = '—';
  const bereich = document.createElement('output');
  bereich.id = 'schnitt-pegel-bereich';
  bereich.textContent = '—';
  const messKnoepfe = document.createElement('div');
  messKnoepfe.className = 'schnitt-pegel-knoepfe';
  messKnoepfe.append(messen);

  const zielLufs = pegelZahl('schnitt-pegel-ziel-lufs', PEGEL_ZIEL_LUFS, 0.1,
    'Lautheitsziel in LUFS');
  const zielDbtp = pegelZahl('schnitt-pegel-ziel-dbtp', PEGEL_ZIEL_DBTP, 0.1,
    'Spitzenziel in dBTP');
  const nehmLufs = pegelKnopf('schnitt-pegel-nimm-lufs', 'Lautheit',
    'Den Lautheitsvorschlag auf den Clippegel legen');
  const nehmDbtp = pegelKnopf('schnitt-pegel-nimm-dbtp', 'Spitze',
    'Den Spitzenvorschlag auf den Clippegel legen');
  const zurueck = pegelKnopf('schnitt-pegel-zurueck', 'Rückgängig',
    'Den letzten Schritt am Projekt zurücknehmen');
  const zielKnoepfe = document.createElement('div');
  zielKnoepfe.className = 'schnitt-pegel-knoepfe';
  zielKnoepfe.append(nehmLufs, nehmDbtp, zurueck);

  const polaritaet = document.createElement('input');
  polaritaet.type = 'checkbox';
  polaritaet.id = 'schnitt-pegel-polaritaet';
  polaritaet.setAttribute('aria-label', 'Phase dieses Clips umkehren');
  const polZeile = document.createElement('label');
  polZeile.className = 'schnitt-pegel-zeile';
  const polText = document.createElement('span');
  polText.textContent = 'Polarität';
  polZeile.append(polText, polaritaet);

  const versatz = pegelZahl('schnitt-pegel-versatz', 0, 0.1,
    'Zeitlage dieses Clips in Millisekunden — positiv heisst später');
  // Der Knopf heisst, was er tut.
  const nehmVersatz = pegelKnopf('schnitt-pegel-nimm-versatz', 'Setzen',
    'Die Zeitlage auf den gewählten Clip legen');
  const formKnoepfe = document.createElement('div');
  formKnoepfe.className = 'schnitt-pegel-knoepfe';
  formKnoepfe.append(nehmVersatz);

  const halbtoene = pegelZahl('schnitt-pegel-halbtoene', 0, 0.01,
    'Tonhöhenversatz in Halbtönen');
  const modus = document.createElement('select');
  modus.id = 'schnitt-pegel-modus';
  modus.setAttribute('aria-label', 'Was der Tonhöhenversatz mit der Dauer macht');
  for (const [wert, text] of [['geschwindigkeit', 'Geschwindigkeit'], ['dauer', 'Dauer halten']]) {
    const o = document.createElement('option');
    o.value = wert;
    o.textContent = text;
    modus.append(o);
  }
  const nehmTon = pegelKnopf('schnitt-pegel-nimm-ton', 'Setzen',
    'Tonhöhe und Modus auf den gewählten Clip legen');
  // Rendern: Die gesetzte Tonhoehe wird eine abgeleitete Datei je Pfad,
  // Halbtoene und Modus, die Bounce und Abspielkopf lesen - darum koennen die beiden
  // nicht abweichen. Ohne gesetzte Tonhoehe sagt die Engine es als Satz in der
  // Standzeile.
  const rendern = pegelKnopf('schnitt-pegel-tonhoehe-rendern', 'Rendern',
    'Die gesetzte Tonhöhe in eine abgeleitete Datei rendern');
  const tonKnoepfe = document.createElement('div');
  tonKnoepfe.className = 'schnitt-pegel-knoepfe';
  tonKnoepfe.append(nehmTon, rendern);

  const stand = document.createElement('p');
  stand.className = 'schnitt-pegel-stand';
  stand.id = 'schnitt-pegel-stand';
  stand.setAttribute('role', 'status');
  stand.textContent = 'Kein Clip gewählt';

  feld.append(
    pegelGruppe('Messen', [
      pegelZeile('Lautheit', lufs),
      pegelZeile('Spitze', dbtp),
      pegelZeile('Bereich', bereich),
      messKnoepfe,
    ]),
    pegelGruppe('Ziel', [
      pegelZeile('Lautheit', zielLufs, 'LUFS'),
      pegelZeile('Spitze', zielDbtp, 'dBTP'),
      zielKnoepfe,
    ]),
    stand,
  );
  // Die Klappe steht in zwei Teilen. Messen und Ziel — die Lautheit — sind ein Abschnitt („Pegel messen“); Tonhöhe
  // und Form (Polarität, Zeitlage) stellen den Clip selbst und stehen in seiner Ansicht, neben Anfang, Länge und Pegel.
  const form = pegelGruppe('Form', [
    polZeile,
    pegelZeile('Zeitlage', versatz, 'ms'),
    formKnoepfe,
  ]);
  const tonhoehe = pegelGruppe('Tonhöhe', [
    pegelZeile('Halbtöne', halbtoene),
    pegelZeile('Modus', modus),
    tonKnoepfe,
  ]);
  const formOrt = document.getElementById('insp-form');
  let formStand = null;
  if (formOrt) {
    // Im Inspektor ist die Polarität ein Kipper wie Tempo-Angleich und Anker darunter — dasselbe Feld, dieselbe Kennung.
    polZeile.classList.add('insp-schalter');
    polaritaet.setAttribute('role', 'switch');
    // Die Antwort steht, wo gestellt wird. Die Zeile `stand` der Klappe liegt im Abschnitt „Pegel messen“ — und der ist zu, wenn
    // jemand in der Clip-Ansicht die Polarität kippt oder die Tonhöhe setzt.
    formStand = document.createElement('p');
    formStand.className = 'insp-form-stand';
    formStand.id = 'insp-form-stand';
    formStand.setAttribute('role', 'status');
    formOrt.append(tonhoehe, form, formStand);
  } else feld.insertBefore(tonhoehe, stand).before(form);
  // Der Griff bleibt im Band, das Feld zieht in den Abschnitt.
  klappe.append(griff);
  (ort ?? klappe).append(feld);
  nachbar.parentNode.insertBefore(klappe, nachbar.nextSibling);
  return {
    klappe, messen, lufs, dbtp, bereich, zielLufs, zielDbtp,
    nehmLufs, nehmDbtp, zurueck, polaritaet, versatz, nehmVersatz,
    halbtoene, modus, nehmTon, rendern, stand, formStand,
  };
}

const pegelEl = bauePegelKlappe();
// Die Klappe entsteht erst jetzt; ihr Abschnitt im Inspektor wird dazu verdrahtet.
ruesteAbschnitte();

let pegelMessung = null;

/** Läuft gerade eine Messung? Gegen den doppelten Klick. */
let pegelLaeuft = false;

/**
 * Was die Klappe zuletzt vom gewählten Clip übernommen hat: seine Kennung und
 * die vier Felder Polarität, Zeitlage, Halbtöne und Modus. Die Felder werden nur
 * nachgezogen, wenn sich das ändert — wer in „Zeitlage" tippt und noch nicht
 * übernommen hat, behält seine Zahl.
 */
let pegelSicht = '';

/** Schreibt die Zeile unten in der Klappe. */
function pegelStand(text) {
  if (pegelEl) pegelEl.stand.textContent = text;
}

/**
 * Die Antwort auf eine Tat an Tonhöhe oder Form: in der Klappe und unter den Feldern in der Clip-Ansicht des Inspektors. Der
 * Ruhetext der Klappe („noch nicht gemessen“) gehört nicht dorthin; ein anderer Clip leert die Zeile.
 */
function formAntwort(text) {
  pegelStand(text);
  if (pegelEl?.formStand) pegelEl.formStand.textContent = text;
}

/** Eine Zahl mit Vorzeichen und einer Nachkommastelle. */
function pegelZahlText(wert, einheit) {
  if (!Number.isFinite(wert)) return '—';
  return `${wert.toFixed(1)} ${einheit}`;
}

/**
 * Setzt die Klappe auf den gewählten Clip — oder sperrt sie.
 *
 * Gesperrt und nicht versteckt, dieselbe Regel wie in der
 * Slice-Klappe: Was man ausdrücklich aufgeklappt hat, soll nicht unter
 * einem verschwinden.
 */
function zeigePegelFelder() {
  if (!pegelEl) return;
  const c = modell.clips.find((k) => k.id === ersterGewaehlter()) || null;
  const hat = Boolean(c) && !pegelLaeuft;
  for (const k of ['messen', 'nehmLufs', 'nehmDbtp', 'polaritaet', 'versatz',
    'nehmVersatz', 'halbtoene', 'modus', 'nehmTon', 'rendern']) {
    pegelEl[k].disabled = !hat;
  }
  const gemessen = pegelMessung && pegelMessung.clip === (c ? c.id : null);
  pegelEl.nehmLufs.disabled = !hat || !gemessen || !pegelMessung.lautheit;
  pegelEl.nehmDbtp.disabled = !hat || !gemessen || !pegelMessung.spitze;
  pegelEl.zurueck.disabled = pegelLaeuft;
  // Die Klappe zeigt den Stand des gewählten Clips.
  const sicht = c
    ? `${c.id}|${c.polaritaet === true}|${c.versatzMs}|${c.tonhoeheHalbtoene}|${c.tonhoeheModus}`
    : '';
  if (sicht !== pegelSicht) {
    pegelSicht = sicht;
    if (pegelEl.formStand) pegelEl.formStand.textContent = '';
    if (c) {
      pegelEl.polaritaet.checked = c.polaritaet === true;
      pegelEl.versatz.value = String(c.versatzMs ?? 0);
      pegelEl.halbtoene.value = String(c.tonhoeheHalbtoene ?? 0);
      pegelEl.modus.value = c.tonhoeheModus === 'dauer' ? 'dauer' : 'geschwindigkeit';
    }
  }
  if (!c) {
    pegelEl.lufs.textContent = '—';
    pegelEl.dbtp.textContent = '—';
    pegelEl.bereich.textContent = '—';
    pegelStand('Kein Clip gewählt');
    return;
  }
  if (!gemessen) {
    pegelEl.lufs.textContent = '—';
    pegelEl.dbtp.textContent = '—';
    pegelEl.bereich.textContent = '—';
    // Deutsches Komma und der gespielte Pegel, bis +24 — über der Skala mit dem Hinweis.
    pegelStand(`${clipAnzeigeName(c)}: ${clipPegelText(c)} — noch nicht gemessen`);
  }
}

/**
 * Misst Lautheit und Spitze genau des Ausschnitts, den dieser Clip aus
 * seiner Quelle nimmt.
 *
 * Nicht die ganze Datei: Der Clip ist vier Takte aus einem Achtminüter, und
 * die Lautheit des Achtminüters sagt über diese vier Takte nichts.
 */
async function messePegel() {
  if (!pegelEl) return;
  const c = modell.clips.find((k) => k.id === ersterGewaehlter()) || null;
  if (!c) { pegelStand('Erst einen Clip wählen'); return; }
  pegelLaeuft = true;
  zeigePegelFelder();
  pegelStand('Misst …');
  const vonS = Number(c.quelleStartS) || 0;
  const bisS = vonS + clipQuelleSpanneS(c, modell);
  const ziel = (el, vorgabe) => {
    const w = Number(el.value);
    return Number.isFinite(w) ? w : vorgabe;
  };
  try {
    const antwort = await fetch(`/schnitt-lautheit?pfad=${encodeURIComponent(c.pfad)}`
      + `&von_s=${vonS}&bis_s=${bisS}`
      + `&ziel_lufs=${ziel(pegelEl.zielLufs, PEGEL_ZIEL_LUFS)}`
      + `&ziel_dbtp=${ziel(pegelEl.zielDbtp, PEGEL_ZIEL_DBTP)}`
      + `&token=${encodeURIComponent(token())}`);
    if (!antwort.ok) {
      pegelMessung = null;
      pegelStand(`Messen ging nicht: ${antwort.status}`);
      return;
    }
    const d = await antwort.json();
    pegelMessung = {
      clip: c.id,
      lautheit: d.lautheit || null,
      spitze: d.spitze || null,
      integriert: d.integriertLufs,
    };
    pegelEl.lufs.textContent = Number.isFinite(d.integriertLufs)
      ? pegelZahlText(d.integriertLufs, 'LUFS')
      : 'zu leise';
    pegelEl.dbtp.textContent = pegelZahlText(d.truePeakDbtp, 'dBTP');
    // Der Messbereich steht dabei. Eine Lautheitszahl ohne ihren
    // Abschnitt sagt nichts aus.
    pegelEl.bereich.textContent = `${d.vonS.toFixed(2)}–${d.bisS.toFixed(2)} s`;
    const satz = (v, einheit) => (v
      ? `${v.gemessen.toFixed(1)} → ${v.ziel.toFixed(1)} ${einheit}`
        + ` = ${v.aenderungDb >= 0 ? '+' : ''}${v.aenderungDb.toFixed(1)} dB`
        + (v.geklemmt ? ' (geklemmt)' : '')
      : '—');
    pegelStand(`Lautheit ${satz(d.lautheit, 'LUFS')} · Spitze ${satz(d.spitze, 'dBTP')}`
      + (d.gekuerzt ? ' · gemessen aus dem Analysefenster' : ''));
  } catch (fehler) {
    pegelMessung = null;
    pegelStand(`Messen ging nicht: ${fehler}`);
  } finally {
    pegelLaeuft = false;
    zeigePegelFelder();
  }
}

/**
 * Schickt eine Pegeltat an die Engine — über denselben Weg wie die Strukturtaten.
 *
 * `abschnittTat` holt die Revision, schickt, lädt die Fläche neu und
 * schreibt eine Meldung in die Standzeile. Hier kommt nur noch die eine
 * Zeile dazu, die in der Klappe stehen soll.
 */
async function pegelTat(rumpf, wort) {
  const c = modell.clips.find((k) => k.id === ersterGewaehlter()) || null;
  if (!c) { formAntwort('Erst einen Clip wählen'); return; }
  pegelLaeuft = true;
  zeigePegelFelder();
  formAntwort(`${wort} …`);
  // Der Clip bleibt gewählt: Eine Pegeltat ändert Felder dieses Clips und ersetzt keinen.
  //
  // Die Antwort ist der Satz der Tat, keine Vermutung.
  const vorher = standZeile.nr;
  await abschnittTat({ ...rumpf, clip: c.id }, wort, { behalteAuswahl: true, meldeErfolg: false });
  const absage = standZeile.nr === vorher ? null : standZeile.letzter;
  pegelLaeuft = false;
  pegelMessung = null;
  // Und die Felder zeigen wieder das Modell: Ging die Tat nicht, springt der
  // Haken auf das zurück, was das Dokument hält, statt ein Ergebnis zu behaupten.
  pegelSicht = '';
  zeigePegelFelder();
  if (absage !== null) {
    formAntwort(absage);
    return;
  }
  const satz = pegelErfolgSatz(rumpf.tat, wort, modell.clips.find((k) => k.id === c.id) ?? null);
  standZeile.hinweis = satz;
  formAntwort(satz);
}

/** Eine Zahl mit Vorzeichen und deutschem Komma: „+2“, „−1,5“, „0“. */
function vorzeichenText(zahl) {
  const n = Number(zahl) || 0;
  const betrag = String(Math.abs(n)).replace('.', ',');
  return n > 0 ? `+${betrag}` : (n < 0 ? `−${betrag}` : '0');
}

function pegelErfolgSatz(tat, wort, c) {
  if (!c) return `${wort} übernommen`;
  if (tat === 'polaritaet') return c.polaritaet === true ? 'Polarität gedreht' : 'Polarität wieder normal';
  if (tat === 'zeitlage') return `Zeitlage ${vorzeichenText(c.versatzMs ?? 0)} ms`;
  if (tat === 'tonhoehe') {
    const art = c.tonhoeheModus === 'dauer' ? 'die Dauer bleibt' : 'mit der Geschwindigkeit';
    return `Tonhöhe ${vorzeichenText(c.tonhoeheHalbtoene ?? 0)} Halbtöne, ${art} — „Rendern“ macht sie hörbar`;
  }
  if (tat === 'tonhoeheRendern') return `Tonhöhe ${vorzeichenText(c.tonhoeheHalbtoene ?? 0)} Halbtöne gerendert`;
  if (tat === 'pegel') return `${wort} übernommen: Pegel ${clipPegelText(c)}`;
  return `${wort} übernommen`;
}

if (pegelEl) {
  pegelEl.messen.addEventListener('click', () => { messePegel(); });
  pegelEl.nehmLufs.addEventListener('click', () => {
    if (!pegelMessung || !pegelMessung.lautheit) return;
    pegelTat({ tat: 'pegel', aenderungDb: pegelMessung.lautheit.aenderungDb }, 'Lautheitsziel');
  });
  pegelEl.nehmDbtp.addEventListener('click', () => {
    if (!pegelMessung || !pegelMessung.spitze) return;
    pegelTat({ tat: 'pegel', aenderungDb: pegelMessung.spitze.aenderungDb }, 'Spitzenziel');
  });
  pegelEl.polaritaet.addEventListener('change', () => {
    pegelTat({ tat: 'polaritaet', umgekehrt: pegelEl.polaritaet.checked === true }, 'Polarität');
  });
  pegelEl.nehmVersatz.addEventListener('click', () => {
    pegelTat({ tat: 'zeitlage', versatzMs: Number(pegelEl.versatz.value) || 0 }, 'Zeitlage');
  });
  pegelEl.nehmTon.addEventListener('click', () => {
    pegelTat({
      tat: 'tonhoehe',
      halbtoene: Number(pegelEl.halbtoene.value) || 0,
      modus: pegelEl.modus.value,
    }, 'Tonhöhe');
  });
  pegelEl.rendern.addEventListener('click', () => {
    pegelTat({ tat: 'tonhoeheRendern' }, 'Tonhöhe rendern');
  });
  // Rückgängig geht an die Engine und nicht an den Verlauf der Fläche.
  // Was hier geschieht, steht im Dokument auf der Platte; der Verlauf des
  // Fensters weiss nichts davon (`verlaufLeeren` nach jeder Tat).
  pegelEl.zurueck.addEventListener('click', async () => {
    pegelLaeuft = true;
    zeigePegelFelder();
    // Ein Rückgängig wie jedes andere: Die Auswahl bleibt, soweit es ihre Clips noch gibt. Die Zeile der Klappe sagt, was die
    // Standzeile sagt.
    const vorher = standZeile.nr;
    await abschnittTat({ tat: 'rueckgaengig' }, 'Rückgängig', { behalteAuswahl: true });
    pegelLaeuft = false;
    pegelMessung = null;
    zeigePegelFelder();
    pegelStand(standZeile.nr === vorher ? 'Rückgängig: nichts gemeldet' : standZeile.letzter);
  });
  zeigePegelFelder();
}

// Die Einstellungsseite schreibt dieselben UI-Wahlen. Offene Schnittseiten wenden
// sie ueber ihre bestehenden Funktionen und Elemente an, ohne Neuladen.
window.addEventListener('storage', (ereignis) => {
  const definition = SCHNITT_FELDER.find(d => d.key === ereignis.key);
  if (!definition) return;
  const werte = leseSchnittWahl(definition, localStorage);
  const wert = werte.wert;
  const feldStellen = (id, neu, checkbox = false) => {
    const feld = document.getElementById(id);
    if (!feld) return;
    if (checkbox) {
      if (feld.checked === neu) return;
      feld.checked = neu;
    } else {
      if (feld.value === String(neu)) return;
      feld.value = String(neu);
    }
    feld.dispatchEvent(new Event('change', { bubbles: true }));
  };
  const klappen = (id, offen) => {
    const knopf = document.getElementById(id);
    if (knopf && (knopf.getAttribute('aria-expanded') === 'true') !== offen) knopf.click();
  };
  switch (definition.id) {
    case 'schnitt-raster': stelleRaster(leseMagnete()); break;
    case 'schnitt-nahansicht': feldStellen('schnitt-nahansicht', wert === 'an', true); break;
    case 'schnitt-vorlauf': feldStellen('schnitt-vorlauf', wert); break;
    case 'schnitt-mitlaufen': feldStellen('schnitt-mitlaufen', wert === 'an', true); break;
    case 'schnitt-kollision': feldStellen('schnitt-kollision', wert); break;
    case 'schnitt-taktweite': setzeTaktBreite(Number(wert), false); break;
    case 'schnitt-saeule': saeuleZeigen(wert === 'zu', false); break;
    case 'schnitt-inspektor': klappen('schnitt-inspektor-knopf', wert === 'auf'); break;
    case 'schnitt-decks': klappen('schnitt-decks-knopf', wert === 'auf'); break;
    case 'schnitt-spektrum': feldStellen('schnitt-spektrum-an', wert === 'an', true); break;
    case 'schnitt-pegelgitter': feldStellen('schnitt-pegelgitter', wert === 'an', true); break;
    case 'notenklappe': {
      const klappe = document.getElementById('piano-roll-griff')?.closest('details');
      if (klappe) klappe.open = wert === 'auf';
      break;
    }
    case 'schnitt-zeitformat': setzeZeitformat(wert, false); break;
    case 'schnitt-slices': sliceWahl = leseSliceWahl(); zeigeSliceWahl(); break;
    case 'notenansicht':
      pianoRollEinstellungen(werte);
      break;
  }
});
schnittKontextAnbieten(window, pianoRollEinstellungsStand);
// Eine Datei aus dem Explorer nimmt hier niemand an; ohne das öffnete der Browser sie in einem zweiten Fenster und spielte sie ab.
ruesteEinwurf();
