// Die Bilder der Module: Jede Reglergruppe eines Geräts hat ihr eigenes kleines Display, und jeder ihrer Regler bewegt darin eine Form.
//
//   filter      Kurve in dB über 20 Hz bis 20 kHz, dünn die Öffnung durch die Hülle; live das Spektrum und die wandernde Ecke
//   huelle      Anstieg, Abfall, Halten, Ausklang; jede Stufe hat ihre eigene Strecke, darum folgt der Punkt genau der Hand
//   lfo         die Schwingung: Tempo macht sie dichter, Tiefe höher, im Takt steht sie im Raster eines Takts (oder ihrer zwei oder vier);
//               federt sie nach, wird sie von Bogen zu Bogen kleiner
//   quellen     je Quelle über ihrem Knopf ihre Welle, so hoch wie ihr Pegel
//   oszillator  Puls und zweiter Oszillator ab dem Anschlag, vom Tonhub verdichtet
//   riss        zwei Perioden der Säge mit ihren Rissen, der Rückführung und dem Alter; live, wie die Hülle sie öffnet
//   saeure      die Welle vor dem Filter mit Stimmung und Vorstufe; das Rechteck lässt die Vorstufe, wie es ist; darunter der Unterton
//   verzerrung  die Kennlinie der Verzerrung und was sie aus einem Sinus macht
//   faecher     die sieben Sägen über ihrer Verstimmung, dazu die Schicht
//   buehne      dieselben Stimmen im Stereobild, von links nach rechts
//   vibrato     der Ton über drei Sekunden: erst ruhig, dann schwingend, oder ab dem Anschlag anwachsend
//   ausgang     im Lauf die gemessene Schwingung über einen Takt, davor die gerechnete; daneben der Pegel
import { BAENDER } from './abgriff.js';
import { legeWort } from './leinwand-wort.js';
import { DB_WARNUNG, zoneVon } from './pegel.js';
import {
  FILTER_DB_OBEN, FILTER_DB_UNTEN, FILTER_MIN_HZ, kennlinie, oszillatorPunkte, verstimmung,
} from './geraet-anzeige.js';
import { charonAkzentEcke, charonLeiseDb, charonWelle, druckLinie, eckeBei, filterBei, grundEcke, hubOkt, hzZuX, klemme, schreiHub, stimmen, welleNach, xZuHz } from './geraet-klangbild.js';
import { streuwert } from './streuung.js';

/** Rand über und unter der Zeichnung in CSS-Pixeln; darunter stehen die Werte der Knöpfe. */
export const OBEN = 6, UNTEN = 3;

const rgba = (f, a) => `rgba(${f[0]},${f[1]},${f[2]},${klemme(a, 0, 1).toFixed(3)})`;
const frac = (v) => v - Math.floor(v);

/** Punkte 0..1 (y nach oben) auf die Fläche. */
const ort = (z) => ({ x: (v) => v * z.b, y: (v) => OBEN + (1 - v) * (z.h - OBEN - UNTEN) });

/**
 * Der Körper unter einer Kurve. Jedes Bild nennt, wie viel er ihm wert ist: 0,08 eine Schwingung, 0,12 ein Berg. Hier bekommt er die
 * Deckkraft, mit der man ihn auf dem dunklen Glas mit einem Blick sieht.
 */
const KOERPER = 2.7, KOERPER_HOCH = 0.3;
export const satt = (a) => Math.min(KOERPER_HOCH, KOERPER * a);
/** Ein Balken ist der Wert selbst, kein Körper: Er steht gut halb deckend, unter der Hand kräftiger. */
const balken = (an) => (an ? 0.75 : 0.55);
const WOHIN = 1.5, VORHER = 0.6;

/** Eine Linie durch `p` (`{ x, y }` in 0..1); `flaeche`: wie viel Körper bis `boden` (0..1) darunter steht (`satt`). */
export function zug(g, z, p, { farbe = z.f.licht, a = 1, dick = 1.5, strich = null, flaeche = 0, boden = 0 } = {}) {
  if (p.length < 2) return;
  const o = ort(z);
  const w = new Path2D();
  p.forEach((q, i) => (i ? w.lineTo(o.x(q.x), o.y(q.y)) : w.moveTo(o.x(q.x), o.y(q.y))));
  if (flaeche && !z.geist) {
    const f = new Path2D(w);
    f.lineTo(o.x(p[p.length - 1].x), o.y(boden));
    f.lineTo(o.x(p[0].x), o.y(boden));
    f.closePath();
    // Unter der Hand wird die Linie hell, der Körper behält seine Farbe: Weiß gefüllt ist nur, was gemessen ist.
    g.fillStyle = rgba(farbe === z.f.hell ? z.f.licht : farbe, satt(flaeche));
    g.fill(f);
  }
  g.strokeStyle = rgba(farbe, z.geist ? VORHER : strich ? WOHIN * a : a);
  g.lineWidth = z.geist ? 1 : dick;
  g.lineJoin = 'round';
  g.lineCap = strich ? 'butt' : 'round';
  g.setLineDash(z.geist ? [2, 3] : strich ?? []);
  g.stroke(w);
  g.setLineDash([]);
}

/** Eine waagerechte oder senkrechte Haarlinie, scharf auf ganzen Bildpunkten, auch bei 125 %. */
function haar(g, x0, y0, x1, y1, farbe) {
  const d = g.getTransform?.()?.a || 1, dick = Math.max(1, Math.floor(d));
  const auf = (v) => (dick % 2 ? Math.round(v * d - 0.5) + 0.5 : Math.round(v * d)) / d;
  g.strokeStyle = farbe;
  g.lineWidth = dick / d;
  g.lineCap = 'butt';
  g.beginPath();
  if (x0 === x1) { g.moveTo(auf(x0), y0); g.lineTo(auf(x0), y1); } else { g.moveTo(x0, auf(y0)); g.lineTo(x1, auf(y1)); }
  g.stroke();
}
const senkrecht = (g, z, x, farbe) => haar(g, x * z.b, OBEN, x * z.b, z.h - UNTEN, farbe);
const waagerecht = (g, z, y, farbe) => haar(g, 0, ort(z).y(y), z.b, ort(z).y(y), farbe);

const SCHRIFT = '11px "Bahnschrift", "Segoe UI Variable Text", "Segoe UI", sans-serif';
/** Ein Wort im Bild; in einem großen Feld eine Stufe größer. */
const schrift = (g, z, text, x, y, wo = 'left', farbe = z.f.schrift) => legeWort(g, SCHRIFT, text, x, y, farbe, wo, 'alphabetic');

/** Ein Griffpunkt: im Stand ein kleiner Punkt, unter dem Zeiger ein Ring. */
function punkt(g, z, x, y, an) {
  g.beginPath();
  g.arc(x, y, an ? 4.5 : z.nah ? 3.5 : 2.25, 0, 2 * Math.PI);
  g.fillStyle = z.nah || an ? rgba(z.f.grund, 1) : rgba(z.f.licht, 1);
  g.fill();
  if (!z.nah && !an) return;
  g.strokeStyle = rgba(an ? z.f.hell : z.f.licht, 1);
  g.lineWidth = 1.5;
  g.stroke();
}

/** Die Marke für „jetzt“: ein gefüllter Punkt in Bernstein mit dunklem Rand. */
function jetztPunkt(g, z, x, y) {
  g.beginPath();
  g.arc(x, y, 3.5, 0, 2 * Math.PI);
  g.fillStyle = rgba(z.f.jetzt, 1);
  g.fill();
  g.strokeStyle = rgba(z.f.grund, 1);
  g.lineWidth = 1.5;
  g.stroke();
}

/** Steht einer dieser Regler unter der Hand oder unter dem Zeiger? */
const beruehrt = (z, ...ids) => !z.geist && Boolean(z.hand?.some((id) => ids.includes(id)));

/** Ein Wert von −1 bis 1 als Balken um die halbe Höhe, mit der Mitte bei `x` (Anteil der Breite). */
function zweiseitig(g, z, id, x) {
  const w = klemme(z.wert(id), -1, 1), an = beruehrt(z, id), o = ort(z), px = o.x(x), mitte = o.y(0.495), y = o.y(0.495 + 0.44 * w), farbe = an ? z.f.hell : z.f.licht;
  haar(g, px - 9, mitte, px + 9, mitte, z.f.gitter);
  if (Math.abs(w) > 0.004) { g.fillStyle = rgba(farbe, balken(an)); g.fillRect(px - 4, Math.min(y, mitte), 8, Math.abs(y - mitte)); }
  g.fillStyle = rgba(farbe, 1); g.fillRect(px - 8, y - 1, 16, 2);
}

/** So hoch steht eine Tonleiste samt ihrem Abstand zum Bild darüber. */
const LEISTE = 12;
/** Das Bild ohne den unteren Rand, auf dem seine Tonleiste steht. */
const ueberLeiste = (z) => ({ ...z, h: z.h - LEISTE });
const vorzeichen = (w) => `${w > 0 ? '+' : '−'}${String(Number(Math.abs(w).toFixed(1))).replace('.', ',')}`;
/** Eine Tonlage am unteren Rand: in der Mitte unverändert, gefüllt bis zur Marke. Die Zahl steht in der freien Hälfte. */
function tonleiste(g, z, id) {
  const w = z.wert(id), an = beruehrt(z, id), farbe = an ? z.f.hell : z.f.licht, boden = z.h - UNTEN, von = 5, weit = z.b - 10;
  const mitte = von + weit / 2, x = von + weit * klemme(z.anteil(id), 0, 1);
  if (!z.geist) {
    for (const t of [0, 0.25, 0.5, 0.75, 1]) { g.fillStyle = z.f.gitter; g.fillRect(von + weit * t - 0.5, boden - (t === 0.5 ? 8 : 4), 1, t === 0.5 ? 8 : 4); }
    if (Math.abs(w) > 0.04) {
      g.fillStyle = rgba(farbe, balken(an)); g.fillRect(Math.min(x, mitte), boden - 3, Math.abs(x - mitte), 3);
      if (z.b > 90) schrift(g, z, vorzeichen(w), mitte + (w > 0 ? -5 : 5), boden, w > 0 ? 'right' : 'left', an ? rgba(z.f.hell, 1) : z.f.schrift);
    }
  }
  g.fillStyle = rgba(farbe, z.geist ? 0.34 : 1); g.fillRect(x - 1.25, boden - 8, 2.5, 8);
}

/** Eine Welle an der Phase `u` (in Perioden), −1..1. */
export function wellenform(form, u, breite = 0.5) {
  const p = frac(u);
  switch (form) {
    case 'saege': return 2 * p - 1;
    case 'puls': case 'rechteck': return p < breite ? 1 : -1;
    case 'sinus': return Math.sin(2 * Math.PI * p);
    case 'dreieck': return p < 0.25 ? 4 * p : p < 0.75 ? 2 - 4 * p : 4 * p - 4;
    case 'rauschen': return rauschen(Math.floor(u * 22));
    case 'zufall': return rauschen(Math.floor(u) + SPRUNGREICH);
    default: return 0;
  }
}
/** Ab hier liegen sechzehn Zufallswerte hintereinander so weit auseinander, dass jeder Umlauf sichtbar springt. */
const SPRUNGREICH = 233;
/** Immer dieselben Zufallswerte, damit ein Bild im Stand ruht. */
function rauschen(i) { return 2 * streuwert(i) - 1; }

// ── Filter ──────────────────────────────────────────────────────────────────────────────────────────────────────
const dbY = (db) => klemme((db - FILTER_DB_UNTEN) / (FILTER_DB_OBEN - FILTER_DB_UNTEN), 0, 1);
/** Welcher Pegel eines Bandes auf der Nulllinie des Filters steht, in dBFS; ein Byte in dB (wie `geraet-klangbild.js`). */
const KLANG_NULL_DB = -14, BYTE_DB = 96 / 255;

/** Die Filterkurve bei der Ecke `ecke` als Punkte 0..1. */
export function filterKurve(modell, wert, ecke, n = 160) {
  const p = [];
  for (let i = 0; i <= n; i += 1) p.push({ x: i / n, y: dbY(filterBei(modell, wert, xZuHz(i / n), ecke)) });
  return p;
}
/** Die Vorstufe: ein Balken am Eingang der Kurve, um die Linie bei 0 dB. Je heißer, desto höher. */
function vorstufe(g, z, id) {
  const w = klemme(z.wert(id) / 30, 0, 1), an = beruehrt(z, id);
  if (z.geist || !(w > 0.005)) return;
  const hoch = 0.5 * w * (z.h - OBEN - UNTEN), y = ort(z).y(dbY(0));
  g.fillStyle = rgba(an ? z.f.hell : z.f.licht, an ? 0.9 : 0.5);
  g.fillRect(0, y - hoch / 2, 6, hoch);
  haar(g, 6, y, 6 + 0.06 * z.b, y, rgba(an ? z.f.hell : z.f.licht, an ? 0.9 : 0.5));
}
const filter = {
  raster(g, z) {
    for (const [hz, wort] of [[50], [100, '100'], [200], [500], [1000, '1k'], [2000], [5000], [10000, '10k']]) {
      senkrecht(g, z, hzZuX(hz), wort ? z.f.gitter : z.f.fein);
      if (wort && z.b > 150) schrift(g, z, wort, hzZuX(hz) * z.b + 3, OBEN + 5);
    }
    waagerecht(g, z, dbY(0), z.f.gitter);
    waagerecht(g, z, dbY(-24), z.f.fein);
  },
  kurve(g, z) {
    const { modell, wert } = z, basis = grundEcke(modell, wert), hub = hubOkt(modell, wert);
    const n = Math.max(90, Math.min(260, Math.round(z.b / 2)));
    if (Math.abs(hub) > 0.04 && !z.geist) {
      const an = beruehrt(z, z.hub), farbe = an ? z.f.hell : z.f.licht, ruhe = eckeBei(modell, wert, 0), spitze = eckeBei(modell, wert, 1);
      zug(g, z, filterKurve(modell, wert, spitze, n), { a: an ? 1 : 0.42, dick: an ? 1.5 : 1, strich: [4, 3], farbe });
      // Charons Diodenkern ruht unter der eingestellten Ecke: Von dort öffnet die Hülle.
      if (Math.abs(Math.log2(ruhe / basis)) > 0.03) zug(g, z, filterKurve(modell, wert, ruhe, n), { a: an ? 0.8 : 0.32, dick: 1, strich: [2, 3], farbe });
      if (an) {
        // Der Weg der Hülle: von der Ruhe bis dorthin, wo sie das Filter öffnet.
        const y = ort(z).y(dbY(-24)), x0 = klemme(hzZuX(ruhe), 0, 1) * z.b, x1 = klemme(hzZuX(spitze), 0, 1) * z.b;
        haar(g, x0, y, x1, y, rgba(z.f.hell, 0.8));
        g.beginPath();
        const r = x1 > x0 ? 1 : -1;
        g.moveTo(x1, y + 0.5); g.lineTo(x1 - 5 * r, y - 2.5); g.lineTo(x1 - 5 * r, y + 3.5); g.closePath();
        g.fillStyle = rgba(z.f.hell, 0.9);
        g.fill();
      }
    }
    if (modell === 'chor' && !z.geist && wert('sample.colorSeconds') > 0.02 && Math.abs(wert('sample.colorTarget') - wert('sample.color')) > 0.02) {
      zug(g, z, filterKurve(modell, (id) => wert(id === 'sample.color' ? 'sample.colorTarget' : id), basis, n), { a: 0.4, dick: 1, strich: [2, 3] });
    }
    const an = beruehrt(z, 'filter.baseHz', 'filter.resonance', 'elysion.open');
    zug(g, z, filterKurve(modell, wert, basis, n), { flaeche: z.r.linie ? 0 : 0.1, farbe: an ? z.f.hell : z.f.licht, dick: an ? 1.75 : 1.5 });
    if (z.geist) return;
    // Zwei Oktaven höher gespielt: So weit geht die Ecke mit (wie bei Phlegethon). Nur unter der Hand, die Kurve selbst bleibt stehen.
    if (beruehrt(z, 'filter.keyTrack') && wert('filter.keyTrack') > 0.01) zug(g, z, filterKurve(modell, wert, grundEcke(modell, wert, 2 * wert('filter.keyTrack')), n), { a: 0.9, dick: 1, strich: [2, 3], farbe: z.f.hell });
    // So weit öffnet ein betonter Schritt; die übrigen kommen nur bis zur gestrichelten Kurve.
    if (modell === 'acid' && wert('acid.accentAmount') > 0.01 && beruehrt(z, 'acid.accentAmount')) zug(g, z, filterKurve(modell, wert, charonAkzentEcke(wert), n), { a: 0.9, dick: 1, strich: [2, 3], farbe: z.f.hell });
    if (modell === 'lethe') vorstufe(g, z, 'lethe.driveDb');
    if (modell === 'acid') {
      // Schreien: Der Ton selbst reißt die Ecke auf und ab. Die Kurven stehen dort, wo sie dabei vorbeikommt, nach außen blasser.
      const reicht = schreiHub(wert), schreit = beruehrt(z, 'acid.scream');
      if (reicht > 0.02) for (const [u, a] of [[0.33, 0.34], [0.66, 0.22], [1, 0.12]]) for (const v of [-1, 1]) {
        zug(g, z, filterKurve(modell, wert, klemme(basis * 2 ** (v * u * reicht), FILTER_MIN_HZ, 18000), n), { a: schreit ? 2.4 * a : a, dick: 1, farbe: schreit ? z.f.hell : z.f.licht });
      }
      // Biss: So scharf klingt derselbe Ton, wenn er leise ist.
      const beisst = beruehrt(z, 'acid.bite');
      if (wert('acid.bite') > 0.01) zug(g, z, Array.from({ length: n + 1 }, (_, i) => ({ x: i / n, y: dbY(charonLeiseDb(xZuHz(i / n), basis, wert)) })), { a: beisst ? 1 : 0.5, dick: beisst ? 1.75 : 1, strich: [1.5, 2.5], farbe: beisst ? z.f.hell : z.f.licht });
    }
    if (an) senkrecht(g, z, hzZuX(basis), rgba(z.f.hell, 0.35));
    const p = filterPunkt(z);
    punkt(g, z, p.x, p.y, z.greift === 'filter');
  },
  /** Die Messung: das Spektrum der Spur, in denselben Dezibel wie die Kurve. Es liegt auf ihr (`gi-mess` in `geraet-wand.css`). */
  mess(g, z) {
    const { band, halt } = z.live;
    const o = ort(z), y = (v) => o.y(dbY(v * BYTE_DB - 96 - KLANG_NULL_DB)), boden = z.h - UNTEN;
    const linie = (werte) => {
      g.beginPath();
      g.moveTo(0, y(werte[0]));
      for (let i = 0; i < BAENDER; i += 1) g.lineTo(z.b * (i + 0.5) / BAENDER, y(werte[i]));
      g.lineTo(z.b, y(werte[BAENDER - 1]));
    };
    g.lineWidth = 1;
    linie(halt);
    g.strokeStyle = rgba(z.f.mess, 0.45);
    g.stroke();
    linie(band);
    g.strokeStyle = rgba(z.f.mess, 0.95);
    g.stroke();
    g.lineTo(z.b, boden);
    g.lineTo(0, boden);
    g.closePath();
    g.fillStyle = rgba(z.f.mess, 0.26);
    g.fill();
  },
  /** Oben jetzt: wo die Ecke des Filters in diesem Augenblick steht. */
  jetzt(g, z) {
    const hz = z.live.innen?.filterHz;
    if (!(hz > 0) || !z.live.lebt) return;
    const x = klemme(hzZuX(hz), 0, 1) * z.b;
    haar(g, x, OBEN, x, z.h - UNTEN, rgba(z.f.jetzt, 0.9));
  },
  griffe: (z) => [{
    kennung: 'filter', ids: ['filter.baseHz', 'filter.resonance'], flaeche: true, punkt: filterPunkt(z),
    // Mit „Offen“ rückt die Kurve nur noch einen Teil des Wegs: Der Regler geht um so viel weiter, damit sie an der Hand bleibt.
    rechne: (s, dx, dy) => [['filter.baseHz', xZuHz(hzZuX(s.w[0]) + dx / z.b / (1 - (z.modell === 'elysion' ? klemme(z.wert('elysion.open') || 0, 0, 0.8) : 0)))], ['filter.resonance', s.w[1] - dy / 110]],
  }],
  rad: (z) => z.hub,
};
function filterPunkt(z) {
  const hz = grundEcke(z.modell, z.wert);
  return { x: klemme(hzZuX(hz) * z.b, 5, z.b - 5), y: ort(z).y(dbY(filterBei(z.modell, z.wert, hz, hz))) };
}

// ── Hüllkurve ───────────────────────────────────────────────────────────────────────────────────────────────────
/** Die Strecken der vier Stufen (Anteile der Breite) bei vollem Regler; Halten ist fest. */
const STUFE = Object.freeze({ a: 0.24, d: 0.3, h: 0.12, r: 0.32 });
/** Mindestens so breit ist eine Stufe, damit ein kurzer Anstieg nicht verschwindet. */
const STUFE_MIN = 0.004;

/**
 * Die Hüllkurve aus den Stellungen ihrer Regler (0..1): Jede Stufe hat ihre eigene Strecke, die Zeiten laufen darauf wie am
 * Knopf. Steigt die Kurve, dann bauchig (`weich`: als S, wie bei den Klangbänken); fällt sie, dann über drei Zeitkonstanten.
 */
export function huellForm({ a = 0, d = 0, s = 0, r = null, weich = false }) {
  const xa = STUFE_MIN + a * STUFE.a, xd = xa + STUFE_MIN + d * STUFE.d, xh = xd + STUFE.h, xr = r === null ? xh : xh + STUFE_MIN + r * STUFE.r;
  const y = (v) => 0.03 + 0.93 * v, n = 24;
  const halten = klemme(s, 0, 1), boden = Math.exp(-3), fall = (u) => (Math.exp(-3 * u) - boden) / (1 - boden);
  const teil = (von, bis, f) => Array.from({ length: n + 1 }, (_, i) => ({ x: von + (bis - von) * i / n, y: y(f(i / n)) }));
  return {
    xa, xd, xh, xr, halten,
    an: teil(0, xa, weich ? (u) => u * u * (3 - 2 * u) : (u) => (1 - Math.exp(-1.8 * u)) / (1 - Math.exp(-1.8))),
    ab: teil(xa, xd, (u) => halten + (1 - halten) * fall(u)),
    steht: [{ x: xd, y: y(halten) }, { x: xh, y: y(halten) }],
    aus: r === null ? [] : teil(xh, xr, (u) => halten * fall(u)),
    y,
  };
}
/** Die Hülle zu den Reglern dieses Moduls. */
const huellStand = (z) => { const r = z.r; return huellForm({ a: z.anteil(r.a), d: z.anteil(r.d), s: r.s ? z.wert(r.s) : 0, r: r.r ? z.anteil(r.r) : null, weich: r.weich }); };
const torAuf = (z) => Boolean(z.r.tor) && Math.round(z.wert(z.r.tor)) === 1;
const huelle = {
  raster(g, z) {
    waagerecht(g, z, 0.03, z.f.gitter);
    waagerecht(g, z, 0.96, z.f.fein);
    waagerecht(g, z, 0.495, z.f.fein);
  },
  kurve(g, z) {
    const r = z.r, k = huellStand(z);
    const aus = r.an && !r.an(z.wert), a = aus ? 0.32 : 1;
    // Steht der Verstärker auf Tor, macht die Taste den Ton laut und leise. Die Hülle tritt zurück: Sie stellt dann nur noch das Filter.
    const tor = torAuf(z);
    zug(g, z, [...k.an, ...k.ab, ...k.steht, ...k.aus], tor ? { a: 0.55, dick: 1, strich: [3, 3] } : { flaeche: aus ? 0.03 : 0.1, a });
    if (tor) zug(g, z, [[k.an[0].x, 0], [k.an[0].x, 1], [k.xh, 1], [k.xh, 0]].map(([x, h]) => ({ x, y: k.y(h) })), { flaeche: 0.1 });
    if (z.geist) return;
    // Dynamik: Dieselbe Hülle für eine leise Note (Anschlag 38), so weit sie das Filter dann noch öffnet.
    const dynamik = r.dynamik ? z.wert(r.dynamik) : 0;
    if (dynamik > 0.01) {
      const an = beruehrt(z, r.dynamik), rest = 1 - dynamik * (1 - 38 / 127);
      zug(g, z, [...k.an, ...k.ab, ...k.steht].map((p) => ({ x: p.x, y: k.y(0) + (p.y - k.y(0)) * rest })), { a: an ? 1 : 0.6, dick: an ? 2 : 1, strich: [2, 3], farbe: an ? z.f.hell : z.f.licht });
    }
    // Beim Loslassen erklingt bei manchen Bänken noch eine eigene Aufnahme: Klappe, Dämpfer, Raum.
    const los = r.los ? z.wert(r.los) : 0;
    if (los > 0.01) {
      const an = beruehrt(z, r.los), p = Array.from({ length: 21 }, (_, i) => ({ x: k.xh + 0.2 * i / 20, y: k.y(0.62 * los * Math.exp(-3.2 * i / 20)) }));
      zug(g, z, [{ x: k.xh, y: k.y(0) }, ...p], { a: an ? 1 : 0.6, dick: an ? 2 : 1, farbe: an ? z.f.hell : z.f.mess, flaeche: 0.1 });
    }
    for (const [id, p] of [[r.a, k.an], [r.d, k.ab], [r.s, k.steht], [r.r, k.aus]]) {
      if (id && beruehrt(z, id) && p.length) zug(g, z, p, { farbe: z.f.hell, dick: 2.25 });
    }
    const o = ort(z);
    // Wohin die Hülle schiebt und wie weit: je Ziel ein Balken über seinem Knopf, von der Mitte auf oder ab.
    (r.ziele ?? []).forEach((id, i, alle) => zweiseitig(g, z, id, 1 - (alle.length - i - 0.5) / (alle.length + 3)));
    for (const q of huellPunkte(z, k)) punkt(g, z, o.x(q.x), o.y(q.y), z.greift === q.kennung);
  },
  jetzt(g, z) {
    // NaN heißt „hat dieses Gerät nicht“: dann steht hier kein Punkt, auch nicht der einer anderen Hülle.
    const w = z.r.stand === 'filter' ? z.live.innen?.filterhuelle : z.live.innen?.huelle;
    if (!Number.isFinite(w) || !z.live.lebt || w <= 0.002) return;
    const r = z.r, k = huellStand(z);
    if (torAuf(z)) { jetztPunkt(g, z, ort(z).x(k.xh), ort(z).y(k.y(w))); return; }
    const p = huellStelle(k, w, z.live.innen.seitS, z.wert(r.a), z.merke), o = ort(z);
    jetztPunkt(g, z, o.x(p.x), o.y(p.y));
  },
  griffe(z) {
    const r = z.r, k = huellStand(z), o = ort(z);
    const hoch = z.h - OBEN - UNTEN;
    const weg = { a: [r.a, STUFE.a], d: [r.d, STUFE.d], r: [r.r, STUFE.r] };
    return huellPunkte(z, k).map((q) => {
      const [id, strecke] = weg[q.kennung], ids = q.kennung === 'd' && r.s ? [id, r.s] : [id];
      return {
        kennung: q.kennung, ids, punkt: { x: o.x(q.x), y: o.y(q.y) },
        rechne: (s, dx, dy) => [[id, z.ausAnteil(id, s.a[0] + dx / (strecke * z.b))], ...(ids.length > 1 ? [[r.s, s.w[1] - dy / (0.93 * hoch)]] : [])],
      };
    });
  },
};
function huellPunkte(z, k) {
  return [{ kennung: 'a', x: k.xa, y: k.y(1) }, { kennung: 'd', x: k.xd, y: k.y(k.halten) }, ...(z.r.r ? [{ kennung: 'r', x: k.xr, y: k.y(0) }] : [])];
}
/**
 * Wo die Hülle gerade steht: steigend auf dem Anstieg, sonst dort auf Abfall oder Ausklang, wo die Kurve dieselbe Höhe hat.
 * `merke` hält den Stand davor, damit ein Halten nicht zwischen Abfall und Ausklang springt.
 */
export function huellStelle(k, w, seitS, anstiegS, merke = {}) {
  const suche = (p) => { let best = p[0]; for (const q of p) if (Math.abs(q.y - k.y(w)) < Math.abs(best.y - k.y(w))) best = q; return best; };
  const steigt = Number.isFinite(seitS) ? seitS < anstiegS : w > (merke.w ?? 0) + 0.004;
  let p;
  if (steigt) p = suche(k.an);
  else if (w > k.halten * 1.02 + 0.01 && merke.art !== 'aus') p = suche(k.ab);
  else if (w > k.halten * 0.97) { p = { x: (k.xd + k.xh) / 2, y: k.y(k.halten) }; merke.art = 'steht'; } else { p = k.aus.length ? suche(k.aus) : suche(k.ab); merke.art = 'aus'; }
  if (steigt) merke.art = 'an';
  merke.w = w;
  return p;
}

// ── LFO ─────────────────────────────────────────────────────────────────────────────────────────────────────────
/** Perioden je Takt der Stufen von „LFO im Takt“ (`LFO_TAKTE` in `katalog.rs`); 0: in Hertz. */
export const LFO_JE_TAKT = Object.freeze([0, 1 / 4, 1 / 2, 1, 4 / 3, 2, 8 / 3, 3, 4, 16 / 3, 6, 8, 12, 16, 32]);
const LFO_FORM = Object.freeze(['dreieck', 'rechteck', 'zufall', 'rauschen']);
/** Der Regler, der das Tempo eines LFO gerade führt: im Takt die Teilung, sonst die Hertz. */
export const tempoRegler = (z) => (z.r.takt && Math.round(z.wert(z.r.takt)) > 0 ? z.r.takt : z.r.rate);

/**
 * So viele Takte zeigt das Bild: einen, und bei weniger als einem Umlauf je Takt (`je`) so viele, dass genau einer hineinpasst.
 * Klingt ein schneller LFO aus (`federt`), steht ein Viertel im Bild: Jede Linie ist dann ein Sechzehntel, und man sieht, wie
 * viele Bögen in eine Note passen.
 */
export const lfoSpanne = (je, federt = false) => (je > 0 && je < 1 ? 1 / je : federt && je > 4 ? 1 / 4 : 1);
/** Steht das Bild nicht über einem Takt, sagt es das: Seine Linien sind dann ganze oder halbe Takte oder Sechzehntel. */
export function spanneWort(g, z, je, federt = false) {
  const takte = lfoSpanne(je, federt);
  if (takte !== 1) schrift(g, z, takte < 1 ? '1/4 Takt' : `${takte} Takte`, z.b - 4, OBEN + 6, 'right');
}
/** Was nach einer Periode vom Ausschlag bleibt (`FEDER_REST` in `lethe.rs`); 1: Der LFO schwingt gleich weiter. */
export const federRest = (n) => (n > 0 ? Math.max(0.02, 1 - n) : 1);

/** Die Schwingung über die Breite: `perioden` Wellen der Form, `tiefe` 0..1 hoch; nach jeder bleibt der Teil `rest`. */
export function lfoKurve(form, perioden, tiefe, n = 320, rest = 1) {
  const p = [];
  let davor = null;
  for (let i = 0; i <= n; i += 1) {
    const x = i / n, v = wellenform(form, form === 'rauschen' ? x * perioden * 0.5 : x * perioden + (form === 'dreieck' ? 0 : 0.0001));
    const hoch = 0.45 * tiefe * rest ** (x * perioden);
    if (davor !== null && Math.abs(v - davor) > 0.9) p.push({ x, y: 0.5 + hoch * davor });
    p.push({ x, y: 0.5 + hoch * v });
    davor = v;
  }
  return p;
}
/** Wie hoch die Schwingung noch reicht, als zwei feine Linien darüber und darunter: das Band, das zur Ruhe kommt. */
export function zeichneFeder(g, z, perioden, tiefe, rest, an) {
  for (const seite of [1, -1]) {
    zug(g, z, Array.from({ length: 49 }, (_, i) => ({ x: i / 48, y: 0.5 + seite * 0.45 * tiefe * rest ** (i / 48 * perioden) })),
      { a: an ? 1 : 0.42, dick: an ? 1.5 : 1, farbe: an ? z.f.hell : z.f.licht });
  }
}
/** Was das Bild des LFO aus den Reglern liest. In Hertz ist 0,1 eine halbe Welle, 30 sind zwanzig; dazwischen wie am Knopf. */
function lfoStand(z) {
  const r = z.r, takt = lfoTakt(z), rest = r.feder ? federRest(z.wert(r.feder)) : 1;
  return {
    takt, rest, form: r.form ? LFO_FORM[Math.round(z.wert(r.form))] ?? 'dreieck' : 'dreieck',
    perioden: takt ? takt * lfoSpanne(takt, rest < 1) : 0.5 * 40 ** z.anteil(r.rate), tiefe: Math.max(...r.tiefen.map((id) => z.anteil(id))),
  };
}
/**
 * Wo der LFO gerade steht (0..1 über die Breite), wenn er mit der Note beginnt: Dann läuft der Punkt auf seiner Welle. `null`,
 * sobald Zeit und Wert nicht zusammenpassen, etwa nach einer Bindung: Die lässt ihn weiterschwingen.
 */
export function lfoStelle(form, umlaeufe, perioden, rest, w) {
  const x = umlaeufe / perioden;
  if (!(x >= 0 && x <= 1) || form === 'zufall' || form === 'rauschen') return null;
  return Math.abs(wellenform(form, umlaeufe) * rest ** umlaeufe - w) < 0.2 ? x : null;
}
const lfo = {
  raster(g, z) {
    const takt = lfoTakt(z);
    waagerecht(g, z, 0.5, z.f.gitter);
    for (const x of [0.25, 0.5, 0.75]) senkrecht(g, z, x, takt ? z.f.gitter : z.f.fein);
    spanneWort(g, z, takt, lfoStand(z).rest < 1);
  },
  kurve(g, z) {
    const r = z.r, { form, perioden, tiefe, rest } = lfoStand(z), hoch = 0.16 + 0.84 * tiefe;
    const an = beruehrt(z, r.rate, r.takt, r.form, r.neustart, ...r.tiefen);
    if (rest < 1 && !z.geist) zeichneFeder(g, z, perioden, hoch, rest, beruehrt(z, r.feder));
    zug(g, z, lfoKurve(form, perioden, hoch, Math.max(200, Math.round(z.b)), rest), { a: tiefe > 0.004 ? 1 : 0.4, farbe: an ? z.f.hell : z.f.licht, flaeche: tiefe > 0.004 ? 0.08 : 0, boden: 0.5 });
  },
  jetzt(g, z) {
    const w = z.live.innen?.lfo;
    if (!Number.isFinite(w) || !z.live.lebt) return;
    const { takt, form, perioden, tiefe, rest } = lfoStand(z), y = ort(z).y(0.5 + 0.45 * (0.16 + 0.84 * tiefe) * klemme(w, -1, 1));
    const jeNote = z.r.neustart && Math.round(z.wert(z.r.neustart)) === 1;
    const x = jeNote ? lfoStelle(form, z.live.innen.seitS * (takt ? takt / z.taktS() : z.wert(z.r.rate)), perioden, rest, w) : null;
    haar(g, 0, y, z.b, y, rgba(z.f.jetzt, 0.35));
    jetztPunkt(g, z, x === null ? z.b - 7 : x * z.b, y);
  },
  // Waagerecht das Tempo, senkrecht die Tiefe des Ziels, das am weitesten offen steht (bei keinem: das letzte, das Filter).
  griffe(z) {
    const tempo = tempoRegler(z), tiefe = z.r.tiefen.reduce((a, b) => (z.anteil(b) >= z.anteil(a) ? b : a));
    return [{ kennung: 'lfo', ids: [tempo, tiefe], flaeche: true, punkt: { x: 0.5 * z.b, y: null },
      rechne: (s, dx, dy) => [[tempo, z.ausAnteil(tempo, s.a[0] + dx / z.b)], [tiefe, z.ausAnteil(tiefe, s.a[1] - dy / 70)]] }];
  },
};
const lfoTakt = (z) => (z.r.takt ? LFO_JE_TAKT[Math.round(z.wert(z.r.takt))] ?? 0 : 0);

// ── Mischer ─────────────────────────────────────────────────────────────────────────────────────────────────────
const SUB_FORM = Object.freeze([['rechteck', 0.5, 0.5], ['rechteck', 0.25, 0.5], ['puls', 0.25, 0.25], ['sinus', 0.5, 0.5], ['sinus', 1, 0.5]]);
const quellen = {
  raster(g, z) {
    waagerecht(g, z, 0.5, z.f.gitter);
    for (let i = 1; i < z.n; i += 1) senkrecht(g, z, i / z.n, z.f.fein);
  },
  kurve(g, z) {
    z.r.quellen.forEach((q, i) => {
      const pegel = klemme(z.wert(q.id), 0, 1), an = beruehrt(z, q.id);
      const [form, tempo, breite] = q.sub ? SUB_FORM[Math.round(z.wert(q.sub))] ?? SUB_FORM[0] : [q.form, q.tempo?.(z.wert) ?? 1, q.breite ? klemme(z.wert(q.breite), 0.03, 0.97) : 0.5];
      const mitte = (i + 0.5) / z.n, weit = Math.min(0.36 / z.n, 46 / z.b), p = [];
      let davor = null;
      for (let k = 0; k <= 72; k += 1) {
        const v = wellenform(form, 0.0001 + k / 72 * 2 * tempo, breite), x = mitte - weit + 2 * weit * k / 72, y = 0.5 + 0.42 * pegel * v;
        if (davor !== null && Math.abs(v - davor) > 0.9) p.push({ x, y: p[p.length - 1].y });
        p.push({ x, y });
        davor = v;
      }
      zug(g, z, p, { a: pegel > 0.003 ? 0.5 + 0.5 * pegel : 0.28, farbe: an ? z.f.hell : z.f.licht, dick: an ? 2 : 1.5, flaeche: pegel > 0.003 ? 0.12 : 0, boden: 0.5 });
    });
  },
  griffe: (z) => z.r.quellen.map((q, i) => ({
    kennung: q.id, ids: [q.id], flaeche: true, punkt: { x: (i + 0.5) / z.n * z.b, y: null }, breite: z.b / z.n,
    rechne: (s, dx, dy) => [[q.id, s.w[0] - dy / 60]],
  })),
};

// ── Oszillator, Spiel ───────────────────────────────────────────────────────────────────────────────────────────
const oszillator = {
  raster(g, z) { waagerecht(g, z, 0.5, z.f.gitter); for (const x of [0.25, 0.5, 0.75]) senkrecht(g, z, x, z.f.fein); },
  kurve(g, z) {
    const { wert, r } = z;
    const p = oszillatorPunkte({ stimmung: wert(r.stimmung), breite: wert(r.breite), intervall: wert(r.intervall), osz2: 1, tonhub: wert(r.tonhub), tonzeit: wert(r.tonzeit),
      start: r.start ? Math.max(0, Math.round(wert(r.start)) - 1) / 4 : 0 }, Math.max(256, Math.round(z.b)));
    const zwei = beruehrt(z, r.intervall), eins = beruehrt(z, r.stimmung, r.breite), beide = beruehrt(z, r.tonhub, r.tonzeit);
    zug(g, z, p.zweite, { a: zwei || beide ? 0.9 : 0.42, dick: 1, farbe: zwei || beide ? z.f.hell : z.f.licht });
    zug(g, z, p, { farbe: eins || beide ? z.f.hell : z.f.licht, flaeche: 0.08, boden: 0.5 });
  },
};

// ── Schmutz ─────────────────────────────────────────────────────────────────────────────────────────────────────
/**
 * Zwei Perioden der Säge: Sie läuft `2^(ht/12)` mal je Periode und beginnt mit ihr neu (`riss` in `bausteine.rs`), die Rückführung
 * drückt sie an ihre Grenze. `dehnt`: um so viel läuft eine gealterte Stimme auseinander.
 */
export function rissKurve(ht, { rueck = 0, dehnt = 0 } = {}, n = 240) {
  const a = Math.max(1, 2 ** (ht / 12)), hart = 1 + 5 * klemme(rueck, 0, 1), norm = Math.tanh(hart), p = [];
  let davor = null;
  for (let i = 0; i <= n; i += 1) {
    const u = 2 * i / n * (1 + dehnt), v = 2 * frac(a * Math.min(frac(u), 0.99999)) - 1, y = 0.5 + 0.42 * (rueck > 0.001 ? Math.tanh(hart * v) / norm : v);
    if (davor !== null && Math.abs(v - davor) > 0.9) p.push({ x: i / n, y: p[p.length - 1].y });
    p.push({ x: i / n, y });
    davor = v;
  }
  return p;
}
const riss = {
  raster(g, z) { waagerecht(g, z, 0.5, z.f.gitter); senkrecht(g, z, 0.5, z.f.gitter); },
  kurve(g, z) {
    const { r, wert } = z, lies = (id) => (id ? wert(id) : 0), ab = lies(r.abstand), hub = lies(r.hub), rueck = lies(r.rueck), alter = lies(r.alter), n = Math.max(200, Math.round(z.b));
    if (alter > 0.005 && !z.geist) for (const s of [-1, 1]) zug(g, z, rissKurve(ab, { rueck, dehnt: s * 0.05 * alter }, n), { a: beruehrt(z, r.alter) ? 0.8 : 0.3, dick: 1, farbe: beruehrt(z, r.alter) ? z.f.hell : z.f.licht });
    if (Math.abs(hub) > 0.05 && !z.geist) zug(g, z, rissKurve(ab + hub, { rueck }, n), { a: beruehrt(z, r.hub) ? 1 : 0.4, dick: 1, strich: [4, 3], farbe: beruehrt(z, r.hub) ? z.f.hell : z.f.licht });
    zug(g, z, rissKurve(ab, { rueck }, n), { farbe: beruehrt(z, r.abstand, r.rueck) ? z.f.hell : z.f.licht, flaeche: 0.1, boden: 0.5 });
  },
  /** Jetzt: Die Filterhülle öffnet den Riss. */
  jetzt(g, z) {
    const h = z.live.innen?.filterhuelle, hub = z.r.hub ? z.wert(z.r.hub) : 0;
    if (!z.live.lebt || !Number.isFinite(h) || Math.abs(hub * h) < 0.05) return;
    zug(g, z, rissKurve(z.wert(z.r.abstand) + hub * h, { rueck: z.r.rueck ? z.wert(z.r.rueck) : 0 }, Math.max(160, Math.round(z.b / 2))), { farbe: z.f.jetzt, dick: 1.25 });
  },
  griffe: (z) => [{ kennung: 'riss', ids: [z.r.abstand, z.r.rueck ?? z.r.hub], flaeche: true, punkt: { x: 0.5 * z.b, y: null },
    rechne: (s, dx, dy) => [[z.r.abstand, s.w[0] + 24 * dx / z.b], [z.r.rueck ?? z.r.hub, s.w[1] - dy / 90 * (z.r.rueck ? 1 : 24)]] }],
};

// ── Charon ──────────────────────────────────────────────────────────────────────────────────────────────────────
const saeure = {
  raster(g, z) { waagerecht(g, z, 0.5, z.f.gitter); for (const x of [0.25, 0.5, 0.75]) senkrecht(g, z, x, z.f.fein); },
  kurve(g, z) {
    const { wert, r } = z, welle = charonWelle(wert), eckig = Math.round(wert(r.form)) === 1, perioden = 2.5 * 2 ** (wert(r.stimmung) / 12);
    const p = [], n = Math.max(200, Math.round(z.b));
    let davor = null;
    for (let i = 0; i <= n; i += 1) {
      const w = welle(0.0001 + perioden * i / n);
      if (davor !== null && Math.abs(w - davor) > 0.9) p.push({ x: i / n, y: p[p.length - 1].y });
      p.push({ x: i / n, y: klemme(0.5 + 0.4 * w, 0.02, 0.98) });
      davor = w;
    }
    // Der Unterton ist ein Sinus in der Bassoktave, hier für einen Ton in der Mitte der Linie: eine Oktave tiefer.
    const unter = r.unterton ? wert(r.unterton) : 0;
    if (unter > 0.003 || beruehrt(z, r.unterton)) {
      const an = beruehrt(z, r.unterton), tief = p.map((_, i) => ({ x: i / (p.length - 1), y: 0.5 - 0.36 * unter * Math.sin(Math.PI * perioden * i / (p.length - 1)) }));
      zug(g, z, tief, { farbe: an ? z.f.hell : z.f.licht, a: an ? 1 : 0.55, dick: an ? 2 : 1.25, flaeche: 0.14, boden: 0.5 });
    }
    // Am Rechteck ändert die Vorstufe nichts: Dann leuchtet unter ihrem Knopf auch nichts auf.
    zug(g, z, p, { farbe: beruehrt(z, r.stimmung, r.form) || (!eckig && beruehrt(z, r.vorstufe)) ? z.f.hell : z.f.licht, flaeche: 0.08, boden: 0.5 });
  },
};

// ── Verzerrung ──────────────────────────────────────────────────────────────────────────────────────────────────
const KENNARTEN = Object.freeze(['soft', 'hard', 'asym']);
/** Ein Sinus durch die Kennlinie, dahinter der Höhenregler als einpoliger Tiefpass (Grundton 110 Hz). */
export function verzerrterSinus({ driveDb, art, tonHz }, n = 240) {
  const d = 10 ** (Math.max(0, driveDb) / 20), aus = driveDb <= 0, k = 1 - Math.exp(-2 * Math.PI * Math.min(tonHz, 20000) / (110 * n / 2));
  const p = [];
  let y = 0;
  for (let i = -n; i <= n; i += 1) {
    const w = Math.sin(2 * Math.PI * i / (n / 2)), v = aus ? w * 0.75 : kennlinie(art, d * w * 0.75);
    y += k * (v - y);
    if (i >= 0) p.push({ x: i / n, y });
  }
  return p;
}
const verzerrung = {
  raster(g, z) { waagerecht(g, z, 0.5, z.f.gitter); const q = kennBreite(z); senkrecht(g, z, q, z.f.gitter); senkrecht(g, z, q / 2, z.f.fein); },
  kurve(g, z) {
    const { wert, r } = z, driveDb = wert(r.drive), art = KENNARTEN[Math.round(r.art ? wert(r.art) : 0)] ?? 'soft', q = kennBreite(z), d = 10 ** (Math.max(0, driveDb) / 20);
    const an = beruehrt(z, r.drive, r.art), kurve = [];
    for (let i = 0; i <= 60; i += 1) { const e = 2 * i / 60 - 1, v = driveDb > 0 ? kennlinie(art, d * e) : e; kurve.push({ x: q * i / 60, y: klemme(0.5 + 0.4 * v, 0.02, 0.98) }); }
    zug(g, z, kurve, { farbe: an ? z.f.hell : z.f.licht, dick: an ? 2 : 1.5 });
    const welle = verzerrterSinus({ driveDb, art, tonHz: r.ton ? wert(r.ton) : 20000 });
    zug(g, z, welle.map((p) => ({ x: q + (1 - q) * p.x, y: klemme(0.5 + 0.4 * p.y, 0.02, 0.98) })), { farbe: beruehrt(z, r.ton, r.drive, r.art) ? z.f.hell : z.f.licht, flaeche: 0.08, boden: 0.5 });
  },
};
/** Die Kennlinie steht in einem Quadrat links. */
const kennBreite = (z) => Math.min(0.42, (z.h - OBEN - UNTEN) * 1.25 / z.b);

// ── Makaria ─────────────────────────────────────────────────────────────────────────────────────────────────────
const SCHICHT = Object.freeze([null, -12, 7, 12, 19]);
const faecher = {
  raster(g, ganz) {
    const z = ganz.r.lage ? ueberLeiste(ganz) : ganz;
    for (const v of [-1, -0.5, 0, 0.5, 1]) senkrecht(g, z, 0.5 + 0.46 * v, v === 0 ? z.f.gitter : z.f.fein);
    waagerecht(g, z, 0.03, z.f.gitter);
  },
  kurve(g, ganz) {
    if (ganz.r.lage) tonleiste(g, ganz, ganz.r.lage);
    const z = ganz.r.lage ? ueberLeiste(ganz) : ganz;
    const { r } = z, o = ort(z), s = stimmen(z.wert), an = beruehrt(z, r.verstimmung), mix = beruehrt(z, r.mischung, 'elysion.open');
    // Die Hüllkurve des Fächers: eine Linie über die Köpfe der sieben Stimmen.
    const kopf = s.map((q) => ({ x: 0.5 + 0.46 * q.x, y: 0.03 + 0.86 * q.h })).sort((a, b) => a.x - b.x);
    zug(g, z, [{ x: kopf[0].x, y: 0.03 }, ...kopf, { x: kopf[6].x, y: 0.03 }], { a: 0.5, dick: 1, flaeche: 0.09 });
    if (z.geist) return;
    kopf.forEach((q, i) => {
      const hell = an || (mix && i !== 3);
      g.strokeStyle = rgba(hell ? z.f.hell : z.f.licht, 1);
      g.lineWidth = 2;
      g.lineCap = 'round';
      g.beginPath(); g.moveTo(o.x(q.x), o.y(0.03)); g.lineTo(o.x(q.x), o.y(q.y)); g.stroke();
    });
    // Die Schicht: dieselben Stimmen in einem anderen Ton, als kurze Striche von oben.
    const lage = SCHICHT[Math.round(z.wert(r.schicht))];
    if (lage === null || lage === undefined) return;
    const pegel = z.wert(r.schichtpegel), hell = beruehrt(z, r.schichtpegel, r.schicht);
    g.strokeStyle = rgba(hell ? z.f.hell : z.f.mess, hell ? 1 : 0.55);
    g.lineWidth = 1.5;
    for (const q of kopf) { g.beginPath(); g.moveTo(o.x(q.x), o.y(0.97)); g.lineTo(o.x(q.x), o.y(0.97 - 0.4 * pegel)); g.stroke(); }
    schrift(g, z, `${lage > 0 ? '+' : '−'}${Math.abs(lage)}`, z.b - 5, OBEN + 6, 'right');
  },
  griffe: (z) => [{
    kennung: 'faecher', ids: [z.r.verstimmung, z.r.mischung], flaeche: true, punkt: { x: 0.5 * z.b, y: null },
    rechne: (s, dx, dy) => [[z.r.verstimmung, s.w[0] + dx / (0.46 * z.b) * (s.x >= z.b / 2 ? 1 : -1)], [z.r.mischung, s.w[1] - dy / 90]],
  }],
};
/** Sechs Noten hintereinander: Mit dem Alter trifft jede ihre Stimmung ein wenig anders, höchstens drei Cent daneben (`elysion.rs`). */
const STREU = Object.freeze([0.3, -0.75, 0.55, -0.2, 0.95, -0.5]);
function alterung(g, z, id) {
  const o = ort(z), menge = z.wert(id), an = beruehrt(z, id), breit = Math.min(0.24 * z.b, 72), von = z.b - breit - 6, mitte = o.y(0.6), hub = 0.3 * (z.h - OBEN - UNTEN), je = breit / STREU.length;
  haar(g, von, mitte, von + breit, mitte, z.f.gitter);
  g.fillStyle = rgba(an ? z.f.hell : z.f.licht, an ? 1 : 0.75);
  STREU.forEach((v, i) => g.fillRect(von + je * i + 1, mitte - hub * menge * v - 1, je - 3, 2));
}
const buehne = {
  raster(g, z) {
    const o = ort(z), r = strahl(z);
    g.strokeStyle = z.f.gitter;
    g.lineWidth = 1;
    for (const k of [1, 0.6]) { g.beginPath(); g.arc(o.x(0.5), o.y(0.03), r * k, Math.PI, 2 * Math.PI); g.stroke(); }
    schrift(g, z, 'L', o.x(0.5) - r - 10, o.y(0.03), 'right');
    schrift(g, z, 'R', o.x(0.5) + r + 10, o.y(0.03));
  },
  kurve(g, z) {
    const o = ort(z), lang = strahl(z), an = beruehrt(z, z.r.breite, 'elysion.open'), ansch = beruehrt(z, z.r.anschlag), leise = 1 - 0.7 * z.wert(z.r.anschlag);
    for (const q of stimmen(z.wert)) {
      const w = -Math.PI / 2 + q.y * 0.46 * Math.PI, l = lang * (0.35 + 0.62 * q.h);
      const x = o.x(0.5) + Math.cos(w) * l, y = o.y(0.03) + Math.sin(w) * l;
      g.strokeStyle = rgba(an || ansch ? z.f.hell : z.f.licht, z.geist ? 0.3 : 0.95);
      g.lineWidth = z.geist ? 1 : 1.5;
      g.lineCap = 'round';
      g.beginPath(); g.moveTo(o.x(0.5), o.y(0.03)); g.lineTo(x, y); g.stroke();
      if (z.geist) continue;
      g.beginPath(); g.arc(x, y, 2.25, 0, 2 * Math.PI); g.fillStyle = rgba(an ? z.f.hell : z.f.licht, 1); g.fill();
      // Wie weit eine leise Note zurückfällt: der kräftige Teil des Strahls.
      const k = l * leise;
      g.strokeStyle = rgba(ansch ? z.f.hell : z.f.licht, ansch ? 0.75 : 0.4);
      g.lineWidth = ansch ? 5 : 4;
      g.beginPath(); g.moveTo(o.x(0.5), o.y(0.03)); g.lineTo(o.x(0.5) + Math.cos(w) * k, o.y(0.03) + Math.sin(w) * k); g.stroke();
    }
    if (z.r.alter && !z.geist) alterung(g, z, z.r.alter);
  },
  griffe: (z) => [{ kennung: 'buehne', ids: [z.r.breite], flaeche: true, punkt: { x: 0.5 * z.b, y: null },
    rechne: (s, dx) => [[z.r.breite, s.w[0] + dx / (0.4 * z.b) * (s.x >= z.b / 2 ? 1 : -1)]] }],
};
const strahl = (z) => Math.min(z.h - OBEN - UNTEN - 4, 0.44 * z.b);
/** Der Tonverlauf einer langen Note über drei Sekunden. */
export function vibratoKurve({ hz, tiefe, einsatzS, rampeS = 0.35, form = 'dreieck', dauerS = 3 }, n = 400) {
  const p = [];
  for (let i = 0; i <= n; i += 1) {
    const t = dauerS * i / n, u = klemme((t - einsatzS) / rampeS, 0, 1);
    p.push({ x: i / n, y: 0.5 + 0.44 * tiefe * u * wellenform(form, Math.max(0, t - einsatzS) * hz) });
  }
  return p;
}
const vibrato = {
  raster(g, z) { waagerecht(g, z, 0.5, z.f.gitter); for (const [x, wort] of [[1 / 3, '1 s'], [2 / 3, '2 s']]) { senkrecht(g, z, x, z.f.fein); if (z.b > 130) schrift(g, z, wort, x * z.b + 3, OBEN + 5); } },
  kurve(g, z) {
    // Zwei Bauarten: `einsatz` hält den Ton erst ruhig, `anstieg` (Makaria) blendet ab dem Anschlag ein und ist nach dieser Zeit voll da.
    // Die Linie steht am Einsatz oder dort, wo er voll ist.
    const { wert, r } = z, tiefe = z.anteil(r.tiefe) ** 0.6, zeit = r.anstieg ? wert(r.anstieg) : r.einsatz ? wert(r.einsatz) : r.einsatzS ?? 0.3;
    const verlauf = r.anstieg ? { einsatzS: 0, rampeS: Math.max(0.001, zeit) } : { einsatzS: zeit, rampeS: r.rampeS };
    const an = beruehrt(z, r.tempo, r.tiefe, r.einsatz, r.anstieg);
    zug(g, z, vibratoKurve({ hz: wert(r.tempo), tiefe, ...verlauf, form: r.form }, Math.max(300, Math.round(z.b * 1.5))), { farbe: an ? z.f.hell : z.f.licht, a: tiefe > 0.01 ? 1 : 0.45, flaeche: 0.08, boden: 0.5 });
    if (!z.geist && zeit > 0.02 && zeit < 3) senkrecht(g, z, zeit / 3, rgba(beruehrt(z, r.einsatz, r.anstieg) ? z.f.hell : z.f.licht, 0.5));
  },
  /** Wo die klingende Note steht: Man sieht, ob sie das Vibrato schon erreicht hat. Der Messwert trägt das Einblenden in sich; nach
   * drei Sekunden schwingt der Punkt am Rand weiter. */
  jetzt(g, z) {
    const { lfo: w, seitS } = z.live.innen ?? {}, tiefe = z.anteil(z.r.tiefe) ** 0.6;
    if (!Number.isFinite(w) || !Number.isFinite(seitS) || tiefe < 0.01) return;
    jetztPunkt(g, z, klemme(seitS / 3 * z.b, 5, z.b - 5), ort(z).y(0.5 + 0.44 * tiefe * w));
  },
};

// ── Ausgang ─────────────────────────────────────────────────────────────────────────────────────────────────────
/** Breite der Pegelsäule rechts. */
const SAEULE = 9;
const PEGEL_UNTEN = -48;
const pegelY = (db) => klemme((db - PEGEL_UNTEN) / -PEGEL_UNTEN, 0, 1);
/** Ein liegender Balken am unteren Rand des Ausgangs, von `von` bis `bis` (−1 bis 1) um seine Mitte. */
function querbalken(g, z, id, von, bis) {
  const an = beruehrt(z, id), halb = (z.b - SAEULE - 26) / 2, mitte = 4 + halb, y = z.h - UNTEN - 3;
  haar(g, mitte - halb, y, mitte + halb, y, z.f.gitter);
  haar(g, mitte, y - 3, mitte, y + 3, z.f.gitter);
  g.fillStyle = rgba(an ? z.f.hell : z.f.licht, z.geist ? 0.34 : an ? 1 : 0.75);
  g.fillRect(mitte + von * halb - 1, y - 1.5, (bis - von) * halb + 2, 3);
}
const ausgang = {
  /** Unten liegt die gemessene Schwingung fest am Takt (`takt-welle.js`); ihr Platz endet vor der Pegelsäule. */
  takt: true,
  raster(g, z) {
    if (!z.live.gemessen) waagerecht(g, z, 0.5, z.f.gitter);
    const o = ort(z), x = z.b - SAEULE - 4;
    g.fillStyle = z.f.fein;
    g.fillRect(x, OBEN, SAEULE, z.h - OBEN - UNTEN);
    for (const db of [-6, -12, -24, -36]) haar(g, x - 4, o.y(pegelY(db)), x - 1, o.y(pegelY(db)), z.f.gitter);
  },
  /** Im Stand die gerechnete Schwingung des ganzen Klangs, bis die erste Messung da ist. */
  kurve(g, z) {
    // Der eingestellte Pegel ist ein Zeiger neben der Säule, die Säule selbst ist die Messung. Unter der Hand füllt er sie und geht
    // quer durch die Welle; immer dort, sähe er wie ein ausschlagender Pegel aus und bei 0 dB wie ein Rahmen.
    const db = z.wert('pegelDb');
    if (Number.isFinite(db)) {
      const o = ort(z), y = o.y(pegelY(db)), xs = z.b - SAEULE - 4, an = beruehrt(z, 'pegelDb'), farbe = an ? z.f.hell : z.f.licht;
      if (an) { g.fillStyle = rgba(farbe, z.geist ? 0.2 : 0.55); g.fillRect(xs, y, SAEULE, z.h - UNTEN - y); haar(g, 0, y, xs - 14, y, rgba(farbe, 0.5)); }
      haar(g, xs - 14, y, xs - 5, y, rgba(farbe, z.geist ? 0.3 : an ? 1 : 0.7));
      g.fillStyle = rgba(farbe, z.geist ? 0.34 : 1); g.fillRect(xs - 3, y - 1, SAEULE + 6, 2);
      // Daneben schmal, wie laut die Spur in den gemeinsamen Raum geht: Der Send liegt hinter dem Pegel, darum gilt dieselbe Skala.
      const raum = z.wert('raum'), anRaum = beruehrt(z, 'raum');
      if (anRaum) haar(g, xs - 9.5, OBEN, xs - 9.5, z.h - UNTEN, z.f.gitter);
      if (raum > 0.001) {
        const yr = o.y(pegelY(db + 20 * Math.log10(raum)));
        g.fillStyle = rgba(anRaum ? z.f.hell : z.f.licht, z.geist ? 0.3 : anRaum ? 1 : 0.6); g.fillRect(xs - 11, yr, 3, z.h - UNTEN - yr);
      }
    }
    // Unter der Schwingung, was der Ausgang sonst noch stellt: die Breite nach beiden Seiten, der Ausgleich nach links leiser, nach rechts lauter.
    if (z.r.breite) { const a = klemme(z.anteil(z.r.breite), 0, 1); querbalken(g, z, z.r.breite, -a, a); }
    if (z.r.ausgleich) { const a = klemme(z.wert(z.r.ausgleich) / 24, -1, 1); querbalken(g, z, z.r.ausgleich, Math.min(0, a), Math.max(0, a)); }
    // Im Stück steht hier nur Gemessenes: Schweigt die Spur, bleibt die Mittellinie.
    const belegt = z.live.gemessen || z.live.laeuft;
    // Der Druck am Ausgang: eine Schwingung davor (gestrichelt) und danach. Steht die gemessene Welle im Bild, dann nur unter der Hand.
    if (z.hat('phlegethon.outputDriveDb')) {
      const druck = z.wert('phlegethon.outputDriveDb'), an = beruehrt(z, 'phlegethon.outputDriveDb'), weit = (z.b - SAEULE - 18) / z.b;
      if (belegt && !an) return;
      const welle = (f) => Array.from({ length: 121 }, (_, i) => ({ x: weit * i / 120, y: 0.5 + 0.44 * f(0.5 * Math.sin(2 * Math.PI * i / 120)) / 0.6 }));
      if (druck > 0.05) zug(g, z, welle((x) => x), { a: 0.5, dick: 1, strich: [2, 3], farbe: an ? z.f.hell : z.f.licht });
      zug(g, z, welle((x) => druckLinie(x, druck)), { farbe: an ? z.f.hell : z.f.licht, dick: an ? 2 : 1.5, flaeche: belegt ? 0 : 0.08, boden: 0.5 });
      return;
    }
    if (belegt || !['lethe', 'acid', 'tantalos', 'empusa'].includes(z.modell)) return;
    const w = welleNach(z.modell, z.wert, eckeBei(z.modell, z.wert, 0.6), 220), weit = (z.b - SAEULE - 18) / z.b;
    zug(g, z, Array.from(w, (v, i) => ({ x: weit * i / 219, y: 0.5 + 0.44 * v })), { flaeche: 0.08, boden: 0.5 });
  },
  /**
   * Dieselbe Ampel wie in jedem Pegel, nur steht Weiß für Grün: Am Gerät ist Weiß das Gemessene. Die Skala endet bei 0 dB,
   * darum wird darüber die ganze Säule rot.
   */
  jetzt(g, z) {
    const { spitzeDb, haltDb } = z.live, o = ort(z), x = z.b - SAEULE - 4, y = (db) => o.y(pegelY(db)), kopf = y(spitzeDb);
    const ton = { gut: z.f.mess, warn: z.f.jetzt, rot: z.f.schlecht }, zone = zoneVon(spitzeDb);
    g.fillStyle = rgba(zone === 'rot' ? ton.rot : ton.gut, 0.92);
    if (spitzeDb > PEGEL_UNTEN) g.fillRect(x, kopf, SAEULE, z.h - UNTEN - kopf);
    if (zone === 'warn') { g.fillStyle = rgba(ton.warn, 1); g.fillRect(x, kopf, SAEULE, y(DB_WARNUNG) - kopf); }
    if (haltDb > PEGEL_UNTEN) { g.fillStyle = rgba(ton[zoneVon(haltDb)], 1); g.fillRect(x, y(haltDb) - 1, SAEULE, 2); }
  },
  griffe: (z) => [{ kennung: 'pegel', ids: ['pegelDb'], flaeche: true, punkt: { x: z.b - 4 - SAEULE / 2, y: ort(z).y(pegelY(z.wert('pegelDb'))) },
    rechne: (s, dx, dy) => [['pegelDb', s.w[0] + PEGEL_UNTEN * dy / (z.h - OBEN - UNTEN)]] }],
};

/** Nur der Grund mit einer Mittellinie: für Gruppen, die (noch) kein eigenes Bild haben. */
const leer = { raster(g, z) { waagerecht(g, z, 0.5, z.f.fein); }, kurve() {} };

const BILDER = new Map(Object.entries({
  filter, huelle, lfo, quellen, oszillator, riss, saeure, verzerrung, faecher, buehne, vibrato, ausgang, leer,
}));

/** Ein weiteres Bild anmelden (`geraet-bild-*.js`). */
export function bildAnmelden(kennung, bild) { BILDER.set(kennung, bild); }
export const bildVon = (kennung) => BILDER.get(kennung) ?? leer;
export const bildWerkzeug = Object.freeze({ OBEN, UNTEN, satt, balken, zug, haar, senkrecht, waagerecht, schrift, punkt, jetztPunkt, beruehrt, rgba, ort, dbY, tonleiste, ueberLeiste, vorzeichen, zweiseitig, vorstufe });
export { verstimmung };
