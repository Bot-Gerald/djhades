// Regelquelle: Wer stellt einen Regler gerade, und woher weiß die Oberfläche es.
//
// Reine Rechnung auf dem Stand, den der Signalweg ohnehin hält (`signalAuftraege().bild().stand`):
// kein DOM, kein Timer, kein Senden, keine zusätzliche Verbindung.
import { DECK_KUERZEL } from './protocol.js';

/** Die Zeilen des Blocks in fester Reihenfolge. */
export const REGELQUELL_ZEILEN = Object.freeze(['tempo', 'keylock', 'crossfader', 'rampe', 'schnitt']);

/**
 * Was der Statusbericht heute nicht sagt — und die Anzeige deshalb nicht wissen kann. Ohne diese Sätze
 * läse sich „Hand“ als „sonst schreibt niemand“.
 */
export const REGELQUELL_BLINDE_FLECKEN = Object.freeze([
  'Automation der Schnittseite auf Kanalfader und Send: Die Engine meldet nicht, ob sie gerade schreibt.',
  'Den Modus Read, Touch, Latch oder Write: Er steht im Projekt, nicht im Statusbericht. Die Bahn im Schnitt zeigt ihn.',
]);

/**
 * Wie weit das Gesamttempo und das klingende Tempo auseinanderliegen dürfen, damit das Deck noch als
 * „folgt“ gilt. Der Faktor kommt als f32 aus dem Callback; 0,1 BPM ist die Anzeigestelle des Pults.
 */
const TOLERANZ_BPM = 0.1;

/** Wie viele Spuren der Schnittfläche die Zeile nennt, bevor sie „+N weitere“ sagt. */
const SPUREN_GENANNT = 4;

// Die Formatierer einmal bauen: Der Bericht kommt zehnmal je Sekunde, `toLocaleString` baut bei jedem Aufruf neu.
const FORMAT = [0, 1, 2].map((n) => new Intl.NumberFormat('de-DE', { maximumFractionDigits: n, minimumFractionDigits: n }));
const zahl = (x, stellen = 1) => (Number.isFinite(x) ? FORMAT[stellen].format(x) : '—');
const mitVorzeichen = (x, stellen = 1) => (Number.isFinite(x) ? (x > 0 ? '+' : '') + zahl(x, stellen) : '—');
const prozent = (x) => (Number.isFinite(x) ? zahl(x * 100, 0) + ' %' : '—');
const istBool = (x) => typeof x === 'boolean';
const ganz = (x, von, bis) => Number.isInteger(x) && x >= von && x <= bis;

/**
 * Eine Zeile des Blocks. `wort` nennt die Quelle, `text` die Wirkung, `grund` den Satz, warum ein
 * Handgriff hier nicht dauerhaft gilt (leer, wo er dauerhaft gilt). `beleg` ist ehrlich: Alles, was
 * dieses Modul zeigt, ist ein gemeldeter Stand — oder unbekannt.
 */
function zeile(id, titel, quelle, wort, text, grund = '') {
  return { id, titel, quelle, wort, text, grund, beleg: quelle === 'unbekannt' ? 'unbekannt' : 'gemeldet' };
}
const unbekannt = (id, titel, warum) => zeile(id, titel, 'unbekannt', 'unbekannt', warum);

// ── Tempo ─────────────────────────────────────────────────────────────────

/**
 * Tempo und Pitch eines Decks: Hand, Gesamttempo oder Sync-Halten.
 *
 * Gesamttempo zählt als Schreiber nur, wenn das Deck es verlangt (`folgtTempo`), die Kopplung läuft
 * (`mischung.tempoBpm > 0`) und das klingende Tempo (`effektiveBpm`, Callback-Telemetrie) dazu passt —
 * ein Schalter allein ist ein Wunsch, kein Schreiber. Ohne Beatgrid (`effektiveBpm` fehlt) folgt das
 * Deck der Kopplung nicht (`Kopplung::Aussen`, ws.rs).
 */
function tempo(d, decks, m) {
  const titel = 'Tempo';
  if (!d) return unbekannt('tempo', titel, 'kein gültiger Audiostatus für dieses Deck');
  if (!(istBool(d.folgtTempo) && istBool(d.syncDauer) && istBool(d.syncMaster) && Number.isFinite(d.pitchProzent))) {
    return unbekannt('tempo', titel, 'der Bericht nennt Folgen und Sync für dieses Deck nicht');
  }
  const klingt = Number.isFinite(d.effektiveBpm) ? d.effektiveBpm : null;
  const wunsch = d.pitchProzent;
  const grenze = d.pitchGrenze?.begrenzt === true && Number.isFinite(d.pitchGrenze.maxProzent)
    ? d.pitchGrenze.maxProzent : null;
  const quellen = [];
  // Drei Gruppen in fester Reihenfolge: womit die Quelle bindet, was klingt, was sonst zu wissen ist.
  const bezug = [];
  const zusatz = [];
  const gruende = [];

  // Gesamttempo.
  if (d.folgtTempo) {
    if (!Number.isFinite(m?.tempoBpm)) {
      return unbekannt('tempo', titel, 'das Gesamttempo ist noch nicht gemeldet');
    }
    const ziel = m.tempoBpm;
    if (ziel <= 0) {
      zusatz.push('„Gesamt“ ist an, die Kopplung ist aus');
    } else if (klingt === null) {
      zusatz.push(`Gesamttempo ${zahl(ziel)} BPM erreicht dieses Deck nicht: kein Beatgrid`);
    } else if (Math.abs(klingt - ziel) <= TOLERANZ_BPM) {
      quellen.push('gesamttempo');
      bezug.push(`Ziel ${zahl(ziel)} BPM`);
      gruende.push('Das Gesamttempo stellt dieses Deck bei jeder Änderung des Gesamttempos neu; ein Handgriff am Tempo gilt nur bis dahin.');
    } else {
      zusatz.push(`weicht vom Gesamttempo ${zahl(ziel)} BPM ab`);
      gruende.push('Das Gesamttempo stellt dieses Deck erst wieder, wenn der Gesamttempo-Regler erneut bewegt wird.');
    }
  }

  // Sync.
  const master = decks.find((x) => x?.syncMaster === true && x.deck !== d.deck);
  if (d.syncMaster) zusatz.push('gibt das Tempo für Sync vor');
  if (d.syncDauer) {
    if (master && !(istBool(d.laeuft) && istBool(master.laeuft))) {
      return unbekannt('tempo', titel, 'ob die Decks spielen, ist nicht gemeldet');
    }
    if (!master) {
      zusatz.push('Sync-Halten ist an, es ist aber kein Tempogeber gemeldet');
    } else if (d.phasenfehlerMs === undefined) {
      return unbekannt('tempo', titel, 'der Bericht nennt den Versatz zum Tempogeber nicht');
    } else if (!Number.isFinite(d.phasenfehlerMs)) {
      // Der Wächter hält nur, wo er einen Versatz rechnen kann (`lagen` und `phasenfehler_s`, sync.rs): ein
      // Beatgrid an beiden Decks, Tempi nicht zu weit auseinander. Genau dann meldet der Bericht eine Zahl,
      // sonst `null`.
      zusatz.push('Sync-Halten ist an, greift aber nicht: Der Versatz ist nicht berechenbar (Beatgrid an beiden Decks nötig)');
    } else if (d.laeuft && master.laeuft) {
      quellen.push('sync');
      bezug.push(`hält Tempo und Phase zu Deck ${master.deck.toUpperCase()}`);
      if (Number.isFinite(d.phasenfehlerMs)) zusatz.push(`Versatz ${mitVorzeichen(d.phasenfehlerMs, 0)} ms`);
      gruende.push('Sync holt Tempo und Phase zurück, sobald der Versatz hörbar wird; ein Handgriff am Tempo gilt nur bis dahin.');
    } else {
      zusatz.push('Sync-Halten ist an, greift aber erst, wenn beide Decks spielen');
      gruende.push('Sobald beide Decks spielen, holt Sync Tempo und Phase zurück; ein Handgriff am Tempo gilt dann nur bis dahin.');
    }
  }

  // Das Tempo selbst: klingend, wenn ein Beatgrid es erlaubt; sonst der Prozentwert des Reglers.
  const gespielt = grenze ?? wunsch;
  const klang = klingt !== null ? `klingt ${zahl(klingt)} BPM · ${mitVorzeichen(gespielt)} %` : `${mitVorzeichen(gespielt)} %`;
  if (grenze !== null) zusatz.unshift(`gewünscht ${mitVorzeichen(wunsch)} %, die Quelle erlaubt höchstens ${mitVorzeichen(grenze)} %`);

  const wort = quellen.length === 0 ? 'Hand'
    : quellen.map((q) => ({ gesamttempo: 'Gesamttempo', sync: 'Sync' }[q])).join(' + ');
  return zeile('tempo', titel, quellen.length === 0 ? 'hand' : quellen.join('+'), wort,
    [...bezug, klang, ...zusatz].join(' · '), gruende.join(' '));
}

// ── Key-Lock ──────────────────────────────────────────────────────────────

/** Im Protokoll schreibt genau ein Befehl den Key-Lock (`setKeylock`): Die Quelle ist die Hand. */
function keylock(d) {
  const titel = 'Key-Lock';
  if (!d || !istBool(d.keylock)) return unbekannt('keylock', titel, 'der Bericht nennt den Key-Lock dieses Decks nicht');
  return zeile('keylock', titel, 'hand', 'Hand', d.keylock ? 'Tonhöhe bleibt beim Tempowechsel' : 'Tonhöhe folgt dem Tempo');
}

// ── Crossfader-Zuweisung ──────────────────────────────────────────────────

/** Die Zuweisung schreibt nur `setXfadeSeite` (oder das Laden eines Pults); „durch“ nimmt den Kanal aus dem Crossfader. */
function crossfader(d, m, i) {
  const titel = 'Crossfader';
  const seite = m?.xfadeSeite?.[i];
  if (!d || i < 0 || !['a', 'b', 'durch'].includes(seite)) {
    return unbekannt('crossfader', titel, 'die Zuweisung dieses Kanals ist noch nicht gemeldet');
  }
  if (seite === 'durch') return zeile('crossfader', titel, 'hand', 'Hand', 'Direkt · der Crossfader wirkt nicht auf diesen Kanal');
  const stellung = Number.isFinite(m.crossfader) ? ` (${zahl(m.crossfader, 2)})` : '';
  return zeile('crossfader', titel, 'hand', 'Hand', `${seite === 'a' ? 'A' : 'B'}-Seite · der Crossfader${stellung} wirkt auf diesen Kanal`);
}

// ── Sequenzer-Rampe ───────────────────────────────────────────────────────

const RAMPENZIEL = { lautstaerke: 'Lautstärke', bassFilter: 'Bassfilter' };

/** Ein Sequenzerstatus, dem die Rampe vertraut werden kann. */
function sequenzerGueltig(s) {
  const a = s?.automation;
  return Boolean(a) && istBool(a.an) && Object.hasOwn(RAMPENZIEL, a.ziel)
    && Number.isFinite(a.von) && Number.isFinite(a.bis) && ganz(a.start, 0, 15) && ganz(a.laenge, 0, 16)
    && istBool(s.laeuft) && ganz(s.platz, 0, 7) && ganz(s.klingt, 0, 7);
}

/**
 * Die Rampe des Sequenzers, der diesen Kanal speist: der des Decks (`inhalt: sequenzer`) oder, wenn der
 * globale Sequenzer auf diesen Kanal geht (`mischung.seqZiel`), dessen. Der Bericht nennt die Rampe des
 * bearbeiteten Musters; klingt ein anderes, ist die wirksame Rampe unbekannt.
 */
function rampe(d, m, i, global) {
  const titel = 'Sequenzer-Rampe';
  if (!d || i < 0) return unbekannt('rampe', titel, 'kein gültiger Audiostatus für dieses Deck');
  let s = null;
  let wer = '';
  if (d.inhalt === 'sequenzer') {
    s = d.sequenzer;
    wer = 'dieses Decks';
  } else {
    if (m?.seqZiel === undefined) return unbekannt('rampe', titel, 'ob der Sequenzer diesen Kanal speist, ist noch nicht gemeldet');
    if (m.seqZiel === i) {
      s = global;
      wer = 'des globalen Sequenzers';
    }
  }
  if (d.inhalt !== 'sequenzer' && s === null) return zeile('rampe', titel, 'keine', 'keine', 'dieser Kanal führt keinen Sequenzer');
  if (!sequenzerGueltig(s)) return unbekannt('rampe', titel, 'der Sequenzerstatus ist unvollständig');
  const a = s.automation;
  if (!a.an || a.laenge === 0) return zeile('rampe', titel, 'keine', 'aus', `Rampe ${wer}`);
  const ziel = RAMPENZIEL[a.ziel];
  const verlauf = `${ziel} ${prozent(a.von)} → ${prozent(a.bis)}, ab Schritt ${a.start + 1}, ${a.laenge} Schritte`;
  if (!s.laeuft) return zeile('rampe', titel, 'keine', 'keine', `Rampe ${wer} an (${verlauf}), der Sequenzer steht`);
  if (s.platz !== s.klingt) {
    return unbekannt('rampe', titel, `Rampe am bearbeiteten Muster ${s.platz + 1}; es klingt Muster ${s.klingt + 1}, dessen Rampe der Bericht nicht nennt`);
  }
  return zeile('rampe', titel, 'rampe', 'Rampe', `${verlauf}`,
    'Die Rampe wirkt zusätzlich zum Handwert und wird mit ihm verrechnet; der Handwert gilt nicht allein.');
}

// ── Schnittfläche ─────────────────────────────────────────────────────────

/**
 * Der Modus (Read, Touch, Latch, Write) steht im Projekt, nicht im Bericht; er wird hier nie als
 * Schreiber ausgegeben.
 */
function schnitt(schnittStatus) {
  const titel = 'Schnittfläche';
  if (!schnittStatus) return zeile('schnitt', titel, 'keine', 'keine', 'Fläche nicht im Abspielkopf');
  const liste = Array.isArray(schnittStatus.spuren) ? schnittStatus.spuren : [];
  if (liste.length === 0) return zeile('schnitt', titel, 'keine', 'keine', 'Fläche geladen, ohne gemeldete Pegelfahrt');
  const gueltig = liste.filter((e) => ganz(e?.spur, 0, 255) && (e.schreiber === 'fahrt' || e.schreiber === 'hand'));
  if (gueltig.length === 0) return unbekannt('schnitt', titel, 'die Spurmeldung ist nicht lesbar');
  const wer = new Set(gueltig.map((e) => e.schreiber));
  const quelle = ['fahrt', 'hand'].filter((w) => wer.has(w)).join('+');
  const wort = quelle === 'fahrt' ? 'Fahrt' : quelle === 'hand' ? 'Hand' : 'Fahrt + Hand';
  const genannt = gueltig.slice(0, SPUREN_GENANNT)
    .map((e) => `Spur ${e.spur + 1}: ${e.schreiber === 'hand' ? 'Hand' : 'Fahrt'}`);
  if (gueltig.length > SPUREN_GENANNT) genannt.push(`+${gueltig.length - SPUREN_GENANNT} weitere`);
  const kopf = schnittStatus.laeuft === false ? ' · der Kopf steht' : '';
  return zeile('schnitt', titel, quelle, wort, genannt.join(' · ') + kopf,
    'Eine Pegelfahrt schreibt den Spurpegel. Ein Handgriff gilt dort nur in seiner Strecke: Touch bis zum Loslassen, Latch und Write bis zum Anhalten, Read nie.');
}

/**
 * Die Regelquelle der fünf Zeilen für ein Deck.
 *
 * @param {{deck?: object, decks?: object[], mischung?: object, sequenzer?: object, schnitt?: object}} stand
 *   Der gemeldete Stand. `decks` fehlt, solange kein gültiger Audiostatus vorliegt (nach einem Abriss, einem
 *   Streamwechsel oder vor dem ersten Bericht): Dann ist jede Zeile unbekannt — nie „Hand“.
 * @returns {{id: string, titel: string, quelle: string, wort: string, text: string, grund: string, beleg: string}[]}
 */
export function regelquellen({ deck: d, decks, mischung: m, sequenzer, schnitt: s } = {}) {
  if (!Array.isArray(decks)) {
    const warum = 'kein gültiger Audiostatus';
    return [
      unbekannt('tempo', 'Tempo', warum),
      unbekannt('keylock', 'Key-Lock', warum),
      unbekannt('crossfader', 'Crossfader', warum),
      unbekannt('rampe', 'Sequenzer-Rampe', warum),
      unbekannt('schnitt', 'Schnittfläche', warum),
    ];
  }
  const i = DECK_KUERZEL.indexOf(d?.deck);
  return [
    tempo(d, decks, m),
    keylock(d),
    crossfader(d, m, i),
    rampe(d, m, i, sequenzer),
    schnitt(s),
  ];
}

// ── Schnittseite: der Satz an der Hand ────────────────────────────────────

/**
 * Warum ein Handgriff an der Pegelfahrt einer Spur gilt oder nicht gilt — nach den Regeln, die
 * `schnitt-automation.js` tatsächlich umsetzt (`handGreifen`, `handLoslassen`, `automationHand`): Read
 * nie; sonst eingefroren (der Stem trägt die Fahrt) und ohne Fahrt (nichts zu übernehmen) nie; Touch
 * solange die Hand hält. Der Modus ist ein Dokumentwert; welcher Schreiber gerade klingt, sagt allein der
 * Bericht.
 */
export function automationErklaerung({ modus, eingefroren = false, hatFahrt = true } = {}) {
  if (modus === 'read') return 'Read: Die Fahrt schreibt immer. Ein Handgriff gilt hier nicht.';
  if (eingefroren) return 'Eingefroren: Die Fahrt steckt schon im Stem. Eine Hand wirkt nicht.';
  if (!hatFahrt) return 'Ohne Fahrt gibt es nichts zu übernehmen. Erst eine Fahrt zeichnen.';
  switch (modus) {
    case 'touch': return 'Touch: Die Hand schreibt, solange sie gehalten wird. Danach schreibt wieder die Fahrt.';
    case 'latch': return 'Latch: Die Hand schreibt von der ersten Berührung bis zum Anhalten. Danach schreibt wieder die Fahrt.';
    case 'write': return 'Write: Die Hand schreibt ab dem Start bis zum Anhalten. Danach schreibt wieder die Fahrt.';
    default: return '';
  }
}
