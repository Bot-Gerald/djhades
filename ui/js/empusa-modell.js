// Die Schwingung von Empusa, wie die Bilder sie rechnen: dieselben Formeln wie `empusa.rs`.
//
//   form        ein Sinus, dessen Phase Körper und Zahn verbiegen; der Zahn läuft auf halbe Umläufe genau mit
//   riss        jeder Anschlag reißt den Biss auf, dann fällt er; mit „Nachbiss“ im Takt noch einmal
//   teiltoene   was davon hinter dem Filter bleibt, je halbem Teilton

const klemme = (x, a, b) => Math.min(b, Math.max(a, x));
const TAU = 2 * Math.PI;

/** Wie oft der Zahn je Umlauf beißt; dazwischen wird überblendet. */
export const ZAEHNE = Object.freeze([0.5, 1, 1.5, 2, 2.5, 3, 3.5, 4, 5, 6, 7, 8, 9, 10, 11, 12, 14, 16]);
/** Der Zahn, der dem Verhältnis `r` am nächsten liegt, gemessen wie auf der Leiste im Bild. */
export const zahnBei = (r) => ZAEHNE.reduce((a, b) => (Math.abs(Math.log2(b / r)) < Math.abs(Math.log2(a / r)) ? b : a));
/** Bisse je Takt, je Stufe von „Nachbiss“. */
export const NACHBISS_JE_TAKT = Object.freeze([0, 4, 16 / 3, 8, 12, 16, 24, 32]);
/** Der Riss öffnet das Filter um so viele Oktaven. */
export const RISS_OKT = 2.4;
/** Verstimmung der vier äußeren Bahnen, auf ±1. */
export const VERSATZ = Object.freeze([-1, 0.96, -0.44, 0.47]);
const BISS_MAX = 32, KOERPER_MAX = 1.2, RAUHEIT_MAX = 1.1, ZAHN_AUSGLEICH = -0.6, LAGE_AUSGLEICH = -0.35, BISS_REST = 0.1, RASTE = 0.35, TONFOLGE = 0.4,
  HART_BISS = 1.3, ZWISCHEN = 0.8, BISSZEIT_MAX = 4, ABFALL_MAX = 8, OBEN_HZ = 17000, UNTEN_TON = 43, MITTEN_TON = 55, RISS_AUF_S = 0.00133,
  STUFE1_K = 1.847759, RESONANZ_AUS = 0.7653669, RESONANZ_VOLL = 0.075, DRIVE_GLATT = 0.3, DRIVE_RAU = 1.6;
/** Bis hierhin darf eine Schwingung reichen, ohne ins Hörbare zurückzufalten (doppelte Rate von 48 kHz), in Hertz. */
const FALTET_AB = 96000 - 20500;

/** Kehrwert der Güte der zweiten Filterstufe. */
const daempfung = (resonanz) => RESONANZ_AUS * (RESONANZ_VOLL / RESONANZ_AUS) ** klemme(resonanz || 0, 0, 1);
/** Dieselbe, wenn die Ecke bei `ecke` Hertz steht: Ab 9 kHz wird die Resonanz zahm. */
const daempfungBei = (resonanz, ecke) => { const k = daempfung(resonanz); return k + (RESONANZ_AUS - k) * klemme(Math.log2(Math.max(1, ecke)) - 13.1, 0, 1); };
/** Das Filter in dB an `hz` bei der Ecke `ecke`, 24 dB je Oktave. */
export function phasenfilterDb(hz, ecke, resonanz) {
  const r = (hz / Math.max(1, ecke)) ** 2, k = daempfungBei(resonanz, ecke);
  return -10 * Math.log10(((1 - r) ** 2 + r * STUFE1_K ** 2) * ((1 - r) ** 2 + r * k * k));
}
/** Was von einer Hülle nach `t` Sekunden bleibt, die in `s` Sekunden auf ein Zehntel fällt; am oberen Ende steht sie. */
const faellt = (t, s, max) => 10 ** (-(1 - klemme(s / max, 0, 1) ** 4) * t / Math.max(0.001, s));

/** Der Platz eines Verhältnisses unter den Zähnen, mit Bruchteil. */
export function zahnplatz(r) {
  for (let i = 0; i < ZAEHNE.length - 1; i += 1) if (r < ZAEHNE[i + 1]) return i + Math.max(0, Math.log2(r / ZAEHNE[i]) / Math.log2(ZAEHNE[i + 1] / ZAEHNE[i]));
  return ZAEHNE.length - 1;
}

/**
 * Ein Ton.
 * @param {(id: string) => number} w die Werte der Regler
 * @param {{ note?: number, kraft?: number, taktS?: number }} [o] `kraft`: Anschlagstärke, 1 bei Anschlag 100; `taktS`: ein Takt in Sekunden
 */
export function phasenton(w, { note = 57, kraft = 1, taktS = 1.875 } = {}) {
  const platz = zahnplatz(w('empusa.tooth') || 1), zelle = Math.min(Math.floor(platz), ZAEHNE.length - 2), weg = platz - zelle, glatt = klemme((weg - RASTE) / (1 - 2 * RASTE), 0, 1), x = glatt * glatt * (3 - 2 * glatt);
  const zahn = [ZAEHNE[zelle], ZAEHNE[zelle + 1]], hz = 440 * 2 ** ((note - 69) / 12), hart = kraft ** HART_BISS;
  const beta = Math.min((w('empusa.body') || 0) * KOERPER_MAX, Math.max(0, (FALTET_AB / hz - 5) / 13)), breite = klemme(w('empusa.width') || 0, 0, 1);
  const drive = DRIVE_GLATT + (DRIVE_RAU - DRIVE_GLATT) * klemme(w('empusa.rough') || 0, 0, 1) ** 2, resonanz = w('filter.resonance') || 0;
  const voll = BISS_MAX * (w('empusa.bite') || 0) ** 2 * hart * 2 ** (LAGE_AUSGLEICH * (note - 60) / 12 + ZAHN_AUSGLEICH * Math.log2(zahn[0]) + ZAHN_AUSGLEICH * weg * Math.log2(zahn[1] / zahn[0]));
  /** So weit dürfen Rauheit und Biss gehen, wenn der Ton `ht` Halbtöne neben seiner Note liegt: Gezählt sind die Teiltöne über −65 dB. Wird
   * es eng, wird zuerst der Zahn glatter. */
  const grenze = (ht) => {
    const frei = (FALTET_AB / (hz * 2 ** (ht / 12)) / (1 + 0.016 * breite) - 4 - 13 * beta) / (x > 0 ? zahn[1] : zahn[0]), s = Math.min((w('empusa.rough') || 0) * RAUHEIT_MAX, Math.max(0, (0.6 * frei - 4) / 11));
    const fest = 4 + s * (9 + 2 * s), je = 1.25 * (1 + s * (1.1 + s)), hub = (frei - fest) / je;
    return [s, hub >= 1 ? hub : 2 ** Math.max(-20, (frei - fest - je) / (0.6 + 0.9 * s))];
  };
  const [rau, deckel] = grenze(0);
  const bisszeit = Math.max(0.01, w('empusa.biteSeconds') || 0.01), abfall = Math.max(0.03, w('empusa.decaySeconds') || 0.03), schusszeit = klemme(bisszeit / 2, 0.012, 0.15), schuss = w('empusa.shotSemitones') || 0;
  const jeTakt = NACHBISS_JE_TAKT[Math.round(w('empusa.rebite') || 0)] ?? 0, abstand = jeTakt ? taktS / jeTakt : Infinity;
  const ecke0 = (w('filter.baseHz') || OBEN_HZ) * 2 ** (TONFOLGE * (note - 48) / 12);
  /** Wie hoch der `n`-te Biss reicht: auf dem Schlag ganz, dazwischen vier Fünftel. */
  const hoehe = (n) => { const schlag = 4 * n / (jeTakt || 1); return n === 0 || Math.abs(schlag - Math.round(schlag)) < 0.01 ? 1 : ZWISCHEN; };
  /** Der letzte Biss vor `t` und wie lange er her ist. */
  const letzter = (t) => { const n = Number.isFinite(abstand) ? Math.floor(t / abstand + 1e-9) : 0; return [n, t - (n ? n * abstand : 0)]; };
  /** Eine Hülle, die mit jedem Biss auf seine Höhe geht und dazwischen fällt; was schon höher steht, bleibt. */
  const huelle = (t, s, max) => { const [n, seit] = letzter(t); let v = 0; for (let i = Math.max(0, n - 8); i <= n; i += 1) v = Math.max(v * faellt(i === n ? 0 : abstand, s, max), hoehe(i)) * (i === n ? 1 : faellt(abstand, s, max)); return v * faellt(seit, s, max); };
  return {
    note, hz, zahn, x, beta, rau, breite, abstand, bisszeit, abfall, hoehe,
    /** Der Riss `t` Sekunden nach dem Anschlag, 0 bis 1. */
    riss: (t) => (t < RISS_AUF_S ? t / RISS_AUF_S : huelle(t - RISS_AUF_S, bisszeit, BISSZEIT_MAX)),
    laut: (t) => huelle(t, abfall, ABFALL_MAX),
    /** Halbtöne neben der Note. */
    schuss: (t) => { const [n, seit] = letzter(t); return schuss * hoehe(n) * 10 ** (-seit / schusszeit); },
    /** Phasenhub des Zahns in Radiant, wenn der Riss auf `r` steht und der Ton `ht` Halbtöne neben seiner Note liegt. */
    hub: (r, ht = 0) => Math.min(ht ? grenze(ht)[1] : deckel, voll * 2 ** (LAGE_AUSGLEICH * ht / 12) * (BISS_REST + (1 - BISS_REST) * r * (2 - r))),
    ecke: (r, ht = 0) => klemme(ecke0 * 2 ** (RISS_OKT * r * hart + TONFOLGE * ht / 12), 22, OBEN_HZ),
    resonanz,
    /** Hinter dem Filter, wenn seine Ecke bei `ecke` steht: Die Resonanz senkt die Schwingung um die halbe Höhe ihrer Spitze, die Kennlinie
     * hebt sie mit der Rauheit. Steht der Regler so hoch, dass die Resonanz auch in Ruhe zahm ist, gleicht der Kern die fehlende Absenkung aus. */
    pegel: (ecke, ht = 0) => Math.sqrt(daempfungBei(resonanz, ecke) / RESONANZ_AUS * daempfung(resonanz) / daempfungBei(resonanz, ecke0 * 2 ** (TONFOLGE * ht / 12)) * (1 + 0.7 * drive * drive)),
  };
}

/** Die Schwingung an der Phase `u` (in Umläufen), wenn der Zahn um `hub` Radiant ausholt. */
export function schwingung(p, hub, u) {
  const phi = TAU * u, zahn = (r) => { const t = r * phi; let a = Math.sin(t); if (p.rau > 0) { a = Math.sin(t + p.rau * a); a = Math.sin(t + p.rau * a); } return a; };
  let biegt = hub * (1 - p.x) * zahn(p.zahn[0]);
  if (p.x > 0) biegt += hub * p.x * zahn(p.zahn[1]);
  return Math.sin(phi + 2 * p.beta * Math.sin(phi + p.beta * Math.sin(phi)) + biegt);
}

/** Drehfaktoren je Länge, einmal gerechnet. */
const DREHUNG = new Map();
function drehung(n) {
  if (!DREHUNG.has(n)) DREHUNG.set(n, [Math.cos, Math.sin].map((f) => Float64Array.from({ length: n / 2 }, (_, k) => f(-TAU * k / n))));
  return DREHUNG.get(n);
}
/** FFT an Ort und Stelle, Länge eine Zweierpotenz. */
function fft(re, im) {
  const n = re.length, [cos, sin] = drehung(n);
  for (let i = 1, j = 0; i < n; i += 1) {
    let bit = n >> 1;
    for (; j & bit; bit >>= 1) j ^= bit;
    j ^= bit;
    if (i < j) { [re[i], re[j]] = [re[j], re[i]]; [im[i], im[j]] = [im[j], im[i]]; }
  }
  for (let l = 2; l <= n; l <<= 1) {
    const h = l >> 1;
    for (let k = 0; k < h; k += 1) {
      const c = cos[k * n / l], s = sin[k * n / l];
      for (let i = k; i < n; i += l) {
        const a = re[i + h] * c - im[i + h] * s, b = re[i + h] * s + im[i + h] * c;
        re[i + h] = re[i] - a; im[i + h] = im[i] - b;
        re[i] += a; im[i] += b;
      }
    }
  }
}
/** So viele Stützstellen brauchen zwei Umläufe, damit von `traegt` Teiltönen keiner auf die ersten `zahl` zurückfaltet. */
const stuetzen = (traegt, zahl) => [512, 1024].find((n) => traegt + zahl <= n / 2) ?? 2048;
/** Wie viele Teiltöne die Schwingung bei diesem Hub trägt, gezählt wie im Kern (`Empusa::deckel`). */
const traegt = (p, hub) => 4 + 13 * p.beta + (p.x > 0 ? p.zahn[1] : p.zahn[0]) * (4 + p.rau * (9 + 2 * p.rau) + 1.25 * hub * (1 + p.rau * (1.1 + p.rau)));
/**
 * Pegel je halbem Teilton (Platz 1 ist der halbe, Platz 2 der Grundton) hinter dem Filter, als Verhältnis zu einem reinen Sinus.
 * Im Bass steht der Grundton für sich und schwankt nicht mit dem Biss.
 * @param {number} [zahl] so viele ganze Teiltöne
 * @param {number} [ht] so weit liegt der Ton gerade neben seiner Note
 */
export function teiltoene(p, hub, ecke, zahl = 32, ht = 0) {
  const n = stuetzen(traegt(p, hub), zahl), re = new Float64Array(n), im = new Float64Array(n), aus = new Float64Array(2 * zahl + 1), hz = p.hz * 2 ** (ht / 12), hoch = 2 * p.pegel(ecke, ht) / n;
  // Rückwärts ist die Schwingung dieselbe mit umgekehrtem Vorzeichen: Gerechnet wird nur ein Umlauf.
  for (let i = 1; i < n / 2; i += 1) { re[i] = schwingung(p, hub, 2 * i / n); re[n - i] = -re[i]; }
  fft(re, im);
  for (let j = 1; j <= 2 * zahl && j < n / 2; j += 1) aus[j] = hoch * Math.hypot(re[j], im[j]) * 10 ** (phasenfilterDb(j / 2 * hz, ecke, p.resonanz) / 20);
  const unten = klemme((MITTEN_TON - p.note) / (MITTEN_TON - UNTEN_TON), 0, 1);
  if (unten > 0) aus[2] += unten * (1 - aus[2]);
  return aus;
}

/** Anderthalb Schwingungen eines A2 in `n` Werten, −1 bis 1: der gerechnete Klang im Ausgang, bis der gemessene da ist. */
export function phasenwelle(w, ecke, n) {
  const p = phasenton(w), a = teiltoene(p, p.hub(0.35), ecke, 40), y = Float32Array.from({ length: n }, (_, i) => { let v = 0; for (let j = 1; j < a.length; j += 1) if (a[j] > 1e-3) v += a[j] * Math.sin(Math.PI * j * 1.5 * i / (n - 1)); return v; });
  const hoch = y.reduce((m, v) => Math.max(m, Math.abs(v)), 1e-6);
  return y.map((v) => v / hoch);
}

/** Eine ganze Note für die Klangkachel, wie `rechneTon` (`einfach-modell.js`) sie nimmt: `u` zählt gezeichnete Schwingungen, `t` Sekunden. */
export function phasenklang(w, { taktS = 1.875, haltS = 1 } = {}) {
  const p = phasenton(w, { note: 45, taktS }), los = klemme(p.abfall / 4, 0.03, 0.16);
  let davor = null, umlauf = 0;
  return {
    huelle: (t) => p.laut(Math.min(t, haltS)) * 10 ** (-Math.max(0, t - haltS) / los),
    quelle(u, t) { if (davor !== null) umlauf += (u - davor) * 2 ** (p.schuss(t) / 24); davor = u; return schwingung(p, p.hub(p.riss(t), p.schuss(t)), umlauf); },
    ecke: (t) => p.ecke(p.riss(t), p.schuss(t)), art: 'tief24', guete: klemme((1 / daempfung(p.resonanz) - 1.3066) / 8, 0, 1.5),
  };
}
