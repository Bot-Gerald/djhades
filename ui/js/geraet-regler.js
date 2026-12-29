// Gemeinsames der Gerätefronten und des Inspektors: Knöpfe an Katalogparametern, Live-Werte, kleine Menüs, Anspielen
// und die Trackertasten.
//
// Eine Wahrheit, eine Überlagerung.
import { CLUB_REGLER, clubWert, clubZiel } from './clubfilter-fahrt.js';
import { fxAus, fxWert } from './effekt-fahrt.js';
import { ruesteDrehregler } from './drehregler.js';
import { formatiere, werkPreset, wertZuAnteil } from './geraet-katalog.js';
import { fahrtBahn, fahrtWertBei } from './geraet-fahrtwert.js';
import { bahnenAnLokal, bahnenAusLokal, bahnenImMuster, musterPlatz } from './geraet-musterklang.js';
import { kettenfahrt, kettenfahrtFuehrt } from './kettenfahrt.js';
import { NACHLAUF_MS, istGehalten, liveZug } from './live-zug.js';
import { neueId, seqNoteAn, seqNoteAus, stimmwahl } from './protocol.js';
import { sichtVon } from './sicht-melder.js';

/** Der Spurpegel als Knopfparameter. */
export const PEGEL_PARAM = Object.freeze({
  id: 'pegelDb', name: 'Pegel', einheit: 'dB', min: -60, max: 0, vorgabe: -6, kurve: 'lin', mitte: null, stufen: null, fein: 0.1,
});

/** Stimmenadressen der ersten vier Spuren, wie das Studio sie nennt (`SEQ_STIMMEN` in `protocol.js`). */
const GEBAUTE_STIMMEN = ['kick', 'snare', 'hihat', 'bass'];

/** Die Spur mit dieser Kennung. */
export function spurVon(projekt, spurId) {
  return projekt?.tracks?.find((t) => t.id === spurId) ?? null;
}

/** Die Instrumentspuren eines Deck-Sequenzers in Rack-Reihenfolge (wie `besitzerspuren` der Engine: Audio- und
 * Automationsspuren eines Decks sind keine Stimmen und verschieben die Zählung nicht). */
function deckStimmen(projekt, deck) {
  return (deck?.trackIds ?? []).filter((id) => spurVon(projekt, id)?.content?.kind === 'instrument');
}

/**
 * Die Sequenzeradresse einer Spur: `{ stimme, seqDeck }` mit `seqDeck` null für den globalen Sequenzer, sonst
 * `a` … `p`; null, wenn kein Sequenzer sie führt. `stimme` wie im Studio: `kick` …
 */
export function adresseVonSpur(projekt, spurId) {
  const i = projekt?.globalSequencer?.trackIds?.indexOf(spurId) ?? -1;
  if (i >= 0) return { stimme: GEBAUTE_STIMMEN[i] ?? String(i), seqDeck: null };
  for (const d of projekt?.decks ?? []) {
    if (!Number.isInteger(d?.address) || d.address < 0 || d.address > 15) continue;
    const j = deckStimmen(projekt, d).indexOf(spurId);
    if (j >= 0) return { stimme: GEBAUTE_STIMMEN[j] ?? String(j), seqDeck: String.fromCharCode(97 + d.address) };
  }
  return null;
}

/**
 * Die Spur als Quelle des Live-Abgriffs (`abgriff.js`, Nummer ab 0); null, wenn kein Sequenzer sie führt. Ist das Ziel der
 * Sequenzer selbst, ist es die Musik, wie sie durch das Filter geht.
 */
export function abgriffVonSpur(projekt, spurId) {
  const musik = clubZiel(projekt, spurId);
  if (musik) return { quelle: 'ohneKick', seqDeck: musik.seqDeck ?? 'global' };
  const a = adresseVonSpur(projekt, spurId);
  if (!a) return null;
  const i = GEBAUTE_STIMMEN.indexOf(a.stimme);
  return { quelle: 'spur', seqDeck: a.seqDeck ?? 'global', stimme: i >= 0 ? i : Number(a.stimme) };
}

/** Die Stimmenadresse einer Spur (global oder Deck): `kick` … `bass`, danach die Nummer als Text; sonst null.
 * Auf dem Draht steht sie wie bei `seqKlangParam` (`stimmwahl`: Ziffern als Zahl). */
export function stimmeVonSpur(projekt, spurId) {
  return adresseVonSpur(projekt, spurId)?.stimme ?? null;
}

/** Die Spur einer Stimme an einer Adresse (`seqDeck` null/`global` oder `a` … `p`); sonst null. */
export function spurVonStimme(projekt, stimme, seqDeck = null) {
  const i = GEBAUTE_STIMMEN.includes(stimme) ? GEBAUTE_STIMMEN.indexOf(stimme) : Number(stimme);
  if (!Number.isInteger(i) || i < 0) return null;
  if (!seqDeck || seqDeck === 'global') return projekt?.globalSequencer?.trackIds?.[i] ?? null;
  const nr = String(seqDeck).toLowerCase().charCodeAt(0) - 97;
  const deck = projekt?.decks?.find((d) => d.address === nr);
  return deck ? deckStimmen(projekt, deck)[i] ?? null : null;
}

/**
 * Die leichten Befehle eines Zuges an den Spuren eines Knopfs: Ein Befehl je Adresse, die weiteren Stimmen in `stimmen` — `seqGeraetParam` für
 * Katalogparameter, `seqStimmeGain` für den Pegel (ein Gruppenpegel über zwölf Rollen ist ein Befehl je Bild, nicht zwölf; bei 144 Hz 144
 * statt 1 728 je Sekunde gegen die Ratenbremse von 1 200). `griff`: `true` im Zug, `false` beim Ende; `undefined` lässt das Feld weg. Die
 * Adresse trägt jeder Befehl selbst (`seqDeck`, auch null), damit der Editor sie nicht umlenkt.
 */
export function liveBefehle(projekt, spuren, kennung, wert, griff = undefined, fahrtAus = false, platz = 0) {
  const befehle = [];
  const jeAdresse = new Map();
  const pegel = kennung === 'pegelDb';
  const ausAm = Number.isInteger(platz) && platz >= 1 && platz <= 254 ? { fahrtAus: true, fahrtAusPlatz: platz } : { fahrtAus: true };
  for (const s of spuren) {
    if (CLUB_REGLER[kennung]) {
      // Der Clubfilter: ein Regler des Sequenzers, ohne Stimme.
      const musik = clubZiel(projekt, s);
      if (musik) befehle.push({ type: 'seqMixRegler', id: neueId(), regler: kennung, wert, seqDeck: musik.seqDeck,
        ...(griff === undefined ? {} : { griff }), ...(fahrtAus && griff === false ? ausAm : {}) });
      continue;
    }
    const a = adresseVonSpur(projekt, s);
    if (!a) continue;
    const stimme = stimmwahl(a.stimme);
    const fx = fxAus(kennung);
    if (fx) {
      // Ein Effektregler: die laufende Folge der Stimme, gezählt ab 0; `griff: false` gibt ihn der Fahrt zurück.
      const nr = GEBAUTE_STIMMEN.includes(a.stimme) ? GEBAUTE_STIMMEN.indexOf(a.stimme) : Number(a.stimme);
      befehle.push({ type: 'effektParam', id: neueId(), ziel: { art: 'stimme', seqDeck: a.seqDeck, stimme: nr }, effekt: fx.effektId, param: fx.feld, wert, ...(griff === undefined ? {} : { griff }) });
      continue;
    }
    const da = jeAdresse.get(a.seqDeck ?? '');
    if (da) {
      (da.stimmen ??= []).push(stimme);
      continue;
    }
    const befehl = pegel
      ? { type: 'seqStimmeGain', id: neueId(), stimme, gainDb: wert, seqDeck: a.seqDeck }
      : { type: 'seqGeraetParam', id: neueId(), stimme, param: kennung, wert, seqDeck: a.seqDeck };
    if (griff !== undefined) befehl.griff = griff;
    // Am Gerätewert nur mit dem Loslassen der Hand; der Pegel trägt „Fahrt aus“ an jedem Ende.
    if (fahrtAus && (pegel || griff === false)) Object.assign(befehl, ausAm);
    jeAdresse.set(a.seqDeck ?? '', befehl);
    befehle.push(befehl);
  }
  return befehle;
}

/**
 * Was ein Zug an einem Geräteknopf in einem Bild (`ende` false) oder an seinem Ende sendet, ohne DOM: `{ befehle,
 * griffOffen?, gehoert }`. `darf` sagt, ob ein Live-Wert jetzt im Muster des Zugs klingt; `gehoert` ist der Wert, den
 * die Engine in diesem Zug zuletzt mit `griff: true` hörte. Klingt ein anderes Muster, geht kein Live-Wert.
 */
export function zugSendung({ projekt, spuren, kennung, wert, ende, mitGriff, darf, gehoert, fahrtAus = false, platz = 0 }) {
  if (!darf) {
    if (ende && fahrtAus) {
      return { befehle: liveBefehle(projekt, spuren, kennung, gehoert ?? wert, false, true, platz), griffOffen: false,
        gehoert: undefined };
    }
    if (!ende || gehoert === undefined) return { befehle: [], gehoert };
    return { befehle: liveBefehle(projekt, spuren, kennung, gehoert, false), griffOffen: false, gehoert: undefined };
  }
  const befehle = liveBefehle(projekt, spuren, kennung, wert, mitGriff ? !ende : undefined, ende && fahrtAus, platz);
  if (!mitGriff) return { befehle, gehoert };
  const offen = !ende && befehle.length > 0;
  return { befehle, griffOffen: offen, gehoert: offen ? wert : undefined };
}

/**
 * Führt eine eingeschaltete Fahrt diesen Regler dieser Spur — im Muster `musterId` oder, ohne Angabe, in
 * irgendeinem Muster? Eine Bahn mit `targetId` = Spur, `parameter` = Kennung und mindestens einem Punkt.
 */
export function fahrtAuf(projekt, spurId, kennung, musterId = null) {
  const bahnen = projekt?.automation;
  if (!bahnen?.length || !spurId || kennung === 'pegelDb') return false;
  const muster = musterId ? (projekt.patterns ?? []).filter((m) => m.id === musterId) : (projekt.patterns ?? []);
  const ids = new Set(muster.flatMap((m) => m.automationIds ?? []));
  return bahnen.some((b) => ids.has(b.id) && b.targetId === spurId && b.parameter === kennung
    && b.enabled !== false && (b.points?.length ?? 0) > 0);
}

/**
 * Der Stand der Fahrt-Marke eines Knopfs: `'an'`, wenn im Muster `musterId` eine eingeschaltete Bahn den Regler
 * führt (beim Pegel: eine Pegelbahn), `'aus'`, wenn dort nur ausgeschaltete stehen, sonst null. Ohne Muster:
 * an, wenn irgendein Muster ihn fährt.
 */
export function fahrtZustand(projekt, spurId, kennung, musterId = null) {
  if (!musterId) return fahrtAuf(projekt, spurId, kennung) ? 'an' : null;
  if (bahnenImMuster(projekt, [spurId], kennung, musterId).length) return 'an';
  return bahnenImMuster(projekt, [spurId], kennung, musterId, false).length ? 'aus' : null;
}

// ── Anspielen im Stand

/** Mindestabstand zweier Anschläge beim Ziehen eines Trommelknopfs. */
export const ANSPIELEN_ABSTAND_MS = 150;
/** Geräte, deren Fenster das Anspielen abgeschaltet hat. Gemerkt wird es im Zustand des Fensters
 * (`hades-geraetefenster`, Feld `anspielen`, geraet-fensterebene.js); hier steht nur der Spiegel für die Knöpfe. */
const anspielenAus = new Set();
/**
 * Ein Griff im Bild führt mehrere Regler, die gezeichnete Kick vierzehn: Jeder für sich schlüge sie im selben Bild noch
 * einmal an.
 */
const angespielt = new Map();
let transportLaeuft = false;

/** Spielt ein Trommelknopf dieses Geräts beim Ziehen im Stand an? Vorgabe an. */
export function anspielenAn(geraetId) {
  return !anspielenAus.has(geraetId);
}

export function setzeAnspielen(geraetId, an) {
  if (an) anspielenAus.delete(geraetId);
  else anspielenAus.add(geraetId);
}

/** Aus der Zeichenschleife der Fensterebene: Läuft der Sequenzer? Nur im Stand wird angespielt. */
export function setzeTransportLauf(laeuft) {
  transportLaeuft = Boolean(laeuft);
}

/** Geräte, deren Knöpfe im Stand anspielen: die Trommelfronten (Kerberos, Hypnos, Thanatos). */
const istTrommel = (artInfo) => artInfo?.front === 'trommel' || artInfo?.front === 'thanatos';

/** Der gespeicherte Wert einer Kennung (oder `pegelDb`) an einer Spur; `undefined`, wenn er fehlt. */
export function spurWert(projekt, spurId, kennung) {
  if (CLUB_REGLER[kennung]) return clubWert(projekt, spurId, kennung);
  const t = spurVon(projekt, spurId);
  if (!t) return undefined;
  const fx = fxAus(kennung);
  if (fx) return fxWert(projekt, spurId, fx);
  const w = kennung === 'pegelDb' ? t.channel?.gainDb : t.content?.instrument?.parameters?.[kennung];
  return Number.isFinite(w) ? w : undefined;
}

/** Rolle → Spur eines Geräts. */
export function rolleZuSpur(geraet) {
  return Object.fromEntries((geraet?.rollen ?? []).filter((r) => r.spur).map((r) => [r.rolle, r.spur]));
}

/**
 * Die lokale Vorwegnahme einer Tat `geraetWerte` für den Schreibweg: dieselben Werte an den Spuren des Geräts, eine
 * neue Projektfassung, nichts an Ort und Stelle geändert. Die Presetherkunft bekommt `geaendert`, wie es die Engine
 * setzt, damit der Punkt hinter dem Presetnamen im selben Bild steht. `fahrtenAus`: diese Bahnen aus, wie die
 * Engine es im selben Schritt tut.
 */
export function werteLokal(geraet, { werte = {}, pegelDb = {}, fahrtenAus = [] } = {}) {
  const werteAllein = werteLokalOhneBahnen(geraet, { werte, pegelDb });
  if (!fahrtenAus?.length) return werteAllein;
  const aus = bahnenAusLokal(fahrtenAus);
  return (p) => aus(werteAllein(p));
}

function werteLokalOhneBahnen(geraet, { werte = {}, pegelDb = {} } = {}) {
  const spuren = rolleZuSpur(geraet);
  const jeSpur = new Map();
  for (const [rolle, w] of Object.entries(werte)) if (spuren[rolle]) jeSpur.set(spuren[rolle], { werte: w });
  for (const [rolle, db] of Object.entries(pegelDb)) {
    if (!spuren[rolle]) continue;
    jeSpur.set(spuren[rolle], { ...(jeSpur.get(spuren[rolle]) ?? {}), pegel: db });
  }
  return (p) => {
    if (!p?.tracks) return p;
    const tracks = p.tracks.map((t) => {
      const neu = jeSpur.get(t.id);
      if (!neu) return t;
      const instrument = t.content?.instrument;
      return {
        ...t,
        content: neu.werte && instrument
          ? { ...t.content, instrument: { ...instrument, parameters: { ...instrument.parameters, ...neu.werte } } }
          : t.content,
        channel: neu.pegel !== undefined ? { ...t.channel, gainDb: neu.pegel } : t.channel,
      };
    });
    const liste = p.extensions?.beatgeraete?.liste;
    const extensions = liste
      ? { ...p.extensions, beatgeraete: { ...p.extensions.beatgeraete,
        liste: liste.map((g) => (g.id === geraet.id && g.preset ? { ...g, preset: { ...g.preset, geaendert: true } } : g)) } }
      : p.extensions;
    return { ...p, tracks, extensions };
  };
}

/** Der Wert, den das gewählte Werkspreset für Rolle und Kennung vorsieht (Doppelklick, Entf); sonst null. */
export function presetWert(artInfo, geraet, rolle, kennung) {
  const p = geraet?.preset;
  if (!p || p.quelle !== 'werk') return null;
  // Auch unter einer früheren Kennung ist es dasselbe Preset.
  const preset = werkPreset(artInfo, p.kennung);
  const w = kennung === 'pegelDb' ? preset?.pegelDb?.[rolle] : preset?.werte?.[rolle]?.[kennung];
  return Number.isFinite(w) ? w : null;
}

/** Werte und Pegel eines Geräts für „Sichern“, mit Live-Werten. */
export function geraetWerteAus(projekt, geraet, katalog, live = liveWert) {
  const art = katalog?.geraetearten?.find((a) => a.art === geraet.art);
  const werte = {};
  const pegelDb = {};
  for (const r of art?.rollen ?? []) {
    const spur = rolleZuSpur(geraet)[r.rolle];
    if (!spur) continue;
    const tafel = katalog.klangarten?.find((k) => k.name === r.klangart)?.parameter ?? [];
    werte[r.rolle] = {};
    for (const p of tafel) {
      const w = live(spur, p.id) ?? spurWert(projekt, spur, p.id);
      if (w !== undefined) werte[r.rolle][p.id] = w;
    }
    const db = live(spur, 'pegelDb') ?? spurWert(projekt, spur, 'pegelDb');
    if (db !== undefined) pegelDb[r.rolle] = db;
  }
  return { werte, pegelDb };
}

// ── Live-Werte dieser Seite ───────────────────────────────────────────────────────────────────────────────────────

const live = new Map();
const hoerer = new Set();
const schluessel = (spur, kennung) => `${spur}|${kennung}`;
/**
 * Das Projekt (`id`), zu dem die Tafel gehört; `null`, solange keins bekannt ist. Die Tafel ist nach Spur und Kennung
 * geschlüsselt, und eine Kopie oder Version behält die Spurkennungen: Ohne diesen Merker wanderten Live-Werte in das
 * nächste geöffnete Projekt und überdeckten dort dessen Werte.
 */
let liveProjekt = null;
/**
 * Gleich bis auf die Rundung des Drahts (1e-6 relativ): Die Engine legt Gerätewerte als f32 ab, und `serde_json`
 * schreibt sie als `f as f64` — 0,58 kommt als 0,5799999833106995 zurück. Ein genauer Vergleich ließe den Live-Wert
 * darum nach jedem eigenen Zug stehen, und er überdeckte den Projektwert. Die f32-Rundung liegt unter 6e-8 relativ;
 * ein Reglerschritt (Feinstufe 0,1 % des Bereichs) weit darüber.
 */
const fastGleich = (a, b) => a === b || Math.abs(a - b) <= 1e-6 * Math.max(Math.abs(a), Math.abs(b));
/** Ein anderes Projekt als das der Tafel. */
function liveProjektPruefen(projekt) {
  const id = projekt?.id ?? null;
  if (id === liveProjekt) return;
  if (liveProjekt !== null) live.clear();
  liveProjekt = id;
}

/** Der Live-Wert eines Zuges oder einer anderen Sitzung, solange der Projektstand ihn nicht trägt. */
export function liveWert(spur, kennung) {
  return live.get(schluessel(spur, kennung));
}

/** Setzt einen Live-Wert und ruft sofort alle Knöpfe dieser Spur und Kennung (im selben Bild). */
export function liveSetzen(spur, kennung, wert, quelle = null) {
  live.set(schluessel(spur, kennung), wert);
  for (const fn of hoerer) fn(spur, kennung, wert, quelle);
}

/** Hört auf jeden Live-Wert (Zug, andere Sitzung): `fn(spur, kennung, wert, quelle)`; gibt die Abmeldung zurück. */
export function abonniereLive(fn) {
  hoerer.add(fn);
  return () => hoerer.delete(fn);
}

const NICHTS = Object.freeze([]);
let vorschau = () => NICHTS;
/** `fn(spur)` nennt `[[Kennung, Wert]]`, was die Oberfläche an dieser Spur gerade selbst fährt (`fahrt-aufnahme.js`). */
export const vorschauMelden = (fn) => { vorschau = fn; };
/**
 * Eine Bewegung, die man schon hört und die noch in keinem Projekt steht. Knöpfe zeigen sie wie eine Fahrt, und sie geht der
 * gespeicherten vor.
 */
export const vorschauAn = (spur) => vorschau(spur) ?? NICHTS;

/** Alle Knöpfe dieser Seite (Gerätefenster und Inspektor), damit die Musterwahl ihre Züge beenden kann. */
const knoepfe = new Set();

// ── Was man hört: die Fahrt am Knopf

/** Knöpfe, die gerade den Wert einer Fahrt zeigen: Ohne Lauf kehren nur sie zum gespeicherten Wert zurück. */
const fahrtZeigend = new Set();
/**
 * So oft (ms) wechseln im Lauf die Zahlen unter den fahrenden Knöpfen, alle im selben Bild: Ein Textwechsel kostet eine
 * Layoutrunde samt Trefferprüfung, und schneller als achtmal je Sekunde liest niemand eine Zahl. Ring und Zeiger folgen
 * weiter je Bild.
 */
const ZAHL_TAKT_MS = 125;
let zahlZuletzt = -Infinity;
/** Knöpfe, die zu sehen sind (IntersectionObserver: ein Fenster, das zu ist, ein verborgener Reiter, ein weggerollter
 * Inspektor zählen nicht). Nur sie rechnen im Lauf ihre Fahrt. Ohne Beobachter (kein Browser) gelten alle. */
const sichtbar = new Set();
function sichtbarAnmelden(el, eintrag) {
  if (typeof IntersectionObserver !== 'function') { sichtbar.add(eintrag); return; }
  eintrag.sicht = sichtVon(el, el, (ja) => { if (ja) sichtbar.add(eintrag); else sichtbar.delete(eintrag); });
}
function sichtbarAbmelden(eintrag) {
  sichtbar.delete(eintrag);
  fahrtZeigend.delete(eintrag);
  eintrag.sicht?.weg();
}

/**
 * Aus der Zeichenschleife der Fensterebene, je Bild: `{ spielt, klingt, klingtTick }` — läuft die Zeitlinie, das
 * klingende Muster und die Stelle darin in Ticks (`seq-ort.js`). Im Lauf rechnet jeder sichtbare Knopf den Wert seiner
 * Fahrt und zeigt ihn. Ist die Stelle kurz unbekannt (kein frischer Bericht seit 500 ms) oder ein Knopf nicht zu
 * sehen, bleibt seine Anzeige stehen.
 */
export function fahrtenZeichnen(bild, jetzt = performance.now()) {
  if (!bild?.spielt || !bild.klingt) {
    for (const k of [...fahrtZeigend]) k.fahrtZeigen(null);
    return;
  }
  if (!Number.isFinite(bild.klingtTick)) return;
  const zahl = jetzt - zahlZuletzt >= ZAHL_TAKT_MS;
  if (zahl) zahlZuletzt = jetzt;
  for (const k of sichtbar) k.fahrtZeigen(bild, zahl);
}

/**
 * Die Musterwahl im Studio: Jeder laufende Zug endet wie ein Loslassen und behält sein Muster. Sie kennt Spur und
 * Kennung, kein Muster: Ein Live-Wert des alten Musters überdeckte sonst den Wert des neuen, bis der Projektstand
 * ihn trägt.
 */
export function zuegeBeenden({ live: leeren = true } = {}) {
  for (const k of [...knoepfe]) {
    try { k.zugBeenden(); } catch { /* Ein Knopf hält die anderen nicht auf. */ }
  }
  if (leeren) live.clear();
}

/** Ein Live-Wert entfällt, sobald der Projektstand ihn trägt (bis auf die Rundung des Drahts); ein anderes Projekt
 * leert die ganze Tafel. Jeder Knopf ruft es mit dem Stand des Schreibwegs (`aktualisiere`). */
export function liveAufraeumen(projekt) {
  liveProjektPruefen(projekt);
  for (const [k, w] of live) {
    const [spur, kennung] = k.split('|');
    const p = spurWert(projekt, spur, kennung);
    if (p !== undefined && fastGleich(p, w)) live.delete(k);
  }
}

/**
 * Ein Ereignis `seqGeraetWerte` einer anderen Sitzung oder der Engine als Live-Werte — am globalen
 * Sequenzer wie an einem Deck-Sequenzer (`seqDeck`).
 */
export function werteAusEreignis(ereignis, projekt) {
  if (!ereignis || (!ereignis.werte && !Number.isFinite(ereignis.pegelDb))) return;
  liveProjektPruefen(projekt);
  const spur = spurVonStimme(projekt, ereignis.stimme, ereignis.seqDeck ?? null);
  if (!spur) return;
  for (const [kennung, wert] of Object.entries(ereignis.werte ?? {})) if (Number.isFinite(wert)) liveSetzen(spur, kennung, wert, 'fremd');
  if (Number.isFinite(ereignis.pegelDb)) liveSetzen(spur, 'pegelDb', ereignis.pegelDb, 'fremd');
}

// ── Knöpfe ────────────────────────────────────────────────────────────────────────────────────────────────────────

/** Die Taten einer Handlung mit zwei Reglern (Klangfläche, Würfel) als eine Tat `geraetWerte` — ein Rückgängig-Schritt.
 * Solange `gemeinsameTat` läuft, sammelt sie, was die Knöpfe an ihrem Ende schreiben. */
let sammlung = null;
function schreibeTat(schreibweg, g, rumpf) {
  if (!sammlung) { schreibweg?.tat?.(rumpf, werteLokal(g, rumpf)); return; }
  sammlung.push({ schreibweg, g, rumpf });
}

/** Fügt mehrere Rümpfe `geraetWerte` desselben Geräts und Musters zusammen (rein, für den Test). */
export function tatenVereinen(ruempfe) {
  const aus = { tat: 'geraetWerte', geraet: ruempfe[0]?.geraet };
  for (const r of ruempfe) {
    if (r.muster) aus.muster = r.muster;
    for (const [rolle, w] of Object.entries(r.werte ?? {})) {
      aus.werte ??= {};
      aus.werte[rolle] = { ...(aus.werte[rolle] ?? {}), ...w };
    }
    if (r.pegelDb) aus.pegelDb = { ...(aus.pegelDb ?? {}), ...r.pegelDb };
    if (r.fahrtenAus?.length) aus.fahrtenAus = [...new Set([...(aus.fahrtenAus ?? []), ...r.fahrtenAus])];
  }
  return aus;
}

export function gemeinsameTat(fn) {
  if (sammlung) { fn(); return; }
  sammlung = [];
  let liste = [];
  try { fn(); } finally { liste = sammlung; sammlung = null; }
  if (!liste.length) return;
  const { schreibweg, g } = liste[0];
  schreibeTat(schreibweg, g, tatenVereinen(liste.map((x) => x.rumpf)));
}

/**
 * Ein Knopf an einem Katalogparameter (oder dem Pegel) eines Geräts: Spalte mit Knopf, Namen und Wertanzeige.
 * Mehrere Rollen (`rollen`) machen ihn zum Gruppenregler: Er zeigt den Wert der ersten und schreibt alle.
 *
 * @param {HTMLElement} eltern
 * @param {{ geraet: object, artInfo: object, rollen: string[], param: object, schreibweg: object, sende: Function, groesse?: number,
 *   beschriftung?: string|null, nameZeigen?: boolean, knopfName?: string, beiHinweis?: (satz: string) => void, beiAnzeige?: (wert:
 *   number, fahrt: boolean) => void }} o `beiAnzeige` hört jeden Wert, den eine Fahrt im Lauf an den Knopf schreibt (die Klangfläche
 *   folgt ihm). Ein Regler, der keinem Gerät gehört, nennt statt dessen `ziele()`, die Kennungen, die er stellt, und schreibt
 *   selbst: `behalte(wert, fahrtenAus)` am Ende eines Zugs, `fahrtAn(bahnen)` nach einem Klick auf den Ring. `kette()` nennt ihm im
 *   Lauf die Stelle im Stück: Dort kann ihn eine Fahrt des Stücks führen (`kettenfahrt.js`). `sicht`: Ein Regler ohne Platz auf der
 *   Platte nennt das Element, das ihn zeigt; ist es zu sehen, rechnet er im Lauf seine Fahrt.
 */
export function baueKnopf(eltern, o) {
  const { artInfo, rollen = [], param, schreibweg, sende = () => {}, groesse = null, nameZeigen = true } = o;
  const geraet = () => o.geraetJetzt?.() ?? o.geraet;
  const spuren = o.ziele ?? (() => rollen.map((r) => rolleZuSpur(geraet())[r]).filter(Boolean));
  const spalte = document.createElement('div');
  spalte.className = 'gf-knopf';
  spalte.dataset.knopf = `${o.knopfName ?? rollen[0]}/${param.id}`;
  const dreh = document.createElement('div');
  dreh.className = 'dreh';
  if (groesse) dreh.style.setProperty('--groesse', `${groesse}px`);
  const regler = document.createElement('input');
  regler.type = 'range';
  regler.setAttribute('aria-label', o.beschriftung ?? param.name);
  const zeiger = document.createElement('span');
  zeiger.className = 'zeiger';
  dreh.append(regler, zeiger);
  spalte.append(dreh);
  // Zwei Teile entstehen erst mit der ersten Fahrt dieses Reglers: der Strich des gespeicherten Werts am Ring und die Marke „Fahrt
  // aus“. Ein Gerät hat dreißig Knöpfe.
  let satzStrich = null, marke = null, benannt = o.beschriftung ?? param.name;
  if (nameZeigen) {
    const name = document.createElement('span');
    name.className = 'gf-knopf-name';
    name.textContent = param.name;
    name.setAttribute('aria-hidden', 'true');
    spalte.append(name);
  }
  eltern.append(spalte);
  // Woran die Fahrtschleife ihren Lichtpunkt hängt: der Regler dieser Spur. Stellt er mehrere Stimmen, stehen alle daneben,
  // denn jede hat ihre eigene Bahn.
  const fahrtZielSetzen = () => {
    const alle = spuren(), z = `${alle[0] ?? ''}|${param.id}`, s = alle.length > 1 ? alle.join('|') : '';
    if (spalte.dataset.fahrtZiel !== z) spalte.dataset.fahrtZiel = z;
    if ((spalte.dataset.fahrtStimmen ?? '') === s) return;
    if (s) spalte.dataset.fahrtStimmen = s; else delete spalte.dataset.fahrtStimmen;
  };
  fahrtZielSetzen();

  const gespeichert = () => {
    const s = spuren()[0];
    const p = schreibweg?.projekt?.();
    return s ? (liveWert(s, param.id) ?? spurWert(p, s, param.id) ?? param.vorgabe) : param.vorgabe;
  };
  const vorgabeJetzt = () => o.vorgabe?.() ?? (rollen.length ? presetWert(artInfo, geraet(), rollen[0], param.id) : null) ?? param.vorgabe;

  let gezeigt = gespeichert(), nachlese = 0;
  let vorgabe = vorgabeJetzt();
  let selbst = false;

  // Ein Fehler der Engine (Stimme trägt kein Gerät, Wert außerhalb …) steht am Knopf und in der Front — einmal je Zug.
  const fehlerZeigen = (satz) => {
    spalte.dataset.fehler = 'true';
    spalte.title = satz;
    regler.setAttribute('aria-description', satz);
    o.beiHinweis?.(satz);
  };
  const fehlerWeg = () => {
    if (spalte.dataset.fehler === undefined) return;
    delete spalte.dataset.fehler;
    // Nach dem Fehler steht wieder der Satz der Fahrt am Knopf, falls eine ihn führt oder sie aus ist.
    if (fahrtSatz()) spalte.title = fahrtSatz(); else spalte.removeAttribute('title');
    regler.removeAttribute('aria-description');
  };
  const zeigeLive = (w) => {
    gezeigt = w;
    selbst = true;
    for (const s of spuren()) liveSetzen(s, param.id, w, 'zug');
    selbst = false;
  };
  // Die Hand am Regler: Jeder Live-Befehl trägt `griff: true`, der des Endes `griff: false`.
  const mitGriff = true;
  let griffOffen = false;
  let zug = null;
  // `gehoert` ist der Wert, den die Engine in diesem Zug zuletzt mit `griff: true` hörte.
  let zugMuster = null;
  let gehoert;
  // Loslassen hält den Handwert: die eingeschalteten Bahnen dieses Reglers im Muster des Zugs. Nur das Behalten
  // (`beiEnde`) schaltet sie aus — ein Abbruch und ein eigens gesendetes Loslassen (`griffLos`) gehen ebenfalls als
  // „ende“ hinaus und tragen darum nie `fahrtAus`.
  let zugBahnen = [];
  let endeMitFahrtAus = false;
  let fahrtAusGesendet = false;
  // Der Musterplatz dieser Bahnen: Die Engine lässt genau die Bahn dieses Musters ruhen.
  let endePlatz = 0;
  const darfLive = () => schreibweg?.liveErlaubt?.(zugMuster ?? undefined) ?? true;
  const griffLos = (w) => {
    if (!griffOffen) return;
    griffOffen = false;
    zug?.endeSenden(w);
  };
  // Anspielen im Stand: Ein Trommelknopf spielt beim Ziehen seine Rolle an, höchstens alle 150 ms — hinter dem Bild, in dem
  // die Live-Werte hinausgehen, damit der Schlag sie alle schon hört. Gezählt wird beim Senden, nicht beim Ereignis: Laufen
  // Bilder gebündelt (verdecktes Fenster, kopfloser Browser), kämen sonst zwei Schläge dicht hintereinander.
  const vielleichtAnspielen = () => {
    const spur = spuren()[0], uhr = () => globalThis.performance?.now?.() ?? Date.now();
    if (!spur || !istTrommel(artInfo) || transportLaeuft || !anspielenAn(geraet()?.id)) return;
    const stand = angespielt.get(spur) ?? { zuletzt: -Infinity, bestellt: false };
    if (stand.bestellt) return;
    stand.bestellt = true;
    angespielt.set(spur, stand);
    const schlage = () => {
      stand.bestellt = false;
      if (transportLaeuft) return;
      stand.zuletzt = uhr();
      anspielen(sende, schreibweg?.projekt?.(), spur, 36, 100, 120);
    };
    const bild = globalThis.requestAnimationFrame ?? ((fn) => setTimeout(fn, 0));
    bild(() => setTimeout(schlage, Math.max(0, stand.zuletzt + ANSPIELEN_ABSTAND_MS - uhr())));
  };
  zug = liveZug({
    element: regler,
    live: (w, art) => {
      const fahrtAus = art === 'ende' && endeMitFahrtAus;
      const r = zugSendung({ projekt: schreibweg?.projekt?.(), spuren: spuren(), kennung: param.id, wert: w,
        ende: art === 'ende', mitGriff, darf: darfLive(), gehoert, fahrtAus, platz: endePlatz });
      if (fahrtAus && r.befehle.some((b) => b.fahrtAus)) fahrtAusGesendet = true;
      if (r.griffOffen !== undefined) griffOffen = r.griffOffen;
      gehoert = r.gehoert;
      return r.befehle;
    },
    ende(w) {
      const g = geraet();
      const rumpf = { tat: 'geraetWerte', geraet: g?.id };
      // Das Muster des Zugs; die Hülle (`geraet-musterklang.js`) nimmt es nur, wenn das Projekt Klang je Muster trägt.
      if (zugMuster) rumpf.muster = zugMuster;
      zugMuster = null;
      if (param.id === 'pegelDb') rumpf.pegelDb = Object.fromEntries(rollen.map((r) => [r, w]));
      else rumpf.werte = Object.fromEntries(rollen.map((r) => [r, { [param.id]: w }]));
      // Die Fahrt, die die Hand überstimmt hat, geht mit dem Wert aus.
      if (zugBahnen.length) rumpf.fahrtenAus = zugBahnen;
      if (endeMitFahrtAus && !fahrtAusGesendet) zug.endeSenden(w);
      zugBahnen = [];
      endeMitFahrtAus = false;
      fahrtAusGesendet = false;
      endePlatz = 0;
      if (o.behalte) o.behalte(w, rumpf.fahrtenAus ?? []);
      else schreibeTat(schreibweg, g, rumpf);
    },
    sende,
    beiFehler: fehlerZeigen,
  });

  /** Führt hier eine Fahrt des Stücks? Dann gibt das Loslassen den Regler nur zurück. */
  const fuehrtStueck = () => kettenfahrtFuehrt(schreibweg?.projekt?.(), spuren(), param.id, o.kette?.());
  let stueckGriff = false;
  const handlung = {
    beiZug(w) {
      if (!zug.laeuft) {
        fehlerWeg();
        stueckGriff = (griffOffen && stueckGriff) || fuehrtStueck();
        zugMuster = schreibweg?.musterId?.() ?? null;
        zugBahnen = bahnenImMuster(schreibweg?.projekt?.(), spuren(), param.id, zugMuster);
      }
      zeigeLive(w);
      zug.wert(w);
      if (griffOffen && !darfLive()) griffLos(gehoert);
      vielleichtAnspielen();
    },
    beiEnde(w) {
      if (stueckGriff || fuehrtStueck()) { handlung.beiAbbruch(w); return; }
      zeigeLive(w);
      // Ohne Zug davor (Doppelklick, Zahleneingabe) die Bahnen des bearbeiteten Musters jetzt.
      const muster = zugMuster ?? schreibweg?.musterId?.() ?? null;
      if (!zugBahnen.length) zugBahnen = bahnenImMuster(schreibweg?.projekt?.(), spuren(), param.id, muster);
      // „Fahrt aus“ auch, wenn gerade ein anderes Muster klingt: Die Engine lässt genau die Bahn dieses Musters ruhen
      // und setzt den Wert nicht in die Zeile des klingenden.
      endeMitFahrtAus = zugBahnen.length > 0;
      endePlatz = endeMitFahrtAus ? musterPlatz(schreibweg?.projekt?.(), muster) : 0;
      zug.ende(w);
    },
    // Abbruch oder Loslassen ohne Änderung. Keine Tat, also bleibt auch die Fahrt an.
    beiAbbruch(w) {
      // Unter dem Stück geht der gespeicherte Wert hinaus.
      const p = schreibweg?.projekt?.(), stueck = stueckGriff || fuehrtStueck(), los = stueck ? spurWert(p, spuren()[0], param.id) ?? param.vorgabe : w;
      stueckGriff = false;
      zugBahnen = [];
      endeMitFahrtAus = false;
      endePlatz = 0;
      zug.abbrechen(los);
      griffLos(los);
      zugMuster = null;
      if (stueck) for (const s of spuren()) liveSetzen(s, param.id, spurWert(p, s, param.id) ?? param.vorgabe, 'fahrt');
      // Mit der Hand geht auch ihr Wert. Bliebe er als Live-Wert liegen, überdeckte er die nächste Änderung, die nicht von diesem Knopf
      // kommt (eine Formtaste, ein Preset), und eine Fahrt, die wieder führt.
      for (const s of spuren()) live.delete(schluessel(s, param.id));
    },
  };

  const griff = ruesteDrehregler(regler, {
    parameter: param,
    wert: gezeigt,
    vorgabe,
    farbe: artInfo?.farbe,
    ...handlung,
    beiHinweis: o.beiHinweis,
  });

  // Die Fahrt-Marke: Führt eine Fahrt im bearbeiteten Muster diesen Regler, sagt es der Knopf (`data-fahrt`, ein Punkt
  // am Rand) und sein Titel — solange kein Fehler dort steht; ist sie aus, weil die Hand ihren Wert behalten hat,
  // steht dort ein hohler Ring (`data-fahrt="aus"`). Ohne bekanntes Muster: irgendein Muster.
  const FAHRT_SATZ = 'Eine Fahrt im Muster führt diesen Regler: Im Lauf zeigen Zeiger und Zahl, was klingt, der Strich am Ring den gespeicherten Wert. Solange die Hand greift, gilt die Hand; Loslassen behält den Wert und schaltet die Fahrt aus.';
  const FAHRT_AUS_SATZ = 'Die Fahrt dieses Reglers ist im Muster aus: Beim Loslassen blieb der Wert der Hand. Ein Klick auf den Ring oder Rückgängig schaltet sie wieder ein.';
  const STUECK_SATZ = 'Das Stück fährt diesen Regler (Reiter „Ablauf“): Zeiger und Zahl zeigen, was klingt, der Strich am Ring den gespeicherten Wert. Solange die Hand greift, gilt die Hand; Loslassen gibt ihn zurück.';
  /** Zeigt der Knopf gerade eine Fahrt des Stücks? Dann sagt sein Satz, was Loslassen dort tut. */
  let stueckFaehrt = false;
  const fahrtSatz = () => (stueckFaehrt ? STUECK_SATZ : { true: FAHRT_SATZ, aus: FAHRT_AUS_SATZ }[spalte.dataset.fahrt] ?? '');
  const satzStellen = () => {
    if (spalte.dataset.fehler !== undefined) return;
    if (fahrtSatz()) spalte.title = fahrtSatz();
    else if ([FAHRT_SATZ, FAHRT_AUS_SATZ, STUECK_SATZ].includes(spalte.title)) spalte.removeAttribute('title');
  };
  const zeigeFahrt = () => {
    const stand = fahrtZustand(schreibweg?.projekt?.(), spuren()[0], param.id, schreibweg?.musterId?.() ?? null);
    const wert = stand === 'an' ? 'true' : stand === 'aus' ? 'aus' : undefined;
    if (wert === spalte.dataset.fahrt) return;
    // Nur der Ring „aus“ ist ein Knopf; verschwindet er unter dem Fokus, geht der Fokus an den Regler.
    const markeHatteFokus = marke?.isConnected && document.activeElement === marke;
    if (wert === 'aus') marke ??= baueMarke();
    if (marke) marke.hidden = wert !== 'aus';
    if (markeHatteFokus && marke.hidden) regler.focus({ preventScroll: true });
    if (wert) spalte.dataset.fahrt = wert; else delete spalte.dataset.fahrt;
    satzStellen();
  };
  zeigeFahrt();
  // Die Marke „Fahrt aus“ ist ein Knopf: Ein Klick schaltet die Fahrt dieses Reglers im bearbeiteten Muster wieder
  // ein, ohne den Wert zu ändern. Den Ring zeichnet weiter `.gf-knopf[data-fahrt]::before`; der Knopf liegt als
  // Trefferfläche darüber und ist nur im Zustand „aus“ zu sehen (`zeigeFahrt`).
  function baueMarke() {
    const k = document.createElement('button');
    k.type = 'button';
    k.className = 'gf-fahrt-marke';
    k.title = 'Fahrt wieder einschalten';
    k.setAttribute('aria-label', `${benannt}: Fahrt wieder einschalten`);
    // Die ausgeschalteten Bahnen dieses Reglers im bearbeiteten Muster wieder an: eine Tat `geraetWerte` allein mit `fahrtenAn`,
    // ein Rückgängig-Schritt, kein Wert. Die Vorwegnahme zeigt den Punkt sofort.
    k.addEventListener('click', (e) => {
      e.preventDefault();
      e.stopPropagation();
      if (spalte.dataset.fahrt !== 'aus' || zug.laeuft) return;
      const ids = bahnenImMuster(schreibweg?.projekt?.(), spuren(), param.id, schreibweg?.musterId?.() ?? null, false);
      if (!ids.length) return;
      if (o.fahrtAn) o.fahrtAn(ids);
      else schreibweg?.tat?.({ tat: 'geraetWerte', geraet: geraet().id, fahrtenAn: ids }, bahnenAnLokal(ids));
      zeigeFahrt();
    });
    spalte.append(k);
    return k;
  }

  // Was man hört: Führt im klingenden Muster eine eingeschaltete Fahrt diesen Regler, zeigt der Knopf im Lauf ihren Wert
  // (`fahrtWert`; Zeiger und Zahl in der Fahrtfarbe, `data-fahrt-zeigt`) und den gespeicherten Wert als Strich am Ring
  // (`--satz-anteil`). Gerufen von `fahrtenZeichnen`, höchstens einmal je Bild; `lage` null beendet die Anzeige.
  let fahrtWert = null;
  let fahrtQuelle = { projekt: undefined, muster: undefined, spur: null, bahn: null };
  let satzGezeigt;
  const markeSatz = (w) => {
    if (w === null) {
      if (satzGezeigt === undefined) return;
      satzGezeigt = undefined;
      delete dreh.dataset.fahrtZeigt;
      dreh.style.removeProperty('--satz-anteil');
      dreh.removeAttribute('title');
      return;
    }
    if (w === satzGezeigt) return;
    satzGezeigt = w;
    if (!satzStrich) {
      satzStrich = document.createElement('span');
      satzStrich.className = 'dreh-satz';
      satzStrich.setAttribute('aria-hidden', 'true');
      dreh.append(satzStrich);
    }
    dreh.dataset.fahrtZeigt = 'true';
    dreh.style.setProperty('--satz-anteil', String(wertZuAnteil(param, w)));
    dreh.title = `Fahrt im Lauf: Zeiger und Zahl zeigen, was klingt · gespeichert ${formatiere(param, w)}`;
  };
  const fahrtZeigen = (lage, zahl = true) => {
    if (zug.laeuft || istGehalten(regler)) return;
    let v = null;
    let satz = null;
    let vomStueck = false;
    if (lage) {
      // Spur und Bahn nur bei neuem Projektstand oder anderem klingendem Muster suchen, nicht je Bild.
      const p = schreibweg?.projekt?.();
      if (p !== fahrtQuelle.projekt || lage.klingt !== fahrtQuelle.muster) {
        const s = spuren()[0] ?? null;
        fahrtQuelle = { projekt: p, muster: lage.klingt, spur: s, bahn: s ? fahrtBahn(p, s, param.id, lage.klingt) : null };
      }
      // Eine Fahrt des Stücks geht der des Musters vor, beiden, was unter der Hand gerade erst schwingt.
      const stueck = o.kette ? kettenfahrt(p, fahrtQuelle.spur, param.id, lage.kette) : null, bahn = stueck?.bahn ?? fahrtQuelle.bahn;
      const schwingt = vorschauAn(fahrtQuelle.spur).find(([kennung]) => kennung === param.id);
      if (schwingt) {
        satz = spurWert(p, fahrtQuelle.spur, param.id) ?? param.vorgabe;
        v = schwingt[1];
      } else if (bahn && (schreibweg?.liveErlaubt?.() ?? true)) {
        satz = spurWert(p, fahrtQuelle.spur, param.id) ?? param.vorgabe;
        const hand = liveWert(fahrtQuelle.spur, param.id);
        vomStueck = !!stueck;
        if (hand === undefined || fastGleich(hand, satz)) v = fahrtWertBei(bahn, param, stueck ? stueck.tick : lage.klingtTick);
      }
    }
    if (vomStueck !== stueckFaehrt) { stueckFaehrt = vomStueck; satzStellen(); }
    if (v === null) {
      if (fahrtWert === null) return;
      fahrtWert = null;
      o.beiAnzeige?.(gespeichert(), false);
      fahrtZeigend.delete(eintrag);
      markeSatz(null);
      gezeigt = gespeichert();
      griff.setze(gezeigt, { vonAussen: true });
      return;
    }
    // Das erste Bild einer Fahrt zeigt auch ihre Zahl sofort, danach wechselt sie im gemeinsamen Takt.
    const erstes = fahrtWert === null;
    if (erstes) fahrtZeigend.add(eintrag);
    fahrtWert = v;
    markeSatz(satz);
    gezeigt = v;
    griff.setze(v, { vonAussen: true, faehrt: true, zahl: zahl || erstes });
    o.beiAnzeige?.(v, true);
  };
  // Die Musterwahl beendet den Zug wie ein Loslassen; ohne Handlung tut es nichts.
  const eintrag = { zugBeenden: () => griff.beendeHandlung?.(), fahrtZeigen };

  const abmelden = (() => {
    const fn = (spur, kennung, wert) => {
      if (selbst || kennung !== param.id || spur !== spuren()[0] || wert === gezeigt) return;
      // Solange die Hand am Knopf ist, schreibt kein fremder Wert hinein.
      if (zug.laeuft || istGehalten(regler)) return;
      // Zeigt der Knopf eine Fahrt, entscheidet das nächste Bild (`fahrtZeigen`): Ein Echo des gespeicherten Werts
      // ändert nichts, eine andere Hand zeigt er dort.
      if (fahrtWert !== null) return;
      gezeigt = wert;
      griff.setze(wert, { vonAussen: true });
    };
    hoerer.add(fn);
    knoepfe.add(eintrag);
    // Beobachtet wird die Hülle, nicht die Spalte: In der Pultzeile der Trommeln ist `.gf-knopf` `display: contents`
    // und hätte keinen Kasten, also nie „sichtbar“. Ein Regler ohne Knopf auf der Platte nennt das Bild, das ihn zeigt (`sicht`).
    const sicht = o.sicht ?? dreh;
    sichtbarAnmelden(sicht, eintrag);
    return () => { hoerer.delete(fn); knoepfe.delete(eintrag); sichtbarAbmelden(eintrag); };
  })();

  return {
    element: spalte,
    regler,
    griff,
    param,
    /** Was der Knopf gerade zeigt: Fahrt, Hand oder gespeicherter Wert. */
    wert: () => gezeigt,
    gespeichert,
    /**
     * Die Hand von außen (Klangfläche, Würfel): derselbe Weg wie ein Zug am Knopf — live, eine Tat am Ende. Ring und Strich folgen
     * in jedem Bild, die Zahl im Takt.
     */
    hand: {
      zug(w) { griff.setze(w, { vonAussen: true, faehrt: true }); handlung.beiZug(w); },
      ende(w) { griff.setze(w, { vonAussen: true }); handlung.beiEnde(w); },
      abbruch(w) { griff.setze(w, { vonAussen: true }); handlung.beiAbbruch(w); },
    },
    /** Nach einer Änderung am Projekt: Wert und Presetwert neu lesen; schreibt nur, was sich geändert hat. */
    aktualisiere() {
      liveAufraeumen(schreibweg?.projekt?.());
      fahrtZielSetzen();
      zeigeFahrt();
      // Sicherheitsnetz: Ein Zug, der ohne Ende verfiel, lässt die Hand an der Engine los.
      if (griffOffen && !zug.laeuft) griffLos(gezeigt);
      const w = gespeichert();
      // Zeigt der Knopf eine Fahrt, folgt nur der Strich am Ring dem gespeicherten Wert; den Wert zeigt das Bild.
      if (fahrtWert !== null) markeSatz(w);
      // Ein eigenes Wort (`param.wort`) kann von einem anderen Regler abhängen: Es wird auch bei gleichem Wert neu gefragt.
      else if ((w !== gezeigt || param.wort) && !zug.laeuft && !istGehalten(regler)) { gezeigt = w; griff.setze(w, { vonAussen: true }); }
      // Kurz nach dem Loslassen gilt am Knopf noch die Hand. Was in dieser Zeit am Stück geschah, etwa Strg + Z, liest er danach.
      else if (w !== gezeigt) { clearTimeout(nachlese); nachlese = setTimeout(() => { this.aktualisiere(); o.beiAnzeige?.(gezeigt, false); }, NACHLAUF_MS); }
      const v = vorgabeJetzt();
      if (v !== vorgabe) { vorgabe = v; griff.setzeVorgabe?.(v); }
    },
    /** Ein anderes Gerät derselben Art am selben Knopf: Fehler und Fahrt des vorigen enden, dann liest er neu. */
    neuesGeraet(beschriftung = null) {
      fehlerWeg();
      if (fahrtWert !== null) fahrtZeigen(null);
      fahrtQuelle = { projekt: undefined, muster: undefined, spur: null, bahn: null };
      gehoert = undefined;
      if (beschriftung) {
        benannt = beschriftung;
        regler.setAttribute('aria-label', beschriftung);
        marke?.setAttribute('aria-label', `${beschriftung}: Fahrt wieder einschalten`);
      }
      this.aktualisiere();
    },
    zerstoere() {
      clearTimeout(nachlese);
      griffLos(gezeigt);
      abmelden();
      zug.zerstoere();
      griff.zerstoere?.();
      spalte.remove();
    },
  };
}

// ── Menü ──────────────────────────────────────────────────────────────────────────────────────────────────────────

let menueZaehler = 0;

/**
 * Ein kleines Menü an einem Knopf („Vorlage ▾“, „Füllen ▾“, das Schrittmenü). Einträge kommen beim Öffnen aus
 * `eintraege()`; ein gesperrter Eintrag trägt seinen Satz als Grund. Escape schließt es und gibt den Fokus an den
 * Auslöser zurück, ohne das Fenster zu schließen (die Ebene fragt `offen()`).
 *
 * @param {HTMLElement} eltern Ort des Auslösers; ohne `knopf` entsteht einer
 * @param {{ text?: string, beschriftung?: string, eintraege: () => { text: string, tat: Function, gesperrt?: string }[],
 *           knopf?: HTMLElement|null }} o
 */
export function erstelleMenue(eltern, o) {
  const nr = ++menueZaehler;
  const ac = new AbortController();
  const s = { signal: ac.signal };
  let knopf = o.knopf ?? null;
  if (!knopf) {
    knopf = document.createElement('button');
    knopf.type = 'button';
    knopf.className = 'gf-werkzeug gf-menue-knopf';
    knopf.textContent = `${o.text} ▾`;
    if (o.beschriftung) knopf.setAttribute('aria-label', o.beschriftung);
    eltern.append(knopf);
  }
  knopf.setAttribute('aria-haspopup', 'menu');
  knopf.setAttribute('aria-expanded', 'false');
  const liste = document.createElement('div');
  liste.className = 'gf-menue';
  liste.id = `gf-menue-${nr}`;
  liste.setAttribute('role', 'menu');
  liste.hidden = true;
  knopf.setAttribute('aria-controls', liste.id);
  // Das Menü hängt im Fenster (nicht im Auslöser): So erbt es Schrift und Farben und bleibt in der Fensterebene.
  const fenster = () => knopf.closest('.geraet-fenster') ?? document.body;
  let ausloeser = knopf;

  function schliesse({ fokus = true } = {}) {
    if (liste.hidden) return;
    liste.hidden = true;
    knopf.setAttribute('aria-expanded', 'false');
    liste.replaceChildren();
    if (fokus && ausloeser?.isConnected) ausloeser.focus({ preventScroll: true });
  }

  function oeffne({ an = knopf, x = null, y = null } = {}) {
    ausloeser = an;
    liste.replaceChildren();
    for (const e of o.eintraege()) {
      const b = document.createElement('button');
      b.type = 'button';
      b.className = 'gf-menue-eintrag';
      b.setAttribute('role', 'menuitem');
      b.textContent = e.text;
      if (e.gesperrt) {
        b.setAttribute('aria-disabled', 'true');
        b.title = e.gesperrt;
        b.setAttribute('aria-description', e.gesperrt);
      }
      b.addEventListener('click', (ev) => {
        if (e.gesperrt) { o.beiGesperrt?.(e.gesperrt); return; }
        schliesse();
        e.tat(ev);
      });
      liste.append(b);
    }
    const f = fenster();
    if (liste.parentElement !== f) f.append(liste);
    liste.hidden = false;
    knopf.setAttribute('aria-expanded', 'true');
    // Lage unter dem Auslöser (oder am Zeiger), im Fenster gehalten.
    const fr = f.getBoundingClientRect();
    const ar = an.getBoundingClientRect();
    const lr = liste.getBoundingClientRect();
    let links = (x ?? ar.left) - fr.left;
    let oben = (y ?? ar.bottom + 2) - fr.top;
    links = Math.max(4, Math.min(links, fr.width - lr.width - 4));
    if (oben + lr.height > fr.height - 4) oben = Math.max(4, (y ?? ar.top) - fr.top - lr.height - 2);
    liste.style.left = `${Math.round(links)}px`;
    liste.style.top = `${Math.round(oben)}px`;
    liste.querySelector('button')?.focus({ preventScroll: true });
  }

  knopf.addEventListener('click', () => (liste.hidden ? oeffne() : schliesse()), s);
  liste.addEventListener('keydown', (e) => {
    const eintraege = [...liste.querySelectorAll('button')];
    const i = eintraege.indexOf(document.activeElement);
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); schliesse(); return; }
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      e.stopPropagation();
      const j = (i + (e.key === 'ArrowDown' ? 1 : -1) + eintraege.length) % eintraege.length;
      eintraege[j]?.focus({ preventScroll: true });
    } else if (e.key === 'Home' || e.key === 'End') {
      e.preventDefault();
      eintraege[e.key === 'Home' ? 0 : eintraege.length - 1]?.focus({ preventScroll: true });
    } else if (e.key === 'Tab') {
      schliesse({ fokus: false });
    }
  }, s);
  document.addEventListener('pointerdown', (e) => {
    if (liste.hidden || liste.contains(e.target) || knopf.contains(e.target)) return;
    schliesse({ fokus: false });
  }, { signal: ac.signal, capture: true });

  return {
    knopf,
    liste,
    offen: () => !liste.hidden,
    oeffne,
    schliesse,
    zerstoere() { ac.abort(); liste.remove(); if (!o.knopf) knopf.remove(); },
  };
}

// ── Anspielen und Trackertasten ───────────────────────────────────────────────────────────────────────────────────

/** Spielt einen Ton auf der Stimme einer Spur kurz an (▷, Schrittaufnahme); ohne Stimme still. Die Adresse (global
 * oder Deck) trägt der Befehl selbst. */
export function anspielen(sende, projekt, spurId, pitch = 36, velocity = 100, dauerMs = 180) {
  const a = adresseVonSpur(projekt, spurId);
  if (!a) return false;
  const an = seqNoteAn(neueId(), a.stimme, pitch, velocity, undefined, a.seqDeck);
  if (!an) return false;
  if (!a.seqDeck) an.seqDeck = null;
  sende(an);
  setTimeout(() => {
    const aus = seqNoteAus(neueId(), a.stimme, undefined, undefined, a.seqDeck);
    if (!a.seqDeck) aus.seqDeck = null;
    sende(aus);
  }, dauerMs);
  return true;
}

/** Die Trackerbelegung der Studio-Klaviatur (`code`, nicht `key`): Halbtöne über dem C der gewählten Oktave. */
export const TRACKER_TASTEN = Object.freeze(new Map([
  ['KeyA', 0], ['KeyW', 1], ['KeyS', 2], ['KeyE', 3], ['KeyD', 4], ['KeyF', 5], ['KeyT', 6], ['KeyG', 7],
  ['KeyY', 8], ['KeyH', 9], ['KeyU', 10], ['KeyJ', 11], ['KeyK', 12], ['KeyO', 13], ['KeyL', 14],
]));

/** Der Ton einer Trackertaste in einer Oktave (C2 = 36 wie in der App), oder null außerhalb 24 bis 60. */
export function trackerTon(code, oktave) {
  const halb = TRACKER_TASTEN.get(code);
  if (halb === undefined) return null;
  const ton = 12 * (oktave + 1) + halb;
  return ton >= 24 && ton <= 60 ? ton : null;
}

/**
 * Was am Ort das gezeigte Muster bestimmt (Kennung, Nummer, Länge), als Marke: Eine Front zeichnet ihr Feld nur neu,
 * wenn sie sich ändert, nicht bei jedem Schrittwechsel.
 */
export function musterMarke(ortStand) {
  return `${ortStand?.musterId ?? ''}|${ortStand?.musterNr ?? ''}|${ortStand?.laengeTicks ?? ''}`;
}

/** Der Takt, mit dem das Raster des Studios gerade beginnt, ab 1; `null` ohne Raster. */
export const rasterTakt = (ortStand) => (Number.isFinite(ortStand?.seite) ? Math.floor(ortStand.seite / 16) + 1 : null);
/**
 * Der Takt, mit dem ein Schrittfeld aufgeht: im Stand der des Rasters darüber, sonst der gemerkte. Zeigten beide verschiedene Takte,
 * landete ein Schlag ungesehen in Takt 1.
 */
export const ersterTakt = (ortStand, gemerkt) => (!ortStand?.laeuft && rasterTakt(ortStand)) || Math.max(1, Number(gemerkt) || 1);

/**
 * Das Muster, das die Fenster zeigen: aus dem Ort des Studios, sonst das erste Muster des globalen
 * Sequenzers. `takte` zählt ganze Takte zu 16 Schritten, mindestens einen.
 */
export function musterJetzt(ort, projekt) {
  const a = ort?.aktuell?.();
  let id = a?.musterId ?? null;
  let laenge = Number(a?.laengeTicks) || 0;
  let nr = a?.musterNr ?? null;
  if (!id && projekt?.patterns) {
    const eigen = projekt.patterns.filter((m) => m.ownerId === projekt.globalSequencer?.id);
    const m = eigen[0] ?? projekt.patterns[0];
    id = m?.id ?? null;
    nr = m ? eigen.indexOf(m) + 1 || 1 : null;
  }
  const muster = projekt?.patterns?.find((m) => m.id === id);
  if (!laenge) laenge = Number(muster?.length?.tick) || 3840;
  return { id, nr, laengeTicks: laenge, takte: Math.max(1, Math.ceil(laenge / 3840)) };
}
