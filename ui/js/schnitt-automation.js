/**
 * Die Automationsbahn und der Freeze-Knopf der Schnittfläche.
 *
 * Die Engine kann beides — sie rechnet Automationswerte (`projekt/automation.rs`),
 * schreibt eine gefahrene Aufzeichnung (`format=automation`) und friert eine Spur
 * ein (`format=freeze`).
 */

import {
  AUTO_KURVEN, AUTO_TICKS_JE_TAKT,
  autoWert, autoRaste, autoKurve, autoWertSauber,
  autoPunktSetzen, autoPunktWeg, autoPunktVerschieben, autoKurveSetzen, autoGrenzen, autoFahrt,
  lesen, spurSchnappschuss,
} from './schnitt-modell.js';
// Reine Entscheidung ohne DOM.
import {
  frostBasisGilt, reiheFuer, beobachteVerlauf, meldeVerlauf, verlaufAus, spurInhaltGleich,
  schnappschussUnterschied, sitzungsTeil, beginneVerlaufFrage, beobachteSitzung,
} from './projekt-zustand.js';
// Der Satz, warum ein Handgriff gilt oder nicht gilt — reine Rechnung, ohne DOM.
import { automationErklaerung } from './regelquelle-modell.js';
// Wohin ein Platz wandert, wenn eine Spur umzieht.
import { spurPlatzNach } from './schnitt-spurfolge.js';
import {
  automationBereich, automationLaneSuchen, automationLaneSchluessel,
  automationZielOptionen, automationLaneKennung, automationAnteil, automationWertAus, automationPfeilWert,
} from './schnitt-automation-ziele.js';
import { rootAudioTrackIds, effekteVonSpur, spurMehrfachGenutzt } from './schnitt-fx-modell.js';
import {
  AUTOMATIONS_RHYTHMUS_FORMEN, automationRhythmusBasisGilt, automationRhythmusErstellen,
  automationRhythmusLesen, automationRhythmusSchluessel,
} from './schnitt-automation-rhythmus.js';

/** Die vier Aufzeichnungsarten, wortgleich mit `AutomationMode` der Engine. */
const MODI = [
  ['read', 'Read'],
  ['touch', 'Touch'],
  ['latch', 'Latch'],
  ['write', 'Write'],
];

/** Der Parameter, den diese Bahn fährt. Ein Wort, das im Dokument steht. */
const PARAMETER = 'spurPegel';

/** Zu ist sie null Pixel — sie fehlt ganz. */
const BAHN_HOEHE = 64;

/** Die Haken aus `schnitt.js`. Ohne sie tut dieses Modul nichts. */
let haken = {};

const spuren = new Map();

/**
 * Die Generation der Bahnen: steigt, wenn die Fläche ein anderes Projekt oder einen neuen Stand
 * übernimmt und alles Gelesene vergessen wird.
 */
let generation = 0;

/** Der zuletzt angefasste Punkt — Ziel der Kurvenwahl. */
let gewaehlt = { spur: -1, index: -1 };

/** Läuft gerade ein Zug an einem Punkt? Dann kein Neubau. */
let zugLaeuft = false;

let rhythmusFokusIntent = 0;
let rhythmusFokusHoerer = false;

/** Der Stand des Bearbeitungsdienstes, zuletzt gemeldet. */
let verlauf = { rueckgaengig: 0, wiederholen: 0 };

/**
 * Auf welchen Renderauftrag ein Einfrieren wartet — samt dem Stand, für den gerendert wird.
 *
 * `start` wird beim Klick gebunden: Projekt, Revision der Datei, Änderungsnummer der
 * Fläche und die Kennung der Spur (nicht ihr Index). `id` ist `null`, solange der Auftrag noch
 * nicht hinausgegangen ist.
 *
 * @type {{spur: number, id: number|null, name: string,
 * start: {name: string, revision: string|null, nr: number, spurId: string}|null}|null}
 */
let frost = null;

function stand(i) {
  if (!spuren.has(i)) {
    spuren.set(i, {
      offen: false, geladen: false, laneId: null, spurId: null,
      // Ob die Klappe im Spurkopf offen ist (nicht die Bahn): ein frisch gebauter `details` ist zu, die Fläche baut sich bei jedem Rollen neu.
      klappeOffen: false,
      modus: 'touch', punkte: [], eingefroren: false, laeuft: false,
      ziel: { spurId: null, parameter: PARAMETER }, editor: null, zielOptionen: [], zielLesen: 0,
      rhythmus: null, rhythmusBusy: false,
      // Ob die Bahn im Dokument eingeschaltet ist (`enabled`); eine neue Bahn ist es.
      aktiv: true,
      generation,
    });
  }
  return spuren.get(i);
}

// ── Die Pegelfahrt für den Klang

/**
 * Was dieses Modul über die Bahnen des offenen Projekts weiss — und für welches Projekt und welche Generation.
 */
let bahnenStand = { name: null, generation: -1, gelesen: false };

/** Das laufende Lesen aller Bahnen — eines je Projekt und Generation (`automationBereit` fragt oft, liest aber einmal). */
let bahnenLauf = null;

/** Die Nummer des jüngsten Lesens: Ein älteres, das später ankommt, setzt nichts (es hielte einen früheren Stand). */
let leseNr = 0;

function melde(satz) {
  haken.melde?.(satz);
}

/** Vergisst alles — gerufen, wenn ein anderes Projekt die Fläche übernimmt. */
export function automationVergessen() {
  spuren.clear();
  // Eine Hand gehört zur Fläche, an der sie griff: Ein anderes Projekt hört sie nicht.
  haende.clear();
  handLetzter.clear();
  transportTake = null;
  gewaehlt = { spur: -1, index: -1 };
  verlauf = { rueckgaengig: 0, wiederholen: 0 };
  frost = null;
  generation += 1;
  // Und die Bahnen des alten Projekts sind kein Wissen mehr über das neue.
  bahnenStand = { name: null, generation: -1, gelesen: false };
  bahnenLauf = null;
}

/** Ist irgendeine Bahn offen? `zeichneSpuren` fragt danach. */
export function automationOffen() {
  for (const s of spuren.values()) if (s.offen) return true;
  return false;
}

/**
 * Läuft gerade ein Zug an einem Punkt — oder hält eine Hand? Dann kein Neubau: Ein Regler, der unter dem Zeiger neu
 * gebaut wird, verliert ihn — und die Hand bliebe hängen.
 */
export function automationZieht() {
  if (zugLaeuft) return true;
  for (const h of haende.values()) if (h.haelt) return true;
  return false;
}

/**
 * Ist diese Spur eingefroren — so weit dieses Modul es weiss?
 *
 * Gelesen wird beim Aufklappen der Klappe und nach jedem Frost. Wer sie nie
 * geöffnet hat, sieht auch keine Schraffur — und das ist richtig, denn eine
 * Schraffur aus einer Vermutung wäre schlimmer als keine.
 */
export function automationEingefroren(i) {
  return spuren.get(i)?.eingefroren === true;
}

/**
 * Rendert gerade der Stem dieser Spur? Für eine zweite Stelle, die den Frost zeigt: Ob eine Spur eingefroren ist, liest
 * sie aus dem Modell der Fläche; nur „es rendert gerade“ weiss allein dieses Modul.
 */
export function automationFrostLaeuft(i) {
  return spuren.get(i)?.laeuft === true || frost?.spur === i;
}

/**
 * Friert eine Spur ein oder taut sie auf — derselbe Weg wie der Knopf in der Klappe „A“ des Spurkopfes, für den
 * Inspektor. Welche der beiden Taten gemeint ist, sagt der Aufrufer aus dem Modell der Fläche.
 *
 * @param {number} i die Spur
 * @param {boolean} eingefroren ob die Spur nach dem Modell der Fläche eingefroren ist
 */
export function automationFrostSchalten(i, eingefroren) {
  if (automationFrostLaeuft(i)) {
    melde('Es friert schon eine Spur ein — einen Moment');
    return;
  }
  if (eingefroren) auftauen(i);
  else void einfrieren(i);
}

// ── Der Weg zur Engine ─────────────────────────────────────────────────

function adresse(name, erwartet, format = 'kanonisch', frage = null) {
  const t = `token=${encodeURIComponent(haken.token())}`;
  const r = erwartet ? `&erwartet=${encodeURIComponent(erwartet)}` : '';
  // Jedes Schreiben ist ein Schritt dieses Fensters, und `format=bearbeitung` liest seinen Stapel. Das Lesen
  // des Dokuments ist sitzungsunabhängig.
  const s = erwartet || format === 'bearbeitung' ? (frage ? frage.teil : sitzungsTeil()) : '';
  return `/projekt?name=${encodeURIComponent(name)}&${t}&format=${format}${r}${s}`;
}

/**
 * Der Projektname — oder `null` samt Satz, warum es hier nichts zu tun gibt.
 *
 * Lesen und Schreiben haben verschiedene Bedingungen. Wer nur nachsieht, wo
 * die Punkte liegen, darf das auch auf einer Fläche mit ungesicherten Änderungen;
 * die Punkte stehen ja in der Datei und nicht in den Clips.
 */
function offenesProjekt(sagen = true, zumSchreiben = true, ohneProjekt = null) {
  const name = haken.projektName?.();
  if (!name) {
    if (sagen) {
      // `ohneProjekt` ist der Satz der Tat, die hier abgelehnt wird.
      melde(ohneProjekt ?? 'Automation lebt im gesicherten Projekt — erst sichern, dann Punkte setzen');
    }
    return null;
  }
  // Die reine Frage, nicht die Meldung.
  if (zumSchreiben && haken.projektUngesichert?.()) {
    if (sagen) melde('Erst sichern — die Fläche hat ungesicherte Änderungen');
    return null;
  }
  return name;
}

/**
 * Der Ausweis für eine Tat, die die Datei ändert — unmittelbar vor ihrem ersten
 * Lesen. `undefined`, wenn dieses Modul ohne Haken läuft (dann gibt es auch
 * keinen Schutz).
 */
function tatBeginnen(name) {
  return haken.beginneTat ? haken.beginneTat(name) : undefined;
}

/** Ein Punkt des Dokuments wird zu einem Punkt dieser Bahn. */
function ausDokument(p, bereich = automationBereich(PARAMETER)) {
  const tick = Number(p?.at?.tick) || 0;
  return {
    id: String(p?.id ?? ''),
    takt: tick / AUTO_TICKS_JE_TAKT,
    wert: autoWertSauber(p?.value, bereich?.min, bereich?.max),
    kurve: autoKurve(p?.curve),
  };
}

/** Und zurück. Die Kennung entsteht aus Spur und Tick, gewürfelt wird nichts. */
function insDokument(laneId, p, bereich = automationBereich(PARAMETER)) {
  const tick = Math.round(autoRaste(p.takt) * AUTO_TICKS_JE_TAKT);
  return {
    id: `${laneId}:p:${tick}`,
    at: { tick, subTick: 0 },
    value: autoWertSauber(p.wert, bereich?.min, bereich?.max),
    curve: autoKurve(p.kurve),
  };
}

/**
 * Holt das kanonische Dokument und sagt, was darin zu dieser Spur steht.
 *
 * @returns {Promise<{name:string, revision:string, doc:object}|null>}
 */
async function holeDokument(name, signal = undefined, leise = false) {
  try {
    const antwort = await fetch(adresse(name), signal ? { signal } : undefined);
    if (!antwort.ok) {
      if (!leise) melde(`Die Engine kennt „${name}" nicht kanonisch (${antwort.status})`);
      // Leise unterscheidet: 404 (gibt es nicht) und 422 (nicht kanonisch ladbar) heissen „keine Bahn“; jede andere Absage ist ein
      // Lesefehler und wird zur Ausnahme — sonst schriebe der Export bei einem 500 still ohne die Fahrt.
      if (leise && antwort.status !== 404 && antwort.status !== 422) throw new Error(`Die Engine antwortet ${antwort.status}`);
      return null;
    }
    const revision = antwort.headers.get('x-hades-revision') || '';
    const doc = await antwort.json();
    return { name, revision, doc };
  } catch (fehler) {
    // Ein widerrufener Auftrag hat seine Anfrage selbst abgebrochen — das ist kein Fehler der Engine.
    if (signal?.aborted) return null;
    // Leise ist ein Lesefehler kein „keine Bahn“: Er geht an den Aufrufer (`liesBahnen`), der nichts merkt.
    if (leise) throw fehler;
    melde(`Projekt nicht lesbar: ${fehler.message ?? fehler}`);
    return null;
  }
}

/**
 * Holt die Sicht der Datei (`format=legacy`) — dieselbe, aus der die Fläche ihr Modell liest. Mit ihrer Revision,
 * damit sich sagen lässt, ob sie und das kanonische Dokument vom selben Stand sind.
 *
 * @returns {Promise<{revision: string, text: string}|null>}
 */
async function holeSicht(name, signal = undefined) {
  try {
    const antwort = await fetch(adresse(name, null, 'legacy'), signal ? { signal } : undefined);
    if (!antwort.ok) return null;
    return { revision: antwort.headers.get('x-hades-revision') || '', text: await antwort.text() };
  } catch {
    return null;
  }
}

/**
 * Welche Spur des Dokuments zur Spur `i` der Fläche gehört — die Audiospur des
 * Hauptarrangements an diesem Platz.
 *
 * Die Sicht der Engine (`export_cut_v2`) nimmt die Audiospuren des
 * Hauptarrangements in der Reihenfolge von `trackIds`.
 */
export function spurIdVon(doc, i) {
  const alle = Array.isArray(doc?.tracks) ? doc.tracks : [];
  const wurzel = Array.isArray(doc?.arrangements)
    ? doc.arrangements.find((a) => a?.id === doc.rootArrangementId)
    : null;
  if (!wurzel || !Array.isArray(wurzel.trackIds)) return alle[i]?.id ?? null;
  const audio = wurzel.trackIds
    .map((id) => alle.find((t) => t?.id === id))
    .filter((t) => t && (t.deckId === null || t.deckId === undefined) && t.content?.kind === 'audio');
  return audio[i]?.id ?? null;
}

function laneVon(doc, spurId) {
  return automationLaneSuchen(doc, { spurId, parameter: PARAMETER }).lane;
}

function editorStand(s) {
  return s.editor ?? s;
}

function editorZiel(s) {
  const lane = editorStand(s);
  const parameter = lane.parameter ?? PARAMETER;
  const effektId = lane.effectId ?? (s.editor ? s.editor.effectId : null);
  return { spurId: lane.spurId ?? s.spurId, parameter, ...(effektId ? { effektId } : {}) };
}

function schluesselVon(punkte, bereich = automationBereich(PARAMETER), rhythmus = null) {
  const punktSchluessel = (Array.isArray(punkte) ? punkte : [])
    .map((p) => `${Math.round(autoRaste(p.takt) * AUTO_TICKS_JE_TAKT)}|${autoWertSauber(p.wert, bereich?.min, bereich?.max)}|${autoKurve(p.kurve)}`)
    .join(';');
  return JSON.stringify([punktSchluessel, automationRhythmusSchluessel(rhythmus)]);
}

function zielWert(ziel) {
  return JSON.stringify([ziel?.parameter ?? PARAMETER, ziel?.effektId ?? null]);
}

function zielAusWert(wert, spurId) {
  try {
    const [parameter, effektId] = JSON.parse(wert);
    return { spurId, parameter, ...(effektId ? { effektId } : {}) };
  } catch {
    return null;
  }
}

/**
 * Was die Datei an dieser Spur hält — die Audioclips des Hauptarrangements auf dieser Kennung, als
 * Datei, Anfang und Länge in Takten. Das ist die Seite der Datei in dem Vergleich, der beim Einfrieren sagt,
 * ob der Platz der Fläche dieselbe Spur ist: Die Fläche kennt ihre Spuren nur als Platz und Name, die Datei
 * als Kennung, und ein anderes Fenster kann dazwischen umsortiert haben.
 *
 * @returns {Array<{pfad: string, startTakt: number, laengeTakte: number}>}
 */
export function spurInhaltAusDokument(doc, spurId) {
  const quellen = new Map((Array.isArray(doc?.sources) ? doc.sources : []).map((q) => [q?.id, q?.location]));
  const ticks = (t) => (Number(t?.tick) || 0) + (Number(t?.subTick) || 0) / 4294967296;
  return (Array.isArray(doc?.clips) ? doc.clips : [])
    .filter((c) => c?.trackId === spurId && c?.content?.kind === 'audio'
      && (!doc.rootArrangementId || c.arrangementId === doc.rootArrangementId))
    .map((c) => ({
      pfad: String(quellen.get(c.content.sourceId) ?? ''),
      startTakt: ticks(c.start) / AUTO_TICKS_JE_TAKT,
      laengeTakte: ticks(c.duration) / AUTO_TICKS_JE_TAKT,
    }));
}

/**
 * Setzt den Stand einer Spur aus dem Dokument.
 *
 * @returns {boolean} `false`, wenn die Spur dort nicht (mehr) steht
 */
function uebernimmDokument(i, doc) {
  const spurId = spurIdVon(doc, i);
  if (!spurId) return false;
  const s = stand(i);
  const lane = laneVon(doc, spurId);
  s.spurId = spurId;
  s.laneId = lane?.id ?? `${spurId}:auto:${PARAMETER}`;
  s.modus = lane?.mode ?? s.modus;
  s.punkte = Array.isArray(lane?.points) ? lane.points.map(ausDokument) : [];
  s.rhythmus = automationRhythmusLesen(lane?.rhythmus);
  // Eine ausgeschaltete Bahn bestimmt nichts (`wert_der_lane`), also fährt sie auch im Klang nicht.
  s.aktiv = lane ? lane.enabled !== false : true;
  s.eingefroren = istEingefroren(doc, spurId);
  s.geladen = true;
  if (s.editor) {
    const ziel = editorZiel(s);
    const bereich = automationBereich(ziel.parameter);
    const vorhanden = rootAudioTrackIds(doc).includes(ziel.spurId)
      && (!ziel.effektId
        || effekteVonSpur(doc, ziel.spurId).some((e) => e.id === ziel.effektId));
    const geteilt = Boolean(ziel.effektId)
      && spurMehrfachGenutzt(doc, ziel.spurId);
    const treffer = vorhanden ? automationLaneSuchen(doc, ziel) : { lane: null, mehrdeutig: false };
    if (!vorhanden || treffer.mehrdeutig) {
      s.editor.verworfen = true;
      s.editor.geladen = false;
      s.zielFehler = !vorhanden
        ? 'Das gebundene Ziel ist nicht mehr vorhanden. Es wurde nicht umgebunden.'
        : 'Mehrere Bahnen tragen dasselbe Ziel. Erst den Projektstand bereinigen.';
    } else {
      s.editor.laneId = treffer.lane?.id ?? null;
      s.editor.punkte = Array.isArray(treffer.lane?.points)
        ? treffer.lane.points.map((p) => ausDokument(p, bereich)) : [];
      s.editor.rhythmus = automationRhythmusLesen(treffer.lane?.rhythmus);
      s.editor.modus = treffer.lane?.mode ?? 'touch';
      s.editor.aktiv = treffer.lane ? treffer.lane.enabled !== false : true;
      s.editor.geladen = true;
      const rhythmusUngueltig = s.editor.rhythmus === false;
      s.editor.verworfen = Boolean(geteilt || rhythmusUngueltig);
      s.zielFehler = rhythmusUngueltig
        ? 'Gespeicherte Rhythmusform ist ungueltig; dieses Ziel bleibt lesbar, aber unveraendert.'
        : geteilt
        ? 'Der Effekttrack wird von mehreren Abschnitten geteilt. Dieses Ziel ist nur lesbar.'
        : '';
    }
  }
  return true;
}

/**
 * Die Pegelfahrten des Dokuments, die auf keine Spur des Projekts zielen: eingeschaltet, mit Punkten, Parameter
 * `spurPegel`, aber die `targetId` ist keine Kennung aus `tracks` (ein Clip, ein Deck, der Master — die Prüfung des
 * Dokuments verlangt nur, dass es die Kennung gibt). Hörbar wären sie nicht, und die Fläche zeigt sie nirgends — darum
 * werden sie genannt statt still übergangen. Dieselbe Regel wie in der Engine
 * (`schnitt::gruppenbus::Gruppenbus::neu`), die eine solche Fahrt beim Abspielen und Exportieren mit Satz abweist.
 *
 * @returns {string[]} die Kennungen solcher Fahrten
 */
export function fahrtenOhneSpur(doc) {
  const spurIds = new Set((Array.isArray(doc?.tracks) ? doc.tracks : []).map((t) => t?.id));
  return (Array.isArray(doc?.automation) ? doc.automation : [])
    .filter((l) => l?.parameter === PARAMETER && l.enabled !== false
      && Array.isArray(l.points) && l.points.length > 0 && !spurIds.has(l.targetId))
    .map((l) => String(l.id ?? '?'));
}

/** Nimmt alle Spuren des Dokuments auf. */
function uebernimmAlle(doc) {
  const vergessen = new Set(spuren.keys());
  for (let i = 0; spurIdVon(doc, i); i += 1) {
    if (uebernimmDokument(i, doc)) vergessen.delete(i);
  }
  for (const i of vergessen) spuren.delete(i);
  const fremd = fahrtenOhneSpur(doc);
  if (fremd.length > 0) {
    melde(`${fremd.length === 1 ? 'Eine Pegelfahrt' : `${fremd.length} Pegelfahrten`} im Projekt `
      + `${fremd.length === 1 ? 'zielt' : 'zielen'} auf keine Spur der Fläche (${fremd.join(', ')}) — `
      + 'sie klingen nicht; Abspielen und Export weisen das Projekt ab');
  }
}

/** Hat die Fläche ein Wissen, das die Anzeige zeigen muss (Punkte oder Frost an irgendeiner Spur)? */
function bahnenSichtbar() {
  for (const s of spuren.values()) if (s.punkte.length > 0 || s.editor?.punkte?.length > 0 || s.eingefroren) return true;
  return false;
}

/** Der Klang hat sich geändert: Der Abspielkopf bekommt die Werte neu (`nutzlast()` trägt die Fahrt mit). */
function bahnenGeaendert() {
  haken.bahnGeaendert?.();
}

/** Liest die Bahn einer Spur frisch aus dem Dokument. */
async function laden(i, sagen = true) {
  const name = offenesProjekt(sagen, false);
  if (!name) return false;
  const gen = generation;
  const gelesen = await holeDokument(name);
  if (!gelesen) return false;
  // Nach dem Lesen noch einmal fragen.
  if (gen !== generation || haken.projektName?.() !== name) return false;
  if (!uebernimmDokument(i, gelesen.doc)) {
    melde(`Spur ${i + 1} steht im gesicherten Projekt nicht — erst sichern`);
    return false;
  }
  bahnenGeaendert();
  return true;
}

async function zieleLaden(i) {
  const s = stand(i);
  const name = offenesProjekt(false, false);
  if (!name) return false;
  const gen = generation;
  const ticket = ++s.zielLesen;
  const gelesen = await holeDokument(name);
  if (!gelesen || gen !== generation || ticket !== s.zielLesen || haken.projektName?.() !== name) return false;
  const spurId = s.ziel?.spurId ?? s.spurId ?? spurIdVon(gelesen.doc, i);
  if (!spurId || !rootAudioTrackIds(gelesen.doc).includes(spurId)) {
    s.zielFehler = 'Die gebundene Audiospur steht nicht mehr im Hauptarrangement. Ziel neu waehlen.';
    haken.neuZeichnen?.();
    return false;
  }
  if (!s.spurId) s.spurId = spurId;
  s.ziel.spurId = spurId;
  s.zielOptionen = automationZielOptionen(gelesen.doc, spurId);
  return zielLaden(i, s.ziel, gelesen, gen, !s.editor && spurIdVon(gelesen.doc, i) === spurId, ticket);
}

async function zielLaden(i, ziel, gelesen = null, gen = generation, standardPeg = false, ticket = null) {
  const s = stand(i);
  const name = haken.projektName?.();
  if (!name || !ziel) return false;
  const leseTicket = ticket ?? ++s.zielLesen;
  const standDoc = gelesen ?? await holeDokument(name);
  if (!standDoc || gen !== generation || leseTicket !== s.zielLesen || haken.projektName?.() !== name
      || automationLaneSchluessel(s.ziel) !== automationLaneSchluessel(ziel)) return false;
  if (!rootAudioTrackIds(standDoc.doc).includes(ziel.spurId)) {
    s.zielFehler = 'Die gebundene Audiospur steht nicht mehr im Hauptarrangement. Ziel neu waehlen.';
    haken.neuZeichnen?.();
    return false;
  }
  const optionen = automationZielOptionen(standDoc.doc, ziel.spurId);
  const zKey = automationLaneSchluessel(ziel);
  if (!optionen.some((option) => automationLaneSchluessel(option) === zKey)) {
    s.ziel = { ...ziel };
    s.editor = { spurId: ziel.spurId, parameter: ziel.parameter, effectId: ziel.effektId ?? null,
      laneId: null, punkte: [], modus: 'touch', aktiv: true, geladen: false, generation: gen, verworfen: true };
    s.zielFehler = 'Dieses Ziel ist nicht mehr vorhanden. Wähle ein vorhandenes Ziel; nichts wurde umgebunden.';
    haken.neuZeichnen?.();
    return false;
  }
  const gefunden = automationLaneSuchen(standDoc.doc, ziel);
  if (gefunden.mehrdeutig) {
    s.zielFehler = 'Mehrere Bahnen tragen dasselbe Ziel. Erst den Projektstand bereinigen.';
    haken.neuZeichnen?.();
    return false;
  }
  const lane = gefunden.lane;
  const bereich = automationBereich(ziel.parameter);
  const zielOption = optionen.find((option) => automationLaneSchluessel(option) === zKey);
  const geteilt = Boolean(zielOption?.gesperrt);
  const rhythmus = automationRhythmusLesen(lane?.rhythmus);
  const rhythmusUngueltig = rhythmus === false;
  s.ziel = { ...ziel };
  s.zielFehler = rhythmusUngueltig
    ? 'Gespeicherte Rhythmusform ist ungueltig; dieses Ziel bleibt lesbar, aber unveraendert.'
    : geteilt
    ? 'Der Effekttrack wird von mehreren Abschnitten geteilt. Dieses Ziel ist nur lesbar.'
    : '';
  gewaehlt = { spur: -1, index: -1 };
  if (standardPeg && ziel.parameter === PARAMETER && !ziel.effektId
      && spurIdVon(standDoc.doc, i) === ziel.spurId) {
    if (!uebernimmDokument(i, standDoc.doc)) return false;
    s.editor = null;
    return true;
  }
  s.editor = {
    spurId: ziel.spurId,
    parameter: ziel.parameter,
    effectId: ziel.effektId ?? null,
    laneId: lane?.id ?? null,
    punkte: Array.isArray(lane?.points) ? lane.points.map((p) => ausDokument(p, bereich)) : [],
    rhythmus,
    modus: lane?.mode ?? 'touch',
    aktiv: lane ? lane.enabled !== false : true,
    geladen: true,
    generation: gen,
    verworfen: geteilt || rhythmusUngueltig,
  };
  haken.neuZeichnen?.();
  return true;
}

function zielWahl(i, select) {
  const s = stand(i);
  const spurId = s.ziel?.spurId ?? s.spurId;
  const ziel = zielAusWert(select.value, spurId);
  if (!ziel) return;
  s.zielLesen += 1;
  s.ziel = { ...ziel };
  s.editor = { spurId: ziel.spurId, parameter: ziel.parameter, effectId: ziel.effektId ?? null,
    laneId: null, punkte: [], modus: 'touch', aktiv: true, geladen: false, generation, verworfen: true };
  s.zielFehler = 'Ziel wird aus dem gesicherten Projekt gelesen ...';
  haken.neuZeichnen?.();
  void zielLaden(i, ziel, null, generation, false, s.zielLesen);
}

async function schreibeRhythmus(i, laneState, descriptor, feld) {
  const flaechenSpur = stand(i);
  const projekt = haken.projektName?.() ?? null;
  const gen = generation;
  const zielKey = automationLaneSchluessel(editorZiel(flaechenSpur));
  const fokusBeimCommit = rhythmusFokusIntent;
  const feldset = document.getElementById(`schnitt-auto-rhythmus-feld-${i}`);
  const schalter = document.getElementById(`schnitt-auto-rhythmus-aktiv-${i}`);
  laneState.rhythmusBusy = true;
  // `feldset`, nicht `fieldset`.
  if (feldset) feldset.disabled = true;
  if (schalter) schalter.disabled = true;
  let erfolgreich = false;
  try {
    erfolgreich = await schreiben(i, laneState.punkte, 'Rhythmus angepasst', laneState, false,
      { wert: descriptor });
  } catch (fehler) {
    melde(`Rhythmus angepasst ging nicht: ${fehler.message ?? fehler}`);
  } finally {
    laneState.rhythmusBusy = false;
    haken.neuZeichnen?.();
    const aktuell = stand(i);
    const aktuellesZiel = automationLaneSchluessel(editorZiel(aktuell));
    if (erfolgreich && projekt && gen === generation && projekt === haken.projektName?.()
        && aktuellesZiel === zielKey && fokusBeimCommit === rhythmusFokusIntent) {
      requestAnimationFrame(() => {
        if (fokusBeimCommit !== rhythmusFokusIntent) return;
        document.getElementById(`schnitt-auto-rhythmus-${feld}-${i}`)?.focus({ preventScroll: true });
      });
    }
  }
  return erfolgreich;
}

function rhythmusVonFeldset(feldset) {
  if (!feldset) return null;
  const wert = (name) => feldset.querySelector(`[data-rhythmus-feld="${name}"]`);
  return automationRhythmusErstellen(
    wert('periode')?.valueAsNumber,
    wert('tiefe')?.valueAsNumber,
    wert('phase')?.valueAsNumber,
    wert('form')?.value,
  );
}

function rhythmusFeldChanged(i, laneState, feldset, feld) {
  if (!feldset || laneState.rhythmusBusy || laneState.rhythmus === false) return;
  const descriptor = rhythmusVonFeldset(feldset);
  const meldung = feldset.querySelector('[data-rolle="auto-rhythmus-meldung"]');
  if (!descriptor) {
    if (meldung) meldung.textContent = 'Werte ausserhalb des erlaubten Rhythmusbereichs.';
    return;
  }
  if (meldung) meldung.textContent = '';
  void schreibeRhythmus(i, laneState, descriptor, feld);
}

/**
 * Eine Spur ist umgezogen: Was dieses Modul je Platz hält, zieht mit — die offene Bahn, die offene Klappe, die
 * gelesenen Punkte, der gewählte Punkt und ein wartendes Einfrieren.
 *
 * Die Punkte selbst hängen im Dokument an der Kennung der Spur und ziehen dort von selbst um. Der Aufrufer liest
 * danach neu (`automationNeuLesen`).
 */
export function automationSpurVerschoben(von, nach) {
  // Eine Hand gehört zu dem Platz, an dem sie griff — nach dem Umzug hielte sie eine fremde Spur.
  automationTransportAbbruch();
  haende.clear();
  handLetzter.clear();
  const umgezogen = [...spuren].map(([platz, s]) => [spurPlatzNach(platz, von, nach), s]);
  spuren.clear();
  for (const [platz, s] of umgezogen) spuren.set(platz, s);
  if (gewaehlt.spur >= 0) gewaehlt = { ...gewaehlt, spur: spurPlatzNach(gewaehlt.spur, von, nach) };
  if (frost) frost = { ...frost, spur: spurPlatzNach(frost.spur, von, nach) };
}

/**
 * Macht alles Gelesene ungültig, ohne die Bahnen zuzuklappen — für eine Fläche, die nach einem
 * Schritt der Engine-Historie neu geladen wird. `automationVergessen` wäre dafür falsch.
 */
export function automationUngueltig() {
  automationTransportAbbruch();
  for (const s of spuren.values()) s.geladen = false;
}

/**
 * Liest jede Spur, die dieses Modul kennt, mit einem Lesen der Datei neu — nach einem Schritt
 * der Engine-Historie, der Punkte, Modus oder Frost bewegt haben kann.
 */
export async function automationNeuLesen() {
  if (!haken.projektName?.()) return;
  // Mit dem Lesen aller Bahnen: Ein Schritt der Historie kann auch eine Bahn zurückbringen, die dieses Modul bis eben
  // nicht kannte — und der Klang liest sie aus demselben Wissen.
  await liesBahnen(true);
}

/**
 * Liest die Bahnen aller Spuren des offenen Projekts mit einem Lesen der Datei — und sagt dem Abspielkopf, dass sich
 * der Klang geändert haben kann. Gerufen, wenn ein Projekt offen wird; der Export fragt `automationBereit`.
 *
 * @returns {Promise<boolean>} ob die Bahnen gelesen und übernommen wurden
 */
export function automationAlleLaden() {
  return liesBahnen(false);
}

/**
 * Ob der Klang die Bahnen des offenen Projekts schon kennt — und wenn nicht, wird es gelesen.
 *
 * `true` ohne offenes Projekt (ohne gesicherte Datei gibt es keine Bahn) und nach einem Lesen für dieses Projekt in dieser
 * Generation. Der Export fragt es vor dem Auftrag: Ein Auftrag ohne die Fahrt, die im Dokument steht, wäre ein stilles
 * Teilergebnis.
 */
export function automationBereit() {
  const name = haken.projektName?.() ?? null;
  if (!name) return true;
  if (bahnenStand.gelesen && bahnenStand.name === name && bahnenStand.generation === generation) return true;
  void liesBahnen(false);
  return false;
}

/**
 * Die Pegelfahrt der Spur `i` für den Auftrag an die Engine (`spuren[i].pegelBahn`) — oder `null`: Dann geht das Feld nicht
 * hinaus. Aus den gesicherten Punkten der Bahn, nicht aus einem zweiten Satz.
 *
 * Ein Wissen, das gerade nachgelesen wird, gilt weiter (`geladen` ist `false` nach einem Schritt der Historie).
 */
export function automationFahrt(i) {
  const s = spuren.get(i);
  if (!s) return null;
  return autoFahrt(s.punkte, s.aktiv !== false);
}

// ── Die Hand an der Pegelfahrt

/**
 * Die Hand je Spur, solange sie greift: `{ wert, von, bis }` in Takten des Abspielkopfes. `bis === null` heisst, sie hält noch.
 *
 * @type {Map<number, {wert: number, von: number, bis: number|null, haelt: boolean, modus: string, aufnahme: {takt: number, wert: number}[]|null}>}
 */
const haende = new Map();
let transportTake = null;

/** Ein Punkt je 1/64 Takt, nicht je Zeigerereignis: Ein Zug wirft sechzig Ereignisse je Sekunde, und die Bahn braucht keine Wolke. */
const AUFNAHME_ABSTAND_TAKT = 1 / 64;

/**
 * Ab wann die Uhr der Hand einen Rücksprung zeigt: ein Achteltakt. Die Uhr der Hand ist die Hochrechnung der Oberfläche und
 * fällt mit einem verspäteten Bericht auf dessen Takt zurück. Das ist die zweite Uhr, kein Rücksprung; ein Suchen oder die Naht
 * einer Schleife ist größer.
 */
const RUECKSPRUNG_UHR_TAKT = 1 / 8;

/** Der zuletzt gestellte Wert des Handreglers je Spur. */
const handLetzter = new Map();

/**
 * Die Strecke der Hand an der Spur `i` für den Auftrag an die Engine (`spuren[i].pegelHand`) — oder `null`: Dann geht das Feld
 * nicht hinaus. Read nie, nicht an einer eingefrorenen Spur, und nur, wo es eine Fahrt zu übernehmen gibt: Die Engine weist
 * eine Hand ohne Fahrt mit einem Satz ab („Spur N: die Hand greift in eine Pegelfahrt, und die Spur hat keine“).
 */
export function automationHand(i) {
  const h = haende.get(i);
  if (!h) return null;
  if (!handGilt(i, h)) { handAbbrechen(i, h); return null; }
  const s = spuren.get(i);
  if (!s || s.eingefroren || s.modus === 'read' || automationFahrt(i) === null) return null;
  const strecke = { wert: h.wert, vonTakt: h.von };
  if (h.bis !== null && h.bis > h.von) strecke.bisTakt = h.bis;
  return strecke;
}

/** Hält gerade irgendeine Hand? Eine Hand greift nur, solange der Zeiger sie hält oder der Transport läuft. */
export function automationHaelt() {
  return haende.size > 0;
}

function handKopfTakt() {
  const t = Number(haken.kopfTakt?.());
  return Number.isFinite(t) && t >= 0 ? t : 0;
}

/**
 * Läuft gerade der bestätigte Transport dieser Fläche?
 *
 * Nur im Lauf wird aufgezeichnet: Ein Take ist die Strecke, die die Hand bei laufendem Kopf gefahren ist. Im Stand stellt
 * der Griff den Wert (die Engine hört die Hand, der Regler behält ihn), aber er schreibt keinen Punkt — ein Punkt ohne gelaufene
 * Zeit wäre eine Zeichnung, und gezeichnet wird in der Bahn.
 */
function transportLaeuft() {
  return transportTake !== null && transportTake.name === haken.projektName?.()
    && transportTake.generation === generation && transportTake.sitzungTeil === sitzungsTeil();
}

/**
 * Der Endtakt eines Takes — oder `null`, wenn der Kopf wirklich zurückgesprungen ist.
 *
 * Unter dem Aufnahmeraster ist ein kleinerer Takt kein Rücksprung: Die Uhr der Hand ist die Hochrechnung der Oberfläche, der
 * Endtakt kommt aus einem Bericht der Engine — zwei Uhren, und am Ende der Fläche rundet die Engine auf einen Frame. Ein Sprung
 * zurück (Schleife, Suchen) ist um Takte kleiner, nicht um weniger als 1/64.
 */
function takeEndtakt(h, bis) {
  if (!Number.isFinite(bis) || bis < h.letzterTakt - AUFNAHME_ABSTAND_TAKT) return null;
  return Math.max(bis, h.letzterTakt);
}

/**
 * Ein Rücksprung im Take: Der Kopf steht um mehr als das Aufnahmeraster vor dem, was die Hand schon gefahren hat — die Naht
 * einer Schleife oder ein Suchen zurück im Lauf.
 *
 * * Was vor dem Rücksprung aufgezeichnet ist, wird geschrieben — ein Rückgängig-Schritt, der gehaltene Wert bis zur Naht der
 *   Schleife (`schleife.bis`; Punkte dahinter gehören schon der nächsten Runde und fallen weg) oder, ohne Schleife, bis zur
 *   letzten gesehenen Stelle.
 * * Ab der neuen Stelle beginnt ein neuer Take derselben Hand (die Engine hört weiter dieselbe Hand): Jede Runde ist ein
 *   eigener Take, der jüngste gewinnt, wo sie sich decken.
 *
 * @returns die neue Hand, oder `null`, wenn die Spur nicht mehr da ist
 */
function handRuecksprung(i, h, takt, schleife = haken.schleife?.() ?? null) {
  const gesehen = Math.max(h.letzterTakt, h.statusTakt ?? h.letzterTakt);
  const naht = schleife && Number.isFinite(schleife.bis) && Number.isFinite(schleife.von)
    && gesehen >= Number(schleife.bis) - 0.25
    && takt >= schleife.von - AUFNAHME_ABSTAND_TAKT && takt < schleife.bis ? Number(schleife.bis) : null;
  const ende = naht ?? gesehen;
  // Wer aufzeichnet, wie beim Loslassen und Anhalten.
  if ((h.lief || h.modus === 'touch') && h.geaendert && handGilt(i, h)) {
    handNachtrag(h);
    h.aufnahme = h.aufnahme.filter((p) => p.takt <= ende);
    const letzter = h.aufnahme[h.aufnahme.length - 1];
    if (letzter && ende > letzter.takt) h.aufnahme.push({ takt: ende, wert: h.wert });
    if (h.aufnahme.length >= 2) {
      void aufzeichnen(i, h, ende);
      melde(naht !== null
        ? 'Rücksprung der Schleife — die Fahrt der Hand bis zur Naht ist aufgezeichnet; die nächste Runde zeichnet neu auf'
        : 'Rücksprung — die Fahrt der Hand bis dorthin ist aufgezeichnet; ab hier zeichnet sie neu auf');
    }
  }
  const s = spuren.get(i);
  if (!s || haende.get(i) !== h) {
    if (haende.get(i) === h) haende.delete(i);
    return null;
  }
  // `statusTakt` bleibt offen: `takt` kann die Uhr der Hand sein, und die läuft den Berichten voraus. Der Pointerup-Hoerer
  // haelt diese Hand als Besitznachweis.
  const neu = Object.assign(h, { ...handBindung(i, s), von: takt, bis: null,
    aufnahme: [{ takt, wert: h.wert }], letzterTakt: takt, statusTakt: undefined,
    ausstehend: null, geaendert: false });
  haende.set(i, neu);
  haken.bahnGeaendert?.();
  return neu;
}

/**
 * Jeder bestätigte Bericht des laufenden Kopfes: Er sieht den Rücksprung einer Schleife auch dann, wenn die Hand sich
 * nicht bewegt. Verglichen wird nur mit dem vorigen Bericht — die Uhr der Hand (`kopfTakt`, die Hochrechnung der Oberfläche)
 * läuft dem Bericht bis zu einem Berichtsabstand voraus, und dieser Vorlauf ist kein Rücksprung.
 *
 * @param {number} takt der Takt des Berichts
 * @param {{von: number, bis: number}|null} schleife die Schleife der Engine, in Takten
 */
export function automationKopfBericht(takt, schleife = null) {
  const t = Number(takt);
  if (!Number.isFinite(t)) return;
  for (const [i, h] of [...haende]) {
    if (!h.lief) continue;
    const vorher = h.statusTakt;
    if (Number.isFinite(vorher) && t < vorher - AUFNAHME_ABSTAND_TAKT && handGilt(i, h)) {
      const neu = handRuecksprung(i, h, t, schleife);
      if (neu) neu.statusTakt = t;
    } else if (!Number.isFinite(vorher) || t > vorher) h.statusTakt = t;
  }
}

/**
 * Die Hand greift: ab jetzt gilt ihr Wert, ab dem Takt des Kopfes.
 */
function handBindung(i, s) {
  return { name: haken.projektName?.(), generation, laneId: s.laneId, spurId: s.spurId,
    sitzungTeil: sitzungsTeil(), modus: s.modus };
}

function handGilt(i, h) {
  const s = spuren.get(i);
  return Boolean(s && h.name && h.name === haken.projektName?.() && h.generation === generation
    && h.sitzungTeil === sitzungsTeil() && s.laneId === h.laneId && s.spurId === h.spurId
    && s.modus === h.modus && !s.eingefroren && s.modus !== 'read' && automationFahrt(i) !== null);
}

/** Der jüngste Punkt gewinnt. */
function handMerken(h, takt, wert) {
  const letzter = h.aufnahme[h.aufnahme.length - 1];
  if (takt < h.letzterTakt) return false;
  h.letzterTakt = takt;
  if (takt === letzter.takt) {
    letzter.wert = wert;
    h.ausstehend = null;
  } else if (takt - letzter.takt >= AUFNAHME_ABSTAND_TAKT) {
    h.aufnahme.push({ takt, wert });
    h.ausstehend = null;
  } else h.ausstehend = { takt, wert };
  return true;
}

function handNachtrag(h) {
  if (h.ausstehend) {
    h.aufnahme.push(h.ausstehend);
    h.ausstehend = null;
  }
}

/** Verwerfen schreibt nichts; ein alter Zeiger darf keine neu begonnene Hand beenden. */
function handAbbrechen(i, hand = haende.get(i), sagen = false) {
  if (!hand || haende.get(i) !== hand) return;
  haende.delete(i);
  if (sagen && hand.geaendert) melde('Fahrt der Hand verworfen — nichts geschrieben');
  haken.bahnGeaendert?.();
}

export function automationTransportAbbruch(sagen = false) {
  const geaendert = [...haende.values()].some((h) => h.geaendert);
  const vorhanden = haende.size > 0;
  haende.clear();
  transportTake = null;
  if (sagen && geaendert) melde('Aufzeichnung abgebrochen — der Transportstand ist nicht mehr belegt');
  if (vorhanden) haken.bahnGeaendert?.();
}

/** Write beginnt am bestätigten Transportstart; ohne Wertänderung wird kein Take gesichert. */
export function automationTransportBeginn(takt = handKopfTakt()) {
  const von = Number(takt);
  if (!Number.isFinite(von) || von < 0) return;
  // Ein beim Play bereits gehaltener Touch/Latch-Griff bleibt derselbe Griff.
  for (const [i, h] of [...haende]) {
    if (h.modus === 'write' || !handGilt(i, h) || von < h.letzterTakt) haende.delete(i);
    // Der Griff aus dem Stand läuft ab jetzt mit: Was er von hier an fährt, ist ein Take.
    else h.lief = true;
  }
  transportTake = { name: haken.projektName?.(), generation, sitzungTeil: sitzungsTeil(), von };
  for (const [i, s] of spuren) {
    if (s.modus !== 'write' || s.eingefroren || automationFahrt(i) === null) continue;
    s.writeAb = von;
    const wert = autoWertSauber(handLetzter.get(i) ?? 1);
    haende.set(i, { ...handBindung(i, s), wert, von, bis: null, haelt: false, lief: true,
      aufnahme: [{ takt: von, wert }], letzterTakt: von, geaendert: false });
  }
  if (haende.size) haken.bahnGeaendert?.();
}

function handGreifen(i, wert) {
  const s = spuren.get(i);
  if (!s || s.modus === 'read' || s.eingefroren || automationFahrt(i) === null) return false;
  const von = handKopfTakt();
  const alt = haende.get(i);
  if (alt && alt.modus !== 'touch' && handGilt(i, alt)) {
    // Ein Rücksprung schließt den Take davor und beginnt einen neuen; unter dem Raster ist es die zweite Uhr.
    const hand = von < alt.letzterTakt - RUECKSPRUNG_UHR_TAKT ? handRuecksprung(i, alt, von) : alt;
    if (!hand) return false;
    // Latch/Write behalten alle Griffe desselben laufenden Takes.
    handNachtrag(hand);
    if (von > hand.letzterTakt) handMerken(hand, von, hand.wert);
    hand.haelt = true;
    return true;
  }
  const lief = transportLaeuft();
  const start = s.modus === 'write' && lief
    ? Math.max(transportTake.von, s.writeAb ?? transportTake.von) : von;
  const sauber = autoWertSauber(wert);
  // `lief`: ob der Kopf bei diesem Griff läuft (oder später mit ihm losläuft, `automationTransportBeginn`) — nur dann ist es ein Take.
  const h = { ...handBindung(i, s), wert: sauber, von: start, bis: null, haelt: true, lief,
    aufnahme: [{ takt: start, wert: sauber }], letzterTakt: start, geaendert: false };
  if (von > start) handMerken(h, von, sauber);
  haende.set(i, h);
  handLetzter.set(i, sauber);
  haken.bahnGeaendert?.();
  return true;
}

function handBewegen(i, wert) {
  const alt = haende.get(i);
  if (!alt) return;
  if (!handGilt(i, alt)) { handAbbrechen(i, alt); return; }
  let takt = handKopfTakt();
  // Ein Rücksprung schließt den Take und beginnt einen neuen.
  const h = takt < alt.letzterTakt - RUECKSPRUNG_UHR_TAKT ? handRuecksprung(i, alt, takt) : alt;
  if (!h) return;
  if (takt < h.letzterTakt) takt = h.letzterTakt;
  const sauber = autoWertSauber(wert);
  h.geaendert ||= sauber !== h.wert;
  h.wert = sauber;
  h.von = takt;
  handLetzter.set(i, h.wert);
  handMerken(h, takt, h.wert);
  haken.bahnGeaendert?.();
}

/** Touch endet am Loslassen; Latch/Write sichern erst beim bestätigten Anhalten. */
function handLoslassen(i, hand = haende.get(i)) {
  const h = haende.get(i);
  if (!h || h !== hand || !h.haelt) return;
  if (!handGilt(i, h)) { handAbbrechen(i, h); return; }
  if (h.modus === 'touch') {
    const kopfTakt = handKopfTakt();
    const bis = takeEndtakt(h, kopfTakt < h.letzterTakt && kopfTakt >= h.letzterTakt - RUECKSPRUNG_UHR_TAKT
      ? h.letzterTakt : kopfTakt);
    if (bis === null) {
      // Losgelassen hinter einem Rücksprung.
      const neu = handRuecksprung(i, h, handKopfTakt());
      if (neu && haende.get(i) === neu) haende.delete(i);
      haken.bahnGeaendert?.();
      return;
    }
    haende.delete(i);
    handNachtrag(h);
    if (h.aufnahme.length >= 2) void aufzeichnen(i, h, bis);
    // Kein Take geht ohne Satz verloren. Im Stand ist es kein Verlust — dort wird nicht aufgezeichnet.
    else if (h.geaendert && h.lief) melde('Fahrt der Hand nicht aufgezeichnet — der Abspielkopf kam während des Griffs nicht voran');
  } else h.haelt = false;
  haken.bahnGeaendert?.();
}

/**
 * Ein Anhalten schließt Latch/Write auch mit gehaltenem Zeiger; wiederholter Status schreibt keinen zweiten Take.
 *
 * Der Griff im Stand stellt den Wert — der Regler behält ihn, und der nächste Take beginnt dort —, das Anhalten nimmt die Hand nur
 * zurück. Gesagt wird es, weil der Regler danach anders steht als die Bahn.
 */
export function automationTransportEnde(takt = handKopfTakt()) {
  transportTake = null;
  let geaendert = false;
  let imStand = false;
  for (const [i, h] of [...haende]) {
    if (h.modus === 'touch') continue;
    haende.delete(i);
    geaendert = true;
    if (!handGilt(i, h) || !h.geaendert) continue;
    if (!h.lief) { imStand = true; continue; }
    const bis = takeEndtakt(h, Number(takt));
    if (bis === null) {
      // Angehalten hinter einem Rücksprung (Schleife, Suchen): Was davor aufgezeichnet ist, wird geschrieben. Die Hand ist
      // schon aus `haende`, also beginnt kein neuer.
      handRuecksprung(i, h, Number(takt));
      continue;
    }
    handNachtrag(h);
    if (bis > h.letzterTakt) h.aufnahme.push({ takt: bis, wert: h.wert });
    void aufzeichnen(i, h, bis);
  }
  // „Aufzeichnen“, nicht „schreiben“: In der Klappe heißt „die Hand schreibt“, dass sie die Regelquelle ist (`automationErklaerung`,
  // die Anzeige des Schreibers). Derselbe Satz mit „schreiben“ läse sich als Widerspruch.
  if (imStand) melde('Im Stand zeichnet die Hand nichts auf — Latch und Write zeichnen auf, während der Abspielkopf läuft');
  if (geaendert) haken.bahnGeaendert?.();
}

/**
 * Wer schreibt, und was klingt — neben der Pegelbahn der Spur. `liste` ist `status.schnitt.spuren`: `{ spur (ab 0), wert
 * (Istwert), soll (Sollwert des Schreibers), schreiber: "fahrt" | "hand" }`, nur für Spuren mit Fahrt; das Feld fehlt sonst. Text
 * und Form, nicht Farbe allein (WCAG 1.4.1): das Wort „Hand“ oder „Fahrt“ und ein Rahmen (durchgezogen oder gestrichelt,
 * `data-schreiber`).
 */
export function automationSchreiber(liste, { ausstehend = false } = {}) {
  const nachSpur = new Map();
  for (const e of Array.isArray(liste) ? liste : []) {
    if (Number.isInteger(e?.spur)) nachSpur.set(e.spur, e);
  }
  const zahl = (x) => (Number.isFinite(Number(x)) ? Number(x).toFixed(2).replace('.', ',') : '–');
  for (const feld of document.querySelectorAll('[data-rolle=auto-schreiber], [data-rolle=auto-wer]')) {
    // Ein Filter-/Effekteditor darf ihn nicht als eigenen ausgeben.
    if (spuren.get(Number(feld.dataset.spur))?.editor) {
      feld.hidden = true;
      delete feld.dataset.schreiber;
      if (feld.textContent) feld.textContent = '';
      continue;
    }
    const e = nachSpur.get(Number(feld.dataset.spur));
    if (!e || !['hand', 'fahrt'].includes(e.schreiber) || !Number.isFinite(e.wert) || !Number.isFinite(e.soll)) {
      const text = ausstehend ? 'Regelquelle ausstehend · wartet auf Audiostand' : 'Regelquelle unbekannt';
      feld.hidden = false;
      delete feld.dataset.schreiber;
      if (feld.textContent !== text) feld.textContent = text;
      continue;
    }
    const wer = e.schreiber === 'hand' ? 'hand' : 'fahrt';
    const text = `${wer === 'hand' ? 'Hand' : 'Fahrt'} schreibt · Ist ${zahl(e.wert)} · Soll ${zahl(e.soll)}`;
    if (feld.hidden) feld.hidden = false;
    if (feld.dataset.schreiber !== wer) feld.dataset.schreiber = wer;
    if (feld.textContent !== text) feld.textContent = text;
  }
}

/**
 * Das Lesen selbst. `frisch` beginnt in jedem Fall ein neues; sonst gilt ein laufendes für dasselbe Projekt weiter. Ein
 * Lesen setzt nur, wenn es das jüngste ist, das Projekt noch dasselbe und die Generation noch dieselbe.
 */
function liesBahnen(frisch) {
  const name = haken.projektName?.() ?? null;
  if (!name) return Promise.resolve(false);
  const gen = generation;
  if (!frisch && bahnenLauf && bahnenLauf.name === name && bahnenLauf.gen === gen) return bahnenLauf.versprechen;
  leseNr += 1;
  const meine = leseNr;
  const lauf = { name, gen, versprechen: null };
  lauf.versprechen = (async () => {
    try {
      let gelesen;
      try {
        gelesen = await holeDokument(name, undefined, true);
      } catch {
        // Ein Lesefehler ist kein „keine Bahn“: nichts merken. Der Export wartet (`automationBereit` bleibt `false`) und
        // fragt beim nächsten Mal wieder — ein Auftrag ohne die Fahrt, die im Dokument steht, wäre ein stilles Teilergebnis.
        return false;
      }
      if (gen !== generation || haken.projektName?.() !== name || meine !== leseNr) return false;
      // Versucht ist gelesen: Ein Projekt, das die Engine nicht kanonisch kennt, hat keine Bahn und sperrt nichts.
      bahnenStand = { name, generation: gen, gelesen: true };
      if (!gelesen) return false;
      uebernimmAlle(gelesen.doc);
      bahnenGeaendert();
      if (frisch || (bahnenSichtbar() && !zugLaeuft)) haken.neuZeichnen?.();
      return true;
    } finally {
      if (bahnenLauf === lauf) bahnenLauf = null;
    }
  })();
  bahnenLauf = lauf;
  return lauf.versprechen;
}

/**
 * Ist diese Spur eingefroren?
 *
 * Es gibt kein `GET format=freeze` (die Engine antwortet dort mit 400 und
 * einem Satz): Ob eine Spur eingefroren ist, steht an ihren Clips. Ein Clip
 * mit einer `Freeze`-Bearbeitung ist das Zeichen, das `format=freeze` selbst
 * setzt.
 */
function istEingefroren(doc, spurId) {
  const clips = Array.isArray(doc?.clips) ? doc.clips : [];
  return clips.some((c) => c.trackId === spurId
    && Array.isArray(c.processing)
    && c.processing.some((p) => p?.kind === 'freeze'));
}

/**
 * Schreibt die Punktliste einer Spur ins Dokument — ein Rückgängig-Schritt.
 *
 * Nachgebaut wird hier nichts — was die Engine geschrieben hat, ist die Wahrheit.
 */
/**
 * Der Schlüssel einer Punktliste: zwei Listen mit demselben Schlüssel zeigen dasselbe. Tick, Wert
 * und Kurve — die Kennung entsteht aus dem Tick und trägt nichts dazu.
 */
/**
 * Stellt einen Punktauftrag in die Reihe seines Projekts.
 *
 * @param {number} i der Platz der Spur auf der Fläche
 * @param {object[]} punkte die neue Punktliste, entstanden aus `s.punkte`
 * @param {string} wort wie der Schritt heißt (für die Standzeile)
 * @param {object} [s] die Bahn, aus der die Punkte entstanden sind — die der Geste, nicht die
 * von jetzt: Ein Zug, der nach einem Projektwechsel endet, hält noch die Bahn des alten Projekts
 */
async function schreiben(i, punkte, wort, s = editorStand(stand(i)), entfernen = false, rhythmusAktion = null) {
  const name = haken.projektName?.();
  const flaechenSpur = stand(i);
  const laneState = editorStand(s);
  const ziel = editorZiel(s);
  const bereich = automationBereich(ziel.parameter);
  if (laneState.verworfen || laneState.geladen === false) {
    melde(`${wort}: ${flaechenSpur.zielFehler || 'Das Ziel ist noch nicht bestätigt'} - nichts geschrieben`);
    return false;
  }
  const auftrag = {
    i,
    punkte,
    wort,
    name,
    generation: s.generation,
    spurId: ziel.spurId,
    ziel,
    bereich,
    editorLane: Boolean(flaechenSpur.editor && laneState === flaechenSpur.editor),
    laneState,
    entfernen,
    basis: schluesselVon(laneState.punkte, bereich, laneState.rhythmus),
    modus: laneState.modus,
    rhythmusAktion,
  };
  // Ohne Projekt läuft der Auftrag ohne Reihe in seine eigene Absage (`offenesProjekt` sagt es).
  if (!name) return schreibenImAuftrag(auftrag, null, false);
  if (auftrag.generation !== generation) {
    melde(`${wort}: Das Projekt oder die Fläche wurde inzwischen gewechselt — nichts geschrieben`);
    return false;
  }
  try {
    // In der Reihe dieses Projekts: Wer an dieselbe Datei schreibt — Fläche, Rolle,
    // Rückgängig —, stellt sich an; dieser Auftrag liest die Revision, wenn er dran ist.
    return await reiheFuer(name).lauf((ausweis) => schreibenImAuftrag(auftrag, ausweis, false));
  } catch (fehler) {
    melde(`${wort} ging nicht: ${fehler.message ?? fehler}`);
    return false;
  }
}

/**
 * Legt die Punkte eines Auftrags in ein kanonisches Dokument (ändert `doc`): die vorhandene Bahn bekommt sie, eine neue
 * entsteht, oder die Bahn geht weg. Ein Weg für zwei Zwecke: das Schreiben und die eigene Fassung, die bei einem
 * fremden Stand als Kopie angeboten wird.
 *
 * @returns {{ fehler: string }|{ laneId: string, neuePunkte: object[], frisch: boolean }}
 */
function punkteInsDokument(doc, auftrag, vorhanden, spurId) {
  const { punkte, wort, ziel, bereich } = auftrag;
  if (!Array.isArray(doc.automation)) doc.automation = [];
  if (auftrag.entfernen && !vorhanden) return { fehler: `${wort}: Diese Bahn gibt es nicht mehr` };
  // Die Kennung einer neuen Bahn ist eine gültige Objektkennung der Engine.
  const laneId = vorhanden?.id ?? automationLaneKennung({ ...ziel, spurId });
  if (!laneId) return { fehler: `${wort}: Für dieses Ziel entsteht keine gültige Bahnkennung — nichts geschrieben` };
  if (!vorhanden && doc.automation.some((lane) => lane?.id === laneId)) {
    return { fehler: `${wort}: Die Bahnkennung wird bereits von einem anderen Ziel verwendet` };
  }
  const neuePunkte = auftrag.entfernen ? [] : punkte.map((p) => insDokument(laneId, p, bereich));
  const stelle = doc.automation.findIndex((l) => l.id === laneId);
  const frisch = stelle < 0;
  if (auftrag.entfernen) {
    if (stelle < 0) return { fehler: `${wort}: Diese Bahn gibt es nicht mehr` };
    doc.automation.splice(stelle, 1);
  } else if (frisch) {
    const neu = {
      id: laneId,
      targetId: spurId,
      parameter: ziel.parameter,
      ...(ziel.effektId ? { effectId: ziel.effektId } : {}),
      enabled: true,
      mode: auftrag.modus,
      points: neuePunkte,
    };
    if (auftrag.rhythmusAktion) neu.rhythmus = auftrag.rhythmusAktion.wert;
    doc.automation.push(neu);
  } else {
    const geaendert = { ...doc.automation[stelle], points: neuePunkte };
    if (auftrag.rhythmusAktion) geaendert.rhythmus = auftrag.rhythmusAktion.wert;
    doc.automation[stelle] = geaendert;
  }
  return { laneId, neuePunkte, frisch };
}

/**
 * Beide behalten: Die eigene Fassung der Bahn — das kanonische Dokument mit den eigenen Punkten — geht als Angebot an
 * die Projektkarte, die sie auf Wunsch als Kopie sichert. Eine Seite ohne den Haken bleibt beim Satz.
 */
function bieteKopieAn(name, doc, satz) {
  try {
    haken.fassungAlsKopie?.({ alt: name, doc, was: 'deine Bahn', satz });
  } catch { /* ein Angebot, kein Schreiben: es darf den Auftrag nicht aufhalten */ }
}

/**
 * Der Auftrag, wenn er an der Reihe ist.
 *
 * @param {object} auftrag was beim Einreihen festgehalten wurde (siehe `schreiben`)
 * @param {object|null} ausweis der Ausweis aus der Reihe (`neuerAuftrag`): widerrufbar, mit Signal
 * @param {boolean} zweiterVersuch ob dies die Wiederholung nach einer 409 ist
 */
async function schreibenImAuftrag(auftrag, ausweis, zweiterVersuch) {
  const { i, punkte, wort, name, ziel, bereich } = auftrag;
  if (!name) {
    offenesProjekt();
    return false;
  }
  const nein = (satz) => {
    melde(satz);
    return false;
  };
  // Gilt der Auftrag noch? Das Projekt, die Generation der Bahnen, und der Ausweis der Reihe.
  const gilt = () => haken.projektName?.() === name
    && auftrag.generation === generation
    && (ausweis ? ausweis.gilt() : true);
  const gewechselt = `${wort}: Das Projekt oder die Fläche wurde inzwischen gewechselt — nichts geschrieben`;
  if (!gilt()) return ausweis && !ausweis.gilt() ? false : nein(gewechselt);
  if (haken.projektUngesichert?.()) return nein('Erst sichern — die Fläche hat ungesicherte Änderungen');
  const tat = tatBeginnen(name);
  if (tat === null) return nein('Erst sichern — die Fläche hat ungesicherte Änderungen');
  const gelesen = await holeDokument(name, ausweis?.signal);
  if (!gelesen) return false;
  // Nach jedem `await` wird neu gefragt.
  if (!gilt()) return ausweis && !ausweis.gilt() ? false : nein(gewechselt);
  const spurId = auftrag.spurId;
  if (!spurId || !rootAudioTrackIds(gelesen.doc).includes(spurId)) {
    return nein(`Spur ${i + 1}: gebundene Audiospur steht nicht mehr im Hauptarrangement - Ziel neu waehlen`);
  }
  const doc = gelesen.doc;
  if (ziel.effektId) {
    if (!effekteVonSpur(doc, spurId).some((effekt) => effekt.id === ziel.effektId)) {
      return nein(`Spur ${i + 1}: gebundener Effekt ist nicht mehr vorhanden - Ziel neu waehlen`);
    }
    if (spurMehrfachGenutzt(doc, spurId)) {
      return nein('Der Effekttrack wird von mehreren Abschnitten geteilt. Dieses Ziel ist nur lesbar.');
    }
  }
  const gefunden = automationLaneSuchen(doc, ziel);
  if (gefunden.mehrdeutig) return nein('Mehrere Automationsbahnen tragen dasselbe Ziel - nichts geschrieben');
  const vorhanden = gefunden.lane;
  const ist = schluesselVon(Array.isArray(vorhanden?.points)
    ? vorhanden.points.map((p) => ausDokument(p, bereich)) : [], bereich,
  automationRhythmusLesen(vorhanden?.rhythmus));
  if (ist !== auftrag.basis) {
    // Beide behalten: Die eigenen Punkte gehen nicht verloren. Bevor die Bahn den fremden Stand übernimmt, wird die
    // eigene Fassung gebaut — das Dokument, wie die Datei es jetzt hält, mit diesen Punkten darin — und der Karte als
    // Kopie angeboten.
    const eigen = JSON.parse(JSON.stringify(doc));
    const gelegt = punkteInsDokument(eigen, auftrag, automationLaneSuchen(eigen, ziel).lane, spurId);
    if (uebernimmDokument(i, doc)) {
      haken.neuZeichnen?.();
      bahnenGeaendert();
    }
    const satz = `${wort} ging nicht: Die Bahn hat sich inzwischen geändert (ein anderes Fenster, ein `
      + 'Rückgängig oder ein früherer Auftrag) — sie ist neu gelesen, bitte noch einmal';
    if (!gelegt.fehler) bieteKopieAn(name, eigen, `Die Bahn in „${name}" wurde inzwischen von anderer Seite geändert.`);
    return nein(gelegt.fehler ? satz : `${satz}. Deine Punkte bietet „Projekte…“ als Kopie an („Beide behalten“).`);
  }
  const s = stand(i);
  const gelegt = punkteInsDokument(doc, auftrag, vorhanden, spurId);
  if (gelegt.fehler) return nein(gelegt.fehler);
  const { laneId, neuePunkte, frisch } = gelegt;
  try {
    // Der Angelpunkt des Abgleichs: Auf diese Revision beginnt dieser Auftrag zu schreiben.
    if (ausweis) ausweis.erwartet = gelesen.revision;
    const frage = beginneVerlaufFrage(name, 'schreiben');
    const antwort = await fetch(adresse(name, gelesen.revision, 'kanonisch', frage), {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(doc),
      ...(ausweis ? { signal: ausweis.signal } : {}),
    });
    const text = await antwort.text();
    // Hier wird nichts mehr übernommen.
    if (ausweis && !ausweis.gilt()) return false;
    if (!antwort.ok) {
      // Ein Konflikt wird einmal nachgeholt, und das ist kein Überschreiben.
      // Zwischen Lesen und Schreiben kann die Autosicherung der Projektkarte dieselbe
      // Datei angefasst haben (`schnitt-projekte.js`, `sichereEinmal`).
      if (antwort.status === 409 && !zweiterVersuch) {
        // Im selben Platz der Reihe, nicht über `schreiben`: Das stellte sich hinter sich selbst an.
        // Die Wiederholung fragt alles noch einmal: Projekt, Generation, Spur und Inhalt.
        return schreibenImAuftrag(auftrag, ausweis, true);
      }
      // Zweimal 409 ist ein Kampf um dieselbe Datei: Die eigene Fassung (das gelesene Dokument mit diesen Punkten) geht
      // als Kopie an die Karte — sonst wäre sie mit dieser Meldung verloren.
      if (antwort.status === 409) bieteKopieAn(name, doc, `${wort} ging nicht: Bei der Engine lag ein anderer Stand.`);
      melde(antwort.status === 409
        ? `${wort} ging nicht: bei der Engine liegt ein anderer Stand — deine Punkte bietet „Projekte…“ als Kopie an`
        : `${wort} ging nicht: ${text}`);
      return false;
    }
    let daten = null;
    try { daten = JSON.parse(text); } catch { daten = null; }
    nimmVerlauf(daten, name, frage);
    // Die Quittung für den eigenen Auftrag: Die Datei hat jetzt die Revision der
    // Antwort, die Fläche (die Legacy-Sicht kennt keine Automation) ist unverändert.
    // Nur auf der Basis, die die Fläche kennt — sonst bleibt der Konflikt beim
    // nächsten Sichern, wie er ist.
    haken.quittiereTat?.(tat, gelesen.revision,
      antwort.headers.get('x-hades-revision') ?? daten?.revision ?? null,
      antwort.headers.get('x-hades-edit-revision') ?? daten?.editRevision ?? null);
    const zielState = auftrag.editorLane ? auftrag.laneState : s;
    if (!zielState) return nein(`${wort}: Zielansicht wurde inzwischen geschlossen`);
    zielState.laneId = auftrag.entfernen ? null : laneId;
    zielState.spurId = spurId;
    zielState.parameter = ziel.parameter;
    zielState.effectId = ziel.effektId ?? null;
    zielState.punkte = neuePunkte.map((p) => ausDokument(p, bereich));
    if (auftrag.rhythmusAktion) zielState.rhythmus = automationRhythmusLesen(auftrag.rhythmusAktion.wert);
    zielState.aktiv = frisch ? true : zielState.aktiv;
    zielState.geladen = true;
    // Eine gezeichnete Fahrt klingt: Sie ist jetzt gesichert, also geht sie mit dem nächsten Auftrag an die
    // Engine — und ein laufender Abspielkopf bekommt sie sofort nach.
    bahnenGeaendert();
    // Was er auch jetzt nicht kennt, sagt die Antwort mit Grund — und das gehört in denselben Satz.
    const nachsatz = daten?.bearbeitung === 'unbekannt'
      ? ` — Zurücknehmen geht hier nicht: ${verlaufAus(daten).grund || 'der Verlauf kennt diese Änderung nicht'}`
      : '';
    melde(`${wort}: ${zielState.punkte.length} Punkt${zielState.punkte.length === 1 ? '' : 'e'}${nachsatz}`);
    return true;
  } catch (fehler) {
    // Ein widerrufener Auftrag hat seine Anfrage selbst abgebrochen: Gesagt hat es die Reihe.
    if (ausweis && !ausweis.gilt()) return false;
    melde(`${wort} ging nicht: ${fehler.message ?? fehler}`);
    return false;
  }
}

/**
 * Nimmt die Zahlen einer Antwort — und gibt sie an alle anderen Schreiber der Seite weiter (Karte, Rolle): Wer
 * den Stapel bewegt, bewegt ihn für alle.
 *
 * Die Antwort gehört ihrer Sitzung.
 */
function nimmVerlauf(daten, name = null, frage = null) {
  if (!daten || typeof daten !== 'object') return;
  if (meldeVerlauf(daten, name, frage) === null) return;
  // Die Tiefe gehört zu dem Projekt, dessen Antwort sie ist: Eine Antwort für A, die erst eintrifft,
  // wenn B offen ist, stellte die Knöpfe von B auf die Tiefe von A.
  if (name === null || name === (haken.projektName?.() ?? null)) verlaufUebernehmen(verlaufAus(daten));
}

function verlaufUebernehmen(stand) {
  verlauf.rueckgaengig = stand.rueckgaengig;
  verlauf.wiederholen = stand.wiederholen;
}

function zeigeVerlaufKnoepfe() {
  for (const zurueck of document.querySelectorAll('[data-rolle="auto-rueckgaengig"]')) {
    zurueck.disabled = verlauf.rueckgaengig <= 0;
    zurueck.setAttribute('aria-label', verlauf.rueckgaengig > 0
      ? `Letzte Änderung zurücknehmen (${verlauf.rueckgaengig} im Stapel)`
      : 'Nichts zurückzunehmen');
  }
  for (const vor of document.querySelectorAll('[data-rolle="auto-wiederholen"]')) {
    vor.disabled = verlauf.wiederholen <= 0;
    vor.setAttribute('aria-label', verlauf.wiederholen > 0
      ? `Zurückgenommenes wiederholen (${verlauf.wiederholen} im Stapel)`
      : 'Nichts zu wiederholen');
  }
}

/** Fragt die Engine nach der Tiefe ihres Stapels und gibt die Revision zurück. */
async function verlaufHolen(name, signal = undefined) {
  // Wem die Antwort gehört, wird beim Absenden festgehalten.
  const frage = beginneVerlaufFrage(name, 'lesen');
  try {
    const gelesen = await fetch(adresse(name, null, 'bearbeitung', frage), signal ? { signal } : undefined);
    if (!gelesen.ok) return null;
    const daten = await gelesen.json();
    // Ein widerrufener Auftrag nimmt nichts mehr an.
    if (signal?.aborted) return null;
    nimmVerlauf(daten, name, frage);
    return typeof daten.revision === 'string' ? daten.revision : null;
  } catch {
    return null;
  }
}

/**
 * Nimmt einen Schritt zurück oder wieder vor — in der Engine, über den einen Weg der Seite.
 */
async function fahre(tat) {
  const name = offenesProjekt();
  if (!name) return;
  if (typeof haken.verlaufFahren !== 'function') {
    melde('Diese Seite reicht den Verlauf noch nicht an die Engine weiter — Rückgängig geht hier nicht.');
    return;
  }
  try {
    const r = await haken.verlaufFahren(tat, {});
    if (!r.ok) {
      melde(r.satz);
      return;
    }
    melde(`${tat === 'rueckgaengig' ? 'Zurückgenommen' : 'Wiederholt'}: ${r.schritt}`
      + `${r.flaeche ? '' : ' — die Fläche wurde nicht ersetzt, die Standzeile sagt warum'}`);
  } catch (fehler) {
    melde(`Verlauf nicht gefahren: ${fehler.message ?? fehler}`);
  }
}

/**
 * Schreibt den Modus — der eine Weg über `format=automation`.
 *
 * Mit leerer Punktliste: Der Aufzeichner hat dann keine Spanne, gibt die
 * Punkte unverändert zurück und setzt nur `mode`. Genau das steht in
 * `antwort_automation_sichern`.
 */
async function modusSchreiben(i, modus) {
  if (!MODI.some(([wert]) => wert === modus)) return;
  handAbbrechen(i, haende.get(i), true);
  const name = offenesProjekt();
  if (!name) return;
  const s = stand(i);
  if (!s.laneId || !s.punkte.length) {
    // Ohne Spur im Dokument gibt es nichts zu setzen — der Modus geht beim
    // ersten Punkt mit hinaus.
    s.modus = modus;
    melde(`Modus ${modus} — er geht mit dem ersten Punkt ins Dokument`);
    return;
  }
  // Beim Einreihen gebunden: das Projekt, die Generation und die Kennung der Bahn. Der
  // Auftrag liest sie nie aus dem Zustand von jetzt — der kann ein anderes Projekt meinen.
  const auftrag = { i, modus, name, generation: s.generation, laneId: s.laneId };
  try {
    // In der Reihe dieses Projekts — wie jedes Schreiben dieser Datei.
    await reiheFuer(name).lauf((ausweis) => modusImAuftrag(auftrag, ausweis));
  } catch (fehler) {
    melde(`Modus ging nicht: ${fehler.message ?? fehler}`);
  }
}

/** Die vier Aufzeichnungsarten als Liste `[wert, Wort]` — für das Menü in der Spur-Ansicht des Inspektors. */
export const AUTOMATION_MODI = MODI;

/** Der Modus einer Spur, wie die Klappe im Kopf ihn zeigt. */
export function automationModus(i) {
  return stand(i).modus;
}

/**
 * Stellt den Modus einer Spur — derselbe Weg wie das Menü in der Klappe (`modusSchreiben`): ein Schritt im Verlauf der
 * Engine, und ohne gesichertes Projekt sagt die Standzeile, warum es nicht geht.
 */
export function automationModusSetzen(i, modus) {
  return modusSchreiben(i, modus);
}

async function modusImAuftrag(auftrag, ausweis) {
  const { i, modus, name, laneId } = auftrag;
  const gilt = () => haken.projektName?.() === name && auftrag.generation === generation
    && (ausweis ? ausweis.gilt() : true);
  if (!gilt()) {
    if (!ausweis || ausweis.gilt()) melde('Modus: Das Projekt oder die Fläche wurde inzwischen gewechselt — nichts geschrieben');
    return;
  }
  const s = stand(i);
  const tat = tatBeginnen(name);
  if (tat === null) {
    melde('Erst sichern — die Fläche hat ungesicherte Änderungen');
    return;
  }
  const revision = await verlaufHolen(name, ausweis?.signal);
  if (!gilt()) return;
  if (!revision) {
    melde(`Projekt „${name}" nicht lesbar — erst sichern.`);
    return;
  }
  try {
    if (ausweis) ausweis.erwartet = revision;
    const frage = beginneVerlaufFrage(name, 'schreiben');
    const antwort = await fetch(adresse(name, revision, 'automation', frage), {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ spur: laneId, modus, punkte: [] }),
      ...(ausweis ? { signal: ausweis.signal } : {}),
    });
    const text = await antwort.text();
    if (ausweis && !ausweis.gilt()) return;
    if (!antwort.ok) {
      melde(`Modus ging nicht: ${text}`);
      return;
    }
    let daten = null;
    try { daten = JSON.parse(text); } catch { daten = null; }
    nimmVerlauf(daten, name, frage);
    // Die Quittung für den eigenen Auftrag (siehe `schreiben`).
    haken.quittiereTat?.(tat, revision,
      antwort.headers.get('x-hades-revision') ?? daten?.revision ?? null,
      antwort.headers.get('x-hades-edit-revision') ?? daten?.editRevision ?? null);
    s.modus = modus;
    if (modus === 'write' && transportLaeuft() && transportTake.name === name) {
      s.writeAb = handKopfTakt();
      handGreifen(i, handLetzter.get(i) ?? 1);
      const hand = haende.get(i);
      if (hand) hand.haelt = false;
    }
    // Der Modus ist ein Schritt. Was der Dienst trotzdem nicht kennt, sagt die Antwort mit
    // Grund — das steht hier als Satz, damit niemand es erst am leeren Stapel merkt.
    const nachsatz = daten?.bearbeitung === 'unbekannt'
      ? ` — Zurücknehmen geht hier nicht: ${verlaufAus(daten).grund || 'der Verlauf kennt diese Änderung nicht'}`
      : '';
    melde(`Spur ${i + 1}: Modus ${modus}, zuständig ${daten?.zustaendigkeit ?? 'arrangement'}${nachsatz}`);
    haken.neuZeichnen?.();
  } catch (fehler) {
    // Widerrufen: Die Reihe hat es gesagt und gleicht ab.
    if (ausweis && !ausweis.gilt()) return;
    melde(`Modus ging nicht: ${fehler.message ?? fehler}`);
  }
}

// ── Der Take der Hand

/**
 * Schreibt die Fahrt der Hand in die Bahn — ein Rückgängig-Schritt, über denselben Weg wie der Modus (`format=automation`).
 *
 * Gelesen, gerechnet und entschieden wird in der Engine. Gebunden wird beim Einreihen, was dem Take gehört (Projekt,
 * Generation, Kennung der Bahn) — wie bei jedem Schreiben dieser Datei.
 */
async function aufzeichnen(i, hand, bis) {
  if (!handGilt(i, hand)) return;
  const auftrag = {
    i, name: hand.name, laneId: hand.laneId, spurId: hand.spurId, generation: hand.generation,
    sitzungTeil: hand.sitzungTeil, modus: hand.modus,
    punkte: hand.aufnahme.map((p) => ({ takt: p.takt, wert: p.wert })),
    ...(hand.modus === 'touch' ? { loslassenTakt: bis } : { bisTakt: bis }),
  };
  try {
    await reiheFuer(auftrag.name).lauf((ausweis) => aufzeichnenImAuftrag(auftrag, ausweis));
  } catch (fehler) {
    melde(`Die Fahrt der Hand ist nicht aufgezeichnet: ${fehler.message ?? fehler}`);
  }
}

async function aufzeichnenImAuftrag(auftrag, ausweis) {
  const { i, name, laneId, punkte } = auftrag;
  const gilt = () => handGilt(i, auftrag) && (ausweis ? ausweis.gilt() : true);
  if (!gilt()) {
    if (!ausweis || ausweis.gilt()) melde('Aufzeichnung: Das Projekt oder die Fläche wurde inzwischen gewechselt — nichts geschrieben');
    return;
  }
  const tat = tatBeginnen(name);
  if (tat === null) {
    melde('Die Fahrt der Hand ist nicht aufgezeichnet: erst sichern — die Fläche hat ungesicherte Änderungen');
    return;
  }
  const revision = await verlaufHolen(name, ausweis?.signal);
  if (!gilt()) return;
  if (!revision) {
    melde(`Projekt „${name}" nicht lesbar — die Fahrt der Hand ist nicht aufgezeichnet.`);
    return;
  }
  try {
    if (ausweis) ausweis.erwartet = revision;
    const frage = beginneVerlaufFrage(name, 'schreiben');
    const antwort = await fetch(adresse(name, revision, 'automation', frage), {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ spur: laneId, modus: auftrag.modus, punkte,
        ...(auftrag.modus === 'touch' ? { loslassenTakt: auftrag.loslassenTakt } : { bisTakt: auftrag.bisTakt }) }),
      ...(ausweis ? { signal: ausweis.signal } : {}),
    });
    const text = await antwort.text();
    if (!gilt()) return;
    if (!antwort.ok) {
      melde(antwort.status === 409
        ? 'Die Fahrt der Hand ist nicht aufgezeichnet: bei der Engine liegt ein anderer Stand'
        : `Die Fahrt der Hand ist nicht aufgezeichnet: ${text}`);
      return;
    }
    let daten = null;
    try { daten = JSON.parse(text); } catch { daten = null; }
    nimmVerlauf(daten, name, frage);
    haken.quittiereTat?.(tat, revision, antwort.headers.get('x-hades-revision') ?? daten?.revision ?? null,
      antwort.headers.get('x-hades-edit-revision') ?? daten?.editRevision ?? null);
    // Die Tiefe des Stapels kommt nach dem Schreiben noch einmal von der Engine: Die Antwort von `format=automation` nennt sie
    // nicht (nur `bearbeitung` als Wort).
    await verlaufHolen(name, ausweis?.signal);
    if (!gilt()) return;
    // Die Bahn kommt aus dem Dokument zurück, nicht aus einer eigenen Rechnung: Welche Punkte der Aufzeichner behalten
    // hat, entscheidet die Engine. `laden` setzt `bahnenGeaendert` — der nächste Plan trägt die aufgezeichnete Fahrt.
    const gelesen = await laden(i, false);
    if (!gilt()) return;
    const nachsatz = daten?.bearbeitung === 'unbekannt'
      ? ` — Zurücknehmen geht hier nicht: ${verlaufAus(daten).grund || 'der Verlauf kennt diese Änderung nicht'}`
      : '';
    melde(`Spur ${i + 1}: Fahrt der Hand aufgezeichnet — ${daten?.punkte ?? stand(i).punkte.length} Punkte in der Bahn${nachsatz}`);
    if (gelesen) haken.neuZeichnen?.();
  } catch (fehler) {
    if (!gilt()) return;
    melde(`Die Fahrt der Hand ist nicht aufgezeichnet: ${fehler.message ?? fehler}`);
  }
}

// ── Einfrieren und Auftauen ────────────────────────────────────────────

/**
 * Friert eine Spur ein: erst rendern, dann `format=freeze`.
 *
 * Gerendert wird hier nichts selbst. `format=freeze` verlangt eine schon geschriebene
 * Spurdatei und sagt das auch so; den Stem macht `schnittRendern` mit `stems`.
 */
async function einfrieren(i) {
  const name = offenesProjekt(true, true,
    'Einfrieren geht nur im gesicherten Projekt — erst in der Projektkarte sichern, dann einfrieren');
  if (!name) return;
  if (frost) {
    melde('Es friert schon eine Spur ein — einen Moment');
    return;
  }
  // Vor dem ersten `await`: Die Fläche, auf die der Klick sich bezieht.
  const flaeche = haken.projektStand ? haken.projektStand() : null;
  // Der Wartestand sperrt einen zweiten Klick, solange die Datei gelesen wird.
  const meins = { spur: i, id: null, name, start: null };
  frost = meins;
  const ab = (satz) => {
    if (frost === meins) frost = null;
    stand(i).laeuft = false;
    melde(satz);
    haken.neuZeichnen?.();
  };
  // Rendern und Einfrieren nehmen dieselbe vollständige Audiomenge — oder die Operation sagt ab, bevor sie etwas
  // schreibt. Hier steht die Ursache, mit Namen.
  const verborgen = typeof haken.spurNichtDargestellt === 'function' ? haken.spurNichtDargestellt(i) : [];
  if (verborgen.length) {
    const erster = verborgen[0];
    const satz = verborgen.length === 1
      ? `Spur ${i + 1} trägt den Clip „${erster.name}“ (${erster.grund}), den die Fläche nicht zeigt — er fehlte im Stem`
      : `Spur ${i + 1} trägt ${verborgen.length} Clips, die die Fläche nicht zeigt (zuerst „${erster.name}“: `
        + `${erster.grund}) — sie fehlten im Stem`;
    ab(`Einfrieren geht hier nicht: ${satz}, und die Originale kämen aus dem Klang. Nichts eingefroren`);
    return;
  }
  const gelesen = await holeDokument(name);
  if (frost !== meins) return; // ein anderes Projekt hat die Fläche übernommen (automationVergessen)
  if (!gelesen) {
    frost = null;
    return;
  }
  const spurId = spurIdVon(gelesen.doc, i);
  if (!spurId) {
    ab(`Spur ${i + 1} steht im gesicherten Projekt nicht — erst sichern`);
    return;
  }
  // Der Inhalt der Spur, aus der gerendert wird, muss der Inhalt der Spur sein, an die geschrieben wird.
  // Die Fläche kennt ihre Spuren als Platz und Name, die Datei als Kennung.
  const inhaltDatei = spurInhaltAusDokument(gelesen.doc, spurId);
  const inhaltFlaeche = haken.spurInhalt ? haken.spurInhalt(i) : null;
  if (inhaltFlaeche && !spurInhaltGleich(inhaltFlaeche, inhaltDatei)) {
    ab(`Einfrieren abgebrochen: Spur ${i + 1} in diesem Fenster ist nicht die Spur ${i + 1} in der Datei `
      + '(ein anderes Fenster hat die Spuren umsortiert oder verändert) — erst neu laden');
    return;
  }
  // Der Vergleich darüber sagt, ob Platz und Kennung dieselbe Spur meinen — Dateiname, Anfang und Länge —, nicht, ob
  // die Spur noch dasselbe klingt. Hier wird aus der Fläche und aus der Sicht der Datei (beide durch dasselbe
  // `lesen()`) gebildet, was die Spur klingen lässt — voller Pfad, Quelloffset, Pegel, Tonhöhe, Polarität, Zeitlage,
  // Blenden, Tempoangleich, Verarbeitung der Spur, sichtbare und durchgereichte Clips —, und nur wenn beide dasselbe
  // sagen, wird gerendert.
  let schnappschuss = null;
  if (typeof haken.spurSchnappschuss === 'function') {
    const sicht = await holeSicht(name);
    if (frost !== meins) return; // ein anderes Projekt hat die Fläche übernommen (automationVergessen)
    if (!sicht) {
      ab('Einfrieren abgebrochen: Die Sicht der Datei ließ sich nicht lesen');
      return;
    }
    if (sicht.revision !== gelesen.revision) {
      ab('Einfrieren abgebrochen: Die Datei hat sich beim Lesen geändert — noch einmal einfrieren');
      return;
    }
    schnappschuss = spurSchnappschuss(lesen(sicht.text), i);
    const unterschied = schnappschussUnterschied(haken.spurSchnappschuss(i), schnappschuss);
    if (unterschied !== null) {
      ab(`Einfrieren abgebrochen: Spur ${i + 1} sieht in der Datei anders aus als in diesem Fenster (${unterschied}) — `
        + 'ein anderes Fenster hat sie verändert; erst neu laden, dann einfrieren');
      return;
    }
  }
  // Die Revision der Datei beim Klick, nicht die der Fläche. Die Fläche liegt nach einem
  // Schritt der Piano-Roll oder einem Rückgängig der Bahn hinter der Datei (beide schreiben
  // ohne Quittung); eine Regel „Datei = Fläche“ verweigerte dann jedes Einfrieren.
  const start = flaeche
    ? { ...flaeche, spurId, dateiRevision: gelesen.revision, spurInhalt: inhaltDatei, schnappschuss }
    : null;
  if (start) {
    // Die Fläche darf sich während des Lesens nicht bewegt haben — sonst gälte der Stem für
    // einen Stand, den niemand gemeint hat.
    const urteil = frostBasisGilt(start, haken.projektStand(), {
      revision: gelesen.revision, spurId, spurInhalt: inhaltDatei,
    });
    if (!urteil.ok) {
      ab(urteil.satz);
      return;
    }
  }
  // Fingerprint und Bearbeitungsnummer stammen gemeinsam aus dem gerade geprueften Dokument.
  const id = haken.rendernStems?.(i, {
    name: gelesen.name, revision: gelesen.revision, editRevision: gelesen.doc.editRevision,
  });
  if (id === null || id === undefined) {
    ab('Einfrieren geht nicht — keine Verbindung oder nichts auf der Fläche');
    return;
  }
  frost = { spur: i, id, name, start };
  stand(i).laeuft = true;
  haken.neuZeichnen?.();
  melde(`Spur ${i + 1} wird eingefroren — der Stem rendert …`);
}

/**
 * Die Absage auf den Renderauftrag des Einfrierens: Der Stem ließ sich nicht rendern.
 *
 * Gerufen aus der Ereignisschleife von `schnitt.js`. Gibt `true` zurück, wenn dieser Bericht zu einem laufenden
 * Einfrieren gehörte.
 */
export function automationFehler(ereignis) {
  // Nur die Absage auf den eigenen Renderauftrag: Wessen Nummer es nicht ist, dem gehört der Zustand nicht.
  if (!frost || frost.id === null || ereignis?.id !== frost.id) return false;
  const auftrag = frost;
  frost = null;
  stand(auftrag.spur).laeuft = false;
  melde(`Einfrieren fehlgeschlagen: ${ereignis.message ?? 'der Stem ließ sich nicht rendern'}`);
  haken.neuZeichnen?.();
  return true;
}

/**
 * Die zweite Hälfte: Der Stem liegt, jetzt das Dokument.
 *
 * Gerufen aus der Ereignisschleife von `schnitt.js`. Gibt `true` zurück,
 * wenn dieser Bericht zu einem laufenden Einfrieren gehörte.
 */
export function automationFertig(ereignis) {
  if (!frost || ereignis?.id !== frost.id) return false;
  const auftrag = frost;
  frost = null;
  stand(auftrag.spur).laeuft = false;
  const dateien = Array.isArray(ereignis.dateien) ? ereignis.dateien : [];
  const meine = dateien.find((d) => Number.isInteger(d?.spur) && d.spur === auftrag.spur);
  if (!meine) {
    // Eine stumme, weggesolote oder am Faderfuss stehende Spur bekommt keine Datei —
    // das ist kein Fehler des Renderns, sondern eine leere Spur.
    melde(`Spur ${auftrag.spur + 1} hat keinen Stem — sie ist stumm oder leer`);
    haken.neuZeichnen?.();
    return true;
  }
  void frostSchreiben(auftrag, meine);
  return true;
}

async function frostSchreiben(auftrag, datei) {
  const verwirf = (satz) => {
    melde(satz);
    stand(auftrag.spur).laeuft = false;
    haken.neuZeichnen?.();
  };
  // Der Stem gehört zu dem Stand beim Klick.
  if (auftrag.start) {
    // Nur die Fläche wird hier gefragt: Die Datei ist noch nicht gelesen, ihr Teil des Urteils
    // bekommt darum die eigenen Werte des Klicks zurück und kann nicht anschlagen.
    const urteil = frostBasisGilt(auftrag.start, haken.projektStand(), {
      revision: auftrag.start.dateiRevision,
      spurId: auftrag.start.spurId,
      spurInhalt: auftrag.start.spurInhalt,
    });
    if (!urteil.ok) {
      verwirf(urteil.satz);
      return;
    }
  }
  // Der Ausweis steht hier, unmittelbar vor dem Lesen — nicht beim Klick auf
  // „Einfrieren". Sonst ersetzte die geladene Sicht, was seit dem Klick an der
  // Fläche geändert wurde.
  const tat = tatBeginnen(auftrag.name);
  if (tat === null) {
    verwirf('Einfrieren wartet: die Fläche wurde während des Renderns bearbeitet — '
      + 'erst sichern, dann noch einmal einfrieren');
    return;
  }
  const gelesen = await holeDokument(auftrag.name);
  if (!gelesen) return;
  // Die Spur kommt aus dem Auftrag, nicht aus dem Index von jetzt — und die Datei muss
  // dieselbe sein wie beim Klick (Revision) und die Spur noch dieselbe Kennung tragen.
  const spurId = auftrag.start ? auftrag.start.spurId : spurIdVon(gelesen.doc, auftrag.spur);
  if (!spurId) {
    melde(`Spur ${auftrag.spur + 1} steht im gesicherten Projekt nicht`);
    return;
  }
  if (auftrag.start) {
    const spurJetzt = spurIdVon(gelesen.doc, auftrag.spur);
    const urteil = frostBasisGilt(auftrag.start, haken.projektStand(), {
      revision: gelesen.revision,
      spurId: spurJetzt,
      // Derselbe Schnappschuss wie beim Klick.
      spurInhalt: spurInhaltAusDokument(gelesen.doc, auftrag.start.spurId),
    });
    if (!urteil.ok) {
      verwirf(urteil.satz);
      return;
    }
  }
  await frostTat(auftrag.name, gelesen.revision, {
    spur: spurId,
    aktion: 'einfrieren',
    datei: String(datei.pfad).replace(/\\/g, '/'),
    dauerS: Number(datei.dauerS) || 0,
    ...(datei.renderHerkunft === undefined ? {} : { renderHerkunft: datei.renderHerkunft }),
  }, 'Eingefroren', auftrag.spur, tat);
}

function auftauen(i) {
  const name = offenesProjekt(true, true,
    'Auftauen geht nur im gesicherten Projekt — erst in der Projektkarte sichern, dann auftauen');
  if (!name) return;
  const tat = tatBeginnen(name);
  if (tat === null) {
    melde('Erst sichern — die Fläche hat ungesicherte Änderungen');
    return;
  }
  // Beim Klick gebunden: die Generation der Bahnen und die Kennung der Spur.
  const gen = generation;
  const meineSpur = stand(i).spurId;
  void (async () => {
    const gelesen = await holeDokument(name);
    if (!gelesen) return;
    if (gen !== generation || haken.projektName?.() !== name) {
      melde('Auftauen: Das Projekt oder die Fläche wurde inzwischen gewechselt — nichts geändert');
      return;
    }
    const spurId = spurIdVon(gelesen.doc, i);
    if (!spurId) {
      melde(`Spur ${i + 1} steht im gesicherten Projekt nicht`);
      return;
    }
    if (meineSpur && spurId !== meineSpur) {
      melde(`Auftauen: Spur ${i + 1} steht im Projekt nicht mehr an derselben Stelle — nichts geändert`);
      return;
    }
    await frostTat(name, gelesen.revision, { spur: spurId, aktion: 'auftauen' }, 'Aufgetaut', i, tat);
  })();
}

async function frostTat(name, revision, rumpf, wort, spurNr, tat) {
  const warOffen = stand(spurNr).offen;
  try {
    const antwort = await fetch(adresse(name, revision, 'freeze'), {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(rumpf),
    });
    const text = await antwort.text();
    if (!antwort.ok) {
      melde(`${wort} ging nicht: ${text}`);
      return;
    }
    // Die Clips haben sich bewegt — die Fläche holt sich den neuen Stand,
    // statt ihn nachzubauen (dieselbe Regel wie bei den Abschnitten).
    //
    // Und danach wird die Bahn neu gelesen, nicht aus dem Gedächtnis hergestellt:
    // `ladeFlaecheNeu` ruft `verlaufLeeren()`, und das leert auch diesen Speicher
    // hier.
    const uebernommen = await haken.flaecheNeuLaden?.(name, wort, tat);
    if (haken.projektName?.() === name) {
      // Die Tiefe des Stapels kommt nach dem Schreiben von der Engine: Die Antwort von `format=freeze` nennt nur das Wort
      // `bearbeitung`, und `flaecheNeuLaden` hat den Verlauf eben geleert.
      await verlaufHolen(name);
      stand(spurNr).offen = warOffen;
      await laden(spurNr, false);
      haken.neuZeichnen?.();
    }
    if (uebernommen !== false) melde(`${wort}: Spur ${spurNr + 1}`);
  } catch (fehler) {
    melde(`${wort} ging nicht: ${fehler.message ?? fehler}`);
  }
}

// ── Der Griff im Spurkopf ──────────────────────────────────────────────

/** Ordnet die offene Automationsklappe an, ohne Projekt- oder Ansichtswerte zu speichern.
 * Bei geringer Höhe ersetzt sie vorübergehend die Bibliothek. Der Kopf und die Bahn
 * bleiben daneben frei; Rollen darf sie nicht unter das klebende Lineal schieben.
 */
export function automationsklappenAnordnen(insBild = false) {
  const koerper = document.querySelector('.schnitt-koerper');
  const flaeche = document.querySelector('.schnitt-flaeche');
  if (!koerper || !flaeche) return;
  // Eine ganze Spur mit ihrer Bahn und dem Master braucht einen wirklichen Platz.
  // Unterhalb dieser Höhe rollt die Seite, statt die Ziele zwischen zwei Leisten einzuklemmen.
  const start = flaeche.getBoundingClientRect();
  const master = flaeche.closest('.schnitt-arbeitsplatz')?.querySelector(':scope > .schnitt-master');
  let leistenUnten = start.top + flaeche.clientTop;
  for (const leiste of flaeche.querySelectorAll('.schnitt-lineal, .schnitt-nah-leiste, .schnitt-zeitachse-feld')) {
    const r = leiste.getBoundingClientRect();
    if (r.height) leistenUnten = Math.max(leistenUnten, r.bottom);
  }
  let arbeitHoehe = 0;
  for (const bahn of flaeche.querySelectorAll('.schnitt-auto-reihe')) {
    const spur = bahn.previousElementSibling;
    if (spur?.classList.contains('schnitt-spur')) {
      arbeitHoehe = Math.max(arbeitHoehe, spur.getBoundingClientRect().height + bahn.getBoundingClientRect().height);
    }
  }
  const masterHoehe = master?.getBoundingClientRect().height ?? 0;
  const rollbalken = flaeche.offsetHeight - flaeche.clientHeight;
  koerper.style.minHeight = arbeitHoehe
    ? (leistenUnten - start.top + arbeitHoehe + masterHoehe + rollbalken + 2) + 'px' : '';
  const zug = flaeche.querySelector('.schnitt-spur-auto[open]');
  delete koerper.dataset.autoDock;
  if (!zug) return;
  const feld = zug.querySelector('.schnitt-spur-auto-feld');
  const kopf = zug.closest('.schnitt-spur-kopf');
  const spur = zug.closest('.schnitt-spur');
  if (!feld || !kopf || !spur) return;
  delete feld.dataset.andockt;
  const titel = feld.querySelector('.schnitt-auto-dock-kopf');
  if (titel) titel.hidden = true;
  const kasten = flaeche.getBoundingClientRect();
  let oben = kasten.top + flaeche.clientTop;
  for (const leiste of flaeche.querySelectorAll('.schnitt-lineal, .schnitt-nah-leiste, .schnitt-zeitachse-feld')) {
    const r = leiste.getBoundingClientRect();
    if (r.height) oben = Math.max(oben, r.bottom);
  }
  const kastenUnten = Math.min(window.innerHeight, kasten.top + flaeche.clientTop + flaeche.clientHeight);
  const masterRect = master?.getBoundingClientRect();
  const unten = masterRect?.height ? Math.min(kastenUnten, masterRect.top) : kastenUnten;
  const kopfRect = kopf.getBoundingClientRect();
  const feldRect = feld.getBoundingClientRect();
  const bahn = spur.nextElementSibling?.classList.contains('schnitt-auto-reihe') ? spur.nextElementSibling : null;
  const bahnUnten = bahn ? bahn.getBoundingClientRect().bottom : kopfRect.bottom;
  const lage = automationsKlappenLage({ oben, unten, kopfOben: kopfRect.top,
    kopfUnten: kopfRect.bottom, feldHoehe: feldRect.height, bahnUnten });
  if (lage.andocken) {
    koerper.dataset.autoDock = 'true';
    feld.dataset.andockt = 'true';
    if (titel) titel.hidden = false;
    const links = koerper.getBoundingClientRect().left + 8;
    feld.style.setProperty('--auto-links', links + 'px');
    feld.style.setProperty('--auto-oben', (kasten.top + 4) + 'px');
    feld.style.setProperty('--auto-hoehe', Math.max(80, kastenUnten - kasten.top - 8) + 'px');
  }
  // Nur die bewusste Öffnung bewegt den Ausschnitt. Neubau/Status/Rollen behalten ihn.
  if (insBild && Math.abs(lage.versatz) > 0.5) flaeche.scrollTop += lage.versatz;
}

function automationsKlappenLage({ oben, unten, kopfOben, kopfUnten, feldHoehe, bahnUnten }) {
  const andocken = kopfUnten - kopfOben + feldHoehe > unten - oben;
  const zielUnten = andocken ? bahnUnten : Math.max(bahnUnten, kopfUnten + feldHoehe);
  // Die Kopfoberkante hat Vorrang, wenn sogar Kopf und Bahn höher als der freie Ausschnitt sind.
  const versatz = Math.min(kopfOben - oben, Math.max(0, zielUnten - unten));
  return { andocken, versatz };
}

/**
 * Die Automationsklappe im Kopf der Spur — Zeile 1, neben der EQ-Klappe.
 *
 * Eine Klappe und keine vierte Kopfzeile. Das Kopfraster hat drei Zeilen und
 * drei Spalten, und alle neun Felder sind belegt.
 */
export function baueAutomationsgriff(i) {
  const s = stand(i);
  const zug = document.createElement('details');
  zug.className = 'schnitt-spur-auto';
  // Die Klappe bleibt offen, wenn die Fläche sich neu aufbaut. Jedes Rollen zeichnet die Spuren nach 120 ms neu (`rollZeichner` in
  // `schnitt.js`), und ein frisch gebauter `details` ist zu. Das Feld unter dem Kopf der letzten Spur ragt aber über den unteren Rand
  // hinaus, man muss rollen, um es ganz zu sehen.
  if (s.klappeOffen) zug.open = true;

  const griff = document.createElement('summary');
  griff.className = 'schnitt-spur-auto-griff';
  griff.dataset.rolle = 'auto';
  griff.textContent = 'A';
  zug.append(griff);

  // Der Zustand am Griff, auch zugeklappt: Eine Spur mit Punkten oder mit
  // Frost sieht sonst aus wie eine unangetastete. Über Form und Schrift,
  // nicht über Farbe allein (WCAG 1.4.1).
  const gestellt = s.punkte.length > 0 || s.eingefroren;
  zug.dataset.gestellt = String(gestellt);
  zug.dataset.frost = String(s.eingefroren);
  griff.setAttribute('aria-label', `Automation der Spur ${i + 1}`
    + (s.eingefroren ? ' — eingefroren' : '')
    + (s.punkte.length ? ` — ${s.punkte.length} Punkte` : ' — keine Punkte'));

  const feld = document.createElement('div');
  feld.className = 'seq-zug-feld schnitt-spur-auto-feld';

  const dockKopf = document.createElement('div');
  dockKopf.className = 'schnitt-auto-dock-kopf';
  dockKopf.hidden = true;
  const dockTitel = document.createElement('span');
  dockTitel.textContent = `Automation · Spur ${i + 1}`;
  const schliessen = document.createElement('button');
  schliessen.type = 'button';
  schliessen.className = 'schnitt-auto-knopf';
  schliessen.dataset.rolle = 'auto-schliessen';
  schliessen.textContent = 'Schließen';
  schliessen.setAttribute('aria-label', `Automation der Spur ${i + 1} schließen`);
  const zuklappen = () => {
    zug.open = false;
    s.klappeOffen = false;
    automationsklappenAnordnen();
    griff.focus({ preventScroll: true });
  };
  schliessen.addEventListener('click', zuklappen);
  feld.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape') return;
    e.preventDefault();
    e.stopPropagation();
    handAbbrechen(i, haende.get(i), true);
    zuklappen();
  });
  dockKopf.append(dockTitel, schliessen);
  feld.append(dockKopf);

  // 1 Die Bahn zeigen
  const bahn = document.createElement('button');
  bahn.type = 'button';
  bahn.className = 'schnitt-auto-knopf';
  bahn.dataset.rolle = 'auto-bahn';
  const bahnBereich = automationBereich(s.editor?.parameter ?? PARAMETER);
  bahn.textContent = s.offen ? 'Bahn ausblenden' : `${bahnBereich.name} zeigen`;
  bahn.setAttribute('aria-pressed', String(s.offen));
  bahn.addEventListener('click', () => {
    void bahnSchalten(i);
  });
  feld.append(bahn);

  // Feste Zielauswahl: Spurpegel/-filter oder ein konkretes Effektobjekt per stabiler ID.
  const zielZeile = document.createElement('div');
  zielZeile.className = 'schnitt-auto-zeile schnitt-auto-zielzeile';
  const zielMarke = document.createElement('label');
  zielMarke.className = 'seq-zug-schild';
  zielMarke.textContent = 'Ziel';
  zielMarke.htmlFor = `schnitt-auto-ziel-${i}`;
  const zielSelect = document.createElement('select');
  zielSelect.className = 'seq-zug-typ';
  zielSelect.id = `schnitt-auto-ziel-${i}`;
  zielSelect.dataset.rolle = 'auto-ziel';
  const zielGebunden = Boolean(s.ziel?.spurId);
  if (!zielGebunden) {
    const lade = document.createElement('option');
    lade.value = zielWert(s.ziel);
    lade.textContent = 'Ziele werden aus dem Projekt gelesen …';
    lade.disabled = true;
    zielSelect.append(lade);
  }
  for (const option of s.zielOptionen) {
    const eintrag = document.createElement('option');
    eintrag.value = zielWert(option);
    eintrag.textContent = option.name;
    eintrag.disabled = option.gesperrt === true;
    zielSelect.append(eintrag);
  }
  if (zielGebunden && !s.zielOptionen.some((option) => zielWert(option) === zielWert(s.ziel))) {
    const alt = document.createElement('option');
    alt.value = zielWert(s.ziel);
    alt.textContent = 'Ziel nicht mehr vorhanden';
    alt.disabled = true;
    zielSelect.append(alt);
  }
  zielSelect.disabled = !zielGebunden;
  zielSelect.value = zielWert(s.ziel);
  zielSelect.setAttribute('aria-label', `Automationsziel der Spur ${i + 1}`);
  zielSelect.addEventListener('change', () => zielWahl(i, zielSelect));
  zielZeile.append(zielMarke, zielSelect);
  feld.append(zielZeile);
  const zielInfo = document.createElement('p');
  zielInfo.className = 'schnitt-auto-erklaerung';
  const zielBereich = automationBereich(s.editor?.parameter ?? PARAMETER);
  // Das native select kann seinen Text nicht umbrechen. Die vollstaendige
  // Auswahl steht deshalb auch in der ohnehin vorhandenen Erklaerungszeile.
  const zielName = s.zielOptionen.find(option => zielWert(option) === zielWert(s.ziel))?.name;
  zielInfo.textContent = s.zielFehler || `${zielName ? `${zielName} · ` : ''}Wertebereich ${zielBereich.min} bis ${zielBereich.max}${zielBereich.einheit ? ` ${zielBereich.einheit}` : ''}`;
  zielInfo.id = `schnitt-auto-zieltext-${i}`;
  zielSelect.setAttribute('aria-describedby', zielInfo.id);
  zielInfo.setAttribute('role', s.zielFehler ? 'alert' : 'note');
  feld.append(zielInfo);
  const zielState = editorStand(s);
  const entfernen = document.createElement('button');
  entfernen.type = 'button';
  entfernen.className = 'schnitt-auto-knopf';
  entfernen.dataset.rolle = 'auto-bahn-entfernen';
  entfernen.textContent = 'Bahn entfernen';
  entfernen.disabled = !zielState.geladen || !zielState.laneId || zielState.verworfen === true;
  entfernen.setAttribute('aria-label', `Automationsbahn ${zielBereich.name} der Spur ${i + 1} entfernen`);
  entfernen.addEventListener('click', () => {
    if (entfernen.disabled) return;
    void schreiben(i, [], 'Automationsbahn entfernt', zielState, true).then(() => haken.neuZeichnen?.());
  });
  feld.append(entfernen);

  const rhythmus = zielState.rhythmus;
  const rhythmusUngueltig = rhythmus === false;
  const rhythmusBasisFehlt = !automationRhythmusBasisGilt(zielState.punkte);
  const rhythmusWert = rhythmus && rhythmus !== false ? rhythmus : automationRhythmusErstellen(4, 0.25, 0, 'sinus');
  const rhythmusZeile = document.createElement('div');
  rhythmusZeile.className = 'schnitt-auto-zeile';
  const rhythmusSchalter = document.createElement('input');
  rhythmusSchalter.type = 'checkbox';
  rhythmusSchalter.id = `schnitt-auto-rhythmus-aktiv-${i}`;
  rhythmusSchalter.dataset.rolle = 'auto-rhythmus-aktiv';
  rhythmusSchalter.checked = Boolean(rhythmus && rhythmus !== false);
  rhythmusSchalter.disabled = !zielState.geladen || zielState.verworfen === true || zielState.rhythmusBusy
    || rhythmusUngueltig || rhythmusBasisFehlt;
  const rhythmusLabel = document.createElement('label');
  rhythmusLabel.className = 'seq-zug-schild';
  rhythmusLabel.htmlFor = rhythmusSchalter.id;
  rhythmusLabel.textContent = 'Periodik aktiv';
  rhythmusZeile.append(rhythmusLabel, rhythmusSchalter);
  feld.append(rhythmusZeile);

  const rhythmusFeldset = document.createElement('fieldset');
  rhythmusFeldset.className = 'schnitt-auto-rhythmus';
  rhythmusFeldset.id = `schnitt-auto-rhythmus-feld-${i}`;
  rhythmusFeldset.disabled = !rhythmusSchalter.checked || zielState.rhythmusBusy || !zielState.geladen
    || zielState.verworfen === true || rhythmusUngueltig;
  const rhythmusLegende = document.createElement('legend');
  rhythmusLegende.textContent = 'Zyklus';
  rhythmusFeldset.append(rhythmusLegende);
  const rhythmusFelder = [
    { feld: 'periode', name: 'Periode', min: 0.25, max: 256, step: 0.01, wert: rhythmusWert?.periodeBeats ?? 4 },
    { feld: 'tiefe', name: 'Tiefe', min: 0, max: 1, step: 0.01, wert: rhythmusWert?.tiefe ?? 0.25 },
    { feld: 'phase', name: 'Phase', min: 0, max: 1, step: 0.01, wert: rhythmusWert?.phase ?? 0 },
  ];
  for (const eintrag of rhythmusFelder) {
    const zeile = document.createElement('label');
    zeile.className = 'schnitt-auto-zeile';
    const text = document.createElement('span');
    text.className = 'seq-zug-schild';
    text.textContent = eintrag.name;
    const eingabe = document.createElement('input');
    eingabe.type = 'number';
    eingabe.min = String(eintrag.min);
    eingabe.max = String(eintrag.max);
    eingabe.step = String(eintrag.step);
    eingabe.value = String(eintrag.wert);
    eingabe.id = `schnitt-auto-rhythmus-${eintrag.feld}-${i}`;
    eingabe.dataset.rolle = `auto-rhythmus-${eintrag.feld}`;
    eingabe.dataset.rhythmusFeld = eintrag.feld;
    eingabe.setAttribute('aria-label', `${eintrag.name} der Periodik auf Spur ${i + 1}`);
    zeile.append(text, eingabe);
    rhythmusFeldset.append(zeile);
  }
  const formZeile = document.createElement('label');
  formZeile.className = 'schnitt-auto-zeile';
  const formText = document.createElement('span');
  formText.className = 'seq-zug-schild';
  formText.textContent = 'Form';
  const formWahl = document.createElement('select');
  formWahl.id = `schnitt-auto-rhythmus-form-${i}`;
  formWahl.dataset.rolle = 'auto-rhythmus-form';
  formWahl.dataset.rhythmusFeld = 'form';
  formWahl.setAttribute('aria-label', `Form der Periodik auf Spur ${i + 1}`);
  for (const form of AUTOMATIONS_RHYTHMUS_FORMEN) {
    const option = document.createElement('option');
    option.value = form.wert;
    option.textContent = form.name;
    formWahl.append(option);
  }
  formWahl.value = rhythmusWert?.form ?? 'sinus';
  formZeile.append(formText, formWahl);
  rhythmusFeldset.append(formZeile);
  const rhythmusHinweis = document.createElement('p');
  rhythmusHinweis.className = 'schnitt-auto-erklaerung';
  rhythmusHinweis.dataset.rolle = 'auto-rhythmus-meldung';
  rhythmusHinweis.setAttribute('role', 'status');
  rhythmusHinweis.setAttribute('aria-live', 'polite');
  rhythmusHinweis.textContent = rhythmusUngueltig
    ? 'Gespeicherte Rhythmusform ist ungueltig; nichts wird stillschweigend ersetzt.'
    : rhythmusBasisFehlt
      ? 'Setze mindestens einen Basispunkt, bevor du Periodik aktivierst.'
    : `Periode in Viertelnoten; Tiefe 0-1 bis zur halben Bereichsbreite je Richtung (${zielBereich.min} bis ${zielBereich.max}); Phase 1 wird zu 0.`;
  rhythmusFeldset.append(rhythmusHinweis);
  const rhythmusEingabe = (name) => rhythmusFeldset.querySelector(`[data-rhythmus-feld="${name}"]`);
  rhythmusSchalter.addEventListener('change', () => {
    if (zielState.rhythmusBusy) return;
    const descriptor = rhythmusSchalter.checked ? rhythmusVonFeldset(rhythmusFeldset) : null;
    if (rhythmusSchalter.checked && !descriptor) {
      rhythmusSchalter.checked = false;
      rhythmusHinweis.textContent = 'Werte ausserhalb des erlaubten Rhythmusbereichs.';
      return;
    }
    void schreibeRhythmus(i, zielState, descriptor, 'aktiv');
  });
  for (const eintrag of rhythmusFelder) {
    rhythmusEingabe(eintrag.feld).addEventListener('change', () =>
      rhythmusFeldChanged(i, zielState, rhythmusFeldset, eintrag.feld));
  }
  formWahl.addEventListener('change', () => rhythmusFeldChanged(i, zielState, rhythmusFeldset, 'form'));
  feld.append(rhythmusFeldset);

  // 2 Der Modus
  const modusZeile = document.createElement('div');
  modusZeile.className = 'schnitt-auto-zeile';
  const modusMarke = document.createElement('label');
  modusMarke.className = 'seq-zug-schild';
  modusMarke.textContent = 'Modus';
  modusMarke.htmlFor = `schnitt-auto-modus-${i}`;
  const modus = document.createElement('select');
  modus.className = 'seq-zug-typ';
  modus.id = `schnitt-auto-modus-${i}`;
  modus.dataset.rolle = 'auto-modus';
  for (const [wert, text] of MODI) {
    const wahl = document.createElement('option');
    wahl.value = wert;
    wahl.textContent = text;
    modus.append(wahl);
  }
  modus.value = s.modus;
  modus.addEventListener('change', () => {
    void modusSchreiben(i, modus.value);
  });
  modusZeile.append(modusMarke, modus);
  modusZeile.hidden = Boolean(s.editor);
  feld.append(modusZeile);

  // 3 Die wirkliche Regelquelle kommt wie im Bahnenkopf aus dem PCM-gebundenen Status.
  // Der Dokumentmodus darüber allein sagt nicht, ob gerade Hand oder Fahrt schreibt.
  const wer = document.createElement('div');
  wer.className = 'schnitt-auto-wer schnitt-auto-schreiber';
  wer.dataset.rolle = 'auto-wer';
  wer.dataset.spur = String(i);
  wer.setAttribute('role', 'status');
  wer.textContent = 'Regelquelle unbekannt';
  wer.hidden = Boolean(s.editor);
  feld.append(wer);

  // 3b Die Hand: ein Regler, der die Fahrt in seiner Strecke übernimmt. Wer ihn anfasst, hört seinen Wert ab dem Kopf (die
  // Engine kennt genau einen Schreiber); lässt er los, klingt wieder die Fahrt.
  const handZeile = document.createElement('div');
  handZeile.className = 'schnitt-auto-zeile';
  const handMarke = document.createElement('label');
  handMarke.className = 'seq-zug-schild';
  handMarke.textContent = 'Hand';
  handMarke.htmlFor = `schnitt-auto-hand-${i}`;
  const hand = document.createElement('input');
  hand.type = 'range';
  hand.min = '0';
  hand.max = '1';
  hand.step = '0.01';
  hand.value = String(handLetzter.get(i) ?? 1);
  hand.id = `schnitt-auto-hand-${i}`;
  hand.className = 'schnitt-auto-hand';
  hand.dataset.rolle = 'auto-hand';
  const handGrund = s.modus === 'read' ? 'Read: die Hand schreibt nie'
    : s.eingefroren ? 'die Spur ist eingefroren'
      : automationFahrt(i) === null ? 'erst eine Fahrt zeichnen'
        : '';
  hand.disabled = handGrund !== '';
  // Kein `title` — auch kein leeres: Der Grund steht im `aria-label` darunter.
  hand.setAttribute('aria-label', `Hand an der Pegelfahrt der Spur ${i + 1}`
    + (handGrund ? ` — gesperrt: ${handGrund}`
      : s.modus === 'touch' ? ' — bis zum Loslassen' : ' — bis zum Anhalten; Esc verwirft die Aufzeichnung'));
  let griffHand = null;
  const handLos = () => handLoslassen(i, griffHand);
  hand.addEventListener('pointerdown', (e) => {
    if (!handGreifen(i, Number(hand.value))) return;
    griffHand = haende.get(i);
    const dieseHand = griffHand;
    const zeiger = e.pointerId;
    const ende = (ev) => {
      if (ev.pointerId !== zeiger) return;
      window.removeEventListener('pointerup', ende);
      window.removeEventListener('pointercancel', ende);
      if (ev.type === 'pointercancel') handAbbrechen(i, dieseHand, true);
      else handLoslassen(i, dieseHand);
    };
    window.addEventListener('pointerup', ende);
    window.addEventListener('pointercancel', ende);
  });
  hand.addEventListener('input', () => handBewegen(i, Number(hand.value)));
  hand.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') { handAbbrechen(i, haende.get(i), true); return; }
    if (e.key.startsWith('Arrow') || e.key === 'Home' || e.key === 'End' || e.key === 'PageUp' || e.key === 'PageDown') {
      if (!haende.get(i)?.haelt) handGreifen(i, Number(hand.value));
      griffHand = haende.get(i);
    }
  });
  hand.addEventListener('keyup', handLos);
  hand.addEventListener('blur', handLos);
  handZeile.append(handMarke, hand);
  handZeile.hidden = Boolean(s.editor);
  feld.append(handZeile);
  // Der Grund steht sichtbar unter dem Regler: Ein gesperrter Regler zeigt in Chrome keinen Titel, und `aria-label` hört
  // nur, wer eine Sprachausgabe hat. Der Satz folgt denselben Regeln wie `handGrund` darüber; der Modus ist ein
  // Dokumentwert — welcher Schreiber gerade klingt, sagt allein die Zeile „Regelquelle“ aus dem Bericht.
  const erklaerung = document.createElement('p');
  erklaerung.className = 'schnitt-auto-erklaerung';
  erklaerung.dataset.rolle = 'auto-erklaerung';
  erklaerung.textContent = automationErklaerung({ modus: s.modus, eingefroren: s.eingefroren, hatFahrt: automationFahrt(i) !== null });
  erklaerung.hidden = Boolean(s.editor);
  feld.append(erklaerung);

  // 4 Die Kurve des gewählten Punktes
  const kurveZeile = document.createElement('div');
  kurveZeile.className = 'schnitt-auto-zeile';
  const kurveMarke = document.createElement('label');
  kurveMarke.className = 'seq-zug-schild';
  kurveMarke.textContent = 'Kurve';
  kurveMarke.htmlFor = `schnitt-auto-kurve-${i}`;
  const kurve = document.createElement('select');
  kurve.className = 'seq-zug-typ';
  kurve.id = `schnitt-auto-kurve-${i}`;
  kurve.dataset.rolle = 'auto-kurve';
  for (const wort of AUTO_KURVEN) {
    const wahl = document.createElement('option');
    wahl.value = wort;
    wahl.textContent = wort;
    kurve.append(wahl);
  }
  const zielIndex = gewaehlt.spur === i ? gewaehlt.index : -1;
  kurve.value = autoKurve(s.punkte[zielIndex]?.kurve);
  kurve.disabled = zielIndex < 0;
  kurve.setAttribute('aria-label', `Kurve des gewählten Punktes der Spur ${i + 1}`);
  kurve.addEventListener('change', () => {
    if (zielIndex < 0) return;
    const neu = autoKurveSetzen(s.punkte, zielIndex, kurve.value);
    if (neu) void schreiben(i, neu, 'Kurve', s);
  });
  kurveZeile.append(kurveMarke, kurve);
  feld.append(kurveZeile);

  // 5 Rückgängig und Wiederholen — in der Engine, wie die Piano-Roll
  const verlaufZeile = document.createElement('div');
  verlaufZeile.className = 'schnitt-auto-zeile';
  const zurueck = document.createElement('button');
  zurueck.type = 'button';
  zurueck.className = 'schnitt-auto-knopf';
  zurueck.dataset.rolle = 'auto-rueckgaengig';
  zurueck.textContent = '↶ Zurück';
  zurueck.disabled = verlauf.rueckgaengig <= 0;
  zurueck.setAttribute('aria-label', verlauf.rueckgaengig > 0
    ? `Letzte Änderung zurücknehmen (${verlauf.rueckgaengig} im Stapel)`
    : 'Nichts zurückzunehmen');
  zurueck.addEventListener('click', () => { void fahre('rueckgaengig', i); });
  const vor = document.createElement('button');
  vor.type = 'button';
  vor.className = 'schnitt-auto-knopf';
  vor.dataset.rolle = 'auto-wiederholen';
  vor.textContent = '↷ Vor';
  vor.disabled = verlauf.wiederholen <= 0;
  vor.setAttribute('aria-label', verlauf.wiederholen > 0
    ? `Zurückgenommenes wiederholen (${verlauf.wiederholen} im Stapel)`
    : 'Nichts zu wiederholen');
  vor.addEventListener('click', () => { void fahre('wiederholen', i); });
  verlaufZeile.append(zurueck, vor);
  feld.append(verlaufZeile);

  // 6 Einfrieren und Auftauen
  const eis = document.createElement('button');
  eis.type = 'button';
  eis.className = 'schnitt-auto-knopf schnitt-auto-frost';
  eis.dataset.rolle = 'auto-frost';
  eis.textContent = s.laeuft ? 'rendert …' : (s.eingefroren ? 'Auftauen' : 'Einfrieren');
  eis.disabled = s.laeuft;
  eis.setAttribute('aria-label', s.eingefroren
    ? `Spur ${i + 1} auftauen — die ursprünglichen Clips kommen zurück`
    : `Spur ${i + 1} einfrieren — als Stem rendern und durch einen Clip ersetzen`);
  eis.addEventListener('click', () => {
    if (s.eingefroren) auftauen(i);
    else void einfrieren(i);
  });
  feld.append(eis);

  zug.append(feld);
  griff.addEventListener('click', () => {
    requestAnimationFrame(() => {
      if (s.generation !== generation) return;
      // Ein schneller GET kann den Kopf schon ersetzt haben, bevor dieser Frame beginnt.
      const aktuell = document.querySelector(`.schnitt-spur[data-spur="${i}"] .schnitt-spur-auto`);
      if (!aktuell) return;
      // Eine Klappe pro Arbeitsplatz: Zwei seitliche Felder dürfen einander nicht verdecken.
      if (aktuell.open) {
        for (const andere of document.querySelectorAll('.schnitt-spur-auto[open]')) {
          if (andere === aktuell) continue;
          andere.open = false;
          const nummer = Number(andere.closest('.schnitt-spur')?.dataset.spur);
          if (spuren.has(nummer)) stand(nummer).klappeOffen = false;
        }
      }
      s.klappeOffen = aktuell.open;
      automationsklappenAnordnen(aktuell.open);
    });
  });
  // Beim Aufklappen einmal nachsehen, was im Dokument steht — die Zahlen am
  // Griff sollen stimmen, bevor jemand danach greift.
  //
  // Nur beim Aufklappen, nicht beim Neubau: Eine offene Klappe wird offen gebaut (`zug.open = true` oben), und das meldet
  // ein `toggle`, ohne dass jemand geklappt hat.
  let zuletztOffen = zug.open;
  zug.addEventListener('toggle', () => {
    const aufgeklappt = zug.open && !zuletztOffen;
    zuletztOffen = zug.open;
    s.klappeOffen = zug.open;
    if (zug.isConnected) automationsklappenAnordnen();
    if (!aufgeklappt) return;
    void (async () => {
      if (!s.geladen && !(await laden(i, false))) return;
      await zieleLaden(i);
      haken.neuZeichnen?.();
    })();
  });
  return zug;
}

async function bahnSchalten(i) {
  const s = stand(i);
  if (!s.offen && !s.geladen) {
    if (!(await laden(i))) return;
  }
  s.offen = !s.offen;
  haken.neuZeichnen?.();
}

// ── Die Bahn ───────────────────────────────────────────────────────────

/**
 * Hängt die offenen Bahnen in die Spurenliste — je eine Zeile unter ihrer Spur.
 *
 * Eine eigene Zeile und kein Kind von `.schnitt-spur`. Die Spurzeile ist ein
 * `flex` aus klebendem Kopf und Bahn; eine dritte Kachel darin verschöbe die
 * Geometrie, die mit `--spur-hoehe` rechnet.
 *
 * @param {HTMLElement} zeile die `.schnitt-spur`, hinter die gehängt wird
 * @param {number} i Spurindex
 * @param {number} n wie viele Takte die Fläche breit ist
 */
export function baueAutomationsbahn(zeile, i, n) {
  const flaechenSpur = stand(i);
  if (!flaechenSpur.offen) return null;
  const s = editorStand(flaechenSpur);
  const bereich = automationBereich(s.parameter ?? PARAMETER);

  const reihe = document.createElement('div');
  reihe.className = 'schnitt-auto-reihe';
  reihe.dataset.spur = String(i);
  reihe.style.setProperty('--auto-hoehe', `${BAHN_HOEHE}px`);

  const kopf = document.createElement('div');
  kopf.className = 'schnitt-auto-kopf';
  const marke = document.createElement('span');
  marke.className = 'schnitt-auto-marke';
  marke.textContent = `${bereich.name} - Spur ${i + 1}`;
  const zahl = document.createElement('span');
  zahl.className = 'schnitt-auto-zahl';
  zahl.dataset.rolle = 'auto-zahl';
  zahl.textContent = `${s.punkte.length} Punkte · ${s.modus}`;
  // Wer schreibt, und was klingt: aus `status.schnitt.spuren[]`, mit jedem Bericht von `automationSchreiber` gefüllt; leer
  // und versteckt, solange die Engine für diese Spur nichts meldet (keine Fahrt, keine Fläche im Abspielkopf). Das Wort und der
  // Rahmen sagen es, nicht die Farbe allein.
  const schreiber = document.createElement('span');
  schreiber.className = 'schnitt-auto-schreiber';
  schreiber.dataset.rolle = 'auto-schreiber';
  schreiber.dataset.spur = String(i);
  schreiber.setAttribute('role', 'status');
  schreiber.hidden = true;
  kopf.append(marke, zahl, schreiber);
  reihe.append(kopf);

  const bahn = document.createElement('div');
  bahn.className = 'schnitt-auto-bahn';
  bahn.dataset.rolle = 'auto-bahn-flaeche';
  bahn.style.width = `calc(${n} * var(--takt))`;
  reihe.append(bahn);

  zeichneLinie(bahn, s, n);
  for (let k = 0; k < s.punkte.length; k += 1) baueGriff(bahn, i, k);

  // Ein Klick auf die freie Fläche setzt einen Punkt.
  bahn.addEventListener('pointerdown', (e) => {
    if (e.button !== 0) return;
    if (e.target !== bahn) return;
    const t = taktBei(bahn, e, e.altKey);
    const w = wertBei(bahn, e, bereich);
    const neu = autoPunktSetzen(s.punkte, t, w, 'linear', bereich.min, bereich.max);
    gewaehlt = { spur: i, index: neu.findIndex((p) => p.takt === autoRaste(t)) };
    void schreiben(i, neu, 'Punkt gesetzt', s).then(() => haken.neuZeichnen?.());
  });

  // Strg+Z und Strg+Y gelten hier der Engine, nicht dem lokalen Verlauf der Fläche —
  // dieselbe Regel wie in der Piano-Roll: nur im Bild.
  reihe.addEventListener('keydown', (e) => {
    if (!e.ctrlKey || e.altKey) return;
    if (e.key === 'z' || e.key === 'Z') {
      e.preventDefault();
      e.stopPropagation();
      void fahre('rueckgaengig', i);
    } else if (e.key === 'y' || e.key === 'Y') {
      e.preventDefault();
      e.stopPropagation();
      void fahre('wiederholen', i);
    }
  });
  return reihe;
}

/** Wo in der Bahn liegt dieser Zeiger, in Takten? */
function taktBei(bahn, e, frei) {
  const r = bahn.getBoundingClientRect();
  const breite = haken.taktBreite?.() || 120;
  const roh = Math.max(0, (e.clientX - r.left) / breite);
  return frei ? autoRaste(roh) : autoRaste(haken.rasteTakt?.(roh) ?? roh);
}

/** Und auf welchem Wert? Oben ist 1, unten ist 0 — wie an jedem Fader. */
function wertBei(bahn, e, bereich = automationBereich(PARAMETER)) {
  const r = bahn.getBoundingClientRect();
  if (r.height <= 0) return bereich.min;
  // Die untersten vier Pixel gehoeren zum Minimum. Die geometrische Unterkante liegt
  // schon ausserhalb des Klickziels.
  if (e.clientY >= r.bottom - Math.min(4, r.height / 8)) return bereich.min;
  const t = 1 - (e.clientY - r.top) / r.height;
  // Hz und ms logarithmisch: dieselbe Abbildung wie beim Zeichnen.
  return autoWertSauber(automationWertAus(bereich, t), bereich.min, bereich.max);
}

/**
 * Die Linie durch die Punkte, als SVG.
 *
 * Gezeichnet wird die Kurve, nicht die Gerade zwischen zwei Punkten. Eine
 * gehaltene Stufe sieht sonst aus wie eine Rampe, und dann sagt das Bild etwas
 * anderes als der Wert, den die Engine rechnet.
 */
/** Die Stützstellen der Linie als `points`-Text: dieselbe Rechnung für das Bild und für den Zug. */
function linienPunkte(punkte, bereich, n) {
  const stellen = [];
  const ersterT = punkte[0].takt;
  const letzterT = punkte[punkte.length - 1].takt;
  stellen.push(0);
  for (let k = 0; k + 1 < punkte.length; k += 1) {
    const von = punkte[k].takt;
    const bis = punkte[k + 1].takt;
    for (let q = 0; q < 16; q += 1) stellen.push(von + ((bis - von) * q) / 16);
  }
  stellen.push(ersterT, letzterT, n);
  stellen.sort((a, b) => a - b);
  return stellen
    .map((t) => `${t},${(1 - automationAnteil(bereich, autoWert(punkte, t))).toFixed(4)}`)
    .join(' ');
}

function zeichneLinie(bahn, s, n) {
  const bereich = automationBereich(s.parameter ?? PARAMETER);
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('class', 'schnitt-auto-linie');
  svg.setAttribute('viewBox', `0 0 ${Math.max(1, n)} 1`);
  svg.setAttribute('preserveAspectRatio', 'none');
  svg.setAttribute('aria-hidden', 'true');
  svg.dataset.breite = String(Math.max(1, n));
  if (s.punkte.length) {
    const punkte = linienPunkte(s.punkte, bereich, n);
    const linie = document.createElementNS('http://www.w3.org/2000/svg', 'polyline');
    linie.setAttribute('points', punkte);
    linie.setAttribute('class', 'schnitt-auto-zug');
    // Ein Strich, der nicht mitskaliert. Das `viewBox` ist in Takten
    // und in Einheiten hoch; ohne `non-scaling-stroke` wäre die Linie bei
    // 32 Takten Breite ein Fleck und bei einem Takt ein Haar.
    linie.setAttribute('vector-effect', 'non-scaling-stroke');
    svg.append(linie);
  }
  bahn.append(svg);
}

/** Ein Punkt als Knopf: anfassbar, ziehbar, mit der Tastatur erreichbar. */
function baueGriff(bahn, i, k) {
  const s = editorStand(stand(i));
  const bereich = automationBereich(s.parameter ?? PARAMETER);
  const p = s.punkte[k];
  const knopf = document.createElement('button');
  knopf.type = 'button';
  knopf.className = 'schnitt-auto-punkt';
  knopf.dataset.rolle = 'auto-punkt';
  knopf.dataset.punkt = String(k);
  knopf.dataset.kurve = p.kurve;
  knopf.style.left = `calc(${p.takt} * var(--takt))`;
  knopf.style.top = `${(1 - automationAnteil(bereich, p.wert)) * 100}%`;
  if (gewaehlt.spur === i && gewaehlt.index === k) knopf.dataset.gewaehlt = 'true';
  knopf.setAttribute('aria-label', `Punkt ${k + 1}: Takt ${(p.takt + 1).toFixed(2)},`
    + ` Wert ${p.wert.toFixed(2)} im Bereich ${bereich.min} bis ${bereich.max}, Kurve ${p.kurve}.`
    + ' Ziehen verschiebt, Entf löscht, K wechselt die Kurve.');

  knopf.addEventListener('pointerdown', (e) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    gewaehlt = { spur: i, index: k };
    zugStarten(knopf, bahn, i, k, e);
  });

  // Rechtsklick wechselt die Kurve. Ein Kontextmenü gibt es auf dieser
  // Seite nicht, und eines für drei Wörter zu bauen wäre ein Menü mit drei
  // Einträgen; die Auswahl in der Kopfklappe ist der zweite, barrierefreie
  // Weg auf dasselbe.
  knopf.addEventListener('contextmenu', (e) => {
    e.preventDefault();
    kurveWeiter(i, k);
  });

  knopf.addEventListener('keydown', (e) => {
    if (e.ctrlKey || e.altKey) return;
    if (e.key === 'Delete' || e.key === 'Backspace') {
      e.preventDefault();
      const neu = autoPunktWeg(s.punkte, k, bereich.min, bereich.max);
      if (neu) void schreiben(i, neu, 'Punkt gelöscht', s).then(() => haken.neuZeichnen?.());
      return;
    }
    if (e.key === 'k' || e.key === 'K') {
      e.preventDefault();
      kurveWeiter(i, k);
      return;
    }
    const schritt = e.shiftKey ? 1 / 16 : 1 / 4;
    let takt = s.punkte[k].takt;
    let wert = s.punkte[k].wert;
    // Der Wertschritt ist ein Anteil der Bahnhöhe: 5 %, mit Umschalt 1 %.
    if (e.key === 'ArrowLeft') takt -= schritt;
    else if (e.key === 'ArrowRight') takt += schritt;
    else if (e.key === 'ArrowUp') wert = automationPfeilWert(bereich, wert, 1, e.shiftKey);
    else if (e.key === 'ArrowDown') wert = automationPfeilWert(bereich, wert, -1, e.shiftKey);
    else return;
    e.preventDefault();
    e.stopPropagation();
    const neu = autoPunktVerschieben(s.punkte, k, takt, wert, bereich.min, bereich.max);
    if (neu) void schreiben(i, neu, 'Punkt verschoben', s).then(() => haken.neuZeichnen?.());
  });

  bahn.append(knopf);
}

function kurveWeiter(i, k) {
  const s = editorStand(stand(i));
  const bereich = automationBereich(s.parameter ?? PARAMETER);
  const jetzt = AUTO_KURVEN.indexOf(autoKurve(s.punkte[k]?.kurve));
  const neu = autoKurveSetzen(s.punkte, k, AUTO_KURVEN[(jetzt + 1) % AUTO_KURVEN.length], bereich.min, bereich.max);
  gewaehlt = { spur: i, index: k };
  if (neu) void schreiben(i, neu, 'Kurve', s).then(() => haken.neuZeichnen?.());
}

/**
 * Der Zug an einem Punkt.
 *
 * Kein Neuzeichnen währenddessen: `zeichneSpuren()` baut jede Zeile neu, und der Knopf unter dem Zeiger
 * verschwände mitten im Zug. Gezeigt wird die Bewegung am Knopf selbst und an der Linie: Je Bild bekommt
 * die vorhandene Linie der Bahn die Punkte, die beim Loslassen geschrieben würden — dieselbe Rechnung
 * (`autoPunktVerschieben`, `linienPunkte`), kein Neubau der Zeile.
 */
function zugStarten(knopf, bahn, i, k, start) {
  const s = editorStand(stand(i));
  const bereich = automationBereich(s.parameter ?? PARAMETER);
  const grenzen = autoGrenzen(s.punkte, k);
  if (!grenzen) return;
  zugLaeuft = true;
  knopf.setPointerCapture(start.pointerId);
  let takt = s.punkte[k].takt;
  let wert = s.punkte[k].wert;
  // Die Linie dieser Bahn — die eine, die `zeichneLinie` gebaut hat; ohne sie zeigt nur der Knopf.
  const linie = bahn.querySelector('svg.schnitt-auto-linie polyline.schnitt-auto-zug');
  const breite = Number(bahn.querySelector('svg.schnitt-auto-linie')?.dataset.breite) || 1;
  let bildBestellt = false;
  const zeichneZug = () => {
    bildBestellt = false;
    if (!zugLaeuft || !linie) return;
    const vorschau = autoPunktVerschieben(s.punkte, k, takt, wert, bereich.min, bereich.max);
    if (vorschau?.length) linie.setAttribute('points', linienPunkte(vorschau, bereich, breite));
  };

  const bewege = (e) => {
    takt = Math.min(grenzen.max, Math.max(grenzen.min, taktBei(bahn, e, e.altKey)));
    wert = wertBei(bahn, e, bereich);
    knopf.style.left = `calc(${takt} * var(--takt))`;
    knopf.style.top = `${(1 - automationAnteil(bereich, wert)) * 100}%`;
    if (!bildBestellt && linie) {
      bildBestellt = true;
      requestAnimationFrame(zeichneZug);
    }
  };
  const ende = (e) => {
    knopf.removeEventListener('pointermove', bewege);
    knopf.removeEventListener('pointerup', ende);
    knopf.removeEventListener('pointercancel', abbruch);
    zugLaeuft = false;
    const gezogen = Math.abs(takt - s.punkte[k].takt) > 1e-9
      || Math.abs(wert - s.punkte[k].wert) > 1e-9;
    if (!gezogen) {
      // Ein Klick ohne Zug wählt nur — das ist die Geste, mit der man die
      // Kurve in der Kopfklappe stellt.
      haken.neuZeichnen?.();
      return;
    }
    const neu = autoPunktVerschieben(s.punkte, k, takt, wert, bereich.min, bereich.max);
    if (neu) void schreiben(i, neu, 'Punkt verschoben', s).then(() => haken.neuZeichnen?.());
    else haken.neuZeichnen?.();
    void e;
  };
  const abbruch = () => {
    knopf.removeEventListener('pointermove', bewege);
    knopf.removeEventListener('pointerup', ende);
    knopf.removeEventListener('pointercancel', abbruch);
    zugLaeuft = false;
    haken.neuZeichnen?.();
  };
  knopf.addEventListener('pointermove', bewege);
  knopf.addEventListener('pointerup', ende);
  knopf.addEventListener('pointercancel', abbruch);
}

/**
 * Nur für Proben; die Seite benutzt es nicht.
 */
export const fuerPruefung = {
  stand, laden, schreiben, modusSchreiben, generation: () => generation, automationsKlappenLage, wertBei,
  // Das Einfrieren selbst: ohne DOM, gegen den Draht der Probe.
  einfrieren, frostSchreiben, frostAuftrag: () => frost,
  // Der tatsächliche Recorder und seine Ereignisse; die Probe ersetzt ihn nicht durch ein Modell.
  handGreifen, handBewegen, handLoslassen, handAbbrechen, hand: (i) => haende.get(i), baueAutomationsgriff,
};

/**
 * Hängt das Modul ein. `schnitt.js` ruft es genau einmal.
 *
 * @param {{ projektName: () => string, projektUngesichert: () => boolean, beginneTat: (name: string) => ({absicht: number,
 *   nr: number, name: string}|null), quittiereTat: (tat: object, basis: string|null, revision: string|null) => boolean,
 *   token: () => string, taktBreite: () => number, rasteTakt: (takt: number) => number, melde: (satz: string) => void,
 *   neuZeichnen: () => void, bahnGeaendert?: () => void, kopfTakt?: () => number, rendernStems: (spur: number, basis:
 *   {name:string, revision:string, editRevision:number}) => number|null, flaecheNeuLaden: (name: string, wort: string, tat:
 *   object) => Promise<boolean>, verlaufFahren?: (tat: string, optionen: object) => Promise<object>, }} h `bahnGeaendert`
 *   sagt, dass sich der Klang geändert haben kann: Die Fläche schickt dem Abspielkopf die Werte neu. Ohne den Haken klingt
 *   eine gezeichnete Fahrt erst mit der nächsten Änderung an der Fläche. `kopfTakt` nennt den Takt des Kopfes (aus dem
 *   letzten Statusbericht): Die Hand beginnt ihre Strecke dort.
 */
let sitzungsBeobachter = false;

export function ruesteAutomation(h) {
  haken = h ?? {};
  if (!rhythmusFokusHoerer && typeof document !== 'undefined') {
    rhythmusFokusHoerer = true;
    document.addEventListener('pointerdown', () => { rhythmusFokusIntent += 1; }, true);
    document.addEventListener('focusin', () => { rhythmusFokusIntent += 1; }, true);
  }
  if (!sitzungsBeobachter) {
    sitzungsBeobachter = true;
    beobachteSitzung(() => automationTransportAbbruch(true));
  }
  // Die Tiefe der Engine-Historie gehört allen Schreibern der Seite: Erzeugt die Fläche oder die
  // Rolle einen Schritt, stehen die Knöpfe der Bahn von selbst richtig.
  beobachteVerlauf((stand, name) => {
    if (name !== null && name !== (haken.projektName?.() ?? null)) return;
    verlaufUebernehmen(stand);
    zeigeVerlaufKnoepfe();
  });
}
