// Die JS-Seite des Drahtformats.
//
// Spiegelt engine/src/server/protocol.rs.

/** Muss zu PROTOCOL_VERSION in protocol.rs passen. */
export const PROTOKOLL_VERSION = 5;

/** Lesender Abgleich nach Verbindungsabriss; Antwort ist `kontext`. */
export function kontextLesen(id) {
  return { type: 'kontextLesen', id };
}

/** Explizite Quelle des geladenen Tracks; null stellt dessen Analyse wieder her. */
export function setDeckTempo(id, deck, quelleVersion, bpm, anchorS, art = 'manuell') {
  return { type: 'setDeckTempo', id, deck, quelleVersion, bpm, anchorS, art };
}

/** Exakte Frames der Quellfassung; Ende exklusiv, ohne Snap. */
export function setLoopFrames(id, deck, quelleVersion, vonFrame, bisFrame) {
  if (![quelleVersion, vonFrame, bisFrame].every(n => Number.isSafeInteger(n) && n >= 0)
      || bisFrame <= vonFrame) throw new RangeError('Ungültige Loopframes');
  return { type: 'setLoopFrames', id, deck, quelleVersion, vonFrame, bisFrame };
}

/**
 * Die Kürzel aller adressierbaren Kanäle — und der Buchstabe ist der
 * Index.
 *
 * `a` = 0, `b` = 1, … `p` = 15.
 */
export const DECK_KUERZEL = Object.freeze([
  'a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j', 'k', 'l', 'm', 'n', 'o', 'p',
]);

/** Die beiden ersten Decks, benannt. Die Werte gehen so über die Leitung. */
export const Deck = Object.freeze({
  A: 'a',
  B: 'b',
});

/**
 * Wie viele Kanäle laufen, wenn die Engine noch nichts gesagt hat.
 *
 * Spiegelt `VORGABE_KANAELE`. Ein Startwert, kein Glaube: Sobald der erste
 * Statusbericht da ist, gilt dessen `decks.length`.
 */
export const VORGABE_KANAELE = 2;

/**
 * Die Kürzel der ersten `n` Kanäle, in fester Reihenfolge.
 *
 * @param {number} n
 * @returns {string[]}
 */
export function deckListe(n) {
  const zahl = Number.isFinite(n) ? Math.trunc(n) : VORGABE_KANAELE;
  return DECK_KUERZEL.slice(0, Math.max(1, Math.min(zahl, DECK_KUERZEL.length)));
}

/**
 * Der Name, der auf dem Deck steht.
 *
 * Ein Grossbuchstabe: Aus `a` wird „A". Bei mehr als zwei Kanälen ist das die
 * einzige Unterscheidung, die es gibt.
 *
 * @param {string} kuerzel
 */
export function deckName(kuerzel) {
  return String(kuerzel || '').toUpperCase();
}

/** Alle Decks in fester Reihenfolge — links nach rechts wie im Gerät. */
export const ALLE_DECKS = Object.freeze([Deck.A, Deck.B]);

/** Die drei EQ-Bänder. Spiegelt `Bandwahl` in protocol.rs. */
export const EqBand = Object.freeze({
  LOW: 'low',
  MID: 'mid',
  HIGH: 'high',
});

/** Crossfader-Kurven. Spiegelt `Kurvenwahl` in protocol.rs. */
export const Kurve = Object.freeze({
  /** Additiv: in der Mitte stehen beide Kanäle voll offen. Der Standard. */
  MIX: 'mix',
  /** Constant Power: in der Mitte je −3 dB. Lautheitsrichtig beim Mischen. */
  CLUB: 'club',
  /** Nahezu digitaler Schnitt — für Scratch-Übergänge. */
  CUT: 'cut',
});

/** Nachrichtentypen, die die Engine schickt. */
export const Ereignis = Object.freeze({
  HALLO: 'hello',
  KONTEXT: 'kontext',
  PONG: 'pong',
  OK: 'ok',
  // Eigene Annahme und der davon getrennte fertige Audioblock.
  REGLER_ANTWORT: 'reglerAntwort',
  REGLER_ABSCHLUESSE: 'reglerAbschluesse',
  TRACK_GELADEN: 'trackLoaded',
  STATUS: 'status',
  FEHLER: 'error',
  MUSTER_LISTE: 'musterListe',
  PULT_LISTE: 'pultListe',
  // Das Startpult dieses Laufs der Engine: unaufgefordert und ohne Nummer, gleich nach `hello` und im Takt.
  PULT_START: 'pultStart',
  // Die Klangpalette der Engine — Antwort auf `seqPresets`.
  PRESETS: 'presets',
  MISCHUNG_GEAENDERT: 'mischungGeaendert',
  EINSTELLUNGEN: 'einstellungen',
  BIBLIOTHEK: 'bibliothek',
  // Was das Aufräumen vorfände: Antwort auf `libClean` mit `zaehlen`.
  LIB_AUFRAEUMEN: 'libAufraeumen',
  SCHNITT_FERTIG: 'schnittFertig',
  /** Darf verlorengehen. */
  SCHNITT_FORTSCHRITT: 'schnittFortschritt',
  SCHNITT_BEREIT: 'schnittBereit',
  SCHNITT_MASTER_AUFTRAG: 'schnittMasterAuftrag',
  DATEIVORSCHAU_BEREIT: 'dateivorschauBereit',
  SEQ_GERENDERT: 'seqGerendert',
  /** Die Antwort auf `seqRenderPlanen`: Umfang und geschätzte Rechenzeit, bevor ein Render beginnt. */
  SEQ_RENDER_PLAN: 'seqRenderPlan',
  /** Die Antwort auf `seqZeitlinieAktivieren` und `seqZeitlinieStopp`. */
  SEQ_ZEITLINIE: 'seqZeitlinie',
  // Gerätewerte nach einem Schreiben, an alle Sitzungen.
  SEQ_GERAET_WERTE: 'seqGeraetWerte',
  /**
   * Unaufgefordert und ohne Nummer, wie `mischungGeaendert`: Es kommt, wenn
   * irgendeine Oberflaeche ein `PUT /projekt` hinter sich gebracht hat —
   * auch die eigene. `sessionId` sagt, wer geschrieben hat, sofern der
   * Schreiber seine Sitzung genannt hat; `null` heisst „unbekannt", nicht
   * „niemand".
   */
  PROJEKT_GESCHRIEBEN: 'projektGeschrieben',
  /**
   * Exporte gehoeren der Engine: Start, Fortschritt, Ende, Fehler und Abbruch eines Exports gehen an alle
   * Verbindungen, mit Nummer, Art und Sitzung. Die Exportkarte der Schnittseite bindet sie an ihren
   * Auftrag; wer keinen Export bestellt hat, laesst sie liegen.
   */
  EXPORT_GESTARTET: 'exportGestartet',
  EXPORT_FORTSCHRITT: 'exportFortschritt',
  EXPORT_FERTIG: 'exportFertig',
  EXPORT_FEHLER: 'exportFehler',
  EXPORT_ABGEBROCHEN: 'exportAbgebrochen',
  /** Die Antwort auf `exportAbbrechen`. */
  EXPORT_ABBRUCH: 'exportAbbruch',
});

/** Nachrichtentypen, die die Oberfläche schickt. */
export const Befehl = Object.freeze({
  PING: 'ping',
  KONTEXT_LESEN: 'kontextLesen',
  REGLER_VERFOLGT: 'reglerVerfolgt',
  // Testton
  TEST_TON: 'testTon',
  SET_FREQ: 'setFreq',
  SET_GAIN: 'setGain',
  // Deck
  LOAD_TRACK: 'loadTrack',
  UNLOAD_TRACK: 'unloadTrack',
  PLAY: 'play',
  PAUSE: 'pause',
  STOP: 'stop',
  // Der Cue-Knopf je Deck, gedrückt oder losgelassen.
  CUE: 'cue',
  SEEK: 'seek',
  SET_DECK_GAIN: 'setDeckGain',
  SET_DECK_TRIM: 'setDeckTrim',
  SET_DECK_SEND: 'setDeckSend',
  // Der Insert-Slot eines Kanals. Nicht zu verwechseln mit `setDeckSend` darueber:
  // Der schickt den Kanal in den einen Slot am Master, dieser hier stellt den Slot,
  // der IM Kanal sitzt.
  SET_KANAL_EFFEKT: 'setKanalEffekt',
  SET_EQ: 'setEq',
  SET_EQ_KENNLINIE: 'setEqKennlinie',
  SET_EQ_TRENNUNG: 'setEqTrennung',
  SET_FILTER: 'setFilter',
  SET_FILTER_TYP: 'setFilterTyp',
  // Kopfhoerer-Cue. Der PFL-Schalter sitzt am Kanal, Mix und Pegel am Pult, das
  // Geraet in der Technik.
  SET_PFL: 'setPfl',
  SET_CUE_MIX: 'setCueMix',
  SET_CUE_PEGEL: 'setCuePegel',
  // Der Booth — der dritte Bus. Ein Pegel am Pult, ein Gerät in der Technik.
  SET_BOOTH_PEGEL: 'setBoothPegel',
  SET_PITCH: 'setPitch',
  SET_KEYLOCK: 'setKeylock',
  SET_SLIP: 'setSlip',
  // Sync. Vier Befehle statt eines: Tempo und Phase sind getrennt bedienbar,
  // und ob dauerhaft nachgefuehrt wird, ist eine eigene Entscheidung.
  SET_SYNC_MASTER: 'setSyncMaster',
  SYNC_TEMPO: 'syncTempo',
  SYNC_PHASE: 'syncPhase',
  SET_SYNC_DAUER: 'setSyncDauer',
  BEAT_JUMP: 'beatJump',
  LIB_RATE: 'libRate',
  LIB_COLOR: 'libColor',
  LIB_TAGS: 'libTags',
  LIB_SMART: 'libSmart',
  TITEL_MARKE: 'titelMarke',
  SEQ_SLOT: 'seqSlot',
  SEQ_SLOT_COPY: 'seqSlotCopy',
  SEQ_CHAIN_STEP: 'seqChainStep',
  SEQ_CHAIN_LENGTH: 'seqChainLength',
  SEQ_STEP_NOTE: 'seqStepNote',
  SEQ_STEP_GATE: 'seqStepGate',
  SEQ_STEP_VELOCITY: 'seqStepVelocity',
  SEQ_STEP_RATCHET: 'seqStepRatchet',
  SEQ_CHOKE: 'seqChoke',
  SEQ_KLANG: 'seqKlang',
  SEQ_KLANG_PARAM: 'seqKlangParam',
  // Die Klangpalette: die Liste einmal, ein Eintrag je Wahl.
  SEQ_PRESETS: 'seqPresets',
  SEQ_PRESET: 'seqPreset',
  SEQ_NOTE_AN: 'seqNoteAn',
  SEQ_NOTE_AUS: 'seqNoteAus',
  SEQ_AUFNAHME: 'seqAufnahme',
  SEQ_VOICE_EQ: 'seqVoiceEq',
  SEQ_VOICE_FILTER: 'seqVoiceFilter',
  // Die Spielweise je Stimme und die Ereigniszeitlinie.
  SEQ_SPIELWEISE: 'seqSpielweise',
  SEQ_ZEITLINIE_AKTIVIEREN: 'seqZeitlinieAktivieren',
  SEQ_ZEITLINIE_STOPP: 'seqZeitlinieStopp',
  SEQ_KREIS: 'seqKreis',
  // Der Send je Stimme und das eine Effektpaar dahinter.
  SEQ_VOICE_SEND: 'seqVoiceSend',
  SEQ_FX: 'seqFx',
  SEQ_AUTOMATION: 'seqAutomation',
  SET_EFFEKT: 'setEffekt',
  SET_BEATLOOP: 'setBeatloop',
  SET_LOOP: 'setLoop',
  SET_LOOP_NAHT: 'setLoopNaht',
  CLEAR_LOOP: 'clearLoop',
  SET_HOTCUE: 'setHotcue',
  JUMP_HOTCUE: 'jumpHotcue',
  CLEAR_HOTCUE: 'clearHotcue',
  // Mixer
  SET_CROSSFADER: 'setCrossfader',
  SET_MASTER_GAIN: 'setMasterGain',
  SET_MASTER_EQ: 'setMasterEq',
  SET_MASTER_FILTER: 'setMasterFilter',
  SET_LIMITER: 'setLimiter',
  SET_MASTER_AUSGANG: 'setMasterAusgang',
  SET_TEMPO: 'setTempo',
  SET_DECK_FOLGT_TEMPO: 'setDeckFolgtTempo',
  SET_KANAELE: 'setKanaele',
  SET_XFADE_SEITE: 'setXfadeSeite',
  SEQ_ANGLEICHEN: 'seqAngleichen',
  SEQ_CLIP: 'seqClip',
  RESET_PEAKS: 'resetPeaks',
  // Sequenzer
  SEQ_START: 'seqStart',
  SEQ_STOP: 'seqStop',
  SEQ_BPM: 'seqBpm',
  SEQ_GAIN: 'seqGain',
  SEQ_STEP: 'seqStep',
  SEQ_CLEAR: 'seqClear',
  SEQ_NOTE: 'seqNote',
  SEQ_SAVE: 'seqSave',
  SEQ_LOAD: 'seqLoad',
  SEQ_LIST: 'seqList',
  SEQ_DELETE: 'seqDelete',
  // Aufnahme
  REC_START: 'recStart',
  REC_STOP: 'recStop',
  REC_MARK: 'recMark',
  // Einstellungen
  GET_SETTINGS: 'getSettings',
  SET_DEVICE: 'setDevice',
  SET_MONO_VORSCHAU: 'setMonoVorschau',
  SET_SATT: 'setSatt',
  SET_CUE_DEVICE: 'setCueDevice',
  SET_BOOTH_DEVICE: 'setBoothDevice',
  SET_MIC_DEVICE: 'setMicDevice',
  // Bibliothek
  LIB_SCAN: 'libScan',
  SCHNITT_RENDERN: 'schnittRendern',
  SCHNITT_SPIELEN: 'schnittSpielen',
  SCHNITT_MASTER_AUFTRAG: 'schnittMasterAuftrag',
  SCHNITT_VORHOEREN: 'schnittVorhoeren',
  MUSTER_VORHOEREN: 'musterVorhoeren',
  DATEIVORSCHAU_STOP: 'dateivorschauStop',
  SCHNITT_WERTE: 'schnittWerte',
  SCHNITT_TRANSPORT: 'schnittTransport',
  SCHNITT_ENTLADEN: 'schnittEntladen',
  /** Einen laufenden Export abbrechen, mit seiner `exportId`. */
  EXPORT_ABBRECHEN: 'exportAbbrechen',
  LIB_LIST: 'libList',
  LIB_PLAYLIST: 'libPlaylist',
  LIB_CLEAN: 'libClean',
  /** Tempo und Tonart im Stapel nachtragen. */
  LIB_ANALYSE: 'libAnalyse',
  SEQ_RENDERN: 'seqRendern',
  SEQ_SWING: 'seqSwing',
  SEQ_HUMANIZE: 'seqHumanize',
  GRIFF_HALTEN: 'griffHalten',
  GRIFF_LOESEN: 'griffLoesen',
});

/**
 * `anteil` ist die Reglerstellung: 0,5 ist gerade, 2/3 die Triole, 0,75 der
 * Anschlag. Die Engine macht daraus den Faktor `2s − 1` und verschiebt jeden
 * ungeraden Sechzehntel um `L · (2s − 1)` nach hinten — das Raster selbst
 * bleibt, wo es ist.
 *
 * @param {number} id
 * @param {number} anteil 0,5 bis 0,75
 */
export function seqSwing(id, anteil) {
  return { type: Befehl.SEQ_SWING, id, anteil };
}

/**
 * Die Zeit schleppt nur. Vorziehen bräuchte eine Vorverzögerung des ganzen
 * Instruments und damit echte Latenz gegen die Decks.
 *
 * @param {number} id
 * @param {number} ms 0 bis 30
 * @param {number} velocity 0 bis 0,5
 */
export function seqHumanize(id, ms, velocity) {
  return { type: Befehl.SEQ_HUMANIZE, id, ms, velocity };
}

/**
 * Rechnet das bearbeitete Muster offline zu einer WAV und trägt sie in die Bibliothek
 * ein. Antwort: `seqGerendert` mit `pfad` — und der Pfad ist zugleich die Kennung des
 * Bibliothekseintrags.
 *
 * Kein Zielordner und kein Deck.
 *
 * @param {number} id
 * @param {string} [name] Wunschname ohne Endung. Leer heisst `beat-JJJJMMTT-hhmm`.
 * @param {number} [takte] Musikalische Takte ab Takt 1 — beim Raster 1 bis 16. Fehlen
 *   `takte` und `durchlaeufe`, rechnet die Engine beim Raster vier Takte, sonst einen
 *   Durchlauf.
 * @param {string} [projekt]: der Name eines gespeicherten Projekts. Dann rechnet die
 *   Engine dessen Sequenzer (fehlende Deckadresse: global) statt des Rasters.
 * @param {number} [durchlaeufe]: wie oft die ganze Folge läuft (Kette oder spielendes
 *   Muster).
 */
export function seqRendern(id, name, takte, projekt, durchlaeufe) {
  const befehl = { type: Befehl.SEQ_RENDERN, id };
  if (name) befehl.name = name;
  if (Number.isFinite(takte)) befehl.takte = takte;
  if (Number.isFinite(durchlaeufe)) befehl.durchlaeufe = durchlaeufe;
  if (projekt) befehl.projekt = projekt;
  return befehl;
}

/**
 * Grenzen, die die Engine ebenfalls prüft (ws.rs). Die Oberfläche hält sich daran,
 * damit gar nicht erst ein Fehler entsteht — verlassen tut sie sich nicht darauf.
 * Geprüft wird auf beiden Seiten.
 */
export const Grenzen = Object.freeze({
  HZ_MIN: 20,
  HZ_MAX: 20000,
  GAIN_DB_MIN: -60,
  GAIN_DB_MAX: 0,
  /** Der Summenregler darf auch verstärken — sonst wäre er kein Master. */
  MASTER_DB_MIN: -14,
  MASTER_DB_MAX: 14,
  /**
   * Der Trim je Kanal. Er darf anheben, der Kanalfader daneben nicht — muss zu
   * MIN_TRIM_DB/MAX_TRIM_DB in `server/ws.rs` passen.
   */
  TRIM_DB_MIN: -12,
  TRIM_DB_MAX: 12,
  /**
   * Die Tempo-Kopplung — muss zu MIN_TEMPO_BPM/MAX_TEMPO_BPM in `server/ws.rs`
   * passen. Die Null daneben ist der Ausschalter und liegt bewusst ausserhalb: Sie
   * wird nicht geklemmt, sondern durchgereicht.
   */
  TEMPO_BPM_MIN: 60,
  TEMPO_BPM_MAX: 200,
  /** Worauf ein Doppelklick die ausgeschaltete Kopplung stellt. */
  TEMPO_BPM_VORGABE: 128,
  /**
   * Der Faktorbereich, den ein einzelnes Deck erreichen darf — muss zu
   * KOPPLUNG_FAKTOR_MIN/MAX in `server/ws.rs` passen (±50 %, dieselben
   * Grenzen wie `setPitch`).
   *
   * Die Oberfläche rechnet damit nur, um zu erklären. Entschieden wird
   * in der Engine: Sie kennt das Beatgrid, die Oberfläche nur die gemeldete
   * Analyse-BPM.
   */
  KOPPLUNG_FAKTOR_MIN: 0.5,
  KOPPLUNG_FAKTOR_MAX: 1.5,
  /**
   * Die Kennlinie der EQ-Bänder. Muss zu MIN_BOOST_DB/MAX_BOOST_DB und
   * MIN_CUT_DB/MAX_CUT_DB in `server/ws.rs` passen.
   */
  BOOST_DB_MIN: 0,
  BOOST_DB_MAX: 12,
  BOOST_DB_VORGABE: 6,
  CUT_DB_MIN: -60,
  CUT_DB_MAX: -6,
  CUT_DB_VORGABE: -26,
  /**
   * Die beiden Trennfrequenzen des Isolators in Hertz. Muss zu MIN_TRENNUNG_1_HZ …
   * MAX_TRENNUNG_2_HZ in `server/ws.rs` passen.
   */
  TRENNUNG_1_MIN: 80,
  TRENNUNG_1_MAX: 500,
  TRENNUNG_1_VORGABE: 250,
  TRENNUNG_2_MIN: 1500,
  TRENNUNG_2_MAX: 8000,
  TRENNUNG_2_VORGABE: 2500,
  XFADE_MIN: -1,
  XFADE_MAX: 1,
  /** Filterstellung: −1 Tiefpass ganz zu, 0 neutral, +1 Hochpass ganz zu. */
  FILTER_MIN: -1,
  FILTER_MAX: 1,
  /**
   * Güte des Filters. Muss zu `Q_MIN` in `dsp/sweep.rs` passen.
   * Bewusst unter dem neutralen 0,7071 — sonst wiese die Engine den eigenen
   * Reglerwert der Oberfläche ab.
   */
  Q_MIN: 0.5,
  Q_MAX: 4,
});

let naechsteId = 1;

/**
 * Vergibt die laufende Nummer, mit der eine Antwort ihrer Anfrage
 * zugeordnet wird.
 * @returns {number}
 */
export function neueId() {
  return naechsteId++;
}

/** @param {number} id */
export function ping(id) {
  return { type: Befehl.PING, id };
}

/**
 * Testton ein- oder ausschalten.
 * @param {number} id
 * @param {boolean} an
 */
export function testTon(id, an) {
  return { type: Befehl.TEST_TON, id, an };
}

// ── Deck ─────────────────────────────────────────────────────────────
// Jeder Deck-Befehl trägt, welches Deck gemeint ist.

/** @param {number} id
   @param {string} deck */
export function play(id, deck) {
  return { type: Befehl.PLAY, id, deck };
}

/** @param {number} id
   @param {string} deck */
export function pause(id, deck) {
  return { type: Befehl.PAUSE, id, deck };
}

/** @param {number} id
   @param {string} deck */
export function stop(id, deck) {
  return { type: Befehl.STOP, id, deck };
}

/**
 * Der Cue-Knopf: `gedrueckt` true beim Drücken, false beim Loslassen. Was er tut, entscheidet die Engine nach dem Vorbild eines
 * DJ-Spielers (Lauf: zurück an den Cue-Punkt und halt; Stand: Punkt setzen; auf dem Punkt: spielen, solange gehalten).
 * @param {number} id
 * @param {string} deck
 * @param {boolean} gedrueckt
 */
export function cue(id, deck, gedrueckt) {
  return { type: Befehl.CUE, id, deck, gedrueckt };
}

/**
 * Einen Griff halten. Noch einmal gerufen, stellt er nur Stärke und Muster.
 * @param {number} id
 * @param {'studio'|'pult'} ort
 * @param {string} griff
 * @param {number} staerke 0 bis 1
 * @param {{ start?: 'sofort'|'schlag'|'takt', muster?: number }} [wahl] `muster` 1 bis 8
 */
export function griffHalten(id, ort, griff, staerke, wahl = {}) {
  return { type: Befehl.GRIFF_HALTEN, id, ort, griff, staerke, an: true, ...wahl };
}

/**
 * Einen Griff loslassen, ohne `griff` alle des Orts. `landen` gibt es nur für den Drop: Statt abzubrechen, schlägt er auf der
 * nächsten Eins ein. @param {number} id @param {'studio'|'pult'} ort @param {string} [griff] @param {boolean} [landen]
 */
export function griffLoesen(id, ort, griff, landen = false) {
  return { type: Befehl.GRIFF_LOESEN, id, ort, griff, ...(landen ? { landen } : {}) };
}

/** @param {number} id
   @param {string} deck */
export function unloadTrack(id, deck) {
  return { type: Befehl.UNLOAD_TRACK, id, deck };
}

/**
 * Lädt eine Datei ins Deck.
 *
 * Der Pfad wird getippt, nicht ausgewählt: ein Browser gibt aus Sicherheits-
 * gründen niemals den echten Pfad einer über den Dateidialog gewählten Datei
 * preis. Die Bibliothek nimmt einem das ab: Sie kennt die Pfade,
 * weil sie den Ordner selbst eingelesen hat.
 * @param {number} id
 * @param {string} deck
 * @param {string} pfad
 */
export function loadTrack(id, deck, pfad) {
  return { type: Befehl.LOAD_TRACK, id, deck, path: pfad };
}

/**
 * Springt an eine Position in Sekunden.
 * @param {number} id
 * @param {string} deck
 * @param {number} sekunden
 */
export function seek(id, deck, sekunden) {
  return { type: Befehl.SEEK, id, deck, positionS: Math.max(0, sekunden) };
}

/**
 * Kanalfader des Decks.
 * @param {number} id
 * @param {string} deck
 * @param {number} db
 */
export function setDeckGain(id, deck, db) {
  return {
    type: Befehl.SET_DECK_GAIN,
    id,
    deck,
    gainDb: klemme(db, Grenzen.GAIN_DB_MIN, Grenzen.GAIN_DB_MAX),
  };
}

/**
 * Der Trim des Kanals, −12…+12 dB.
 *
 * Ein zweiter Regler neben `setDeckGain`, kein Ersatz: Er wirkt im Mixer
 * vor dem Isolator und darf anheben.
 * @param {number} id
 * @param {string} deck
 * @param {number} db
 */
export function setDeckTrim(id, deck, db) {
  return {
    type: Befehl.SET_DECK_TRIM,
    id,
    deck,
    gainDb: klemme(db, Grenzen.TRIM_DB_MIN, Grenzen.TRIM_DB_MAX),
  };
}

/**
 * Der Effekt-Send dieses Kanals, 0…1.
 *
 * Wie viel der Kanal in den einen Slot am Master schickt — abgegriffen post-Fader
 * und post-Crossfader.
 *
 * Kein Ersatz für `setEffekt`, sondern der zweite Griff am selben Slot:
 * Dessen `send` sagt, wie laut der Effekt ist, dieser hier, wer ihn
 * füttert.
 * @param {number} id
 * @param {string} deck
 * @param {number} wert
 */
export function setDeckSend(id, deck, wert) {
  return {
    type: Befehl.SET_DECK_SEND,
    id,
    deck,
    wert: klemme(wert, 0, 1),
  };
}

/**
 * Ein EQ-Band eines Decks.
 *
 * `wert` läuft von 0 (zu) über 0,5 (neutral) bis 1 (+6 dB). Die Kurve rechnet
 * die Engine — hier geht nur die Reglerstellung über die Leitung.
 * @param {number} id
 * @param {string} deck
 * @param {string} band
 * @param {number} wert
 * @param {boolean} isolator `true` = echtes Kill am Anschlag
 */
export function setEq(id, deck, band, wert, isolator) {
  return {
    type: Befehl.SET_EQ,
    id,
    deck,
    band,
    wert: klemme(wert, 0, 1),
    isolator,
  };
}

/**
 * Die Kennlinie der drei EQ-Bänder eines Decks.
 *
 * Im Isolator-Modus geht der untere Ast quadratisch bis zur exakten Null; das ist
 * keine Zahl, die man stellen könnte.
 *
 * Nach diesem Befehl schickt die Engine die drei Bandfaktoren des Decks von
 * sich aus neu — die Änderung ist sofort hörbar, ohne dass jemand einen
 * Regler anfassen muss.
 * @param {number} id
 * @param {string} deck
 * @param {number} boostDb 0 … 12 @param {number} cutDb −60 … −6 12
 * @param {number} cutDb −60 … −6
 */
export function setEqKennlinie(id, deck, boostDb, cutDb) {
  return {
    type: Befehl.SET_EQ_KENNLINIE,
    id,
    deck,
    boostDb: klemme(boostDb, Grenzen.BOOST_DB_MIN, Grenzen.BOOST_DB_MAX),
    cutDb: klemme(cutDb, Grenzen.CUT_DB_MIN, Grenzen.CUT_DB_MAX),
  };
}

/**
 * Die beiden Trennfrequenzen des Isolators eines Decks.
 *
 * `tiefHz` teilt Bass von Mitten, `hochHz` die Mitten von den Höhen. Ein Befehl
 * für beide, weil sie zusammen eine Weiche beschreiben — zwei Befehle bländeten
 * den Isolator zweimal hintereinander.
 * @param {number} id
 * @param {string} deck
 * @param {number} tiefHz 80 … 500 @param {number} hochHz 1500 … 8000 500
 * @param {number} hochHz 1500 … 8000
 */
export function setEqTrennung(id, deck, tiefHz, hochHz) {
  return {
    type: Befehl.SET_EQ_TRENNUNG,
    id,
    deck,
    tiefHz: klemme(tiefHz, Grenzen.TRENNUNG_1_MIN, Grenzen.TRENNUNG_1_MAX),
    hochHz: klemme(hochHz, Grenzen.TRENNUNG_2_MIN, Grenzen.TRENNUNG_2_MAX),
  };
}

/**
 * Filter-Sweep eines Decks.
 * @param {number} id
 * @param {string} deck
 * @param {number} stellung −1 … +1
 * @param {number} guete 0,7071 … 4
 */
export function setFilter(id, deck, stellung, guete) {
  return {
    type: Befehl.SET_FILTER,
    id,
    deck,
    stellung: klemme(stellung, Grenzen.FILTER_MIN, Grenzen.FILTER_MAX),
    guete: klemme(guete, Grenzen.Q_MIN, Grenzen.Q_MAX),
  };
}

/**
 * Ein Band des Master-Isolators.
 *
 * Derselbe Reglerweg wie `setEq`, nur ohne Deck: `wert` läuft von 0 (zu) über 0,5
 * (neutral) bis 1 (oberer Anschlag, +9 dB, nicht die +6 dB des Kanalzugs).
 * @param {number} id
 * @param {string} band
 * @param {number} wert 0…1
 * @param {boolean} isolator
 */
export function setMasterEq(id, band, wert, isolator) {
  return {
    type: Befehl.SET_MASTER_EQ,
    id,
    band,
    wert: klemme(wert, 0, 1),
    isolator,
  };
}

/**
 * Der Master-Filter.
 *
 * Ein Befehl für alle drei Werte, anders als am Deck: Dort reist die Art in
 * einem eigenen Befehl, weil sie sonst bei jeder Mausbewegung mitginge und
 * der Callback sie mitläse. Am Master steht die Prüfung im Steuerpfad, also
 * kostet das Mitreisen nichts — und es gibt nur eine Reihenfolge, die
 * stimmen muss.
 * @param {number} id
 * @param {number} stellung −1 … +1
 * @param {number} guete 0,5 … 4 @param {string} typ `sweep`, `lp`, `hp` oder `bp`
 * 4
 * @param {string} typ `sweep`, `lp`, `hp` oder `bp`
 */
export function setMasterFilter(id, stellung, guete, typ) {
  return {
    type: Befehl.SET_MASTER_FILTER,
    id,
    stellung: klemme(stellung, Grenzen.FILTER_MIN, Grenzen.FILTER_MAX),
    guete: klemme(guete, Grenzen.Q_MIN, Grenzen.Q_MAX),
    typ,
  };
}

/**
 * Die Stufe des Limiters am Ausgang.
 *
 * `0` ist aus und die Vorgabe; 1 bis 6 sind 0/3/6/9/12/15 dB unter der Decke
 * von −1,0 dBFS. Eingeschaltet kostet er 1,5 ms Latenz, und die steht
 * sichtbar in `status.audio.limiterLatenzMs`.
 * @param {number} id
 * @param {number} stufe 0…6
 */
export function setLimiter(id, stufe) {
  return {
    type: Befehl.SET_LIMITER,
    id,
    stufe: Math.round(klemme(stufe, 0, 6)),
  };
}

/** Ausgangsklang und Drive (0 bis +24 dB); die Engine bestätigt den Zustand. */
export function setMasterAusgang(id, modus, driveDb = 0, qualitaet = 'standard') {
  if (!['transparent', 'saturator', 'clipper', 'legacy'].includes(modus)) {
    throw new RangeError('Unbekannter Master-Ausgangsmodus');
  }
  if (!['standard', 'oversampled4x'].includes(qualitaet)) {
    throw new RangeError('Unbekannte Master-Rechenqualitaet');
  }
  return {
    type: Befehl.SET_MASTER_AUSGANG,
    id,
    modus,
    driveDb: klemme(driveDb, 0, 24),
    qualitaet,
  };
}

/** Die vier Filterarten, wie sie ueber die Leitung gehen. */
export const Filtertyp = Object.freeze({
  SWEEP: 'sweep',
  LP: 'lp',
  HP: 'hp',
  BP: 'bp',
});

/**
 * Welchen Filter der Regler eines Decks bedient.
 *
 * Ein eigener Befehl neben `setFilter`, kein zusätzliches Feld darin: Die
 * Art ändert sich beim Umschalten einmal, die Stellung bei jeder
 * Mausbewegung.
 * @param {number} id
 * @param {string} deck
 * @param {string} typ `sweep`, `lp`, `hp` oder `bp`
 */
export function setFilterTyp(id, deck, typ) {
  return {
    type: Befehl.SET_FILTER_TYP,
    id,
    deck,
    // Was die Engine nicht kennt, würde sie abweisen — und ein abgewiesener
    // Befehl liesse den Filter still auf seiner alten Art stehen.
    typ: Object.values(Filtertyp).includes(typ) ? typ : Filtertyp.SWEEP,
  };
}

// ── Sequenzer ────────────────────────────────────────────────────────

/** Muss zu `SCHRITTE` in sequenzer/mod.rs passen. */
export const SEQ_SCHRITTE = 16;

/**
 * Die vier Stimmen, in der Reihenfolge des Musters.
 *
 * Jede hat ihre eigene Farbe: Beim Programmieren liest man das Muster an den
 * Farben, nicht an der Beschriftung.
 *
 * Die Farbe ist ein Verweis ins Stylesheet, kein Hexwert.
 */
/**
 * 64 Einträge. Die vier gebauten heißen auf der Leitung `kick`, `snare`, `hihat`,
 * `bass`; die weiteren haben keinen Namen und gehen als Zahl hinaus — die Engine
 * nimmt beides an.
 *
 * Die Liste ist fest, weil sie die Möglichkeiten aufzählt, nicht den Zustand.
 */
/**
 * Wie viele Spuren die Engine höchstens führt — `MAX_STIMMEN` in
 * `sequenzer/mod.rs`.
 */
const SEQ_DECKE = 64;

/** Zwei exakte u32-Wörter statt einer gerundeten JSON-Zahl. */
export function seqMaskBit(status, field, voice, slot = null) {
  if (!Number.isInteger(voice) || voice < 0 || voice >= 64) return false;
  const key = voice < 32 ? field : `${field}Hoch`;
  const word = slot === null ? status?.[key] : status?.[key]?.[slot];
  return ((Number(word ?? 0) >>> (voice % 32)) & 1) !== 0;
}

export function seqSlotOccupied(status, slot) {
  return (status?.belegungPlaetze?.[slot] ?? 0) !== 0
    || (status?.belegungPlaetzeHoch?.[slot] ?? 0) !== 0;
}

/** Wie viele Stimmen gebaut sind und Namen auf der Leitung haben. */
export const SEQ_GEBAUTE = 4;

/**
 * Die acht Spurfarben, die im Blatt für beide Themen auf Kontrast geprüft
 * sind.
 *
 * Ab der neunten Spur wiederholen sie sich. Die Farbe ist hier nie das einzige
 * Mittel (WCAG 1.4.1) — jede Zeile trägt ihren Namen, und der zählt hoch.
 */
const SPURFARBEN = Object.freeze([
  'var(--stimme-kick)', 'var(--stimme-snare)', 'var(--stimme-hihat)', 'var(--stimme-bass)',
  'var(--stimme-frei1)', 'var(--stimme-frei2)', 'var(--stimme-frei3)', 'var(--stimme-frei4)',
]);

export const SEQ_STIMMEN = Object.freeze([
  { wert: 'kick', name: 'Kick', farbe: SPURFARBEN[0] },
  { wert: 'snare', name: 'Snare', farbe: SPURFARBEN[1] },
  { wert: 'hihat', name: 'HiHat', farbe: SPURFARBEN[2] },
  { wert: 'bass', name: 'Bass', farbe: SPURFARBEN[3] },
  ...Array.from({ length: SEQ_DECKE - SEQ_GEBAUTE }, (unbenutzt, k) => ({
    wert: String(k + SEQ_GEBAUTE),
    name: `Stimme ${k + SEQ_GEBAUTE + 1}`,
    farbe: SPURFARBEN[(k + SEQ_GEBAUTE) % SPURFARBEN.length],
  })),
]);

/**
 * Die Stimme, wie sie auf der Leitung steht.
 *
 * In der Oberfläche ist `wert` immer ein String — er landet in `dataset`, und
 * `dataset` kennt nur Strings; ein Vergleich zwischen `'4'` und `4` wäre still
 * falsch. Auf der Leitung dagegen unterscheidet die Engine: Die vier gebauten
 * Stimmen kommen als Name, die freien als Zahl.
 *
 * @param {string|number} stimme
 * @returns {string|number}
 */
export function stimmwahl(stimme) {
  const n = Number(stimme);
  return Number.isInteger(n) ? n : stimme;
}

/** Wie viele Stimmen die Engine höchstens führt — muss zu `MAX_STIMMEN`
 * in `sequenzer/mod.rs` passen. */
export const SEQ_MAX_STIMMEN = SEQ_STIMMEN.length;

/** Wie viele beim Start mitlaufen — `VORGABE_STIMMEN` in `sequenzer/mod.rs`. */
export const SEQ_VORGABE_STIMMEN = 4;

/**
 * Der Befehl „so viele Stimmen bitte“.
 *
 * @param {number} id
 * @param {number} anzahl
 */
export function seqVoices(id, anzahl) {
  if (!Number.isInteger(anzahl) || anzahl < 1 || anzahl > SEQ_MAX_STIMMEN) {
    throw Error(`Eine Stimmenzahl von 1 bis ${SEQ_MAX_STIMMEN} wählen.`);
  }
  return {
    type: 'seqVoices',
    id,
    anzahl,
  };
}

/** Tonumfang der Bass-Stimme als MIDI-Nummern. Muss zu synth.rs passen. */
export const SEQ_NOTE_MIN = 24;
export const SEQ_NOTE_MAX = 60;

/** @param {number} id
   @param {number} note */
export function seqNote(id, note) {
  return { type: Befehl.SEQ_NOTE, id, note: Math.round(klemme(note, SEQ_NOTE_MIN, SEQ_NOTE_MAX)) };
}

/** @param {number} id
   @param {string} name */
export function seqSave(id, name, seqDeck = null) {
  return { type: Befehl.SEQ_SAVE, id, name, ...(seqDeck == null ? {} : { seqDeck }) };
}

/** @param {number} id
   @param {string} name */
export function seqLoad(id, name, seqDeck = null) {
  return { type: Befehl.SEQ_LOAD, id, name, ...(seqDeck == null ? {} : { seqDeck }) };
}

/** @param {number} id */
export function seqList(id) {
  return { type: Befehl.SEQ_LIST, id };
}

/**
 * Nimmt ein gespeichertes Muster wieder weg. Antwort: `musterListe`.
 * @param {number} id
 * @param {string} name
 */
export function seqDelete(id, name) {
  return { type: Befehl.SEQ_DELETE, id, name };
}

/** Grenzen des Sequenzer-Tempos. Muss zu MIN_BPM/MAX_BPM passen. */
export const SEQ_BPM_MIN = 40;
export const SEQ_BPM_MAX = 220;

/** @param {number} id */
export function seqStart(id) {
  return { type: Befehl.SEQ_START, id };
}

/** @param {number} id */
export function seqStop(id) {
  return { type: Befehl.SEQ_STOP, id };
}

/** @param {number} id
   @param {number} bpm */
export function seqBpm(id, bpm) {
  return { type: Befehl.SEQ_BPM, id, bpm: klemme(bpm, SEQ_BPM_MIN, SEQ_BPM_MAX) };
}

/** @param {number} id
   @param {number} db */
export function seqGain(id, db) {
  return {
    type: Befehl.SEQ_GAIN,
    id,
    gainDb: klemme(db, Grenzen.GAIN_DB_MIN, Grenzen.GAIN_DB_MAX),
  };
}

/** „Satt“: der Bass beim leisen Hören des Studios. Nur zum Hören. @param {number} id @param {boolean} an */
export function setSatt(id, an) { return { type: Befehl.SET_SATT, id, an: an === true }; }

/**
 * Legt einen Audio-Clip auf eine Sequenzer-Stimme — oder nimmt ihn herunter (`pfad
 * = null`).
 *
 * Liegt ein Clip auf, klingt er statt der gebauten Stimme. Nicht daneben:
 * Das Kästchen im Raster sagt nur, dass etwas klingt, nicht was.
 *
 * @param {number} id
 * @param {string} stimme
 * @param {string | null} pfad
 */
export function seqClip(id, stimme, pfad) {
  return { type: Befehl.SEQ_CLIP, id, stimme: stimmwahl(stimme), pfad };
}

/** @param {number} id
   @param {string} stimme
   @param {number} schritt
   @param {boolean} an */
export function seqStep(id, stimme, schritt, an) {
  return { type: Befehl.SEQ_STEP, id, stimme: stimmwahl(stimme), schritt, an };
}

/**
 * Löscht die Schritte eines Muster-Platzes.
 *
 * Ohne `slot` ist der bearbeitete gemeint.
 *
 * @param {number} id
 * @param {number} [slot] Der Platz 0…7. Fehlt er, gilt der bearbeitete.
 */
export function seqClear(id, slot) {
  if (slot === undefined || slot === null) return { type: Befehl.SEQ_CLEAR, id };
  return { type: Befehl.SEQ_CLEAR, id, slot: klemme(Math.round(slot), 0, SEQ_SLOTS - 1) };
}

/**
 * Kopiert einen Muster-Platz auf einen anderen.
 *
 * Mit allem, was ein Muster ausmacht: Schritte, Tonhöhen, Notenlängen,
 * Anschlagstärken, Ratschen und die Rampe.
 *
 * Die Engine weist ab, wenn `von` und `nach` gleich sind — das ist immer
 * ein Bedienfehler, und ein stilles „ok" verbirgt ihn.
 *
 * @param {number} id
 * @param {number} von
 * @param {number} nach
 */
export function seqSlotCopy(id, von, nach) {
  return {
    type: Befehl.SEQ_SLOT_COPY,
    id,
    von: klemme(Math.round(von), 0, SEQ_SLOTS - 1),
    nach: klemme(Math.round(nach), 0, SEQ_SLOTS - 1),
  };
}

/**
 * Wohin das Mikrofon mitgehört wird.
 *
 * Beide Vorgabe `false`, also aus. `anlage` geht in die Summe (und damit in
 * Booth, Cue und die Master-Aufnahme), `kopfhoerer` nur in den
 * Cue-Block.
 *
 * @param {number} id
 * @param {boolean} anlage
 * @param {boolean} kopfhoerer
 */
export function setMicMonitor(id, anlage, kopfhoerer) {
  return { type: 'setMicMonitor', id, anlage, kopfhoerer };
}

/**
 * Der Vorverstärker des Mithörens, in dB.
 *
 * −60 bis 0. Er wirkt nur auf den Mithör-Weg, nie auf die Aufnahme: Die
 * Datei bleibt die trockene Spur.
 *
 * @param {number} id
 * @param {number} gainDb
 */
export function setMicGain(id, gainDb) {
  return { type: 'setMicGain', id, gainDb };
}

// ── Aufnahme ─────────────────────────────────────────────────────────

/**
 * Woraus aufgenommen wird.
 *
 * `beides` heisst zwei Dateien, nicht eine gemischte: Die Ströme können
 * verschiedene Abtastraten und Kanalzahlen haben, und eine trockene
 * Sprachspur ist das Einzige, was sich hinterher noch bearbeiten lässt.
 *
 * `rechner` ist, was andere Programme spielen, ohne den eigenen Ton.
 */
export const Aufnahmequelle = Object.freeze({
  MASTER: 'master',
  MIKROFON: 'mikrofon',
  BEIDES: 'beides',
  RECHNER: 'rechner',
});

const QUELLEN = Object.freeze(Object.values(Aufnahmequelle));

/**
 * Startet die Aufnahme.
 *
 * `quelle` wird nur mitgeschickt, wenn es nicht `master` ist. Die Engine setzt
 * genau diese Vorgabe ein, wenn das Feld fehlt.
 *
 * @param {number} id
 * @param {string} name
 * @param {string} [quelle] `master` (Vorgabe), `mikrofon`, `beides` oder `rechner`
 */
export function recStart(id, name, quelle = Aufnahmequelle.MASTER) {
  const gewaehlt = QUELLEN.includes(quelle) ? quelle : Aufnahmequelle.MASTER;
  const befehl = { type: Befehl.REC_START, id, name };
  if (gewaehlt !== Aufnahmequelle.MASTER) befehl.quelle = gewaehlt;
  return befehl;
}

/**
 * Beendet die Aufnahme; mit `aufnahmeId` nur genau diese, ohne sie jede laufende.
 * @param {number} id
 * @param {number|null} [aufnahmeId]
 */
export function recStop(id, aufnahmeId = null) {
  return aufnahmeId === null ? { type: Befehl.REC_STOP, id } : { type: Befehl.REC_STOP, id, aufnahmeId };
}

/**
 * Setzt eine Marke in der laufenden Aufnahme.
 *
 * Kein weiteres Feld. Zeit und Tracknamen kennt die Engine genauer als die
 * Oberflaeche: Die Zeit kommt aus dem Frame-Zaehler der Aufnahme, nicht aus der
 * Uhr des Browsers.
 */
export function recMark(id) {
  return { type: Befehl.REC_MARK, id };
}

/** @param {number} id */
export function getSettings(id) {
  return { type: Befehl.GET_SETTINGS, id };
}

/**
 * Der PFL-Schalter eines Kanals: Vorhören im Kopfhörer.
 *
 * Der Abgriff ist parallel und pre-Fader — was auf der Anlage klingt,
 * ändert sich dadurch nicht.
 *
 * @param {number} id
 * @param {string} deck
 * @param {boolean} an
 */
export function setPfl(id, deck, an) {
  return { type: Befehl.SET_PFL, id, deck, an: Boolean(an) };
}

/**
 * Cue/Master im Kopfhörer: 0 = nur Cue, 1 = nur Master.
 *
 * @param {number} id
 * @param {number} wert
 */
export function setCueMix(id, wert) {
  return { type: Befehl.SET_CUE_MIX, id, wert: klemme(wert, 0, 1) };
}

/**
 * Der Kopfhörerpegel in Dezibel.
 *
 * Derselbe Bereich wie der Kanalfader, −60…0 dB: Ein Kopfhörer am Ohr ist
 * der falsche Ort für einen Vorverstärker.
 *
 * @param {number} id
 * @param {number} db
 */
export function setCuePegel(id, db) {
  return {
    type: Befehl.SET_CUE_PEGEL,
    id,
    gainDb: klemme(db, Grenzen.GAIN_DB_MIN, Grenzen.GAIN_DB_MAX),
  };
}

/**
 * Wählt das Cue-Gerät für den Kopfhörer.
 *
 * `null` heisst: kein Kopfhörerweg, die PFL-Knöpfe bleiben ausgegraut.
 * Derselbe Name wie das Ausgabegerät heisst: Kanal 3/4 desselben Streams —
 * das setzt vier Kanäle voraus.
 *
 * @param {number} id
 * @param {string|null} geraet
 */
export function setCueDevice(id, geraet, endpunktId = null) {
  const befehl = { type: Befehl.SET_CUE_DEVICE, id, geraet: geraet || null };
  if (endpunktId) befehl.endpunktId = endpunktId;
  return befehl;
}

/**
 * Der Booth-Pegel in Dezibel.
 *
 * Der Monitorausgang für die Kabine — dasselbe Programm wie der Master,
 * aber mit eigenem Pegel unabhängig vom Summenregler. Derselbe Bereich
 * wie der Kopfhörer, −60…0 dB: Ein Ausgang, der anheben darf, ist ein
 * Verstärker, und den hat die Kabine schon.
 *
 * @param {number} id
 * @param {number} db
 */
export function setBoothPegel(id, db) {
  return {
    type: Befehl.SET_BOOTH_PEGEL,
    id,
    gainDb: klemme(db, Grenzen.GAIN_DB_MIN, Grenzen.GAIN_DB_MAX),
  };
}

/**
 * Wählt das Booth-Gerät für den Monitorausgang.
 *
 * `null` heisst: kein Booth-Weg, der Pegelregler bleibt gesperrt. Derselbe Name
 * wie das Ausgabegerät heisst: Kanal 5/6 desselben Streams — das setzt sechs
 * Kanäle voraus.
 *
 * @param {number} id
 * @param {string|null} geraet
 */
export function setBoothDevice(id, geraet, endpunktId = null) {
  const befehl = { type: Befehl.SET_BOOTH_DEVICE, id, geraet: geraet || null };
  if (endpunktId) befehl.endpunktId = endpunktId;
  return befehl;
}

/**
 * Wählt das Mikrofon.
 *
 * `null` heisst: kein Eingang. Baut nur den Eingangsstrom neu und lässt
 * die Ausgabe in Ruhe — anders als `setCueDevice` und `setBoothDevice`: Der
 * Eingang hat seine eigene Uhr und seinen eigenen Thread, an ihm hängt kein
 * Ton, der abreissen könnte.
 *
 * @param {number} id
 * @param {string|null} geraet
 */
export function setMicDevice(id, geraet, endpunktId = null) {
  const befehl = { type: Befehl.SET_MIC_DEVICE, id, geraet: geraet || null };
  if (endpunktId) befehl.endpunktId = endpunktId;
  return befehl;
}

/**
 * Wählt das Ausgabegerät.
 *
 * @param {number} id
 * @param {string|null} geraet Leer oder null bedeutet: Standardgerät.
 */
export function setDevice(id, geraet, endpunktId = null) {
  const befehl = { type: Befehl.SET_DEVICE, id, geraet: geraet || null };
  if (endpunktId) befehl.endpunktId = endpunktId;
  return befehl;
}

/**
 * Liest einen Ordner samt Unterordnern oder eine Datei ein.
 *
 * @param {number} id
 * @param {string} pfad
 * @param {string[]} [weitere] was mit demselben Griff kam: ein Durchgang, eine Antwort
 */
export function libScan(id, pfad, weitere = []) {
  return { type: Befehl.LIB_SCAN, id, pfad, ...(weitere.length ? { weitere } : {}) };
}

/**
 * Trägt Tempo und Tonart im Stapel nach. `pfade: null` heisst: alle Einträge, denen Tempo oder
 * Tonart fehlt. Die Oberfläche schickt den Befehl vom Knopf „Analysieren“ der
 * Bibliotheksleiste.
 *
 * @param {number} id
 * @param {string[]|null} pfade
 */
export function libAnalyse(id, pfade = null) {
  return { type: Befehl.LIB_ANALYSE, id, pfade: Array.isArray(pfade) ? pfade : null };
}

/**
 * Rendert die Schnittfläche zu einer WAV.
 *
 * Kein Zielordner im Befehl. Die Engine bestimmt ihn selbst (`schnitt::ordner()`); `name` ist ein Wunsch, aus dem sie
 * einen Dateinamen ohne Pfadanteile macht.
 *
 * @param {number} id
 * @param {string} name Ohne Endung, ohne Pfad.
 * @param {number} tempo Schläge je Minute.
 * @param {Array<{pfad:string,startTakt:number,laengeTakte:number, quelleStartS?:number,gain?:number,spur?:number,
 *   warpMarker?:Array<{id:string,quelleS:number,takt:number}>, warpKontext?:{punkte:Array<{quelleS:number,takt:number}>},
 *   polaritaet?:boolean,versatzMs?:number, tonhoeheHalbtoene?:number,tonhoeheModus?:'geschwindigkeit'|'dauer'}>} clips
 *   `tonhoeheHalbtoene` und `tonhoeheModus` beschreiben die Tonhöhe des Clips: Die Fläche schickt sie an jedem Clip
 *   (0 und `geschwindigkeit`, wenn nichts gesetzt ist), denn die Engine erkennt daran, dass zwei Nachbarn einer Spur eine
 *   neutrale Naht bilden (ein Clip, der nur geteilt wurde) und legt sie ohne die 5-ms-Hülle zusammen. Fehlt das Feld an
 *   einem der beiden Nachbarn, bleibt die Naht unbekannt und beide Kanten behalten ihre Hülle — der Zustand von vorher.
 *   Beide Felder sind additiv, das Protokoll bleibt v5. Lokaler Warp: `warpMarker` zählt absolute Originalsekunden und
 *   relative Clip-Takte. `warpKontext` hält das vollständige Mapping vor dem Teilen; alle Teilclips teilen einen Cache und
 *   einen Stereo-WSOLA-Lauf. Feste Anfangs-/Endanker, steigende Achsen, höchstens 258 Punkte und ±8 % je Intervall.
 *   Vorschau und Export validieren denselben Adapter. Ohne lokale Anker bleibt die bisherige Grunddehnung; bei
 *   deaktiviertem Warp schickt die Fläche keine lokalen Warp-Felder.
 * @param {Array<{stumm:boolean,solo:boolean}>} spuren
 * @param {number} masterDb Summenpegel in Dezibel, −60 bis +6.
 * @param {{bereich?: {vonTakt:number, bisTakt:number}, stems?: boolean,
 * format?: 'wav'|'flac', cueSheet?: boolean,
 * marken?: Array<{takt:number, name:string}>,
 * ziel?: 'schnittmix'|'mastermix'}} [umfang]
 */
export function schnittRendern(id, name, tempo, clips, spuren = [], masterDb = 0, umfang = {}) {
  const befehl = { type: Befehl.SCHNITT_RENDERN, id, name, tempo, clips, spuren, masterDb };
  // Ein `stems: false` im Befehl wäre dasselbe wie sein Fehlen, aber es stünde im
  // Mitschnitt und liesse einen Leser glauben, hier sei etwas entschieden worden.
  if (umfang.bereich) befehl.bereich = umfang.bereich;
  if (umfang.stems) befehl.stems = true;
  if (umfang.stems && Array.isArray(umfang.stemSpuren)) befehl.stemSpuren = [...umfang.stemSpuren];
  if (umfang.format && umfang.format !== 'wav') befehl.format = umfang.format;
  if (umfang.cueSheet) {
    befehl.cueSheet = true;
    // Die Marken gehen nur mit dem Cue-Sheet hinaus. Ohne es liest sie
    // niemand, und der Bounce rechnet ohnehin nicht mit ihnen.
    befehl.marken = (umfang.marken ?? []).map((m) => ({ takt: m.takt, name: m.name ?? '' }));
  }
  // Das Ausgabeformat — nach derselben Regel wie alles darüber: Was der Vorgabe
  // entspricht, steht nicht im Befehl. Ein `bitformat: "float32"` wäre dasselbe wie
  // sein Fehlen und liesse einen Leser des Mitschnitts glauben, hier sei etwas
  // entschieden worden.
  if (umfang.zielrate) befehl.zielrate = umfang.zielrate;
  if (umfang.bitformat && umfang.bitformat !== 'float32') befehl.bitformat = umfang.bitformat;
  if (umfang.dither && umfang.dither !== 'auto') befehl.dither = umfang.dither;
  if (umfang.ditherSeed) befehl.ditherSeed = umfang.ditherSeed;
  if (umfang.wavInfo === true) befehl.wavInfo = true;
  if (umfang.ordnerJeExport === true) befehl.ordnerJeExport = true;
  // Familienmanifest nur auf Wunsch: Fehlt der Haken, steht das Feld nicht im Befehl.
  if (umfang.familie === true) befehl.familie = true;
  if (umfang.namensvorlage) befehl.namensvorlage = umfang.namensvorlage;
  if (umfang.fahne) befehl.fahne = true;
  // Das Klangziel: nur der Mastermix steht im Befehl — siehe oben.
  if (umfang.ziel === 'mastermix') befehl.ziel = 'mastermix';
  if (umfang.masterAuftrag) befehl.masterAuftrag = umfang.masterAuftrag;
  if (umfang.tempoKarte) befehl.tempoKarte = umfang.tempoKarte;
  return befehl;
}

/** Fester, benannter Masterstand; die Engine löst die Quelle vor der Renderarbeit auf. */
export function schnittMasterAuftrag(id, name, auswahl) {
  return {type:Befehl.SCHNITT_MASTER_AUFTRAG,id,name,auswahl};
}
/** Fertiges PCM aus demselben Exportweg; Callbackstatus bestätigt seine Ausgabe. */
export function schnittVorhoeren(id,name,tempo,clips,spuren=[],masterDb=0,umfang={}) {
  const befehl={type:Befehl.SCHNITT_VORHOEREN,id,name,tempo,clips,spuren,masterDb};
  if(umfang.tempoKarte)befehl.tempoKarte=umfang.tempoKarte;
  if(umfang.masterAuftrag)befehl.masterAuftrag=umfang.masterAuftrag;
  if(umfang.bereich)befehl.bereich=umfang.bereich;
  if(umfang.fahne)befehl.fahne=true;
  // Klingt schon eine gleich lange Vorschau, geht es an ihrer Stelle weiter.
  if(umfang.fortsetzen)befehl.fortsetzen=true;
  // Aus dem Studio vorgehört: so leise wie das Studio.
  if(umfang.studio)befehl.studio=true;
  return befehl;
}
/** Musterziel und numerische editRevision kommen unverändert aus der kanonischen Ebenensicht. */
export function musterVorhoeren(id,projekt,ziel,editRevision,bereich=null,{studio=false}={}) {
  const befehl={type:Befehl.MUSTER_VORHOEREN,id,projekt,ziel,editRevision};
  if(bereich)befehl.bereich=bereich;
  if(studio)befehl.studio=true;
  return befehl;
}
export function dateivorschauStop(id) {return {type:Befehl.DATEIVORSCHAU_STOP,id};}

/**
 * Bricht einen laufenden Export ab. `exportId` ist die Nummer der Engine aus `exportGestartet` — nicht die `id` des Befehls,
 * der den Export bestellt hat: Die ist je Verbindung frei gewählt und kann in zwei Fenstern dieselbe sein. Antwort `exportAbbruch`
 * (`angenommen` | `beendet` | `unbekannt`) binnen einer Sekunde; danach `exportAbgebrochen` an alle, zweimal (Quittung, dann das
 * wirkliche Ende ohne Teil-Datei).
 *
 * @param {number} id die Nummer dieses Befehls
 * @param {number} exportId die Nummer des Exports bei der Engine
 */
export function exportAbbrechen(id, exportId) {
  return { type: Befehl.EXPORT_ABBRECHEN, id, exportId };
}

/**
 * Lädt die Fläche in den Abspielkopf der Engine. Dieselbe Nutzlast wie `schnittRendern` ohne Namen; `abTakt` ist ein Sprungwunsch in Takten
 * — fehlt er, bleibt der Kopf, wo er ist. Antwort: `schnittBereit`.
 */
export function schnittSpielen(id, tempo, clips, spuren = [], masterDb = 0, abTakt, tempoKarte = null) {
  const befehl = { type: Befehl.SCHNITT_SPIELEN, id, tempo, clips, spuren, masterDb };
  if (Number.isFinite(abTakt)) befehl.abTakt = abTakt;
  if (tempoKarte) befehl.tempoKarte = tempoKarte;
  return befehl;
}

/**
 * Nur die Werte der geladenen Fläche: Spurpegel, Panorama, Stumm, Solo, die Kette je Spur und der Summenregler.
 * Antwort: `schnittBereit`, dieselbe wie bei `schnittSpielen`.
 */
export function schnittWerte(id, spuren = [], masterDb = 0) {
  return { type: Befehl.SCHNITT_WERTE, id, spuren, masterDb };
}

/**
 * Transport des Abspielkopfs: 'play' | 'pause' | 'stop' | 'springen' |
 * 'loop' | 'loopAus'.
 *
 * `stop` hält und springt an den Anfang; `springen` braucht `takt`; `loop`
 * braucht `von` und `bis` in Takten (`bis` ausschliesslich). Der Kopf
 * wickelt bei `bis` auf `von` zurück, ohne Loch — die Naht kennt der
 * Spieler im Callback selbst.
 */
export function schnittTransport(id, aktion, takt, von, bis) {
  const befehl = { type: Befehl.SCHNITT_TRANSPORT, id, aktion };
  if (Number.isFinite(takt)) befehl.takt = takt;
  if (Number.isFinite(von)) befehl.von = von;
  if (Number.isFinite(bis)) befehl.bis = bis;
  return befehl;
}

/** Nimmt die Fläche aus dem Abspielkopf; danach fehlt `status.schnitt`. */
export function schnittEntladen(id) {
  return { type: Befehl.SCHNITT_ENTLADEN, id };
}

/**
 * Sucht in der Bibliothek.
 *
 * @param {number} id
 * @param {string} suche Leer heisst: alles.
 * @param {string|null} playlist Nur Tracks dieser Playlist, null für alle.
 */
export function libList(id, suche, playlist, sortierung = 'name', absteigend = false) {
  // Sortiert wird im Server - er hat die Rohwerte. Diese Seite bekommt sie zwar
  // auch, zeigt aber "120,0", "0:20,0" und "10A"; nach dem Angezeigten geordnet
  // kaeme "10A" vor "2A" und "1:00,0" vor "0:20,0".
  return {
    type: Befehl.LIB_LIST,
    id,
    suche: suche ?? '',
    playlist: playlist || null,
    sortierung,
    absteigend,
  };
}

/**
 * Legt eine Playlist an oder ändert sie. Eine leere Liste löscht sie.
 *
 * @param {number} id
 * @param {string} name
 * @param {string[]} pfade
 */
export function libPlaylist(id, name, pfade, erwartet) {
  return { type: Befehl.LIB_PLAYLIST, id, name, pfade,
    ...(typeof erwartet === 'string' ? { erwartet } : {}) };
}

/**
 * `zaehlen` sieht nur nach und antwortet mit `libAufraeumen`; `ohneAngaben` und `alle` nehmen heraus, `zurueckholen`
 * setzt wieder ein. Deren Antwort ist eine `bibliothek` mit Meldung.
 */
export function libClean(id, aktion) {
  return { type: Befehl.LIB_CLEAN, id, ...(aktion ? { aktion } : {}) };
}

/** Die anwählbaren Pitch-Bereiche in Prozent. */
export const PITCH_BEREICHE = Object.freeze([8, 16, 50]);

/**
 * Tempo eines Decks in Prozent. 0 ist Originalgeschwindigkeit.
 * @param {number} id
 * @param {string} deck
 * @param {number} prozent −50 … +50
 */
export function setPitch(id, deck, prozent) {
  return { type: Befehl.SET_PITCH, id, deck, prozent: klemme(prozent, -50, 50) };
}

/**
 * Key-Lock: Tempo ändern, Tonhöhe halten.
 *
 * Der Schalter steht beim Tempo, weil er genau dessen Nebenwirkung
 * abschaltet — ohne Pitch tut er nichts.
 *
 * @param {number} id
 * @param {string} deck
 * @param {boolean} an
 */
export function setKeylock(id, deck, an) {
  return { type: Befehl.SET_KEYLOCK, id, deck, an: Boolean(an) };
}

/**
 * Slip: Schleife und Sprung laufen über dem Track, der unhörbar weiterläuft; danach steht er dort, wo er ohne sie stünde.
 * @param {number} id
 * @param {string} deck
 * @param {boolean} an
 */
export function setSlip(id, deck, an) {
  return { type: Befehl.SET_SLIP, id, deck, an: Boolean(an) };
}

/**
 * Bestimmt, welches Deck beim Sync das Tempo vorgibt.
 *
 * @param {number} id
 * @param {string|null} deck `null` hebt die Wahl auf.
 */
export function setSyncMaster(id, deck) {
  return { type: Befehl.SET_SYNC_MASTER, id, deck };
}

/**
 * Gleicht das Tempo eines Decks an das klingende Tempo des Masters an.
 *
 * Die Engine rechnet den Faktor aus beiden Beatgrids; die Oberfläche schickt
 * nur den Wunsch. Ohne Beatgrid kommt eine Absage mit Begründung zurück —
 * geraten wird nie.
 */
export function syncTempo(id, deck) {
  return { type: Befehl.SYNC_TEMPO, id, deck };
}

/**
 * Schiebt ein Deck auf die Phase des Masters.
 *
 * Als kurzer Tempoversatz über etwa eine Beat-Länge, nicht als Sprung: Ein
 * Sprung klickt, weil sich die Wellenform an der Sprungstelle nicht deckt.
 */
export function syncPhase(id, deck) {
  return { type: Befehl.SYNC_PHASE, id, deck };
}

/**
 * Hält ein Deck dauerhaft auf der Phase des Masters, mit `stueck` am Stück im Studio: sofort dessen Tempo, und sobald beide
 * laufen, dessen Schlag. Das Feld geht nur dann hinaus.
 */
export function setSyncDauer(id, deck, an, stueck = false) {
  return { type: Befehl.SET_SYNC_DAUER, id, deck, an: Boolean(an), ...(stueck ? { stueck: true } : {}) };
}

/**
 * Springt um `beats` Beats vor (positiv) oder zurück (negativ).
 *
 * Nicht auf das Raster einrastend, sondern um genau diese Strecke von der
 * aktuellen Stelle — das erhält die Phase.
 */
export function beatJump(id, deck, beats) {
  return { type: Befehl.BEAT_JUMP, id, deck, beats };
}

/**
 * Die Sprungweiten des Beat-Jump, in Beats.
 *
 * Vier Stufen, je vor und zurück: 1 für die Feinkorrektur nach einem
 * Fehlgriff, 4 für einen Takt, 8 und 16 für Phrasen. Mehr Auswahl
 * hilft nicht — im Set greift man blind.
 */
export const SPRUNGWEITEN = Object.freeze([1, 4, 8, 16]);

/** Setzt die Notenlänge eines Schritts, in Sechzehnteln (1–16). */
export function seqStepGate(id, schritt, gate) {
  return {
    type: Befehl.SEQ_STEP_GATE,
    id,
    schritt: klemme(Math.round(schritt), 0, SEQ_SCHRITTE - 1),
    gate: klemme(Math.round(gate), 1, SEQ_SCHRITTE),
  };
}

/**
 * Setzt die Anschlagstärke eines Schritts (1–127).
 *
 * Anders als Tonhöhe und Länge hat jede Stimme eine: Ein leiser
 * Hi-Hat-Schlag zwischen zwei lauten ist der halbe Groove.
 */
export function seqStepVelocity(id, stimme, schritt, velocity) {
  return {
    type: Befehl.SEQ_STEP_VELOCITY,
    id,
    stimme: stimmwahl(stimme),
    schritt: klemme(Math.round(schritt), 0, SEQ_SCHRITTE - 1),
    velocity: klemme(Math.round(velocity), 1, 127),
  };
}

/**
 * Setzt die Wiederholungszahl eines Schritts, 1 bis `RATCHET_MAX`.
 *
 * 1 ist die Vorgabe und heisst „einmal auslösen". Ab 2 feuert der Schritt mehrfach
 * innerhalb seiner eigenen Länge — der Roll für den Fill.
 */
export function seqStepRatchet(id, stimme, schritt, anzahl) {
  return {
    type: Befehl.SEQ_STEP_RATCHET,
    id,
    stimme: stimmwahl(stimme),
    schritt: klemme(Math.round(schritt), 0, SEQ_SCHRITTE - 1),
    anzahl: klemme(Math.round(anzahl), 1, RATCHET_MAX),
  };
}

/**
 * Die Klaenge, die eine Spur tragen kann.
 *
 * Dieselben Namen wie auf der Leitung, in derselben Reihenfolge wie die
 * Liste im Auswahlfeld. `stumm` steht zuletzt: Es ist kein Instrument,
 * sondern das Fehlen eines solchen.
 */
export const KLANGARTEN = [
  { wert: 'kick', name: 'Kick' },
  { wert: 'snare', name: 'Snare' },
  { wert: 'hihat', name: 'HiHat' },
  { wert: 'clap', name: 'Clap' },
  { wert: 'tom', name: 'Tom' },
  { wert: 'rim', name: 'Rim' },
  { wert: 'cowbell', name: 'Cowbell' },
  { wert: 'metalhat', name: 'Metal Hat' },
  { wert: 'noise', name: 'Noise' },
  { wert: 'bass', name: 'Bass' },
  { wert: 'sub', name: 'Sub' },
  { wert: 'acid', name: 'Acid' },
  { wert: 'epiano', name: 'E-Piano' },
  { wert: 'pad', name: 'Pad' },
  { wert: 'lead', name: 'Lead' },
  { wert: 'pluck', name: 'Pluck' },
  { wert: 'stumm', name: 'stumm' },
];

/**
 * Der Tonumfang der Klaviatur — derselbe wie der des Sequenzers.
 *
 * `MIN_NOTE` ist C1 bei rund 33 Hz, `MAX_NOTE` C4 bei 262 Hz. Die Engine
 * weist eine Note ausserhalb ab, statt sie zu klemmen; die Oberfläche
 * schickt deshalb gar nicht erst eine.
 */
export const NOTE_MIN = 0;
export const NOTE_MAX = 127;

/**
 * Die Nummer eines Tastendrucks, geprüft.
 *
 * Sechzehn Bit, wie im Ringbefehl der Engine. Alles andere — `undefined`, ein
 * Bruch, eine Zahl daneben — gibt `null` und heisst „ohne Instanz", also
 * einstimmig.
 */
function tastennummer(instanz) {
  if (!Number.isInteger(instanz) || instanz < 0 || instanz > 0xffff) return null;
  return instanz;
}

/**
 * Drückt eine Taste der Klaviatur.
 *
 * `velocity` ist 1…127. Eine Note ausserhalb des Umfangs wird hier nicht
 * zurechtgebogen — sie geht gar nicht hinaus, und der Aufrufer bekommt `null`.
 */
export function seqNoteAn(id, stimme, note, velocity, instanz, seqDeck = null, silbe = 0) {
  if (note === null || note === undefined || note === '' || typeof note === 'boolean') return null;
  const n = Math.round(note);
  if (!Number.isFinite(n) || n < NOTE_MIN || n > NOTE_MAX) return null;
  const nr = tastennummer(instanz);
  const befehl = {
    type: Befehl.SEQ_NOTE_AN,
    id,
    stimme: stimmwahl(stimme),
    note: n,
    velocity: klemme(Math.round(velocity), 1, 127),
  };
  if (nr !== null) befehl.instanz = nr;
  // Welcher Sequenzer: `a`..`p` trifft den des Decks, sonst der globale. Die Engine
  // kennt das Feld.
  if (seqDeck) befehl.seqDeck = String(seqDeck).toLowerCase();
  // Welche Silbe seiner Aufnahme Kokytos auf diesem Ton singt, ab 1; ohne sie entscheidet das Gerät.
  if (silbe >= 1 && silbe <= 64) befehl.silbe = Math.round(silbe);
  return befehl;
}

/**
 * Lässt die Taste wieder los.
 *
 * `note` und `instanz` benennen genau den Tastendruck, der beendet werden
 * soll. Sie gehen nur zusammen hinaus: Die Engine weist ein halbes Paar ab,
 * weil sie sonst still eine fremde Stimme beendete.
 */
export function seqNoteAus(id, stimme, note, instanz, seqDeck = null) {
  const befehl = { type: Befehl.SEQ_NOTE_AUS, id, stimme: stimmwahl(stimme) };
  const n = Math.round(note);
  const nr = tastennummer(instanz);
  if (note !== null && note !== undefined && note !== '' && typeof note !== 'boolean'
    && nr !== null && Number.isFinite(n) && n >= NOTE_MIN && n <= NOTE_MAX) {
    befehl.note = n;
    befehl.instanz = nr;
  }
  if (seqDeck) befehl.seqDeck = String(seqDeck).toLowerCase();
  return befehl;
}

/**
 * Die Raster der freien Aufnahme.
 *
 * Der Zeitstempel einer gespielten Note ist um 10–20 ms ungenau, und ein
 * Sechzehntel dauert bei 128 BPM 117 ms — feiner als 1/16 speicherte hauptsächlich
 * diesen Messfehler.
 */
export const SEQ_RASTER = ['1/16', '1/8'];

/**
 * Schaltet die freie Aufnahme an oder aus.
 *
 * Solange sie an ist, schreibt die Engine jede gespielte Note zusätzlich
 * als gewöhnlichen Schritt ins Muster — auf den nächstliegenden Schritt des
 * Rasters. Der Zustand gilt je Verbindung: Ein Neuladen der Seite schaltet
 * sie ab.
 */
export function seqAufnahme(id, an, raster = '1/16') {
  if (!an) return { type: Befehl.SEQ_AUFNAHME, id, an: false };
  if (!SEQ_RASTER.includes(raster)) return null;
  return { type: Befehl.SEQ_AUFNAHME, id, an: true, raster };
}

/**
 * Welche Regler ein Klang hat, mit ihren Grenzen.
 *
 * Hoechstens vier Regler je Klangart. Vorlagen stellen dieselben Werte ein.
 */
export const KLANG_REGLER = {
  sub: [
    { wert: 'tiefe', platz: 0, name: 'Tiefe', min: 0.05, max: 2, einheit: 's' },
    { wert: 'oktave', platz: 1, name: 'Oktave', min: 0, max: 1, einheit: '' },
  ],
  acid: [
    { wert: 'hoehe', platz: 2, name: 'Höhe', min: 0, max: 8, einheit: '' },
    { wert: 'abfall', platz: 3, name: 'Abfall', min: 0.02, max: 2, einheit: 's' },
    { wert: 'guete', platz: 4, name: 'Güte', min: 0.7, max: 8, einheit: '' },
  ],
  epiano: [
    {
      wert: 'verhaeltnis',
      platz: 5,
      name: 'Verhältnis',
      // Die Vorgabe muss hier stehen: Ein frisch gebautes `select` ohne gesetzten Wert
      // steht auf seiner ersten Option — das wäre `2:1`, und ohne Verbindung bliebe es
      // dabei.
      vorgabe: 1,
      // Die Zahl ist m / c (Modulator durch Träger), der Name die
      // gewohnte Schreibweise c : m. `2:1` heisst also 0,5 — dieselben
      // fünf Werte wie `VERHAELTNISSE` in `sequenzer/fm.rs`.
      stufen: [
        { wert: 0.5, name: '2:1' },
        { wert: 2 / 3, name: '3:2' },
        { wert: 1, name: '1:1' },
        { wert: 2, name: '1:2' },
        { wert: 3, name: '1:3' },
      ],
    },
    { wert: 'anschlag', platz: 6, name: 'Anschlag\u2060', min: 0, max: 12, einheit: '' },
    { wert: 'abklingen', platz: 7, name: 'Abklingen', min: 0.01, max: 1, einheit: 's' },
  ],
  // Pad und Lead teilen sich dieselben drei Regler: Sie sind derselbe
  // Sägezahnstapel und unterscheiden sich nur im Anstieg, und der ist fest. Zwei
  // Sätze wären hier gar nicht möglich — der Spiegel führt einen Platz je Regler
  // über alle Klangarten.
  pad: [
    {
      wert: 'stimmen',
      platz: 8,
      name: 'Stimmen',
      vorgabe: 7,
      stufen: [
        { wert: 3, name: '3' },
        { wert: 5, name: '5' },
        { wert: 7, name: '7' },
      ],
    },
    { wert: 'spreizung', platz: 9, name: 'Spreizung', min: 0, max: 1, einheit: '' },
    { wert: 'ausklang', platz: 10, name: 'Ausklang', min: 0.05, max: 3, einheit: 's' },
  ],
  // Die gezupfte Saite. Zwei Regler, beide stufenlos: Sie haben keine endliche Menge
  // gültiger Werte, also wäre eine Liste hier falsch herum.
  pluck: [
    { wert: 'daempfung', platz: 11, name: 'Dämpfung', min: 0.1, max: 4, einheit: 's' },
    { wert: 'haerte', platz: 12, name: 'Härte', min: 0, max: 1, einheit: '' },
  ],
};

// Der Lead ist derselbe Stapel — und bekommt darum wörtlich dieselbe Liste,
// nicht eine zweite Kopie davon. Ein zweiter Satz Zahlen liefe beim ersten
// Nachziehen auseinander.
KLANG_REGLER.lead = KLANG_REGLER.pad;

// Slots 0..12 bleiben unveraendert; neue Werte stehen hinten im Statusfeld.
const DRUM_SOUND_CONTROLS = [
  { wert: 'ton', platz: 13, name: 'Tonhöhe', min: -12, max: 12, vorgabe: 0, einheit: 'HT' },
  { wert: 'dauer', platz: 14, name: 'Länge', min: 0.25, max: 4, vorgabe: 1, einheit: '×' },
  { wert: 'druck', platz: 15, name: 'Druck', min: 0, max: 1, vorgabe: 0, einheit: '' },
];
for (const kind of ['kick', 'snare', 'hihat', 'clap', 'tom', 'rim', 'cowbell', 'metalhat', 'noise']) {
  KLANG_REGLER[kind] = DRUM_SOUND_CONTROLS;
}
// Der Bass ignoriert `ton`; seine Noten kommen weiterhin aus dem Muster.
KLANG_REGLER.bass = DRUM_SOUND_CONTROLS.filter((r) => r.wert !== 'ton');

/**
 * Stellt einen Regler des Klangs auf einer Spur.
 *
 * `wert` ist der fertige Wert in der Einheit des Reglers, nicht die
 * Reglerstellung: Die Kennlinie ist hier die Identität, und die Grenzen
 * kennt das Instrument.
 */
export function seqKlangParam(id, stimme, param, wert) {
  return {
    type: Befehl.SEQ_KLANG_PARAM,
    id,
    stimme: stimmwahl(stimme),
    param,
    wert: Number(wert),
  };
}

/**
 * Welcher Klang von Haus aus auf Spur `nr` liegt.
 *
 * Warum die Oberflaeche sie kennen muss, statt sie abzuwarten: Ein `select` ohne
 * gesetzten Wert steht auf seiner ersten Option, und die heisst „Kick".
 */
export function klangVorgabe(nr) {
  return ['kick', 'snare', 'hihat', 'bass'][nr] ?? 'stumm';
}

/**
 * Legt einen Klang auf eine Spur.
 *
 * Ein unbekannter Name wird von der Engine abgewiesen, nicht still zu
 * `stumm` gebogen — deshalb schickt diese Funktion nur, was in
 * [`KLANGARTEN`] steht, und faellt sonst auf `stumm` zurueck, statt eine
 * Absage zu provozieren, die niemand liest. Optionale `werte` werden
 * zusammen mit der Klangart atomar angewandt.
 * @param {number} id
 * @param {string|number} stimme
 * @param {string} klang
 * @param {{param: string, wert: number}[]} [werte]
 */
export function seqKlang(id, stimme, klang, werte) {
  const gueltig = KLANGARTEN.some((k) => k.wert === klang);
  const command = {
    type: Befehl.SEQ_KLANG,
    id,
    stimme: stimmwahl(stimme),
    klang: gueltig ? klang : 'stumm',
  };
  if (werte !== undefined) command.werte = werte.map(({ param, wert }) => ({ param, wert }));
  return command;
}

/**
 * Fragt die ganze Klangpalette ab.
 *
 * Einmal beim Aufbau und nicht im Statusbericht: Die Tafel steht in der
 * Engine und aendert sich nur mit ihr.
 */
export function seqPresets(id) {
  return { type: Befehl.SEQ_PRESETS, id };
}

/**
 * Legt ein benanntes Preset auf eine Spur.
 *
 * `makros` ist der optionale Satz von fuenf Zahlen 0…1 in der Reihenfolge, die
 * `seqPresets` als `makroNamen` meldet. Fehlt er, gelten die Werte des Presets.
 */
export function seqPreset(id, stimme, preset, makros) {
  const command = {
    type: Befehl.SEQ_PRESET,
    id,
    stimme: stimmwahl(stimme),
    preset: String(preset),
  };
  if (Array.isArray(makros) && makros.length === 5
    && makros.every((w) => Number.isFinite(w))) {
    command.makros = makros.map(Number);
  }
  return command;
}

/**
 * Setzt die Choke-Gruppe einer Stimme, 0 bis `CHOKE_GRUPPEN`.
 *
 * 0 heisst „keine Gruppe" und ist die Vorgabe. Zwei Stimmen in derselben
 * Gruppe schneiden einander ab — die geschlossene HiHat stoppt die offene.
 */
export function seqChoke(id, stimme, gruppe) {
  return {
    type: Befehl.SEQ_CHOKE,
    id,
    stimme: stimmwahl(stimme),
    gruppe: klemme(Math.round(gruppe), 0, CHOKE_GRUPPEN),
  };
}

/**
 * Setzt ein EQ-Band im Kanalzug einer Stimme.
 *
 * `wert` ist die Reglerstellung 0…1, 0,5 ist neutral — dieselbe Skala und
 * dieselbe Kennlinie wie `setEq` am Deck. Mit `isolator: true` erreicht der
 * untere Anschlag die exakte Null; das ist das echte Kill.
 */
export function seqVoiceEq(id, stimme, band, wert, isolator = true) {
  return {
    type: Befehl.SEQ_VOICE_EQ,
    id,
    stimme: stimmwahl(stimme),
    band,
    wert: klemme(wert, 0, 1),
    isolator: Boolean(isolator),
  };
}

/**
 * Wie viel eine Stimme in das Effektpaar der Stimmen schickt.
 *
 * Vorgabe 0 — und stehen alle acht auf null, wird das Paar im Callback
 * uebersprungen. Der Send greift nach Kanalzug und Fader der Stimme ab; wer sie
 * leiser zieht, will das auch im Hall haben.
 */
export function seqVoiceSend(id, stimme, send) {
  return {
    type: Befehl.SEQ_VOICE_SEND,
    id,
    stimme: stimmwahl(stimme),
    send: klemme(send, 0, 1),
  };
}

/**
 * Stellt das eine Effektpaar der Stimmen.
 *
 * Dieselben Felder wie `setEffekt` am Master — ohne `send` (den tragen die
 * acht Stimmen-Sends) und ohne `bpm`: Der Sequenzer hat genau ein Tempo, und
 * die Engine rechnet die Echozeit selbst daraus. Dieselbe Regel wie bei
 * `setKanalEffekt`.
 */
export function seqFx(id, { typ, beats, laenge, daempfung }) {
  return {
    type: Befehl.SEQ_FX,
    id,
    typ: typ === 'hall' ? 'hall' : 'echo',
    beats: klemme(beats, 0, 8),
    laenge: klemme(laenge, 0, 20),
    daempfung: klemme(daempfung, 0, 1),
  };
}

/**
 * Was ein Griff an „Echo“ oder „Hall“ des Stimmenpaars ändert. Die Länge meint je Art etwas anderes: beim Echo Sekunden, beim Hall
 * die Raumgröße von 0 bis 1. Wechselt die Art, gilt darum ihre eigene Vorgabe; die 2,0 eines Echos wären als Raum der größte. Der
 * Griff an die gewählte Art lässt alles stehen.
 */
export const seqFxArt = (stand, typ) => (typ === stand.typ ? { typ } : { typ, laenge: typ === 'hall' ? 0.6 : 2 });

/**
 * Setzt Filterstellung, Guete und wahlweise die Art im Kanalzug einer Stimme.
 *
 * `stellung` laeuft von −1 (Tiefpass zu) ueber 0 (neutral) bis +1 (Hochpass
 * zu). Fehlt `typ`, bleibt die Art, wie sie ist.
 */
export function seqVoiceFilter(id, stimme, stellung, guete, typ) {
  const b = {
    type: Befehl.SEQ_VOICE_FILTER,
    id,
    stimme: stimmwahl(stimme),
    stellung: klemme(stellung, -1, 1),
    guete: klemme(guete, 0.5, 4),
  };
  if (typ) {
    b.typ = typ;
  }
  return b;
}

/**
 * Die vier Spielweisen einer Stimme — Wert und Beschriftung.
 *
 * `poly` ist die Vorgabe: Jeder Anschlag bekommt eine eigene Stimme. Die
 * Reihenfolge ist die des Auswahlfelds.
 */
export const SPIELWEISEN = [
  { wert: 'poly', name: 'poly', satz: 'Jeder Anschlag bekommt eine eigene Stimme.' },
  { wert: 'mono', name: 'mono', satz: 'Ein neuer Anschlag blendet den vorigen aus.' },
  { wert: 'legato', name: 'legato', satz: 'Weiche Übergabe ohne Tonhöhenfahrt.' },
  { wert: 'glide', name: 'glide', satz: 'Die Tonhöhe fährt zum neuen Ton hinüber.' },
];

/**
 * Setzt Spielweise und wahlweise den Halt einer Stimme.
 *
 * Ein unbekannter Modus wird von der Engine abgewiesen — deshalb faellt
 * diese Funktion auf `poly` zurueck, statt eine Absage zu provozieren, die
 * niemand liest. Dieselbe Bauart wie bei [`seqKlang`].
 *
 * @param {number} id
 * @param {string|number} stimme
 * @param {string} modus `poly`, `mono`, `legato` oder `glide`
 * @param {{sustain?: boolean, seqDeck?: string|null}} [wahl]
 */
export function seqSpielweise(id, stimme, modus, wahl = {}) {
  const gueltig = SPIELWEISEN.some((m) => m.wert === modus);
  const command = {
    type: Befehl.SEQ_SPIELWEISE,
    id,
    stimme: stimmwahl(stimme),
    modus: gueltig ? modus : 'poly',
    seqDeck: wahl.seqDeck ?? null,
  };
  if (wahl.sustain !== undefined) command.sustain = Boolean(wahl.sustain);
  return command;
}

/**
 * Haengt ein gespeichertes Projekt als samplegenaue Zeitlinie an.
 *
 * `projekt` ist der Name im Projektordner, derselbe, den `GET /projekte`
 * auflistet. `seqDeck` waehlt die Adresse; `null` ist die globale
 * Zeitlinie.
 *
 * @param {number} id
 * @param {string} projekt `muster` (Kennung) und `kette`: was klingen soll, bevor die Datei es sagt. Die Engine merkt sich die Wahl, bis die
 *   Tat `musterWahl` sie in die Datei geschrieben hat; ein Musterwechsel wartet darum auf kein Schreiben.
 * @param {{seqDeck?: string|null, abTakt?: number|null, klangLaden?: boolean, spielen?: boolean, nahtlos?: boolean, muster?: string|null, kette?: boolean|null}} [wahl]
 */
export function seqZeitlinieAktivieren(id, projekt, wahl = {}) {
  const command = {
    type: Befehl.SEQ_ZEITLINIE_AKTIVIEREN,
    id,
    projekt: String(projekt),
    seqDeck: wahl.seqDeck ?? null,
  };
  if (Number.isFinite(wahl.abTakt)) command.abTakt = Math.max(0, wahl.abTakt);
  if (wahl.klangLaden !== undefined) command.klangLaden = Boolean(wahl.klangLaden);
  if (wahl.spielen !== undefined) command.spielen = Boolean(wahl.spielen);
  if (wahl.nahtlos) command.nahtlos = true;
  // Der Nachfolger wartet auf die nächste volle Zahl von Takten und beginnt dort von vorn.
  if (wahl.nahtlos && wahl.wechselTakte > 0) command.wechselTakte = wahl.wechselTakte;
  if (typeof wahl.muster === 'string') command.muster = wahl.muster;
  if (typeof wahl.kette === 'boolean') command.kette = wahl.kette;
  // Die Engine plant die Zeitlinie nach jedem Schreiben dieses Projekts selbst nahtlos neu. Ein älterer
  // Stand kennt das Feld nicht und lehnt den Befehl ab; der Aufrufer sendet ihn dann ohne.
  if (wahl.folgen) command.folgen = true;
  // Nur für diesen Plan, nicht für die Datei: der Schwung unter der ziehenden Hand.
  if (wahl.schwung) command.schwung = wahl.schwung;
  // Ebenso ein gebautes Stück, das noch niemand übernommen hat.
  if (wahl.stueck) command.stueck = wahl.stueck;
  return command;
}

/**
 * Gibt die Zeitlinie einer Adresse wieder frei.
 */
export function seqZeitlinieStopp(id, seqDeck = null) {
  return { type: Befehl.SEQ_ZEITLINIE_STOPP, id, seqDeck: seqDeck ?? null };
}

/**
 * Lässt `{von, bis}` der laufenden Zeitlinie kreisen, in Ticks ihres Plans; `null` schaltet den Kreis aus.
 *
 * Er lebt nur im Lauf: keine Datei, keine Revision, kein Rückgängig-Schritt.
 */
export function seqKreis(id, bereich, seqDeck = null) {
  return { type: Befehl.SEQ_KREIS, id, seqDeck: seqDeck ?? null, vonTick: bereich?.von ?? null, bisTick: bereich?.bis ?? null };
}

/**
 * Setzt die Zwei-Punkt-Rampe des bearbeiteten Musters.
 *
 * `wert(t) = von + (bis − von) · clamp((t − start) / laenge, 0, 1)`, mit `t`
 * in Sechzehnteln seit Taktanfang. `von` und `bis` sind normalisiert (0…1);
 * was sie bedeuten, sagt `ziel`.
 */
export function seqAutomation(id, { an, ziel, von, bis, start, laenge }) {
  return {
    type: Befehl.SEQ_AUTOMATION,
    id,
    an: Boolean(an),
    ziel: ziel === 'lautstaerke' ? 'lautstaerke' : 'bassFilter',
    von: klemme(von, 0, 1),
    bis: klemme(bis, 0, 1),
    start: klemme(Math.round(start), 0, SEQ_SCHRITTE - 1),
    laenge: klemme(Math.round(laenge), 1, SEQ_SCHRITTE),
  };
}

/**
 * Stellt den Effekt-Slot am Master.
 *
 * `send` ist zugleich der Schalter: auf 0 gezogen läuft die Fahne aus, statt
 * abzureissen — der „Echo-Out"-Griff, für den der Effekt am Master und nicht
 * am Deck sitzt.
 *
 * `laenge` bedeutet je nach Typ etwas anderes: beim Echo die Nachhallzeit in
 * Sekunden, beim Hall die Raumgrösse 0…1.
 */
export function setEffekt(id, { typ, send, beats, bpm, laenge, daempfung }) {
  return {
    type: Befehl.SET_EFFEKT,
    id,
    typ: typ === 'hall' ? 'hall' : 'echo',
    send: klemme(send, 0, 1),
    beats: klemme(beats, 0, 8),
    bpm: klemme(bpm, 20, 300),
    laenge: klemme(laenge, 0, 20),
    daempfung: klemme(daempfung, 0, 1),
  };
}

/**
 * Stellt den Insert-Slot eines Kanals.
 *
 * Dieselben Felder wie [`setEffekt`] am Master, weil dieselben Bausteine
 * dahinterstehen. Statt `send` heisst der Regler hier `anteil`, und ein `bpm` gibt
 * es nicht: Der Insert nimmt das Tempo seines Decks.
 *
 * @param {number} id
 * @param {string} deck
 */
export function setKanalEffekt(
  id,
  deck,
  { typ, umgangen, anteil, beats, laenge, daempfung },
) {
  return {
    type: Befehl.SET_KANAL_EFFEKT,
    id,
    deck,
    typ: typ === 'hall' ? 'hall' : 'echo',
    umgangen: umgangen !== false,
    anteil: klemme(anteil, 0, 1),
    beats: klemme(beats, 0, 8),
    laenge: klemme(laenge, 0, 20),
    daempfung: klemme(daempfung, 0, 1),
  };
}

/** Die Beat-Werte, die die Zeitwahl anbietet. Dieselben wie im Auswahlfeld. */
export const FX_BEATS = [0.25, 0.5, 1, 2, 4];

/** Die längste Echo-Nachhallzeit in Sekunden. */
export const FX_FAHNE_MAX = 8;

/** Die Anschlagstärke, mit der ein frischer Schritt anfängt. */
export const VELOCITY_VORGABE = 100;

/** Wie viele Muster-Plätze der Sequenzer hält — dieselbe Zahl wie in der Engine. */
export const SEQ_SLOTS = 8;

/** Muss zu `RATCHET_MAX` in sequenzer/mod.rs passen. */
export const RATCHET_MAX = 4;

/** 0 heisst „keine". */
export const CHOKE_GRUPPEN = 4;

export const KETTE_MAX = 16;

/**
 * Setzt die Tonhöhe eines Schritts einer Stimme.
 *
 * `seqNote` setzt weiterhin alle Schritte des Basses auf einmal — das ist
 * der Regler.
 *
 * `stimme` ist freiwillig und heisst ohne Angabe `bass`.
 */
export function seqStepNote(id, schritt, note, stimme = null) {
  const b = {
    type: Befehl.SEQ_STEP_NOTE,
    id,
    schritt: klemme(Math.round(schritt), 0, SEQ_SCHRITTE - 1),
    note: klemme(Math.round(note), SEQ_NOTE_MIN, SEQ_NOTE_MAX),
  };
  if (stimme !== null && stimme !== undefined && stimme !== 'bass') {
    b.stimme = stimmwahl(stimme);
  }
  return b;
}

/**
 * Wählt den Platz, den `seqStep` und `seqClear` bearbeiten.
 *
 * Ändert nicht, was klingt: Man baut das nächste Muster, während das
 * aktuelle läuft.
 */
export function seqSlot(id, slot) {
  return { type: Befehl.SEQ_SLOT, id, slot: klemme(Math.round(slot), 0, SEQ_SLOTS - 1) };
}

/**
 * Setzt ein Kettenglied: welcher Platz, wie oft.
 *
 * `wiederholungen: 0` überspringt das Glied, ohne die Kette umzubauen.
 */
export function seqChainStep(id, index, slot, wiederholungen) {
  return {
    type: Befehl.SEQ_CHAIN_STEP,
    id,
    index: klemme(Math.round(index), 0, KETTE_MAX - 1),
    slot: klemme(Math.round(slot), 0, SEQ_SLOTS - 1),
    wiederholungen: klemme(Math.round(wiederholungen), 0, 64),
  };
}

/** 0 schaltet sie ab. */
export function seqChainLength(id, laenge) {
  return { type: Befehl.SEQ_CHAIN_LENGTH, id, laenge: klemme(Math.round(laenge), 0, KETTE_MAX) };
}

/**
 * Bewertet einen Track mit 0 bis 5 Sternen. 0 heisst unbewertet.
 *
 * Antwort ist die ganze Bibliothek: Die Liste kann sich neu sortieren, und
 * eine Teilantwort müsste die Oberfläche selbst einpflegen — zwei Wahrheiten.
 */
export function libRate(id, pfad, sterne) {
  return { type: Befehl.LIB_RATE, id, pfad, sterne: klemme(Math.round(sterne), 0, 5) };
}

/** Setzt die Farbmarkierung eines Tracks. `null` nimmt sie weg. */
export function libColor(id, pfad, farbe) {
  return { type: Befehl.LIB_COLOR, id, pfad, farbe: farbe || null };
}

/**
 * Eine titelgebundene Marke lesen, setzen, benennen oder löschen.
 *
 * Die Marke gehört dem Titel, nicht dem Deck: `ziel` ist `{ pfad }` oder
 * `{ deck }` („der Titel, der dort liegt“). Die Antwort ist `titelMarken`.
 *
 * @param {number} id
 * @param {{pfad?: string, deck?: string}} ziel
 * @param {'lesen'|'setzen'|'benennen'|'loeschen'} aktion
 * @param {{marke?: number, s?: number, name?: string}} [felder]
 */
export function titelMarke(id, ziel, aktion, felder = {}) {
  const befehl = { type: Befehl.TITEL_MARKE, id, aktion };
  if (ziel.pfad) befehl.pfad = ziel.pfad;
  else if (ziel.deck) befehl.deck = ziel.deck;
  if (Number.isInteger(felder.marke)) befehl.marke = felder.marke;
  if (Number.isFinite(felder.s)) befehl.s = felder.s;
  if (typeof felder.name === 'string') befehl.name = felder.name;
  return befehl;
}

/**
 * Setzt die Schlagworte eines Tracks.
 *
 * Die ganze Liste mit ihrem gelesenen Inhaltsstand; eine parallele Änderung
 * wird von der Engine abgewiesen.
 *
 * @param {number} id
 * @param {string} pfad
 * @param {string[]} tags
 */
export function libTags(id, pfad, tags, erwartet) {
  return { type: Befehl.LIB_TAGS, id, pfad, tags,
    ...(typeof erwartet === 'string' ? { erwartet } : {}) };
}

/**
 * Merkt sich eine Abfrage als Smart-Kiste. Leere Abfrage löscht sie.
 *
 * Eine Smart-Kiste ist eine gespeicherte Frage, keine Liste von Tracks: Sie
 * füllt sich von selbst, sobald neue Stücke dazukommen.
 *
 * @param {number} id
 * @param {string} name
 * @param {string} abfrage
 */
export function libSmart(id, name, abfrage) {
  return { type: Befehl.LIB_SMART, id, name, abfrage };
}

/**
 * Zerlegt eine getippte Schlagwortzeile in einzelne Wörter.
 *
 * Komma oder Leerzeichen trennen: Wer „warmup, vinyl" tippt, meint
 * dasselbe wie „warmup vinyl". Kleingeschrieben und ohne Doppelte — genau
 * wie die Engine es speichert, damit die Anzeige nicht kurz etwas anderes
 * zeigt als das Gespeicherte.
 *
 * @param {string} zeile
 * @returns {string[]}
 */
export function tagsZerlegen(zeile) {
  const raus = [];
  for (const roh of String(zeile || '').split(/[,\s]+/)) {
    const t = roh.trim().toLowerCase();
    if (t && !raus.includes(t)) raus.push(t);
  }
  return raus;
}

/**
 * Die erlaubten Farbmarkierungen — dieselbe Liste wie in der Engine.
 *
 * Sechs Farben kann man unterscheiden, zwanzig nicht.
 */
export const FARBEN = Object.freeze(['rot', 'orange', 'gelb', 'gruen', 'blau', 'violett']);

/**
 * Die anwählbaren Loop-Längen in Beats.
 *
 * Halbe und Viertel sind zum Aufbauen von Spannung da, vier und acht zum
 * Überbrücken. Mehr Auswahl bringt beim Auflegen nichts — man greift blind.
 */
export const LOOP_LAENGEN = Object.freeze([0.25, 0.5, 1, 2, 4, 8]);

/**
 * Legt eine Schleife über eine Anzahl Beats ab der aktuellen Stelle.
 * @param {number} id
 * @param {string} deck
 * @param {number} beats
 */
export function setBeatloop(id, deck, beats) {
  return { type: Befehl.SET_BEATLOOP, id, deck, beats };
}

/**
 * Legt eine Schleife über einen frei gewählten Bereich, in Sekunden.
 *
 * Der Gegenpol zu [`setBeatloop`]. Braucht kein Beatgrid.
 *
 * @param {number} id
 * @param {string} deck
 * @param {number} vonS Sekunden im Track, nicht in der Wiedergabe
 * @param {number} bisS
 * @param {boolean} [imTakt] Die Länge zählt ganze Schläge: Ein laufendes Deck behält seine Lage im Schlag
 */
export function setLoop(id, deck, vonS, bisS, imTakt = false) {
  return { type: Befehl.SET_LOOP, id, deck, vonS, bisS, ...(imTakt ? { imTakt: true } : {}) };
}

/** Optionale Stereo-Glättung an der Naht dieses Decks; der Deckstatus bestätigt sie. */
export function setLoopNaht(id, deck, sanft) {
  if (typeof sanft !== 'boolean') throw new TypeError('Die Loop-Glättung braucht an oder aus.');
  return { type: Befehl.SET_LOOP_NAHT, id, deck, sanft };
}

/** @param {number} id
   @param {string} deck */
export function clearLoop(id, deck) {
  return { type: Befehl.CLEAR_LOOP, id, deck };
}

/** Muss zu `ANZAHL_HOTCUES` in state.rs passen. */
export const ANZAHL_HOTCUES = 8;

/**
 * Die acht Hotcue-Farben, fest und nicht einstellbar.
 *
 * Beim Auflegen erkennt man einen Cue an seiner Farbe, nicht an einer Beschriftung
 * — deshalb müssen sie sich deutlich unterscheiden und immer dieselben sein.
 */
export const HOTCUE_FARBEN = Object.freeze([
  '#c8503f', '#5fa36c', '#5fb0bf', '#c6c657',
  '#5479c4', '#9a63b3', '#d295ae', '#dcd8cc',
]);

/** Relative Leuchtdichte nach WCAG 2.2, Definition „relative luminance". */
function leuchtdichte(farbe) {
  const kanaele = [1, 3, 5].map((i) => {
    const v = parseInt(farbe.slice(i, i + 2), 16) / 255;
    return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * kanaele[0] + 0.7152 * kanaele[1] + 0.0722 * kanaele[2];
}

/**
 * Die Schriftfarbe je Hotcue-Farbe — dunkel oder hell, je nachdem was mehr
 * Kontrast gibt.
 *
 * Abgeleitet statt aufgeschrieben, damit beides nicht auseinanderlaufen kann, wenn
 * eine Farbe sich ändert.
 */
export const HOTCUE_SCHRIFT = Object.freeze(HOTCUE_FARBEN.map((f) => {
  const l = leuchtdichte(f);
  const gegenDunkel = (l + 0.05) / (leuchtdichte('#05070a') + 0.05);
  const gegenHell = (leuchtdichte('#ffffff') + 0.05) / (l + 0.05);
  return gegenDunkel >= gegenHell ? '#05070a' : '#ffffff';
}));

/**
 * Ohne `positionS` an die aktuelle Position des Decks; mit `positionS` an diese Stelle in Sekunden der Quelle — der
 * Weg „Marke → Hotcue“.
 *
 * @param {number} id
 * @param {string} deck
 * @param {number} index
 * @param {number} [positionS]
 */
export function setHotcue(id, deck, index, positionS) {
  return Number.isFinite(positionS)
    ? { type: Befehl.SET_HOTCUE, id, deck, index, positionS }
    : { type: Befehl.SET_HOTCUE, id, deck, index };
}

/** @param {number} id
   @param {string} deck
   @param {number} index */
export function jumpHotcue(id, deck, index) {
  return { type: Befehl.JUMP_HOTCUE, id, deck, index };
}

/** @param {number} id
   @param {string} deck
   @param {number} index */
export function clearHotcue(id, deck, index) {
  return { type: Befehl.CLEAR_HOTCUE, id, deck, index };
}

// ── Mixer ────────────────────────────────────────────────────────────

/** Die grösste Totzone je Seite. Spiegelt `CUT_IN_MAX` in `dsp/xfade.rs`. */
export const CUT_IN_MAX = 0.5;

/**
 * Crossfader-Stellung: −1 ganz auf A, 0 Mitte, +1 ganz auf B.
 *
 * `form` ist die Form der Kurve und darf ganz fehlen. Auch einzelne Felder dürfen
 * fehlen; nur was gesetzt ist, geht über die Leitung.
 *
 * @param {number} id
 * @param {number} position
 * @param {string} kurve
 * @param {{kurveWert?: number|null, cutIn?: number[], hamster?: boolean}} [form]
 */
export function setCrossfader(id, position, kurve, form) {
  const befehl = {
    type: Befehl.SET_CROSSFADER,
    id,
    position: klemme(position, Grenzen.XFADE_MIN, Grenzen.XFADE_MAX),
    kurve,
  };
  if (!form) return befehl;
  if (Number.isFinite(form.kurveWert)) {
    befehl.kurveWert = klemme(form.kurveWert, 0, 1);
  }
  if (Array.isArray(form.cutIn)) {
    befehl.cutIn = [
      klemme(form.cutIn[0] ?? 0, 0, CUT_IN_MAX),
      klemme(form.cutIn[1] ?? 0, 0, CUT_IN_MAX),
    ];
  }
  if (form.hamster) befehl.hamster = true;
  return befehl;
}

/**
 * Summenlautstärke.
 * @param {number} id
 * @param {number} db
 */
export function setMasterGain(id, db) {
  return {
    type: Befehl.SET_MASTER_GAIN,
    id,
    gainDb: klemme(db, Grenzen.MASTER_DB_MIN, Grenzen.MASTER_DB_MAX),
  };
}

/**
 * Das eigene Tempo des Ganzen. Nicht „Master Tempo" — so heisst anderswo der
 * Key-Lock.
 *
 * Ihm folgt der Sequenzer immer, ein Deck nur mit eingeschaltetem {@link
 * setDeckFolgtTempo}.
 *
 * @param {number} id
 * @param {number} bpm Zieltempo in Schlägen je Minute, 0 = aus
 */
export function setTempo(id, bpm) {
  return {
    type: Befehl.SET_TEMPO,
    id,
    bpm: bpm === 0 ? 0 : klemme(bpm, Grenzen.TEMPO_BPM_MIN, Grenzen.TEMPO_BPM_MAX),
  };
}

/**
 * Ob dieses Deck dem Gesamttempo folgt.
 *
 * Vorgabe aus: Wer nichts anfasst, behält sein Deck-Tempo, egal was am
 * Master steht. Einschalten holt ein laufendes Gesamttempo sofort ab.
 *
 * @param {number} id
 * @param {string} deck
 * @param {boolean} an
 */
export function setDeckFolgtTempo(id, deck, an) {
  return { type: Befehl.SET_DECK_FOLGT_TEMPO, id, deck, an: Boolean(an) };
}

/**
 * Ob ein Deck mit diesem Tempo dem Gesamttempo überhaupt folgen kann.
 *
 * Dieselbe Rechnung wie `kopplung_ohne_schalter` in `server/ws.rs`: Ziel geteilt
 * durch Track-Tempo, verglichen mit ±50 %.
 *
 * Ohne laufende Kopplung (`bpmZiel <= 0`) und ohne erkanntes Track-Tempo gibt
 * es nichts zu erklären: Dann ist alles erreichbar, und der Knopf schweigt.
 *
 * @param {number|null} bpmTrack Analysiertes Tempo des Tracks, oder null
 * @param {number} bpmZiel Laufendes Gesamttempo in BPM, 0 = keine Kopplung
 * @returns {{ erreichbar: boolean, faktor: number|null, prozent: number|null }}
 */
export function kopplungErreichbar(bpmTrack, bpmZiel) {
  const ohne = { erreichbar: true, faktor: null, prozent: null };
  if (!Number.isFinite(bpmZiel) || bpmZiel <= 0) return ohne;
  if (!Number.isFinite(bpmTrack) || bpmTrack <= 0) return ohne;
  const faktor = bpmZiel / bpmTrack;
  return {
    erreichbar: faktor >= Grenzen.KOPPLUNG_FAKTOR_MIN && faktor <= Grenzen.KOPPLUNG_FAKTOR_MAX,
    faktor,
    prozent: (faktor - 1) * 100,
  };
}

/**
 * Stellt ein, wie viele Kanäle mitlaufen.
 *
 * Wird die Zahl kleiner, entlädt die Engine die wegfallenden Kanäle —
 * ihre Tracks, Wellenformen, Hotcues und Beatgrids sind danach weg. Das ist
 * Absicht und kein Nebeneffekt: Ein Deck, das niemand mehr sieht, soll nicht
 * im Hintergrund weiterspielen.
 *
 * @param {number} id
 * @param {number} anzahl
 */
export function setKanaele(id, anzahl) {
  return { type: Befehl.SET_KANAELE, id, anzahl: Math.trunc(anzahl) };
}

/**
 * Die drei Crossfader-Seiten. Spiegelt `XfadeSeite` in protocol.rs.
 *
 * `DURCH` ist keine dritte Seite, sondern die Abwesenheit einer: Der Kanal läuft
 * immer voll, egal wo der Fader steht.
 */
export const XfadeSeite = Object.freeze({
  A: 'a',
  B: 'b',
  DURCH: 'durch',
});

/**
 * Legt einen Kanal auf eine Crossfader-Seite.
 *
 * Ohne das beträfe der Crossfader nur Deck A und Deck B.
 *
 * @param {number} id
 * @param {string} deck
 * @param {string} seite
 */
export function setXfadeSeite(id, deck, seite) {
  return { type: Befehl.SET_XFADE_SEITE, id, deck, seite };
}

/**
 * Gleicht den Sequenzer an ein Deck an — Tempo und Schlag.
 *
 * Einmalig, kein Dauerzustand: Sequenzer und Deck hängen an derselben
 * Geräte-Uhr, also bleibt es stehen, sobald es einmal stimmt. Ändert sich
 * der Pitch des Decks, gleicht man neu an.
 *
 * @param {number} id
 * @param {string} deck
 */
export function seqAngleichen(id, deck) {
  return { type: Befehl.SEQ_ANGLEICHEN, id, deck };
}

/**
 * Quittiert die gehaltenen Spitzen aller Pegelanzeigen.
 * @param {number} id
 */
export function resetPeaks(id) {
  return { type: Befehl.RESET_PEAKS, id };
}

// ── Testton ──────────────────────────────────────────────────────────

/**
 * @param {number} id
 * @param {number} hz
 */
export function setFreq(id, hz) {
  return { type: Befehl.SET_FREQ, id, hz: klemme(hz, Grenzen.HZ_MIN, Grenzen.HZ_MAX) };
}

/**
 * @param {number} id
 * @param {number} db
 */
export function setGain(id, db) {
  return {
    type: Befehl.SET_GAIN,
    id,
    gainDb: klemme(db, Grenzen.GAIN_DB_MIN, Grenzen.GAIN_DB_MAX),
  };
}

/**
 * @param {number} wert
 * @param {number} min
 * @param {number} max
 * @returns {number}
 */
function klemme(wert, min, max) {
  return Math.min(max, Math.max(min, wert));
}

/**
 * Prüft, ob eine empfangene Nachricht überhaupt die Form eines Ereignisses hat.
 * Die Oberfläche rät nie — was sie nicht versteht, zeigt sie als Fehler an.
 * @param {unknown} nachricht
 * @returns {boolean}
 */
export function istEreignis(nachricht) {
  return (
    typeof nachricht === 'object' &&
    nachricht !== null &&
    typeof (/** @type {{type?: unknown}} */ (nachricht).type) === 'string'
  );
}

// -- Was eine Fehlerart bedeutet, und was daraufhin zu tun ist.

/** Die fuenf Fehlerarten der Engine, so wie sie auf der Leitung heissen. */
export const Fehlercode = Object.freeze({
  /** Kein gueltiges JSON, kein bekannter Befehl, Wert ausserhalb des Bereichs. */
  BAD_REQUEST: 'badRequest',
  KEIN_AUDIO: 'keinAudio',
  KEIN_EINGANG: 'keinEingang',
  UEBERLASTET: 'ueberlastet',
  /** Die Datei liess sich nicht laden. */
  LADE_FEHLER: 'ladeFehler',
  PLATTE_VOLL: 'platteVoll',
  /**
   * Nur bei `loadTrack`: Wer waehrend des Ladens entlaedt, die Kanalzahl verkleinert
   * oder einen anderen Track auf dasselbe Deck zieht, hat die neuere Absicht.
   */
  VERWORFEN: 'verworfen',
});

/**
 * Sagt, was eine Fehlerart bedeutet und was daraufhin zu tun ist.
 *
 * `rat` wird an die Meldung der Engine angehaengt (sie faengt darum mit
 * einem Gedankenstrich an), `tun` benennt die Handlung:
 *
 * - `geraetewahl` — die Einstellungsseite an der Kachel der Hauptausgabe oeffnen.
 *
 * @param {string|undefined} code
 * @returns {{ rat: string, tun: 'geraetewahl'|'wiederholen'|'protokollieren'|'deck'|'nichts' }}
 */
export function fehlerHandlung(code) {
  switch (code) {
    case Fehlercode.KEIN_AUDIO:
      return {
        rat: ' — es läuft keine Audio-Ausgabe. In den Einstellungen unter „Audio" ein Gerät wählen.',
        tun: 'geraetewahl',
      };
    case Fehlercode.KEIN_EINGANG:
      // Kein Weg und keine Handlung. Der Zusatz sagt nur: Die Musik läuft weiter.
      return {
        rat: ' — die Ausgabe läuft weiter, nur der Eingang blieb aus.',
        tun: 'nichts',
      };
    case Fehlercode.UEBERLASTET:
      return {
        rat: ' — die Engine kam kurz nicht nach. Der Befehl wird einmal wiederholt.',
        tun: 'wiederholen',
      };
    case Fehlercode.BAD_REQUEST:
      return {
        rat: ' — die Engine hat den Befehl abgelehnt. Einzelheiten stehen in der Browserkonsole.',
        tun: 'protokollieren',
      };
    case Fehlercode.LADE_FEHLER:
      // Kein Zusatz hinter dem Satz — er ist ein ganzer. Zu tun ist die Anzeige am Deck.
      return { rat: '', tun: 'deck' };
    default:
      return { rat: '', tun: 'nichts' };
  }
}

/** Gespeicherte Pulte: ausschließlich die Engine verwaltet Namen und Dateien. */
export function pultListe(id) {
  return { type: 'pultListe', id };
}

/** Ein vorhandener Name wird nur bei bewusstem Ersetzen überschrieben. */
export function pultSichern(id, name, ueberschreiben = false) {
  return { type: 'pultSichern', id, name, ueberschreiben: ueberschreiben === true };
}

/** Lädt die Mischung, ohne Tracks, Positionen oder Muster zu ersetzen. */
export function pultLaden(id, name) {
  return { type: 'pultLaden', id, name };
}

/** Wählt das Startpult: `null` nimmt die Wahl heraus. Lädt nichts — erst der nächste Start der Engine. */
export function pultStartSetzen(id, name) {
  return { type: 'pultStartSetzen', id, name: name ?? null };
}

/** Mono nur auf dem Hauptgerät; echte Rückmeldung in status.audio.monoVorschau. */
export function setMonoVorschau(id, an) { return { type: Befehl.SET_MONO_VORSCHAU, id, an: an === true }; }

/** Frames und Blenden beziehen sich auf die unveränderte Originalquelle. */
export function seqClipAusschnitt(id, stimme, pfad, ausschnitt, seqDeck = null, quellenFassung = null) {
  return { type: "seqClipAusschnitt", id, stimme, pfad, ausschnitt, seqDeck,
    ...(quellenFassung ? { quellenFassung } : {}) };
}

/** Uebernimmt mehrere Originalausschnitte als einen atomaren Sampler-Stapel. */
export function seqClipStapel(id, clips, seqDeck = null, rueckwegId = null) {
  if (!Array.isArray(clips) || clips.length < 1 || clips.length > SEQ_MAX_STIMMEN) {
    throw new Error(`Ein Clipstapel braucht 1 bis ${SEQ_MAX_STIMMEN} Ausschnitte.`);
  }
  if (clips.some(z => typeof z?.quellenFassung !== 'string' || !z.quellenFassung.trim())) {
    throw new Error('Jeder Ausschnitt braucht eine bestaetigte Quellenfassung.');
  }
  if (rueckwegId !== null && (typeof rueckwegId !== 'string' || !/^[0-9a-fA-F]{32}$/.test(rueckwegId))) {
    throw new Error('Die Rueckweg-Kennung muss aus genau 32 Hexzeichen bestehen.');
  }
  const befehl = {
    type: 'seqClipStapel',
    id,
    clips: clips.map(z => ({
      stimme: stimmwahl(z.stimme),
      pfad: z.pfad,
      ausschnitt: z.ausschnitt,
      quellenFassung: z.quellenFassung,
    })),
  };
  if (seqDeck) befehl.seqDeck = seqDeck;
  if (rueckwegId !== null) befehl.rueckwegId = rueckwegId;
  return befehl;
}

/** Fordert die einmalige Wiederherstellung der Pads des letzten Stapels an. */
export function seqClipStapelZurueck(id, rueckwegId, seqDeck = null) {
  if (typeof rueckwegId !== 'string' || !/^[0-9a-fA-F]{32}$/.test(rueckwegId)) {
    throw new Error('Die Rueckweg-Kennung muss aus genau 32 Hexzeichen bestehen.');
  }
  const befehl = { type: 'seqClipStapelZurueck', id, rueckwegId };
  if (seqDeck) befehl.seqDeck = seqDeck;
  return befehl;
}

/** Liest ausschließlich eine bestätigte Queueannahme aus einer Engineantwort. */
export function schnittAnnahmeAus(ereignis) {
  if (ereignis?.type !== Ereignis.SCHNITT_BEREIT && ereignis?.type !== Ereignis.OK) return null;
  const a = ereignis.annahme;
  if (!a || !['streamGeneration', 'nummer', 'ladeGeneration', 'epoche'].every(k => Number.isSafeInteger(a[k]) && a[k] > 0)) return null;
  return { streamGeneration:a.streamGeneration, nummer:a.nummer, ladeGeneration:a.ladeGeneration, epoche:a.epoche };
}

/**
 * Queueannahme gibt die Bedienung frei; Anwendung und gelesene PCM brauchen den
 * exakten Status derselben Streamgeneration. Ein jüngeres Ticket ersetzt keinen
 * Beleg für ein älteres. Fehlende Felder bleiben unbestätigt.
 */
export function schnittQuittierungsstand(annahme, bericht, streamGeneration) {
  const a = schnittAnnahmeAus({type:Ereignis.OK, annahme});
  const b = schnittAnnahmeAus({type:Ereignis.OK, annahme:bericht?.annahme});
  const bereit = Boolean(a);
  const gleicherAuftrag = Boolean(a && b && ['streamGeneration', 'nummer', 'ladeGeneration', 'epoche'].every(k => a[k] === b[k]));
  const steuerung = Boolean(gleicherAuftrag && Number.isSafeInteger(streamGeneration) && streamGeneration > 0 && a.streamGeneration === streamGeneration && bericht?.befehlNummer === a.nummer);
  const pcm = Boolean(steuerung && bericht?.pcmEpoche === a.epoche);
  const stand = Boolean(steuerung && !pcm && bericht?.laeuft === false && bericht?.epoche === a.epoche);
  return { bereit, steuerung, pcm, stand, phase:pcm ? 'pcm' : stand ? 'stand' : steuerung ? 'steuerung' : bereit ? 'vorbereitet' : 'unbestaetigt' };
}
