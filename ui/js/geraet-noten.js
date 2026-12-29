// Die Notenregeln der Hades-Beatgeräte: Noten ↔ Zellen, Akzent, Gleiten, Halten, Füllen, Vorlage.
//
// Eine Stelle.

import { hatZufall } from './noten-wurf.js';

/** Ticks je Schritt (ein Sechzehntel bei 960 PPQ). */
export const SCHRITT_TICKS = 240;
/** Schritte je Takt (vier Viertel). */
export const SCHRITTE_JE_TAKT = 16;
/** Ticks je Takt. */
export const TAKT_TICKS = SCHRITT_TICKS * SCHRITTE_JE_TAKT;
/** Anschlag eines gesetzten Akzents (das „X“ des Racks). */
export const AKZENT_WERT = 127;

/** Die Konstanten aus dem Katalog mit ihren Vorgaben. */
export const VORGABEN = Object.freeze({
  akzentAb: 120,
  grundstaerke: 100,
  gleitenUeberlappungTicks: 60,
  gateNeuTicks: 120,
  trommelTonhoehe: 36,
  tonMin: 24,
  tonMax: 60,
});

/** Die Sätze, die eine gesperrte Handlung trägt. */
export const SAETZE = Object.freeze({
  folgeton: 'Gleiten braucht einen Folgeton',
  musterende: 'Gleiten über das Musterende geht noch nicht',
  frei: 'In der Rolle bearbeiten',
  vornote: 'Halten braucht einen Ton davor',
  keinAnschlag: 'Akzent gehört zu einem Anschlag',
  nichtLeer: 'Muster ist nicht leer',
});

const leer = () => ({ weg: [], setzen: [] });

/** Konstanten aus `optionen.konst` (zum Beispiel `konstanten(katalog)`) über den Vorgaben. */
function k(optionen) {
  return optionen?.konst ? { ...VORGABEN, ...optionen.konst } : VORGABEN;
}

/** Tick einer Zeitangabe (`{ tick, subTick }` oder Zahl). */
export function tickVon(zeit) {
  if (typeof zeit === 'number') return zeit;
  return Number(zeit?.tick) || 0;
}

/** Ob eine Zeitangabe einen Bruchteil eines Ticks trägt. */
function hatBruch(zeit) {
  return typeof zeit === 'object' && zeit !== null && Number(zeit.subTick) !== 0 && zeit.subTick !== undefined;
}

const anfang = (n) => tickVon(n.start);
const ende = (n) => tickVon(n.start) + tickVon(n.duration);

/** Eine Kopie der Note mit neuer Länge oder neuem Anschlag; alle übrigen Felder bleiben, wie sie sind. */
function mit(note, { dauer, velocity, pitch, ratchet } = {}) {
  const neu = { ...note };
  if (dauer !== undefined) neu.duration = { tick: Math.max(1, Math.round(dauer)), subTick: 0 };
  if (velocity !== undefined) neu.velocity = velocity;
  if (pitch !== undefined) neu.pitch = pitch;
  if (ratchet !== undefined) neu.ratchet = ratchet;
  return neu;
}

/** Eine neue Note in der Form des Projekts. */
export function neueNote({ id, trackId, startTick, dauerTicks, pitch, velocity, mode = 'gate', ratchet = 1 }) {
  return {
    id,
    trackId,
    start: { tick: startTick, subTick: 0 },
    duration: { tick: dauerTicks, subTick: 0 },
    pitch,
    velocity,
    releaseVelocity: 0,
    mode,
    ratchet,
    originalStart: null,
  };
}

/** Eine Kennungsquelle aus einer Funktion oder einem Grundnamen. */
function kennungsquelle(kennung) {
  if (typeof kennung === 'function') return kennung;
  let zaehler = 0;
  const grund = kennung ?? 'geraet-note';
  return () => (zaehler++ === 0 ? grund : `${grund}-${zaehler}`);
}

/**
 * Je Notenliste die Noten jeder Spur, nach Beginn sortiert. Die Notenlisten des Projekts werden nie an Ort und Stelle
 * geändert, nur ersetzt (`notenTeilAnwenden`, Vorwegnahmen); darum gilt, was für eine Liste einmal gerechnet ist,
 * solange es sie gibt. Die Länge steht zur Sicherheit im Schlüssel.
 */
const spurMerk = new WeakMap();

/**
 * Aus einer nach Beginn sortierten Spur die Noten, die im Takt `takt` (ab 1) beginnen — gesucht statt durchlaufen.
 * Wer nur Schläge eines Takts sucht, findet sie hier genauso: Eine Note, die in einem Schritt des Takts beginnt,
 * beginnt im Takt.
 */
function imTakt(spur, takt) {
  const von = schrittTick(takt, 1), bis = von + TAKT_TICKS;
  let lo = 0, hi = spur.length;
  while (lo < hi) {
    const m = (lo + hi) >> 1;
    if (anfang(spur[m]) < von) lo = m + 1; else hi = m;
  }
  let ende = lo;
  while (ende < spur.length && anfang(spur[ende]) < bis) ende += 1;
  return lo === 0 && ende === spur.length ? spur : spur.slice(lo, ende);
}

/** Die Noten einer Spur, nach Beginn sortiert. */
function notenDerSpur(noten, spurId) {
  if (!Array.isArray(noten)) return [];
  let merk = spurMerk.get(noten);
  if (!merk || merk.laenge !== noten.length) {
    merk = { laenge: noten.length, spuren: new Map() };
    spurMerk.set(noten, merk);
  }
  let spur = merk.spuren.get(spurId);
  if (!spur) {
    spur = noten.filter((n) => n.trackId === spurId).sort((a, b) => anfang(a) - anfang(b));
    merk.spuren.set(spurId, spur);
  }
  return spur;
}

/**
 * Noten je Spur in einheitlicher Form `[[spurId, noten]]`. Erlaubt sind eine Map, ein Objekt
 * `{ spurId: noten }` oder eine flache Liste von Noten (dann nach `trackId` getrennt).
 */
export function jeSpur(notenJeSpur) {
  if (notenJeSpur instanceof Map) return [...notenJeSpur.entries()];
  if (Array.isArray(notenJeSpur)) {
    const m = new Map();
    for (const n of notenJeSpur) {
      if (!m.has(n.trackId)) m.set(n.trackId, []);
      m.get(n.trackId).push(n);
    }
    return [...m.entries()];
  }
  return Object.entries(notenJeSpur || {});
}

/** Erster Tick eines Schritts (Takt und Schritt ab 1). */
export function schrittTick(takt, schritt) {
  return (takt - 1) * TAKT_TICKS + (schritt - 1) * SCHRITT_TICKS;
}

// ── Trommel ─────────────────────────────────────────────────────────────────────────────────────────

/** Abstand des Nachschlags beim Klappen: rund 25 ms bei 140 BPM, ein Schlag, der doppelt auftrifft. */
export const KLAPP_TICKS = 56;
/** Anschlag des Nachschlags im Verhältnis zum Hauptschlag. */
export const KLAPP_ANTEIL = 0.62;
const klappAnschlag = (velocity) => Math.max(1, Math.round(velocity * KLAPP_ANTEIL));

/** Die Noten einer Spur, die in diesem Schritt beginnen, und ob der Schritt sauber auf dem Raster liegt. Ein Klappen
 * (Hauptschlag auf dem Raster, Nachschlag genau `KLAPP_TICKS` später) ist ein Schlag: `note` ist der Hauptschlag, `nach`
 * der Nachschlag, `ids` nennt beide. */
function schlagIm(spurNoten, t0) {
  const drin = spurNoten.filter((n) => anfang(n) >= t0 && anfang(n) < t0 + SCHRITT_TICKS);
  if (drin.length === 0) return { note: null, nach: null, frei: [], ids: [] };
  const vorn = anfang(drin[0]) === t0 && !hatBruch(drin[0].start);
  const klapp = vorn && drin.length === 2 && anfang(drin[1]) === t0 + KLAPP_TICKS && !hatBruch(drin[1].start);
  return vorn && (drin.length === 1 || klapp)
    ? { note: drin[0], nach: klapp ? drin[1] : null, frei: [], ids: drin.map((n) => n.id) }
    : { note: null, nach: null, frei: drin, ids: drin.map((n) => n.id) };
}

/** Den Anschlag eines Schlags ändern, der Nachschlag eines Klappens geht im Verhältnis mit. */
const anschlagSetzen = ({ note, nach }, velocity) => [mit(note, { velocity }),
  ...(nach ? [mit(nach, { velocity: klappAnschlag(velocity) })] : [])];

/**
 * Die 16 Zellen einer Trommelspur in einem Takt. `velocity` ist der Anschlag des Schlags (bei freien Noten der
 * stärkste, sonst 0), `klapp` ein Schlag mit Nachschlag, `zufall` die Note, wenn eine Runde sie auslassen kann.
 * @returns {{ schritt: number, noteId: string|null, akzent: boolean, frei: boolean, ratchet: number, noteIds: string[],
 * velocity: number, klapp: boolean, zufall: object|null }[]}
 */
export function trommelZellen(noten, { spurId, takt = 1, konst } = {}) {
  const c = k({ konst });
  const spur = imTakt(notenDerSpur(noten, spurId), takt);
  const zellen = [];
  for (let s = 1; s <= SCHRITTE_JE_TAKT; s += 1) {
    const { note, nach, frei, ids } = schlagIm(spur, schrittTick(takt, s));
    zellen.push({
      schritt: s,
      noteId: note ? note.id : frei[0]?.id ?? null,
      akzent: Boolean(note && note.velocity >= c.akzentAb),
      frei: frei.length > 0,
      ratchet: note ? Number(note.ratchet) || 1 : 1,
      noteIds: ids,
      velocity: note ? note.velocity : frei.reduce((m, n) => Math.max(m, n.velocity), 0),
      klapp: Boolean(nach),
      zufall: hatZufall(note) ? note : null,
    });
  }
  return zellen;
}

/**
 * Die Akzentzeile über allen Trommelspuren eines Geräts: voll, wenn jeder Schlag des Schritts betont ist, halb, wenn
 * einige, sonst leer (auch ohne Schlag).
 */
export function akzentZeile(notenJeSpur, { takt = 1, konst } = {}) {
  const c = k({ konst });
  const spuren = jeSpur(notenJeSpur).map(([id, n]) => imTakt(notenDerSpur(n, id), takt));
  const zeile = [];
  for (let s = 1; s <= SCHRITTE_JE_TAKT; s += 1) {
    const t0 = schrittTick(takt, s);
    let schlaege = 0;
    let betont = 0;
    for (const spur of spuren) {
      const { note } = schlagIm(spur, t0);
      if (!note) continue;
      schlaege += 1;
      if (note.velocity >= c.akzentAb) betont += 1;
    }
    const stand = schlaege > 0 && betont === schlaege ? 'voll' : betont > 0 ? 'halb' : 'leer';
    zeile.push({ schritt: s, stand });
  }
  return zeile;
}

/**
 * Einen Trommelschritt schalten: Ein Schlag geht weg, ein leerer Schritt bekommt einen (Tonhöhe 36, Länge ein Schritt,
 * Anschlag 100, auf einem vollen Akzentschritt 127). Freie Noten im Schritt werden nur gelöscht.
 */
export function trommelSchalten(noten, { spurId, takt = 1, schritt, akzentVoll = false, kennung, konst } = {}) {
  const c = k({ konst });
  const t0 = schrittTick(takt, schritt);
  const { note, frei, ids } = schlagIm(notenDerSpur(noten, spurId), t0);
  if (note) return { weg: ids, setzen: [] };
  if (frei.length) return { weg: frei.map((n) => n.id), setzen: [] };
  const id = kennungsquelle(kennung)();
  return {
    weg: [],
    setzen: [neueNote({
      id, trackId: spurId, startTick: t0, dauerTicks: SCHRITT_TICKS, pitch: c.trommelTonhoehe,
      velocity: akzentVoll ? AKZENT_WERT : c.grundstaerke, mode: 'oneShot',
    })],
  };
}

/** Den Akzent genau eines Schlags umschalten (Umschalt+Klick). */
export function trommelAkzent(noten, { spurId, takt = 1, schritt, konst } = {}) {
  const c = k({ konst });
  const schlag = schlagIm(notenDerSpur(noten, spurId), schrittTick(takt, schritt));
  if (!schlag.note) return { ...leer(), gesperrt: SAETZE.keinAnschlag };
  const velocity = schlag.note.velocity >= c.akzentAb ? c.grundstaerke : AKZENT_WERT;
  return { weg: [], setzen: anschlagSetzen(schlag, velocity) };
}

/** Wirbel eines Schlags setzen (Feld `ratchet`, 1 bis 4). */
export function trommelWirbel(noten, { spurId, takt = 1, schritt, ratchet }) {
  const { note } = schlagIm(notenDerSpur(noten, spurId), schrittTick(takt, schritt));
  if (!note) return { ...leer(), gesperrt: SAETZE.keinAnschlag };
  const r = Math.min(4, Math.max(1, Math.round(Number(ratchet) || 1)));
  if ((Number(note.ratchet) || 1) === r) return leer();
  return { weg: [], setzen: [mit(note, { ratchet: r })] };
}

/**
 * Ein Malwerkzeug der Trommelfront an einem Schritt: `stift` schaltet wie ein Klick, `radierer` löscht Schlag oder freie
 * Noten, `akzent` schaltet den Akzent eines Schlags, `wirbel` setzt den Wirbel `ratchet` (derselbe Wert noch einmal nimmt
 * ihn zurück). Auf einem leeren Schritt setzen Akzent und Wirbel den Schlag gleich mit — in einer Teiländerung,
 * also einem Schreibschritt und einem Rückgängig-Schritt. Freie Noten im Schritt sperren Akzent und Wirbel
 * (`SAETZE.frei`).
 */
export function trommelWerkzeug(noten, { werkzeug = 'stift', spurId, takt = 1, schritt, ratchet = 2, akzentVoll = false, kennung,
  konst } = {}) {
  const c = k({ konst });
  const t0 = schrittTick(takt, schritt);
  const { note, frei, ids } = schlagIm(notenDerSpur(noten, spurId), t0);
  if (werkzeug === 'radierer') {
    if (note) return { weg: ids, setzen: [] };
    return frei.length ? { weg: frei.map((n) => n.id), setzen: [] } : leer();
  }
  if (werkzeug !== 'akzent' && werkzeug !== 'wirbel') {
    return trommelSchalten(noten, { spurId, takt, schritt, akzentVoll, kennung, konst });
  }
  if (frei.length) return { ...leer(), gesperrt: SAETZE.frei };
  if (werkzeug === 'akzent' && note) return trommelAkzent(noten, { spurId, takt, schritt, konst });
  const r = Math.min(4, Math.max(2, Math.round(Number(ratchet) || 2)));
  if (note) return trommelWirbel(noten, { spurId, takt, schritt, ratchet: (Number(note.ratchet) || 1) === r ? 1 : r });
  return {
    weg: [],
    setzen: [neueNote({
      id: kennungsquelle(kennung)(), trackId: spurId, startTick: t0, dauerTicks: SCHRITT_TICKS, pitch: c.trommelTonhoehe,
      velocity: werkzeug === 'akzent' || akzentVoll ? AKZENT_WERT : c.grundstaerke, mode: 'oneShot',
      ratchet: werkzeug === 'wirbel' ? r : 1,
    })],
  };
}

/**
 * Die Akzentzeile an einem Schritt umschalten: Ist der Schritt voll betont, verlieren alle Schläge den Akzent, sonst
 * bekommen ihn alle.
 */
export function akzentSchalten(notenJeSpur, { takt = 1, schritt, konst } = {}) {
  const c = k({ konst });
  const t0 = schrittTick(takt, schritt);
  const schlaege = [];
  for (const [id, n] of jeSpur(notenJeSpur)) {
    const schlag = schlagIm(notenDerSpur(n, id), t0);
    if (schlag.note) schlaege.push(schlag);
  }
  if (!schlaege.length) return { ...leer(), gesperrt: SAETZE.keinAnschlag };
  const voll = schlaege.every((x) => x.note.velocity >= c.akzentAb);
  const velocity = voll ? c.grundstaerke : AKZENT_WERT;
  return { weg: [], setzen: schlaege.filter((x) => x.note.velocity !== velocity).flatMap((x) => anschlagSetzen(x, velocity)) };
}

/**
 * Ein ganzer Malzug im Schrittfeld als eine Teiländerung (ein Rückgängig-Schritt): je Eintrag löschen (`weg`), einen
 * Schlag setzen oder seinen Anschlag ändern (`velocity` 1 bis 127). Freie Noten bleiben, außer sie werden gelöscht.
 * @param {{ aenderungen: { spurId: string, takt: number, schritt: number, weg?: boolean, velocity?: number }[] }} o
 */
export function trommelMalen(noten, { aenderungen = [], kennung, konst } = {}) {
  const c = k({ konst });
  const neueId = kennungsquelle(kennung);
  const aus = leer();
  for (const a of aenderungen) {
    const t0 = schrittTick(a.takt ?? 1, a.schritt);
    const schlag = schlagIm(notenDerSpur(noten, a.spurId), t0);
    if (a.weg) { aus.weg.push(...schlag.ids); continue; }
    if (schlag.frei.length) continue;
    const velocity = Math.min(127, Math.max(1, Math.round(a.velocity ?? c.grundstaerke)));
    if (!schlag.note) {
      aus.setzen.push(neueNote({ id: neueId(), trackId: a.spurId, startTick: t0, dauerTicks: SCHRITT_TICKS,
        pitch: c.trommelTonhoehe, velocity, mode: 'oneShot' }));
    } else if (schlag.note.velocity !== velocity) aus.setzen.push(...anschlagSetzen(schlag, velocity));
  }
  return aus;
}

/** Klappen an einem Schritt: Der Schlag bekommt einen leiseren Nachschlag, ein zweites Mal nimmt ihn weg. Ein leerer
 * Schritt bekommt beides auf einmal; ein Wirbel an diesem Schlag endet dabei. */
export function trommelKlappen(noten, { spurId, takt = 1, schritt, kennung, konst } = {}) {
  const c = k({ konst });
  const t0 = schrittTick(takt, schritt);
  const { note, nach, frei } = schlagIm(notenDerSpur(noten, spurId), t0);
  if (frei.length) return { ...leer(), gesperrt: SAETZE.frei };
  if (nach) return { weg: [nach.id], setzen: [] };
  const neueId = kennungsquelle(kennung);
  const velocity = note?.velocity ?? c.grundstaerke;
  const nachschlag = (von) => neueNote({ id: neueId(), trackId: spurId, startTick: t0 + KLAPP_TICKS,
    dauerTicks: SCHRITT_TICKS - KLAPP_TICKS, pitch: von?.pitch ?? c.trommelTonhoehe, velocity: klappAnschlag(velocity), mode: 'oneShot' });
  if (note) return { weg: [], setzen: [...((Number(note.ratchet) || 1) > 1 ? [mit(note, { ratchet: 1 })] : []), nachschlag(note)] };
  return { weg: [], setzen: [neueNote({ id: neueId(), trackId: spurId, startTick: t0, dauerTicks: SCHRITT_TICKS,
    pitch: c.trommelTonhoehe, velocity, mode: 'oneShot' }), nachschlag(null)] };
}

// ── Acid (Charon) ───────────────────────────────────────────────────────────────────────────────────

/**
 * Alle Zellen einer Acid-Spur über das ganze Muster: je Schritt Note, Halten, Pause oder frei, mit der Note, die den
 * Schritt trägt. Gleiten heisst: Die Note ragt in die nächste Note derselben Spur hinein.
 */
function acidRaster(noten, spurId, musterTakte, c) {
  const spur = notenDerSpur(noten, spurId);
  const schritte = Math.max(1, musterTakte) * SCHRITTE_JE_TAKT;
  const zellen = [];
  for (let g = 0; g < schritte; g += 1) zellen.push(acidZelle(spur, g, c));
  const zelle = (g) => zellen[g];
  for (const z of zellen) {
    const grund = gleitenGesperrt(zelle, z, schritte);
    if (grund) z.gesperrt = grund;
  }
  return zellen;
}

/** Eine Zelle des Acid-Rasters am Schritt `g` (ab 0) einer nach Beginn sortierten Spur. */
function acidZelle(spur, g, c) {
  const t0 = g * SCHRITT_TICKS;
  const { note, frei } = schlagIm(spur, t0);
  if (note && note.pitch >= c.tonMin && note.pitch <= c.tonMax) {
    const folge = spur.find((n) => anfang(n) > anfang(note));
    return { g, art: 'note', note, gleiten: Boolean(folge && ende(note) > anfang(folge)), folge: folge ?? null };
  }
  if (note || frei.length) return { g, art: 'frei', note: note ?? frei[0], noten: note ? [note] : frei };
  const traeger = spur.filter((n) => anfang(n) < t0 && ende(n) > t0).pop();
  return traeger ? { g, art: 'halten', note: traeger } : { g, art: 'pause', note: null };
}

/** Gleiten gesperrt: Der Schritt hinter dem letzten gehaltenen Schritt muss einen eigenen Ton tragen. `zelle(g)` liefert
 * die Zelle am Schritt `g`, `schritte` ist die Länge des Rasters. */
function gleitenGesperrt(zelle, z, schritte) {
  if (z.art !== 'note' || z.gleiten) return null;
  let h = z.g + 1;
  while (h < schritte && zelle(h).art === 'halten' && zelle(h).note === z.note) h += 1;
  if (h >= schritte) return SAETZE.musterende;
  return zelle(h).art !== 'note' ? SAETZE.folgeton : null;
}

/** Die Zahl gehaltener Schritte hinter dem Anfang einer Note (Schritte ohne eigenen Beginn, deren Anfang sie überdeckt). */
function halteSchritte(zellen, note) {
  const g0 = Math.floor(anfang(note) / SCHRITT_TICKS);
  let h = 0;
  while (g0 + h + 1 < zellen.length && zellen[g0 + h + 1].art === 'halten' && zellen[g0 + h + 1].note === note) h += 1;
  return h;
}

/**
 * Die 16 Zellen einer Acid-Spur in einem Takt. `zufall` ist die Note, wenn eine Runde sie auslassen kann.
 * @returns {{ schritt, art: 'note'|'halten'|'pause'|'frei', tonhoehe, akzent, gleiten, gleitenGesperrt, noteId, zufall }[]}
 */
export function acidZellen(noten, { spurId, takt = 1, musterTakte = 1, konst } = {}) {
  const c = k({ konst });
  // Nur der gezeigte Takt und, für „Gleiten gesperrt“, die Schritte, über die seine letzte Note hinaus gehalten wird.
  const spur = notenDerSpur(noten, spurId);
  const schritte = Math.max(1, musterTakte, takt) * SCHRITTE_JE_TAKT;
  const merk = new Map();
  const zelle = (g) => {
    let z = merk.get(g);
    if (!z) { z = acidZelle(spur, g, c); merk.set(g, z); }
    return z;
  };
  const aus = [];
  for (let s = 1; s <= SCHRITTE_JE_TAKT; s += 1) {
    const z = { ...zelle((takt - 1) * SCHRITTE_JE_TAKT + s - 1) };
    const grund = gleitenGesperrt(zelle, z, schritte);
    if (grund) z.gesperrt = grund;
    aus.push({
      schritt: s,
      art: z.art,
      tonhoehe: z.note ? z.note.pitch : null,
      akzent: Boolean(z.art === 'note' && z.note.velocity >= c.akzentAb),
      gleiten: Boolean(z.art === 'note' && z.gleiten),
      gleitenGesperrt: z.art === 'note' ? z.gesperrt ?? null : null,
      noteId: z.note ? z.note.id : null,
      zufall: hatZufall(z.note) ? z.note : null,
    });
  }
  return aus;
}

/** Gemeinsamer Anfang der Acid-Handlungen: Raster, Zelle des Schritts, Konstanten. */
function acidLage(noten, { spurId, takt = 1, schritt, musterTakte = 1, konst }) {
  const c = k({ konst });
  const raster = acidRaster(noten, spurId, Math.max(musterTakte, takt), c);
  const g = (takt - 1) * SCHRITTE_JE_TAKT + schritt - 1;
  return { c, raster, g, zelle: raster[g], t0: g * SCHRITT_TICKS };
}

/** Länge einer Note, die `h` Schritte hält und nicht gleitet. */
const gateLaenge = (h, c) => h * SCHRITT_TICKS + c.gateNeuTicks;

/** Die Note, die den Schritt vor `g` trägt (Anschlag oder Halten), oder null. */
function vornote(raster, g) {
  const z = raster[g - 1];
  if (!z || (z.art !== 'note' && z.art !== 'halten')) return null;
  return z.note;
}

/**
 * Einen Ton setzen: Eine Pause bekommt eine neue Note (Länge 120), eine Note ihren neuen Ton, ein gehaltener Schritt
 * beendet die haltende Note davor und beginnt einen eigenen Ton. Gleitet die haltende Note, gleitet sie danach in den
 * neuen Ton.
 */
export function acidSetzeTon(noten, { spurId, takt = 1, schritt, tonhoehe, akzent, kennung, musterTakte = 1, konst } = {}) {
  const { c, zelle, t0 } = acidLage(noten, { spurId, takt, schritt, musterTakte, konst });
  const ton = Math.min(c.tonMax, Math.max(c.tonMin, Math.round(tonhoehe)));
  if (zelle.art === 'frei') return { ...leer(), gesperrt: SAETZE.frei };
  if (zelle.art === 'note') {
    const velocity = akzent === undefined ? undefined : akzent ? AKZENT_WERT : c.grundstaerke;
    if (zelle.note.pitch === ton && (velocity === undefined || velocity === zelle.note.velocity)) return leer();
    return { weg: [], setzen: [mit(zelle.note, { pitch: ton, velocity })] };
  }
  const setzen = [];
  if (zelle.art === 'halten') {
    const traeger = zelle.note;
    const gleitet = gleitetUeber(noten, spurId, traeger, t0);
    const dauer = gleitet ? t0 - anfang(traeger) + c.gleitenUeberlappungTicks : t0 - anfang(traeger) - SCHRITT_TICKS + c.gateNeuTicks;
    setzen.push(mit(traeger, { dauer }));
  }
  setzen.push(neueNote({
    id: kennungsquelle(kennung)(), trackId: spurId, startTick: t0, dauerTicks: c.gateNeuTicks, pitch: ton,
    velocity: akzent ? AKZENT_WERT : c.grundstaerke, mode: 'gate',
  }));
  return { weg: [], setzen };
}

/** Ob eine haltende Note über den Schritt `t0` hinaus in eine spätere Note gleitet. */
function gleitetUeber(noten, spurId, traeger, t0) {
  const folge = notenDerSpur(noten, spurId).find((n) => anfang(n) > anfang(traeger));
  return Boolean(folge && anfang(folge) > t0 && ende(traeger) > anfang(folge));
}

/**
 * Einen Schritt leer machen: Eine Note geht weg (gleitete die Note davor in sie, hält jene danach statt zu gleiten),
 * eine haltende Note endet vor dem Schritt, freie Noten werden gelöscht.
 */
export function acidPause(noten, { spurId, takt = 1, schritt, musterTakte = 1, konst } = {}) {
  const { c, raster, g, zelle, t0 } = acidLage(noten, { spurId, takt, schritt, musterTakte, konst });
  if (zelle.art === 'pause') return leer();
  if (zelle.art === 'frei') return { weg: zelle.noten.map((n) => n.id), setzen: [] };
  if (zelle.art === 'halten') {
    const traeger = zelle.note;
    return { weg: [], setzen: [mit(traeger, { dauer: t0 - anfang(traeger) - SCHRITT_TICKS + c.gateNeuTicks })] };
  }
  const aus = { weg: [zelle.note.id], setzen: [] };
  const vor = vornote(raster, g);
  if (vor && ende(vor) > t0) {
    aus.setzen.push(mit(vor, { dauer: t0 - anfang(vor) - SCHRITT_TICKS + c.gateNeuTicks }));
  }
  return aus;
}

/**
 * Den Ton davor halten (Punkt): Der Schritt wird Teil der Note davor; ein eigener Ton auf dem Schritt geht weg.
 * Gleitet die Note davor in einen späteren Ton, bleibt das Gleiten.
 */
export function acidHalten(noten, { spurId, takt = 1, schritt, musterTakte = 1, konst } = {}) {
  const { c, raster, g, zelle, t0 } = acidLage(noten, { spurId, takt, schritt, musterTakte, konst });
  if (zelle.art === 'halten') return leer();
  if (zelle.art === 'frei') return { ...leer(), gesperrt: SAETZE.frei };
  const vor = vornote(raster, g);
  if (!vor) return { ...leer(), gesperrt: SAETZE.vornote };
  const weg = zelle.art === 'note' ? [zelle.note.id] : [];
  const h = (t0 - anfang(vor)) / SCHRITT_TICKS;
  const folge = notenDerSpur(noten, spurId).find((n) => anfang(n) > t0 && !weg.includes(n.id));
  const glittWeiter = Boolean(folge && ende(vor) > anfang(folge));
  const dauer = glittWeiter ? anfang(folge) - anfang(vor) + c.gleitenUeberlappungTicks : gateLaenge(h, c);
  return { weg, setzen: [mit(vor, { dauer })] };
}

/** Den Akzent eines Tons umschalten (Anschlag 127 ↔ 100). */
export function acidAkzent(noten, { spurId, takt = 1, schritt, musterTakte = 1, konst } = {}) {
  const { c, zelle } = acidLage(noten, { spurId, takt, schritt, musterTakte, konst });
  if (zelle.art !== 'note') return { ...leer(), gesperrt: zelle.art === 'frei' ? SAETZE.frei : SAETZE.keinAnschlag };
  const velocity = zelle.note.velocity >= c.akzentAb ? c.grundstaerke : AKZENT_WERT;
  return { weg: [], setzen: [mit(zelle.note, { velocity })] };
}

/**
 * Gleiten eines Tons umschalten. Gesperrt vor einer Pause und am Musterende.
 */
export function acidGleiten(noten, { spurId, takt = 1, schritt, musterTakte = 1, konst } = {}) {
  const { c, raster, zelle } = acidLage(noten, { spurId, takt, schritt, musterTakte, konst });
  if (zelle.art !== 'note') return { ...leer(), gesperrt: zelle.art === 'frei' ? SAETZE.frei : SAETZE.keinAnschlag };
  const note = zelle.note;
  if (zelle.gleiten) {
    const h = (anfang(zelle.folge) - anfang(note)) / SCHRITT_TICKS - 1;
    return { weg: [], setzen: [mit(note, { dauer: gateLaenge(Math.max(0, Math.floor(h)), c) })] };
  }
  if (zelle.gesperrt) return { ...leer(), gesperrt: zelle.gesperrt };
  const h = halteSchritte(raster, note);
  const ziel = raster[Math.floor(anfang(note) / SCHRITT_TICKS) + h + 1].note;
  return { weg: [], setzen: [mit(note, { dauer: anfang(ziel) - anfang(note) + c.gleitenUeberlappungTicks })] };
}

// ── Auswahl in der Rolle ────────────────────────────────────────────────────────────────────────────

/** X in der Rolle: Tragen alle gewählten Noten den Akzent, verlieren sie ihn, sonst bekommen ihn alle. */
export function akzentFuerAuswahl(noten, ids, { konst } = {}) {
  const c = k({ konst });
  const menge = new Set(ids);
  const gewaehlt = (noten || []).filter((n) => menge.has(n.id));
  if (!gewaehlt.length) return leer();
  const voll = gewaehlt.every((n) => n.velocity >= c.akzentAb);
  const velocity = voll ? c.grundstaerke : AKZENT_WERT;
  return { weg: [], setzen: gewaehlt.filter((n) => n.velocity !== velocity).map((n) => mit(n, { velocity })) };
}

/**
 * Noten ohne Folgeton bleiben, wie sie sind.
 */
export function gleitenFuerAuswahl(noten, ids, { konst } = {}) {
  const c = k({ konst });
  const menge = new Set(ids);
  const faelle = [];
  for (const n of noten || []) {
    if (!menge.has(n.id)) continue;
    const folge = notenDerSpur(noten, n.trackId).find((m) => anfang(m) > anfang(n));
    if (!folge) continue;
    faelle.push({ note: n, folge, gleitet: ende(n) > anfang(folge) });
  }
  if (!faelle.length) return { ...leer(), gesperrt: SAETZE.folgeton };
  const alleGleiten = faelle.every((f) => f.gleitet);
  const setzen = [];
  for (const { note, folge, gleitet } of faelle) {
    const abstand = anfang(folge) - anfang(note);
    if (alleGleiten) {
      const dauer = abstand > c.gateNeuTicks ? abstand - (SCHRITT_TICKS - c.gateNeuTicks) : Math.floor(abstand / 2);
      setzen.push(mit(note, { dauer: Math.max(1, Math.min(dauer, abstand - 1)) }));
    } else if (!gleitet) {
      setzen.push(mit(note, { dauer: abstand + c.gleitenUeberlappungTicks }));
    }
  }
  return { weg: [], setzen };
}

// ── Füllen und Vorlage ──────────────────────────────────────────────────────────────────────────────

/**
 * Den gezeigten Takt einer oder mehrerer Spuren kopieren.
 */
export function taktFuellen(noten, { spurIds, quellTakt = 1, quellTakte = 1, ziel = 'bisEnde', musterTakte = 1, kennung } = {}) {
  const neueId = kennungsquelle(kennung);
  const ziele = [];
  // `quellTakte` Takte hintereinander sind die Quelle (die zwei Takte im Blick der Trommelfront): Jeder Block wiederholt
  // sie, „jeder zweite“ überspringt ganze Blöcke.
  const block = Math.max(1, quellTakte);
  for (let t = quellTakt + block; t <= musterTakte; t += 1) {
    if (ziel === 'jederZweite' && Math.floor((t - quellTakt) / block) % 2 !== 0) continue;
    ziele.push(t);
  }
  const aus = leer();
  if (!ziele.length) return aus;
  const imTakt = (n, t) => anfang(n) >= (t - 1) * TAKT_TICKS && anfang(n) < t * TAKT_TICKS;
  for (const spurId of spurIds || []) {
    const spur = notenDerSpur(noten, spurId);
    const quellen = Array.from({ length: block }, (_, i) => spur.filter((n) => imTakt(n, quellTakt + i)));
    for (const t of ziele) {
      const q = (t - quellTakt) % block;
      for (const n of spur) if (imTakt(n, t)) aus.weg.push(n.id);
      const versatz = (t - quellTakt - q) * TAKT_TICKS;
      for (const n of quellen[q]) {
        aus.setzen.push({ ...n, id: neueId(), start: { tick: anfang(n) + versatz, subTick: n.start?.subTick ?? 0 },
          originalStart: null });
      }
    }
  }
  return aus;
}

/**
 * Eine Mustervorlage in ein Muster schreiben, aber nur, wenn die Spuren des Geräts dort noch leer sind. Schritte der
 * Vorlage zählen ab 1 über das ganze Muster; was hinter dem Musterende läge, entfällt mit einem Hinweis. Eine Vorlage
 * aus einem Takt (alle Schritte 1 bis 16) steht in jedem Takt des Musters.
 * @returns {{ setzen: object[], hinweis?: string } | { gesperrt: string }}
 */
export function vorlageAnwenden(vorlage, { rolleZuSpur, musterTakte = 1, notenDerSpuren, kennung } = {}) {
  const spuren = new Set(Object.values(rolleZuSpur || {}));
  for (const [spurId, n] of jeSpur(notenDerSpuren)) {
    if (spuren.has(spurId) && (n || []).some((x) => x.trackId === undefined || x.trackId === spurId)) {
      return { gesperrt: SAETZE.nichtLeer };
    }
  }
  const neueId = kennungsquelle(kennung);
  const schritte = Math.max(1, musterTakte) * SCHRITTE_JE_TAKT;
  const setzen = [];
  let ausgelassen = 0;
  const liste = vorlage?.noten || [];
  const einTakt = liste.every((v) => v.schritt >= 1 && v.schritt <= SCHRITTE_JE_TAKT);
  const takte = einTakt ? Math.max(1, musterTakte) : 1;
  for (let t = 0; t < takte; t += 1) {
    for (const v of liste) {
      const spurId = rolleZuSpur?.[v.rolle];
      if (!spurId) continue;
      if (v.schritt < 1 || v.schritt > schritte) { ausgelassen += 1; continue; }
      setzen.push(neueNote({
        id: neueId(), trackId: spurId, startTick: t * TAKT_TICKS + (v.schritt - 1) * SCHRITT_TICKS, dauerTicks: v.laengeTicks,
        pitch: v.tonhoehe, velocity: v.anschlag, mode: v.modus ?? (v.rolle === 'bass' ? 'gate' : 'oneShot'),
      }));
    }
  }
  return ausgelassen
    ? { setzen, hinweis: `${ausgelassen} ${ausgelassen === 1 ? 'Note liegt' : 'Noten liegen'} hinter dem Musterende` }
    : { setzen };
}
