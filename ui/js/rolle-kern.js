/**
 * Der Rollenkern der Piano Roll.
 *
 * Das Modell rechnet in Ticks (960 je Viertel), nicht in Sechzehnteln: Gerätenoten, Triolen und freie Noten liegen
 * zwischen den Schritten, und eine Umrechnung je Bild wäre eine Rundung je Bild. Alles bis auf `erstelleRolle` ist
 * rein und läuft in Node: Index, Sicht, Zoom, Raster, Bildliste und Treffertest.
 */
import { tonartKlassen } from './tonart.js';
import { laeufer, schieber } from './leichte-anzeige.js';
import { sichtVon } from './sicht-melder.js';
import { TAKT_PX_MIN, TAKT_PX_MAX, ZOOM_SCHRITT, notenName, schwarzeTaste } from './piano-roll.js';
import { zeichneRolle, zeichneGlut, malHoehenbild, leseFarben, rastVon, BILD_SCHRITT, ART_GEIST, ART_EIGEN, ART_GEWAEHLT } from './rolle-zeichner.js';
import { silbeVon, silbenReihe } from './noten-silbe.js';
import { chanceVon } from './noten-wurf.js';

/** Ticks je Viertel, wie im Projekt (`projekt/mod.rs`). */
export const PPQ = 960;
/** Feinanteil eines Ticks im Projekt (`subTick`, 2^32 je Tick). */
const SUB = 4294967296;
/** Maße wie die Rolle des Studios (`seq-notenraster.js`). */
export const TASTE_PX = 72;
export const LINEAL_PX = 24;
export const ZEILE_PX = 20;
/** Senkrechter Zoom: unter 8 px ist eine Zeile ein Strich, über 40 passt keine Oktave mehr in 768 px. */
export const ZEILE_MIN = 8;
export const ZEILE_MAX = 40;
/** Trommelansicht: wenige Zeilen füllen die Höhe auch auf großen Schirmen (11 Zeilen in rund 750 px bei 1920 × 1080). */
export const ZEILE_MAX_TROMMEL = 80;
export const TONZEILEN = 128;
/** Eine sehr kurze Note bleibt sichtbar und greifbar. */
export const NOTE_MIN_PX = 3;
/** Breite des Längengriffs an der rechten Kante, höchstens ein Drittel der Note. */
export const KANTE_PX = 8;
/** Auto-Raster: die feinste Stufe, deren Linien mindestens so weit auseinander liegen. */
export const LINIE_MIN_PX = 12;
/** Höhe des Höhenbilds über der Rolle (`.rolle-hoehenbild` in `seq-notenraster.css`): die Zeile ohne ihre Fuge. */
export const UEBERSICHT_PX = 27;
/** Plätze der Gerätefamilien in `GEIST_TOKENS` des Zeichners. */
const FAMILIEN_NR = {trommeln: 8, acid: 9, bass: 10, synth: 11, stimme: 12, instrument: 13, uebergang: 14};
/** So lange verglimmt eine Note nach ihrem Ende, in Vierteln (rund 200 ms bei 140 Schlägen). */
const GLUT_NACH = 0.45;
/** Ganz hinausgezoomt passt das ganze Muster ins Bild; darunter geht es nicht. */
const TAKT_PX_BODEN = 1;
/**
 * Lesen der Gerätenoten: Akzent ab Anschlag 120, Gleiten ab einem Tick Überlappung mit der Folgenote derselben Spur.
 * Nur die Darstellung liest hier; geschrieben werden Akzent und Gleiten allein über `geraet-noten.js`. Die
 * Darstellung prüft jede sichtbare Note je Bild, ein Umweg über Zellen wäre O(N).
 */
export const AKZENT_AB = 120;
export const GLEITEN_AB_TICKS = 1;
/** Kennzeichen einer Note in der Bildliste (Wert 8): Gerätespur, Akzent, gleitet in die Folgenote. */
export const BILD_GERAET = 1, BILD_AKZENT = 2, BILD_GLEITEN = 4;

export { BILD_SCHRITT, ART_GEIST, ART_EIGEN, ART_GEWAEHLT };

function klemme(wert, min, max) {
  const z = Number(wert);
  if (!Number.isFinite(z)) return min;
  return Math.min(max, Math.max(min, z));
}

/** Projektzeit `{tick, subTick}` (oder schon eine Zahl) als Tick mit Bruchteil. */
export function tickVon(zeit) {
  if (typeof zeit === 'number') return zeit;
  return (zeit?.tick ?? 0) + (zeit?.subTick ?? 0) / SUB;
}

// ── Index ──────────────────────────────────────────────────────────────

/**
 * Baut je Spur einen nach Beginn (dann Tonhöhe) sortierten Index. Nur bei neuer Quelle, nie je Bild. `noten` sind
 * die Noten des Projekts (`start`, `duration` als Projektzeit, `trackId`, `pitch`, `velocity`, `id`).
 */
export function baueIndex(noten = [], zeileVon = null) {
  const jeSpur = new Map();
  for (const n0 of noten) {
    let n = n0;
    if (zeileVon) {
      const z = zeileVon(n0);
      if (z === undefined) continue;
      n = {pitch: z, trackId: n0.trackId, start: n0.start, duration: n0.duration, id: n0.id, velocity: n0.velocity, echt: n0};
    }
    let liste = jeSpur.get(n.trackId);
    if (!liste) jeSpur.set(n.trackId, liste = []);
    liste.push(n);
  }
  const spuren = new Map(), nachId = new Map();
  for (const [spurId, liste] of jeSpur) {
    const m = liste.length;
    const roh = new Float64Array(m), rohTon = new Uint8Array(m);
    for (let i = 0; i < m; i++) { roh[i] = tickVon(liste[i].start); rohTon[i] = liste[i].pitch; }
    const ordnung = Array.from({length: m}, (_, i) => i).sort((a, b) => roh[a] - roh[b] || rohTon[a] - rohTon[b]);
    const spur = {
      id: spurId, anzahl: m, noten: new Array(m), ids: new Array(m),
      start: new Float64Array(m), ende: new Float64Array(m), endeMax: new Float64Array(m),
      pitch: new Uint8Array(m), velocity: new Uint8Array(m),
    };
    let max = -Infinity;
    for (let i = 0; i < m; i++) {
      const n = liste[ordnung[i]];
      const start = roh[ordnung[i]], ende = start + tickVon(n.duration);
      spur.noten[i] = n.echt ?? n; spur.ids[i] = n.id;
      spur.start[i] = start; spur.ende[i] = ende;
      max = Math.max(max, ende); spur.endeMax[i] = max;
      spur.pitch[i] = n.pitch; spur.velocity[i] = n.velocity;
      nachId.set(n.id, {spur: spurId, i});
    }
    spuren.set(spurId, spur);
  }
  let anzahl = 0;
  for (const spur of spuren.values()) anzahl += spur.anzahl;
  return {anzahl, spuren, nachId};
}

/**
 * Die Indexspanne `[a, b)` der Noten, die das Zeitfenster `[t0, t1)` berühren können: zwei Halbierungen.
 * Vor `a` endet jede Note spätestens bei `t0` (laufendes Maximum der Enden), ab `b` beginnt jede bei `t1` oder später.
 */
export function sichtSpanne(spur, t0, t1) {
  let lo = 0, hi = spur.anzahl;
  while (lo < hi) { const mitte = (lo + hi) >>> 1; if (spur.endeMax[mitte] > t0) hi = mitte; else lo = mitte + 1; }
  const a = lo;
  hi = spur.anzahl;
  while (lo < hi) { const mitte = (lo + hi) >>> 1; if (spur.start[mitte] < t1) lo = mitte + 1; else hi = mitte; }
  return [a, Math.max(a, lo)];
}

/** Indexstellen der Noten, die `[t0, t1)` berühren und deren Tonhöhe in `[unten, oben]` liegt. */
export function sichtbareNoten(spur, t0, t1, unten = 0, oben = 127, ziel = []) {
  if (!spur) return ziel;
  const [a, b] = sichtSpanne(spur, t0, t1);
  for (let i = a; i < b; i++) {
    if (spur.ende[i] > t0 && spur.pitch[i] >= unten && spur.pitch[i] <= oben) ziel.push(i);
  }
  return ziel;
}

// ── Sicht ──────────────────────────────────────────────────────────────
//
// Eine Sicht sind sechs Zahlen: `taktPx` (Massstab wie in der Schnitt-Rolle, damit Zoomgrenzen gleich sind),
// `tick` (Zeit am linken Rand, gebrochen), `oben` (Tonhöhenkoordinate am oberen Rand: Zeile p liegt zwischen
// p und p + 1), `zeilePx`, und die Fläche ohne Klaviatur und Lineal, `breite` × `hoehe`.
// `rahmen` ist `{ppq, laengeTicks, zeilen}` des gezeigten Musters; `zeilen` fehlt in der Tonansicht (128 Tonzeilen)
// und ist in der Trommelansicht die Zahl der Instrumente (Zeile k von oben liegt dort auf der Koordinate K − 1 − k).
const zeilenZahl = rahmen => rahmen?.zeilen ?? TONZEILEN;

export function pxJeTick(sicht, ppq = PPQ) { return sicht.taktPx / (4 * ppq); }
export function tickAusX(sicht, ppq, x) { return sicht.tick + x / pxJeTick(sicht, ppq); }
export function xAusTick(sicht, ppq, tick) { return (tick - sicht.tick) * pxJeTick(sicht, ppq); }
/** Die Tonhöhe der Zeile unter `y` (kann ausserhalb 0 bis 127 liegen); `y` auf einer Zeilengrenze gehört zur unteren. */
export function pitchAusY(sicht, y) { return Math.ceil(sicht.oben - y / sicht.zeilePx) - 1; }
/** Die Oberkante der Zeile einer Tonhöhe. */
export function yAusPitch(sicht, pitch) { return (sicht.oben - pitch - 1) * sicht.zeilePx; }

/**
 * Die Zoomgrenzen. Nach oben wie die Schnitt-Rolle (`TAKT_PX_MAX`).
 */
export function taktPxGrenzen(rahmen, breite) {
  const takte = Math.max(rahmen.laengeTicks / (4 * rahmen.ppq), 1e-9);
  const passend = breite > 0 ? breite / takte : TAKT_PX_MIN;
  return {min: Math.max(TAKT_PX_BODEN, Math.min(TAKT_PX_MIN, passend)), max: TAKT_PX_MAX};
}

/** Holt eine Sicht in den erlaubten Bereich: Zoomgrenzen, nicht vor 0, nicht hinter das Musterende, Tonhöhe 0–127. */
export function klemmeSicht(sicht, rahmen) {
  const {min, max} = taktPxGrenzen(rahmen, sicht.breite);
  const s = {...sicht, taktPx: klemme(sicht.taktPx, min, max),
    zeilePx: klemme(sicht.zeilePx, ZEILE_MIN, rahmen?.zeilen ? ZEILE_MAX_TROMMEL : ZEILE_MAX)};
  const sichtTicks = s.breite / pxJeTick(s, rahmen.ppq);
  s.tick = klemme(sicht.tick, 0, Math.max(0, rahmen.laengeTicks - sichtTicks));
  const k = zeilenZahl(rahmen);
  s.oben = klemme(sicht.oben, Math.min(k, s.hoehe / s.zeilePx), k);
  return s;
}

/**
 * Zoomt waagerecht und hält den Tick unter dem Zeiger fest (`x` ab der rechten Kante der Klaviatur). Dieselbe
 * Regel wie die Schnitt-Rolle (`zoomeSicht` in `piano-roll.js`); deren Fassung rechnet mit fester Rasterbreite
 * 544 px und in Sechzehnteln, darum hier dieselbe Formel für freie Breite und Ticks.
 */
export function zoomeSicht(sicht, faktor, x, rahmen) {
  const alt = klemmeSicht(sicht, rahmen);
  const xx = klemme(x, 0, alt.breite);
  const unter = tickAusX(alt, rahmen.ppq, xx);
  const neu = klemmeSicht({...alt, taktPx: alt.taktPx * (Number(faktor) || 1)}, rahmen);
  if (neu.taktPx === alt.taktPx) return alt;
  return klemmeSicht({...neu, tick: unter - xx / pxJeTick(neu, rahmen.ppq)}, rahmen);
}

/** Zoomt senkrecht (Zeilenhöhe) und hält die Tonhöhenkoordinate unter dem Zeiger fest. */
export function zoomeSenkrecht(sicht, faktor, y, rahmen) {
  const alt = klemmeSicht(sicht, rahmen);
  const yy = klemme(y, 0, alt.hoehe);
  const unter = alt.oben - yy / alt.zeilePx;
  const neu = klemmeSicht({...alt, zeilePx: alt.zeilePx * (Number(faktor) || 1)}, rahmen);
  if (neu.zeilePx === alt.zeilePx) return alt;
  return klemmeSicht({...neu, oben: unter + yy / neu.zeilePx}, rahmen);
}

/**
 * Der Zoom beim Öffnen: Ein kurzes Muster steht ganz im Bild. Ein langes wäre dort ein Strichcode; es öffnet mit acht
 * Takten, die Übersicht darüber zeigt das Ganze, und „Einpassen“ bleibt ein Klick. `ab` ist der Tick der ersten eigenen
 * Note: Beginnt die Spur erst in Takt 33, steht dort auch das Bild.
 */
export const OEFFNEN_TAKTE = 8;
export function oeffnenSicht(sicht, rahmen, ab = 0) {
  if (sicht.taktPx >= 64) return sicht;
  const takt = 4 * rahmen.ppq;
  const s = klemmeSicht({...sicht, taktPx: sicht.breite / OEFFNEN_TAKTE}, rahmen);
  return klemmeSicht({...s, tick: Math.floor(Math.max(0, ab) / takt) * takt}, rahmen);
}

/** Rollt: `dTicks` nach rechts, `dZeilen` nach oben (zu höheren Tönen). */
export function rolleSicht(sicht, dTicks, dZeilen, rahmen) {
  return klemmeSicht({...sicht, tick: sicht.tick + (Number(dTicks) || 0), oben: sicht.oben + (Number(dZeilen) || 0)}, rahmen);
}

/** Die Sicht beim Öffnen: das ganze Muster in der Breite, die Tonhöhe `mitte` in der Mitte. */
export function einpassSicht(rahmen, breite, hoehe, mitte = 36) {
  const takte = Math.max(rahmen.laengeTicks / (4 * rahmen.ppq), 1e-9);
  // Trommelansicht: alle Instrumente untereinander, so hoch es die Fläche erlaubt (höchstens ZEILE_MAX_TROMMEL).
  if (rahmen.zeilen) {
    const zeilePx = klemme(Math.floor(hoehe / rahmen.zeilen), ZEILE_MIN, ZEILE_MAX_TROMMEL);
    return klemmeSicht({taktPx: breite / takte, tick: 0, oben: rahmen.zeilen, zeilePx, breite, hoehe}, rahmen);
  }
  const zeilen = hoehe / ZEILE_PX;
  return klemmeSicht({taktPx: breite / takte, tick: 0, oben: mitte + 0.5 + zeilen / 2,
    zeilePx: ZEILE_PX, breite, hoehe}, rahmen);
}

/**
 * Passt die Tonansicht senkrecht auf die Töne `tief` bis `hoch` ein: eine Zeile Luft oben und unten, die Zeilenhöhe
 * bleibt, solange der Umfang hineinpasst (mindestens die Vorgabe `ZEILE_PX`), sonst wird sie kleiner, nie unter
 * `ZEILE_MIN`; der Umfang steht in der Mitte. Waagerecht bleibt die Sicht, die Trommelansicht bleibt, wie sie ist.
 */
export function tonEinpassSicht(sicht, rahmen, tief, hoch) {
  if (rahmen?.zeilen || !(hoch >= tief)) return klemmeSicht(sicht, rahmen);
  const zeilePx = klemme(Math.min(Math.max(sicht.zeilePx, ZEILE_PX), Math.floor(sicht.hoehe / (hoch - tief + 3))), ZEILE_MIN, ZEILE_MAX);
  return klemmeSicht({...sicht, zeilePx, oben: (tief + hoch + 1) / 2 + sicht.hoehe / zeilePx / 2}, rahmen);
}

// ── Raster ─────────────────────────────────────────────────────────────

/** Die Wahl des Rasters: gerade und triolisch, dazu Auto (folgt dem Zoom) und Aus. */
export const RASTER_WAHL = Object.freeze([
  {kennung: 'auto', name: 'Auto'}, {kennung: 'auto-t', name: 'Auto T'},
  {kennung: '1/4', name: '1/4'}, {kennung: '1/8', name: '1/8'}, {kennung: '1/16', name: '1/16'},
  {kennung: '1/32', name: '1/32'}, {kennung: '1/8T', name: '1/8T'}, {kennung: '1/16T', name: '1/16T'},
  {kennung: '1/32T', name: '1/32T'}, {kennung: 'aus', name: 'Aus'},
]);
/** Teiler des Viertels je fester Rasterstufe. Triolen: drei auf zwei, also ein Drittel mehr Linien. */
const TEILER = Object.freeze({'1/4': 1, '1/8': 2, '1/16': 4, '1/32': 8, '1/8T': 3, '1/16T': 6, '1/32T': 12});
/** Die Stufen des Auto-Rasters in Vierteln, grob nach fein. */
const LEITER_GERADE = Object.freeze([4, 2, 1, 1 / 2, 1 / 4, 1 / 8, 1 / 16]);
const LEITER_TRIOLE = Object.freeze([4 / 3, 2 / 3, 1 / 3, 1 / 6, 1 / 12, 1 / 24]);

/** Die feinste Stufe, deren Linien bei `px` (Pixel je Tick) mindestens `LINIE_MIN_PX` auseinander liegen. */
export function autoRaster(px, ppq = PPQ, triolisch = false) {
  const leiter = triolisch ? LEITER_TRIOLE : LEITER_GERADE;
  for (let i = leiter.length - 1; i >= 0; i--) {
    if (leiter[i] * ppq * px >= LINIE_MIN_PX) return leiter[i] * ppq;
  }
  return leiter[0] * ppq;
}

/** Rasterweite in Ticks, `null` für „Aus“. `px` (Pixel je Tick) braucht nur Auto. */
export function rasterTicks(kennung, ppq = PPQ, px = 0) {
  if (kennung === 'auto') return autoRaster(px, ppq, false);
  if (kennung === 'auto-t') return autoRaster(px, ppq, true);
  const teiler = TEILER[kennung];
  return teiler ? ppq / teiler : null;
}

/** Rastet einen Tick: `ab` auf die Linie davor (Setzen), `nah` auf die nächste (Ziehen). Ohne Raster unverändert. */
export function rasten(tick, raster, art = 'ab') {
  if (!(raster > 0)) return tick;
  const q = tick / raster;
  // Ein Tick genau auf der Linie darf nicht durch Rundung der Division auf die Linie davor fallen.
  return (art === 'nah' ? Math.round(q) : Math.floor(q + 1e-9)) * raster;
}

function vielfaches(tick, weite) {
  const q = tick / weite;
  return Math.abs(q - Math.round(q)) < 1e-7;
}

/**
 * Die senkrechten Linien im Bild: Takt (Art 2), Schlag (1), Raster (0). Eine Linie, die schon als gröbere Art
 * steht, kommt nicht doppelt. Schlaglinien erst ab 6 px Abstand, Rasterlinien ab 4 px.
 */
export function rasterLinien(sicht, rahmen, raster, ziel = []) {
  const {ppq, laengeTicks} = rahmen;
  const px = pxJeTick(sicht, ppq);
  const t0 = sicht.tick, t1 = Math.min(laengeTicks, sicht.tick + sicht.breite / px);
  const takt = 4 * ppq;
  const schlaege = ppq * px >= 6;
  const stufen = [[takt, 2]];
  if (schlaege) stufen.push([ppq, 1]);
  if (raster > 0 && raster * px >= 4 && raster !== ppq && raster !== takt) stufen.push([raster, 0]);
  for (const [weite, art] of stufen) {
    for (let k = Math.ceil(t0 / weite - 1e-9); k * weite <= t1 + 1e-9; k++) {
      const t = k * weite;
      if (art < 2 && vielfaches(t, takt)) continue;
      if (art < 1 && schlaege && vielfaches(t, ppq)) continue;
      ziel.push({x: xAusTick(sicht, ppq, t), tick: t, art});
    }
  }
  return ziel;
}

/** Beschriftung des Lineals: Taktnummer ab 1, bei genug Platz auch „Takt.Schlag“. */
export function linealMarken(sicht, rahmen, ziel = []) {
  const {ppq, laengeTicks} = rahmen;
  const px = pxJeTick(sicht, ppq);
  const takt = 4 * ppq;
  // Taktzahlen brauchen rund 28 px; weiter draussen nur jeder zweite, vierte … Takt.
  let jeder = 1;
  while (takt * px * jeder < 28 && jeder < 1024) jeder *= 2;
  const t1 = Math.min(laengeTicks, sicht.tick + sicht.breite / px);
  const schlaege = ppq * px >= 36;
  const weite = schlaege ? ppq : takt * jeder;
  for (let k = Math.ceil(sicht.tick / weite - 1e-9); k * weite < t1 - 1e-9; k++) {
    const t = k * weite;
    const taktNr = Math.floor(t / takt + 1e-9) + 1;
    const istTakt = vielfaches(t, takt);
    const text = istTakt ? String(taktNr) : `${taktNr}.${Math.round((t - (taktNr - 1) * takt) / ppq) + 1}`;
    ziel.push({x: xAusTick(sicht, ppq, t), text, takt: istTakt});
  }
  return ziel;
}

// ── Bildliste und Treffertest ───────────────────────────────────────────

/** Das Rechteck einer Note in der Fläche (ohne Klaviatur und Lineal). Einzige Stelle für Bild und Zeiger. */
export function notenRechteck(sicht, ppq, start, ende, pitch, ziel = {}) {
  const px = pxJeTick(sicht, ppq);
  ziel.x = xAusTick(sicht, ppq, start);
  ziel.b = Math.max(NOTE_MIN_PX, (ende - start) * px - 1);
  // In niedrigen Zeilen zählt jeder Bildpunkt: Dort füllt die Note ihre Zeile bis auf eine Fuge.
  const eng = sicht.zeilePx < 12;
  ziel.y = yAusPitch(sicht, pitch) + (eng ? 0.5 : 1);
  ziel.h = Math.max(1, sicht.zeilePx - (eng ? 1 : 3));
  return ziel;
}
/** Dasselbe Rechteck mit allen vier Kanten auf Gerätepixeln: so wird es gemalt. Die Breite folgt der Länge, nicht der Lage: Gleich
 * lange Noten sind gleich breit, und zur nächsten bleibt immer mindestens ein Pixel frei. */
function rasteRechteck(r, dichte) {
  const rast = rastVon(dichte), weit = v => Math.max(1, Math.floor(v * dichte + dichte - 1 + 1e-6)) / dichte;
  r.b = weit(r.b); r.h = weit(r.h); r.x = rast(r.x); r.y = rast(r.y);
  return r;
}

/**
 * Die sichtbaren Zeilen von oben nach unten. Tonansicht: Tonzeilen mit Notennamen. Trommelansicht (`namen`, oben
 * zuerst wie im Rack): eine Zeile je Instrument, `pitch` ist dann die Zeilenkoordinate; `wahl` ist der Platz der
 * bearbeiteten Stimme (von oben, ab 0), zu der Kopf, Spektrum und Gerät gehören.
 */
export function tonZeilen(sicht, ziel = [], namen = null, tonart = null, wahl = -1) {
  const leiter = tonart ? new Set(tonartKlassen(tonart)) : null;
  const k = namen ? namen.length : TONZEILEN;
  const oben = Math.min(k - 1, pitchAusY(sicht, 0));
  const unten = Math.max(0, pitchAusY(sicht, sicht.hoehe - 1e-6));
  for (let p = oben; p >= unten; p--) {
    // Jede zweite Instrumentzeile leicht hinterlegt, damit die Zeile über die ganze Breite lesbar bleibt.
    ziel.push(namen ? {pitch: p, y: yAusPitch(sicht, p), h: sicht.zeilePx, schwarz: (k - 1 - p) % 2 === 1, c: false, name: namen[k - 1 - p], trommel: true, gewaehlt: k - 1 - p === wahl}
      : {pitch: p, y: yAusPitch(sicht, p), h: sicht.zeilePx, schwarz: schwarzeTaste(p), c: p % 12 === 0, name: notenName(p),
        ...(leiter ? {leiter: leiter.has(p % 12), grundton: p % 12 === tonart.grundton} : {})});
  }
  return ziel;
}

/** Die erste Note derselben Spur, die später beginnt (`-1`, wenn keine). Der Index ist nach Beginn sortiert. */
export function folgeNote(spur, i) {
  for (let j = i + 1; j < spur.anzahl; j++) if (spur.start[j] > spur.start[i]) return j;
  return -1;
}

function puffer(behaelter, schluessel, laenge) {
  if (!behaelter[schluessel] || behaelter[schluessel].length < laenge) {
    behaelter[schluessel] = new Float64Array(Math.max(64, laenge * 2));
  }
  return behaelter[schluessel];
}

/**
 * Die Bildliste eines Bilds. Noten liegen flach in einem wiederverwendbaren `Float64Array` (je Note `BILD_SCHRITT` Werte) in
 * Zeichenreihenfolge: Noten anderer Spuren (nur mit `geister`), eigene, gewählte. `spuren` sind die bearbeitbaren Spuren
 * (Tonansicht: eine, Trommelansicht: die des Geräts).
 */
export function baueBild({sicht, rahmen, index, spuren, geister = false, auswahl = new Set(), raster = null,
  verborgen = null, zusatz = null, geraete = null, namen = null, wahl = -1, farbNr = null, tonart = null, dichte = 0, silben = null}, behaelter = {}) {
  const {ppq, laengeTicks} = rahmen;
  const px = pxJeTick(sicht, ppq);
  const t0 = sicht.tick, t1 = sicht.tick + sicht.breite / px;
  const tonOben = Math.min(zeilenZahl(rahmen) - 1, pitchAusY(sicht, 0)), tonUnten = Math.max(0, pitchAusY(sicht, sicht.hoehe - 1e-6));
  const eigen = new Set(spuren);
  const geist = [], eigene = [], gewaehlte = [];
  // Eine Vorschau (Zug, neue Note) blendet ihre Noten im Index aus und legt die bewegten aus `zusatz` darüber.
  for (const quelle of zusatz ? [index, zusatz] : [index]) for (const [spurId, spur] of quelle.spuren) {
    const ist = eigen.has(spurId);
    if (!ist && !geister) continue;
    const stellen = sichtbareNoten(spur, t0, t1, tonUnten, tonOben);
    for (const i of stellen) {
      if (quelle === index && verborgen?.has(spur.ids[i])) continue;
      if (!ist) geist.push(spur, i);
      else if (auswahl.has(spur.ids[i])) gewaehlte.push(spur, i);
      else eigene.push(spur, i);
    }
  }
  const anzahl = (geist.length + eigene.length + gewaehlte.length) / 2;
  const daten = puffer(behaelter, 'noten', anzahl * BILD_SCHRITT);
  const ids = behaelter.ids ??= [];
  ids.length = anzahl;
  const r = {};
  let k = 0;
  for (const [liste, art] of [[geist, ART_GEIST], [eigene, ART_EIGEN], [gewaehlte, ART_GEWAEHLT]]) {
    for (let j = 0; j < liste.length; j += 2) {
      const spur = liste[j], i = liste[j + 1];
      notenRechteck(sicht, ppq, spur.start[i], spur.ende[i], spur.pitch[i], r);
      if (dichte) rasteRechteck(r, dichte);
      const o = k * BILD_SCHRITT;
      daten[o] = r.x; daten[o + 1] = r.y; daten[o + 2] = r.b; daten[o + 3] = r.h;
      daten[o + 4] = spur.velocity[i]; daten[o + 5] = spur.pitch[i]; daten[o + 6] = art; daten[o + 7] = i;
      let zeichen = 0;
      const geraet = art !== ART_GEIST ? geraete?.get(spur.id) : null;
      if (geraet) {
        zeichen = BILD_GERAET | (spur.velocity[i] >= AKZENT_AB ? BILD_AKZENT : 0);
        const j = geraet === 'acid' ? folgeNote(spur, i) : -1;
        // Ausgeblendet ist die Folgenote nur im Bestand (`index`): Gehören beide zur Vorschau, bleibt ihre Linie im Zug stehen.
        if (j >= 0 && spur.ende[i] - spur.start[j] >= GLEITEN_AB_TICKS
            && !(verborgen?.has(spur.ids[j]) && index.spuren.get(spur.id) === spur)) {
          zeichen |= BILD_GLEITEN;
          daten[o + 9] = xAusTick(sicht, ppq, spur.start[j]);
          daten[o + 10] = yAusPitch(sicht, spur.pitch[j]) + 1 + r.h / 2;
        }
      }
      daten[o + 8] = zeichen;
      // Noten anderer Spuren tragen statt eines Gleitziels ihre Farbnummer (`GEIST_TOKENS` im Zeichner), -1 = keine.
      if (art === ART_GEIST) daten[o + 9] = farbNr?.get(spur.id) ?? -1;
      const note = spur.noten[i], reihe = art === ART_GEIST ? null : silben?.get(spur.id);
      daten[o + 11] = chanceVon(note); daten[o + 12] = note.runde ? note.runde.a * 16 + note.runde.b : 0;
      daten[o + 13] = !reihe ? 0 : note.silbe > 0 ? note.silbe : -silbeVon(note, reihe);
      ids[k] = spur.ids[i];
      k++;
    }
  }
  const rast = dichte ? rastVon(dichte) : x => x, endeX = rast(xAusTick(sicht, ppq, laengeTicks));
  const zeilen = tonZeilen(sicht, [], namen, tonart, wahl), linien = rasterLinien(sicht, rahmen, raster), marken = linealMarken(sicht, rahmen);
  if (dichte) {
    for (const z of zeilen) { const y = rast(z.y); z.h = rast(z.y + z.h) - y; z.y = y; }
    for (const l of [...linien, ...marken]) l.x = rast(l.x);
  }
  return {
    sicht, ppq, laengeTicks, taste: TASTE_PX, lineal: LINEAL_PX, trommel: !!namen, zeilen, linien, marken,
    endeX: endeX < sicht.breite ? endeX : null,
    noten: {anzahl, daten, ids}, eigene: (eigene.length + gewaehlte.length) / 2,
  };
}

/**
 * Was unter dem Zeiger liegt (`x`, `y` in der Fläche ohne Klaviatur und Lineal): `kante` (Längengriff), `note`,
 * `leer` oder `aussen`. Nur Noten der bearbeitbaren `spuren`; liegen mehrere übereinander, gewinnt die zuoberst
 * gezeichnete (gewählt vor ungewählt, dann die später beginnende) — dieselbe Reihenfolge wie `baueBild`.
 */
export function treffer(index, sicht, rahmen, x, y, spuren, auswahl = new Set()) {
  if (!(x >= 0 && y >= 0 && x < sicht.breite && y < sicht.hoehe)) return {art: 'aussen'};
  const {ppq} = rahmen;
  const px = pxJeTick(sicht, ppq);
  const tick = tickAusX(sicht, ppq, x), pitch = pitchAusY(sicht, y);
  const oberste = zeilenZahl(rahmen) - 1;
  const leer = {art: tick < rahmen.laengeTicks && pitch >= 0 && pitch <= oberste ? 'leer' : 'aussen', tick, pitch};
  if (pitch < 0 || pitch > oberste) return leer;
  let best = null, bestRang = -1;
  const r = {};
  for (const spurId of spuren) {
    const spur = index.spuren.get(spurId);
    if (!spur) continue;
    // Ein Rechteck ist mindestens NOTE_MIN_PX breit: auch eine Note, die zeitlich schon vorbei ist, kann noch reichen.
    for (const i of sichtbareNoten(spur, tick - NOTE_MIN_PX / px, tick + 1e-9, pitch, pitch)) {
      notenRechteck(sicht, ppq, spur.start[i], spur.ende[i], pitch, r);
      if (x < r.x || x >= r.x + r.b) continue;
      const rang = (auswahl.has(spur.ids[i]) ? 2 * spur.anzahl : 0) + i;
      if (rang > bestRang) { bestRang = rang; best = {spur, i, x: r.x, b: r.b}; }
    }
  }
  if (!best) return leer;
  const kante = x >= best.x + best.b - Math.min(KANTE_PX, best.b / 3);
  return {art: kante ? 'kante' : 'note', id: best.spur.ids[best.i], spur: best.spur.id, tick, pitch};
}

/** Die Breite einer Säule in den Bahnen unter den Noten (Anschlag, Chance), auf Gerätepixeln; links steht sie auf dem x ihrer Note. */
export const saeulenBreite = (sicht, dichte) => rastVon(dichte)(Math.max(2, Math.min(7, sicht.taktPx / 16 * 0.3)));
/**
 * Die Note, deren Säule bei `x` steht oder ihm am nächsten ist: bis 7 px neben ihrer Mitte, bei Gleichstand die gewählte. Gezielt wird
 * auf die Mitte der gemalten Säule: Bei Sechzehnteln über acht Takte steht die nächste nur 9 px weiter. `meins(daten, o)` sagt, wem die
 * Bahn gilt.
 */
export function saeulenTreffer({sicht, noten: {anzahl, daten, ids}}, x, meins, dichte) {
  const mitte = saeulenBreite(sicht, dichte) / 2;
  let best = null, abstand = 7;
  for (let k = 0; k < anzahl; k++) {
    const o = k * BILD_SCHRITT;
    if (!meins(daten, o)) continue;
    const d = Math.abs(x - daten[o] - mitte);
    if (d < abstand || (d === abstand && daten[o + 6] === ART_GEWAEHLT)) { abstand = d; best = ids[k]; }
  }
  return best;
}

// ── Die Rolle im Dokument ──────────────────────────────────────────────

/**
 * Hängt eine Rolle in `wurzel`: eine Leinwand für Lineal, Klaviatur und Noten und ein Strich für den Abspielkopf auf
 * eigener Ebene (er bewegt sich per `transform`, das Bild wird dafür nie neu gezeichnet). Gezeichnet wird höchstens
 * einmal je Bild und nur nach `neuZeichnen`, Sicht-, Auswahl-, Vorschau- oder Grössenänderung.
 *
 * `quelle()` liefert `{ ppq, laengeTicks, spuren, noten, spurId }`; `spurId` ist die bearbeitete Spur.
 */
export function erstelleRolle(wurzel, {quelle, ansicht = 'ton', zeilen = () => null, geister = () => false,
  raster = () => 'auto', nachZeichnen = null, klingt = null} = {}) {
  const ab = new AbortController();
  const leinwand = document.createElement('canvas');
  leinwand.className = 'rolle-leinwand';
  leinwand.setAttribute('aria-hidden', 'true');
  const kopf = document.createElement('div');
  kopf.className = 'rolle-kopf';
  kopf.setAttribute('aria-hidden', 'true');
  kopf.hidden = true;
  wurzel.classList.add('rolle');
  wurzel.tabIndex = 0;
  wurzel.setAttribute('role', 'application');
  wurzel.setAttribute('aria-roledescription', 'Piano Roll');
  wurzel.setAttribute('aria-label', 'Piano Roll: Zeit von links nach rechts, Tonhöhe von unten nach oben');
  wurzel.dataset.rolleAnsicht = ansicht;
  // Was klingt, glüht auf einer eigenen Ebene: Das Bild darunter wird im Lauf nie neu gezeichnet.
  const glut = document.createElement('canvas');
  glut.className = 'rolle-glut';
  glut.setAttribute('aria-hidden', 'true');
  // Der Wert an der Hand beim Ziehen: große Zahl, kleine Erklärung, folgt dem Zeiger per `transform`.
  const hand = document.createElement('div');
  hand.className = 'rolle-hand'; hand.hidden = true; hand.setAttribute('aria-hidden', 'true');
  const handZahl = document.createElement('b'), handText = document.createElement('span');
  hand.append(handZahl, handText);
  wurzel.replaceChildren(leinwand, glut, kopf, hand);
  // Die Übersicht des ganzen Musters: ein weiches Höhenbild mit dem Ausschnitt darauf. Der Wirt hängt sie über die Rolle.
  const uebersicht = document.createElement('div');
  uebersicht.className = 'rolle-uebersicht';
  uebersicht.tabIndex = 0;
  uebersicht.setAttribute('role', 'slider');
  uebersicht.setAttribute('aria-label', 'Ausschnitt des Musters: Pfeile rollen um einen Takt, Plus und Minus zoomen');
  uebersicht.setAttribute('aria-valuemin', '1');
  const hoehenbild = document.createElement('canvas');
  hoehenbild.className = 'rolle-hoehenbild'; hoehenbild.setAttribute('aria-hidden', 'true');
  const ausschnitt = document.createElement('div');
  ausschnitt.className = 'rolle-ausschnitt';
  const uebersichtKopf = document.createElement('div');
  uebersichtKopf.className = 'rolle-uebersicht-kopf'; uebersichtKopf.hidden = true;
  uebersicht.append(hoehenbild, ausschnitt, uebersichtKopf);
  // Die Köpfe wandern von selbst und werden nur nachgestellt.
  const kopfLauf = laeufer(kopf), uebersichtLauf = laeufer(uebersichtKopf), ausschnittLage = schieber(ausschnitt);

  let q = null, index = baueIndex([]), sicht = null, laengeGezeigt = -1;
  let breite = 0, hoehe = 0, dpr = 1, farben = null, geplant = 0, zeichnungen = 0, kopfTick = null;
  const auswahlMenge = new Set();
  let anker = null, vorschau = null, mitte = null, auswahlVersion = 0;
  const behaelter = {};
  // Die Tonart der Hinterlegung und das Schloss nennt der Wirt (`tonart.js`); die Rolle erkennt nichts selbst.
  let schloss = null, hinterlegt = null;
  let hoehenNeu = true, glutLeer = true, glutFrisch = false, oeffnen = true;
  const tonart = () => (zeilenListe ? null : hinterlegt);
  // Trommelansicht: die Zeilen (oben zuerst) und je Spur ihre Koordinate; `null` heißt Tonansicht.
  let zeilenListe = null, zeileNach = new Map(), geraete = new Map(), farbNr = new Map(), silben = new Map();
  /** Wunsch, die Tonansicht senkrecht einzupassen, sobald die Fläche gemessen ist: `{tief, hoch}` oder `'leer'`. */
  let spanne = null;
  let autoEin = false, autoHoehe = 0;
  const trommel = () => !!zeilenListe;
  const rahmen = () => ({ppq: q?.ppq ?? PPQ, laengeTicks: q?.laengeTicks ?? 16 * (q?.ppq ?? PPQ),
    ...(zeilenListe ? {zeilen: zeilenListe.length} : {})});
  const zeileVonNote = n => zeileNach.get(n.trackId);
  /** Die bearbeitbaren Spuren: die gezeigte, in der Trommelansicht alle Zeilen. */
  const spurenAktiv = () => (zeilenListe ? zeilenListe.map(z => z.trackId) : q?.spurId ? [q.spurId] : []);

  function quelleLesen() {
    q = quelle?.() ?? null;
    geraete = new Map(); farbNr = new Map(); silben = new Map();
    for (const [k, s] of (q?.spuren ?? []).entries()) {
      if (s.content?.instrument?.name === 'slicepoly') { const reihe = silbenReihe(q.noten, s.id); if (reihe.length) silben.set(s.id, reihe); }
      if (s.geraet?.art) geraete.set(s.id, s.geraet.art);
      // Farbe der Spur für ihre Noten als Kontur: Stimmfarbe nach Rackplatz, Geräte in ihrer Farbe (wie das Rack).
      farbNr.set(s.id, FAMILIEN_NR[s.geraet?.familie] ?? (s.geraet?.art === 'acid' ? 9 : s.geraet?.art === 'trommel' ? 8 : k % 8));
    }
    const liste = ansicht === 'trommel' ? zeilen?.() : null;
    zeilenListe = liste?.length ? liste.map(z => ({trackId: z.trackId, name: String(z.name ?? '')})) : null;
    zeileNach = new Map((zeilenListe ?? []).map((z, k) => [z.trackId, zeilenListe.length - 1 - k]));
    wurzel.dataset.rolleAnsicht = zeilenListe ? 'trommel' : 'ton';
    index = baueIndex(q?.noten ?? [], zeilenListe ? zeileVonNote : null);
    hoehenNeu = true;
    for (const id of auswahlMenge) if (!index.nachId.has(id)) { auswahlMenge.delete(id); auswahlVersion++; }
    if (anker !== null && !auswahlMenge.has(anker)) anker = auswahlMenge.values().next().value ?? null;
  }
  /** Tiefster und höchster Ton der bearbeiteten Spur, `null` ohne Noten. */
  function tonSpanne() {
    const spur = index.spuren.get(q?.spurId);
    if (!spur?.anzahl) return null;
    let tief = 127, hoch = 0;
    for (let i = 0; i < spur.anzahl; i++) { tief = Math.min(tief, spur.pitch[i]); hoch = Math.max(hoch, spur.pitch[i]); }
    return {tief, hoch};
  }
  /** Der Beginn der ersten bearbeitbaren Note, 0 ohne Noten. */
  function ersteNote() {
    let t = Infinity;
    for (const id of spurenAktiv()) t = Math.min(t, index.spuren.get(id)?.start[0] ?? Infinity);
    return Number.isFinite(t) ? t : 0;
  }
  function tonMitte() {
    const s = tonSpanne();
    return s ? Math.round((s.tief + s.hoch) / 2) : 36;
  }
  /** Bringt die Sicht auf die gemessene Grösse; ohne Fläche (verborgener Reiter) wartet sie. */
  function sichtPflegen() {
    const b = breite - TASTE_PX, h = hoehe - LINEAL_PX;
    if (!(b > 0 && h > 0)) return false;
    const r = rahmen();
    if (!sicht || laengeGezeigt !== r.laengeTicks) {
      sicht = einpassSicht(r, b, h, mitte ?? tonMitte()); laengeGezeigt = r.laengeTicks; mitte = null;
      if (oeffnen) sicht = oeffnenSicht(sicht, r, ersteNote());
      oeffnen = false;
    } else {
      // Trommelansicht: Füllen die Zeilen gerade die Höhe, folgen sie ihr auch nach unten, solange ihre Namen Platz haben:
      // Geht darunter eine höhere Bahn auf, bleibt jedes Instrument im Bild.
      const eng = r.zeilen && h < sicht.hoehe && sicht.zeilePx === klemme(Math.floor(sicht.hoehe / r.zeilen), ZEILE_MIN, ZEILE_MAX_TROMMEL);
      sicht = klemmeSicht({...sicht, breite: b, hoehe: h, ...(eng ? {zeilePx: Math.min(sicht.zeilePx, Math.max(11, Math.floor(h / r.zeilen))), oben: r.zeilen} : {})}, r);
    }
    // Trommelansicht: Die Zeilen füllen die Höhe, auch wenn die Fläche nach dem Einpassen wächst (das Studio hängt
    // die Rolle zwischen seinen Reitern um); eine größere Zeilenhöhe von Hand bleibt.
    if (r.zeilen && Math.floor(h / r.zeilen) > sicht.zeilePx && sicht.zeilePx < ZEILE_MAX_TROMMEL) {
      sicht = klemmeSicht({...sicht, zeilePx: Math.floor(h / r.zeilen), oben: r.zeilen}, r);
    }
    if (mitte !== null) { sicht = klemmeSicht({...sicht, oben: mitte + 0.5 + h / sicht.zeilePx / 2}, r); mitte = null; }
    if (spanne === null && autoEin && h !== autoHoehe) spanne = tonSpanne() ?? 'leer';
    if (spanne !== null) {
      sicht = spanne === 'leer' ? klemmeSicht({...sicht, oben: 36.5 + h / sicht.zeilePx / 2}, r)
        : tonEinpassSicht(sicht, r, spanne.tief, spanne.hoch);
      spanne = null; autoEin = true; autoHoehe = h;
    }
    return true;
  }
  /** Verborgen zeichnet die Rolle nichts: weder Noten noch Kopf noch Glut. Gezeigt holt sie es im selben Bild nach. */
  let zuSehen = true;
  function sehen(ja) { if (ja === zuSehen) return; zuSehen = ja; if (ja) { glutTick = null; plane(); } else { kopfLauf.halte(); uebersichtLauf.halte(); } }
  function plane() { if (!geplant && zuSehen) geplant = requestAnimationFrame(zeichneJetzt); }
  function aktuellesRaster() {
    const r = rahmen();
    return rasterTicks(raster(), r.ppq, sicht ? pxJeTick(sicht, r.ppq) : 0);
  }
  /**
   * Eine Vorschau ist `{weg, setzen}` oder eine Funktion, die sie liefert: Ein Zug rechnet sie erst im Bild, einmal
   * mit dem letzten Zeigerereignis, nicht je `pointermove`.
   */
  function vorschauBild() {
    if (!vorschau) return {verborgen: null, zusatz: null};
    const a = typeof vorschau === 'function' ? vorschau() : vorschau;
    if (!a) return {verborgen: null, zusatz: null};
    const verborgen = new Set(a.weg ?? []);
    for (const n of a.setzen ?? []) verborgen.add(n.id);
    return {verborgen, zusatz: baueIndex(a.setzen ?? [], zeilenListe ? zeileVonNote : null)};
  }
  function zeichneJetzt() {
    geplant = 0;
    if (!sichtPflegen()) return;
    const w = Math.round(breite * dpr), h = Math.round(hoehe * dpr);
    if (leinwand.width !== w || leinwand.height !== h) {
      // Das Maß im Stil folgt den Bildpunkten, nicht der Fläche: Ein Bruchteil Unterschied zöge das Bild auseinander, und jede Kante
      // verschwömme nach rechts hin mehr.
      for (const l of [leinwand, glut]) { l.width = w; l.height = h; l.style.width = `${w / dpr}px`; l.style.height = `${h / dpr}px`; }
      hoehenNeu = true;
    }
    farben ??= leseFarben(wurzel);
    const r = rahmen();
    const {verborgen, zusatz} = vorschauBild();
    const bild = baueBild({sicht, rahmen: r, index, spuren: spurenAktiv(), geister: geister() && !zeilenListe,
      auswahl: auswahlMenge, raster: aktuellesRaster(), verborgen, zusatz, geraete, farbNr, silben, tonart: tonart(), dichte: dpr,
      namen: zeilenListe ? zeilenListe.map(z => z.name) : null, wahl: zeilenListe ? zeilenListe.findIndex(z => z.trackId === q?.spurId) : -1}, behaelter);
    zeichneRolle(leinwand.getContext('2d'), bild, farben, dpr);
    zeichnungen++;
    wurzel.dataset.noten = String(bild.eigene);
    const zahl = String(zeilenZahl(r));
    if (wurzel.dataset.zeilen !== zahl) wurzel.dataset.zeilen = zahl;
    wurzel.dataset.zeichnungen = String(zeichnungen);
    // Für Proben und Prüfwerkzeuge: die Sicht, aus der sich jede Notenlage rechnen lässt (`notenRechteck`).
    const lage = `${sicht.taktPx} ${sicht.tick} ${sicht.oben} ${sicht.zeilePx} ${r.ppq}`;
    if (wurzel.dataset.sicht !== lage) wurzel.dataset.sicht = lage;
    glutFrisch = true;
    setzeKopf();
    zeichneUebersicht(r);
    nachZeichnen?.(bild);
  }
  /** Das Höhenbild nur nach geänderten Noten, Farben oder Breiten; der Ausschnitt folgt jeder Sicht. */
  function zeichneUebersicht(r) {
    if (!uebersicht.isConnected) return;
    if (hoehenNeu) {
      hoehenNeu = false;
      malHoehenbild(hoehenbild, {index, eigen: new Set(spurenAktiv()), laengeTicks: r.laengeTicks, breite: sicht.breite, hoehe: UEBERSICHT_PX}, farben);
    }
    const anteil = sicht.breite / pxJeTick(sicht, r.ppq) / r.laengeTicks, b = Math.max(10, Math.min(1, anteil) * sicht.breite);
    const x = Math.min(sicht.breite - b, sicht.tick / r.laengeTicks * sicht.breite);
    ausschnittLage(x);
    const breit = `${b.toFixed(1)}px`;
    if (ausschnitt.style.width !== breit) ausschnitt.style.width = breit;
    const takt = String(Math.floor(sicht.tick / (4 * r.ppq)) + 1);
    if (uebersicht.getAttribute('aria-valuenow') !== takt) {
      uebersicht.setAttribute('aria-valuenow', takt);
      uebersicht.setAttribute('aria-valuemax', String(Math.max(1, Math.ceil(r.laengeTicks / (4 * r.ppq)))));
      uebersicht.setAttribute('aria-valuetext', `ab Takt ${takt}`);
    }
  }
  /** Die klingenden und verglimmenden Noten der bearbeiteten Spur am Abspielkopf: sofort hell, dann fallend. */
  function glutListe() {
    if (!sicht || !Number.isFinite(kopfTick)) return [];
    const r = rahmen(), px = pxJeTick(sicht, r.ppq), nach = r.ppq * GLUT_NACH, liste = [], rechteck = {};
    for (const id of spurenAktiv()) {
      const s = index.spuren.get(id);
      if (!s) continue;
      const [a, b] = sichtSpanne(s, kopfTick - nach, kopfTick + 1e-6);
      for (let i = b - 1; i >= a && liste.length < 48; i--) {
        const alter = kopfTick - s.start[i], rest = kopfTick - s.ende[i];
        if (alter < 0 || rest >= nach || (klingt && !klingt(s.noten[i]))) continue;
        const anschlag = 0.55 + 0.45 * s.velocity[i] / 127;
        const halten = 0.5 + 0.5 * Math.exp(-Math.min(alter, s.ende[i] - s.start[i]) / (r.ppq * 0.3));
        const licht = anschlag * halten * (rest > 0 ? (1 - rest / nach) ** 2 : 1);
        if (licht < 0.02) continue;
        rasteRechteck(notenRechteck(sicht, r.ppq, s.start[i], s.ende[i], s.pitch[i], rechteck), dpr);
        liste.push({...rechteck, licht, kopf: alter * px, schwarz: !zeilenListe && schwarzeTaste(s.pitch[i])});
      }
    }
    return liste;
  }
  function zeichneGluehen() {
    const liste = glutListe();
    if (!liste.length && glutLeer) return;
    glutLeer = !liste.length;
    farben ??= leseFarben(wurzel);
    zeichneGlut(glut.getContext('2d'), liste, {sicht, taste: TASTE_PX, lineal: LINEAL_PX, trommel: trommel()}, farben, dpr);
  }
  function setzeKopf() {
    const r = rahmen();
    const x = sicht && Number.isFinite(kopfTick) ? xAusTick(sicht, r.ppq, kopfTick) : NaN;
    const sichtbar = x >= 0 && x <= sicht.breite && kopfTick < r.laengeTicks;
    if (kopf.hidden === sichtbar) kopf.hidden = !sichtbar;
    if (sichtbar) kopfLauf.setze(TASTE_PX + x); else kopfLauf.halte();
    const ueber = !!sicht && Number.isFinite(kopfTick) && kopfTick < r.laengeTicks;
    if (uebersichtKopf.hidden === ueber) uebersichtKopf.hidden = !ueber;
    if (ueber) uebersichtLauf.setze(kopfTick / r.laengeTicks * sicht.breite); else uebersichtLauf.halte();
    if (kopfTick !== glutTick || glutFrisch) { glutTick = kopfTick; glutFrisch = false; if (sicht) zeichneGluehen(); }
  }
  let glutTick = null;
  function zoom(faktor, x) {
    if (!sichtPflegen()) return;
    sicht = zoomeSicht(sicht, faktor, x ?? sicht.breite / 2, rahmen());
    plane();
  }
  /** Zeigerlage in der Rolle: Zone (`ecke`, `lineal`, `tasten`, `flaeche`) und die Lage in der Fläche. */
  function punkt(clientX, clientY) {
    const rand = wurzel.getBoundingClientRect();
    const x = clientX - rand.left - TASTE_PX, y = clientY - rand.top - LINEAL_PX;
    const zone = y < 0 ? (x < 0 ? 'ecke' : 'lineal') : x < 0 ? 'tasten' : 'flaeche';
    if (!sicht) return {zone, x, y, tick: NaN, pitch: NaN};
    const r = rahmen();
    return {zone, x, y, tick: tickAusX(sicht, r.ppq, x), pitch: pitchAusY(sicht, y)};
  }

  // Das Rad: Strg zoomt waagerecht, Strg+Umschalt senkrecht (beides um den Zeiger), Umschalt rollt waagerecht,
  // sonst senkrecht. Jedes Ereignis rechnet nur die Sicht; gezeichnet wird einmal im nächsten Bild.
  wurzel.addEventListener('wheel', e => {
    if (!sichtPflegen()) return;
    e.preventDefault();
    const einheit = e.deltaMode === 1 ? 33 : e.deltaMode === 2 ? sicht.hoehe : 1;
    const rand = wurzel.getBoundingClientRect();
    const x = e.clientX - rand.left - TASTE_PX, y = e.clientY - rand.top - LINEAL_PX;
    const r = rahmen();
    if (e.ctrlKey || e.metaKey) {
      const d = (e.deltaY || e.deltaX) * einheit;
      const faktor = ZOOM_SCHRITT ** (-d / 100);
      if (e.shiftKey) autoEin = false;
      sicht = e.shiftKey ? zoomeSenkrecht(sicht, faktor, y, r) : zoomeSicht(sicht, faktor, x, r);
    } else if (e.shiftKey) {
      sicht = rolleSicht(sicht, (e.deltaY || e.deltaX) * einheit / pxJeTick(sicht, r.ppq), 0, r);
    } else {
      if (e.deltaY) autoEin = false;
      sicht = rolleSicht(sicht, e.deltaX * einheit / pxJeTick(sicht, r.ppq), -e.deltaY * einheit / sicht.zeilePx, r);
    }
    plane();
  }, {passive: false, signal: ab.signal});

  // Schwenken mit der mittleren Taste, wie auf der Schnittfläche: Die Fläche hängt an der Hand.
  wurzel.addEventListener('pointerdown', e => {
    if (e.button !== 1 || !sichtPflegen()) return;
    e.preventDefault();
    const von = sicht, x0 = e.clientX, y0 = e.clientY, c = new AbortController();
    try { wurzel.setPointerCapture(e.pointerId); } catch { /* Zeiger schon fort */ }
    wurzel.dataset.schwenkt = 'true'; autoEin = false;
    wurzel.addEventListener('pointermove', x => {
      const r = rahmen();
      sicht = rolleSicht({...von, breite: sicht.breite, hoehe: sicht.hoehe}, (x0 - x.clientX) / pxJeTick(von, r.ppq), (x.clientY - y0) / von.zeilePx, r);
      plane();
    }, {signal: c.signal});
    const ende = () => { delete wurzel.dataset.schwenkt; c.abort(); };
    for (const art of ['pointerup', 'pointercancel', 'lostpointercapture']) wurzel.addEventListener(art, ende, {signal: c.signal});
  }, {signal: ab.signal});

  // Übersicht: Ziehen schiebt den Ausschnitt, an seinen Kanten ändert es ihn, ein Klick daneben springt hin.
  uebersicht.addEventListener('pointerdown', e => {
    if (e.button !== 0 || !sichtPflegen()) return;
    e.preventDefault(); uebersicht.focus({preventScroll: true});
    const kasten = uebersicht.getBoundingClientRect(), r = rahmen();
    const jePx = r.laengeTicks / kasten.width, tickBei = x => (x - kasten.left) * jePx;
    const breitTicks = () => sicht.breite / pxJeTick(sicht, r.ppq);
    let von = sicht.tick, bis = von + breitTicks();
    const t = tickBei(e.clientX), rand = Math.min(7 * jePx, (bis - von) / 4);
    const art = Math.abs(t - von) <= rand ? 'links' : Math.abs(t - bis) <= rand ? 'rechts' : 'schieben';
    if (art === 'schieben' && (t < von || t > bis)) { sicht = klemmeSicht({...sicht, tick: t - (bis - von) / 2}, r); von = sicht.tick; bis = von + breitTicks(); plane(); }
    const griff = t - von, c = new AbortController();
    try { uebersicht.setPointerCapture(e.pointerId); } catch { /* Zeiger schon fort */ }
    uebersicht.dataset.zieht = art;
    uebersicht.addEventListener('pointermove', x => {
      const n = tickBei(x.clientX);
      if (art === 'schieben') sicht = klemmeSicht({...sicht, tick: n - griff}, r);
      else {
        const a = art === 'links' ? Math.max(0, Math.min(n, bis - r.ppq)) : von, b = art === 'rechts' ? Math.min(r.laengeTicks, Math.max(n, von + r.ppq)) : bis;
        sicht = klemmeSicht({...sicht, taktPx: sicht.breite / ((b - a) / (4 * r.ppq)), tick: a}, r);
        sicht = klemmeSicht({...sicht, tick: a}, r);
      }
      plane();
    }, {signal: c.signal});
    const ende = () => { delete uebersicht.dataset.zieht; c.abort(); };
    for (const x of ['pointerup', 'pointercancel', 'lostpointercapture']) uebersicht.addEventListener(x, ende, {signal: c.signal});
  }, {signal: ab.signal});
  uebersicht.addEventListener('wheel', e => {
    if (!sichtPflegen()) return;
    e.preventDefault();
    const kasten = uebersicht.getBoundingClientRect(), r = rahmen(), t = (e.clientX - kasten.left) / kasten.width * r.laengeTicks;
    const faktor = ZOOM_SCHRITT ** (-(e.deltaY || e.deltaX) * (e.deltaMode === 1 ? 33 : 1) / 100);
    sicht = zoomeSicht(sicht, faktor, xAusTick(sicht, r.ppq, t), r); plane();
  }, {passive: false, signal: ab.signal});
  uebersicht.addEventListener('keydown', e => {
    const takte = {ArrowLeft: -1, ArrowRight: 1, PageUp: -8, PageDown: 8}[e.key];
    if (!sichtPflegen() || e.ctrlKey || e.metaKey || e.altKey) return;
    const r = rahmen();
    if (takte) sicht = rolleSicht(sicht, takte * 4 * r.ppq, 0, r);
    else if (e.key === 'Home') sicht = klemmeSicht({...sicht, tick: 0}, r);
    else if (e.key === 'End') sicht = klemmeSicht({...sicht, tick: r.laengeTicks}, r);
    else if (e.key === '+' || e.key === '-') sicht = zoomeSicht(sicht, e.key === '+' ? 1.25 : 0.8, sicht.breite / 2, r);
    else return;
    e.preventDefault(); e.stopPropagation(); plane();
  }, {signal: ab.signal});

  const beobachter = new ResizeObserver(eintraege => {
    const kasten = eintraege.at(-1).contentRect;
    breite = kasten.width; hoehe = kasten.height; dpr = window.devicePixelRatio || 1;
    plane();
  });
  beobachter.observe(wurzel);
  const imBlick = sichtVon(wurzel, wurzel, sehen);
  zuSehen = !imBlick.schlaeft;
  // Schemawechsel (`data-thema` an der Wurzel des Dokuments): Farben neu lesen.
  const themaWaechter = new MutationObserver(() => { farben = null; hoehenNeu = true; plane(); });
  themaWaechter.observe(document.documentElement, {attributes: true, attributeFilter: ['data-thema']});

  /** Der Rollbereich für `ziehe()` (Rollen am Rand): die Sicht als `scrollLeft`/`scrollTop` in Pixeln. */
  const rollbereich = {
    get scrollLeft() { return sicht ? sicht.tick * pxJeTick(sicht, rahmen().ppq) : 0; },
    set scrollLeft(px) { if (sichtPflegen()) { sicht = klemmeSicht({...sicht, tick: px / pxJeTick(sicht, rahmen().ppq)}, rahmen()); plane(); } },
    get scrollTop() { return sicht ? (zeilenZahl(rahmen()) - sicht.oben) * sicht.zeilePx : 0; },
    set scrollTop(px) { if (sichtPflegen()) { autoEin = false; sicht = klemmeSicht({...sicht, oben: zeilenZahl(rahmen()) - px / sicht.zeilePx}, rahmen()); plane(); } },
  };

  quelleLesen();
  plane();
  return {
    neuZeichnen(grund) { if (grund === 'quelle') quelleLesen(); if (grund === 'farbe') { farben = null; hoehenNeu = true; } plane(); },
    abspielkopf(tick) { kopfTick = Number.isFinite(tick) ? tick : null; if (zuSehen) setzeKopf(); },
    zoom,
    /** Ton- oder Trommelansicht; ohne Zeilen bleibt es die Tonansicht. Die Sicht wird neu eingepasst. */
    setzeAnsicht(a) {
      ansicht = a === 'trommel' ? 'trommel' : 'ton';
      quelleLesen(); sicht = null; laengeGezeigt = -1; oeffnen = true; mitte = null; spanne = tonSpanne() ?? 'leer'; plane();
      return trommel() ? 'trommel' : 'ton';
    },
    ansicht: () => (trommel() ? 'trommel' : 'ton'),
    spuren: spurenAktiv,
    /** Trommelansicht: die Spur einer Zeilenkoordinate, die Koordinate einer Spur und ihr Name. */
    zeileSpur: v => zeilenListe?.[zeilenListe.length - 1 - v]?.trackId ?? null,
    zeileVon: trackId => zeileNach.get(trackId),
    zeileName: v => zeilenListe?.[zeilenListe.length - 1 - v]?.name ?? null,
    geraetArt: trackId => geraete.get(trackId) ?? null,
    auswahl: () => [...auswahlMenge],
    /** Die Auswahl als Menge (nur lesen) und ihr Anker. */
    auswahlMenge: () => auswahlMenge,
    anker: () => anker,
    /** Zählt jede gesetzte Auswahl: Wer Felder aus ihr füllt, rechnet nur nach einer Änderung neu. */
    auswahlVersion: () => auswahlVersion,
    setzeAuswahl(ids, neuAnker = undefined) {
      auswahlVersion++;
      auswahlMenge.clear();
      for (const id of ids) if (index.nachId.has(id)) auswahlMenge.add(id);
      anker = neuAnker !== undefined && auswahlMenge.has(neuAnker) ? neuAnker
        : auswahlMenge.has(anker) ? anker : auswahlMenge.values().next().value ?? null;
      plane();
    },
    /** `{weg, setzen}`, eine Funktion, die es liefert, oder `null`. */
    vorschau(a) { vorschau = a ?? null; plane(); },
    index: () => index,
    quelle: () => q,
    note(id) { const o = index.nachId.get(id); return o ? index.spuren.get(o.spur).noten[o.i] : null; },
    /** Die Silbe, die eine Note (oder eine Stelle `{trackId, start}`) auf ihrer Spur singt, ab 1; 0, wenn das Gerät entscheidet. */
    silbe: n => { const reihe = silben.get(n?.trackId); return reihe ? silbeVon(n, reihe) : 0; },
    punkt,
    treffer(x, y) {
      if (!sichtPflegen()) return {art: 'aussen'};
      return treffer(index, sicht, rahmen(), x, y, spurenAktiv(), auswahlMenge);
    },
    rasterTicks: () => aktuellesRaster(),
    pxJeTick: () => (sicht ? pxJeTick(sicht, rahmen().ppq) : 0),
    rollbereich,
    /** Bringt `tick` ins Bild, mit `anteil` der Breite Vorlauf; ohne Änderung, wenn er schon sichtbar ist. */
    zeigeTick(tick, anteil = 0.1) {
      if (!sichtPflegen() || !Number.isFinite(tick)) return false;
      const r = rahmen(), px = pxJeTick(sicht, r.ppq), x = (tick - sicht.tick) * px;
      if (x >= 0 && x <= sicht.breite - Math.min(24, sicht.breite / 4)) return false;
      const neu = klemmeSicht({...sicht, tick: tick - anteil * sicht.breite / px}, r);
      if (Math.abs(neu.tick - sicht.tick) * px < 1) return false;
      sicht = neu; plane(); return true;
    },
    /** Zeigt `[t0, t1)` in der ganzen Breite und die Tonhöhe `ton` in der Mitte. */
    zeigeBereich(t0, t1, ton = null) {
      if (!sichtPflegen()) return false;
      const r = rahmen();
      sicht = klemmeSicht({...sicht, taktPx: sicht.breite / Math.max(1e-9, (t1 - t0) / (4 * r.ppq)), tick: t0}, r);
      sicht = klemmeSicht({...sicht, tick: t0}, r);
      if (ton !== null) { autoEin = false; sicht = klemmeSicht({...sicht, oben: ton + 0.5 + sicht.hoehe / sicht.zeilePx / 2}, r); }
      plane(); return true;
    },
    /** Das ganze Muster in der Breite und die eigenen Töne senkrecht eingepasst; ohne Fläche beim nächsten Messen. */
    einpassen() { sicht = null; laengeGezeigt = -1; oeffnen = false; mitte = tonMitte(); spanne = tonSpanne() ?? 'leer'; plane(); },
    /** Beim Öffnen eines Musters: ein kurzes ganz, ein langes mit acht Takten ab der ersten eigenen Note. */
    oeffnen() { sicht = null; laengeGezeigt = -1; oeffnen = true; mitte = tonMitte(); spanne = tonSpanne() ?? 'leer'; plane(); },
    /** Die Übersicht zum Einhängen über der Rolle. */
    uebersicht,
    /** Die Tonart, deren Töne heller hinterlegt sind; `null` keine. */
    setzeTonart(t) { hinterlegt = t ?? null; plane(); },
    tonart,
    /** Das Tonartschloss: Setzen und Ziehen rasten auf die Töne dieser Tonart (`null` aus); nie in der Trommelansicht. */
    setzeSchloss(t) { schloss = t?.leiter ? t : null; }, schloss: () => (zeilenListe ? null : schloss),
    /** Der Wert an der Hand: `hand('A2', 'Takt 3.2', clientX, clientY)`, ohne Text verschwindet er. */
    hand(zahl = null, text = '', clientX = 0, clientY = 0) {
      if (zahl === null) { if (!hand.hidden) hand.hidden = true; return; }
      if (handZahl.textContent !== zahl) handZahl.textContent = zahl;
      if (handText.textContent !== text) handText.textContent = text;
      const rand = wurzel.getBoundingClientRect(), x = clientX - rand.left, y = clientY - rand.top;
      const links = x > breite - 150;
      hand.style.transform = `translate(${Math.round(x + (links ? -14 : 14))}px, ${Math.round(Math.max(4, Math.min(hoehe - 44, y - 50)))}px)${links ? ' translateX(-100%)' : ''}`;
      if (hand.hidden) hand.hidden = false;
    },
    /** Waagerechter Ausschnitt von außen (Fahrtenbahn unter der Rolle). */
    setzeSicht(s) { if (sichtPflegen()) { sicht = klemmeSicht({...sicht, tick: s.tick, taktPx: s.taktPx}, rahmen()); plane(); } },
    /** Nur senkrecht: die Töne der Spur ganz ins Bild; waagerecht bleibt der Zoom. */
    tonEinpassen() { spanne = tonSpanne() ?? 'leer'; plane(); },
    /** Die Tonhöhe in der Mitte, sobald die Rolle eine Fläche hat. */
    zentriere(ton) { mitte = ton; autoEin = false; plane(); },
    fokus() { wurzel.focus({preventScroll: true}); },
    /** Für Proben und den Gestenteil. */
    sicht: () => (sicht ? {...sicht} : null),
    rahmen,
    zerstoere() {
      ab.abort(); beobachter.disconnect(); imBlick.weg(); themaWaechter.disconnect();
      if (geplant) cancelAnimationFrame(geplant);
      geplant = 0;
      wurzel.replaceChildren();
    },
  };
}
