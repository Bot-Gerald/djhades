/**
 * Der Live-Abgriff: echte Messdaten der Engine für Live-Ansichten — Pegel, Spektrum, Schwingung, Stereobild und Hülle der
 * Summe, jeder Sequenzerspur und jedes Decks, dazu die Rechenwerte des Geräts dieser Spur. Gezeichnet wird in
 * `abgriff-bild.js`, die Schwingung über dem Takt in `takt-welle.js`.
 *
 * `abonniere(quelle, fn)` hält die Verbindung `/abgriff` nur, solange jemand zuhört und das Dokument sichtbar ist; alle
 * Zuhörer derselben Quelle teilen sich eine.
 */
import { erstelleHoerVersatz } from './hoer-uhr.js';
import { beobachteEreignisse, token } from './websocket.js';

/** Das Bild auf dem Draht, little endian. Dieselben Zahlen: `engine/src/audio/abgriff/bild.rs`. */
export const BILD_BYTES = 1720;
export const BAENDER = 160;
export const PUNKTE = 512;
export const PAARE = 256;
/** Zeitscheiben der Hülle, je Scheibe Tal und Spitze. */
export const HUELLE = 32;
/** Jede Fassung hängt hinter der vorigen nur an. */
const BYTES_JE_FASSUNG = { 3: 1288, 4: 1600, 5: 1612, 6: 1712, 7: BILD_BYTES };
const MERKER_SIGNAL = 1, MERKER_GEWUENSCHT = 2, MERKER_INNEN = 4;
/** So viele Plätze der Effektkette trägt ein Bild, jeder in zwölf Byte. */
const KETTENPLAETZE = 8;
/** Der Wert der Pegelfelder bei Stille, in dBFS. */
export const STILL_DB = -120;

/** Bilder je Sekunde: Vorgabe und Grenzen der Engine. */
const BILDER = 30, BILDER_MIN = 15, BILDER_MAX = 60;
/** Pause vor dem nächsten Verbindungsversuch: verdoppelt sich bis zur Obergrenze, das erste Bild setzt sie zurück. */
const WARTE_START = 250, WARTE_MAX = 10_000;
/** So lange wartet eine offene Verbindung ohne Zuhörer auf die nächste Quelle, und so viele höchstens. */
const PARKEN_MS = 2000, PARKEN_MAX = 2;

/**
 * Liest ein Bild. Die Felder sind Sichten auf den empfangenen Puffer, es wird nichts kopiert; sie bleiben gültig, auch wenn
 * das nächste Bild schon da ist. `null`: kein Bild einer bekannten Fassung.
 */
export function liesBild(puffer) {
  if (!(puffer instanceof ArrayBuffer) || puffer.byteLength < 32) return null;
  const v = new DataView(puffer), fassung = v.getUint8(2);
  if (v.getUint8(0) !== 0x48 || v.getUint8(1) !== 0x41 || puffer.byteLength !== BYTES_JE_FASSUNG[fassung]) return null;
  if (v.getUint16(4, true) !== BAENDER || v.getUint16(6, true) !== PUNKTE || v.getUint16(8, true) !== PAARE || v.getUint16(10, true) !== HUELLE) return null;
  const merker = v.getUint8(3), neu = fassung >= 4, f32 = (ab) => v.getFloat32(ab, true);
  return {
    nummer: v.getUint32(12, true),
    // Fassung 3 maß eine Quelle für alle. Das zählt hier als Stille.
    da: (merker & MERKER_SIGNAL) !== 0 && (neu || (merker & MERKER_GEWUENSCHT) !== 0),
    spitzeL: f32(16), spitzeR: f32(20), rmsL: f32(24), rmsR: f32(28),
    spektrum: new Uint8Array(puffer, 32, BAENDER),
    welle: new Int8Array(puffer, 192, PUNKTE),
    paare: new Int8Array(puffer, 704, 2 * PAARE),
    huelle: new Int8Array(puffer, 1216, 2 * HUELLE),
    welleSpitze: f32(1280), paareSpitze: f32(1284),
    tick: neu ? v.getFloat64(1288, true) : NaN,
    bpm: neu ? f32(1296) : NaN,
    huelleS: neu ? f32(1300) : NaN,
    huelleFein: neu ? new Float32Array(puffer, 1304, 2 * HUELLE) : null,
    innen: neu && (merker & MERKER_INNEN) !== 0 ? {
      filterHz: f32(1560), huelle: f32(1564), filterhuelle: f32(1568), lfo: f32(1572), tonHz: f32(1576),
      anschlaege: v.getUint32(1580, true), seitS: f32(1584),
      eigen: fassung >= 5 ? [f32(1600), f32(1604), f32(1608)] : null,
      tick: fassung >= 7 ? v.getFloat64(1712, true) : NaN,
    } : null,
    quelle: neu ? v.getUint32(1588, true) : null,
    geraetS: neu ? v.getFloat64(1592, true) : NaN,
    kette: fassung >= 6 && f32(1612) >= 0 ? liesKette(v, fassung) : null,
  };
}
function liesKette(v, fassung) {
  const plaetze = new Map();
  for (let i = 0, ab = 1616; i < KETTENPLAETZE; i += 1, ab += 12) {
    const kurz = v.getUint32(ab, true);
    if (kurz) plaetze.set(kurz, { pegel: v.getFloat32(ab + 4, true), jetzt: v.getFloat32(ab + 8, true) });
  }
  return { ein: v.getFloat32(1612, true), tick: fassung >= 7 ? v.getFloat64(1712, true) : NaN, plaetze };
}

/** Ein Bild der Stille: was ein Zuhörer bekommt, wenn die Verbindung geht, damit seine Anzeige zurückfällt. */
export function stillesBild(zusatz = {}) {
  return {
    nummer: 0, da: false, spitzeL: STILL_DB, spitzeR: STILL_DB, rmsL: STILL_DB, rmsR: STILL_DB,
    spektrum: new Uint8Array(BAENDER), welle: new Int8Array(PUNKTE), paare: new Int8Array(2 * PAARE),
    huelle: new Int8Array(2 * HUELLE), welleSpitze: 0, paareSpitze: 0,
    tick: NaN, bpm: NaN, huelleS: 0, huelleFein: new Float32Array(2 * HUELLE), innen: null, quelle: null, geraetS: NaN, kette: null, ...zusatz,
  };
}

/** Die Quelle, wie sie auf den Draht geht, oder ein `TypeError`: Ein Tippfehler soll beim Aufruf auffallen. */
function pruefeQuelle(q) {
  if (q?.quelle === 'summe' || q?.quelle === 'studio') return { quelle: q.quelle };
  if (q?.quelle === 'deck' && /^[a-p]$/.test(q.deck)) return { quelle: 'deck', deck: q.deck };
  const seqDeck = q?.seqDeck ?? 'global';
  if (/^(global|[a-p])$/.test(seqDeck)) {
    if (q?.quelle === 'ohneKick') return { quelle: 'ohneKick', seqDeck };
    if (q?.quelle === 'spur' && Number.isInteger(q.stimme) && q.stimme >= 0 && q.stimme < 64) return { quelle: 'spur', seqDeck, stimme: q.stimme };
  }
  throw new TypeError(`Abgriff: unbekannte Quelle ${JSON.stringify(q)}`);
}
const buchstabe = (deck) => deck.charCodeAt(0) - 97;
/** Die Kennung, unter der die Engine eine Quelle in ihre Bilder schreibt (`Stelle::kode` in `engine/src/audio/abgriff.rs`). */
export function quellenkode(q) {
  if (q.quelle === 'summe') return 3 << 16;
  if (q.quelle === 'studio') return 5 << 16;
  if (q.quelle === 'deck') return (2 << 16) | buchstabe(q.deck);
  const adresse = (q.seqDeck === 'global' ? 255 : buchstabe(q.seqDeck)) << 8;
  return q.quelle === 'ohneKick' ? (4 << 16) | adresse : (1 << 16) | adresse | q.stimme;
}

// ── Wann ein Bild herauskommt ──────────────────────────────────────────────

/** Über so viele Millisekunden gilt die früheste Ankunft als die wahre Lage. */
const LAGE_MS = 2000;
/** Weicht die Gerätezeit weiter ab, ist es eine andere Uhr (neue Engine, anderes Gerät). */
const LAGE_SPRUNG_MS = 1000;
/** So viel Verspätung fängt die Ausgabe höchstens auf, und so schnell vergisst sie eine. */
const PUFFER_MAX_MS = 50, PUFFER_FALL_S = 3;
/** Ein halbes Bildschirmbild: Näher an seiner Zeit kommt kein Bild heraus. */
const RAND_MS = 8;
/** Länger als zwei Sekunden wartet kein Bild. */
const WARTEND_MAX = 120;

/**
 * Gibt Bilder zu der Zeit heraus, zu der man sie hört. Rein: kein DOM, kein Zeitgeber.
 *
 * Ankunft minus Gerätezeit schwankt nur nach oben (Leitung, Hauptfaden); das Minimum der letzten zwei Sekunden ist die wahre
 * Lage beider Uhren.
 */
export function erstelleAusgabe({ versatz = () => 0 } = {}) {
  let wartend = [], proben = [], puffer = 0, zuletzt = -Infinity;
  const lage = () => proben[0].d;
  return {
    nimm(bild, ankunft) {
      const ms = bild.geraetS * 1000, uhr = Number.isFinite(ms);
      if (uhr) {
        const d = ankunft - ms;
        if (proben.length && Math.abs(d - lage()) > LAGE_SPRUNG_MS) { proben = []; puffer = 0; }
        while (proben.length && proben.at(-1).d >= d) proben.pop();
        proben.push({ t: ankunft, d });
        while (proben[0].t < ankunft - LAGE_MS) proben.shift();
        const vergangen = Math.min(1000, Math.max(0, ankunft - zuletzt)) / 1000;
        puffer = Math.max(puffer * Math.exp(-vergangen / PUFFER_FALL_S), Math.min(PUFFER_MAX_MS, d - lage()));
        zuletzt = ankunft;
      }
      wartend.push({ bild, ms: uhr ? ms : null, ankunft });
      if (wartend.length > WARTEND_MAX) wartend.shift();
    },
    /** Die bis `jetzt` fälligen Bilder, das älteste zuerst. */
    faellig(jetzt) {
      let n = 0;
      for (const w of wartend) {
        const wann = w.ms === null ? w.ankunft + versatz() : lage() + w.ms + Math.max(versatz(), puffer);
        if (wann > jetzt + RAND_MS) break;
        n += 1;
      }
      return n ? wartend.splice(0, n).map((w) => w.bild) : [];
    },
    wartet: () => wartend.length > 0,
    leere() { wartend = []; proben = []; puffer = 0; },
  };
}

/** Die Ausgabelatenz, wie die Engine sie in jedem Statusbericht nennt. */
const versatz = erstelleHoerVersatz();
/** Um so viele Millisekunden hört man später, was die Engine gerade misst: für Messwerte, die auf anderem Weg kommen. */
export function hoerVersatz() { latenzBeobachten(); return versatz.ms(); }
let latenzBeobachtet = false;
function latenzBeobachten() {
  if (latenzBeobachtet) return;
  latenzBeobachtet = true;
  beobachteEreignisse((e) => { if (e?.type === 'status') versatz.melde(e.audio?.ausgabelatenzMs, e.audio?.vorratMs); return false; });
}

let bildschirmbild = 0;
/** Alle Leitungen geben im selben Bildschirmbild aus: Zwei Ansichten einer Musik laufen nie auseinander. */
function planeAusgabe() { if (!bildschirmbild) bildschirmbild = requestAnimationFrame(gibAus); }
const danach = new Set();
function gibAus(jetzt) {
  bildschirmbild = 0;
  let wartet = false;
  for (const l of [...leitungen.values()]) wartet = l.gibAus(jetzt) || wartet;
  const jetztDran = [...danach];
  danach.clear();
  for (const fn of jetztDran) fn(jetzt);
  if (wartet || danach.size) planeAusgabe();
}
/**
 * Ruft `fn(zeitMs)` einmal, sobald die Messbilder dieses Bildschirmbilds verteilt sind, sonst im nächsten.
 */
export function zeichneDanach(fn) { danach.add(fn); planeAusgabe(); }
export function zeichneNichtMehr(fn) { danach.delete(fn); }

/** So lange (ms) fällt eine Anzeige nach dem letzten Ton aus, und ab dieser Lücke zwischen zwei Messbildern. Steht der Transport,
 * schickt die Engine nur alle halbe Sekunde eines; eine Anzeige, die darauf wartete, fiele in Stufen. */
const AUSKLANG_MS = 4200, AUSKLANG_LUECKE_MS = 40;
/** Läuft der Transport, kommen die Bilder auch in einer Pause dicht. Erst eine längere Lücke heißt dort Ende. */
const AUSKLANG_LUECKE_LAUF_MS = 250;
/** Das Bild der Stille für den Ausklang, eines für alle; niemand ändert es. */
let stille = null;

// ── Verbindungen ───────────────────────────────────────────────────────────

const adresse = () => `/abgriff?token=${encodeURIComponent(token())}`;

/** Ob die Engine den Weg kennt: `null` ungeprüft, sonst für die Lebenszeit der Seite entschieden. */
let bekannt = null;
let pruefung = null;
/**
 * Fragt einmal mit einem gewöhnlichen GET. Der Statuscode eines gescheiterten WebSocket-Handschlags kommt im Browser
 * nicht an (nur 1006); eine ältere Engine würde sonst ohne Ende neu versucht. Mit dem Weg antwortet sie 204, ohne ihn 404.
 */
function wegPruefen() {
  if (bekannt !== null) return Promise.resolve(bekannt);
  pruefung ??= fetch(adresse(), { cache: 'no-store' })
    .then((a) => { bekannt = a.status !== 404; }, () => { /* nicht erreichbar: später noch einmal */ })
    .then(() => { pruefung = null; return bekannt; });
  return pruefung;
}

/** Schlüssel der Quelle → ihre Leitung. */
const leitungen = new Map();
const sichtbar = () => document.visibilityState !== 'hidden';
let beobachtet = false;
function sichtbarkeitBeobachten() {
  if (beobachtet) return;
  beobachtet = true;
  document.addEventListener('visibilitychange', () => {
    if (!sichtbar()) for (const d of geparkt.splice(0)) { clearTimeout(d.frist); d.socket.close(1000); }
    for (const l of leitungen.values()) if (sichtbar()) l.oeffne(true); else l.schliesse(true);
  });
}

/** Ein Draht: eine Verbindung, deren Besitzer wechseln kann. */
function neuerDraht() {
  const socket = new WebSocket(`${location.protocol === 'https:' ? 'wss:' : 'ws:'}//${location.host}${adresse()}`);
  const draht = { socket, nenntQuelle: false, offen: null, bild: null, zu: null, frist: 0 };
  socket.binaryType = 'arraybuffer';
  socket.addEventListener('open', () => draht.offen?.());
  socket.addEventListener('message', (ev) => {
    const bild = liesBild(ev.data);
    if (!bild) return;
    draht.nenntQuelle = bild.quelle !== null;
    draht.bild?.(bild);
  });
  socket.addEventListener('close', () => draht.zu?.());
  socket.addEventListener('error', () => { /* sagt nichts Brauchbares; das Aufräumen macht `close` */ });
  return draht;
}

/**
 * Offene Drähte ohne Zuhörer. Ein Spurwechsel meldet die alte Quelle ab und gleich darauf die neue an: Sie wählt auf dem
 * offenen Draht um.
 */
const geparkt = [];
function parke(draht) {
  draht.offen = draht.bild = draht.zu = null;
  // Nennen die Bilder ihre Quelle nicht, ließen sich die letzten der alten nicht von den ersten der neuen trennen.
  if (draht.socket.readyState !== WebSocket.OPEN || !draht.nenntQuelle || !sichtbar()) { draht.socket.close(1000); return; }
  // Wechseln mehrere Ansichten nacheinander, verbindet die erste schon neu: Der freie Draht ist schneller.
  for (const l of leitungen.values()) if (l.uebernimm(draht)) return;
  if (geparkt.length >= PARKEN_MAX) { draht.socket.close(1000); return; }
  draht.frist = setTimeout(() => { geparkt.splice(geparkt.indexOf(draht), 1); draht.socket.close(1000); }, PARKEN_MS);
  geparkt.push(draht);
}
function geparkter() {
  while (geparkt.length) {
    const draht = geparkt.pop();
    clearTimeout(draht.frist);
    if (draht.socket.readyState === WebSocket.OPEN) return draht;
  }
  return null;
}

function neueLeitung(schluessel, quelle) {
  const zuhoerer = new Set(), kode = quellenkode(quelle), ausgabe = erstelleAusgabe({ versatz: versatz.ms });
  let draht = null, zeitgeber = 0, warte = WARTE_START, anlauf = 0, bestellt = 0;
  let klang = false, ausklangBis = 0, letztes = 0, luecke = AUSKLANG_LUECKE_MS;

  function merke(da, jetzt, tick = NaN) {
    letztes = jetzt; luecke = Number.isFinite(tick) ? AUSKLANG_LUECKE_LAUF_MS : AUSKLANG_LUECKE_MS;
    if (da) ausklangBis = 0; else if (klang) ausklangBis = jetzt + AUSKLANG_MS;
    klang = da;
  }
  /** Ein Zuhörer, der wirft, wird abgemeldet und einmal gemeldet, statt dreißigmal je Sekunde. */
  function verteile(daten, nurAusklang = false) {
    for (const z of zuhoerer) {
      if (nurAusklang && !z.ausklang) continue;
      try { z.fn(daten); } catch (fehler) {
        zuhoerer.delete(z);
        console.error('Abgriff: Zuhörer abgemeldet', fehler);
      }
    }
    if (!zuhoerer.size) ende();
  }
  function bestelle() {
    let bilder = 0;
    for (const z of zuhoerer) bilder = Math.max(bilder, z.bilder);
    if (draht?.socket.readyState !== WebSocket.OPEN || bilder === bestellt || !bilder) return;
    bestellt = bilder;
    draht.socket.send(JSON.stringify({ ...quelle, bilder }));
  }
  function spaeter() {
    clearTimeout(zeitgeber);
    zeitgeber = setTimeout(() => { zeitgeber = 0; oeffne(); }, warte);
    warte = Math.min(warte * 2, WARTE_MAX);
  }
  function nimmDraht(d) {
    draht = d;
    bestellt = 0;
    d.offen = bestelle;
    d.bild = (bild) => {
      // Nach dem Umwählen sind noch Bilder der vorigen Quelle unterwegs.
      if (bild.quelle !== null && bild.quelle !== kode) return;
      warte = WARTE_START;
      ausgabe.nimm(bild, performance.now());
      planeAusgabe();
    };
    d.zu = () => {
      draht = null;
      ausgabe.leere();
      merke(false, performance.now());
      verteile(stillesBild());
      if (!zuhoerer.size || !sichtbar()) return;
      spaeter();
      if (ausklangBis) planeAusgabe();
    };
    bestelle();
  }
  /** Tauscht eine Verbindung, die noch im Handschlag steckt, gegen eine offene. */
  function uebernimm(offener) {
    if (!zuhoerer.size || draht?.socket.readyState !== WebSocket.CONNECTING) return false;
    const alter = draht;
    alter.bild = alter.zu = null;
    alter.offen = () => alter.socket.close(1000);
    nimmDraht(offener);
    return true;
  }
  async function oeffne(vonVorn = false) {
    if (vonVorn) { clearTimeout(zeitgeber); zeitgeber = 0; warte = WARTE_START; }
    if (draht || zeitgeber || !zuhoerer.size || !sichtbar()) return;
    const offener = geparkter();
    if (offener) { nimmDraht(offener); return; }
    const eigener = ++anlauf;
    const da = await wegPruefen();
    if (eigener !== anlauf || draht || !zuhoerer.size || !sichtbar()) return;
    if (da === false) { absage(); return; }
    if (da === null) { spaeter(); return; }
    nimmDraht(neuerDraht());
  }
  function schliesse(melden = false) {
    anlauf += 1;
    clearTimeout(zeitgeber);
    zeitgeber = 0;
    const d = draht;
    draht = null;
    klang = false; ausklangBis = 0;
    ausgabe.leere();
    if (d) parke(d);
    if (melden && d) verteile(stillesBild());
  }
  function ende() {
    schliesse();
    if (leitungen.get(schluessel) === leitung) leitungen.delete(schluessel);
  }
  /** Genau eine Absage je Zuhörer, danach Ruhe. */
  function absage() {
    const alle = [...zuhoerer];
    zuhoerer.clear();
    ende();
    for (const z of alle) z.fn(stillesBild({ absage: true }));
  }
  /** Verteilt, was bis `jetzt` zu hören ist. `true`: Es wartet noch etwas. */
  function gibAus(jetzt) {
    for (const bild of ausgabe.faellig(jetzt)) { merke(bild.da, jetzt, bild.tick); verteile(bild); }
    const klingtAus = jetzt < ausklangBis && [...zuhoerer].some((z) => z.ausklang);
    if (klingtAus && jetzt - letztes >= luecke) verteile(stille ??= stillesBild(), true);
    return ausgabe.wartet() || klingtAus;
  }
  const leitung = { zuhoerer, oeffne, uebernimm, schliesse, bestelle, ende, gibAus };
  return leitung;
}

/**
 * Hört einer Quelle zu. `fn` bekommt je Bild, was bei `liesBild` steht, zu der Zeit, zu der es zu hören ist, immer am Anfang
 * eines Bildschirmbilds. Kommt der Hauptfaden nicht nach, kommen mehrere gleich hintereinander, das älteste zuerst.
 */
export function abonniere(quelle, fn, { bilder = BILDER, ausklang = false } = {}) {
  const q = pruefeQuelle(quelle);
  const zuhoerer = { fn, ausklang, bilder: Math.min(BILDER_MAX, Math.max(BILDER_MIN, Math.round(bilder) || BILDER)) };
  if (bekannt === false) {
    let aus = false;
    queueMicrotask(() => { if (!aus) fn(stillesBild({ absage: true })); });
    return () => { aus = true; };
  }
  const schluessel = JSON.stringify(q);
  let leitung = leitungen.get(schluessel);
  if (!leitung) leitungen.set(schluessel, leitung = neueLeitung(schluessel, q));
  leitung.zuhoerer.add(zuhoerer);
  sichtbarkeitBeobachten();
  latenzBeobachten();
  leitung.bestelle();
  void leitung.oeffne();
  return () => {
    if (!leitung.zuhoerer.delete(zuhoerer)) return;
    if (leitung.zuhoerer.size) leitung.bestelle(); else leitung.ende();
  };
}
