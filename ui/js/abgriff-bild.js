/**
 * Die drei Zeichner des Live-Abgriffs: Spektrum, Schwingung, Stereobild. Jeder nimmt eine Leinwand und gibt `{ zeige(daten),
 * leere(), weg() }` zurück; die Daten kommen aus `abgriff.js`. `leere()` gehört vor eine andere Quelle: Kein Halter und keine
 * fallende Linie der vorigen bleibt stehen.
 */
import { groessenWaechter } from './dock-zug.js';
import { BAENDER, PAARE, PUNKTE, zeichneDanach, zeichneNichtMehr } from './abgriff.js';
import { KOERPER } from './satte-flaechen.js';
import { tonhoeheName } from './tonart.js';

/** Rückfall der Anzeige in dB je Sekunde und Haltezeit der Spitzen in Sekunden. */
const FALL_DB = 20, HALTEN_S = 1.5;
/** Über diesem Pegel ist es rot. */
const WARN_DB = -1;
/** Kommt so lange kein Bild, gilt Stille. */
const STUMM_NACH_MS = 400;
/** Abstand der Bilder, solange nur noch etwas zurückfällt. */
const NACHLAUF_MS = 40;

/** Ein Byte des Spektrums: 0 = −96 dBFS, 255 = 0 dBFS. */
const STUFEN_JE_DB = 255 / 96;
const stufe = (db) => (db + 96) * STUFEN_JE_DB;
/** Schwingung und Stereobild rechnen linear, ±127 = 0 dBFS. */
const WARN_WERT = 127 * 10 ** (WARN_DB / 20);
/** Ein Byte ihrer Felder in wahrer Höhe: mal die Spitze des Felds; was über 0 dBFS liegt, steht am Rand. */
const wahr = (byte, spitze) => Math.max(-127, Math.min(127, byte * spitze));

const HERTZ = [[50, '50'], [100, '100'], [200, '200'], [500, '500'], [1000, '1k'], [2000, '2k'], [5000, '5k'], [10000, '10k']];
const DEZIBEL = [[0, '0'], [-12, '−12'], [-24, '−24'], [-36, '−36'], [-48, '−48']];
/** Lage einer Frequenz auf der logarithmischen Achse von 20 Hz bis 20 kHz, 0 bis 1. */
const lageHz = (hz) => Math.log(hz / 20) / Math.log(1000);
const hzAn = (lage) => 20 * 1000 ** lage;
/** Was unter dem Zeiger steht: „128 Hz · C3 · −31 dB“; ohne Pegel nur Frequenz und Ton. */
export function stellenWort(lage, db = null) {
  const hz = hzAn(lage), zahl = hz < 1000 ? `${Math.round(hz)} Hz` : `${(hz / 1000).toFixed(hz < 10000 ? 2 : 1).replace('.', ',')} kHz`;
  const ton = Math.round(69 + 12 * Math.log2(hz / 440));
  return [zahl, ...(ton <= 127 ? [tonhoeheName(ton)] : []), ...(db === null ? [] : [`${db < 0 ? '−' : ''}${Math.abs(Math.round(db))} dB`])].join(' · ');
}

// ── Farben ─────────────────────────────────────────────────────────────────

const themaHoerer = new Set();
let themaWache = null;
function beiThemenwechsel(fn) {
  themaHoerer.add(fn);
  if (!themaWache) {
    themaWache = new MutationObserver(() => { for (const h of themaHoerer) h(); });
    themaWache.observe(document.documentElement, { attributes: true, attributeFilter: ['data-thema'] });
  }
  return () => {
    themaHoerer.delete(fn);
    if (!themaHoerer.size) { themaWache?.disconnect(); themaWache = null; }
  };
}

let messpunkt = null;
/** Leuchtdichte einer CSS-Farbe nach WCAG, über einen Bildpunkt gemessen (auch `color-mix()` und `oklch()`). */
function leuchtdichte(farbe) {
  messpunkt ??= Object.assign(document.createElement('canvas'), { width: 1, height: 1 }).getContext('2d', { willReadFrequently: true });
  messpunkt.fillStyle = farbe;
  messpunkt.fillRect(0, 0, 1, 1);
  const [r, g, b] = messpunkt.getImageData(0, 0, 1, 1).data;
  const linear = (w) => (w <= 10 ? w / 3294.6 : ((w / 255 + 0.055) / 1.055) ** 2.4);
  return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
}
function kontrast(a, b) {
  const [x, y] = [leuchtdichte(a), leuchtdichte(b)];
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}

/**
 * Die Farben aus dem berechneten Stil der Leinwand. Im hellen Erscheinungsbild bleibt das Display dunkel, die Schrift der
 * Seite wird aber dunkel: Trägt `--schrift` auf `--display` nicht, gelten dieselben Rollen aus den Displayfarben
 * (`--wf-*`, vom Thema entkoppelt).
 */
function leseFarben(canvas) {
  const stil = getComputedStyle(canvas);
  const lies = (name, sonst) => stil.getPropertyValue(name).trim() || sonst;
  const f = {
    grund: lies('--display', '#020306'), linie: lies('--schrift', '#eae6dd'), halter: lies('--gedaempft', '#a2a1af'),
    raster: lies('--rand', '#33313f'), rot: lies('--display-schlecht', lies('--schlecht', '#fd5e5d')), zahl: lies('--zahl', 'sans-serif'),
  };
  if (kontrast(f.linie, f.grund) < 4.5) {
    f.linie = lies('--wf-schrift', '#eae6dd');
    f.halter = lies('--wf-gedaempft', '#a2a1af');
    // Halb in den Grund gemischt: so leise wie die Haarlinie `--rand` auf dem dunklen Display.
    f.raster = `color-mix(in srgb, ${lies('--wf-rand', '#33313f')} 50%, ${f.grund})`;
  }
  return f;
}

// ── Leinwand ───────────────────────────────────────────────────────────────

/**
 * Das Gerüst eines Zeichners. `teile.gitter(ctx, m, f)` malt den stehenden Teil, `teile.male(ctx, m, f, bild, dt)` den
 * bewegten (`bild` ist `null` bei Stille) und sagt, ob danach noch etwas zurückfällt, `teile.leere()` vergisst alles, was von
 * früheren Bildern noch steht. `m`: Maße in Gerätepixeln —
 * `x`, `y`, `b`, `h` der Zeichenfläche, `strich` für 1 px, `dpr`, `zahlen`.
 */
function zeichner(canvas, { zahlen, rand }, teile) {
  const ctx = canvas.getContext('2d', { alpha: false });
  const gitter = document.createElement('canvas');
  const gctx = gitter.getContext('2d', { alpha: false });
  // Gelesen erst mit der ersten Größe: Dann hat der Browser die Seite gesetzt.
  let farben = null, m = null;
  let bild = null, bildBei = 0, gemaltBei = 0, nachlauf = 0, ruht = false;

  function gitterNeu() {
    if (!m) return;
    farben ??= leseFarben(canvas);
    gitter.width = canvas.width;
    gitter.height = canvas.height;
    gctx.fillStyle = farben.grund;
    gctx.fillRect(0, 0, gitter.width, gitter.height);
    ctx.font = gctx.font = `${Math.round(11 * m.dpr)}px ${farben.zahl}`;
    teile.gitter(gctx, m, farben);
    ruht = false;
    plane();
  }
  function plane() { if (m) zeichneDanach(male); }
  function male(jetzt) {
    clearTimeout(nachlauf);
    if (!m) return;
    const dt = Math.max(0, (jetzt - gemaltBei) / 1000);
    gemaltBei = jetzt;
    if (jetzt - bildBei > STUMM_NACH_MS) bild = null;
    ctx.drawImage(gitter, 0, 0);
    ctx.lineWidth = m.dpr;
    ctx.lineJoin = 'bevel';
    const bewegt = teile.male(ctx, m, farben, bild, dt);
    ruht = !bewegt && !bild;
    if (!ruht) nachlauf = setTimeout(plane, bild ? STUMM_NACH_MS + NACHLAUF_MS : NACHLAUF_MS);
  }

  const groesse = groessenWaechter((eintraege) => {
    const e = eintraege.at(-1), dpr = window.devicePixelRatio || 1;
    const geraet = e.devicePixelContentBoxSize?.[0];
    const b = geraet ? geraet.inlineSize : Math.round(e.contentRect.width * dpr);
    const h = geraet ? geraet.blockSize : Math.round(e.contentRect.height * dpr);
    if (b < 2 || h < 2) { m = null; return; }
    if (m && canvas.width === b && canvas.height === h && m.dpr === dpr) return;
    canvas.width = b;
    canvas.height = h;
    // Zu klein für lesbare Zahlen: Das Bild bekommt den Platz.
    const mitZahlen = zahlen && b / dpr >= 150 && h / dpr >= 70;
    const [oben, rechts, unten, links] = (mitZahlen ? rand : [0, 0, 0, 0]).map((w) => Math.round(w * dpr));
    m = { x: links, y: oben, b: b - links - rechts, h: h - oben - unten, strich: Math.max(1, Math.round(dpr)), dpr, zahlen: mitZahlen };
    gitterNeu();
  });
  try { groesse.observe(canvas, { box: 'device-pixel-content-box' }); } catch { groesse.observe(canvas); }
  const themaAus = beiThemenwechsel(() => { farben = null; gitterNeu(); });

  return {
    /** Nimmt ein Bild aus `abonniere`. Darf ohne `this` gerufen werden. */
    zeige(daten) {
      bild = daten?.da ? daten : null;
      bildBei = performance.now();
      if (bild || !ruht) plane();
    },
    leere() {
      bild = null;
      teile.leere();
      ruht = false;
      plane();
    },
    /** Noch einmal malen, ohne neues Bild. */
    neu: plane,
    weg() {
      zeichneNichtMehr(male);
      clearTimeout(nachlauf);
      groesse.disconnect();
      themaAus();
      m = null;
      bild = null;
    },
  };
}

/** Eine Rasterlinie auf ganzen Gerätepixeln. */
const waagerecht = (ctx, m, y) => ctx.fillRect(m.x, Math.min(Math.round(y), m.y + m.h - m.strich), m.b, m.strich);
const senkrecht = (ctx, m, x) => ctx.fillRect(Math.min(Math.round(x), m.x + m.b - m.strich), m.y, m.strich, m.h);

// ── Spektrum ───────────────────────────────────────────────────────────────

/**
 * Das Spektrum: 160 logarithmische Bänder von 20 Hz bis 20 kHz als Linie über ihrer Fläche, darüber blass der Spitzenhalter. Unter
 * dem Zeiger stehen Frequenz, Ton und Pegel.
 *
 * Optionen: `zahlen` (Vorgabe an; unter 150 × 70 px von selbst aus), `bodenDb` (unteres Ende der Anzeige, Vorgabe −84,
 * tiefstens −96).
 */
export function spektrum(canvas, { zahlen = true, bodenDb = -84 } = {}) {
  const boden = Math.max(0, stufe(Math.min(bodenDb, -12))), warn = stufe(WARN_DB);
  const anzeige = new Float32Array(BAENDER), halter = new Float32Array(BAENDER), rest = new Float32Array(BAENDER);
  const y = (m, v) => m.y + m.h * Math.min(1, (255 - v) / (255 - boden));

  /** Der Linienzug über alle Bänder; Strecken, die ganz unter `ab` liegen, bleiben weg. */
  function zug(ctx, m, werte, farbe, ab) {
    const schritt = m.b / BAENDER;
    let offen = false;
    ctx.strokeStyle = farbe;
    ctx.beginPath();
    for (let i = 1; i < BAENDER; i++) {
      if (werte[i - 1] <= ab && werte[i] <= ab) { offen = false; continue; }
      if (!offen) ctx.moveTo(m.x + (i - 0.5) * schritt, y(m, werte[i - 1]));
      ctx.lineTo(m.x + (i + 0.5) * schritt, y(m, werte[i]));
      offen = true;
    }
    ctx.stroke();
  }
  /** Die Fläche unter der Linie, so kräftig wie die Körper daneben: So liest man Masse, nicht nur einen Umriss. */
  function flaeche(ctx, m, werte, farbe) {
    const schritt = m.b / BAENDER, unten = m.y + m.h;
    ctx.beginPath();
    ctx.moveTo(m.x + 0.5 * schritt, unten);
    for (let i = 0; i < BAENDER; i++) ctx.lineTo(m.x + (i + 0.5) * schritt, y(m, werte[i]));
    ctx.lineTo(m.x + (BAENDER - 0.5) * schritt, unten);
    ctx.closePath();
    ctx.globalAlpha = KOERPER; ctx.fillStyle = farbe; ctx.fill(); ctx.globalAlpha = 1;
  }
  let zeigerX = null;
  function stelle(ctx, m, f) {
    const lage = (zeigerX * m.dpr - m.x) / m.b;
    if (!(lage >= 0 && lage <= 1)) return;
    const x = m.x + lage * m.b, wert = anzeige[Math.min(BAENDER - 1, Math.floor(lage * BAENDER))], text = stellenWort(lage, wert > boden ? wert / STUFEN_JE_DB - 96 : null);
    ctx.fillStyle = f.halter; ctx.globalAlpha = 0.7; senkrecht(ctx, m, x); ctx.globalAlpha = 1;
    const breit = ctx.measureText(text).width, luft = 5 * m.dpr, rechts = x + luft + breit < m.x + m.b;
    ctx.fillStyle = f.grund; ctx.globalAlpha = 0.72; ctx.fillRect(rechts ? x + m.strich : x - 2 * luft - breit, m.y, breit + 2 * luft, 15 * m.dpr); ctx.globalAlpha = 1;
    ctx.fillStyle = f.linie; ctx.textBaseline = 'alphabetic'; ctx.textAlign = 'left';
    ctx.fillText(text, rechts ? x + luft : x - luft - breit, m.y + 11 * m.dpr);
  }

  const z = zeichner(canvas, { zahlen, rand: [7, 6, 15, 26] }, {
    leere() { anzeige.fill(0); halter.fill(0); },
    gitter(ctx, m, f) {
      ctx.fillStyle = f.raster;
      for (const [hz] of HERTZ) senkrecht(ctx, m, m.x + lageHz(hz) * m.b);
      for (const [db] of DEZIBEL) if (stufe(db) > boden) waagerecht(ctx, m, y(m, stufe(db)));
      if (!m.zahlen) return;
      ctx.fillStyle = f.halter;
      ctx.textBaseline = 'middle';
      ctx.textAlign = 'right';
      for (const [db, text] of DEZIBEL) if (stufe(db) > boden) ctx.fillText(text, m.x - 5 * m.dpr, y(m, stufe(db)));
      ctx.textBaseline = 'alphabetic';
      ctx.textAlign = 'center';
      // Von rechts her, damit bei Enge die tiefen Zahlen fehlen und nicht zwei übereinander stehen.
      let frei = Infinity;
      for (const [hz, text] of [...HERTZ].reverse()) {
        const x = m.x + lageHz(hz) * m.b, halb = ctx.measureText(text).width / 2;
        if (x + halb > frei || x - halb < m.x) continue;
        ctx.fillText(text, x, m.y + m.h + 12 * m.dpr);
        frei = x - halb - 5 * m.dpr;
      }
    },
    male(ctx, m, f, bild, dt) {
      const fall = FALL_DB * STUFEN_JE_DB * dt, werte = bild?.spektrum;
      let bewegt = false, rot = false;
      for (let i = 0; i < BAENDER; i++) {
        const a = Math.max(werte ? werte[i] : 0, anzeige[i] - fall, 0);
        anzeige[i] = a;
        if (a >= halter[i]) { halter[i] = a; rest[i] = HALTEN_S; }
        else if ((rest[i] -= dt) <= 0) halter[i] = Math.max(a, halter[i] - fall);
        if (halter[i] > boden) bewegt = true;
        if (a > warn) rot = true;
      }
      if (bewegt) {
        flaeche(ctx, m, anzeige, f.linie);
        ctx.globalAlpha = 0.5; zug(ctx, m, halter, f.halter, boden); ctx.globalAlpha = 1;
        zug(ctx, m, anzeige, f.linie, boden);
        if (rot) zug(ctx, m, anzeige, f.rot, warn);
      }
      if (zeigerX !== null && m.zahlen) stelle(ctx, m, f);
      return bewegt;
    },
  });
  canvas.addEventListener('pointermove', (e) => { zeigerX = e.offsetX; z.neu(); });
  canvas.addEventListener('pointerleave', () => { zeigerX = null; z.neu(); });
  return z;
}

// ── Schwingung ─────────────────────────────────────────────────────────────

/**
 * Die Schwingung der Mittensumme, von der Engine auf einen steigenden Nulldurchgang gestellt, in unveränderter
 * Verstärkung (Rand = 0 dBFS). Die zwei feinen Linien halten die Spitze.
 */
export function schwingung(canvas, { zahlen = true } = {}) {
  const werte = new Float32Array(PUNKTE);
  let halt = 0, rest = 0;
  const y = (m, v) => m.y + (m.h - m.strich) * (0.5 - v / 254) + m.strich / 2;

  function zug(ctx, m, farbe, ab) {
    const schritt = m.b / (PUNKTE - 1);
    let offen = false;
    ctx.strokeStyle = farbe;
    ctx.beginPath();
    for (let i = 1; i < PUNKTE; i++) {
      if (Math.abs(werte[i - 1]) < ab && Math.abs(werte[i]) < ab) { offen = false; continue; }
      if (!offen) ctx.moveTo(m.x + (i - 1) * schritt, y(m, werte[i - 1]));
      ctx.lineTo(m.x + i * schritt, y(m, werte[i]));
      offen = true;
    }
    ctx.stroke();
  }

  return zeichner(canvas, { zahlen, rand: [7, 6, 7, 26] }, {
    leere() { halt = 0; },
    gitter(ctx, m, f) {
      const zwoelf = 127 * 10 ** (-12 / 20);
      ctx.fillStyle = f.raster;
      for (const v of [127, zwoelf, 0, -zwoelf, -127]) waagerecht(ctx, m, y(m, v) - m.strich / 2);
      if (!m.zahlen) return;
      ctx.fillStyle = f.halter;
      ctx.textBaseline = 'middle';
      ctx.textAlign = 'right';
      for (const [v, text] of [[127, '0'], [zwoelf, '−12'], [-zwoelf, '−12'], [-127, '0']]) ctx.fillText(text, m.x - 5 * m.dpr, y(m, v));
    },
    male(ctx, m, f, bild, dt) {
      let spitze = 0;
      if (bild) for (let i = 0; i < PUNKTE; i++) {
        werte[i] = wahr(bild.welle[i], bild.welleSpitze);
        spitze = Math.max(spitze, Math.abs(werte[i]));
      }
      if (spitze >= halt) { halt = spitze; rest = HALTEN_S; } else if ((rest -= dt) <= 0) halt = Math.max(spitze, halt * 10 ** (-FALL_DB * dt / 20));
      if (halt >= 1) {
        ctx.fillStyle = f.halter;
        waagerecht(ctx, m, y(m, halt) - m.strich / 2);
        waagerecht(ctx, m, y(m, -halt) - m.strich / 2);
      }
      if (spitze) {
        zug(ctx, m, f.linie, 0);
        if (spitze > WARN_WERT) zug(ctx, m, f.rot, WARN_WERT);
      }
      return halt >= 1;
    },
  });
}

// ── Stereobild ─────────────────────────────────────────────────────────────

/**
 * Das Stereobild: jedes Paar ein Punkt, Mono senkrecht, nur links nach links oben, Gegenphase waagerecht. Das Bild davor
 * bleibt gedämpft stehen.
 *
 * Der Abstand vom Mittelpunkt ist die Wurzel des Pegels, damit eine leise Spur nicht im Mittelpunkt verschwindet; die
 * Richtung bleibt.
 */
export function stereobild(canvas, { zahlen = true } = {}) {
  let davor = null, davorSpitze = 0;

  function mitte(m) { return { cx: m.x + m.b / 2, cy: m.y + m.h / 2, r: Math.min(m.b, m.h) / 2 - m.strich }; }
  /** Punkte mit einem Pegel über `ab`, bis `bis`. Ein Paar mit dem Pegel `a` liegt auf der Raute mit dem Halbmesser √a. */
  function wolke(ctx, m, paare, spitze, farbe, ab, bis) {
    const { cx, cy, r } = mitte(m), p = Math.max(2, Math.round(1.5 * m.dpr)), halb = p / 2;
    let leer = true;
    ctx.beginPath();
    for (let i = 0; i < 2 * PAARE; i += 2) {
      const l = wahr(paare[i], spitze), n = wahr(paare[i + 1], spitze), a = Math.max(Math.abs(l), Math.abs(n));
      if (a <= ab || a > bis) continue;
      const k = r / (254 * Math.sqrt(a / 127));
      ctx.rect(Math.round(cx + (n - l) * k - halb), Math.round(cy - (n + l) * k - halb), p, p);
      leer = false;
    }
    if (leer) return;
    ctx.fillStyle = farbe;
    ctx.fill();
  }

  return zeichner(canvas, { zahlen, rand: [2, 2, 2, 2] }, {
    leere() { davor = null; },
    gitter(ctx, m, f) {
      const { cx, cy, r } = mitte(m);
      ctx.strokeStyle = f.raster;
      ctx.lineWidth = m.strich;
      ctx.beginPath();
      for (const db of [0, -12, -24]) {
        const s = r * 10 ** (db / 40);
        ctx.moveTo(cx, cy - s); ctx.lineTo(cx + s, cy); ctx.lineTo(cx, cy + s); ctx.lineTo(cx - s, cy); ctx.closePath();
      }
      ctx.stroke();
      ctx.fillStyle = f.raster;
      ctx.fillRect(Math.round(cx - m.strich / 2), Math.round(cy - r), m.strich, Math.round(2 * r));
      ctx.fillRect(Math.round(cx - r), Math.round(cy - m.strich / 2), Math.round(2 * r), m.strich);
      if (!m.zahlen) return;
      ctx.fillStyle = f.halter;
      ctx.textBaseline = 'middle';
      ctx.textAlign = 'center';
      const s = r / 2 + 9 * m.dpr;
      ctx.fillText('L', cx - s, cy - s);
      ctx.fillText('R', cx + s, cy - s);
    },
    male(ctx, m, f, bild) {
      const paare = bild?.paare ?? null;
      if (davor && davor !== paare) wolke(ctx, m, davor, davorSpitze, f.halter, 0, 128);
      if (paare) {
        wolke(ctx, m, paare, bild.paareSpitze, f.linie, 0, WARN_WERT);
        wolke(ctx, m, paare, bild.paareSpitze, f.rot, WARN_WERT, 128);
      }
      const bewegt = davor !== null;
      davor = paare;
      davorSpitze = bild?.paareSpitze ?? 0;
      return bewegt;
    },
  });
}
