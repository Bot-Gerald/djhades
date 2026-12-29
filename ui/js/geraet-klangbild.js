// Was hinter den Bildern der Tongeräte steht: die Rechnungen, die mehrere Bilder teilen.
//
//   Filter      `filterBei` in dB an einer Frequenz, je Modell so wie die Engine filtert; `eckeBei`: wo seine Ecke steht;
//               `filterLauf`: dasselbe Filter Wert für Wert
//   Schwingung  `welleNach`: Oszillatoren, Vorstufe und dieses Filter über einige Perioden
//   Stimmen     `stimmen`: Verstimmung und Lage der sieben Sägezähne
//   Verlauf     `maleFahrt` für Styx (Pegel, Filter, Tonhöhe in Takten)
//   Messung     `klangStand` hält, was die Engine an der Spur misst: der Klang von jetzt und seine gehaltene Spitze
import { BAENDER, STILL_DB } from './abgriff.js';
import { klangfarbeDb } from './chor-bilder.js';
import { FILTER_MAX_HZ, FILTER_MIN_HZ, filterDb, kennlinie, styxKurve, verstimmung } from './geraet-anzeige.js';
import { RISS_OKT, phasenfilterDb, phasenwelle } from './empusa-modell.js';
import { legeWort } from './leinwand-wort.js';
import { FEDER_OKT, saitenfilterDb, saitenwelle } from './saiten-modell.js';

export const klemme = (x, a, b) => Math.min(b, Math.max(a, x));

/** Rand der Zeichenfläche oben und unten (unten stehen die Zahlen). */
const OBEN = 9;
const UNTEN = 17;

/** Stelle einer Frequenz auf der Achse 20 Hz … 20 kHz (0..1). */
export const hzZuX = (hz) => Math.log(Math.max(1, hz) / FILTER_MIN_HZ) / Math.log(FILTER_MAX_HZ / FILTER_MIN_HZ);
export const xZuHz = (x) => FILTER_MIN_HZ * (FILTER_MAX_HZ / FILTER_MIN_HZ) ** klemme(x, 0, 1);

const anteil = (x) => klemme(x || 0, 0, 1);
const stufe = (wert, id) => Math.round(wert(id) || 0);
const rueckfall = (t, tau) => Math.exp(-Math.max(0, t) / Math.max(1e-3, tau));

/** Güte der resonanten Stufe aus der Resonanz, je Gerät auf eigener Bahn: Makaria mit 24 und 12 dB, die Klangbänke. */
const GUETE = Object.freeze({
  vier: (r) => 1.3066 * (8 / 1.3066) ** r,
  zwei: (r) => 0.7071 * (8 / 0.7071) ** r,
  bank: (r) => 1.3066 * 0.18 ** -r,
});
/** „Bass halten“ von Lethe: Aus gleicht die Hälfte des Bassverlusts aus, an den ganzen. */
const letheHalten = (wert) => 0.5 + 0.5 * stufe(wert, 'lethe.bassHold');

/** Ein Hochpass erster Ordnung als komplexe Zahl. */
const hoch1 = (hz, ecke) => { const x = hz / ecke, n = 1 + x * x; return [x * x / n, x / n]; };
/**
 * Charons Leiter in dB (`leiter.rs`): vier gekoppelte Stufen, darum dämpft sie schon weit unter der Ecke, und die Resonanz nimmt ihr
 * den Bass. Der Diodenkern hat dazu Hochpässe vor, hinter und in der Rückführung. Die Rückführung sättigt; bei vollem Pegel bleiben
 * ihr drei Viertel.
 */
export function charonDb(hz, ecke, r, diode, rueck = 0.75 * anteil(r)) {
  const k = rueck;
  if (!diode) {
    const w = Math.sqrt(2.5) * hz / ecke, q = w * w;
    return 20 * Math.log10(5 / Math.hypot(q * q - 21 * q + 5 + 37.125 * k, 20 * w - 8 * w * q));
  }
  const y = Math.SQRT1_2 * hz / ecke, a = 1 - y * y, h = hoch1(hz, 150);
  const nenner = Math.hypot(8 * (a * a - 4 * y * y) - 8 * a + 1 + 17 * k * h[0], 32 * y * a - 16 * y + 17 * k * h[1]);
  return 20 * Math.log10((1 + anteil(r)) * Math.hypot(...hoch1(hz, 44.486)) * Math.hypot(...hoch1(hz, 24.167)) / nenner);
}

/**
 * Dieselbe Kurve für einen leisen Ton (ein Fünfzigstel des Vollausschlags). Kurz vor dem Pfeifen hält die Sättigung ihn fest.
 */
export function charonLeiseDb(hz, ecke, wert) {
  const r = anteil(wert('filter.resonance')), diode = stufe(wert, 'acid.kern') === 1, hart = 1 + 3 * anteil(wert('acid.bite'));
  const grenze = 0.5 * hart ** -0.75;
  return charonDb(hz, ecke, r, diode, Math.min(r * grenze / (grenze / hart + 0.0155), diode ? 0.97 : 1.08));
}
/** Der Druck am Ausgang der Wellentafel, wortgleich zu `saettiger` in `phlegethon.rs`: `x` hinein, `db` 0 bis 24. */
export function druckLinie(x, db) {
  if (!(db > 0)) return x;
  const g = 10 ** (db / 20), menge = Math.min(db / 3, 1), pegel = Math.sqrt((1 / (g * g) + 0.09) / 1.09), c = klemme(0.5 * g * x, -1.5, 1.5);
  return (1 - menge) * x + 2 * pegel * menge * (c - 4 / 27 * c ** 3);
}
/** „Schreien“: So viele Oktaven wandert die Ecke bei einem mittellauten Ton im Takt der Schwingung auf und ab (`charon.rs`, höchstens fünf). */
export const schreiHub = (wert) => { const rueck = 0.2; return 5 * anteil(wert('acid.scream')) * 2 * rueck / (1 + rueck); };

/** Die Filterkurve in dB an `hz` bei der Eckfrequenz `ecke` (die auf der Spitze der Hüllkurve höher liegt). */
export function filterBei(modell, wert, hz, ecke) {
  const res = anteil(wert('filter.resonance'));
  if (modell === 'acid') return charonDb(hz, ecke, res, stufe(wert, 'acid.kern') === 1);
  if (modell === 'lethe') {
    const k = 4.2 * res, db = filterDb(hz, ecke, res, 'vierpol') + 20 * Math.log10((1 + letheHalten(wert) * k) / (1 + 0.5 * k));
    // 12 dB/Okt.: derselbe Vierpol, abgegriffen hinter dem zweiten Glied (`lethe.rs`).
    return Math.round(wert('lethe.filterSlope')) === 1 ? db + 10 * Math.log10(1 + (hz / Math.max(1, ecke)) ** 2) * 2 : db;
  }
  if (modell === 'elysion') {
    const art = Math.round(wert('elysion.filterMode'));
    const unten = -10 * Math.log10(1 + (wert('elysion.lowCutHz') / hz) ** 4);
    if (art === 0) return filterDb(hz, ecke, res, '', GUETE.vier(res)) + unten;
    if (art === 3) return filterDb(hz, ecke, res, 'hp24', GUETE.vier(res)) + unten;
    const x = hz / Math.max(1, ecke);
    const q = GUETE.zwei(res);
    const nenner = (1 - x * x) ** 2 + (x / q) ** 2;
    const zaehler = art === 2 ? (x / q) ** 2 : art === 4 ? x ** 4 : 1;
    return 10 * Math.log10(Math.max(1e-9, zaehler / nenner)) + unten;
  }
  if (modell === 'bank') return filterDb(hz, ecke, res, '', GUETE.bank(res)) - 10 * Math.log10(1 + (wert('filter.lowCutHz') / hz) ** 4);
  if (modell === 'chor') {
    return klangfarbeDb(hz, { farbe: wert('sample.color'), kraft: wert('sample.dynamics'), tiefpass: ecke, resonanz: res,
      hochpass: wert('filter.lowCutHz'), waerme: wert('sample.warmth'), groesse: wert('sample.sizeSemitones') });
  }
  if (modell === 'tantalos') return saitenfilterDb(hz, ecke, res);
  if (modell === 'empusa') return phasenfilterDb(hz, ecke, res);
  return filterDb(hz, ecke, res);
}

/** Charons Diodenkern zieht von der Hülle ein Drittel ab: Er ruht unter der eingestellten Ecke und öffnet weniger weit. */
const RUHE_DIODE = 0.32;
/** Wie weit die Hüllkurve das Filter über die eingestellte Ecke öffnet, in Oktaven. Charons Akzent zählt nicht mit: Er wirkt nur auf
 * betonten Schritten (`charonEcke`). */
export function hubOkt(modell, wert) {
  if (modell === 'lethe') return wert('lethe.envOctaves');
  if (modell === 'elysion') return wert('elysion.envOctaves');
  if (modell === 'bank' || modell === 'chor') return wert('filter.envOctaves');
  // Bei Tantalos öffnet die Feder: So weit steht das Filter beim Anschlag über der eingestellten Ecke.
  if (modell === 'tantalos') return FEDER_OKT * anteil(wert('tantalos.spring'));
  // Bei Empusa reißt jeder Anschlag es auf: bei Anschlag 100 so weit, leiser halb so weit, härter noch eine Oktave mehr.
  if (modell === 'empusa') return RISS_OKT;
  return wert('acid.envOctaves') * (stufe(wert, 'acid.kern') === 1 ? 1 - RUHE_DIODE : 1);
}
/** „Tonfolge“: um so viele Oktaven rückt die Ecke bei der Note `note` (MIDI). Lethe und Charon zählen ab C3, Makaria ab C4. */
export const tonfolgeOkt = (modell, wert, note) => (wert('filter.keyTrack') || 0) * (note - (modell === 'elysion' ? 60 : 48)) / 12;

/** Charons Ecke in Hertz, wenn die Hülle auf `e` (0..1) und der Akzent auf `w` steht (`charon.rs`, `filterfrequenz`); `dunkel` ist der
 * Teil ihres Hubs, den ein leiser Anschlag übrig lässt. */
export function charonBei(wert, e, w = 0, okt = 0, dunkel = 1) {
  const diode = stufe(wert, 'acid.kern') === 1, unten = !diode ? 20 : stufe(wert, 'acid.filterweg') === 1 ? 60 : 200;
  return klemme(wert('filter.baseHz') * 2 ** (wert('acid.envOctaves') * dunkel * (e - (diode ? RUHE_DIODE : 0)) + (diode ? 1 : 2.4) * w + okt), unten, 18000);
}
/**
 * Dieselbe Ecke `t` Sekunden nach dem Anschlag, `okt` für die Tonfolge. Auf einem betonten Schritt fällt die Hülle mit der Akzentzeit, und
 * zwei Glätter laufen ihr nach: ein schneller und der Sog, zwischen ihnen mischt die Resonanz.
 */
export function charonEcke(wert, t, betont = false, okt = 0) {
  if (!betont) return charonBei(wert, rueckfall(t, wert('acid.decaySeconds')), 0, okt);
  const tau = Math.max(1e-3, wert('acid.accentDecaySeconds')), e = rueckfall(t, tau), r = anteil(wert('filter.resonance'));
  const nach = (s) => (Math.abs(tau - s) < 1e-6 ? t / tau * e : tau / (tau - s) * (e - Math.exp(-t / s)));
  return charonBei(wert, e, wert('acid.accentAmount') * ((1 - r) * nach(0.001) + r * nach(stufe(wert, 'acid.sweepSpeed') === 1 ? 0.147 : 0.024)), okt);
}

/** Charons Ecke dort, wo ein betonter Schritt das Filter am weitesten öffnet: kurz nach dem Anschlag, während der Sog noch steigt. */
export function charonAkzentEcke(wert) {
  let hoch = 0;
  for (let i = 0; i <= 60; i += 1) hoch = Math.max(hoch, charonEcke(wert, 0.12 * (i / 60) ** 2, true));
  return hoch;
}

/** Wohin „Offen“ bei Makaria die Ecke zieht, je Filterart (`elysion.rs`). */
const OFFEN_HZ = Object.freeze([18000, 18000, 5000, 30, 30]);
/** Die Ecke in Hertz, wenn die Hüllkurve auf `e` steht: 0 in Ruhe, 1 auf der Spitze; `okt` für die Tonfolge. */
export function eckeBei(modell, wert, e, okt = 0) {
  if (modell === 'acid') return charonBei(wert, e, 0, okt);
  return klemme(grundEcke(modell, wert, okt) * 2 ** (e * hubOkt(modell, wert)), FILTER_MIN_HZ, modell === 'lethe' ? 18000 : FILTER_MAX_HZ);
}
/** Die eingestellte Ecke, bei der die Kurve und ihr Griff stehen; bei Makaria zieht „Offen“ sie zum offenen Ende. */
export function grundEcke(modell, wert, okt = 0) {
  const hz = wert('filter.baseHz') * 2 ** okt, offen = modell === 'elysion' ? anteil(wert('elysion.open')) : 0;
  return offen ? hz ** (1 - offen) * OFFEN_HZ[stufe(wert, 'elysion.filterMode')] ** offen : hz;
}

// ── Wert für Wert ────────────────────────────────────────────────────────────────────────────────────────────────

/** Ein Glied zweiter Ordnung, zustandsvariabel und verzögerungsfrei gelöst; `g` darf sich je Wert ändern. */
export function glied(guete, art) {
  const k = 1 / guete;
  let u = 0, v = 0;
  return (x, g) => {
    const a = 1 / (1 + g * (g + k)), v3 = x - v, v1 = a * u + g * a * v3, v2 = v + g * v1;
    u = 2 * v1 - u;
    v = 2 * v2 - v;
    return art === 'tief' ? v2 : art === 'band' ? k * v1 : x - k * v1 - v2;
  };
}

/** Charons Leiter (`leiter.rs`): Eingang, vier gekoppelte Stufen und die gesättigte Rückführung, ohne Verzögerung gelöst. */
function leiterLauf(diode, r, biss, fs) {
  const koeff = (hz) => { const g = Math.tan(Math.PI * hz / fs); return g / (1 + g); };
  const hochpass = (hz) => { const c = koeff(hz); let s = 0; return (x) => { const v = (x - s) * c, tief = v + s; s = tief + v; return x - tief; }; };
  const vor = hochpass(44.486), hinter = hochpass(24.167), hart = 1 + 3 * biss, grenze = 0.5 * hart ** -0.75, knie = grenze / hart;
  const c0 = koeff(150), durch = diode ? 1 - c0 : 1, k = (diode ? 17 : 37.125) * r;
  const s = [0, 0, 0, 0], d = [0, 0, 0, 0], b = [0, 0, 0, 0], v = [0, 0, 0, 0];
  let rueck = 0;
  return (x, ecke) => {
    const g = Math.tan(Math.PI * Math.min(ecke, 0.4 * fs) / fs) / Math.sqrt(diode ? 2 : 2.5), haupt = 1 + 2 * g;
    d[0] = haupt;
    b[0] = s[0] + (diode ? g * vor(x) : 5 * g * x);
    v[0] = g;
    for (let i = 1; i < 4; i += 1) {
      const m = (diode && i === 3 ? 2 * g : g) / d[i - 1];
      d[i] = haupt - m * g;
      b[i] = s[i] + m * b[i - 1];
      v[i] = m * v[i - 1];
    }
    b[3] /= d[3];
    v[3] /= d[3];
    for (let i = 2; i >= 0; i -= 1) { b[i] = (b[i] + g * b[i + 1]) / d[i]; v[i] = (v[i] + g * v[i + 1]) / d[i]; }
    if (diode) for (let i = 0; i < 4; i += 1) b[i] += durch * rueck * v[i];
    const a = Math.abs(b[3]), q = knie * (1 + durch * k * v[3] * hart) - a, z = Math.sign(b[3]) * (Math.sqrt(q * q + 4 * knie * a) - q) / 2;
    const h = grenze * z / (knie + Math.abs(z));
    let y = 0;
    for (let i = 0; i < 4; i += 1) { y = b[i] - durch * k * v[i] * h; s[i] = 2 * y - s[i]; }
    if (!diode) return y;
    rueck += 2 * c0 * (k * h - rueck);
    return hinter(y) * (1 + r);
  };
}

/** Lethes Vierpol (`lethe.rs`) hinter der Vorstufe; sein Eingang sättigt weich. */
function vierpolLauf(wert, r, fs) {
  const k = 4.2 * r, vor = 0.5 * 10 ** ((wert('lethe.driveDb') || 0) / 20), mass = 1 + letheHalten(wert) * k, ab = stufe(wert, 'lethe.filterSlope') === 1 ? 1 : 3;
  const weich = (x) => (Math.abs(x) >= 3 ? Math.sign(x) : x * (27 + x * x) / (27 + 9 * x * x)), s = [0, 0, 0, 0];
  return (quelle, ecke) => {
    const g = Math.tan(Math.PI * Math.min(ecke, 0.4 * fs) / fs), G = g / (1 + g), x = vor * quelle;
    const S = (((s[0] * G + s[1]) * G + s[2]) * G + s[3]) / (1 + g);
    let y = weich(x - k * (G ** 4 * x + S) / (1 + k * G ** 4)), aus = 0;
    for (let i = 0; i < 4; i += 1) {
      const v = (y - s[i]) * G;
      y = v + s[i];
      s[i] = y + v;
      if (i === ab) aus = y;
    }
    return aus * mass;
  };
}

/** Das Filter eines Synths Wert für Wert, wie die Engine es laufen lässt; `ecke` darf wandern. `grundHz`: der gespielte Ton. */
export function filterLauf(modell, wert, fs, grundHz) {
  const r = anteil(wert('filter.resonance'));
  if (modell === 'acid') return leiterLauf(stufe(wert, 'acid.kern') === 1, r, anteil(wert('acid.bite')), fs);
  if (modell === 'lethe') return vierpolLauf(wert, r, fs);
  // Makaria: ein Hochpass am Grundton oder am Low-Cut, dahinter die gewählte Filterart.
  const [art, steil] = [['tief', 24], ['tief', 12], ['band', 12], ['hoch', 24], ['hoch', 12]][stufe(wert, 'elysion.filterMode')] ?? ['tief', 24];
  const grad = (hz) => Math.tan(Math.PI * klemme(hz, 20, 0.45 * fs) / fs), unten = glied(0.7071, 'hoch'), gUnten = grad(Math.max(grundHz, wert('elysion.lowCutHz') || 20));
  const kette = steil === 24 ? [glied(GUETE.vier(r), art), glied(0.5412, art)] : [glied(GUETE.zwei(r), art)];
  return (x, ecke) => { const g = grad(ecke); return kette.reduce((y, f) => f(y, g), unten(x, gUnten)); };
}

/** Tastgrad von Charons Rechteck (`charon.rs`). */
export const CHARON_TASTGRAD = 0.4688;
/** Charons Quelle an der Phase `p` (Perioden): Die Vorstufe formt nur die Säge, das Rechteck steht schon an seinen Grenzen. */
export function charonWelle(wert) {
  if (stufe(wert, 'acid.waveform') === 1) return (p) => (p - Math.floor(p) < CHARON_TASTGRAD ? 1 : -1) + 1 - 2 * CHARON_TASTGRAD;
  const d = 10 ** (Math.max(0, wert('acid.overdriveDb') || 0) / 20);
  return (p) => { const x = 2 * (p - Math.floor(p)) - 1; return d * x / (1 + (d - 1) * Math.abs(x)); };
}

const PERIODE = 640;
const GRUND_HZ = 55;

/** Eine Stichprobe der Quelle vor dem Filter, `t` in Perioden des Grundtons. */
function quelle(modell, wert) {
  if (modell === 'acid') return charonWelle(wert);
  const saege = (p) => 2 * (p - Math.floor(p)) - 1;
  const eck = (p, w) => (p - Math.floor(p) < w ? 1 : -1);
  const [a, b, c, d] = ['lethe.sawLevel', 'lethe.pulseLevel', 'lethe.osc2Level', 'lethe.subLevel'].map(wert);
  const zwei = 2 ** (wert('lethe.osc2Semitones') / 12);
  const w = klemme(wert('lethe.pulseWidth'), 0.05, 0.95);
  const art = Math.round(wert('lethe.subMode'));
  const unten = [(t) => eck(t / 2, 0.5), (t) => eck(t / 4, 0.5), (t) => eck(t / 4, 0.25) + 0.5,
    (t) => Math.sin(Math.PI * t), (t) => Math.sin(2 * Math.PI * t)][art] ?? ((t) => eck(t / 2, 0.5));
  return (t) => a * saege(t) + b * (eck(t, w) - 2 * w + 1) + c * saege(t * zwei) + d * unten(t);
}

/** Charons Drive hinter Filter und Verstärker an der Kennlinie der Engine; bei 0 dB geht der Wert durch. */
export function charonDrive(wert) {
  const db = wert('acid.driveDb') || 0, d = 10 ** (db / 20), art = ['soft', 'hard', 'asym'][stufe(wert, 'acid.driveArt')];
  return db > 0 ? (y) => kennlinie(art, d * y) : (y) => y;
}

/**
 * Anderthalb Schwingungen des Klangs hinter dem Filter bei der Eckfrequenz `ecke`, `n` Werte in −1..1. Das Bild zeigt die Form:
 * Seine Höhe ist voll und schrumpft erst, wenn das Filter fast alles nimmt.
 */
export function welleNach(modell, wert, ecke, n = 360) {
  if (modell === 'tantalos') return saitenwelle(wert, ecke, n);
  if (modell === 'empusa') return phasenwelle(wert, ecke, n);
  const q = quelle(modell, wert);
  const fs = GRUND_HZ * PERIODE;
  const filtern = filterLauf(modell, wert, fs, GRUND_HZ), nach = modell === 'acid' ? charonDrive(wert) : (y) => y;
  const start = PERIODE * 8;
  // Knapp vor der Flanke bei anderthalb Perioden.
  const ende = start + Math.round(PERIODE * 1.48);
  const aus = new Float32Array(n);
  let spitze = 1e-6;
  let laut = 1e-6;
  const laenge = ende - start;
  let j = 0;
  // Bis einschließlich `ende`: Sonst bliebe der letzte Wert leer, und die Welle fiele am Rand auf die Mittellinie.
  for (let i = 0; i <= ende; i += 1) {
    const x = q(i / PERIODE), y = nach(filtern(x, ecke));
    if (i < start) continue;
    spitze = Math.max(spitze, Math.abs(x));
    laut = Math.max(laut, Math.abs(y));
    while (j < n && Math.floor(j * laenge / (n - 1)) <= i - start) { aus[j] = y; j += 1; }
  }
  const mass = 1 / Math.max(laut, 0.06 * spitze);
  for (let i = 0; i < n; i += 1) aus[i] = (Number.isFinite(aus[i]) ? aus[i] : 0) * mass;
  return aus;
}

// ── Makaria: sieben Stimmen ──────────────────────────────────────────────────────────────────────────────────────

/** Frequenzversätze und Lagen der sieben Sägen wie in `geraete/elysion.rs` (Bild „Fächer“ in geraet-anzeige.js). */
const VERSATZ = Object.freeze([-0.11002313, -0.06288439, -0.01952356, 0, 0.01991221, 0.06216538, 0.10745242]);
const LAGE = Object.freeze([-1, 0.61, -0.24, 0, 0.24, -0.61, 1]);
const CENT_MAX = 180;
/** Cent → −1..1, um die Mitte gespreizt: ±5 Cent sind das, worauf es ankommt. */
const centX = (c) => Math.sign(c) * Math.sqrt(Math.min(1, Math.abs(c) / CENT_MAX));
const centVon = (i, detune) => 1200 * Math.log2(1 + VERSATZ[i] * verstimmung(detune));

/** Die Stimmen als `{ x, y, h }`: x −1..1 (Verstimmung), y −1..1 (Lage, rechts oben), h 0..1 (Pegel). „Offen“ fährt die Mischung zu
 * den Seiten und die Breite ganz auf. */
export function stimmen(wert) {
  const offen = anteil(wert('elysion.open')), m = anteil(wert('elysion.mix')), b = anteil(wert('elysion.width'));
  const mix = m + 0.7 * offen * (1 - m), breite = b + offen * (1 - b);
  const mitte = -0.55366 * mix + 0.99785;
  const seite = -0.73764 * mix * mix + 1.2841 * mix + 0.044372;
  const oben = Math.max(mitte, seite, 1e-6);
  return VERSATZ.map((_, i) => ({ x: centX(centVon(i, wert('elysion.detune'))), y: LAGE[i] * breite,
    h: (i === 3 ? mitte : seite) / oben }));
}

// ── Zeichnen ─────────────────────────────────────────────────────────────────────────────────────────────────────

const rgba = (f, a) => `rgba(${f[0]},${f[1]},${f[2]},${klemme(a, 0, 1).toFixed(3)})`;
const kante = (x) => Math.round(x) + 0.5;

/** Eine Linie, auf Wunsch mit einer flachen Füllung bis `boden`. `punkte`: flache Liste x, y in CSS-Pixeln. */
function linie(g, punkte, o) {
  const w = new Path2D();
  for (let i = 0; i < punkte.length; i += 2) (i ? w.lineTo(punkte[i], punkte[i + 1]) : w.moveTo(punkte[0], punkte[1]));
  if (o.fuellung) {
    const f = new Path2D(w);
    f.lineTo(punkte[punkte.length - 2], o.boden);
    f.lineTo(punkte[0], o.boden);
    f.closePath();
    g.fillStyle = rgba(o.farbe, o.fuellung);
    g.fill(f);
  }
  g.lineJoin = 'round';
  g.lineCap = 'round';
  g.strokeStyle = rgba(o.farbe, o.deckung ?? 1);
  g.lineWidth = o.breite;
  g.setLineDash(o.strich ?? []);
  g.stroke(w);
  g.setLineDash([]);
}

/** Der Griffpunkt: 10 px, in der Hand 12. */
function griffpunkt(g, x, y, farbe, grund, an) {
  g.beginPath();
  g.arc(x, y, an ? 6 : 5, 0, 2 * Math.PI);
  g.fillStyle = rgba(grund, 1);
  g.fill();
  g.strokeStyle = rgba(farbe, 1);
  g.lineWidth = 2;
  g.stroke();
  if (an) { g.beginPath(); g.arc(x, y, 2, 0, 2 * Math.PI); g.fillStyle = rgba(farbe, 1); g.fill(); }
}

const SCHRIFT = '11px "Segoe UI Variable", "Segoe UI", system-ui, sans-serif';

/** Eine senkrechte oder waagerechte Haarlinie. */
function haar(g, x0, y0, x1, y1, farbe) {
  g.strokeStyle = farbe;
  g.lineWidth = 1;
  g.beginPath();
  g.moveTo(x0, y0);
  g.lineTo(x1, y1);
  g.stroke();
}

const feld = (von, bis, h) => ({ x: Math.round(von), y: OBEN, b: Math.round(bis) - Math.round(von), h: h - OBEN - UNTEN });

// ── Was die Engine an der Spur misst ─────────────────────────────────────────────────────────────────────────────

/** Rückfall des Spektrums, seiner gehaltenen Spitzen und der gehaltenen Schwingung in dB je Sekunde; ein Byte in dB. */
const FALL_DB = 90, HALT_FALL_DB = 16, WELLE_FALL_DB = 9, BYTE_DB = 96 / 255;
/** So lange (ms) bleibt die letzte Schwingung nach dem Ton stehen. */
const STEHT_MS = 4000;

/**
 * Der Stand des Klangbilds. An der gehaltenen Spitze misst sich die Höhe, darum füllt eine leise Spur das Feld wie
 * eine laute, und ein Ton klingt sichtbar aus.
 */
export function klangStand() {
  const band = new Float32Array(BAENDER), halt = new Float32Array(BAENDER);
  return {
    band, halt, welle: null, hoehe: 0, gehalten: null, gehaltenDb: STILL_DB, spitzeDb: STILL_DB, lebt: false, zeit: 0, gehoert: 0,
    /** Eine andere Quelle: Nichts vom vorigen Klang bleibt stehen. */
    leere() {
      band.fill(0);
      halt.fill(0);
      Object.assign(this, { welle: null, hoehe: 0, gehalten: null, gehaltenDb: STILL_DB, spitzeDb: STILL_DB, lebt: false, gehoert: 0 });
    },
    /** Nimmt ein Messbild; `false`, wenn danach nichts mehr zu zeigen ist. */
    nimm(d, jetzt) {
      const dt = klemme((jetzt - this.zeit) / 1000, 0, 0.1);
      const war = this.lebt;
      this.zeit = jetzt;
      for (let i = 0; i < BAENDER; i += 1) {
        const v = d.da ? d.spektrum[i] : 0;
        band[i] = Math.max(v, band[i] - FALL_DB / BYTE_DB * dt);
        halt[i] = Math.max(v, halt[i] - HALT_FALL_DB / BYTE_DB * dt);
      }
      const db = d.da ? Math.max(d.spitzeL, d.spitzeR) : STILL_DB;
      this.spitzeDb = Math.max(db, this.spitzeDb - 24 * dt);
      this.gehaltenDb -= WELLE_FALL_DB * dt;
      this.welle = null;
      if (d.da && d.welleSpitze > 0) {
        // Die Punkte füllen immer ±127; ihre wahre Höhe steht in `welleSpitze` (`liesBild`).
        const w = 20 * Math.log10(d.welleSpitze);
        if (w >= this.gehaltenDb) { this.gehaltenDb = w; this.gehalten = d.welle; }
        this.welle = d.welle;
        this.hoehe = 10 ** ((w - this.gehaltenDb) / 20);
        this.gehoert = jetzt;
      }
      this.lebt = jetzt - this.gehoert < STEHT_MS && this.gehoert > 0;
      if (!this.lebt) { this.gehalten = null; this.gehaltenDb = STILL_DB; }
      return this.lebt || war;
    },
  };
}

// ── Styx: der Verlauf in Takten ──────────────────────────────────────────────────────────────────────────────────

/** Das Bild der Fahrt reicht über so viele Takte (1, 2, 4 … 32), damit der Gipfel höchstens bei drei Vierteln steht. */
export function taktFenster(dauerTakte) {
  for (const n of [0.5, 1, 2, 4, 8, 16, 32]) if (dauerTakte <= n * 0.8) return n;
  return 64;
}

/** Stelle und Werte der Fahrt an `t` Sekunden: Pegel in dB, Filter in Hz, Ton in Halbtönen. */
export function fahrtBei(klangart, wert, t) {
  const dauer = Math.max(0.01, wert('styx.timeSeconds'));
  const schlag = klangart === 'fximpact';
  const bogen = klangart === 'fxsweep' && Math.round(wert('styx.shape')) === 1;
  const p = Math.min(1, t / dauer);
  const q = styxKurve(p, wert('styx.curve'), bogen);
  const nach = Math.max(0, t - dauer) / Math.max(0.02, schlag ? 0.15 * dauer : wert('amp.tailSeconds'));
  const d0 = schlag ? 0 : wert('amp.startDb');
  const d1 = schlag ? -60 : wert('amp.endDb');
  const l0 = Math.log2(wert('filter.startHz'));
  const l1 = Math.log2(wert('filter.endHz'));
  return {
    db: (schlag ? d0 + (d1 - d0) * p : d0 + (d1 - d0) * q) - 60 * nach,
    hz: 2 ** (l0 + (l1 - l0) * q - (schlag ? 0 : wert('amp.tailDamp')) * nach),
    ton: klangart === 'fxtone' ? wert('tone.startSemitones') * (1 - q) : null,
    nach,
  };
}

const PEGEL_UNTEN = -48;
/** Die Frequenz zu einer Höhe in der Fahrt (0 unten, 1 oben): die Filterskala, bei der Tonfahrt Halbtöne um die Note. */
export const fahrtHz = (klangart, an, note) => (an < 0 || an > 1 ? null : klangart === 'fxtone' ? 440 * 2 ** ((note - 69) / 12 + 8 * (an - 0.5)) : xZuHz(an));

/** Wo Gipfel (Länge und Ziel) und Steilheit in der Fahrt sitzen; `z.links`: so viele px gehören dem Feld davor. */
export function fahrtGriffe(z, b, h) {
  const links = z.links ?? 0, f = { x: links, y: OBEN + 12, b: b - links, h: h - OBEN - UNTEN - 12 };
  const { klangart, wert } = z;
  const dauer = wert('styx.timeSeconds');
  const jeS = f.b / (z.fenster * z.taktS);
  const ort = (t) => {
    const w = fahrtBei(klangart, wert, t);
    const an = klangart === 'fxtone' ? 0.5 + w.ton / 96 : klemme(hzZuX(w.hz), 0, 1);
    return { x: f.x + t * jeS, y: f.y + (1 - an) * f.h };
  };
  return { feld: f, jeS, gipfel: ort(dauer * (klangart === 'fxsweep' && Math.round(wert('styx.shape')) === 1 ? 0.5 : 1)),
    ende: f.x + dauer * jeS, mitte: ort(dauer * 0.5) };
}

/**
 * @param {{ klangart: string, wert: (id: string) => number, taktS: number, fenster: number, kopf?: number|null }} z
 */
export function maleFahrt(g, b, h, z) {
  const { klangart, wert, farbe, gitter } = z;
  const { feld: f, jeS, gipfel, ende, mitte } = fahrtGriffe(z, b, h);
  const boden = f.y + f.h;
  const teil = z.fenster <= 2 ? 0.25 : z.fenster <= 8 ? 1 : z.fenster <= 16 ? 2 : 4;
  for (let t = 0; t < z.fenster - 1e-6; t += teil) {
    const x = kante(f.x + t * z.taktS * jeS);
    const voll = Number.isInteger(t);
    haar(g, x, OBEN, x, boden, voll ? gitter.stark : gitter.fein);
    if (voll) legeWort(g, SCHRIFT, String(t + 1), x + 5, boden + 13, gitter.schrift, 'left', 'alphabetic');
  }
  const n = Math.max(120, Math.round(f.b / 3));
  const pegel = [];
  const filter = [];
  const ton = [];
  const weit = Math.min(z.fenster * z.taktS, wert('styx.timeSeconds') + (klangart === 'fximpact' ? 0.15 * wert('styx.timeSeconds') : wert('amp.tailSeconds')) * 0.8);
  for (let i = 0; i <= n; i += 1) {
    const t = weit * i / n;
    const w = fahrtBei(klangart, wert, t);
    const x = f.x + t * jeS;
    pegel.push(x, f.y + (1 - klemme((w.db - PEGEL_UNTEN) / -PEGEL_UNTEN, 0, 1)) * f.h);
    filter.push(x, f.y + (1 - klemme(hzZuX(w.hz), 0, 1)) * f.h);
    if (w.ton !== null) ton.push(x, f.y + (0.5 - w.ton / 96) * f.h);
  }
  linie(g, pegel, { farbe, breite: 1, deckung: 0.7, fuellung: 0.24, boden });
  linie(g, filter, { farbe, breite: ton.length ? 1 : 1.5, deckung: ton.length ? 0.7 : 1, strich: ton.length ? [5, 3] : null });
  if (ton.length) linie(g, ton, { farbe, breite: 1.5 });
  if (klangart === 'fximpact') {
    // Der Tonfall des Schlags: von oben auf die Note.
    const tau = wert('hit.pitchSeconds');
    const p = [];
    const lang = Math.min(weit, wert('hit.decaySeconds'));
    for (let i = 0; i <= 120; i += 1) { const t = lang * i / 120; p.push(f.x + t * jeS, boden - f.h * (0.08 + wert('hit.pitchSemitones') / 60 * Math.exp(-t / Math.max(0.003, tau)))); }
    linie(g, p, { farbe, breite: 1.5 });
  }
  haar(g, kante(ende), OBEN, kante(ende), boden, rgba(farbe, 0.55));
  if (z.kopf !== null && z.kopf !== undefined && z.kopf * jeS < b) haar(g, kante(f.x + z.kopf * jeS), OBEN, kante(f.x + z.kopf * jeS), boden, rgba(z.jetzt, 1));
  if (klangart !== 'fximpact') griffpunkt(g, mitte.x, mitte.y, farbe, z.grund, z.hand === 'mitte');
  griffpunkt(g, klemme(gipfel.x, f.x + 7, b - 7), gipfel.y, farbe, z.grund, z.hand === 'gipfel');
}
