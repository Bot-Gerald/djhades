// Die Rechnung hinter den Bildern des Pults — ohne DOM, damit sie ohne Browser prüfbar ist.
//
// Was ein Bild braucht, steht hier: wo auf einer Skala ein Wert liegt, wie lange eine Spitze stehen
// bleibt, was ein Tempoabstand heisst.

import { linearZuDb } from './pegel.js';

// ── Das Messfeld des Masters ─────────────────────────────────────────────

/** Unteres Ende der Skala des Messfeldes. Dieselbe Untergrenze wie jeder Pegel der Oberfläche. */
export const MESS_DB_MIN = -60;
/**
 * Oberes Ende. Das Messfeld endet bei 0 dBFS: Ab dort wird der Balken voll und rot, die Zahl daneben
 * sagt, wie weit darüber. (Die Pegel an Decks und Summe reichen bis +6, weil sie die Übersteuerung
 * als Strecke zeigen; das Messfeld zeigt sie über die Schutzabsenkung.)
 */
export const MESS_DB_MAX = 0;
/** Die Stufen des Limiters gehen bis 15 dB. */
export const REDUKTION_MAX_DB = 12;
/** Wie lange eine Spitze stehen bleibt, bevor sie fällt. */
export const HALTEN_MS = 1500;
/** Wie schnell sie danach fällt, in Dezibel je Sekunde. */
export const FALL_DB_PRO_S = 15;

/**
 * Dezibel zu einem Anteil 0…1 auf der Skala des Messfeldes.
 * Stille (−∞) und alles Unmessbare liegt links, alles über 0 dBFS rechts.
 *
 * @param {number} db
 */
export function messAnteil(db) {
  if (typeof db !== 'number' || Number.isNaN(db)) return 0;
  if (db === Infinity) return 1;
  return Math.min(1, Math.max(0, (db - MESS_DB_MIN) / (MESS_DB_MAX - MESS_DB_MIN)));
}

/**
 * Linearer Spitzenpegel der Engine zu einem Anteil auf der Skala des Messfeldes.
 * @param {number|undefined} linear
 */
export function messAnteilLinear(linear) {
  return messAnteil(linearZuDb(typeof linear === 'number' ? linear : 0));
}

/**
 * Die Schutzabsenkung als Anteil: 0 = keine Absenkung, 1 = `REDUKTION_MAX_DB` oder mehr.
 * Die Engine meldet die Absenkung positiv (3 heisst: 3 dB leiser gemacht).
 *
 * @param {number|undefined} db
 */
export function reduktionAnteil(db) {
  if (typeof db !== 'number' || !Number.isFinite(db) || db <= 0) return 0;
  return Math.min(1, db / REDUKTION_MAX_DB);
}

/**
 * Eine gehaltene Spitze: Ein neuer Höchstwert setzt sie sofort, danach bleibt sie `haltenMs` stehen
 * und fällt dann mit `fallDbProS`. Sie fällt nie unter den Pegel, der gerade anliegt.
 *
 * Gehalten wird in der Oberfläche und nicht in der Engine: Die Engine meldet die Spitze des letzten Blocks zehnmal
 * je Sekunde, ein Auge braucht länger.
 *
 * @param {{db: number, seit: number, t: number}} alt `seit`: wann der Höchstwert gesetzt wurde, `t`: letzter Aufruf
 * @param {number} db der Pegel jetzt (−∞ bei Stille)
 * @param {number} jetzt Millisekunden, aufsteigend
 * @param {number} [haltenMs]
 * @param {number} [fallDbProS]
 * @returns {{db: number, seit: number, t: number}}
 */
export function haltePegel(alt, db, jetzt, haltenMs = HALTEN_MS, fallDbProS = FALL_DB_PRO_S) {
  const jetztDb = Number.isNaN(db) ? -Infinity : db;
  if (jetztDb >= alt.db) return { db: jetztDb, seit: jetzt, t: jetzt };
  if (jetzt - alt.seit < haltenMs) return { db: alt.db, seit: alt.seit, t: jetzt };
  const sekunden = Math.max(0, (jetzt - Math.max(alt.t, alt.seit + haltenMs)) / 1000);
  return { db: Math.max(jetztDb, alt.db - fallDbProS * sekunden), seit: alt.seit, t: jetzt };
}

/** Ein leerer Halter: noch nie ein Pegel gesehen. */
export const leererHalter = () => ({ db: -Infinity, seit: -Infinity, t: 0 });

/**
 * Der Headroom als Strecke auf der Skala: von der gehaltenen True-Peak-Spitze bis zur Decke.
 * Die Zahl ist `zielDb − spitzeDb`; sie ist die Länge der Strecke. Ohne Spitze (Stille, Legacy)
 * gibt es keine Strecke und keine Zahl.
 *
 * @param {number|null} spitzeDb gehaltene True-Peak-Spitze in dBTP, oder null
 * @param {number} zielDb die Decke in dBTP (−1 minus die gewählte Stufe)
 * @returns {{da: false} | {da: true, db: number, von: number, bis: number, decke: number, zustand: 'gut'|'knapp'|'zuviel'}}
 */
export function headroomBild(spitzeDb, zielDb) {
  if (typeof spitzeDb !== 'number' || !Number.isFinite(spitzeDb) || !Number.isFinite(zielDb)) return { da: false };
  const db = zielDb - spitzeDb;
  return {
    da: true,
    db,
    von: messAnteil(Math.min(spitzeDb, zielDb)),
    bis: messAnteil(Math.max(spitzeDb, zielDb)),
    decke: messAnteil(zielDb),
    zustand: db >= 1 ? 'gut' : db >= 0 ? 'knapp' : 'zuviel',
  };
}

// ── Die Passung zweier Decks ─────────────────────────────────────────────

/**
 * Die Tonart, die man beim jetzigen Tempo hört: Ohne Key-Lock verschiebt jeder Halbton sie um sieben Schritte auf dem
 * Zwölferrad. Mit Key-Lock ist es die der Datei; was keine Camelot-Angabe ist, bleibt, wie es ist.
 */
export function klingendeCamelot(camelot, pitchProzent, keylock) {
  const m = /^(\d{1,2})([AB])$/i.exec(String(camelot ?? '').trim());
  const faktor = 1 + (Number(pitchProzent) || 0) / 100;
  if (!m || keylock || !(faktor > 0)) return camelot;
  const n = Math.round(12 * Math.log2(faktor));
  return `${((Number(m[1]) - 1 + 7 * n) % 12 + 12) % 12 + 1}${m[2].toUpperCase()}`;
}

/** Der kleinste Pitch-Bereich eines Decks: So weit zieht jedes Deck einen Titel mit, ohne dass man den Bereich umstellt. */
export const PASST_ZU_PROZENT = 8;

/**
 * Was die Bibliothek zu einem Deck zeigen soll: die Tempi, die sich mit ±8 % auf das gehörte ziehen lassen, und die gehörte
 * Tonart. `null` ohne Tempo; `lage` ist leer, wenn keine Tonart erkannt ist.
 * @returns {{von: string, bis: string, lage: string}|null}
 */
export function passtZuDeck({ bpm, camelot, pitchProzent, keylock } = {}) {
  if (!(Number.isFinite(bpm) && bpm > 0)) return null;
  const r = PASST_ZU_PROZENT / 100, lage = klingendeCamelot(camelot, pitchProzent, keylock);
  return { von: String(Math.ceil(bpm / (1 + r))), bis: String(Math.floor(bpm / (1 - r))), lage: /^(1[0-2]|[1-9])[AB]$/.test(lage ?? '') ? lage : '' };
}

/**
 * Wie viel Tempoabstand der Balken zeigt, links wie rechts von der Mitte. Zwei Decks mit ±8 %
 * Bereich können sich um 16 % verfehlen und beide noch treffen.
 */
export const TEMPO_SKALA_PROZENT = 16;

/**
 * Der Tempoabstand als Stelle auf dem Balken: −1 ganz links (B langsamer), 0 Mitte (gleich),
 * +1 ganz rechts (B schneller). Alles darüber hinaus bleibt am Rand stehen.
 *
 * @param {number} prozent
 */
export function tempoAnteil(prozent) {
  if (typeof prozent !== 'number' || !Number.isFinite(prozent)) return 0;
  return Math.max(-1, Math.min(1, prozent / TEMPO_SKALA_PROZENT));
}

const FORMAT = [0, 1].map((n) => new Intl.NumberFormat('de-DE', { maximumFractionDigits: n, minimumFractionDigits: n }));

/**
 * Der Tempoabstand als kurze Zahl für unter dem Balken: „+6,7 %“, „−22 %“, „±0 %“. Dieselbe
 * Rundung wie der Satz in `passungTempo`: unter zehn Prozent eine Nachkommastelle, darüber keine.
 * Ohne Wert bleibt sie leer — ein Strich stünde dort als fehlender Wert da.
 *
 * @param {number|null|undefined} prozent
 */
export function tempoKurz(prozent) {
  if (typeof prozent !== 'number' || !Number.isFinite(prozent)) return '';
  const betrag = Math.abs(prozent);
  if (betrag < 0.05) return '±0 %';
  return `${prozent > 0 ? '+' : '−'}${FORMAT[betrag < 10 ? 1 : 0].format(betrag)} %`;
}

/**
 * Tempo von B gegen Tempo von A: der Abstand, das Urteil und der Satz dazu.
 *
 * Gerechnet wird auf das ORIGINAL-Tempo von B.
 *
 * @param {{bpmA?: number, bpmB?: number, pitchProzentB?: number, bereichB?: number}} eingabe
 * `bpmA`, `bpmB` klingende Tempi; `pitchProzentB` Reglerstand von B; `bereichB` Reglerbereich (±)
 * @returns {{art: 'unbekannt'|'gleich'|'schneller'|'langsamer', prozent: number|null, urteil: 'passt'|'zu weit'|null, satz: string}}
 */
export function passungTempo({ bpmA, bpmB, pitchProzentB = 0, bereichB } = {}) {
  if (!bpmA || !bpmB) return { art: 'unbekannt', prozent: null, urteil: null, satz: 'Tempo noch unbekannt' };
  const prozent = ((bpmB - bpmA) / bpmA) * 100;
  const betrag = Math.abs(prozent);
  if (betrag < 0.05) return { art: 'gleich', prozent, urteil: null, satz: 'Tempo gleich' };
  const richtung = prozent > 0 ? 'schneller' : 'langsamer';
  // Ein Zehntel Prozent ist nur nahe null eine Aussage — dort ist es die Auflösung des Tempo-Reglers.
  // Ab zehn Prozent ist es Zierat und kostet zwei Zeichen, die der Kasten nicht hat.
  const satz = `B läuft ${FORMAT[betrag < 10 ? 1 : 0].format(betrag)} % ${richtung}`;
  const originalB = bpmB / (1 + (pitchProzentB ?? 0) / 100);
  const noetig = originalB > 0 ? (bpmA / originalB - 1) * 100 : null;
  const urteil = bereichB && noetig !== null ? (Math.abs(noetig) <= bereichB ? 'passt' : 'zu weit') : null;
  return { art: richtung, prozent, urteil, satz: urteil ? `${satz} — ${urteil}` : satz };
}
