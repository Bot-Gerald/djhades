// Die Bilder von Phlegethon: Jede Reglergruppe zeigt, was sie mit der Welle tut.
//
//   wellentafel    die ganze Tafel als gestaffelte Linien, vorn die erste Form, hinten die letzte; die gewählte Form liegt hell
//                  darüber, bei Tafel A schon verbogen. Senkrecht ziehen wandert durch die Tafel, waagerecht biegt.
//   wellenchor     jede Stimme des Einklangs als Faden: unten steht sie auf ihrer Verstimmung, oben an ihrem Ort
//   wellenboden    Unterton unter der Schwingung von A, daneben das Rauschen
//   wellenfilter   Leiterfilter in dB, dünn die Öffnung durch die Bewegung
//   wellenfilter2  Kamm oder Vokal in dB, bei gespieltem C3
//   wellenlfo      die Schwingung über einen Takt (langsame über zwei oder vier), so hoch wie ihre Wirkung
//   wellenspiel    Gleiten und Anschlag
import { FILTER_DB_OBEN, FILTER_DB_UNTEN } from './geraet-anzeige.js';
import { LFO_JE_TAKT, bildAnmelden, bildVon, bildWerkzeug as W, lfoSpanne, spanneWort, tempoRegler, zeichneFeder } from './geraet-modulbild.js';
import { hzZuX, klemme, xZuHz } from './geraet-klangbild.js';

const { OBEN, UNTEN, balken, zug, haar, senkrecht, waagerecht, schrift, punkt, jetztPunkt, beruehrt, rgba, ort, tonleiste, ueberLeiste, vorstufe } = W;
const TAU = 2 * Math.PI;
const frac = (v) => v - Math.floor(v);
const glatt = (x) => { const u = klemme(x, 0, 1); return u * u * (3 - 2 * u); };

// ── Die Tafeln ──────────────────────────────────────────────────────────────────────────────────────────────────
export const FORMEN = 32;
/** Punkte je Umlauf im Bild; bis zu so vielen Obertönen zeigt es eine Form. */
export const PUNKTE = 256;
const BILD_OBERTOENE = 64, REIHE = 512, ZEIT = 2048;

/** FFT an Ort und Stelle, Länge eine Zweierpotenz (Vorwärtsrichtung). */
function fft(re, im) {
  const n = re.length;
  for (let i = 1, j = 0; i < n; i += 1) {
    let bit = n >> 1;
    for (; j & bit; bit >>= 1) j ^= bit;
    j ^= bit;
    if (i < j) { [re[i], re[j]] = [re[j], re[i]]; [im[i], im[j]] = [im[j], im[i]]; }
  }
  for (let l = 2; l <= n; l <<= 1) {
    const h = l >> 1, w = -TAU / l;
    for (let k = 0; k < h; k += 1) {
      const c = Math.cos(w * k), s = Math.sin(w * k);
      for (let i = k; i < n; i += l) {
        const a = re[i + h] * c - im[i + h] * s, b = re[i + h] * s + im[i + h] * c;
        re[i + h] = re[i] - a; im[i + h] = im[i] - b;
        re[i] += a; im[i] += b;
      }
    }
  }
}
/** Eine Reihe `[Kosinusanteile, Sinusanteile]` (Platz 0 ist der Grundton) in die Zeit, `n` Punkte je Umlauf. */
function inZeit([a, b], n, gewicht = () => 1, bis = REIHE) {
  const re = new Float64Array(n), im = new Float64Array(n);
  for (let k = 1; k <= Math.min(bis, a.length, n / 2 - 1); k += 1) {
    const g = 0.5 * gewicht(k);
    re[k] += g * a[k - 1]; im[k] += g * b[k - 1];
    re[n - k] += g * a[k - 1]; im[n - k] -= g * b[k - 1];
  }
  fft(re, im);
  return re;
}
/** Die Reihe einer Funktion der Zeit (`t` im Bogenmaß), ohne Gleichanteil. */
function ausZeit(f) {
  const re = Float64Array.from({ length: ZEIT }, (_, i) => f(TAU * i / ZEIT)), im = new Float64Array(ZEIT);
  fft(re, im);
  return [Float64Array.from({ length: REIHE }, (_, k) => 2 * re[k + 1] / ZEIT), Float64Array.from({ length: REIHE }, (_, k) => -2 * im[k + 1] / ZEIT)];
}
const sinusreihe = (f) => [new Float64Array(REIHE), Float64Array.from({ length: REIHE }, (_, k) => f(k + 1))];

/** Die vier Resonanzen der Vokale U, O, A, E und I in Hertz (bei 110 Hz Grundton) und ihre Pegel. */
export const VOKALE = Object.freeze([
  [310, 870, 2250, 3300], [480, 860, 2410, 3400], [740, 1180, 2600, 3600], [500, 1880, 2550, 3650], [280, 2290, 3010, 3800],
]);
export const VOKAL_PEGEL = Object.freeze([
  [1, 0.35, 0.06, 0.03], [1, 0.55, 0.08, 0.04], [1, 0.75, 0.25, 0.1], [1, 0.55, 0.4, 0.15], [1, 0.35, 0.45, 0.25],
]);
const ZUEGE = [1, 3, 2, 4, 6, 8, 10, 12, 16];
const ORGEL = [
  [8, 0, 0, 0, 0, 0, 0, 0, 0], [8, 0, 8, 0, 0, 0, 0, 0, 0], [8, 8, 8, 0, 0, 0, 0, 0, 0], [6, 0, 8, 6, 0, 3, 0, 0, 0],
  [8, 3, 8, 5, 3, 2, 4, 5, 8], [0, 0, 8, 8, 8, 8, 0, 0, 0], [8, 0, 0, 0, 0, 0, 0, 6, 8], [8, 8, 8, 8, 8, 8, 8, 8, 8],
];
const GLAS = [5, 11, 18, 27, 37, 49, 63];

const glocke = (k, r, w) => Math.exp(-(((k - r) / w) ** 2));
const koerper = (k, grundton, oktave) => (k === 1 ? grundton : k === 2 ? oktave : 0);
/** Zwischen den Zeilen einer Liste, weich von Zeile zu Zeile. */
function weg(liste, x) {
  const s = klemme(x, 0, 1) * (liste.length - 1), i = Math.min(Math.floor(s), liste.length - 2), u = glatt(s - i);
  return liste[i].map((a, j) => a + (liste[i + 1][j] - a) * u);
}
/** Eine feste Zufallszahl 0..1, dieselbe wie in der Engine. */
function los(s) {
  let x = (s + 0x9E3779B9) >>> 0;
  x = Math.imul(x ^ (x >>> 16), 0x85EBCA6B) >>> 0;
  x = Math.imul(x ^ (x >>> 13), 0xC2B2AE35) >>> 0;
  return ((x ^ (x >>> 16)) >>> 0) / 4294967296;
}
function grundform(i) {
  if (i < 10) { const r = Math.exp(-5 * 0.5 ** i); return sinusreihe((k) => r ** (k - 1) / k); }
  if (i <= 20) { const m = (i - 10) / 10; return sinusreihe((k) => (1 - m * (k % 2 ? -1 : 1)) / k); }
  const breite = 0.5 * 0.08 ** ((i - 20) / 11);
  return [Float64Array.from({ length: REIHE }, (_, j) => Math.sin(TAU * (j + 1) * breite) / (j + 1)),
    Float64Array.from({ length: REIHE }, (_, j) => (1 - Math.cos(TAU * (j + 1) * breite)) / (j + 1))];
}
/** Form `i` der Tafel als Reihe, vor dem Angleichen der Lautheit. */
function reihe(tafel, i) {
  const x = i / (FORMEN - 1);
  switch (tafel) {
    case 0: return grundform(i);
    case 1: {
      const r = 1.3 * 26 ** x;
      return sinusreihe((k) => { const v = k / r; return 1 / (Math.sqrt((1 - v * v) ** 2 + (v / 5) ** 2) * Math.sqrt(1 + 0.4 * v * v) * k); });
    }
    case 2: {
      const f = weg(VOKALE.map((z) => z.map(Math.log)), x).map(Math.exp), g = weg(VOKAL_PEGEL, x);
      return sinusreihe((k) => (0.02 + f.reduce((s, hz, j) => s + g[j] / (1 + ((110 * k - hz) / (60 + 0.05 * hz)) ** 2), 0)) / k ** 0.3 + koerper(k, 0.45, 0.2));
    }
    case 3: {
      const r = 1.5 * 9 ** x;
      return sinusreihe((k) => glocke(k, r, 0.8 + 0.11 * r) + 0.55 * glocke(k, 2.63 * r, 0.9 + 0.13 * r) + 0.25 * glocke(k, 4.4 * r, 1 + 0.16 * r) + koerper(k, 0.75, 0.25));
    }
    case 4: {
      const p = sinusreihe(() => 0);
      weg(ORGEL, x).forEach((g, j) => { p[1][ZUEGE[j] - 1] += g / 8; });
      return p;
    }
    case 5: {
      const p = sinusreihe(() => 0), b = p[1];
      b[0] = 1; b[1] = 0.35 * (1 - x); b[2] = 0.2 * glatt(2 * x);
      GLAS.forEach((h, j) => {
        const g = (j < 3 ? 0.9 : 0.7) * Math.exp(-((3.2 * (x - j / 7)) ** 2)) + 0.22 * glatt(1.6 * x - 0.12 * (j + 1));
        b[h - 1] += g; b[h] += 0.45 * g * x; b[h - 2] += 0.3 * g * x;
      });
      return p;
    }
    case 6: { const q = 0.5 * 0.09 ** x; return sinusreihe((k) => Math.sin(Math.PI * k * q) / k ** (1.7 - 0.55 * x)); }
    case 7: { const a = 2.4 * glatt(2 * x), b = 2.6 * glatt(2 * x - 1); return ausZeit((t) => Math.sin(t + a * Math.sin(t) + b * Math.sin(4 * t))); }
    case 8: { const g = 1.1 * 11 ** x; return ausZeit((t) => Math.sin(g * Math.sin(t) + 0.6 * x)); }
    case 9: {
      const r = 1.6 * 9 ** x, vor = inZeit(sinusreihe((k) => (k > 64 ? 0 : 0.62 / k + (0.55 + 0.25 * x) * glocke(k, r, 0.7 + 0.1 * r))), ZEIT);
      return ausZeit((t) => Math.tanh((1.4 + 1.6 * x) * vor[Math.round(t * ZEIT / TAU)]));
    }
    case 10: {
      const n = 32 * (3 / 32) ** x;
      return ausZeit((t) => { const q = (Math.floor((t / TAU + 0.5 / ZEIT) * n) + 0.5) / n; return Math.sin(TAU * q) + 0.8 * (0.5 - q); });
    }
    default: {
      const a = new Float64Array(REIHE), b = new Float64Array(REIHE);
      b[0] = 1;
      for (let k = 2; k <= REIHE; k += 1) {
        const s = 3 * (k - 1), w = 0.5 + 0.5 * Math.sin(TAU * ((0.5 + 2 * los(s + 1)) * x + los(s + 2))), laut = (0.08 + 0.92 * w * w) / k ** 0.85, p = TAU * los(s + 3);
        a[k - 1] = laut * Math.sin(p); b[k - 1] = laut * Math.cos(p);
      }
      return [a, b];
    }
  }
}
const tafeln = new Map();
/**
 * Die 32 Formen einer Tafel, je `PUNKTE` Werte eines Umlaufs, so laut wie in der Engine (Effektivwert 0,5, höchstens 1,4). Gezeigt
 * werden 64 Obertöne, zum Rand hin sanft auslaufend.
 */
export function wellentafel(tafel) {
  const nr = klemme(Math.round(tafel) || 0, 0, 11);
  if (!tafeln.has(nr)) {
    tafeln.set(nr, Array.from({ length: FORMEN }, (_, i) => {
      const p = reihe(nr, i);
      const effektiv = Math.sqrt(p[0].reduce((s, a, k) => s + a * a + p[1][k] ** 2, 0) / 2);
      const spitze = inZeit(p, ZEIT).reduce((m, w) => Math.max(m, Math.abs(w)), 0);
      const g = Math.min(0.5 / effektiv, 1.4 / spitze);
      return Float32Array.from(inZeit(p, PUNKTE, (k) => g * Math.sin(Math.PI * k / (BILD_OBERTOENE + 1)) / (Math.PI * k / (BILD_OBERTOENE + 1)), BILD_OBERTOENE));
    }));
  }
  return tafeln.get(nr);
}
/** Die Form an der Lage `lage` (0..1), gelesen an der Phase `phase(φ)`; `n` Werte. */
export function wellentafelPunkte(tafel, lage, phase = (p) => p, n = PUNKTE) {
  const t = wellentafel(tafel), s = klemme(lage, 0, 1) * (FORMEN - 1), i = Math.min(Math.floor(s), FORMEN - 2), u = s - i;
  return Float32Array.from({ length: n + 1 }, (_, j) => {
    const q = frac(phase(j / n)) * PUNKTE, a = Math.floor(q) % PUNKTE, b = (a + 1) % PUNKTE, v = q - Math.floor(q);
    const lies = (f) => f[a] + (f[b] - f[a]) * v;
    return lies(t[i]) * (1 - u) + lies(t[i + 1]) * u;
  });
}

/** Die Biegung der Phase wie in `phlegethon.rs`: `art` 0 aus, 1 biegen, 2 synchron, 3 spiegeln, 4 FM; `b(φ)`: die Welle von B. */
export function biegung(art, w, b = null) {
  const p = klemme(w, -1, 1), v = Math.sign(p), a = Math.abs(p);
  if (art === 1) {
    const s = 0.85 * a;
    return (x) => x + v * s / Math.PI * Math.sin(TAU * x) + 0.75 * s * s / TAU * Math.sin(2 * TAU * x) + v * 0.4 * s ** 3 / (3 * Math.PI) * Math.sin(3 * TAU * x);
  }
  if (art === 2) { const r = 2 ** (3 * a); return (x) => (x >= 1 ? 1 : x) * r; }
  if (art === 3) return (x) => x + 0.75 * p * (1 - Math.cos(TAU * x));
  if (art === 4 && b) return (x) => x + 0.6 * p * a * b(x);
  return (x) => x;
}
/** Die Welle von B, wie A sie bei der FM liest. */
const wellevonB = (z) => {
  const p = wellentafelPunkte(z.wert('phlegethon.table2'), z.wert('phlegethon.position2')), takt = 2 ** (z.wert('phlegethon.osc2Semitones') / 12);
  return (x) => p[Math.floor(frac(x * takt) * PUNKTE)];
};
const biegungVon = (z) => { const art = Math.round(z.wert('phlegethon.warpMode')); return biegung(art, z.wert('phlegethon.warp'), art === 4 ? wellevonB(z) : null); };

// ── Bild: Wellentafel ───────────────────────────────────────────────────────────────────────────────────────────
/** Wo die Form in der Tiefe `t` (0 vorn, 1 hinten) liegt: linker und rechter Rand, Mittellinie, halbe Höhe. */
const staffel = (t) => ({ l: 0.035 + 0.21 * t, r: 0.755 + 0.21 * t, m: 0.2 + 0.565 * t, h: 0.115 - 0.02 * t });
const linie = (werte, t) => { const s = staffel(t), n = werte.length - 1; return Array.from(werte, (v, i) => ({ x: s.l + (s.r - s.l) * i / n, y: s.m + s.h * v })); };
/**
 * Was Bewegung, LFOs und Anschlag gerade tun, aus der Engine (`innen.rs`): der Schub auf die Lage beider Tafeln, die Biegung
 * und die Lage des zweiten Filters. `NaN`, solange nichts klingt.
 */
const jetztVon = (z) => { const [schub, biegt, filter2] = (z.live.lebt && z.live.innen?.eigen) || [NaN, NaN, NaN]; return { schub, biegt, filter2 }; };
/** Bei Tafel B steht unter der Tafel eine Zeile: A und B nebeneinander, so laut und so dicht, wie Mischung und Intervall sie machen. */
const zeilenhoehe = (z) => Math.round(klemme(0.3 * z.h, 18, 44));
const tafelRaum = (z) => (z.r.mischung ? { ...z, h: z.h - zeilenhoehe(z) } : z);
function mischzeile(g, z) {
  const zeile = zeilenhoehe(z), mitte = z.h - UNTEN - (zeile - 5) / 2, hoch = (zeile - 5) / 2, mix = klemme(z.wert(z.r.mischung), 0, 1);
  const anA = beruehrt(z, z.r.mischung), an = anA || beruehrt(z, z.r.intervall), n = Math.max(120, Math.round(1.5 * z.b));
  // Gleiche Leistung (`phlegethon.rs`): A geht mit dem Kosinus, B kommt mit dem Sinus.
  for (const [laut, takt, farbe, a, dick] of [[Math.cos(mix * Math.PI / 2), 1, anA ? z.f.hell : z.f.licht, anA ? 0.6 : 0.36, 1],
    [Math.sin(mix * Math.PI / 2), 2 ** (z.wert(z.r.intervall) / 12), an ? z.f.hell : z.f.licht, 1, an ? 1.75 : 1.5]]) {
    g.beginPath();
    for (let i = 0; i <= n; i += 1) { const y = mitte - hoch * Math.max(laut, 0.06) * Math.sin(TAU * 3 * takt * i / n); if (i) g.lineTo(z.b * i / n, y); else g.moveTo(0, y); }
    g.strokeStyle = rgba(farbe, z.geist ? 0.3 : a);
    g.lineWidth = dick;
    g.lineJoin = 'round';
    g.stroke();
  }
}
const wellentafelBild = {
  raster(g, ganz) {
    const z = tafelRaum(ganz);
    if (z !== ganz) haar(g, 0, z.h + 1, z.b, z.h + 1, z.f.fein);
    // Der Boden der Tafel: vorn und hinten eine Linie, an den Seiten ihre Tiefe.
    const o = ort(z), v = staffel(0), h = staffel(1);
    g.strokeStyle = z.f.fein;
    g.lineWidth = 1;
    g.beginPath();
    g.moveTo(o.x(v.l), o.y(v.m)); g.lineTo(o.x(v.r), o.y(v.m)); g.lineTo(o.x(h.r), o.y(h.m)); g.lineTo(o.x(h.l), o.y(h.m)); g.closePath();
    g.stroke();
  },
  kurve(g, ganz) {
    if (ganz.r.mischung) mischzeile(g, ganz);
    const z = tafelRaum(ganz);
    const tafel = z.wert(z.r.tafel), lage = z.wert(z.r.lage), formen = wellentafel(tafel), hoch = (z.h - OBEN - UNTEN) * 0.565;
    const phase = z.r.biegt ? biegungVon(z) : undefined;
    const an = beruehrt(z, z.r.lage, z.r.tafel, ...(z.r.biegt ? ['phlegethon.warp', 'phlegethon.warpMode'] : []));
    if (!z.geist) {
      // So viele Linien, wie die Höhe trägt: Zwischen zweien bleiben gut vier Punkte.
      const zahl = klemme(Math.round(hoch / 4.6), 8, FORMEN), o = ort(z);
      for (let j = zahl - 1; j >= 0; j -= 1) {
        const t = j / (zahl - 1), form = formen[Math.round(t * (FORMEN - 1))], nah = Math.exp(-(((t - lage) / 0.13) ** 2));
        const p = linie(form, t), s = staffel(t), w = new Path2D();
        for (let i = 0; i < p.length; i += 2) (i ? w.lineTo(o.x(p[i].x), o.y(p[i].y)) : w.moveTo(o.x(p[i].x), o.y(p[i].y)));
        // Was dahinter liegt, verdeckt die Form: So steht die Tafel im Raum.
        const f = new Path2D(w);
        f.lineTo(o.x(s.r), o.y(s.m - s.h)); f.lineTo(o.x(s.l), o.y(s.m - s.h)); f.closePath();
        g.fillStyle = rgba(z.f.grund, 0.72);
        g.fill(f);
        g.strokeStyle = rgba(z.f.licht, 0.2 + 0.32 * nah);
        g.lineWidth = 1;
        g.lineJoin = 'round';
        g.stroke(w);
      }
    }
    const p = linie(wellentafelPunkte(tafel, lage, phase), lage), s = staffel(lage);
    zug(g, z, p, { farbe: an ? z.f.hell : z.f.licht, dick: an ? 2 : 1.75, flaeche: 0.14, boden: s.m });
    if (z.geist) return;
    const o = ort(z);
    // Unter der Hand: wohin die Hülle „Bewegung“ die Form schiebt und biegt, wenn sie ganz offen ist.
    const schub = z.wert('phlegethon.movePosition'), art = Math.round(z.wert('phlegethon.warpMode')), biegtMit = z.r.biegt && art > 0, dreh = biegtMit ? z.wert('phlegethon.moveWarp') : 0;
    if (beruehrt(z, 'phlegethon.movePosition', ...(biegtMit ? ['phlegethon.moveWarp'] : [])) && (Math.abs(schub) > 0.004 || Math.abs(dreh) > 0.004)) {
      const ziel = klemme(lage + schub, 0, 1), bogen = biegtMit ? biegung(art, z.wert('phlegethon.warp') + dreh, art === 4 ? wellevonB(z) : null) : undefined;
      zug(g, z, linie(wellentafelPunkte(tafel, ziel, bogen), ziel), { farbe: z.f.hell, dick: 1.5, strich: [4, 3] });
    }
    // Der Griff läuft auf der rechten Kante der Tafel.
    haar(g, o.x(s.r), o.y(s.m), o.x(s.r) + 7, o.y(s.m), rgba(an ? z.f.hell : z.f.licht, 0.9));
    punkt(g, z, o.x(s.r) + 9, o.y(s.m), z.greift === 'lage');
  },
  jetzt(g, ganz) {
    const z = tafelRaum(ganz);
    const { schub, biegt } = jetztVon(z), art = Math.round(z.wert('phlegethon.warpMode')), gebogen = z.r.biegt && art > 0;
    if (!Number.isFinite(schub)) return;
    const lage = klemme(z.wert(z.r.lage) + schub, 0, 1);
    if (Math.abs(lage - z.wert(z.r.lage)) < 0.004 && (!gebogen || Math.abs(biegt - z.wert('phlegethon.warp')) < 0.004)) return;
    const phase = gebogen ? biegung(art, biegt, art === 4 ? wellevonB(z) : null) : undefined;
    zug(g, z, linie(wellentafelPunkte(z.wert(z.r.tafel), lage, phase, 96), lage), { farbe: z.f.jetzt, dick: 1.25, a: 0.9 });
  },
  griffe(ganz) {
    const z = tafelRaum(ganz), s = staffel(z.wert(z.r.lage)), o = ort(z), biegt = z.r.biegt && Math.round(z.wert('phlegethon.warpMode')) > 0;
    return [{
      kennung: 'lage', ids: biegt ? [z.r.lage, 'phlegethon.warp'] : [z.r.lage], flaeche: true, punkt: { x: o.x(s.r) + 9, y: o.y(s.m) },
      rechne: (st, dx, dy) => [[z.r.lage, st.w[0] - dy / (0.565 * (z.h - OBEN - UNTEN))], ...(biegt ? [['phlegethon.warp', st.w[1] + dx / (0.45 * z.b)]] : [])],
    }];
  },
};

// ── Bild: Einklang ──────────────────────────────────────────────────────────────────────────────────────────────
/** Verstimmung und Ort der Stimmen je Besetzung (`VERSATZ`, `ORT` in `phlegethon.rs`). */
export const VERSATZ = Object.freeze([
  [0], [-1, 1], [-1, 0, 0.94], [-1, -0.36, 0.31, 0.95], [-1, -0.52, 0, 0.47, 0.96], [-1, -0.6, -0.21, 0.17, 0.55, 0.97], [-1, -0.62, -0.28, 0, 0.24, 0.57, 0.95],
]);
export const ORTE = Object.freeze([
  [0], [-1, 1], [-1, 0, 1], [-1, 0.45, -0.45, 1], [-1, 0.6, 0, -0.6, 1], [-1, 0.65, -0.3, 0.3, -0.65, 1], [-1, 0.7, -0.35, 0, 0.35, -0.7, 1],
]);
const wellenchor = {
  raster(g, ganz) {
    const z = ueberLeiste(ganz);
    for (const v of [-1, -0.5, 0, 0.5, 1]) senkrecht(g, z, 0.5 + 0.44 * v, v ? z.f.fein : z.f.gitter);
    waagerecht(g, z, 0.06, z.f.gitter);
    waagerecht(g, z, 0.86, z.f.gitter);
    if (z.b > 90) { const o = ort(z); schrift(g, z, 'L', 4, o.y(0.89)); schrift(g, z, 'R', z.b - 4, o.y(0.89), 'right'); }
  },
  kurve(g, ganz) {
    tonleiste(g, ganz, 'pitch.transposeSemitones');
    const z = ueberLeiste(ganz);
    const n = klemme(Math.round(z.wert('phlegethon.unison')), 0, 6), weit = 0.44 * Math.max(0.02, z.anteil('phlegethon.detune')), breit = 0.44 * z.wert('phlegethon.width');
    const verst = beruehrt(z, 'phlegethon.detune'), br = beruehrt(z, 'phlegethon.width'), an = beruehrt(z, 'phlegethon.unison'), o = ort(z);
    const faeden = (spiegel, farbe, a) => VERSATZ[n].forEach((v, i) => {
      const x0 = 0.5 + weit * v * (spiegel ? -0.93 : 1), x1 = 0.5 + breit * ORTE[n][i] * (spiegel ? -1 : 1);
      zug(g, z, Array.from({ length: 13 }, (_, k) => { const u = k / 12; return { x: x0 + (x1 - x0) * glatt(u), y: 0.06 + 0.8 * u }; }), { farbe, a, dick: 1.5 });
      if (z.geist) return;
      for (const [x, y, hell] of [[x0, 0.06, verst || an], [x1, 0.86, br || an]]) {
        g.beginPath(); g.arc(o.x(x), o.y(y), hell ? 3 : 2.25, 0, TAU); g.fillStyle = rgba(hell ? z.f.hell : farbe, 1); g.fill();
      }
    });
    if (z.wert('phlegethon.mix') > 0.01 && n && !z.geist) faeden(true, z.f.mess, 0.35);
    faeden(false, verst || br || an ? z.f.hell : z.f.licht, 0.95);
  },
  griffe: (z) => [{
    kennung: 'chor', ids: ['phlegethon.detune', 'phlegethon.width'], flaeche: true, punkt: { x: 0.5 * z.b, y: null },
    // Oben an der Breite, unten an der Verstimmung.
    rechne: (s, dx) => { const seite = s.x >= z.b / 2 ? 1 : -1, d = seite * dx / (0.44 * z.b); return s.y < z.h * 0.45 ? [['phlegethon.width', s.w[1] + d]] : [['phlegethon.detune', z.ausAnteil('phlegethon.detune', s.a[0] + d)]]; },
  }],
};

// ── Bild: Unterton und Rauschen ─────────────────────────────────────────────────────────────────────────────────
const ruhigesRauschen = (() => { let s = 77; return Float32Array.from({ length: 512 }, () => { s = (Math.imul(s, 1664525) + 1013904223) >>> 0; return s / 2147483648 - 1; }); })();
const wellenboden = {
  raster(g, z) { waagerecht(g, z, 0.5, z.f.gitter); senkrecht(g, z, 0.5, z.f.fein); },
  kurve(g, z) {
    const art = Math.round(z.wert('phlegethon.subMode')), pegel = z.wert('phlegethon.subLevel'), an = beruehrt(z, 'phlegethon.subMode', 'phlegethon.subLevel'), n = 96;
    // Vier Umläufe von A; der Unterton braucht für zwei oder einen davon doppelt so lang.
    if (!z.geist) { const a = wellentafelPunkte(z.wert('phlegethon.table1'), z.wert('phlegethon.position1'), undefined, 48); zug(g, z, Array.from({ length: 193 }, (_, i) => ({ x: 0.03 + 0.43 * i / 192, y: 0.5 + 0.2 * a[i % 48] })), { a: 0.26, dick: 1, farbe: z.f.mess }); }
    const umlaeufe = art < 2 ? 2 : 1, p = [];
    let davor = null;
    for (let i = 0; i <= n; i += 1) {
      const u = i / n, w = Math.sin(TAU * umlaeufe * u + 1e-6), v = art % 2 ? Math.sign(w || 1) * 0.7 : w, x = 0.03 + 0.43 * u;
      if (davor !== null && Math.abs(v - davor) > 1) p.push({ x, y: 0.5 + 0.42 * pegel * davor });
      p.push({ x, y: 0.5 + 0.42 * pegel * v });
      davor = v;
    }
    zug(g, z, p, { farbe: an ? z.f.hell : z.f.licht, a: pegel > 0.004 ? 1 : 0.35, dick: an ? 2 : 1.75, flaeche: 0.12, boden: 0.5 });
    const laut = z.wert('phlegethon.noiseLevel'), r = beruehrt(z, 'phlegethon.noiseLevel');
    zug(g, z, Array.from({ length: 91 }, (_, i) => ({ x: 0.54 + 0.43 * i / 90, y: 0.5 + 0.42 * laut * ruhigesRauschen[i * 5] })), { farbe: r ? z.f.hell : z.f.licht, a: laut > 0.004 ? 0.9 : 0.35, dick: 1.25 });
  },
  griffe: (z) => [['phlegethon.subLevel', 0.25], ['phlegethon.noiseLevel', 0.75]].map(([id, x]) => ({
    kennung: id, ids: [id], flaeche: true, punkt: { x: x * z.b, y: null }, breite: z.b / 2, rechne: (s, dx, dy) => [[id, s.w[0] - dy / 60]],
  })),
};

// ── Bilder: die Filter ──────────────────────────────────────────────────────────────────────────────────────────
const dbY = (db) => klemme((db - FILTER_DB_UNTEN) / (FILTER_DB_OBEN - FILTER_DB_UNTEN), 0, 1);
const mal = ([a, b], [c, d]) => [a * c - b * d, a * d + b * c];
const durch = ([a, b], [c, d]) => { const q = c * c + d * d; return [(a * c + b * d) / q, (b * c - a * d) / q]; };
const inDb = ([a, b]) => 10 * Math.log10(Math.max(a * a + b * b, 1e-12));
export const ABGRIFF = [[0, 0, 0, 0, 1], [0, 0, 1, 0, 0], [0, 0, 4, -8, 4], [1, -4, 6, -4, 1]];
/** Das Leiterfilter in dB: vier Pole mit Rückführung, der Tiefpass gleicht einen Teil seines Bassverlusts aus. */
export function leiterDb(hz, ecke, resonanz, art) {
  // Ab vier schwingt es von selbst; die Sättigung hält es dort, das Bild zeigt die Spitze.
  const k = Math.min(4.7 * resonanz, 3.93), h = durch([1, 0], [1, hz / ecke]), p = [[1, 0], h];
  for (let i = 2; i < 5; i += 1) p.push(mal(p[i - 1], h));
  const summe = ABGRIFF[art].reduce((s, a, i) => [s[0] + a * p[i][0], s[1] + a * p[i][1]], [0, 0]);
  return inDb(durch(summe, [1 + k * p[4][0], k * p[4][1]])) + (art < 2 ? 20 * Math.log10(1 + 0.45 * 4.7 * resonanz) : 0);
}
const leiterKurve = (z, ecke, n) => { const r = z.wert('filter.resonance'), art = klemme(Math.round(z.wert('phlegethon.filterMode')), 0, 3); return Array.from({ length: n + 1 }, (_, i) => ({ x: i / n, y: dbY(leiterDb(xZuHz(i / n), ecke, r, art)) })); };
const eckpunkt = (z) => { const hz = z.wert('filter.baseHz'); return { x: klemme(hzZuX(hz) * z.b, 5, z.b - 5), y: ort(z).y(dbY(leiterDb(hz, hz, z.wert('filter.resonance'), klemme(Math.round(z.wert('phlegethon.filterMode')), 0, 3)))) }; };
const wellenfilter = {
  raster(g, z) { bildVon('filter').raster(g, z); },
  kurve(g, z) {
    const basis = z.wert('filter.baseHz'), hub = z.wert('filter.envOctaves'), n = Math.max(90, Math.min(260, Math.round(z.b / 2)));
    if (Math.abs(hub) > 0.04 && !z.geist) {
      const an = beruehrt(z, 'filter.envOctaves');
      zug(g, z, leiterKurve(z, klemme(basis * 2 ** hub, 16, 21000), n), { a: an ? 1 : 0.42, dick: an ? 1.5 : 1, strich: [4, 3], farbe: an ? z.f.hell : z.f.licht });
    }
    const an = beruehrt(z, 'filter.baseHz', 'filter.resonance', 'phlegethon.filterMode');
    zug(g, z, leiterKurve(z, basis, n), { flaeche: 0.1, farbe: an ? z.f.hell : z.f.licht, dick: an ? 1.75 : 1.5 });
    if (z.geist) return;
    // Zwei Oktaven höher gespielt: So weit geht die Ecke mit.
    if (beruehrt(z, 'filter.keyTrack') && z.wert('filter.keyTrack') > 0.01) zug(g, z, leiterKurve(z, klemme(basis * 4 ** z.wert('filter.keyTrack'), 16, 21000), n), { a: 0.9, dick: 1, strich: [2, 3], farbe: z.f.hell });
    vorstufe(g, z, 'phlegethon.driveDb');
    const p = eckpunkt(z);
    punkt(g, z, p.x, p.y, z.greift === 'filter');
  },
  mess(g, z) { bildVon('filter').mess(g, z); },
  jetzt(g, z) { bildVon('filter').jetzt(g, z); },
  griffe: (z) => [{
    kennung: 'filter', ids: ['filter.baseHz', 'filter.resonance'], flaeche: true, punkt: eckpunkt(z),
    rechne: (s, dx, dy) => [['filter.baseHz', xZuHz(hzZuX(s.w[0]) + dx / z.b)], ['filter.resonance', s.w[1] - dy / 110]],
  }],
  rad: () => 'filter.envOctaves',
};
/** Das zweite Filter in dB bei gespieltem C3 (Ton 48); `px`: Breite des Bildes, damit enge Kammzähne nicht flimmern. */
export function zweitesFilterDb(hz, { art, lage, anteil, px = 300 }) {
  const m = art < 3 ? Math.min(1.6 * Math.abs(anteil), 1) : Math.abs(anteil), trocken = art % 2 ? 1 - m : 1 - 0.5 * m;
  if (art === 0) return 0;
  if (art < 3) {
    const f0 = 440 * 2 ** ((48 - 12 + 48 * lage - 69) / 12), fb = 0.97 * (1 - (1 - Math.abs(anteil)) ** 2) * Math.sign(anteil), pegel = 1.1 * m * (1 - fb * fb);
    const r = fb / Math.hypot(1, hz / 9100), w = TAU * hz / f0, zahn = px * f0 / (hz * Math.log(1000));
    const scharf = inDb([trocken + pegel * (1 - r * Math.cos(w)) / (1 + r * r - 2 * r * Math.cos(w)), -pegel * r * Math.sin(w) / (1 + r * r - 2 * r * Math.cos(w))]);
    const mittel = 10 * Math.log10((trocken + pegel) ** 2 + pegel ** 2 * r * r / (1 - r * r));
    const u = klemme((zahn - 1.5) / 3, 0, 1);
    return mittel + (scharf - mittel) * u;
  }
  const s = klemme(lage, 0, 1) * 4, i = Math.min(Math.floor(s), 3), u = s - i;
  let summe = [trocken, 0];
  for (let j = 0; j < 4; j += 1) {
    const f = VOKALE[i][j] + (VOKALE[i + 1][j] - VOKALE[i][j]) * u, g = VOKAL_PEGEL[i][j] + (VOKAL_PEGEL[i + 1][j] - VOKAL_PEGEL[i][j]) * u, k = 1.3 * (60 + 0.05 * f) / f, v = hz / f;
    const h = durch([0, k * v], [1 - v * v, k * v]);
    summe = [summe[0] + 3 * m * g * h[0], summe[1] + 3 * m * g * h[1]];
  }
  return inDb(summe);
}
export const VOKAL_NAMEN = Object.freeze(['U', 'O', 'A', 'E', 'I']);
const wellenfilter2 = {
  raster(g, z) {
    for (const hz of [100, 1000, 10000]) senkrecht(g, z, hzZuX(hz), z.f.gitter);
    waagerecht(g, z, dbY(0), z.f.gitter);
    if (Math.round(z.wert('phlegethon.filter2Mode')) > 2) VOKAL_NAMEN.forEach((v, i) => schrift(g, z, v, (0.08 + 0.84 * i / 4) * z.b, z.h - UNTEN - 3, 'center'));
  },
  kurve(g, z) {
    const art = Math.round(z.wert('phlegethon.filter2Mode')), an = beruehrt(z, 'phlegethon.filter2Mode', 'phlegethon.filter2Position', 'phlegethon.filter2Amount'), n = Math.max(160, Math.min(420, Math.round(z.b * 1.5)));
    const w = { art, lage: z.wert('phlegethon.filter2Position'), anteil: z.wert('phlegethon.filter2Amount'), px: z.b };
    zug(g, z, Array.from({ length: n + 1 }, (_, i) => ({ x: i / n, y: dbY(zweitesFilterDb(xZuHz(i / n), w)) })), { a: art ? 1 : 0.35, flaeche: art ? 0.1 : 0, farbe: an ? z.f.hell : z.f.licht, dick: art < 3 ? 1.25 : 1.5 });
    if (z.geist || art < 3) return;
    // Wo der Vokal zwischen seinen Nachbarn steht.
    const x = (0.08 + 0.84 * klemme(w.lage, 0, 1)) * z.b;
    g.fillStyle = rgba(an ? z.f.hell : z.f.licht, 1);
    g.fillRect(x - 5, z.h - UNTEN - 1.5, 10, 1.5);
  },
  /** Fährt LFO 2 dieses Filter, wandert die Kurve mit, und der Strich steht unter dem Vokal, den man gerade hört. */
  jetzt(g, z) {
    const art = Math.round(z.wert('phlegethon.filter2Mode')), lage = jetztVon(z).filter2, anteil = z.wert('phlegethon.filter2Amount');
    if (!art || !Number.isFinite(lage) || Math.abs(anteil) < 0.004 || Math.abs(lage - z.wert('phlegethon.filter2Position')) < 0.004) return;
    const n = Math.max(120, Math.min(300, Math.round(z.b)));
    zug(g, z, Array.from({ length: n + 1 }, (_, i) => ({ x: i / n, y: dbY(zweitesFilterDb(xZuHz(i / n), { art, lage, anteil, px: z.b })) })), { farbe: z.f.jetzt, dick: 1.25, a: 0.9 });
    if (art < 3) return;
    g.fillStyle = rgba(z.f.jetzt, 1);
    g.fillRect((0.08 + 0.84 * lage) * z.b - 5, z.h - UNTEN - 1.5, 10, 1.5);
  },
  griffe: (z) => [{
    kennung: 'filter2', ids: ['phlegethon.filter2Position', 'phlegethon.filter2Amount'], flaeche: true, punkt: { x: 0.5 * z.b, y: null },
    rechne: (s, dx, dy) => [['phlegethon.filter2Position', s.w[0] + dx / (0.84 * z.b)], ['phlegethon.filter2Amount', s.w[1] - dy / 90]],
  }],
};

// ── Bild: LFO ───────────────────────────────────────────────────────────────────────────────────────────────────
/** Die Form „Feder“ und was ihr je Umlauf bleibt (`FEDER_FALL` in `phlegethon.rs`). */
const FEDER = 6, FEDER_REST = Math.exp(-0.6);
/** Der LFO an der Phase `p` (Umläufe seit seinem Anfang), −1..1: Sinus, Dreieck, fallende und steigende Säge, Rechteck, Zufall, Feder. */
export function lfoWert(form, p) {
  const u = frac(p);
  switch (form) {
    case 0: return Math.sin(TAU * u);
    case 1: return u < 0.25 ? 4 * u : u < 0.75 ? 2 - 4 * u : 4 * u - 4;
    case 2: return 1 - 2 * u;
    case 3: return 2 * u - 1;
    case 4: return u < 0.5 ? 1 : -1;
    case FEDER: return Math.sin(TAU * u) * FEDER_REST ** p;
    default: return 2 * los(Math.floor(p) * 7 + 3) - 1;
  }
}
const wellenlfo = {
  raster(g, z) {
    const takt = Math.round(z.wert(z.r.takt));
    waagerecht(g, z, 0.5, z.f.gitter);
    for (const x of [0.25, 0.5, 0.75]) senkrecht(g, z, x, takt > 0 ? z.f.gitter : z.f.fein);
    spanneWort(g, z, LFO_JE_TAKT[takt] ?? 0, Math.round(z.wert(z.r.form)) === FEDER);
  },
  kurve(g, z) {
    const { r } = z, je = LFO_JE_TAKT[Math.round(z.wert(r.takt))] ?? 0, form = Math.round(z.wert(r.form)), tiefe = z.wert(r.tiefe), an = beruehrt(z, r.rate, r.takt, r.form, r.tiefe);
    // Im Takt steht ein Takt im Bild, bei langsamen LFO zwei oder vier, bei einer schnellen Feder ein Viertel; in Hertz ist 0,02 Hz
    // fast ein Strich, 30 Hz sind zwanzig Wellen.
    const perioden = je ? je * lfoSpanne(je, form === FEDER) : 0.5 * 40 ** z.anteil(r.rate), n = Math.max(200, Math.round(z.b * 1.5)), hoch = 0.45 * Math.sign(tiefe || 1) * (0.14 + 0.86 * Math.abs(tiefe)), p = [];
    let davor = null;
    for (let i = 0; i <= n; i += 1) {
      const v = lfoWert(form, 1e-4 + perioden * i / n), x = i / n;
      if (davor !== null && Math.abs(v - davor) > 0.8) p.push({ x, y: 0.5 + hoch * davor });
      p.push({ x, y: 0.5 + hoch * v });
      davor = v;
    }
    const wirkt = Math.abs(tiefe) > 0.004;
    if (form === FEDER && !z.geist) zeichneFeder(g, z, perioden, Math.abs(hoch) / 0.45, FEDER_REST, false);
    zug(g, z, p, { a: wirkt ? 1 : 0.4, farbe: an ? z.f.hell : z.f.licht, flaeche: wirkt ? 0.08 : 0, boden: 0.5, dick: an ? 1.75 : 1.5 });
  },
  jetzt(g, z) {
    const w = z.r.jetzt ? z.live.innen?.lfo : NaN, tiefe = z.wert(z.r.tiefe);
    if (!Number.isFinite(w) || !z.live.lebt) return;
    const y = ort(z).y(0.5 + 0.45 * Math.sign(tiefe || 1) * (0.14 + 0.86 * Math.abs(tiefe)) * w);
    haar(g, 0, y, z.b, y, rgba(z.f.jetzt, 0.35));
    jetztPunkt(g, z, z.b - 7, y);
  },
  griffe(z) {
    const tempo = tempoRegler(z);
    return [{ kennung: 'lfo', ids: [tempo, z.r.tiefe], flaeche: true, punkt: { x: 0.5 * z.b, y: null },
      rechne: (s, dx, dy) => [[tempo, z.ausAnteil(tempo, s.a[0] + dx / z.b)], [z.r.tiefe, s.w[1] - dy / 70]] }];
  },
};

/**
 * Vier Viertel, jedes über seinem Knopf: links gleitet ein Ton zum nächsten (mehrstimmig nie, einstimmig immer, gebunden nur der
 * gebundene), daneben dreimal eine leise, eine feste und die härteste Note: wie laut sie ist, wie weit sie das Filter öffnet und
 * wohin sie die Tafel schiebt. Bei Anschlag 100 stehen Filter und Tafel dort, wo ihre Regler sie haben (`phlegethon.rs`).
 */
const ANSCHLAEGE = Object.freeze([38, 100, 127]);
const wellenspiel = {
  raster(g, z) {
    for (const x of [0.25, 0.5, 0.75]) senkrecht(g, z, x, z.f.gitter);
    const o = ort(z);
    haar(g, 0, o.y(0.03), o.x(0.5), o.y(0.03), z.f.fein);
    haar(g, o.x(0.5), o.y(0.5), z.b, o.y(0.5), z.f.gitter);
  },
  kurve(g, z) {
    const { wert, r } = z, o = ort(z), art = Math.round(wert(r.art)), gl = beruehrt(z, r.gleiten, r.art), tau = 0.003 + 0.13 * z.anteil(r.gleiten) ** 1.4;
    let vor = 0.24;
    for (const [von, bis, ton, gebunden] of [[0.02, 0.09, 0.24, false], [0.09, 0.17, 0.82, true], [0.18, 0.235, 0.46, false]]) {
      const gleitet = von > 0.05 && wert(r.gleiten) > 0 && (art === 1 || (art === 2 && gebunden)), ab = vor;
      const p = Array.from({ length: 25 }, (_, i) => { const x = von + (bis - von) * i / 24; return { x, y: gleitet ? ton + (ab - ton) * Math.exp(-(x - von) / tau) : ton }; });
      if (gebunden && !gleitet) p.unshift({ x: von, y: ab });
      vor = p[p.length - 1].y;
      zug(g, z, p, { farbe: gl ? z.f.hell : z.f.licht, dick: gl ? 2 : 1.5 });
    }
    const spalte = (nr, id, hoehe, null0) => ANSCHLAEGE.forEach((v, i) => {
      const x = o.x(0.25 * nr + 0.0425 + 0.06 * i), breit = o.x(0.045), an = beruehrt(z, id), y = o.y(null0 + klemme(hoehe(v), -0.45, 0.93)), unten = o.y(null0), farbe = an ? z.f.hell : z.f.licht;
      if (!z.geist) { g.fillStyle = rgba(farbe, balken(an)); g.fillRect(x, Math.min(y, unten), breit, Math.abs(unten - y)); }
      g.fillStyle = rgba(farbe, z.geist ? 0.4 : 1);
      g.fillRect(x, y - 0.75, breit, 1.5);
    });
    const ueber = (v) => (v - 100) * 0.02;
    spalte(1, r.anschlag, (v) => 0.68 * (v / 100) ** (1.4 * wert(r.anschlag)), 0.03);
    // Filter: zweieinhalb Oktaven sind die halbe Höhe. Tafel: Die leise Note rückt bei vollem Regler um ihren ganzen Weg.
    spalte(2, r.filter, (v) => 0.45 * 2 * ueber(v) * wert(r.filter) / 2.5, 0.5);
    spalte(3, r.tafel, (v) => 0.45 * ueber(v) * wert(r.tafel) / 1.24, 0.5);
  },
  griffe: (z) => [['gleiten', z.r.gleiten, 0.125], ['anschlag', z.r.anschlag, 0.375], ['filter', z.r.filter, 0.625], ['tafel', z.r.tafel, 0.875]].map(([kennung, id, x]) => ({
    kennung, ids: [id], flaeche: true, breite: z.b / 4, punkt: { x: x * z.b, y: null },
    rechne: (s, dx, dy) => [[id, z.ausAnteil(id, s.a[0] + (kennung === 'gleiten' ? dx / (0.25 * z.b) : -dy / 90))]],
  })),
};

for (const [kennung, bild] of Object.entries({ wellentafel: wellentafelBild, wellenchor, wellenboden, wellenfilter, wellenfilter2, wellenlfo, wellenspiel })) bildAnmelden(kennung, bild);
