// Schnitt live: die Spurregler der Fläche hören beim Ziehen.
//
// Zeigen macht der Regler selbst (Modell, Zahl, Knopf).
import { liveZug } from './live-zug.js';

/** Die zwei Befehle. */
export const SchnittLiveBefehl = Object.freeze({
  SPUR_LIVE: 'schnittSpurLive',
  BASIS_WERTE: 'schnittBasisWerte',
});

/** Nur die Felder, die die Engine kennt (`deny_unknown_fields`): Isolator und Filter wie im Spurmodell. */
export function ketteDraht(k) {
  if (!k || typeof k !== 'object') return null;
  const iso = k.isolator ?? {};
  const fil = k.filter ?? {};
  const isolator = {};
  for (const band of ['tief', 'mitte', 'hoch']) if (Number.isFinite(iso[band])) isolator[band] = iso[band];
  const filter = {};
  if (typeof fil.art === 'string') filter.art = fil.art;
  if (Number.isFinite(fil.wert)) filter.wert = fil.wert;
  if (Number.isFinite(fil.resonanz)) filter.resonanz = fil.resonanz;
  return { isolator, filter };
}

/** Die Spurfelder eines Live- oder Basiswerts — jedes nur, wenn es gesetzt ist. */
function spurFelder(f, ziel) {
  if (Number.isFinite(f.db)) ziel.db = f.db;
  if (Number.isFinite(f.pan)) ziel.pan = f.pan;
  const kette = f.kette ? ketteDraht(f.kette) : null;
  if (kette) ziel.kette = kette;
  return ziel;
}

/**
 * Ein Live-Wert eines Spurreglers.
 * @param {number} id
 * @param {{spur?: number, db?: number, pan?: number, kette?: object, hand?: number, handLos?: boolean, masterDb?: number}} f
 */
export function schnittSpurLive(id, f = {}) {
  const befehl = { type: SchnittLiveBefehl.SPUR_LIVE, id };
  if (Number.isInteger(f.spur) && f.spur >= 0) befehl.spur = f.spur;
  spurFelder(f, befehl);
  if (Number.isFinite(f.hand)) befehl.hand = Math.min(1, Math.max(0, f.hand));
  if (f.handLos === true) befehl.handLos = true;
  if (Number.isFinite(f.masterDb)) befehl.masterDb = f.masterDb;
  return befehl;
}

/**
 * Behalten ohne Neubau: die losgelassenen Werte als Basis des laufenden Plans.
 * @param {number} id
 * @param {{spur?: number, db?: number, pan?: number, kette?: object, masterDb?: number}} f
 */
export function schnittBasisWerte(id, f = {}) {
  const befehl = { type: SchnittLiveBefehl.BASIS_WERTE, id, spuren: [] };
  if (Number.isInteger(f.spur) && f.spur >= 0) {
    const spur = spurFelder(f, { spur: f.spur });
    if (Object.keys(spur).length > 1) befehl.spuren.push(spur);
  }
  if (Number.isFinite(f.masterDb)) befehl.masterDb = f.masterDb;
  return befehl;
}

/** Ob ein Basiswert überhaupt etwas trägt (sonst gibt es nichts zu behalten). */
export function traegtWerte(befehl) {
  return befehl.spuren.length > 0 || Number.isFinite(befehl.masterDb);
}

/** Schlüssel → { felder, zug }. Je Spur und Größe ein Zug; ein neu gebauter Kopf nimmt den bestehenden Zug mit. */
const zuege = new Map();

/**
 * Der Zug eines Spurreglers.
 *
 * @param {string} schluessel z. B. `spur-3-db` — Spurkopf und Inspektor teilen ihn, wenn sie dieselbe Größe stellen.
 * @param {() => object} felder liest den Wert aus dem Modell: `{spur, db}`, `{spur, kette}`, `{masterDb}` …
 * @param {{ sende: Function, id: () => number, offen: () => boolean, behalte: (f: object) => void,
 * beiFehler?: (satz: string) => void, test?: object }} u
 * `offen` sagt, ob eine Fläche im Abspielkopf liegt (sonst wird nichts gehört, nur behalten).
 */
export function schnittZug(schluessel, element, felder, u) {
  let e = zuege.get(schluessel);
  if (e && e.u === u) {
    e.felder = felder;
    return e.zug;
  }
  e = { felder, u, zug: null };
  const eintrag = e;
  e.zug = liveZug({
    element,
    sende: u.sende,
    live: () => (u.offen() ? schnittSpurLive(u.id(), eintrag.felder()) : null),
    ende: () => u.behalte(eintrag.felder()),
    beiFehler: u.beiFehler ?? (() => {}),
    ...(u.test ?? {}),
  });
  zuege.set(schluessel, e);
  return e.zug;
}

/** Nur für Prüfungen: alle Züge vergessen. */
export function vergiss() {
  for (const e of zuege.values()) e.zug.zerstoere();
  zuege.clear();
}
