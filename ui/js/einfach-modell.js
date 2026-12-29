// Die einfachen Klänge der Engine als Rechnung: dieselben Hüllen, Schwinger und Filter, mit denen sie klingen
// (`engine/src/audio/sequenzer/synth.rs`, `stimmen.rs`, `instrumente.rs`, `fm.rs`, `stapel.rs`, `pluck.rs`), dazu Klangregelung
// und Filter der Spur (`dsp`). Die Kacheln der Klangliste (`klang-bild.js`) und die Front (`geraet-bild-einfach.js`) zeichnen
// nur, was hier steht.
import { glied, klemme } from './geraet-klangbild.js';
import { filterLage, klangDb } from './seq-mixer-modell.js';

/** Abklingen auf ein Tausendstel in `t60` Sekunden (`Huelle`). */
export const abfall = (t, t60) => 10 ** (-3 * Math.max(0, t) / Math.max(0.004, t60));

// ── Hüllkurve ───────────────────────────────────────────────────────────────────────────────────────────────────
const RUND_AUF = 0.3, RUND_AB = 1e-4, FALL = Math.log((1 + RUND_AB) / RUND_AB);
/** Die ADSR der Engine über einer Note, die `halt` Sekunden liegt. Abfall und Ausklang enden nach ihrer Zeit wirklich. */
export function engineAdsr({ a, d, s, r, halt }) {
  const auf = (t) => (t < a ? Math.min(1, (1 + RUND_AUF) * (1 - Math.exp(-Math.log((1 + RUND_AUF) / RUND_AUF) * t / a)))
    : Math.max(s, (1 - s + RUND_AB) * Math.exp(-FALL * (t - a) / d) + s - RUND_AB));
  const oben = auf(halt);
  return (t) => (t < 0 ? 0 : t < halt ? auf(t) : Math.max(0, (oben + RUND_AB) * Math.exp(-FALL * (t - halt) / r) - RUND_AB));
}
/** Nach diesem Teil der Ausklangzeit ist ein Ton auf ein Zehntel gefallen. */
const ZEHNTEL = Math.LN10 / FALL;

// ── Schwinger ───────────────────────────────────────────────────────────────────────────────────────────────────
export const saege = (p) => 2 * (p - Math.floor(p)) - 1;
export const eck = (p, w = 0.5) => (p - Math.floor(p) < w ? 1 : -1);
export const sinus = (p) => Math.sin(2 * Math.PI * p);
/** Wo die Sägen eines Stapels im Bild beginnen. */
export const ANFANG = Object.freeze([0, 0.61, 0.27, 0.83, 0.44, 0.12, 0.71]);
/** Der Druck: hebt Leises an, ohne die Spitze zu erhöhen. `menge` 0 bis 1. */
export const druckForm = (menge) => { const k = 8 * klemme(menge, 0, 1); return (x) => x * (1 + k) / (1 + k * Math.abs(x)); };
/** Bass und Acid: ihr Tiefpass steht auf dem Sechsfachen des Grundtons; der Acid reißt ihn höchstens achtmal so weit auf. */
const VIELFACHES = 6, FAKTOR_MAX = 8;
/** Wie weit der Acid sein Filter beim Anschlag öffnet, als Faktor. */
export const acidOeffnung = (hoehe) => klemme(1 + hoehe, 1, FAKTOR_MAX);
/** Der Modulationsindex des E-Pianos ruht hier. */
const INDEX_RUHE = 0.8;
/** Die Sägen eines Stapels: Verstimmung in Cent und Gewicht. */
export function stapel(zahl, spreizung) {
  const n = Math.max(1, Math.round(zahl)), halb = (n - 1) / 2;
  return Array.from({ length: n }, (_, i) => { const v = halb ? (i - halb) / halb : 0; return { versatz: v, faktor: 1 + 0.04 * spreizung * v, gewicht: v === 0 ? 1 : spreizung }; });
}
/** Wie stark der Anschlag den `k`-ten Teilton einer Saite bei `hz` anregt: Rauschen durch einen Einpol, dessen Weite die Härte ist. */
export function saitenTeilton(haerte, k, hz = 110, fs = 48000) {
  const a = 0.02 + 0.98 * klemme(haerte, 0, 1), w = 2 * Math.PI * k * hz / fs;
  return a / Math.sqrt(1 - 2 * (1 - a) * Math.cos(w) + (1 - a) ** 2);
}

/** Der gespielte Ton: A2. */
export const GRUND_HZ = 110;
const JE_PERIODE = 128;
/**
 * Rechnet eine Note durch: Schwingung (Spitze 1) und Hülle an `n` Stellen über die Breite.
 * @param {{ quelle: Function, huelle: Function, filter?: Function, nach?: Function, forme?: Function, art?: string, guete?: number, ecke?: Function }} k
 *   `filter(fs)` baut ein eigenes Filter `(x, ecke) => y` statt `art` und `guete`; `forme` ist der Druck der einfachen Klänge
 *   dahinter; `nach` sitzt hinter dem Verstärker: Ein verzerrter Ton bleibt darum länger laut, als seine Hülle fällt
 * @param {(x: number) => number} zeit Sekunden an der Stelle `x` (0..1); fest für eine stehende Schwingung
 */
export function rechneTon(k, perioden, n, zeit) {
  const zahl = Math.round(perioden * JE_PERIODE), fs = GRUND_HZ * JE_PERIODE;
  const art = /^(tief|band|hoch)(12|24)$/.exec(k.art ?? '');
  const guete = 0.71 + 7 * (k.guete ?? 0);
  const kette = art ? (art[2] === '24' ? [glied(0.5412, art[1]), glied(1.3066 + 8 * (k.guete ?? 0), art[1])] : [glied(guete, art[1])]) : [];
  const grad = (ecke) => Math.tan(Math.PI * klemme(ecke, 25, fs * 0.42) / fs);
  const filtern = k.filter?.(fs) ?? (kette.length ? (x, ecke) => { const g = grad(ecke); return kette.reduce((y, f) => f(y, g), x); } : (x) => x);
  const nach = k.nach ?? ((y) => y), pegel = (t) => klemme(k.huelle(t), 0, 1);
  const roh = new Float32Array(zahl + 1);
  let laut = 1e-6, spitze = 1e-6;
  // Zwei Perioden Vorlauf: Das Filter ist eingeschwungen, wenn das Bild beginnt.
  for (let i = -2 * JE_PERIODE; i <= zahl; i += 1) {
    const x = Math.max(0, i / zahl), t = zeit(x);
    let y = filtern(k.quelle(i / JE_PERIODE + 8, t), k.ecke?.(t));
    if (k.forme) y = k.forme(y);
    if (i < 0 || !Number.isFinite(y)) continue;
    roh[i] = nach(y * pegel(t));
    spitze = Math.max(spitze, Math.abs(y));
    laut = Math.max(laut, Math.abs(nach(y)));
  }
  const welle = new Float32Array(n), huelle = new Float32Array(n), voll = Math.max(1e-6, Math.abs(nach(spitze)));
  for (let i = 0; i < n; i += 1) {
    const x = i / (n - 1);
    huelle[i] = klemme(Math.abs(nach(spitze * pegel(zeit(x)))) / voll, 0, 1);
    welle[i] = roh[Math.round(x * zahl)] / laut;
  }
  return { welle, huelle };
}

/**
 * Ein einfacher Klang mit Ton, wie `rechneTon` ihn nimmt.
 * @param {string} klang
 * @param {(id: string, sonst: number) => number} w
 * @param {number} halt Sekunden, die die Note liegt
 */
export function einfacherTon(klang, w, halt = klang === 'pad' ? 1.2 : klang === 'lead' ? 1 : 0.12) {
  if (klang === 'sub') {
    const oktave = w('oktave', 0);
    return { huelle: (t) => abfall(t, w('tiefe', 0.35)), quelle: (p) => (sinus(p) + oktave * sinus(2 * p)) / (1 + oktave) };
  }
  if (klang === 'epiano') {
    const v = w('verhaeltnis', 1), index = (t) => INDEX_RUHE + abfall(t, w('abklingen', 0.12)) * (w('anschlag', 4) - INDEX_RUHE);
    return { huelle: (t) => abfall(t, 1.2), quelle: (p, t) => Math.sin(2 * Math.PI * p + index(t) * sinus(p * v)) };
  }
  if (klang === 'pluck') {
    // Die Saite verliert ihre Obertöne beim Klingen: im Bild ein Tiefpass, der zufällt.
    const lang = w('daempfung', 1.5);
    return { huelle: (t) => abfall(t, lang), quelle: saege, guete: 0, art: 'tief12', ecke: (t) => 260 + 9000 * w('haerte', 0.5) * abfall(t, 0.4 * lang) };
  }
  if (klang === 'pad' || klang === 'lead') {
    const liste = stapel(w('stimmen', 7), w('spreizung', 0.4));
    return { huelle: engineAdsr({ a: klang === 'pad' ? 0.6 : 0.005, d: 0.001, s: 1, r: w('ausklang', 0.5), halt }),
      quelle: (p) => liste.reduce((y, s, i) => y + s.gewicht * saege(p * s.faktor + ANFANG[i % ANFANG.length]), 0) };
  }
  const acid = klang === 'acid', weit = acid ? acidOeffnung(w('hoehe', 4)) - 1 : 0;
  return { huelle: engineAdsr({ a: 0.005, d: 0.12, s: 0.4, r: 0.08 * (acid ? 1 : w('dauer', 1)), halt }), quelle: saege, art: 'tief12',
    guete: ((acid ? w('guete', 4) : 1.4) - 0.71) / 7, forme: acid ? null : druckForm(w('druck', 0)),
    ecke: acid ? (t) => VIELFACHES * GRUND_HZ * (1 + weit * abfall(t, w('abfall', 0.2))) : () => VIELFACHES * GRUND_HZ };
}

/**
 * Eine Note über der Zeit und darin, was der Knopf „Ausklang“ (oder der Weg des Klangs) stellt.
 * @returns {{ laut: Function, linie: Function, id: string, t: number, wertVon: Function, lang: number, halt: number }}
 *   `linie` ist 0..1; `t` die Stelle, an der ihr Weg auf ein Zehntel gefallen ist; `lang` das Ende der Note
 */
export function verlaufModell(klang, w, halt) {
  const laut = einfacherTon(klang, w, halt).huelle, zeit = (id, sonst) => w(id, sonst);
  const fall = (id, sonst, mehr = {}) => { const t60 = zeit(id, sonst); return { laut, linie: laut, id, t: t60 / 3, wertVon: (t) => 3 * t, lang: 0.55 * t60, halt: 0, ...mehr }; };
  const los = (id, sonst, faktor) => { const r = faktor * zeit(id, sonst); return { laut, linie: laut, id, t: halt + r * ZEHNTEL, wertVon: (t) => Math.max(0, t - halt) / ZEHNTEL / faktor, lang: halt + 0.6 * r, halt }; };
  if (klang === 'sub') return fall('tiefe', 0.35);
  if (klang === 'pluck') return fall('daempfung', 1.5);
  if (klang === 'epiano') {
    // Wie hell er noch ist: der Modulationsindex auf seinem Weg zurück.
    const an = zeit('anschlag', 4), t60 = zeit('abklingen', 0.12);
    return fall('abklingen', 0.12, { linie: (t) => (INDEX_RUHE + abfall(t, t60) * (an - INDEX_RUHE)) / 12, lang: Math.max(0.6, 0.55 * t60) });
  }
  if (klang === 'acid') {
    // Wie weit sein Filter offen steht: drei Oktaven sind die ganze Höhe.
    const weit = acidOeffnung(zeit('hoehe', 4)) - 1, t60 = zeit('abfall', 0.2);
    return fall('abfall', 0.2, { linie: (t) => 0.06 + 0.88 * Math.log2(1 + weit * abfall(t, t60)) / 3, lang: Math.max(halt + 0.05, 0.55 * t60), halt });
  }
  return klang === 'bass' ? los('dauer', 1, 0.08) : los('ausklang', 0.5, 1);
}

// ── Schläge ─────────────────────────────────────────────────────────────────────────────────────────────────────
const SCHLAG_T60 = Object.freeze({ kick: 0.55, snare: 0.2, hihat: 0.05, clap: 0.25, tom: 0.35, rim: 0.065, cowbell: 0.2, metalhat: 0.1, noise: 0.6 });
/** Ein einfacher Schlag in der Form von `schlagModell` (`trommel-modell.js`). */
export function einfacherSchlag(klang, w) {
  const f = 2 ** (w('ton', 0) / 12), d = w('dauer', 1), forme = druckForm(w('druck', 0)), t60 = SCHLAG_T60[klang] ?? 0.2, ab = klang === 'clap' ? 0.02 : 0;
  const teil = (hz, h, welle) => ({ hz: typeof hz === 'function' ? (t) => hz(t) * f : () => hz * f, h, form: 1, welle });
  const m = { art: klang, toene: [], rausch: null, forme, druck: 0, druckArt: 'soft', decke: null, probe: null, weitere: [], anschlag: null, ton: null, klang: null, stoss: null, pumpen: null, raum: null,
    zeit: { id: 'dauer', t: ab + t60 * d / 3, wertVon: (t) => Math.max(0, t - ab) * 3 / t60 } };
  const lang = (t) => abfall(t, t60 * d);
  if (klang === 'kick') {
    // Die Hülle liegt hinter dem Druck: Er macht den Ton dichter, nicht länger.
    m.forme = null;
    m.toene.push(teil((t) => 50 + 130 * Math.exp(-t / 0.006), lang, (p) => forme(sinus(p))));
  } else if (klang === 'snare') {
    m.toene.push(teil(180, (t) => 0.21 * abfall(t, 0.18 * d)), teil(330, (t) => 0.14 * abfall(t, 0.12 * d)));
    m.rausch = (t) => 0.65 * lang(t);
  } else if (klang === 'tom') {
    const kurz = (t) => abfall(t, 0.045), biege = (hz) => (t) => hz * (1 + 0.7 * kurz(t));
    m.toene.push(teil(biege(125), (t) => 0.85 * lang(t)), teil(biege(207), (t) => 0.15 * kurz(t) * lang(t)));
  } else if (klang === 'rim') m.toene.push(teil(790, (t) => 0.65 * lang(t)), teil(1800, (t) => 0.35 * lang(t)));
  else if (klang === 'cowbell') m.toene.push(teil(540, (t) => 0.55 * lang(t), eck), teil(845, (t) => 0.45 * lang(t), eck));
  else if (klang === 'hihat') {
    m.forme = null;
    m.rauschForm = forme;
    m.rausch = lang;
  } else if (klang === 'clap') m.rausch = (t) => 0.75 * abfall(t - 0.01 * Math.min(2, Math.floor(t / 0.01)), 0.004) + (t < ab ? 0 : 0.45 * lang(t - ab));
  else if (klang === 'noise') m.rausch = (t) => (1 - abfall(t, 0.012)) * lang(t);
  else m.rausch = lang;
  return m;
}

// ── Klangregelung und Filter der Spur ───────────────────────────────────────────────────────────────────────────
export const FILTERARTEN = Object.freeze(['sweep', 'lp', 'hp', 'bp']);
/** Die neutrale Güte des Spurfilters. */
export const GUETE_NEUTRAL = 0.7071;
/** Pegel des Kanalzugs bei `hz` in dB: drei Bänder, dahinter das Filter mit seiner Güte. */
export function kanalDb({ tief, mitte, hoch, filter, guete, art }, hz) {
  const db = klangDb({ tief, mitte, hoch, filter: 0 }, hz), f = filterLage(filter, FILTERARTEN[art] ?? 'sweep');
  if (f.art === 'aus') return db;
  const r = hz / f.hz, nenner = Math.hypot(1 - r * r, r / guete), leiser = Math.min(1, 2 / guete);
  return db + 20 * Math.log10((f.art === 'lp' ? leiser / nenner : f.art === 'hp' ? leiser * r * r / nenner : r / guete / nenner) + 1e-9);
}
/** Die Ecke des Filters auf der Skala von 20 Hz bis 20 kHz (0..1); ein ruhender Sweep steht an beiden Rändern: null. */
export function filterStelle(filter, art) {
  const f = filterLage(filter, FILTERARTEN[art] ?? 'sweep');
  return f.art === 'aus' ? null : klemme(Math.log(f.hz / 20) / Math.log(1000), 0, 1);
}
/** Die Reglerstellung zu einer Ecke. `seite`: beim Sweep −1 für den Tiefpass, 1 für den Hochpass; am Rand ruht er wieder. */
export function stellungBei(x, art, seite = -1) {
  const s = klemme(x, 0, 1);
  if (art !== 0) return 2 * s - 1;
  const t = seite < 0 ? 1 - s : s;
  return t < 0.004 ? 0 : seite * (0.02 + 0.98 * t);
}
/** Eine andere Filterart, dieselbe Ecke. */
export function stellungNachArt(filter, von, nach) {
  const x = filterStelle(filter, von), wirkt = (art, w) => (art === 0 ? (w < 0 ? 1 : 2) : art);
  const offen = x === null || (von === 1 && x > 0.996) || (von === 2 && x < 0.004);
  if (offen) return [0, 1, -1, 0.1][nach];
  if (nach === 0) return wirkt(von, filter) === 1 ? stellungBei(x, 0, -1) : wirkt(von, filter) === 2 ? stellungBei(x, 0, 1) : 0;
  return wirkt(von, filter) === nach || nach === 3 || von === 3 ? stellungBei(x, nach) : [0, 1, -1][nach];
}
