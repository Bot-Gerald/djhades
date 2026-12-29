// Die Lupe zuerst: Module werden in der Reihenfolge ihrer Importzeilen ausgewertet. Sie stellt
// die Breite der Seite und meldet ihren `resize`-Hörer an, bevor `panels.js` und alles Weitere
// geladen ist — `ordneDecks` und jeder andere Hörer rechnen dann schon mit der Breite, die bei
// 100 % gälte.
import { lupe } from './pult-lupe.js';
import { ruesteDeckEffektfolge } from './effektfolge-live.js';
import { pultTasteFinden, pultTasteLosgelassen, pultTastenHilfe } from './pult-befehle.js';
import { tasten } from './tasten-system.js';
import { BEND_HOECHSTENS_MS, bendTempo, deckAusZiel, erzeugeZiel } from './pult-ziel.js';
import {aufnahmeSchnittSender} from './aufnahme-schnitt.js';
import { aufnahmeAutostart } from './aufnahme-autostart.js';
const aufnahmeAuto = aufnahmeAutostart();
import { aufnahmeStempel, erstelleAufnahmeBestellung } from './aufnahme-bestellung.js';
const aufnahmeBestellung=erstelleAufnahmeBestellung();
import { mitEinerUhr } from './aufnahme-stille.js';
import { ruesteRekorder } from './rekorder.js';
import { vergleichAuftragPasst, vergleichSichtAus } from './vergleich-sitzung.js';
import { ruesteSeqArbeitsplatz } from './seq-arbeitsplatz.js';
import { stueckAmDeck } from './deck-studio.js';
import { hoertext } from './seq-hoerpegel.js';
import './anmeldungen.js';
import { aufnahmePasst, aufnahmeTitel, setzeAufnahmewahl } from './aufnahmewahl.js';
import { hoerKnopf, hoerStelle, ruesteDateiHoeren } from './datei-hoeren.js';
import { nimmtDateien, ruesteEinwurf } from './datei-einwurf.js';
import { dateiUmgebung, liesEin, ruesteDateiKnopf } from './datei-oeffnen.js';
import { ruesteSampleAuflegen } from './sample-auflegen.js';
import { kopieAdresse } from './export-ergebnis-stand.js';
import { angleichTrim, messeTitel } from './deck-angleichen.js';
let seqArbeitsplatz = null;
import { ruesteArbeitsbereich, istArbeitsbereichTaste, ARBEITSBEREICH_TASTE, lesePultlage, stellePultlageHer, studioAdresse, studioStand, studioNachNeuladen, studioNachNeustart, ORT_SCHLUESSEL } from './arbeitsbereich.js';
import { ruesteOrte, setzeOrte } from './orte.js';
import { schnittAdresse, schnittBeimLaden } from './ort-regeln.js';
import { leerlaufWartet } from './leerlauf.js';
import { tipptHier } from './tastenrecht.js';
import { erstelleSeqStimmwahl } from './seq-stimmwahl.js';
import { geraetPaar, startWarnung, tonWarnung } from './seq-tonwechsel.js';
const seqStimmwahl = erstelleSeqStimmwahl({
  lies: () => JSON.parse(localStorage.getItem('hades-seq-spur') || '{}'),
  schreibe: (spuren) => { try { localStorage.setItem('hades-seq-spur', JSON.stringify(spuren)); } catch { /* voll oder gesperrt */ } },
});
let seqStimmwahlMeldung = '';
import { ruesteStereoPruefung, stereoBild } from './stereo-pruefung.js';
import { geraeteSchluessel, gleicherEndpunkt, geraeteWahl, kennzeichneGeraeteOption, stelleGeraeteWunsch, geraeteProfilBild, zeichneEndpunktProfil } from './geraeteprofil.js';
import { wegBild, zeichneWeg, verlaufEinrichten, absageLage } from './technik-bild.js';
import { baueUebungsSchritte, UEBERGANG_SCHRITTE } from './uebung-einstieg.js';
import { faderStartNoetig } from './fader-start.js';
import { aktuelleWellenPalette, setzeWellenPalette, WELLEN_PALETTE_SCHLUESSEL } from './wellenpalette.js';
import { ruesteEinstellungsSeite } from './einstellungen-seite.js';
import { geraeteLage, geraeteZeile } from './einstellungen-geraete.js';
import { fuelleSymbole, symbol, SYMBOLE } from './symbole.js';
import { LoopBereichEditor } from './loop-bereich-editor.js';
import { TransferPlakette } from './deck-transferquelle.js';
import { ruesteEinstellungsHilfen } from './einstellungen-hilfen.js';
import { ruestePultDateien } from './pult-dateien.js';
import { RESET_BEREICHE, resetSchnappschuss, einstellungenZuruecksetzen, einstellungenWiederherstellen, erstelleEinstellungsSitzung } from './einstellungen-speicher.js';

// Speicherfehler erhalten die gewählten Werte nur für diese laufende Sitzung.
const einstellungsSitzung = erstelleEinstellungsSitzung(() => localStorage, ergebnis => {
  if (!ergebnis.ok) zeigeEinstellungsfehler(ergebnis.grund);
});
// Einstiegspunkt der Oberfläche: bündelt die Module und startet die Schleife.
//
// Muster: Nachrichten ändern nur den Zustand.

import { adressiereSeq, seqEditorStatus, deckSequenzerAktivieren } from './seq-adresse.js';
import {
  ALLE_DECKS,
  DECK_KUERZEL,
  VORGABE_KANAELE,
  deckListe,
  ANZAHL_HOTCUES,
  Deck,
  EqBand,
  HOTCUE_FARBEN,
  HOTCUE_SCHRIFT,
  LOOP_LAENGEN,
  PITCH_BEREICHE,
  SEQ_SCHRITTE,
  SEQ_STIMMEN,
  SEQ_MAX_STIMMEN,
  SEQ_VORGABE_STIMMEN,
  seqVoices,
  seqMaskBit,
  stimmwahl,
  CHOKE_GRUPPEN,
  Ereignis,
  Grenzen,
  Kurve,
  loadTrack,
  neueId,
  pause,
  ping,
  play,
  resetPeaks,
  seek,
  setCrossfader,
  setSyncMaster,
  setSyncDauer,
  syncTempo,
  syncPhase,
  beatJump,
  SPRUNGWEITEN,
  libRate,
  libColor,
  titelMarke,
  libTags,
  libSmart,
  tagsZerlegen,
  FARBEN,
  seqSlot,
  seqChainStep,
  seqChainLength,
  seqChoke,
  seqSpielweise,
  SPIELWEISEN,
  seqKlangParam,
  seqPresets,
  seqNoteAn,
  seqNoteAus,
  NOTE_MIN,
  NOTE_MAX,
  KLANG_REGLER,
  klangVorgabe,
  seqVoiceEq,
  seqVoiceFilter,
  seqVoiceSend,
  seqFx,
  seqFxArt,
  seqAutomation,
  setEffekt,
  FX_FAHNE_MAX,
  SEQ_SLOTS,
  setDeckGain,
  setDeckTrim,
  setDeckSend,
  setKanalEffekt,
  setEqKennlinie,
  setEqTrennung,
  clearHotcue,
  clearLoop,
  jumpHotcue,
  seqBpm,
  seqGain,
  setSatt,
  getSettings,
  setDevice,
  setPfl,
  setCueMix,
  setCuePegel,
  setCueDevice,
  setBoothPegel,
  setBoothDevice,
  setMicDevice,
  setMicMonitor,
  setMicGain,
  Aufnahmequelle,
  libScan,
  libAnalyse,
  libList,
  libPlaylist,
  libClean,
  seqStart,
  recStart,
  recStop,
  recMark,
  seqStop,
  setBeatloop,
  setLoop,
  setLoopNaht,
  setLoopFrames,
  setPitch,
  setKeylock,
  setSlip,
  setEq,
  setFilter,
  setFilterTyp,
  Filtertyp,
  setFreq,
  setHotcue,
  setGain,
  setMasterGain,
  setTempo,
  setDeckFolgtTempo,
  kopplungErreichbar,
  setKanaele,
  setXfadeSeite,
  seqAngleichen,
  XfadeSeite,
  stop,
  cue,
  testTon,
  unloadTrack,
  fehlerHandlung,
  PROTOKOLL_VERSION,
} from './protocol.js';
import { tonhoeheName as notenName } from './tonart.js';
import {
  TITELMARKE_TREFFER_PX, titelmarkeBei, titelmarkenMenueOeffnen as oeffneTitelmarkenMenue,
} from './titelmarke-menue.js';
// Welche Fassung hier wirklich läuft: Programmstand, Abgleich der geladenen
// Dateien gegen das Paket und der Text hinter „Diagnose kopieren“. Hier steht nur
// der Anschluss.
import {
  abgleich, abgleichAlarm, dateienKurz, dateienTitel, diagnoseText, geladeneSammler, manifestUiKarte,
  paketAuftraege, paketKennung, protokollZeile, pruefeDateien, standKurz,
} from './laufzeit-diagnose.js';
import { merkePaket } from './paket-hinweis.js';
import {
  SoundPicker,
  NewVoiceFocus,
  SoundRetryGuard,
  formatSoundValue,
  setEnginePalette,
  getEnginePalette,
} from './klangpalette.js';
import { instrumentCatalogVersion, instrumentDescription, soundControlLabel, formatParameterValue,
  inactiveParameterReason } from './instrumentwissen.js';
import { pitchAusStatus, syncBedienbarkeit, syncHinweis } from './sync-ui.js';
import { deckRaster, bindeDeckTempo, pitchGrenzSatz } from './deck-tempo.js';
import { CUE_ZURUECK_MS, aufSchlag, erstelleCueRueckweg, istImTakt, schleifeAufSchlag } from './deck-griffe.js';
import { ruesteDrehregler, ruesteRad, zeichneDrehregler } from './drehregler.js';
import { NULL_DB_PROZENT, dbZuAnteil, Pegelanzeige } from './pegel.js';
// Die Ordnung der Trefferliste — dasselbe Modul, das die Bibliothekssäule des
// Schnitts benutzt. Zwei Sortierfunktionen für dieselbe Liste wären zwei
// Ordnungen.
import {
  sortiereBibliothek, engineOrdnung, analyseStand, dateiAngabe, sammlungsBild, suchwoerter,
} from './bib-ordnung.js';
import { zeichneSeite, SEITE_HOECHSTENS } from './bib-seite.js';
import {
  KANALFADER_KURVE_VORGABE, kanalfaderKurve, kanalfaderDb, kanalfaderRaw,
} from './faderkurve.js';
import {
  Ausschnitt, Uebersicht, hole as holeWellenform,
} from './wellenform.js';
import { kanalBild } from './pult-welle.js';
import { Bandpegel, Beatphase, Pegelverlauf, schlagVersatz } from './pult-anzeigen.js';
import { FILTER_BILDER, bebildere } from './auswahl-bild.js';
import { baueZeilenwelle, zeilenwellenRuhen } from './bib-welle.js';
import { Ladelauf, Ladeanzeige, grafikBand } from './grafik-laden.js';
import { Zustand, verbinde, token } from './websocket.js';
import * as panels from './panels.js';
import { ziehe } from './ziehen.js';
import * as pinnwand from './pinnwand.js';
import * as anordnungSicherung from './anordnung-sicherung.js';
import * as blattleiste from './blattleiste.js';
import * as kachelleiste from './kachelleiste.js';
import * as masterkette from './master.js';
import { stelleWahl } from './leichte-anzeige.js';
import {ruesteSignalweg} from './signalweg.js';
import {signalRuecknahme} from './signalweg-modell.js';
import { klingendeCamelot, passtZuDeck, passungTempo, tempoAnteil, tempoKurz } from './pult-bild.js';
import { beobachteDeckOberkanten } from './deck-oberkante.js';
import { beobachteGliederung, ENG_AB_DECKS } from './deck-gliederung.js';
import { bibDockGeladen, bibDockOeffnen, richteBibDockEin } from './bib-dock.js';
import { zeigeAufraeumFrage } from './bibliothek-aufraeumen.js';
import { bildArt, wirksameDeckRate } from './pult-bildart.js';
import { hzText } from './frequenz.js';
import { erstelleHoerPult, erstelleHoerSchlange } from './hoer-uhr.js';
import { handIrgendwo, istGehalten, NACHLAUF_MS, ruesteHandWache } from './live-zug.js';
/** Was man hört, liegt um die Ausgabelatenz hinter dem, was die Engine meldet. Nur für die Anzeige. */
const hoerPult = erstelleHoerPult(wirksameDeckRate);
/** Die Pegel aus den Berichten, bis man sie hört, und der Satz, den die Anzeigen am Pult gerade zeigen. */
const pegelSchlange = erstelleHoerSchlange();
const KEINE_PEGEL = Object.freeze({ master: null, audio: null, decks: new Map() });
let gehoertePegel = KEINE_PEGEL;
let signalweg = null;
let stereoPruefung = null;
let aufnahmeSchnitt = null;

/** Alles, was gezeichnet wird. Nur hier wird Zustand gehalten. */
const zustand = {
  verbindung: Zustand.VERBINDE,
  laufzeitStand: '',
  /** Die letzte Antwort von `GET /laufzeit`, oder null. */
  laufzeit: null,
  /** Warum `/laufzeit` zuletzt nicht antwortete; '' heisst: hat geantwortet. */
  laufzeitFehler: '',
  /** Abgleich der geladenen UI-Dateien gegen das Paket, oder null. */
  uiAbgleich: null,
  /** Ob „Diagnose kopieren“ gerade rechnet — dann tut ein zweiter Druck nichts. */
  diagnoseLaeuft: false,
  /** Die Rückmeldung unter dem Knopf („in der Zwischenablage“ …). */
  diagnoseMeldung: '',
  /** Der zuletzt erstellte Diagnosetext, für die Klappe „Fassung im Einzelnen“. */
  diagnoseText: '',
  hinweis: '',
  warnung: '',
  rttMs: null,
  uptimeMs: null,
  protokollVersion: null,
  engineVersion: null,
  sitzungsId: null,
  geraet: null,
  /**
   * Ob diese Engine ihre Ausgabe nullt.
   *
   * Steht hier, damit die Kopfleiste es zeigen kann: Eine stumme Engine
   * rechnet alles, gibt aber nichts aus - ohne dieses Wort haelt man sie
   * fuer kaputt.
   */
  stumm: false,
  /** Der zuletzt gemeldete Audio-Zustand, oder null. */
  audio: null,
  /** Deck-Kennung → zuletzt gemeldeter Deck-Zustand. */
  decks: new Map(),
  /** Deck-Kennung → Angaben zum geladenen Track, aus dem trackLoaded-Ereignis. */
  tracks: new Map(),
  /** Der zuletzt gemeldete Summenpegel, oder null. */
  master: null,
  /** Der zuletzt gemeldete Sequenzer-Zustand, oder null. */
  sequenzer: null,
  seqEditorDeck: '',
  seqLetzterBericht: null,
  effekt: null,
  seqBpm: 128,
  seqGainDb: -6,
  /** „Satt“: der Bass beim leisen Hören des Studios. */
  seqSatt: false,
  /** Die zuletzt gemeldeten Bibliothekstreffer. */
  bibEintraege: [],
  bibTreffer: 0,
  bibGesamt: 0,
  bibPlaylists: [],
  bibTagStaende: new Map(),
  bibPlaylistNeuStand: null,
  bibMeldung: '',
  bibHinweis: '',
  /** Zählt hoch, wenn sich die Trefferliste geändert hat. */
  bibStand: 0,
  /** Zählt hoch, wenn sich die Playlist-Auswahl geändert hat. */
  bibPlaylistStand: 0,
  /**
   * Markierte Pfade. Ein Set und nicht eine Liste im DOM: Die Markierung soll
   * eine neue Suche überleben, damit man eine Playlist aus mehreren Suchen
   * zusammenstellen kann — genau das tut man beim Vorbereiten eines Sets.
   */
  bibMarkiert: new Set(),
  /** Läuft gerade ein Einlesedurchlauf? Dann ist der Knopf gesperrt. */
  bibLiest: false,

  /** Die Ausgabegeräte, zuletzt von der Engine gemeldet. */
  geraete: [],
  /** Der gespeicherte Gerätewunsch, leer für das Standardgerät. */
  geraetGewuenscht: '',
  /** Zählt hoch, wenn die Liste sich geändert hat — siehe `gezeichneteMuster`. */
  geraeteStand: 0,
  // Herkunft der Anschlussgrafik; lokale Startwerte sind keine Geräteantwort.
  geraeteAnschlussGemeldet: null,

  // ── Der Kopfhörerweg
  /** Welche Kanäle vorgehört werden, je Deckkennung. */
  pfl: new Map(),
  /** Cue gegen Master, 0 = nur Cue. */
  cueMix: 0,
  /** Kopfhörerpegel in Dezibel. */
  cuePegelDb: -6,
  /** Über welches Gerät der Cue läuft, oder leer. */
  cueAktiv: '',
  /** Das gespeicherte Cue-Gerät, leer für „keins". */
  cueGewuenscht: '',
  /** `aus`, `kanal34` oder `zweiterStream`. */
  cueWeg: 'aus',
  /** Volle Cue-Latenz in Millisekunden. */
  cueLatenzMs: 0,
  cueFehler: '',
  geraeteKanaele: 0,
  /** Der letzte Cue-Bericht: Pegel und die drei Driftzähler. */
  cue: null,

  // ── Der Booth, der dritte Bus
  //
  // Dieselben Felder wie beim Cue, mit zwei Unterschieden: kein
  // Mix-Regler (der Booth trägt das Programm, nicht eine Mischung aus
  // zweien) und kein Pegelbericht (er trägt Sample für Sample die Summe
  // vor dem Summenregler).
  /** Booth-Pegel in Dezibel. Vorgabe 0 — der Monitor startet offen. */
  boothPegelDb: 0,
  /** Über welches Gerät der Booth läuft, oder leer. */
  boothAktiv: '',
  /** Das gespeicherte Booth-Gerät, leer für „keins". */
  boothGewuenscht: '',
  /** `aus`, `kanal56` oder `zweiterStream`. */
  boothWeg: 'aus',
  /** Volle Booth-Latenz in Millisekunden. */
  boothLatenzMs: 0,
  boothFehler: '',
  /** Der letzte Booth-Bericht: die drei Driftzähler. */
  booth: null,

  // ── Der Mikrofon-Eingang
  //
  // Zwei Quellen, und das ist Absicht: Die Liste und der gespeicherte
  // Wunsch stehen in `einstellungen` (sie ändern sich beim Rebuild),
  // alles Laufende steht in `status.mic` (zehnmal je Sekunde). Deshalb
  // braucht die Mikrofonwahl — anders als Cue und Booth — nach dem
  // Übernehmen kein zweites `getSettings`: Gerät, Rate, Kanalzahl und
  // Grund kommen im nächsten Bericht von selbst.
  /** Die Eingabegeräte, zuletzt von der Engine gemeldet. */
  micGeraete: [],
  /** Das gespeicherte Mikrofon, leer für „keins". */
  micGewuenscht: '',
  /** Zählt hoch, wenn die Liste sich geändert hat — wie `geraeteStand`. */
  micGeraeteStand: 0,
  /** Der letzte Mikrofonbericht: Gerät, Pegel, Latenz, Zähler. */
  mic: null,
  /**
   * Der Satz der Engine zur letzten ABGESAGTEN Mikrofonwahl, sonst leer.
   *
   * Der Bericht trägt ihn nicht: Bei einer Absage bleibt der laufende Eingang
   * stehen, und der Grund steht nur in der Antwort auf den Befehl. Gesetzt bei
   * der Fehlerantwort auf den eigenen Auftrag (`micWechselId`), gelöscht bei
   * der nächsten gelungenen Wahl und beim Verlust der Verbindung.
   */
  micAbsage: '',
  /** Woraus aufgenommen wird. Vorgabe Master. */
  recQuelle: Aufnahmequelle.MASTER,
  /**
   * Die Nummer eines laufenden `setCueDevice`, sonst `null`.
   *
   * Gebraucht, weil Weg, Latenz und Gerät nur in `einstellungen` stehen — und
   * die kommt nicht von selbst. Gefragt wird deshalb erst, wenn die Antwort da
   * ist.
   */
  cueWechselId: null,
  /**
   * Dasselbe fuer den Booth-Wechsel.
   *
   * Ein eigenes Feld und nicht dasselbe: Wer Kopfhoerer und Monitor kurz
   * hintereinander umstellt, haette sonst eine Nummer, die zwei Antworten
   * meint - und die zweite Nachfrage fiele aus.
   */
  boothWechselId: null,
  /**
   * Die Nachfrage nach der Latenz eines zweiten Streams.
   *
   * Die eine Nachfrage nach der Wechselantwort (oben) kommt bei einem Gerät, das
   * langsam anläuft, zu früh: Die Engine kennt dann nur den Ringanteil (20,0 ms),
   * weil das Bus-Gerät noch keinen Block geholt hat — sein Profil meldet
   * `pufferFrames: 0`. Solange ein zweiter Stream so gemeldet ist, wird darum
   * nachgefragt — mit Deckel, siehe `planeBusNachfrage`.
   */
  busNachfrageId: null,
  /** Der laufende Zeitgeber dieser Nachfrage, sonst 0. */
  busNachfrageUhr: 0,
  busNachfragen: 0,
  /** Zeitstempel des letzten Berichts, für die Interpolation der Positionen. */
  gemeldetUm: 0,
  /** Ob das Angezeigte der zuletzt bekannte Stand ist statt der laufende. */
  veraltet: false,
  /**
   * Steht der Herzschlag still, ist der Audio-Thread tot. Die Engine merkt das
   * selbst und schreibt es ins Protokoll.
   */
  herzschlag: null,
  herzStill: 0,
  /**
   * Fehler im Verlauf, die noch niemand gesehen hat.
   *
   * Der Verlauf liegt in der Technik-Tafel; wer sie öffnet, hat gelesen.
   */
  ungeleseneFehler: 0,
  /**
   * Die Dateien der laufenden oder zuletzt gelaufenen Aufnahme.
   *
   * Eine Liste, kein Satz — bei `beides` sind es zwei
   * (`['mein-set.wav', 'mein-set-mikro.wav']`), sonst eine. Der Master
   * steht vorn, das Mikrofon dahinter.
   *
   * @type {string[]}
   */
  recDateien: [],
  /** Was dem Studio kurz zu sagen ist und nicht im Stück steht. @type {{satz: string, bis: number}|null} */
  studioMeldung: null,
  /**
   * Welcher Ladevorgang zu welchem Deck gehört: Befehlsnummer → Deck.
   *
   * Über die Nummer und nicht über das Deck, weil `error` zwar eine Nummer
   * trägt, aber kein Deck — ein fehlgeschlagenes Laden liesse den Zustand
   * sonst für immer stehen.
   */
  laedt: new Map(),
  gewuenschtHz: 440,
  gewuenschtDb: -12,
  /** Deck-Kennung → gewünschter Kanalpegel in dB. */
  // Fuer alle moeglichen Kanaele vorbelegt, nicht nur fuer die aktiven:
  // Der Wert wird gelesen, bevor der erste Bericht sagt, wie viele es
  // gibt. Sechzehn Zahlen kosten nichts.
  gewuenschtDeckDb: new Map(DECK_KUERZEL.map((d) => [d, -6])),
  /** Die gespeicherten Abfragen. */
  bibSmartkisten: [],
  /** Jedes Schlagwort, das irgendwo vergeben ist - alphabetisch. */
  bibAlleTags: [],
  /** Zaehler, damit die Seitenleiste nur bei echter Aenderung neu gebaut wird. */
  bibSeiteStand: -1,
  /**
   * Was die Seitenleiste über die ganze Sammlung weiss: Ordner, Beats, wie viel noch Analyse
   * braucht, ob es Interpret oder Album gibt. Gerechnet aus einer Antwort ohne Suche und ohne
   * Playlist (`sammlungsBild`), bei einer gefilterten Antwort stehen gelassen.
   */
  bibSammlung: null,
  /** Der Stand der Stapelanalyse aus Statusbericht und Bibliotheksantwort, oder `null`. */
  bibAnalyse: null,
  /** Die Aufnahmen aus `GET /aufnahmen` (neueste zuerst), `null` vor der ersten Antwort. */
  bibAufnahmen: null,
  /** Obergrenze der Kanaele, aus `hello.maxKanaele`. `null` = noch unbekannt. */
  maxKanaele: null,
  /**
   * Womit ein neu entstehendes Deck seine Pad-Flaeche beginnt.
   *
   * Der gewaehlte Pad-Reiter gehoert dem einzelnen Deck: Diese lokale Geste aendert
   * nur das angeklickte Deck. Ein Deck, das erst beim Aufdrehen der Kanalzahl
   * entsteht, hat aber noch keine eigene Wahl - es uebernimmt die zuletzt
   * getroffene.
   */
  padReiter: 'loops',
  /** Crossfader-Seite je Kanal, aus der Mischung. */
  xfadeSeite: new Map(),
  gewuenschteXfade: 0,
  gewuenschteKurve: Kurve.MIX,
  /**
   * Die stufenlose Kurvenstrecke, 0…1 — oder `null` für die Raste.
   *
   * `null` ist nicht dasselbe wie 0. Erst wer den Streckenregler anfasst, verlaesst
   * die Raste.
   * @type {number|null}
   */
  gewuenschterKurvenWert: null,
  /** Totzone je Seite, `[links, rechts]`, 0…0,5 der Faderreise. */
  gewuenschteCutIn: [0, 0],
  /** Hamster: der Fader läuft gespiegelt. */
  gewuenschterHamster: false,
  /**
   * Die 33 Stützstellen der Kurve, `[gainA, gainB]` je Punkt — aus der Mischung,
   * also aus derselben Funktion, die den Ton macht.
   * @type {number[][]|null}
   */
  kurveBild: null,
  /**
   * Die gezeichnete Fläche des Kurvenbilds in CSS-Pixeln: gemerkt vom
   * `ResizeObserver` an seiner Hülle, gelesen von `zeichneKurvenbild` — die
   * Zeichenfunktion misst nicht selbst. `null`, solange nichts gemeldet ist.
   * @type {{ b: number, h: number }|null}
   */
  kurveFlaeche: null,
  gewuenschtMasterDb: 0,
  /**
   * Das gemeinsame Tempo der Tempo-Kopplung in BPM, 0 heisst aus.
   */
  tempoKopplungBpm: 0,
  /** @type {Array<{zeit: number, text: string, art: string}>} */
  verlauf: [],
  verlaufStand: 0,

  /**
   * Die Engine fuehrt sie ebenfalls; hier steht sie, weil die Oberflaeche
   * entscheiden muss, wie viele Glieder sie zeigt - und das schon, bevor der
   * naechste Statusbericht kommt. Der Bericht zieht sie danach nach.
   */
  kettenLaenge: 0,

  // Die gemeinsame Spurauswahl liegt in seqStimmwahl.

  schmutzig: true,
};

/**
 * Fragt die Einstellungen noch einmal ab, solange ein zweiter Stream (Cue oder
 * Booth auf eigenem Gerät) gemeldet ist, der noch keinen Block geholt hat
 * (`pufferFrames: 0`).
 *
 * 700 ms, höchstens zehnmal: Ein Funkkopfhörer braucht bis zu einer
 * Sekunde bis zu seinem ersten Block; nach sieben Sekunden ist „läuft
 * gleich an“ keine Erklärung mehr, und die Anzeige bleibt dann beim
 * Ringanteil stehen, statt endlos zu fragen. Jedes frische `einstellungen`
 * (ein Wechsel, ein Neuaufbau) setzt den Zähler zurück.
 */
function planeBusNachfrage() {
  const wartet = (weg, profil) => weg === 'zweiterStream'
    && profil != null && Number(profil.pufferFrames) === 0;
  const offen = wartet(zustand.cueWeg, zustand.cueProfil)
    || wartet(zustand.boothWeg, zustand.boothProfil);
  if (!offen || zustand.busNachfrageUhr || zustand.busNachfragen >= 10) return;
  zustand.busNachfragen += 1;
  zustand.busNachfrageUhr = setTimeout(() => {
    zustand.busNachfrageUhr = 0;
    // Ohne Verbindung keine Nachfrage — und keine Zeile „nicht gesendet“
    // im Verlauf für etwas, das niemand angestoßen hat. Nach dem
    // Wiederverbinden kommt ohnehin ein frisches `einstellungen`.
    if (zustand.verbindung !== Zustand.VERBUNDEN) return;
    zustand.busNachfrageId = neueId();
    sende(getSettings(zustand.busNachfrageId), null);
  }, 700);
}

/** Der Verlaufsstand beim letzten Zeichnen. */
let gezeichneterVerlauf = -1;
/** Bis zu welchem Stand des Treiber-Fehlerzählers der Verlauf informiert ist. */
let gemeldeteAudioFehler = 0;

/**
 * Nur fuer die Flanke: Der Verlauf bekommt eine Zeile, wenn der Ausfall
 * beginnt, und eine, wenn er vorbei ist — nicht zehnmal je Sekunde eine.
 * Derselbe Grund wie bei `gemeldeteAudioFehler` daneben.
 */
let neuaufbauLiefZuletzt = false;

/**
 * Welche Zonen des Pults aufgeklappt sind.
 *
 * Steht hier oben und nicht bei den Schaltern weiter unten, weil die
 * Zeichenschleife sie liest: Eine zugeklappte Zone wird nicht gezeichnet.
 */
const zonenAn = { wellen: true, pads: true, kanalzug: true };
let gezeichneteGeraete = -1;
let gezeichneteBibliothek = -1;

/**
 * Die Pfade der zuletzt gezeichneten Trefferliste, als eine Zeichenkette.
 *
 * Sie beantwortet die Frage, die `bibStand` allein nicht beantworten kann: Ist das
 * eine andere Liste - oder dieselbe mit neuen Werten?
 */
let gezeichnetePfade = '';
let gezeichnetePlaylists = -1;

/**
 * Solange die Sammlung leer ist, steht die Zeile ohnehin offen — diese Marke gilt
 * nur für danach: Der Griff „Ordner" schaltet sie, ein gelungenes Einlesen legt
 * sie wieder ab.
 */
let bibOrdnerOffen = false;

/** Die Ordnerzeile bleibt dann zu: Aufgeklappt schöbe sie die Liste unter der Hand weg und gleich wieder zurück. */
let bibFaelltHerein = false;

/**
 * `bibStandAnordnen` misst am Bild und erzwingt dafür ein Layout — das darf
 * nicht bei jedem Bild der Zeichenschleife geschehen, nur wenn sich der Text
 * oder die Frage „leer?" geändert hat. Breitenänderungen meldet ein
 * `ResizeObserver`.
 */
let gezeichneterBibStand = '';

/** Luft zwischen der Marke „in Deck" und dem Zähler im Spaltenkopf, in px. */
const BIB_STAND_LUFT = 16;

/** Offene Pings: Nummer → Absendezeitpunkt. */
const offen = new Map();

const el = {};
for (const id of [
  'verbindung', 'verbindung-text', 'stumm-marke', 'warnung',
  'stand-marke', 'stand-dateien', 'stand-kopieren', 'stand-meldung', 'stand-klappe', 'stand-diagnose',
  'xfade', 'xfade-wert', 'xfade-mitte', 'kurve',
  'kurve-wert', 'kurve-wert-text', 'kurve-bild',
  'cut-links', 'cut-links-wert', 'cut-rechts', 'cut-rechts-wert', 'hamster',
  'master-gain', 'master-gain-wert', 'tempo-kopplung', 'tempo-kopplung-wert',
  'master-rms', 'master-spitze', 'master-rms-r', 'master-spitze-r', 'master-zahl',
  'master-skala',
  'master-clip', 'peaks-zuruecksetzen', 'rec-name', 'rec-knopf', 'rec-marke', 'rec-status',
  'rec-fehler',
  'ton', 'freq', 'freq-wert', 'gain', 'gain-wert',
  'technik-marke',
  'geraet', 'rate', 'block', 'periode', 'latenz', 'last', 'spitze', 'xruns',
  'audio-fehler',
  'herzschlag', 'geraeteliste', 'geraet-uebernehmen', 'geraet-warnung',
  // Der Kopfhörerweg: zwei Regler im Pult, das Gerät in der Technik, vier Zahlen
  // daneben.
  'cue-mix', 'cue-mix-wert', 'cue-pegel', 'cue-pegel-wert', 'cue-spitze',
  'cue-hinweis', 'cue-grund', 'cue-geraeteliste', 'cue-uebernehmen', 'cue-warnung',
  'cue-weg', 'cue-latenz', 'cue-unterlauf', 'cue-ueberlauf', 'cue-ausgleich',
  'cue-latenz-warnung',
  // Der Booth: ein Regler in der Master-Karte, das Gerät in der Technik, vier Zahlen
  // daneben.
  'booth-pegel', 'booth-pegel-wert', 'booth-weg-kurz',
  'booth-geraeteliste', 'booth-uebernehmen', 'booth-warnung',
  'booth-weg', 'booth-latenz', 'booth-unterlauf', 'booth-ueberlauf', 'booth-ausgleich',
  // Der Mikrofon-Eingang: das Gerät in der Technik, fünf Zahlen daneben — und in der
  // Aufnahme-Karte die Quelle und der Pegel.
  'mic-geraeteliste', 'mic-uebernehmen', 'mic-warnung',
  'mic-weg', 'mic-rate', 'mic-kanaele', 'mic-latenz', 'mic-periode',
  'rec-quelle-master', 'rec-quelle-mikrofon', 'rec-quelle-beides',
  'rec-quelle-master-feld', 'rec-quelle-mikrofon-feld', 'rec-quelle-beides-feld',
  'rec-quelle-grund',
  'mic-pegel-block', 'mic-pegel-rms', 'mic-pegel-spitze', 'mic-pegel-zahl',
  'mic-pegel-clip',
  // Mithören: zwei Schalter, ein Pegel, ein Warnsatz.
  'mic-mithoeren-block', 'mic-mithoeren-anlage', 'mic-mithoeren-kopfhoerer',
  'mic-mithoeren-db', 'mic-mithoeren-db-wert', 'mic-mithoeren-warnung',
  'rec-lampe', 'rec-lampe-text', 'geraet-lampe', 'geraet-lampe-text', 'puffer-hinweis', 'last-balken', 'last-spitze', 'kopf-last', 'kopf-last-wert', 'kopf-latenz-wert', 'ping', 'rtt', 'uptime', 'protokoll', 'sitzung', 'protokollliste',
  'seq-start', 'seq-bpm', 'seq-bpm-wert', 'seq-gain', 'seq-gain-wert',
  // Stimmen dazu und weg.
  'seq-stimmen-stand', 'seq-stimme-dazu', 'seq-stimme-weg',
  // Die Clip-Wahl: ein Knopf je Zeile.
  'seq-clip-stand',
  'fx-echo', 'fx-hall', 'fx-send', 'fx-send-wert', 'fx-beats', 'fx-zeit-wert',
  'fx-zeit-zeile', 'fx-laenge', 'fx-laenge-wert', 'fx-laenge-marke',
  'fx-daempfung', 'fx-daempfung-wert',
  'seq-auto-an', 'seq-auto-ziel', 'seq-rampe', 'seq-rampe-von', 'seq-rampe-bis',
  'seq-rampe-pfad', 'seq-rampe-text',
  'veraltet-hinweis', 'veraltet-grund',
  'bib-ordner', 'bib-ordner-wahl', 'bib-scan', 'bib-aufraeumen', 'bib-aufraeumen-frage', 'bib-suche', 'bib-playlist',
  'bib-stand', 'bib-liste', 'bib-scroll', 'bib-kasten', 'bib-kopf-marke',
  'bib-bpm-von', 'bib-bpm-bis', 'bib-key', 'bib-key-verwandt',
  'bib-rating', 'bib-farbfilter', 'bib-filter-leeren', 'bib-passt-zu',
  'bib-markiert', 'bib-markierung-leeren', 'bib-playlist-uebernehmen',
  'bib-playlist-name', 'bib-playlist-speichern', 'bib-playlist-loeschen',
  'bib-seite', 'bib-tags', 'bib-tags-setzen', 'bib-smart-name', 'bib-smart-speichern',
  'bib-smart-loeschen',
  // Was nur manchmal gebraucht wird: die Ordnerzeile hinter ihrem Griff und der Fuss
  // aus drei Gruppen.
  'bib-ordner-griff', 'bib-ordnerzeile',
  'bib-fuss', 'bib-fuss-markierung', 'bib-fuss-playlist', 'bib-fuss-kiste',
  'einst-zuruecksetzen', 'einst-stand', 'einst-aufnahme-auto',
  'seq-angleich-deck', 'seq-angleichen', 'seq-ziel',
  'tastenhilfe',
  'seq-klaviatur', 'seq-klaviatur-huelle', 'seq-klaviatur-lage',
  'seq-klaviatur-ziel', 'seq-oktave-runter', 'seq-oktave-hoch',
  'kuerzel-schirm', 'tastenhilfe-schirm', 'kuerzel-schliessen',
  'passung', 'passung-tonart', 'passung-tempo', 'passung-tempozahl',
  // Ablegen nach dem Stopp.
  'rec-ablegen', 'rec-ablegen-was', 'rec-ablegen-dateizeile', 'rec-ablegen-datei',
  'rec-ablegen-stimme', 'rec-ablegen-legen', 'rec-ablegen-bib', 'rec-ablegen-schnitt', 'rec-ablegen-stand',
]) {
  el[id] = document.getElementById(id);
}

/**
 * Die vier Zeilen „Signalwege“ der Technik-Tafel: je Weg eine Zeile mit Lampe,
 * Gerät und Zahlen. Gezeichnet von den vier Gerätefunktionen weiter unten über
 * `zeichneWeg`.
 */
const technikWege = Object.fromEntries(['ausgabe', 'cue', 'booth', 'mikrofon']
  .map((weg) => [weg, document.querySelector(`.technik-weg[data-weg="${weg}"]`)]));
// Der Verlauf steht unter der jeweils kürzeren Spalte der Tafel und nimmt ihre Resthöhe.
verlaufEinrichten(document.querySelector('#tafel-technik .technik-raster'));

const SCHIEBER_MAX = 1000;

/**
 * Schreibt den ablesbaren Wert auch fuer die Sprachausgabe.
 *
 * Ohne das liest eine Sprachausgabe die Rohzahl vor. Nur bei Aenderung schreiben,
 * sonst kostet jedes Bild einen DOM-Zugriff.
 *
 * @param {Element|null|undefined} regler
 * @param {string} text
 */
function sprichWert(regler, text) {
  if (!regler || regler.getAttribute('aria-valuetext') === text) return;
  regler.setAttribute('aria-valuetext', text);
}

// ── Nur schreiben, was sich geändert hat ─────────────────────────────────
//
// Fast alle Schreibvorgänge der Oberfläche trügen einen unveränderten Wert.
//
// Warum das nicht umsonst ist, obwohl der Wert gleich bleibt: Ein `setAttribute`,
// ein `textContent` und ein `dataset.x` erklären den Knoten für ungültig, gleich
// ob sich der Wert ändert.

/**
 * Sperrt oder gibt frei — nur wenn es nicht schon so steht.
 * @param {{disabled: boolean}|null|undefined} feld
 * @param {boolean} aus
 */
function setzAus(feld, aus) {
  if (!feld || feld.disabled === aus) return;
  feld.disabled = aus;
}

/**
 * Setzt ein Attribut — nur wenn es nicht schon so lautet.
 * @param {Element|null|undefined} knoten
 * @param {string} name
 * @param {string} wert
 */
function setzAttr(knoten, name, wert) {
  if (!knoten || knoten.getAttribute(name) === wert) return;
  knoten.setAttribute(name, wert);
}

/**
 * Schreibt Text — nur wenn er nicht schon dasteht.
 * @param {Node|null|undefined} knoten
 * @param {string} text
 */
function setzText(knoten, text) {
  if (!knoten || knoten.textContent === text) return;
  knoten.textContent = text;
}

/**
 * Eine Effektzeit als „234 ms“ mit der Tempoquelle als 12-px-Symbol dahinter — Insert-Leiste am
 * Deck und Effekt am Master. Wert und Einheit stehen in einem Element, das Stylesheet hält sie
 * zusammen (`nowrap`). Geschrieben wird nur, was sich ändert: die Zahl über `setzText`, das
 * Symbol nur bei neuer Quelle, der Satz nur bei neuem Wortlaut.
 *
 * @param {Element|null|undefined} ausgabe das `output` der Zeit
 * @param {number} ms
 * @param {'sequenzer'|'tempo'} quelle
 * @param {string} lang der ganze Satz für `title` und Vorlesetext
 */
function zeigeEffektzeit(ausgabe, ms, quelle, lang) {
  if (!ausgabe) return;
  let wert = ausgabe.querySelector(':scope > .effektzeit-wert');
  if (!wert) {
    wert = document.createElement('span');
    wert.className = 'effektzeit-wert';
    ausgabe.replaceChildren(wert);
    delete ausgabe.dataset.quelle;
  }
  setzText(wert, `${ms} ms`);
  if (ausgabe.dataset.quelle !== quelle) {
    ausgabe.dataset.quelle = quelle;
    ausgabe.querySelector(':scope > svg.sym')?.remove();
    ausgabe.append(symbol(quelle, 12, ausgabe.ownerDocument));
  }
  if (ausgabe.title !== lang) {
    ausgabe.title = lang;
    // Am `output` selbst, nicht als `aria-valuetext` am Auswahlfeld: Das gehoert Schiebern.
    setzAttr(ausgabe, 'aria-label', lang);
  }
}

/**
 * Setzt ein `data-`-Feld — nur wenn es nicht schon so lautet.
 *
 * `dataset` schreibt über `setAttribute`; der Wächter gehört also hierher
 * und nicht an die Aufrufstelle.
 *
 * @param {HTMLElement|null|undefined} knoten
 * @param {string} name
 * @param {string} wert
 */
function setzDaten(knoten, name, wert) {
  if (!knoten || knoten.dataset[name] === wert) return;
  knoten.dataset[name] = wert;
}

/**
 * Inhalt eines Deck-Knopfs aus Symbol und Wort. Das Wort steht in
 * `span.wort`: Die enge Kachel blendet es aus, das Symbol bleibt, und der
 * Name steht weiter im `aria-label` des Knopfs.
 *
 * @param {string} name Name aus `symbole.js`
 * @param {string} wort
 * @returns {[SVGSVGElement, HTMLSpanElement]}
 */
function symbolUndWort(name, wort) {
  const spanne = document.createElement('span');
  spanne.className = 'wort';
  spanne.textContent = wort;
  // Nebeneinander und mittig stellt sie das Stylesheet (`.loop-hand > .loop-knopf`).
  return [symbol(name, 16), spanne];
}

/**
 * Setzt eine CSS-Eigenschaft — nur wenn sie nicht schon so lautet.
 * @param {HTMLElement|null|undefined} knoten
 * @param {string} name
 * @param {string} wert
 */
function setzStil(knoten, name, wert) {
  if (!knoten || knoten.style.getPropertyValue(name) === wert) return;
  knoten.style.setProperty(name, wert);
}

// Ab wann die Restzeit warnt.
//
// Dreissig Sekunden sind bei 128 BPM rund sechzehn Takte — genug, um einen
// Übergang in Ruhe anzufangen.
const AUSSCHNITT_SEKUNDEN = 8;

/**
 * So viele Pixel einer Tafel müssen sichtbar sein, damit ein Reiterklick
 * nicht scrollt. Darunter wäre die Tafel offen und niemand sähe es.
 */
const TAFEL_MINDESTSICHT = 120;

const REST_WARNUNG = 30;
const REST_KRITISCH = 10;

/**
 * Wie viele Pixel Vorlauf ein Deck bekommt, ehe es als „ausserhalb des
 * Bildes" gilt (`Deckbedienung.pruefeFlaeche`).
 *
 * Zweihundert Pixel sind rund ein Fünftel einer Deckkachel (896 px hoch bei
 * sechzehn Kanälen auf 2560 × 1440). Sie sind kein Zuschlag „zur Sicherheit",
 * sondern die Antwort auf das Scrollen im Compositor: Chrome verschiebt die Pixel,
 * ehe das `scroll`-Ereignis in JavaScript ankommt.
 */
const SICHT_RAND = 200;

/**
 * Lage und Grösse der Deckkarten — abgelegt, nicht je Bild gelesen.
 *
 * Zwei Beobachter legen ab, was sich ändern kann, wenn es sich ändert: Der eine
 * meldet, ob die Karte überhaupt eine Fläche hat (ein ausgeblendetes Panel, ein
 * Deck ausserhalb der Kanalzahl), der andere, ob sie den Ausschnitt des Fensters
 * schneidet — samt dem Vorlauf `SICHT_RAND`, auch in einem Rollkasten zwischen
 * Karte und Fenster (`scrollMargin`). Die Schleife liest nur zwei abgelegte Bits —
 * und fragt je Deck ein einziges Mal selbst, ehe die Beobachter zum ersten Mal
 * gemeldet haben (`pruefeFlaeche`).
 */
const flaechenBesitzer = new WeakMap();
const flaechenLage = new IntersectionObserver((eintraege) => {
  for (const e of eintraege) {
    const besitzer = flaechenBesitzer.get(e.target);
    if (besitzer) besitzer.imBild = e.isIntersecting;
  }
  zustand.schmutzig = true;
}, { rootMargin: `${SICHT_RAND}px`, scrollMargin: `${SICHT_RAND}px` });
const flaechenMass = new ResizeObserver((eintraege) => {
  for (const e of eintraege) {
    const besitzer = flaechenBesitzer.get(e.target);
    if (!besitzer) continue;
    const kasten = e.borderBoxSize && e.borderBoxSize[0];
    const breite = kasten ? kasten.inlineSize : e.contentRect.width;
    const hoehe = kasten ? kasten.blockSize : e.contentRect.height;
    besitzer.hatMass = breite > 0 && hoehe > 0;
  }
  zustand.schmutzig = true;
});

/**
 * Merkt sich, ob ein Element gerade eine Fläche hat — für die Tafeln, die
 * sich in der Zeichenschleife selbst überspringen, solange sie zu sind
 * (Vergleich, Arrangement, Sequenzer).
 *
 * Aus demselben Grund wie oben: Jede von ihnen fragte sonst in jedem Bild ein
 * Rechteck.
 *
 * Vor der ersten Meldung des Beobachters wird einmal direkt gefragt.
 *
 * @param {Element|null} element
 * @returns {() => boolean}
 */
function flaecheMerker(element) {
  if (!element) return () => false;
  /** @type {boolean|null} */
  let hat = null;
  new ResizeObserver((eintraege) => {
    const e = eintraege[eintraege.length - 1];
    const kasten = e.borderBoxSize && e.borderBoxSize[0];
    const breite = kasten ? kasten.inlineSize : e.contentRect.width;
    const hoehe = kasten ? kasten.blockSize : e.contentRect.height;
    hat = breite > 0 && hoehe > 0;
    zustand.schmutzig = true;
  }).observe(element, { box: 'border-box' });
  return () => {
    if (hat === null) {
      const k = element.getBoundingClientRect();
      hat = k.width > 0 && k.height > 0;
    }
    return hat;
  };
}

// Wo 0 dB auf der Pegelskala sitzt. Kommt aus pegel.js, damit Skala, Strich
// und Farbwechsel nicht auseinanderlaufen koennen — sie haengen alle an
// DB_MIN und DB_MAX, und die stehen genau einmal.
document.documentElement.style.setProperty('--null-db', NULL_DB_PROZENT);

// Die Skala des Summenpegels — aus derselben Rechnung wie der Balken.
//
// Die Werte stehen hier, ihre Position kommt aus `dbZuAnteil` — derselben
// Funktion, die auch den Balken füllt.
for (const db of [0, -6, -12, -24, -48]) {
  const marke = document.createElement('span');
  marke.className = 'pegel-marke';
  marke.dataset.null = String(db === 0);
  marke.style.bottom = `${dbZuAnteil(db) * 100}%`;
  marke.textContent = db === 0 ? '0' : String(db);
  el['master-skala']?.append(marke);
}

// ── Formatierung ─────────────────────────────────────────────────────

/**
 * Eine Zahl in deutscher Schreibweise.
 *
 * Das Komma trennt, nicht der Punkt.
 *
 * Das Minus ist das typografische (U+2212), nicht der Bindestrich: In einer
 * Schrift mit Tabellenziffern hat es dieselbe Breite wie eine Ziffer, und die
 * Spalte wackelt beim Vorzeichenwechsel nicht.
 *
 * @param {number} n
 * @param {number} stellen Nachkommastellen
 */
function zahl(n, stellen = 1) {
  return n.toFixed(stellen).replace('.', ',').replace('-', '−');
}

/** @param {number|null} ms */
function dauer(ms) {
  if (ms === null || ms === undefined) return '—';
  if (ms < 1000) return `${ms < 10 ? zahl(ms, 1) : Math.round(ms)} ms`;
  const s = Math.floor(ms / 1000);
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60);
  return `${m} min ${s % 60} s`;
}

/**
 * Sekunden als m:ss,z — mit Zehntel, damit man beim Suchen sieht, dass sich etwas tut.
 * @param {number} sekunden
 */
function zeit(sekunden) {
  if (!Number.isFinite(sekunden) || sekunden < 0) return '0:00,0';
  const m = Math.floor(sekunden / 60);
  const s = Math.floor(sekunden % 60);
  const z = Math.floor((sekunden * 10) % 10);
  return `${m}:${String(s).padStart(2, '0')},${z}`;
}

/** @param {number} hz */
function hertz(hz) {
  return hzText(hz);
}

/** @param {number} db */
function dezibel(db) {
  return `${zahl(db, 1)} dB`;
}

/**
 * Die Filterstellung in Worten.
 *
 * Muss zu `abbildung_fuer()` in `dsp/sweep.rs` passen: dieselbe Totzone,
 * dieselbe logarithmische Kennlinie, derselbe Unterschied zwischen dem Sweep
 * und den drei festen Arten. Zwei Stellen, aber die Oberfläche darf nicht auf
 * eine Antwort der Engine warten, um einen Reglerwert zu beschriften.
 *
 * @param {number} u −1 … +1
 * @param {string} [typ] `sweep` (Vorgabe), `lp`, `hp` oder `bp`
 */
function filterText(u, typ = Filtertyp.SWEEP) {
  const TOTZONE = 0.02;
  const F_MIN = 20;
  const F_MAX = 20000;
  if (typ !== Filtertyp.SWEEP) {
    const hz = F_MIN * (F_MAX / F_MIN) ** ((u + 1) / 2);
    return `${typ.toUpperCase()} ${hertz(hz)}`;
  }
  if (Math.abs(u) < TOTZONE) return 'aus';
  const t = (Math.abs(u) - TOTZONE) / (1 - TOTZONE);
  const hz = u < 0 ? F_MAX * (F_MIN / F_MAX) ** t : F_MIN * (F_MAX / F_MIN) ** t;
  return `${u < 0 ? 'LP' : 'HP'} ${hertz(hz)}`;
}

/**
 * Die Reglerstellung eines EQ-Bandes in Dezibel.
 *
 * Am Anschlag im Isolator-Modus steht −∞: dort ist das Band wirklich zu,
 * nicht nur sehr leise. Das ist der ganze Unterschied zwischen Isolator und
 * gewöhnlichem EQ.
 * @param {number} u 0…1
 * @param {boolean} isolator
 */
/** Ab welcher `staerke` ein Beatraster als belegt gilt. */
const MIN_STAERKE = 0.12;

/**
 * Gibt die Analyse zurück, wenn ihr Beatraster belegt ist — sonst `null`.
 *
 * Die Engine schickt mit `staerke` selbst mit, wie stark der Beleg fuer einen Takt
 * ist (0…1): der Vorsprung des gewaehlten Gipfels vor dem besten Abstand, der
 * nicht zu seinem Raster gehoert.
 *
 * `MIN_STAERKE` steht doppelt — hier und in `analyze/tempo.rs`.
 *
 * @param {{staerke?: number, intervalS?: number}|null|undefined} analyse
 * @returns {object|null}
 */
function belegtesRaster(analyse) {
  if (!analyse) return null;
  if (!((analyse.staerke ?? 0) >= MIN_STAERKE)) return null;
  if (!((analyse.intervalS ?? 0) > 0)) return null;
  return analyse;
}

/**
 * Welche Beatlänge läuft gerade, laut Engine?
 *
 * Zuerst gefragt, dann gerechnet. Nachgerechnet wird nur bei einer Schleife
 * ohne diese Angabe, also bei einer von Hand gesetzten (Loop-IN/OUT) und bei einer
 * älteren Engine.
 *
 * @param {{loopAn?: boolean, loopVonS?: number, loopBisS?: number,
 * effektiveBpm?: number, pitchProzent?: number,
 * loopBasis?: {beats?: number}}|null|undefined} d Deck-Status
 * @returns {number|null}
 */
function loopBeats(d) {
  if (!d?.loopAn) return null;
  const gemeldet = d.loopBasis?.beats;
  if (Number.isFinite(gemeldet) && LOOP_LAENGEN.includes(gemeldet)) return gemeldet;
  const klingend = d.effektiveBpm;
  const pitch = 1 + (d.pitchProzent ?? 0) / 100;
  const von = d.loopVonS;
  const bis = d.loopBisS;
  if (!Number.isFinite(klingend) || klingend <= 0) return null;
  if (!Number.isFinite(pitch) || pitch <= 0) return null;
  if (!Number.isFinite(von) || !Number.isFinite(bis) || bis <= von) return null;
  // Dateisekunden mal dem NOMINELLEN Tempo des Tracks.
  const beats = ((bis - von) * (klingend / pitch)) / 60;
  let beste = null;
  let abstand = Infinity;
  for (const laenge of LOOP_LAENGEN) {
    const a = Math.abs(laenge - beats);
    if (a < abstand) {
      abstand = a;
      beste = laenge;
    }
  }
  // Fünf Prozent Toleranz: Die Engine rechnet in Samples, die Oberfläche in Beats.
  return beste !== null && abstand <= beste * 0.05 ? beste : null;
}

/**
 * Die Ablesung unter einem EQ-Knopf — mit Einheit.
 *
 * Der Platz reicht: „−12,0 dB" misst 52 px in einer Kachel von 64 px.
 */
function eqText(u, isolator, boostDb, cutDb) {
  if (isolator && u <= 0.0005) return '−∞ dB';
  const oben = 10 ** ((boostDb * (u - 0.5) / 0.5) / 20);
  const g = u >= 0.5
    ? oben
    : (isolator ? (2 * u) ** 2 : 10 ** ((cutDb * (0.5 - u) / 0.5) / 20));
  const db = 20 * Math.log10(g);
  const gerundet = Math.abs(db) < 0.05 ? 0 : db;
  return `${gerundet.toFixed(1).replace('.', ',').replace('-', '−')} dB`;
}

/**
 * Der Bereich, den ein Band gerade fahren kann — „+6 / −∞" oder „+6 / −26".
 *
 * Steht neben jedem Band. Ohne ihn müsste man die Klappe aufmachen, um zu wissen,
 * wogegen man dreht.
 *
 * @param {boolean} isolator
 * @param {number} boostDb
 * @param {number} cutDb
 */
function bereichText(isolator, boostDb, cutDb) {
  const knapp = (x) => (Number.isInteger(x) ? String(x) : x.toFixed(1).replace('.', ','));
  const unten = isolator ? '−∞' : `−${knapp(Math.abs(cutDb))}`;
  return `+${knapp(boostDb)} / ${unten}`;
}

/**
 * Der Crossfader in Worten. Reine Zahlen sagen hier nichts —
 * „70 % auf B" ist verständlicher als „0,4".
 * @param {number} p −1 … +1
 */
function xfadeText(p) {
  if (Math.abs(p) < 0.01) return 'Mitte';
  const seite = p < 0 ? 'A' : 'B';
  return `${Math.round(Math.abs(p) * 100)} % auf ${seite}`;
}

/**
 * @param {string} text
 * @param {string} [art]
 */
function notiere(text, art = 'info') {
  // Ein Zug schreibt einen Eintrag. Solange die Hand an einem Regler ist, ersetzt ein Satz mit demselben Kopf den
  // obersten, statt je Bewegung einen neuen zu legen; ein Vollbild kostet er nicht.
  const kopf = art === 'info' && typeof text === 'string' && text.includes(':') ? text.slice(0, text.indexOf(':')) : null;
  const oben = zustand.verlauf[0];
  if (kopf && oben?.zug === kopf && Date.now() - oben.zeit < 2000 && handAmRegler()) {
    oben.text = text;
    oben.zeit = Date.now();
    zustand.verlaufStand += 1;
    zustand.bedienung = true;
    return;
  }
  zustand.verlauf.unshift({ zeit: Date.now(), text, art, zug: kopf && handAmRegler() ? kopf : null });
  if (zustand.verlauf.length > 60) zustand.verlauf.length = 60;
  zustand.verlaufStand += 1;
  // Ein Fehler, den niemand sieht, ist keine Meldung. Der Verlauf liegt in
  // der Technik-Tafel, und die ist im Betrieb zugeklappt — also zählt der
  // Reiter mit, solange sie zu ist.
  if (art === 'schlecht' && !istReiterOffen('technik')) {
    zustand.ungeleseneFehler += 1;
  }
  zustand.schmutzig = true;
}

/** Ob die Tafel dieses Reiters gerade offen ist: im Reiterband sagt es `aria-selected`, im Nebeneinander des Pults `aria-pressed`. */
function istReiterOffen(id) {
  const reiter = document.getElementById(`reiter-${id}`);
  return (reiter?.getAttribute('aria-selected') ?? reiter?.getAttribute('aria-pressed')) === 'true';
}

/**
 * Schickt einen Befehl und notiert, wenn es nicht klappt.
 * @param {object} befehl
 * @param {string|null} beschreibung Text für den Verlauf, oder null für stumm
 */
function sende(befehl, beschreibung) {
  befehl = adressiereSeq(befehl, zustand.seqEditorDeck);
  if (!befehl) {
    notiere('Diese Aktion steht am globalen Sequenzer zur Verfügung. Deckpegel und Effekte liegen im Kanalzug.');
    return false;
  }
  // Vor dem Start eines Decks.
  if (befehl.type === 'play' || befehl.type === 'cue') bibHoeren.halt();
  // Auch ein neuer Sendewunsch bei Verbindungsabbruch entwertet die alte Wahl.
  klangRetryGuard.remember(befehl);
  befehl=aufnahmeBestellung.vorbereiten(befehl);
  const draht = signalweg?.vorbereiten(befehl) ?? befehl;
  if (!verbindung.sende(draht)) {
    signalweg?.sende(befehl, false);
    notiere('nicht gesendet — keine Verbindung', 'schlecht');
    return false;
  }
  signalweg?.sende(befehl, true);
  aufnahmeBestellung.gesendet(befehl);
  if (befehl.type==='recStart') aufnahmeAuto.gesendet(befehl.id);
  if (befehl.type==='recStart') zustand.recDateien=[];
  seqArbeitsplatz?.noteGesendet?.(befehl);
  if (beschreibung) notiere(beschreibung);
  // Merken, damit ein `ueberlastet` ihn noch einmal schicken kann.
  // Dateiaktionen haben ihren eigenen bestätigten Rückweg; kein automatischer zweiter Schreib-/Ladeversuch.
  if (typeof befehl.id === 'number' && !['pultListe', 'pultSichern', 'pultLaden', 'pultStartSetzen', 'setMonoVorschau'].includes(befehl.type)) {
    gesendet.set(befehl.id, befehl);
    while (gesendet.size > GESENDET_MAX) {
      const aeltester = gesendet.keys().next().value;
      gesendet.delete(aeltester);
      schonWiederholt.delete(aeltester);
    }
  }
  return true;
}

/**
 * Was auf eine Antwort wartet: Befehlsnummer → Text für den Verlauf.
 */
const erwartet = new Map();

/**
 * Die zuletzt geschickten Befehle.
 *
 * Warum überhaupt gemerkt: `ueberlastet` heisst „Befehlspuffer voll, Befehl
 * verworfen" (`ws.rs`). Der Befehl hat also nichts bewirkt, und nur wer ihn noch
 * hat, kann ihn erneut schicken.
 */
const GESENDET_MAX = 32;
/** @type {Map<number, object>} */
const gesendet = new Map();
/** Nie zweimal. */
const schonWiederholt = new Set();
const klangRetryGuard = new SoundRetryGuard();

/**
 * Befehlsnummer → Kopplungstempo vor diesem Befehl.
 *
 * Die Engine setzt die Kopplung alles oder nichts: Kann ein folgendes Deck
 * das Ziel nicht ohne mehr als ±50 % Pitch erreichen, wird der ganze Befehl
 * abgelehnt. Ohne diesen Merkzettel bliebe der Regler auf dem abgelehnten
 * Wert stehen und behauptete ein gemeinsames Tempo, das nirgends läuft.
 */
const tempoZurueck = new Map();

/**
 * Setzt das gemeinsame Tempo und merkt sich, worauf zurückzugehen ist.
 *
 * @param {number} bpm Zieltempo, 0 schaltet die Kopplung aus.
 */
function sendeTempoKopplung(bpm) {
  const vorher = zustand.tempoKopplungBpm;
  const id = neueId();
  zustand.tempoKopplungBpm = bpm;
  zustand.schmutzig = true;
  tempoZurueck.set(id, vorher);
  sende(setTempo(id, bpm), null);
}

/**
 * Schickt einen Befehl und notiert den Erfolg erst, wenn die Engine
 * geantwortet hat.
 *
 * `sende` notiert sofort nach dem Absenden. Für einen Regler ist das richtig — er
 * meldet ohnehin nichts zurück.
 *
 * @param {object} befehl
 * @param {string} erfolgstext
 */
function sendeUndBestaetige(befehl, erfolgstext) {
  if (!sende(befehl, null)) return false;
  erwartet.set(befehl.id, erfolgstext);
  return true;
}

// ── Ansichtsmodus je Deck
//
// Uebersicht und Nahansicht beantworten zwei verschiedene Fragen: "wo bin
// ich im Track" und "wo ist der naechste Schlag". Wer gerade nur eine
// davon stellt, soll fuer sie den ganzen Platz bekommen.

// ── Vorgabe für alle Decks

/**
 * Die Parameter, für die es eine globale Vorgabe gibt.
 *
 * Eine Liste, aus der alles gebaut wird: Die Tafel hängt ihre Zuhörer daran,
 * jedes Deck legt sie an, der Zurücksetzen-Knopf räumt sie weg, und die Probe hält
 * die tatsächlich geschriebenen Schlüssel dagegen.
 *
 * `rolle` ist das `data-rolle` des Griffs IM Kanalzug; das Feld in der Tafel trägt
 * denselben Namen als `data-vorgabe-fuer`.
 */
const PULT_VORGABEN = [
  { rolle: 'trenn-tief', ereignis: 'input', text: (v) => `${Number(v)} Hz` },
  { rolle: 'trenn-hoch', ereignis: 'input', text: (v) => `${Number(v)} Hz` },
  { rolle: 'boost', ereignis: 'input', text: (v) => `+${zahl(Number(v) / 10, 1)} dB` },
  { rolle: 'cut', ereignis: 'input', text: (v) => `−${Math.abs(Number(v))} dB` },
  { rolle: 'guete', ereignis: 'input', text: (v) => zahl(Number(v) / 1000, 2) },
  { rolle: 'filter-typ', ereignis: 'change', text: null },
  // Die Kanalfader-Kurve: eine Bedienvorliebe wie der Filtertyp daneben, keine
  // Reglerstellung — sie aendert nicht den Klang von jetzt, sondern wie die
  // vorhandene Fader-Stellung in Dezibel uebersetzt wird.
  { rolle: 'fader-kurve', ereignis: 'change', text: null },
];

/**
 * Wo die Vorgabe liegt: ein Schlüssel mit einem Objekt darin, nicht
 * sechs nebeneinander. Sechs Namen wären sechs Gelegenheiten, einen davon
 * im Zurücksetzen zu vergessen.
 */
const VORGABE_SCHLUESSEL = 'hades-vorgabe-pult';

/**
 * Und trotzdem ein Präfix: Der Zurücksetzen-Knopf kehrt danach, nicht nach
 * dem einen Namen, den es heute gibt.
 */
const VORGABE_PRAEFIX = 'hades-vorgabe-';

/** Die gemerkte Vorgabe. Fehlt sie oder ist sie Unsinn, ist sie leer. */
function lesePultVorgabe() {
  try {
    const roh = einstellungsSitzung.getItem(VORGABE_SCHLUESSEL);
    const o = roh ? JSON.parse(roh) : null;
    return o && typeof o === 'object' && !Array.isArray(o) ? o : {};
  } catch {
    // Privater Modus oder krummer Inhalt. Dann gilt eben, was die Engine mitbringt.
    return {};
  }
}

/** @param {Record<string, string>} werte */
function merkePultVorgabe(werte) {
  try {
    einstellungsSitzung.setItem(VORGABE_SCHLUESSEL, JSON.stringify(werte));
  } catch {
    // Privater Modus. Dann eben nur fuer diese Sitzung.
  }
}

const DECKANSICHT_SCHLUESSEL = 'hades-deckansicht';
const DECKANSICHTEN = ['beides', 'uebersicht', 'nah'];

/** Die gemerkten Ansichten aller Decks. */
function leseDeckansichten() {
  try {
    const roh = einstellungsSitzung.getItem(DECKANSICHT_SCHLUESSEL);
    const g = roh ? JSON.parse(roh) : null;
    return g && typeof g === 'object' && !Array.isArray(g) ? g : {};
  } catch {
    // Privater Modus oder Schrott in der Ablage. Dann eben die Vorgabe.
    return {};
  }
}

/**
 * Merkt sich die Ansicht eines Decks.
 * @param {string} kennung
 * @param {string} modus
 */
function merkeDeckansicht(kennung, modus) {
  try {
    const alle = leseDeckansichten();
    alle[kennung] = modus;
    einstellungsSitzung.setItem(DECKANSICHT_SCHLUESSEL, JSON.stringify(alle));
  } catch {
    // siehe oben
  }
}

// ── Vergleich je Deck
//
// Womit dieses Deck verglichen wird. Ein Schluessel je Deck und nicht ein Objekt
// fuer alle, wie beim Ansichtsmodus daneben: Bei bis zu sechzehn Kanaelen waere
// das Objekt eine Liste von Zeigern aufeinander, und ein abgemeldeter Kanal liesse
// einen Verweis auf sich darin stehen.

/** @param {string} kennung */
function vergleichSchluessel(kennung) {
  return `hades-vergleich-${kennung}`;
}

/**
 * Mit welchem Deck dieses hier verglichen wird — `''` heisst: mit keinem.
 * @param {string} kennung
 */
function leseVergleich(kennung) {
  try {
    return einstellungsSitzung.getItem(vergleichSchluessel(kennung)) || '';
  } catch {
    // Privater Modus oder Schrott in der Ablage. Dann eben die Vorgabe.
    return '';
  }
}

/**
 * @param {string} kennung
 * @param {string} anderes
 */
function merkeVergleich(kennung, anderes) {
  try {
    if (anderes) einstellungsSitzung.setItem(vergleichSchluessel(kennung), anderes);
    else einstellungsSitzung.removeItem(vergleichSchluessel(kennung));
  } catch {
    // siehe oben
  }
}

// ── Ein Deck ─────────────────────────────────────────────────────────

/**
 * Die Bedienung eines Decks: klont die Vorlage, hängt die Ereignisse ein und
 * zeichnet sich aus dem zuletzt gemeldeten Zustand.
 *
 * Der Zustand liegt nicht hier, sondern zentral in `zustand.decks`.
 * Diese Klasse hält nur die Elemente und das, was der Nutzer gerade mit der
 * Maus festhält — beides gehört zur Anzeige, nicht zur Engine.
 */
/**
 * Die vier Pad-Funktionen, in ihrer Reihenfolge im Reiterband.
 *
 * Sie steht hier und nicht bei `setzePadReiter` weiter unten: Die `Deckbedienung`
 * setzt den Reiter eines neu entstehenden Decks, und das erste Deck entsteht lange
 * vor dem Ende des Moduls. Eine `const` ist bis zu ihrer Zeile unerreichbar
 * (temporal dead zone).
 */
const PAD_REITER = ['loops', 'hotcues', 'sprung', 'sync'];

/**
 * Wie lange der Satz einer abgelehnten Ladung am Deck steht — bis zu einem neuen Ladevorgang oder
 * einem anderen Track an diesem Deck, spaetestens nach so vielen Millisekunden.
 *
 * Hier und nicht bei `Deckbedienung.zeigeMeldung`: dieselbe Falle wie bei `PAD_REITER` — eine
 * `const` ist bis zu ihrer Zeile unerreichbar, und das erste Deck entsteht lange vor dem Ende des
 * Moduls.
 */
const DECK_MELDUNG_MS = 12000;

/**
 * Die Marke gehört dem Titel (Bibliothek), nicht dem Deck: Das Deck zeigt sie aus seinem Statusbericht
 * (`titelMarken`) und schickt `titelMarke` mit `deck` als Adresse des Titels. Ein Rechtsklick auf die
 * Übersicht öffnet das kleine Menü — sonst ändert sich am Deck nichts. Mit der Tastatur: Jede Marke ist ein
 * Fokusziel in der Übersicht; Enter, Leertaste oder die Menütaste öffnen dasselbe Menü.
 */
function titelmarkenMenueAmDeck(k, s, x, y, breitePx, fokusZurueck = null, marke = undefined) {
  const d = zustand.decks.get(k);
  if (!d?.hatTrack) return;
  const marken = Array.isArray(d.titelMarken) ? d.titelMarken : [];
  const auchAuf = Array.isArray(d.titelAuchAuf) ? d.titelAuchAuf : [];
  const dauer = d.dauerS ?? 0;
  const proPx = breitePx > 0 && dauer > 0 ? dauer / breitePx : 0;
  const getroffen = marke === undefined ? titelmarkeBei(marken, s, TITELMARKE_TREFFER_PX * proPx) : marke;
  const K = k.toUpperCase();
  oeffneTitelmarkenMenue({
    schluessel: `deck:${k}`,
    kopf: `Titelmarke · gehört dem Titel auf Deck ${K}`
      + (auchAuf.length ? ` · erscheint auch auf Deck ${auchAuf.map((x2) => x2.toUpperCase()).join(', ')}` : ''),
    marken,
    marke: getroffen,
    s,
    x,
    y,
    tat: (aktion, felder, text) => sende(titelMarke(neueId(), { deck: k }, aktion, felder), text),
    zeit,
    springen: getroffen
      ? { wort: 'Hierhin springen', tut: () => sende(seek(neueId(), k, getroffen.s), `Deck ${K}: zur Marke „${getroffen.name}“`) }
      : null,
    hotcue: {
      cues: Array.isArray(d.hotcues) ? d.hotcues : [],
      setze: (index, stelle, text) => sende(setHotcue(neueId(), k, index, stelle), `Deck ${K}: ${text}`),
    },
    fokusZurueck,
  });
}

class Deckbedienung {
  /**
   * @param {string} kennung 'a' oder 'b'
   * @param {HTMLElement} platz Wohin die Kachel gehängt wird
   */
  constructor(kennung, platz) {
    this.kennung = kennung;
    const vorlage = /** @type {HTMLTemplateElement} */ (
      document.getElementById('deck-vorlage')
    );
    // `importNode` und nicht `content.cloneNode`: Ein Klon des Vorlageninhalts gehört
    // dem trägen Dokument der Vorlage, das keinen `body` hat. `LoopBereichEditor` baut
    // seine Symbole über `wurzel.ownerDocument`, und `ruesteSymbole` hängt das Sprite
    // an dessen `body`.
    const kachel = /** @type {DocumentFragment} */ (document.importNode(vorlage.content, true));
    this.wurzel = /** @type {HTMLElement} */ (kachel.querySelector('.deck'));
    this.wurzel.dataset.deck = kennung;

    // Das Ablagefeld des leeren Decks: Der Knopf holt die Bibliothek in den Blick —
    // derselbe Weg wie „Bibliothek“ im Einstieg, kein zweiter. (Seine Symbole bekommt
    // das Deck am Ende des Konstruktors.)
    const zurBibliothek = this.wurzel.querySelector('[data-rolle="bibliothek-oeffnen"]');
    if (zurBibliothek) {
      zurBibliothek.setAttribute('aria-label',
        `Bibliothek öffnen, um Deck ${kennung.toUpperCase()} zu beladen`);
      zurBibliothek.addEventListener('click', () => einstiegFokus('bibliothek'));
    }
    ruesteDateiKnopf(this.wurzel.querySelector('[data-rolle="datei-oeffnen"]'), {
      sagt: (satz) => { if (satz) this.zeigeMeldung(satz); else this.loescheMeldung(); },
      // Bis zur Wahl kann hier längst ein anderer Titel laufen; dann hilft nur noch Ziehen, der Knopf steht im leeren Deck.
      nimm: ({ pfad, name }) => { if (deckGibtHer(kennung, `laden ${pfad}`, 'die Datei hierher ziehen, um es zu ersetzen')) ladeInDeck(kennung, pfad, name); },
    });
    stueckAmDeck.karte(this.wurzel, kennung);

    // Der Pad-Reiter gehört dem Deck (siehe `setzePadReiter`). Ein Deck, das erst beim
    // Aufdrehen der Kanalzahl entsteht, beginnt mit der zuletzt getroffenen Wahl.
    setzePadReiter(zustand.padReiter, false, this.wurzel.querySelector('.pads'));

    // Jede Klappe dieses Decks gehört zu einer Gruppe: `name` macht sie gegenseitig
    // ausschliessend (HTML-Standard). Der Name trägt die Deckkennung, denn eine
    // gemeinsame Gruppe koppelte die Decks aneinander.
    for (const klappe of this.wurzel.querySelectorAll('.klappen > details')) {
      klappe.name = `klappen-${kennung}`;
    }

    /** @param {string} name */
    const r = (name) => this.wurzel.querySelector(`[data-rolle="${name}"]`);
    this.e = {
      name: r('name'),
      pfad: r('pfad'),
      laden: r('laden'),
      titel: r('titel'),
      position: r('position'),
      zeitJetzt: r('zeit-jetzt'),
      zeitRest: r('zeit-rest'),
      zeitGesamt: r('zeit-gesamt'),
      cue: r('cue'),
      play: r('play'),
      stop: r('stop'),
      entladen: r('entladen'),
      gain: r('gain'),
      gainWert: r('gain-wert'),
      faderKurve: r('fader-kurve'),
      trim: r('trim'),
      trimWert: r('trim-wert'),
      angleichen: r('trim-angleichen'),
      send: r('send'),
      sendWert: r('send-wert'),
      kfxEcho: r('kfx-echo'),
      kfxHall: r('kfx-hall'),
      kfxAnteil: r('kfx-anteil'),
      kfxAnteilWert: r('kfx-anteil-wert'),
      kfxZeitZeile: r('kfx-zeit-zeile'),
      kfxBeats: r('kfx-beats'),
      kfxZeitWert: r('kfx-zeit-wert'),
      kfxLaenge: r('kfx-laenge'),
      kfxLaengeMarke: r('kfx-laenge-marke'),
      kfxLaengeWert: r('kfx-laenge-wert'),
      kfxDaempfung: r('kfx-daempfung'),
      kfxDaempfungWert: r('kfx-daempfung-wert'),
      bpm: r('bpm'),
      iso: r('iso'),
      pfl: r('pfl'),
      xfadeWahl: r('xfade-wahl'),
      pitch: r('pitch'),
      pitchWert: r('pitch-wert'),
      pitchBpm: r('pitch-bpm'),
      pitchBereich: r('pitch-bereich'),
      pitchNull: r('pitch-null'),
      keylock: r('keylock'),
      folgtTempo: r('folgt-tempo'),
      filter: r('filter'),
      filterWert: r('filter-wert'),
      filterTyp: r('filter-typ'),
      guete: r('guete'),
      gueteWert: r('guete-wert'),
      boost: r('boost'),
      boostWert: r('boost-wert'),
      trennTief: r('trenn-tief'),
      trennTiefWert: r('trenn-tief-wert'),
      trennHoch: r('trenn-hoch'),
      trennHochWert: r('trenn-hoch-wert'),
      cut: r('cut'),
      cutWert: r('cut-wert'),
      eqMitte: r('eq-mitte'),
      eqVorgabe: r('eq-vorgabe'),
      eqMehr: r('eq-mehr'),
      eqMehrGriff: r('eq-mehr-griff'),
      tonart: r('tonart'),
      analyse: r('analyse'),
      folgt: r('folgt'),
      analyseDetail: r('analyse-detail'),
      bpmHinweis: r('bpm-hinweis'),
      analyseWarnung: r('analyse-warnung'),
      syncMaster: r('sync-master'),
      syncTempo: r('sync-tempo'),
      syncPhase: r('sync-phase'),
      syncDauer: r('sync-dauer'),
      syncStueck: r('sync-stueck'),
      syncLage: r('sync-lage'),
      ansicht: r('ansicht'),
      vergleich: r('vergleich'),
      vergleichVersatz: r('vergleich-versatz'),
      // Die Meldung des Decks und ihre Ansage fuer die Vorlesung.
      meldung: r('meldung'),
      meldungAnsage: r('meldung-ansage'),
    };
    /** Der Zeitgeber, der die Meldung des Decks wieder wegnimmt (0: keiner). */
    this.meldungZeitgeber = 0;
    /**
     * Der Satz zur Pitch-Grenze oder zum Key-Lock-Fehler dieses Decks — ein Zustand, kein Ereignis: Er steht, solange er
     * stimmt, und braucht keinen Zeitgeber. Er teilt sich die Leiste mit dem Ablehnungssatz einer Ladung (ein Ereignis, zwölf
     * Sekunden): Solange der steht, hat er Vorrang, danach kommt dieser zurück.
     * @type {{art: 'grenze'|'fehler', satz: string}|null}
     */
    this.tempoMeldung = null;
    bindeDeckTempo(this.wurzel, {
      deck: kennung,
      track: () => zustand.tracks.get(kennung),
      status: () => zustand.decks.get(kennung),
      senden: sendeUndBestaetige,
      neueId,
    });

    // Womit dieses Deck verglichen wird. Die Liste der Decks wird erst gefuellt, wenn
    // feststeht, welche es gibt - siehe `fuelleVergleichswahl`, gerufen aus
    // `setzeKanaele`.
    this.vergleichMit = leseVergleich(kennung);
    this.e.vergleich?.addEventListener('change', () => {
      this.uebernimmVergleich(this.e.vergleich.value || '');
      meldeVergleichssicht();
    });

    // ── Filter und Send in der engen Kachel
    //
    // In der breiten Kachel gibt es hier nichts zu tun: Die Hülle trägt
    // `display: contents`, der Griff `display: none`. Erst zwischen 301
    // und 366 px Kachelbreite wird aus der Hülle eine schwebende Klappe,
    // und dann braucht sie einen Schalter.
    if (this.e.eqMehr && this.e.eqMehrGriff) {
      const tafelId = `eq-mehr-${kennung}`;
      this.e.eqMehr.id = tafelId;
      this.e.eqMehrGriff.setAttribute('aria-controls', tafelId);
      this.e.eqMehrGriff.addEventListener('click', () => {
        const offen = this.e.eqMehr.dataset.offen !== 'true';
        setzDaten(this.e.eqMehr, 'offen', String(offen));
        setzAttr(this.e.eqMehrGriff, 'aria-expanded', String(offen));
        zustand.schmutzig = true;
      });
      // Eine Klappe, die nur die Maus wieder zubekommt, sperrt ein:
      // Escape schliesst sie und laesst den Fokus am Griff.
      this.e.eqMehr.addEventListener('keydown', (ereignis) => {
        if (ereignis.key !== 'Escape') return;
        setzDaten(this.e.eqMehr, 'offen', 'false');
        setzAttr(this.e.eqMehrGriff, 'aria-expanded', 'false');
        this.e.eqMehrGriff.focus();
      });
    }

    // Ansichtsmodus dieses Decks. Wird sofort gesetzt, nicht erst beim ersten
    // Zeichnen: Sonst blitzte beim Start kurz die Vorgabe auf, bevor die gemerkte Wahl
    // greift.
    this.setzeAnsicht(leseDeckansichten()[kennung], false);
    this.e.ansicht?.addEventListener('change', () => {
      this.setzeAnsicht(this.e.ansicht.value);
    });
    // Der Balken hinter dem Fader. Er trägt die Zahl und die Clip-Lampe: Sie sagen,
    // was in die Summe geht.
    this.anzeige = new Pegelanzeige({
      rms: r('pegel-rms'),
      spitze: r('pegel-spitze'),
      zahl: r('pegel-zahl'),
      clip: r('clip'),
    });
    // Und der Balken vor dem Fader. Ohne eigene Zahl und ohne eigene Lampe: Zwei
    // Zahlen nebeneinander wären eine zu viel, und übersteuern kann ein Kanal nur
    // dort, wo er in die Summe geht.
    this.anzeigeVorFader = new Pegelanzeige({
      rms: r('pegel-vor-rms'),
      spitze: r('pegel-vor-spitze'),
      zahl: null,
      clip: null,
    });

    // Die drei EQ-Bänder: Regler, Anzeige und die Kachel drumherum.
    this.eq = {};
    /** Die Hüllen der Drehregler, deren Aussehen dem Wert folgen muss. */
    this.drehHuellen = [];
    for (const band of [EqBand.LOW, EqBand.MID, EqBand.HIGH]) {
      const regler = r(`eq-${band}`);
      this.eq[band] = {
        regler,
        wert: r(`eq-${band}-wert`),
        // Der Bereich, gegen den dieser Knopf dreht.
        bereich: r(`eq-${band}-bereich`),
        kill: r(`kill-${band}`),
        kachel: regler?.closest('.eq-band') ?? null,
      };
      // Der Bereich beschreibt seinen Regler. Eine Beschreibung gilt auch von einem Element ohne
      // Kasten; die id trägt die Deckkennung, weil die Vorlage keine hat.
      const bereich = this.eq[band].bereich;
      if (regler && bereich) {
        bereich.id = `eq-${band}-bereich-${kennung}`;
        regler.setAttribute('aria-describedby', bereich.id);
      }
      ruesteDrehregler(regler);
      ruesteRad(regler);
      const huelle = regler?.closest('.dreh');
      if (huelle) this.drehHuellen.push(huelle);
    }
    // Der Filter ist derselbe Drehregler wie die drei Bänder — nur ohne
    // Kill-Zustand, deshalb steht er ausserhalb der Schleife.
    ruesteDrehregler(this.e.filter);
    ruesteRad(this.e.filter);
    const filterHuelle = this.e.filter?.closest('.dreh');
    if (filterHuelle) this.drehHuellen.push(filterHuelle);

    // Der Trim: derselbe Drehregler, im Kopf des Kanalzugs.
    ruesteDrehregler(this.e.trim);
    ruesteRad(this.e.trim);
    const trimHuelle = this.e.trim?.closest('.dreh');
    if (trimHuelle) this.drehHuellen.push(trimHuelle);

    // Der Effekt-Send: derselbe Drehregler, letztes Band der Reihe. Ohne `dreh-mitte` -
    // sein neutraler Wert ist der obere Anschlag (100 %), nicht die Mitte.
    ruesteDrehregler(this.e.send);
    ruesteRad(this.e.send);
    const sendHuelle = this.e.send?.closest('.dreh');
    if (sendHuelle) this.drehHuellen.push(sendHuelle);

    // Die senkrechten Schieber dieser Kachel bekommen das Rad ebenfalls:
    // Pitch, Kanal-Fader, Resonanz. Sie werden hier gerüstet und nicht in
    // der Schleife am Dateiende — die Kachel entsteht erst jetzt aus der
    // Vorlage, und ein Deck C kann Stunden später dazukommen.
    for (const schieber of this.wurzel.querySelectorAll(
      'input[type="range"].schieber:not([data-rolle="position"])',
    )) {
      ruesteRad(/** @type {HTMLInputElement} */ (schieber));
    }
    /** Tempo in Prozent und der gewählte Reglerbereich. */
    this.pitchProzent = 0;
    this.pitchBereich = PITCH_BEREICHE[0];
    /** Ob Zeiger oder Tastatur den Pitchregler gerade wirklich bedienen. */
    this.pitchInBedienung = false;
    /** Ein gehaltener Pitch-Bend: `null` oder `{ zeitgeber }`. Das Basistempo bleibt in `pitchProzent`. */
    this.bend = null;
    /** Filterstellung −1…+1 und Güte, wie die Oberfläche sie kennt. */
    this.filterStellung = 0;
    this.guete = 0.70710678;
    /** Welchen Filter der Regler bedient. `sweep` ist die Vorgabe. */
    this.filterTypWahl = Filtertyp.SWEEP;
    /** Trim in Dezibel, −12…+12. Null ist neutral. */
    this.trimDb = 0;
    /**
     * Der Effekt-Send dieses Kanals, 0…1. 1,0 ist die Vorgabe.
     */
    this.sendAnteil = 1;
    /**
     * Der Insert-Slot dieses Kanals, wie die Oberflaeche ihn fuehrt. Dieselben
     * Vorgaben wie `KanalEffektBericht::default` in der Engine - umgangen, und
     * dann aendert er kein Bit.
     *
     * `bpm` und `bpmBezug` stehen hier nur zum Anzeigen: Sie kommen aus dem Bericht
     * und gehen nie zurueck.
     */
    this.kfx = {
      typ: 'echo',
      umgangen: true,
      anteil: 0,
      beats: 0.5,
      bpm: 128,
      bpmBezug: 'sequenzer',
      laenge: 2,
      daempfung: 0.5,
    };
    /**
     * Welchen Schieber des Slots die Hand gerade haelt, oder `null`.
     *
     * Dieselbe Sperre wie `haeltFx` am Master und aus demselben Grund:
     * `zeichne` laeuft in jedem Bild, und ohne sie zerrte der Bericht an
     * dem Regler, den man gerade zieht.
     */
    this.kfxHaelt = null;
    /**
     * Die Kurve des Kanalfaders: `linear` deutet die Reglerstellung unveraendert als
     * Dezibel — die Vorgabe. Reine UI-Deutung; die Engine sieht nur die fertige
     * Dezibelzahl aus `setDeckGain`.
     */
    this.faderKurve = KANALFADER_KURVE_VORGABE;
    /**
     * Die Kennlinie der drei Bänder: oberer Anschlag in Dezibel und unterer im
     * EQ-Modus. Die Vorgaben stehen in `protocol.js` und müssen zu `dsp/eq.rs` passen
     * — im Isolator-Modus gilt `cutDb` nicht.
     */
    this.boostDb = Grenzen.BOOST_DB_VORGABE;
    this.cutDb = Grenzen.CUT_DB_VORGABE;
    /**
     * Die beiden Trennfrequenzen des Isolators in Hertz. Vorgabe 250 / 2500 —
     * dieselben Zahlen wie in `dsp/eq.rs`.
     */
    this.trennTiefHz = Grenzen.TRENNUNG_1_VORGABE;
    this.trennHochHz = Grenzen.TRENNUNG_2_VORGABE;
    this.vorgabeGelegt = false;
    /** Reglerstellungen 0…1, wie die Oberfläche sie eingestellt hat. */
    this.eqStellung = { [EqBand.LOW]: 0.5, [EqBand.MID]: 0.5, [EqBand.HIGH]: 0.5 };
    /**
     * Die Stellung, die eine gedrückte Kill-Taste sich gemerkt hat — oder
     * `null`, wenn sie nicht steht.
     *
     * Eine Wahrheit: Quelle ist immer `eqStellung`. Diese Zahl hier ist nur der
     * Rückweg.
     */
    this.killMerk = { [EqBand.LOW]: null, [EqBand.MID]: null, [EqBand.HIGH]: null };
    this.isolator = true;

    // Die Loop-Knöpfe einmal bauen.
    this.loopKnoepfe = [];
    // Auch als Feld: Laeuft eine Schleife, die zu keiner Taste passt, wird
    // das am Behaelter vermerkt.
    this.loopBehaelter = r('loops');
    const loopBehaelter = this.loopBehaelter;
    for (const beats of LOOP_LAENGEN) {
      const knopf = document.createElement('button');
      knopf.type = 'button';
      knopf.className = 'loop-knopf';
      knopf.textContent = beats < 1 ? `1/${Math.round(1 / beats)}` : String(beats);
      knopf.setAttribute('aria-pressed', 'false');
      knopf.disabled = true;
      loopBehaelter?.append(knopf);
      this.loopKnoepfe.push({ knopf, beats });
    }
    this.loopLaenge = null;

    // Loop-In und Loop-Out: die Schleife von Hand, ohne Beatgrid.
    //
    // Die Beatloop-Knöpfe darüber können nur, was das Beatgrid hergibt.
    /** Gemerkte Loop-In-Marke in Sekunden, oder `null`. */
    this.loopVon = null;
    /** Ob sie frei liegt (Umschalt) statt auf dem Schlag. */
    this.loopVonFrei = false;
    /** Erster Hotcue einer Umschalt+Klick-Spanne, oder `null`. */
    this.cueSpanne = null;
    /** Gelöschte Hotcues, die ein Druck noch zurückholt. */
    this.cueRueckweg = erstelleCueRueckweg();
    this.loopInKnopf = null;
    this.loopOutKnopf = null;
    if (loopBehaelter) {
      const handSchleife = document.createElement('div');
      handSchleife.className = 'loop-hand';
      // Symbol und Wort; ob die Schleife läuft, sagt `aria-pressed` am Out-Knopf, nicht
      // ein Wortwechsel.
      for (const [rolle, sym, wort, titel] of [
        ['in', 'loopein', 'In', 'Loop-Anfang hier setzen'],
        ['out', 'loopaus', 'Out', 'Loop-Ende hier setzen und die Schleife starten'],
      ]) {
        const knopf = document.createElement('button');
        knopf.type = 'button';
        knopf.className = 'loop-knopf loop-knopf-hand';
        knopf.dataset.loopHand = rolle;
        knopf.replaceChildren(...symbolUndWort(sym, wort));
        knopf.setAttribute('aria-label', titel);
        knopf.title = titel;
        knopf.setAttribute('aria-pressed', 'false');
        knopf.disabled = true;
        handSchleife.append(knopf);
        if (rolle === 'in') this.loopInKnopf = knopf;
        else this.loopOutKnopf = knopf;
      }
      loopBehaelter.after(handSchleife);
      // Der Hinweis am Wort „Loop“ (`setzeLoopBasis`) gilt nicht über den Tasten: Dort ginge er nach dem Klick auf und läge auf der
      // Reihe darunter.
      loopBehaelter.title = '';
      handSchleife.title = '';
    }

    // Die acht Hotcue-Knöpfe einmal bauen. Sie ändern nur ihre Farbe,
    // nie ihre Zahl — sonst müsste man beim Auflegen lesen statt greifen.
    this.hotcueKnoepfe = [];
    const behaelter = r('hotcues');
    for (let i = 0; i < ANZAHL_HOTCUES; i++) {
      const knopf = document.createElement('button');
      knopf.type = 'button';
      knopf.className = 'hotcue';
      knopf.textContent = String(i + 1);
      knopf.style.setProperty('--hotcue-farbe', HOTCUE_FARBEN[i]); knopf.style.setProperty('--hotcue-schrift', HOTCUE_SCHRIFT[i]);
      knopf.disabled = true;
      behaelter?.append(knopf);
      this.hotcueKnoepfe.push(knopf);
    }

    // Acht Sprungknöpfe: vier Weiten mal zwei Richtungen. Wie die Hotcues
    // einmal gebaut — sie ändern nie ihre Beschriftung.
    this.sprungKnoepfe = [];
    const sprungFlaeche = r('spruenge');
    const weiten = SPRUNGWEITEN.map((w) => -w).concat(SPRUNGWEITEN);
    for (const beats of weiten) {
      const knopf = document.createElement('button');
      knopf.type = 'button';
      knopf.className = 'sprung';
      // Das Vorzeichen als Pfeil, nicht als Minus: Ein „−4" liest sich wie
      // ein Messwert, ein „◀4" wie eine Richtung.
      knopf.textContent = `${beats < 0 ? '−' : '+'}${Math.abs(beats)}`;
      knopf.dataset.beats = String(beats);
      knopf.setAttribute('aria-label',
        `${Math.abs(beats)} Beats ${beats < 0 ? 'zurück' : 'vor'}`);
      knopf.disabled = true;
      sprungFlaeche?.append(knopf);
      this.sprungKnoepfe.push(knopf);
    }

    this.wellenformBehaelter = r('wellenform');
    this.loopEditor = new LoopBereichEditor({
      deck: kennung,
      wurzel: this.wurzel,
      hand: this.loopBehaelter?.parentElement.querySelector('.loop-hand'),
      welle: this.wellenformBehaelter,
      setze: (von, bis, generation) => {
        if (generation !== (zustand.tracks.get(kennung)?.generation ?? null)) return { grund: 'Track gewechselt · Bereich neu wählen.' };
        const id = neueId();
        this.loopVon = null;
        this.loopLaenge = null;
        return sende(setLoop(id, kennung, von, bis), `Deck ${kennung.toUpperCase()}: Loop-Bereich angefragt`) ? id : false;
      },
      // Ganze Quellframes, gebunden an die Ladegeneration (`quelleVersion`).
      setzeFrames: (von, bis, generation) => {
        if (generation !== (zustand.tracks.get(kennung)?.generation ?? null)) return { grund: 'Track gewechselt · Bereich neu wählen.' };
        const id = neueId();
        this.loopVon = null;
        this.loopLaenge = null;
        return sende(setLoopFrames(id, kennung, generation, von, bis), `Deck ${kennung.toUpperCase()}: Loop in Frames angefragt`) ? id : false;
      },
      aus: (generation) => {
        if (generation !== (zustand.tracks.get(kennung)?.generation ?? null)) return { grund: 'Track gewechselt · Bereich neu wählen.' };
        const id = neueId();
        return sende(clearLoop(id, kennung), `Deck ${kennung.toUpperCase()}: Loop aus angefragt`) ? id : false;
      },
      anhoeren: (von, generation) => {
        if (generation !== (zustand.tracks.get(kennung)?.generation ?? null)) return;
        if (sende(seek(neueId(), kennung, von), null)) sende(play(neueId(), kennung), `Deck ${kennung.toUpperCase()}: Loop anhören angefragt`);
      },
      anhalten: (generation) => {
        if (generation !== (zustand.tracks.get(kennung)?.generation ?? null)) return;
        sende(pause(neueId(), kennung), `Deck ${kennung.toUpperCase()}: Pause angefragt`);
      },
      glaetten: (sanft, generation) => {
        if (generation !== (zustand.tracks.get(kennung)?.generation ?? null)) return { grund: 'Track gewechselt · Glättung neu wählen.' };
        const id = neueId();
        return sende(setLoopNaht(id, kennung, sanft), `Deck ${kennung.toUpperCase()}: Übergang glätten ${sanft ? 'an' : 'aus'} angefragt`) ? id : false;
      },
    });
    // Der Öffner des Loop-Bereichs neben In und Out: Stift und „Loop“ — derselbe
    // Baustein wie seine Nachbarn.
    const loopOeffner = this.loopEditor.oeffner;
    if (loopOeffner) {
      loopOeffner.replaceChildren(...symbolUndWort('stift', 'Loop'));
      const satz = loopOeffner.getAttribute('aria-label');
      if (satz) loopOeffner.title = satz;
      // Slip gehört zu Schleife und Sprung.
      const slip = document.createElement('button');
      slip.type = 'button';
      slip.className = 'loop-knopf loop-knopf-hand slip-knopf';
      slip.replaceChildren(...symbolUndWort('slip', 'Slip'));
      slip.title = 'Slip: Der Track läuft unter Schleife und Sprung weiter';
      slip.setAttribute('aria-label', slip.title);
      slip.setAttribute('aria-pressed', 'false');
      slip.disabled = true;
      slip.addEventListener('click', () => sende(setSlip(neueId(), kennung, slip.getAttribute('aria-pressed') !== 'true'), null));
      loopOeffner.after(slip);
      this.slipKnopf = slip;
    }
    this.transferPlakette = new TransferPlakette({ deck: kennung, wurzel: this.wurzel,
      ort: this.wurzel.querySelector('[data-rolle="analyse"]') });
    this.uebersicht = new Uebersicht(this.wellenformBehaelter);
    // Die Arbeitswellenform darunter: acht Sekunden um die Position.
    this.nahCanvas = r('wf-nah');
    this.ausschnitt = this.nahCanvas ? new Ausschnitt(this.nahCanvas) : null;
    this.bandpegel = new Bandpegel(r('kanal-baender'));
    // Bekommt die Leinwand eine (andere) Fläche, meldet es ihr Beobachter
    // nach dem Bild — das nächste zeichnet sie in der neuen Grösse.
    if (this.ausschnitt) {
      this.ausschnitt.beiGroesse = () => { zustand.schmutzig = true; };
    }
    this.geholteUrl = null;
    /** Die geholten Kurvendaten. Die Vergleichstafel liest sie mit. */
    this.wellenformDaten = null;

    /** Solange der Nutzer zieht, bestimmt er die Anzeige — nicht die Engine. */
    this.zieht = false;

    /**
     * Anfangs `true`: Das erste Bild ist für jedes Deck ein Nachholen.
     */
    this.uebersprungen = true;

    this.hatFlaeche = true;
    /**
     * Was die beiden Beobachter der Karte zuletzt gemeldet haben
     * (`flaechenMass`, `flaechenLage`): Hat sie eine Fläche, und schneidet
     * die den Ausschnitt des Fensters samt Vorlauf? Anfangs beide `true`,
     * aus demselben Grund wie `hatFlaeche`.
     */
    this.hatMass = true;
    this.imBild = true;
    /** Ob `pruefeFlaeche` die Lage schon einmal selbst gemessen hat. */
    this.lageGemessen = false;
    flaechenBesitzer.set(this.wurzel, this);
    flaechenMass.observe(this.wurzel, { box: 'border-box' });
    flaechenLage.observe(this.wurzel);

    if (this.e.name) this.e.name.textContent = kennung.toUpperCase();
    this.verdrahte();
    platz.replaceChildren(this.wurzel);
    // Die Symbole der Vorlage füllt jedes Deck selbst: `fuelleSymbole(document)` läuft
    // einmal beim Modulstart und sieht ein Deck nicht, das erst mit der Kanalzahl
    // entsteht. Erst nach dem Einhängen: Solange die Kachel im Fragment der Vorlage
    // liegt, ist ihr `ownerDocument` das leere Dokument des `<template>` — es hat
    // keinen `body`, in den das Sprite gehört.
    fuelleSymbole(this.wurzel);
  }

  verdrahte() {
    const k = this.kennung;

    this.e.laden?.addEventListener('click', () => {
      const pfad = this.e.pfad?.value.trim();
      if (!pfad) {
        notiere(`Deck ${k.toUpperCase()}: kein Pfad eingegeben`, 'schlecht');
        return;
      }
      // Derselbe Weg wie aus der Bibliothek: nur so weiß der Fehlerzweig
      // später, zu welchem Deck eine Meldung gehört.
      if (deckGibtHer(k, `laden ${pfad}`, 'noch einmal klicken, um es zu ersetzen', this.e.laden)) ladeInDeck(k, pfad, pfad);
    });

    // Ein Titel aus dem Explorer lädt wie einer aus der Bibliothek, mit derselben Rückfrage am spielenden Deck.
    nimmtDateien(this.wurzel, {
      wort: () => `Auf Deck ${k.toUpperCase()} laden`,
      leuchte: (deck, an) => deck.classList.toggle('deck-ziel', an),
      // Ein Satz steht auf dem Schirm; liegt das Stück auf dem Deck, ist der weg.
      rahmen: (deck) => [deck.querySelector('.wellen'), deck].map((e) => e.getBoundingClientRect()).find((r) => r.width),
      nimm: () => ({ pfad, name }) => { if (deckGibtHer(k, `laden ${pfad}`, 'noch einmal ablegen, um es zu ersetzen')) ladeInDeck(k, pfad, name); },
    });

    this.e.pfad?.addEventListener('keydown', (ev) => {
      // Eine gehaltene Taste drückt weiter: Sie beantwortete die Rückfrage am spielenden Deck, die sie selbst gestellt hat.
      if (ev.key === 'Enter' && !ev.repeat) this.e.laden?.click();
    });

    this.e.play?.addEventListener('click', () => {
      const laeuft = zustand.decks.get(k)?.laeuft ?? false;
      sende(
        laeuft ? pause(neueId(), k) : play(neueId(), k),
        `Deck ${k.toUpperCase()}: ${laeuft ? 'Pause' : 'Abspielen'}`,
      );
    });

    this.e.stop?.addEventListener('click', () => {
      sende(stop(neueId(), k), `Deck ${k.toUpperCase()}: Stopp`);
    });

    // ── Der Cue-Knopf
    //
    // Druck und Loslassen sind zwei Befehle; was sie tun, entscheidet die Engine nach dem Vorbild eines DJ-Spielers. Jedes Ende
    // des Haltens ist ein Loslassen: pointerup, pointercancel, die verlorene Erfassung, der Fokusverlust und das
    // Wegschalten des Fensters (`alleBendsLoesen`) — sonst spielte ein gehaltenes Deck weiter, ohne dass jemand hält.
    this.cueGehalten = false;
    this.e.cue?.addEventListener('pointerdown', (ev) => {
      if (ev.button !== 0) return;
      ev.preventDefault();
      try { this.e.cue.setPointerCapture(ev.pointerId); } catch { /* ohne Erfassung kommt pointerup trotzdem */ }
      this.cueDruecken();
    });
    for (const ende of ['pointerup', 'pointercancel', 'lostpointercapture']) {
      this.e.cue?.addEventListener(ende, () => this.cueLoslassen());
    }
    this.e.cue?.addEventListener('keydown', (ev) => {
      if (ev.key !== ' ' && ev.key !== 'Enter') return;
      ev.preventDefault();
      ev.stopPropagation();
      if (!ev.repeat) this.cueDruecken();
    });
    this.e.cue?.addEventListener('keyup', (ev) => {
      if (ev.key !== ' ' && ev.key !== 'Enter') return;
      ev.preventDefault();
      ev.stopPropagation();
      this.cueLoslassen();
    });
    this.e.cue?.addEventListener('blur', () => this.cueLoslassen());

    // ── Sync ────────────────────────────────────────────────
    //
    // Die ganze Rechnung liegt in der Engine — sie kennt beide Beatgrids
    // und beide Positionen. Von hier geht nur der Wunsch hinaus.
    this.e.syncMaster?.addEventListener('change', () => {
      // Ein Klick auf ein bereits fuehrendes Deck hebt die Wahl auf. Sonst
      // gaebe es keinen Weg zurueck zu „kein Master“, ohne das andere Deck
      // anzufassen.
      const an = this.e.syncMaster.checked;
      sendeUndBestaetige(
        setSyncMaster(neueId(), an ? k : null),
        an ? `Deck ${k.toUpperCase()} führt` : 'Kein Tempogeber mehr',
      );
    });

    this.e.syncTempo?.addEventListener('click', () => {
      sendeUndBestaetige(
        syncTempo(neueId(), k),
        `Deck ${k.toUpperCase()}: Tempo angeglichen`,
      );
    });

    this.e.syncPhase?.addEventListener('click', () => {
      sendeUndBestaetige(
        syncPhase(neueId(), k),
        `Deck ${k.toUpperCase()}: Phase angeglichen`,
      );
    });

    for (const knopf of this.sprungKnoepfe) {
      knopf.addEventListener('click', () => {
        const beats = Number(knopf.dataset.beats);
        this.springe(beats);
      });
    }

    this.e.syncDauer?.addEventListener('change', () => {
      const an = this.e.syncDauer.checked;
      sendeUndBestaetige(
        setSyncDauer(neueId(), k, an),
        `Deck ${k.toUpperCase()}: ${an ? 'wird gehalten' : 'läuft frei'}`,
      );
    });
    // Am Stück statt an einem Deck. Die Taste antwortet sofort, der Bericht stellt sie nach.
    this.e.syncStueck?.addEventListener('click', () => {
      const an = this.e.syncStueck.getAttribute('aria-pressed') !== 'true';
      const haenge = () => {
        this.stueckWill = false;
        if (!sendeUndBestaetige(setSyncDauer(neueId(), k, an, true), `Deck ${k.toUpperCase()}: ${an ? 'hängt am Stück' : 'läuft frei'}`)) return;
        this.stueckTatUm = performance.now();
        setzAttr(this.e.syncStueck, 'aria-pressed', String(an));
      };
      if (!an) { haenge(); return; }
      this.stueckWill = true;
      stueckAmDeck.sobaldGeladen(() => { if (this.stueckWill) haenge(); },
        () => { this.stueckWill = false; notiere(`Deck ${k.toUpperCase()}: Dein Stück ist nicht geladen`, 'schlecht'); });
      if (this.stueckWill) setzAttr(this.e.syncStueck, 'aria-pressed', 'true');
    });

    this.e.entladen?.addEventListener('click', () => {
      if (!deckGibtHer(k, 'entladen', 'noch einmal klicken, um es zu entladen', this.e.entladen)) return;
      sende(unloadTrack(neueId(), k), `Deck ${k.toUpperCase()}: entladen`);
      zustand.tracks.delete(k);
      this.loescheMeldung();
      this.ladeWellenform('');
    });

    this.e.position?.addEventListener('pointerdown', () => {
      this.zieht = true;
    });
    for (const ereignis of ['pointerup', 'pointercancel', 'blur']) {
      this.e.position?.addEventListener(ereignis, () => {
        this.zieht = false;
      });
    }
    this.e.position?.addEventListener('input', () => {
      zustand.schmutzig = true;
    });
    this.e.position?.addEventListener('change', () => {
      const dauerS = zustand.decks.get(k)?.dauerS ?? 0;
      // Gegen den eigenen `max`, nicht gegen SCHIEBER_MAX: Der Bereich
      // richtet sich nach der Tracklänge (siehe `zeichne`).
      const stufen = Number(this.e.position.max) || SCHIEBER_MAX;
      const ziel = (Number(this.e.position.value) / stufen) * dauerS;
      this.zieht = false;
      sende(seek(neueId(), k, ziel), `Deck ${k.toUpperCase()}: springe auf ${zeit(ziel)}`);
    });

    // Crossfader-Seite dieses Kanals.
    //
    // Der Zustand kommt aus der Mischung, nicht aus dem Klick: Gedrueckt wird
    // gemeldet, was die Engine bestaetigt hat.
    this.e.pfl?.addEventListener('click', () => {
      const an = !(zustand.pfl.get(k) ?? false);
      zustand.pfl.set(k, an);
      zustand.schmutzig = true;
      sende(
        setPfl(neueId(), k, an),
        `Deck ${k.toUpperCase()}: Vorhören ${an ? 'an' : 'aus'}`,
      );
    });

    for (const knopf of this.e.xfadeWahl?.querySelectorAll('.xfade-knopf') ?? []) {
      knopf.addEventListener('click', () => {
        const seite = knopf.dataset.seite;
        sende(setXfadeSeite(neueId(), k, seite),
          `Deck ${k.toUpperCase()}: Crossfader-Seite ${seite === 'durch' ? 'durch' : seite.toUpperCase()}`);
      });
    }

    for (const band of [EqBand.LOW, EqBand.MID, EqBand.HIGH]) {
      this.eq[band].regler?.addEventListener('input', () => {
        const u = Number(this.eq[band].regler.value) / 1000;
        this.eqStellung[band] = u;
        // Hand am Regler heisst: Der gemerkte Rückweg der Kill-Taste ist
        // veraltet. Das gilt für Ziehen, Rad und Pfeiltasten gleichermassen
        // — alle drei melden `input`.
        this.killMerk[band] = null;
        zustand.bedienung = true; // kein Vollbild je Zugschritt
        sende(setEq(neueId(), k, band, u, this.isolator), null);
      });
      // Doppelklick setzt zurück auf neutral — die übliche Geste am Mixer.
      this.eq[band].regler?.addEventListener('dblclick', () => {
        this.setzeBand(band, 0.5);
      });
      // Die Kill-Taste. Kein neuer Befehl: Sie schickt dasselbe `setEq`, nur mit 0 bzw.
      // mit dem gemerkten Wert.
      this.eq[band].kill?.addEventListener('click', () => {
        const steht = this.killMerk[band];
        if (steht === null) {
          const vorher = this.eqStellung[band];
          this.setzeBand(band, 0);
          this.killMerk[band] = vorher;
        } else {
          this.setzeBand(band, steht);
        }
      });
    }

    for (const { knopf, beats } of this.loopKnoepfe) {
      knopf.addEventListener('click', () => {
        const laeuft = zustand.decks.get(k)?.loopAn ?? false;
        if (laeuft && this.loopLaenge === beats) {
          this.loopLaenge = null;
          sende(clearLoop(neueId(), k), `Deck ${k.toUpperCase()}: Schleife aus`);
        } else {
          this.loopLaenge = beats;
          sende(
            setBeatloop(neueId(), k, beats),
            `Deck ${k.toUpperCase()}: Schleife über ${beats} Beats`,
          );
        }
      });
    }

    // Den Loop-Bereich in der Wellenform aufziehen.
    //
    // Die Übersicht zeigt die ganze Datei, also ist die Umrechnung eine
    // Dreisatzrechnung: Anteil der Breite mal Dauer.
    const wf = this.wellenformBehaelter;
    if (wf) {
      const wahl = document.createElement('div');
      wahl.className = 'wf-loopwahl';
      wahl.hidden = true;
      wf.append(wahl);

      /** Sekunde unter dem Zeiger. */
      const sekundeBei = (ereignis) => {
        const r = wf.getBoundingClientRect();
        const dauer = zustand.decks.get(k)?.dauerS ?? 0;
        if (r.width < 1 || dauer <= 0) return null;
        const anteil = (ereignis.clientX - r.left) / r.width;
        return Math.max(0, Math.min(dauer, anteil * dauer));
      };
      /** Der aufgezogene Bereich auf seinen Schlägen; mit Umschalt genau, wie er gezogen ist. */
      const bereich = (a, b, frei) => schleifeAufSchlag(deckRaster(zustand.tracks.get(k)), { s: a, frei }, { s: b, frei },
        zustand.decks.get(k)?.dauerS ?? 0);

      let ziehtVon = null;
      let startX = 0;
      let aufMarke = false;

      wf.addEventListener('pointerdown', (ereignis) => {
        if (ereignis.button !== 0) return;
        if (!zustand.decks.get(k)?.hatTrack) return;
        const s = sekundeBei(ereignis);
        if (s === null) return;
        // Zwei Auswahlen nebeneinander gibt es nicht.
        //
        // Ohne `preventDefault` beginnt der Browser beim Ziehen seine eigene Textauswahl -
        // und markiert dabei blau, was gerade unter dem Zeiger liegt.
        ereignis.preventDefault();
        window.getSelection()?.removeAllRanges();
        ziehtVon = s;
        startX = ereignis.clientX;
        aufMarke = ereignis.target instanceof Element && !!ereignis.target.closest('.wf-titelmarke, button');
        wf.setPointerCapture(ereignis.pointerId);
      });

      wf.addEventListener('pointermove', (ereignis) => {
        if (ziehtVon === null) return;
        const s = sekundeBei(ereignis);
        if (s === null) return;
        const dauer = zustand.decks.get(k)?.dauerS ?? 1;
        const { von, bis } = bereich(ziehtVon, s, ereignis.shiftKey);
        wahl.hidden = Math.abs(ereignis.clientX - startX) < 5;
        wahl.style.left = `${von / dauer * 100}%`;
        wahl.style.width = `${(bis - von) / dauer * 100}%`;
      });

      const beenden = (ereignis) => {
        if (ziehtVon === null) return;
        const weit = Math.abs(ereignis.clientX - startX) >= 5;
        const s = sekundeBei(ereignis);
        const von = ziehtVon;
        ziehtVon = null;
        wahl.hidden = true;
        if (s === null) return;
        if (!weit) {
          if (!aufMarke) sende(seek(neueId(), k, von), `Deck ${k.toUpperCase()}: springe auf ${zeit(von)}`);
          return;
        }
        const schleife = bereich(von, s, ereignis.shiftKey);
        this.loopVon = null;
        this.loopLaenge = null;
        sende(
          setLoop(neueId(), k, schleife.von, schleife.bis, schleife.imTakt),
          `Deck ${k.toUpperCase()}: Schleife ${zeit(schleife.von)} – ${zeit(schleife.bis)}`,
        );
      };
      wf.addEventListener('pointerup', beenden);
      wf.addEventListener('pointercancel', () => {
        ziehtVon = null;
        wahl.hidden = true;
      });

      // Titelgebundene Marken: Rechtsklick auf die Übersicht öffnet das kleine Menü —
      // setzen an dieser Stelle, oder für die Marke darunter springen, benennen,
      // löschen. Ohne Track bleibt das Menü des Browsers.
      wf.addEventListener('contextmenu', (ereignis) => {
        if (!zustand.decks.get(k)?.hatTrack) return;
        const markeEl = ereignis.target instanceof Element ? ereignis.target.closest('.wf-titelmarke') : null;
        if (markeEl) {
          ereignis.preventDefault();
          titelmarkeMitTaste(markeEl);
          return;
        }
        const s = sekundeBei(ereignis);
        if (s === null) return;
        ereignis.preventDefault();
        titelmarkenMenueAmDeck(k, s, ereignis.clientX, ereignis.clientY, wf.getBoundingClientRect().width);
      });
      // Der Tastaturweg: Jede Marke ist ein Fokusziel der Übersicht. Enter und Leertaste öffnen ihr Menü an ihr;
      // beim Schliessen kehrt der Fokus auf die Marke zurück.
      const titelmarkeMitTaste = (markeEl) => {
        const d = zustand.decks.get(k);
        const id = Number(markeEl.dataset.marke);
        const marke = (Array.isArray(d?.titelMarken) ? d.titelMarken : []).find((m) => m.id === id);
        if (!marke) return;
        const r = markeEl.getBoundingClientRect();
        titelmarkenMenueAmDeck(k, marke.s, r.left + 2, r.top + Math.min(r.height, 24),
          wf.getBoundingClientRect().width, markeEl, marke);
      };
      wf.addEventListener('keydown', (ereignis) => {
        const markeEl = ereignis.target instanceof Element ? ereignis.target.closest('.wf-titelmarke') : null;
        if (!markeEl || (ereignis.key !== 'Enter' && ereignis.key !== ' ')) return;
        ereignis.preventDefault();
        ereignis.stopPropagation();
        titelmarkeMitTaste(markeEl);
      });
    }

    // IN merkt die Stelle, OUT schliesst die Schleife.
    //
    // Gemeint ist die Stelle, die man hört, auf ihrem Schlag: Am Bluetooth-Kopfhörer liegt sie rund 200 ms
    // hinter der gemeldeten, und daneben läge der falsche Schlag.
    this.loopInKnopf?.addEventListener('click', (ev) => {
      const pos = this.griffStelle(ev.shiftKey);
      if (pos === null) return;
      this.loopVon = pos;
      this.loopVonFrei = ev.shiftKey;
      notiere(`Deck ${k.toUpperCase()}: Loop-Anfang bei ${zeit(pos)}`, 'gut');
      // Kein `this.zeichne()` von Hand: Die Methode nimmt `bedienbar` als Parameter, und
      // ein Aufruf ohne ihn sperrt jeden Knopf im Deck.
    });

    this.loopOutKnopf?.addEventListener('click', (ev) => {
      const pos = this.griffStelle(true);
      if (pos === null) return;
      // Läuft schon eine Schleife, ist OUT der Ausschalter. Sonst bräuchte
      // es einen dritten Knopf für etwas, das dieser mit erledigen kann.
      if (zustand.decks.get(k)?.loopAn) {
        this.loopVon = null;
        this.loopLaenge = null;
        sende(clearLoop(neueId(), k), `Deck ${k.toUpperCase()}: Schleife aus`);
        return;
      }
      if (this.loopVon === null) {
        notiere(`Deck ${k.toUpperCase()}: erst IN drücken, dann OUT`, 'schlecht');
        return;
      }
      // Rückwärts gesetzte Marken werden getauscht statt abgewiesen: Wer
      // OUT vor IN drückt, meint denselben Bereich. Eine Fehlermeldung wäre
      // hier Pedanterie.
      const { von, bis, imTakt } = schleifeAufSchlag(deckRaster(zustand.tracks.get(k)),
        { s: this.loopVon, frei: this.loopVonFrei }, { s: pos, frei: ev.shiftKey }, zustand.decks.get(k)?.dauerS ?? 0);
      this.loopVon = null;
      // Die Länge gehört keinem Beatloop-Knopf — das merkt sich die Anzeige
      // über `loopLaenge = null`, und der Behälter zeigt „fremde Schleife".
      this.loopLaenge = null;
      sende(
        setLoop(neueId(), k, von, bis, imTakt),
        `Deck ${k.toUpperCase()}: Schleife ${zeit(von)} – ${zeit(bis)}`,
      );
    });

    this.hotcueKnoepfe.forEach((knopf, i) => {
      knopf.addEventListener('click', (ev) => {
        const cues = zustand.decks.get(k)?.hotcues ?? [];
        const gesetzt = cues[i] != null;
        // Umschalt meint auch hier „genau an dieser Stelle“: So lässt sich ein Cue verlegen, ohne die Rückholfrist abzuwarten.
        if (!ev.shiftKey && this.holeHotcueZurueck(i)) return;

        // Umschalt + Klick spannt eine Schleife zwischen zwei Hotcues.
        //
        // Zwei Cues, die man ohnehin gesetzt hat, sind die genauesten
        // Loop-Grenzen, die es im Track gibt — sie liegen dort, wo jemand
        // sie hingelegt hat, nicht dort, wo ein Beatgrid sie vermutet.
        if (ev.shiftKey && gesetzt) {
          if (this.cueSpanne === null || this.cueSpanne === i || cues[this.cueSpanne] == null) {
            this.cueSpanne = i;
            notiere(
              `Deck ${k.toUpperCase()}: Schleife ab Cue ${i + 1} — Umschalt+Klick auf einen zweiten Cue`,
              'gut',
            );
            return;
          }
          const a = Math.min(cues[this.cueSpanne], cues[i]);
          const b = Math.max(cues[this.cueSpanne], cues[i]);
          const erster = this.cueSpanne + 1;
          this.cueSpanne = null;
          this.loopVon = null;
          this.loopLaenge = null;
          sende(
            setLoop(neueId(), k, a, b, istImTakt(deckRaster(zustand.tracks.get(k)), a, b)),
            `Deck ${k.toUpperCase()}: Schleife Cue ${erster} → ${i + 1} (${zeit(a)} – ${zeit(b)})`,
          );
          return;
        }

        if (gesetzt) {
          sende(jumpHotcue(neueId(), k, i), null);
        } else {
          const stelle = this.griffStelle(ev.shiftKey);
          if (stelle !== null) sende(setHotcue(neueId(), k, i, stelle), `Deck ${k.toUpperCase()}: Cue ${i + 1} gesetzt`);
        }
      });
      // Rechtsklick löscht. Das Kontextmenü würde hier nur stören.
      knopf.addEventListener('contextmenu', (ev) => {
        ev.preventDefault();
        this.loescheHotcue(i);
      });
      // Und dasselbe ohne Maus (WCAG 2.1.1, Stufe A).
      //
      // `Delete` und `Backspace`: Auf kleinen Tastaturen gibt es kein Entf.
      knopf.addEventListener('keydown', (ev) => {
        if (ev.key !== 'Delete' && ev.key !== 'Backspace') return;
        ev.preventDefault();
        this.loescheHotcue(i);
      });
    });

    const sendePitch = () => {
      sende(setPitch(neueId(), k, this.pitchProzent), null);
    };
    /** Ob der laufende Griff am Tempofader ein Zeigerzug ist (nur der rastet). */
    this.pitchZeigerZug = false;
    this.e.pitch?.addEventListener('pointerdown', () => {
      this.pitchInBedienung = true;
      this.pitchZeigerZug = true;
    });
    this.e.pitch?.addEventListener('keydown', () => {
      this.pitchInBedienung = true;
      this.pitchZeigerZug = false;
    });
    this.e.pitch?.addEventListener('input', () => {
      // Der Regler läuft immer von −1000 bis +1000; der gewählte Bereich
      // bestimmt, wie viel Prozent das sind. So bleibt die Auflösung gleich,
      // egal ob ±8 oder ±50 eingestellt ist.
      this.pitchProzent = (Number(this.e.pitch.value) / 1000) * this.pitchBereich;
      zustand.bedienung = true; // kein Vollbild je Zugschritt
      sendePitch();
    });
    // Mittenraste beim Loslassen. Endet ein Zug mit der Maus im Fenster ±5 von
    // 1000 um die Mitte (bei ±8 % sind das ±0,04 %), steht der Fader danach genau auf
    // 0 — die Hand trifft die Mitte sonst fast nie.
    this.e.pitch?.addEventListener('change', () => {
      const zeiger = this.pitchZeigerZug;
      this.pitchZeigerZug = false;
      const stellung = Number(this.e.pitch.value);
      if (!zeiger || stellung === 0 || Math.abs(stellung) > 5) return;
      this.e.pitch.value = '0';
      this.pitchProzent = 0;
      zustand.schmutzig = true;
      sendePitch();
    });
    for (const ende of ['change', 'pointerup', 'pointercancel', 'lostpointercapture', 'keyup', 'blur']) {
      this.e.pitch?.addEventListener(ende, () => {
        this.pitchInBedienung = false;
      });
    }
    const aufNull = () => {
      this.pitchProzent = 0;
      if (this.e.pitch) this.e.pitch.value = '0';
      zustand.schmutzig = true;
      sendePitch();
    };
    this.e.pitch?.addEventListener('dblclick', aufNull);
    this.e.pitchNull?.addEventListener('click', aufNull);
    this.e.keylock?.addEventListener('click', () => {
      // Der Zustand kommt aus dem Bericht, nicht aus einer eigenen Variablen:
      // Ein zweites Fenster soll denselben Schalter sehen.
      const an = this.e.keylock.getAttribute('aria-pressed') !== 'true';
      sende(setKeylock(neueId(), this.kennung, an), null);
    });
    this.e.folgtTempo?.addEventListener('click', () => {
      // Wie bei Key-Lock: Der Zustand kommt aus dem Bericht, damit ein
      // zweites Fenster denselben Schalter sieht.
      const an = this.e.folgtTempo.getAttribute('aria-pressed') !== 'true';
      sende(setDeckFolgtTempo(neueId(), this.kennung, an), null);
    });
    this.e.pitchBereich?.addEventListener('change', () => {
      this.pitchBereich = Number(this.e.pitchBereich.value);
      // Die Reglerstellung behalten, aber im neuen Bereich neu deuten —
      // sonst spränge das Tempo beim Umschalten.
      this.pitchProzent = (Number(this.e.pitch?.value ?? 0) / 1000) * this.pitchBereich;
      zustand.schmutzig = true;
      sendePitch();
      notiere(`Deck ${k.toUpperCase()}: Pitch-Bereich ±${this.pitchBereich} %`);
    });

    const sendeFilter = () => {
      sende(setFilter(neueId(), k, this.filterStellung, this.guete), null);
    };
    this.e.filter?.addEventListener('input', () => {
      this.filterStellung = Number(this.e.filter.value) / 1000;
      zustand.bedienung = true; // kein Vollbild je Zugschritt
      sendeFilter();
    });
    this.e.filter?.addEventListener('dblclick', () => {
      this.filterStellung = 0;
      if (this.e.filter) this.e.filter.value = '0';
      zustand.schmutzig = true;
      sendeFilter();
    });
    this.e.guete?.addEventListener('input', () => {
      this.guete = Number(this.e.guete.value) / 1000;
      zustand.bedienung = true; // kein Vollbild je Zugschritt
      sendeFilter();
    });

    // Die Kennlinie. Ein Befehl für beide Zahlen: Sie beschreiben eine Kurve, und die
    // Engine schickt danach ohnehin alle drei Bänder neu — zwei Befehle täten das
    // zweimal.
    const sendeKennlinie = () => {
      zustand.bedienung = true; // kein Vollbild je Zugschritt
      sende(setEqKennlinie(neueId(), k, this.boostDb, this.cutDb), null);
    };
    this.e.boost?.addEventListener('input', () => {
      this.boostDb = Number(this.e.boost.value) / 10;
      sendeKennlinie();
    });
    this.e.cut?.addEventListener('input', () => {
      this.cutDb = Number(this.e.cut.value);
      sendeKennlinie();
    });
    // Doppelklick auf die Vorgabe — derselbe Weg zurück wie am EQ, am
    // Filter, am Pitch und am Trim.
    this.e.boost?.addEventListener('dblclick', () => {
      this.boostDb = Grenzen.BOOST_DB_VORGABE;
      if (this.e.boost) this.e.boost.value = String(Math.round(this.boostDb * 10));
      sendeKennlinie();
    });
    this.e.cut?.addEventListener('dblclick', () => {
      this.cutDb = Grenzen.CUT_DB_VORGABE;
      if (this.e.cut) this.e.cut.value = String(this.cutDb);
      sendeKennlinie();
    });

    // Die Trennfrequenzen. Ein Befehl für beide, aus demselben Grund wie bei der
    // Kennlinie darüber: Sie beschreiben zusammen eine Weiche, und zwei Befehle
    // bländeten den Isolator zweimal hintereinander.
    const sendeTrennung = () => {
      zustand.bedienung = true; // kein Vollbild je Zugschritt
      sende(setEqTrennung(neueId(), k, this.trennTiefHz, this.trennHochHz), null);
    };
    this.e.trennTief?.addEventListener('input', () => {
      this.trennTiefHz = Number(this.e.trennTief.value);
      sendeTrennung();
    });
    this.e.trennHoch?.addEventListener('input', () => {
      this.trennHochHz = Number(this.e.trennHoch.value);
      sendeTrennung();
    });

    // Die Typwahl. Ein eigener Befehl: Die Art ändert sich beim Umschalten einmal, die
    // Stellung bei jeder Mausbewegung.
    bebildere(this.e.filterTyp, FILTER_BILDER);
    this.e.filterTyp?.addEventListener('change', () => {
      this.filterTypWahl = this.e.filterTyp.value;
      zustand.schmutzig = true;
      sende(setFilterTyp(neueId(), k, this.filterTypWahl), null);
      notiere(`Deck ${k.toUpperCase()}: Filter ${filterText(this.filterStellung, this.filterTypWahl)}`);
    });

    this.e.iso?.addEventListener('change', () => {
      this.isolator = this.e.iso.checked;
      notiere(
        `Deck ${k.toUpperCase()}: ${this.isolator ? 'Isolator' : 'EQ-Modus'}`,
      );
      // Alle drei neu schicken, damit die geänderte Kurve sofort gilt.
      for (const band of [EqBand.LOW, EqBand.MID, EqBand.HIGH]) {
        sende(setEq(neueId(), k, band, this.eqStellung[band], this.isolator), null);
      }
    });

    this.e.eqMitte?.addEventListener('click', () => {
      for (const band of [EqBand.LOW, EqBand.MID, EqBand.HIGH]) this.setzeBand(band, 0.5);
      // Der Filter sitzt im selben Block und gehört dazu.
      this.filterStellung = 0;
      if (this.e.filter) this.e.filter.value = '0';
      sende(setFilter(neueId(), k, this.filterStellung, this.guete), null);
      // Und die Filterart dazu. Ohne diese Zeile hiesse „Neutral" bei Typ LP: Tiefpass
      // bei 632 Hz - der Knopf taete nur die Haelfte.
      if (this.filterTypWahl !== Filtertyp.SWEEP) {
        this.filterTypWahl = Filtertyp.SWEEP;
        if (this.e.filterTyp) this.e.filterTyp.value = Filtertyp.SWEEP;
        sende(setFilterTyp(neueId(), k, Filtertyp.SWEEP), null);
      }
      zustand.schmutzig = true;
      notiere(`Deck ${k.toUpperCase()}: Klangregelung neutral`);
    });

    // Die zweite Ebene: zurueck auf die Vorgabe aus den Einstellungen. Nicht zu
    // verwechseln mit „Neutral" daneben - das stellt die Regler in die Mitte, dieser
    // Knopf die Parameter.
    this.e.eqVorgabe?.addEventListener('click', () => {
      const n = this.wendeVorgabeAn();
      notiere(
        n === 0
          ? `Deck ${k.toUpperCase()}: keine Vorgabe gesetzt — es bleibt, wie es ist`
          : `Deck ${k.toUpperCase()}: ${n} Einstellung(en) auf Vorgabe`,
      );
    });

    this.e.gain?.addEventListener('input', () => {
      const raw = Number(this.e.gain.value);
      const db = kanalfaderDb(this.faderKurve, raw);
      const starten = faderStartNoetig(einstellungsSitzung.getItem('hades-fader-start') === '1',
        zustand.gewuenschtDeckDb.get(k), db, zustand.decks.get(k));
      zustand.gewuenschtDeckDb.set(k, db);
      zustand.bedienung = true; // kein Vollbild je Zugschritt
      const gesendet = sende(setDeckGain(neueId(), k, db), null);
      if (starten && gesendet) sende(play(neueId(), k), `Deck ${k.toUpperCase()}: Fader-Start`);
    });

    // Die Kanalfader-Kurve. Die Reglerstellung bleibt stehen, wo die Hand sie liess —
    // nur ihre Deutung als Dezibel aendert sich, und genau deshalb aendert ein
    // Kurvenwechsel den Kanalpegel sofort, ohne dass jemand den Fader anfasst.
    this.e.faderKurve?.addEventListener('change', () => {
      const wahl = kanalfaderKurve(this.e.faderKurve.value);
      if (wahl === this.faderKurve) return;
      this.faderKurve = wahl;
      if (!this.e.gain) return;
      const raw = Number(this.e.gain.value);
      const db = kanalfaderDb(wahl, raw);
      zustand.gewuenschtDeckDb.set(k, db);
      zustand.schmutzig = true;
      sende(setDeckGain(neueId(), k, db), null);
      notiere(`Deck ${k.toUpperCase()}: Kanalfader-Kurve ${wahl}`);
    });

    // Der Trim. Das Feld führt Zehntel-Dezibel als ganze Zahlen, wie der Filter seine
    // Tausendstel — geteilt wird erst hier.
    const sendeTrim = () => {
      zustand.bedienung = true; // kein Vollbild je Zugschritt
      sende(setDeckTrim(neueId(), k, this.trimDb), null);
    };
    this.e.trim?.addEventListener('input', () => {
      this.trimDb = Number(this.e.trim.value) / 10;
      sendeTrim();
    });
    // Doppelklick auf neutral — derselbe Weg zurück wie am EQ, am Filter
    // und am Pitch.
    this.e.trim?.addEventListener('dblclick', () => {
      this.trimDb = 0;
      if (this.e.trim) this.e.trim.value = '0';
      sendeTrim();
    });
    this.e.angleichen?.addEventListener('click', () => this.gleicheAn());

    // Der Effekt-Send. Das Feld führt ganze Prozent, geteilt wird erst hier.
    this.e.send?.addEventListener('input', () => {
      this.sendAnteil = Number(this.e.send.value) / 100;
      zustand.bedienung = true; // kein Vollbild je Zugschritt
      sende(setDeckSend(neueId(), k, this.sendAnteil), null);
    });

    const effektAnker=this.e.kfxEcho?.parentElement?.parentElement;
    // Dieselbe Zeitbasis wie in der Engine (`echo_zeitbasis`): Beatgrid samt Pitch, sonst Gesamttempo, sonst der Sequenzer.
    if(effektAnker) ruesteDeckEffektfolge(effektAnker,k,token,(befehl)=>sende(befehl,null),
      ()=>zustand.decks.get(k)?.effektiveBpm||zustand.tempoKopplungBpm||zustand.sequenzer?.bpm);

    // Der Insert-Slot dieses Kanals.
    //
    // Ein Befehl fuer den ganzen Slot, wie in der Engine: `this.kfx` ist der Stand,
    // jede Geste schickt ihn ganz.
    /** @param {object} aenderung */
    const sendeKfx = (aenderung) => {
      this.kfx = { ...this.kfx, ...aenderung };
      zustand.bedienung = true; // kein Vollbild je Zugschritt
      sende(setKanalEffekt(neueId(), k, this.kfx), null);
    };

    // Zwei Knoepfe, drei Zustaende. Ein Klick auf den schon gedrueckten
    // Knopf umgeht den Slot wieder - das ist der Bypass, und er braucht
    // keinen dritten Knopf.
    for (const knopf of [this.e.kfxEcho, this.e.kfxHall]) {
      knopf?.addEventListener('click', () => {
        const typ = knopf.dataset.typ === 'hall' ? 'hall' : 'echo';
        const laeuftSchon = !this.kfx.umgangen && this.kfx.typ === typ;
        if (laeuftSchon) {
          sendeKfx({ umgangen: true });
          return;
        }
        sendeKfx({
          typ,
          umgangen: false,
          laenge: typ === 'echo' ? 2 : 0.5,
          anteil: this.kfx.anteil > 0 ? this.kfx.anteil : 0.5,
        });
      });
    }

    this.e.kfxBeats?.addEventListener('change', () => {
      sendeKfx({ beats: Number(this.e.kfxBeats.value) });
    });

    // Die drei Schieber. Beim Ziehen wird gesendet, beim Loslassen die
    // Sperre geloest - dasselbe Muster wie am Master.
    for (const [name, feld] of [
      ['kfxAnteil', 'anteil'],
      ['kfxLaenge', 'laenge'],
      ['kfxDaempfung', 'daempfung'],
    ]) {
      const schieber = this.e[name];
      if (!schieber) continue;
      schieber.addEventListener('input', () => {
        this.kfxHaelt = feld;
        const roh = Number(schieber.value) / 100;
        if (feld === 'laenge') {
          sendeKfx({ laenge: this.kfx.typ === 'hall' ? roh : roh * FX_FAHNE_MAX });
        } else {
          sendeKfx({ [feld]: roh });
        }
      });
      for (const art of ['change', 'pointerup', 'blur']) {
        schieber.addEventListener(art, () => {
          if (this.kfxHaelt === feld) this.kfxHaelt = null;
        });
      }
    }
  }

  /**
   * Gliedert die Karte. Wer entscheidet, steht in `deck-gliederung.js`: bis sechs
   * Decks immer „reihe“, ab sieben die Breite der Kachel.
   *
   * Die Vorlage steht in der Gliederung „reihe“: das Tempo am Transport, die
   * Bänder des Kanalzugs in einer Reihe mit dem Fader daneben.
   *
   * @param {boolean} eng Die enge Gliederung (ab sieben Decks in einer
   * Kachel unter rund 320 px).
   */
  gliedere(eng) {
    const w = this.wurzel;
    const soll = eng ? 'eng' : 'reihe';
    if (w.dataset.zug === soll) return;
    const tempo = w.querySelector('.pitch');
    if (tempo) {
      if (eng) {
        const mitte = w.querySelector('.kanalzug-mitte');
        mitte?.insertBefore(tempo, mitte.querySelector(':scope > .kanalzug-aus'));
      } else {
        w.querySelector('.deck-spiel')?.append(tempo);
      }
    }
    // Die Einrichtung des Kanalzugs — Isolator-Schalter, „Neutral“, „Auf Vorgabe“.
    const griffe = [this.e.iso?.closest('label'), this.e.eqMitte, this.e.eqVorgabe].filter(Boolean);
    const platz = w.querySelector(eng ? '.kanalzug-kopf' : '.kennlinie-kopf');
    if (platz && griffe.length) {
      if (eng) platz.prepend(...griffe);
      else platz.append(...griffe);
    }
    w.dataset.zug = soll;
  }

  /** Ob ein Track da ist: am Ablagefeld und an der Karte, damit die Platte ohne `:has()` fragen kann. */
  setzeLeer(leer) {
    if (this.wellenformBehaelter) this.wellenformBehaelter.dataset.leer = String(leer);
    this.wurzel.toggleAttribute('data-ohne-track', leer);
  }

  /**
   * Setzt den Ansichtsmodus dieses Decks.
   *
   * Die Höhe des Decks bleibt in allen drei Modi gleich. Das ist Absicht: Ein
   * Umschalten, das das Pult springen lässt, reisst Mixer und Tafel mit.
   *
   * @param {string | undefined} modus
   * @param {boolean} [merken] `false` beim Wiederherstellen und beim
   * Zurücksetzen — dort soll die Ablage nicht neu beschrieben werden.
   */
  setzeAnsicht(modus, merken = true) {
    const gueltig = DECKANSICHTEN.includes(modus) ? modus : 'beides';
    this.wurzel.dataset.ansicht = gueltig;
    if (this.e.ansicht) this.e.ansicht.value = gueltig;
    if (merken) merkeDeckansicht(this.kennung, gueltig);
  }

  /**
   * Fuellt das Feld „vergleichen mit" — alle Decks ausser diesem.
   *
   * Wird gerufen, wenn sich die Kanalzahl aendert, und einmal beim Aufbau. Die
   * bisherige Wahl bleibt stehen, solange es das gewaehlte Deck noch gibt; sonst
   * faellt sie auf „—" zurueck.
   *
   * @param {string[]} decks
   */
  fuelleVergleichswahl(decks) {
    const wahl = this.e.vergleich;
    if (!wahl) return;
    const andere = decks.filter((k) => k !== this.kennung);
    // Vor der Wahl ein Symbol statt der Vorsilbe „vgl.“: Die Wahl selbst
    // zeigt nur noch „—“ oder den Deckbuchstaben. Einmal je Deck, als erstes
    // Kind von `.deck-vergleich` — das Stylesheet fasst Symbol und Wahl dort
    // zu einer Kapsel (`.deck-vergleich:has(> svg.sym)`).
    const kapsel = wahl.closest('.deck-vergleich');
    if (kapsel && !kapsel.querySelector(':scope > svg.sym')) {
      // `vergleich`: zwei Beatraster, das untere versetzt.
      kapsel.prepend(symbol('vergleich', 14));
    }
    const leer = document.createElement('option');
    leer.value = '';
    leer.textContent = '—';
    wahl.replaceChildren(
      leer,
      ...andere.map((k) => {
        const o = document.createElement('option');
        o.value = k;
        o.textContent = k.toUpperCase();
        return o;
      }),
    );
    if (!wahl.title) wahl.title = 'Beatgrid vergleichen mit einem anderen Deck';
    if (!andere.includes(this.vergleichMit)) {
      // Die gemerkte Wahl wird nicht vergessen, nur nicht angezeigt: Wer von vier
      // Kanaelen auf zwei geht und zurueck, findet seinen Vergleich wieder.
      wahl.value = '';
      this.ausschnitt?.setzeFremd(null);
    } else {
      wahl.value = this.vergleichMit;
    }
    // Mit nur einem Kanal gibt es nichts zu vergleichen. Ein Feld mit einem
    // einzigen Eintrag ist ein Griff, der nichts tut.
    wahl.disabled = andere.length === 0;
  }

  uebernimmVergleich(kennung, nurSitzung = false) {
    this.vergleichMit = kennung || '';
    if (nurSitzung) einstellungsSitzung.setzeNurSitzung(vergleichSchluessel(this.kennung), this.vergleichMit || null);
    else merkeVergleich(this.kennung, this.vergleichMit);
    this.fuelleVergleichswahl(aktiveDecks);
    this.ausschnitt?.setzeFremd(null);
    this.setzeVergleichsspur(this.positionHoerbar());
    zustand.schmutzig = true;
  }

  /**
   * Legt die Welle des verglichenen Decks unter beide Ansichten.
   *
   * Ausgerichtet wird an den ABSPIELPOSITIONEN, nicht am Trackanfang: Die Frage
   * beim Auflegen ist „liegt sein Schlag auf meinem", und die stellt sich dort, wo
   * beide Nadeln gerade stehen.
   *
   * Die Abbildung sind zwei Zahlen, `fremdZeit(t) = basis + t * raten` mit
   * `t` in eigenen Tracksekunden:
   *
   * @param {number} eigenePosS
   */
  /**
   * Die dritte Spur: das Beatgrid des verglichenen Decks.
   *
   * Ein Gitter, keine Welle. Eine fremde Welle über der eigenen stört beim Lesen;
   * das fremde Beatgrid steht darum als dritte Spur direkt unter dem eigenen, mit
   * dem Decknamen daran.
   *
   * @param {number} eigenePosS Die eigene Abspielposition in Sekunden
   */
  setzeVergleichsspur(eigenePosS) {
    const k = this.vergleichMit;
    const andere = k && k !== this.kennung ? bedienungen.get(k) : null;
    if (!andere || !this.ausschnitt) {
      this.ausschnitt?.setzeFremd(null);
      return;
    }
    const raten =
      (1 + andere.pitchProzent / 100) / (1 + this.pitchProzent / 100);
    if (!Number.isFinite(raten) || raten <= 0) {
      this.ausschnitt.setzeFremd(null);
      return;
    }
    const fremdePosS = andere.positionHoerbar();
    const basis = fremdePosS - eigenePosS * raten;
    const raster = deckRaster(zustand.tracks.get(k));
    // Wie lang der fremde Track ist — `jedeMarke` zeichnet nicht über seine
    // Enden hinaus, und ein Schlag, wo kein Ton ist, ist eine Behauptung.
    const fd = andere.wellenformDaten;
    const dauerS =
      fd && fd.abtastrate > 0 ? (fd.buckets * fd.stride) / fd.abtastrate : null;
    this.ausschnitt.setzeFremd({
      // Der Deckname trägt die Spur. Ohne ihn wäre sie eine Reihe Striche
      // ohne Absender — und bei acht Decks ist „welches" die erste Frage.
      name: k.toUpperCase(),
      basis,
      raten,
      dauerS,
      // Das Gitter in den Sekunden des fremden Tracks — der Ausschnitt
      // rechnet es selbst mit derselben Abbildung um. Anders als beim
      // eigenen Gitter steht hier das rohe `intervalS`: Der Pitch des
      // anderen Decks steckt schon in `raten`, ihn hier noch einmal
      // hineinzurechnen hiesse, ihn zweimal anzuwenden.
      anker: raster?.anchorS ?? null,
      intervall: raster?.intervalS ?? null,
      beatsProTakt: raster?.beatsPerBar ?? 4,
      downbeatIndex: raster?.downbeatIndex ?? 0,
      // Ein leeres Deck sagt „kein Track“, nicht „kein Beatgrid“.
      keinTrack: !zustand.tracks.get(k),
    });
  }

  zeigeVersatz() {
    const feld = this.e.vergleichVersatz;
    if (!feld) return;
    const k = this.vergleichMit;
    if (!k || !bedienungen.has(k)) {
      if (feld.dataset.an !== 'false') {
        feld.dataset.an = 'false';
        feld.dataset.form = '';
        feld.replaceChildren();
      }
      return;
    }
    const v = phasenversatz(k, this.kennung);
    let lang;
    let kurz;
    let an;
    if (!v) {
      // Kein Tempo ohne Beleg. Lieber sagen, warum nichts da steht, als eine Zahl zu erfinden.
      const leer = !zustand.tracks.get(k);
      lang = leer ? 'ohne Track' : 'ohne Beatgrid';
      kurz = leer ? 'kein Track' : 'kein Grid';
      an = 'ohne';
    } else {
      const zeichen = v.ms >= 0 ? '+' : '−';
      kurz = zeichen + Math.abs(v.ms).toFixed(0) + ' ms';
      // Ohne „ · “ dazwischen: Die lange Form passt so auch im ungünstigsten Fall
      // („−500 ms −50 %“, dreizehn Zeichen) ganz in die feste Breite von 13ch,
      // statt mit „…“ zu enden; das Vorzeichen trennt die beiden Zahlen.
      lang = kurz + ' ' + zeichen + Math.abs(v.prozent).toFixed(0) + ' %';
      an = 'true';
    }
    // Zwei Formen, damit die enge Kachel nicht raten muss, wo sie kuerzt. Die kurze
    // Form braucht 63 px und laesst der Tonart ihre Flaeche.
    if (feld.dataset.form !== lang) {
      feld.dataset.form = lang;
      const langSpanne = document.createElement('span');
      langSpanne.className = 'wort-lang';
      langSpanne.textContent = lang;
      const kurzSpanne = document.createElement('span');
      kurzSpanne.className = 'wort-kurz';
      kurzSpanne.setAttribute('aria-hidden', 'true');
      kurzSpanne.textContent = kurz;
      feld.replaceChildren(langSpanne, kurzSpanne);
    }
    if (feld.dataset.an !== an) feld.dataset.an = an;
  }

  /**
   * Übernimmt die Reglerstellungen dieses Decks aus der Engine.
   *
   * Geschickt wird dabei nichts — das ist der ganze Punkt: Die Engine
   * fährt schon, was hier eingetragen wird.
   *
   * @param {object} m Die gemeldete Mischung
   * @param {number} i Index dieses Decks in ihren Feldern
   */
  uebernimmMischung(m, i) {
    const db = m.deckGainDb?.[i];
    if (Number.isFinite(db)) {
      zustand.gewuenschtDeckDb.set(this.kennung, db);
      if (this.e.gain) {
        // Nur schreiben, wenn die stehende Reglerstellung die gemeldete Dezibelzahl nicht
        // schon erklaert.
        const rawJetzt = Number(this.e.gain.value);
        const erklaert = Number.isFinite(rawJetzt)
          && Math.abs(kanalfaderDb(this.faderKurve, rawJetzt) - db) <= 0.05;
        if (!erklaert) this.e.gain.value = String(kanalfaderRaw(this.faderKurve, db));
      }
    }
    if (typeof m.isolator?.[i] === 'boolean') {
      this.isolator = m.isolator[i];
      if (this.e.iso) this.e.iso.checked = this.isolator;
    }
    const baender = m.eq?.[i];
    if (Array.isArray(baender)) {
      [EqBand.LOW, EqBand.MID, EqBand.HIGH].forEach((band, b) => {
        const u = baender[b];
        if (!Number.isFinite(u)) return;
        // Vergessen wird der Rückweg der Kill-Taste nur, wenn sich der Wert dabei wirklich
        // ändert. Die Engine schickt die Mischung auch als Echo auf den eigenen Befehl
        // zurück — ein blindes Vergessen liesse die Taste unmittelbar nach dem eigenen
        // Druck wieder aufspringen.
        if (Math.abs(u - this.eqStellung[band]) > 0.0005) this.killMerk[band] = null;
        this.eqStellung[band] = u;
        if (this.eq[band].regler) this.eq[band].regler.value = String(Math.round(u * 1000));
      });
    }
    const stellung = m.filter?.[i];
    if (Number.isFinite(stellung)) {
      this.filterStellung = stellung;
      if (this.e.filter) this.e.filter.value = String(Math.round(stellung * 1000));
    }
    const guete = m.guete?.[i];
    if (Number.isFinite(guete)) {
      this.guete = guete;
      if (this.e.guete) this.e.guete.value = String(Math.round(guete * 1000));
    }
    // Die Kennlinie. Wie beim Trim: Eine ältere Engine schickt die Felder nicht — dann
    // bleiben die Regler auf ihrer Vorgabe stehen, statt auf null zu fallen.
    const boost = m.boostDb?.[i];
    if (Number.isFinite(boost)) {
      this.boostDb = boost;
      if (this.e.boost) this.e.boost.value = String(Math.round(boost * 10));
    }
    const cut = m.cutDb?.[i];
    if (Number.isFinite(cut)) {
      this.cutDb = cut;
      if (this.e.cut) this.e.cut.value = String(Math.round(cut));
    }
    // Die Weiche. Wie bei der Kennlinie: Eine ältere Engine schickt das Feld nicht —
    // dann bleiben die Regler auf ihrer Vorgabe stehen, statt auf null zu fallen.
    const weiche = m.eqTrennung?.[i];
    if (Array.isArray(weiche)) {
      if (Number.isFinite(weiche[0])) {
        this.trennTiefHz = weiche[0];
        if (this.e.trennTief) this.e.trennTief.value = String(Math.round(weiche[0]));
      }
      if (Number.isFinite(weiche[1])) {
        this.trennHochHz = weiche[1];
        if (this.e.trennHoch) this.e.trennHoch.value = String(Math.round(weiche[1]));
      }
    }
    // Die Filterart. Eine ältere Engine schickt das Feld nicht — dann bleibt die Wahl
    // stehen, statt auf „Sweep" zurückzufallen.
    const typ = m.filterTyp?.[i];
    if (Object.values(Filtertyp).includes(typ)) {
      this.filterTypWahl = typ;
      stelleWahl(this.e.filterTyp, typ);
    }
    // Der Trim. Eine ältere Engine schickt das Feld nicht — dann bleibt der Regler auf
    // seiner Vorgabe stehen, statt auf null zu fallen.
    const trim = m.deckTrimDb?.[i];
    if (Number.isFinite(trim)) {
      this.trimDb = trim;
      if (this.e.trim) this.e.trim.value = String(Math.round(trim * 10));
    }
    // Der Effekt-Send. Wie beim Trim darüber: Eine ältere Engine schickt das Feld
    // nicht — dann bleibt der Regler auf seiner Vorgabe (100 %) stehen, statt auf null
    // zu fallen und den Effekt stumm zu legen.
    const anteil = m.deckSend?.[i];
    if (Number.isFinite(anteil)) {
      this.sendAnteil = anteil;
      if (this.e.send) this.e.send.value = String(Math.round(anteil * 100));
    }
    // Der PFL-Schalter. Eine ältere Engine schickt das Feld nicht — dann bleibt der
    // Knopf, wie er ist, statt auf „aus" zu fallen.
    if (typeof m.pfl?.[i] === 'boolean') zustand.pfl.set(this.kennung, m.pfl[i]);

    // Die globale Vorgabe, einmal je Deck.
    //
    // Hier und nicht im Konstruktor: Erst mit der ersten Mischung steht fest, dass die
    // Engine da ist und Befehle annimmt.
    if (!this.vorgabeGelegt) {
      this.vorgabeGelegt = true;
      this.wendeVorgabeAn();
    }
  }

  /**
   * Übernimmt das laufende Tempo aus dem Statusbericht.
   *
   * Der Reglerbereich wird dabei so gewählt, dass der Wert hineinpasst.
   *
   * @param {number|null|undefined} prozent
   */
  uebernimmPitch(prozent) {
    // Auch das Rad am Tempofader hält ihn (es setzt `pitchInBedienung` nicht).
    const bestaetigt = pitchAusStatus(prozent, this.pitchInBedienung || istGehalten(this.e.pitch));
    if (bestaetigt === undefined) return;
    // Eine von Hand gewählte weitere Skala bleibt stehen. Nur wenn der
    // bestätigte Wert nicht hineinpasst, wird auf den kleinsten passenden
    // Bereich erweitert.
    const bereich = Math.abs(bestaetigt) <= this.pitchBereich
      ? this.pitchBereich
      : (PITCH_BEREICHE.find((b) => Math.abs(bestaetigt) <= b) ??
        PITCH_BEREICHE[PITCH_BEREICHE.length - 1]);
    this.pitchBereich = bereich;
    stelleWahl(this.e.pitchBereich, String(bereich));
    this.pitchProzent = bestaetigt;
    if (this.e.pitch) {
      this.e.pitch.value = String(Math.round((bestaetigt / bereich) * 1000));
    }
  }

  /**
   * Springt um `beats` Beats. Eine Methode und nicht nur ein Klick-Handler,
   * weil die Tastatur denselben Weg nimmt.
   * @param {number} beats
   */
  springe(beats) {
    const k = this.kennung;
    sende(
      beatJump(neueId(), k, beats),
      `Deck ${k.toUpperCase()}: ${Math.abs(beats)} Beats ${beats < 0 ? 'zurück' : 'vor'}`,
    );
  }

  // ── Die Pulttasten am Ziel-Deck
  //
  // Jede Taste drückt das echte Bedienelement im Deck. Eine zweite Fassung der Wirkung gäbe es nur,
  // um irgendwann von der ersten abzuweichen: Hotcue setzen oder springen, Beatloop und sein
  // Umschalt-Verhalten, Stopp und Sync bleiben an genau einer Stelle.

  /**
   * @param {HTMLElement|null|undefined} knopf
   * @returns {boolean} ob gedrückt wurde; ein gesperrtes Element (kein Track, keine Verbindung) sagt es
   */
  druecke(knopf) {
    if (!knopf || knopf.disabled) {
      notiere(`Deck ${this.kennung.toUpperCase()}: nicht bedienbar (kein Track geladen oder keine Verbindung)`, 'schlecht');
      return false;
    }
    knopf.click();
    return true;
  }

  /** @param {number} i 0 … 7 */
  hotcueTaste(i) {
    if (this.kennung === zustand.seqZiel) { stueckAmDeck.waehle(i); return true; }
    return this.druecke(this.hotcueKnoepfe[i]);
  }

  /** Taste C drückt den Cue-Knopf; ihr Loslassen lässt ihn los (`pultTasteLosgelassen`). */
  cueTaste() { return this.cueDruecken(); }

  /**
   * Drückt den Cue-Knopf: Die Engine springt im Lauf an den Cue-Punkt und hält an, setzt im Stand den Punkt, und
   * spielt auf dem Punkt, bis [`cueLoslassen`] kommt. Ein zweiter Druck während des Haltens zählt nicht.
   * @returns {boolean}
   */
  cueDruecken() {
    const knopf = this.e.cue;
    if (!knopf || knopf.disabled) return this.druecke(knopf);
    if (this.cueGehalten) return true;
    this.cueGehalten = true;
    setzDaten(knopf, 'gedrueckt', 'ja');
    sende(cue(neueId(), this.kennung, true), `Deck ${this.kennung.toUpperCase()}: Cue`);
    return true;
  }

  cueLoslassen() {
    if (!this.cueGehalten) return false;
    this.cueGehalten = false;
    if (this.e.cue) delete this.e.cue.dataset.gedrueckt;
    sende(cue(neueId(), this.kennung, false), null);
    return true;
  }

  /** Läuft eine Schleife, schaltet OUT sie ab; sonst setzt der Knopf der zuletzt gewählten Länge (Vorgabe 4 Beats) sie. */
  loopTaste() {
    if (zustand.decks.get(this.kennung)?.loopAn) return this.druecke(this.loopOutKnopf);
    const beats = this.loopLaenge ?? 4;
    return this.druecke(this.loopKnoepfe.find((l) => l.beats === beats)?.knopf);
  }

  /** Tempo, dann Phase: dieselben zwei Knöpfe wie in der Sync-Tafel, in dieser Reihenfolge. */
  syncTaste() { return this.druecke(this.e.syncTempo) && this.druecke(this.e.syncPhase); }

  /**
   * Pitch-Bend: Solange die Taste gehalten wird, läuft das Deck um `BEND_PROZENT` schneller oder
   * langsamer. Das Basistempo bleibt in `pitchProzent` stehen (der Statusspiegel ruht, solange
   * `pitchInBedienung` gilt), und `bendeEnde` schickt es zurück. Ein Sync, der das Tempo hält, gewinnt
   * gegen den Bend und wird nicht überstimmt.
   *
   * @param {number} richtung -1 langsamer, +1 schneller
   * @returns {boolean}
   */
  bendeStart(richtung) {
    const k = this.kennung;
    if (this.bend) return false;
    if (!zustand.decks.get(k)?.hatTrack) {
      notiere(`Deck ${k.toUpperCase()}: kein Track geladen`, 'schlecht');
      return false;
    }
    if (this.e.syncDauer?.checked) {
      notiere(`Deck ${k.toUpperCase()}: der Sync hält das Tempo, Pitch-Bend wirkt dort nicht`, 'schlecht');
      return false;
    }
    // Ein verlorenes Loslassen (Fokuswechsel, Dialog) darf das Tempo nicht dauerhaft verstellen.
    this.bend = { zeitgeber: setTimeout(() => this.bendeEnde(), BEND_HOECHSTENS_MS) };
    this.pitchInBedienung = true;
    setzDaten(this.wurzel, 'bend', richtung < 0 ? 'langsamer' : 'schneller');
    sende(setPitch(neueId(), k, bendTempo(this.pitchProzent, richtung)), null);
    return true;
  }

  /** @returns {boolean} ob ein Bend lief */
  bendeEnde() {
    if (!this.bend) return false;
    clearTimeout(this.bend.zeitgeber);
    this.bend = null;
    this.pitchInBedienung = false;
    delete this.wurzel.dataset.bend;
    sende(setPitch(neueId(), this.kennung, this.pitchProzent), null);
    return true;
  }

  /**
   * Legt die globale Vorgabe auf dieses Deck.
   *
   * Ohne gemerkte Vorgabe wird nichts geschickt. Dann gilt weiter, was die Engine
   * mitbringt.
   *
   * @returns {number} wie viele Felder sich dabei geändert haben
   */
  wendeVorgabeAn() {
    const gemerkt = lesePultVorgabe();
    let getan = 0;
    for (const p of PULT_VORGABEN) {
      const feld = /** @type {HTMLInputElement|HTMLSelectElement|null} */ (
        this.wurzel.querySelector(`[data-rolle="${p.rolle}"]`)
      );
      if (!feld) continue;
      const wert = gemerkt[p.rolle];
      if (wert === undefined || wert === null) continue;
      if (feld.value === String(wert)) continue;
      feld.value = String(wert);
      feld.dispatchEvent(new Event(p.ereignis, { bubbles: true }));
      getan += 1;
    }
    return getan;
  }

  /**
   * Stellt ein Band auf einen Wert und schickt ihn.
   * @param {string} band
   * @param {number} u 0…1
   */
  setzeBand(band, u) {
    this.eqStellung[band] = u;
    if (this.eq[band].regler) this.eq[band].regler.value = String(Math.round(u * 1000));
    // Der Weg aller anderen — Doppelklick und „Neutral" gehen hier durch. Wer das Band
    // von aussen stellt, macht den gemerkten Rückweg ungültig.
    this.killMerk[band] = null;
    zustand.schmutzig = true;
    sende(setEq(neueId(), this.kennung, band, u, this.isolator), null);
  }

  /**
   * Der Verlauf behaelt den Satz als Protokoll.
   *
   * @param {string} satz Der Satz, wie die Engine ihn schreibt.
   */
  zeigeMeldung(satz) {
    const text = String(satz ?? '').trim();
    if (!text || !this.e.meldung) return;
    window.clearTimeout(this.meldungZeitgeber);
    this.schreibeLeiste(text, 'ladung');
    this.meldungZeitgeber = window.setTimeout(() => this.loescheMeldung(), DECK_MELDUNG_MS);
  }

  /** Misst den Titel und stellt den Trim auf die Lautheit des lautesten anderen Decks, das man hört. */
  async gleicheAn() {
    const k = this.kennung, pfad = this.titelPfad, trim = this.trimDb;
    if (!pfad || this.misst) return;
    const anderes = [...bedienungen.values()]
      .filter((b) => b !== this && zustand.decks.get(b.kennung)?.laeuft && b.laut > 0.003)
      .sort((a, b) => b.laut - a.laut)[0];
    this.misst = true;
    zustand.schmutzig = true;
    try {
      const { db, satz } = await angleichTrim({
        titel: { pfad, dauerS: zustand.tracks.get(k)?.dauerS },
        anderes: anderes && { name: anderes.kennung.toUpperCase(), pfad: anderes.titelPfad, dauerS: zustand.tracks.get(anderes.kennung)?.dauerS, trimDb: () => anderes.trimDb },
        messe: (titel) => messeTitel(titel, { holen: (url) => fetch(url), token: token() }),
      });
      // Während der Messung ein anderer Titel oder eine Hand am Trim: Die gelten.
      if (this.titelPfad !== pfad || Math.abs(this.trimDb - trim) > 0.05) return;
      this.trimDb = db;
      this.e.trim.value = String(Math.round(db * 10));
      sende(setDeckTrim(neueId(), k, db), `Deck ${k.toUpperCase()}: ${satz}`);
      this.angleichSatz = satz;
    } catch (fehler) {
      if (this.titelPfad !== pfad) return;
      this.angleichSatz = fehler.message;
      notiere(`Deck ${k.toUpperCase()}: ${fehler.message}`, 'schlecht');
    } finally {
      this.misst = false;
      zustand.schmutzig = true;
    }
  }

  /** Ein anderer Titel oder keiner. */
  titelGewechselt() {
    this.angleichSatz = '';
    this.loopVon = null;
    this.loopLaenge = null;
    this.cueSpanne = null;
    this.cueRueckweg.leeren();
    if (this.cueSatz && this.e.meldung?.textContent === this.cueSatz) this.loescheMeldung();
  }

  /** Löscht einen Hotcue und merkt sich seine Stelle für den Rückweg; auf einem freien Platz geschieht nichts. */
  loescheHotcue(i) {
    const k = this.kennung;
    const stelle = zustand.decks.get(k)?.hotcues?.[i];
    if (stelle == null) return;
    if (!sende(clearHotcue(neueId(), k, i), `Deck ${k.toUpperCase()}: Cue ${i + 1} gelöscht`)) return;
    this.cueRueckweg.geloescht(i, stelle, performance.now());
    window.clearTimeout(this.meldungZeitgeber);
    this.cueSatz = `Cue ${i + 1} gelöscht, Klick holt ihn zurück`;
    this.schreibeLeiste(this.cueSatz, 'grenze');
    this.meldungZeitgeber = window.setTimeout(() => this.loescheMeldung(), CUE_ZURUECK_MS);
    // Nach Ablauf zeigt der Knopf wieder seine Ziffer, auch wenn sonst nichts geschieht.
    window.setTimeout(() => { zustand.schmutzig = true; }, CUE_ZURUECK_MS + 20);
    zustand.schmutzig = true;
  }

  /** Holt einen eben gelöschten Hotcue an seine alte Stelle zurück. Wahr heißt: Der Druck ist verbraucht. */
  holeHotcueZurueck(i) {
    const k = this.kennung, jetzt = performance.now();
    if (this.cueRueckweg.kommt(i, jetzt)) return true;
    const stelle = this.cueRueckweg.stelle(i, jetzt);
    if (stelle === null) return false;
    if (sende(setHotcue(neueId(), k, i, stelle), `Deck ${k.toUpperCase()}: Cue ${i + 1} zurückgeholt`)) {
      this.cueRueckweg.geholt(i, jetzt);
      if (this.e.meldung?.textContent === this.cueSatz) this.loescheMeldung();
      zustand.schmutzig = true;
    }
    return true;
  }

  /**
   * Schreibt einen Satz in die Leiste des Decks — der eine Weg für den Ablehnungssatz einer Ladung (`art: 'ladung'`) und für den Satz
   * zum Tempo.
   *
   * Im Kompaktprofil endet die einzeilige Leiste in einer Auslassung; wer mit der Maus ueber die Zone faehrt, liest den ganzen Satz -
   * denselben, nicht eine gekuerzte Fassung. `data-art` sagt dem Stil, ob es eine Auskunft (bernstein) oder ein Fehler im Deck ist (die
   * Farbe der Fehler im Haus); der Wortlaut sagt es auch.
   */
  schreibeLeiste(text, art) {
    if (!this.e.meldung) return;
    this.e.meldung.textContent = text;
    this.e.meldung.dataset.art = art;
    this.e.meldung.hidden = false;
    if (this.e.meldungAnsage) this.e.meldungAnsage.textContent = text;
    if (this.wellenformBehaelter) this.wellenformBehaelter.title = text;
  }

  /** Nimmt den Satz aus der Leiste (nichts zu tun, wenn keiner steht). */
  leereLeiste() {
    if (!this.e.meldung || this.e.meldung.hidden) return;
    this.e.meldung.hidden = true;
    this.e.meldung.textContent = '';
    delete this.e.meldung.dataset.art;
    if (this.e.meldungAnsage) this.e.meldungAnsage.textContent = '';
    this.wellenformBehaelter?.removeAttribute('title');
  }

  /** Nimmt die Meldung des Decks weg (nichts zu tun, wenn keine steht) — und zeigt den Satz zum Tempo, falls einer gilt. */
  loescheMeldung() {
    window.clearTimeout(this.meldungZeitgeber);
    this.meldungZeitgeber = 0;
    this.leereLeiste();
    if (this.tempoMeldung) this.schreibeLeiste(this.tempoMeldung.satz, this.tempoMeldung.art);
  }

  /**
   * Der Satz zur Pitch-Grenze oder zum Key-Lock-Fehler: Jeder Bericht ruft es mit dem Satz, der jetzt gilt (`pitchGrenzSatz`) oder `null`.
   * Gezeichnet wird nur bei Änderung — der Bericht kommt zehnmal in der Sekunde. Steht gerade der Ablehnungssatz einer Ladung (zwölf
   * Sekunden), behält er die Leiste; danach kommt dieser Satz zurück (`loescheMeldung`).
   */
  zeigeTempoMeldung(neu) {
    const alt = this.tempoMeldung;
    if (alt === null && neu === null) return;
    if (alt !== null && neu !== null && alt.satz === neu.satz && alt.art === neu.art) return;
    this.tempoMeldung = neu;
    if (this.meldungZeitgeber !== 0) return;
    if (neu) this.schreibeLeiste(neu.satz, neu.art);
    else this.leereLeiste();
  }

  /**
   * Holt die Wellenform zu einer URL und zeigt sie an.
   *
   * Bewusst nicht im Zeichenpfad: `fetch` ist asynchron, und die
   * Zeichenschleife darf nie auf Netzwerk warten. Ladefehler bleiben an der Grafik.
   * @param {string} url
   */
  async ladeWellenform(url) {
    const track = zustand.tracks.get(this.kennung);
    // Lange Streamquellen publizieren ihre URL erst nach der Hintergrundrechnung.
    if (!url && track) url = `/wellenform/${this.kennung}`;
    if (!this.grafikLauf) {
      this.grafikAnzeige = new Ladeanzeige(this.wellenformBehaelter.parentElement, () => {
        this.geholteUrl = null;
        void this.ladeWellenform(zustand.tracks.get(this.kennung)?.wellenformUrl ?? '');
      }, 'Wellenform', { ladenNachMs: 500 });
      this.grafikLauf = new Ladelauf(s => this.grafikAnzeige.zeige(s));
    }
    if (!url) {
      this.grafikLauf.stop(); this.grafikAnzeige.zeige(null);
      this.wellenAbrufNr = (this.wellenAbrufNr ?? 0) + 1;
      this.geholteUrl = null;
      this.wellenformDaten = null;
      delete this.wellenformBehaelter.dataset.grafikGeneration;
      this.uebersicht.setzeDaten(null);
      this.ausschnitt?.setzeDaten(null);
      this.setzeLeer(true);
      return;
    }
    const generation = zustand.tracks.get(this.kennung)?.generation ?? null;
    const auftrag = JSON.stringify([url, generation]);
    if (auftrag === this.geholteUrl) return;
    this.geholteUrl = auftrag;
    this.setzeLeer(false);
    const nr = this.wellenAbrufNr = (this.wellenAbrufNr ?? 0) + 1;
    // Eine alte Deckwelle darf waehrend des Trackwechsels nicht als Platzhalter stehen bleiben.
    if (this.wellenDatenGeneration !== generation) {
      this.wellenformDaten = null; this.uebersicht.setzeDaten(null); this.ausschnitt?.setzeDaten(null);
      delete this.wellenformBehaelter.dataset.grafikGeneration;
    }
    const gilt = () => this.wellenAbrufNr === nr && this.geholteUrl === auftrag
      && (zustand.tracks.get(this.kennung)?.generation ?? null) === generation;
    const rechteck = this.wurzel?.getBoundingClientRect();
    const prioritaet = rechteck && (rechteck.top >= window.innerHeight || rechteck.bottom <= 0) ? 1 : 0;
    this.grafikLauf.start((signal, aktuell) => grafikBand.hole(
      () => holeWellenform(url, { trackGeneration: generation, signal }),
      { signal, gilt: aktuell, prioritaet }), daten => {
      // Auch fuer die Vergleichstafel aufheben - sonst muesste sie dieselbe Datei ein
      // zweites Mal holen.
      this.wellenformDaten = daten;
      this.wellenDatenGeneration = generation;
      this.wellenformBehaelter.dataset.grafikGeneration = String(generation);
      this.uebersicht.setzeDaten(daten);
      this.ausschnitt?.setzeDaten(daten);
      this.setzeLeer(false);
      // TrackInfo nennt keinen vollständigen Pfad. Diese gehaltene Deckwelle bleibt deckgebunden;
      // gleichnamige Bibliotheksdateien erhalten ihre Miniatur aus dem eigenen Pfadabruf.
      zustand.schmutzig = true;
    }, gilt);
  }

  /**
   * Die Abspielposition, zwischen zwei Berichten fortgeschrieben.
   * @returns {number} Sekunden
   */
  /**
   * Sagt, nach welcher Uhr die Beat-Schleifen dieses Decks rechnen.
   *
   * Und sie sagt es nie als Track-Tempo. Ohne belegtes Beatgrid rechnet die
   * Engine nach dem Gesamttempo oder, wenn keines läuft, nach dem Tempo des
   * Sequenzers.
   *
   * @param {object|null|undefined} d Deck-Status
   * @param {boolean} hatTrack
   * @param {boolean} hatRaster Ob die Analyse ein belegtes Tempo geliefert hat
   */
  setzeLoopBasis(d, hatTrack, hatRaster) {
    if (!this.loopBehaelter) return;
    let zeile = this.loopBehaelter.parentElement?.querySelector(':scope > .loop-basis');
    // Läuft eine Schleife, gilt ihre Basis. Die Grenzen der Schleife liegen fest; ihre
    // Beschriftung muss es auch.
    const basis = d?.loopAn ? d.loopBasis : null;
    const art = basis?.art ?? (hatRaster ? 'grid' : null);
    const bpm = basis?.bpm;
    let text = '';
    if (hatTrack && art && art !== 'grid') {
      const wort = art === 'gesamt' ? 'Gesamttempo' : 'Sequenzer';
      text = Number.isFinite(bpm)
        ? `Zeitbasis: ${wort} ${bpm.toFixed(1).replace('.', ',')} BPM`
        : `Zeitbasis: ${wort}`;
    } else if (hatTrack && !hatRaster && !basis) {
      // Noch keine Schleife, aber auch kein Tempo im Track. Ein Knopf, der gleich etwas
      // anderes tut als erwartet, kündigt das an.
      const uhr = this.letzteZeitbasis;
      text = uhr ? `ohne Beatgrid — Zeitbasis: ${uhr}` : 'ohne Beatgrid — Schleife nach der Haus-Uhr';
    }
    if (art && art !== 'grid' && Number.isFinite(bpm)) {
      this.letzteZeitbasis = `${art === 'gesamt' ? 'Gesamttempo' : 'Sequenzer'} ${bpm.toFixed(1).replace('.', ',')} BPM`;
    }
    setzAttr(this.loopBehaelter.parentElement, 'title', text);
    if (!text) {
      zeile?.remove();
      return;
    }
    if (!zeile) {
      zeile = document.createElement('p');
      zeile.className = 'loop-basis';
      // Kein `role="status"`: Das wäre eine Live-Region und spräche jede
      // Änderung an. Hier steht eine Auskunft, die man liest, wenn man sie
      // sucht.
      this.loopBehaelter.parentElement?.append(zeile);
    }
    if (zeile.textContent !== text) zeile.textContent = text;
  }

  positionJetzt() {
    const d = zustand.decks.get(this.kennung);
    if (!d || !d.hatTrack) return 0;

    // Solange gezogen wird, bestimmt der Regler die Anzeige — nicht die
    // Engine.
    //
    // Losgelassen (`change`) geht ein `seek`, und ab dem nächsten Bericht führt wieder
    // die Engine.
    if (this.zieht && this.e.position) {
      const stufen = Number(this.e.position.max) || SCHIEBER_MAX;
      const anteil = stufen > 0 ? Number(this.e.position.value) / stufen : 0;
      return Math.max(0, Math.min(d.dauerS ?? 0, anteil * (d.dauerS ?? 0)));
    }

    if (!d.laeuft) return d.positionS;
    // Ohne Leitung wird nicht fortgeschrieben.
    if (zustand.veraltet) return d.positionS;
    const seit = (performance.now() - zustand.gemeldetUm) / 1000;
    return Math.min(d.dauerS, d.positionS + seit * wirksameDeckRate(d));
  }

  /**
   * Die Stelle, die man jetzt hört — für alles, was gezeichnet wird.
   *
   * Gemeldet wird, was die Engine gerade gerechnet hat; zu hören ist es erst um die Ausgabelatenz später, am
   * Bluetooth-Kopfhörer rund 200 ms. Sync und Phasenversatz rechnen weiter mit der gemeldeten Stelle; Griffe nach
   * Gehör (`griffStelle`) mit dieser.
   */
  positionHoerbar() {
    const d = zustand.decks.get(this.kennung);
    const s = d?.hatTrack && !this.zieht && !zustand.veraltet ? hoerPult.position(this.kennung, performance.now()) : null;
    return s === null ? this.positionJetzt() : Math.min(d.dauerS, s);
  }

  /** Die beiden Pegel des Kanals, wie man sie gerade hört. Fehlt `vorFader`, zeigt die Anzeige Stille. */
  zeichnePegel() {
    const pegel = gehoertePegel.decks.get(this.kennung) ?? null;
    this.anzeige.aktualisiere(pegel);
    this.anzeigeVorFader.aktualisiere(pegel?.vorFader ?? null);
  }

  /** Die Stelle eines Griffs nach Gehör: der gehörte Schlag, mit `frei` oder ohne Raster genau die gehörte Stelle. */
  griffStelle(frei) {
    const d = zustand.decks.get(this.kennung);
    if (!d?.hatTrack || typeof d.positionS !== 'number') return null;
    const s = this.positionHoerbar();
    return frei ? s : aufSchlag(deckRaster(zustand.tracks.get(this.kennung)), s, d.dauerS);
  }

  /**
   * Bewegt sich an diesem Deck zwischen zwei Berichten überhaupt etwas?
   *
   * Nur zwei Dinge laufen ohne neue Nachricht weiter: die fortgeschriebene Position
   * eines spielenden Decks und der Regler, den gerade jemand zieht. Alles andere
   * ändert sich erst, wenn ein Bericht kommt oder jemand etwas anfasst — und beides
   * setzt `zustand.schmutzig`.
   */
  inBewegung() {
    if (this.zieht || zustand.decks.get(this.kennung)?.laeuft) return true;
    return hoerPult.rollt(performance.now(), this.kennung);
  }

  /**
   * Hat dieses Deck auf dem Schirm überhaupt eine Fläche — und liegt die
   * im Bild?
   *
   * Gefragt wird das Rechteck, nicht `[hidden]` und nicht `display`: Ein
   * ausgeblendetes Panel, eine zugeklappte Zone und ein Deck ausserhalb der
   * gewählten Kanalzahl sehen im DOM verschieden aus und auf dem Schirm
   * gleich — nämlich gar nicht.
   *
   * Ein Rechteck ist nicht dasselbe wie „zu sehen".
   *
   * @param {boolean} sichtbar Ist das Dokument dieses Fensters zu sehen? In
   *   einem Panel-Fenster trägt jedes Fenster seine eigene Oberfläche und seine
   *   eigenen Beobachter.
   */
  pruefeFlaeche(sichtbar) {
    // Vor der ersten Meldung der Beobachter einmal direkt fragen — je Deck ein
    // Rechteck, ein einziges Mal. Ohne das gälte bis zur ersten Meldung „im Bild", und
    // das erste Bild zeichnete alle sechzehn Decks, auch die zehn ausserhalb.
    if (sichtbar && !this.lageGemessen) {
      this.lageGemessen = true;
      const k = this.wurzel.getBoundingClientRect();
      this.hatMass = k.width > 0 && k.height > 0;
      this.imBild = k.bottom > -SICHT_RAND && k.top < window.innerHeight + SICHT_RAND
        && k.right > -SICHT_RAND && k.left < window.innerWidth + SICHT_RAND;
    }
    this.hatFlaeche = sichtbar && this.hatMass && this.imBild;
  }

  /**
   * Was an der fortgeschriebenen Position hängt — und sonst nichts.
   *
   * Diese Dinge ändern sich zwischen zwei Berichten: Zeitanzeige und
   * Positionsregler, der Fortschritt in der Übersicht, die Spur des
   * verglichenen Decks und der Ausschnitt. Jedes andere Feld in `zeichne`
   * hängt an einem Wert, der ohne Bericht und ohne Bedienung stillsteht.
   *
   * @param {object|null} d
   * @param {number} jetzt
   * @param {number} gesamt
   * @param {boolean} [voll] Auch die Ablesungen schreiben?
   */
  zeichneBewegung(d, jetzt, gesamt, voll = true) {
    if (voll) {
      setzText(this.e.zeitJetzt, zeit(jetzt));
      sprichWert(this.e.position, gesamt > 0 ? `${zeit(jetzt)} von ${zeit(gesamt)}` : 'kein Track');
      setzText(this.e.zeitGesamt, zeit(gesamt));

      // Die Restzeit ist die einzige Zahl, mit der im Übergang gerechnet wird.
      // Sie bekommt deshalb ein Minus davor — verwechselt man sie mit der
      // verstrichenen Zeit, mischt man an der falschen Stelle.
      if (this.e.zeitRest) {
        const rest = Math.max(0, gesamt - jetzt);
        const hatTrack = gesamt > 0;
        // Ohne Track keine Null — eine fette Null in der Ecke liest sich wie ein Messwert
        // und ist doch nur die Abwesenheit eines Tracks. Aber auch kein Strich: Die
        // Restzeit ist die Zeit, die einem Track bleibt; ohne Track gibt es nichts, dessen
        // Wert fehlen könnte.
        setzDaten(this.e.zeitRest, 'ohneTrack', String(!hatTrack));
        setzText(this.e.zeitRest, !hatTrack
          ? ''
          : (d?.amEnde ? 'Ende' : `−${zeit(rest)}`));
        // Zwei Warnstufen, wie sie jedes Gerät hat. Der Zustand steht als
        // data-Attribut, nicht als Klasse: So kann das CSS ihn benennen und
        // ein Prüflauf ihn ablesen.
        setzDaten(this.e.zeitRest, 'warnung', !hatTrack
          ? 'keine'
          : rest <= REST_KRITISCH
            ? 'kritisch'
            : rest <= REST_WARNUNG
              ? 'bald'
              : 'keine');
      }
      if (this.e.position) {
        // Eine Stufe ist immer eine Zehntelsekunde — so fein, wie die Anzeige daneben tut.
        const stufen = gesamt > 0 ? Math.max(1, Math.round(gesamt * 10)) : SCHIEBER_MAX;
        if (this.e.position.max !== String(stufen)) this.e.position.max = String(stufen);
        const wert = String(gesamt > 0 ? Math.round(jetzt * 10) : 0);
        if (!this.zieht && this.e.position.value !== wert) this.e.position.value = wert;
      }

      this.uebersicht.setzeFortschritt(gesamt > 0 ? jetzt / gesamt : 0);
    }

    // Die Welle des verglichenen Decks. Sie hängt sich in beide Ansichten, ehe sie
    // gezeichnet werden — die Nahansicht malt sie gleich mit, die Übersicht
    // entscheidet selbst, ob sich das lohnt.
    if (zonenAn.wellen) this.setzeVergleichsspur(jetzt);

    // Die Arbeitswellenform wird bei jedem Bild neu gezeichnet — der
    // Ausschnitt bewegt sich ja, ein `clip-path`-Trick wie bei der
    // Übersicht ginge hier nicht.
    //
    // Ist die Zone zugeklappt, wird gar nicht gezeichnet: Das Canvas steht dann auf
    // `display: none` und hat Breite 0.
    if (this.ausschnitt) {
      this.ausschnitt.kanal = kanalBild({ eq: [this.eqStellung[EqBand.LOW], this.eqStellung[EqBand.MID], this.eqStellung[EqBand.HIGH]],
        isolator: this.isolator, filter: this.filterStellung, typ: this.filterTypWahl, laut: Math.sqrt(this.laut ?? 1) });
    }
    if (this.ausschnitt && zonenAn.wellen) {
      const analyse = deckRaster(zustand.tracks.get(this.kennung));
      this.ausschnitt.setzeGrid(
        analyse?.anchorS ?? null,
        // Welle und Abspielposition verwenden Quellsekunden. Der Pitch
        // bewegt den Kopf; er darf die Marken im Track nicht verschieben.
        analyse?.intervalS ?? null,
        analyse?.beatsPerBar ?? 4,
        analyse?.downbeatIndex ?? 0,
      );
      this.ausschnitt.zeichne(jetzt, AUSSCHNITT_SEKUNDEN);
    }
    this.bandpegel.zeichne(this.ausschnitt, jetzt, this.inBewegung() && !this.zieht, performance.now());
  }

  /** Quellenprofil der ganzen Pultzeile, auch außerhalb des sichtbaren Ausschnitts. */
  zeichneQuellenprofil() {
    const d = zustand.decks.get(this.kennung) ?? null;
    const track = zustand.tracks.get(this.kennung) ?? null;
    const laedt = [...zustand.laedt.values()].includes(this.kennung);
    // Der lokale Track überbrückt Ladeantwort und angewendete Callbackgeneration.
    const quelleLeer = d !== null && !d.hatTrack && track === null
      && d.inhalt === 'track' && !laedt;
    setzDaten(this.wurzel, 'quelleLeer', String(quelleLeer));
  }

  /**
   * @param {boolean} bedienbar
   * @param {boolean} [voll] Auch die Felder mitschreiben, die stillstehen? `false`
   *   zeichnet nur die Bewegung.
   */
  zeichne(bedienbar, voll = true) {
    const d = zustand.decks.get(this.kennung) ?? null;
    const track = zustand.tracks.get(this.kennung) ?? null;
    const hatTrack = d?.hatTrack ?? false;
    const laeuft = d?.laeuft ?? false;

    const jetzt = this.positionHoerbar();
    const gesamt = d?.dauerS ?? 0;
    this.zeichneBewegung(d, jetzt, gesamt, voll);
    // Die anderen rund achthundert Zeilen schreiben Werte, die ohne Bericht
    // und ohne Bedienung derselbe bleiben. Sie laufen nur im vollen Bild.
    if (!voll) return;

    this.wurzel.classList.toggle('deck-laeuft', laeuft);
    // Der Rand leuchtet nur, wenn man das Deck hört: Es läuft, und Fader und Crossfader lassen es durch.
    const w = d?.kanalWirksam;
    this.laut = w ? (Number(w.fader) || 0) * (Number(w.crossfader ?? 1) || 0) : 1;
    setzDaten(this.wurzel, 'klingt', String(laeuft && this.laut > 0.003));

    setzAus(this.e.laden, !bedienbar);
    setzAus(this.e.pfad, !bedienbar);
    for (const steuer of [this.e.cue, this.e.play, this.e.stop, this.e.entladen, this.e.position]) {
      setzAus(steuer, !bedienbar || !hatTrack);
    }
    // Der Kanal-Fader bleibt bedienbar, auch ohne Track: man stellt ihn ein,
    // bevor man auflegt, nicht danach.
    setzAus(this.e.gain, !bedienbar);

    // Lädt dieses Deck gerade? Das Deck sagt es selbst — der Klick liegt
    // sonst zwei Sekunden ohne Antwort da.
    const laedt = [...zustand.laedt.values()].includes(this.kennung);
    setzDaten(this.wurzel, 'laedt', String(laedt));

    if (this.e.titel) {
      // Nur der Name auf die Flaeche. Abtastrate und Kanalzahl sind eine
      // Ladezeit-Tatsache und fraessen die Breite, in der bei echten Dateinamen der Name
      // stehen muss (.titel ist auf ellipsis gesetzt).
      const technik = hatTrack && track
        ? `${track.abtastrate} Hz · ${track.kanaele === 1 ? 'mono' : 'stereo'}`
        : '';
      // Der Leertext gibt sein letztes Wort ab, wenn die Kachel eng wird.
      //
      // Stehen sieben Decks nebeneinander, ist eine Kachel rund 363 statt 476 px breit.
      if (!laedt && !(hatTrack && track)) {
        // Nur bauen, wenn dort etwas anderes steht: Diese Methode läuft
        // bei jedem Statusbericht, und `replaceChildren` bei jedem
        // Durchgang wäre Arbeit für nichts.
        if (this.e.titel.dataset.leerform !== 'ja') {
          const rest = document.createElement('span');
          rest.className = 'wort-rest';
          setzText(rest, ' geladen');
          this.e.titel.replaceChildren(document.createTextNode('kein Track'), rest);
          setzDaten(this.e.titel, 'leerform', 'ja');
        }
      } else {
        delete this.e.titel.dataset.leerform; this.e.titel.hadesName = laedt ? false : 'text'; // ein Tracktitel bleibt, wie er ist (js/sprache.js)
        setzText(this.e.titel, laedt ? 'wird geladen …' : track.name);
      }
      // Ein Track, von dem nur ein Teil ankam.
      //
      // Das Zeichen sitzt am Namen und nicht in der Analysezeile darunter.
      const teilweise = (hatTrack && track && track.dekodierHinweis) || '';
      setzDaten(this.wurzel, 'teilweise', String(!!teilweise));
      // Der NAME zuerst: `.titel` kürzt per ellipsis, und bei DJ-üblichen Dateinamen
      // bricht die Anzeige mitten im Interpreten ab.
      if (hatTrack && track) {
        const zusatz = [technik, teilweise].filter(Boolean).join(' — ');
        setzAttr(this.e.titel, 'title', zusatz ? `${track.name} — ${zusatz}` : track.name);
      } else {
        this.e.titel.removeAttribute('title');
      }
    }

    if (this.e.play) {
      setzText(this.e.play, laeuft ? 'Pause' : 'Abspielen');
      this.e.play.classList.toggle('knopf-aktiv', laeuft);
    }

    // ── Sync ────────────────────────────────────────────────
    //
    // Die Engine führt den Zustand, nicht die Oberfläche: Wer im zweiten Fenster den
    // Master umstellt, soll ihn hier umspringen sehen. Deshalb wird der Schalter aus
    // dem Bericht gesetzt und nicht aus dem Klick.
    const sprungMoeglich = deckRaster(track) !== null;
    for (const knopf of this.sprungKnoepfe) {
      setzAus(knopf, !bedienbar || !hatTrack || !sprungMoeglich);
    }

    const istMaster = d?.syncMaster ?? false;
    const wirdGehalten = d?.syncDauer ?? false;

    // Die ungerundeten Werte am Deck ablesbar machen — dasselbe Muster wie
    // `data-zone-*` am `body`: So kann ein Prüflauf den Zustand ablesen, ohne
    // die Anzeige zu befragen. Die Anzeige rundet (BPM auf eine Nachkomma‑
    // stelle, der Versatz auf ganze Millisekunden), und an gerundeten Zahlen
    // lässt sich ein Tempoabgleich nicht belegen.
    const bpmGenau = d?.effektiveBpm;
    const bpmText = typeof bpmGenau === 'number' ? bpmGenau.toFixed(6) : '';
    if (this.wurzel.dataset.bpmEffektiv !== bpmText) {
      setzDaten(this.wurzel, 'bpmEffektiv', bpmText);
    }
    const pitchGenau = d?.pitchProzent;
    const pitchText = Number.isFinite(pitchGenau) ? pitchGenau.toFixed(6) : '';
    if (this.wurzel.dataset.pitchProzent !== pitchText) {
      setzDaten(this.wurzel, 'pitchProzent', pitchText);
    }
    const fehlerGenau = d?.phasenfehlerMs;
    const fehlerText = typeof fehlerGenau === 'number' ? fehlerGenau.toFixed(4) : '';
    if (this.wurzel.dataset.phasenfehlerMs !== fehlerText) {
      setzDaten(this.wurzel, 'phasenfehlerMs', fehlerText);
    }
    if (this.e.keylock) {
      const an = d?.keylock ?? false;
      setzAttr(this.e.keylock, 'aria-pressed', String(an));
      this.e.keylock.classList.toggle('knopf-aktiv', an);
    }
    if (this.e.folgtTempo) {
      const an = d?.folgtTempo ?? false;
      setzAttr(this.e.folgtTempo, 'aria-pressed', String(an));
      this.e.folgtTempo.classList.toggle('knopf-aktiv', an);
    }
    // Beide Seiten brauchen ein echtes Beatgrid.
    const master = [...zustand.decks.entries()].find(
      ([kennung, andere]) => kennung !== this.kennung && andere?.syncMaster,
    );
    const masterKennung = master?.[0];
    const masterStand = master?.[1];
    const syncStand = {
      bedienbar,
      hatTrack,
      hatRaster: sprungMoeglich,
      laeuft,
      istMaster,
      wirdGehalten,
      hatAnderenMaster: masterStand !== undefined,
      andererMasterHatRaster:
        masterKennung !== undefined &&
        deckRaster(zustand.tracks.get(masterKennung)) !== null,
      andererMasterLaeuft: masterStand?.laeuft === true,
    };
    const syncAktiv = syncBedienbarkeit(syncStand);
    const syncGrund = syncHinweis(syncStand);
    if (this.e.syncMaster) {
      if (this.e.syncMaster.checked !== istMaster) this.e.syncMaster.checked = istMaster;
      setzAus(this.e.syncMaster, !syncAktiv.master);
    }
    if (this.e.syncDauer) {
      if (this.e.syncDauer.checked !== wirdGehalten) this.e.syncDauer.checked = wirdGehalten;
      setzAus(this.e.syncDauer, !syncAktiv.dauer);
    }
    setzAus(this.e.syncTempo, !syncAktiv.tempo);
    setzAus(this.e.syncPhase, !syncAktiv.phase);
    if (this.e.syncStueck) {
      const haengt = d?.syncStueck === true;
      if (performance.now() - (this.stueckTatUm ?? -Infinity) > 400) setzAttr(this.e.syncStueck, 'aria-pressed', String(haengt || this.stueckWill === true));
      // Solange der Titel noch auf den Schlag gezogen wird, sagt es die Taste.
      setzDaten(this.e.syncStueck, 'zieht', String(haengt && Math.abs(d.phasenfehlerMs ?? 0) >= 6));
      setzAus(this.e.syncStueck, !haengt && (!bedienbar || !hatTrack || !sprungMoeglich));
    }

    // Der Grund ist sichtbar und gehoert auch semantisch an jeden gerade gesperrten
    // Sync-Griff: `aria-describedby` zitiert den sichtbaren Satz fuer Tastatur und
    // Sprachausgabe.
    const grundId = `sync-grund-${this.kennung}`;
    setzAttr(this.e.syncLage, 'id', grundId);
    for (const steuer of [
      this.e.syncMaster,
      this.e.syncTempo,
      this.e.syncPhase,
      this.e.syncDauer,
    ]) {
      const erklaeren = Boolean(syncGrund) && steuer?.disabled;
      if (erklaeren) {
        if (steuer.hasAttribute('title')) steuer.removeAttribute('title');
        setzAttr(steuer, 'aria-describedby', grundId);
      } else if (steuer) {
        if (steuer.hasAttribute('title')) steuer.removeAttribute('title');
        if (steuer.hasAttribute('aria-describedby')) steuer.removeAttribute('aria-describedby');
      }
    }

    if (this.e.syncLage) {
      // Der Versatz gehört dem Verhältnis zweier Decks. Solange dessen Voraussetzung
      // fehlt, steht hier der konkrete Grund; erst ohne Wert und ohne Handlungsgrund
      // tritt das Feld weg.
      const ms = d?.phasenfehlerMs;
      const hatWert = typeof ms === 'number' && Number.isFinite(ms);
      setzDaten(this.e.syncLage, 'hatWert', String(hatWert));
      if (syncGrund) {
        setzText(this.e.syncLage, syncGrund);
        setzDaten(this.e.syncLage, 'hatWert', 'true');
        setzDaten(this.e.syncLage, 'passt', 'false');
      } else if (hatWert) {
        // Vorzeichen bedeutet Richtung: `+` heisst hinterher.
        const vorn = ms >= 0 ? '+' : '−';
        setzText(this.e.syncLage, `${vorn}${Math.abs(ms).toFixed(0)} ms`);
        // Passt es, ist das eine gute Nachricht — und die einzige Stelle,
        // an der Farbe hier etwas aussagt.
        setzDaten(this.e.syncLage, 'passt', String(Math.abs(ms) < 6));
      } else if (istMaster) {
        setzText(this.e.syncLage, 'gibt das Tempo vor');
        setzDaten(this.e.syncLage, 'hatWert', 'true');
        setzDaten(this.e.syncLage, 'passt', 'false');
      } else {
        setzText(this.e.syncLage, '');
      }
    }

    // Zeitanzeige, Restzeit und Positionsregler stehen in `zeichneBewegung` — sie
    // laufen auch im schlanken Bild.

    for (const band of [EqBand.LOW, EqBand.MID, EqBand.HIGH]) {
      const teile = this.eq[band];
      setzAus(teile.regler, !bedienbar);
      const u = this.eqStellung[band];
      const eqAblesung = eqText(u, this.isolator, this.boostDb, this.cutDb);
      setzText(teile.wert, eqAblesung);
      // Der Bereich daneben. Zugewiesen wird nur, was sich ändert: Diese Schleife läuft
      // in jedem Bild.
      if (teile.bereich) {
        const b = bereichText(this.isolator, this.boostDb, this.cutDb);
        if (teile.bereich.textContent !== b) teile.bereich.textContent = b;
      }
      // Die Einheit steckt schon in `eqText` — für das Auge wie für das Ohr. Gesprochen
      // wird nur der Anschlag anders: „stumm" sagt mehr als „minus unendlich Dezibel".
      sprichWert(teile.regler, eqAblesung.startsWith('−∞') ? 'stumm' : eqAblesung);
      // Stumm ist nur der echte Anschlag im Isolator-Modus.
      setzDaten(teile.kachel, 'kill', String(this.isolator && u <= 0.0005));
      // Die Kill-Taste.
      //
      // Im EQ-Modus ist `wert = 0` kein Kill, sondern −26 dB — die Kurve verbreiteter
      // DJ-Mixer (`dsp/eq.rs`).
      if (teile.kill) {
        const gesperrt = !bedienbar || !this.isolator;
        if (teile.kill.disabled !== gesperrt) teile.kill.disabled = gesperrt;
        const steht = String(this.killMerk[band] !== null);
        if (teile.kill.getAttribute('aria-pressed') !== steht) {
          setzAttr(teile.kill, 'aria-pressed', steht);
        }
        const wink = this.isolator
          ? 'Band ganz weg — noch einmal drücken holt die Stellung von vorher zurück'
          : 'Kill gibt es nur im Isolator-Modus';
        if (teile.kill.getAttribute('aria-label') !== wink) {
          setzAttr(teile.kill, 'aria-label', wink);
        }
      }
    }
    // Dasselbe für die Drehregler: zugeklappter Kanalzug, kein Zeichnen.
    if (zonenAn.kanalzug) zeichneDrehregler(this.drehHuellen);
    for (const steuer of [
      this.e.pitch,
      this.e.pitchBereich,
      this.e.pitchNull,
      this.e.keylock,
      this.e.folgtTempo,
    ]) {
      setzAus(steuer, !bedienbar);
    }
    // Das Deck sagt seine Pitch-Grenze: Liegt das gewünschte Tempo über der Grenze der Quelle, spielt das Deck die Grenze — der Satz
    // dazu steht in der Leiste der Wellenzone (`zeigeTempoMeldung`), und der Wert am Regler trägt es mit: unterstrichen (nicht Farbe
    // allein) und in der Vorlesung. Ein Key-Lock-Fehler (`keylockDeckel`) steht ebenda, als Fehler.
    const aufgegeben = typeof d?.streamAufgegeben === 'string' ? d.streamAufgegeben : '';
    const tempoMeldung = aufgegeben ? { art: 'fehler', satz: aufgegeben } : pitchGrenzSatz(d);
    this.zeigeTempoMeldung(tempoMeldung);
    if (this.e.pitchWert) {
      const p = this.pitchProzent;
      // Zwei Nachkommastellen bei ±8 und ±16 %: Ein Schritt des Reglers ist
      // dort 0,008 bzw. 0,016 %, und beim Angleichen von Hand zählt die
      // zweite Stelle. Bei ±50 % reicht eine.
      const stellen = this.pitchBereich <= 16 ? 2 : 1;
      const gerundet = Math.abs(p) < 0.5 * 10 ** -stellen ? 0 : p;
      const pitchAblesung =
        `${gerundet >= 0 ? '+' : '−'}${Math.abs(gerundet).toFixed(stellen).replace('.', ',')} %`;
      setzText(this.e.pitchWert, pitchAblesung);
      // Exakt Originaltempo: Das Stylesheet zeichnet daran das „0“-Licht.
      const pitchFeld = this.e.pitch?.closest('.pitch');
      if (pitchFeld && pitchFeld.hasAttribute('data-null') !== (p === 0)) {
        if (p === 0) pitchFeld.setAttribute('data-null', '');
        else pitchFeld.removeAttribute('data-null');
      }
      const begrenzt = tempoMeldung !== null && tempoMeldung.art === 'grenze';
      setzDaten(this.e.pitchWert, 'begrenzt', begrenzt ? 'true' : 'false');
      sprichWert(this.e.pitch, begrenzt ? `${pitchAblesung} — ${tempoMeldung.satz}` : pitchAblesung);
    }
    if (this.e.pitchBpm) {
      // Das klingende Tempo, nicht das gespeicherte. Bei Pitch 0 ist es dieselbe Zahl
      // wie im BPM-Feld darueber — dann tritt es weg.
      const bpm = deckRaster(track) ? (d?.effektiveBpm ?? null) : null;
      const gepitcht = Math.abs(this.pitchProzent) >= 0.05;
      // Kein Strich als Rückfall: Das Feld ist dann ohnehin `hidden`, und
      // ein Strich, den niemand sieht, steht trotzdem im Zugriffsbaum.
      setzText(this.e.pitchBpm, bpm ? `${bpm.toFixed(1).replace('.', ',')} BPM` : '');
      zeigeWennNoetig(this.e.pitchBpm, !(!gepitcht || bpm === null));
    }

    const loopAn = d?.loopAn ?? false;
    this.loopEditor.aktualisiere(d, track?.generation ?? null, bedienbar);
    // Herkunft einer Sequenzer-Übergabe: nur sichtbar, wenn es eine gibt.
    this.transferPlakette.aktualisiere(d);
    // Welche Länge läuft, sagt die Engine — nicht die eigene Erinnerung.
    const gemeldet = loopBeats(d);
    if (gemeldet !== null) this.loopLaenge = gemeldet;
    // Ein geladener Track kann immer loopen.
    const hatRaster = deckRaster(track) !== null;
    for (const { knopf, beats } of this.loopKnoepfe) {
      setzAus(knopf, !bedienbar || !hatTrack);
      const aktiv = loopAn && this.loopLaenge === beats;
      setzAttr(knopf, 'aria-pressed', String(aktiv));
      // `aria-label` statt `title`: Ein Tooltip auf einem Bedienelement geht nach dem
      // Klick auf und verdeckt den Zielort. Beides nur, wenn es nicht schon so dasteht.
      if (knopf.hasAttribute('title')) knopf.removeAttribute('title');
      setzAttr(
        knopf,
        'aria-label',
        hatTrack
          ? `Schleife über ${beats} Beat${beats === 1 ? '' : 's'}`
          : 'kein Track geladen',
      );
    }
    // Loop-In und Loop-Out. Sie brauchen kein Beatgrid — das ist ihr Sinn.
    if (this.slipKnopf) {
      setzAus(this.slipKnopf, !bedienbar || !hatTrack);
      setzAttr(this.slipKnopf, 'aria-pressed', String(d?.slip === true));
    }
    if (this.loopInKnopf && this.loopOutKnopf) {
      const gesetzt = this.loopVon !== null;
      setzAus(this.loopInKnopf, !bedienbar || !hatTrack);
      setzAus(this.loopOutKnopf, !bedienbar || !hatTrack || (!gesetzt && !loopAn));
      setzAttr(this.loopInKnopf, 'aria-pressed', String(gesetzt));
      const inSatz = gesetzt
        ? `Loop-Anfang steht bei ${zeit(this.loopVon)} — nochmal drücken setzt ihn neu`
        : `Loop-Anfang ${hatRaster ? 'auf dem Schlag setzen, Umschalt: frei' : 'hier setzen'}`;
      setzAttr(this.loopInKnopf, 'aria-label', inSatz);
      setzAttr(this.loopInKnopf, 'title', inSatz);
      // Der Out-Knopf trägt an sich, was er jetzt tut: Läuft die Schleife, steht er
      // gedrückt (`aria-pressed`), und der nächste Druck schaltet sie ab — wie eine
      // Loop-Taste am Player.
      setzAttr(this.loopOutKnopf, 'aria-pressed', String(loopAn));
      const outSatz = loopAn
        ? 'Schleife abschalten'
        : gesetzt
          ? `Loop-Ende ${hatRaster ? 'auf dem Schlag setzen, Umschalt: frei' : 'hier setzen und die Schleife starten'}`
          : 'erst den Loop-Anfang setzen';
      setzAttr(this.loopOutKnopf, 'aria-label', outSatz);
      setzAttr(this.loopOutKnopf, 'title', outSatz);
    }

    // Läuft eine Schleife, die zu keiner angebotenen Länge passt, sagt das
    // die Anzeige trotzdem — sonst springt die Position ohne Erklärung.
    if (this.loopBehaelter) {
      const fremd = loopAn && gemeldet === null;
      setzDaten(this.loopBehaelter, 'fremd', String(fremd));

      // Der Rahmen allein sagt nicht, was er meint. Ein `title` erscheint erst, wenn die
      // Maus eine Sekunde stillsteht, und mit der Tastatur gar nicht.
      let marke = this.loopBehaelter.querySelector(':scope > .loop-fremd');
      if (fremd && !marke) {
        marke = document.createElement('span');
        marke.className = 'loop-fremd';
        setzText(marke, 'eigene Länge');
        setzAttr(marke, 'title', 'Es läuft eine Schleife, deren Länge zu keinem dieser Knöpfe passt');
        this.loopBehaelter.append(marke);
      } else if (!fremd && marke) {
        marke.remove();
      }
    }
    this.setzeLoopBasis(d, hatTrack, hatRaster);
    if (!loopAn) this.loopLaenge = null;

    // Der Cue-Punkt: im Titel des Knopfs, und gehalten trägt der Knopf die Marke.
    if (this.e.cue) {
      const cueTitel = typeof d?.cueS === 'number'
        ? `Cue-Punkt bei ${d.cueS.toFixed(2).replace('.', ',')} s`
        : 'Cue-Punkt: Trackanfang';
      if (this.e.cue.title !== cueTitel) this.e.cue.title = cueTitel;
      this.e.cue.classList.toggle('knopf-aktiv', Boolean(d?.cueHaelt));
    }

    const cues = d?.hotcues ?? [];
    // Dieselben Positionen, die die Knöpfe tragen, gehören auf die
    // Wellenform — sonst sind acht Cues acht Überraschungen.
    this.uebersicht.setzeHotcues(cues, gesamt, HOTCUE_FARBEN, HOTCUE_SCHRIFT);
    this.ausschnitt?.setzeMarken(cues, HOTCUE_FARBEN);
    this.ausschnitt?.setzeSchleife(loopAn, d?.loopVonS, d?.loopBisS);
    // Die titelgebundenen Marken — aus der Bibliothek, über den Statusbericht; ohne
    // Marke entsteht kein Element.
    this.uebersicht.setzeTitelmarken(hatTrack ? d?.titelMarken ?? [] : [], gesamt);
    this.hotcueKnoepfe.forEach((knopf, i) => {
      setzAus(knopf, !bedienbar || !hatTrack);
      const pos = cues[i];
      const gesetzt = pos != null;
      if (hatTrack) this.cueRueckweg.bericht(i, gesetzt);
      const zurueck = this.cueRueckweg.stelle(i, performance.now()) !== null;
      if (zurueck !== (knopf.dataset.zurueck === 'true')) {
        setzDaten(knopf, 'zurueck', String(zurueck));
        knopf.replaceChildren(zurueck ? symbol('zurueck', 14) : String(i + 1));
      }
      setzDaten(knopf, 'gesetzt', String(gesetzt));
      const was = zurueck ? `Cue ${i + 1} gelöscht — Klick holt ihn zurück, Umschalt+Klick setzt ihn neu` : gesetzt
        // Der Tastaturweg gehört in den Text, sonst weiss nur der davon, der den Code
        // gelesen hat.
        ? `Cue ${i + 1} bei ${zeit(pos)} — Klick springt, Umschalt+Klick spannt eine `
          + `Schleife zu einem zweiten Cue, Rechtsklick oder Entf löscht`
        : `Cue ${i + 1} frei — Klick setzt ihn ${hatRaster ? 'auf den Schlag, mit Umschalt genau hier' : 'hier'}`;
      setzAttr(knopf, 'aria-label', was);
      // Der sichtbare Text ist nur die Ziffer. Ohne `aria-label` hängt der
      // zugängliche Name allein an `title`, und den liest nicht jede
      // Sprachausgabe.
      setzAttr(knopf, 'aria-label', was);
    });

    for (const steuer of [
      this.e.iso,
      this.e.eqMitte,
      this.e.eqVorgabe,
      this.e.filter,
      this.e.guete,
      this.e.trim,
      this.e.send,
      this.e.boost,
      this.e.filterTyp,
      this.e.trennTief,
      this.e.trennHoch,
      this.e.faderKurve,
      this.e.kfxEcho,
      this.e.kfxHall,
      this.e.kfxAnteil,
      this.e.kfxBeats,
      this.e.kfxLaenge,
      this.e.kfxDaempfung,
    ]) {
      setzAus(steuer, !bedienbar);
    }
    // Angleichen: nur mit einem Titel, dessen Datei dieses Fenster kennt.
    const messbar = Boolean(zustand.decks.get(this.kennung)?.hatTrack && this.titelPfad);
    setzAus(this.e.angleichen, !bedienbar || !messbar || Boolean(this.misst));
    setzAttr(this.e.angleichen, 'title', this.misst ? 'Misst …' : !messbar ? 'Lautheit angleichen: Titel aus der Bibliothek laden' : this.angleichSatz || 'Lautheit angleichen');
    // Die Kennlinie.
    //
    // Der Cut ist im Isolator-Modus gesperrt und sagt im Titel, warum: Dort geht der
    // untere Ast quadratisch bis zur exakten Null, und ein Regler, der nichts bewirkt,
    // ist schlimmer als keiner.
    if (this.e.cut) {
      const gesperrt = !bedienbar || this.isolator;
      if (this.e.cut.disabled !== gesperrt) this.e.cut.disabled = gesperrt;
      const wink = this.isolator
        ? 'Im Isolator-Modus geht der untere Ast bis −∞'
        : 'Wie tief die Bänder im EQ-Modus absenken';
      if (this.e.cut.getAttribute('aria-label') !== wink) {
        setzAttr(this.e.cut, 'aria-label', wink);
      }
    }
    if (this.e.boostWert) {
      const b = `+${zahl(this.boostDb, 1)} dB`;
      setzText(this.e.boostWert, b);
      sprichWert(this.e.boost, b);
    }
    // Die Weiche. Zugewiesen wird nur, was sich ändert — diese Methode läuft in jedem
    // Bild.
    for (const [wert, feld, hz] of [
      [this.e.trennTiefWert, this.e.trennTief, this.trennTiefHz],
      [this.e.trennHochWert, this.e.trennHoch, this.trennHochHz],
    ]) {
      if (!wert) continue;
      const t = `${Math.round(hz)} Hz`;
      if (wert.textContent !== t) wert.textContent = t;
      sprichWert(feld, t);
    }
    if (this.e.cutWert) {
      // Im Isolator-Modus steht hier, was wirklich gilt — nicht die Zahl,
      // die der gesperrte Regler zeigt. Eine Ablesung, die etwas anderes
      // behauptet als der Klang, ist der Fehler, gegen den es die
      // Bereichsangabe neben den Bändern überhaupt gibt.
      const c = this.isolator ? '−∞ (Isolator)' : `−${zahl(Math.abs(this.cutDb), 0)} dB`;
      setzText(this.e.cutWert, c);
      sprichWert(this.e.cut, c);
    }
    // Der Trim mit Vorzeichen — auch die Null bekommt eines. Ein blosses
    // „0,0 dB" liesse offen, ob der Regler in der Mitte steht oder gerade
    // erst dorthin gelaufen ist; „±0,0 dB" sagt: genau neutral.
    if (this.e.trimWert) {
      const t = this.trimDb;
      const vorzeichen = Math.abs(t) < 0.05 ? '±' : t > 0 ? '+' : '−';
      const trimAblesung = `${vorzeichen}${zahl(Math.abs(t), 1)} dB`;
      setzText(this.e.trimWert, trimAblesung);
      sprichWert(this.e.trim, trimAblesung);
    }
    // Der Effekt-Send in ganzen Prozent. „100 %" ist die Vorgabe und heisst: Dieser
    // Kanal geht ungekürzt in den Slot.
    if (this.e.sendWert) {
      const sendProzent = Math.round(this.sendAnteil * 100);
      const sendAblesung = `${sendProzent} %`;
      setzText(this.e.sendWert, sendAblesung);
      sprichWert(this.e.send, sendAblesung);
      // Farbiger Bogen = verstellt, wie bei den fünf Knöpfen daneben, deren
      // Bogen erst neben der Mitte Farbe trägt: Auf der Vorgabe (100 %) bleibt
      // der Send-Ring leise; die Farbe kommt aus dem Stylesheet.
      const huelle = this.e.send?.parentElement;
      if (huelle?.classList.contains('dreh')) {
        const vorgabe = Number(this.e.send.dataset.vorgabe ?? 100);
        const weicht = sendProzent !== vorgabe;
        if (huelle.hasAttribute('data-abweichung') !== weicht) {
          if (weicht) huelle.setAttribute('data-abweichung', '');
          else huelle.removeAttribute('data-abweichung');
        }
      }
    }

    // Der Insert-Slot dieses Kanals.
    //
    // Der Bericht ist die Wahrheit, nicht der Regler.
    const kfxBericht = d?.kanalEffekt;
    if (kfxBericht && typeof kfxBericht.umgangen === 'boolean') {
      this.kfx = {
        typ: kfxBericht.typ === 'hall' ? 'hall' : 'echo',
        umgangen: kfxBericht.umgangen,
        anteil: this.kfxHaelt === 'anteil' ? this.kfx.anteil : kfxBericht.anteil,
        beats: kfxBericht.beats,
        // Tempo und Bezug kommen nur von hier. Eine aeltere Engine kennt `bpmBezug` nicht -
        // dann bleibt der letzte bekannte Bezug stehen, statt „Sequenzer" zu behaupten.
        bpm: kfxBericht.bpm,
        bpmBezug: kfxBericht.bpmBezug ?? this.kfx.bpmBezug,
        laenge: this.kfxHaelt === 'laenge' ? this.kfx.laenge : kfxBericht.laenge,
        daempfung:
          this.kfxHaelt === 'daempfung' ? this.kfx.daempfung : kfxBericht.daempfung,
      };
    }
    const kfx = this.kfx;
    const kfxEcho = kfx.typ !== 'hall';
    const kfxAn = !kfx.umgangen;
    for (const knopf of [this.e.kfxEcho, this.e.kfxHall]) {
      if (!knopf) continue;
      const gewaehlt = kfxAn && knopf.dataset.typ === (kfxEcho ? 'echo' : 'hall');
      setzAttr(knopf, 'aria-pressed', String(gewaehlt));
      knopf.classList.toggle('knopf-aktiv', gewaehlt);
    }
    // Die Zeitwahl gehört dem Echo: Beim Hall tritt sie weg, statt grau zu werden.
    zeigeWennNoetig(this.e.kfxZeitZeile, !!kfxEcho);
    if (this.e.kfxAnteil && this.kfxHaelt !== 'anteil') {
      const v = String(Math.round(kfx.anteil * 100));
      if (this.e.kfxAnteil.value !== v) this.e.kfxAnteil.value = v;
    }
    if (this.e.kfxAnteilWert) {
      // Der Wert steht auch bei umgangenem Slot da: Er lässt sich vorwählen und gilt, sobald der Effekt einsetzt. Dass er
      // gerade nicht klingt, zeigt die matte Zeile und sagt der Vorlesetext.
      const anteilAblesung = `${Math.round(kfx.anteil * 100)} %`;
      setzText(this.e.kfxAnteilWert, anteilAblesung);
      sprichWert(this.e.kfxAnteil, kfxAn ? anteilAblesung : `${anteilAblesung}, Effekt aus`);
    }
    // Der Zustand des Inserts am Deck: `data-insert` nennt den gewählten Effekt („echo“, „hall“,
    // leer = umgangen), `data-insert-hoerbar` sagt, ob er auch klingt — gewählt und Anteil über
    // null. Daraus zeichnet das Stylesheet das Zustandslicht der Insert-Leiste, ohne dass jemand
    // die Klappe öffnen muss.
    setzAttr(this.wurzel, 'data-insert', kfxAn ? (kfxEcho ? 'echo' : 'hall') : '');
    setzAttr(this.wurzel, 'data-insert-hoerbar', String(kfxAn && kfx.anteil > 0));
    if (this.e.kfxBeats && this.e.kfxBeats.value !== String(kfx.beats)) {
      this.e.kfxBeats.value = String(kfx.beats);
    }
    if (this.e.kfxZeitWert) {
      // Die Millisekunden dazu, und worauf sie sich beziehen: „1/8"
      // allein sagt nicht, wie lang das ist, und das Bezugstempo steht
      // nirgends sonst.
      //
      // Fehlt das Grid, steht dort die benannte Zeitbasis mit ihrem Namen, genau wie bei der
      // Beatloop: eine Zahl aus dem Haus, nicht aus dem Track, und die Karte sagt das hin.
      const ms = Math.round((60 / kfx.bpm) * kfx.beats * 1000);
      const langBezug =
        kfx.bpmBezug === 'gesamt'
          ? 'dem Gesamttempo'
          : kfx.bpmBezug === 'sequenzer'
            ? 'dem Tempo des Sequenzers'
            : 'dem Beatgrid dieses Decks';
      const lang = `Echozeit ${ms} ms, gerechnet mit ${langBezug}: ${zahl(kfx.bpm)} BPM`;
      zeigeEffektzeit(this.e.kfxZeitWert, ms, kfx.bpmBezug === 'sequenzer' ? 'sequenzer' : 'tempo', lang);
      // In der Platte steht die Zahl erst in einer breiten Karte; an der Taktwahl ist sie immer zu lesen.
      if (this.e.kfxBeats && this.e.kfxBeats.title !== lang) this.e.kfxBeats.title = lang;
    }
    // Dasselbe Feld, zwei Bedeutungen - also auch zwei Beschriftungen.
    if (this.e.kfxLaengeMarke) {
      const marke = kfxEcho ? 'Fahne' : 'Raum';
      if (this.e.kfxLaengeMarke.textContent !== marke) {
        setzText(this.e.kfxLaengeMarke, marke);
      }
    }
    if (this.e.kfxLaenge && this.kfxHaelt !== 'laenge') {
      const roh = kfxEcho ? (kfx.laenge / FX_FAHNE_MAX) * 100 : kfx.laenge * 100;
      const v = String(Math.round(Math.max(0, Math.min(100, roh))));
      if (this.e.kfxLaenge.value !== v) this.e.kfxLaenge.value = v;
    }
    if (this.e.kfxLaengeWert) {
      const laengeAblesung = kfxEcho
        ? `${zahl(kfx.laenge)} s`
        : `${Math.round(kfx.laenge * 100)} %`;
      setzText(this.e.kfxLaengeWert, laengeAblesung);
      sprichWert(this.e.kfxLaenge, laengeAblesung);
    }
    if (this.e.kfxDaempfung && this.kfxHaelt !== 'daempfung') {
      const v = String(Math.round(kfx.daempfung * 100));
      if (this.e.kfxDaempfung.value !== v) this.e.kfxDaempfung.value = v;
    }
    if (this.e.kfxDaempfungWert) {
      const daempfungAblesung = `${Math.round(kfx.daempfung * 100)} %`;
      setzText(this.e.kfxDaempfungWert, daempfungAblesung);
      sprichWert(this.e.kfxDaempfung, daempfungAblesung);
    }
    const filterAblesung = filterText(this.filterStellung, this.filterTypWahl);
    setzText(this.e.filterWert, filterAblesung);
    sprichWert(this.e.filter, filterAblesung);
    if (this.e.gueteWert) {
      const gueteAblesung = this.guete.toFixed(2).replace('.', ',');
      setzText(this.e.gueteWert, gueteAblesung);
      sprichWert(this.e.guete, gueteAblesung);
    }
    // Verstellte Resonanz am Griff sichtbar, wie der Send: Solange die Güte von ihrer Vorgabe
    // (`data-vorgabe`, 707 = 0,71) abweicht, trägt der Griff der Klappe `data-abweichung` — die
    // Einstellung liegt nicht unbemerkt hinter dem Zu. Nur bei Änderung.
    if (this.e.guete) {
      if (this.gueteGriff === undefined) {
        this.gueteGriff = this.e.guete.closest('details.guete-details')?.querySelector(':scope > summary') ?? null;
      }
      if (this.gueteGriff) {
        const vorgabe = Number(this.e.guete.dataset.vorgabe ?? 707);
        const weicht = Math.round(this.guete * 1000) !== vorgabe;
        if (this.gueteGriff.hasAttribute('data-abweichung') !== weicht) {
          this.gueteGriff.toggleAttribute('data-abweichung', weicht);
        }
      }
    }

    if (this.e.gainWert) {
      const gainAblesung = dezibel(zustand.gewuenschtDeckDb.get(this.kennung) ?? -6);
      setzText(this.e.gainWert, gainAblesung);
      sprichWert(this.e.gain, gainAblesung);
    }

    // Der PFL-Knopf. Er ist nur bedienbar, wenn es einen Kopfhörerweg gibt — sonst
    // nennt der `title` den Grund.
    if (this.e.pfl) {
      const wegDa = zustand.cueWeg !== 'aus';
      const an = zustand.pfl.get(this.kennung) ?? false;
      setzAus(this.e.pfl, !bedienbar || !wegDa);
      setzAttr(this.e.pfl, 'aria-pressed', String(an));
      this.e.pfl.classList.toggle('knopf-aktiv', an);
      this.e.pfl.ariaLabel = wegDa
        ? `Diesen Kanal im Kopfhörer vorhören — vor dem Fader, ${an ? 'läuft' : 'aus'}`
        : (zustand.cueFehler || 'Kein Cue-Gerät gewählt — in den Einstellungen unter Audio wählen');
    }

    // Der Zuweisungsschalter. Gedrueckt ist, was die Engine meldet.
    for (const knopf of this.e.xfadeWahl?.querySelectorAll('.xfade-knopf') ?? []) {
      const gewaehlt = zustand.xfadeSeite.get(this.kennung) ?? XfadeSeite.DURCH;
      setzAttr(knopf, 'aria-pressed', String(knopf.dataset.seite === gewaehlt));
      setzAus(knopf, !bedienbar);
    }

    this.zeichnePegel();
    // Fortschritt, Vergleichsspur und Ausschnitt stehen in `zeichneBewegung` — sie
    // bewegen sich in jedem Bild.

    // Die Zahl daneben steht auch bei zugeklappter Zone im Kopf — sie
    // gehört zum Deck, nicht zur Zeichenfläche, und ist billig.
    this.zeigeVersatz();

    const a = deckRaster(track);
    // Ein Strich steht für einen Wert, der zu einem vorhandenen Ding gehört und noch
    // fehlt. Ohne Track gehört er zu nichts — dann sagt der Kopf „kein Track geladen",
    // und zwei Striche darunter wiederholen das nur unverständlicher.
    setzDaten(this.e.analyse, 'track', String(Boolean(track)));
    if (this.e.bpm) {
      // Track da, Tempo nicht: Das ist der Strich-Fall — die Analyse ist gelaufen, das
      // Feld gehört zum Track, der Wert fehlt. `setzText` und nicht `textContent =`.
      setzText(this.e.bpm, !track
        ? ''
        : (a ? `${a.bpm.toFixed(1).replace('.', ',')} BPM` : '— BPM'));
      this.e.bpm.tabIndex = track && bedienbar ? 0 : -1;
      setzAttr(this.e.bpm, 'aria-disabled', String(!track || !bedienbar));
      setzDaten(this.e.bpm, 'quelle', track?.tempoQuelle?.art ?? (a ? 'analyse' : 'unbekannt'));
      // Ein Strich ohne Grund sieht aus wie ein Fehler. Steht ein Track im
      // Deck und trotzdem kein Tempo, gehört der Grund dazu.
      const hinweis = !track
        ? ''
        : (!a
          ? 'Tempo unbekannt — anklicken zum Eingeben oder Tappen'
          : `${track.tempoQuelle ? (track.tempoQuelle.art === 'projekt' ? 'Aus dem Projekt' : track.tempoQuelle.art === 'tap' ? 'Getappt' : 'Von Hand') : 'Analysiert'} — anklicken zum Bearbeiten`);
      if (this.e.bpm.hasAttribute('title')) this.e.bpm.removeAttribute('title');
      if (this.e.bpmHinweis) {
        const hinweisId = `bpm-hinweis-${this.kennung}`;
        setzAttr(this.e.bpmHinweis, 'id', hinweisId);
        setzText(this.e.bpmHinweis, hinweis);
        if (hinweis) setzAttr(this.e.bpm, 'aria-describedby', hinweisId);
        else if (this.e.bpm.hasAttribute('aria-describedby')) this.e.bpm.removeAttribute('aria-describedby');
      }
    }
    // Das Folge-Zeichen der Tempo-Kopplung.
    //
    // Es erscheint nur, wo es etwas zu sagen hat: Kopplung an und dieses Deck folgt
    // ihr ausdrücklich.
    const zielBpm = zustand.tempoKopplungBpm;
    const reichweite = kopplungErreichbar(a?.bpm ?? null, zielBpm);
    if (this.e.folgt) {
      const folgt = d?.folgtTempo ?? false;
      // Sichtbar, wenn es etwas zu sagen gibt: das Folgen selbst — oder der
      // Grund, warum dieses Deck gerade nicht folgen kann.
      const sichtbar = zielBpm > 0 && (folgt || !reichweite.erreichbar);
      zeigeWennNoetig(this.e.folgt, !!sichtbar);
      if (sichtbar) {
        const kann = a !== null;
        // Ein Kreuz statt der Doppelpfeile: „⇄ 200,0" heisst „folgt 200",
        // und genau das darf hier nicht stehen, wenn es nicht folgt.
        setzText(this.e.folgt, folgt ? `⇄ ${zahl(zielBpm, 1)}` : `✕ ${zahl(zielBpm, 1)}`);
        setzDaten(this.e.folgt, 'aus', String(folgt && !kann));
        setzDaten(this.e.folgt, 'unerreichbar', String(!folgt));
        if (!folgt) {
          // Das Pluszeichen von Hand: `zahl` setzt nur das Minus (und zwar
          // als U+2212), ein „+61,3 %" liest sich aber anders als „61,3 %".
          const vz = reichweite.prozent > 0 ? '+' : '';
          setzAttr(this.e.folgt, 'title',
            `Gesamt ${zahl(zielBpm, 1)} BPM unerreichbar — dieses Deck steht bei ` +
            `${zahl(a.bpm, 1)} BPM, das wären ${vz}${zahl(reichweite.prozent, 1)} % ` +
            '(Grenze ±50 %)');
        } else {
          this.e.folgt.ariaLabel = kann
            ? `folgt der Tempo-Kopplung: ${zahl(zielBpm, 1)} BPM`
            : 'kein Beatgrid — dieses Deck folgt der Tempo-Kopplung nicht';
        }
      }
    }
    // Und derselbe Grund am Knopf, der ihn auslöst. Der Knopf wird nicht gesperrt. Er
    // bleibt drückbar, die Engine antwortet mit demselben Satz in den Verlauf.
    if (this.e.folgtTempo) {
      const unerreichbar = zielBpm > 0 && !reichweite.erreichbar;
      setzDaten(this.e.folgtTempo, 'unerreichbar', String(unerreichbar));
      this.e.folgtTempo.ariaLabel = unerreichbar
        ? `Gesamt ${zahl(zielBpm, 1)} BPM ist für dieses Deck unerreichbar ` +
          `(${zahl(a.bpm, 1)} BPM, Grenze ±50 %)`
        : 'Dieses Deck folgt dem Gesamttempo aus der Master-Karte';
    }
    if (this.e.tonart) {
      const k = track?.analyse?.tonart ?? null;
      // Camelot vorn, der uebliche Name als Zusatz: die Zahl braucht man beim
      // Auflegen, den Namen zum Nachschlagen.
      // Camelot in einer eigenen Spanne, der Name in einer zweiten:
      // In der engen Kachel tritt der Name weg (fuer das Auge, nicht
      // fuer die Vorlesung - siehe `.ton-name` im Stylesheet), und
      // uebrig bleibt genau das, was man beim Auflegen liest.
      const tonFertig = (kinder) => k
        && kinder.length === 2
        && kinder[0].textContent === k.camelot
        && kinder[1].textContent === ` · ${k.name}`;
      if (!track) {
        if (this.e.tonart.firstChild) this.e.tonart.replaceChildren();
      } else if (k) {
        if (!tonFertig(this.e.tonart.children)) {
          const code = document.createElement('span');
          setzText(code, k.camelot);
          const name = document.createElement('span');
          name.className = 'ton-name';
          setzText(name, ` · ${k.name}`);
          this.e.tonart.replaceChildren(code, name);
        }
      } else if (!this.e.tonart.querySelector('svg.sym')) {
        // Track da, Tonart nicht (noch in Analyse oder nicht erkannt): ein gedämpftes
        // Symbol statt eines Strichs, der wie ein Messwert aussieht.
        const bild = symbol('analyse', 14);
        bild.removeAttribute('aria-hidden');
        bild.setAttribute('role', 'img');
        bild.setAttribute('aria-label', 'keine Tonart erkannt');
        this.e.tonart.replaceChildren(bild);
      }
      setzDaten(this.e.tonart, 'leer', String(!k));
      if (!track) {
        this.e.tonart.removeAttribute('title');
      } else {
        setzAttr(this.e.tonart, 'title', k
          ? `Tonart ${k.name} (${k.camelot}) — Übereinstimmung ${(k.korrelation * 100).toFixed(0)} %`
          : 'keine Tonart erkannt');
      }
    }
    // Der Kopf hat einen anderen Text bekommen: ein anderer Track, „wird geladen …",
    // sein Tempo, seine Tonart. An diesen Texten messen Reihen des Decks, und der
    // Umbruchwächter des Zooms (`pult-lupe.js`) sieht Text nicht — er liefe sonst bei
    // jeder laufenden Zahl.
    const kopfStand = `${laedt}|${track ? track.name : ''}|${a ? a.bpm.toFixed(1) : ''}|${track?.analyse?.tonart?.camelot ?? ''}`;
    if (kopfStand !== this.kopfStand) {
      this.kopfStand = kopfStand;
      lupe?.geometrie(this.wurzel);
    }
    // Der dritte Fall - ein Track, von dem nur ein Teil ankam - sitzt am Namen.
    const hinweise = [];
    if (a?.oktavVerdacht) hinweise.push(`Oktave unsicher (${a.oktavKandidaten
      .map((k) => k.toFixed(0)).join(' / ')})`);
    if (a?.nichtKonstant) hinweise.push('Tempo schwankt');
    // Und der dritte Grund, dem Raster nicht blind zu trauen: Die Analyse hat nur den
    // Anfang gesehen.
    //
    // Der Satz gilt auch ohne Analyse.
    const fensterS = track?.analyseFensterS;
    if (Number.isFinite(fensterS) && fensterS > 0) {
      hinweise.push(`Analyse aus den ersten ${fensterS} s`);
    }
    const warnsatz = hinweise.join(' · ');
    if (this.e.analyseDetail) {
      // Der Satz steht hier, nicht nur im Titel. Auf der Fläche ist die Warnung nur ein
      // Zeichen; einen `title` sagt ein Screenreader nicht zuverlässig an.
      const teile = a
        ? [`${a.beats} Beats · ±${a.residuenMs.toFixed(1).replace('.', ',')} ms · ${a.dauerMs} ms`]
        : [];
      if (warnsatz) teile.push(warnsatz);
      setzText(this.e.analyseDetail, teile.join(' · '));
    }
    if (this.e.analyseWarnung) {
      // Nur das Zeichen auf die Fläche, der ganze Satz in den Titel.
      //
      // Der Satz braucht 217 px, und die sind dort nicht frei.
      setzDaten(this.e.analyseWarnung, 'an', String(warnsatz !== ''));
      if (warnsatz) {
        setzAttr(this.e.analyseWarnung, 'title', warnsatz);
      } else {
        this.e.analyseWarnung.removeAttribute('title');
      }
    }
  }
}

/**
 * Deck-Kennung → Bedienung. Wächst und schrumpft mit der Kanalzahl.
 *
 * Die Oberfläche rät das nie.
 *
 * @type {Map<string, Deckbedienung>}
 */
const bedienungen = new Map();

/** Die Originalfelder wohnen in der vorhandenen Einstellungszeile. */
let wellenAnsichtZeile = null;

function aktualisiereWellenansichten() {
  if (!wellenAnsichtZeile) return;
  const felder = [];
  for (const [kennung, bedienung] of bedienungen) {
    const feld = bedienung.e.ansicht;
    const label = feld?.closest('.deck-ansicht');
    if (!label) continue;
    // Nur die Kennung („A“): Die Zeile heißt „Wellenansicht · Je Deck“, und bei sechzehn Decks stünde „Deck“ sechzehnmal da.
    // Der Name für die Sprachausgabe bleibt der volle (`aria-label` des Feldes, gleich darunter).
    setzText(label.querySelector('[data-ansicht-deck]'), kennung.toUpperCase());
    setzAttr(feld, 'aria-label', `Wellenansicht für Deck ${kennung.toUpperCase()}`);
    setzDaten(label, 'deck', kennung);
    if (label.hidden) label.hidden = false;
    felder.push(label);
    if (label.parentNode !== wellenAnsichtZeile) wellenAnsichtZeile.append(label);
  }
  // Wegfallende Decks nehmen auch ihr ausgelagertes Feld mit. Ein später
  // neu gebautes Deck behält den vorhandenen Speicher-/Resetweg.
  for (const label of [...wellenAnsichtZeile.children]) {
    if (!felder.includes(label)) label.remove();
  }
}

function vergleichssicht() {
  return vergleichSichtAus(aktiveDecks, k => bedienungen.get(k)?.e.vergleich?.value);
}

function meldeVergleichssicht(auftrag = null, angewendet = false) {
  if (!Number.isSafeInteger(zustand.sitzungsId)) return;
  sende({ type: 'vergleichMelden', id: neueId(), vergleiche: vergleichssicht(), auftrag, angewendet }, null);
}

/**
 * Die Kürzel der Kanäle, die gerade aufgebaut sind.
 *
 * Startet mit dem, was auch die Engine als Vorgabe hat. Sobald der erste
 * Statusbericht da ist, gilt dessen Länge.
 *
 * @type {string[]}
 */
let aktiveDecks = [];

/** Holt oder baut den Platzhalter eines Decks im Pult. */
function deckPlatz(kuerzel) {
  let platz = document.getElementById(`deck-${kuerzel}-platz`);
  if (!platz) {
    platz = document.createElement('div');
    platz.id = `deck-${kuerzel}-platz`;
    document.querySelector('.pult')?.append(platz);
  }
  return platz;
}

/**
 * Schiebt die Kinder des Pults in die richtige Reihenfolge.
 *
 * Die linke Deck-Hälfte, die Fuge, der Mixer, der Master, die Fuge, die rechte
 * Hälfte — das ist die Anordnung eines echten Vierdeck-Pults. Für zwei Decks
 * heisst sie A | Mixer | Master | B.
 */
function ordnePult() {
  const pult = document.querySelector('.pult');
  const mixer = pult?.querySelector(':scope > .mixer');
  const master = pult?.querySelector(':scope > .master');
  if (!pult || !mixer) return;

  const fugeA = pult.querySelector('[data-splitter="a"]');
  const fugeB = pult.querySelector('[data-splitter="b"]');
  const links = Math.ceil(aktiveDecks.length / 2);

  const folge = [];
  for (const k of aktiveDecks.slice(0, links)) folge.push(deckPlatz(k));
  if (fugeA) folge.push(fugeA);
  folge.push(mixer);
  if (master) folge.push(master);
  if (fugeB) folge.push(fugeB);
  for (const k of aktiveDecks.slice(links)) folge.push(deckPlatz(k));

  pult.append(...folge);
  pult.toggleAttribute('data-viele-decks', aktiveDecks.includes('g'));
  // Für Regeln außerhalb des Pults (Raster des Blatts, Rollrinne) dasselbe an der Wurzel.
  document.documentElement.toggleAttribute('data-wenige-decks', !aktiveDecks.includes('g'));
}

// Eine offene Tafel hebt ihre Karte über die angeheftete Bibliothek. Als Merkmal und nicht als `:has()`.
for (const karte of document.querySelectorAll('.karte.mixer, .karte.master')) {
  new MutationObserver(() => karte.toggleAttribute('data-tafel-offen',
    karte.querySelector('details[open] > .klappe-tafel, .master-griff[aria-expanded="true"]') !== null))
    .observe(karte, { subtree: true, attributes: true, attributeFilter: ['open', 'aria-expanded'] });
}

/**
 * Baut die Oberfläche auf `anzahl` Kanäle um.
 *
 * Gerufen wird das aus dem Statusbericht, nicht aus dem Klick. Andersherum
 * stünde hier eine Behauptung — und wäre falsch, sobald die Engine den Befehl
 * absagt.
 *
 * @param {number} anzahl
 * @param {boolean} [ausStatus] Erst der echte Status erlaubt eine Nachfrage.
 */
function stelleKanaeleEin(anzahl, ausStatus = false) {
  const gewuenscht = deckListe(anzahl);
  if (gewuenscht.join() === aktiveDecks.join()) return;

  // Abbauen, was wegfällt. Der Platzhalter geht mitsamt allem, was daran
  // hängt — ein entfernter Knoten nimmt seine Ereignisse mit.
  for (const k of aktiveDecks) {
    if (gewuenscht.includes(k)) continue;
    bedienungen.get(k)?.loopEditor?.entfernen();
    bedienungen.get(k)?.transferPlakette?.entfernen();
    bedienungen.delete(k);
    document.getElementById(`deck-${k}-platz`)?.remove();
    zustand.decks.delete(k);
    zustand.tracks.delete(k);
    zustand.gewuenschtDeckDb.delete(k);
  }

  // Aufbauen, was dazukommt.
  let neueBedienung = false;
  for (const k of gewuenscht) {
    if (bedienungen.has(k)) continue;
    if (!zustand.gewuenschtDeckDb.has(k)) zustand.gewuenschtDeckDb.set(k, -6);
    const neu = new Deckbedienung(k, deckPlatz(k));
    bedienungen.set(k, neu);
    neueBedienung = true;

    // Die Trackangaben nachziehen, die schon da sind.
    //
    // Beim Neuladen der Seite schickt die Engine `trackLoaded` für jedes Deck mit
    // Track — sofort nach dem `hello`, bevor der erste Statusbericht die Kanalzahl
    // gemeldet hat.
    const schon = zustand.tracks.get(k);
    if (schon) {
      neu.titelPfad = titelPfadGemerkt(k, schon);
      neu.ladeWellenform(schon.wellenformUrl ?? '');
    }
    // Einmal vollständig initialisieren, auch unterhalb des Sichtfelds. Erst danach
    // darf die Zeichenschleife unsichtbare Decks überspringen.
    neu.zeichne(false);
  }

  aktiveDecks = gewuenscht;
  // Jede Zeile der Bibliothek trägt einen Knopf je Deck.
  gezeichneteBibliothek = -1;
  aktualisiereWellenansichten();
  // Die Gliederung der Karten folgt der Breite ihrer Kachel. Bis sechs Decks gibt es
  // nur „reihe“.
  if (aktiveDecks.length < ENG_AB_DECKS) for (const b of bedienungen.values()) b.gliedere(false);
  ordnePult();
  panels.setzeDecks(aktiveDecks);
  beobachteGliederung(aktiveDecks.length, (karte, eng) => bedienungen.get(karte.dataset.deck)?.gliedere(eng));
  beobachteDeckOberkanten();
  // Die Vergleichstafel bietet nur Decks an, die es gibt.
  vergleich?.decksGeaendert();
  // Und der Griff im Deckkopf ebenso — dort alle ausser dem eigenen.
  for (const b of bedienungen.values()) b.fuelleVergleichswahl(aktiveDecks);
  meldeVergleichssicht();
  fuelleAngleichDecks();
  // Und die Ausgabe des Sequenzers - dieselbe Kanalliste.
  fuelleSeqZielWahl();
  zustand.schmutzig = true;
  // Neue Karten brauchen ihre erste echte Mischung, bevor sie die Vorgabe einmalig
  // legen. Gebuendelt je Aufbau, nie je Statusbericht.
  if (ausStatus && neueBedienung) sende(getSettings(neueId()), null);
}

// -- Vergleich: zwei Spuren nebeneinander oder uebereinander -----------
//
// Zwei Spuren lassen sich uebereinanderlegen oder in anderen Ansichten zeigen.

/** Wie viele Sekunden die Vergleichsflaeche zeigt, bis jemand es aendert. */
const VERGLEICH_FENSTER = 8;

/**
 * Der Phasenversatz zwischen zwei Decks.
 *
 * Gerechnet aus den beiden Beatgrids und den beiden Positionen: Wo steht jedes
 * Deck innerhalb seines Beats? Die Differenz ist der Versatz, und sie wird auf das
 * halbe Beatintervall zusammengefaltet.
 *
 * @param {string} a
 * @param {string} b
 * @returns {{ms: number, prozent: number, intervallS: number}|null}
 */
function phasenversatz(a, b) {
  if (!a || !b || a === b) return null;
  const decks = [];
  for (const k of [a, b]) {
    const bedienung = bedienungen.get(k);
    const raster = deckRaster(zustand.tracks.get(k));
    if (!bedienung || !raster) return null;
    // Laeuft das Deck schneller, ist ein Schlag kuerzer zu hoeren. Die Phase im Schlag bleibt davon unberuehrt: Stelle
    // und Beatgrid stehen beide in der Zeit der Datei (`schlagVersatz`, dieselbe Rechnung wie die Beatphase im Mixer).
    const schlag = raster.intervalS / (1 + bedienung.pitchProzent / 100);
    if (!Number.isFinite(schlag) || schlag <= 0) return null;
    decks.push({ s: bedienung.positionJetzt(), anker: raster.anchorS, intervall: raster.intervalS, schlag });
  }
  const weg = schlagVersatz(decks[0], decks[1]), kurz = Math.min(decks[0].schlag, decks[1].schlag);
  return { ms: weg * kurz * 1000, prozent: weg * 100, intervallS: kurz };
}

class Vergleich {
  constructor() {
    this.flaeche = document.getElementById('vgl-flaeche');
    this.flaecheDa = flaecheMerker(this.flaeche);
    this.versatzText = document.getElementById('vgl-versatz');
    this.karte = document.getElementById('vergleich-karte');
    // Gezaehlt und nicht nach Lage benannt: "vgl-oben" waere ein Name, der
    // bei drei Spuren in der Mitte liegen kann. Die Begruendung steht
    // ausfuehrlich im HTML, an den Feldern selbst.
    this.wahlen = [
      document.getElementById('vgl-spur1'),
      document.getElementById('vgl-spur2'),
      document.getElementById('vgl-spur3'),
    ];

    this.wahlFenster = document.getElementById('vgl-fenster');
    // Die Fensterwahl als Segmentleiste: vier Knöpfe statt eines Auswahlfelds. Das `select` bleibt
    // die Wahrheit (es trägt die Werte und den `change`), sein Feld ist verborgen.
    this.fensterLeiste = this.baueFensterLeiste();
    /** Der zuletzt geschriebene Versatz — die Zeile wird nur bei Änderung neu gebaut. */
    this.versatzSchluessel = null;

    this.spuren = [1, 2, 3].map((nummer) => {
      const leinwand = document.getElementById('vgl-spur-' + nummer);
      if (!(leinwand instanceof HTMLCanvasElement)) return null;
      const spur = new Ausschnitt(leinwand);
      spur.beiGroesse = () => { zustand.schmutzig = true; };
      return spur;
    });
    this.gesetzt = [null, null, null];

    this.fensterS = VERGLEICH_FENSTER;
    this.modus = 'gestapelt';
    /** Wie viele Spuren gezeigt werden: 1, 2 oder 3. */
    this.anzahl = 2;

    this.verdrahte();
    this.decksGeaendert();
  }

  verdrahte() {
    for (const wahl of this.wahlen) {
      wahl?.addEventListener('change', () => {
        // Die Zuordnung hat sich geaendert: Die Daten muessen neu gesetzt
        // werden, sonst zeigt die Spur weiter den alten Track.
        this.gesetzt = [null, null, null];
        zustand.schmutzig = true;
      });
    }
    for (const knopf of document.querySelectorAll('[data-vgl-spuren]')) {
      knopf.addEventListener('click', () => {
        this.setzeAnzahl(Number(knopf.getAttribute('data-vgl-spuren')));
      });
    }
    this.wahlFenster?.addEventListener('change', () => {
      const s = Number(this.wahlFenster.value);
      if (Number.isFinite(s) && s > 0) this.fensterS = s;
      this.stelleFensterLeiste();
      zustand.schmutzig = true;
    });
    for (const knopf of document.querySelectorAll('[data-vgl-modus]')) {
      knopf.addEventListener('click', () => {
        this.setzeModus(knopf.getAttribute('data-vgl-modus'));
      });
    }
  }

  /**
   * Baut die Segmentleiste der Fensterwahl vor dem Feld des `select` und verbirgt das Feld.
   * Die Knöpfe entstehen aus den Optionen (4, 8, 16, 32 s), damit beide nie auseinanderlaufen.
   * @returns {HTMLDivElement|null}
   */
  baueFensterLeiste() {
    const wahl = this.wahlFenster;
    if (!(wahl instanceof HTMLSelectElement)) return null;
    const leiste = document.createElement('div');
    leiste.className = 'vgl-fenster-wahl segmentleiste';
    leiste.setAttribute('role', 'group');
    leiste.setAttribute('aria-label', 'Fenster');
    for (const opt of wahl.options) {
      const knopf = document.createElement('button');
      knopf.type = 'button';
      knopf.dataset.vglFenster = opt.value;
      knopf.textContent = opt.textContent?.trim() || `${opt.value} s`;
      knopf.title = `${opt.value} Sekunden im Bild`;
      knopf.setAttribute('aria-pressed', String(opt.value === wahl.value));
      knopf.addEventListener('click', () => {
        if (wahl.value === opt.value) return;
        wahl.value = opt.value;
        wahl.dispatchEvent(new Event('change', { bubbles: true }));
      });
      leiste.append(knopf);
    }
    const feld = wahl.closest('.vgl-feld');
    (feld ?? wahl).before(leiste);
    if (feld instanceof HTMLElement) {
      feld.hidden = true;
      feld.style.display = 'none';
    }
    return leiste;
  }

  /** `aria-pressed` der Fensterknöpfe folgt dem `select` — nur bei Änderung. */
  stelleFensterLeiste() {
    if (!this.fensterLeiste || !this.wahlFenster) return;
    for (const knopf of this.fensterLeiste.querySelectorAll('button[data-vgl-fenster]')) {
      setzAttr(knopf, 'aria-pressed', String(knopf.dataset.vglFenster === this.wahlFenster.value));
    }
  }

  /** @param {string|null} modus */
  setzeModus(modus) {
    if (modus !== 'gestapelt' && modus !== 'ueberlagert') return;
    this.modus = modus;
    if (this.flaeche) this.flaeche.dataset.modus = modus;
    for (const knopf of document.querySelectorAll('[data-vgl-modus]')) {
      knopf.setAttribute(
        'aria-pressed',
        String(knopf.getAttribute('data-vgl-modus') === modus),
      );
    }
    zustand.schmutzig = true;
  }

  /**
   * Zuerst waehlt man, ob 1, 2 oder 3 Spuren da sind; bei der dritten waehlt man
   * dazu, welcher Track verglichen werden soll.
   *
   * Die Zahl steht als `data-spuren` an der Karte und an der Flaeche. Zwei Attribute
   * fuer dieselbe Zahl sind hier kein Widerspruch, sondern zwei Reichweiten: Die
   * Karte blendet die Auswahlfelder aus, die Flaeche legt das Zeilenraster.
   *
   * @param {number} n
   */
  setzeAnzahl(n) {
    if (!Number.isFinite(n) || n < 1 || n > 3) return;
    this.anzahl = Math.round(n);
    if (this.karte) this.karte.dataset.spuren = String(this.anzahl);
    if (this.flaeche) this.flaeche.dataset.spuren = String(this.anzahl);
    for (const knopf of document.querySelectorAll('[data-vgl-spuren]')) {
      knopf.setAttribute(
        'aria-pressed',
        String(Number(knopf.getAttribute('data-vgl-spuren')) === this.anzahl),
      );
    }
    this.nimmFreiesDeck();
    // Eine Spur, die wieder auftaucht, hat ihre Daten nie verloren. Ohne das
    // Zuruecksetzen bliebe sie beim naechsten Bild leer.
    this.gesetzt = [null, null, null];
    zustand.schmutzig = true;
  }

  /**
   * Gibt einer neu erschienenen Spur ein Deck, das noch keine andere zeigt.
   *
   * Sonst zeigt die dritte Spur dieselbe Wellenform wie die zweite.
   */
  nimmFreiesDeck() {
    const belegt = new Set();
    for (let i = 0; i < this.anzahl; i++) {
      const wahl = this.wahlen[i];
      if (!wahl) continue;
      if (!belegt.has(wahl.value)) {
        belegt.add(wahl.value);
        continue;
      }
      const frei = aktiveDecks.find((k) => !belegt.has(k));
      if (frei) {
        wahl.value = frei;
        belegt.add(frei);
      } else {
        belegt.add(wahl.value);
      }
    }
  }

  /**
   * Fuellt die Auswahlfelder neu.
   *
   * Wird gerufen, wenn sich die Kanalzahl aendert. Die bisherige Wahl bleibt stehen,
   * solange es das Deck noch gibt - sonst faellt sie auf die ersten beiden zurueck.
   */
  decksGeaendert() {
    const felder = this.wahlen;
    for (let i = 0; i < felder.length; i++) {
      const wahl = felder[i];
      if (!wahl) continue;
      const vorher = wahl.value;
      wahl.replaceChildren(
        ...aktiveDecks.map((k) => {
          const o = document.createElement('option');
          o.value = k;
          o.textContent = 'Deck ' + k.toUpperCase();
          return o;
        }),
      );
      if (aktiveDecks.includes(vorher)) {
        wahl.value = vorher;
      } else {
        wahl.value = aktiveDecks[Math.min(i, aktiveDecks.length - 1)] ?? '';
      }
    }
    this.gesetzt = [null, null, null];
    zustand.schmutzig = true;
  }

  /**
   * Die gewaehlten Deck-Kuerzel — nur so viele, wie gezeigt werden.
   *
   * Eine ausgeblendete Spur gibt hier einen leeren String zurueck und nicht ihren
   * letzten Wert.
   */
  gewaehlt() {
    return this.wahlen.map(
      (wahl, i) => (i < this.anzahl ? (wahl?.value || '') : ''),
    );
  }

  /**
   * Der Phasenversatz zwischen den beiden Spuren, in Millisekunden.
   *
   * Gerechnet aus den beiden Beatgrids und den beiden Positionen: Wo steht jede Spur
   * innerhalb ihres Beats? Die Differenz ist der Versatz, und sie wird auf das halbe
   * Beatintervall zusammengefaltet.
   */
  versatzMs() {
    const beide = this.gewaehlt();
    return this.versatzZwischen(beide[0], beide[1]);
  }

  /**
   * Derselbe Versatz, aber zwischen zwei ausdruecklich genannten Decks.
   *
   * Bei drei Spuren sind es zwei Vergleiche (zweite und dritte, jeweils gegen die
   * erste) — dieselbe Rechnung, zweimal gerufen.
   *
   * @param {string} a
   * @param {string} b
   * @returns {number|null}
   */
  versatzZwischen(a, b) {
    return phasenversatz(a, b)?.ms ?? null;
  }

  zeichne() {
    if (!this.flaeche) return;
    // Ist die Tafel zu, wird nicht gezeichnet. Der Ausschnitt ist der teuerste Posten
    // der Schleife (siehe `Deckbedienung.zeichne`), und fuer eine unsichtbare Flaeche
    // zu rechnen waere die Sorte Arbeit, die man spaeter als "hohe GPU-Last ohne
    // Grund" wiederfindet.
    if (!this.flaecheDa()) return;

    const gewaehlt = this.gewaehlt();
    for (let i = 0; i < this.spuren.length; i++) {
      const spur = this.spuren[i];
      if (!spur) continue;
      // Eine ausgeblendete Spur wird nicht gezeichnet. Ihr Canvas hat
      // `display: none` und damit gar kein Rechteck - `zeichne` wuerde auf
      // eine Flaeche von 0x0 rechnen, und das ist verlorene Arbeit in einer
      // Schleife, die sechzigmal je Sekunde laeuft.
      if (i >= this.anzahl) continue;
      const k = gewaehlt[i];
      const bedienung = k ? bedienungen.get(k) : null;
      if (!bedienung) {
        if (this.gesetzt[i] !== null) {
          spur.setzeDaten(null);
          this.gesetzt[i] = null;
        }
        // `zeichne` kehrt ohne Daten gleich wieder zurueck - aber erst, nachdem es den
        // Grund gefuellt und die Ruhelinie gezogen hat (siehe `zeichneRuhe` in
        // wellenform.js).
        spur.zeichne(0, this.fensterS);
        continue;
      }
      const daten = bedienung.wellenformDaten ?? null;
      if (this.gesetzt[i] !== daten) {
        spur.setzeDaten(daten);
        this.gesetzt[i] = daten;
      }
      const raster = deckRaster(zustand.tracks.get(k));
      spur.setzeGrid(
        raster?.anchorS ?? null,
        raster?.intervalS ?? null,
        raster?.beatsPerBar ?? 4,
        raster?.downbeatIndex ?? 0,
      );
      // Gleich viel Gehörtes, nicht gleich viel Datei: Sonst laufen die Schläge zweier angeglichener Decks zum Rand hin auseinander.
      spur.zeichne(bedienung.positionHoerbar(), this.fensterS * (1 + bedienung.pitchProzent / 100));
    }

    if (this.versatzText) {
      // Nur bei Änderung neu bauen: Der Schlüssel ist der ganze Text der Zeile.
      const v = this.versatzZeile(gewaehlt);
      if (v.text !== this.versatzSchluessel) {
        this.versatzSchluessel = v.text;
        if (v.paare.length) {
          // Leerzeichen als eigene Textknoten: ohne Stil fließt die Zeile lesbar, in einem
          // Flex-Kasten fallen sie weg und der Abstand kommt aus dem Stil.
          /** @type {Node[]} */
          const teile = [];
          for (const p of v.paare) {
            if (teile.length) teile.push(document.createTextNode('   '));
            const paar = document.createElement('span');
            paar.className = 'vgl-paar';
            paar.textContent = p.paar;
            teile.push(paar);
            if (p.ms !== null) {
              const ms = document.createElement('span');
              ms.className = 'vgl-ms';
              ms.textContent = p.ms;
              teile.push(document.createTextNode(' '), ms);
            }
          }
          this.versatzText.replaceChildren(...teile);
        } else {
          this.versatzText.textContent = v.text;
        }
        setzDaten(this.versatzText, 'passt', v.passt ? 'ja' : 'nein');
      }
    }
  }

  /**
   * Bei drei Spuren zwei Versaetze, beide gegen die erste. Nicht
   * zweite-gegen-dritte dazu: Drei Zahlen fuer drei Paare waeren eine
   * Rechenaufgabe statt einer Ansage, und die dritte ergibt sich ohnehin
   * aus den ersten beiden. Die erste Spur ist der Bezug — dieselbe Rolle,
   * die beim Beatmatchen das laufende Deck hat.
   *
   * @param {string[]} gewaehlt
   * @returns {{text: string, paare: {paar: string, ms: string|null}[], passt: boolean}}
   */
  versatzZeile(gewaehlt) {
    const a = gewaehlt[0];
    if (this.anzahl === 1) {
      const text = a
        ? 'Eine Spur \u2014 ' + a.toUpperCase() + '. Zum Vergleichen auf 2 oder 3 stellen.'
        : 'Ein Deck w\u00e4hlen.';
      return { text, paare: [], passt: false };
    }
    /** @type {{paar: string, ms: string|null}[]} */
    const paare = [];
    let passt = true;
    for (let i = 1; i < this.anzahl; i++) {
      const b = gewaehlt[i];
      if (!a || !b) {
        paare.push({ paar: 'noch kein Deck gew\u00e4hlt', ms: null });
        passt = false;
        continue;
      }
      if (a === b) {
        paare.push({ paar: b.toUpperCase() + ' steht auf demselben Deck wie ' + a.toUpperCase(), ms: null });
        passt = false;
        continue;
      }
      const ms = this.versatzZwischen(a, b);
      if (ms === null) {
        // Kein Tempo ohne Beleg. Lieber sagen, warum nichts da steht, als eine Zahl
        // erfinden.
        paare.push({ paar: a.toUpperCase() + '/' + b.toUpperCase() + ' ohne erkanntes Beatgrid', ms: null });
        passt = false;
        continue;
      }
      if (Math.abs(ms) > 5) passt = false;
      const zeichen = ms > 0 ? '+' : '\u2212';
      paare.push({
        paar: a.toUpperCase() + ' gegen ' + b.toUpperCase(),
        ms: zeichen + Math.abs(ms).toFixed(1).replace('.', ',') + ' ms',
      });
    }
    const text = paare.map((p) => (p.ms === null ? p.paar : p.paar + ' ' + p.ms)).join('  \u00b7  ');
    return { text, paare, passt };
  }
}

/** @type {Vergleich|null} */
let vergleich = null;

// -- Arrangement: vier Spuren ueber die ganze Kette -------------------
//
// Eine eigene Flaeche, auf der man aus mehreren Spuren einen Track zusammenbaut.

class Arrangement {
  constructor() {
    this.flaeche = document.getElementById('arr-flaeche');
    // Gemessen wird die Karte: Ohne Kette ist die Fläche darin weg.
    this.karte = this.flaeche?.parentElement ?? null;
    this.flaecheDa = flaecheMerker(this.karte);
    this.hinweis = document.getElementById('arr-hinweis');
    /** Ohne Kette der Weg zum Stück, statt leerer Zeilen. */
    this.ablauf = document.getElementById('arr-ablauf');
    this.stand = null;
    /**
     * Abmelder der Ziehgriffe des letzten Baus.
     *
     * `baue()` wirft die Flaeche weg und legt sie neu an. Wuerden die Griffe nicht
     * abgemeldet, haenge nach dem dritten Neubau an jedem Element ein dreifacher
     * Hoerer - und jeder Tastendruck bewegte um drei Schritte.
     */
    this.abmelder = [];
    this.zieht = null;
  }

  /**
   * Setzt ein Kettenglied.
   */
  setzeGlied(index, platz, wdh) {
    zustand.sequenzer?.kette?.splice(index, 1, [platz, wdh]);
    sende(seqChainStep(neueId(), index, platz, wdh), null);
  }

  /**
   * Die Kette aus dem Bericht: Sie gehoert der Engine, ein zweiter Zustand daneben liefe auseinander.
   *
   * @returns {{platz: number, wdh: number}[]}
   */
  kette() {
    return (zustand.sequenzer?.kette ?? []).slice(0, zustand.kettenLaenge).map(([platz, wdh]) => ({ platz, wdh }));
  }

  zeichne() {
    if (!this.flaeche) return;
    // Abgelegt, nicht je Bild als Rechteck gelesen (`flaecheMerker`).
    if (!this.flaecheDa()) return;
    // Waehrend eines Zuges nicht neu bauen.
    if (this.zieht) return;

    const s = zustand.sequenzer;
    const kette = this.kette();
    const belegung = s?.belegung ?? 0;
    const glied = s?.glied ?? null;

    // Neu gebaut wird nur bei echter Aenderung. Die Laufmarke wandert haeufiger als
    // die Kette - sie wird deshalb unten getrennt gesetzt.
    const stand = JSON.stringify([
      kette, belegung, zustand.kettenLaenge,
      s?.stimmen ?? SEQ_VORGABE_STIMMEN, s?.belegungPlaetze ?? [],
      s?.clips ?? 0, s?.clipsHoch ?? 0, s?.belegungPlaetzeHoch ?? [], s?.clipNamen ?? [],
    ]);
    if (stand !== this.stand) {
      this.stand = stand;
      this.baue(kette, belegung);
    }

    // Die Laufmarke: welches Glied klingt gerade?
    for (const spalte of this.flaeche.querySelectorAll('[data-arr-glied]')) {
      const nr = Number(spalte.getAttribute('data-arr-glied'));
      spalte.classList.toggle('arr-jetzt', glied !== null && nr === glied);
    }

    const leer = kette.length === 0;
    if (this.karte.dataset.leer !== String(leer)) this.karte.dataset.leer = String(leer);
    zeigeWennNoetig(this.ablauf, leer);
    zeigeWennNoetig(this.flaeche, !leer);
    if (this.hinweis) {
      const text = leer
        ? 'Hier läuft keine Kette. Ein ganzes Stück baust du im Ablauf.'
        : `${kette.length} Glied(er) · ${kette.reduce((n, g) => n + g.wdh, 0)} Durchläufe`;
      if (this.hinweis.textContent !== text) this.hinweis.textContent = text;
    }
  }

  /**
   * @param {{platz: number, wdh: number}[]} kette
   * @param {number} belegung
   */
  baue(kette, belegung) {
    // Erst abmelden, dann neu bauen. Ohne das haengt nach dem dritten
    // Neubau an jedem Element ein dreifacher Hoerer, und ein Tastendruck
    // bewegt um drei Schritte - dieselbe Falle, gegen die `panels.js`
    // `dataset.ziehbar` haelt.
    for (const ab of this.abmelder) ab();
    this.abmelder = [];
    if (!kette.length) { this.flaeche.replaceChildren(); return; }

    const teile = [];

    // Die Kopfzeile: welches Muster in welchem Glied, und wie oft.
    const kopf = document.createElement('div');
    kopf.className = 'arr-zeile arr-kopf';
    const kopfMarke = document.createElement('span');
    kopfMarke.className = 'arr-marke';
    kopfMarke.textContent = 'Muster';
    kopf.append(kopfMarke);
    for (const [i, g] of kette.entries()) {
      const zelle = document.createElement('div');
      zelle.className = 'arr-kopfzelle';
      zelle.dataset.arrGlied = String(i);
      zelle.dataset.arrPlatz = String(g.platz);
      // Die Breite folgt den Wiederholungen: Ein Glied, das viermal laeuft,
      // ist viermal so breit. Genau das macht aus der Liste eine ZEITachse
      // - und genau deshalb ist die Kante ein Laengenregler.
      zelle.style.flexGrow = String(Math.max(1, g.wdh));

      const nummer = document.createElement('span');
      nummer.className = 'arr-kopfzahl';
      nummer.textContent = `${g.platz + 1}`;
      const mal = document.createElement('small');
      mal.textContent = `×${g.wdh}`;
      nummer.append(mal);
      zelle.append(nummer);

      // Greifbar mit der Tastatur, und mit einer Ansage, die die Gesten nennt.
      zelle.tabIndex = 0;
      zelle.setAttribute('role', 'group');
      zelle.setAttribute('aria-label',
        `Glied ${i + 1} von ${kette.length}: Muster ${g.platz + 1}, ${g.wdh} Takte. `
        + 'Pfeil links und rechts verschiebt das Glied, mit Alt verlängert es. Entf entfernt es.');
      zelle.title = `Glied ${i + 1}: Muster ${g.platz + 1}, ${g.wdh} Takte\n`
        + 'Ziehen verschiebt · rechte Kante ziehen verlängert · Entf entfernt';

      // Die rechte Kante ist ein eigener Griff. Sie liegt IM Glied, nicht
      // zwischen zweien: Eine Kante zwischen zwei Gliedern waere zweideutig
      // - verlaengert sie das linke oder verkuerzt sie das rechte?
      const kante = document.createElement('span');
      kante.className = 'arr-kante';
      kante.setAttribute('aria-hidden', 'true');
      zelle.append(kante);

      kopf.append(zelle);
      this.ruesteGlied(zelle, kante, i, kette);
    }
    teile.push(kopf);

    // Je Stimme eine Spur.
    for (const [nr, stimme] of SEQ_STIMMEN.slice(0, zustand.sequenzer?.stimmen ?? SEQ_VORGABE_STIMMEN).entries()) {
      const zeile = document.createElement('div');
      zeile.className = 'arr-zeile';

      const marke = document.createElement('span');
      marke.className = 'arr-marke';
      // Traegt die Spur einen Clip, steht das hier - das Arrangement ist die Stelle, an
      // der man den Aufbau liest. Als Wort und nicht als Farbe: Farbe ist nie das
      // einzige Mittel (WCAG 1.4.1).
      const hatClip = seqMaskBit(zustand.sequenzer, 'clips', nr);
      marke.textContent = hatClip ? `${stimme.name} ♪` : stimme.name;
      marke.dataset.clip = String(hatClip);
      if (hatClip) {
        const clipName = zustand.sequenzer?.clipNamen?.[nr];
        marke.title = clipName
          ? `Audio-Clip: ${clipName}`
          : 'Diese Spur trägt einen Audio-Clip';
      }
      // Die Spurfarbe ist dieselbe wie im Raster - sonst waere derselbe
      // Kick hier gruen und dort orange.
      marke.style.setProperty('--arr-farbe', stimme.farbe);
      zeile.append(marke);

      for (const [i, g] of kette.entries()) {
        // Ein Wort je Platz, ein Bit je Spur.
        const an = seqMaskBit(zustand.sequenzer, 'belegungPlaetze', nr, g.platz);
        const knopf = document.createElement('button');
        knopf.type = 'button';
        knopf.className = 'arr-block';
        knopf.dataset.arrGlied = String(i);
        knopf.dataset.an = String(an);
        knopf.style.flexGrow = String(Math.max(1, g.wdh));
        knopf.style.setProperty('--arr-farbe', stimme.farbe);
        // Der Knopf traegt seine Aussage in Worten: Ein farbiger Kasten
        // allein sagt einer Vorlesung nichts (WCAG 1.4.1 - Farbe ist nie
        // das einzige Mittel).
        knopf.setAttribute(
          'aria-label',
          `${stimme.name} in Glied ${i + 1}, Muster ${g.platz + 1}: ${an ? 'spielt' : 'still'}`,
        );
        knopf.title = an
          ? `${stimme.name} spielt in Muster ${g.platz + 1} — klicken, um es zu bearbeiten`
          : `${stimme.name} ist in Muster ${g.platz + 1} still — klicken, um es zu bearbeiten`;
        // Ein Klick fuehrt zum Muster, er aendert es nicht.
        //
        // Der dritte Parameter ist nicht wegzulassen: `gewaehltVomMenschen` steht sonst
        // auf `true`, und die Sprungleisten-Regel blendet eine Tafel aus, die schon offen
        // und im Bild ist.
        knopf.addEventListener('click', () => {
          sende(seqSlot(neueId(), g.platz), null);
          zeigeReiter('reiter-sequenzer', false, false);
        });
        zeile.append(knopf);
      }
      teile.push(zeile);
    }

    this.flaeche.replaceChildren(...teile);

    // Gleiche Muster gemeinsam hervorheben, sobald eines den Fokus hat.
    //
    // Zwei Glieder duerfen denselben Platz zeigen (Slots = 8, KETTE_MAX = 16).
    const zellen = [...this.flaeche.querySelectorAll('[data-arr-platz]')];
    const hebe = (platz) => {
      for (const z of zellen) {
        z.classList.toggle('arr-gleich', platz !== null && z.dataset.arrPlatz === platz);
      }
    };
    for (const z of zellen) {
      z.addEventListener('focus', () => hebe(z.dataset.arrPlatz));
      z.addEventListener('blur', () => hebe(null));
      z.addEventListener('pointerenter', () => hebe(z.dataset.arrPlatz));
      z.addEventListener('pointerleave', () => hebe(null));
    }
  }

  /**
   * Haengt die drei Gesten an ein Kettenglied.
   *
   * Alle drei ueber `ziehe()` - dieselbe Tastengrammatik wie beim Panel, nur ist die
   * x-Einheit hier ein Kettenglied statt eines Pixels.
   */
  ruesteGlied(zelle, kante, i, kette) {
    const laenge = kette.length;

    // -- 1 - Die rechte Kante: wie oft laeuft dieses Glied? ------------
    //
    // Ein Schritt ist ein Durchlauf. Wie breit der in Pixeln ist, sagt die
    // Zelle selbst: ihre Breite geteilt durch ihre Wiederholungen.
    this.abmelder.push(ziehe(kante, {
      einheit: () => {
        const b = zelle.getBoundingClientRect().width;
        const w = Math.max(1, this.kette()[i]?.wdh ?? 1);
        return Math.max(6, b / w);
      },
      lies: () => {
        const g = this.kette()[i];
        return g ? { wdh: Math.max(1, g.wdh) } : null;
      },
      // `wiederholungen = 0` gibt es hier nicht. Die Anzeige klemmt schon auf max(1,
      // wdh); eine 0-px-Spalte waere mit der Maus weder zu greifen noch zurueckzuholen.
      bewege: (z, dx) => ({ wdh: Math.max(1, Math.min(64, z.wdh + dx)) }),
      vorschau: (z, laeuft) => {
        // Die Sperre haengt am Zug, nicht am Zeichnen. Wer sie hier setzt
        // und nur in `ablegen` loest, verliert sie bei jedem Esc - und die
        // Flaeche zeichnet dann nie wieder.
        this.zieht = laeuft ? true : null;
        zelle.style.flexGrow = String(z.wdh);
        const zahl = zelle.querySelector('.arr-kopfzahl small');
        if (zahl) zahl.textContent = `×${z.wdh}`;
        // Ueber der Kante steht, was gerade herauskommt - sonst zieht man
        // ins Blaue und liest das Ergebnis erst hinterher.
        if (laeuft) kante.dataset.ansage = `${z.wdh} Takte`;
        else kante.removeAttribute('data-ansage');
      },
      ablegen: (z) => {
        this.zieht = null;
        kante.removeAttribute('data-ansage');
        const g = this.kette()[i];
        if (g) this.setzeGlied(i, g.platz, z.wdh);
        this.stand = null;
        this.zeichne();
      },
      schritt: 1,
      fein: 1,
    }));

    // -- 2 - Das Glied waagerecht: die Reihenfolge --------------------
    //
    // Ein Schritt ist ein Glied.
    this.abmelder.push(ziehe(zelle, {
      nicht: '.arr-kante',
      einheit: () => {
        const reihe = zelle.parentElement?.getBoundingClientRect().width ?? 0;
        return Math.max(24, reihe / Math.max(1, laenge));
      },
      lies: () => (this.kette()[i] ? { index: i, ziel: i } : null),
      bewege: (z, dx, dy, e) => {
        if (e.altKey) {
          const w = Math.max(1, this.kette()[i]?.wdh ?? 1);
          return { ...z, wdh: Math.max(1, Math.min(64, w + dx)) };
        }
        return { ...z, ziel: Math.max(0, Math.min(laenge - 1, z.index + dx)) };
      },
      vorschau: (z, laeuft) => {
        this.zieht = laeuft ? true : null;
        if (!laeuft) {
          for (const z2 of this.flaeche.querySelectorAll('.arr-ziel')) {
            z2.classList.remove('arr-ziel');
          }
        }
        if (z.wdh !== undefined) {
          zelle.style.flexGrow = String(z.wdh);
          const zahl = zelle.querySelector('.arr-kopfzahl small');
          if (zahl) zahl.textContent = `×${z.wdh}`;
          return;
        }
        // Nur markieren, nicht schon umsortieren.
        for (const z2 of this.flaeche.querySelectorAll('[data-arr-glied]')) {
          z2.classList.toggle('arr-ziel',
            Number(z2.dataset.arrGlied) === z.ziel && z.ziel !== z.index);
        }
      },
      ablegen: (z) => {
        this.zieht = null;
        for (const z2 of this.flaeche.querySelectorAll('.arr-ziel')) {
          z2.classList.remove('arr-ziel');
        }
        if (z.wdh !== undefined) {
          const g = this.kette()[i];
          if (g) this.setzeGlied(i, g.platz, z.wdh);
        } else if (z.ziel !== z.index) {
          // Lag dort schon eins, tauschen die beiden. Einschieben haette
          // alles dahinter verschoben - bei einer Kette, die man gerade
          // hoert, ist das ein anderer Aufbau, nicht eine andere
          // Reihenfolge.
          const a = kette[z.index];
          const b = kette[z.ziel];
          if (a && b) {
            this.setzeGlied(z.index, b.platz, b.wdh);
            this.setzeGlied(z.ziel, a.platz, a.wdh);
            notiere(`Glied ${z.index + 1} und ${z.ziel + 1} getauscht`, 'gut');
          }
        }
        this.stand = null;
        this.zeichne();
      },
      schritt: 1,
      fein: 1,
    }));

    // -- 3 - Entf entfernt das Glied ----------------------------------
    //
    // Nicht `wiederholungen = 0`: Das liesse eine unerreichbare 0-px-Spalte
    // stehen. Die Glieder dahinter ruecken auf, und die Kette wird kuerzer.
    const beiEntf = (e) => {
      if (e.key !== 'Delete' && e.key !== 'Del') return;
      e.preventDefault();
      e.stopPropagation();
      if (!entferneGlied(i)) return;
      this.stand = null;
      this.zeichne();
      // Den Fokus nicht fallen lassen: Er landete sonst auf <body>, und von dort schiebt
      // die naechste Pfeiltaste den Crossfader.
      const naechste = this.flaeche.querySelector(
        `[data-arr-glied="${Math.min(i, zustand.kettenLaenge - 1)}"]`);
      if (naechste instanceof HTMLElement) naechste.focus();
    };
    zelle.addEventListener('keydown', beiEntf);
    this.abmelder.push(() => zelle.removeEventListener('keydown', beiEntf));
  }
}

/** @type {Arrangement|null} */
let arrangement = null;

// `notiere`: Das Ergebnis des Startpults gehört in den Verlauf der Technik-Tafel; ein gescheitertes zählt am Reiter
// mit, wie jeder andere Fehler.
const pultDateien = ruestePultDateien(document.getElementById('pult-dateien'), { neueId, sende, notiere });
stereoPruefung = ruesteStereoPruefung(document.getElementById('stereo-pruefung'), { neueId, sende });

signalweg = ruesteSignalweg(document.getElementById('signalweg'), {
  name: (deck) => zustand.tracks.get(deck)?.name ?? '',
  // Zugschritte ohne Belegverfolgung; der Endwert je Regler geht einmal verfolgt nach.
  handAmRegler,
  nachreichen: (befehl) => sende({ ...befehl, id: neueId() }, null),
  fokus: (deck, stufe) => {
    let ziel;
    if (['masterEq', 'summe', 'ausgang'].includes(stufe)) {
      panels.setzeSichtbar('master', true);
      const griff = document.getElementById(stufe === 'masterEq' ? 'master-eq-griff' : 'master-ausgang-griff');
      if (stufe !== 'summe' && griff?.getAttribute('aria-expanded') !== 'true') griff?.click();
      ziel = document.getElementById(stufe === 'masterEq' ? 'master-eq-low' : stufe === 'summe' ? 'master-gain' : 'master-ausgang-modus');
    } else if (stufe === 'fx') {
      panels.setzeSichtbar('master', true);
      ziel = document.getElementById('fx-send');
    } else if (stufe === 'crossfader') {
      panels.setzeSichtbar('mixer', true);
      ziel = el.xfade;
    } else {
      panels.setzeSichtbar('deck-' + deck, true);
      const b = bedienungen.get(deck);
      if (stufe === 'send' && b?.e.eqMehr?.dataset.offen !== 'true') b?.e.eqMehrGriff?.click();
      ziel = b?.e[{quelle:'pitch',eq:'trim',insert:'kfxAnteil',fader:'gain',send:'send'}[stufe]];
    }
    if (!ziel) return false;
    for (let eltern=ziel.parentElement;eltern;eltern=eltern.parentElement) if (eltern instanceof HTMLDetailsElement) eltern.open=true;
    ziel.scrollIntoView({block:'center',inline:'center'});
    ziel.focus({preventScroll:true});
    return true;
  },
});

// -- Einstellungen: ein Ort fuer alles Waehlbare -----------
//
// Alles Waehlbare hat hier einen Ort.

/** Die waehlbaren Deck-Farben. Muss zum CSS passen. */
const DECKFARBEN = ['keine', 'blau', 'teal', 'violett'];

/**
 * Setzt die Deck-Farbe.
 *
 * Sie wirkt ueber ein Attribut am `body`, nicht ueber Inline-Stile: So
 * steht die ganze Zuordnung Name -> Farbwert im CSS, und eine Aenderung
 * der Palette loest keine Codeaenderung aus (derselbe Grund wie bei den
 * Farbmarkierungen in der Bibliothek).
 *
 * @param {string} farbe
 * @param {boolean} merken
 */
function setzeDeckfarbe(farbe, merken = true) {
  // Vorgabe Blau: A neutral, B blau — beide auf einen Blick unterscheidbar. Ein
  // ausdrücklich gemerktes „keine“ bleibt.
  const wahl = DECKFARBEN.includes(farbe) ? farbe : 'blau';
  document.body.dataset.deckfarbe = wahl;
  for (const knopf of document.querySelectorAll('input[name="deckfarbe"]')) {
    knopf.checked = knopf.value === wahl;
  }
  zustand.schmutzig = true;
  if (!merken) return;
  try {
    einstellungsSitzung.setItem('hades-deckfarbe', wahl);
  } catch {
    // Privater Modus. Dann eben nur fuer diese Sitzung.
  }
}

for (const knopf of document.querySelectorAll('input[name="deckfarbe"]')) {
  knopf.addEventListener('change', () => {
    if (knopf.checked) setzeDeckfarbe(knopf.value);
  });
}

try {
  const gemerkt = einstellungsSitzung.getItem('hades-deckfarbe');
  if (gemerkt) setzeDeckfarbe(gemerkt, false);
  else setzeDeckfarbe('blau', false);
} catch {
  setzeDeckfarbe('blau', false);
}

// ── Auto-Start bei Aufnahme
//
// Vorgabe AUS: Wer den Schalter in der Tafel "Einstellungen" nie anfasst, startet
// die Aufnahme selbst.

/** Ob die Aufnahme von selbst beginnt, sobald ein Deck zu spielen anfaengt. */
let aufnahmeAutoAn = false;
/** Beginnen soll sie nur einmal: Ein Panel im eigenen Fenster laedt dieselbe Oberflaeche und kennt die Quelle aus der Karte nicht. */
function aufnahmeAutomatik() { return aufnahmeAutoAn && !document.body.dataset.einzelfenster; }

/**
 * Setzt den Auto-Start-Schalter, im Feld und im Speicher - derselbe Bau wie
 * `setzeDeckfarbe`.
 *
 * @param {boolean} an
 * @param {boolean} merken
 */
function setzeAufnahmeAuto(an, merken = true) {
  aufnahmeAutoAn = an;
  if (el['einst-aufnahme-auto']) el['einst-aufnahme-auto'].checked = an;
  if (!merken) return;
  try {
    einstellungsSitzung.setItem('hades-aufnahme-auto', an ? '1' : '0');
  } catch {
    // Privater Modus. Dann eben nur fuer diese Sitzung.
  }
}

el['einst-aufnahme-auto']?.addEventListener('change', () => {
  setzeAufnahmeAuto(el['einst-aufnahme-auto'].checked);
});

try {
  setzeAufnahmeAuto(einstellungsSitzung.getItem('hades-aufnahme-auto') === '1', false);
} catch {
  setzeAufnahmeAuto(false, false);
}

// ── Beim Zoomen anpassen
//
// Im Pult macht der Seitenzoom Knöpfe, Regler und Schrift grösser oder kleiner,
// und jede Karte behält ihre Bauform (`pult-lupe.js`). Dieser Schalter ist der
// Rückweg.
const zoomSchalter = /** @type {HTMLInputElement|null} */ (document.getElementById('einst-zoom-anpassen'));

/**
 * Stellt „Beim Zoomen anpassen“ und zeigt den Stand im Feld. `merken: false`
 * liest nur neu — nach einem Zurücksetzen, das den Schlüssel schon entfernt
 * oder wiederhergestellt hat.
 *
 * @param {boolean} an
 * @param {boolean} merken
 */
function setzeZoomAnpassen(an, merken = true) {
  if (merken) lupe?.setzeAnpassen(an);
  else lupe?.nachfuehren();
  if (zoomSchalter) zoomSchalter.checked = lupe?.anpassen() ?? false;
}

zoomSchalter?.addEventListener('change', () => {
  setzeZoomAnpassen(zoomSchalter.checked);
  notiere(`Zoom: ${lupe?.anpassen() ? 'die Karten bauen sich um' : 'die Karten behalten ihre Form'}`);
});
setzeZoomAnpassen(false, false);

/**
 * Ob gerade eine automatisch ausgeloeste Aufnahme auf ihre Bestaetigung
 * wartet. Verhindert ein zweites `recStart`, solange die Engine das erste
 * noch nicht im Status bestaetigt hat - danach haelt `!aufnahmeLaeuft`
 * (die eigentliche Schranke) ohnehin schon ab.
 */

// ── Die Vorgabetafel
//
// Sieben Felder, eine Liste, ein Schluessel. Was hier steht, bekommt jedes Deck
// bei der ersten Mischung - nicht sofort und nicht laut: Ein Deck, das schon
// laeuft, behaelt seine Einstellung, bis jemand „Auf Vorgabe" in seinem Kanalzug
// drueckt.

// ── Die Einstellungsseite
//
// Eine Ebene über dem Pult, geöffnet über das Zahnrad in der Kopfleiste. Sie baut
// sich aus dem Katalog (`einstellungen-katalog.js`); was hier steht, sind nur die
// Haken — woher eine Zeile ihr Bedienelement oder ihren Zustand nimmt.
fuelleSymbole(document);

/** Die Regler (samt Beschriftung und Wert) zu den Rollen der Klangvorgaben. */
function reglerVon(rollen) {
  return rollen.map((rolle) => vorgabefeld(rolle)?.closest('.regler') ?? null);
}

/**
 * Der Knopf „Vorgabe“ einer Reglerzeile: Er löscht die gemerkten Werte dieser
 * Rollen und lässt `zeigePultVorgabe` die Felder zurückstellen — derselbe Weg
 * wie „Klangvorgaben zurücksetzen“, nur für diese Zeile. Er schreibt nie
 * „den Wert der Vorgabe“ als gemerkten Wert: Dann zählte „3 von 7 gesetzt“ ihn mit.
 */
function vorgabeVon(rollen) {
  return {
    ist: () => rollen.every((rolle) => {
      const f = vorgabefeld(rolle);
      return !f || f.value === f.dataset.vorgabe;
    }),
    setze: () => {
      const gemerkt = lesePultVorgabe();
      for (const rolle of rollen) delete gemerkt[rolle];
      merkePultVorgabe(gemerkt);
      zeigePultVorgabe(gemerkt);
    },
    merke: () => {
      const gemerkt = lesePultVorgabe();
      return rollen.map((rolle) => [rolle, vorgabefeld(rolle)?.value ?? null, Object.hasOwn(gemerkt, rolle) ? gemerkt[rolle] : null]);
    },
    stelle: (stand) => {
      const gemerkt = lesePultVorgabe();
      for (const [rolle, , wert] of stand) {
        if (wert === null) delete gemerkt[rolle];
        else gemerkt[rolle] = wert;
      }
      merkePultVorgabe(gemerkt);
      zeigePultVorgabe(gemerkt);
    },
  };
}

// Was die Engine über die vier Audiowege meldet: ein Auszug für `geraeteLage`. Die
// Einstellungsseite und die Technik-Tafel lesen denselben, also sagen sie denselben Satz.
function geraeteAuszug(hinweis = '') {
  // Meldet der Bericht einen neuen Stream, gilt der Name aus `einstellungen` einem alten: einmal je
  // Generation nachfragen (ein Lesebefehl; er stellt nichts um). Der Merker steht am Zustand, nicht in
  // einem `let` hier: Die Zeichenfunktionen der Technik rufen diese Funktion.
  const g = zustand.audio?.streamGeneration;
  const p = zustand.geraeteprofil?.streamGeneration;
  if (Number.isSafeInteger(g) && g > 0 && Number.isSafeInteger(p) && p > 0 && g !== p
      && zustand.profilNachgefragtFuer !== g && zustand.verbindung === Zustand.VERBUNDEN) {
    zustand.profilNachgefragtFuer = g;
    sende(getSettings(neueId()), null);
  }
  return {
    verbunden: zustand.verbindung === Zustand.VERBUNDEN,
    alterMs: zustand.gemeldetUm > 0 ? performance.now() - zustand.gemeldetUm : 0,
    herzStill: zustand.herzStill,
    audio: zustand.audio, cue: zustand.cue, booth: zustand.booth, mic: zustand.mic,
    geraet: zustand.geraet, profil: zustand.geraeteprofil,
    cueAktiv: zustand.cueAktiv, cueWeg: zustand.cueWeg, cueFehler: zustand.cueFehler,
    boothAktiv: zustand.boothAktiv, boothWeg: zustand.boothWeg, boothFehler: zustand.boothFehler,
    hinweis,
  };
}
/** Der Auszug des Mikrofons: Grund und Hinweis wie in der Technik (`absageLage`). */
function mikroAuszug() {
  const lage = absageLage(Boolean(zustand.mic?.aktiv), zustand.mic?.fehler, zustand.micAbsage);
  return { ...geraeteAuszug(), micFehler: lage.fehler, micHinweis: lage.hinweis };
}

/** Stellt den Ausgangsklang über die Auswahl selbst — gesperrt (keine Engine) heisst: nichts. */
function stelleAusgangsklang(modus) {
  const wahl = /** @type {HTMLSelectElement|null} */ (document.getElementById('master-ausgang-modus'));
  if (!wahl || wahl.disabled || wahl.value === modus || ![...wahl.options].some((o) => o.value === modus)) return;
  wahl.value = modus;
  wahl.dispatchEvent(new Event('change', { bubbles: true }));
}

const einstellungsSeite = ruesteEinstellungsSeite(document, {
  audio: () => ({ verbunden: zustand.verbindung === Zustand.VERBUNDEN, audio: zustand.audio }),
  schnittOeffnen: (ziel, suche) => oeffneSchnitt(ziel, suche),
  // „Speicherplatz“ fragt die Engine selbst.
  token: () => token(),
  // Suchwörter ohne Treffer: der Knopf unter dem Leersatz führt zum Bedienelement.
  verweis: (ziel) => {
    if (ziel === 'kuerzel') { schalteKuerzelkarte(true); return; }
    if (ziel === 'master') {
      panels.setzeSichtbar('master', true);
      const regler = document.getElementById('master-gain');
      regler?.scrollIntoView({ block: 'center', inline: 'nearest' });
      regler?.focus({ preventScroll: true });
      return;
    }
    if (ziel === 'sequenzer') {
      zeigeReiter('reiter-sequenzer', false, false, false);
      document.getElementById('reiter-sequenzer')?.focus({ preventScroll: true });
      return;
    }
    if (['crossfader', 'tempo', 'bibliothek'].includes(ziel)) einstiegFokus(ziel);
  },
  // Strg + Komma auf einer leeren Fläche: Der Fokus geht beim Schliessen ans Zahnrad.
  // Im Studio liegt das Zahnrad verdeckt: Dort bleibt der Fokus auf der Seite, und alle Tasten gehen ins Studio.
  fokusFallback: () => (studioOffen() ? null : document.getElementById('einst-knopf')),
  // Meldungen, die der Code schon schreibt: Sie ziehen in den Fuss der Seite.
  fuss: [
    { element: () => document.getElementById('vorgabe-stand'), bereich: 'klang' },
  ],
  zeilen: {
    // Die vier Geräte: Wahl, Übernehmen und Warnung zeigen ihre eigenen Funktionen — `index.js`
    // füllt sie, wo immer sie gerade stehen.
    //
    // `aktiv`: was auf dem Weg wirklich läuft, aus dem Statusbericht — nie die Wahl in der Liste.
    ausgabe: { dauer: true, element: () => el['geraeteliste']?.closest('.geraetewahl') ?? null, pegel: () => zustand.master, aktiv: () => { zeichneGeraeteRueckweg('geraeteliste'); return geraeteZeile('ausgabe', geraeteAuszug()); } },
    cue: { dauer: true, element: () => el['cue-geraeteliste']?.closest('.geraetewahl') ?? null, pegel: () => zustand.cue?.pegel ?? null, aktiv: () => { zeichneGeraeteRueckweg('cue-geraeteliste'); return geraeteZeile('cue', geraeteAuszug()); } },
    // Für den Booth meldet der Bericht keinen Pegel — also zeigt die Kachel keinen.
    booth: { dauer: true, element: () => el['booth-geraeteliste']?.closest('.geraetewahl') ?? null, aktiv: () => { zeichneGeraeteRueckweg('booth-geraeteliste'); return geraeteZeile('booth', geraeteAuszug()); } },
    mikrofon: {
      dauer: true,
      element: () => el['mic-geraeteliste']?.closest('.geraetewahl') ?? null,
      pegel: () => (zustand.mic?.aktiv ? zustand.mic.pegel : null) ?? null,
      aktiv: () => { zeichneGeraeteRueckweg('mic-geraeteliste'); return geraeteZeile('mikrofon', mikroAuszug()); },
    },
    // Aufnahme: dieselben Radios, derselbe Grund-Satz und dasselbe Namensfeld
    // wie in der Technik.
    'aufnahme-quelle': {
      element: () => el['rec-quelle-master-feld']?.parentElement ?? null,
      zusatz: () => el['rec-quelle-grund'],
      vorgabe: {
        ist: () => zustand.recQuelle === Aufnahmequelle.MASTER,
        setze: () => { el['rec-quelle-master']?.click(); },
        // Der Rückweg drückt denselben Knopf wie die Hand — gesperrt bleibt gesperrt.
        merke: () => zustand.recQuelle,
        stelle: (quelle) => {
          const knopf = { [Aufnahmequelle.MASTER]: 'rec-quelle-master', [Aufnahmequelle.MIKROFON]: 'rec-quelle-mikrofon', [Aufnahmequelle.BEIDES]: 'rec-quelle-beides' }[quelle];
          if (knopf && !el[knopf]?.disabled) el[knopf]?.click();
        },
      },
    },
    // Der Dateiname der nächsten Aufnahme: Vorgabe ist leer (die Engine benennt nach der Uhrzeit).
    'aufnahme-name': {
      element: () => el['rec-name']?.closest('.regler') ?? null,
      vorgabe: {
        ist: () => !(el['rec-name']?.value ?? ''),
        setze: () => { if (el['rec-name']) { el['rec-name'].value = ''; el['rec-name'].dispatchEvent(new Event('input', { bubbles: true })); } },
        merke: () => el['rec-name']?.value ?? '',
        stelle: (name) => { if (el['rec-name']) { el['rec-name'].value = String(name ?? ''); el['rec-name'].dispatchEvent(new Event('input', { bubbles: true })); } },
      },
    },
    'aufnahme-auto': {
      dauer: true,
      klasse: 'einst-schalter',
      elemente: () => [el['einst-aufnahme-auto']?.closest('label') ?? null],
      vorgabe: { ist: () => !aufnahmeAutoAn, setze: () => setzeAufnahmeAuto(false), merke: () => aufnahmeAutoAn, stelle: (an) => setzeAufnahmeAuto(Boolean(an)) },
    },
    // Die Sprache steht vor dem ersten Wort fest (`js/sprache.js`): Eine andere gilt mit dem Neuladen. Die Engine spielt dabei weiter.
    sprache: {
      optionen: [{ wert: 'auto', name: 'Wie der Rechner', symbol: 'rechner' }, { wert: 'de', name: 'Deutsch' }, { wert: 'en', name: 'English' }],
      lies: () => globalThis.hadesSprache?.wahl ?? 'auto',
      setze: (wert) => {
        const sprache = globalThis.hadesSprache;
        if (!sprache || wert === (sprache.wahl ?? 'auto')) return;
        if (sprache.waehle(wert === 'auto' ? null : wert)) location.reload();
      },
      vorgabe: 'auto',
    },
    // Erscheinungsbild und Zonen bleiben in der Kopfleiste: dieselbe Funktion,
    // derselbe Zustand — die Seite liest ihn bei jedem Bild neu.
    thema: {
      optionen: [
        { wert: 'hell', name: 'Hell', symbol: 'sonne' },
        { wert: 'dunkel', name: 'Dunkel', symbol: 'mond' },
      ],
      lies: () => (document.documentElement.dataset.thema === 'hell' ? 'hell' : 'dunkel'),
      setze: (wert) => {
        const hell = wert === 'hell';
        if (hell === (document.documentElement.dataset.thema === 'hell')) return;
        setzeThema(hell);
        notiere(`Erscheinungsbild: ${hell ? 'hell' : 'dunkel'}`);
      },
      vorgabe: 'dunkel',
    },
    zonen: {
      optionen: [
        { id: 'wellen', name: 'Wellen', symbol: 'welle' },
        { id: 'pads', name: 'Pads', symbol: 'pads' },
        { id: 'kanalzug', name: 'Kanalzug', symbol: 'fader' },
      ],
      lies: (zone) => Boolean(zonenAn[zone]),
      setze: (zone, an) => {
        if (Boolean(zonenAn[zone]) === an) return;
        setzeZone(zone, an);
        notiere(`Ansicht: ${zone} ${zonenAn[zone] ? 'eingeblendet' : 'ausgeblendet'}`);
      },
      vorgabe: true,
    },
    layout: {
      optionen: [
        { wert: panels.LAYOUTMODUS.RASTER, name: 'Raster', symbol: 'raster' },
        { wert: panels.LAYOUTMODUS.FREI, name: 'Frei', symbol: 'frei' },
      ],
      lies: () => panels.zustand().modus,
      setze: (modus) => panels.setzeModus(modus),
      vorgabe: panels.LAYOUTMODUS.RASTER,
    },
    // Die Wellenansicht gibt es je Deck (Originalfelder auf dieser Seite); die Sammelwahl stellt alle auf einmal. Dieselbe Funktion
    // (`setzeAnsicht`), derselbe Zustand (`data-ansicht` des Decks).
    deckansicht: {
      optionen: [
        { wert: 'beides', name: 'Beides', symbol: 'ansicht' },
        { wert: 'uebersicht', name: 'Übersicht', symbol: 'welle' },
        { wert: 'nah', name: 'Nahansicht', symbol: 'lupe' },
      ],
      lies: () => {
        const modi = new Set([...bedienungen.values()].map((b) => b.wurzel.dataset.ansicht));
        return modi.size === 1 ? [...modi][0] : '';
      },
      setze: (modus) => { for (const b of bedienungen.values()) b.setzeAnsicht(modus); },
      vorgabe: 'beides',
      // Der Rückweg merkt die Ansicht je Deck: Liegen sie auseinander, ist `lies` leer.
      merke: () => [...bedienungen].map(([deck, b]) => [deck, b.wurzel.dataset.ansicht ?? '']),
      stelle: (stand) => { for (const [deck, modus] of stand) if (modus) bedienungen.get(deck)?.setzeAnsicht(modus); },
    },
    // Die benannten Anordnungen aus dem Panel-Menü: Auswahl, Namensfeld, Speichern, Löschen und die Meldung ziehen
    // für die Zeit der offenen Seite hierher (geliehen, nicht kopiert).
    'layout-datei': {
      // `panel-layout-rueckweg`: „vorige Anordnung zurück“ nach dem Laden, „… zurückholen“ nach dem Löschen.
      element: () => ['panel-layout-wahl', 'panel-layout-name', 'panel-layout-speichern', 'panel-layout-loeschen', 'panel-layout-rueckweg', 'panel-layout-meldung']
        .map((id) => document.getElementById(id)),
      klasse: 'einst-layouts',
      verborgen: () => !document.getElementById('panel-layout-wahl'),
    },
    // Die Nadel der Bibliothek (`bib-dock.js`): die Zeile drückt dieselbe Nadel und liest ihr `aria-pressed`.
    'bib-dock': {
      optionen: [{ id: 'an', name: 'Angeheftet', symbol: 'nadel' }],
      lies: () => document.getElementById('bib-nadel')?.getAttribute('aria-pressed') === 'true',
      setze: (id, an) => {
        const nadel = document.getElementById('bib-nadel');
        if (nadel && (nadel.getAttribute('aria-pressed') === 'true') !== an) nadel.click();
      },
      verborgen: () => !document.getElementById('bib-nadel'),
    },
    // Beim Zoomen anpassen: derselbe Schalterbau wie der Auto-Start.
    zoom: {
      dauer: true,
      klasse: 'einst-schalter',
      elemente: () => [zoomSchalter?.closest('label') ?? null],
      vorgabe: { ist: () => !(lupe?.anpassen() ?? false), setze: () => setzeZoomAnpassen(false), merke: () => lupe?.anpassen() ?? false, stelle: (an) => setzeZoomAnpassen(Boolean(an)) },
    },
    // Die Farbe von Deck B: Radios, als Farbfelder gezeichnet.
    deckfarbe: {
      dauer: true,
      elemente: () => [document.querySelector('input[name="deckfarbe"]')?.closest('.einst-wahlen') ?? null],
      vorgabe: { ist: () => document.body.dataset.deckfarbe === 'blau', setze: () => setzeDeckfarbe('blau'), merke: () => document.body.dataset.deckfarbe ?? 'blau', stelle: (farbe) => setzeDeckfarbe(String(farbe)) },
    },
    wellenpalette: {
      // Der Untertitel nennt die drei Bänder.
      optionen: [{ wert: 'original', name: 'Blau-Orange', symbol: 'welle' }, { wert: 'spektrum', name: 'RGB', symbol: 'welle' }],
      lies: aktuelleWellenPalette,
      setze: (wert) => { einstellungsSitzung.setItem(WELLEN_PALETTE_SCHLUESSEL, wert); setzeWellenPalette(wert); },
      vorgabe: 'original',
    },
    'fader-start': {
      optionen: [{ wert: '0', name: 'Aus', symbol: 'pause' }, { wert: '1', name: 'An', symbol: 'spiel' }],
      lies: () => einstellungsSitzung.getItem('hades-fader-start') === '1' ? '1' : '0',
      setze: (wert) => einstellungsSitzung.setItem('hades-fader-start', wert),
      vorgabe: '0',
    },
    // Mitlaufen im Sequenzer-Studio: Die Zeile liest und stellt den Schalter der Reiterzeile selbst
    // (`seq-arbeitsplatz.js`); sein `change` merkt die Wahl. Kein zweiter Zustand neben ihm.
    'seq-mitlaufen': {
      optionen: [{ wert: 'aus', name: 'Aus', symbol: 'pause' }, { wert: 'an', name: 'An', symbol: 'spiel' }],
      lies: () => (document.getElementById('seq-mitlaufen')?.checked === false ? 'aus' : 'an'),
      setze: (wert) => {
        const feld = document.getElementById('seq-mitlaufen');
        if (!feld || feld.checked === (wert === 'an')) return;
        feld.checked = wert === 'an';
        feld.dispatchEvent(new Event('change'));
      },
      vorgabe: 'an',
      verborgen: () => !document.getElementById('seq-mitlaufen'),
    },
    // Die Klangvorgaben: dieselben Regler, dieselben Hörer, derselbe Speicher.
    eq: { dauer: true, elemente: () => reglerVon(['trenn-tief', 'trenn-hoch']), vorgabe: vorgabeVon(['trenn-tief', 'trenn-hoch']) },
    'eq-anschlag': { dauer: true, elemente: () => reglerVon(['boost', 'cut']), vorgabe: vorgabeVon(['boost', 'cut']) },
    filter: { dauer: true, elemente: () => reglerVon(['filter-typ', 'guete']), vorgabe: vorgabeVon(['filter-typ', 'guete']) },
    fader: { dauer: true, elemente: () => reglerVon(['fader-kurve']), vorgabe: vorgabeVon(['fader-kurve']) },
    // Der Ausgangsklang des Masters: dieselbe Auswahl mit ihrer Beschriftung, solange die Seite offen
    // ist. Vorgabe „Transparent“ mit Rückweg: Beide setzen den Wert der Auswahl und lösen ihr
    // `change` aus — derselbe Weg zur Engine wie die Hand (`master.js`).
    ausgangsklang: {
      element: () => [document.querySelector('label[for="master-ausgang-modus"]'), document.getElementById('master-ausgang-modus')],
      vorgabe: {
        ist: () => (document.getElementById('master-ausgang-modus')?.value ?? 'transparent') === 'transparent',
        setze: () => stelleAusgangsklang('transparent'),
        merke: () => document.getElementById('master-ausgang-modus')?.value ?? 'transparent',
        stelle: (modus) => stelleAusgangsklang(String(modus)),
      },
    },
    // Nur da, wenn die Engine mehr als einen Kanal kann — wie im Panel-Menü.
    kanaele: {
      moeglich: () => (zustand.maxKanaele ?? 1) > 1,
      optionen: () => Array.from({ length: zustand.maxKanaele ?? 1 }, (_, i) => ({ wert: String(i + 1), name: String(i + 1) })),
      lies: () => aktiveDecks.length,
      setze: (wert) => kanalWunschSenden(Number(wert)),
    },
    // Bereich zurücksetzen: dieselbe Auswahl, dieselben zwei Knöpfe, derselbe
    // Rückweg. Der Satz zum Umfang steht dabei, weil die Folge einer
    // Rücksetzung sonst unsichtbar wäre.
    ruecksetzen: {
      dauer: true,
      elemente: () => [document.querySelector('label[for="einst-bereich"]'), document.getElementById('einst-bereich'), el['einst-zuruecksetzen'], document.getElementById('einst-wiederherstellen')],
      zusatz: () => [document.getElementById('einst-reset-umfang'), el['einst-stand']],
    },
  },
});
// Jedes einzelne Feld bleibt dasselbe select mit demselben change-Hoerer und
// derselben Deckbindung.
wellenAnsichtZeile = document.createElement('div');
wellenAnsichtZeile.className = 'deck-ansichten';
einstellungsSeite.bedienung('deckansicht')?.append(wellenAnsichtZeile);
aktualisiereWellenansichten();
document.getElementById('einst-knopf')?.addEventListener('click', () => einstellungsSeite.oeffnen());
// „Gerät wählen“ im Mixer, solange es keinen Kopfhörerweg gibt: springt zur Zeile „Kopfhörer“ der
// Einstellungsseite (derselbe Weg wie `?einstZiel=cue` aus der Suche der Schnittseite).
document.getElementById('cue-geraet-waehlen')?.addEventListener('click', () => einstellungsSeite.oeffnen({ ziel: 'cue' }));
// Die Zahnräder der Signalwege in der Technik-Tafel: derselbe Sprung, je Weg an seine Kachel.
for (const knopf of document.querySelectorAll('.technik-weg-wahl[data-einst-ziel]')) {
  knopf.addEventListener('click', () => einstellungsSeite.oeffnen({ ziel: knopf.dataset.einstZiel }));
}

// Die Bilder der Klangvorgaben: Sie lesen die Originalfelder und hängen sich
// an die Zeilen der Seite — Bandgrenzen unter die Trennfrequenzen, die
// Faderkurve unter die Auswahl, die Vorschau A/B neben die Farbfelder, das
// Schema der Anordnung unter Raster/Frei.
const einstellungsHilfen = ruesteEinstellungsHilfen(document, {
  liesLayout: () => panels.zustand(), liesBlatt: () => panels.blattStand(),
  anker: {
    eq: einstellungsSeite.zeile('eq'),
    fader: einstellungsSeite.zeile('fader'),
    farbe: einstellungsSeite.bedienung('deckfarbe'),
    layout: einstellungsSeite.zeile('layout'),
  },
});

/** Das Feld in der Tafel zu einem Parameter. */
function vorgabefeld(rolle) {
  return /** @type {HTMLInputElement|HTMLSelectElement|null} */ (
    document.querySelector(`[data-vorgabe-fuer="${rolle}"]`)
  );
}

/**
 * Setzt alle Felder aus `PULT_VORGABEN` auf den gemerkten Stand und schreibt
 * die Ablesungen daneben.
 *
 * Die Ablesung wird aus dem Feld geholt, nicht aus einer zweiten Variablen:
 * Das Feld ist auch hier die Quelle der Wahrheit.
 *
 * @param {Record<string, string>} gemerkt
 */
function zeigePultVorgabe(gemerkt) {
  for (const eintrag of PULT_VORGABEN) {
    const feld = vorgabefeld(eintrag.rolle);
    if (!feld) continue;
    const wert = gemerkt[eintrag.rolle] ?? feld.dataset.vorgabe;
    if (wert !== undefined) feld.value = String(wert);
    if (!eintrag.text) continue;
    const anzeige = feld.closest('.regler')?.querySelector('output');
    if (!anzeige) continue;
    const t = eintrag.text(feld.value);
    if (anzeige.textContent !== t) anzeige.textContent = t;
  }
  einstellungsHilfen?.aktualisieren();
  const stand = document.getElementById('vorgabe-stand');
  if (!stand) return;
  const gesetzt = PULT_VORGABEN.filter((x) => gemerkt[x.rolle] !== undefined).length;
  const nurSitzung = einstellungsSitzung.nurSitzung(VORGABE_SCHLUESSEL);
  stand.textContent =
    gesetzt === 0
      ? 'Nichts gesetzt.'
      : `${nurSitzung ? 'Nur in dieser Sitzung. ' : 'Gespeichert. '}${gesetzt} von ${PULT_VORGABEN.length} gesetzt. Sie greifen beim nächsten Laden und bei jedem neuen Deck.`;
}

for (const eintrag of PULT_VORGABEN) {
  const feld = vorgabefeld(eintrag.rolle);
  if (!feld) continue;
  feld.addEventListener(eintrag.ereignis, () => {
    const gemerkt = lesePultVorgabe();
    gemerkt[eintrag.rolle] = feld.value;
    merkePultVorgabe(gemerkt);
    zeigePultVorgabe(gemerkt);
  });
}
zeigePultVorgabe(lesePultVorgabe());

// Bereichsreset und eigener Rückweg: unabhängig von Projekt- und Layout-Undo.
function resetBedienungAktualisieren() {
  const bereich = document.getElementById('einst-bereich')?.value ?? 'ansicht';
  const b = RESET_BEREICHE[bereich];
  const umfang = document.getElementById('einst-reset-umfang');
  if (umfang) umfang.textContent = b?.umfang ?? '';
  if (el['einst-zuruecksetzen']) el['einst-zuruecksetzen'].textContent = `${b?.titel ?? 'Bereich'} zurücksetzen`;
  const zurueck = document.getElementById('einst-wiederherstellen');
  if (!zurueck) return;
  try {
    const s = resetSchnappschuss(localStorage);
    zurueck.disabled = !s;
    zurueck.textContent = s ? `Zurücksetzen rückgängig: ${RESET_BEREICHE[s.bereich].titel}` : 'Zurücksetzen rückgängig';
  } catch {
    zurueck.disabled = true;
  }
}

function zeigeEinstellungsfehler(text) {
  if (el['einst-stand']) {
    el['einst-stand'].textContent = text;
    el['einst-stand'].dataset.fehler = 'true';
  }
  notiere(text, 'schlecht');
}

function einstellungsBereichAnwenden(bereich) {
  if (bereich === 'aufnahme') {
    setzeAufnahmeAuto(einstellungsSitzung.getItem('hades-aufnahme-auto') === '1', false);
  } else if (bereich === 'klang') {
    zeigePultVorgabe(lesePultVorgabe());
  } else if (bereich === 'ansicht') {
    // Zuerst die Lupe: `hades-zoom-anpassen` gehört zum Bereich, und was unten die Anordnung
    // neu liest, soll schon mit der Breite rechnen, die danach gilt.
    setzeZoomAnpassen(false, false);
    setzeDeckfarbe(einstellungsSitzung.getItem('hades-deckfarbe') ?? 'blau', false);
    setzeThema(einstellungsSitzung.getItem('hades-thema') === 'hell', false);
    setzeWellenPalette(einstellungsSitzung.getItem(WELLEN_PALETTE_SCHLUESSEL));
    const offen = einstellungsSitzung.getItem('hades-zonen');
    for (const zone of Object.keys(zonenAn)) setzeZone(zone, offen === null || offen.split(' ').includes(zone), false);
    Object.assign(pultBreiten, PULT_VORGABE);
    const [a, m, b] = (einstellungsSitzung.getItem('hades-pult') ?? '').split(' ').map(Number);
    if ([a, m, b].every(Number.isFinite) && Math.abs(a + m + b - 100) < 0.5
        && a >= PULT_MIN_DECK && b >= PULT_MIN_DECK && m >= PULT_MIN_MIXER) Object.assign(pultBreiten, { a, m, b });
    setzePult(false);
    setzePadReiter(einstellungsSitzung.getItem('hades-pad-reiter') ?? 'loops', false);
    const ansichten = leseDeckansichten();
    for (const [kennung, bedienung] of bedienungen) {
      bedienung.setzeAnsicht(ansichten[kennung] ?? 'beides', false);
      bedienung.vergleichMit = leseVergleich(kennung);
      if (bedienung.e.vergleich) bedienung.e.vergleich.value = bedienung.vergleichMit;
      bedienung.ausschnitt?.setzeFremd(null);
      bedienung.zeigeVersatz();
    }
    meldeVergleichssicht();
    panels.einstellungsAnsichtLesen();
    // Der Rückweg bleibt am Arbeitsort: Das ist die Einstellungsseite selbst, die dabei
    // offen bleibt.
    zustand.schmutzig = true;
  }
}

function einstellungsReset(wiederherstellen = false) {
  let ergebnis;
  try {
    ergebnis = wiederherstellen ? einstellungenWiederherstellen(localStorage, einstellungsSitzung)
      : einstellungenZuruecksetzen(localStorage, document.getElementById('einst-bereich')?.value ?? 'ansicht', einstellungsSitzung);
  } catch (e) { ergebnis = { ok: false, grund: `Speicher ist nicht verfügbar: ${e.message}` }; }
  if (!ergebnis.ok) {
    zeigeEinstellungsfehler(ergebnis.grund);
    resetBedienungAktualisieren();
    return;
  }
  try { einstellungsBereichAnwenden(ergebnis.bereich); } catch (e) {
    zeigeEinstellungsfehler(`Gespeichert, aber die Ansicht konnte nicht vollständig folgen: ${e.message}`);
    resetBedienungAktualisieren();
    return;
  }
  const text = `${RESET_BEREICHE[ergebnis.bereich].titel} ${wiederherstellen ? 'wiederhergestellt' : 'zurückgesetzt'}.`;
  if (el['einst-stand']) {
    el['einst-stand'].textContent = text;
    delete el['einst-stand'].dataset.fehler;
  }
  notiere(text, 'gut');
  resetBedienungAktualisieren();
}

el['einst-zuruecksetzen']?.addEventListener('click', () => einstellungsReset());
document.getElementById('einst-wiederherstellen')?.addEventListener('click', () => einstellungsReset(true));
document.getElementById('einst-bereich')?.addEventListener('change', resetBedienungAktualisieren);
resetBedienungAktualisieren();

// -- Sequenzer an ein Deck angleichen ----------------------
//
// Einmalig und kein Dauerzustand: Sequenzer und Deck haengen an derselben
// Geraete-Uhr, also bleibt es stehen, sobald es einmal stimmt.

/** Fuellt das Auswahlfeld mit den Decks, die es gibt. */
function fuelleAngleichDecks() {
  const wahl = el['seq-angleich-deck'];
  if (!wahl) return;
  const vorher = wahl.value;
  wahl.replaceChildren(
    ...aktiveDecks.map((k) => {
      const o = document.createElement('option');
      o.value = k;
      o.textContent = k.toUpperCase();
      return o;
    }),
  );
  wahl.value = aktiveDecks.includes(vorher) ? vorher : (aktiveDecks[0] ?? '');
}

el['seq-angleichen']?.addEventListener('click', () => {
  const k = el['seq-angleich-deck']?.value;
  if (!k) return;
  // Die Absage bei fehlendem Beatgrid kommt aus der Engine - hier wird
  // nicht vorweggeraten, ob eines da ist.
  sendeUndBestaetige(
    seqAngleichen(neueId(), k),
    `Sequenzer an Deck ${k.toUpperCase()} angeglichen`,
  );
});

// Die Vorgabe-Kanaele sofort aufbauen.
//
// Die Stelle ist nicht beliebig: Alles Weitere in dieser Datei haengt sich an die
// Decks - Pad-Reiter, Tastenkuerzel, Zonenschalter.
stelleKanaeleEin(VORGABE_KANAELE);

// ── Sequenzer ────────────────────────────────────────────────────────

/**
 * Die Guete des Stimmen-Filters.
 *
 * Eine Konstante und kein Regler: Der Kanalzug einer Stimme hat drei Baender
 * und einen Filter, und ein fuenfter Griff je Zeile waere einer zu viel.
 * `Q_NEUTRAL` aus `dsp/sweep.rs` — dieselbe Zahl, mit der der Sweep startet.
 */
const SEQ_ZUG_GUETE = 0.7071068;

/** @type {{baender: {regler: HTMLInputElement, kill: HTMLButtonElement}[], filter: HTMLInputElement, typ: HTMLSelectElement}[]} */
const seqZuege = [];

/**
 * Ob die Sequenzerfläche eine Fläche hat — abgelegt von einem Beobachter
 * (`flaecheMerker`), gesetzt ganz unten, wo die Tafel bekannt ist. Die
 * Zeichenschleife überspringt Stimmen und Klangfächer, solange die Fläche
 * verborgen ist; wird sie sichtbar, meldet der Beobachter es, und das nächste
 * volle Bild holt alles nach.
 * @type {(() => boolean) | null}
 */
let seqTafelMerker = null;
let seqStimmenStand = [];

/** @type {HTMLSelectElement[]} Ein Choke-Auswahlfeld je Stimme. */
const chokeFelder = [];
/** Die Spielweise je Spur: poly, mono, legato, glide. */
const spielweiseFelder = [];
const klangFelder = [];
const klangWahlen = [];
const neueStimmeFokus = new NewVoiceFocus();
const klangReglerFelder = [];

/**
 * Die Ruhebeschriftung des Sample-Knopfes je Zeile.
 *
 * Mit Auslassungspunkten, weil der Knopf etwas öffnet statt sofort zu handeln.
 */
const SAMPLE_RUHE = 'Sample …';

/** @type {HTMLButtonElement[]} Der Sample-Knopf je Zeile. */
const sampleKnoepfe = [];

/** @type {HTMLElement[]} Der Vermerk „stumm" je Zeile — `null` bei gebauten Stimmen. */
const stummVermerke = [];

/** @type {HTMLElement[]} Die dritte Zeile der Namensspalte, in die der Pegel einzieht. */
const seqNamenFuss = [];

/**
 * Kopf und Kanalzug einer Spur (`name`: Klang, Sample, Pegel, Choke; `feld`), gebaut, wenn das Studio sie zum ersten Mal braucht;
 * `null`, wo es die Spur nicht gibt. Die Listen hier oben haben darum Lücken. `fuelle` stellt die fertige Karte auf das, was
 * Klangtafel, Mischung und Bericht zuletzt nannten; danach folgt sie den Berichten wie jede.
 */
function seqSpurTeil(nr) {
  if (!SEQ_STIMMEN[nr]) return null;
  const teil = baueSpurTeil(nr);
  baueSpurPegel(nr);
  return { ...teil, fuelle() {
    klangWahlen[nr].applyPalette(getEnginePalette());
    stelleSchieber(seqStimmenRegler[nr].schieber, String(seqPegelMuster?.(nr) ?? zustand.seqStimmeGainDb[nr] ?? 0));
    if (seqZugZuletzt) stelleSpurZug(nr, seqZugZuletzt);
    zeichneSpur(nr, zustand.sequenzer, seqStimmenStand[1] === true);
  } };
}
function baueSpurTeil(nr) {
  const stimme = SEQ_STIMMEN[nr];
  // ── Der Kopf der Spur: zwei Reihen
  //
  //   1 Kick  [ Sample … ]         Nummer, Klang, und die Datei statt des Klangs
  //   [stumm] [== Pegel ==] [C1]   Vermerk, Pegel, Choke-Gruppe
  //
  // Die Nummer steht vorn, weil sie auf der Leitung die Adresse der Spur ist;
  // der Name daneben ist, was man hört.
  const name = document.createElement('span');
  name.className = 'seq-name';
  name.setAttribute('role', 'group');
  // Ein fester Name fuer die Spur. Die Adresse der Spur aendert sich nie.
  name.setAttribute('aria-label', `Spur ${nr + 1}`);

  const namensKopf = document.createElement('span');
  namensKopf.className = 'seq-name-kopf';

  const nummer = document.createElement('span');
  nummer.className = 'seq-name-nr';
  nummer.textContent = String(nr + 1);
  // Die Sprachausgabe sagt den Namen der Zeile schon an; eine zweite
  // Ansage derselben Zahl ist Lärm, für das Auge aber die Orientierung.
  nummer.setAttribute('aria-hidden', 'true');
  namensKopf.append(nummer);

  // ── Der Klang der Spur
  //
  // Jede Spur waehlt ihr Instrument selbst.
  //
  // Der Waehler ersetzt den Namen, er steht nicht daneben.
  const klangwahl = new SoundPicker({
    voice: stimme.wert,
    number: nr,
    defaultKind: klangVorgabe(nr),
    send: (command) => sende(command, null),
    nextId: neueId,
    chooseSample: () => oeffneSampleWahl(nr),
  });
  const klangfeld = klangwahl.element;
  klangWahlen[nr] = klangwahl;
  klangFelder[nr] = klangfeld;
  namensKopf.append(klangfeld);

  // Die Choke-Gruppe je Stimme. Sie steht neben dem Zeilennamen und nicht in der
  // Kopfleiste: Sie gilt fuer diese eine Spur, und ein Formular mit vier Feldern
  // anderswo waere ein zweiter Ort fuer dieselbe Zeile.
  const gruppenfeld = document.createElement('select');
  gruppenfeld.className = 'seq-choke';
  gruppenfeld.disabled = true;
  gruppenfeld.dataset.stimme = stimme.wert;
  // Kein `title`: Das Studio zeigt die Gruppen als Knoepfe, und dort steht einmal,
  // was sie tun.
  gruppenfeld.setAttribute('aria-label', `Choke-Gruppe der Stimme ${stimme.name}`);
  for (let g = 0; g <= CHOKE_GRUPPEN; g++) {
    const wahl = document.createElement('option');
    wahl.value = String(g);
    // Ein Strich und keine Null: „0" laese sich wie eine Gruppe mit der
    // Nummer null, und genau die gibt es nicht.
    wahl.textContent = g === 0 ? '–' : `C${g}`;
    gruppenfeld.append(wahl);
  }
  gruppenfeld.addEventListener('change', () => {
    sende(
      seqChoke(neueId(), stimme.wert, Number(gruppenfeld.value)),
      Number(gruppenfeld.value) === 0
        ? `${stimme.name}: keine Choke-Gruppe`
        : `${stimme.name}: Choke-Gruppe ${gruppenfeld.value}`,
    );
  });
  chokeFelder[nr] = gruppenfeld;

  // ── Der Sample-Knopf, in der Zeile, für die er gilt
  //
  // Der Knopf trägt seine Beschriftung aus dem Statusbericht (Maske und
  // `clipNamen`), nicht aus der eigenen Hoffnung.
  const sampleKnopf = document.createElement('button');
  sampleKnopf.type = 'button';
  sampleKnopf.className = 'seq-sample';
  sampleKnopf.dataset.rolle = 'seq-sample';
  sampleKnopf.dataset.stimme = stimme.wert;
  sampleKnopf.disabled = true;
  sampleKnopf.textContent = SAMPLE_RUHE;
  sampleKnopf.setAttribute('aria-label', `Sample der Stimme ${stimme.name} wählen`);
  sampleKnopf.addEventListener('click', () => oeffneSampleWahl(nr));
  namensKopf.append(sampleKnopf);
  sampleKnoepfe[nr] = sampleKnopf;
  name.append(namensKopf);

  // Die zweite Reihe: Vermerk, Pegel, Choke-Gruppe. Der Pegel zieht weiter
  // unten ein, wo seine Grenzen und `dezibel()` schon stehen — er kommt
  // dann vor das Choke-Feld, damit die Tabulator-Reihenfolge der
  // Leserichtung folgt (WCAG 2.4.3).
  const namensFuss = document.createElement('span');
  namensFuss.className = 'seq-name-fuss';

  // Nur die freien Stimmen können schweigen: Die vier gebauten haben
  // ihren Klang (`Stimme::Frei(_) => 0.0` in `sequenzer/mod.rs`). Woran
  // man sie unterscheidet, steht in `stimmwahl()` — die gebauten gehen
  // als Name über die Leitung, die freien als Zahl.
  const gebaut = !Number.isInteger(Number(stimme.wert));
  let stummVermerk = null;
  if (!gebaut) {
    stummVermerk = document.createElement('span');
    // Eigene Klasse und nicht `hidden`: `[hidden]` ist nur `display: none` aus dem
    // Browser-Blatt, und jede eigene Regel gewinnt dagegen.
    stummVermerk.className = 'seq-stumm';
    stummVermerk.textContent = 'stumm';
    stummVermerk.title =
      'Diese Spur hat keinen gebauten Klang. Sie schweigt, bis ein Sample aufliegt.';
    namensFuss.append(stummVermerk);
  }
  stummVermerke[nr] = stummVermerk;

  namensFuss.append(gruppenfeld);
  name.append(namensFuss);
  seqNamenFuss[nr] = namensFuss;

  // Der Kanalzug der Stimme: Klang, Spielweise, drei Baender mit Kill, ein Filter
  // mit Typ und der Send.
  const zugfeld = document.createElement('div');
  zugfeld.className = 'seq-zug-feld';

  // ── Der Klangabschnitt
  //
  // Er steht vor den Baendern: Erst was klingt, dann wie es im Kanal
  // liegt - dieselbe Reihenfolge wie im Signalweg.
  const klangfach = document.createElement('div');
  klangfach.className = 'seq-klangfach';
  klangfach.dataset.stimme = stimme.wert;
  zugfeld.append(klangfach);
  klangReglerFelder[nr] = klangfach;

  // ── Die Spielweise der Spur
  //
  // Direkt hinter dem Klangfach und vor den Baendern: Die Spielweise sagt, wie aus
  // Anschlaegen Stimmen werden — das gehoert zum Klang, nicht zum Kanalzug dahinter.
  // Dieselbe Reihenfolge wie im Signalweg.
  const spielkasten = document.createElement('div');
  spielkasten.className = 'seq-zug-band seq-zug-spielweise';
  const spielschild = document.createElement('span');
  spielschild.className = 'seq-zug-schild';
  spielschild.textContent = 'Spielweise';
  spielkasten.append(spielschild);

  const spielweise = document.createElement('select');
  spielweise.className = 'seq-zug-typ';
  spielweise.disabled = true;
  spielweise.dataset.rolle = 'seq-zug-spielweise';
  spielweise.dataset.stimme = stimme.wert;
  spielweise.setAttribute('aria-label', `Spielweise der Stimme ${stimme.name}`);
  for (const art of SPIELWEISEN) {
    const wahl = document.createElement('option');
    wahl.value = art.wert;
    wahl.textContent = art.name;
    // Der Erklaersatz steht an der OPTION und nicht am Feld: Am Feld waere es achtmal
    // derselbe Satz fuer die Sprachausgabe; an der Option sagt er, was diese eine Wahl
    // bedeutet.
    wahl.title = art.satz;
    spielweise.append(wahl);
  }
  spielweise.addEventListener('change', () => {
    const gewaehlt = SPIELWEISEN.find((a) => a.wert === spielweise.value) ?? SPIELWEISEN[0];
    // `seqDeck` ausdruecklich, auch als `null`: `adressiereSeq` laesst
    // nur einen Befehl mit eigener Adresse unveraendert durch und wirft
    // jeden anderen `seq*`-Befehl weg, den seine Liste nicht kennt.
    sende(
      seqSpielweise(neueId(), stimme.wert, gewaehlt.wert, {
        seqDeck: zustand.seqEditorDeck ?? null,
      }),
      `${stimme.name}: ${gewaehlt.name}`,
    );
  });
  spielkasten.append(spielweise);
  zugfeld.append(spielkasten);
  spielweiseFelder[nr] = spielweise;

  /** Schickt ein Band. `wert` ist die Reglerstellung 0…1. */
  const sendeBand = (band, wert, name) => {
    sende(
      seqVoiceEq(neueId(), stimme.wert, band, wert, true),
      `${stimme.name} ${name}: ${Math.round(wert * 200 - 100)} %`,
    );
  };

  const baender = [
    ['low', 'Tief'],
    ['mid', 'Mitte\u2060'],
    ['high', 'Hoch'],
  ];
  const bandRegler = [];
  for (const [band, name] of baender) {
    const kasten = document.createElement('div');
    kasten.className = 'seq-zug-band';

    const schild = document.createElement('span');
    schild.className = 'seq-zug-schild';
    schild.textContent = name;
    kasten.append(schild);

    // Tausendstel als ganze Zahlen, wie der Filter am Deck: Die Rastung des
    // Mausrads richtet sich an `step` aus, und ein `step="0.001"` haette sie
    // verloren.
    const regler = document.createElement('input');
    regler.type = 'range';
    regler.className = 'schieber seq-zug-regler';
    regler.min = '0';
    regler.max = '1000';
    regler.step = '1';
    regler.value = '500';
    regler.dataset.vorgabe = '500';
    regler.dataset.rolle = `seq-zug-${band}`;
    regler.dataset.stimme = stimme.wert;
    regler.disabled = true;
    regler.setAttribute('aria-label', `${name}band der Stimme ${stimme.name}`);
    regler.addEventListener('input', () => {
      sendeBand(band, Number(regler.value) / 1000, name);
    });
    kasten.append(regler);

    // Der Kill: ein Knopf, der den Regler auf null zieht und wieder zurueck.
    // Er ist kein zweiter Zustand neben dem Regler - er bewegt ihn, und
    // damit gibt es weiter nur eine Wahrheit ueber das Band.
    const kill = document.createElement('button');
    kill.type = 'button';
    kill.className = 'seq-zug-kill';
    kill.textContent = 'Kill';
    kill.disabled = true;
    kill.setAttribute('aria-pressed', 'false');
    kill.setAttribute('aria-label', `${name}band der Stimme ${stimme.name} abschalten`);
    kill.addEventListener('click', () => {
      const zu = regler.value !== '0';
      regler.value = zu ? '0' : '500';
      kill.setAttribute('aria-pressed', String(zu));
      sendeBand(band, Number(regler.value) / 1000, name);
    });
    kasten.append(kill);
    zugfeld.append(kasten);
    bandRegler.push({ regler, kill });
  }

  // Der Filter: derselbe Griff wie am Deck, Mitte neutral.
  const filterkasten = document.createElement('div');
  filterkasten.className = 'seq-zug-band seq-zug-filter';
  const filterschild = document.createElement('span');
  filterschild.className = 'seq-zug-schild';
  filterschild.textContent = 'Filter';
  filterkasten.append(filterschild);

  const filter = document.createElement('input');
  filter.type = 'range';
  filter.className = 'schieber seq-zug-regler';
  filter.min = '-1000';
  filter.max = '1000';
  filter.step = '1';
  filter.value = '0';
  filter.dataset.vorgabe = '0';
  filter.dataset.rolle = 'seq-zug-filter';
  filter.dataset.stimme = stimme.wert;
  filter.disabled = true;
  filter.setAttribute('aria-label', `Filter der Stimme ${stimme.name}`);
  filterkasten.append(filter);

  const typ = document.createElement('select');
  typ.className = 'seq-zug-typ';
  typ.disabled = true;
  typ.dataset.rolle = 'seq-zug-typ';
  typ.dataset.stimme = stimme.wert;
  typ.setAttribute('aria-label', `Filterart der Stimme ${stimme.name}`);
  for (const [wert, text] of [
    ['sweep', 'Sweep'],
    ['lp', 'LP'],
    ['hp', 'HP'],
    ['bp', 'BP'],
  ]) {
    const wahl = document.createElement('option');
    wahl.value = wert;
    wahl.textContent = text;
    typ.append(wahl);
  }
  filterkasten.append(typ);

  const sendeFilter = (mitTyp) => {
    sende(
      seqVoiceFilter(
        neueId(),
        stimme.wert,
        Number(filter.value) / 1000,
        SEQ_ZUG_GUETE,
        mitTyp ? typ.value : undefined,
      ),
      `${stimme.name} Filter: ${Math.round(Number(filter.value) / 10)} %`,
    );
  };
  filter.addEventListener('input', () => sendeFilter(false));
  // Beim Artwechsel geht die Art MIT - sonst deutete die Engine die
  // stehende Stellung nie neu.
  typ.addEventListener('change', () => sendeFilter(true));

  zugfeld.append(filterkasten);

  // ── Der Send in das Effektpaar
  //
  // Hinter dem Filter, weil der Send hinter dem Kanalzug abgreift: Die
  // Reihenfolge im Bild ist die im Signalweg.
  const sendkasten = document.createElement('div');
  sendkasten.className = 'seq-zug-band seq-zug-send';
  const sendschild = document.createElement('span');
  sendschild.className = 'seq-zug-schild';
  sendschild.textContent = 'FX-Send';
  sendkasten.append(sendschild);

  const sendregler = document.createElement('input');
  sendregler.type = 'range';
  sendregler.className = 'schieber seq-zug-regler';
  sendregler.min = '0';
  sendregler.max = '100';
  sendregler.step = '1';
  sendregler.value = '0';
  sendregler.dataset.vorgabe = '0';
  sendregler.dataset.rolle = 'seq-zug-send';
  sendregler.dataset.stimme = stimme.wert;
  sendregler.disabled = true;
  sendregler.setAttribute('aria-label', `Effekt-Send der Stimme ${stimme.name}`);
  const sendwert = document.createElement('output');
  sendwert.className = 'seq-zug-sendwert';
  sendwert.dataset.rolle = 'seq-zug-sendwert';
  sendwert.dataset.stimme = stimme.wert;
  sendwert.textContent = 'zu';
  sendregler.addEventListener('input', () => {
    const anteil = Number(sendregler.value) / 100;
    // „zu" statt „0 %": Bei null geht nichts hinein, und das Paar wird
    // uebersprungen — ein Prozentwert legte nahe, es liefe mit.
    sendwert.textContent = anteil > 0 ? `${Math.round(anteil * 100)} %` : 'zu';
    sende(
      seqVoiceSend(neueId(), stimme.wert, anteil),
      `${stimme.name} FX-Send: ${sendwert.textContent}`,
    );
  });
  sendkasten.append(sendregler, sendwert);
  zugfeld.append(sendkasten);

  seqZuege[nr] = { baender: bandRegler, filter, typ, send: sendregler, sendwert };

  return { name, feld: zugfeld };
}

// ── Die Klaviatur
//
// Zwei Oktaven, Lage per Knopf oder Pfeiltaste. Ziel ist die Spur, die die
// Tonspur gerade zeigt - ein Ort fuer „welche Spur meine ich", nicht zwei.

/** Die zwölf Halbtöne einer Oktave: `true` heisst schwarze Taste. */
const KLAVIATUR_SCHWARZ = [false, true, false, true, false, false, true, false, true, false, true, false];

/**
 * Die Trackerbelegung: zwei Reihen, wie sie jeder Tracker seit dreissig
 * Jahren hat. Untere Reihe die weissen Töne, obere die schwarzen.
 *
 * `code` und nicht `key`: Die Taste an dieser Stelle der Tastatur, egal welches
 * Zeichen darauf steht.
 */
const KLAVIATUR_TASTEN = new Map([
  ['KeyA', 0], ['KeyW', 1], ['KeyS', 2], ['KeyE', 3], ['KeyD', 4],
  // Gis liegt auf der Taste mit dem Z einer deutschen Tastatur (`KeyY`), zwischen G und H wie auf dem Instrument.
  ['KeyF', 5], ['KeyT', 6], ['KeyG', 7], ['KeyY', 8], ['KeyH', 9],
  ['KeyU', 10], ['KeyJ', 11], ['KeyK', 12], ['KeyO', 13], ['KeyL', 14],
]);

/** Die unterste Note der gezeigten zwei Oktaven. */
let klaviaturBasis = 36;

/**
 * Wer hört, welche Taste der Studio-Klaviatur angeschlagen wird: die Schrittaufnahme der Gerätefenster.
 * Gemeldet werden nur Maus und Tastatur an der Klaviatur, nicht das Vorhören aus Rack und Rolle.
 */
const klaviaturAbos = new Set();
function klaviaturMelden(note, umschalt) {
  for (const fn of klaviaturAbos) { try { fn({pitch: note, umschalt: !!umschalt}); } catch { /* Ein Zuhörer hält die anderen nicht auf. */ } }
}

/**
 * Welche Tasten gerade klingen: Note → `{ stimme, instanz }`.
 *
 * Eine Karte und nicht eine Variable: Die Engine führt je Tastendruck eine eigene
 * Instanz, darum hält jede gedrückte Taste ihren eigenen Eintrag, und
 * `klaviaturAus(note)` beendet genau ihn.
 *
 * @type {Map<number, {stimme: string, instanz: number}>}
 */
const klaviaturGehalten = new Map();

/**
 * Die fortlaufende Nummer je Tastendruck, sechzehn Bit wie in der Engine.
 *
 * Sie läuft über und fängt wieder bei 0 an — das ist gewollt und harmlos:
 * Damit zwei Anschläge kollidieren, müssten 65 536 Tastendrücke lang beide
 * gehalten werden.
 */
let klaviaturZaehler = 0;

/** Die nächste Nummer für einen Tastendruck. */
function naechsteTastennummer() {
  klaviaturZaehler = (klaviaturZaehler + 1) & 0xffff;
  return klaviaturZaehler;
}

/**
 * Welche Note der Zeiger gerade hält — `null`, wenn keine.
 *
 * Getrennt von der Karte, weil das Ziehen über die Tasten die gehaltene
 * Note wechselt: Nur der Zeiger weiss, welche er dabei loslassen muss.
 */
let klaviaturZeiger = null;

/** Die Tasten, die im DOM liegen, nach Notennummer. */
const klaviaturTasten = new Map();

/**
 * Spielt eine Note auf der Spur, die die Tonspur zeigt.
 *
 * Ohne Vorab-Aus: Jeder Tastendruck bekommt seine eigene Nummer, darum bleibt der
 * vorige Ton stehen — das ist der Akkord.
 */
function klaviaturAn(note, nr = rollStimmeNr(), silbe = 0) {
  if (klaviaturGehalten.has(note)) return;
  const stimme = SEQ_STIMMEN[nr];
  if (!stimme) return;
  const instanz = naechsteTastennummer();
  const befehl = seqNoteAn(neueId(), stimme.wert, note, 100, instanz, null, silbe);
  if (!befehl) return;
  // Erst schicken, dann als gehalten führen. Kam der Befehl nicht
  // hinaus, klingt nichts — ein Eintrag dafür bliebe für immer stehen, samt
  // gedrückt gezeichneter Taste.
  if (!sende(befehl, `${notenName(note)} auf Spur ${nr + 1}`)) return;
  klaviaturGehalten.set(note, { stimme: stimme.wert, instanz });
  klaviaturTasten.get(note)?.setAttribute('aria-pressed', 'true');
}

/**
 * Lässt eine gehaltene Note los — oder alle, wenn keine genannt ist.
 */
function klaviaturAus(note) {
  if (note === undefined) {
    // Der Weg beim Zuklappen, beim Fokusverlust und beim Wechsel des
    // Editors: alles, was noch klingt. Eine Kopie der Schlüssel, weil die
    // Schleife die Karte leert, über die sie läuft.
    klaviaturZeiger = null;
    for (const gehalten of [...klaviaturGehalten.keys()]) klaviaturAus(gehalten);
    return;
  }
  const gehalten = klaviaturGehalten.get(note);
  if (!gehalten) return;
  klaviaturGehalten.delete(note);
  if (klaviaturZeiger === note) klaviaturZeiger = null;
  klaviaturTasten.get(note)?.setAttribute('aria-pressed', 'false');
  sende(seqNoteAus(neueId(), gehalten.stimme, note, gehalten.instanz), '');
}

/** Verschiebt die Lage um eine Oktave, im Umfang des Sequenzers. */
function klaviaturOktave(schritte) {
  const neu = klaviaturBasis + schritte * 12;
  if (neu < NOTE_MIN || neu + 23 > NOTE_MAX + 11) return;
  klaviaturBasis = Math.max(NOTE_MIN, neu);
  klaviaturAus();
  baueKlaviatur();
}

/** Baut die zwei Oktaven neu. */
function baueKlaviatur() {
  const feld = el['seq-klaviatur'];
  if (!feld) return;
  feld.replaceChildren();
  klaviaturTasten.clear();
  for (let i = 0; i < 24; i++) {
    const note = klaviaturBasis + i;
    const taste = document.createElement('button');
    taste.type = 'button';
    taste.className = KLAVIATUR_SCHWARZ[note % 12] ? 'seq-taste seq-taste-schwarz' : 'seq-taste';
    taste.dataset.note = String(note);
    taste.disabled = true;
    taste.setAttribute('aria-pressed', 'false');
    // `aria-label`, kein `title`: Ein Tooltip geht nach dem Klick auf und verdeckt
    // genau die Taste, die man gerade trifft.
    taste.setAttribute('aria-label', notenName(note));
    // Ausserhalb des Umfangs gar nicht erst anbieten - die Engine weist
    // sie ab, und eine Taste, die nichts tut, ist eine Falle.
    if (note < NOTE_MIN || note > NOTE_MAX) taste.dataset.ausserhalb = 'true';
    klaviaturTasten.set(note, taste);
    feld.append(taste);
  }
  const lage = el['seq-klaviatur-lage'];
  if (lage) lage.textContent = notenName(klaviaturBasis);
}

/** Hängt die Klaviatur ein — einmal beim Start. */
function ruesteKlaviatur() {
  const feld = el['seq-klaviatur'];
  if (!feld) return;
  baueKlaviatur();

  // Delegation am Streifen, nicht an jeder Taste.
  feld.addEventListener('pointerdown', (e) => {
    // Nur die linke Taste. Rechts gehört dem Kontextmenü.
    if (e.button !== 0) return;
    const taste = e.target.closest('.seq-taste');
    if (!taste || taste.disabled || taste.dataset.ausserhalb === 'true') return;
    e.preventDefault();
    // Capture, aber nicht um jeden Preis. Ohne es käme das `pointerup` woanders
    // an, sobald der Zeiger die Taste verlässt — und der Ton bliebe hängen.
    try {
      feld.setPointerCapture(e.pointerId);
    } catch {
      // Dann eben ohne. `pointerup` am Fenster fängt den Ton auf.
    }
    const note = Number(taste.dataset.note);
    klaviaturAn(note);
    klaviaturMelden(note, e.shiftKey);
    // Der Zeiger führt seine Note selbst mit.
    klaviaturZeiger = klaviaturGehalten.has(note) ? note : null;
  });
  // Losgelassen wird nur die Note des Zeigers: Eine gleichzeitig gehaltene Taste
  // der Tastatur gehört ihm nicht.
  feld.addEventListener('pointerup', (e) => {
    if (feld.hasPointerCapture(e.pointerId)) feld.releasePointerCapture(e.pointerId);
    if (klaviaturZeiger !== null) klaviaturAus(klaviaturZeiger);
  });
  feld.addEventListener('pointercancel', (e) => {
    if (feld.hasPointerCapture(e.pointerId)) feld.releasePointerCapture(e.pointerId);
    if (klaviaturZeiger !== null) klaviaturAus(klaviaturZeiger);
  });
  // Ziehen über die Tasten spielt die, unter der man ist — wie auf einem
  // Instrument, und wie im Raster.
  feld.addEventListener('pointermove', (e) => {
    if (klaviaturZeiger === null) return;
    const unter = document.elementFromPoint(e.clientX, e.clientY);
    const taste = unter?.closest?.('.seq-taste');
    if (!taste || taste.disabled || taste.dataset.ausserhalb === 'true') return;
    const note = Number(taste.dataset.note);
    if (note === klaviaturZeiger) return;
    // Erst die alte los, dann die neue an — beim Ziehen ist der Wechsel
    // gemeint und kein Akkord.
    klaviaturAus(klaviaturZeiger);
    klaviaturAn(note);
    klaviaturZeiger = klaviaturGehalten.has(note) ? note : null;
  });

  // Die Tastatur. Nur, solange der Fokus in der Klaviatur liegt — sonst
  // kollidierte sie mit den Kürzeln der Oberfläche.
  feld.addEventListener('keydown', (e) => {
    if (e.repeat || e.ctrlKey || e.altKey || e.metaKey) return;
    if (e.code === 'Escape') {
      klaviaturAus();
      e.preventDefault();
      return;
    }
    if (e.code === 'ArrowLeft') {
      klaviaturOktave(-1);
      e.preventDefault();
      return;
    }
    if (e.code === 'ArrowRight') {
      klaviaturOktave(1);
      e.preventDefault();
      return;
    }
    const halbton = KLAVIATUR_TASTEN.get(e.code);
    if (halbton === undefined) return;
    const note = klaviaturBasis + halbton;
    if (note < NOTE_MIN || note > NOTE_MAX) return;
    e.preventDefault();
    klaviaturAn(note);
    klaviaturMelden(note, e.shiftKey);
  });
  feld.addEventListener('keyup', (e) => {
    const halbton = KLAVIATUR_TASTEN.get(e.code);
    // Die Lage kann sich zwischen Drücken und Loslassen nicht verschoben haben.
    if (halbton !== undefined) klaviaturAus(klaviaturBasis + halbton);
  });
  // Wer den Fokus verliert, hält keine Taste mehr — sonst bliebe der Ton
  // stehen, während man längst woanders tippt.
  feld.addEventListener('blur', () => klaviaturAus());
  // Ohne es hinge er, sobald der Zeiger die Taste verlässt und der Browser das
  // Capture verweigert hat. Auch hier nur die Note des Zeigers — die Tastatur hält
  // ihre eigenen, und ein Klick irgendwo im Fenster darf einen gehaltenen Akkord
  // nicht abschneiden.
  window.addEventListener('pointerup', () => {
    if (klaviaturZeiger !== null) klaviaturAus(klaviaturZeiger);
  });
  window.addEventListener('pointercancel', () => {
    if (klaviaturZeiger !== null) klaviaturAus(klaviaturZeiger);
  });

  el['seq-oktave-runter']?.addEventListener('click', () => klaviaturOktave(-1));
  el['seq-oktave-hoch']?.addEventListener('click', () => klaviaturOktave(1));

  // Zuklappen beendet die Note: Ein Ton hinter einer geschlossenen Klappe
  // wäre einer, den niemand mehr loslassen kann.
  el['seq-klaviatur-huelle']?.addEventListener('toggle', () => {
    if (!el['seq-klaviatur-huelle'].open) klaviaturAus();
  });
}

/**
 * Jeder Auswahlgriff geht durch dieselbe Quelle. `gleich: false`: Die Wahl gilt sofort, gezeichnet wird mit dem nächsten
 * Bild.
 */
function waehleSeqStimme(nr, { gleich = true } = {}) {
  const anzahl = zustand.sequenzer?.stimmen ?? SEQ_VORGABE_STIMMEN;
  if (!Number.isInteger(nr) || nr < 0 || nr >= anzahl) return false;
  if (seqArbeitsplatz && !seqArbeitsplatz.darfStimmeWechseln()) return false;
  const id = neueId();
  if (!sende({type: 'seqStimmeWaehlen', id, stimme: nr, seqDeck: zustand.seqEditorDeck || null}, null)) return false;
  seqStimmwahl.waehle(zustand.seqEditorDeck, nr, anzahl, id);
  if (gleich) zeichne();
  return true;
}

/** Der Index der Stimme, deren Tonspur gerade offen liegt. */
function rollStimmeNr() {
  return seqStimmwahl.stimme(zustand.seqEditorDeck, zustand.sequenzer?.stimmen ?? SEQ_VORGABE_STIMMEN);
}

// ── Der Effekt-Slot am Master ────────────────────────────────────────
//
// Ein Slot, zwei Geräte darin. Er sitzt am Master und nicht am Deck: Nur so läuft
// die Fahne weiter, wenn ein Deck stoppt — und genau davon lebt der Übergang.

/** Wird gerade ein Effektregler gehalten? Dann schreibt der Bericht nicht mit. */
let haeltFx = null;

let fxEigen = null;

/**
 * Das Tempo, auf das sich die Echo-Zeit bezieht.
 *
 * Der Sync-Master, sonst das erste Deck mit erkanntem Tempo, sonst der Sequenzer.
 */
function fxTempo() {
  for (const k of aktiveDecks) {
    const d = zustand.decks.get(k);
    if (d?.syncMaster && Number.isFinite(d.effektiveBpm)) return d.effektiveBpm;
  }
  for (const k of aktiveDecks) {
    const d = zustand.decks.get(k);
    if (Number.isFinite(d?.effektiveBpm)) return d.effektiveBpm;
  }
  const s = zustand.sequenzer?.bpm;
  return Number.isFinite(s) ? s : 128;
}

/** Ist die Hand an einem der drei FX-Regler (Zug, Rad, Taste; mit Nachlauf)? */
const fxGehalten = () => ['fx-send', 'fx-laenge', 'fx-daempfung'].some((id) => istGehalten(el[id]));

/** Der Effekt aus dem Bericht, oder der zuletzt selbst gestellte. */
function fxStand() {
  if (fxEigen && (haeltFx || fxGehalten())) return fxEigen;
  return (
    zustand.effekt ??
    fxEigen ?? { typ: 'echo', send: 0, beats: 0.5, bpm: 128, laenge: 2, daempfung: 0.5 }
  );
}

/** Schickt den Effekt, wie er gerade steht. */
function sendeFx(aenderung) {
  const e = { ...fxStand(), bpm: fxTempo(), ...aenderung };
  fxEigen = e;
  // Wie jeder andere Regler: Die Ablesung folgt mit dem nächsten vollen Bild, spätestens nach 250 ms;
  // `fxStand` hält dafür den eigenen Stand, solange die Hand am Regler ist.
  zustand.bedienung = true; // kein Vollbild je Zugschritt
  sende(setEffekt(neueId(), e), null);
}

function zeichneEffekt(bedienbar) {
  const e = fxStand();
  const istEcho = e.typ !== 'hall';

  for (const knopf of [el['fx-echo'], el['fx-hall']]) {
    if (!knopf) continue;
    setzAus(knopf, !bedienbar);
    const gewaehlt = knopf.dataset.typ === (istEcho ? 'echo' : 'hall');
    setzAttr(knopf, 'aria-pressed', String(gewaehlt));
    knopf.classList.toggle('knopf-aktiv', gewaehlt);
  }

  for (const id of ['fx-send', 'fx-beats', 'fx-laenge', 'fx-daempfung']) {
    setzAus(el[id], !bedienbar);
  }

  // Die Zeitwahl gibt es nur beim Echo. Sie tritt Weg statt grau zu werden: Ein
  // Regler, der zum gewählten Gerät nicht gehört, ist kein gesperrter Regler,
  // sondern keiner.
  zeigeWennNoetig(el['fx-zeit-zeile'], istEcho);

  if (el['fx-send'] && haeltFx !== 'send' && !istGehalten(el['fx-send'])) {
    const v = String(Math.round(e.send * 100));
    if (el['fx-send'].value !== v) el['fx-send'].value = v;
  }
  if (el['fx-send-wert']) {
    setzText(el['fx-send-wert'], `${Math.round(e.send * 100)} %`);
  }

  if (el['fx-beats'] && el['fx-beats'].value !== String(e.beats)) {
    el['fx-beats'].value = String(e.beats);
  }
  if (el['fx-zeit-wert']) {
    // Die Zeit in Millisekunden dazu: „1/8" allein sagt nicht, wie lang das ist, und das Bezugstempo
    // steht nirgends sonst.
    const bpm = fxTempo();
    const ms = Math.round((60 / bpm) * e.beats * 1000);
    const vomDeck = aktiveDecks.some((k) => Number.isFinite(zustand.decks.get(k)?.effektiveBpm));
    const quelle = !vomDeck && Number.isFinite(zustand.sequenzer?.bpm) ? 'sequenzer' : 'tempo';
    const bezug = vomDeck ? 'dem Tempo der Decks' : quelle === 'sequenzer' ? 'dem Tempo des Sequenzers' : 'der Vorgabe';
    zeigeEffektzeit(el['fx-zeit-wert'], ms, quelle, `Echozeit ${ms} ms, gerechnet mit ${bezug}: ${zahl(bpm)} BPM`);
  }

  // Dasselbe Feld, zwei Bedeutungen — also auch zwei Beschriftungen.
  if (el['fx-laenge-marke']) {
    const marke = el['fx-laenge-marke'].childNodes[0];
    const wort = istEcho ? '\n              Fahne\n              ' : '\n              Raum\n              ';
    if (marke.nodeValue !== wort) marke.nodeValue = wort;
  }
  if (el['fx-laenge'] && haeltFx !== 'laenge' && !istGehalten(el['fx-laenge'])) {
    const roh = istEcho ? (e.laenge / FX_FAHNE_MAX) * 100 : e.laenge * 100;
    const v = String(Math.round(Math.max(0, Math.min(100, roh))));
    if (el['fx-laenge'].value !== v) el['fx-laenge'].value = v;
  }
  if (el['fx-laenge-wert']) {
    setzText(el['fx-laenge-wert'], istEcho
      ? `${zahl(e.laenge)} s`
      : `${Math.round(e.laenge * 100)} %`);
  }

  if (el['fx-daempfung'] && haeltFx !== 'daempfung' && !istGehalten(el['fx-daempfung'])) {
    const v = String(Math.round(e.daempfung * 100));
    if (el['fx-daempfung'].value !== v) el['fx-daempfung'].value = v;
  }
  if (el['fx-daempfung-wert']) {
    setzText(el['fx-daempfung-wert'], `${Math.round(e.daempfung * 100)} %`);
  }
}

for (const typ of ['echo', 'hall']) {
  el[`fx-${typ}`]?.addEventListener('click', () => {
    const e = fxStand();
    if ((e.typ === 'hall' ? 'hall' : 'echo') === typ) return;
    // Beim Wechsel bekommt `laenge` eine sinnvolle Vorgabe für das neue
    // Gerät: Zwei Sekunden Fahne und ein halb offener Raum sind dieselbe
    // Zahl auf verschiedenen Skalen.
    sendeFx({ typ, laenge: typ === 'echo' ? 2 : 0.5 });
  });
}

el['fx-beats']?.addEventListener('change', () => {
  sendeFx({ beats: Number(el['fx-beats'].value) });
});

// Die drei Schieber: Beim Ziehen wird gesendet, beim Loslassen die Sperre
// gelöst. Ohne die Sperre zerrte der Bericht am Regler, den man hält.
for (const [id, feld] of [
  ['fx-send', 'send'],
  ['fx-laenge', 'laenge'],
  ['fx-daempfung', 'daempfung'],
]) {
  const schieber = el[id];
  if (!schieber) continue;
  schieber.addEventListener('input', () => {
    haeltFx = feld;
    const roh = Number(schieber.value) / 100;
    if (feld === 'laenge') {
      const istEcho = fxStand().typ !== 'hall';
      sendeFx({ laenge: istEcho ? roh * FX_FAHNE_MAX : roh });
    } else {
      sendeFx({ [feld]: roh });
    }
  });
  for (const art of ['change', 'pointerup', 'blur']) {
    schieber.addEventListener(art, () => {
      if (haeltFx === feld) haeltFx = null;
    });
  }
}

// ── Die Rampe bedienen ───────────────────────────────────────────────

el['seq-auto-an']?.addEventListener('change', () => {
  sendeRampe({ an: el['seq-auto-an'].checked });
});
el['seq-auto-ziel']?.addEventListener('change', () => {
  sendeRampe({ ziel: el['seq-auto-ziel'].value });
});

for (const ende of ['von', 'bis']) {
  const griff = el[`seq-rampe-${ende}`];
  if (!griff) continue;

  // Ziehen: waagerecht der Schritt, senkrecht der Wert. Gerechnet wird aus
  // `clientX/clientY` gegen den Streifen — nach `setPointerCapture` zeigt
  // `event.target` immer auf den Griff, nie auf das, worüber er liegt.
  griff.addEventListener('pointerdown', (ereignis) => {
    if (griff.disabled) return;
    ereignis.preventDefault();
    haeltRampe = ende;
    rampeEigen = { ...rampenStand() };
    griff.setPointerCapture(ereignis.pointerId);
    griff.dataset.zieht = 'true';
  });

  griff.addEventListener('pointermove', (ereignis) => {
    if (haeltRampe !== ende || griff.dataset.zieht !== 'true') return;
    const kasten = el['seq-rampe']?.getBoundingClientRect();
    if (!kasten || kasten.width <= 0 || kasten.height <= 0) return;

    // Dieselbe Bahn wie beim Zeichnen: um die Griffbreite verkürzt und um
    // ihre Hälfte eingerückt. Sonst folgt der Griff dem Zeiger versetzt.
    const rand = GRIFF / 2;
    const anteilX = klemme01((ereignis.clientX - kasten.left - rand) / (kasten.width - GRIFF));
    const anteilY = klemme01(
      1 - (ereignis.clientY - kasten.top - rand) / (kasten.height - GRIFF),
    );
    const schritt = Math.round(anteilX * (SEQ_SCHRITTE - 1));
    const a = rampenStand();

    if (ende === 'von') {
      // Der Anfang schiebt das Ende mit, statt es zu überholen: Eine Rampe
      // mit negativer Länge hat keine Bedeutung.
      const start = Math.min(schritt, a.start + a.laenge);
      sendeRampe({ von: anteilY, start, laenge: Math.max(1, a.start + a.laenge - start) });
    } else {
      const laenge = Math.max(1, schritt - a.start);
      sendeRampe({ bis: anteilY, laenge });
    }
  });

  for (const art of ['pointerup', 'pointercancel']) {
    griff.addEventListener(art, (ereignis) => {
      if (griff.dataset.zieht !== 'true') return;
      griff.dataset.zieht = 'false';
      if (griff.hasPointerCapture?.(ereignis.pointerId)) {
        griff.releasePointerCapture(ereignis.pointerId);
      }
      haeltRampe = null;
    });
  }

  // Die Tastatur bewegt denselben Griff: Pfeile links/rechts den Schritt,
  // hoch/runter den Wert. Ohne das wäre die Rampe nur mit der Maus
  // erreichbar (WCAG 2.1.1).
  griff.addEventListener('keydown', (ereignis) => {
    if (griff.disabled) return;
    const a = rampenStand();
    const wert = ende === 'von' ? a.von : a.bis;
    switch (ereignis.key) {
      case 'ArrowUp':
        sendeRampe({ [ende]: klemme01(wert + 0.05) });
        break;
      case 'ArrowDown':
        sendeRampe({ [ende]: klemme01(wert - 0.05) });
        break;
      case 'ArrowLeft':
        if (ende === 'von') {
          const start = Math.max(0, a.start - 1);
          sendeRampe({ start, laenge: a.laenge + (a.start - start) });
        } else {
          sendeRampe({ laenge: Math.max(1, a.laenge - 1) });
        }
        break;
      case 'ArrowRight':
        if (ende === 'von') {
          const start = Math.min(SEQ_SCHRITTE - 1, a.start + 1);
          sendeRampe({ start, laenge: Math.max(1, a.laenge - (start - a.start)) });
        } else {
          sendeRampe({ laenge: Math.min(SEQ_SCHRITTE, a.laenge + 1) });
        }
        break;
      default:
        return;
    }
    ereignis.preventDefault();
  });
}

/** Klemmt auf 0…1. */
function klemme01(x) {
  return Math.max(0, Math.min(1, x));
}

el['seq-start']?.addEventListener('click', () => {
  const laeuft = zustand.sequenzer?.laeuft ?? false;
  sende(laeuft ? seqStop(neueId()) : seqStart(neueId()), laeuft ? 'Sequenzer aus' : 'Sequenzer an');
});

document.getElementById('seq-editor-deck')?.addEventListener('change', (event) => {
  klaviaturAus();
  schliesseSampleWahl();
  zustand.seqEditorDeck = event.target.value;
  // Steht das Studio in der Adresse (F5, `studioInAdresse`), folgt sie dem neuen Ziel.
  if (new URLSearchParams(location.search).has('sampler') && history.state?.hadesStudio) studioInAdresse(true);
  zustand.sequenzer = seqEditorStatus(zustand.seqLetzterBericht, zustand.seqEditorDeck);
  if (zustand.sequenzer?.kanalzug) uebernimmStimmenPegel(zustand.sequenzer.kanalzug);
  zustand.kettenLaenge = zustand.sequenzer?.kettenLaenge ?? 0;
  zustand.schmutzig = true;
});
document.getElementById('seq-editor-aktivieren')?.addEventListener('click', () => {
  sende(deckSequenzerAktivieren(neueId(), zustand.seqEditorDeck), 'Deck-Sequenzer aktivieren');
});

el['seq-bpm']?.addEventListener('input', () => {
  zustand.seqBpm = Number(el['seq-bpm'].value) / 10;
  zustand.schmutzig = true;
  sende(seqBpm(neueId(), zustand.seqBpm), null);
});

// Der Hörpegel: Schieber, Glas und Mausrad im Kopf des Studios gehen diesen einen Weg.
const hoerpegelHoerer = new Set();
const meldeHoerpegel = () => { for (const fn of hoerpegelHoerer) fn(); };
function stelleHoerpegel(db) {
  zustand.seqGainDb = db;
  zustand.bedienung = true; // kein Vollbild je Zugschritt
  if (el['seq-gain'] && Number(el['seq-gain'].value) !== db) el['seq-gain'].value = String(db);
  sende(seqGain(neueId(), db), null);
  meldeHoerpegel();
}
el['seq-gain']?.addEventListener('input', () => stelleHoerpegel(Number(el['seq-gain'].value)));

// ── Das eine Effektpaar der Stimmen
//
// Vier Griffe fuer ein Geraet: Typ, Zeit, Fahne, Hoehen. Der Anteil steht
// nicht hier, sondern achtmal in den Stimmenzeilen — das ist der ganze
// Unterschied zwischen einem Send und einem Insert.
const seqFxStand = { typ: 'echo', beats: 0.5, laenge: 2, daempfung: 0.5 };
/** Welchen Schieber des Paares die Hand gerade haelt, oder `null`. */
let seqFxHaelt = null;
// Die zehn Elemente stehen fest in index.html.
const seqFxMerker = new Map();
const seqFxEl = (rolle) => {
  const gemerkt = seqFxMerker.get(rolle);
  if (gemerkt?.isConnected) return gemerkt;
  const gefunden = document.querySelector(`[data-rolle="seqfx-${rolle}"]`);
  if (gefunden) seqFxMerker.set(rolle, gefunden);
  return gefunden;
};

/** @param {object} aenderung */
function sendeSeqFx(aenderung) {
  Object.assign(seqFxStand, aenderung);
  zustand.schmutzig = true;
  sende(seqFx(neueId(), seqFxStand), null);
}

for (const rolle of ['echo', 'hall']) {
  seqFxEl(rolle)?.addEventListener('click', () => {
    // Zwei Knoepfe, zwei Zustaende — anders als am Kanal-Insert, wo ein dritter
    // (umgangen) dazukommt. Hier beantworten die acht Sends die Frage „an oder aus",
    // also waere ein Klick auf den gedrueckten Knopf ein Klick ohne Wirkung.
    sendeSeqFx(seqFxArt(seqFxStand, rolle));
  });
}

seqFxEl('beats')?.addEventListener('change', () => {
  sendeSeqFx({ beats: Number(seqFxEl('beats').value) });
});

for (const [rolle, feld] of [
  ['laenge', 'laenge'],
  ['daempfung', 'daempfung'],
]) {
  const regler = seqFxEl(rolle);
  if (!regler) continue;
  regler.addEventListener('pointerdown', () => {
    seqFxHaelt = feld;
  });
  regler.addEventListener('input', () => {
    seqFxHaelt = feld;
    const roh = Number(regler.value) / 100;
    // Dasselbe Feld, zwei Bedeutungen: Beim Echo sind es Sekunden Fahne,
    // beim Hall die Raumgroesse 0…1. Dieselbe Umrechnung wie am
    // Master-Slot und am Kanal-Insert.
    sendeSeqFx(
      feld === 'laenge'
        ? { laenge: seqFxStand.typ === 'hall' ? roh : roh * FX_FAHNE_MAX }
        : { daempfung: roh },
    );
  });
  for (const ereignis of ['pointerup', 'pointercancel', 'blur', 'change']) {
    regler.addEventListener(ereignis, () => {
      if (seqFxHaelt === feld) seqFxHaelt = null;
    });
  }
}

// ── Pegel je Stimme
//
// Der Regler darüber ist der Pegel des ganzen Instruments. Diese vier sind die
// Mischung darin.

/**
 * Grenzen des Stimmenpegels in Dezibel.
 *
 * Müssen zu `STIMME_MIN_DB` und `STIMME_MAX_DB` in `sequenzer/mod.rs`
 * passen — die Engine weist alles davor und dahinter ab.
 */
const SEQ_STIMME_DB_MIN = -60;
const SEQ_STIMME_DB_MAX = 6;

/** Schieber und Anzeige je Stimme, in der Reihenfolge des Musters. */
const seqStimmenRegler = [];

/**
 * Klang je Muster: Das Studio nennt je Stimme den Pegel des klingenden Musters (im Stand den des bearbeiteten), wenn
 * dieses für die Gerätespur einen eigenen Klang trägt; sonst null. Der Rack-Pegel zeigt dann ihn statt des
 * Grundklangs aus der Mischung. `zustand.seqStimmeGainDb` bleibt der Grundklang (das Mischungsecho vergleicht damit).
 */
let seqPegelMuster = null;

/** Was für jede Stimme eingestellt ist, in Dezibel. */
zustand.seqStimmeGainDb = SEQ_STIMMEN.map(() => 0);

/**
 * Aus dem Bericht, nicht aus der eigenen Erinnerung — derselbe Grund wie
 * beim Tempo: In einem zweiten Fenster oder nach einem Neuladen stimmte
 * sonst nichts. Bis der erste Bericht da ist, gilt die Vorgabe.
 */
zustand.seqStimmen = SEQ_VORGABE_STIMMEN;

/**
 * Der Befehl an die Engine.
 *
 * Hier und nicht in `protocol.js`: Er gehört zu diesem Block und wird nur von ihm
 * geschickt. Kommt ein zweiter Absender dazu, gehört er dorthin, wo die anderen
 * stehen.
 *
 * @param {number} id
 * @param {string} stimme
 * @param {number} db
 */
function seqStimmeGainBefehl(id, stimme, db) {
  const wert = Math.min(SEQ_STIMME_DB_MAX, Math.max(SEQ_STIMME_DB_MIN, db));
  // `stimmwahl`: Die vier gebauten gehen als Name hinaus, die freien als Zahl.
  return { type: 'seqStimmeGain', id, stimme: stimmwahl(stimme), gainDb: wert };
}

function baueSpurPegel(nr) {
  // Der Pegel steht als dritte Zeile in der Namensspalte. Eine Beschriftung „Pegel
  // Kick" braucht er nicht:
  //
  // In der Zeile steht der Name schon darüber, und 9rem tragen kein zweites Mal
  // dasselbe Wort.
  const stimme = SEQ_STIMMEN[nr], fuss = seqNamenFuss[nr];
  const kennung = `seq-stimme-gain-${nr}`;

  const anzeige = document.createElement('output');
  anzeige.id = `${kennung}-wert`;
  anzeige.setAttribute('for', kennung);
  // Der Zahlenwert steht in der Zeile nicht sichtbar: In 9rem bleiben neben Vermerk,
  // Regler und Choke-Gruppe keine 24 px für „−6,0" übrig. Er bleibt als `<output>`
  // stehen, weil er die Ausgabe dieses Reglers ist und von der Sprachausgabe gelesen
  // wird; zu sehen ist die Zahl im `title` des Reglers.
  anzeige.className = 'seq-pegel-wert visuell-versteckt';
  anzeige.textContent = dezibel(0);

  const schieber = document.createElement('input');
  schieber.type = 'range';
  schieber.id = kennung;
  schieber.className = 'schieber seq-pegel-regler';
  schieber.dataset.rolle = 'seq-pegel';
  schieber.dataset.stimme = stimme.wert;
  schieber.min = String(SEQ_STIMME_DB_MIN);
  schieber.max = String(SEQ_STIMME_DB_MAX);
  schieber.step = '0.5';
  schieber.value = '0';
  // Wie alle Sequenzer-Regler: erst scharf, wenn eine Verbindung steht.
  schieber.disabled = true;
  schieber.setAttribute('aria-label', `Pegel der Stimme ${stimme.name}`);
  schieber.addEventListener('input', () => {
    zustand.seqStimmeGainDb[nr] = Number(schieber.value);
    zustand.bedienung = true; // kein Vollbild je Zugschritt
    sende(seqStimmeGainBefehl(neueId(), stimme.wert, zustand.seqStimmeGainDb[nr]), null);
  });

  const kasten = document.createElement('span');
  // `seq-stimme-fader` bleibt der Griff, an dem die Sichtbarkeit hängt. Die Zeile
  // blendet sich zwar selbst aus, aber die Klasse ist der Anker mehrerer Proben.
  kasten.className = 'seq-stimme-fader seq-pegel';
  kasten.append(schieber, anzeige);
  // Vor die Choke-Gruppe, nicht dahinter: Sonst liefe der Tabulator
  // gegen die Leserichtung (WCAG 2.4.3, Fokus-Reihenfolge).
  fuss.insertBefore(kasten, chokeFelder[nr] ?? null);
  seqStimmenRegler[nr] = { schieber, anzeige, kasten };
}

/**
 * Beschriftet die vier Fader und schaltet sie mit dem Rest des Sequenzers
 * scharf. Gerufen aus `zeichneSequenzer`, an derselben Stelle wie der
 * Regler darüber.
 *
 * @param {boolean} bedienbar
 */
function zeichneStimmenPegel(bedienbar, bis = seqStimmenRegler.length) {
  for (const [nr, teil] of seqStimmenRegler.entries()) {
    if (nr >= bis) break;
    if (!teil) continue;
    setzAus(teil.schieber, !bedienbar);
    // Klang je Muster: der Pegel des klingenden Musters, sonst der Grundklang — geschrieben nur bei Änderung und nie
    // unter der Hand.
    const muster = seqPegelMuster?.(nr);
    const db = Number.isFinite(muster) ? muster : zustand.seqStimmeGainDb[nr] ?? 0;
    if (seqPegelMuster && teil.musterDb !== db && teil.schieber !== document.activeElement && !istGehalten(teil.schieber)) {
      teil.musterDb = db;
      teil.schieber.value = String(db);
    }
    // Der Wert steht im `title` und in der (unsichtbaren) Ausgabe — siehe
    // die Begründung beim Aufbau des Reglers. Geschrieben nur bei Änderung.
    setzText(teil.anzeige, dezibel(db));
    setzAttr(teil.schieber, 'aria-label', `Pegel dieser Spur: ${dezibel(db)}`);
  }
}

/**
 * Zeigt genau so viele Stimmen, wie die Engine führt.
 *
 * Alle Köpfe gibt es von Anfang an; hier fällt nur die Entscheidung, welche
 * man sieht.
 *
 * @param {boolean} bedienbar
 */
function zeichneStimmenZahl(bedienbar) {
  const n = Math.max(1, Math.min(SEQ_MAX_STIMMEN, zustand.seqStimmen | 0));
  for (const [nr, teil] of seqStimmenRegler.entries()) {
    teil?.kasten?.classList.toggle('seq-stimme-fader-aus', nr >= n);
  }
  const stand = el['seq-stimmen-stand'];
  if (stand) {
    const text = `${n} von ${SEQ_MAX_STIMMEN} Spuren`;
    if (stand.textContent !== text) stand.textContent = text;
  }
  setzAus(el['seq-stimme-dazu'], !bedienbar || n >= SEQ_MAX_STIMMEN);
  // Unter die Vorgabe geht es nicht: Kick, Snare, HiHat und Bass sind das
  // Instrument, nicht sein Ausbau. Wer sie leise will, hat vier Fader.
  setzAus(el['seq-stimme-weg'], !bedienbar || n <= SEQ_VORGABE_STIMMEN);
  // Die Tonspur darf nicht auf einer Stimme stehen bleiben, die es
  // gerade nicht gibt.
  seqStimmwahl.stimme(zustand.seqEditorDeck, n);

  // Die Klaviatur: Freigabe und Zielspur.
  const zielNr = rollStimmeNr();
  for (const taste of klaviaturTasten.values()) {
    setzAus(taste, !bedienbar || taste.dataset.ausserhalb === 'true');
  }
  setzAus(el['seq-oktave-runter'], !bedienbar);
  setzAus(el['seq-oktave-hoch'], !bedienbar);
  const ziel = el['seq-klaviatur-ziel'];
  if (ziel) {
    const text = `spielt auf Spur ${zielNr + 1}`;
    if (ziel.textContent !== text) ziel.textContent = text;
  }
  if (!bedienbar) klaviaturAus();
}

/** Schickt eine neue Stimmenzahl. @param {number} d */
function stimmenZahlAendern(d) {
  const n = Math.max(
    SEQ_VORGABE_STIMMEN,
    Math.min(SEQ_MAX_STIMMEN, (zustand.seqStimmen | 0) + d),
  );
  if (n === zustand.seqStimmen) return;
  if (d > 0) neueStimmeFokus.request(n - 1, zustand.sequenzer);
  else neueStimmeFokus.cancel();
  if (!sende(seqVoices(neueId(), n), null)) neueStimmeFokus.cancel();
}

el['seq-stimme-dazu']?.addEventListener('click', () => stimmenZahlAendern(1));
el['seq-stimme-weg']?.addEventListener('click', () => stimmenZahlAendern(-1));

/**
 * Übernimmt die vier Werte aus der gemeldeten Mischung.
 *
 * Ohne das schriebe eine Oberfläche, die sich neu verbindet, ihre eigenen Vorgaben
 * in die laufende Engine — genau der Grund, aus dem es die Mischung überhaupt
 * gibt.
 */
const gestellt = new WeakMap();
/**
 * Ein Schieber rundet auf seine Stufe; verglichen wird darum mit dem, was nach dem letzten Stellen dastand, nicht
 * mit der Zahl des Berichts.
 */
function stelleSchieber(feld, wert) {
  const g = gestellt.get(feld);
  if (g && g.wert === wert && g.steht === feld.value) return;
  feld.value = wert;
  gestellt.set(feld, { wert, steht: feld.value });
}

/** Dieselben Werte wie zuletzt? Zwei Listen eines Berichts, auch verschachtelt, Element für Element. */
function gleicheListe(a, b) {
  if (a === b) return true;
  if (!Array.isArray(a) || !Array.isArray(b) || a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i] && !gleicheListe(a[i], b[i])) return false;
  return true;
}

function uebernimmStimmenPegel(m) {
  uebernimmStimmenZuege(m);
  if (!Array.isArray(m.seqStimmeGainDb)) return;
  for (const [nr, db] of m.seqStimmeGainDb.entries()) {
    const teil = seqStimmenRegler[nr];
    if (!Number.isFinite(db) || nr >= SEQ_STIMMEN.length || (teil && teil.schieber === document.activeElement)) continue;
    zustand.seqStimmeGainDb[nr] = db;
    if (!teil) continue;
    // Klang je Muster: Trägt das klingende Muster einen eigenen Pegel, zeigt der Schieber ihn.
    const muster = seqPegelMuster?.(nr);
    stelleSchieber(teil.schieber, String(Number.isFinite(muster) ? muster : db));
  }
}

/**
 * Uebernimmt den Kanalzug je Stimme aus der gemeldeten Mischung.
 *
 * Aus demselben Grund wie die Stimmenpegel darueber: Eine Oberflaeche, die
 * sich neu verbindet, schriebe sonst ihre eigenen Vorgaben in die laufende
 * Engine. Ein Regler, an dem gerade jemand steht, wird nicht ueberschrieben.
 */
let seqZugZuletzt = null, seqZugGanz = -Infinity;
/** Der Kanalzug einer Spur aus der Mischung. Werte nur schreiben, wenn sie sich ändern. */
function stelleSpurZug(nr, { eq, flt, typen, sends }) {
  const teil = seqZuege[nr], wertSetzen = (feld, wert) => { if (feld.value !== wert) feld.value = wert; };
  for (const [b, band] of teil.baender.entries()) {
    const wert = eq?.[nr]?.[b];
    if (!Number.isFinite(wert) || band.regler === document.activeElement) continue;
    wertSetzen(band.regler, String(Math.round(wert * 1000)));
    setzAttr(band.kill, 'aria-pressed', String(wert === 0));
  }
  const u = flt?.[nr];
  if (Number.isFinite(u) && teil.filter !== document.activeElement) {
    wertSetzen(teil.filter, String(Math.round(u * 1000)));
  }
  const t = typen?.[nr];
  if (typeof t === 'string' && teil.typ !== document.activeElement && teil.typ.value !== t) {
    teil.typ.value = t;
  }
  // Der Send in das Effektpaar - aus derselben Mischung wie alles darueber, damit
  // die Karte nach einem Neuladen und nach einem Geraetewechsel zeigt, was die
  // Engine fuehrt.
  const s = sends?.[nr];
  if (Number.isFinite(s) && teil.send !== document.activeElement) {
    wertSetzen(teil.send, String(Math.round(s * 100)));
    setzText(teil.sendwert, s > 0 ? `${Math.round(s * 100)} %` : 'zu');
  }
}
function uebernimmStimmenZuege(m) {
  const eq = Array.isArray(m.seqStimmeEq) ? m.seqStimmeEq : null;
  const flt = Array.isArray(m.seqStimmeFilter) ? m.seqStimmeFilter : null;
  const typen = Array.isArray(m.seqStimmeFilterTyp) ? m.seqStimmeFilterTyp : null;
  const sends = Array.isArray(m.seqStimmeSend) ? m.seqStimmeSend : null;
  // Ein Bericht wiederholt fast immer die Mischung von eben: Verglichen werden die Zahlen, nicht die 384 Felder;
  // angefasst wird nur eine Stimme, die sich ändert. Einmal je Sekunde gehen alle durch.
  const alt = seqZugZuletzt, jetzt = performance.now();
  const ganz = !alt || alt.deck !== zustand.seqEditorDeck || jetzt - seqZugGanz >= 1000;
  if (ganz) seqZugGanz = jetzt;
  seqZugZuletzt = { deck: zustand.seqEditorDeck, eq, flt, typen, sends };
  for (const [nr, teil] of seqZuege.entries()) {
    if (!teil || (!ganz && gleicheListe(eq?.[nr], alt.eq?.[nr]) && flt?.[nr] === alt.flt?.[nr] && typen?.[nr] === alt.typen?.[nr]
      && sends?.[nr] === alt.sends?.[nr])) continue;
    stelleSpurZug(nr, seqZugZuletzt);
  }

  // ── Das Geraet dahinter
  //
  // Der Bericht ist die Wahrheit, nicht der Knopf: So zeigt die Klappe
  // nach einem Neuladen, nach einem Geraetewechsel und in einem zweiten
  // Fenster dasselbe wie die Engine. Nur der Schieber, den eine Hand
  // gerade haelt, wird ausgelassen.
  if (typeof m.seqFxTyp === 'string') {
    seqFxStand.typ = m.seqFxTyp === 'hall' ? 'hall' : 'echo';
  }
  if (Number.isFinite(m.seqFxBeats)) seqFxStand.beats = m.seqFxBeats;
  if (Number.isFinite(m.seqFxLaenge) && seqFxHaelt !== 'laenge') {
    seqFxStand.laenge = m.seqFxLaenge;
  }
  if (Number.isFinite(m.seqFxDaempfung) && seqFxHaelt !== 'daempfung') {
    seqFxStand.daempfung = m.seqFxDaempfung;
  }
  const echo = seqFxStand.typ !== 'hall';
  for (const rolle of ['echo', 'hall']) {
    const knopf = seqFxEl(rolle);
    if (!knopf) continue;
    const gewaehlt = rolle === (echo ? 'echo' : 'hall');
    if (knopf.getAttribute('aria-pressed') !== String(gewaehlt)) {
      knopf.setAttribute('aria-pressed', String(gewaehlt));
    }
    knopf.classList.toggle('an', gewaehlt);
  }
  // Beim Hall gibt es keine Beats — die Zeile tritt weg, statt grau dazustehen.
  const zeitzeile = seqFxEl('zeit-zeile');
  if (zeitzeile) zeitzeile.hidden = !echo;
  const beatswahl = seqFxEl('beats');
  if (beatswahl && beatswahl.value !== String(seqFxStand.beats)) {
    beatswahl.value = String(seqFxStand.beats);
  }
  const zeitwert = seqFxEl('zeit-wert');
  if (zeitwert) {
    // Das Tempo des Sequenzers, mehr braucht es nicht: Er hat genau eine Uhr, also
    // steht hier keine Bezugsangabe wie im Kanalzug.
    const bpm = zustand.sequenzer?.bpm ?? zustand.seqBpm ?? 128;
    setzText(zeitwert, `${Math.round((60 / bpm) * seqFxStand.beats * 1000)} ms`);
  }
  const laengemarke = seqFxEl('laenge-marke');
  if (laengemarke) {
    const marke = echo ? 'Fahne' : 'Raum';
    if (laengemarke.textContent !== marke) laengemarke.textContent = marke;
  }
  const laengeregler = seqFxEl('laenge');
  if (laengeregler && seqFxHaelt !== 'laenge') {
    const roh = echo ? (seqFxStand.laenge / FX_FAHNE_MAX) * 100 : seqFxStand.laenge * 100;
    const v = String(Math.round(Math.max(0, Math.min(100, roh))));
    if (laengeregler.value !== v) laengeregler.value = v;
  }
  const laengewert = seqFxEl('laenge-wert');
  if (laengewert) {
    setzText(laengewert, echo
      ? `${zahl(seqFxStand.laenge)} s`
      : `${Math.round(seqFxStand.laenge * 100)} %`);
  }
  const daempfregler = seqFxEl('daempfung');
  if (daempfregler && seqFxHaelt !== 'daempfung') {
    const v = String(Math.round(seqFxStand.daempfung * 100));
    if (daempfregler.value !== v) daempfregler.value = v;
  }
  const daempfwert = seqFxEl('daempfung-wert');
  if (daempfwert) {
    setzText(daempfwert, `${Math.round(seqFxStand.daempfung * 100)} %`);
  }
}

// -- Auf welchen Kanal der Sequenzer geht ------------------
//
// Der Sequenzer ist die Quelle eines Kanals, kein siebzehnter Summand: Auf Kanal 3
// gestellt, laeuft der Beat durch dessen Trim, Isolator, Kill, Filter, Kanalfader
// und Crossfader.

/** Welcher Kanal den Sequenzer fuehrt. Leerer String heisst Summe. */
zustand.seqZiel = '';

/**
 * Der Befehl an die Engine.
 *
 * Hier und nicht in `protocol.js`, aus demselben Grund wie beim
 * Stimmenpegel darueber: Er gehoert zu diesem Block und wird nur von ihm
 * geschickt.
 *
 * @param {number} id
 * @param {string} deck Kuerzel, leer heisst Summe
 */
function seqZielBefehl(id, deck) {
  return { type: 'seqZiel', id, deck: deck === '' ? null : deck };
}

/**
 * Fuellt das Auswahlfeld: "Summe" und jedes Deck, das es gerade gibt.
 *
 * Gerufen aus `stelleKanaeleEin`, an derselben Stelle wie
 * `fuelleAngleichDecks` - die Liste der Kanaele ist dieselbe.
 */
function fuelleSeqZielWahl() {
  const wahl = el['seq-ziel'];
  if (!wahl) return;
  const vorher = wahl.value;
  const summe = document.createElement('option');
  summe.value = '';
  summe.textContent = 'Summe';
  wahl.replaceChildren(
    summe,
    ...aktiveDecks.map((k) => {
      const o = document.createElement('option');
      o.value = k;
      // Derselbe Name wie am Pult: Dort liegt das Stück jetzt sichtbar auf diesem Deck.
      o.textContent = `Deck ${k.toUpperCase()}`;
      return o;
    }),
  );
  wahl.value = aktiveDecks.includes(vorher) ? vorher : '';
  zustand.seqZiel = wahl.value;
  zeichneSeqZielMarke();
}

/** Die Karte des Kanals, der den Sequenzer führt, zeigt das Stück statt des Decks. */
function zeichneSeqZielMarke() {
  stueckAmDeck.ziel(zustand.seqZiel);
}

/**
 * Legt das Stück auf einen Kanal; leer: zurück auf die Summe. Der eine Weg für die Wahl im Studio und die Tasten am Deck. Mit `erst` ist das
 * Bild sofort da, und der Befehl geht danach hinaus, wenn dann noch dasselbe gilt.
 */
function setzeSeqZiel(k, erst = null) {
  zustand.seqZiel = k;
  zustand.schmutzig = true;
  stelleWahl(el['seq-ziel'], k);
  zeichneSeqZielMarke();
  const hinaus = () => sende(seqZielBefehl(neueId(), k), null);
  if (erst) void erst.then(() => { if (zustand.seqZiel === k) hinaus(); }); else hinaus();
}
el['seq-ziel']?.addEventListener('change', () => setzeSeqZiel(el['seq-ziel'].value));

/** Schaltet das Feld mit dem Rest des Sequenzers scharf. */
function zeichneSeqZiel(bedienbar) {
  if (el['seq-ziel']) el['seq-ziel'].disabled = !bedienbar;
}

/**
 * Uebernimmt die Zuweisung aus der gemeldeten Mischung.
 *
 * Ohne das stuende nach einem Neuladen "Summe" im Feld, waehrend die Engine den
 * Beat weiter auf Kanal 3 legt - genau der Grund, aus dem es die Mischung gibt.
 * Die Engine meldet den INDEX; das Kuerzel dazu ist dasselbe, mit dem die
 * Oberflaeche ihre Kanaele aufbaut.
 */
function uebernimmSeqZiel(m) {
  if (m.seqZiel === undefined) return;
  const k = m.seqZiel === null ? '' : (aktiveDecks[m.seqZiel] ?? '');
  zustand.seqZiel = k;
  stelleWahl(el['seq-ziel'], k);
  zeichneSeqZielMarke();
}

/**
 * Wer hält gerade welchen Sequenzer-Regler?
 *
 * Solange eine Hand daran ist, schreibt der Statusbericht nicht hinein —
 * derselbe Gedanke wie beim Positionsschieber der Decks.
 */
/**
 * Ob gerade eine Hand an irgendeinem Regler des Pults liegt.
 *
 * Solange das gilt, wird keine fremde Änderung übernommen: Eine Meldung
 * mitten im Zug rückte den Regler unter dem Finger weg.
 */
let haeltRegler = false;
document.addEventListener('pointerdown', (e) => {
  if (e.target instanceof HTMLElement && e.target.closest('.pult input[type="range"]')) {
    haeltRegler = true;
  }
});
for (const art of ['pointerup', 'pointercancel']) {
  window.addEventListener(art, () => { haeltRegler = false; });
}

// Die Hand-Marke gilt für jede Eingabeart — Zeiger, Rad, Tasten, Tippen — an jedem Regelfeld der Seite, auch
// ausserhalb des Pults (Technik, Master) und mit 300 ms Nachlauf. `haeltRegler` bleibt für den Zeigerzug.
ruesteHandWache(document);

// Ein Drehknopf zeichnet sein Bild im eigenen Ereignis, nicht erst im nächsten vollen Bild der ganzen Oberfläche.
// Die Knöpfe der Gerätefenster zeichnen sich selbst (Kennlinie) und bleiben hier aussen vor.
document.addEventListener('input', (e) => {
  const huelle = e.target instanceof HTMLElement ? e.target.closest('.dreh') : null;
  if (huelle && !huelle.closest('.gf-knopf')) zeichneDrehregler([huelle]);
});

/**
 * Ist die Hand an irgendeinem Regler der Seite? Eine Funktionsdeklaration, weil `notiere` sie schon beim Aufbau
 * rufen kann. Die Hand-Wache deckt den Zeigerzug an `.pult input[type=range]` mit ab.
 */
function handAmRegler() {
  return handIrgendwo();
}

/** Die eigenen Sollwerte, die ein Mischungsecho überschreibt — Feld des Echos → Wert hier (Vergleich als Text). */
function eigeneMischung() {
  return {
    testHz: zustand.gewuenschtHz, testGainDb: zustand.gewuenschtDb, crossfader: zustand.gewuenschteXfade,
    kurve: zustand.gewuenschteKurve, kurveWert: zustand.gewuenschterKurvenWert,
    cutIn: JSON.stringify(zustand.gewuenschteCutIn ?? null), hamster: zustand.gewuenschterHamster,
    masterGainDb: zustand.gewuenschtMasterDb, tempoBpm: zustand.tempoKopplungBpm, seqGainDb: zustand.seqGainDb, satt: zustand.seqSatt,
    cueMix: zustand.cueMix, cuePegelDb: zustand.cuePegelDb, boothPegelDb: zustand.boothPegelDb,
    seqStimmeGainDb: JSON.stringify(zustand.seqStimmeGainDb ?? null),
  };
}

let mischungNachHand = null;
let mischungNachHandStand = null;
let mischungNachHandTimer = 0;
function mischungWennHandFertig(m) {
  mischungNachHand = m;
  mischungNachHandStand = eigeneMischung();
  if (mischungNachHandTimer) return;
  const pruefe = () => {
    if (handAmRegler()) { mischungNachHandTimer = setTimeout(pruefe, NACHLAUF_MS); return; }
    mischungNachHandTimer = 0;
    const offen = mischungNachHand;
    const damals = mischungNachHandStand;
    mischungNachHand = null;
    mischungNachHandStand = null;
    if (!offen) return;
    const jetzt = eigeneMischung();
    const rest = { ...offen };
    const verstellt = Object.keys(jetzt).filter((feld) => !Object.is(jetzt[feld], damals?.[feld]));
    for (const feld of verstellt) delete rest[feld];
    // Die Form des Crossfaders gehört zusammen.
    if (verstellt.includes('kurve') || verstellt.includes('kurveWert')) {
      delete rest.kurve; delete rest.kurveWert; delete rest.kurveBild;
    }
    // Der Signalweg bekommt den ganzen bestätigten Stand der Engine; die Regler hier nur den Rest.
    signalweg?.mischung(offen);
    uebernimmMischung(rest, false);
    zustand.schmutzig = true;
  };
  mischungNachHandTimer = setTimeout(pruefe, NACHLAUF_MS);
}

let haeltSeqBpm = false;
el['seq-bpm']?.addEventListener('pointerdown', () => { haeltSeqBpm = true; });
for (const art of ['pointerup', 'pointercancel', 'blur']) {
  el['seq-bpm']?.addEventListener(art, () => { haeltSeqBpm = false; });
}

/**
 * Sieben Zeichen und kein Satz.
 *
 * `legacy: true` heisst: kein versiegeltes Runtimepaket, also auch kein
 * Quellcommit. Das ist eine eigene Auskunft und keine Null — genau dieser Fall
 * kann lange unbemerkt bleiben.
 */
async function holeLaufzeitstand() {
  const { daten, fehler } = await holeLaufzeit();
  uebernimmLaufzeit(daten, fehler);
  merkePaket(daten);
  if (!zustand.diagnoseLaeuft) {
    zustand.diagnoseText = '';
    zustand.diagnoseMeldung = '';
  }
  planeDateiAbgleich();
}

/**
 * `GET /laufzeit`, ohne etwas zu uebernehmen.
 * @returns {Promise<{daten: object|null, fehler: string}>}
 */
async function holeLaufzeit() {
  try {
    const antwort = await fetch('/laufzeit', { cache: 'no-store', signal: AbortSignal.timeout(10000) });
    if (!antwort.ok) throw new Error(`HTTP ${antwort.status}`);
    const daten = await antwort.json();
    if (!daten || typeof daten !== 'object') throw new Error('Antwort ist kein Objekt');
    return { daten, fehler: '' };
  } catch (fehler) {
    // Der Statuscode geht ins Laufprotokoll. Am Schirm bleibt die Zeile
    // weg: Eine geratene Angabe waere genau die Luege, die sie verhindern
    // soll.
    console.warn('Laufzeitstand nicht abrufbar:', fehler.message);
    return { daten: null, fehler: String(fehler?.message ?? fehler) };
  }
}

/** Uebernimmt eine Antwort von `/laufzeit` (oder ihr Ausbleiben) in den Zustand. */
function uebernimmLaufzeit(daten, fehler) {
  zustand.laufzeit = daten;
  zustand.laufzeitFehler = fehler;
  zustand.laufzeitStand = standKurz(daten);
  zustand.uiAbgleich = null;
  zustand.schmutzig = true;
}

/**
 * Welche Dateien der Oberflaeche diese Seite geladen hat — aus der
 * Resource-Timing-Liste des Browsers. Ein Beobachter und nicht nur ein Blick in
 * die Liste beim Pruefen: Die Liste haelt 250 Eintraege und nimmt danach nichts
 * mehr auf; ein Beobachter bekommt jeden, auch ein spaet nachgeladenes Modul.
 */
const geladeneUi = geladeneSammler(location.origin);
try {
  new PerformanceObserver((liste) => geladeneUi.merke(liste.getEntries()))
    .observe({ type: 'resource', buffered: true });
} catch {
  // Ohne Beobachter liest der Abgleich die Liste beim Pruefen selbst.
}

/** So lange wartet der Abgleich nach dem Verbinden: Sichtbares geht vor. */
const DATEI_ABGLEICH_VERZUG_MS = 4000;
let dateiAbgleichUhr = 0;
/** Zaehlt die Abgleiche; ein ueberholter schreibt nichts mehr. */
let dateiAbgleichLauf = 0;
/** Fuer welchen Prozess und welches Paket die Abweichung schon im Verlauf steht. */
let gemeldeteAbweichung = '';

/** Plant den Abgleich der geladenen Dateien — nur mit Paket, sonst gibt es nichts zu vergleichen. */
function planeDateiAbgleich() {
  clearTimeout(dateiAbgleichUhr);
  dateiAbgleichUhr = 0;
  if (!zustand.laufzeit?.runtimeManifest) return;
  dateiAbgleichUhr = setTimeout(() => {
    dateiAbgleichUhr = 0;
    void gleicheGeladeneAb();
  }, DATEI_ABGLEICH_VERZUG_MS);
}

/**
 * Holt eine Datei fuer den Abgleich: Status, Bytes und die Richtlinie einer
 * Seite (deren Nonce braucht `seiteZurueck`).
 */
async function holeDatei(url, cache) {
  const antwort = await fetch(url, { cache, mode: 'same-origin', signal: AbortSignal.timeout(10000) });
  const bytes = new Uint8Array(await antwort.arrayBuffer());
  return { status: antwort.status, bytes, csp: antwort.headers.get('content-security-policy') };
}

/**
 * SHA-256 jeder Datei, die diese Seite geladen hat, gegen das Manifest der
 * laufenden Engine. Nur vorhandene Cacheantworten werden gelesen. Die
 * HTML-Quelle und verworfene Cacheeintraege bleiben ausdruecklich unklar.
 *
 * @returns {Promise<{liste: Array<object>, ergebnis: object|null}|null>} null, wenn ueberholt
 */
async function gleicheGeladeneAb() {
  const laufzeit = zustand.laufzeit;
  dateiAbgleichLauf += 1;
  const lauf = dateiAbgleichLauf;
  try {
    geladeneUi.merke(performance.getEntriesByType('resource'));
  } catch {
    // Ohne Liste bleibt, was der Beobachter gesammelt hat.
  }
  const liste = await pruefeDateien({
    auftraege: geladeneUi.auftraege(location.href), holen: holeDatei, token: token(),
  });
  if (lauf !== dateiAbgleichLauf || zustand.laufzeit !== laufzeit) return null;
  const ergebnis = laufzeit?.runtimeManifest
    ? abgleich(manifestUiKarte(laufzeit.runtimeManifest), liste)
    : null;
  zustand.uiAbgleich = ergebnis;
  zustand.schmutzig = true;
  const schluessel = `${laufzeit?.pid ?? ''}|${laufzeit?.runtimeManifestPath ?? ''}`;
  if (abgleichAlarm(ergebnis) && gemeldeteAbweichung !== schluessel) {
    gemeldeteAbweichung = schluessel;
    notiere(`Dateiprüfung der Oberfläche: ${dateienKurz(ergebnis)}.`, 'schlecht');
  }
  return { liste, ergebnis };
}

/**
 * Legt Text in die Zwischenablage — erst ueber die Zwischenablage des
 * Browsers, und verweigert er sie, ueber ein verstecktes Textfeld und
 * `execCommand('copy')`. Gibt zurueck, ob es geklappt hat; ein `false` ist
 * eine Auskunft, kein Fehler.
 */
async function inZwischenablage(text) {
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
  }
  const feld = document.createElement('textarea');
  feld.className = 'stand-kopierfeld';
  feld.value = text;
  feld.setAttribute('readonly', '');
  feld.setAttribute('aria-hidden', 'true');
  document.body.append(feld);
  feld.select();
  let geklappt = false;
  try {
    geklappt = document.execCommand('copy');
  } catch {
    geklappt = false;
  }
  feld.remove();
  el['stand-kopieren']?.focus();
  return geklappt;
}

/** Oeffnet die Klappe und markiert den Text darin — Strg+C kopiert ihn dann. */
function markiereDiagnose() {
  const klappe = el['stand-klappe'];
  const feld = el['stand-diagnose'];
  if (!klappe || !feld) return;
  klappe.open = true;
  setzText(feld, zustand.diagnoseText);
  const bereich = document.createRange();
  bereich.selectNodeContents(feld);
  const auswahl = window.getSelection();
  auswahl?.removeAllRanges();
  auswahl?.addRange(bereich);
  feld.focus();
}

/**
 * Der Bericht hinter „Diagnose kopieren“: `/laufzeit` frisch, die geladenen
 * Dateien und jede Datei des Pakets gegen das Manifest, dazu Protokoll, Engine-Bau
 * und Verbindung. Mit `kopieren` geht der Text in die Zwischenablage; ohne steht
 * er nur in der Klappe.
 */
async function erstelleDiagnose(kopieren) {
  if (zustand.diagnoseLaeuft) return;
  zustand.diagnoseLaeuft = true;
  zustand.diagnoseMeldung = 'prüft die Dateien …';
  zustand.schmutzig = true;
  try {
    const { daten, fehler } = await holeLaufzeit();
    uebernimmLaufzeit(daten, fehler);
    const laufzeit = zustand.laufzeit;
    const geladen = await gleicheGeladeneAb();
    if (!geladen || zustand.laufzeit !== laufzeit) throw new Error('Verbindung während der Prüfung geändert; erneut kopieren');
    let paket = null;
    if (laufzeit?.runtimeManifest) {
      const karte = manifestUiKarte(laufzeit.runtimeManifest);
      const liste = await pruefeDateien({ auftraege: paketAuftraege(karte), holen: holeDatei, token: token() });
      paket = { liste, ergebnis: abgleich(karte, liste) };
    }
    if (zustand.laufzeit !== laufzeit) throw new Error('Verbindung während der Prüfung geändert; erneut kopieren');
    zustand.diagnoseText = diagnoseText({
      jetzt: new Date(),
      seite: location.href,
      browser: navigator.userAgent,
      laufzeit,
      laufzeitFehler: zustand.laufzeitFehler,
      uiProtokoll: PROTOKOLL_VERSION,
      verbindung: {
        zustand: zustand.verbindung,
        protokoll: zustand.protokollVersion,
        engineVersion: zustand.engineVersion,
        sitzung: zustand.sitzungsId,
        laeuftMs: zustand.uptimeMs,
      },
      geladen,
      paket,
    });
    if (!kopieren) {
      zustand.diagnoseMeldung = '';
      return;
    }
    const kopiert = await inZwischenablage(zustand.diagnoseText);
    zustand.diagnoseMeldung = kopiert
      ? 'Diagnose in der Zwischenablage'
      : 'Zwischenablage gesperrt — der Text ist unten markiert, Strg+C kopiert ihn';
    if (!kopiert) markiereDiagnose();
  } catch (fehler) {
    zustand.diagnoseMeldung = `Diagnose nicht erstellt: ${fehler?.message ?? fehler}`;
  } finally {
    zustand.diagnoseLaeuft = false;
    zustand.schmutzig = true;
  }
}

el['stand-kopieren']?.addEventListener('click', () => {
  void erstelleDiagnose(true);
});
// Wer die Klappe oeffnet, will den Text sehen — auch ohne zu kopieren.
el['stand-klappe']?.addEventListener('toggle', () => {
  if (el['stand-klappe'].open && !zustand.diagnoseText) void erstelleDiagnose(false);
});

// Welche Quelle wirklich klingt, sagt die Engine — die Oberflaeche raet es
// nicht. Audioclips bleiben im Arrangement stumm, weil der Callback dafuer keine
// PCM-Leihe bindet; genau das nennt die Zeile im Verlauf.
const QUELLENSATZ = {
  deckSequenzer: 'Muster des Decks',
  deckArrangement: 'Clips des Decks (Audio bleibt stumm)',
  globalSequencer: 'globaler Sequenzer',
  globalArrangement: 'globales Arrangement (Audio bleibt stumm)',
  aus: 'aus',
};

/** Wie lange eine Rueckfrage gilt, in Millisekunden. */
const DECK_RUECKFRAGE_MS = 5000;

// ── Bibliothek ───────────────────────────────────────────────────────

el['bib-scan']?.addEventListener('click', () => {
  const ordner = el['bib-ordner']?.value.trim();
  if (!ordner) {
    notiere('Kein Ordner angegeben', 'schlecht');
    el['bib-ordner']?.focus();
    return;
  }
  zustand.bibLiest = true;
  zustand.bibMeldung = 'liest ein … das kann bei einer grossen Sammlung dauern.';
  zustand.schmutzig = true;
  sende(libScan(neueId(), ordner), `Bibliothek: ${ordner} wird eingelesen`);
});

// Gewählt statt getippt: Der Ordner steht im Feld und wird gleich eingelesen.
if (el['bib-ordner-wahl']) ruesteDateiKnopf(el['bib-ordner-wahl'], {
  art: 'ordner',
  sagt: (satz) => { zustand.bibMeldung = satz; zustand.schmutzig = true; },
  nimm: ({ pfad }) => { el['bib-ordner'].value = pfad; el['bib-scan'].click(); },
});

// Aus dem Explorer in die Sammlung: Dateien und Ordner, alle in einem Durchgang.
if (el['bib-kasten']) nimmtDateien(el['bib-kasten'].closest('.bibliothek'), {
  sammelt: true,
  wort: () => 'In die Bibliothek',
  // Als Leiste am Fensterboden zeigt sie keine Liste (`bib-dock.js`): Dann leuchtet die Leiste.
  rahmen: (tafel) => [el['bib-kasten'], tafel].map((e) => e.getBoundingClientRect()).find((r) => r.height),
  nimm: () => async (pfade, uebrig) => {
    zustand.bibLiest = true;
    bibFaelltHerein = true;
    zustand.schmutzig = true;
    try { await liesEin(dateiUmgebung(), pfade); } finally { bibFaelltHerein = false; }
    if (uebrig) zustand.bibMeldung += `, ${uebrig} übersprungen`;
    bibZeigeNeue(pfade);
  },
});

/** Was eben hereinkam, steht danach markiert im Bild, wie Eingefügtes im Explorer: Gleich geht es damit weiter. */
function bibZeigeNeue(pfade) {
  // In der Leiste ist die Liste zu. Wo sie schon zu sehen ist, bleibt sie, wie sie ist.
  const kasten = el['bib-scroll'];
  if (!kasten.clientHeight) bibDockOeffnen();
  // Die Antwort auf das Einlesen trägt die ganze Sammlung; gesucht wird darin nichts mehr.
  if (el['bib-suche']) el['bib-suche'].value = '';
  if (el['bib-playlist']) el['bib-playlist'].value = '';
  stelleChipsNachSuche();
  // Ein Laufwerk endet schon auf den Strich, ein Ordner nicht.
  const ordner = pfade.map((p) => (p.endsWith('\\') ? p : `${p}\\`));
  const dabei = zustand.bibEintraege.map((e) => pfade.includes(e.pfad) || ordner.some((o) => e.pfad.startsWith(o)));
  const erste = dabei.indexOf(true);
  if (erste < 0) return;
  zustand.bibMarkiert.clear();
  zustand.bibEintraege.forEach((e, i) => { if (dabei[i]) zustand.bibMarkiert.add(e.pfad); });
  requestAnimationFrame(() => {
    zeichne(true);
    kasten.scrollTop = (erste + 0.5) * zeilenhoehe - kasten.clientHeight / 2;
  });
}

// Der Griff zur Ordnerzeile. Er schaltet nur die Marke; ob die Zeile steht,
// entscheidet `zeichneBibliothek` — dort ist sie auch ohne Griff offen, solange
// die Sammlung leer ist.
el['bib-ordner-griff']?.addEventListener('click', () => {
  bibOrdnerOffen = !bibOrdnerOffen;
  zustand.schmutzig = true;
  if (!bibOrdnerOffen) return;
  // Sofort zeigen und das Feld greifen: Wer „Ordner" drückt, will tippen.
  // Auf das nächste Bild zu warten hiesse, in ein Feld zu fokussieren, das
  // es noch nicht gibt.
  if (el['bib-ordnerzeile']) el['bib-ordnerzeile'].hidden = false;
  el['bib-ordner']?.focus();
});

// -- Filter-Chips -----------------------------------------------------
//
// Die Chips schreiben in dasselbe Suchfeld wie die Tippsyntax.

/** Welche Felder ein Chip bedient - alles andere im Feld bleibt unberuehrt. */
const CHIP_FELDER = ['bpm', 'key', '~key', 'rating', 'color'];

/** Zerlegt die Suchzeile in Feldausdruecke und freie Woerter. */
function zerlegeSuche(text) {
  const felder = new Map();
  const frei = [];
  for (const wort of suchwoerter(text)) {
    const trenner = wort.indexOf(':');
    const name = trenner > 0 ? wort.slice(0, trenner).toLowerCase() : '';
    if (trenner > 0 && CHIP_FELDER.includes(name) && wort.length > trenner + 1) {
      felder.set(name, wort.slice(trenner + 1));
    } else {
      frei.push(wort);
    }
  }
  return { felder, frei };
}

/** Baut aus freien Woertern und Feldern wieder eine Suchzeile. */
function baueSuche(frei, felder) {
  const teile = [...frei];
  for (const [name, wert] of felder) {
    if (wert) teile.push(`${name}:${wert}`);
  }
  return teile.join(' ');
}

/**
 * Liest die Chips und schreibt sie in die Suchzeile.
 *
 * Freie Woerter bleiben stehen - wer nach "sandstorm" sucht und dann den
 * BPM-Chip stellt, will beides.
 */
function chipsInDieSuche() {
  const feld = el['bib-suche'];
  if (!feld) return;
  const { frei, felder } = zerlegeSuche(feld.value);

  // BPM: zwei Zahlen ergeben einen Bereich, eine allein einen Vergleich.
  // `von` allein heisst "ab", `bis` allein heisst "bis" - nicht "genau".
  const von = el['bib-bpm-von']?.value.trim();
  const bis = el['bib-bpm-bis']?.value.trim();
  felder.delete('bpm');
  if (von && bis) felder.set('bpm', `${von}-${bis}`);
  else if (von) felder.set('bpm', `>=${von}`);
  else if (bis) felder.set('bpm', `<=${bis}`);

  // Tonart: der Haken schaltet zwischen `key:` und `~key:`.
  const lage = el['bib-key']?.value ?? '';
  const verwandt = el['bib-key-verwandt']?.checked ?? false;
  felder.delete('key');
  felder.delete('~key');
  if (lage) felder.set(verwandt ? '~key' : 'key', lage);

  const sterne = el['bib-rating']?.value ?? '';
  felder.delete('rating');
  // "0" heisst unbewertet und ist ein gueltiger Wert - deshalb auf leeren
  // String pruefen und nicht auf Wahrheitswert.
  if (sterne !== '') felder.set('rating', sterne === '0' ? '0' : `>=${sterne}`);

  const farbe = el['bib-farbfilter']?.value ?? '';
  felder.delete('color');
  if (farbe) felder.set('color', farbe);

  feld.value = baueSuche(frei, felder);
  filterAnZeigen();
  frageBibliothekAb();
}

/**
 * `data-filter-an` an der Filterleiste, solange ein Chip gesetzt ist: Daran zeigt der Stil den Knopf
 * „Filter weg“. Der Haken „verwandt“ allein filtert nichts und zählt darum nicht.
 */
function filterAnZeigen() {
  const leiste = document.querySelector('.bib-filter');
  if (!leiste) return;
  const an = ['bib-bpm-von', 'bib-bpm-bis', 'bib-key', 'bib-rating', 'bib-farbfilter']
    .some((name) => (el[name]?.value ?? '').trim() !== '');
  if (leiste.hasAttribute('data-filter-an') !== an) leiste.toggleAttribute('data-filter-an', an);
  for (const knopf of passtZuKnoepfe()) setzAttr(knopf, 'aria-pressed', String(passtZuGilt(knopf.dataset.deck)));
}

// ── „Passt zu A“
//
// Der Griff füllt dieselben Felder, die auch die Hand füllt; mehr Zustand gibt es nicht. Gedrückt ist er, solange die Felder
// sagen, was jetzt zum Deck passt: Nach einem anderen Tempo oder Titel geht er aus, und der nächste Klick sucht neu.

/** Das Deck des letzten Griffs: Passt dasselbe zu beiden, leuchtet nur seine Plakette. @type {string|null} */
let passtZu = null;
const passtZuKnoepfe = () => el['bib-passt-zu']?.querySelectorAll('button[data-deck]') ?? [];
const passtZuGilt = (deck, w = passtZuVon(deck)) => passtZu === deck && w !== null && el['bib-bpm-von']?.value === w.von
  && el['bib-bpm-bis']?.value === w.bis && el['bib-key']?.value === w.lage;

/** Was zu diesem Deck passt, nach dem, was man hört; null ohne Titel oder ohne belegtes Tempo. */
function passtZuVon(deck) {
  const d = zustand.decks.get(deck), t = zustand.tracks.get(deck);
  if (!d?.hatTrack || !deckRaster(t)) return null;
  return passtZuDeck({ bpm: d.effektiveBpm, camelot: t.analyse?.tonart?.camelot, pitchProzent: d.pitchProzent, keylock: d.keylock });
}

el['bib-passt-zu']?.addEventListener('click', (ereignis) => {
  const deck = ereignis.target.closest('button[data-deck]')?.dataset.deck;
  if (!deck) return;
  const jetzt = passtZuVon(deck);
  if (!jetzt) return;
  const neu = passtZuGilt(deck, jetzt) ? null : jetzt;
  passtZu = neu && deck;
  el['bib-bpm-von'].value = neu?.von ?? '';
  el['bib-bpm-bis'].value = neu?.bis ?? '';
  stelleWahl(el['bib-key'], neu?.lage ?? '');
  el['bib-key-verwandt'].checked = Boolean(neu?.lage);
  chipsInDieSuche();
});

/** Die Plaketten stehen nur da, wenn ihr Deck einen Titel mit Tempo hat. */
function zeichnePasstZu(bedienbar) {
  let eine = false;
  for (const knopf of passtZuKnoepfe()) {
    const w = passtZuVon(knopf.dataset.deck);
    eine ||= w !== null;
    zeigeWennNoetig(knopf, w !== null);
    setzAus(knopf, !bedienbar || zustand.bibLiest);
    if (!w) continue;
    setzAttr(knopf, 'aria-pressed', String(passtZuGilt(knopf.dataset.deck, w)));
    setzAttr(knopf, 'title', `Passt zu Deck ${knopf.dataset.deck.toUpperCase()}: ${w.von}–${w.bis} BPM${w.lage ? `, ${w.lage} und Nachbarn` : ''}`);
  }
  zeigeWennNoetig(el['bib-passt-zu'], eine);
}

/**
 * Die Gegenrichtung: stellt die Chips auf das, was in der Suchzeile steht.
 *
 * Damit luegt kein Chip, wenn jemand von Hand tippt. Was die Chips nicht
 * ausdruecken koennen (`bpm:>120` etwa), laesst sie leer - die Suchzeile
 * bleibt die Wahrheit, der Chip ist nur ihre bequeme Seite.
 */
function stelleChipsNachSuche() {
  const feld = el['bib-suche'];
  if (!feld) return;
  const { felder } = zerlegeSuche(feld.value);

  const bpm = felder.get('bpm') ?? '';
  let von = '';
  let bis = '';
  const bereich = /^(\d+(?:[.,]\d+)?)-(\d+(?:[.,]\d+)?)$/.exec(bpm);
  const abWert = /^>=(\d+(?:[.,]\d+)?)$/.exec(bpm);
  const bisWert = /^<=(\d+(?:[.,]\d+)?)$/.exec(bpm);
  if (bereich) { von = bereich[1]; bis = bereich[2]; }
  else if (abWert) { von = abWert[1]; }
  else if (bisWert) { bis = bisWert[1]; }
  if (el['bib-bpm-von']) el['bib-bpm-von'].value = von;
  if (el['bib-bpm-bis']) el['bib-bpm-bis'].value = bis;

  const genau = felder.get('key') ?? '';
  const nah = felder.get('~key') ?? '';
  if (el['bib-key']) el['bib-key'].value = (nah || genau).toUpperCase();
  if (el['bib-key-verwandt']) el['bib-key-verwandt'].checked = Boolean(nah);

  const rating = felder.get('rating') ?? '';
  const abSterne = /^>=([0-5])$/.exec(rating);
  if (el['bib-rating']) {
    el['bib-rating'].value = abSterne ? abSterne[1] : (rating === '0' ? '0' : '');
  }

  if (el['bib-farbfilter']) el['bib-farbfilter'].value = felder.get('color') ?? '';
  filterAnZeigen();
}

// Die 24 Camelot-Lagen einmal in die Auswahl: 1A bis 12A, dann 1B bis 12B -
// die Reihenfolge des Rades, nicht die des Alphabets.
if (el['bib-key']) {
  for (const spur of ['A', 'B']) {
    for (let zahl = 1; zahl <= 12; zahl++) {
      const opt = document.createElement('option');
      opt.value = `${zahl}${spur}`;
      opt.textContent = `${zahl}${spur}`;
      el['bib-key'].append(opt);
    }
  }
}

// Und die Farben - aus derselben Liste, die auch die Zeilen benutzen.
if (el['bib-farbfilter']) {
  for (const f of FARBEN) {
    const opt = document.createElement('option');
    opt.value = f;
    opt.textContent = f;
    el['bib-farbfilter'].append(opt);
  }
}

for (const name of ['bib-bpm-von', 'bib-bpm-bis', 'bib-key', 'bib-key-verwandt',
  'bib-rating', 'bib-farbfilter']) {
  // `change` und nicht `input`: Bei den Zahlenfeldern soll nicht nach jeder
  // getippten Ziffer eine Abfrage rausgehen - "12" auf dem Weg zu "120"
  // liefert nichts und flackert nur.
  el[name]?.addEventListener('change', chipsInDieSuche);
}

el['bib-filter-leeren']?.addEventListener('click', () => {
  for (const name of ['bib-bpm-von', 'bib-bpm-bis', 'bib-key', 'bib-rating', 'bib-farbfilter']) {
    if (el[name]) el[name].value = '';
  }
  if (el['bib-key-verwandt']) el['bib-key-verwandt'].checked = false;
  chipsInDieSuche();
  notiere('Filter zurückgesetzt');
});

// Die Suche ist entprellt: Bei jedem Tastendruck zu fragen hiesse, für
// „sandstorm" zehn Abfragen zu schicken, deren erste neun niemand sieht.
let suchtimer = 0;
el['bib-suche']?.addEventListener('input', () => {
  clearTimeout(suchtimer);
  suchtimer = setTimeout(() => {
    // Erst die Chips nachziehen, dann fragen: Sonst zeigt ein Chip etwas
    // anderes an, als gerade gesucht wird.
    stelleChipsNachSuche();
    frageBibliothekAb();
  }, 180);
});

el['bib-playlist']?.addEventListener('change', () => {
  frageBibliothekAb();
  // Der Name wandert ins Feld: Wer eine Playlist wählt, will sie meist ändern.
  if (el['bib-playlist-name'] && el['bib-playlist'].value) {
    el['bib-playlist-name'].value = el['bib-playlist'].value;
  }
  zustand.schmutzig = true;
});

// -- Einen Track auf ein Deck ziehen -----------------------
//
// Der haeufigere Weg: Der Track steht schon in der Bibliothek, er soll auf Deck B.

const ZIEH_SCHWELLE = 6;

/**
 * Pfad und Name werden beim Aufnehmen kopiert, nicht die Zeile gemerkt: Die
 * Trefferliste zeichnet virtualisiert, ihre Zeilen werden beim Rollen neu
 * gebaut. Ein Verweis darauf waere mitten im Ziehen ein anderer Track.
 *
 * @type {null | {zeiger: number, pfad: string, name: string, x0: number,
 * y0: number, laeuft: boolean, geist: HTMLElement | null,
 * ziel: HTMLElement | null}}
 */
let ziehVorgang = null;

let ziehEndeZeit = 0;

el['bib-liste']?.addEventListener('pointerdown', (ereignis) => {
  if (ereignis.button !== 0) return;
  const zeile = ereignis.target.closest?.('.bib-track');
  if (!zeile?.dataset.pfad) return;
  // Haken, Sterne, Farbwahl und die Deck-Knoepfe bedienen sich selbst.
  if (ereignis.target.closest('button, input, select, .bib-stern')) return;

  // Die Kennzahlen der Zeile mitnehmen. Sie stehen dort schon - BPM,
  // Tonart im Camelot-Rad, Dauer - und auf der Pinnwand sind sie der
  // Unterschied zwischen einer Zettelnotiz und einem Werkzeug: Was
  // zusammenpasst, sieht man an BPM und Tonart.
  const kennwert = (wahl) => zeile.querySelector(wahl)?.textContent?.trim() || '';

  ziehVorgang = {
    zeiger: ereignis.pointerId,
    pfad: zeile.dataset.pfad,
    name: zeile.querySelector('.bib-titel')?.textContent ?? zeile.dataset.pfad,
    bpm: kennwert('.bib-bpm'),
    tonart: kennwert('.bib-key'),
    dauer: kennwert('.bib-dauer'),
    x0: ereignis.clientX,
    y0: ereignis.clientY,
    laeuft: false,
    geist: null,
    ziel: null,
    aufWand: false,
  };
});

window.addEventListener('pointermove', (ereignis) => {
  const z = ziehVorgang;
  if (!z || ereignis.pointerId !== z.zeiger) return;

  if (!z.laeuft) {
    if (Math.hypot(ereignis.clientX - z.x0, ereignis.clientY - z.y0) < ZIEH_SCHWELLE) {
      return;
    }
    z.laeuft = true;
    z.geist = document.createElement('div');
    z.geist.className = 'zieh-geist';
    z.geist.textContent = z.name;
    // Fuer eine Vorlesung ist das Ziehbild Doppelung: Was geschehen ist,
    // sagt die Meldung am Ende.
    z.geist.setAttribute('aria-hidden', 'true');
    document.body.append(z.geist);
    document.body.classList.add('zieht');
  }

  z.geist.style.transform = `translate(${Math.round(ereignis.clientX) + 14}px, `
    + `${Math.round(ereignis.clientY) + 14}px)`;

  // Wer liegt unter dem Zeiger ganz oben? Nicht "welches Deck ueberschneidet sich
  // mit dem Punkt" - ein verdecktes Deck ist kein Ziel.
  const unterZeiger = document
    .elementFromPoint(ereignis.clientX, ereignis.clientY);
  const ziel = unterZeiger?.closest?.('.deck[data-deck]') ?? null;
  if (ziel !== z.ziel) {
    z.ziel?.classList.remove('deck-ziel');
    ziel?.classList.add('deck-ziel');
    z.ziel = ziel;
  }

  // Die Pinnwand ist das zweite Ziel. Dieselbe Geste, dieselbe Regel: Wer ganz
  // oben unter dem Zeiger liegt, zaehlt.
  const wand = pinnwand.element();
  const aufWand = !!wand && !!unterZeiger?.closest?.('.pin-flaeche');
  if (aufWand !== z.aufWand) {
    wand?.classList.toggle('pin-ziel', aufWand);
    z.aufWand = aufWand;
  }
});

window.addEventListener('pointerup', (ereignis) => {
  if (ziehVorgang && ereignis.pointerId === ziehVorgang.zeiger) {
    // Die Pinnwand zuerst: Sie und ein Deck koennen sich nicht
    // ueberlappen, aber die Reihenfolge soll trotzdem festliegen und
    // nicht davon abhaengen, was `elementFromPoint` gerade liefert.
    if (ziehVorgang.aufWand) {
      const fach = pinnwand.fachBei(ereignis.clientX, ereignis.clientY);
      const z = ziehVorgang;
      if (fach) {
        pinnwand.anheften(z.pfad, z.name, fach.x, fach.y,
          { bpm: z.bpm, tonart: z.tonart, dauer: z.dauer });
      }
      beendeZiehen(null);
      return;
    }
    beendeZiehen(ziehVorgang.ziel);
  }
});

// Verlaesst der Zeiger das Fenster oder nimmt das System ihn weg (Rollen mit
// dem Finger, Stiftwechsel), ist das ein Abbruch - kein Laden auf gut Glueck.
window.addEventListener('pointercancel', () => beendeZiehen(null));

// Esc bricht ab. Dieselbe Taste wie ueberall sonst in der Oberflaeche.
window.addEventListener('keydown', (ereignis) => {
  if (ereignis.key === 'Escape' && ziehVorgang?.laeuft) beendeZiehen(null);
});

/**
 * Losgelassen ausserhalb eines Decks geschieht nichts, und zwar wortlos:
 * Das verschwindende Ziehbild ist die Antwort. Eine Zeile im Verlauf fuer
 * jeden Fehlgriff waere Laerm.
 *
 * @param {HTMLElement | null} ziel
 */
function beendeZiehen(ziel) {
  const z = ziehVorgang;
  if (!z) return;
  ziehVorgang = null;
  z.geist?.remove();
  z.ziel?.classList.remove('deck-ziel');
  pinnwand.element()?.classList.remove('pin-ziel');
  document.body.classList.remove('zieht');
  if (!z.laeuft) return;
  ziehEndeZeit = performance.now();
  const deck = ziel?.dataset.deck;
  if (deck && deckGibtHer(deck, `laden ${z.pfad}`, 'noch einmal ablegen, um es zu ersetzen')) ladeInDeck(deck, z.pfad, z.name);
}

el['bib-liste']?.addEventListener('click', (ereignis) => {
  const zeile = ereignis.target.closest('.bib-track');
  if (!zeile) return;
  // Ein Klick, der aus einem Ziehen hervorgeht, ist keiner.
  if (performance.now() - ziehEndeZeit < 100) return;
  const pfad = zeile.dataset.pfad;

  const knopf = ereignis.target.closest('button[data-deck]');
  if (knopf) {
    // Das Laden dauert Sekunden. Ohne diese Zeile im Verlauf sieht es aus,
    // als sei der Klick ins Leere gegangen.
    const name = zeile.querySelector('.bib-titel')?.textContent ?? pfad, deck = knopf.dataset.deck;
    if (deckGibtHer(deck, `laden ${pfad}`, 'noch einmal klicken, um es zu ersetzen', knopf)) ladeInDeck(deck, pfad, name);
    return;
  }

  const stern = ereignis.target.closest('.bib-stern');
  if (stern) {
    const gewaehlt = Number(stern.dataset.sterne);
    const jetzt = zustand.bibEintraege.find((e) => e.pfad === pfad)?.bewertung ?? 0;
    // Derselbe Stern noch einmal nimmt die Bewertung weg.
    sende(libRate(neueId(), pfad, gewaehlt === jetzt ? 0 : gewaehlt), null);
    return;
  }

  // Der Farbpunkt öffnet die Palette; er markiert die Zeile nicht.
  const punkt = ereignis.target.closest('.bib-farbpunkt');
  if (punkt) {
    farbPaletteOeffnen(punkt, pfad);
    return;
  }

  // Der Messknopf misst genau diesen Titel.
  const messen = ereignis.target.closest('.bib-messen');
  if (messen) {
    if (messen.disabled || zustand.bibAnalyse?.laeuft) return;
    const name = zeile.querySelector('.bib-titel')?.textContent ?? pfad;
    if (sende(libAnalyse(neueId(), [pfad]), `${name}: Tempo und Tonart werden gemessen`)) {
      messen.disabled = true;
    }
    return;
  }

  // Den Haken bedient der Browser selbst — hier mitzuzählen hiesse doppelt.
  if (ereignis.target.closest('.bib-haken')) return;

  // Und dasselbe für jedes andere Bedienelement in der Zeile.
  //
  // Der `pointerdown`-Handler weiter oben schliesst `button, input, select`
  // ebenfalls aus.
  if (ereignis.target.closest('button, input, select, textarea, a')) return;
  markiereUm(pfad);
});

// Der Haken ist die Markierung, auch mit der Tastatur — ohne eigenen Code. Beim
// Rollen wird der Ausschnitt nachgezogen.
el['bib-scroll']?.addEventListener('scroll', () => zeichneSichtbareZeilen(), { passive: true });

// Wird der Kasten hoeher (Splitter gezogen, Zone aufgeklappt), passen mehr
// Zeilen hinein. Wird er schmaler oder breiter, kann der Zaehler seine Lage
// wechseln (rechts ueber dem Spaltenkopf oder eine eigene Zeile).
if (el['bib-scroll']) {
  new ResizeObserver(() => {
    zeichneSichtbareZeilen(true);
    bibStandAnordnen();
  }).observe(el['bib-scroll']);
}
// Der Zaehler steht in der Titelspalte: Wird sie schmaler oder breiter (andere
// Spalten im Ausschnitt), kann er seine Lage wechseln, ohne dass sich Text oder
// Fenster aendern.
const bibKopfTitel = el['bib-kasten']?.querySelector('.bib-kopf-titel');
if (bibKopfTitel) {
  new ResizeObserver(() => bibStandAnordnen()).observe(bibKopfTitel);
}

el['bib-liste']?.addEventListener('change', (ereignis) => {
  const haken = ereignis.target.closest?.('.bib-haken');
  const zeile = haken?.closest('.bib-track');
  if (zeile) markiereUm(zeile.dataset.pfad, haken.checked);
});

// ── Die eine Farbpalette der Bibliothek
//
// Escape und ein Klick daneben schließen, die Pfeile wandern, der Fokus geht an den Punkt zurück.
// Ausgeblendet wird mit `hidden` und `display: none` über das CSSOM — `[hidden]` verliert gegen jede
// Klassenregel mit `display`.
const farbPalette = (() => {
  const tafel = document.getElementById('tafel-bibliothek');
  if (!tafel) return null;
  const palette = document.createElement('div');
  palette.className = 'bib-palette';
  palette.setAttribute('role', 'group');
  palette.setAttribute('aria-label', 'Farbmarkierung');
  palette.hidden = true;
  palette.style.display = 'none';
  for (const f of ['', ...FARBEN]) {
    const knopf = document.createElement('button');
    knopf.type = 'button';
    knopf.dataset.farbe = f;
    knopf.setAttribute('aria-pressed', 'false');
    knopf.setAttribute('aria-label', `Farbmarkierung: ${f || 'ohne'}`);
    knopf.title = f || 'ohne';
    knopf.style.setProperty('--markierung', f ? `var(--mark-${f})` : 'transparent');
    if (!f) knopf.append(symbol('x', 12));
    palette.append(knopf);
  }
  tafel.append(palette);
  return palette;
})();
/** @type {{punkt: HTMLElement, pfad: string}|null} Wo die Palette gerade offen ist. */
let farbOffen = null;

/**
 * Öffnet die Palette am Punkt einer Zeile; ein zweiter Klick auf denselben Punkt schließt sie.
 * @param {HTMLElement} punkt
 * @param {string} pfad
 */
function farbPaletteOeffnen(punkt, pfad) {
  const palette = farbPalette;
  if (!palette || !pfad) return;
  if (farbOffen?.punkt === punkt) {
    farbPaletteSchliessen(true);
    return;
  }
  farbOffen?.punkt.setAttribute('aria-expanded', 'false');
  farbOffen = { punkt, pfad };
  const jetzt = punkt.dataset.farbe ?? '';
  for (const knopf of palette.querySelectorAll('button[data-farbe]')) {
    knopf.setAttribute('aria-pressed', String(knopf.dataset.farbe === jetzt));
  }
  palette.hidden = false;
  palette.style.display = '';
  palette.style.position = 'absolute';
  // Lage am Punkt, gerechnet gegen den Bezugskasten der Palette: darunter, wenn unten Platz ist,
  // sonst darüber; waagerecht mittig am Punkt und in den Kasten geklemmt.
  const bezug = palette.offsetParent ?? document.body;
  const b = bezug.getBoundingClientRect();
  const r = punkt.getBoundingClientRect();
  const breite = palette.offsetWidth;
  const hoehe = palette.offsetHeight;
  let links = r.left + r.width / 2 - b.left + bezug.scrollLeft - breite / 2;
  links = Math.max(4, Math.min(links, bezug.scrollLeft + bezug.clientWidth - breite - 4));
  let oben = r.bottom - b.top + bezug.scrollTop + 4;
  if (r.bottom + 4 + hoehe > window.innerHeight) oben = r.top - b.top + bezug.scrollTop - hoehe - 4;
  palette.style.left = `${Math.round(links)}px`;
  palette.style.top = `${Math.round(oben)}px`;
  punkt.setAttribute('aria-expanded', 'true');
  (palette.querySelector('button[aria-pressed="true"]') ?? palette.querySelector('button'))?.focus();
}

/** @param {boolean} fokusZurueck */
function farbPaletteSchliessen(fokusZurueck) {
  if (!farbPalette || !farbOffen) return;
  const { punkt } = farbOffen;
  farbOffen = null;
  farbPalette.hidden = true;
  farbPalette.style.display = 'none';
  punkt.setAttribute('aria-expanded', 'false');
  if (fokusZurueck && punkt.isConnected) punkt.focus();
}

farbPalette?.addEventListener('click', (ereignis) => {
  const knopf = ereignis.target.closest('button[data-farbe]');
  if (!knopf || !farbOffen) return;
  sende(libColor(neueId(), farbOffen.pfad, knopf.dataset.farbe || null), null);
  farbPaletteSchliessen(true);
});
farbPalette?.addEventListener('keydown', (ereignis) => {
  if (!farbOffen) return;
  if (ereignis.key === 'Escape') {
    ereignis.preventDefault();
    ereignis.stopPropagation();
    farbPaletteSchliessen(true);
    return;
  }
  const schritt = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[ereignis.key];
  if (schritt === undefined && ereignis.key !== 'Home' && ereignis.key !== 'End') return;
  ereignis.preventDefault();
  ereignis.stopPropagation();
  const knoepfe = [...farbPalette.querySelectorAll('button[data-farbe]')];
  const i = knoepfe.indexOf(/** @type {HTMLButtonElement} */ (document.activeElement));
  const n = ereignis.key === 'Home' ? 0
    : ereignis.key === 'End' ? knoepfe.length - 1
      : (Math.max(0, i) + schritt + knoepfe.length) % knoepfe.length;
  knoepfe[n]?.focus();
});
// Der Fokus verlässt die Palette (Tab) — dann ist sie zu, ohne den Fokus zurückzuholen.
farbPalette?.addEventListener('focusout', (ereignis) => {
  const nach = ereignis.relatedTarget;
  if (!farbOffen || (nach instanceof Node && (farbPalette.contains(nach) || farbOffen.punkt.contains(nach)))) return;
  if (nach) farbPaletteSchliessen(false);
});
// Ein Druck daneben schließt; der Punkt selbst schaltet im `click` um.
document.addEventListener('pointerdown', (ereignis) => {
  if (!farbOffen || !(ereignis.target instanceof Node)) return;
  if (farbPalette?.contains(ereignis.target) || farbOffen.punkt.contains(ereignis.target)) return;
  farbPaletteSchliessen(false);
}, true);
// Beim Rollen der Liste wandert der Punkt weg oder wird neu gebaut — die Palette geht zu.
el['bib-scroll']?.addEventListener('scroll', () => farbPaletteSchliessen(false), { passive: true });

/**
 * Sperrt die Messknöpfe der sichtbaren Zeilen, solange die Stapelanalyse läuft. Gerufen nur,
 * wenn `laeuft` wechselt — nie je Bild; neu gebaute Zeilen lesen den Stand selbst.
 */
function messKnoepfeStellen() {
  const aus = Boolean(zustand.bibAnalyse?.laeuft);
  for (const knopf of el['bib-liste']?.querySelectorAll('button.bib-messen') ?? []) setzAus(knopf, aus);
}

/** Setzt die Markierung eines Pfades — ohne zweites Argument kippt sie um. */
function markiereUm(pfad, an) {
  const soll = an ?? !zustand.bibMarkiert.has(pfad);
  if (soll) zustand.bibMarkiert.add(pfad);
  else zustand.bibMarkiert.delete(pfad);
  zustand.schmutzig = true;
}

el['bib-markierung-leeren']?.addEventListener('click', (ereignis) => {
  zustand.bibMarkiert.clear();
  zustand.schmutzig = true;
  // Wer ihn mit der Tastatur gedrückt hat (`detail` 0), stünde danach auf <body>;
  // die Suche ist der Ort, von dem aus es weitergeht. Ein Mausklick lässt den Fokus,
  // wo der Browser ihn hinlegt.
  if (ereignis.detail === 0) el['bib-suche']?.focus();
});

el['bib-playlist-uebernehmen']?.addEventListener('click', () => {
  // „Die angezeigten Treffer sind die Playlist" stimmt nur, solange sie vollständig
  // angezeigt werden.
  if (zustand.bibTreffer > zustand.bibEintraege.length) {
    notiere(
      `Die Playlist hat ${zustand.bibTreffer} Tracks, sichtbar sind `
        + `${zustand.bibEintraege.length}. Genauer suchen und in mehreren `
        + 'Schritten markieren — sonst ginge der Rest beim Speichern verloren.',
      'schlecht',
    );
    return;
  }
  for (const e of zustand.bibEintraege) zustand.bibMarkiert.add(e.pfad);
  zustand.schmutzig = true;
});

// Schlagworte auf alle markierten Tracks setzen.
//
// Auf die Markierung und nicht auf eine Zeile: Schlagworte vergibt man in Gruppen
// ("diese zwanzig sind Warmup"), nicht einzeln.
el['bib-tags-setzen']?.addEventListener('click', () => {
  const pfade = [...zustand.bibMarkiert];
  if (pfade.length === 0) {
    notiere('Nichts markiert — Schlagworte gehen auf die Markierung', 'schlecht');
    return;
  }
  const tags = tagsZerlegen(el['bib-tags']?.value ?? '');
  // Ein Befehl je Track: Die Engine kennt keinen Sammelbefehl, und einen
  // dafuer zu erfinden hiesse, die Fehlerbehandlung zu verdoppeln - was
  // passiert, wenn der siebte Pfad unbekannt ist?
  if (pfade.some((pfad) => typeof zustand.bibTagStaende.get(pfad) !== 'string')) {
    notiere('Schlagworte: Der gelesene Stand fehlt. Bibliothek wird neu abgefragt; danach erneut setzen.', 'schlecht');
    frageBibliothekAb();
    return;
  }
  for (const pfad of pfade) sende(libTags(neueId(), pfad, tags, zustand.bibTagStaende.get(pfad)), null);
  notiere(`Schlagwortänderung für ${pfade.length} Tracks angefordert`);
  // Die Antworten tragen die ungefilterte Liste; gleich noch einmal mit
  // Filter fragen (derselbe Grund wie beim Playlist-Speichern).
  frageBibliothekAb();
});

// Die gerade getippte Suche als Smart-Kiste merken.
el['bib-smart-speichern']?.addEventListener('click', () => {
  const name = el['bib-smart-name']?.value.trim();
  if (!name) {
    notiere('Kein Name für die Smart-Kiste angegeben', 'schlecht');
    el['bib-smart-name']?.focus();
    return;
  }
  const abfrage = (el['bib-suche']?.value ?? '').trim();
  if (!abfrage) {
    notiere('Die Suche ist leer — eine Kiste ohne Frage wäre alle Tracks', 'schlecht');
    el['bib-suche']?.focus();
    return;
  }
  sendeUndBestaetige(
    libSmart(neueId(), name, abfrage),
    `Smart-Kiste „${name}" merkt sich: ${abfrage}`,
  );
  if (el['bib-smart-name']) el['bib-smart-name'].value = '';
});

el['bib-playlist-speichern']?.addEventListener('click', () => {
  const name = el['bib-playlist-name']?.value.trim();
  if (!name) {
    notiere('Kein Playlist-Name angegeben', 'schlecht');
    el['bib-playlist-name']?.focus();
    return;
  }
  const pfade = [...zustand.bibMarkiert];
  // Schrumpft eine vorhandene Playlist, wird gefragt. Speichern unter einem
  // bekannten Namen ersetzt sie vollständig — und ein Name, den man eben
  // erst gewählt hat, steht schon im Feld.
  const vorhanden = zustand.bibPlaylists.find((p) => p.name === name);
  const erwartet = vorhanden?.stand ?? zustand.bibPlaylistNeuStand;
  if (typeof erwartet !== 'string') {
    notiere('Der Playliststand fehlt. Bibliothek wird neu abgefragt; danach erneut speichern.', 'schlecht');
    frageBibliothekAb();
    return;
  }
  if (vorhanden && vorhanden.anzahl > pfade.length && !bestaetigtesSchrumpfen(name, pfade.length)) {
    notiere(
      `„${name}" hat ${vorhanden.anzahl} Tracks, markiert sind ${pfade.length}. `
        + 'Noch einmal auf Speichern drücken, wenn die Playlist wirklich '
        + 'kleiner werden soll.',
      'schlecht',
    );
    return;
  }
  sendeUndBestaetige(
    libPlaylist(neueId(), name, pfade, erwartet),
    `Playlist „${name}" mit ${pfade.length} Tracks gespeichert`,
  );
  // Die Antwort der Engine kennt die eingestellte Suche nicht und trägt deshalb alle
  // Tracks.
  frageBibliothekAb();
});

/**
 * Kein Dialogfenster: Der zweite Druck auf denselben Knopf mit derselben
 * Absicht gilt als Ja. Eine andere Playlist oder eine andere Zahl fängt von
 * vorn an.
 */
let schrumpfWunsch = '';
function bestaetigtesSchrumpfen(name, anzahl) {
  const wunsch = `${name}/${anzahl}`;
  if (schrumpfWunsch === wunsch) {
    schrumpfWunsch = '';
    return true;
  }
  schrumpfWunsch = wunsch;
  return false;
}

// Cue gegen Master im Kopfhörer. Wie jeder Regler: Der Wert geht sofort raus, die
// Ablesung kommt aus dem eigenen Zustand — nicht aus dem Echo der Engine, das eine
// Blockperiode später käme.
el['cue-mix']?.addEventListener('input', () => {
  zustand.cueMix = Number(el['cue-mix'].value) / 1000;
  zustand.bedienung = true; // kein Vollbild je Zugschritt
  sende(setCueMix(neueId(), zustand.cueMix), null);
});

el['cue-pegel']?.addEventListener('input', () => {
  zustand.cuePegelDb = Number(el['cue-pegel'].value);
  zustand.bedienung = true; // kein Vollbild je Zugschritt
  sende(setCuePegel(neueId(), zustand.cuePegelDb), null);
});

// Der Booth-Pegel. Wie jeder Regler: Der Wert geht sofort raus, die Ablesung kommt
// aus dem eigenen Zustand.
el['booth-pegel']?.addEventListener('input', () => {
  zustand.boothPegelDb = Number(el['booth-pegel'].value);
  zustand.bedienung = true; // kein Vollbild je Zugschritt
  sende(setBoothPegel(neueId(), zustand.boothPegelDb), null);
});

// Native IDs sind die Auswahl; Anzeigenamen bleiben lesbare Beschriftungen.
//
// Der Rückweg einer Gerätewahl.
/** Je Liste: `{ vorher: {name, endpunktId}, nachher: {name, endpunktId}, anzeige }`. */
const geraeteRueckwege = new Map();
const LAEUFT_VORHER = {
  geraeteliste: () => zustand.geraet,
  'cue-geraeteliste': () => zustand.cueAktiv,
  'booth-geraeteliste': () => zustand.boothAktiv,
  'mic-geraeteliste': () => zustand.mic?.geraet,
};
/** Der Name der leeren Wahl je Liste, wie ihn die Liste selbst schreibt. */
const LEERE_WAHL = { geraeteliste: 'Standardgerät des Systems', 'cue-geraeteliste': 'kein Vorhören', 'booth-geraeteliste': 'kein Monitor', 'mic-geraeteliste': 'kein Eingang' };
for (const [listeKey, knopfKey, bau, wunsch, idKey, auftrag, wort] of [
  ['geraeteliste', 'geraet-uebernehmen', setDevice, 'geraetGewuenscht', 'geraetGewuenschtId', 'geraetWechselId', 'Hauptausgabe'],
  ['cue-geraeteliste', 'cue-uebernehmen', setCueDevice, 'cueGewuenscht', 'cueGewuenschtId', 'cueWechselId', 'Kopfhörer'],
  ['booth-geraeteliste', 'booth-uebernehmen', setBoothDevice, 'boothGewuenscht', 'boothGewuenschtId', 'boothWechselId', 'Booth'],
  ['mic-geraeteliste', 'mic-uebernehmen', setMicDevice, 'micGewuenscht', 'micGewuenschtId', 'micWechselId', 'Mikrofon'],
]) {
  el[listeKey]?.addEventListener('change', () => { zustand.schmutzig = true; });
  const zurueck = document.createElement('button');
  zurueck.type = 'button';
  zurueck.className = 'einst-vorgabe geraet-zurueck';
  zurueck.dataset.geraetZurueck = listeKey;
  zurueck.hidden = true;
  el[knopfKey]?.after(zurueck);
  el[knopfKey]?.addEventListener('click', () => {
    const wahl = geraeteWahl(el[listeKey]);
    if (!wahl) { notiere(wort + ': zuerst einen verfügbaren eindeutigen Endpunkt wählen', 'schlecht'); return; }
    const vorher = { name: zustand[wunsch] ?? '', endpunktId: zustand[idKey] ?? null };
    const anzeige = String(LAEUFT_VORHER[listeKey]?.() ?? '').trim() || vorher.name || LEERE_WAHL[listeKey];
    const id = neueId();
    zustand[auftrag] = id; zustand[wunsch] = wahl.name; zustand[idKey] = wahl.endpunktId;
    sendeUndBestaetige(bau(id, wahl.name, wahl.endpunktId), wort + ': Geräteauftrag bestätigt');
    if (vorher.name !== wahl.name || (vorher.endpunktId ?? null) !== (wahl.endpunktId ?? null)) {
      geraeteRueckwege.set(listeKey, { vorher, nachher: { name: wahl.name, endpunktId: wahl.endpunktId ?? null }, anzeige });
    }
    zustand.schmutzig = true;
  });
  zurueck.addEventListener('click', () => {
    const r = geraeteRueckwege.get(listeKey);
    if (!r) return;
    geraeteRueckwege.delete(listeKey);
    const id = neueId();
    zustand[auftrag] = id; zustand[wunsch] = r.vorher.name; zustand[idKey] = r.vorher.endpunktId;
    sendeUndBestaetige(bau(id, r.vorher.name, r.vorher.endpunktId), wort + ': zurück zu „' + r.anzeige + '“');
    zeichneGeraeteRueckweg(listeKey);
    zustand.schmutzig = true;
  });
}

/**
 * Zeigt „Zurück zu …“, solange die eigene neue Wahl steht. Wählt jemand anderes (eine zweite Oberfläche,
 * die Engine nach einer Absage), ist der Knopf verborgen.
 *
 * Verborgen, nicht verworfen: Während eines Wechsels läuft der neue Stream schon, bevor die Engine den Wunsch
 * gemerkt hat („Zustand im neuen Stream angewendet“ vor „gewechselt und gemerkt“ im Log), und eine
 * `einstellungen`-Antwort aus diesem Fenster trägt noch den alten Wunsch.
 */
function zeichneGeraeteRueckweg(listeKey) {
  const knopf = document.querySelector(`[data-geraet-zurueck="${listeKey}"]`);
  if (!knopf) return;
  const r = geraeteRueckwege.get(listeKey);
  const [wunsch, idKey] = {
    geraeteliste: ['geraetGewuenscht', 'geraetGewuenschtId'], 'cue-geraeteliste': ['cueGewuenscht', 'cueGewuenschtId'],
    'booth-geraeteliste': ['boothGewuenscht', 'boothGewuenschtId'], 'mic-geraeteliste': ['micGewuenscht', 'micGewuenschtId'],
  }[listeKey];
  const steht = Boolean(r) && (zustand[wunsch] ?? '') === r.nachher.name
    && (!r.nachher.endpunktId || !zustand[idKey] || zustand[idKey] === r.nachher.endpunktId);
  const text = steht ? 'Zurück zu „' + r.anzeige + '“' : '';
  if (knopf.textContent !== text) knopf.textContent = text;
  if (knopf.hidden !== !steht) knopf.hidden = !steht;
  knopf.disabled = !steht || zustand.verbindung !== Zustand.VERBUNDEN;
}

// -- Audio-Clips auf den Sequenzer-Stimmen -----------------
//
// Ein Clip klingt statt der gebauten Stimme, ausgeloest von denselben Schritten.

/** Der Rest wird gesagt, nicht gebaut. */
const SAMPLE_LISTE_MAX = 200;

/** Welche Zeile die Wahl gerade betrifft, oder `null`. */
let sampleZiel = null;

/**
 * Statt einer Zeile ein Gerät, das eine Aufnahme sucht: Es bekommt `{ pfad, name, bpm }` und lädt sie selbst. Dann stehen über
 * der Bibliothek die eigenen Aufnahmen, die jüngste zuerst.
 */
let sampleFuer = null;
let sampleAufnahmen = [];
/** Die im Schnitt geformten Stimmen, die jüngste zuerst. */
let sampleStimmen = [];

/** Die letzte Antwort der Bibliothek auf den Suchtext. */
let sampleTreffer = null;

/** So viele eigene Aufnahmen stehen über der Bibliothek; die Suche findet auch ältere. */
const SAMPLE_AUFNAHMEN_MAX = 8;

let sampleHer = null;

/**
 * Die Nummer des eigenen `seqClip`, auf dessen Antwort die Wahl wartet, oder
 * `null`.
 */
let sampleAuftrag = null;

/**
 * Die Ids der eigenen Bibliotheksabfragen.
 */
const sampleAbfragen = new Set();

/** Zeitgeber des Suchfeldes — eine Abfrage je Tippause, nicht je Zeichen. */
let sampleSuchLauf = 0;

const sampleWahl = document.createElement('div');
sampleWahl.className = 'seq-sample-wahl seq-sample-wahl-zu';
sampleWahl.id = 'seq-sample-wahl';
sampleWahl.setAttribute('role', 'dialog');
sampleWahl.setAttribute('aria-labelledby', 'seq-sample-titel');

const sampleTitel = document.createElement('h4');
sampleTitel.className = 'seq-sample-titel';
sampleTitel.id = 'seq-sample-titel';
sampleTitel.textContent = 'Sample';

const sampleZu = document.createElement('button');
sampleZu.type = 'button';
sampleZu.className = 'seq-sample-zu';
sampleZu.id = 'seq-sample-zu';
sampleZu.textContent = 'Schliessen';

const sampleKopf = document.createElement('div');
sampleKopf.className = 'seq-sample-kopf';
sampleKopf.append(sampleTitel, sampleZu);

const sampleSuche = document.createElement('input');
sampleSuche.type = 'search';
sampleSuche.id = 'seq-sample-suche';
sampleSuche.className = 'seq-sample-suche';
sampleSuche.placeholder = 'In der ganzen Bibliothek suchen …';
sampleSuche.autocomplete = 'off';
sampleSuche.spellcheck = false;
sampleSuche.setAttribute('aria-label', 'Sample suchen');

const sampleStand = document.createElement('p');
sampleStand.className = 'seq-sample-stand';
sampleStand.id = 'seq-sample-stand';
sampleStand.setAttribute('role', 'status');

const sampleListe = document.createElement('div');
sampleListe.className = 'seq-sample-liste';
sampleListe.id = 'seq-sample-liste';
sampleListe.setAttribute('aria-label', 'Treffer');

const sampleAbnehmen = document.createElement('button');
sampleAbnehmen.type = 'button';
sampleAbnehmen.className = 'knopf knopf-still knopf-schmal seq-sample-abnehmen';
sampleAbnehmen.id = 'seq-sample-abnehmen';
sampleAbnehmen.textContent = 'Sample abnehmen';
sampleAbnehmen.title = 'Nimmt den Clip von dieser Spur — sie klingt wieder gebaut.';

/** Eine Datei vom Rechner, auch wenn die Bibliothek sie nicht kennt. */
const sampleDatei = document.createElement('button');
sampleDatei.type = 'button';
sampleDatei.className = 'knopf knopf-still knopf-schmal';
sampleDatei.id = 'seq-sample-datei';
sampleDatei.append(symbol('ordner', 14), 'Datei öffnen …');
ruesteDateiKnopf(sampleDatei, {
  sagt: (satz) => { if (satz) sampleStand.textContent = satz; else zeichneSampleListe(); },
  nimm: ({ pfad, name, eigene }) => nimmSample(pfad, name, 0, eigene),
  ziel: () => sampleFuer ?? sampleZiel,
});
// Hierher gezogen gilt eine Datei demselben Ziel.
nimmtDateien(sampleWahl, {
  wort: () => 'Diese Datei nehmen',
  nimm() { const her = sampleFuer ?? sampleZiel; return ({ pfad, name, eigene }) => { if ((sampleFuer ?? sampleZiel) === her) nimmSample(pfad, name, 0, eigene); }; },
});
/** Solange das Dateifenster offen steht, ist das Pult frei, und die Wahl wartet, auch wenn man daneben klickt. */
const sampleWartet = () => sampleDatei.hasAttribute('aria-disabled');

const sampleFuss = document.createElement('div');
sampleFuss.className = 'seq-sample-fuss';
sampleFuss.append(sampleDatei, sampleAbnehmen);

sampleWahl.append(sampleKopf, sampleSuche, sampleStand, sampleListe, sampleFuss);
// An den `body` und nicht in die Karte: Ein frei liegendes Panel darf eine
// `transform` tragen, und die macht aus jedem `position: fixed` darin ein
// Kind ihres eigenen Kastens — das Fenster säße dann irgendwo.
document.body.append(sampleWahl);

/** Reinhören in den Zeilen der Wahl; es endet mit dem Fenster. */
let sampleHoerZeilen = [];
const sampleHoeren = ruesteDateiHoeren({
  studio: true,
  geaendert: () => {
    if (!sampleWahlOffen()) return;
    for (const zeige of sampleHoerZeilen) zeige();
    if (sampleHoeren.satz()) sampleStand.textContent = sampleHoeren.satz();
  },
});

/** Ob die Wahl gerade offen ist. */
function sampleWahlOffen() {
  return sampleZiel !== null || sampleFuer !== null;
}

/**
 * Oeffnet die Wahl an einer Zeile.
 *
 * @param {number} nr Zeilennummer, 0-basiert
 */
function oeffneSampleWahl(nr, knopf = sampleKnoepfe[nr] ?? null) {
  const stimme = SEQ_STIMMEN[nr];
  if (!stimme) return;
  sampleZiel = nr;
  sampleFuer = null;
  zeigeSampleWahl(knopf, `Sample für ${nr + 1} · ${stimme.name}`);
}

/** Dieselbe Wahl für ein Gerät im Studio (`aufnahmewahl.js`). Ein zweiter Klick auf denselben Knopf schließt sie. */
function oeffneSampleWahlFuer({ knopf, titel, waehle }) {
  if (sampleFuer && sampleHer === knopf) { schliesseSampleWahl(); return; }
  sampleZiel = null;
  sampleFuer = waehle;
  zeigeSampleWahl(knopf, titel);
  fetch(`/aufnahmen?token=${encodeURIComponent(token())}`, { cache: 'no-store' }).then((r) => (r.ok ? r.json() : null)).then((daten) => {
    if (sampleFuer !== waehle) return;
    sampleAufnahmen = Array.isArray(daten?.aufnahmen) ? daten.aufnahmen.filter((e) => e?.pfad) : [];
    sampleStimmen = Array.isArray(daten?.stimmen) ? daten.stimmen.filter((e) => e?.pfad) : [];
    zeichneSampleListe();
  }).catch(() => { /* ohne eigene Aufnahmen bleibt die Bibliothek */ });
}
setzeAufnahmewahl(oeffneSampleWahlFuer);

function zeigeSampleWahl(knopf, titel) {
  sampleAuftrag = null;
  sampleHer = knopf;
  sampleTreffer = null;
  sampleAufnahmen = [];
  sampleStimmen = [];
  sampleTitel.textContent = titel;
  // Abnehmen gilt der Spur einer Zeile; ein Gerät wechselt nur seine Aufnahme.
  sampleAbnehmen.style.display = sampleFuer ? 'none' : '';
  sampleSuche.value = '';
  sampleListe.replaceChildren();
  sampleStand.textContent = 'Bibliothek wird abgefragt …';
  sampleWahl.classList.remove('seq-sample-wahl-zu');
  setzeSampleWahlOrt();
  zeichneSampleAbnehmen();
  frageSamplesAb();
  sampleSuche.focus();
}

/** Schliesst die Wahl und gibt den Fokus dorthin zurueck, wo er herkam. */
function schliesseSampleWahl() {
  if (!sampleWahlOffen()) return;
  sampleHoeren.halt();
  sampleZiel = null;
  sampleFuer = null;
  sampleAuftrag = null;
  sampleWahl.classList.add('seq-sample-wahl-zu');
  clearTimeout(sampleSuchLauf);
  if (sampleHer && document.contains(sampleHer)) sampleHer.focus();
  sampleHer = null;
}

/**
 * Legt das Fenster an seinen Knopf.
 *
 * Gerechnet und nicht ueber ein Stylesheet: Wohin es gehoert, weiss erst der
 * Klick. CSSOM statt eines `style`-Attributs im Quelltext — die Richtlinie der
 * Seite verbietet Inline-Stile, prueft aber nicht, was das Skript am
 * `style`-Objekt setzt.
 */
function setzeSampleWahlOrt() {
  const knopf = sampleHer;
  if (!knopf) return;
  const r = knopf.getBoundingClientRect();
  if (!r.width) return; // Der Knopf ist weg (anderer Reiter): Die Wahl bleibt, wo sie ist.
  const breite = sampleWahl.offsetWidth || 320;
  const hoehe = sampleWahl.offsetHeight || 360;
  const rand = 8;
  let links = r.right + rand;
  if (links + breite > window.innerWidth - rand) links = r.left - breite - rand;
  if (links < rand) links = rand;
  let oben = r.top;
  if (oben + hoehe > window.innerHeight - rand) oben = window.innerHeight - hoehe - rand;
  if (oben < rand) oben = rand;
  sampleWahl.style.left = `${Math.round(links)}px`;
  sampleWahl.style.top = `${Math.round(oben)}px`;
}

/** Fragt die Bibliothek mit dem eigenen Suchtext ab. */
function frageSamplesAb() {
  if (!sampleWahlOffen()) return;
  const id = neueId();
  sampleAbfragen.add(id);
  // Die Ids sammeln sich nicht an: Was nach zwanzig Fragen noch offen ist,
  // bekommt keine Antwort mehr.
  if (sampleAbfragen.size > 20) {
    const alt = sampleAbfragen.values().next().value;
    sampleAbfragen.delete(alt);
  }
  sende(
    libList(id, sampleSuche.value, null, bibSortierung.nach, bibSortierung.absteigend),
    null,
  );
}

/**
 * Nimmt die Antwort auf eine eigene Abfrage entgegen.
 *
 * @returns {boolean} ob die Antwort hierher gehoerte
 */
function nimmSampleTreffer(ereignis) {
  if (!sampleAbfragen.has(ereignis.id)) return false;
  sampleAbfragen.delete(ereignis.id);
  if (!sampleWahlOffen()) return true;
  sampleTreffer = ereignis;
  zeichneSampleListe();
  return true;
}

/** Die Treffer der Bibliothek, bei einem Gerät darüber die eigenen Aufnahmen. */
function zeichneSampleListe() {
  const eintraege = sampleTreffer?.eintraege ?? [];
  const treffer = sampleTreffer?.treffer ?? eintraege.length;
  const gezeigt = eintraege.slice(0, SAMPLE_LISTE_MAX);
  sampleHoerZeilen = [];
  const zeile = (e, wort, bpm, eigene = false) => {
    const k = document.createElement('button');
    k.type = 'button';
    k.className = 'seq-sample-treffer';
    k.textContent = wort;
    k.title = e.pfad;
    k.addEventListener('click', () => nimmSample(e.pfad, wort, bpm, eigene));
    const { knopf, zeige } = hoerKnopf(sampleHoeren, { pfad: e.pfad, name: wort, dauerS: Number(e.dauerS) || undefined }, 'seq-sample-hoeren');
    sampleHoerZeilen.push(zeige);
    const reihe = document.createElement('div');
    reihe.className = 'seq-sample-reihe';
    reihe.append(knopf, k);
    return reihe;
  };
  const kopf = (wort) => Object.assign(document.createElement('span'), { className: 'seq-sample-stand', textContent: wort });
  const passende = (liste) => liste.filter((e) => aufnahmePasst(e.name, sampleSuche.value)).slice(0, SAMPLE_AUFNAHMEN_MAX);
  const eigene = passende(sampleAufnahmen), stimmen = passende(sampleStimmen), oben = eigene.length + stimmen.length;
  sampleListe.replaceChildren(
    ...(eigene.length ? [kopf('Eigene Aufnahmen'), ...eigene.map((e) => zeile(e, aufnahmeTitel(e.name), 0, true))] : []),
    ...(stimmen.length ? [kopf('Geformte Stimmen'), ...stimmen.map((e) => zeile(e, aufnahmeTitel(e.name), 0, true))] : []),
    ...(oben && gezeigt.length ? [kopf('Bibliothek')] : []),
    ...gezeigt.map((e) => zeile(e, e.titel || e.name || e.pfad, Number(e.bpm) || 0)),
  );
  if (!sampleTreffer) {
    sampleStand.textContent = 'Bibliothek wird abgefragt …';
  } else if (treffer === 0 && oben) {
    sampleStand.textContent = oben === 1 ? '1 Treffer' : `${oben} Treffer`;
  } else if (treffer === 0) {
    sampleStand.textContent = sampleSuche.value
      ? 'Kein Treffer. Anders suchen.'
      : 'Die Bibliothek ist leer. Unten eine Datei öffnen oder am Pult einen Ordner einlesen.';
  } else if (treffer > gezeigt.length) {
    sampleStand.textContent =
      `${gezeigt.length} von ${treffer} Treffern — genauer suchen zeigt den Rest.`;
  } else {
    sampleStand.textContent = treffer === 1 ? '1 Treffer' : `${treffer} Treffer`;
  }
  // Noch einmal platzieren. Beim Öffnen ist die Liste leer und das Fenster 158 px
  // hoch; mit sechzehn Treffern wird es 384.
  setzeSampleWahlOrt();
}

/** Gibt eine Datei dorthin, wofür die Wahl offen ist: auf die Spur oder an das Gerät. */
function nimmSample(pfad, name, bpm = 0, eigene = false) {
  if (!sampleFuer) { legeSampleAuf(pfad, name); return; }
  const waehle = sampleFuer;
  schliesseSampleWahl();
  waehle({ pfad, name, bpm, eigene });
}

const sampleAuflegen = ruesteSampleAuflegen({ sende: sendeUndBestaetige, sichern: () => seqArbeitsplatz?.klangGeaendert() });

/** Legt eine Datei aus dem Explorer auf eine Spur: erfüllt, sobald sie dort klingt; eine Absage der Engine wird zum Fehler. */
const legeDateiAuf = (nr, { pfad, name }) => new Promise((gut, schlecht) => {
  const stimme = SEQ_STIMMEN[nr], danach = (absage) => (absage === null ? gut() : schlecht(Error(absage)));
  if (sampleAuflegen.lege(stimme.wert, pfad, `Clip „${name}" liegt auf ${nr + 1} · ${stimme.name}`, danach) === null) schlecht(Error('Keine Verbindung zur Engine.'));
});

/** Legt eine Datei auf die Zeile, an der die Wahl haengt. */
function legeSampleAuf(pfad, name) {
  const nr = sampleZiel;
  const stimme = nr === null ? null : SEQ_STIMMEN[nr];
  if (!stimme || !pfad) return;
  // Dekodieren dauert - dieselbe Meldung wie beim Deck, aus demselben Grund:
  // Ohne sie sieht der Klick wirkungslos aus.
  const id = sampleAuflegen.lege(stimme.wert, pfad, `Clip „${name}" liegt auf ${nr + 1} · ${stimme.name}`);
  if (id === null) return;
  // Die Wahl bleibt offen, bis die Engine antwortet (`sampleAuftrag`).
  sampleAuftrag = id;
  sampleStand.textContent = `„${name}“ wird aufgelegt …`;
}

/**
 * Die Antwort der Engine auf den eigenen `seqClip`: Bei `ok` schliesst die
 * Wahl, bei einer Absage steht der Satz der Engine im Statusfeld des Fensters
 * (`role="status"`), und die Wahl bleibt offen für eine andere Datei.
 *
 * @param {{id?: number, message?: string}} ereignis
 * @param {boolean} abgesagt
 */
function nimmSampleAntwort(ereignis, abgesagt) {
  if (sampleAuftrag === null || ereignis.id !== sampleAuftrag) return;
  sampleAuftrag = null;
  if (!abgesagt) { schliesseSampleWahl(); return; }
  if (sampleWahlOffen()) sampleStand.textContent = `Nicht aufgelegt: ${ereignis.message ?? 'ohne Angabe'}`;
}

/** Schaltet „abnehmen" scharf, wenn auf der Zeile auch etwas liegt. */
function zeichneSampleAbnehmen() {
  const nr = sampleZiel;
  if (nr === null) return;
  sampleAbnehmen.disabled = !seqMaskBit(zustand.sequenzer, 'clips', nr);
}

sampleZu.addEventListener('click', () => schliesseSampleWahl());

sampleAbnehmen.addEventListener('click', () => {
  const nr = sampleZiel;
  const stimme = nr === null ? null : SEQ_STIMMEN[nr];
  if (!stimme) return;
  sampleAuflegen.lege(stimme.wert, null, `${nr + 1} · ${stimme.name} klingt wieder gebaut`);
  schliesseSampleWahl();
});

// Eine Abfrage je Tippause. Ohne den Zeitgeber schickte jedes Zeichen eine
// eigene, und die Antworten kaemen in beliebiger Reihenfolge zurueck.
sampleSuche.addEventListener('input', () => {
  clearTimeout(sampleSuchLauf);
  sampleSuchLauf = setTimeout(frageSamplesAb, 250);
});

// Enter im Suchfeld fragt sofort — wer getippt hat, will nicht warten.
sampleSuche.addEventListener('keydown', (e) => {
  if (e.key === 'Enter') {
    e.preventDefault();
    clearTimeout(sampleSuchLauf);
    frageSamplesAb();
  }
});

// Escape schliesst, ein Klick daneben auch. Beide in der Erfassungsphase
// nicht noetig: Das Fenster liegt am `body`, also kommt jeder Klick
// ausserhalb ohnehin bis hierher.
document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape' && sampleWahlOffen()) {
    e.preventDefault();
    schliesseSampleWahl();
  }
});

document.addEventListener('pointerdown', (e) => {
  if (!sampleWahlOffen() || sampleWartet()) return;
  const ziel = e.target;
  if (!(ziel instanceof Node)) return;
  if (sampleWahl.contains(ziel)) return;
  // Der eigene Knopf schliesst ueber seinen `click` selbst — sonst
  // schloesse der `pointerdown` und der `click` oeffnete gleich wieder.
  if (ziel instanceof Element && ziel.closest('[data-rolle="seq-sample"]')) return;
  schliesseSampleWahl();
});

/**
 * Rollt oder wächst etwas, wandert der Knopf — und das Fenster mit ihm.
 *
 * Geschlossen wird erst, wenn der Anker ganz aus dem Bild ist — dann hat
 * das Fenster keinen Bezugspunkt mehr.
 */
function fuehreSampleWahlNach(ereignis) {
  if (!sampleWahlOffen() || sampleWartet()) return;
  // In der Erfassungsphase gehört, weil `scroll` nicht aufsteigt — sonst
  // käme das Rollen einer Tafel hier nie an. Der Preis: Auch das Rollen
  // der eigenen Trefferliste landet hier, und das darf nichts auslösen.
  const ziel = ereignis && ereignis.target;
  if (ziel instanceof Node && sampleWahl.contains(ziel)) return;
  const knopf = sampleHer;
  if (!knopf || !document.contains(knopf)) {
    schliesseSampleWahl();
    return;
  }
  const r = knopf.getBoundingClientRect();
  if (r.width === 0 || r.bottom < 0 || r.top > window.innerHeight) {
    schliesseSampleWahl();
    return;
  }
  setzeSampleWahlOrt();
}

window.addEventListener('resize', fuehreSampleWahlNach);
window.addEventListener('scroll', fuehreSampleWahlNach, true);

/**
 * Beschriftet den Sample-Knopf einer Spur und setzt den Vermerk „stumm".
 *
 * Die Quelle ist der Statusbericht — die Maske aus dem Callback und die Namen
 * daneben.
 *
 * @param {number} nr
 * @param {boolean} bedienbar
 */
function zeichneSampleKnopf(nr, bedienbar) {
  const knopf = sampleKnoepfe[nr];
  setzAus(knopf, !bedienbar);
  const traegt = seqMaskBit(zustand.sequenzer, 'clips', nr);
  const text = traegt ? (zustand.sequenzer?.clipNamen?.[nr] || 'Clip') : SAMPLE_RUHE;
  if (knopf.textContent !== text) knopf.textContent = text;
  setzAttr(knopf, 'title', traegt
    ? `„${text}" klingt statt der gebauten Stimme. Klick: andere Datei oder abnehmen.`
    : 'Eine Datei aus der Bibliothek auf diese Spur legen.');
  setzDaten(knopf, 'traegt', String(traegt));
  // Ohne diese Zeile behauptete die Oberflaeche weiter „stumm" ueber einer Spur, die
  // klingt.
  const still = (zustand.sequenzer?.klaenge?.[nr] ?? klangVorgabe(nr)) === 'stumm';
  stummVermerke[nr]?.classList.toggle('seq-stumm-an', !traegt && still);
}

/**
 * Macht aus einem Knopf einen, der einmal nachfragt.
 *
 * Kein Dialogfenster: Der Knopf fragt selbst und fällt nach vier Sekunden in
 * seinen Ruhezustand zurück. Ein Fehlklick soll keine Playlist mit
 * zweihundert Tracks kosten, aber auch nicht den Ablauf anhalten.
 *
 * @param {HTMLButtonElement|null|undefined} knopf
 * @param {() => void} tuEs
 */
/** So lange nimmt „Wirklich?“ keine Antwort an: länger als ein Doppelklick (Windows: höchstens 500 ms in der Vorgabe). */
const NACHFRAGE_RUHE_MS = 600;
function fragtEinmalNach(knopf, tuEs) {
  if (!knopf) return;
  const ruhe = knopf.textContent;
  let zeitgeber = 0;
  let gefragtUm = 0;
  const zurueck = () => {
    clearTimeout(zeitgeber);
    knopf.textContent = ruhe;
    delete knopf.dataset.fragt;
  };
  knopf.addEventListener('click', (e) => {
    if (knopf.dataset.fragt === 'true') {
      // Der zweite Schlag eines Doppelklicks ist keine Antwort. Jeder zu frühe Druck beginnt die Ruhe neu: Eine gehaltene
      // Eingabetaste drückt immer weiter und ist kein Ja.
      if (e.timeStamp - gefragtUm < NACHFRAGE_RUHE_MS) { gefragtUm = e.timeStamp; return; }
      zurueck();
      tuEs();
      return;
    }
    gefragtUm = e.timeStamp;
    knopf.dataset.fragt = 'true';
    knopf.textContent = 'Wirklich?';
    zeitgeber = setTimeout(zurueck, 4000);
  });
  knopf.addEventListener('blur', zurueck);
}

// Aufräumen zählt zuerst: Was wegkäme und was bleibt, steht vor dem Klick da.
el['bib-aufraeumen']?.addEventListener('click', () => {
  sende(libClean(neueId(), 'zaehlen'), 'Bibliothek: prüfe, welche Dateien es noch gibt …');
});

fragtEinmalNach(el['bib-playlist-loeschen'], () => {
  const name = el['bib-playlist']?.value;
  if (!name) return;
  const erwartet = zustand.bibPlaylists.find((p) => p.name === name)?.stand;
  if (typeof erwartet !== 'string') {
    notiere('Der Playliststand fehlt. Bibliothek wird neu abgefragt; danach erneut löschen.', 'schlecht');
    frageBibliothekAb();
    return;
  }
  // Eine leere Pfadliste nimmt die Playlist weg.
  sendeUndBestaetige(libPlaylist(neueId(), name, [], erwartet), `Playlist „${name}" gelöscht`);
  if (el['bib-playlist']) el['bib-playlist'].value = '';
  frageBibliothekAb();
});

fragtEinmalNach(el['bib-smart-loeschen'], () => {
  const name = el['bib-smart-name']?.value.trim();
  if (!name) return;
  // Eine leere Abfrage nimmt die Kiste weg.
  sendeUndBestaetige(libSmart(neueId(), name, ''), `Smart-Kiste „${name}" gelöscht`);
  if (el['bib-smart-name']) el['bib-smart-name'].value = '';
});

/**
 * Die Geräte-Lampe in der Kopfleiste.
 *
 * Bei einem Ausfall steht sie bernstein da, der Punkt blinkt: „Gerät weg —
 * Neuaufbau …".
 */
const ENTWARNUNG_MS = 8000;

function zeichneGeraetelampe(audio) {
  const lampe = el['geraet-lampe'];
  if (!lampe) return;
  const stand = audio?.neuaufbau;
  const laeuft = stand?.laeuft ?? false;
  const grund = stand?.letzterGrund ?? null;
  const seit = stand?.seitMs ?? 0;
  // Ohne je einen Ausfall gibt es nichts zu sagen. `grund` und nicht
  // `seitMs`: Der Zeitgeber läuft ab dem Start der Engine, der Grund erst
  // ab dem ersten Verlust.
  const entwarnung = !laeuft && grund !== null && seit < ENTWARNUNG_MS;
  // Springt ein anderes Gerät für das gewählte ein, bleibt das stehen, bis es zurück ist.
  const ersatz = laeuft ? null : stand?.wunschFehlt ?? null;

  zeigeWennNoetig(lampe, laeuft || entwarnung || !!ersatz);
  if (lampe.hidden) {
    neuaufbauLiefZuletzt = laeuft;
    return;
  }

  setzDaten(lampe, 'lage', laeuft ? 'weg' : ersatz ? 'ersatz' : 'zurueck');
  setzAttr(lampe, 'title', ersatz ? `Der Ton geht zurück auf ${ersatz}, sobald es wieder da ist und nichts läuft.` : '');
  const text = el['geraet-lampe-text'];
  if (text) {
    if (ersatz) {
      const [hier, dort] = geraetPaar(stand.geraet, ersatz);
      setzText(text, `Ton auf ${hier}, ${dort} fehlt`);
    } else if (!laeuft) {
      setzText(text, 'Gerät zurück');
    } else {
      const versuche = stand?.versuche ?? 0;
      const was = grund ?? 'Gerät weg';
      setzText(text,
        versuche > 0
          ? `${was} — Neuaufbau, Versuch ${versuche + 1}`
          : `${was} — Neuaufbau …`);
    }
  }

  // Und in den Verlauf, an der Flanke. Die Technik-Tafel ist im Betrieb
  // zugeklappt; `notiere('schlecht')` zählt dort die Marke am Reiter hoch,
  // damit der Ausfall auch nachträglich auffindbar ist.
  if (laeuft && !neuaufbauLiefZuletzt) {
    notiere(`Audio: ${grund ?? 'Gerät weg'} — Neuaufbau läuft`, 'schlecht');
  } else if (!laeuft && neuaufbauLiefZuletzt) {
    // Ob auch das Stück wieder läuft, weiß die Lampe nicht.
    notiere(`Audio: ${stand?.geraet ? `Ton jetzt auf ${stand.geraet}` : 'Gerät zurück'}`, 'gut');
  }
  neuaufbauLiefZuletzt = laeuft;
}

/**
 * Zeichnet die Geräteauswahl.
 *
 * Die Liste wird nur bei echter Änderung neu gebaut.
 */
let gezeichneteCueGeraete = -1;
/** Dasselbe für die Booth-Liste — sie hat ihren eigenen Stand. */
let gezeichneteBoothGeraete = -1;
/**
 * Und für die Mikrofonliste.
 *
 * Ein eigener Stand, der an `micGeraeteStand` hängt und nicht an
 * `geraeteStand`: `micGeraete` sind die Aufnahme-Endpunkte, `geraete` die
 * Ausgänge. Die beiden Listen vermischen sich nie — ein Ausgabegerät, als
 * Eingang aufgemacht, liefert unter WASAPI das Loopback der Anlage, und das
 * ist kein Mikrofon.
 */
let gezeichneteMicGeraete = -1;

function zeichneGeraetewahl(bedienbar) {
  const liste = el['geraeteliste'];
  if (!liste) return;

  liste.disabled = !bedienbar;
  if (el['geraet-uebernehmen']) el['geraet-uebernehmen'].disabled = !bedienbar;

  if (zustand.geraeteStand !== gezeichneteGeraete) {
    gezeichneteGeraete = zustand.geraeteStand;
    const eintraege = [
      Object.assign(document.createElement('option'), {
        value: '',
        textContent: 'Standardgerät des Systems',
      }),
    ];
    for (const g of zustand.geraete) {
      const teile = [];
      if (g.standard) teile.push('Standard');
      if (g.abtastrate) teile.push(`${(g.abtastrate / 1000).toFixed(1).replace('.', ',')} kHz`);
      if (g.kanaele) teile.push(g.kanaele === 1 ? 'mono' : `${g.kanaele} Kanäle`);
      if (!g.nutzbar) teile.push('kein f32, nicht nutzbar');
      const option = Object.assign(document.createElement('option'), {
        value: geraeteSchluessel(g),
        textContent: teile.length ? `${g.name} (${teile.join(', ')})` : g.name,
      });
      // Nicht nutzbare Geräte bleiben sichtbar, aber unwählbar: Wer sein
      // Interface sucht und es gar nicht findet, sucht den Fehler an der
      // falschen Stelle.
      option.disabled = !g.nutzbar;
      kennzeichneGeraeteOption(option, g, zustand.geraete);
        eintraege.push(option);
    }
    liste.replaceChildren(...eintraege);
    stelleGeraeteWunsch(liste, zustand.geraete, zustand.geraetGewuenscht, zustand.geraetGewuenschtId);
  }

  // Warnen, wenn das laufende Gerät nicht das eingestellte ist.
  const warnung = el['geraet-warnung'];
  if (warnung) {
    const wunsch = zustand.geraetGewuenscht;
    const abweichung = zustand.geraetGewuenschtId
      ? zustand.geraetGewuenschtId !== zustand.geraeteprofil?.endpunktId
      : Boolean(wunsch) && wunsch !== zustand.geraet && zustand.geraete.length > 0;
    warnung.hidden = !abweichung;
    if (abweichung) {
      warnung.textContent =
        `Eingestellt ist „${wunsch}", es läuft aber „${zustand.geraet ?? 'nichts'}".`;
    }
  }
  if (el['geraet-uebernehmen'] && liste?.selectedOptions[0]?.disabled) el['geraet-uebernehmen'].disabled = true;
  // Die Zeile „Haupt“ der Signalwege: Lampe und Gerätename statt einer Karte aus Text. Die Lage liest den
  // Statusbericht — dieselbe Rechnung wie die Kachel der Einstellungsseite.
  zeichneWeg(technikWege.ausgabe, wegBild('ausgabe', geraeteLage('ausgabe', geraeteAuszug(warnung && !warnung.hidden ? warnung.textContent : ''))));
  zeichneEndpunktProfil(liste, { name: zustand.geraetGewuenscht, id: zustand.geraetGewuenschtId, aktiv: zustand.geraet, profil: zustand.geraeteprofil, gemeldet: zustand.geraeteAnschlussGemeldet?.haupt, verbunden: zustand.verbindung === Zustand.VERBUNDEN });
}

/**
 * Zeichnet die Wahl des Cue-Geräts und die vier Zahlen daneben.
 *
 * Dieselbe Geräteliste wie oben — es sind dieselben Geräte. Der Unterschied steckt
 * in der Beschriftung: Das Gerät, das gerade die Anlage spielt, bekommt
 * dazugeschrieben, was seine Wahl bedeutet — „Kanal 3/4" bei vier Kanälen, sonst
 * „nur 2 Kanäle".
 *
 * @param {boolean} bedienbar
 */
function zeichneCuewahl(bedienbar) {
  const liste = el['cue-geraeteliste'];
  if (liste) {
    liste.disabled = !bedienbar;
    if (el['cue-uebernehmen']) el['cue-uebernehmen'].disabled = !bedienbar;

    if (zustand.geraeteStand !== gezeichneteCueGeraete) {
      gezeichneteCueGeraete = zustand.geraeteStand;
      const eintraege = [
        Object.assign(document.createElement('option'), {
          value: '',
          // Ohne Gedankenstrich: Ein Strich in einer Option sieht aus wie ein fehlender Wert (`probe-platzhalter`).
          textContent: 'kein Vorhören',
        }),
      ];
      for (const g of zustand.geraete) {
        const teile = [];
        if (gleicherEndpunkt(g, zustand.geraeteprofil, zustand.geraet, zustand.geraete)) {
          teile.push(zustand.geraeteKanaele >= 4
            ? 'dieses Gerät, Kanal 3/4'
            : `nur ${zustand.geraeteKanaele} Kanäle, geht nicht`);
        }
        if (g.abtastrate) teile.push(`${(g.abtastrate / 1000).toFixed(1).replace('.', ',')} kHz`);
        if (!g.nutzbar) teile.push('kein f32, nicht nutzbar');
        const option = Object.assign(document.createElement('option'), {
          value: geraeteSchluessel(g),
          textContent: teile.length ? `${g.name} (${teile.join(', ')})` : g.name,
        });
        // Sichtbar, aber unwählbar — wie oben: Wer sein Interface sucht und
        // es gar nicht findet, sucht den Fehler an der falschen Stelle.
        option.disabled = !g.nutzbar
          || (gleicherEndpunkt(g, zustand.geraeteprofil, zustand.geraet, zustand.geraete) && zustand.geraeteKanaele < 4);
        kennzeichneGeraeteOption(option, g, zustand.geraete);
        eintraege.push(option);
      }
      liste.replaceChildren(...eintraege);
      stelleGeraeteWunsch(liste, zustand.geraete, zustand.cueGewuenscht, zustand.cueGewuenschtId);
    }
  }

  // Ein wortloses „geht nicht" wäre auf einer Bühne dasselbe wie ein Defekt.
  const warnung = el['cue-warnung'];
  if (warnung) {
    warnung.hidden = !zustand.cueFehler;
    if (zustand.cueFehler) warnung.textContent = zustand.cueFehler;
  }

  // Kurze Worte: Die lange Fassung steht im `title` — die Kachel trägt das Wort, der
  // Zeiger die Erklärung.
  const wege = {
    aus: 'aus',
    kanal34: 'Kanal 3/4',
    zweiterStream: '2. Stream',
  };
  const wegLang = {
    aus: 'Kein Kopfhörerweg — kein Vorhören möglich',
    kanal34: 'Kanal 3 und 4 desselben Streams — eine Uhr, keine Zusatzlatenz',
    zweiterStream: 'Ein zweiter Stream auf einem eigenen Gerät — zwei Uhren, daher die Zähler',
  };
  // Nur bei Änderung schreiben: Jede Zuweisung an `textContent` ersetzt den Textknoten, auch bei gleichem Wort.
  if (el['cue-weg']) {
    setzText(el['cue-weg'], wege[zustand.cueWeg] ?? '—');
    setzAttr(el['cue-weg'], 'title', wegLang[zustand.cueWeg] ?? '');
  }
  if (el['cue-latenz']) {
    // Ohne Weg keine Zahl. Eine Latenz von 0 ms gibt es nicht, und sie zu
    // behaupten wäre schlimmer als zu schweigen — dieselbe Regel wie beim
    // Ausgabegerät.
    setzText(el['cue-latenz'], zustand.cueLatenzMs > 0
      ? `${zahl(zustand.cueLatenzMs, 1)} ms`
      : '—');
  }
  const unter = zustand.cue?.unterlauf ?? 0;
  const ueber = zustand.cue?.ueberlauf ?? 0;
  if (el['cue-unterlauf']) {
    setzText(el['cue-unterlauf'], zustand.cue ? String(unter) : '—');
    el['cue-unterlauf'].classList.toggle('schlecht', unter > 0);
  }
  if (el['cue-ueberlauf']) {
    setzText(el['cue-ueberlauf'], zustand.cue ? String(ueber) : '—');
    el['cue-ueberlauf'].classList.toggle('schlecht', ueber > 0);
  }
  // Ohne `schlecht`, und das ist der Punkt: Der Ausgleich steigt im normalen
  // Betrieb stetig - zwei Uhren driften nun einmal. Rot ist er nie; rot sind die
  // beiden daneben, wenn er nicht gereicht hat.
  if (el['cue-ausgleich']) {
    setzText(el['cue-ausgleich'], zustand.cue
      ? String(zustand.cue.ausgleich ?? 0)
      : '—');
  }
  // Die Bluetooth-Warnung. 60 ms ist die Schwelle, ab der ein Kopfhörer hörbar
  // hinter der Anlage herläuft; ein Funkkopfhörer liegt bei 100 bis 250 ms.
  const lw = el['cue-latenz-warnung'];
  if (lw) {
    const viel = zustand.cueWeg !== 'aus' && zustand.cueLatenzMs > 60;
    lw.hidden = !viel;
    if (viel) {
      lw.textContent = `Der Kopfhörer läuft ${zahl(zustand.cueLatenzMs, 0)} ms `
        + 'hinter der Anlage her. Bei einem Funkkopfhörer ist das normal '
        + '(100–250 ms) und nicht abzustellen — zum Beatmatchen ein Kabel nehmen.';
    }
  }
  if (el['cue-uebernehmen'] && liste?.selectedOptions[0]?.disabled) el['cue-uebernehmen'].disabled = true;
  // Viel Latenz ist eine Warnung, kein Normalbetrieb: Der Satz steht in `#cue-latenz-warnung` in
  // derselben Zeile, die Lampe sagt es dazu. Die Lage liest den Statusbericht: dessen `cue.fehler` ist
  // der Grund von jetzt.
  zeichneWeg(technikWege.cue, wegBild('cue', geraeteLage('cue', geraeteAuszug(lw && !lw.hidden ? lw.textContent : ''))));
  zeichneEndpunktProfil(liste, { name: zustand.cueGewuenscht, id: zustand.cueGewuenschtId, aktiv: zustand.cueAktiv, profil: zustand.cueProfil, weg: zustand.cueWeg, gemeldet: zustand.geraeteAnschlussGemeldet?.cue, verbunden: zustand.verbindung === Zustand.VERBUNDEN });
}

/**
 * Zeichnet die Wahl des Booth-Geräts und die vier Zahlen daneben.
 *
 * Wort für Wort dieselbe Bauart wie `zeichneCuewahl` darüber — es ist dieselbe
 * Mechanik. Der eine Unterschied steht in der Beschriftung: Das Gerät, das gerade
 * die Anlage spielt, braucht sechs Kanäle statt vier, denn Kanal 3/4 gehört
 * dem Kopfhörer.
 *
 * @param {boolean} bedienbar
 */
function zeichneBoothwahl(bedienbar) {
  const liste = el['booth-geraeteliste'];
  if (liste) {
    liste.disabled = !bedienbar;
    if (el['booth-uebernehmen']) el['booth-uebernehmen'].disabled = !bedienbar;

    if (zustand.geraeteStand !== gezeichneteBoothGeraete) {
      gezeichneteBoothGeraete = zustand.geraeteStand;
      const eintraege = [
        Object.assign(document.createElement('option'), {
          value: '',
          textContent: 'kein Monitor',
        }),
      ];
      for (const g of zustand.geraete) {
        const teile = [];
        if (gleicherEndpunkt(g, zustand.geraeteprofil, zustand.geraet, zustand.geraete)) {
          teile.push(zustand.geraeteKanaele >= 6
            ? 'dieses Gerät, Kanal 5/6'
            : `nur ${zustand.geraeteKanaele} Kanäle, geht nicht`);
        }
        if (g.abtastrate) teile.push(`${(g.abtastrate / 1000).toFixed(1).replace('.', ',')} kHz`);
        if (!g.nutzbar) teile.push('kein f32, nicht nutzbar');
        const option = Object.assign(document.createElement('option'), {
          value: geraeteSchluessel(g),
          textContent: teile.length ? `${g.name} (${teile.join(', ')})` : g.name,
        });
        option.disabled = !g.nutzbar
          || (gleicherEndpunkt(g, zustand.geraeteprofil, zustand.geraet, zustand.geraete) && zustand.geraeteKanaele < 6);
        kennzeichneGeraeteOption(option, g, zustand.geraete);
        eintraege.push(option);
      }
      liste.replaceChildren(...eintraege);
      stelleGeraeteWunsch(liste, zustand.geraete, zustand.boothGewuenscht, zustand.boothGewuenschtId);
    }
  }

  const warnung = el['booth-warnung'];
  if (warnung) {
    warnung.hidden = !zustand.boothFehler;
    if (zustand.boothFehler) warnung.textContent = zustand.boothFehler;
  }

  // Kurze Worte in der Kachel, die lange Fassung im `title` — dieselbe Aufteilung
  // wie beim Cue, und aus demselben Grund.
  const wege = {
    aus: 'aus',
    kanal56: 'Kanal 5/6',
    zweiterStream: 'eigener Stream',
  };
  const wegLang = {
    aus: 'Kein Booth-Weg — kein Monitorausgang',
    kanal56: 'Kanal 5 und 6 desselben Streams — eine Uhr, keine Zusatzlatenz',
    zweiterStream: 'Ein eigener Stream auf einem eigenen Gerät — zwei Uhren, daher die Zähler',
  };
  if (el['booth-weg']) {
    // Nur bei Aenderung, wie beim Kopfhoererweg.
    setzText(el['booth-weg'], wege[zustand.boothWeg] ?? '—');
    setzAttr(el['booth-weg'], 'title', wegLang[zustand.boothWeg] ?? '');
  }
  if (el['booth-latenz']) {
    // Ohne Weg keine Zahl. Eine Latenz von 0 ms gibt es nicht, und sie zu
    // behaupten wäre schlimmer als zu schweigen.
    setzText(el['booth-latenz'], zustand.boothLatenzMs > 0
      ? `${zahl(zustand.boothLatenzMs, 1)} ms`
      : '—');
  }
  const unter = zustand.booth?.unterlauf ?? 0;
  const ueber = zustand.booth?.ueberlauf ?? 0;
  if (el['booth-unterlauf']) {
    setzText(el['booth-unterlauf'], zustand.booth ? String(unter) : '—');
    el['booth-unterlauf'].classList.toggle('schlecht', unter > 0);
  }
  if (el['booth-ueberlauf']) {
    setzText(el['booth-ueberlauf'], zustand.booth ? String(ueber) : '—');
    el['booth-ueberlauf'].classList.toggle('schlecht', ueber > 0);
  }
  // Derselbe Zaehler wie beim Cue daneben, aus eigenem Ring.
  if (el['booth-ausgleich']) {
    setzText(el['booth-ausgleich'], zustand.booth
      ? String(zustand.booth.ausgleich ?? 0)
      : '—');
  }
  if (el['booth-uebernehmen'] && liste?.selectedOptions[0]?.disabled) el['booth-uebernehmen'].disabled = true;
  zeichneWeg(technikWege.booth, wegBild('booth', geraeteLage('booth', geraeteAuszug())));
  zeichneEndpunktProfil(liste, { name: zustand.boothGewuenscht, id: zustand.boothGewuenschtId, aktiv: zustand.boothAktiv, profil: zustand.boothProfil, weg: zustand.boothWeg, gemeldet: zustand.geraeteAnschlussGemeldet?.booth, verbunden: zustand.verbindung === Zustand.VERBUNDEN });
}

/**
 * Zeichnet die drei Aufnahmequellen und den Eingangspegel.
 *
 * Vorgabe ist Master. „Mikrofon" und „beides" öffnen das Mikrofon mit dem
 * Klick; gesperrt sind sie nur, wenn es keines gibt, und dann steht der Grund als
 * Satz darunter: Ein gesperrter Knopf ist nicht mit der Tastatur erreichbar, und
 * ein `title`, den niemand aufklappen kann, erklärt nichts.
 *
 * @param {boolean} bedienbar
 * @param {boolean} recLaeuft
 */
function zeichneAufnahmequelle(bedienbar, recLaeuft) {
  const micDa = Boolean(zustand.mic?.aktiv);
  const lage = rekorder.quelleLage();
  // Läuft eine Aufnahme, zeigt die Leiste, woraus sie wirklich kommt: Kopf und Studio nehmen auf, was man hört, gleich was hier gewählt ist.
  const laufend = zustand.audio?.aufnahmeQuelle;
  const gezeigt = [Aufnahmequelle.MASTER, Aufnahmequelle.MIKROFON, Aufnahmequelle.BEIDES].includes(laufend) ? laufend : zustand.recQuelle;

  const knoepfe = [
    ['rec-quelle-master', 'rec-quelle-master-feld', Aufnahmequelle.MASTER, true],
    ['rec-quelle-mikrofon', 'rec-quelle-mikrofon-feld', Aufnahmequelle.MIKROFON, lage.mikrofon],
    ['rec-quelle-beides', 'rec-quelle-beides-feld', Aufnahmequelle.BEIDES, lage.mikrofon],
  ];
  // Warum ein Knopf gesperrt ist, steht als Satz unter der Reihe — nicht in
  // einem `title`.
  //
  // `aria-describedby` und nicht `aria-label`.
  const hinweis = lage.satz;

  for (const [knopfId, feldId, wert, moeglich] of knoepfe) {
    const knopf = el[knopfId];
    if (knopf) {
      // Während der Aufnahme steht die Quelle fest: Sie zu wechseln hiesse,
      // mitten im Take die Dateien zu tauschen.
      knopf.disabled = !bedienbar || recLaeuft || !moeglich || rekorder.baut() || rekorder.wartet();
      knopf.checked = gezeigt === wert;
      // Beschrieben wird nur, was auch dasteht: Ohne Satz kein Verweis —
      // ein `aria-describedby` auf einen leeren Absatz liest nichts vor
      // und lässt die Sprachausgabe ins Leere greifen.
      if (hinweis) knopf.setAttribute('aria-describedby', 'rec-quelle-grund');
      else knopf.removeAttribute('aria-describedby');
    }
    const feld = el[feldId];
    if (feld) feld.removeAttribute('title');
  }

  if (el['rec-quelle-grund']) {
    if (el['rec-quelle-grund'].hidden !== !hinweis) el['rec-quelle-grund'].hidden = !hinweis;
    setzText(el['rec-quelle-grund'], hinweis);
  }

  // Der Pegel läuft, sobald ein Mikrofon gewählt ist — nicht erst bei
  // laufender Aufnahme. Sein Zweck ist das Einpegeln vor dem Take.
  if (el['mic-pegel-block']) el['mic-pegel-block'].hidden = !micDa;
  mikroAnzeige.aktualisiere(micDa ? zustand.mic?.pegel : null);

  // ── Mithören
  //
  // Der Block erscheint mit dem Mikrofon und verschwindet mit ihm: Schalter für
  // einen Weg, den es nicht gibt, sind ein leeres Versprechen.
  if (el['mic-mithoeren-block']) el['mic-mithoeren-block'].hidden = !micDa;
  const mithoerFehler = zustand.mic?.mithoerenFehler ?? '';
  for (const [id, an] of [
    ['mic-mithoeren-anlage', zustand.mic?.mithoerenAnlage ?? false],
    ['mic-mithoeren-kopfhoerer', zustand.mic?.mithoerenKopfhoerer ?? false],
  ]) {
    const schalter = el[id];
    if (!schalter) continue;
    // Gesperrt, solange die Raten nicht zusammenpassen: Ein Griff, der nur
    // eine Absage holen kann, gehört gesperrt (dieselbe Regel wie bei der
    // Gerätewahl während einer Mikrofonaufnahme).
    schalter.disabled = !bedienbar || !micDa || Boolean(mithoerFehler);
    schalter.checked = an;
    if (mithoerFehler) schalter.setAttribute('aria-describedby', 'mic-mithoeren-warnung');
    else schalter.removeAttribute('aria-describedby');
  }
  if (el['mic-mithoeren-db']) {
    el['mic-mithoeren-db'].disabled = !bedienbar || !micDa || Boolean(mithoerFehler);
    // Nur setzen, wenn niemand daran zieht — sonst reisst der Bericht den
    // Regler unter der Hand weg.
    if (!haeltRegler && !istGehalten(el['mic-mithoeren-db']) && zustand.mic) {
      const db = zustand.mic.mithoerenDb ?? -6;
      el['mic-mithoeren-db'].value = String(db);
      if (el['mic-mithoeren-db-wert']) {
        setzText(el['mic-mithoeren-db-wert'], dezibel(db));
      }
    }
  }
  if (el['mic-mithoeren-warnung']) {
    el['mic-mithoeren-warnung'].hidden = !mithoerFehler;
    el['mic-mithoeren-warnung'].textContent = mithoerFehler;
  }
}

/**
 * Zeichnet die Wahl des Mikrofons und die fünf Zahlen daneben.
 *
 * Zwei Quellen, und das ist der eine Unterschied zu Cue und Booth. Die Liste
 * und der gespeicherte Wunsch kommen aus `einstellungen`; alles Laufende — Gerät,
 * Rate, Kanalzahl, Latenz, Periode, Grund — kommt aus `status.mic`, zehnmal je
 * Sekunde.
 *
 * @param {boolean} bedienbar
 */
function zeichneMikrowahl(bedienbar) {
  const mic = zustand.mic;
  const liste = el['mic-geraeteliste'];
  if (liste) {
    // Nicht während einer laufenden MIKROFON-Aufnahme. Die Engine weist den
    // Wechsel dann ab — der Datei-Ring gehört dem alten Eingang, und ihn mitten im
    // Take zu tauschen hiesse, eine halbe Datei zu hinterlassen.
    const quelle = zustand.audio?.aufnahmeQuelle;
    const mikroNimmtAuf = quelle === Aufnahmequelle.MIKROFON || quelle === Aufnahmequelle.BEIDES;
    liste.disabled = !bedienbar || mikroNimmtAuf;
    if (el['mic-uebernehmen']) el['mic-uebernehmen'].disabled = !bedienbar || mikroNimmtAuf;

    if (zustand.micGeraeteStand !== gezeichneteMicGeraete) {
      gezeichneteMicGeraete = zustand.micGeraeteStand;
      const eintraege = [
        Object.assign(document.createElement('option'), {
          value: '',
          textContent: 'kein Eingang',
        }),
      ];
      for (const g of zustand.micGeraete) {
        const teile = [];
        if (g.standard) teile.push('Standard');
        if (g.abtastrate) teile.push(`${(g.abtastrate / 1000).toFixed(1).replace('.', ',')} kHz`);
        if (g.kanaele) teile.push(g.kanaele === 1 ? 'mono' : `${g.kanaele} Kanäle`);
        if (!g.nutzbar) teile.push('kein f32, nicht nutzbar');
        const option = Object.assign(document.createElement('option'), {
          value: geraeteSchluessel(g),
          textContent: teile.length ? `${g.name} (${teile.join(', ')})` : g.name,
        });
        // Sichtbar, aber unwählbar — wie bei den Ausgängen: Wer sein
        // Interface sucht und es gar nicht findet, sucht den Fehler an
        // der falschen Stelle.
        option.disabled = !g.nutzbar;
        kennzeichneGeraeteOption(option, g, zustand.micGeraete);
        eintraege.push(option);
      }
      liste.replaceChildren(...eintraege);
      stelleGeraeteWunsch(liste, zustand.micGeraete, zustand.micGewuenscht, zustand.micGewuenschtId);
    }
  }

  // Die Sätze schreibt die Engine (`MikroFehler`), diese Zeile zeigt sie. Ein
  // wortloses „geht nicht" wäre auf einer Bühne dasselbe wie ein Defekt.
  const an = Boolean(mic?.aktiv);
  const lage = absageLage(an, mic?.fehler, zustand.micAbsage);
  const warnung = el['mic-warnung'];
  if (warnung) {
    const text = lage.fehler || lage.hinweis;
    if (warnung.hidden !== !text) warnung.hidden = !text;
    if (text && warnung.textContent !== text) warnung.textContent = text;
  }

  if (el['mic-weg']) {
    // Nur bei Aenderung: zehnmal je Sekunde ein neuer Textknoten.
    setzText(el['mic-weg'], an ? 'an' : 'aus');
    // Kurz in der Kachel, der Gerätename im `title`: Ein Name wie
    // „Mikrofonarray (… Audio)" läuft in einer 88 px breiten
    // Kachel über — dieselbe Aufteilung wie beim Cue-Weg.
    setzAttr(el['mic-weg'], 'title', an
      ? `Eingang läuft über „${mic.geraet ?? 'unbekannt'}"`
      : 'Kein Eingang — in den Einstellungen unter Audio ein Mikrofon wählen');
  }
  if (el['mic-rate']) {
    setzText(el['mic-rate'], an && mic.rate > 0
      ? `${zahl(mic.rate / 1000, 1)} kHz`
      : '—');
  }
  if (el['mic-kanaele']) {
    let text = '—';
    if (an && mic.kanaele > 0) text = mic.kanaele === 1 ? 'mono' : String(mic.kanaele);
    setzText(el['mic-kanaele'], text);
  }
  if (el['mic-latenz']) {
    // Ohne Eingang keine Zahl. Eine Latenz von 0 ms gibt es nicht, und sie
    // zu behaupten wäre schlimmer als zu schweigen.
    const ms = mic?.latenzMs ?? 0;
    setzText(el['mic-latenz'], an && ms > 0 ? `${zahl(ms, 1)} ms` : '—');
  }
  if (el['mic-periode']) {
    // `null`, solange kein Block angekommen ist — kein Strich für etwas, das es nicht
    // gibt.
    const p = mic?.periodeMs;
    el['mic-periode'].textContent = an && typeof p === 'number' && p > 0
      ? `${zahl(p, 2)} ms`
      : '—';
  }
  if (el['mic-uebernehmen'] && liste?.selectedOptions[0]?.disabled) el['mic-uebernehmen'].disabled = true;
  zeichneWeg(technikWege.mikrofon, wegBild('mikrofon', geraeteLage('mikrofon', { ...geraeteAuszug(), micFehler: lage.fehler, micHinweis: lage.hinweis })));
  zeichneEndpunktProfil(liste, { name: zustand.micGewuenscht, id: zustand.micGewuenschtId, aktiv: zustand.mic?.geraet, profil: zustand.micProfil, eingangAktiv: zustand.mic?.aktiv, gemeldet: zustand.geraeteAnschlussGemeldet?.mic, verbunden: zustand.verbindung === Zustand.VERBUNDEN });
}

/**
 * Zeigt oder verbirgt ein Element über `hidden` — und schreibt nur, wenn
 * sich etwas ändert. Die Zeichenschleife läuft bei jedem Bild; ein Attribut,
 * das dreissigmal je Sekunde neu gesetzt wird, weckt jeden Beobachter.
 *
 * @param {HTMLElement | null | undefined} element
 * @param {boolean} sichtbar
 */
function zeigeWennNoetig(element, sichtbar) {
  if (element && element.hidden === sichtbar) element.hidden = !sichtbar;
}

/** Tempo-Angleich des Sequenzers an ein Deck: gehört zu seinem Kopf und läuft darum auch im Studio. */
function zeichneAngleich(bedienbar) {
  // Angleichen geht nur gegen ein Deck mit erkanntem Beatgrid. Ein Knopf,
  // der nur eine Fehlermeldung erzeugen kann, ist kein Knopf.
  const k = el['seq-angleich-deck']?.value;
  const hatGrid = !!k && !!deckRaster(zustand.tracks.get(k));
  for (const id of ['seq-angleich-deck', 'seq-angleichen']) {
    setzAus(el[id], !bedienbar || (id === 'seq-angleichen' && !hatGrid));
  }
}

/**
 * Zeichnet die Bibliothek.
 *
 * Die Liste wird nur bei echter Änderung neu gebaut. Bei jedem Bild
 * neuzubauen hiesse, dreissigmal je Sekunde zweihundert Zeilen wegzuwerfen —
 * und die Tastaturbedienung verlöre ihren Fokus mitten im Blättern.
 */
function zeichneBibliothek(bedienbar) {
  const liste = el['bib-liste'];
  if (!liste) return;

  // Spalten, die in der ganzen Sammlung leer wären, stehen nicht da. Aus dem Bild der ganzen
  // Sammlung, damit eine Spalte beim Tippen nicht kommt und geht; vor der ersten ganzen
  // Antwort aus den Treffern.
  {
    const tabelle = liste.parentElement;
    const s = zustand.bibSammlung;
    const hat = (feld) => Boolean(s?.[feld === 'interpret' ? 'mitInterpret' : 'mitAlbum'])
      || zustand.bibEintraege.some((e) => typeof e[feld] === 'string' && e[feld].trim() !== '');
    const schalte = (name, an) => {
      if (tabelle && tabelle.hasAttribute(name) !== an) tabelle.toggleAttribute(name, an);
    };
    schalte('data-mit-interpret', hat('interpret'));
    schalte('data-mit-album', hat('album'));
    schalte('data-mit-tags', zustand.bibAlleTags.length > 0);
  }

  for (const steuer of [
    el['bib-ordner-wahl'], el['bib-scan'], el['bib-aufraeumen'], el['bib-suche'], el['bib-playlist'],
    // Die Filter-Chips gehoeren dazu: Sie schreiben in die Suchzeile, und
    // eine Suche ohne Engine liefert nichts.
    el['bib-bpm-von'], el['bib-bpm-bis'], el['bib-key'], el['bib-key-verwandt'],
    el['bib-rating'], el['bib-farbfilter'], el['bib-filter-leeren'],
  ]) {
    setzAus(steuer, !bedienbar || zustand.bibLiest);
  }
  if (el['bib-scan']) {
    setzText(el['bib-scan'], zustand.bibLiest ? 'liest ein …' : 'Einlesen');
  }

  // Die Ordnerzeile: offen, solange die Sammlung leer ist oder gerade eingelesen
  // wird — dann ist sie der einzige sinnvolle Handgriff. Sonst liegt sie hinter dem
  // Griff „Ordner", und der steht erst da, wenn er etwas zu schalten hat.
  const sammlungLeer = zustand.bibGesamt === 0;
  const ordnerOffen = sammlungLeer || bibOrdnerOffen || (zustand.bibLiest && !bibFaelltHerein);
  zeigeWennNoetig(el['bib-ordnerzeile'], ordnerOffen);
  zeigeWennNoetig(el['bib-ordner-griff'], !sammlungLeer);
  if (el['bib-ordner-griff']?.getAttribute('aria-expanded') !== String(ordnerOffen)) {
    el['bib-ordner-griff']?.setAttribute('aria-expanded', String(ordnerOffen));
  }

  const markiert = zustand.bibMarkiert.size;
  if (el['bib-markiert']) {
    setzText(el['bib-markiert'],
      markiert === 0 ? 'nichts markiert'
        : markiert === 1 ? '1 Track markiert'
          : `${markiert} Tracks markiert`);
  }
  setzAus(el['bib-markierung-leeren'], markiert === 0);
  if (el['bib-playlist-speichern']) {
    setzAus(el['bib-playlist-speichern'], !bedienbar || markiert === 0);
  }
  // Schlagworte gehen auf die Markierung - ohne Markierung waere der Knopf
  // einer, der nur eine Fehlermeldung erzeugen kann.
  for (const id of ['bib-tags', 'bib-tags-setzen']) {
    setzAus(el[id], !bedienbar || markiert === 0);
  }
  // Eine Smart-Kiste braucht eine Frage. Ist das Suchfeld leer, waere sie
  // "alle Tracks" - und dafuer gibt es schon einen Eintrag.
  const hatFrage = (el['bib-suche']?.value ?? '').trim().length > 0;
  for (const id of ['bib-smart-name', 'bib-smart-speichern']) {
    setzAus(el[id], !bedienbar || !hatFrage);
  }
  // Loeschen haengt nicht an der Frage, sondern am Namen. Aktiv nur, wenn der Name
  // eine Kiste bezeichnet, die es gibt; sonst waere es ein Knopf, der
  // ausschliesslich ins Leere greifen kann.
  const kisteBenannt = zustand.bibSmartkisten.some(
    (k) => k.name === (el['bib-smart-name']?.value ?? '').trim(),
  );
  if (el['bib-smart-loeschen']) {
    setzAus(el['bib-smart-loeschen'], !bedienbar || !kisteBenannt);
    // Und er steht nur da, wenn es etwas zu löschen gibt: Sonst hinge unter jeder
    // Suche ein grauer Knopf.
    zeigeWennNoetig(el['bib-smart-loeschen'], kisteBenannt);
  }
  zeichneBibSeite();
  const playlistGewaehlt = !!el['bib-playlist']?.value;
  if (el['bib-playlist-uebernehmen']) {
    setzAus(el['bib-playlist-uebernehmen'], !bedienbar || !playlistGewaehlt);
  }
  if (el['bib-playlist-loeschen']) {
    setzAus(el['bib-playlist-loeschen'], !bedienbar || !playlistGewaehlt);
  }

  // Der Fuss: Jede Gruppe steht erst da, wenn sie etwas tun kann — dieselben
  // Bedingungen, an denen ihre Knöpfe oben schon hängen. Die Kiste bleibt auch
  // stehen, solange ihr Name eine Kiste bezeichnet: Sonst verschwände „Kiste
  // löschen" in dem Moment, in dem man die Suche leert.
  zeigeWennNoetig(el['bib-fuss-markierung'], markiert > 0);
  zeigeWennNoetig(el['bib-fuss-playlist'], playlistGewaehlt);
  zeigeWennNoetig(el['bib-fuss-kiste'], hatFrage || kisteBenannt);
  zeigeWennNoetig(
    el['bib-fuss'], markiert > 0 || playlistGewaehlt || hatFrage || kisteBenannt,
  );

  if (el['bib-stand']) {
    let standText;
    if (zustand.bibMeldung) {
      standText = zustand.bibMeldung;
    } else if (zustand.bibGesamt === 0) {
      standText = zustand.bibHinweis || 'Noch nichts eingelesen. Zieh Musik hierher, oder wähle oben einen Ordner.';
    } else if (zustand.bibTreffer > zustand.bibEintraege.length) {
      standText =
        `${zustand.bibTreffer} Treffer von ${zustand.bibGesamt} Tracks — ` +
        `die ersten ${zustand.bibEintraege.length} sind zu sehen. Genauer suchen zeigt den Rest.`;
    } else {
      standText =
        `${zustand.bibTreffer} von ${zustand.bibGesamt} Tracks`;
    }
    // Ein Stand aus dem Tagesstand sieht aus wie jeder andere: Der Satz steht vor der Zahl.
    if (zustand.bibHinweis && !zustand.bibMeldung && zustand.bibGesamt > 0) standText = `${zustand.bibHinweis} ${standText}`;
    // „Passt zu A“ findet nur Titel mit gemessenem Tempo. Wie viele deshalb fehlen können, steht dahinter; messen lässt sie
    // „Analysieren“ in der Seitenleiste.
    const ungemessen = zustand.bibSammlung?.ohneAnalyse ?? 0;
    if (ungemessen > 0 && !zustand.bibMeldung && passtZu !== null && passtZuGilt(passtZu)) standText += ` · ${ungemessen} noch nicht analysiert`;
    setzText(el['bib-stand'], standText);
  }

  // Die Playlist-Auswahl.
  const wahl = el['bib-playlist'];
  if (wahl && zustand.bibPlaylistStand !== gezeichnetePlaylists) {
    gezeichnetePlaylists = zustand.bibPlaylistStand;
    const vorher = wahl.value;
    wahl.replaceChildren(
      Object.assign(document.createElement('option'), {
        value: '', textContent: 'Alle Tracks',
      }),
      ...zustand.bibPlaylists.map((pl) =>
        Object.assign(document.createElement('option'), {
          value: pl.name,
          textContent: `${pl.name} (${pl.anzahl})`,
        })),
    );
    if (zustand.bibPlaylists.some((pl) => pl.name === vorher) && wahl.value !== vorher) wahl.value = vorher;
  }

  // Die Trefferliste.
  if (zustand.bibStand !== gezeichneteBibliothek) {
    gezeichneteBibliothek = zustand.bibStand;
    const kasten = el['bib-scroll'];

    // Nach oben rollen nur, wenn sich die TREFFERMENGE geaendert hat.
    const pfade = (zustand.bibEintraege ?? []).map((e) => e.pfad).join('|');
    const andereListe = pfade !== gezeichnetePfade;
    gezeichnetePfade = pfade;
    if (kasten && andereListe) kasten.scrollTop = 0;

    // `zeichneSichtbareZeilen` ersetzt die Kinder, und ein Knopf, der dabei
    // verschwindet, nimmt den Fokus mit auf <body>.
    const warFokus = liste.contains(document.activeElement) ? document.activeElement : null;
    const merkPfad = warFokus?.closest?.('.bib-track')?.dataset.pfad ?? null;
    const merkKlasse = warFokus?.className ?? null;

    zeichneSichtbareZeilen(true);

    // Denselben Knopf in derselben Zeile wiederfinden. Findet er sich
    // nicht - weil die Zeile aus dem Sichtfenster gerollt ist -, bleibt der
    // Fokus, wo der Browser ihn gelassen hat; ihn irgendwohin zu setzen
    // waere schlimmer als ihn zu verlieren.
    if (merkPfad && merkKlasse) {
      const zeile = liste.querySelector(`.bib-track[data-pfad="${CSS.escape(merkPfad)}"]`);
      const neu = zeile?.querySelector(`.${merkKlasse.split(' ')[0]}`);
      if (neu instanceof HTMLElement) neu.focus();
    }
  }
  // Die Markierung wird bei jedem Bild nachgezogen — sie ändert sich durch
  // Klicks, nicht durch neue Daten, und ein Neubau der Liste dafür wäre
  // Verschwendung.
  for (const zeile of liste.children) {
    // Die beiden Abstandshalter der Virtualisierung tragen keinen Pfad.
    if (!zeile.dataset.pfad) continue;
    const an = zustand.bibMarkiert.has(zeile.dataset.pfad);
    zeile.classList.toggle('bib-zeile-markiert', an);
    const haken = zeile.querySelector('.bib-haken');
    // Nur bei Abweichung schreiben — sonst setzt jedes Bild den Haken neu.
    if (haken && haken.checked !== an) haken.checked = an;
  }
  // Der Hörknopf bleibt gesperrt, solange ein Deck läuft: Sonst sähe er bedienbar aus und bliebe stumm.
  const hoerFrei = bibHoeren.frei();
  for (const knopf of liste.querySelectorAll('button')) {
    setzAus(knopf, !bedienbar || (!hoerFrei && knopf.classList.contains('seq-sample-hoeren')));
  }

  // Der Zähler in seine Lage — nach der Liste, weil die Spaltenbreiten an den
  // gezeichneten Titeln hängen.
  const standSchluessel =
    `${zustand.bibGesamt === 0 ? 'leer' : 'voll'}|${el['bib-stand']?.textContent ?? ''}`;
  if (standSchluessel !== gezeichneterBibStand) {
    gezeichneterBibStand = standSchluessel;
    bibStandAnordnen();
  }
}

/**
 * Stellt den Zähler der Bibliothek in seine Lage.
 *
 * Die Lage steht als `data-stand` am Listenkasten, das Aussehen in
 * `pult-gliederung.css`, Abschnitt „Der Zähler".
 */
function bibStandAnordnen() {
  const kasten = el['bib-kasten'];
  const rolle = el['bib-scroll'];
  const stand = el['bib-stand'];
  const titel = kasten?.querySelector('.bib-kopf-titel');
  const schalter = titel?.querySelector('.bib-sort');
  if (!kasten || !rolle || !stand || !titel || !schalter) return;
  const setze = (lage) => {
    if (kasten.dataset.stand !== lage) kasten.dataset.stand = lage;
  };

  if (zustand.bibGesamt === 0) {
    setze('leer');
    return;
  }
  // Verborgen (Reiter zu, Panel aus): Es gibt nichts zu messen. Der
  // `ResizeObserver` am Rollfenster ruft wieder, sobald es eine Breite hat.
  if (rolle.clientWidth === 0) return;
  if (rolle.scrollWidth > rolle.clientWidth + 1) {
    setze('zeile');
    return;
  }

  setze('kopf');
  // Der Rollbalken liegt im Rollfenster rechts, auch über dem klebenden
  // Kopf. Ohne diese Zahl läge der Zähler auf ihm.
  const balken = rolle.offsetWidth - rolle.clientWidth - 2 * rolle.clientLeft;
  kasten.style.setProperty('--bib-rollbalken', `${Math.max(0, balken)}px`);
  // Die Textspalten teilen sich die Restbreite, und die Marke „in Deck“ steht am rechten Rand. Die
  // freie Bahn im Kopf ist die Titelspalte rechts von ihrem Schalter: Dort steht der Zähler, bündig
  // mit dem Ende der Spalte.
  const rechts = kasten.getBoundingClientRect().right
    - (titel.getBoundingClientRect().right + rolle.scrollLeft);
  kasten.style.setProperty('--bib-stand-rechts', `${Math.max(0, rechts)}px`);
  const luft = stand.getBoundingClientRect().left
    - (schalter.getBoundingClientRect().right + rolle.scrollLeft);
  if (luft < BIB_STAND_LUFT) setze('zeile');
}

// ── Virtualisierte Trefferliste ────────────────────────────────
//
// Gebaut werden nur die Zeilen, die man sehen kann — plus ein Puffer nach
// oben und unten, damit beim Rollen nichts nachhinkt. Oberhalb und unterhalb
// steht je ein Abstandshalter, der den Platz der ungebauten Zeilen einnimmt;
// dadurch stimmt der Scrollbalken, als wäre alles da.

/** Wie viele Zeilen ausserhalb des Sichtfensters zusätzlich gebaut werden. */
const SICHT_PUFFER = 8;

let zeilenhoehe = 34;

/**
 * Zeichnet den sichtbaren Ausschnitt der Trefferliste.
 *
 * @param {boolean} neuAufbau `true`, wenn sich die Treffer geaendert haben —
 *   dann wird auch bei unveraendertem Ausschnitt neu gebaut.
 */
function zeichneSichtbareZeilen(neuAufbau = false) {
  const liste = el['bib-liste'];
  const kasten = el['bib-scroll'];
  if (!liste || !kasten) return;

  const alle = zustand.bibEintraege;
  const klingend = neuAufbau ? bibHoeren.pfad() : null;
  if (klingend && !alle.some((e) => e.pfad === klingend)) bibHoeren.halt();
  const oben = kasten.scrollTop;
  const hoehe = kasten.clientHeight || 400;

  const ersteZeile = Math.max(0, Math.floor(oben / zeilenhoehe) - SICHT_PUFFER);
  const sichtbar = Math.ceil(hoehe / zeilenhoehe) + SICHT_PUFFER * 2;
  const letzteZeile = Math.min(alle.length, ersteZeile + sichtbar);

  // Nichts zu tun, wenn derselbe Ausschnitt schon steht.
  if (
    !neuAufbau
    && liste.dataset.von === String(ersteZeile)
    && liste.dataset.bis === String(letzteZeile)
  ) {
    return;
  }
  liste.dataset.von = String(ersteZeile);
  liste.dataset.bis = String(letzteZeile);

  const abstand = (px, name) => {
    const li = document.createElement('li');
    li.className = 'bib-abstand';
    li.dataset.seite = name;
    li.style.height = `${Math.max(0, px)}px`;
    // Die Abstandshalter sind Platz, kein Inhalt: Eine Vorlesung soll nicht
    // zweimal „Listeneintrag" sagen, wo nichts steht.
    li.setAttribute('aria-hidden', 'true');
    return li;
  };

  bibHoerZeilen = [];
  const zeilen = alle.slice(ersteZeile, letzteZeile).map(baueTrackzeile);
  liste.replaceChildren(
    abstand(ersteZeile * zeilenhoehe, 'oben'),
    ...zeilen,
    abstand((alle.length - letzteZeile) * zeilenhoehe, 'unten'),
  );

  // Die Zeilenhoehe an einer echten Zeile nachmessen, nicht raten. Sie haengt
  // an Schriftgroesse und Zoom, und ein falscher Wert verschiebt den
  // Scrollbalken gegen den Inhalt.
  const probe = zeilen[0];
  if (probe) {
    const gemessen = probe.getBoundingClientRect().height;
    if (gemessen > 4 && Math.abs(gemessen - zeilenhoehe) > 0.5) {
      zeilenhoehe = gemessen;
      // Einmal neu mit dem richtigen Mass. Nicht rekursiv weiter: Beim
      // zweiten Durchgang stimmt die Hoehe, und eine Schleife waere ein
      // Zittern zwischen zwei Werten.
      liste.dataset.von = '';
      zeichneSichtbareZeilen(true);
    }
  }
  if (neuAufbau) bibLuftVerteilen();
}

/**
 * Verteilt, was die Liste breiter ist als ihre Spalten, gleichmässig als Abstand zwischen alle
 * Spalten. Ohne das nähme die Textspalte mit dem grössten Gewicht den ganzen Überschuss — bei
 * kurzen Titeln eine leere Bahn mitten in der Zeile. Gerufen nach jedem Neubau der Liste, und
 * der läuft auch bei jeder Grössenänderung des Rollfensters.
 */
function bibLuftVerteilen() {
  const rolle = el['bib-scroll'];
  const tabelle = el['bib-liste']?.parentElement;
  const kopf = tabelle?.querySelector('.bib-kopf');
  if (!rolle || !tabelle || !kopf || rolle.clientWidth === 0) return;
  const vorher = tabelle.style.getPropertyValue('--bib-luft');
  tabelle.style.setProperty('--bib-luft', '0px');
  tabelle.setAttribute('data-messen', '');
  tabelle.style.width = 'max-content';
  const natur = tabelle.getBoundingClientRect().width;
  tabelle.style.width = '';
  tabelle.removeAttribute('data-messen');
  let spalten = 0;
  for (const z of kopf.querySelectorAll(':scope > *, :scope > .bib-zahlen > *')) {
    if (getComputedStyle(z).display === 'table-cell') spalten += 1;
  }
  // Zwei Seiten je Spalte, ohne die Aussenkanten und ohne die Fugen Haken–Titel und Titel–BPM (sechs
  // Seiten, `bib-flaeche.css`). Höchstens 40 px je Seite: Was darüber bleibt, nehmen die Textspalten.
  const frei = rolle.clientWidth - natur;
  const luft = spalten > 3 && frei > 0 ? Math.min(40, Math.floor(frei / (2 * spalten - 6))) : 0;
  const wert = `${luft}px`;
  tabelle.style.setProperty('--bib-luft', wert);
  if (wert !== vorher) bibStandAnordnen();
}

// ── Die Seitenleiste der Bibliothek ──────────────────────────────────
//
// Die Seitenleiste zeigt, was es gibt: alle Tracks, die Playlists, die
// gespeicherten Fragen und jedes vergebene Schlagwort. Ein Klick schreibt die
// passende Abfrage ins Suchfeld - sichtbar, nachlesbar, veraenderbar.

/**
 * Setzt Suche und Playlist und fragt neu ab.
 *
 * @param {string} abfrage
 * @param {string} playlist
 */
function bibSpringe(abfrage, playlist) {
  if (el['bib-suche']) el['bib-suche'].value = abfrage;
  if (el['bib-playlist']) el['bib-playlist'].value = playlist;
  // Die Felder zeigen, was jetzt gesucht wird: Sonst bliebe „Passt zu A“ gedrückt, und der nächste Griff räumte nur ab.
  stelleChipsNachSuche();
  frageBibliothekAb();
  zustand.schmutzig = true;
}

// ── Was die Seitenleiste ausser der Engine-Antwort braucht
//
// Die Leiste selbst steht in `bib-seite.js`. Hier liegen die drei Quellen, die nicht in der
// Antwort `bibliothek` stehen: was dieses Fenster zuletzt geladen hat, die Aufnahmen
// (`GET /aufnahmen`) und die Taten, die ein Knopf der Leiste auslöst.

/** Unter diesem Schlüssel merkt sich das Fenster, was es zuletzt auf ein Deck gelegt hat. */
const BIB_ZULETZT = 'hades-bib-zuletzt';

function bibZuletztLesen() {
  try {
    const roh = JSON.parse(localStorage.getItem(BIB_ZULETZT) ?? '[]');
    if (!Array.isArray(roh)) return [];
    return roh.filter((z) => z && typeof z.pfad === 'string' && typeof z.name === 'string').slice(0, SEITE_HOECHSTENS);
  } catch {
    return [];
  }
}

let bibZuletzt = bibZuletztLesen();

function bibZuletztMerken(pfad, name) {
  if (typeof pfad !== 'string' || !pfad) return;
  const e = zustand.bibEintraege.find((x) => x.pfad === pfad);
  const neu = { pfad, name: e?.name || nurName(pfad).replace(/\.[^.]+$/, ''), titel: e?.titel || e?.name || name || nurName(pfad) };
  bibZuletzt = [neu, ...bibZuletzt.filter((z) => z.pfad !== pfad)].slice(0, SEITE_HOECHSTENS);
  try {
    localStorage.setItem(BIB_ZULETZT, JSON.stringify(bibZuletzt));
  } catch {
    // Privater Modus oder volle Ablage.
  }
}

/** Läuft gerade eine Abfrage der Aufnahmen? Gegen doppelte Fragen. */
let bibAufnahmenFragt = false;

/** Holt die Aufnahmen für die Leiste. Ein Fehler wird gesagt („nicht abrufbar“), nicht verschluckt. */
async function frageBibAufnahmen() {
  if (bibAufnahmenFragt) return;
  bibAufnahmenFragt = true;
  try {
    const antwort = await fetch(`/aufnahmen?token=${encodeURIComponent(token())}`, { cache: 'no-store' });
    if (!antwort.ok) throw new Error(`HTTP ${antwort.status}`);
    const daten = await antwort.json();
    zustand.bibAufnahmen = {
      liste: Array.isArray(daten?.aufnahmen) ? daten.aufnahmen : [],
      ordner: String(daten?.ordner ?? ''),
      zustand: String(daten?.zustand ?? 'gelesen'),
    };
  } catch (fehler) {
    // Der Statuscode geht ins Laufprotokoll, der Satz in die Leiste (wie in der Säule des Schnitts).
    console.warn('Aufnahmen für die Bibliothek nicht abrufbar:', fehler.message);
    zustand.bibAufnahmen = { liste: [], ordner: '', zustand: 'fehler' };
  } finally {
    bibAufnahmenFragt = false;
    zustand.schmutzig = true;
  }
}

let bibAufnahmeLief = false;

/** Markiert alle Treffer und stellt den Fokus in das Feld, mit dem es weitergeht. */
function bibTrefferMarkieren(wofuer) {
  for (const e of zustand.bibEintraege) zustand.bibMarkiert.add(e.pfad);
  zustand.schmutzig = true;
  // Ein Bild später: Erst dann steht der Fuss mit seinen Feldern da (`zeichneBibliothek`).
  requestAnimationFrame(() => {
    zeichne(true);
    const feld = el[wofuer === 'tags' ? 'bib-tags' : 'bib-playlist-name'];
    if (feld instanceof HTMLElement) {
      feld.scrollIntoView({ block: 'nearest' });
      feld.focus({ preventScroll: true });
    }
  });
}

/** Die Taten der Leiste — `bib-seite.js` kennt nur diese Haken. */
const bibSeiteHaken = {
  springe(abfrage, playlist, kiste) {
    bibSpringe(abfrage, playlist);
    if (kiste && el['bib-smart-name']) el['bib-smart-name'].value = kiste;
  },
  markiereTreffer: bibTrefferMarkieren,
  zurSuche() {
    el['bib-suche']?.focus();
  },
  ordnerOeffnen() {
    bibOrdnerOffen = true;
    zeichne(true);
    requestAnimationFrame(() => el['bib-ordner']?.focus());
  },
  einlesen(pfad) {
    if (!pfad || zustand.bibLiest) return;
    if (sende(libScan(neueId(), pfad), `Bibliothek: ${pfad} wird eingelesen`)) {
      zustand.bibLiest = true;
      zustand.schmutzig = true;
    }
  },
  analysieren() {
    // `pfade: null` heisst: alles, dem Tempo oder Tonart fehlt — genau die Zahl am Knopf.
    if (sende(libAnalyse(neueId(), null), 'Bibliothek: Tempo und Tonart werden im Stapel nachgetragen')) {
      zustand.bibAnalyse = { ...(zustand.bibAnalyse ?? {}), laeuft: true, fertig: 0, gesamt: null };
      messKnoepfeStellen();
      zustand.schmutzig = true;
    }
  },
  zurAufnahme() {
    document.getElementById('reiter-technik')?.click();
    requestAnimationFrame(() => {
      const ziel = el['rec-name'] ?? document.getElementById('rec-name');
      ziel?.scrollIntoView({ block: 'center' });
      ziel?.focus({ preventScroll: true });
    });
  },
  zumSequenzer() {
    document.getElementById('reiter-sequenzer')?.click();
  },
};

/** Die Titel auf den Decks als Einträge für „Zuletzt geladen“, gemerkt je Deck- und Bibliotheksstand. */
let bibAufDecksMerk = { schluessel: '', liste: /** @type {{pfad: string, name: string, titel: string}[]} */ ([]) };

/**
 * Welche Titel gerade auf den Decks liegen, mit Pfad. Das Deck kennt nur den Dateinamen; der Pfad
 * kommt aus „Zuletzt geladen“ oder aus den Treffern der Bibliothek. Gesucht wird nur, wenn sich
 * Decks, Treffer oder die Liste geändert haben — die Seitenleiste zeichnet je Bild.
 */
function bibAufDecks() {
  const namen = aktiveDecks.map((k) => zustand.tracks.get(k)?.name ?? '');
  const schluessel = `${namen.join('\n')}\n${zustand.bibStand}\n${zustand.bibEintraege.length}\n${bibZuletzt.map((z) => z.pfad).join('\n')}`;
  if (schluessel === bibAufDecksMerk.schluessel) return bibAufDecksMerk.liste;
  const liste = [];
  for (const n of namen) {
    if (typeof n !== 'string' || !n) continue;
    const passt = (pfad) => {
      const d = dateiAngabe(pfad);
      return n === d.datei || n === d.datei.replace(/\.[^.]+$/, '');
    };
    const z = bibZuletzt.find((x) => passt(x.pfad));
    const e = z ? null : zustand.bibEintraege.find((x) => passt(x.pfad));
    const pfad = z?.pfad ?? e?.pfad;
    if (!pfad || liste.some((x) => x.pfad === pfad)) continue;
    liste.push(z
      ? { pfad, name: z.name, titel: z.titel || z.name }
      : { pfad, name: e.name || nurName(pfad), titel: e.titel || e.name || nurName(pfad) });
  }
  bibAufDecksMerk = { schluessel, liste };
  return liste;
}

/**
 * Zeichnet die Seitenleiste — aus Daten, die hier schon liegen; gebaut wird in `bib-seite.js`
 * und nur bei echter Änderung (dort der Vergleich).
 */
function zeichneBibSeite() {
  const seite = el['bib-seite'];
  if (!seite) return;
  // Am Ende einer Aufnahme (Flanke) und einmal am Anfang fragt die Leiste nach den Aufnahmen.
  const laeuft = zustand.audio?.aufnahmeLaeuft === true;
  if ((bibAufnahmeLief && !laeuft) || (zustand.bibAufnahmen === null && zustand.bibStand > 0)) {
    void frageBibAufnahmen();
  }
  bibAufnahmeLief = laeuft;

  const s = zustand.bibSammlung;
  const deckeVon = (pfad) => {
    const d = dateiAngabe(pfad);
    const stamm = d.datei.replace(/\.[^.]+$/, '');
    return aktiveDecks
      .filter((k) => {
        const n = zustand.tracks.get(k)?.name;
        return typeof n === 'string' && n !== '' && (n === d.datei || n === stamm);
      })
      .map((k) => k.toUpperCase())
      .join(' ');
  };
  const a = zustand.bibAnalyse;
  zeichneSeite(seite, {
    gesamt: zustand.bibGesamt,
    unbewertet: s ? s.unbewertet : null,
    ohneAnalyse: s ? s.ohneAnalyse : null,
    analyse: a ? { laeuft: a.laeuft === true, fertig: Number(a.fertig) || 0, gesamt: Number.isFinite(a.gesamt) ? a.gesamt : null } : null,
    // Was jetzt auf einem Deck liegt, steht zuerst.
    zuletzt: (() => {
      const aufDecks = bibAufDecks();
      const rest = bibZuletzt.filter((z) => !aufDecks.some((x) => x.pfad === z.pfad));
      return [...aufDecks, ...rest].slice(0, Math.max(SEITE_HOECHSTENS, aufDecks.length))
        .map((z) => ({ pfad: z.pfad, name: z.titel || z.name, suche: z.name, decks: deckeVon(z.pfad) }));
    })(),
    playlists: zustand.bibPlaylists.map((p) => ({ name: p.name, anzahl: p.anzahl })),
    kisten: zustand.bibSmartkisten.map((k) => ({ name: k.name, abfrage: k.abfrage })),
    tags: zustand.bibAlleTags,
    ordner: s ? s.ordner : [],
    aufnahmen: zustand.bibAufnahmen === null ? null : {
      ordner: zustand.bibAufnahmen.ordner,
      zustand: zustand.bibAufnahmen.zustand,
      liste: zustand.bibAufnahmen.liste.slice(0, SEITE_HOECHSTENS).map((e) => ({
        pfad: String(e.pfad ?? ''),
        name: String(e.name ?? nurName(String(e.pfad ?? ''))),
        dauerS: e.dauerS,
        bekannt: !!s && s.pfade.has(String(e.pfad ?? '')),
      })),
    },
    beats: s ? s.beats.slice(0, SEITE_HOECHSTENS) : [],
  }, bibSeiteHaken);
}

zeilenwellenRuhen(() => [...zustand.decks.values()].some((d) => d?.laeuft === true));

/**
 * Reinhören in der Trefferliste: Ein Hörer für alle Zeilen. Beim Rollen entstehen die Zeilen neu und lesen den Stand selbst;
 * ein Wechsel zieht nur die gebauten nach.
 */
let bibHoerZeilen = [], bibHoerSatz = '';
const bibHoeren = ruesteDateiHoeren({
  geaendert: () => {
    for (const zeige of bibHoerZeilen) zeige();
    if (bibHoeren.satz() === bibHoerSatz) return;
    bibHoerSatz = bibHoeren.satz();
    if (bibHoerSatz) notiere(`Reinhören: ${bibHoerSatz}`, 'schlecht');
  },
});
// Liegt Studio oder Schnitt vorn oder geht die Seite, sieht niemand mehr die Zeile mit der Taste.
new MutationObserver(() => { if (document.body.dataset.arbeitsbereich !== 'pult') bibHoeren.halt(); })
  .observe(document.body, { attributes: true, attributeFilter: ['data-arbeitsbereich'] });
addEventListener('pagehide', () => bibHoeren.halt());

/** Baut eine Zeile der Trefferliste. */
function baueTrackzeile(eintrag) {
  const zeile = document.createElement('li');
  zeile.className = 'bib-track';
  zeile.dataset.pfad = eintrag.pfad;

  // Ein echter Haken statt `aria-selected` an einer erfundenen `option`: Er sagt
  // seinen Zustand von selbst an und ist von Haus aus mit der Tastatur zu bedienen.
  const haken = document.createElement('input');
  haken.type = 'checkbox';
  haken.className = 'bib-haken';
  haken.setAttribute('aria-label', `${eintrag.titel || eintrag.name} markieren`);
  zeile.append(haken);

  const haupt = document.createElement('div');
  haupt.className = 'bib-track-haupt';

  const titel = document.createElement('span');
  titel.className = 'bib-titel';
  titel.hadesName = true; titel.textContent = eintrag.titel || eintrag.name;
  // Auch hier wird gekuerzt - die Spalte ist 176 px breit, und das gilt bei jeder
  // Tafelbreite.
  //
  // Der volle Name steht zuerst, der Pfad darunter.
  const vollerName = eintrag.titel || eintrag.name;
  titel.title = eintrag.pfad ? `${vollerName}\n${eintrag.pfad}` : vollerName;
  haupt.append(titel, baueZeilenwelle(eintrag.pfad));
  zeile.append(haupt);

  // Eine Textspalte: Zelle und darin ein kürzbarer Text. Die Zelle entsteht immer, auch leer — wie bei BPM, Tonart und
  // Dauer weiter unten: Eine Zeile mit weniger Zellen als der Kopf verschiebt alle folgenden Spalten.
  const textzelle = (spalte, text, eigen = true) => {
    const zelle = document.createElement('span');
    zelle.className = `bib-sp bib-sp-${spalte}`;
    if (text) {
      const t = document.createElement('span');
      t.className = 'bib-sp-text';
      t.hadesName = eigen; t.textContent = text;
      zelle.append(t);
    }
    return zelle;
  };
  zeile.append(textzelle('interpret', eintrag.interpret || ''));
  zeile.append(textzelle('album', eintrag.album || ''));

  const zahlen = document.createElement('div');
  zahlen.className = 'bib-zahlen';
  // Ein leeres Feld statt einer Null: Eine Null wäre eine Behauptung.
  //
  // Die drei Zellen entstehen immer, auch leer.
  const messwert = (klasse, inhalt, titel) => {
    const s = document.createElement('span');
    s.className = klasse;
    if (inhalt) {
      s.textContent = inhalt;
      if (titel) s.title = titel;
    }
    zahlen.append(s);
    return s;
  };
  const bpmZelle = messwert(
    'bib-bpm',
    eintrag.bpm ? `${eintrag.bpm.toFixed(1).replace('.', ',')}` : '',
    'BPM aus der eigenen Analyse',
  );
  // Ein leerer Messwert ist eine Tat, kein Loch: Der Knopf misst genau diesen Titel. Die Zelle
  // bleibt `.bib-bpm` (Spaltenflucht); gesperrt, solange die Stapelanalyse läuft.
  if (!eintrag.bpm) {
    const messen = document.createElement('button');
    messen.type = 'button';
    messen.className = 'bib-messen';
    messen.append(symbol('analyse', 16));
    messen.setAttribute('aria-label', `${eintrag.titel || eintrag.name}: Tempo und Tonart messen`);
    messen.title = 'Tempo und Tonart messen';
    messen.disabled = Boolean(zustand.bibAnalyse?.laeuft);
    bpmZelle.append(messen);
  }
  messwert('bib-key', eintrag.camelot || '', 'Tonart als Zahl und Buchstabe: Nachbarn passen zusammen');
  messwert('bib-dauer', eintrag.dauerS ? zeit(eintrag.dauerS) : '', '');
  zeile.append(zahlen);

  // ── Bewertung und Farbe ───────────────────────────────────
  //
  // Fünf Sterne als fünf Knöpfe, nicht als ein Feld: Man will die Drei
  // direkt treffen, nicht dreimal klicken. Ein Klick auf den Stern, der schon
  // steht, nimmt die Bewertung weg — sonst gibt es keinen Weg zurück auf
  // „unbewertet", ohne ein sechstes Bedienelement zu erfinden.
  const sterne = document.createElement('div');
  sterne.className = 'bib-sterne';
  sterne.setAttribute('role', 'group');
  sterne.setAttribute('aria-label', `Bewertung: ${eintrag.bewertung} von 5`);
  for (let i = 1; i <= 5; i++) {
    const stern = document.createElement('button');
    stern.type = 'button';
    stern.className = 'bib-stern';
    stern.dataset.sterne = String(i);
    stern.dataset.voll = String(i <= (eintrag.bewertung ?? 0));
    // Der Stern ist ein Zeichen, kein Bild: keine Datei, keine Schriftart.
    stern.textContent = i <= (eintrag.bewertung ?? 0) ? '★' : '☆';
    stern.setAttribute(
      'aria-label',
      i === (eintrag.bewertung ?? 0) ? `${i} Sterne wegnehmen` : `Mit ${i} Sternen bewerten`,
    );
    sterne.append(stern);
  }
  zeile.append(sterne);

  // Die Farbe als ein Punkt je Zeile, nicht als Auswahlfeld. Der Punkt zeigt die Farbe selbst;
  // ein Klick öffnet die eine Palette der Tafel (`farbPaletteOeffnen`).
  const farbe = document.createElement('button');
  farbe.type = 'button';
  farbe.className = 'bib-farbpunkt';
  farbe.dataset.rolle = 'farbe';
  farbe.dataset.farbe = eintrag.farbe ?? '';
  farbe.setAttribute('aria-label', `Farbmarkierung: ${eintrag.farbe || 'ohne'}`);
  farbe.title = `Farbmarkierung: ${eintrag.farbe || 'ohne'}`;
  farbe.setAttribute('aria-haspopup', 'true');
  farbe.setAttribute('aria-expanded', 'false');
  farbe.style.setProperty('--markierung', eintrag.farbe ? `var(--mark-${eintrag.farbe})` : 'transparent');
  // In eine eigene Zelle, damit die Spalte in der Flucht bleibt — siehe die
  // Begründung an `.bib-farbe-zelle` im Blatt.
  const farbzelle = document.createElement('span');
  farbzelle.className = 'bib-farbe-zelle';
  farbzelle.append(farbe);
  zeile.append(farbzelle);

  // Die Schlagworte, eine eigene Spalte statt einer dritten Zeile unter dem Titel. Als Text in
  // einem Element, nicht als Kette von Marken: Eine Zeile mit fünf kleinen Kästchen wird bei
  // dreihundert Zeilen zu fünfzehnhundert Elementen, und die Liste zeichnet virtualisiert.
  zeile.append(textzelle('tags', Array.isArray(eintrag.tags) ? eintrag.tags.join(' · ') : ''));

  // Wie weit der Track gemessen ist: „Raster“, „Tempo“, „Tonart“, „von Hand“ oder „offen“ — aus
  // den Feldern, die der Eintrag schon trägt (`analyseStand`, `bib-ordnung.js`).
  {
    const a = analyseStand(eintrag);
    // `data-stand` bleibt für Stil und Proben.
    const zelle = textzelle('analyse', a.stand === 'offen' ? '' : a.wort, false);
    zelle.dataset.stand = a.stand;
    zeile.append(zelle);
  }

  // Woher er kommt: Ordner und Format („aufnahmen · WAV“, „beats · WAV“).
  {
    const d = dateiAngabe(eintrag.pfad);
    zeile.append(textzelle('datei', [d.ordner, d.format].filter(Boolean).join(' · ')));
  }

  const knoepfe = document.createElement('div');
  knoepfe.className = 'bib-knoepfe';
  const hoeren = hoerKnopf(bibHoeren, {
    pfad: eintrag.pfad, name: vollerName, dauerS: eintrag.dauerS || undefined, vonS: hoerStelle(eintrag.dauerS),
  }, 'seq-sample-hoeren');
  bibHoerZeilen.push(hoeren.zeige);
  knoepfe.append(hoeren.knopf);
  // Vor den Plaketten das Bild `laden`: „auf ein Deck legen“ — der Buchstabe allein nannte nur das
  // Ziel, nicht die Tat. Dekorativ, die Knöpfe tragen ihren Namen selbst.
  const ladenBild = symbol('laden', 12);
  ladenBild.classList.add('bib-laden-bild');
  knoepfe.append(ladenBild);
  for (const k of aktiveDecks) {
    // Eine Deckplakette: der Buchstabe in der Deckfarbe, ohne Pfeil. Ob das Deck spielt, zeigt
    // der Punkt aus `html[data-spielt]`.
    const knopf = document.createElement('button');
    knopf.type = 'button';
    knopf.className = 'deck-plakette bib-deck';
    knopf.textContent = k.toUpperCase();
    knopf.dataset.deck = k;
    knopf.title = `In Deck ${k.toUpperCase()} laden`;
    knopf.setAttribute(
      'aria-label',
      `${eintrag.titel || eintrag.name} in Deck ${k.toUpperCase()} laden`,
    );
    knoepfe.append(knopf);
  }
  zeile.append(knoepfe);
  return zeile;
}

/** Der zuletzt bestellte Pfad je Deck: `trackLoaded` nennt nur den Namen. @type {Map<string, {id: number, pfad: string}>} */
const ladePfade = new Map();

/**
 * Welche Datei auf einem Deck liegt, über ein Neuladen der Seite hinweg. Es gilt nur für genau diese Ladung: Die
 * Ladegeneration zählt je Start der Engine wieder von vorn, darum gehören Länge und Ladedauer dazu.
 */
const titelKennung = (t) => JSON.stringify([t.name, t.frames, t.generation, t.ladedauerMs]);
function titelPfadMerken(deck, t, pfad) {
  try { sessionStorage.setItem(`hades-titelpfad-${deck}`, JSON.stringify([titelKennung(t), pfad])); } catch { /* gesperrt oder voll: Nach dem Neuladen fehlt der Pfad, mehr nicht. */ }
}
function titelPfadGemerkt(deck, t) {
  try {
    const [kennung, pfad] = JSON.parse(sessionStorage.getItem(`hades-titelpfad-${deck}`) ?? '[]');
    return kennung === titelKennung(t) ? pfad : null;
  } catch { return null; }
}

/**
 * Lädt einen Track und merkt sich, dass dieses Deck gerade lädt.
 *
 * Das Laden dauert Sekunden (etwa 2,5 s für fünf Minuten Audio). Ohne ein Zeichen
 * am Deck sieht der Klick wirkungslos aus, und man klickt noch einmal.
 *
 * @param {string} deck
 * @param {string} pfad
 * @param {string} name
 */
function ladeInDeck(deck, pfad, name) {
  const id = neueId();
  bibHoeren.halt();
  stueckAmDeck.gibFrei(deck);
  if (sende(loadTrack(id, deck, pfad), `Deck ${deck.toUpperCase()}: „${name}" wird geladen …`)) {
    zustand.laedt.set(id, deck);
    ladePfade.set(deck, { id, pfad });
    bibDockGeladen();
    // Für „Zuletzt geladen“ in der Seitenleiste.
    bibZuletztMerken(pfad, name);
    // Der neue Versuch nimmt den Satz des letzten weg.
    bedienungen.get(deck)?.loescheMeldung();
    zustand.schmutzig = true;
  }
}

/** Die offene Frage an einem spielenden Deck. @type {{deck: string, tat: string, zeit: number, zurueck: () => void}|null} */
let deckFrage = null;

/**
 * Darf das Deck sein Stück hergeben? Ein stehendes sofort. Ein spielendes fragt zuerst: Der erste Griff sagt am Deck, was gleich
 * geschähe, derselbe Griff noch einmal tut es.
 *
 * @param {string} deck
 * @param {string} tat was geschehen soll; ein anderer Titel ist eine andere Tat und fragt neu
 * @param {string} wort wie man es bestätigt
 * @param {HTMLElement|null} [griff] der Knopf unter der Hand; er zeigt die Frage mit
 */
function deckGibtHer(deck, tat, wort, griff = null) {
  const jetzt = performance.now(), offen = deckFrage?.deck === deck && deckFrage.tat === tat ? deckFrage : null;
  // Der zweite Schlag eines Doppelklicks ist keine Antwort, eine gehaltene Eingabetaste auch nicht (siehe `fragtEinmalNach`).
  if (offen && jetzt - offen.zeit < NACHFRAGE_RUHE_MS) { offen.zeit = jetzt; return false; }
  deckFrage?.zurueck();
  if (offen || zustand.decks.get(deck)?.laeuft !== true) return true;
  const satz = `Deck ${deck.toUpperCase()} spielt: ${wort}`, leiste = bedienungen.get(deck);
  const inhalt = griff ? [...griff.childNodes] : [], titel = griff?.title ?? '';
  // Der Griff behält seine Breite: Sonst schrumpfte „Laden“ auf das Zeichen, und die Antwort träfe daneben.
  if (griff) { griff.style.minWidth = `${griff.offsetWidth}px`; griff.dataset.rueckfrage = 'true'; griff.title = satz; griff.replaceChildren(symbol('warnung', 14)); }
  leiste?.zeigeMeldung(satz);
  const uhr = setTimeout(() => deckFrage?.zurueck(), DECK_RUECKFRAGE_MS);
  deckFrage = { deck, tat, zeit: jetzt, zurueck() {
    clearTimeout(uhr);
    deckFrage = null;
    if (griff) { delete griff.dataset.rueckfrage; griff.style.minWidth = ''; griff.title = titel; griff.replaceChildren(...inhalt); }
    if (leiste?.e.meldung?.textContent === satz) leiste.loescheMeldung();
  } };
  return false;
}

/** Fragt die Trefferliste neu ab. */
function frageBibliothekAb() {
  sende(
    libList(
      neueId(),
      el['bib-suche']?.value ?? '',
      el['bib-playlist']?.value || null,
      // Was die Engine nicht ordnen kann (Album, Schlagworte, Analyse, Datei), ordnet das Fenster;
      // an die Engine geht dann `name`.
      engineOrdnung(bibSortierung.nach),
      bibSortierung.absteigend,
    ),
    null,
  );
}

// -- Die Trefferliste ordnen -------------------------------
//
// Sortiert wird im Server, nicht hier - er hat die Rohwerte.

/** @type {{nach: string, absteigend: boolean}} */
const bibSortierung = { nach: 'name', absteigend: false };

/** Welche Spalte welchen Pfeil traegt, und was der Titel sagt. */
function zeichneSortierkoepfe() {
  for (const knopf of document.querySelectorAll('.bib-sort')) {
    const nach = knopf.getAttribute('data-sort');
    const aktiv = nach === bibSortierung.nach;
    const wort = knopf.dataset.wort ?? (knopf.dataset.wort = knopf.textContent.trim());
    // Der Pfeil steht IM Text, nicht daneben: Eine Vorlesung liest den
    // Knopf vor, und "BPM aufsteigend" ist eine Aussage - ein farbiger
    // Rand waere keine (WCAG 1.4.1).
    const text = aktiv ? `${wort} ${bibSortierung.absteigend ? '\u2193' : '\u2191'}` : wort;
    if (knopf.textContent !== text) knopf.textContent = text;
    knopf.setAttribute('aria-pressed', String(aktiv));
    const satz = aktiv
      ? `Nach ${wort} geordnet, ${bibSortierung.absteigend ? 'absteigend' : 'aufsteigend'}. Noch einmal dreht die Richtung.`
      : `Nach ${wort} ordnen`;
    knopf.title = satz;
    // Fuer eine Vorlesung sagt der Knopf, was er tut - nicht nur, wie die
    // Spalte heisst.
    //
    // Das Wort allein stuende sonst zweimal in derselben Kachel: einmal als
    // Beschriftung des Filterfeldes ("Tonart", Kombinationsfeld) und einmal hier.
    knopf.setAttribute('aria-label', satz);
  }
}

document.querySelector('.bib-kopf')?.addEventListener('click', (ereignis) => {
  const knopf = ereignis.target.closest?.('.bib-sort');
  const nach = knopf?.getAttribute('data-sort');
  if (!nach) return;
  // Dieselbe Spalte noch einmal dreht die Richtung - der uebliche Griff.
  // Eine andere Spalte faengt aufsteigend an: Wer nach BPM ordnet, sucht
  // meist den langsamsten, nicht den schnellsten.
  if (bibSortierung.nach === nach) {
    bibSortierung.absteigend = !bibSortierung.absteigend;
  } else {
    bibSortierung.nach = nach;
    bibSortierung.absteigend = false;
  }
  zeichneSortierkoepfe();
  frageBibliothekAb();
});

zeichneSortierkoepfe();

// ── Die Rampe ────────────────────────────────────────────────────────
//
// Zwei Punkte, eine Gerade — kein Kurven-Editor. Waagerecht liegt der Schritt,
// senkrecht der Wert.

/** Wie breit ein Griff ist — dieselbe Zahl wie in `.seq-rampe-griff`. */
const GRIFF = 14;

/** Wird gerade ein Griff gezogen? Dann schreibt der Bericht nicht dazwischen. */
let haeltRampe = null;

let rampeEigen = null;

/** Die Rampe aus dem Bericht, oder die zuletzt selbst gestellte. */
function rampenStand() {
  const a = zustand.sequenzer?.automation;
  if (haeltRampe && rampeEigen) return rampeEigen;
  if (!a) return rampeEigen ?? { an: false, ziel: 'bassFilter', von: 0, bis: 1, start: 0, laenge: SEQ_SCHRITTE };
  return a;
}

/** Schickt die Rampe, wie sie gerade steht. */
function sendeRampe(aenderung) {
  const a = { ...rampenStand(), ...aenderung };
  rampeEigen = a;
  sende(seqAutomation(neueId(), a), null);
}

function zeichneRampe(bedienbar) {
  const a = rampenStand();
  const an = Boolean(a.an);

  if (el['seq-auto-an']) {
    el['seq-auto-an'].disabled = !bedienbar;
    if (el['seq-auto-an'].checked !== an) el['seq-auto-an'].checked = an;
  }
  if (el['seq-auto-ziel']) {
    el['seq-auto-ziel'].disabled = !bedienbar || !an;
    if (el['seq-auto-ziel'].value !== a.ziel) el['seq-auto-ziel'].value = a.ziel;
  }
  for (const ende of ['von', 'bis']) {
    const griff = el[`seq-rampe-${ende}`];
    if (griff) griff.disabled = !bedienbar || !an;
  }
  el['seq-rampe']?.setAttribute('data-an', String(an));

  // Die Griffe stehen in Prozent des Streifens: waagerecht der Schritt,
  // senkrecht der Wert. `bottom` und nicht `top`, weil ein hoher Wert oben
  // liegen soll — eine Rampe, die beim Steigen fällt, wäre eine Lüge.
  const x = (schritt) => (schritt / (SEQ_SCHRITTE - 1)) * 100;
  const vonX = x(a.start);
  const bisX = x(Math.min(SEQ_SCHRITTE - 1, a.start + a.laenge));
  setzeGriff(el['seq-rampe-von'], vonX, a.von * 100);
  setzeGriff(el['seq-rampe-bis'], bisX, a.bis * 100);

  // Die Linie läuft waagerecht weiter, wo die Rampe schon fertig ist —
  // dort gilt der Endwert, und das soll man sehen.
  if (el['seq-rampe-pfad']) {
    const y = (w) => 100 - w * 100;
    const punkte = [
      `0,${y(a.von)}`,
      `${vonX},${y(a.von)}`,
      `${bisX},${y(a.bis)}`,
      `100,${y(a.bis)}`,
    ].join(' ');
    if (el['seq-rampe-pfad'].getAttribute('points') !== punkte) {
      el['seq-rampe-pfad'].setAttribute('points', punkte);
    }
  }

  if (el['seq-rampe-text']) {
    const name = a.ziel === 'lautstaerke' ? 'Lautstärke' : 'Bass-Filter';
    const text = an
      ? `${name}: ${Math.round(a.von * 100)} % → ${Math.round(a.bis * 100)} %, ` +
        `Schritt ${a.start + 1} bis ${Math.min(SEQ_SCHRITTE, a.start + a.laenge + 1)}`
      : 'aus';
    if (el['seq-rampe-text'].textContent !== text) el['seq-rampe-text'].textContent = text;
  }
}

/**
 * Setzt einen Griff auf seine Stelle und schreibt sie für Screenreader mit.
 *
 * Als Anteile 0…1 und nicht als Prozent: Das CSS rechnet daraus die um die
 * Griffbreite verkürzte Bahn, damit der Griff am Rand nicht halb heraushängt.
 */
function setzeGriff(griff, prozentX, prozentY) {
  if (!griff) return;
  griff.style.setProperty('--x', String(prozentX / 100));
  griff.style.setProperty('--y', String(prozentY / 100));
  griff.setAttribute('aria-valuenow', String(Math.round(prozentY)));
}

/** Zeichnet den Sequenzer aus dem zuletzt gemeldeten Zustand. */
/**
 * Bestückt den Klangabschnitt einer Zeile.
 *
 * Nur, wenn sich der Klang geändert hat. Der Statusbericht kommt zehnmal je
 * Sekunde; würde hier jedes Mal neu gebaut, verlöre man einen Schieber unter dem
 * Finger, sobald man ihn anfasst.
 *
 * @param {number} nr Die Spur.
 * @param {string} art Der Klang, der auf ihr liegt.
 * @param {boolean} bedienbar Ob die Verbindung steht.
 * @param {number[]|null} werte Die Reglerwerte aus dem Statusbericht.
 */
/**
 * Die Stufe, die einem Wert am nächsten liegt — als Zeichenkette für `value`.
 *
 * Die Engine rastet selbst und meldet den gerasteten Wert zurück; ankommen kann
 * trotzdem eine Zahl, die keiner Option wörtlich gleicht — `2/3` schreibt sich
 * als `0.6666667`, und `String(0.6666666865348816)` ist etwas anderes als das, was
 * im `value` steht. Verglichen wird deshalb der Abstand, nicht der Text.
 */
function naechsteStufe(stufen, wert) {
  let beste = stufen[0];
  let abstand = Math.abs(wert - beste.wert);
  for (const s of stufen) {
    const d = Math.abs(wert - s.wert);
    if (d < abstand) {
      abstand = d;
      beste = s;
    }
  }
  return String(beste.wert);
}

function bestueckeKlangfach(nr, art, bedienbar, werte, hasSample = false) {
  const fach = klangReglerFelder[nr];
  if (!fach) return;
  const stimme = SEQ_STIMMEN[nr];
  const regler = hasSample ? [] : KLANG_REGLER[art] ?? [];
  const signature = `${art}:${hasSample}:${instrumentCatalogVersion()}`;
  if (fach.dataset.wissen !== signature) {
    fach.dataset.wissen = signature;
    fach.dataset.klang = art;
    fach.dataset.sample = String(hasSample);
    fach.replaceChildren();
    if (regler.length === 0) {
      const hinweis = document.createElement('span');
      hinweis.className = 'seq-klangfach-leer';
      hinweis.textContent = hasSample ? 'Das geladene Sample hat Vorrang. Synthregler wirken darauf nicht.'
        : 'Dieser Klang hat keine eigenen Regler.';
      fach.append(hinweis);
    }
    for (const r of regler) {
      const kasten = document.createElement('div');
      kasten.className = 'seq-zug-band';

      const schild = document.createElement('span');
      schild.className = 'seq-zug-schild';
      // Die Einheit steht hinter dem Wert, nicht noch einmal am Namen; Wirkung, Bereich und Normalwert zeigt der Zeiger.
      schild.textContent = r.name;
      if (r.wirkung) {
        kasten.title = `${r.wirkung}\n${formatParameterValue(r, r.min)} bis ${formatParameterValue(r, r.max)}, normal ${
          formatParameterValue(r, r.vorgabe)}`;
      }
      kasten.append(schild);

      if (r.stufen) {
        // Ein gerasteter Regler ist eine Liste, kein Schieber. Das Verhältnis des
        // E-Pianos kennt fünf gültige Werte und nichts dazwischen.
        const wahl = document.createElement('select');
        wahl.className = 'seq-zug-wahl';
        wahl.dataset.rolle = `seq-klang-${r.wert}`;
        wahl.dataset.stimme = String(nr);
        wahl.setAttribute('aria-label', `${r.name} des Klangs auf Spur ${nr + 1}`);
        for (const st of r.stufen) {
          const option = document.createElement('option');
          option.value = String(st.wert);
          option.textContent = st.name;
          // Die Vorgabe wird gesetzt, nicht abgewartet. Ein frisch gebautes `select`
          // steht sonst auf seiner ersten Option, und ohne Verbindung bliebe es dabei.
          if (r.vorgabe !== undefined && st.wert === r.vorgabe) {
            option.defaultSelected = true;
            option.selected = true;
          }
          wahl.append(option);
        }
        wahl.addEventListener('change', () => {
          const gewaehlt = wahl.selectedOptions[0]?.textContent ?? wahl.value;
          sende(
            seqKlangParam(neueId(), stimme.wert, r.wert, Number(wahl.value)),
            `Spur ${nr + 1} ${r.name}: ${gewaehlt}`,
          );
        });
        kasten.append(wahl);
        fach.append(kasten);
        continue;
      }

      // Tausendstel als ganze Zahlen, wie die Bänder daneben: Die Rastung
      // des Mausrads richtet sich an `step` aus.
      const schieber = document.createElement('input');
      schieber.type = 'range';
      schieber.className = 'schieber seq-zug-regler';
      schieber.min = '0';
      schieber.max = '1000';
      schieber.step = '1';
      schieber.dataset.rolle = `seq-klang-${r.wert}`;
      schieber.dataset.stimme = String(nr);
      schieber.setAttribute('aria-label', `${r.name} des Klangs auf Spur ${nr + 1}`);
      const ausWert = (w) => Math.round(((w - r.min) / (r.max - r.min)) * 1000);
      const zuWert = (s) => r.min + (Number(s) / 1000) * (r.max - r.min);
      schieber.value = String(ausWert(r.min));

      const zahl = document.createElement('span');
      zahl.className = 'seq-klangfach-zahl';
      const zeige = () => {
        const w = zuWert(schieber.value);
        zahl.textContent = formatSoundValue(r, w);
      };
      schieber.addEventListener('input', () => {
        zeige();
        sende(
          seqKlangParam(neueId(), stimme.wert, r.wert, zuWert(schieber.value)),
          `Spur ${nr + 1} ${r.name}: ${zahl.textContent}`,
        );
      });
      zeige();
      kasten.append(schieber, zahl);
      fach.append(kasten);
    }
    const description = instrumentDescription(art);
    if (description && !hasSample) {
      fach.title = `${description.huellkurve} ${description.polyphonie} Gemeinsamer Pool: ${description.polyphoniePool} Noten.`;
    }
  }

  // Die Werte und die Freigabe kommen bei jedem Bericht — der Aufbau nur
  // beim Wechsel.
  //
  // Gesucht wird über `data-rolle`, nicht über die Reihenfolge der Schieber.
  for (const r of regler) {
    const griff = fach.querySelector(`[data-rolle="seq-klang-${r.wert}"]`);
    if (!griff) continue;
    const reason = inactiveParameterReason(art, r.wert, werte);
    // Gerade ohne Wirkung heißt nicht gesperrt. Der Regler bleibt bedienbar und trägt
    // sichtbar „ohne Wirkung“ samt Grund unter sich.
    setzAus(griff, !bedienbar);
    const kasten = griff.closest('.seq-zug-band');
    setzDaten(kasten, 'ohneWirkung', String(Boolean(reason)));
    let notiz = kasten?.querySelector('.seq-zug-wirkung');
    if (kasten && !notiz && reason) {
      notiz = document.createElement('span');
      notiz.className = 'seq-zug-wirkung';
      kasten.append(notiz);
    }
    if (notiz) {
      setzText(notiz, reason ? `Derzeit ohne Wirkung: ${reason}` : '');
      if (notiz.hidden !== !reason) notiz.hidden = !reason;
    }
    const label = `${soundControlLabel(r)} des Klangs auf Spur ${nr + 1}${reason ? `. Derzeit ohne Wirkung: ${reason}` : ''}`;
    if (griff.getAttribute('aria-label') !== label) griff.setAttribute('aria-label', label);
    const w = werte ? werte[r.platz] : null;
    if (typeof w !== 'number' || griff === document.activeElement) continue;
    if (r.stufen) {
      const stufe = naechsteStufe(r.stufen, w);
      if (griff.value !== stufe) griff.value = stufe;
      continue;
    }
    const stellung = String(Math.round(((w - r.min) / (r.max - r.min)) * 1000));
    if (griff.value !== stellung) {
      griff.value = stellung;
      griff.dispatchEvent(new Event('anzeige'));
      const zahl = griff.parentElement?.querySelector('.seq-klangfach-zahl');
      if (zahl) {
        zahl.textContent = formatSoundValue(r, w);
      }
    }
  }
}

/**
 * Klang, Sample, Choke und Freigabe einer Spur aus dem Bericht; ihren Kanalzug stellt die Mischung (`stelleSpurZug`), denn zwei
 * Stellen mit derselben Zahl laufen irgendwann auseinander. Ein Feld, in dem gerade jemand steht, wird nicht überschrieben.
 */
function zeichneSpur(nr, s, bedienbar) {
  const klang = s?.klaenge?.[nr] ?? klangVorgabe(nr), werte = s?.klangWerte?.[nr] ?? null, clip = seqMaskBit(s, 'clips', nr);
  // Welches Preset die Engine meldet - staerker als jeder Vergleich der
  // Reglerzahlen, weil sie es selbst gesetzt hat.
  klangWahlen[nr].update(klang, werte, bedienbar, clip, s?.presets?.[nr] ?? null, s?.kanalzug?.seqStimmeGainDb?.[nr], zustand.seqEditorDeck || 'global');
  // `bestueckeKlangfach` steigt aus, wenn schon die richtigen Regler dastehen - sonst baute jeder
  // Statusbericht zehnmal je Sekunde dieselben Schieber neu, und wer
  // einen davon gerade haelt, verlöre ihn unter dem Finger.
  bestueckeKlangfach(nr, klang, bedienbar, werte, clip);
  zeichneSampleKnopf(nr, bedienbar);
  // Die Spielweise hat kein Statusfeld: Der Callback fuehrt sie, meldet sie aber
  // nicht zurueck. Deshalb wird hier nur freigegeben und nie zurueckgeschrieben —
  // ein geratener Wert waere eine zweite Wahrheit ueber etwas, das die Oberflaeche
  // selbst gesetzt hat.
  setzAus(spielweiseFelder[nr], !bedienbar);
  const choke = chokeFelder[nr], gruppe = s?.choke?.[nr];
  setzAus(choke, !bedienbar);
  if (typeof gruppe === 'number' && choke !== document.activeElement && choke.value !== String(gruppe)) choke.value = String(gruppe);
  const { baender, filter, typ, send } = seqZuege[nr];
  for (const feld of [...baender.flatMap((b) => [b.regler, b.kill]), filter, typ, send]) setzAus(feld, !bedienbar);
}

function zeichneSequenzer(bedienbar, voll = true) {
  const tafelDa = seqTafelMerker ? seqTafelMerker() : true;
  const auswahl = document.getElementById('seq-editor-deck');
  const aktivieren = document.getElementById('seq-editor-aktivieren');
  if (auswahl) {
    const signatur = aktiveDecks.join(',');
    if (auswahl.dataset.decks !== signatur) {
      auswahl.replaceChildren(
        Object.assign(document.createElement('option'), { value: '', textContent: 'Global' }),
        ...aktiveDecks.map((deck) => Object.assign(document.createElement('option'), {
          value: deck, textContent: `Deck ${deck.toUpperCase()}`,
        })),
      );
      auswahl.dataset.decks = signatur;
      if (zustand.seqEditorDeck && !aktiveDecks.includes(zustand.seqEditorDeck)) {
        klaviaturAus();
        zustand.seqEditorDeck = '';
        zustand.sequenzer = seqEditorStatus(zustand.seqLetzterBericht, '');
      }
    }
    if (auswahl.value !== zustand.seqEditorDeck) auswahl.value = zustand.seqEditorDeck;
    setzAus(auswahl, !bedienbar);
  }
  const deckEditor = zustand.seqEditorDeck !== '';
  if (aktivieren) {
    zeigeWennNoetig(aktivieren, !(!deckEditor || Boolean(zustand.sequenzer)));
    setzAus(aktivieren, !bedienbar);
  }
  // Warum der Sequenzer nicht bedienbar ist, sagt das Studio selbst — dafür braucht
  // es die Gründe getrennt, die die nächste Zeile zu einem Bit macht.
  const sperrgrund = !bedienbar ? (zustand.verbindung === Zustand.VERBUNDEN ? 'ohneAudio' : 'getrennt')
    : deckEditor && !zustand.sequenzer ? 'deckOhneSequenzer' : null;
  bedienbar = bedienbar && (!deckEditor || Boolean(zustand.sequenzer));
  seqStimmwahl.abgleichen(zustand.seqEditorDeck, zustand.sequenzer?.stimmen ?? SEQ_VORGABE_STIMMEN,
    () => seqArbeitsplatz?.darfStimmeWechseln() ?? true);
  zeichnePlatzKnoepfe(bedienbar);

  const s = zustand.sequenzer;
  const laeuft = s?.laeuft ?? false;
  // Wie viele Stimmen die Engine führt — die Schleifen unten laufen nur über
  // diese, nicht über alle 64 möglichen Plätze.
  const aktiv = Math.max(0, Math.min(SEQ_STIMMEN.length, Number.isFinite(s?.stimmen) ? s.stimmen : SEQ_VORGABE_STIMMEN));

  // Die Spurkarten spiegeln nur den Bericht und die Freigabe: Gezeichnet werden sie bei neuem Bericht, neuer Freigabe oder
  // Stimmenzahl, anderem Sequenzer oder wieder sichtbarer Fläche, nicht in jedem vollen Bild.
  const stimmenStand = [s, bedienbar, tafelDa, aktiv, zustand.seqEditorDeck];
  const stimmenNeu = voll && tafelDa && !stimmenStand.every((x, i) => x === seqStimmenStand[i]);
  if (stimmenNeu) seqStimmenStand = stimmenStand;

  // Mit dem Studio gehört der Knopf dem Projekteditor (er fängt den Klick ab und
  // zeigt den Lauf der Zeitlinie). Schriebe diese Stelle weiter, kippten Text und
  // Sperre in jedem Bild zweimal hin und her.
  if (el['seq-start'] && !seqArbeitsplatz) {
    setzAus(el['seq-start'], !bedienbar);
    setzText(el['seq-start'], laeuft ? 'Stopp' : 'Start');
    setzAttr(el['seq-start'], 'aria-pressed', String(laeuft));
    el['seq-start'].classList.toggle('knopf-aktiv', laeuft);
  }
  for (const steuer of [
    el['seq-bpm'], el['seq-gain'],
    // Das Effektpaar der Stimmen - vier Griffe, dieselbe Freigabe wie alles andere am
    // Sequenzer.
    seqFxEl('echo'), seqFxEl('hall'), seqFxEl('beats'),
    seqFxEl('laenge'), seqFxEl('daempfung'),
  ]) {
    setzAus(steuer, !bedienbar);
  }

  // Die Clips. Was aufliegt, sagt die Maske aus dem Callback - die Namen daneben
  // sind nur Beschriftung.
  {
    // Die offene Sample-Wahl hängt auch an der eigenen Wahl der Spur, nicht nur am Bericht.
    if (tafelDa) zeichneSampleAbnehmen();
    const namen = zustand.sequenzer?.clipNamen ?? [];
    if (el['seq-clip-stand'] && tafelDa) {
      // Die Maske kommt als zwei u32-Wörter (`clips` und `clipsHoch`); `seqMaskBit`
      // liest beide.
      const belegt = SEQ_STIMMEN.slice(0, aktiv)
        .map((s, i) => (seqMaskBit(zustand.sequenzer, 'clips', i) ? `${s.name}: ${namen[i] || 'Clip'}` : null))
        .filter(Boolean);
      // „Alle vier" waere falsch: Es koennen acht sein, und die freien klingen nicht
      // gebaut, sondern gar nicht.
      const text = belegt.length === 0
        ? 'Keine Spur trägt einen Clip.'
        : `${belegt.join(' · ')}.`;
      if (el['seq-clip-stand'].textContent !== text) {
        setzText(el['seq-clip-stand'], text);
      }
    }
  }
  zeichneRampe(bedienbar);

  // Das Tempo kommt aus dem Status, nicht aus der eigenen Erinnerung: Auch ein
  // Muster, ein Projekt oder ein zweites Fenster stellt es um. Nicht
  // geschrieben wird, solange jemand den Regler hält — sonst zerrte der
  // Bericht daran.
  if (s && Number.isFinite(s.bpm) && !haeltSeqBpm) {
    zustand.seqBpm = s.bpm;
    const stufen = String(Math.round(s.bpm * 10));
    if (el['seq-bpm'] && el['seq-bpm'].value !== stufen) el['seq-bpm'].value = stufen;
  }
  if (el['seq-bpm-wert']) {
    setzText(el['seq-bpm-wert'], `${zustand.seqBpm.toFixed(1).replace('.', ',')} BPM`);
  }
  setzText(el['seq-gain-wert'], dezibel(zustand.seqGainDb));
  // Die Fader je Stimme — Beschriftung und Bedienbarkeit an derselben Stelle wie
  // beim Regler darüber.
  if (tafelDa) zeichneStimmenPegel(bedienbar, aktiv);
  // Und die Ausgabe, aus demselben Grund an derselben Stelle.
  zeichneSeqZiel(bedienbar);

  // Aus dem Bericht, nicht aus der eigenen Erinnerung.
  const stimmenZahl = Number.isFinite(s?.stimmen) ? s.stimmen : SEQ_VORGABE_STIMMEN;
  if (stimmenZahl !== zustand.seqStimmen) {
    zustand.seqStimmen = stimmenZahl;
    if (sampleZiel !== null && sampleZiel >= stimmenZahl) schliesseSampleWahl();
  }
  zeichneStimmenZahl(bedienbar);
  if (!bedienbar) neueStimmeFokus.cancel();
  const neueStimme = neueStimmeFokus.observe(stimmenZahl);
  if (neueStimme !== null) {
    // Nach dem bestaetigten Einblenden, ohne Klang-, Noten- oder Startbefehl.
    requestAnimationFrame(() => klangFelder[neueStimme]?.focus());
  }

  // Klang, Sample, Choke und Freigabe je Spur, nur wo es eine Karte gibt und nur bei neuem Bericht oder neuer Freigabe.
  if (stimmenNeu) for (const [nr, da] of klangWahlen.entries()) if (da && nr < aktiv) zeichneSpur(nr, s, bedienbar);

  // Pegel und Ziel gehören dem globalen Sequenzer; ein Deck-Sequenzer klingt durch den Kanalzug seines Decks.
  if (deckEditor) {
    for (const steuer of document.querySelectorAll('#seq-gain, #seq-ziel')) {
      if ('disabled' in steuer) steuer.disabled = true;
    }
  }
  // Stimmenkanalzug und FX gehören zum gewählten Sampler. Ohne seinen
  // bestätigten Spiegel bleiben diese Regler zu, auch bei einer alten Engine.
  if (deckEditor && !s?.kanalzug) {
    for (const steuer of document.querySelectorAll('.seq-zug-kill, [data-rolle="seq-pegel"], [data-rolle^="seq-zug-"], [data-rolle^="seqfx-"]')) {
      if ('disabled' in steuer) steuer.disabled = true;
    }
  }
  seqArbeitsplatz?.zeichne(s, { bedienbar, stimme: rollStimmeNr(), sperrgrund, deck: zustand.seqEditorDeck, kanal: aktiveDecks.indexOf(zustand.seqZiel) + 1, audio: zustand.audio });
  // Erst nach dem Zeichnen melden; eine Annahme ist noch keine Anzeige.
  const anzeige = seqStimmwahl.anzeige(zustand.seqEditorDeck, s?.stimmen ?? SEQ_VORGABE_STIMMEN);
  const stimmwahlBild = JSON.stringify(anzeige);
  if (zustand.verbindung === Zustand.VERBUNDEN && stimmwahlBild !== seqStimmwahlMeldung && sende({type: 'seqStimmeGezeigt',
    id: neueId(), seqDeck: zustand.seqEditorDeck || null, stimme: anzeige.stimme,
    nr: anzeige.nr, wartet: anzeige.wartet}, null)) seqStimmwahlMeldung = stimmwahlBild;
}

/**
 * Das schlanke Bild des Sequenzers: nur die Köpfe, kein Stimmenplatz, keine Steuerung. Alles andere spiegelt Bericht
 * und Bedienung, und beide setzen `schmutzig`.
 */
function zeichneSequenzerKopf() {
  if (seqTafelMerker && !seqTafelMerker()) return;
  seqArbeitsplatz?.zeichneKopf(zustand.sequenzer);
}

/**
 * Welcher Schritt gerade leuchtet.
 *
 * Dieselbe Ausnahme wie bei der Abspielposition (siehe Kopf dieser Datei):
 * Der Bericht kommt zehnmal je Sekunde, ein Schritt dauert aber nur
 * `60 / (bpm × 4)` Sekunden — bei 145 BPM sind das 9,7 Schritte je
 * Sekunde, bei 220 BPM 14,7. Ohne Überbrückung überspringt das Licht
 * Schritte, und wer beim Programmieren mitzählt, zählt falsch.
 *
 * @param {{schritt?: number, bpm?: number}|null} s
 * @returns {number}
 */
function laufenderSchritt(s) {
  const gemeldet = s?.schritt ?? 0;
  const bpm = s?.bpm ?? 0;
  if (zustand.veraltet || !(bpm > 0)) return gemeldet;
  // Ab 15 ms Ausgabelatenz der Schritt, den man hört.
  const gehoert = hoerPult.schritt(performance.now());
  if (gehoert !== null) return gehoert;
  const proSekunde = (bpm * 4) / 60;
  const seit = (performance.now() - zustand.gemeldetUm) / 1000;
  const weiter = Math.min(SEQ_SCHRITTE - 1, Math.floor(seit * proSekunde));
  return (gemeldet + weiter) % SEQ_SCHRITTE;
}

// Die Mastersäule: links und rechts getrennt aus `audio.stereo` (derselbe Abgriff wie „Prüfen“), Zahl und CLIP aus der
// Summe vor der Klemmung. Nennt der Bericht keine Seiten, zeigen beide Balken die Summe.
const masterAnzeige = new Pegelanzeige({ rms: null, spitze: null, zahl: el['master-zahl'], clip: el['master-clip'] });
const masterLinks = new Pegelanzeige({ rms: el['master-rms'], spitze: el['master-spitze'], zahl: null, clip: null });
const masterRechts = new Pegelanzeige({ rms: el['master-rms-r'], spitze: el['master-spitze-r'], zahl: null, clip: null });
const pegelverlauf = new Pegelverlauf(document.getElementById('pult-verlauf'));
const beatphase = new Beatphase(document.getElementById('pult-phase'));

/** Übernimmt die Pegel, die jetzt klingen. Wahr heißt: Die Anzeigen haben etwas Neues. */
function uebernimmGehoertePegel(jetzt) {
  const neu = pegelSchlange.faellig(jetzt);
  for (const p of neu) pegelverlauf.nimm(p.master, p.um);
  if (neu.length) gehoertePegel = neu.at(-1);
  return neu.length > 0;
}

function zeichneMastersaeule() {
  const summe = gehoertePegel.master, s = stereoBild(gehoertePegel.audio);
  masterAnzeige.aktualisiere(summe);
  pegelverlauf.zeichne();
  masterLinks.aktualisiere(s.links === null ? summe : { spitze: s.links, rms: s.rmsLinks ?? 0, gehalten: 0 });
  masterRechts.aktualisiere(s.rechts === null ? summe : { spitze: s.rechts, rms: s.rmsRechts ?? 0, gehalten: 0 });
}

/**
 * Der Eingangspegel in der Aufnahme-Karte.
 *
 * Dieselbe Klasse wie an der Summe und am Kanal — die Anzeige soll man
 * nicht zweimal lernen müssen. Ihr Zweck ist das Einpegeln vor dem
 * Take, deshalb läuft sie, sobald ein Mikrofon gewählt ist, und nicht erst
 * bei laufender Aufnahme.
 */
const mikroAnzeige = new Pegelanzeige({
  rms: el['mic-pegel-rms'],
  spitze: el['mic-pegel-spitze'],
  zahl: el['mic-pegel-zahl'],
  clip: el['mic-pegel-clip'],
});

// ── Umrechnung Schieber ↔ Frequenz ───────────────────────────────────
// Logarithmisch, damit sich der Weg musikalisch gleichmässig anfühlt:
// eine Oktave ist überall gleich breit.

/** @param {number} pos
   @returns {number} Hertz */
function schieberZuHz(pos) {
  const anteil = pos / SCHIEBER_MAX;
  return Grenzen.HZ_MIN * (Grenzen.HZ_MAX / Grenzen.HZ_MIN) ** anteil;
}

/** @param {number} hz
   @returns {number} Schieberposition */
function hzZuSchieber(hz) {
  const anteil = Math.log(hz / Grenzen.HZ_MIN) / Math.log(Grenzen.HZ_MAX / Grenzen.HZ_MIN);
  return Math.round(anteil * SCHIEBER_MAX);
}

// ── Verbindung ───────────────────────────────────────────────────────

const verbindung = verbinde({
  beiZustand(neu, hinweis = '', epoche, grund = '') {
    signalweg?.verbindung(epoche);
    zustand.verbindung = neu;
    zustand.hinweis = hinweis;
    if (neu === Zustand.VERBUNDEN) zustand.trennGrund = '';
    else if (neu === Zustand.GETRENNT) zustand.trennGrund = grund;
    if (neu !== Zustand.VERBUNDEN) {
      aufnahmeBestellung.reset();aufnahmeAuto.reset();zustand.recDateien=[];
      stereoPruefung?.getrennt();
      zustand.rttMs = null;
      zustand.geraeteAnschlussGemeldet = null;
      zustand.geraeteprofil = zustand.cueProfil = zustand.boothProfil = zustand.micProfil = null;
      for (const key of ['geraetWechselId','cueWechselId','boothWechselId','micWechselId']) zustand[key] = null;
      zustand.micAbsage = '';
      if (el['puffer-hinweis']) el['puffer-hinweis'].textContent = 'unbekannt';
      // Ohne Leitung kommen keine Berichte mehr — ein stehender Herzschlag
      // sagt dann nichts über den Audio-Thread. Sonst stünde „kein Ton“
      // dauerhaft da, nachdem einmal die Verbindung abriss.
      zustand.herzschlag = null;
      zustand.herzStill = 0;
      // Ohne Leitung kommt keine Antwort mehr — die Erfolgstexte verfallen.
      erwartet.clear();
      // Und ein laufender Ladevorgang verfällt mit.
      zustand.laedt.clear();
      for (const b of bedienungen.values()) {
        b.loopEditor?.getrennt();
        b.wellenAbrufNr = (b.wellenAbrufNr ?? 0) + 1;
        b.grafikLauf?.stop();
        b.geholteUrl = null;
      }
      // Und ein laufendes Einlesen verfällt genauso. `bibLiest` sperrt den
      // Einlesen-Knopf und beschriftet ihn mit „liest ein …".
      if (zustand.bibLiest) {
        zustand.bibLiest = false;
        zustand.bibMeldung =
          'Verbindung weg — ob das Einlesen weiterläuft, ist von hier nicht zu sehen.';
      }
      // Der letzte bekannte Stand ist unvollständig, aber wahr.
      zustand.veraltet = true;
      // Ein Pegel ist eine Messung von jetzt. Einen eingefrorenen stehen zu
      // lassen wäre die gröbste der Lügen: Er sähe aus wie eine Messung.
      zustand.master = null;
      for (const [k, d] of zustand.decks) zustand.decks.set(k, { ...d, pegel: null });
      pegelSchlange.leeren();
      gehoertePegel = KEINE_PEGEL;
      offen.clear();
      pultDateien.verbindungWeg();
      signalweg?.getrennt(epoche);
      aufnahmeSchnitt?.abbrechen();
    } else {
      zustand.veraltet = false;
    }
    zustand.schmutzig = true;
  },

  beiEreignis(ereignis, epoche) {
    if (ereignis.type === 'aufnahmeGeprueft') {
      if (ereignis.ok === false) {
        const grund = `Aufnahmeprüfung: ${nurName(ereignis.datei)} — ${ereignis.grund ?? 'Datei nicht vollständig lesbar'}`;
        if (!zustand.recPruefId || ereignis.aufnahmeId === zustand.recPruefId) zustand.recPruefFehler = grund;
        notiere(grund, 'schlecht');
        zustand.schmutzig = true;
      }
      return;
    }
    aufnahmeAuto.antwort(ereignis);
    const aufnahmeQuittung=aufnahmeBestellung.empfangen(ereignis);
    if (aufnahmeQuittung) {
      zustand.recPruefId = ereignis.aufnahmeId;
      if (aufnahmeQuittung.gestartet) zustand.recPruefFehler = '';
      const pfade=aufnahmeQuittung.beendet??aufnahmeQuittung.gestartet;
      zustand.recDateien=pfade.map(nurName);
      const satz = `${aufnahmeQuittung.beendet?'Aufnahme beendet':'Aufnahme läuft'} — ${dateiSatz(zustand.recDateien)}`;
      // Eine leere Aufnahme ist keine gute Nachricht. Im Studio sagt es das Band, statt „gesichert“.
      const voll = aufnahmeQuittung.beendet ? rekorder.gefuellt(ereignis.aufnahmeId, pfade) : pfade;
      if (!voll.length) { erwartet.delete(ereignis.id); notiere(`${satz}: leer, es kam nichts an`, 'schlecht'); }
      // Hat die Datei Lücken, steht das schon rot im Verlauf, und kein grüner Satz kommt hinterher.
      else if (erwartet.get(ereignis.id)) erwartet.set(ereignis.id, pfade.some((p) => !voll.includes(p)) ? `${satz}, eine davon ist leer` : satz);
      if (aufnahmeQuittung.beendet && voll.length) zustand.studioMeldung = { satz: `Aufnahme gesichert: ${dateiSatz(voll.map(nurName))}`, bis: performance.now() + 8000 };
    }
    stereoPruefung?.empfange(ereignis);
    const abgelehnt = signalweg?.empfange(ereignis, epoche) ?? [];
    // Die echte Nachricht bleibt unverändert. Ihre eigene Annahme benutzt
    // denselben Steuerungsrückweg; Audioanwendung entsteht nur im Signalweg.
    const reglerAntwort = ereignis.type === Ereignis.REGLER_ANTWORT ? signalweg?.steuerAntwort(ereignis) : null;
    if (ereignis.type === Ereignis.REGLER_ABSCHLUESSE || (ereignis.type === Ereignis.REGLER_ANTWORT && !reglerAntwort)) return;
    const antwortTyp = ereignis.type === 'seqStimmeGewaehlt' ? Ereignis.OK
      : reglerAntwort ? (reglerAntwort.angenommen ? Ereignis.OK : Ereignis.FEHLER) : ereignis.type;
    if (antwortTyp === Ereignis.FEHLER) seqStimmwahl.absage(ereignis.id);
    for (const befehl of abgelehnt) {
      const m = signalweg.bild(befehl.deck).stand.mischung;
      const rueckweg = signalRuecknahme(befehl, m);
      if (rueckweg) uebernimmMischung(rueckweg, false);
      // Inserts und der Send-FX tragen ihren Istwert im Audiostatus.
      if (befehl.type === 'setKanalEffekt') { const b = bedienungen.get(befehl.deck); if (b) b.kfxHaelt = null; }
      if (befehl.type === 'setEffekt') fxEigen = null;
    }
    if (pultDateien.empfange(ereignis)) return;
    // Ein Erfolgstext gilt erst, wenn eine Antwort mit derselben Nummer da
    // ist — und gar nicht, wenn sie ein Fehler ist.
    if (ereignis.id !== undefined && erwartet.has(ereignis.id)) {
      const text = erwartet.get(ereignis.id);
      erwartet.delete(ereignis.id);
      // `text` darf `null` sein: Der Aufrufer hat dann schon selbst notiert
      // — etwa beim Aufnahmestopp mit verlorenen Samples, wo die Zeile eine
      // schlechte Nachricht ist und nicht die übliche grüne Bestätigung.
      // Ohne diese Prüfung stünde eine leere Zeile im Verlauf.
      if (text && antwortTyp !== Ereignis.FEHLER) notiere(text, 'gut');
    }
    // Die Sample-Wahl wartet auf die Antwort ihres eigenen Auftrags.
    if (antwortTyp === Ereignis.OK || antwortTyp === Ereignis.FEHLER) {
      sampleAuflegen.antwort(ereignis.id, antwortTyp === Ereignis.FEHLER ? ereignis.message ?? 'ohne Angabe' : null);
      nimmSampleAntwort(ereignis, antwortTyp === Ereignis.FEHLER);
    }
    // Genau nach der eigenen Antwort einmal die tatsächlichen Profile nachfragen.
    if (antwortTyp === Ereignis.OK || antwortTyp === Ereignis.FEHLER) {
      for (const key of ['geraetWechselId', 'cueWechselId', 'boothWechselId', 'micWechselId']) {
        if (Number.isSafeInteger(ereignis.id) && ereignis.id === zustand[key]) {
          // Die Absage einer Mikrofonwahl steht in keinem Bericht (der alte
          // Eingang läuft weiter) — hier ist die einzige Stelle, die weiss,
          // dass diese Antwort dem eigenen Auftrag gilt.
          if (key === 'micWechselId') {
            zustand.micAbsage = antwortTyp === Ereignis.FEHLER ? String(ereignis.message ?? '') : '';
            if (antwortTyp === Ereignis.OK) rekorder.gehoertEinstellungen();
            zustand.schmutzig = true;
          }
          zustand[key] = null; sende(getSettings(neueId()), null); break;
        }
      }
    }
    switch (antwortTyp) {
      case Ereignis.HALLO:
        seqStimmwahl.verbindungReset(); seqStimmwahlMeldung = '';
        hoerPult.leeren();
        seqArbeitsplatz?.verbindungReset();
        // Das Ergebnis des Startpults gehört zur Engine der alten Verbindung; die neue schickt ihres gleich nach.
        pultDateien.verbindungReset();
        zustand.protokollVersion = ereignis.protocolVersion ?? null;
        // Wieviele Kanaele diese Engine hoechstens kann. Steht im hello und nicht im
        // Bericht, weil sie sich zur Laufzeit nie aendert.
        zustand.maxKanaele = Number.isFinite(ereignis.maxKanaele)
          ? ereignis.maxKanaele
          : null;
        panels.setzeKanalgrenze(zustand.maxKanaele ?? 1);
        zustand.engineVersion = ereignis.engineVersion ?? null;
        zustand.sitzungsId = ereignis.sessionId ?? null;
        meldeVergleichssicht();
        zustand.geraet = ereignis.geraet ?? null;
        // Aeltere Engine ohne dieses Feld: nicht stumm. Nicht raten.
        zustand.stumm = ereignis.stumm === true;
        zustand.warnung = startWarnung(ereignis.audioFehler);
        notiere(`verbunden mit Engine ${ereignis.engineVersion ?? '?'}`, 'gut');
        if (ereignis.audioFehler) {
          notiere(`kein Audio: ${ereignis.audioFehler}`, 'schlecht');
        } else if (ereignis.geraet) {
          notiere(`Ausgabegerät: ${ereignis.geraet}`);
        }
        // Immer fragen, auch ohne Audio.
        frageStandAb();
        void holeLaufzeitstand();
        break;

      case Ereignis.STATUS:
        // Der häufigste Fall: nur Zustand übernehmen, nichts in den Verlauf.
        seqArbeitsplatz?.ereignis(ereignis);
        // Die Stapelanalyse: Ihr Stand steht in jedem Bericht. Endet ein Lauf, holt die Liste die
        // neuen Werte — `libAnalyseFortschritt` geht nur an den, der ihn startete.
        if (ereignis.bibliothekAnalyse && typeof ereignis.bibliothekAnalyse === 'object') {
          const lief = zustand.bibAnalyse?.laeuft === true;
          zustand.bibAnalyse = ereignis.bibliothekAnalyse;
          if (lief !== (zustand.bibAnalyse.laeuft === true)) messKnoepfeStellen();
          if (lief && zustand.bibAnalyse.laeuft !== true) frageBibliothekAb();
        }
        zustand.audio = mitEinerUhr(ereignis.audio ?? null, ereignis.mic);
        if (zustand.audio) zustand.warnung = '';
        if (ereignis.markenOffen) {
          if (!zustand.markenOffen) notiere(ereignis.markenOffen, 'schlecht');
          zustand.warnung = ereignis.markenOffen;
        } else if (zustand.markenOffen) {
          notiere('Hotcues gespeichert', 'gut');
          if (zustand.warnung === zustand.markenOffen) zustand.warnung = '';
        }
        zustand.markenOffen = ereignis.markenOffen ?? null;
        zustand.master = ereignis.master ?? null;
        // Pegel und die drei Driftzähler des Kopfhörerwegs. Eine ältere Engine schickt das Feld nicht — dann bleibt
        // es `null`, und die Zahlen stehen auf „—" statt auf einer erfundenen Null.
        for (const [weg, name] of [['cue', 'Kopfhörerausgang'], ['booth', 'Booth-Ausgang']]) {
          const grund = ereignis[weg]?.fehler;
          if (grund && zustand[weg] && grund !== zustand[weg].fehler) notiere(`${name}: ${grund}`, 'schlecht');
        }
        zustand.cue = ereignis.cue ?? null;
        // Der Booth-Bericht. Eine ältere Engine schickt das Feld nicht — dann bleibt
        // `null`, und die Kacheln zeigen „—".
        zustand.booth = ereignis.booth ?? null;
        // Der Mikrofonbericht. Er trägt als Einziger auch Gerät, Rate und Kanalzahl: Der
        // Eingang wird im Betrieb ausgetauscht, ohne dass ein Rebuild eine neue
        // `einstellungen` auslöste — wer den Wechsel sehen will, sieht ihn hier.
        zustand.mic = ereignis.mic ?? null;
        zustand.seqLetzterBericht = ereignis;
        seqStimmwahl.bericht(ereignis.seqStimmwahl);
        const samplerWunsch = document.body.dataset.samplerWunsch;
        if (samplerWunsch !== undefined && Array.isArray(ereignis.decks)) {
          const deck = samplerWunsch === 'global' ? '' : samplerWunsch;
          if (!deck || ereignis.decks.some(d => d.deck === deck)) zustand.seqEditorDeck = deck;
          else {
            const hinweis = document.createElement('p'); hinweis.className = 'karte-hinweis'; hinweis.setAttribute('role', 'status');
            hinweis.textContent = 'Deck ' + deck.toUpperCase() + ' ist nicht verfügbar. Bitte das Samplerziel oben wählen.';
            document.getElementById('seq-editor-deck')?.closest('label')?.after(hinweis);
          }
          delete document.body.dataset.samplerWunsch;
        }
        zustand.sequenzer = seqEditorStatus(ereignis, zustand.seqEditorDeck);
        if (zustand.sequenzer?.kanalzug) uebernimmStimmenPegel(zustand.sequenzer.kanalzug);
        zustand.effekt = ereignis.effekt ?? null;
        // Die Engine fuehrt die Kettenlaenge und meldet sie auch.
        if (Number.isFinite(zustand.sequenzer?.kettenLaenge)) {
          zustand.kettenLaenge = zustand.sequenzer.kettenLaenge;
        } else if (zustand.sequenzer?.glied === null && zustand.kettenLaenge > 0) {
          // Eine Engine ohne das neue Feld.
          zustand.kettenLaenge = 0;
        }
        // Was die Engine als leer meldet, ist leer — aber nur beim Wechsel von „hat einen“
        // auf „hat keinen“.
        //
        //   `hatTrack` kommt aus der Telemetrie des AUDIO-CALLBACKS, `trackLoaded` aus dem
        //   Steuerpfad.
        for (const d of ereignis.decks ?? []) {
          if (
            d &&
            typeof d.deck === 'string' &&
            d.hatTrack === false &&
            zustand.decks.get(d.deck)?.hatTrack === true
          ) {
            zustand.tracks.delete(d.deck);
            bedienungen.get(d.deck)?.titelGewechselt();
          }
        }
        // Auto-Start bei Aufnahme: Wechselt ein Deck von "steht" auf "laeuft", sendet der
        // eigene Flankenmerker einmal recStart. Erstberichte nach einem Verbindungsaufbau
        // loesen nichts aus.
        if (aufnahmeAuto.pruefe(ereignis.decks,aufnahmeAutomatik(),zustand.audio?.aufnahmeLaeuft === true)) {
          rekorder.vonSelbst();
        }
        // Die Laenge der Deckliste ist die Kanalzahl - dafuer gibt es kein eigenes Feld.
        // Steht die Oberflaeche noch auf einer anderen Zahl, baut sie jetzt um.
        if (Array.isArray(ereignis.decks) && ereignis.decks.length > 0) {
          stelleKanaeleEin(ereignis.decks.length, true);
        }

        zustand.decks.clear();
        for (const d of ereignis.decks ?? []) {
          if (d && typeof d.deck === 'string') zustand.decks.set(d.deck, d);
        }
        zustand.gemeldetUm = performance.now();
        pegelSchlange.nimm({
          master: zustand.master, audio: zustand.audio, um: zustand.gemeldetUm,
          decks: new Map([...zustand.decks].map(([k, d]) => [k, d.pegel ?? null])),
        }, hoerPult.bericht(ereignis, zustand.sequenzer, zustand.gemeldetUm));
        uebernimmGehoertePegel(zustand.gemeldetUm);
        // Fünf Berichte sind rund eine halbe Sekunde — bei 10 ms Periode gut fünfzig
        // ausgefallene Callbacks. Das ist kein Zufall mehr; die Engine rechnet mit
        // derselben Grössenordnung (`audio/mod.rs`, „zwei Runden“).
        const herz = zustand.audio?.herzschlag ?? null;
        if (herz === null) {
          zustand.herzschlag = null;
          zustand.herzStill = 0;
        } else if (herz === zustand.herzschlag) {
          zustand.herzStill += 1;
        } else {
          zustand.herzschlag = herz;
          zustand.herzStill = 0;
        }
        // Das gemeldete Tempo ist die Wahrheit fuer jedes Deck und wird mit jedem Bericht
        // nachgezogen. Nur eine aktive Hand oder Taste sperrt genau ihren Regler.
        for (const [k, d] of zustand.decks) {
          bedienungen.get(k)?.uebernimmPitch(d.pitchProzent);
        }
        // Ein Bericht ist eine Änderung.
        zustand.schmutzig = true;
        break;

      case Ereignis.TRACK_GELADEN: {
        const t = ereignis.track ?? {};
        const k = ereignis.deck ?? Deck.A;
        // Vor dem Löschen merken: War das der eigene Ladevorgang? Die Engine reicht
        // dasselbe Ereignis auch jeder anderen Verbindung nach, und die trägt `id: 0`.
        const warUnserer = zustand.laedt.has(ereignis.id);
        zustand.laedt.delete(ereignis.id);
        // Dasselbe Ereignis kommt mehrfach: Die Engine reicht `trackLoaded` jedem Client
        // nach, sobald sich ihr Track-Zähler ändert — auch dem, der gerade selbst geladen
        // hat, und auch für das andere Deck.
        const vorher = zustand.tracks.get(k);
        const derselbe =
          !!vorher &&
          vorher.name === t.name &&
          vorher.dauerS === t.dauerS &&
          vorher.generation === t.generation;
        zustand.tracks.set(k, t);
        // Wessen Titel es ist, sagt die Kennung der Bestellung, nach einem Neuladen der Seite die gemerkte Ladung; ein fremder
        // Titel hat hier keinen Pfad.
        const bestellt = ladePfade.get(k), leiste = bedienungen.get(k), eigener = bestellt?.id === ereignis.id;
        if (eigener) titelPfadMerken(k, t, bestellt.pfad);
        if (leiste && (eigener || !derselbe)) leiste.titelPfad = eigener ? bestellt.pfad : titelPfadGemerkt(k, t);
        bedienungen.get(k)?.ladeWellenform(t.wellenformUrl ?? '');
        if (derselbe) break;
        // Ein anderer Track an diesem Deck. Nur bei einem wirklichen Wechsel.
        bedienungen.get(k)?.loescheMeldung();
        bedienungen.get(k)?.titelGewechselt();
        notiere(
          `Deck ${k.toUpperCase()}: ${t.name} — ${zeit(t.dauerS)}, ${t.abtastrate} Hz, ` +
            `${t.kanaele === 1 ? 'mono' : 'stereo'}, ` +
            `${zahl(t.speicherMib ?? 0, 1)} MiB in ${t.ladedauerMs} ms`,
          'gut',
        );
        // Dieselbe Pruefung wie auf der Frontplatte: Ohne belegten Gipfel
        // ist die gemeldete Zahl keine Meldung wert.
        if (belegtesRaster(t.analyse)) {
          const tonart = t.analyse.tonart
            ? `, ${t.analyse.tonart.camelot} (${t.analyse.tonart.name})`
            : ', keine Tonart';
          notiere(
            `Deck ${k.toUpperCase()}: ${t.analyse.bpm.toFixed(2).replace('.', ',')} BPM` +
              `${tonart}, ${t.analyse.beats} Beats, ` +
              `Raster ±${zahl(t.analyse.residuenMs, 1)} ms in ${t.analyse.dauerMs} ms`,
            'gut',
          );
        } else {
          notiere(`Deck ${k.toUpperCase()}: kein Tempo gefunden`, 'info');
        }
        if (t.encDelay || t.encPadding) {
          notiere(`Encoder-Trim abgeschnitten: ${t.encDelay} vorn, ${t.encPadding} hinten`);
        }
        // Ein Teilergebnis gehört in den Verlauf, nicht nur ins Tagesprotokoll der Engine -
        // wer auflegt, liest keine Logs. `schlecht` zählt am Technik-Reiter mit, solange
        // die Tafel zu ist; das Zeichen am Deck bleibt danach stehen, die Zeile hier
        // scrollt irgendwann weg.
        if (t.dekodierHinweis) {
          notiere(`Deck ${k.toUpperCase()}: ${t.name} — ${t.dekodierHinweis}`, 'schlecht');
        }
        // Die Analyse läuft beim Laden, und die Engine merkt sie sich im
        // Bibliothekseintrag (`merke_analyse`). Die Trefferliste daneben erführe davon
        // sonst nichts.
        if (warUnserer && belegtesRaster(t.analyse) && el['bib-liste']?.querySelector('.bib-track')) {
          frageBibliothekAb();
        }
        break;
      }

      case Ereignis.PONG: {
        const abgeschickt = offen.get(ereignis.id);
        offen.delete(ereignis.id);
        if (abgeschickt !== undefined) zustand.rttMs = performance.now() - abgeschickt;
        zustand.uptimeMs = ereignis.uptimeMs ?? null;
        // Eine Zahl ohne Urteil ist keine Meldung. Zehn Millisekunden sind die Bildrate,
        // hundert der Statusbericht — daran wird gemessen.
        notiere(
          `pong #${ereignis.id} nach ${dauer(zustand.rttMs)}`,
          (zustand.rttMs ?? 0) < 20 ? 'gut' : (zustand.rttMs ?? 0) < 100 ? 'info' : 'schlecht',
        );
        break;
      }

      case Ereignis.OK:
        seqArbeitsplatz?.ereignis(ereignis);
        // Bestätigungen der Regler würden den Verlauf zumüllen.
        tempoZurueck.delete(ereignis.id);
        break;

      // Antwort auf `titelMarke`. Die Marken selbst kommen über den Statusbericht an
      // jedes Deck mit diesem Titel; hier zählt nur, ob das Speichern gescheitert ist.
      case 'libAnalyseFortschritt':
        // Der Stand der Stapelanalyse steht in jedem Bericht (`bibliothekAnalyse`). Hier zaehlt nur, was dort fehlt: welcher
        // Titel nichts ergab, und das Ende (leerer Pfad).
        if (!ereignis.pfad) notiere(`Bibliothek: ${ereignis.fehler || `Messung fertig, ${ereignis.gesamt ?? 0} Titel`}`);
        else if (ereignis.fehler) notiere(`Bibliothek: ${ereignis.name || String(ereignis.pfad).split(/[\\/]/).pop()}: ${ereignis.fehler}`, 'schlecht');
        break;

      case 'titelMarken':
        if (ereignis.speicherfehler) {
          notiere(`Titelmarke nicht gespeichert: ${ereignis.speicherfehler}`, 'schlecht');
        }
        break;

      case Ereignis.LIB_AUFRAEUMEN:
        // Nach jeder Tat neu zählen: So steht der Weg zurück da, sobald etwas weg ist.
        zeigeAufraeumFrage(el['bib-aufraeumen-frage'], ereignis, (aktion) => {
          sende(libClean(neueId(), aktion));
          sende(libClean(neueId(), 'zaehlen'));
        });
        break;

      case Ereignis.BIBLIOTHEK:
        // Die Sample-Wahl im Sequenzer fragt die Bibliothek mit eigenem Suchtext. Ihre
        // Antwort darf die Trefferliste der Bibliothekstafel nicht überschreiben.
        if (nimmSampleTreffer(ereignis)) break;
        // Die Ordnung gilt im Fenster, nicht in der Engine.
        //
        // Die Engine hält eine Sortierung für alle Verbindungen zugleich, und jedes
        // `libList` setzt sie neu — auch eines ohne Sortierfeld, denn serde setzt dann
        // `Name` ein.
        zustand.bibEintraege = sortiereBibliothek(
          ereignis.eintraege ?? [], bibSortierung.nach, bibSortierung.absteigend,
        );
        zustand.bibTreffer = ereignis.treffer ?? 0;
        zustand.bibGesamt = ereignis.gesamt ?? 0;
        // Das Bild der ganzen Sammlung für Seitenleiste und Spalten — nur aus einer Antwort, die
        // die ganze Sammlung ist (alle Tracks Treffer, alle mitgekommen). Eine gefilterte Antwort
        // lässt es stehen: Sonst zählten die Ordner beim Tippen mit.
        {
          const alle = ereignis.eintraege ?? [];
          if (zustand.bibGesamt === 0) zustand.bibSammlung = null;
          else if (zustand.bibTreffer === zustand.bibGesamt && alle.length === zustand.bibGesamt) {
            zustand.bibSammlung = sammlungsBild(alle);
          }
        }
        if (ereignis.analyse && typeof ereignis.analyse === 'object') zustand.bibAnalyse = ereignis.analyse;
        zustand.bibPlaylists = ereignis.playlists ?? [];
        zustand.bibPlaylistNeuStand = ereignis.playlistNeuStand ?? null;
        if ((ereignis.eintraege?.length ?? 0) >= (ereignis.gesamt ?? Infinity)) zustand.bibTagStaende.clear();
        for (const [pfad, stand] of Object.entries(ereignis.tagStaende ?? {})) {
          if (typeof stand === 'string') zustand.bibTagStaende.set(pfad, stand);
        }
        // Schlagworte und Smart-Kisten kommen mit derselben Antwort - eine eigene
        // Nachricht dafuer waere ein zweiter Rundlauf fuer eine Handvoll Woerter.
        zustand.bibSmartkisten = ereignis.smartkisten ?? [];
        zustand.bibAlleTags = ereignis.alleTags ?? [];
        zustand.bibStand += 1;
        zustand.bibPlaylistStand += 1;
        // Ein gelungenes Einlesen legt die Ordnerzeile wieder hinter ihren Griff. Nach
        // einer schlechten Nachricht bleibt sie stehen: Dann will man den Pfad
        // berichtigen, nicht erst wieder aufklappen.
        if (zustand.bibLiest && !ereignis.meldungSchwer) bibOrdnerOffen = false;
        zustand.bibLiest = false;
        zustand.bibMeldung = ereignis.meldung ?? '';
        // `meldungSchwer` unterscheidet die schlechte Nachricht von der guten.
        //
        // Fehlt das Feld (ältere Engine), gilt „gut".
        if (ereignis.meldung) {
          notiere(`Bibliothek: ${ereignis.meldung}`,
            ereignis.meldungSchwer ? 'schlecht' : 'gut');
        }
        // Steht in jeder Antwort dieses Laufs; in den Verlauf gehört er einmal.
        if (ereignis.hinweis && ereignis.hinweis !== zustand.bibHinweis) {
          notiere(`Bibliothek: ${ereignis.hinweis}`, 'schlecht');
        }
        zustand.bibHinweis = ereignis.hinweis ?? '';
        if (zustand.bibGesamt === 0) zustand.bibMarkiert.clear();
        break;

      case 'vergleichAuftrag': {
        if (ereignis.sitzung !== zustand.sitzungsId) break;
        const a = ereignis.auftrag;
        // Erst im nächsten Bild anwenden: Eine eingefrorene/verborgene UI
        // darf einen längst abgelaufenen Auftrag nicht nachträglich stellen.
        const sitzung = zustand.sitzungsId;
        requestAnimationFrame(() => {
          if (zustand.sitzungsId !== sitzung) return;
          const b = bedienungen.get(a?.deck);
          const passt = vergleichAuftragPasst(ereignis, sitzung, vergleichssicht(), aktiveDecks)
            && !!b?.e.vergleich;
          if (passt) b.uebernimmVergleich(a.vergleich, true);
          meldeVergleichssicht(a?.nr, !!passt && (b?.e.vergleich.value || null) === a.vergleich);
        });
        break;
      }
      case 'vergleichSicht':
        break;
      case Ereignis.EINSTELLUNGEN:
        // Die Antwort auf die Nachfrage nach der Bus-Latenz (siehe
        // `zustand.busNachfrageId`) fasst nur die Busfelder an.
        if (zustand.busNachfrageId !== null && ereignis.id === zustand.busNachfrageId) {
          zustand.busNachfrageId = null;
          zustand.cueProfil = ereignis.cueProfil ?? null;
          zustand.boothProfil = ereignis.boothProfil ?? null;
          zustand.cueWeg = ereignis.cueWeg ?? 'aus';
          zustand.boothWeg = ereignis.boothWeg ?? 'aus';
          zustand.cueLatenzMs = Number(ereignis.cueLatenzMs) || 0;
          zustand.boothLatenzMs = Number(ereignis.boothLatenzMs) || 0;
          zustand.schmutzig = true;
          planeBusNachfrage();
          break;
        }
        zustand.geraeteAnschlussGemeldet = {
          haupt: true, cue: typeof ereignis.cueWeg === 'string',
          booth: typeof ereignis.boothWeg === 'string', mic: true,
        };
        uebernimmMischung(ereignis.mischung);
        zustand.geraeteprofil = ereignis.geraeteprofil ?? null;
        zustand.cueProfil = ereignis.cueProfil ?? null;
        zustand.boothProfil = ereignis.boothProfil ?? null;
        zustand.micProfil = ereignis.micProfil ?? null;
        zustand.geraetGewuenschtId = ereignis.gewuenschtId ?? null;
        zustand.cueGewuenschtId = ereignis.cueGewuenschtId ?? null;
        zustand.boothGewuenschtId = ereignis.boothGewuenschtId ?? null;
        zustand.micGewuenschtId = ereignis.micGewuenschtId ?? null;
        // Ohne laufende Ausgabe fehlt `aktiv` (ws.rs) — dann läuft kein Gerät.
        zustand.geraet = typeof ereignis.aktiv === 'string' ? ereignis.aktiv : null;
        if (el['puffer-hinweis']) {
          el['puffer-hinweis'].textContent = geraeteProfilBild(zustand.geraeteprofil).puffer;
          el['puffer-hinweis'].title = ereignis.pufferHinweis ?? '';
        }
        zustand.geraete = ereignis.geraete ?? [];
        zustand.geraetGewuenscht = ereignis.gewuenscht ?? '';
        // Der Kopfhörerweg. Er steht hier und nicht im Status: Gerät, Weg und Latenz
        // ändern sich beim Rebuild, nicht zehnmal je Sekunde.
        zustand.cueAktiv = ereignis.cueAktiv ?? '';
        zustand.cueGewuenscht = ereignis.cueGewuenscht ?? '';
        zustand.cueWeg = ereignis.cueWeg ?? 'aus';
        zustand.cueLatenzMs = Number(ereignis.cueLatenzMs) || 0;
        zustand.cueFehler = ereignis.cueFehler ?? '';
        // Und derselbe Satz für den Booth.
        zustand.boothAktiv = ereignis.boothAktiv ?? '';
        zustand.boothGewuenscht = ereignis.boothGewuenscht ?? '';
        zustand.boothWeg = ereignis.boothWeg ?? 'aus';
        zustand.boothLatenzMs = Number(ereignis.boothLatenzMs) || 0;
        zustand.boothFehler = ereignis.boothFehler ?? '';
        zustand.geraeteKanaele = Number(ereignis.geraeteKanaele) || 0;
        zustand.geraeteStand += 1;
        // Ein frischer Stand: Die Nachfrage nach der Bus-Latenz beginnt neu.
        zustand.busNachfragen = 0;
        planeBusNachfrage();
        // Und das Mikrofon. Nur Liste und Wunsch — alles Laufende kommt aus `status.mic`.
        zustand.micGeraete = ereignis.micGeraete ?? [];
        zustand.micGewuenscht = ereignis.micGewuenscht ?? '';
        zustand.micGeraeteStand += 1;
        if (ereignis.micFehler) {
          notiere(`Mikrofon: ${ereignis.micFehler}`, 'schlecht');
        }
        if (zustand.cueFehler) {
          notiere(`Kopfhörerausgang: ${zustand.cueFehler}`, 'schlecht');
        }
        if (zustand.boothFehler) {
          notiere(`Booth-Ausgang: ${zustand.boothFehler}`, 'schlecht');
        }
        if (ereignis.wunschErfuellt === false) {
          notiere(
            `Eingestellt ist „${ereignis.gewuenscht}", es läuft aber ` +
              `„${ereignis.aktiv ?? 'unbekannt'}“ — Gerät nicht gefunden.`,
            'schlecht',
          );
        }
        break;

      case Ereignis.MISCHUNG_GEAENDERT:
        // Eine andere Oberfläche hat etwas verstellt. Nicht übernehmen, solange hier eine Hand an einem Regler liegt
        // — sonst zerrte die Meldung daran.
        if (!handAmRegler()) uebernimmMischung(ereignis.mischung);
        else mischungWennHandFertig(ereignis.mischung);
        break;

      // Die Klangpalette der Engine. Sie ersetzt die eingebaute Liste in jedem Waehler —
      // zwei Preset-Listen im selben Feld waeren zwei Wahrheiten ueber dieselbe Sache,
      // und gespeichert wird die der Engine.
      case Ereignis.PRESETS:
        if (setEnginePalette(ereignis.presets, ereignis.instrumente)) {
          for (const wahl of klangWahlen) wahl?.applyPalette(getEnginePalette());
        }
        break;

      // Umfang und Schätzung vor einem Render. Das Studio wartet darauf, bevor es Einzelspuren rechnet.
      case Ereignis.SEQ_RENDER_PLAN:
        seqArbeitsplatz?.ereignis(ereignis);
        break;

      case Ereignis.SEQ_GERENDERT:
        // Das Studio rechnet über diesen Befehl und wartet auf genau diese Antwort. Die Engine hat die Datei schon in die
        // Bibliothek eingetragen; die Trefferliste weiss davon nichts, solange niemand sie fragt.
        seqArbeitsplatz?.ereignis(ereignis);
        notiere(`Beat „${ereignis.name}" steht in der Bibliothek`, 'gut');
        frageBibliothekAb();
        break;

      // Der Agent oder ein zweites Fenster hat Gerätewerte geschrieben: Die Knöpfe folgen, was man schon hört. Die
      // eigenen trägt der Projektstand: Ihr spätes Echo stellte einen schon weitergedrehten Knopf kurz zurück.
      case Ereignis.SEQ_GERAET_WERTE:
        if (ereignis.gestelltVon == null || ereignis.gestelltVon !== zustand.sitzungsId) seqArbeitsplatz?.ereignis(ereignis);
        break;

      case Ereignis.SEQ_ZEITLINIE:
        seqArbeitsplatz?.ereignis(ereignis);
        // Die Engine sagt, welche Quelle sie wirklich genommen hat.
        if (ereignis.aktiv) notiere(`Zeitlinie läuft: ${QUELLENSATZ[ereignis.quelle] ?? String(ereignis.quelle ?? '')}`, 'gut');
        else notiere('Zeitlinie freigegeben');
        break;

      // Jemand hat ein Projekt bei der Engine gesichert.
      //
      // Kein Wort in den Verlauf.
      case Ereignis.PROJEKT_GESCHRIEBEN:
        seqArbeitsplatz?.ereignis(ereignis);
        break;

      case Ereignis.FEHLER: {
        seqArbeitsplatz?.ereignis(ereignis);
        for (const bedienung of bedienungen.values()) bedienung.loopEditor?.absage(ereignis.id, ereignis.message);
        // Auch ein gescheiterter Ladevorgang ist zu Ende. Und er weiß, zu welchem Deck er
        // gehörte.
        const wessen = zustand.laedt.get(ereignis.id);
        zustand.laedt.delete(ereignis.id);
        const satz = ereignis.message ?? 'ohne Angabe';

        // Ein abgelehntes Kopplungstempo darf nicht am Regler stehenbleiben. Die Engine
        // hat dann nichts gesetzt — alles oder nichts —, und ein Regler, der trotzdem 200
        // zeigt, behauptet ein gemeinsames Tempo, das nirgends läuft.
        if (tempoZurueck.has(ereignis.id)) {
          const zurueck = tempoZurueck.get(ereignis.id);
          tempoZurueck.delete(ereignis.id);
          zustand.tempoKopplungBpm = zurueck;
          if (zurueck > 0 && el['tempo-kopplung']) {
            el['tempo-kopplung'].value = String(Math.round(zurueck * 10));
          }
          zustand.schmutzig = true;
        }

        // Die Fehlerart sagt, was zu tun ist.
        //
        // Die Zuordnung steht in `protocol.js` (`fehlerHandlung`), weil sie dort ohne DOM
        // und ohne Browser prüfbar ist.
        const handlung = fehlerHandlung(ereignis.code);
        const rat = handlung.rat;

        switch (handlung.tun) {
          case 'geraetewahl':
            // Hier geht es gleich bis zur Gerätewahl selbst.
            //
            // Ohne laufende Ausgabe gibt es keinen Mix, den das stören könnte.
            einstellungsSeite.oeffnen({ ziel: 'ausgabe', vonSelbst: true });
            break;
          case 'wiederholen': {
            // Einmal, und nur, wenn der Befehl noch bekannt ist. Sicher,
            // weil `ueberlastet` den Befehl verwirft — er hat nichts
            // bewirkt, ein zweiter Versuch kann nichts doppelt tun.
            const befehl = gesendet.get(ereignis.id);
            if (befehl && !schonWiederholt.has(ereignis.id)) {
              schonWiederholt.add(ereignis.id);
              // 100 ms: lang genug, dass der Audio-Callback den Ring
              // einmal geleert hat (eine Periode sind rund 10 ms), kurz
              // genug, dass niemand die Verzögerung bemerkt.
              const retryEpoche = epoche;
              setTimeout(() => {
                // Kein späterer Verbindungs-/Reglerwunsch wird von diesem Versuch überholt.
                if (verbindung.epoche === retryEpoche && klangRetryGuard.shouldRetry(befehl) && (signalweg?.letztesZiel(befehl) ?? true)) sende(befehl, null);
              }, 100);
            }
            break;
          }
          case 'protokollieren':
            // Ein Programmfehler gehört dorthin, wo ein Programmierer
            // nachsieht — mit dem ganzen Ereignis, nicht nur dem Satz.
            console.error('DJ HADES — die Engine hat einen Befehl abgelehnt:', ereignis);
            break;
          case 'deck':
            // Ohne Deck (`wessen` fehlt: ein Fehler, der zu keinem Ladevorgang dieser Seite
            // gehört — ein Render, ein Export) gibt es keinen Ort dafür; der Verlauf unten
            // bleibt in jedem Fall das Protokoll.
            if (wessen) bedienungen.get(wessen)?.zeigeMeldung(satz);
            break;
          default:
            break;
        }

        notiere(
          (wessen ? `Deck ${wessen.toUpperCase()}: ${satz}` : `Fehler: ${satz}`) + rat,
          'schlecht',
        );
        // Ohne das bliebe der Einlese-Knopf nach einem falschen Pfad für
        // immer gesperrt, und die Bibliothek wäre unbedienbar.
        zustand.bibLiest = false;
        zustand.bibMeldung = '';
        break;
      }

      // Exporte gehoeren der Engine: Ihre Ereignisse gehen an alle Verbindungen, auch an dieses Pult.
      // Das Pult bestellt keinen Schnittexport, und sein Beat-Export endet weiter mit `seqGerendert`.
      case Ereignis.EXPORT_GESTARTET:
      case Ereignis.EXPORT_FORTSCHRITT:
      case Ereignis.EXPORT_FERTIG:
      case Ereignis.EXPORT_FEHLER:
      case Ereignis.EXPORT_ABGEBROCHEN:
      case Ereignis.EXPORT_ABBRUCH:
        seqArbeitsplatz?.ereignis(ereignis);
        break;

      default:
        notiere(`unbekanntes Ereignis: ${ereignis.type}`, 'schlecht');
    }
    zustand.schmutzig = true;
  },
});

/**
 * Fragt einmal je Verbindung ab, was die Engine gerade tut.
 *
 * Eigene Vorgaben schickt sie dabei nicht: Sonst stellte jedes Neuladen der Seite
 * Crossfader, Kanäle, EQ, Filter und Tempo zurück.
 */
function frageStandAb() {
  sende(getSettings(neueId()), null);
  // Die gewaehlte Ordnung mitschicken, nicht die Vorgabe.
  //
  // Sie ist ein Zustand im Server, und jedes `libList` setzt ihn.
  sende(
    libList(neueId(), '', null, bibSortierung.nach, bibSortierung.absteigend),
    null,
  );
  // Die Klangpalette. Einmal je Verbindung und nicht im Statusbericht: Die Tafel
  // steht in der Engine und aendert sich nur mit ihr - sechzehn Eintraege zehnmal je
  // Sekunde waeren Verschwendung.
  sende(seqPresets(neueId()), null);
}

/**
 * Übernimmt die Reglerstellungen, die die Engine meldet.
 *
 * Geschrieben wird nur, was auch ankommt: Ein fehlendes Feld lässt den Regler
 * stehen, statt ihn auf null zu setzen. Eine ältere Engine ohne `mischung`
 * ändert damit gar nichts.
 *
 * @param {object|null|undefined} m Feld `mischung` aus `einstellungen`
 */
function uebernimmMischung(m, bestaetigt = true) {
  if (!m) return;
  if (bestaetigt) signalweg?.mischung(m);

  if (Number.isFinite(m.testHz)) {
    zustand.gewuenschtHz = m.testHz;
    if (el.freq) el.freq.value = String(hzZuSchieber(m.testHz));
  }
  if (Number.isFinite(m.testGainDb)) {
    zustand.gewuenschtDb = m.testGainDb;
    if (el.gain) el.gain.value = String(m.testGainDb);
  }
  if (Number.isFinite(m.crossfader)) {
    zustand.gewuenschteXfade = m.crossfader;
    if (el.xfade) el.xfade.value = String(Math.round(m.crossfader * SCHIEBER_MAX));
  }
  if (m.kurve) {
    zustand.gewuenschteKurve = m.kurve;
    stelleWahl(el.kurve, m.kurve);
  }
  // Die Form des Crossfaders. Eine ältere Engine schickt die Felder nicht — dann
  // bleiben die Regler stehen, statt auf null zu fallen.
  if (m.kurveWert === null || Number.isFinite(m.kurveWert)) {
    zustand.gewuenschterKurvenWert = m.kurveWert;
    if (m.kurveWert === null) setzeStreckenRegler();
    else if (el['kurve-wert']) {
      el['kurve-wert'].value = String(Math.round(m.kurveWert * 1000));
    }
  }
  if (Array.isArray(m.cutIn) && m.cutIn.length === 2) {
    zustand.gewuenschteCutIn = [Number(m.cutIn[0]) || 0, Number(m.cutIn[1]) || 0];
    if (el['cut-links']) {
      el['cut-links'].value = String(Math.round(zustand.gewuenschteCutIn[0] * 1000));
    }
    if (el['cut-rechts']) {
      el['cut-rechts'].value = String(Math.round(zustand.gewuenschteCutIn[1] * 1000));
    }
  }
  if (typeof m.hamster === 'boolean') zustand.gewuenschterHamster = m.hamster;
  // Das Kurvenbild kommt aus der Engine — aus derselben Funktion, die den
  // Ton macht. Hier wird es nur übernommen und gezeichnet.
  if (Array.isArray(m.kurveBild) && m.kurveBild.length > 1) {
    zustand.kurveBild = m.kurveBild;
  }
  zeichneKurvenbild();
  if (Number.isFinite(m.masterGainDb)) {
    zustand.gewuenschtMasterDb = m.masterGainDb;
    if (el['master-gain']) el['master-gain'].value = String(m.masterGainDb);
  }
  // Die Tempo-Kopplung. Eine ältere Engine schickt das Feld nicht — dann bleibt der
  // Regler stehen, statt auf „aus" zu fallen und dabei zu behaupten, es liefe keine
  // Kopplung.
  if (Number.isFinite(m.tempoBpm)) {
    zustand.tempoKopplungBpm = m.tempoBpm;
    // Die Reglerstellung folgt nur einem eingeschalteten Tempo: Bei „aus"
    // steht keine Zahl zur Verfügung, und der Regler behält die letzte —
    // sonst spränge er beim Ausschalten irgendwohin.
    if (m.tempoBpm > 0 && el['tempo-kopplung']) {
      el['tempo-kopplung'].value = String(Math.round(m.tempoBpm * 10));
    }
  }
  if (Number.isFinite(m.seqGainDb)) {
    zustand.seqGainDb = m.seqGainDb;
    if (el['seq-gain']) el['seq-gain'].value = String(m.seqGainDb);
  }
  if (typeof m.satt === 'boolean') zustand.seqSatt = m.satt;
  meldeHoerpegel();
  // Cue/Master und Kopfhörerpegel. Eine ältere Engine schickt die Felder nicht —
  // dann bleiben die Regler stehen, statt auf null zu fallen.
  if (Number.isFinite(m.cueMix)) {
    zustand.cueMix = m.cueMix;
    if (el['cue-mix']) el['cue-mix'].value = String(Math.round(m.cueMix * 1000));
  }
  if (Number.isFinite(m.cuePegelDb)) {
    zustand.cuePegelDb = m.cuePegelDb;
    if (el['cue-pegel']) el['cue-pegel'].value = String(m.cuePegelDb);
  }
  // Der Booth-Pegel. Eine ältere Engine schickt das Feld nicht.
  if (Number.isFinite(m.boothPegelDb)) {
    zustand.boothPegelDb = m.boothPegelDb;
    if (el['booth-pegel']) el['booth-pegel'].value = String(m.boothPegelDb);
  }
  // Der Pegel je Stimme. Eine ältere Engine schickt das Feld nicht — dann bleiben
  // die vier auf ihrer Vorgabe stehen.
  if (!zustand.seqEditorDeck) uebernimmStimmenPegel(m);
  // Und auf welchem Kanal der Sequenzer liegt. Eine aeltere Engine schickt das Feld
  // nicht - dann bleibt stehen, was steht.
  uebernimmSeqZiel(m);
  masterkette.uebernimmMischung(m);
  aktiveDecks.forEach((k, i) => bedienungen.get(k)?.uebernimmMischung(m, i));
  // Die Crossfader-Zuweisung je Kanal. Sie steht in der Mischung, weil sie
  // Mixer-Zustand ist - genau wie die Kanalzahl.
  if (Array.isArray(m.xfadeSeite)) {
    for (const [i, k] of aktiveDecks.entries()) {
      if (typeof m.xfadeSeite[i] === 'string') zustand.xfadeSeite.set(k, m.xfadeSeite[i]);
    }
  }
  zustand.schmutzig = true;
}

// ── Reiter ───────────────────────────────────────────────────────────
//
// Decks und Mixer bleiben immer sichtbar; alles andere teilt sich den Platz
// darunter. Umgesetzt nach dem ARIA-Muster für Reiter.

// Nur die Reiter des Bereichsbands - nicht jedes `role="tab"` der Seite.
//
// Es gibt zwei Tablisten: `.reiter` (die Tafeln: Bibliothek, Sequenzer, Technik,
// Vergleich, Arrangement, Einstellungen) und `.pad-reiter` in den Decks (Beatloop,
// Hotcues, Sprung, Sync).
const reiterKnoepfe = [...document.querySelectorAll('.reiter-knopf')];

/** Zeigt einen Reiter und versteckt die anderen. */
/**
 * Holt die eben gewählte Tafel in den Blick.
 *
 * Ohne das sieht ein Klick auf einen Reiter aus, als täte er nichts.
 *
 * Gescrollt wird nur, wenn es nötig ist: Auf einem hohen Fenster steht die Tafel
 * schon da, und ein Sprung wäre dann bloss Unruhe.
 *
 * @param {HTMLElement} knopf
 * @param {HTMLElement|null} tafel
 */
function holeTafelInSicht(knopf, tafel) {
  if (!tafel) return;
  const r = tafel.getBoundingClientRect();
  const sichtbar = Math.max(0, Math.min(r.bottom, window.innerHeight) - Math.max(r.top, 0));
  if (sichtbar >= TAFEL_MINDESTSICHT) return;
  const band = knopf.parentElement;
  const bandHoehe = band ? band.getBoundingClientRect().height : 0;
  const klebtBei = band ? parseFloat(getComputedStyle(band).top) || 0 : 0;
  window.scrollTo({ top: window.scrollY + r.top - bandHoehe - klebtBei });
}

function zeigeReiter(id, fokussieren = true, gewaehltVomMenschen = true, merken = true) {
  if (id === 'reiter-sequenzer') seqArbeitsplatz?.oeffnen();
  // Liegen die Tafeln nebeneinander, ist das Reiterband keine Auswahl mehr, sondern
  // eine Schalterleiste: Ein Klick holt eine Tafel dazu oder nimmt sie weg, statt
  // die vorige zu verdraengen.
  //
  // Die Sichtbarkeit gehoert dann `panels.js`.
  if (!panels.reiterRegiert()) {
    const knopf = reiterKnoepfe.find((k) => k.id === id);
    const tafelId = knopf?.getAttribute('aria-controls');
    // `gewaehltVomMenschen` wird durchgereicht, und das ist kein Beiwerk:
    // Ein programmatischer Aufruf darf nie ausblenden.
    //
    // Nach dem Zurücksetzen ist die Bibliothek sichtbar und im Bild — die
    // Sprungleisten-Regel hätte sie also ausgeblendet.
    if (tafelId) panels.tafelUmschalten(tafelId, gewaehltVomMenschen);
    if (knopf && fokussieren) knopf.focus();
    return;
  }

  for (const knopf of reiterKnoepfe) {
    const gewaehlt = knopf.id === id;
    knopf.setAttribute('aria-selected', String(gewaehlt));
    // Nur der gewählte Reiter ist per Tabulator erreichbar; zwischen den
    // Reitern bewegt man sich mit den Pfeiltasten. So bleibt die
    // Tabulator-Reihenfolge kurz — das ist der Sinn des Musters.
    knopf.tabIndex = gewaehlt ? 0 : -1;
    const tafel = document.getElementById(knopf.getAttribute('aria-controls'));
    if (tafel) tafel.hidden = !gewaehlt;
    if (gewaehlt && fokussieren) knopf.focus();
  }
  // Erst nach tatsächlicher Reiterwahl übernehmen: Der Panelindex bleibt im Reitermodus.
  if (gewaehltVomMenschen) {
    const panelId = reiterKnoepfe.find(k => k.id === id)?.getAttribute('aria-controls')?.replace(/^tafel-/, '');
    if (panelId) panels.uebernimmVoruebergehendeSicht(panelId);
  }
  // Der Blick folgt der Wahl, nicht dem Fokus. Ein Mausklick setzt den Fokus
  // absichtlich nicht (`fokussieren = false`) — sehen soll man trotzdem, was man
  // geöffnet hat.
  if (gewaehltVomMenschen) {
    const knopf = reiterKnoepfe.find((k) => k.id === id);
    if (knopf) {
      holeTafelInSicht(knopf, document.getElementById(knopf.getAttribute('aria-controls')));
    }
  }
  // Wer die Tafel öffnet, hat den Verlauf gesehen. Auch beim
  // Wiederherstellen nach dem Laden: Steht die Tafel offen, liegt nichts
  // ungelesen herum.
  if (id === 'reiter-technik') {
    zustand.ungeleseneFehler = 0;
    zustand.schmutzig = true;
  }
  if (!merken) return;
  try {
    einstellungsSitzung.setItem('hades-reiter', id);
  } catch {
    // Privater Modus oder abgeschaltete Speicherung. Kein Grund für
    // einen Fehler — der Reiter beginnt dann eben wieder vorn.
  }
}

for (const [i, knopf] of reiterKnoepfe.entries()) {
  knopf.addEventListener('click', () => zeigeReiter(knopf.id, false));

  knopf.addEventListener('keydown', (ereignis) => {
    // Liegen die Tafeln nebeneinander, ist das Band kein Tablist mehr, sondern eine
    // Schalterleiste: `panels.js` setzt dort `role` auf `button` und gibt jedem Knopf
    // `tabIndex = 0` - "kein wanderndes tabindex, jeder Schalter ist einzeln
    // erreichbar". Navigiert wird folglich mit dem Tabulator.
    const schritte = {
      ArrowRight: 1, ArrowLeft: -1,
      Home: -reiterKnoepfe.length, End: reiterKnoepfe.length,
    };
    const schritt = schritte[ereignis.key];
    if (schritt === undefined) return;

    // ABWEHREN, bevor ueber das Aussteigen entschieden wird.
    //
    // Eine Taste, die im Fokusbereich eines Bedienelements liegt, gehoert
    // diesem Bedienelement - auch dann, wenn es mit ihr nichts anfaengt.
    ereignis.preventDefault();
    ereignis.stopPropagation();
    if (!panels.reiterRegiert()) return;
    const ziel = Math.max(0, Math.min(reiterKnoepfe.length - 1, i + schritt));
    zeigeReiter(reiterKnoepfe[ziel].id);
  });
}

// Strg + S speichert nie die Webseite. Was es im Studio tut, steht in `seq-editor-projekt.js`; das Pult sichert von selbst.
window.addEventListener('keydown', ev => {
  if ((ev.ctrlKey || ev.metaKey) && !ev.altKey && !ev.shiftKey && String(ev.key).toLowerCase() === 's') ev.preventDefault();
}, true);

// Die Einstellungsseite (`einstellungsSeite`, oben) öffnet sich über das Zahnrad in
// der Kopfleiste, Strg + Komma, die Tür in der Tafel „Einstellungen“, den Knopf im
// Panel-Menü und „Einstellung finden“ im Einstieg — überall derselbe Aufruf. Die
// Suche der Seite filtert ihre Zeilen; sie springt nirgendwohin und schaltet keine
// Panels um, darum gibt es hier keinen Rückweg zu verwalten.
document.addEventListener('keydown', ev => {
  if (modalerDialogOffen()) return;
  if ((ev.ctrlKey || ev.metaKey) && !ev.altKey && !ev.shiftKey && ev.key === ',') {
    ev.preventDefault(); ev.stopPropagation(); einstellungsSeite.oeffnen();
  }
});
document.getElementById('einst-tafel-oeffnen')?.addEventListener('click', () => einstellungsSeite.oeffnen());

/** Der Kanalwunsch geht an die Engine — das Panel-Menü und die Einstellungsseite teilen sich diesen Weg. */
function kanalWunschSenden(anzahl) {
  sende(setKanaele(neueId(), anzahl), `Kanäle: ${anzahl}`);
}

function einstiegFokus(ziel) {
  let e;
  if (ziel === 'bibliothek') { zeigeReiter('reiter-bibliothek', false, false, false); e = el['bib-suche']; }
  else if (ziel === 'aufnahme') { zeigeReiter('reiter-technik', false, false, false); e = el['rec-quelle-master']; }
  else if (ziel === 'crossfader') { panels.setzeSichtbar('mixer', true); e = el.xfade; }
  else {
    const deck = ziel === 'tempo' ? 'b' : 'a';
    panels.setzeSichtbar('deck-' + deck, true);
    const rolle = {tempo:'pitch',route:'xfade-a',trim:'trim'}[ziel];
    e = document.querySelector('[data-deck="' + deck + '"] [data-rolle="' + rolle + '"]');
  }
  if (!e) return null;
  for (let p=e.parentElement;p;p=p.parentElement) if (p.tagName==='DETAILS') p.open=true;
  const fokus = e.disabled ? e.parentElement : e;
  if (fokus.tabIndex < 0) fokus.tabIndex = -1;
  fokus.scrollIntoView({block:'center',inline:'nearest'}); fokus.focus({preventScroll:true}); return fokus;
}
document.getElementById('einstieg-bibliothek')?.addEventListener('click', () => einstiegFokus('bibliothek'));
document.getElementById('einstieg-einstellungen')?.addEventListener('click', () => einstellungsSeite.oeffnen());
// Ein Ziel aus der Schnittseite: Deren Suche öffnet das Pult mit `?einstZiel=<Kennung>` in einem neuen Fenster.
// Die Seite zeigt dann diese Einstellung hervorgehoben; Schliessen führt ins Ausgangsfenster zurück.
{
  const einstZiel = new URLSearchParams(location.search).get('einstZiel');
  if (einstZiel !== null) window.setTimeout(() => einstellungsSeite.oeffnen({ ziel: einstZiel, fremd: true }), 0);
}
const einstiegParameter = new URLSearchParams(location.search);
if (einstiegParameter.get('uebung') === 'uebergang' && einstiegParameter.get('projekt')) {
  const name = einstiegParameter.get('projekt');
  const stand = document.getElementById('pult-uebung-stand');
  const start = document.getElementById('pult-uebung-start');
  document.getElementById('pult-einstieg').open = true;
  document.getElementById('pult-uebung').hidden = false;
  stand.textContent = 'Übungskopie: ' + name + '. Pultregler und Transport wirken auf die aktuell geladenen Decks.';
  // Ankunft aus „Zur Deck-Übung“: Die Karte ist die letzte Rasterzeile unter Pult
  // und Tafeln. Nach dem Aufbau des Pults (`panels.starte()` am Modulende) und zwei
  // Bildern holt das Pult sie einmal ins Bild und legt den Fokus auf ihren Start.
  window.setTimeout(() => requestAnimationFrame(() => requestAnimationFrame(() => {
    const karte = document.getElementById('pult-uebung');
    if (!karte || karte.hidden || start.hidden) return;
    karte.scrollIntoView({ block: 'center', inline: 'nearest' });
    start.focus({ preventScroll: true });
  })), 0);
  start.addEventListener('click', async () => {
    start.disabled = true;
    try {
      const antwort = await fetch('/projekt?name=' + encodeURIComponent(name) + '&format=kanonisch&token=' + encodeURIComponent(token()));
      if (!antwort.ok) throw new Error('Projektkopie nicht lesbar (HTTP ' + antwort.status + ')');
      await antwort.json();
      start.hidden = true;
      baueUebungsSchritte(document.getElementById('pult-uebung-schritte'), UEBERGANG_SCHRITTE, {
        fokus: einstiegFokus,
        beenden: () => { document.getElementById('pult-uebung-schritte').replaceChildren(); start.hidden = false; start.disabled = false; stand.textContent = 'Übung beendet. Decks und Aufnahme bleiben in ihrem aktuellen Zustand.'; start.focus(); },
      });
    } catch (e) { stand.textContent = e.message; start.disabled = false; }
  });
}

// Der zuletzt gewaehlte Reiter wird erst nach `panels.starte()` wiederhergestellt -
// siehe dort.

// ── Splitter: die Breiten im Pult verschieben ────────────────────────
//
// Drei Zahlen, die zusammen 100 ergeben: Deck A, Mixer, Deck B in Prozent
// der Pultbreite. Der linke Splitter verschiebt die Grenze zwischen A und
// Mixer, der rechte die zwischen Mixer und B — die jeweils dritte Breite
// ergibt sich, denn die Summe bleibt.

/** Prozentgrenzen. Der Mixer trägt Crossfader und Summe — darunter wird er unbedienbar. */
const PULT_MIN_DECK = 20;
const PULT_MIN_MIXER = 14;
/**
 * Die drei Anteile teilen, was der Master übrig lässt. Dieselbe Zahl steht im Stylesheet
 * (`.pult`, `index.css`). Die Vorgabe ist mal diesem Faktor die Aufteilung 33,33/15/18,33/33,33,
 * die auch `vorgabeBlatt` setzt.
 */
const PULT_OHNE_MASTER = 0.8167;
const PULT_VORGABE = { a: 40.82, m: 18.36, b: 40.82 };

const pultBreiten = { ...PULT_VORGABE };
const pultElement = document.querySelector('.pult');

/** Schreibt die drei Breiten ins CSS, in die Separatoren und in den Speicher. */
function setzePult(merken = true) {
  if (!pultElement) return;
  for (const [schluessel, wert] of Object.entries(pultBreiten)) {
    pultElement.style.setProperty(`--pult-${schluessel}`, `${wert.toFixed(2)}%`);
  }
  for (const s of document.querySelectorAll('.splitter')) {
    const eigenes = s.dataset.splitter === 'a' ? pultBreiten.a : pultBreiten.b;
    const anderes = s.dataset.splitter === 'a' ? pultBreiten.b : pultBreiten.a;
    s.setAttribute('aria-valuenow', eigenes.toFixed(0));
    // Das Maximum hängt vom anderen Deck ab: Was dieses Deck höchstens bekommen kann,
    // ist alles ausser dem anderen Deck und dem Mixer.
    s.setAttribute('aria-valuemin', String(PULT_MIN_DECK));
    s.setAttribute('aria-valuemax', (100 - anderes - PULT_MIN_MIXER).toFixed(0));
    // Eine Ziffer allein sagt einer Sprachausgabe nichts über die Einheit.
    s.setAttribute('aria-valuetext', `${eigenes.toFixed(0)} Prozent`);
  }
  if (!merken) return;
  try {
    einstellungsSitzung.setItem('hades-pult',
      `${pultBreiten.a.toFixed(2)} ${pultBreiten.m.toFixed(2)} ${pultBreiten.b.toFixed(2)}`);
  } catch {
    // Privater Modus. Das Pult beginnt dann eben wieder in der Vorgabe.
  }
}

/**
 * Setzt eine Deckbreite und rechnet den Mixer nach.
 *
 * Beschnitten wird an drei Stellen, nicht an einer: Das gezogene Deck, das
 * andere Deck und der Mixer haben alle ihre Untergrenze. Ohne die dritte
 * Prüfung schiebt ein weit gezogener Splitter den Mixer auf null.
 */
function setzeDeckbreite(welches, prozent) {
  const anderes = welches === 'a' ? pultBreiten.b : pultBreiten.a;
  const hoechstens = 100 - anderes - PULT_MIN_MIXER;
  const wert = Math.max(PULT_MIN_DECK, Math.min(hoechstens, prozent));
  pultBreiten[welches] = wert;
  pultBreiten.m = 100 - pultBreiten.a - pultBreiten.b;
}

for (const splitter of document.querySelectorAll('.splitter')) {
  const welches = splitter.dataset.splitter;

  splitter.addEventListener('pointerdown', (ereignis) => {
    if (!pultElement) return;
    ereignis.preventDefault();
    // `setPointerCapture`: Der Zeiger darf beim Ziehen über andere
    // Elemente laufen, ohne dass die Bewegung verlorengeht. Falle dabei:
    // `event.target` zeigt danach immer auf das Element mit der Capture —
    // gerechnet wird deshalb aus `clientX` gegen das Pult, nie aus dem
    // Ziel des Ereignisses.
    splitter.setPointerCapture(ereignis.pointerId);
    splitter.dataset.zieht = 'true';
  });

  splitter.addEventListener('pointermove', (ereignis) => {
    if (splitter.dataset.zieht !== 'true' || !pultElement) return;
    const kasten = pultElement.getBoundingClientRect();
    if (kasten.width === 0) return;
    const anteil = ((ereignis.clientX - kasten.left) / kasten.width) * 100;
    // Die Anteile gelten für das Pult ohne den Master (PULT_OHNE_MASTER): Die Kante unter dem
    // Zeiger liegt bei Anteil mal Faktor, also wird durch ihn geteilt.
    setzeDeckbreite(welches, (welches === 'a' ? anteil : 100 - anteil) / PULT_OHNE_MASTER);
    // Beim Ziehen nicht in den Speicher schreiben: Das wären hunderte
    // Schreibvorgänge je Bewegung. Gemerkt wird beim Loslassen.
    setzePult(false);
  });

  for (const art of ['pointerup', 'pointercancel']) {
    splitter.addEventListener(art, (ereignis) => {
      if (splitter.dataset.zieht !== 'true') return;
      splitter.dataset.zieht = 'false';
      splitter.releasePointerCapture?.(ereignis.pointerId);
      setzePult();
    });
  }

  // Tastatur (WCAG 2.1.1). Ein Prozent je Druck, mit Umschalt fünf —
  // dieselbe Staffelung wie beim Crossfader.
  splitter.addEventListener('keydown', (ereignis) => {
    const richtung = { ArrowLeft: -1, ArrowRight: 1 }[ereignis.key];
    if (richtung === undefined && ereignis.key !== 'Home') return;
    ereignis.preventDefault();
    // Der globale Crossfader liegt auch auf den Pfeiltasten.
    ereignis.stopPropagation();
    if (ereignis.key === 'Home') {
      Object.assign(pultBreiten, PULT_VORGABE);
      notiere('Pult: Breiten zurückgesetzt');
    } else {
      const schritt = (ereignis.shiftKey ? 5 : 1) * richtung * (welches === 'a' ? 1 : -1);
      setzeDeckbreite(welches, pultBreiten[welches] + schritt);
    }
    setzePult();
  });
}

// Die zuletzt eingestellten Breiten wiederherstellen.
try {
  const gemerkt = einstellungsSitzung.getItem('hades-pult');
  if (gemerkt) {
    const [a, m, b] = gemerkt.split(' ').map(Number);
    // Nur übernehmen, wenn die Zahlen zusammenpassen. Eine von Hand
    // verdorbene Zeile darf das Pult nicht zerlegen.
    const summe = a + m + b;
    if ([a, m, b].every(Number.isFinite) && Math.abs(summe - 100) < 0.5
        && a >= PULT_MIN_DECK && b >= PULT_MIN_DECK && m >= PULT_MIN_MIXER) {
      Object.assign(pultBreiten, { a, m, b });
    }
  }
} catch {
  // siehe oben
}
setzePult(false);

// ── Ansicht: Zonen des Pults zu- und aufklappen ──────────────────────
//
// Drei Schalter in der Kopfleiste, ein Zustand für beide Decks. Gemerkt
// wird er wie der Reiter — wer sein Pult einmal eingerichtet hat, findet
// es nach dem nächsten Start wieder so vor.

const ansichtKnoepfe = [...document.querySelectorAll('.ansicht-knopf')];

/** Schreibt eine Zone ins DOM, in den Schalter und in den Speicher. */
function setzeZone(zone, an, merken = true) {
  if (!(zone in zonenAn)) return;
  zonenAn[zone] = an;
  // Als data-Attribut am `body`: So kann das CSS den Zustand benennen und
  // ein Prüflauf ihn ablesen, ohne die Schalter zu befragen.
  document.body.dataset[`zone${zone[0].toUpperCase()}${zone.slice(1)}`] = an ? 'an' : 'aus';
  const knopf = ansichtKnoepfe.find((k) => k.dataset.zone === zone);
  if (knopf) knopf.setAttribute('aria-pressed', String(an));

  // Wie viele Zonen offen sind - fuer das CSS.
  //
  // Wer alle zuklappt, will Platz fuer die Tafel darunter.
  document.body.dataset.zonenOffen = String(
    Object.keys(zonenAn).filter((z) => zonenAn[z]).length,
  );
  // Beim Aufklappen muss einmal neu gezeichnet werden.
  zustand.schmutzig = true;

  // Die Pultzeile folgt hier absichtlich nicht.

  if (!merken) return;
  try {
    einstellungsSitzung.setItem('hades-zonen',
      Object.keys(zonenAn).filter((z) => zonenAn[z]).join(' '));
  } catch {
    // Privater Modus oder abgeschaltete Speicherung. Kein Grund für einen
    // Fehler — die Ansicht beginnt dann eben wieder vollständig.
  }
}

for (const knopf of ansichtKnoepfe) {
  knopf.addEventListener('click', () => {
    const zone = knopf.dataset.zone;
    setzeZone(zone, !zonenAn[zone]);
    notiere(`Ansicht: ${zone} ${zonenAn[zone] ? 'eingeblendet' : 'ausgeblendet'}`);
  });
}

// Die zuletzt eingerichtete Ansicht wiederherstellen.
try {
  const gemerkt = einstellungsSitzung.getItem('hades-zonen');
  if (gemerkt !== null) {
    const offen = gemerkt.split(' ').filter(Boolean);
    for (const zone of Object.keys(zonenAn)) {
      setzeZone(zone, offen.includes(zone), false);
    }
  }
} catch {
  // siehe oben
}

// ── Pad-Reiter: welche Funktion die Pad-Fläche zeigt ────────────────
//
// Der Reiter gilt für genau ein Deck.
//
// Sonst sprängen bei einem Druck auf „Hotcues“ in Deck B alle Decks um, und weil
// die vier Tafeln verschieden hoch sind, verschöbe sich dabei jede andere Karte.

/**
 * @param {string} pad
 * @param {boolean} merken
 * @param {HTMLElement|null} flaeche Die `.pads` eines Decks; `null` = alle.
 */
function setzePadReiter(pad, merken = true, flaeche = null) {
  if (!PAD_REITER.includes(pad)) return;
  const flaechen = flaeche ? [flaeche] : document.querySelectorAll('.pads');
  for (const f of flaechen) {
    f.dataset.padReiter = pad;
    for (const knopf of f.querySelectorAll('.pad-reiter-knopf')) {
      const gewaehlt = knopf.dataset.pad === pad;
      knopf.setAttribute('aria-selected', String(gewaehlt));
      // Roving-Tabindex: Nur der gewählte Reiter ist eine Tabulator-Station,
      // innerhalb des Bands wird mit den Pfeilen gewechselt (ARIA-Praxis).
      knopf.tabIndex = gewaehlt ? 0 : -1;
    }
  }
  // Womit das nächste neue Deck beginnt.
  zustand.padReiter = pad;
  zustand.schmutzig = true;
  if (!merken) return;
  try {
    einstellungsSitzung.setItem('hades-pad-reiter', pad);
  } catch {
    // Privater Modus — dann beginnt die Fläche eben wieder beim Beatloop.
  }
}

// Die Pad-Reiter am Dokument verdrahtet, nicht Knopf für Knopf.
//
// Ein Deck, das später dazukommt (Kanalzahl auf 4), bekäme sonst nie einen
// Handler.
document.addEventListener('click', (ereignis) => {
  const knopf = ereignis.target.closest?.('.pad-reiter-knopf');
  if (knopf) setzePadReiter(knopf.dataset.pad, true, knopf.closest('.pads'));
});

// ── Kein Zieh-Geist des Browsers auf einem Griff
//
// Der Browser startet sein eigenes Drag auf markiertem Text, auf Bildern
// und auf Links. Sobald es laeuft, schluckt es jedes weitere
// `pointermove` - die eigene Geste ist dann still tot, und am Zeiger
// haengt ein halbdurchsichtiges Abbild.
document.addEventListener('dragstart', (ereignis) => {
  if (ereignis.target.closest?.('.deck')) ereignis.preventDefault();
});

document.addEventListener('keydown', (ereignis) => {
  const knopf = ereignis.target.closest?.('.pad-reiter-knopf');
  if (!knopf) return;
  const schritte = {
    ArrowRight: 1, ArrowLeft: -1,
    Home: -PAD_REITER.length, End: PAD_REITER.length,
  };
  const schritt = schritte[ereignis.key];
  if (schritt === undefined) return;
  // Wie beim großen Reiterband: Der globale Crossfader liegt auch auf den
  // Pfeiltasten, hier hat der Reiter Vorrang.
  ereignis.preventDefault();
  ereignis.stopPropagation();
  const i = PAD_REITER.indexOf(knopf.dataset.pad);
  const ziel = Math.max(0, Math.min(PAD_REITER.length - 1, i + schritt));
  setzePadReiter(PAD_REITER[ziel], true, knopf.closest('.pads'));
  // Der Fokus folgt der Auswahl — aber im eigenen Deck. Das Band, in dem
  // der gedrückte Knopf sitzt, ist der Bezug; ohne diese Grenze gewinnt
  // immer Deck A.
  const band = knopf.closest('.pad-reiter') ?? document;
  band.querySelector(`.pad-reiter-knopf[data-pad="${PAD_REITER[ziel]}"]`)?.focus();
});

setzePadReiter('loops', false);
try {
  const gemerkt = einstellungsSitzung.getItem('hades-pad-reiter');
  if (gemerkt) setzePadReiter(gemerkt, false);
} catch {
  // siehe oben
}

// ── Muster-Plätze und Pattern-Kette ──────────────────────────────────
//
// Der Sequenzer hält acht Muster.

const platzReihe = document.querySelector('[data-rolle="plaetze"]');

/** Die acht Platz-Knöpfe. Einmal gebaut, sie ändern nur ihren Zustand. */
const platzKnoepfe = [];
if (platzReihe) {
  for (let i = 0; i < SEQ_SLOTS; i++) {
    const knopf = document.createElement('button');
    knopf.type = 'button';
    knopf.className = 'seq-platz';
    knopf.textContent = String(i + 1);
    knopf.dataset.platz = String(i);
    knopf.disabled = true;
    // Der Anfangswert. Sobald der erste Statusbericht da ist, schreibt
    // `zeichne()` ihn samt Zustand neu.
    knopf.setAttribute('aria-label', `Muster ${i + 1} bearbeiten`);
    knopf.setAttribute('aria-pressed', 'false');
    knopf.addEventListener('click', () => {
      sende(seqSlot(neueId(), i), `Sequenzer: Muster ${i + 1}`);
    });
    platzReihe.append(knopf);
    platzKnoepfe.push(knopf);
  }
}

/**
 * Nimmt ein Glied aus der Kette. Die dahinter ruecken auf.
 *
 * Nicht `wiederholungen = 0`: Das liesse ein Glied stehen, das nichts tut,
 * und die Liste waere um einen Eintrag laenger als die Musik.
 *
 * @param {number} i Der Index des Glieds.
 * @returns {boolean} Ob wirklich etwas entfernt wurde.
 */
function entferneGlied(i) {
  const laenge = zustand.kettenLaenge;
  if (i >= laenge) return false;
  if (laenge <= 1) {
    notiere('Das letzte Glied bleibt', 'schlecht');
    return false;
  }
  // Die Glieder dahinter eins nach vorn, gelesen aus dem Bericht.
  const kette = zustand.sequenzer?.kette ?? [];
  kette.splice(i, 1);
  for (let k = i; k < laenge - 1; k++) {
    const [platz, wdh] = kette[k] ?? [0, 1];
    sende(seqChainStep(neueId(), k, platz, wdh), null);
  }
  zustand.kettenLaenge = laenge - 1;
  sende(seqChainLength(neueId(), zustand.kettenLaenge), null);
  notiere(`Glied ${i + 1} entfernt — ${zustand.kettenLaenge} Glieder`, 'gut');
  return true;
}

// Die Ziffern 1 bis 8 wechseln den Muster-Platz — aber nur innerhalb der Tafel
// „Sequenzer".
//
// Nicht global: Dieselben Ziffern gehoeren im Bibliotheks-Suchfeld dem Text, und
// ein Kuerzel, das beim Tippen zuschlaegt, ist schlimmer als keines.
{
  const tafel = document.getElementById('tafel-sequenzer');
  tafel?.addEventListener('keydown', (ereignis) => {
    if (ereignis.ctrlKey || ereignis.altKey || ereignis.metaKey) return;
    const ziel = ereignis.target;
    if (ziel instanceof HTMLInputElement
      || ziel instanceof HTMLTextAreaElement
      || ziel instanceof HTMLSelectElement) return;
    const nr = Number(ereignis.key);
    if (!Number.isInteger(nr) || nr < 1 || nr > SEQ_SLOTS) return;
    ereignis.preventDefault();
    ereignis.stopPropagation();
    sende(seqSlot(neueId(), nr - 1), `Sequenzer: Muster ${nr}`);
  });
}

/**
 * Die acht Platzknöpfe aus dem Statusbericht. Im offenen Studio zeichnet sie der Projekteditor nach seinem Muster
 * (`binden`, `zeichnePlaetze`).
 */
function zeichnePlatzKnoepfe(bedienbar) {
  if (studioOffen()) return;
  const bearbeitet = zustand.sequenzer?.platz ?? 0;
  const klingt = zustand.sequenzer?.klingt ?? 0;
  for (const [i, knopf] of platzKnoepfe.entries()) {
    setzAus(knopf, !bedienbar);
    // Zwei Zustände, zwei Merkmale — nie Farbe allein: bearbeitet ist
    // gefüllt, klingend trägt einen Rahmen. Beides zugleich ist möglich.
    setzDaten(knopf, 'bearbeitet', String(i === bearbeitet));
    setzDaten(knopf, 'klingt', String(i === klingt));
    const was = [];
    if (i === bearbeitet) was.push('wird bearbeitet');
    if (i === klingt) was.push('klingt');
    if (knopf.hasAttribute('title')) knopf.removeAttribute('title');
    // Dasselbe für die Sprachausgabe (WCAG 4.1.2 — Name, Rolle, Wert).
    // `aria-pressed` für den bearbeiteten Platz: Er ist ein Umschalter, von
    // dem genau einer gedrückt ist.
    setzAttr(knopf, 'aria-pressed', String(i === bearbeitet));
    setzAttr(knopf, 'aria-label', was.length
      ? `Muster ${i + 1} — ${was.join(', ')}`
      : `Muster ${i + 1} bearbeiten`);
  }
}

// ── Erscheinungsbild: dunkel oder hell ──────────────────────────
//
// Ein Knopf ganz rechts in der Kopfleiste. Gemerkt wird die Wahl wie Reiter, Pult
// und Zonen — nur wiederhergestellt wird sie woanders: inline im `<head>`, vor dem
// ersten Bild.

/**
 * Führt in den Schnitt — für die Zeile „Schnitt“ der Einstellungsseite. Den Reiter selbst bedient `orte.js`: Der Schnitt liegt als
 * dritter Ort in diesem Fenster, auf Wunsch in einem eigenen.
 *
 * Mit `ziel` (die ID eines Schnitt-Ziels aus dem Katalog) zeigt er dieses Einstellungsziel; „Zurück“ öffnet dort die Einstellungen
 * wieder, mit derselben Suche.
 *
 * @param {string|null} [ziel]
 * @param {string} [suche]
 */
function oeffneSchnitt(ziel = null, suche = '') {
  // Die Einstellungsseite liegt über allen Orten: erst sie, dann der Wechsel.
  einstellungsSeite.schliessen();
  if (ziel) orte.imSchnitt({ einstellung: { ziel, suche } }, { bereich: 'schnitt', suche }); else orte.zeige('schnitt');
}
document.getElementById('einstieg-schnitt')?.addEventListener('click', (e) => {
  if (e.ctrlKey || e.shiftKey || e.metaKey) return;
  e.preventDefault();
  e.currentTarget.closest('details').open = false;
  orte.imSchnitt({ einstieg: true });
});

const themaKnopf = document.getElementById('thema-knopf');
const themaWort = document.getElementById('thema-wort');

/** @param {boolean} hell
   @param {boolean} merken */
function setzeThema(hell, merken = true) {
  if (hell) {
    document.documentElement.dataset.thema = 'hell';
  } else {
    delete document.documentElement.dataset.thema;
  }
  // Der Knopf nennt das Ziel, nicht den Zustand: Wer hell sieht, klickt
  // auf „Dunkel“. Deshalb auch kein `aria-pressed` — siehe index.html.
  const ziel = hell ? 'Dunkel' : 'Hell';
  if (themaWort) themaWort.textContent = ziel;
  if (themaKnopf) {
    const satz = `Zu ${hell ? 'dunklem' : 'hellem'} Erscheinungsbild wechseln`;
    themaKnopf.setAttribute('aria-label', satz);
    themaKnopf.title = satz;
  }
  // Das Kurvenbild liegt in einem Canvas — es erbt die neuen Farben nicht,
  // es muss neu gemalt werden. Ohne das behielte es die Farben des alten
  // Themas, bis jemand den Fader anfasst.
  zeichneKurvenbild();
  // Das eigene Fenster steht beim nächsten Start schon in dieser Farbe da, bevor die Seite lädt.
  globalThis.chrome?.webview?.postMessage({ type: 'hadesThema', hell });
  if (!merken) return;
  try {
    einstellungsSitzung.setItem('hades-thema', hell ? 'hell' : 'dunkel');
  } catch {
    // Privater Modus oder abgeschaltete Speicherung — kein Grund für einen
    // Fehler. Der nächste Start beginnt dann eben wieder dunkel.
  }
}

if (themaKnopf) {
  themaKnopf.addEventListener('click', () => {
    const hell = document.documentElement.dataset.thema !== 'hell';
    setzeThema(hell);
    notiere(`Erscheinungsbild: ${hell ? 'hell' : 'dunkel'}`);
  });
}

// Beschriftung an den Zustand angleichen, den das `<head>`-Skript gesetzt hat.
setzeThema(document.documentElement.dataset.thema === 'hell', false);

/**
 * Das Erscheinungsbild gilt für beide Fenster, sofort.
 *
 * Die Gegenrichtung zu `schnitt.js`: Wer dort auf „Hell" klickt, soll es hier
 * sehen, ohne neu zu laden. Daneben teilen beide Fenster die Wellenpalette; deren
 * Speicherereignis behandelt `wellenpalette.js`.
 */
window.addEventListener('storage', (e) => {
  if (e.key !== 'hades-thema') return;
  setzeThema(e.newValue === 'hell', false);
});

// ── Passung zwischen den Decks ───────────────────────────────────────
//
// Beide Decks zeigen ihre Tonart und ihr Tempo. Zwei Zahlen nebeneinander
// beantworten nicht die Frage, die man im Set hat: Passt das zusammen?

/**
 * Zerlegt eine Camelot-Angabe wie „8A" in Zahl und Buchstabe.
 *
 * @returns {{zahl: number, moll: boolean}|null}
 */
function camelotTeile(text) {
  const m = /^(\d{1,2})([AB])$/.exec(String(text ?? '').trim().toUpperCase());
  if (!m) return null;
  const zahl = Number(m[1]);
  if (zahl < 1 || zahl > 12) return null;
  return { zahl, moll: m[2] === 'A' };
}

/** Abstand auf dem Zwölferrad — 12 und 1 sind Nachbarn, nicht elf auseinander. */
function radabstand(a, b) {
  const roh = Math.abs(a - b) % 12;
  return Math.min(roh, 12 - roh);
}

/**
 * Es gelten die Regeln des Camelot-Rads.
 *
 * @returns {{art: string, text: string}}
 */
function tonartPassung(a, b) {
  const x = camelotTeile(a);
  const y = camelotTeile(b);
  if (!x && !y) return { art: 'unbekannt', text: 'keine Tonart erkannt' };
  if (!x) return { art: 'unbekannt', text: 'für A keine Tonart erkannt' };
  if (!y) return { art: 'unbekannt', text: 'für B keine Tonart erkannt' };

  if (x.zahl === y.zahl && x.moll === y.moll) {
    return { art: 'gleich', text: 'gleiche Tonart' };
  }
  if (x.zahl === y.zahl) {
    return { art: 'parallel', text: 'Paralleltonart — passt' };
  }
  if (x.moll === y.moll && radabstand(x.zahl, y.zahl) === 1) {
    return { art: 'nachbar', text: 'Nachbar im Quintenzirkel — passt' };
  }
  if (x.moll === y.moll && (y.zahl - x.zahl + 12) % 12 === 7) {
    return { art: 'schub', text: 'einen Halbton höher — hebt die Energie' };
  }
  return { art: 'fremd', text: 'harmonisch weit auseinander' };
}

/**
 * Zeichnet die Passungsanzeige im Mixer.
 *
 * Die Rechnung steht in `tonartPassung` und in `pult-bild.js`; hier wird nur geschrieben.
 */
function zeichnePassung() {
  const kasten = el['passung'];
  if (!kasten) return;

  const a = zustand.decks.get(Deck.A);
  const b = zustand.decks.get(Deck.B);
  const tA = zustand.tracks.get(Deck.A);
  const tB = zustand.tracks.get(Deck.B);
  const hatA = Boolean(a?.hatTrack);
  const hatB = Boolean(b?.hatTrack);

  // Tonart: die der Datei aus dem trackLoaded-Ereignis, verschoben um das Tempo — verglichen wird, was man hört.
  const klingt = (d, t) => klingendeCamelot(t?.analyse?.tonart?.camelot, d?.pitchProzent, d?.keylock);
  const kA = klingt(a, tA);
  const kB = klingt(b, tB);

  let art;
  let tonartSatz;
  let tempo = passungTempo({});
  if (!hatA || !hatB) {
    //  Hier gehört kein Strich hin, sondern die nächste
    // Handlung — und zwar die genaue: Steht A schon, ist „A und B“ falsch.
    art = 'leer';
    const fehlt = !hatA && !hatB ? 'A und B' : (hatA ? 'B' : 'A');
    tonartSatz = `Track in ${fehlt} laden`;
  } else {
    const passung = tonartPassung(kA, kB);
    art = passung.art;
    tonartSatz = kA && kB ? `${kA} → ${kB}: ${passung.text}` : passung.text;
    // Tempo: die effektiven BPM, also inklusive Pitch. Zwei rohe BPM-Zahlen
    // nebeneinander lügen, sobald jemand am Tempo gedreht hat.
    tempo = passungTempo({
      bpmA: a.effektiveBpm,
      bpmB: b.effektiveBpm,
      pitchProzentB: b.pitchProzent ?? 0,
      bereichB: bedienungen.get(Deck.B)?.pitchBereich,
    });
  }
  setzDaten(kasten, 'art', art);

  // Der Satz: für die Vorlesung und als Tooltip. Leer, solange ein Track fehlt.
  const tempoSatz = hatA && hatB ? tempo.satz : '';
  setzText(el['passung-tonart'], tonartSatz);
  setzText(el['passung-tempo'], tempoSatz);
  setzAttr(kasten, 'title', tempoSatz ? `${tonartSatz}. ${tempoSatz}` : tonartSatz);

  // Die Chips: leer (kein Track), unbekannt (Track, aber keine Tonart erkannt), da.
  for (const [kennung, hat, camelot] of [['a', hatA, kA], ['b', hatB, kB]]) {
    const chip = kasten.querySelector(`.passung-chip[data-deck="${kennung}"]`);
    if (!chip) continue;
    const chipZustand = !hat ? 'leer' : (camelot ? 'da' : 'unbekannt');
    setzDaten(chip, 'zustand', chipZustand);
    setzText(chip.querySelector('.passung-zahl'), chipZustand === 'da' ? camelot : '');
  }

  // Der Tempobalken. `weit` und `passt` kommen aus dem Urteil des Satzes; ohne Reglerbereich gibt es
  // keines, dann steht der Balken neutral (`offen`).
  const balken = kasten.querySelector('.passung-tempobild');
  if (balken) {
    let tempoZustand = 'offen';
    if (art === 'leer') tempoZustand = 'leer';
    else if (tempo.art === 'unbekannt') tempoZustand = 'unbekannt';
    else if (tempo.art === 'gleich') tempoZustand = 'gleich';
    else if (tempo.urteil === 'passt') tempoZustand = 'passt';
    else if (tempo.urteil === 'zu weit') tempoZustand = 'weit';
    setzDaten(balken, 'tempo', tempoZustand);
    setzStil(balken, '--t', String(Math.round(tempoAnteil(tempo.prozent) * 1000) / 1000));
    setzText(el['passung-tempozahl'], art === 'leer' ? '' : (tempo.prozent === null ? '' : `B ${tempoKurz(tempo.prozent)}`));
  }
}

// ── Tastenkürzel ─────────────────────────────────────────────────────
//
// Im Übergang hat man eine Hand am Crossfader und eine am EQ. Wer dann
// noch mit der Maus einen Play-Knopf treffen muss, hat verloren.

// ── Das Ziel-Deck
//
// Die Tasten 1 … 8, C, O, Y, Komma und Punkt wirken auf das Deck, an dem man zuletzt gearbeitet hat:
// ein Klick oder der Fokus in seiner Karte, oder eine der festen Deck-Tasten (Q, A, S: A · P, K, L: B).
const zielDeck = erzeugeZiel(Deck.A);
document.addEventListener('pointerdown', (ereignis) => zielDeck.setze(deckAusZiel(ereignis.target)), true);
document.addEventListener('focusin', (ereignis) => zielDeck.setze(deckAusZiel(ereignis.target)));

/** Die Marke „Tasten“ im Kopf der Deckkachel; sie entsteht beim ersten Zeichnen und bleibt dann stehen. */
function zielMarke(bedienung) {
  // Gefunden wird sie einmal; der Kopf entsteht erst mit dem Panel und bleibt dann stehen.
  if (bedienung.zielKnoten?.isConnected) return bedienung.zielKnoten;
  const kopf = bedienung.wurzel.closest('[data-panel]')?.querySelector(':scope > .panel-kopf');
  if (!kopf) return null;
  let marke = kopf.querySelector(':scope > .panel-ziel');
  if (!marke) {
    marke = document.createElement('span');
    marke.className = 'panel-ziel';
    marke.append(symbol('tastatur', 14));
    marke.setAttribute('role', 'img');
    marke.setAttribute('aria-label', 'Tastenkürzel wirken auf dieses Deck');
    marke.title = 'Tastenkürzel wirken auf dieses Deck';
    kopf.querySelector(':scope > .panel-name')?.after(marke);
  }
  bedienung.zielKnoten = marke;
  return marke;
}

function zeichneZiel() {
  const ziel = zielDeck.aktuell();
  for (const [kennung, bedienung] of bedienungen) {
    const ist = kennung === ziel ? 'ja' : 'nein';
    setzDaten(bedienung.wurzel, 'ziel', ist);
    setzDaten(zielMarke(bedienung), 'ziel', ist);
  }
}

/**
 * Last und Latenz im Kopf. Dieselben Felder des Statusberichts wie die Technik-Tafel: `last` ist der
 * Anteil der Periode, den die Berechnung braucht (0 … 1), `ausgabelatenzMs` die gemessene Latenz.
 *
 * @param {{last?: number, ausgabelatenzMs?: number}|null|undefined} audio
 */
function zeichneKopfstatus(audio) {
  const kopf = el['kopf-last'];
  if (!kopf) return;
  const last = Number.isFinite(audio?.last) ? audio.last * 100 : null;
  const ms = audio?.ausgabelatenzMs ?? 0;
  const lastText = last === null ? '—' : `${zahl(last, last < 10 ? 1 : 0)} %`;
  const latenzText = ms > 0 ? `${zahl(ms, ms < 100 ? 1 : 0)} ms` : '—';
  setzText(el['kopf-last-wert'], lastText);
  setzText(el['kopf-latenz-wert'], latenzText);
  const art = last === null ? 'leer' : (last >= 85 ? 'kritisch' : 'ok');
  setzDaten(kopf, 'last', art);
  // Läuft eine Aufnahme, stehen Lampe und Marken-Knopf im Kopf: Dann zeigt das Feld nur die Last (die Latenz ist eine
  // Eigenschaft des Geräts, die Last ändert sich). Gelesen wird das Attribut, kein Layout.
  setzDaten(kopf, 'eng', el['rec-lampe'] && !el['rec-lampe'].hidden ? 'ja' : 'nein');
  // Fehlt das Ausgabegerät (die Lampe „Gerät weg“ steht), gibt es nichts zu messen, und die Lampe braucht den Platz.
  setzDaten(kopf, 'aus', el['geraet-lampe'] && !el['geraet-lampe'].hidden ? 'ja' : 'nein');
  const satz = `Rechenlast und Latenz der Audio-Ausgabe: Last ${lastText}${art === 'kritisch' ? ' (kritisch)' : ''}, Latenz ${latenzText}`;
  if (kopf.getAttribute('aria-label') !== satz) kopf.setAttribute('aria-label', satz);
}
zielDeck.beiAenderung(zeichneZiel);

/** Ein gehaltener Pitch-Bend endet mit dem Loslassen, dem Fokusverlust und dem Wegschalten des Fensters. */
function alleBendsLoesen() {
  for (const bedienung of bedienungen.values()) {
    bedienung.bendeEnde();
    // Ein gehaltener Cue-Knopf endet ebenso: Fokusverlust und Wegschalten sind ein Loslassen.
    bedienung.cueLoslassen?.();
  }
}
document.addEventListener('keyup', (ereignis) => {
  const befehl = pultTasteLosgelassen(ereignis);
  if (befehl?.bend) for (const bedienung of bedienungen.values()) bedienung.bendeEnde();
  if (befehl?.halten) for (const bedienung of bedienungen.values()) bedienung.cueLoslassen?.();
});
window.addEventListener('blur', alleBendsLoesen);
document.addEventListener('visibilitychange', () => {
  if (document.hidden) alleBendsLoesen();
});

/** Aktionen lesen denselben Registereintrag wie die sichtbare Hilfe. */
const PULT_BEFEHLE = {
  deckA: () => schalteDeck(Deck.A),
  deckB: () => schalteDeck(Deck.B),
  sequenzer: () => el['seq-start']?.click(),
  // Strg + Punkt: Mit Strg kommt keine Taste über `tasteGehtAnUns` hierher; den Wechsel
  // führt der eigene Hörer bei `ruesteArbeitsbereich` aus. Die Zeile steht im Register,
  // damit die Karte die Taste nennt.
  arbeitsbereich: () => arbeitsbereich.umschalten(),
  crossfader: e => schiebeXfade(e.key === 'ArrowLeft' ? -1 : 1),
  mitte: () => el['xfade-mitte']?.click(),
  sprungA: springeMitTaste,
  sprungB: springeMitTaste,
  hotcue: (e) => zielBedienung()?.hotcueTaste(Number(e.key) - 1),
  cue: () => zielBedienung()?.cueTaste(),
  loop: () => zielBedienung()?.loopTaste(),
  sync: () => zielBedienung()?.syncTaste(),
  bendLangsam: (e, befehl) => zielBedienung()?.bendeStart(befehl.bend),
  bendSchnell: (e, befehl) => zielBedienung()?.bendeStart(befehl.bend),
  suche: () => einstiegFokus('bibliothek'),
  hilfe: () => schalteKuerzelkarte(),
};

/** Die Bedienung des Ziel-Decks. */
function zielBedienung() {
  let bedienung = bedienungen.get(zielDeck.aktuell());
  if (!bedienung) {
    zielDeck.setze(Deck.A);
    bedienung = bedienungen.get(Deck.A);
  }
  return bedienung;
}

/** Im offenen Studio gehören die Tasten dem Studio: dort wählen die Ziffern den Musterplatz. */
function studioOffen() {
  return seqArbeitsplatz?.offen() ?? false;
}
/** Ist vom Pult etwas zu sehen? Unter dem offenen Studio nicht, außer die Einstellungsseite leiht sich seine Regler. */
const pultIstZuSehen = () => !studioOffen() || (einstellungsSeite?.offen() ?? false);

function springeMitTaste(e, befehl) {
  const d = zustand.decks.get(befehl.deck);
  if (!d?.hatTrack) {
    notiere(`Deck ${befehl.deck.toUpperCase()}: kein Track geladen`, 'schlecht');
    return;
  }
  bedienungen.get(befehl.deck)?.springe(e.key.toLowerCase() === befehl.zurueck ? -4 : 4);
}

/** Startet oder pausiert ein Deck — dasselbe wie ein Klick auf den Knopf. */
function schalteDeck(k) {
  if (k === zustand.seqZiel) { stueckAmDeck.schalte(); return; }
  const d = zustand.decks.get(k);
  if (!d?.hatTrack) {
    notiere(`Deck ${k.toUpperCase()}: kein Track geladen`, 'schlecht');
    return;
  }
  const laeuft = d.laeuft ?? false;
  sende(
    laeuft ? pause(neueId(), k) : play(neueId(), k),
    `Deck ${k.toUpperCase()}: ${laeuft ? 'Pause' : 'Abspielen'} [Taste]`,
  );
}

/** Schiebt den Crossfader um einen Schritt. */
function schiebeXfade(richtung) {
  const schritt = 0.05;
  const neu = Math.max(-1, Math.min(1, zustand.gewuenschteXfade + richtung * schritt));
  zustand.gewuenschteXfade = neu;
  if (el.xfade) el.xfade.value = String(Math.round(neu * SCHIEBER_MAX));
  zustand.schmutzig = true;
  sendeXfade();
}

const BEDIENT_SICH_SELBST = 'button, summary, a[href], [role="button"], [role="link"]';

/**
 * Tasten, die dem Element unter dem Fokus gehören, wenn es sich selbst bedient.
 *
 * Sonst drückt man einen Knopf, tippt weiter — und mischt dabei über.
 */
const TASTEN_DES_ELEMENTS = new Set([
  ' ', 'Enter', 'ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown',
]);

/**
 * Ob ein modaler Dialog offen ist.
 */
function modalerDialogOffen() {
  if (typeof document.querySelector !== 'function') return false;
  try {
    return document.querySelector('dialog:modal') !== null;
  } catch {
    // Ein Browser ohne `:modal` kennt die Abfrage nicht; dann gilt `[open]`.
    return document.querySelector('dialog[open]') !== null;
  }
}

function tasteGehtAnUns(ereignis) {
  if (ereignis.ctrlKey || ereignis.altKey || ereignis.metaKey) return false;
  if (ereignis.defaultPrevented) return false;
  if (modalerDialogOffen()) return false;
  const ziel = ereignis.target;
  if (!ziel) return true;
  if (ziel.isContentEditable) return false;
  const art = ziel.tagName;
  if (art === 'INPUT' || art === 'TEXTAREA' || art === 'SELECT') {
    // Ein Schieberegler ist kein Textfeld: Dort sollen Pfeiltasten den
    // Regler bewegen, das macht der Browser selbst — also nicht doppelt.
    return false;
  }
  if (!TASTEN_DES_ELEMENTS.has(ereignis.key)) return true;
  return !ziel.closest?.(BEDIENT_SICH_SELBST);
}

document.addEventListener('keydown', (ereignis) => {
  if (!tasteGehtAnUns(ereignis)) return;
  // Der modale Schirm nimmt keine Musiktasten an. Nur sein eigenes Kürzel
  // darf ihn schließen; Esc hat den bestehenden Erfassungshörer.
  if (kuerzelkarteOffen() && ereignis.key !== '?') return;
  const befehl = pultTasteFinden(ereignis);
  if (!befehl) return;
  if (befehl.nurPult && studioOffen()) return;
  // Die Taste bleibt dann unberührt (kein preventDefault), der Browser darf sie haben.
  const kachel = befehl.kachel === 'ziel' ? `deck-${zielDeck.aktuell()}` : befehl.kachel;
  if (kachel && panels.kachelAbgelegt(kachel)) return;
  ereignis.preventDefault();
  if (befehl.ohneWiederholung && ereignis.repeat) return;
  if (befehl.deck) zielDeck.setze(befehl.deck);
  PULT_BEFEHLE[befehl.id](ereignis, befehl);
});

/**
 * Baut die sichtbare Liste der Kürzel — ein Kürzel, das niemand kennt, gibt
 * es nicht.
 *
 * Das Ziel kommt von aussen, weil es die Liste an zwei Orten gibt: in der Tafel
 * „Einstellungen" und auf dem Schirm, den `?` holt. Eine Liste, zwei Orte — nicht
 * zwei Listen.
 *
 * @param {Element|null|undefined} ziel
 */
function baueTastenhilfe(ziel) {
  if (!ziel) return;
  ziel.replaceChildren(
    ...pultTastenHilfe().map((t) => {
      const zeile = document.createElement('div');
      const kbd = document.createElement('kbd');
      kbd.textContent = tasten(t.taste);
      const was = document.createElement('span');
      was.textContent = tasten(t.was);
      zeile.append(kbd, was);
      return zeile;
    }),
  );
}
baueTastenhilfe(el['tastenhilfe']);
baueTastenhilfe(el['tastenhilfe-schirm']);

/**
 * Wohin der Fokus beim Schliessen zurückgeht.
 *
 * Ohne das stünde er nach dem Blick in die Karte am Dokumentanfang, und
 * wer mit der Tastatur arbeitet, müsste sich seinen Platz neu ertasten.
 */
let kuerzelHerkunft = null;

/**
 * Ob der Schirm gerade offen ist — gemessen an seiner Lage, nicht am
 * Attribut. `[hidden]` ist nur `display: none` mit der schwächsten
 * Spezifität; welche Regel am Ende gilt, sagt allein das Rechteck.
 */
function kuerzelkarteOffen() {
  const schirm = el['kuerzel-schirm'];
  return !!schirm && schirm.getBoundingClientRect().height > 0;
}

/**
 * Legt alles ausser dem Schirm still — oder gibt es wieder frei.
 *
 * Ein einziger fokussierbarer Knopf fängt den Tabulator nicht. Hinter dem
 * letzten Griff eines Kastens läuft der Browser durch den Rest des Dokuments
 * weiter; ein Tab führt auf den `<body>` und der zweite auf „Wellen" in
 * der Kopfleiste.
 *
 * @param {boolean} still `true` legt still, `false` gibt frei
 */
function stelleUmgebungStill(still) {
  const schirm = el['kuerzel-schirm'];
  for (const geschwister of document.body.children) {
    if (geschwister === schirm) continue;
    geschwister.inert = still;
  }
}

/**
 * Zeigt oder verbirgt die Kürzelkarte.
 *
 * @param {boolean} [an] weglassen heisst umschalten
 */
function schalteKuerzelkarte(an) {
  const schirm = el['kuerzel-schirm'];
  if (!schirm) return;
  const soll = an === undefined ? !kuerzelkarteOffen() : !!an;
  if (soll) {
    kuerzelHerkunft = document.activeElement;
    schirm.hidden = false;
    // Erst zeigen, dann stilllegen: `inert` entzieht dem gerade
    // fokussierten Element den Fokus, also muss der Schirm schon stehen,
    // wenn sein Knopf ihn übernimmt.
    stelleUmgebungStill(true);
    el['kuerzel-schliessen']?.focus();
    return;
  }
  stelleUmgebungStill(false);
  schirm.hidden = true;
  // Erst verbergen, dann zurückgeben: Auf einem Element, das gerade
  // `display: none` bekommt, bliebe der Fokus nicht liegen — der Browser
  // schöbe ihn auf den <body>, und die Rückgabe käme zu spät.
  if (kuerzelHerkunft?.isConnected) kuerzelHerkunft.focus();
  kuerzelHerkunft = null;
}

el['kuerzel-schliessen']?.addEventListener('click', () => schalteKuerzelkarte(false));

// Sichtbarer Zugang auch ohne Kenntnis von „?“ und ohne Umweg über Technik.
// Das Studio hat eine eigene Werkzeugleiste; beide öffnen denselben Schirm.
function ruesteTastenhilfeZugaenge() {
  for (const [selektor, id] of [['.topleiste', 'pult-tastenhilfe-knopf'], ['.seq-werkleiste', 'studio-tastenhilfe-knopf']]) {
    const kopf = document.querySelector(selektor);
    if (!kopf || document.getElementById(id)) continue;
    const knopf = document.createElement('button');
    knopf.type = 'button'; knopf.id = id;
    // Im Studio ein Zeichenknopf „?“ Der Name steht im aria-label und erscheint beim Zeigen wie bei jedem
    // Zeichenknopf.
    const studio = id === 'studio-tastenhilfe-knopf';
    knopf.className = 'knopf knopf-still tastenhilfe-knopf' + (studio ? ' seq-zeichenknopf' : '');
    // Im Pult das Symbol `frage`: eine Hilfe, kein Hauptknopf; so gross wie das
    // Zahnrad daneben (die Hoehe setzt das Stylesheet).
    if (studio) knopf.textContent = '?';
    else {
      knopf.replaceChildren(symbol('frage', 16));
      knopf.title = 'Tastaturhilfe (?)';
    }
    knopf.setAttribute('aria-label', 'Tastaturhilfe öffnen, Kürzel Fragezeichen');
    knopf.addEventListener('click', () => schalteKuerzelkarte(true));
    kopf.append(knopf);
  }
}
ruesteTastenhilfeZugaenge();

// Escape schliesst den Schirm — in der Erfassungsphase und nur, solange er
// offen ist.
//
// `panels.js` hört dieselbe Taste am Fenster ab und verlässt damit die
// Vollansicht.
document.addEventListener('keydown', (ereignis) => {
  if (ereignis.key !== 'Escape' || !kuerzelkarteOffen()) return;
  ereignis.stopPropagation();
  ereignis.preventDefault();
  schalteKuerzelkarte(false);
}, true);

// ── Mixer ────────────────────────────────────────────────────────────

/** Schickt die aktuelle Faderstellung samt Kurve und Form. */
function sendeXfade() {
  sende(setCrossfader(neueId(), zustand.gewuenschteXfade, zustand.gewuenschteKurve, {
    kurveWert: zustand.gewuenschterKurvenWert,
    cutIn: zustand.gewuenschteCutIn,
    hamster: zustand.gewuenschterHamster,
  }), null);
}

el.xfade?.addEventListener('input', () => {
  zustand.gewuenschteXfade = Number(el.xfade.value) / SCHIEBER_MAX;
  zustand.bedienung = true; // kein Vollbild je Zugschritt
  sendeXfade();
  // Die Marke im Kurvenbild sitzt auf der Faderstellung. Gezeichnet wird bei
  // Änderung, nicht je Frame — das Bild steht sonst 60-mal je Sekunde umsonst neu
  // da.
  zeichneKurvenbild();
});

el['xfade-mitte']?.addEventListener('click', () => {
  zustand.gewuenschteXfade = 0;
  if (el.xfade) el.xfade.value = '0';
  zustand.schmutzig = true;
  sendeXfade();
  zeichneKurvenbild();
  notiere('Crossfader auf Mitte');
});

el.kurve?.addEventListener('change', () => {
  zustand.gewuenschteKurve = el.kurve.value;
  // Eine Raste zu wählen heisst: zurück auf ihren festen Exponenten. Der
  // Streckenregler folgt optisch, aber `null` bleibt `null` — nur so klingt
  // `club` weiterhin bit-genau wie `club`.
  zustand.gewuenschterKurvenWert = null;
  setzeStreckenRegler();
  zustand.schmutzig = true;
  sendeXfade();
  notiere(`Crossfader-Kurve: ${el.kurve.value}`);
  zeigeKurvenwahl();
});

// ── Kurvenwahl ohne Klappe
//
// Die Knöpfe sind eine Sicht auf `#kurve`: Ein Klick setzt seinen Wert und löst `change` aus
// (derselbe Weg wie die Wahl im Feld), und `aria-pressed` folgt jeder Änderung — auch der aus
// dem Engine-Bericht, die ohne `change` schreibt; darum zieht `zeichne` den Stand nach.
// Gesperrt wie `#kurve`.
el.kurvenwahl = (() => {
  const klappe = document.querySelector('details.xfade-form-details');
  if (!(el.kurve instanceof HTMLSelectElement) || !klappe) return null;
  const leiste = document.createElement('div');
  leiste.className = 'xfade-kurve-wahl';
  leiste.setAttribute('role', 'group');
  leiste.setAttribute('aria-label', 'Crossfader-Kurve');
  const knoepfe = [...el.kurve.options].map((option) => {
    const knopf = document.createElement('button');
    knopf.type = 'button';
    knopf.className = 'knopf knopf-winzig';
    knopf.dataset.kurve = option.value;
    knopf.textContent = option.textContent.trim();
    // Das Kurvenbild über dem Namen: Mix, Club und Cut als Kurvenpaar — das Wort bleibt als Kurzwort,
    // unbekannte Werte behalten nur ihr Wort.
    const bild = { mix: 'xfmix', club: 'xfclub', cut: 'xfcut' }[option.value];
    if (bild) knopf.prepend(symbol(bild, 14));
    knopf.setAttribute('aria-pressed', String(option.value === el.kurve.value));
    knopf.disabled = el.kurve.disabled;
    knopf.addEventListener('click', () => {
      if (el.kurve.disabled || el.kurve.value === option.value) return;
      el.kurve.value = option.value;
      el.kurve.dispatchEvent(new Event('change', { bubbles: true }));
    });
    leiste.append(knopf);
    return knopf;
  });
  klappe.before(leiste);
  return knoepfe;
})();

/** Zieht Druckzustand und Sperre der Kurvenknöpfe nach `#kurve` — schreibt nur bei Änderung. */
function zeigeKurvenwahl() {
  // Am `el` und nicht als eigene Konstante: `zeichne` darf vor dieser Zeile laufen, ohne in die
  // zeitliche Sperre einer `const` zu laufen.
  const knoepfe = el.kurvenwahl;
  if (!knoepfe) return;
  for (const knopf of knoepfe) {
    setzAttr(knopf, 'aria-pressed', String(el.kurve.value === knopf.dataset.kurve));
    setzAus(knopf, el.kurve.disabled);
  }
}

/**
 * Wo der Streckenregler steht, wenn eine Raste gewählt ist.
 *
 * Der Exponent läuft logarithmisch von 1 bis 1000, also ist die Stelle einer
 * Raste `log(exponent) / log(1000)`. Mix und Club liegen damit ganz links
 * beziehungsweise bei 10 %, Cut ganz rechts.
 */
const RASTE_STRECKE = Object.freeze({
  [Kurve.MIX]: 0,
  [Kurve.CLUB]: Math.log(2) / Math.log(1000),
  [Kurve.CUT]: 1,
});

/** Stellt den Streckenregler auf die Stelle der gewählten Raste. */
function setzeStreckenRegler() {
  const w = RASTE_STRECKE[zustand.gewuenschteKurve] ?? 0;
  if (el['kurve-wert']) el['kurve-wert'].value = String(Math.round(w * 1000));
}

el['kurve-wert']?.addEventListener('input', () => {
  zustand.gewuenschterKurvenWert = Number(el['kurve-wert'].value) / 1000;
  zustand.bedienung = true; // kein Vollbild je Zugschritt
  sendeXfade();
});

for (const [id, seite] of [['cut-links', 0], ['cut-rechts', 1]]) {
  el[id]?.addEventListener('input', () => {
    // Das Feld führt Tausendstel als ganze Zahlen — wie der Filter. Ein
    // `step` von 0,005 hätte die Rastung des Mausrads verloren.
    const naechste = [...zustand.gewuenschteCutIn];
    naechste[seite] = Number(el[id].value) / 1000;
    zustand.gewuenschteCutIn = naechste;
    zustand.bedienung = true; // kein Vollbild je Zugschritt
    sendeXfade();
  });
}

el.hamster?.addEventListener('click', () => {
  zustand.gewuenschterHamster = !zustand.gewuenschterHamster;
  zustand.schmutzig = true;
  sendeXfade();
  notiere(`Hamster ${zustand.gewuenschterHamster ? 'an' : 'aus'}`);
});

/**
 * Zeichnet das Kurvenbild neben dem Crossfader.
 *
 * Die Punkte kommen aus der Engine, nicht aus einer zweiten Formel hier —
 * `mischung.kurveBild` ist aus derselben Funktion gefüllt, die den Ton macht.
 * Diese Funktion malt sie nur.
 */
function zeichneKurvenbild() {
  const leinwand = el['kurve-bild'];
  if (!(leinwand instanceof HTMLCanvasElement)) return;
  const stift = leinwand.getContext('2d');
  if (!stift) return;

  // Die Bitmap folgt der gezeichneten Grösse. Gerechnet wird unten in CSS-Pixeln; `mass` trägt
  // die Pixeldichte, damit Linien auf einem dichten Schirm nicht weich werden.
  const dichte = Math.max(1, window.devicePixelRatio || 1);
  const flaeche = zustand.kurveFlaeche;
  const sollB = flaeche ? Math.round(flaeche.b * dichte) : 0;
  const sollH = flaeche ? Math.round(flaeche.h * dichte) : 0;
  if (sollB > 0 && sollH > 0 && (leinwand.width !== sollB || leinwand.height !== sollH)) {
    leinwand.width = sollB;
    leinwand.height = sollH;
  }
  const mass = flaeche && flaeche.b > 0 && sollB > 0 ? leinwand.width / flaeche.b : 1;
  stift.setTransform(1, 0, 0, 1, 0, 0);
  stift.clearRect(0, 0, leinwand.width, leinwand.height);
  stift.setTransform(mass, 0, 0, mass, 0, 0);
  const b = leinwand.width / mass;
  const h = leinwand.height / mass;

  // Die Farben des DISPLAYS, nicht die des Themas: Das Bild steht auf `--display`, und das bleibt
  // hell wie dunkel dunkel. Mit den Themenfarben (`--schrift`) stünde im hellen Thema eine dunkle
  // Marke auf dunklem Grund.
  const farbe = getComputedStyle(leinwand);
  const gedaempft = farbe.getPropertyValue('--kurve-bezug').trim() || '#6d6a62';
  const farbeA = farbe.getPropertyValue('--kurve-a').trim() || '#d8d2c3';
  const farbeB = farbe.getPropertyValue('--kurve-b').trim() || '#6e6b63';
  const schrift = farbe.getPropertyValue('--kurve-marke').trim() || '#e6a23c';

  const rand = 9;
  const breite = b - 2 * rand;
  const hoehe = h - 2 * rand;
  /** @param {number} t 0…1 über die Faderreise */
  const zuX = (t) => rand + t * breite;
  /** @param {number} g 0…1 Verstärkung */
  const zuY = (g) => rand + (1 - g) * hoehe;

  // Die Totzonen als Fläche: Sie sind der Teil der Reise, auf dem sich
  // nichts tut, und genau das soll man sehen.
  const [links, rechts] = zustand.gewuenschteCutIn;
  stift.fillStyle = gedaempft;
  stift.globalAlpha = 0.16;
  if (links > 0) stift.fillRect(rand, rand, links * breite, hoehe);
  if (rechts > 0) {
    stift.fillRect(zuX(1 - rechts), rand, rechts * breite, hoehe);
  }
  stift.globalAlpha = 1;

  // Mittellinie und Nulllinie als Bezug. Ohne sie sagt die Kurve nicht, wo
  // die Mitte des Faders liegt.
  stift.strokeStyle = gedaempft;
  stift.globalAlpha = 0.45;
  stift.lineWidth = 1;
  stift.beginPath();
  stift.moveTo(zuX(0.5), rand);
  stift.lineTo(zuX(0.5), h - rand);
  stift.moveTo(rand, zuY(0));
  stift.lineTo(b - rand, zuY(0));
  stift.stroke();
  stift.globalAlpha = 1;

  const punkte = zustand.kurveBild;
  if (!Array.isArray(punkte) || punkte.length < 2) return;

  // A durchgezogen, B gestrichelt: Der Unterschied darf nicht nur in der
  // Farbe stecken.
  for (const [spalte, strich, stil] of [[0, [], farbeA], [1, [4, 3], farbeB]]) {
    stift.strokeStyle = stil;
    stift.lineWidth = 1.5;
    stift.setLineDash(strich);
    stift.beginPath();
    punkte.forEach((paar, i) => {
      const t = i / (punkte.length - 1);
      const g = Number(paar?.[spalte]);
      const y = zuY(Number.isFinite(g) ? Math.max(0, Math.min(1, g)) : 0);
      if (i === 0) stift.moveTo(zuX(t), y);
      else stift.lineTo(zuX(t), y);
    });
    stift.stroke();
  }
  stift.setLineDash([]);

  // Welche Linie welches Deck ist, steht als Buchstabe an der Seite, auf der es voll spielt —
  // mit Hamster also vertauscht. Ohne die zwei Buchstaben trüge die Farbe die Aussage allein.
  const aLinks = Number(punkte[0]?.[0]) >= Number(punkte[punkte.length - 1]?.[0]);
  stift.font = `600 11px ${farbe.fontFamily || 'sans-serif'}`;
  stift.textBaseline = 'top';
  for (const [buchstabe, stil, links] of [['A', farbeA, aLinks], ['B', farbeB, !aLinks]]) {
    stift.fillStyle = stil;
    stift.textAlign = links ? 'left' : 'right';
    stift.fillText(buchstabe, links ? rand + 5 : b - rand - 5, rand + 4);
  }

  // Wie viel von jedem Deck gerade durchkommt, steht als Punkt auf seiner Kurve. Gezeichnet wird nur bei einer Bewegung.
  const wo = ((zustand.gewuenschteXfade + 1) / 2) * (punkte.length - 1), unter = Math.floor(wo), bruch = wo - unter;
  const jetzt = [0, 1].map((s) => {
    const p = Number(punkte[unter]?.[s]) || 0, q = Number(punkte[Math.min(punkte.length - 1, unter + 1)]?.[s]) || 0;
    return Math.max(0, Math.min(1, p + (q - p) * bruch));
  });

  // Die Faderstellung als Marke. Sie steht nicht im Bild aus der Engine —
  // das Bild hängt nur an der Form, die Stellung ist `crossfader`.
  const t = (zustand.gewuenschteXfade + 1) / 2;
  stift.strokeStyle = schrift;
  stift.lineWidth = 1.5;
  stift.beginPath();
  stift.moveTo(zuX(t), rand - 3);
  stift.lineTo(zuX(t), h - rand + 3);
  stift.stroke();
  // Wo der Faderstrich die Kurven schneidet, steht je ein Punkt: So viel kommt von diesem Deck gerade an.
  stift.fillStyle = schrift;
  for (const nr of [0, 1]) { stift.beginPath(); stift.arc(zuX(t), zuY(jetzt[nr]), 2.5, 0, 2 * Math.PI); stift.fill(); }

  leinwand.setAttribute('aria-label', kurvenbildText());
}

/** Was im Kurvenbild steht — für alle, die es nicht sehen. */
function kurvenbildText() {
  const strecke = zustand.gewuenschterKurvenWert === null
    ? `Raste ${zustand.gewuenschteKurve}`
    : `Strecke ${Math.round(zustand.gewuenschterKurvenWert * 100)} %`;
  const [links, rechts] = zustand.gewuenschteCutIn;
  const tot = `Totzone A ${Math.round(links * 100)} %, B ${Math.round(rechts * 100)} %`;
  const ham = zustand.gewuenschterHamster ? 'Hamster an' : 'Hamster aus';
  return `Kurvenbild: ${strecke}, ${tot}, ${ham}, Fader ${xfadeText(zustand.gewuenschteXfade)}`;
}

// Ändert die Fuge über dem Crossfader ihre Grösse (Fenster, Kanalzahl, Splitter, eine Zone im Deck
// auf oder zu), wird das Bild neu gezeichnet — seine Bitmap hängt an der gezeichneten Grösse.
// Beobachtet wird die Hülle, nicht die Leinwand: Die Leinwand ändert ihre Bitmap selbst.
if (el['kurve-bild']?.parentElement && 'ResizeObserver' in window) {
  new ResizeObserver((eintraege) => {
    // Die Fläche der Hülle (ohne Rand) ist die der Leinwand: Sie füllt sie mit `inset: 0`. Gemerkt
    // wird sie hier, damit `zeichneKurvenbild` sie nicht bei jedem Aufruf aus dem Layout liest.
    const kasten = eintraege[eintraege.length - 1]?.contentRect;
    if (kasten) zustand.kurveFlaeche = { b: kasten.width, h: kasten.height };
    zeichneKurvenbild();
    richteKurventafel();
  }).observe(el['kurve-bild'].parentElement);
}

/**
 * Sagt der Tafel der Klappe „Kurve“, in welche Richtung sie aufgeht.
 *
 * Der Griff steht direkt über dem Kurvenbild, die Tafel geht an ihm nach oben auf — über Passung und
 * Kopfhörer, die man beim Einstellen der Kurve nicht braucht. Das gilt, solange im Fenster über dem
 * Griff Platz ist.
 *
 * @param {boolean} [wirdGeoeffnet] `true` beim Klick auf den geschlossenen Griff.
 */
let kurventafelHoehe = 304;
let kurventafelBild = 0;
function richteKurventafel(wirdGeoeffnet = false) {
  const klappe = document.querySelector('.mixer > .xfade-form-details');
  if (!(klappe instanceof HTMLDetailsElement) || (!klappe.open && !wirdGeoeffnet)) return;
  const griff = klappe.querySelector(':scope > summary');
  const tafel = klappe.querySelector(':scope > .klappe-tafel');
  if (!griff || !tafel) return;
  if (klappe.open) {
    const hoehe = tafel.getBoundingClientRect().height;
    if (hoehe > 0) kurventafelHoehe = hoehe;
  }
  const kasten = griff.getBoundingClientRect();
  // Die Kopfleiste klebt oben und liegt über dem Pult: Was unter ihr steht, sieht niemand.
  const leiste = document.querySelector('.topleiste')?.getBoundingClientRect();
  const frei = leiste && leiste.bottom > 0 ? leiste.bottom : 0;
  const platzOben = kasten.top - frei;
  const platzUnten = window.innerHeight - kasten.bottom;
  const bedarf = kurventafelHoehe + 8;
  // Nach unten nur, wenn oben nicht genug ist und unten mehr: Passt es nirgends, bleibt die Seite mit
  // mehr Platz, und die Tafel rollt in sich (`max-height`).
  const unten = platzOben < bedarf && platzUnten > platzOben;
  const soll = unten ? 'unten' : 'oben';
  if (klappe.dataset.tafel !== soll) klappe.dataset.tafel = soll;
}

{
  const klappe = document.querySelector('.mixer > .xfade-form-details');
  const nachBild = () => {
    if (kurventafelBild) return;
    kurventafelBild = requestAnimationFrame(() => {
      kurventafelBild = 0;
      richteKurventafel();
    });
  };
  // Der Klick läuft vor dem Umschalten der Klappe (auch Eingabe und Leertaste am Griff lösen ihn aus).
  klappe?.querySelector(':scope > summary')?.addEventListener('click', () => {
    if (!klappe.open) richteKurventafel(true);
  });
  klappe?.addEventListener('toggle', () => {
    richteKurventafel();
    if (klappe.open) {
      window.addEventListener('scroll', nachBild, { passive: true });
      window.addEventListener('resize', nachBild);
    } else {
      window.removeEventListener('scroll', nachBild);
      window.removeEventListener('resize', nachBild);
    }
  });
}

// Kopfhörer, Summe und Effekt sind Drehknöpfe derselben Bauart wie die Bänder im Kanalzug. Das Rad bekommen sie wie jeder
// Regler ausserhalb der Decks; gezeichnet werden sie im vollen Bild (`zeichneMischpult`) und im eigenen `input`.
const MITTE_KNOEPFE = ['cue-mix', 'cue-pegel', 'master-gain', 'fx-send', 'fx-laenge', 'fx-daempfung'];
for (const id of MITTE_KNOEPFE) ruesteDrehregler(el[id]);
const mitteKnoepfe = MITTE_KNOEPFE.map((id) => el[id]?.closest('.dreh')).filter(Boolean);

el['master-gain']?.addEventListener('input', () => {
  const db = Number(el['master-gain'].value);
  zustand.gewuenschtMasterDb = db;
  zustand.bedienung = true; // kein Vollbild je Zugschritt
  sende(setMasterGain(neueId(), db), null);
});

// ── Tempo-Kopplung
//
// Das Feld führt Zehntel-BPM als ganze Zahlen — geteilt wird erst hier,
// wie beim Trim und beim Sequenzer-Tempo.
el['tempo-kopplung']?.addEventListener('input', () => {
  sendeTempoKopplung(Number(el['tempo-kopplung'].value) / 10);
});

// Doppelklick ist der Weg zurück — wie am EQ, am Filter, am Pitch und am Trim.
// Hier führt er in beide Richtungen: aus, und aus dem Aus heraus wieder auf die
// Vorgabe.
el['tempo-kopplung']?.addEventListener('dblclick', () => kippeTempoKopplung());

/**
 * Schaltet die Tempo-Kopplung aus oder aus dem Aus heraus auf die Vorgabe — der Doppelklick am
 * Regler und der Kipper „Gesamttempo“ tun dasselbe. Ohne `an` wird umgeschaltet; ein `an`, das
 * schon gilt, sendet nichts.
 *
 * @param {boolean} [an]
 */
function kippeTempoKopplung(an) {
  const jetzt = zustand.tempoKopplungBpm > 0;
  if (an === jetzt) return;
  const bpm = jetzt ? 0 : Grenzen.TEMPO_BPM_VORGABE;
  if (!jetzt && el['tempo-kopplung']) {
    el['tempo-kopplung'].value = String(Math.round(bpm * 10));
  }
  sendeTempoKopplung(bpm);
  notiere(jetzt ? 'Tempo-Kopplung aus' : `Tempo-Kopplung ${zahl(bpm, 1)} BPM`);
}

// ── Gesamttempo an/aus sichtbar
//
// Der Regler selbst bleibt hinter dem Griff „Tempo“: Schutz vor dem Touchpad-Streifer.
el['tempo-kopplung-an'] = (() => {
  const tafel = el['tempo-kopplung']?.closest('.klappe-tafel');
  if (!tafel) return null;
  const schalter = document.createElement('label');
  schalter.className = 'schalter tempo-kopplung-kipper';
  const kipper = document.createElement('input');
  kipper.type = 'checkbox';
  kipper.id = 'tempo-kopplung-an';
  kipper.setAttribute('role', 'switch');
  kipper.checked = zustand.tempoKopplungBpm > 0;
  kipper.disabled = el['tempo-kopplung'].disabled;
  const wort = document.createElement('span');
  wort.textContent = 'Gesamttempo';
  schalter.append(kipper, wort);
  tafel.prepend(schalter);
  kipper.addEventListener('change', () => kippeTempoKopplung(kipper.checked));
  return kipper;
})();

// Marke setzen. Der Beleg kommt aus der Engine, nicht aus dem Klick:
// `sendeUndBestaetige` schreibt erst in den Verlauf, wenn `ok` zurueckkam.

// ── Mithören
//
// Beide Schalter schicken immer beide Werte: Die Engine kennt nur einen
// Befehl für den ganzen Zustand, und zwei Befehle wären zwei
// Gelegenheiten, ihn halb zu setzen.
//
// Gelesen wird der andere Schalter aus dem Bericht und nicht aus dem DOM — er
// zeigt, was die Engine führt.
for (const [id, welcher] of [
  ['mic-mithoeren-anlage', 'anlage'],
  ['mic-mithoeren-kopfhoerer', 'kopfhoerer'],
]) {
  el[id]?.addEventListener('change', () => {
    const anlage = welcher === 'anlage'
      ? el[id].checked
      : (zustand.mic?.mithoerenAnlage ?? false);
    const kopfhoerer = welcher === 'kopfhoerer'
      ? el[id].checked
      : (zustand.mic?.mithoerenKopfhoerer ?? false);
    const wohin = [anlage ? 'Anlage' : null, kopfhoerer ? 'Kopfhörer' : null]
      .filter(Boolean)
      .join(' und ');
    sendeUndBestaetige(
      setMicMonitor(neueId(), anlage, kopfhoerer),
      wohin ? `Mikrofon mithören: ${wohin}` : 'Mithören aus',
    );
  });
}

// Der Mithör-Pegel. `input` stellt sofort, `change` bestätigt — dasselbe
// Muster wie bei jedem anderen Regler.
el['mic-mithoeren-db']?.addEventListener('input', () => {
  const db = Number(el['mic-mithoeren-db'].value);
  if (el['mic-mithoeren-db-wert']) el['mic-mithoeren-db-wert'].textContent = dezibel(db);
  sende(setMicGain(neueId(), db), null);
});

el['rec-marke']?.addEventListener('click', () => {
  sendeUndBestaetige(recMark(neueId()), 'Marke gesetzt');
});

/**
 * Macht aus den Dateinamen einer Aufnahme einen Satz — für den Verlauf.
 *
 * Die Richtung ist Absicht: Aus einer Liste wird ein Satz, nie umgekehrt.
 *
 * @param {string[]} namen
 * @returns {string}
 */
function dateiSatz(namen) {
  return namen.join(' und ');
}

/** Diese Zeichen gehen unter Windows in keinem Dateinamen; aus „Silvester 20:00“ wird „Silvester 20-00“, statt dass gar nichts läuft. */
const DATEINAME_NIE = /[<>:"|?*\\/]/g;
/**
 * Der Name der nächsten Aufnahme: aus dem Feld, sonst ein Zeitstempel.
 *
 * Sekunden, nicht nur Minuten.
 */
const aufnahmeWunsch = () => el['rec-name']?.value.trim().replace(DATEINAME_NIE, '-') || `mix-${aufnahmeStempel(new Date())}`;

/**
 * Schickt den Start und nennt die Nummer des Befehls oder `null`.
 *
 * Ein Weg fuer alle Ausloeser (Klick, Auto-Start, die Taste am Hinweis). Wann er dran ist, weiss der Rekorder: Ist das Mikrofon
 * dafür zu, geht es erst auf.
 *
 * @param {string} quelle
 * @param {string} name
 * @param {boolean} automatisch
 * @returns {number|null}
 */
function schickeAufnahme(quelle, name, automatisch = false) {
  zustand.recPruefFehler = '';
  zustand.recPruefId = -1;
  // Welche Dateien am Ende entstehen, hängt an der Quelle: Bei „mikrofon" entsteht
  // nur `<name>-mikro.wav`, bei „beides" beide. Die Meldung nach `recStop` nennt
  // sonst eine Datei, die es nicht gibt.
  const dateien = {
    [Aufnahmequelle.MIKROFON]: [`${name}-mikro.wav`],
    [Aufnahmequelle.BEIDES]: [`${name}.wav`, `${name}-mikro.wav`],
  }[quelle] ?? [`${name}.wav`];
  zustand.recDateien = dateien;
  const zusatz = automatisch ? ' — automatisch gestartet' : '';
  const befehl = recStart(neueId(), name, quelle);
  return sendeUndBestaetige(befehl, `Aufnahme „${dateiSatz(dateien)}" läuft${zusatz}`) ? befehl.id : null;
}

/**
 * Woraus die Karte aufnimmt. Nur gemerkt, nicht gesendet: Die Quelle geht erst mit
 * `recStart` über die Leitung.
 */
function setzeAufnahmequelle(quelle) {
  if (zustand.recQuelle === quelle) return;
  zustand.recQuelle = quelle;
  notiere({
    [Aufnahmequelle.MIKROFON]: 'Aufnahmequelle: nur Mikrofon',
    [Aufnahmequelle.BEIDES]: 'Aufnahmequelle: beides — zwei Dateien',
  }[quelle] ?? 'Aufnahmequelle: Master');
}

/** Sagt, wenn nichts ankommt, und öffnet das Mikrofon für eine Aufnahme. */
const rekorder = ruesteRekorder({
  karte: document.getElementById('rec-still'), kopf: document.getElementById('kopf-still'),
  sende: (befehl) => sende(befehl, null), starte: schickeAufnahme, name: aufnahmeWunsch,
  quelle: { ist: () => zustand.recQuelle, setze: setzeAufnahmequelle }, automatik: aufnahmeAutomatik,
  // Beides beendet niemand mit einem Knopf, also kommt auch keine Quittung.
  unterbrochen: (pfade) => notiere(`Aufnahme unterbrochen, das Ausgabegerät wechselt — ${dateiSatz(pfade.map(nurName))}`, 'schlecht'),
  abgeschlossen: (pfade) => { zustand.recDateien = pfade.map(nurName); void sucheAufnahmeDateien(zustand.recDateien, false, ablegeGeneration, pfade); },
  zuSehen: () => sichtfeld() && pultIstZuSehen() && el['rec-quelle-master']?.checkVisibility() === true,
  geaendert: () => { zustand.schmutzig = true; },
});

for (const knopfId of ['rec-quelle-master', 'rec-quelle-mikrofon', 'rec-quelle-beides']) {
  const knopf = el[knopfId], feld = el[`${knopfId}-feld`];
  // Ist das Mikrofon zu, geht es mit diesem Klick auf, und die Wahl springt um, sobald feststeht, welches.
  knopf?.addEventListener('click', (e) => { if (rekorder.waehle(knopf.value, feld)) e.preventDefault(); });
  knopf?.addEventListener('change', () => { if (knopf.checked) setzeAufnahmequelle(knopf.value); });
  // Ein Rechtsklick wählt ein anderes, wie an Kokytos.
  if (knopfId !== 'rec-quelle-master') feld?.addEventListener('contextmenu', (e) => { e.preventDefault(); if (!knopf.disabled) rekorder.waehle(knopf.value, feld, true); });
}
// Gab es kein Mikrofon, sieht die Karte noch einmal nach, sobald jemand zur Quelle greift.
el['rec-quelle-master-feld']?.parentElement?.addEventListener('pointerenter', () => rekorder.siehNach());

/** So schnell drückt niemand zweimal mit Absicht (ms). */
const DOPPELKLICK_MS = 350;
let aufnahmeDruckUm = -Infinity;
/**
 * Startet oder beendet die Aufnahme — ein Klick, Name automatisch. Der Knopf der Karte nimmt die Quelle,
 * die dort gewählt ist.
 */
function aufnahmeUmschalten(quelle) {
  // Ein Doppelklick ist ein Druck.
  const jetzt = performance.now();
  if (jetzt - aufnahmeDruckUm < DOPPELKLICK_MS) return;
  aufnahmeDruckUm = jetzt;
  // Wechselt gerade das Ausgabegerät, heißt der Knopf „Aufnahme beenden“: Dann geht sie danach nicht weiter.
  if (rekorder.lassEs()) return;
  // Der vorige Druck ist noch unterwegs, vielleicht geht dafür gerade das Mikrofon auf oder die Datei zu.
  if (rekorder.beginnt() || rekorder.endet()) return;
  const laeuft = zustand.audio?.aufnahmeLaeuft ?? false;
  if (laeuft) {
    const was = zustand.recDateien.length
      ? `Aufnahme beendet — ${dateiSatz(zustand.recDateien)}`
      : 'Aufnahme beendet';
    // Verlorene Samples gehören in dieselbe Zeile.
    //
    // Eine Aufnahme mit hörbaren Lücken hinterliesse im Verlauf sonst dieselbe Zeile
    // wie eine saubere.
    const verworfen = zustand.audio?.aufnahmeVerworfen ?? 0;
    if (verworfen > 0) {
      // Eigene Zeile und als schlechte Nachricht: Wer das im Verlauf
      // wiederfindet, weiss, welche Datei er noch einmal aufnehmen muss.
      notiere(`${was} — ${verworfen} Samples verloren, die Datei hat Lücken`, 'schlecht');
    }
    rekorder.beendet();
    sendeUndBestaetige(recStop(neueId()), verworfen > 0 ? null : was);
    return;
  }
  rekorder.beginne(el['rec-knopf'], quelle);
}
el['rec-knopf']?.addEventListener('click', () => aufnahmeUmschalten());
/** Kopf und Studio nehmen auf, was man hört, gleich was in der Karte gewählt ist: Von dort aus sieht niemand die Quelle. */
const nimmHoerbaresAuf = () => aufnahmeUmschalten(Aufnahmequelle.MASTER);

// Der Kopfknopf: ein Symbol direkt vor der Lampe in der Kopfleiste. Er entsteht zur Laufzeit.
{
  const lampe = el['rec-lampe'];
  const kopf = lampe?.closest('header.topleiste');
  if (lampe && kopf && !document.getElementById('kopf-aufnahme')) {
    const knopf = document.createElement('button');
    knopf.type = 'button';
    knopf.id = 'kopf-aufnahme';
    knopf.className = 'kopf-aufnahme';
    knopf.append(symbol('aufnahme', 16));
    knopf.setAttribute('aria-pressed', 'false');
    knopf.setAttribute('aria-label', 'Aufnahme starten');
    knopf.title = 'Aufnahme starten';
    lampe.before(knopf);
    knopf.addEventListener('click', nimmHoerbaresAuf);
    el['kopf-aufnahme'] = knopf;
  }
}

// ── Ablegen nach dem Stopp
//
// Zwei Griffe für die eben beendete Aufnahme: auf eine Sequenzer-Stimme, oder in
// die Bibliothek.
//
// Die Dateien kommen aus `GET /aufnahmen`, nicht aus einer Rechnung.

/** Die Dateien der zuletzt beendeten Aufnahme: `{ name, pfad }`. */
let ablegeDateien = [];
let ablegeGeneration = 0;
aufnahmeSchnitt = aufnahmeSchnittSender({ schnitt: () => orte.imSchnitt(), melde: setzeAblegeStand });

/** Der Aufnahmeordner, wie die Engine ihn nennt — Ziel für `libScan`. */
let ablegeOrdner = '';

/** Lief die Aufnahme im letzten Bild? Nur für die Flanke. */
let recLiefVorher = false;

/** @param {string} text */
function setzeAblegeStand(text) {
  if (el['rec-ablegen-stand']) el['rec-ablegen-stand'].textContent = text;
}

/** Nimmt den Block weg — es gibt gerade nichts abzulegen. */
function verbergeAblegen() {
  ablegeGeneration++;
  aufnahmeSchnitt.abbrechen();
  ablegeDateien = [];
  ablegeOrdner = '';
  setzeAblegeStand('');
  if (el['rec-ablegen']) el['rec-ablegen'].hidden = true;
}

/** Der Dateiname ohne Ordner. @param {string} pfad */
function nurName(pfad) {
  return pfad.replace(/^.*[\\/]/, '');
}

/**
 * Sucht die Dateien der eben beendeten Aufnahme im Aufnahmeordner.
 *
 * Gesucht wird nach `<stamm>.wav` und `<stamm>-mikro.wav` — die zwei Namen, die
 * der Modus „beides" erzeugt. Gefunden werden beide oder einer; angeboten
 * wird, was wirklich in der Liste steht.
 *
 * @param {string[]} namen Die Dateinamen dieser Aufnahme, mit Endung.
 * @param {boolean} zweiterVersuch
 */
async function sucheAufnahmeDateien(namen, zweiterVersuch = false, generation = ablegeGeneration, bestaetigtePfade = null) {
  const gesucht = namen.map((n) => n.toLowerCase());
  try {
    const antwort = await fetch(`/aufnahmen?token=${encodeURIComponent(token())}`);
    if (!antwort.ok) throw new Error(`HTTP ${antwort.status}`);
    const daten = await antwort.json();
    if (generation !== ablegeGeneration || zustand.audio?.aufnahmeLaeuft) return;
    ablegeOrdner = String(daten?.ordner ?? '');
    const liste = Array.isArray(daten?.aufnahmen) ? daten.aufnahmen : [];
    ablegeDateien = liste
      .filter((e) => bestaetigtePfade ? bestaetigtePfade.includes(String(e?.pfad??''))
        : gesucht.includes(nurName(String(e?.pfad ?? '')).toLowerCase()))
      .map((e) => ({ ...e, name: nurName(String(e.pfad)), pfad: String(e.pfad) }))
      // Der Master zuerst, das Mikrofon danach — die Liste kommt nach
      // Schreibzeit sortiert, und die ist zwischen zwei Dateien derselben
      // Aufnahme Zufall.
      .sort((a, b) => a.name.length - b.name.length || a.name.localeCompare(b.name));
    if (ablegeDateien.length === 0) {
      if (!zweiterVersuch) {
        setTimeout(() => { void sucheAufnahmeDateien(namen, true, generation, bestaetigtePfade); }, 500);
        return;
      }
      // Gesagt, nicht verschwiegen.
      if (el['rec-ablegen']) el['rec-ablegen'].hidden = false;
      setzeAblegeStand(`${dateiSatz(namen)} steht nicht im Aufnahmeordner${ablegeOrdner ? ` — ${ablegeOrdner}` : ''}`);
      zeichneAblegeDateien();
      return;
    }
    if (el['rec-ablegen']) el['rec-ablegen'].hidden = false;
    zeichneAblegeDateien();
    setzeAblegeStand(ablegeOrdner ? `Liegt in ${ablegeOrdner}` : '');
  } catch (fehler) {
    // Der Statuscode geht ins Laufprotokoll, der Satz auf den Schirm —
    // dieselbe Aufteilung wie in der Aufnahmen-Säule des Schnitts.
    if (generation !== ablegeGeneration || zustand.audio?.aufnahmeLaeuft) return;
    console.warn('Aufnahmeliste nicht abrufbar:', fehler.message);
    ablegeDateien = [];
    if (el['rec-ablegen']) el['rec-ablegen'].hidden = false;
    zeichneAblegeDateien();
    setzeAblegeStand('Aufnahmeordner nicht abrufbar');
  }
}

/** Schreibt Dateiwahl und Beschriftung aus [`ablegeDateien`]. */
function zeichneAblegeDateien() {
  const wahl = /** @type {HTMLSelectElement|null} */ (el['rec-ablegen-datei']);
  if (wahl) {
    wahl.replaceChildren(
      ...ablegeDateien.map((d) => {
        const o = document.createElement('option');
        o.value = d.pfad;
        o.textContent = d.name + (Number.isFinite(d.dauerS) ? ' · '+zeit(d.dauerS) : '');
        return o;
      }),
    );
    if (ablegeDateien.length > 0) wahl.value = ablegeDateien[0].pfad;
  }
  // Die Dateiwahl erscheint erst, wenn es etwas zu wählen gibt. Eine Liste
  // mit einem Eintrag ist keine Wahl, sondern Beiwerk.
  if (el['rec-ablegen-dateizeile']) {
    el['rec-ablegen-dateizeile'].hidden = ablegeDateien.length < 2;
  }
  if (el['rec-ablegen-was']) {
    // Die Quelle steht dabei: Der Name sagt sie — `-mikro.wav` und
    // `-rechner.wav` schreiben nur ihre Wege, alles andere ist die Summe.
    const quelle = (d) => (/-mikro\.wav$/i.test(d.name) ? 'Mikrofon' : /-rechner\.wav$/i.test(d.name) ? 'Rechner' : 'Master');
    el['rec-ablegen-was'].textContent = ablegeDateien.length === 0
      ? ''
      : (ablegeDateien.length === 1
        ? ablegeDateien[0].name + (Number.isFinite(ablegeDateien[0].dauerS) ? ' · '+zeit(ablegeDateien[0].dauerS) : '')
          + ' · Quelle: ' + quelle(ablegeDateien[0])
        : `${ablegeDateien.length} Dateien: ${ablegeDateien.map((d) => `${d.name} (${quelle(d)})`).join(' · ')}`);
  }
}

/** Welche fertige Datei die Ablegeknöpfe meinen. */
function gewaehlteAufnahme() {
  const wahl = /** @type {HTMLSelectElement|null} */ (el['rec-ablegen-datei']);
  const pfad = wahl?.value || ablegeDateien[0]?.pfad || '';
  return ablegeDateien.find((d) => d.pfad === pfad) ?? null;
}

/**
 * Füllt die Stimmenwahl — nur die Stimmen, die auch mitlaufen. Eine Stimme, die es
 * nicht gibt, nähme den Clip zwar an, klänge aber nicht.
 *
 * Warum hier ein Auswahlfeld und nicht der Sample-Griff je Zeile: Der Griff
 * sitzt IN der Sequenzer-Zeile und weiss darum schon, welche Stimme gemeint ist.
 */
function fuelleAblegeStimmen() {
  const wahl = /** @type {HTMLSelectElement|null} */ (el['rec-ablegen-stimme']);
  if (!wahl) return;
  const n = Math.max(1, Math.min(SEQ_MAX_STIMMEN, zustand.seqStimmen | 0));
  if (wahl.options.length === n) return;
  const vorher = wahl.value;
  wahl.replaceChildren(
    ...SEQ_STIMMEN.slice(0, n).map((s) => {
      const o = document.createElement('option');
      o.value = s.wert;
      o.textContent = s.name;
      return o;
    }),
  );
  if (vorher && SEQ_STIMMEN.slice(0, n).some((v) => v.wert === vorher)) wahl.value = vorher;
}

el['rec-ablegen-legen']?.addEventListener('click', () => {
  const datei = gewaehlteAufnahme();
  const wahl = /** @type {HTMLSelectElement|null} */ (el['rec-ablegen-stimme']);
  const stimme = wahl?.value;
  if (!datei || !stimme) return;
  // Der NAME der Stimme, nicht ihr Wert: Der ist „4", und „liegt auf 4"
  // wäre eine Zahl, die auf dem Schirm nirgends steht.
  const stimmname = wahl?.selectedOptions?.[0]?.textContent
    ?? SEQ_STIMMEN.find((s) => s.wert === stimme)?.name ?? stimme;
  // Dekodieren dauert — die Bestätigung kommt aus der Engine, nicht aus
  // dem Klick (`sendeUndBestaetige`).
  sampleAuflegen.lege(stimme, datei.pfad, `„${datei.name}" liegt auf ${stimmname}`);
  setzeAblegeStand(`${datei.name} → ${stimmname} …`);
});

el['rec-ablegen-schnitt']?.addEventListener('click', () => {
  if (zustand.audio?.aufnahmeLaeuft) return;
  aufnahmeSchnitt.oeffnen(gewaehlteAufnahme());
});

el['rec-ablegen-bib']?.addEventListener('click', () => {
  // Der Ordner aus der Antwort der Engine; nur wenn der fehlt, aus dem
  // Pfad der Datei. Sie weiss, wohin sie geschrieben hat — diese Seite
  // rät es sonst.
  const ordner = ablegeOrdner || (gewaehlteAufnahme()?.pfad ?? '').replace(/[\\/][^\\/]+$/, '');
  if (!ordner) return;
  // `sende` und nicht `sendeUndBestaetige`: `libScan` antwortet mit der
  // Bibliothek, nicht mit `ok` — eine Bestätigung, auf die gewartet wird,
  // käme nie. Genau wie der Knopf „Ordner einlesen" darüber.
  sende(libScan(neueId(), ordner), `Aufnahmeordner wird eingelesen — ${ordner}`);
  setzeAblegeStand(`Ordner wird eingelesen — ${ordner}`);
});

el['peaks-zuruecksetzen']?.addEventListener('click', () => {
  sende(resetPeaks(neueId()), 'Spitzen quittiert');
});

// ── Testton ──────────────────────────────────────────────────────────

el.ton?.addEventListener('click', () => {
  const an = !(zustand.audio?.tonAn ?? false);
  sende(testTon(neueId(), an), an ? 'Testton ein' : 'Testton aus');
});

el.freq?.addEventListener('input', () => {
  const hz = schieberZuHz(Number(el.freq.value));
  zustand.gewuenschtHz = hz;
  zustand.bedienung = true; // kein Vollbild je Zugschritt
  sende(setFreq(neueId(), hz), null);
});

el.gain?.addEventListener('input', () => {
  const db = Number(el.gain.value);
  zustand.gewuenschtDb = db;
  zustand.bedienung = true; // kein Vollbild je Zugschritt
  sende(setGain(neueId(), db), null);
});

el.ping?.addEventListener('click', () => {
  const id = neueId();
  if (sende(ping(id), `ping #${id} gesendet`)) offen.set(id, performance.now());
});

// Startposition des Frequenzschiebers aus dem Wunschwert ableiten.
if (el.freq) el.freq.value = String(hzZuSchieber(zustand.gewuenschtHz));

// ── Das Mausrad auf allen stehenden Schiebern ────────────────────────
//
// Crossfader, Summe, Effekt-Anteil, die Sequenzer-Regler, der Testton: alles, was
// fest in `index.html` steht. Die Schieber IN einer Deckkachel bleiben aussen vor
// — die rüstet `Deckbedienung` selbst, weil ihre Kachel erst aus der Vorlage
// entsteht.
for (const schieber of document.querySelectorAll(
  'input[type="range"].schieber:not([data-rolle="position"])',
)) {
  if (!schieber.closest('.deck')) ruesteRad(/** @type {HTMLInputElement} */ (schieber));
}

// ── Doppelklick = Vorgabe, an jedem Regler ───────────────────────────
//
// Die Vorgabe steht als `data-vorgabe` am Feld, und zwar
// dieselbe Zahl, die auch in `value` steht: der Auslieferungszustand, an einer
// Stelle.
//
// Ein Zuhörer am Dokument statt einer an jedem Feld.
document.addEventListener('dblclick', (ereignis) => {
  const ziel = ereignis.target;
  if (!(ziel instanceof HTMLInputElement)) return;
  if (ziel.type !== 'range' || ziel.disabled) return;
  const vorgabe = ziel.dataset.vorgabe;
  if (vorgabe === undefined) return;
  if (ziel.value === vorgabe) return;
  ziel.value = vorgabe;
  ziel.dispatchEvent(new Event('input', { bubbles: true }));
});

// ── Zeichnen ─────────────────────────────────────────────────────────

/**
 * Ist das Dokument dieses Fensters zu sehen?
 *
 * Zwei Fenster, zwei Antworten: Ein Panel im eigenen Fenster lädt dieselbe
 * Oberfläche noch einmal und hat sein eigenes `document`. Ein verborgenes Dokument
 * bekommt von Chrome ohnehin keine Bilder mehr; wird es wieder hervorgeholt, setzt
 * `visibilitychange` unten das volle Bild.
 *
 * @returns {boolean}
 */
function sichtfeld() {
  return document.visibilityState !== 'hidden';
}

// Was das Bild verschiebt, ohne dass ein Wert sich ändert.
//
// `pruefeFlaeche` prüft den Ausschnitt mit; darum machen drei Ereignisse ein Deck
// sichtbar oder unsichtbar, ohne dass ein Statusbericht oder eine Bedienung
// dazwischenkommt: Scrollen, Grössenwechsel und das Hervorholen eines verborgenen
// Fensters.
const bildVerschoben = () => { zustand.schmutzig = true; };
window.addEventListener('scroll', bildVerschoben, { passive: true, capture: true });
window.addEventListener('resize', bildVerschoben, { passive: true });
document.addEventListener('visibilitychange', bildVerschoben);

/**
 * @param {boolean} [voll] Alles schreiben? `false` ist das schlanke Bild zwischen
 *   zwei Berichten: Nahansicht und Vergleichsspur der Decks (Canvas), der Halter
 *   des Master-Messfelds und der Sequenzerkopf — sonst kein DOM.
 */
function zeichne(voll = true) {
  // Ganz zuerst lesen, vor dem ersten Schreibvorgang dieses Bildes. Weiter unten erzwänge dieselbe Schleife eine
  // neue Layoutrunde: Die Eigenzeit von `getBoundingClientRect` stiege auf mehr als das Doppelte.
  const unterStudio = studioOffen();
  if (voll) {
    const sichtbar = sichtfeld() && !unterStudio;
    for (const b of bedienungen.values()) b.pruefeFlaeche(sichtbar);
  }

  const verbunden = zustand.verbindung === Zustand.VERBUNDEN;
  const audio = zustand.audio;
  const bedienbar = verbunden && audio !== null;

  // Die Vergleichstafel zeichnet sich selbst - und tut nichts, solange ihre
  // Flaeche kein Rechteck hat (zugeklappte Tafel). Sie steht hier oben und
  // nicht unten, damit ein Fehler in ihr denselben Weg nimmt wie jeder
  // andere Zeichenfehler: ins `catch` der Schleife, nicht in den Abbruch.
  vergleich?.zeichne();
  arrangement?.zeichne();

  // ── Die Decks
  //
  // Die Flächen sind ganz oben gelesen worden, vor dem ersten Schreiben — und
  // „Fläche" heisst „Fläche im Bild". Bei sechzehn Decks auf 2560 × 1440 sind
  // das acht statt sechzehn.
  for (const bedienung of bedienungen.values()) {
    // Das gemeinsame Quellenprofil betrifft sichtbare Nachbarn auch dann, wenn dieses
    // Deck selbst außerhalb des Ausschnitts liegt.
    if (voll) bedienung.zeichneQuellenprofil();
    // Ein Deck ohne Fläche bekommt nichts geschrieben — aber es merkt sich,
    // dass es etwas verpasst hat, und holt es beim Wiederauftauchen im
    // vollen Bild nach. Sonst stünden dort die Werte von vorhin.
    if (!bedienung.hatFlaeche) {
      bedienung.uebersprungen = true;
      continue;
    }
    const nachholen = bedienung.uebersprungen;
    // Im schlanken Bild zeichnet nur, wo sich etwas bewegt.
    if (!voll && !nachholen && !bedienung.inBewegung()) continue;
    bedienung.uebersprungen = false;
    bedienung.zeichne(bedienbar, voll || nachholen);
  }

  // Die Beatphase zwischen A und B läuft in jedem Bild mit, in dem sich eines der beiden bewegt.
  if (!unterStudio) {
    const paar = [bedienungen.get(Deck.A), bedienungen.get(Deck.B)];
    if (voll || paar.some((d) => d?.inBewegung())) {
      beatphase.zeichne(paar.map((d) => (d?.ausschnitt ? { welle: d.ausschnitt, s: d.positionHoerbar(), rate: Math.max(0.01, 1 + d.pitchProzent / 100) } : null)));
    }
  }

  // ── Der Halter des Master-Messfelds ──
  //
  // Er fällt in jedem Bild (`zeichneMessfeld` in `master.js`) und steht darum vor der Rückkehr des schlanken
  // Bildes, nicht beim Mixer. Die Karte liest nur `audio` und ihren eigenen Stand, nichts aus dem Mixer-Teil dieses
  // Bildes.
  if (!unterStudio) masterkette.zeichne(bedienbar, audio);

  // ── Das schlanke Bild endet hier
  //
  // Zwischen zwei Berichten schreibt das Pult kein DOM: Was darunter steht, spiegelt
  // Bericht und Bedienung, und beide setzen `zustand.schmutzig`. Läuft etwas, kommt
  // spätestens alle 250 ms ein volles Bild (`pult-bildart.js`): Ohne Berichte zählt
  // der Hinweis darauf weiter.
  if (!voll) {
    zeichneSequenzerKopf();
    return;
  }

  setzDaten(el.verbindung, 'zustand', zustand.verbindung);
  // Ein Stand ohne Leitung ist ein Standbild. Das muss dranstehen, sonst
  // liest man ihn als das, was gerade klingt.
  setzDaten(document.body, 'veraltet', String(zustand.veraltet));
  zeigeWennNoetig(el['veraltet-hinweis'], !!zustand.veraltet);
  if (el['veraltet-grund']) {
    const grund = zustand.veraltet && zustand.trennGrund ? `Grund: ${zustand.trennGrund}.` : '';
    setzText(el['veraltet-grund'], grund);
    zeigeWennNoetig(el['veraltet-grund'], !!grund);
  }
  if (el['verbindung-text']) {
    const text = { verbinde: 'verbinde …', verbunden: 'verbunden', getrennt: 'getrennt' }[
      zustand.verbindung
    ];
    setzText(el['verbindung-text'], zustand.hinweis ? `${text} — ${zustand.hinweis}` : text);
  }

  // Eine stumme Engine rechnet alles und gibt nichts aus. Ohne dieses Zeichen neben
  // dem Statuspunkt sucht man den Fehler im Gerät.
  zeigeWennNoetig(el['stumm-marke'], !!zustand.stumm);

  // Welcher Stand das ist, steht auf der Technik-Tafel (Karte „Steuerung“). Eine
  // aeltere Engine kann unbemerkt weiterlaufen, waehrend die Oberflaeche von heute
  // danebenliegt.
  if (el['stand-marke']) {
    const zeile = el['stand-marke'].parentElement;
    if (zeile.hidden !== !zustand.laufzeitStand) zeile.hidden = !zustand.laufzeitStand;
    if (zustand.laufzeitStand) setzText(el['stand-marke'], zustand.laufzeitStand);
    // Die ganze Kennung des Pakets unter dem Zeiger.
    const kennung = paketKennung(zustand.laufzeit);
    setzAttr(el['stand-marke'], 'title', kennung ? `Paket ${kennung}` : '');
  }
  // Ob die geladenen Dateien zum Paket passen. Die Zeile bleibt weg, bis der erste
  // Abgleich gerechnet ist — und ohne Paket ganz.
  if (el['stand-dateien']) {
    const abgleichJetzt = zustand.laufzeit?.runtimeManifest ? zustand.uiAbgleich : null;
    const text = dateienKurz(abgleichJetzt);
    const zeile = el['stand-dateien'].parentElement;
    if (zeile.hidden !== !text) zeile.hidden = !text;
    if (text) setzText(el['stand-dateien'], text);
    const schlecht = abgleichAlarm(abgleichJetzt);
    if (el['stand-dateien'].classList.contains('schlecht') !== schlecht) {
      el['stand-dateien'].classList.toggle('schlecht', schlecht);
    }
    // Welche es sind, sagt der Tooltip; alles Weitere die Klappe darunter.
    setzAttr(el['stand-dateien'], 'title', dateienTitel(abgleichJetzt));
  }

  if (el.warnung) {
    // Ein toter Audio-Thread schlägt jede andere Warnung: Ohne Ton ist alles
    // übrige gleichgültig.
    const ohneTon = tonWarnung(zustand.herzStill, zustand.audio?.neuaufbau), text = ohneTon ?? zustand.warnung;
    zeigeWennNoetig(el.warnung, !!text);
    setzText(el.warnung, text);
    setzDaten(el.warnung, 'schwer', String(ohneTon !== null));
  }

  // ── Unter dem offenen Studio schreibt das Pult nichts
  //
  // Seine Karten liegen verdeckt. Last, Latenz, Laufzeit und Pegel wechselten dort sonst mit jedem Bericht ihren Text,
  // und jeder Wechsel ist eine Layoutrunde der ganzen Seite.
  const pultZuSehen = pultIstZuSehen();
  const recLaeuft = audio?.aufnahmeLaeuft ?? false;
  zeichneAufnahmeknoepfe(bedienbar, audio, recLaeuft);
  if (pultZuSehen) {
    zeichneMischpult(bedienbar);
    zeichneAufnahmekarte(bedienbar, audio, recLaeuft);
  }
  // Welche Decks spielen, steht am Wurzelelement: Die Deckplaketten der Bibliothek und der
  // Seitenleiste zeigen daran ihren Punkt. `setzDaten` schreibt nur bei Änderung.
  setzDaten(document.documentElement, 'spielt',
    aktiveDecks.filter((k) => zustand.decks.get(k)?.laeuft === true).join(' '));
  zeichneGeraetelampe(audio);
  legeAufnahmeAb(bedienbar, audio, recLaeuft, pultZuSehen);

  zeichneSequenzer(bedienbar, true);
  zeichneAngleich(verbunden);
  if (pultZuSehen) {
    zeichneEffekt(bedienbar);
    // Gerätewahl und Bibliothek hängen nur an der Verbindung, nicht an der
    // Audio-Ausgabe: Wer kein Gerät hat, muss gerade dann eines wählen
    // können — und einen Ordner einzulesen braucht keinen Ton.
    zeichneGeraetewahl(verbunden);
    zeichneCuewahl(verbunden);
    zeichneBoothwahl(verbunden);
    zeichneMikrowahl(verbunden);
    zeichneBibliothek(verbunden);
    zeichnePassung();
    zeichnePasstZu(verbunden);
    zeichneZiel();
    zeichneAusgabe(bedienbar, audio);
  }
  meldeTreiberfehler(audio);
  if (pultZuSehen) zeichneTechnik(verbunden, audio);

  // Die Einstellungsseite liest ihren Zustand bei jedem Bild neu — und tut
  // nichts, solange sie zu ist. Ihre Bedienelemente stehen nie für sich: Sie
  // zeigen, was Kopfleiste, Panels und Engine melden.
  einstellungsSeite?.zeichne();
}

/** Mixer, Kopfhörer und Booth im vollen Bild. */
function zeichneMischpult(bedienbar) {
  // ── Mixer ──
  for (const steuer of [el.xfade, el.kurve, el['xfade-mitte'], el['master-gain'],
    el['tempo-kopplung'], el['peaks-zuruecksetzen'],
    el['kurve-wert'], el['cut-links'], el['cut-rechts'], el.hamster]) {
    setzAus(steuer, !bedienbar);
  }
  // Die Kurvenknöpfe folgen `#kurve`, auch nach einem Bericht der Engine.
  zeigeKurvenwahl();
  const xfadeAblesung = xfadeText(zustand.gewuenschteXfade);
  setzText(el['xfade-wert'], xfadeAblesung);
  sprichWert(el.xfade, xfadeAblesung);
  // Die Ablesungen der Form.
  if (el['kurve-wert-text']) {
    const strecke = zustand.gewuenschterKurvenWert === null
      ? 'Raste'
      : `${Math.round(zustand.gewuenschterKurvenWert * 100)} %`;
    setzText(el['kurve-wert-text'], strecke);
    sprichWert(el['kurve-wert'], strecke);
  }
  for (const [id, seite] of [['cut-links', 0], ['cut-rechts', 1]]) {
    const feld = el[`${id}-wert`];
    if (!feld) continue;
    const ablesung = `${Math.round(zustand.gewuenschteCutIn[seite] * 100)} %`;
    setzText(feld, ablesung);
    sprichWert(el[id], ablesung);
  }
  if (el.hamster) {
    setzAttr(el.hamster, 'aria-pressed', String(zustand.gewuenschterHamster));
  }
  if (el['master-gain-wert']) {
    const masterAblesung = dezibel(zustand.gewuenschtMasterDb);
    setzText(el['master-gain-wert'], masterAblesung);
    sprichWert(el['master-gain'], masterAblesung);
  }
  // Die Tempo-Kopplung. „aus" ist ein Wort und keine Zahl: Eine 0,0 BPM stünde da
  // wie ein Messwert, den es nicht gibt.
  if (el['tempo-kopplung-wert']) {
    const bpm = zustand.tempoKopplungBpm;
    const tempoAblesung = bpm > 0 ? `${zahl(bpm, 1)} BPM` : 'aus';
    setzText(el['tempo-kopplung-wert'], tempoAblesung);
    // Der Zustand am Griff „Tempo“: Läuft die Kopplung, steht die Zahl in der Farbe
    // für „läuft“; das Attribut wählt sie (`pult-gliederung.css`).
    const tempoAus = String(!(bpm > 0));
    if (el['tempo-kopplung-wert'].dataset.aus !== tempoAus) el['tempo-kopplung-wert'].dataset.aus = tempoAus;
    sprichWert(el['tempo-kopplung'], tempoAblesung);
  }
  // Der Kipper „Gesamttempo“ folgt dem Zustand, auch einem fremden Schreiber.
  if (el['tempo-kopplung-an']) {
    const an = zustand.tempoKopplungBpm > 0;
    if (el['tempo-kopplung-an'].checked !== an) el['tempo-kopplung-an'].checked = an;
    setzAus(el['tempo-kopplung-an'], !bedienbar);
  }
  zeichneMastersaeule();
  zeichneDrehregler(mitteKnoepfe);

  // ── Kopfhörer
  //
  // Die zwei Regler sind nur bedienbar, wenn es einen Weg gibt. Sonst
  // stellte man etwas ein, das nirgends ankommt.
  const cueDa = zustand.cueWeg !== 'aus';
  for (const steuer of [el['cue-mix'], el['cue-pegel']]) {
    setzAus(steuer, !bedienbar || !cueDa);
  }
  if (el['cue-mix-wert']) {
    const p = Math.round(zustand.cueMix * 100);
    // Die beiden Enden bekommen Worte statt einer Zahl: „0 %" liesse offen,
    // wovon null Prozent.
    const ablesung = p === 0 ? 'nur Cue' : p === 100 ? 'nur Master' : `${p} % Master`;
    setzText(el['cue-mix-wert'], ablesung);
    sprichWert(el['cue-mix'], ablesung);
  }
  if (el['cue-pegel-wert']) {
    const ablesung = dezibel(zustand.cuePegelDb);
    setzText(el['cue-pegel-wert'], ablesung);
    sprichWert(el['cue-pegel'], ablesung);
  }

  // ── Booth
  //
  // Derselbe Griff wie beim Kopfhörer: Ohne Weg ist der Regler gesperrt,
  // sonst stellte man etwas ein, das nirgends ankommt. Und das Wort
  // darunter sagt, warum — ein gesperrter Regler ohne Grund ist ein
  // Defekt, von dem man nicht weiss, dass er keiner ist.
  const boothDa = zustand.boothWeg !== 'aus';
  setzAus(el['booth-pegel'], !bedienbar || !boothDa);
  if (el['booth-pegel-wert']) {
    const ablesung = dezibel(zustand.boothPegelDb);
    setzText(el['booth-pegel-wert'], ablesung);
    sprichWert(el['booth-pegel'], ablesung);
  }
  if (el['booth-weg-kurz']) {
    // Kurz in der Zeile, lang im `title` — dieselbe Aufteilung wie in den Kacheln des
    // Technik-Panels, und aus demselben Grund: Ein langes Wort läuft in einer 291 px
    // breiten Karte über.
    const worte = { aus: 'aus', kanal56: '5/6', zweiterStream: 'Stream' };
    const lang = {
      aus: 'Kein Booth-Weg — in den Einstellungen unter Audio ein Gerät wählen',
      kanal56: 'Kanal 5 und 6 desselben Streams — eine Uhr, keine Zusatzlatenz',
      zweiterStream: 'Ein eigener Stream auf einem eigenen Gerät — zwei Uhren, daher die Zähler',
    };
    setzText(el['booth-weg-kurz'], worte[zustand.boothWeg] ?? 'aus');
    const erklaerung = lang[zustand.boothWeg] ?? lang.aus;
    setzAttr(el['booth-weg-kurz'], 'title', zustand.boothAktiv && boothDa
      ? `${erklaerung} (${zustand.boothAktiv})`
      : erklaerung);
    el['booth-weg-kurz'].classList.toggle('aus', !boothDa);
  }
  if (el['cue-spitze']) {
    // Dieselbe Umrechnung wie bei jeder anderen Anzeige: linear rein, Dezibel raus.
    const s = zustand.cue?.pegel?.spitze ?? 0;
    setzText(el['cue-spitze'], s > 0 ? dezibel(20 * Math.log10(s)) : '−∞ dB');
  }
  if (el['cue-hinweis']) {
    // Nur, solange es keinen Cue-Weg gibt. Der Name steht weiterhin auf der
    // Einstellungsseite (Audio), wo das Gerät gewählt wird.
    zeigeWennNoetig(el['cue-hinweis'], !cueDa);
    setzText(el['cue-grund'], zustand.cueFehler);
    zeigeWennNoetig(el['cue-grund'], !!zustand.cueFehler);
    setzAttr(el['cue-hinweis'], 'aria-label', zustand.cueFehler || 'Kein Kopfhörer-Gerät gewählt');
  }

}

/**
 * Alle Aufnahmeknöpfe tragen dasselbe: Zustand, Wort und Sperre, nur bei Änderung. Der im Studio zeigt die laufende Zeit
 * selbst, darum läuft das auch, wenn das Pult verdeckt ist.
 */
function zeichneAufnahmeknoepfe(bedienbar, audio, recLaeuft) {
  const an = recLaeuft || rekorder.wartet(), wort = an ? 'Aufnahme beenden' : 'Aufnahme starten';
  // Solange das Mikrofon aufgeht, läuft noch nichts: Wer dann schon singt, fehlt am Anfang.
  if (el['rec-knopf']) setzText(el['rec-knopf'], rekorder.holt() ? 'Gleich …' : wort);
  const studio = el['studio-aufnahme'] ??= document.getElementById('studio-aufnahme');
  // Ein Mitschnitt trägt, anders als „Ausgeben“, den Hörpegel und „Satt“. An einem Kanal und bei einem Deck gilt dessen Fader.
  const gehoert = zustand.seqZiel || zustand.seqEditorDeck ? '' : `: ${hoertext(zustand.seqGainDb, zustand.seqSatt)}`;
  for (const knopf of [el['rec-knopf'], el['kopf-aufnahme'], studio]) {
    if (!knopf) continue;
    const name = knopf === studio && !an ? `Aufnehmen, was du hörst${gehoert}` : wort;
    setzAus(knopf, !bedienbar);
    setzAttr(knopf, 'aria-pressed', String(an));
    setzAttr(knopf, 'aria-label', name);
    setzAttr(knopf, 'title', name);
  }
  if (!studio) return;
  const feld = el['studio-aufnahme-zeit'] ??= document.getElementById('studio-aufnahme-zeit');
  if (feld) setzText(feld, recLaeuft ? zeit((audio?.aufnahmeFrames ?? 0) / Math.max(1, audio?.abtastrate ?? 1)) : '');
}

/** Die Aufnahmekarte und die Aufnahmezeichen der Kopfleiste im vollen Bild. */
function zeichneAufnahmekarte(bedienbar, audio, recLaeuft) {
  zeichneAufnahmequelle(bedienbar, recLaeuft);
  setzAus(el['rec-name'], !bedienbar || recLaeuft);
  // Die Marke erscheint mit der Aufnahme. Ausserhalb hat sie nichts zu
  // markieren; ein sichtbarer Knopf, der dann `badRequest` bekaeme, waere
  // ein Versprechen, das er nicht halten kann.
  zeigeWennNoetig(el['rec-marke'], !!recLaeuft);
  if (el['rec-lampe']) {
    zeigeWennNoetig(el['rec-lampe'], !!recLaeuft);
    if (recLaeuft && el['rec-lampe-text']) {
      const s = (audio?.aufnahmeFrames ?? 0) / Math.max(1, audio?.abtastrate ?? 1);
      setzText(el['rec-lampe-text'], `Aufnahme ${zeit(s)}`);
    }
  }

  if (el['rec-status']) {
    const verworfen = audio?.aufnahmeVerworfen ?? 0;
    if (!recLaeuft) {
      setzText(el['rec-status'], '');
      setzDaten(el['rec-status'], 'warnung', 'false');
    } else {
      const sekunden = (audio?.aufnahmeFrames ?? 0) / Math.max(1, audio?.abtastrate ?? 1);
      const dateien = audio?.aufnahmeDateien ?? 1;
      const teil = dateien > 1 ? `, ${dateien} Dateien` : '';
      // Woraus gerade aufgenommen wird — aus dem Bericht, nicht aus dem eigenen Klick.
      // Nur so stimmt die Zeile auch nach einem Neuladen und in einem zweiten Fenster.
      const quelle = {
        mikrofon: ' — nur Mikrofon',
        beides: ' — zwei Dateien: Master und Mikrofon',
        rechner: ' — was am Rechner klingt',
      }[audio?.aufnahmeQuelle] ?? '';
      setzText(el['rec-status'], verworfen > 0
        ? `${zeit(sekunden)} — ${verworfen} Samples verloren, die Platte kommt nicht mit`
        : `${zeit(sekunden)} aufgenommen${teil}${quelle}`);
      setzDaten(el['rec-status'], 'warnung', String(verworfen > 0));
    }
  }

  // Der Satz kommt fertig aus der Engine und wird hier nicht umgebaut.
  //
  // Nicht an `recLaeuft` gehaengt.
  if (el['rec-fehler']) {
    const grund = audio?.aufnahmeFehler ?? zustand.recPruefFehler ?? '';
    zeigeWennNoetig(el['rec-fehler'], !!grund);
    // Nur schreiben, wenn sich etwas geaendert hat: Der Bericht kommt
    // zehnmal je Sekunde, und ein neu gesetztes `textContent` in einem
    // `role="alert"` laesst manche Vorlesehilfe jedes Mal von vorn anfangen.
    if (el['rec-fehler'].textContent !== grund) el['rec-fehler'].textContent = grund;
  }
}

/** Das Angebot nach dem Stopp: Die Flanke läuft in jedem vollen Bild, die Felder zeichnet nur ein sichtbares Pult. */
function legeAufnahmeAb(bedienbar, audio, recLaeuft, pultZuSehen) {
  // ── Ablegen nach dem Stopp
  //
  // Die Flanke im Statusbericht ist der Auslöser, nicht der Klick. Ein Rückruf
  // am Stopp-Knopf träfe nur die eine Art zu beenden; es gibt mehrere (Knopf, Taste
  // am Hinweis, `beenden`).
  if (recLaeuft !== recLiefVorher) {
    recLiefVorher = recLaeuft;
    if (recLaeuft) verbergeAblegen();
  }
  // Die STOP-Quittung kann vor oder nach der Statusflanke eintreffen.
  const eigenerAbschluss=aufnahmeBestellung.abholen(audio);
  // Was leer ist, wird nicht zum Weiterverwenden angeboten.
  const pfade=eigenerAbschluss?rekorder.gefuellt(eigenerAbschluss.aufnahmeId,eigenerAbschluss.pfade):[];
  if (pfade.length) void sucheAufnahmeDateien(pfade.map(nurName),false,ablegeGeneration,pfade);
  if (pultZuSehen) {
    fuelleAblegeStimmen();
    const da = ablegeDateien.length > 0;
    for (const knopf of [el['rec-ablegen-legen'], el['rec-ablegen-bib'], el['rec-ablegen-schnitt']]) {
      setzAus(knopf, !bedienbar || !da);
    }
    for (const wahl of [el['rec-ablegen-datei'], el['rec-ablegen-stimme']]) {
      setzAus(wahl, !bedienbar || !da);
    }
  }
}

/** Testton, Ausgabewerte und der Kopfstatus im vollen Bild. */
function zeichneAusgabe(bedienbar, audio) {
  // ── Testton ──
  if (el.ton) {
    const an = audio?.tonAn ?? false;
    setzAus(el.ton, !bedienbar);
    setzText(el.ton, an ? 'Testton ausschalten' : 'Testton einschalten');
    setzAttr(el.ton, 'aria-pressed', String(an));
    el.ton.classList.toggle('knopf-aktiv', an);
  }
  for (const regler of [el.freq, el.gain]) {
    setzAus(regler, !bedienbar);
  }
  setzText(el['freq-wert'], hertz(zustand.gewuenschtHz));
  setzText(el['gain-wert'], dezibel(zustand.gewuenschtDb));

  // ── Ausgabe ──
  setzText(el.geraet, zustand.geraet ?? '—');
  if (el.rate) {
    setzText(el.rate, audio
      ? `${zahl(audio.abtastrate / 1000, 1)} kHz · ${audio.kanaele} Kanäle`
      : '—');
  }
  setzText(el.block, audio ? `${audio.pufferFrames} Frames` : '—');
  setzText(el.periode, audio ? `${zahl(audio.periodeMs, 2)} ms` : '—');
  if (el.latenz) {
    // Ohne Messwert bleibt das Feld leer statt eine Null zu zeigen — eine Latenz von 0
    // ms gibt es nicht, und sie zu behaupten wäre schlimmer als zu schweigen.
    const ms = audio?.ausgabelatenzMs ?? 0;
    setzText(el.latenz, ms > 0 ? `${zahl(ms, 1)} ms` : '—');
  }
  setzText(el.last, audio ? `${zahl(audio.last * 100, 1)} %` : '—');
  setzText(el.spitze, audio ? `${zahl(audio.lastSpitze * 100, 1)} %` : '—');
  if (el.xruns) {
    // Die Ausgabe zählt der Callback selbst.
    const loecher = audio?.takt?.luecken2 ?? audio?.xruns ?? 0;
    setzText(el.xruns, audio ? String(loecher) : '—');
    el.xruns.classList.toggle('schlecht', loecher > 0);
  }
  setzText(el.herzschlag, audio ? String(audio.herzschlag) : '—');
  zeichneKopfstatus(audio);
}

/** Treiberfehler: der Streifen der Technik-Tafel und, an der Flanke, der Verlauf — in jedem vollen Bild. */
function meldeTreiberfehler(audio) {
  // `xruns` sind darin enthalten und stehen zusätzlich als Zahl oben: Der Zähler
  // sagt wie oft, dieser Streifen sagt was.
  if (el['audio-fehler']) {
    const anzahl = audio?.fehlerZaehler ?? 0;
    const was = audio?.letzterFehler;
    zeigeWennNoetig(el['audio-fehler'], !(anzahl === 0 || !was));
    if (anzahl > 0 && was) {
      setzText(el['audio-fehler'],
        anzahl === 1
          ? `Der Audiotreiber meldete: ${was}.`
          : `Der Audiotreiber meldete ${anzahl}-mal einen Fehler, zuletzt: ${was}.`);
    }
    // Und in den Verlauf — an der Flanke, nicht bei jedem Bild.
    //
    // Der Streifen oben steht in der Technik-Tafel, und die ist im Betrieb zugeklappt.
    if (anzahl > gemeldeteAudioFehler) {
      notiere(`Audiotreiber: ${was ?? 'Fehler ohne Text'}`, 'schlecht');
      gemeldeteAudioFehler = anzahl;
    } else if (anzahl < gemeldeteAudioFehler) {
      gemeldeteAudioFehler = anzahl;
    }
  }
}

/** Last, Steuerung, Diagnose und Verlauf der Technik-Tafel im vollen Bild. */
function zeichneTechnik(verbunden, audio) {
  if (el['last-balken']) {
    // Der Balken zeigt jetzt, nicht die Allzeit-Spitze.
    const jetzt = Math.min(1, audio?.last ?? 0);
    setzStil(el['last-balken'], 'width', `${jetzt * 100}%`);
    setzDaten(el['last-balken'], 'kritisch', String(jetzt > 0.85));
  }
  if (el['last-spitze']) {
    // Die Spitze bleibt sichtbar — als Strich, wie bei den Pegelanzeigen.
    const spitze = Math.min(1, audio?.lastSpitze ?? 0);
    setzStil(el['last-spitze'], '--spitze', `${spitze * 100}%`);
    zeigeWennNoetig(el['last-spitze'], !!audio);
  }

  // ── Steuerung ──
  setzAus(el.ping, !verbunden);
  setzText(el.rtt, dauer(zustand.rttMs));
  setzText(el.uptime, dauer(zustand.uptimeMs));
  if (el.protokoll) {
    const protokoll = protokollZeile(zustand.protokollVersion, PROTOKOLL_VERSION,
      zustand.engineVersion, zustand.laufzeit?.buildProfile);
    setzText(el.protokoll, protokoll.text);
    if (el.protokoll.classList.contains('schlecht') === protokoll.passt) {
      el.protokoll.classList.toggle('schlecht', !protokoll.passt);
    }
  }
  if (el.sitzung) {
    setzText(el.sitzung, zustand.sitzungsId === null ? '—' : `#${zustand.sitzungsId}`);
  }
  // Der Bericht: die Rückmeldung unter dem Knopf nur, wenn es eine gibt; der Text in
  // der Klappe. Der Knopf wird nicht gesperrt, solange er rechnet.
  if (el['stand-meldung']) {
    if (el['stand-meldung'].hidden !== !zustand.diagnoseMeldung) {
      el['stand-meldung'].hidden = !zustand.diagnoseMeldung;
    }
    setzText(el['stand-meldung'], zustand.diagnoseMeldung);
  }
  setzText(el['stand-diagnose'],
    zustand.diagnoseText || (zustand.diagnoseLaeuft ? 'wird erstellt …' : ''));

  if (el['technik-marke']) {
    // Wer die Tafel vor sich hat, liest mit: Auch im Pult, wo sie neben den anderen steht, zählt dann nichts weiter.
    if (istReiterOffen('technik')) zustand.ungeleseneFehler = 0;
    const n = zustand.ungeleseneFehler;
    zeigeWennNoetig(el['technik-marke'], n !== 0);
    setzText(el['technik-marke'], n > 9 ? '9+' : String(n));
    // Der sichtbare Text ist eine Ziffer. Ohne diesen Namen bliebe für eine
    // Sprachausgabe unklar, wofür sie steht.
    setzAttr(
      el['technik-marke'],
      'aria-label',
      n === 1 ? '1 ungelesener Fehler' : `${n} ungelesene Fehler`,
    );
  }

  // Nur bei offener Technik-Tafel: zugeklappt baut niemand Zeilen, die keiner sieht; beim Öffnen holt der Vergleich
  // der Stände alles nach.
  if (el.protokollliste && zustand.verlaufStand !== gezeichneterVerlauf && istReiterOffen('technik')) {
    gezeichneterVerlauf = zustand.verlaufStand;
    el.protokollliste.replaceChildren(
      ...zustand.verlauf.map((eintrag) => {
        const li = document.createElement('li');
        li.className = eintrag.art;
        const zeitmarke = document.createElement('time');
        setzText(zeitmarke, new Date(eintrag.zeit).toLocaleTimeString('de-DE'));
        li.append(zeitmarke, document.createTextNode(eintrag.text));
        return li;
      }),
    );
  }
}

/** Spielt gerade irgendein Deck, oder ist eines noch zu hören? Dann muss jedes Bild neu gezeichnet werden. */
function irgendeinDeckLaeuft() {
  for (const d of zustand.decks.values()) {
    if (d.laeuft) return true;
  }
  return hoerPult.rollt(performance.now());
}

/** Die einzige Zeichenschleife der Oberfläche. */
/**
 * Nur die ersten drei kommen in den Verlauf: Ein Fehler, der jedes Bild
 * auftritt, würde ihn sonst sechzigmal je Sekunde zumüllen.
 */
let zeichenfehler = 0;

/**
 * Solange ein Deck oder der Sequenzer läuft, kommt spätestens nach
 * `VOLLBILD_SPAETESTENS_MS` wieder eines.
 */
let letztesVollesBild = -Infinity;

function schleife() {
  // Läuft ein Deck, wird die Position interpoliert und ändert sich zwischen
  // den Berichten — dann reicht das Schmutzig-Bit nicht aus.
  //
  // Das Bit entscheidet aber, wie viel gezeichnet wird.
  try {
    const jetzt = performance.now();
    // Nur die Pegel, kein volles Bild: Sie werden zwischen zwei Berichten fällig. Hinter dem Studio sieht sie niemand;
    // das erste volle Bild danach zeichnet sie.
    if (uebernimmGehoertePegel(jetzt) && pultIstZuSehen()) {
      for (const b of bedienungen.values()) b.zeichnePegel();
      zeichneMastersaeule();
    }
    const art = bildArt({
      schmutzig: zustand.schmutzig,
      bedient: zustand.bedienung === true,
      zeichnetOhnehin: irgendeinDeckLaeuft() || (zustand.sequenzer?.laeuft ?? false),
      studioSpielt: seqArbeitsplatz?.spielt() ?? false,
      jetzt,
      letztesVoll: letztesVollesBild,
    });
    if (art !== 'keins') {
      const voll = art === 'voll';
      if (voll) {
        letztesVollesBild = jetzt;
        zustand.bedienung = false;
      }
      zustand.schmutzig = false;
      zeichne(voll);
    }
  } catch (fehler) {
    // Die Schleife muss weiterlaufen. Ohne dieses `catch` beendet ein einziger
    // Fehler in `zeichne()` die Kette aus `requestAnimationFrame` — und danach steht
    // die ganze Oberfläche still: keine Anzeige mehr, kein Ping, und wenige Sekunden
    // später trennt die Engine die Verbindung.
    zeichenfehler += 1;
    // Zuerst ins DOM, dann in den Verlauf. Der Verlauf wird selbst in `zeichne()`
    // gebaut — wer den Fehler nur dorthin schreibt, sieht ihn genau dann nicht, wenn
    // er zählt.
    document.body.dataset.zeichenfehler = String(fehler?.message ?? fehler);
    document.body.dataset.zeichenfehlerZahl = String(zeichenfehler);
    if (zeichenfehler <= 3) {
      notiere(`Zeichenfehler: ${fehler?.message ?? fehler}`, 'schlecht');
      // Zusätzlich auf die Konsole, mit Aufrufliste — der Verlauf zeigt nur
      // die Meldung, und die allein sagt nicht, wo es knallte.
      console.error('Zeichenfehler', fehler);
    }
  }
  requestAnimationFrame(schleife);
}

// Das Panel-System, ganz am Ende.
vergleich = new Vergleich();
arrangement = new Arrangement();

panels.starte(() => {
  zustand.schmutzig = true;
  einstellungsHilfen?.anordnungAktualisieren();
  // Das Lineal nachziehen, nach jeder Aenderung am Blatt: eine gezogene Kachel, ein
  // Kanalwechsel, `ordneDecks`.
  blattleiste.auffrischen();
});
einstellungsHilfen?.anordnungAktualisieren();

// Der Melder: `panels.js` und `blattleiste.js` haben keine Statuszeile,
// die gehoert hierher. Ohne ihn waere ein abgelehnter Zug stumm - und
// stumm ist schlimmer als abgelehnt, weil man dann noch einmal zieht.
panels.setzeMelder((satz) => notiere(satz));

// Die Bibliothek am Fensterboden. Nach `panels.starte()`: Erst dann stehen der
// Kopf der Tafel und die Schalter am `body`, an denen sich entscheidet, ob
// angeheftet werden darf.
richteBibDockEin({ melde: (satz) => notiere(satz) });

// ── Die Pinnwand ─────────────────────────────────────────────────────
//
// Zeilen und Spalten, in die man einzelne Tracks legt. Sie spielt nichts ab.
pinnwand.setzeMelder((satz) => notiere(satz));
pinnwand.starte(document.getElementById('pin-flaeche'));
// Layouts und Pinnwand ausdrücklich im Datenordner sichern.
panels.setzeSicherungsweg(anordnungSicherung);
document.getElementById('pin-leeren')?.addEventListener('click', () => {
  pinnwand.leeren();
});

// Das Lineal ueber dem Blatt. Es ist nur im Anordnen-Modus sichtbar; im
// Ruhezustand merkt niemand, dass es da ist.
blattleiste.starte((satz) => notiere(satz));

// Der Anordnen-Knopf im Panel-Menue schaltet die Leiste. Er lebt in `panels.js`,
// die Leiste in `blattleiste.js` - und weil die Leiste `panels` schon importiert,
// waere ein Import zurueck ein Kreis.
panels.setzeAnordner(() => blattleiste.anordnenUmschalten());

// Die Blattleiste — eine Wahl neben dem Reiterband, Vorgabe aus. Im Code
// `kachelleiste`, weil `blattleiste.js` das Lineal ist.
kachelleiste.starte((satz) => notiere(satz));

// ── Die Master-Kette
//
// Ein eigenes Modul. Gezeichnet wird es aus dieser Schleife, nicht aus einer
// eigenen.
masterkette.starte({
  sende,
  notiere,
  schmutzig: () => {
    zustand.schmutzig = true;
  },
  // Ein Zug an Drive, Master-EQ oder Filter kostet kein Vollbild.
  bedient: () => {
    zustand.bedienung = true;
  },
});

// Strg+Z nimmt einen Blattzug zurueck, Strg+Umschalt+Z holt ihn wieder.
//
// Am Dokument und nicht in `tasteGehtAnUns`: Der globale Weg dort laesst alles mit
// Strg durch, weil Strg dem Browser gehoert (Kopieren, Suchen, Neuladen).
document.addEventListener('keydown', (ereignis) => {
  if (!ereignis.ctrlKey && !ereignis.metaKey) return;
  const taste = ereignis.key.toLowerCase();
  if (taste !== 'z' && taste !== 'y') return;
  if (modalerDialogOffen()) return;
  if (studioOffen()) { verlaufInsStudio(ereignis); return; }
  if (taste !== 'z') return;

  const ziel = ereignis.target;
  const art = ziel instanceof HTMLElement ? ziel.tagName : '';
  if (art === 'INPUT' || art === 'TEXTAREA' || ziel?.isContentEditable) return;

  ereignis.preventDefault();
  if (ereignis.shiftKey) panels.wiederherstellen();
  else panels.rueckgaengig();
});
/**
 * Liegt das Studio vorn, gehören Strg+Z und Strg+Y dem Stück, nie der Anordnung des Pults darunter. Auf der Karte und auf
 * <body> nimmt das Studio die Taste selbst (`seq-editor-projekt.js`, `seq-arbeitsplatz.js`). Hierher kommt sie, wenn der Fokus
 * daneben liegt: in der verdeckten Kopfleiste oder in einem Menü am <body>.
 */
function verlaufInsStudio(e) {
  const karte = document.querySelector('#tafel-sequenzer > section');
  // Unter den Einstellungen und der Kürzelkarte ruht auch das Stück; in einem Textfeld nimmt der Browser den Text zurück.
  if (!e.isTrusted || !karte || karte.closest('[inert]') || tipptHier(e.target)) return;
  const kopie = new KeyboardEvent('keydown', { key: e.key, code: e.code, ctrlKey: e.ctrlKey, shiftKey: e.shiftKey,
    altKey: e.altKey, metaKey: e.metaKey, repeat: e.repeat, bubbles: true, cancelable: true });
  karte.dispatchEvent(kopie);
  if (kopie.defaultPrevented) e.preventDefault();
}

// Den zuletzt gewaehlten Reiter wiederherstellen - nach `panels.starte()`.
//
//   `zeigeReiter(gemerkt, false, false)` ruft im Nebeneinander `tafelUmschalten`,
//   das ruft `setzeSichtbar`, und das schreibt den Layoutzustand in die Ablage.
try {
  const gemerkt = einstellungsSitzung.getItem('hades-reiter');
  if (gemerkt && reiterKnoepfe.some((k) => k.id === gemerkt)) {
    zeigeReiter(gemerkt, false, false);
  }
} catch {
  // Privater Modus oder abgeschaltete Speicherung - dann eben der erste
  // Reiter, den `panels` ohnehin gesetzt hat.
}

// Wohin der Kanalwunsch aus dem Panel-Menue geht.
//
// Er geht an die Engine, nicht an die Oberflaeche.
panels.beiKanalwunsch(kanalWunschSenden);
panels.beiEinstellungen(() => einstellungsSeite.oeffnen());

// Die Klaviatur einhaengen. Vor der Bereitschaftsmarke: Wer die Marke sieht, soll
// eine vollstaendige Oberflaeche vorfinden.
ruesteKlaviatur();
/**
 * F5 im Studio: Ein Neuladen im Studio führt nicht ins Pult zurück. Solange das Studio über die Kopfleiste offen ist,
 * steht der Sequenzer in der Adresse (`?sampler=global` oder das Deck des Editors) und der Weg im Verlaufseintrag
 * (`history.state.hadesStudio`); ein Neuladen nimmt dann denselben Weg (`studioNachNeuladen` am Modulende). Jeder Rückweg
 * zum Pult nimmt beides weg — F5 im Pult bleibt im Pult.
 */
function studioInAdresse(offen) {
  if (document.body.dataset.einzelfenster) return;
  merkeOrt(offen);
  const sampler = document.body.dataset.samplerWunsch || zustand.seqEditorDeck || 'global';
  const ziel = studioAdresse(location.href, offen ? sampler : null);
  const stand = studioStand(history.state, offen);
  if (ziel === location.href && (stand?.hadesStudio ?? null) === (history.state?.hadesStudio ?? null)) return;
  try { history.replaceState(stand, '', ziel); } catch { /* ohne Verlauf bleibt die Adresse, wie sie ist */ }
}
function merkeOrt(studio) {
  try { localStorage.setItem(ORT_SCHLUESSEL, studio ? 'sequenzer' : 'pult'); } catch { /* privater Modus: Der nächste Start beginnt im Pult */ }
}
/**
 * Immer derselbe Verlaufseintrag: Die Zurück-Taste führt nie aus einem Ort heraus.
 */
function schnittInAdresse(ort, vorher) {
  if (document.body.dataset.einzelfenster || (ort !== 'schnitt' && vorher !== 'schnitt')) return;
  try { history.replaceState(studioStand(history.state, false), '', schnittAdresse(location.href, ort === 'schnitt')); } catch { /* ohne Verlauf bleibt die Adresse, wie sie ist */ }
  if (ort !== 'schnitt') { studioInAdresse(ort === 'studio'); return; }
  try { localStorage.setItem(ORT_SCHLUESSEL, 'schnitt'); } catch { /* privater Modus: Der nächste Start beginnt im Pult */ }
}
const ladeArt = () => performance.getEntriesByType('navigation')[0]?.type;
function gemerkterOrt() {
  try { return localStorage.getItem(ORT_SCHLUESSEL); } catch { return null; }
}
function seqZurueckZumPult({ fest = false } = {}) {
  studioInAdresse(false);
  if (document.body.dataset.einzelfenster === 'sequenzer') {
    // Das Einzelfenster besitzt kein Pult: Ausblenden ließe es leer zurück. Der
    // Entwurfsschutz liegt vor diesem Aufruf.
    const ziel = new URL(window.location.href);
    ziel.searchParams.delete('panel');
    ziel.searchParams.delete('sampler');
    ziel.hash = 'pult';
    window.location.assign(ziel.href);
    return;
  }
  // Über die Kopfleiste geöffnet (Knopf „Sequenzer“, Strg + Punkt).
  if (fest) {
    arbeitsbereich.zurueckGekehrt();
    return;
  }
  document.getElementById('tafel-sequenzer')?.classList.remove('seq-studio-offen');
  // Die letzte Tafel darf panels.js nicht ausblenden. Zuerst einen echten Nachfolger
  // wählen; danach zeigt auch ein Reload weiterhin das Pult.
  if (panels.reiterRegiert()) zeigeReiter('reiter-bibliothek', false, false, false);
  panels.setzeSichtbar('bibliothek', true);
  panels.setzeSichtbar('sequenzer', false);
  einstellungsSitzung.setItem('hades-reiter', 'reiter-bibliothek');
  window.scrollTo({top:0});
  document.getElementById('reiter-sequenzer')?.focus({preventScroll:true});
}
const seqTafelDa = flaecheMerker(document.getElementById('tafel-sequenzer'));
seqTafelMerker = seqTafelDa;
seqArbeitsplatz = ruesteSeqArbeitsplatz({
  stimmen: SEQ_STIMMEN,
  spurTeile: seqSpurTeil,
  waehleStimme: waehleSeqStimme,
  zurueckZumPult: seqZurueckZumPult,
  projekt: {
    token, sitzung: () => zustand.sitzungsId, neueId, senden: w => sende(w,null),
    adresse: () => zustand.seqEditorDeck, stimme: rollStimmeNr,
    vorhoeren: (note,an,nr,_spur,silbe) => an ? klaviaturAn(note,nr,silbe) : klaviaturAus(note),
    rasterSchritt: laufenderSchritt,
    // Panel- und Einzelfenstermodus besitzen keinen ausgewählten Reiter. Entscheidend
    // ist die tatsächlich sichtbare Sequenzerfläche.
    istOffen: seqTafelDa,
    neuesBild: () => { zustand.schmutzig = true; },
    kurzmeldung: () => rekorder.band() ?? (performance.now() < (zustand.studioMeldung?.bis ?? 0) ? { satz: zustand.studioMeldung.satz } : null),
  },
  aufnahme: nimmHoerbaresAuf,
  hoerpegel: {
    // Auf einem Kanal gilt dessen Fader: Dann stellt hier auch das Rad nichts.
    stand: () => ({ db: zustand.seqGainDb, satt: zustand.seqSatt, frei: el['seq-gain']?.disabled === false && !zustand.seqZiel }),
    stelle: stelleHoerpegel,
    satt(an) { zustand.seqSatt = an; sende(setSatt(neueId(), an), null); meldeHoerpegel(); },
    abonniere: (fn) => { hoerpegelHoerer.add(fn); },
  },
  // Der Reiter „Ausgeben“: Welche Decks es gibt und ob eines spielt, weiß nur diese
  // Seite; geladen wird über denselben Weg wie überall.
  ausgeben: {
    decks: () => aktiveDecks.map((kurz) => ({ kurz, laeuft: zustand.decks.get(kurz)?.laeuft === true })),
    ladeInDeck, welle: baueZeilenwelle, hoerer: ruesteDateiHoeren, kopieAdresse: (pfad) => kopieAdresse(pfad, token()),
    gedaechtnis: {
      lies: () => JSON.parse(localStorage.getItem('hades-gerechnete-beats') || '[]'),
      schreibe: (beats) => { try { localStorage.setItem('hades-gerechnete-beats', JSON.stringify(beats)); } catch { /* voll oder gesperrt */ } },
    },
  },
  klaviatur: { abonniere(fn) { klaviaturAbos.add(fn); return () => klaviaturAbos.delete(fn); } },
  // Klang je Muster: Das Studio nennt den Pegel des klingenden Musters für den Rack-Pegel.
  pegelMuster: (fn) => { seqPegelMuster = typeof fn === 'function' ? fn : null; },
  // Die Front einer Spur ohne Gerät öffnet dieselbe Samplewahl an ihrem eigenen Knopf.
  sampleWahl: (nr, knopf) => oeffneSampleWahl(nr, knopf),
  sampleAuf: legeDateiAuf,
});

stueckAmDeck.verbinde({
  stueck: () => seqArbeitsplatz?.amDeck ?? null,
  setzeZiel: setzeSeqZiel,
  titelLaeuft: () => [...zustand.decks.values()].some((d) => d?.laeuft === true),
  hoerpegelDb: () => zustand.seqGainDb,
  laut: (k) => bedienungen.get(k)?.laut ?? 1,
  // Nur abwärts und durch denselben Regler wie die Hand: Auf dem Kanal wird das Stück nie lauter, als man es eben hörte.
  faderHoechstens(k, db) {
    const b = bedienungen.get(k), regler = b?.e.gain, vorher = regler?.value, steht = () => kanalfaderDb(b.faderKurve, Number(regler.value));
    if (!regler || !Number.isFinite(db) || steht() <= db) return null;
    const stelle = (wert) => { regler.value = wert; regler.dispatchEvent(new Event('input', { bubbles: true })); };
    stelle(String(kanalfaderRaw(b.faderKurve, db)));
    const gestellt = steht();
    return () => { if (Math.abs(steht() - gestellt) < 0.1) stelle(vorher); };
  },
  zumStueck() {
    const wahl = document.getElementById('seq-editor-deck');
    if (!wahl?.value) return;
    wahl.value = '';
    wahl.dispatchEvent(new Event('change', { bubbles: true }));
  },
});

// Der Sequenzer in der Kopfleiste. Der Knopf steht gleichrangig neben
// „Schnitt“ und ist in jeder Anordnung, jeder Rollstellung und jeder Zoomstufe des
// Pults mit einem Klick erreichbar; Strg + Punkt tut dasselbe und führt aus dem
// Studio zurück.
/** Wie das Pult dasteht, liest und stellt der Rückweg aus Studio und Schnitt auf dieselbe Weise. */
const pultlage = {
  fenster: window,
  aktiv: () => document.activeElement,
  scrollAreas: () => document.querySelectorAll('main'),
  naechstesBild: (fn) => requestAnimationFrame(fn),
  // Wer nach dem Rückweg selbst rollt, tippt, klickt oder wischt, behält seine Rollstellung.
  beiEingabe: (fn) => {
    const arten = ['wheel', 'keydown', 'pointerdown', 'touchstart'];
    for (const art of arten) window.addEventListener(art, fn, { capture: true, passive: true });
    return () => { for (const art of arten) window.removeEventListener(art, fn, { capture: true }); };
  },
  // Stand der Fokus nirgends, bleibt es dabei: An einem Reiter drückte die Leertaste ihn, statt den Sequenzer zu starten.
  ersatzFokus: { focus: () => document.activeElement?.blur?.() },
};
const arbeitsbereich = ruesteArbeitsbereich({
  studio: {
    offen: () => seqArbeitsplatz?.offen() ?? false,
    // Der Weg über die Kopfleiste steht danach in der Adresse (F5, siehe `studioInAdresse`).
    oeffnen: (optionen) => { seqArbeitsplatz?.oeffnen(optionen); if (seqArbeitsplatz?.offen()) studioInAdresse(true); },
    verlassen: () => seqArbeitsplatz?.verlassen() ?? false,
  },
  ...pultlage,
  gesperrt: ortGesperrt,
});
/** Eine Ebene liegt über allem, oder dieses Fenster gehört einer anderen Karte: Dann wechselt niemand den Ort. */
function ortGesperrt() {
  const allein = document.body.dataset.einzelfenster;
  if (allein && allein !== 'sequenzer') return true;
  return !!document.getElementById('tafel-sequenzer')?.closest('[inert]');
}
// Die drei Reiter Pult · Studio · Schnitt. Pult und Studio wechselt `arbeitsbereich`, davor liegt der Schnitt.
const orte = setzeOrte(ruesteOrte({
  fenster: window,
  gesperrt: ortGesperrt,
  beginntImSchnitt: schnittBeimLaden({ search: location.search, hash: location.hash, gemerkt: gemerkterOrt(), art: ladeArt() }),
  studio: {
    offen: () => seqArbeitsplatz?.offen() ?? false,
    betreten: (lage) => arbeitsbereich.betreten(lage),
    verlassen: () => seqArbeitsplatz?.verlassen() ?? false,
    fokus: (ziel) => seqArbeitsplatz?.fokus(ziel),
  },
  pult: {
    lies: () => lesePultlage(pultlage),
    stelleHer: (lage) => stellePultlageHer(lage, pultlage),
    nachOben: () => window.scrollTo({ top: 0 }),
  },
  beiWechsel: (ort, vorher) => {
    document.body.dataset.arbeitsbereich = ort === 'studio' ? 'sequenzer' : ort;
    schnittInAdresse(ort, vorher);
  },
  einstellungen: (wahl) => einstellungsSeite.oeffnen(wahl),
  // Im Schnitt gibt es keine Taste, die eine Hörprobe aus der Bibliothek anhält; im Reiter hält sie der Wechsel an.
  beiFenster: () => bibHoeren.halt(),
}));
document.getElementById('arr-ablauf')?.addEventListener('click', () => { if (arbeitsbereich.betreten()) seqArbeitsplatz?.reiter('ablauf'); });
// „Startprojekte“ im Einstieg des Pults: ins Studio, die Liste offen. Bringt das Paket keine mit, steht die Taste nicht da.
{
  const taste = document.getElementById('einstieg-startprojekte'), start = seqArbeitsplatz?.startprojekte;
  if (taste && start) {
    start.anzahl().then((n) => { taste.hidden = !n; });
    taste.addEventListener('click', () => {
      document.getElementById('pult-einstieg').open = false;
      if (arbeitsbereich.betreten()) start.zeigen();
    });
  }
}
// Der Weg über den Reiter unter dem Pult steht nicht in der Adresse; gemerkt wird er trotzdem.
document.getElementById('reiter-sequenzer')?.addEventListener('click', () => { if (seqArbeitsplatz?.offen()) merkeOrt(true); });
// Am Dokument wie Strg + Komma. Bei offenem Studio und Fokus auf <body> kommt
// zuerst die Kopie aus `seq-arbeitsplatz.js` hier an; `preventDefault` an ihr
// hält dort das Original an, sodass ein Druck genau einmal wechselt.
document.addEventListener('keydown', (ev) => {
  if (!istArbeitsbereichTaste(ev)) return;
  // Ein offener modaler Dialog gehört zur Fläche darunter.
  if (modalerDialogOffen()) return;
  ev.preventDefault();
  ev.stopPropagation();
  arbeitsbereich.umschalten();
});
// Die Studio-Werkzeugleiste entsteht erst durch ruesteSeqArbeitsplatz.
ruesteTastenhilfeZugaenge();
ruesteEinwurf();

// Eine Markierung am Modulende: Wer sie sieht, weiss, dass das Modul
// vollstaendig durchgelaufen ist. Ein Abbruch dazwischen laesst die
// Oberflaeche zurueck, die zwar Elemente hat, aber nie zeichnet - und von
// aussen sieht das aus, als kaeme von der Engine nichts.
const samplerLink = new URLSearchParams(location.search).get('sampler');
/**
 * Öffnet das Studio beim Laden. Scheitert das, läuft die Seite trotzdem fertig durch und zeigt das Pult, und auch der nächste
 * Start beginnt dort statt im selben Fehler.
 */
function studioBeimLaden() { try { arbeitsbereich.betreten(); } catch (e) { merkeOrt(false); reportError(e); } }
if (orte.nachgeholt) {
  schnittInAdresse(orte.vorn(), 'schnitt');
} else if (samplerLink === 'global' || DECK_KUERZEL.includes(samplerLink)) {
  document.body.dataset.samplerWunsch = samplerLink;
  if (!document.body.dataset.einzelfenster && studioNachNeuladen(location.search, history.state, DECK_KUERZEL)) {
    // F5 nach dem Weg über die Kopfleiste: derselbe Weg, die gespeicherte Anordnung bleibt unberührt.
    studioBeimLaden();
  } else {
    zeigeReiter('reiter-sequenzer', false, false, false);
    seqArbeitsplatz?.oeffnen();
    if (!document.body.dataset.einzelfenster && seqArbeitsplatz?.offen()) merkeOrt(true);
    document.getElementById('seq-editor-deck')?.scrollIntoView({block:'center'});
  }
} else if (studioNachNeustart({ search: location.search, hash: location.hash, gemerkt: gemerkterOrt(), art: ladeArt() })) {
  studioBeimLaden();
}
// Ein expliziter Rückweg gewinnt vor der gemerkten Studioansicht. Nur der
// Anker wird verbraucht; andere URL-Parameter und der Layoutmodus bleiben.
if (location.hash === '#pult' && !document.body.dataset.einzelfenster) {
  if (!orte.nachgeholt) seqZurueckZumPult();
  history.replaceState(history.state, '', location.pathname + location.search);
}
document.body.dataset.bereit = 'ja';
// Ging das angekündigte Studio nicht auf (`kommt`, index.html), gehört die Fläche wieder dem Pult.
if (!seqArbeitsplatz?.offen()) document.documentElement.removeAttribute('data-studio-offen');
/**
 * Den Schnitt vorladen: Der erste Klick auf seinen Reiter soll so schnell sein wie jeder andere. Steht der Zeiger auf dem Reiter, lädt
 * er gleich (`orte.js`).
 */
{
  const RUHE_MS = 4000, FRAGE_MS = 3000;
  let zuletzt = performance.now();
  const griff = () => { zuletzt = performance.now(); }, arten = ['pointerdown', 'keydown', 'wheel'];
  for (const art of arten) window.addEventListener(art, griff, { capture: true, passive: true });
  const frage = () => {
    const spielt = irgendeinDeckLaeuft() || (zustand.sequenzer?.laeuft ?? false) || (seqArbeitsplatz?.spielt() ?? false);
    if (spielt || document.hidden || performance.now() - zuletzt < RUHE_MS || (studioOffen() && leerlaufWartet())) { setTimeout(frage, FRAGE_MS); return; }
    for (const art of arten) window.removeEventListener(art, griff, { capture: true });
    requestIdleCallback(() => orte.waermeVor(), { timeout: FRAGE_MS });
  };
  setTimeout(frage, RUHE_MS);
}

requestAnimationFrame(schleife);
