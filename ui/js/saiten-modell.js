// Die Saite von Tantalos, wie die Bilder sie rechnen: dieselben Formeln wie `tantalos.rs`, geschlossen statt Frame für Frame.
//
//   form        Ausschlag je Teilton beim Anriss: An der Zupfstelle fehlt, was dort seinen Knoten hat
//   zug         wie weit der Ton über seiner Note liegt: je straffer die Saite und je härter der Griff, desto weiter
//   feder       beginnt mit jeder Note voll ausgelenkt; nach jedem Umlauf bleibt gut die Hälfte
//   spektrum    die Teiltöne hinter Filter und Drive

const klemme = (x, a, b) => Math.min(b, Math.max(a, x));

/** So viele Teiltöne trägt die Saite. */
const TEILE = 64;
/** Umläufe der Feder je Takt, je Stufe von „Feder im Takt“ (`FEDER_JE_TAKT` in `tantalos.rs`). */
export const FEDER_JE_TAKT = Object.freeze([4, 16 / 3, 8, 12, 16, 24, 32]);
/** Was die Feder bei voller Auslenkung stellt: das Filter in Oktaven, den Ton in Halbtönen, die Abgriffe in Saitenlängen. */
export const FEDER_OKT = 3, FEDER_WEG = -0.18;
/** Wo die Abgriffe liegen und wie weit „Breite“ jeden von der Mitte wegrückt, in Saitenlängen. */
export const ABGRIFF = 0.4, SPREIZUNG = 0.09;
const FEDER_REST = 0.55, FEDER_TON = 0.5, HART_OKT = 1.2, WEICH_AB = 36, HOEHENVERLUST = 0.005, OBERTON = 0.76, EINGANG = 0.55;

/** Wo die Feder nach `u` Umläufen steht, −1 bis 1. */
export const feder = (u) => (u < 0 ? 0 : FEDER_REST ** u * Math.cos(2 * Math.PI * u));

/** Wie breit die Spitze an der Ecke ist: ohne Resonanz keine, ganz auf 24 dB hoch. */
const guete = (resonanz) => 2 * 0.0325 ** klemme(resonanz || 0, 0, 1);
/** Das Filter in dB an `hz` bei der Ecke `ecke`, 24 dB je Oktave. Der Grundton geht daran vorbei: Er trägt immer. */
export const saitenfilterDb = (hz, ecke, resonanz) => { const r = (hz / Math.max(1, ecke)) ** 2; return -20 * Math.log10((1 - r) ** 2 + r * guete(resonanz)); };

/**
 * Eine Note.
 * @param {(id: string) => number} w die Werte der Regler
 * @param {{ kraft?: number, taktS?: number }} [o] `kraft`: Anschlagstärke, 1 bei Anschlag 100; `taktS`: ein Takt in Sekunden
 */
export function saite(w, { kraft = 1, taktS = 1.875 } = {}) {
  const stelle = klemme(w('tantalos.pluck') || 0.16, 0.02, 0.5), eins = Math.sin(Math.PI * stelle), hart = WEICH_AB * (0.6 + 0.4 * kraft);
  const form = Float64Array.from({ length: TEILE }, (_, i) => { const k = i + 1; return Math.sin(k * Math.PI * stelle) / (eins * k * (1 + k * k / (hart * hart))); });
  const sigma = 6.908 / Math.max(0.01, w('tantalos.decaySeconds')), halten = klemme(w('tantalos.sustain') || 0, 0, 1);
  /** Fällt der Grundton auf „Halten“, hört die Saite auf zu verklingen: ab dieser Sekunde. */
  const steht = halten > 0.001 ? -Math.log(halten) / sigma : Infinity;
  const je = FEDER_JE_TAKT[Math.round(w('tantalos.springSync'))] ?? 16, umlaufS = taktS / je, federn = (w('tantalos.spring') || 0) * kraft;
  const f = 2 ** (w('tantalos.tensionSemitones') / 6), beta = Math.max(1e-9, (f * f - f) * kraft * kraft), tau = Math.max(0.001, w('tantalos.relaxSeconds'));
  // Der Schwung des Anrisses verteilt sich auf Bewegung, Saite und Zusatzspannung.
  const erst = (Math.sqrt(1 + 3 * beta) - 1) / (1.5 * beta), stoss = beta * erst * Math.sqrt(1 + beta * erst);
  let ganz = 0;
  for (let i = 0; i < TEILE; i += 1) ganz += ((i + 1) * form[i]) ** 2;
  /** Was von Teilton `k` nach `t` Sekunden übrig ist. */
  const rest = (k, t) => Math.exp(-sigma * (1 + HOEHENVERLUST * k * k) * Math.min(t, steht));
  /** Dasselbe für alle, aus zwei Exponentialfunktionen: Von einem Teilton zum nächsten wächst k² um 2k + 1. */
  function reste(t) {
    const a = -sigma * Math.min(t, steht), je = Math.exp(HOEHENVERLUST * a), je2 = je * je, r = new Float64Array(TEILE);
    let faellt = Math.exp(a) * je, weiter = je2 * je;
    for (let i = 0; i < TEILE; i += 1) { r[i] = faellt; faellt *= weiter; weiter *= je2; }
    return r;
  }
  const auslenkung = (t) => federn * feder(t / umlaufS);
  /**
   * Halbtöne über der Note, nur aus der Spannung. Lässt die Spannung nach, schwingt die Saite weiter aus: Ausschlag² mal Tonhöhe bleibt.
   * Darum steht der Schub über der Wurzel aus der Spannung, die gerade da ist; neun Schritte treffen das auf ein Hundertstel Halbton.
   */
  function zug(t) {
    const r = reste(t);
    let dehnt = 0, straff = 1;
    for (let i = 0; i < TEILE; i += 1) dehnt += ((i + 1) * form[i] * r[i]) ** 2;
    const schub = stoss * Math.exp(-t / tau) * dehnt / ganz;
    for (let i = 0; i < 9; i += 1) straff = 1 + schub / Math.sqrt(straff);
    return 6 * Math.log2(straff);
  }
  return {
    form, rest, reste, stelle, umlaufS, steht, tau, auslenkung, zug,
    /** Halbtöne über der Note, wie man es hört: Spannung und Feder. */
    ton: (t) => zug(t) + FEDER_TON * auslenkung(t),
    ecke: (t) => klemme(w('filter.baseHz') * 2 ** (FEDER_OKT * auslenkung(t) + HART_OKT * (kraft - 1)), 30, 21600),
  };
}

// ── Die Gestalt der Saite ────────────────────────────────────────────────────────────────────────────────────────
/** So viele Teiltöne braucht die Gestalt: Weiter oben sind sie kleiner als ein Bildpunkt. */
const FORMEN = 32;
/** Stellen auf der Saite und Lagen einer halben Schwingung. */
export const STELLEN = 65;
const LAGEN = 25;
const SINUS = Array.from({ length: FORMEN }, (_, i) => Float64Array.from({ length: STELLEN }, (__, x) => Math.sin((i + 1) * Math.PI * x / (STELLEN - 1))));

/** Ausschlag je Teilton nach `t` Sekunden, so dass die Saite beim Anriss an der Zupfstelle genau 1 hoch steht. */
function glieder(s, t) {
  let hoch = 0;
  for (let i = 0; i < FORMEN; i += 1) hoch += s.form[i] / (i + 1) * Math.sin((i + 1) * Math.PI * s.stelle);
  const r = s.reste(t);
  return Float64Array.from({ length: FORMEN }, (_, i) => s.form[i] / (i + 1) * r[i] / hoch);
}
/** Legt die Saite in der Lage `phase` (0: ausgelenkt, π: gespiegelt) in `aus`. */
function lege(aus, a, phase, laut) {
  aus.fill(0);
  for (let i = 0; i < FORMEN; i += 1) {
    const y = laut * a[i] * Math.cos((i + 1) * phase), sinus = SINUS[i];
    if (Math.abs(y) > 1e-5) for (let x = 0; x < STELLEN; x += 1) aus[x] += y * sinus[x];
  }
  return aus;
}
/** Die Saite `t` Sekunden nach dem Anriss, in der Lage `phase` ihrer Schwingung. `laut` gleicht sie an eine Messung an. */
export const gestalt = (s, t, phase, laut = 1) => lege(new Float64Array(STELLEN), glieder(s, t), phase, laut);
/** Mehrere Lagen derselben Saite, für die Spur ihrer Bewegung. */
export function gestalten(s, t, phasen, laut = 1) { const a = glieder(s, t); return phasen.map((p) => lege(new Float64Array(STELLEN), a, p, laut)); }

/** Bis wohin die Saite um die Zeit `t` nach oben schwingt; nach unten ist es dasselbe, an ihrer Mitte gespiegelt. */
export function bauch(s, t) {
  const a = glieder(s, t), oben = new Float64Array(STELLEN), y = new Float64Array(STELLEN);
  for (let p = 0; p < LAGEN; p += 1) {
    lege(y, a, Math.PI * p / (LAGEN - 1), 1);
    for (let x = 0; x < STELLEN; x += 1) if (y[x] > oben[x]) oben[x] = y[x];
  }
  return oben;
}

// ── Die Teiltöne am Ausgang ──────────────────────────────────────────────────────────────────────────────────────
const PERIODE = 512;
const WELLE = Float64Array.from({ length: PERIODE }, (_, i) => Math.sin(2 * Math.PI * i / PERIODE));
/** Was der Abgriff an der Stelle `x` von jedem Teilton hört, hinter dem Filter; der Grundton steht. */
function gehoert(s, hz, ecke, resonanz, x) {
  const a = new Float64Array(TEILE), breit = guete(resonanz), eins = (hz / Math.max(1, ecke)) ** 2, doppelt = 2 * Math.cos(Math.PI * x);
  let vor = 0, sinus = Math.sin(Math.PI * x);
  a[0] = s.form[0];
  for (let i = 1; i < TEILE; i += 1) {
    [vor, sinus] = [sinus, doppelt * sinus - vor];
    const r = eins * (i + 1) ** 2;
    a[i] = OBERTON * sinus * s.form[i] / ((1 - r) ** 2 + r * breit);
  }
  return a;
}
/** Drive, wie der Kern ihn rechnet: Die Kennlinie hält den Pegel, die Lautheit bleibt. */
function kennlinie(w) { const g = EINGANG * 10 ** ((w('tantalos.driveDb') || 0) / 20), nach = Math.sqrt(1 + 0.7 * g * g); return (v) => nach * v / Math.sqrt(1 + (g * v) ** 2); }
/** Eine Periode hinter Filter und Drive, mit dem Grundton, der sauber daneben läuft; `hz`: die Note, `ecke`: das Filter. */
export function periode(s, w, hz, ecke, kraft = 1) {
  const a = gehoert(s, hz, ecke, w('filter.resonance'), ABGRIFF), drive = kennlinie(w), y = new Float64Array(PERIODE);
  for (let i = 0; i < TEILE; i += 1) if (Math.abs(a[i]) > 1e-6) for (let p = 0; p < PERIODE; p += 1) y[p] += kraft * a[i] * WELLE[(i + 1) * p % PERIODE];
  return y.map((v, p) => drive(v) + kraft * s.form[0] * WELLE[p]);
}
/** Anderthalb Schwingungen einer A1 in `n` Werten, −1 bis 1: der gerechnete Klang im Ausgang, bis der gemessene da ist. */
export function saitenwelle(w, ecke, n) {
  const y = periode(saite(w), w, 55, ecke), hoch = y.reduce((a, v) => Math.max(a, Math.abs(v)), 1e-6);
  return Float32Array.from({ length: n }, (_, i) => y[Math.round(1.5 * PERIODE * i / n) % PERIODE] / hoch);
}
/** Die Teiltöne dieser Periode in dB gegen den Grundton, der erste zuerst. */
export function spektrum(s, w, hz, ecke, zahl = 48) {
  const y = periode(s, w, hz, ecke), db = [];
  let grund = 1;
  for (let k = 1; k <= zahl; k += 1) {
    let a = 0, b = 0;
    for (let p = 0; p < PERIODE; p += 1) { a += y[p] * WELLE[k * p % PERIODE]; b += y[p] * WELLE[(k * p + PERIODE / 4) % PERIODE]; }
    const pegel = Math.hypot(a, b);
    if (k === 1) grund = pegel || 1;
    db.push(20 * Math.log10(Math.max(1e-6, pegel / grund)));
  }
  return db;
}

/**
 * Eine ganze Note für die Klangkachel, wie `rechneTon` (`einfach-modell.js`) sie nimmt: `p` zählt gezeichnete Schwingungen, `t` Sekunden.
 * Der Zug drängt die ersten Schwingungen zusammen, Feder und Filter formen sie, am Ende liegt die Hand auf der Saite.
 */
export function saitenklang(w, { taktS = 1.875, haltS = 1, hz = 55 } = {}) {
  const s = saite(w, { taktS }), drive = kennlinie(w), resonanz = w('filter.resonance');
  // Der Drive hält eine leiser werdende Saite länger oben: So laut ist sie, wenn ihr Grundton auf `r` steht.
  const pegel = (r) => (drive(r) + r) / (drive(1) + 1);
  let davor = null, umlauf = 0, stufe = -1, a = null, schnell = 1, laut = 1, bis = TEILE;
  return {
    huelle: (t) => pegel(s.rest(1, Math.min(t, haltS)) * Math.exp(-6.908 * Math.max(0, t - haltS) / 0.09)),
    quelle(p, t) {
      // Zug, Filter und Abgriff gelten je ein Achtzigstel des Bildes: Das sieht man nicht, und es kostet ein Zwanzigstel.
      const neu = Math.floor(64 * Math.sqrt(t));
      if (neu !== stufe) {
        stufe = neu;
        schnell = 2 ** (s.ton(t) / 12);
        laut = pegel(s.rest(1, t));
        a = gehoert(s, hz, s.ecke(t), resonanz, ABGRIFF + FEDER_WEG * s.auslenkung(t));
        const r = s.reste(t);
        for (let i = 0; i < TEILE; i += 1) a[i] *= r[i];
        // Was unter einem Tausendstel liegt, ist im Bild kein Punkt.
        for (bis = TEILE; bis > 1 && Math.abs(a[bis - 1]) < 1e-3 * laut;) bis -= 1;
      }
      if (davor !== null) umlauf += (p - davor) * schnell;
      davor = p;
      const stelle = Math.round((umlauf - Math.floor(umlauf)) * PERIODE);
      let v = 0;
      for (let i = 0; i < bis; i += 1) v += a[i] * WELLE[(i + 1) * stelle % PERIODE];
      // Die Hülle kommt beim Zeichnen dazu; der Drive hat sie schon gehört.
      return (drive(v) + a[0] * WELLE[stelle % PERIODE]) / Math.max(0.01, laut);
    },
  };
}
