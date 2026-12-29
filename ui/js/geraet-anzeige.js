// Die Kurven der Gerätebilder als reine Rechnung: Welle, Filter, Abklingen, Kennlinie, für Lethe Oszillator, Mischung, Hüllkurve,
// LFO und Gleiten, für Styx Fahrt, Puls, Schlag, Stimmen und Farbe. Gezeichnet wird in den Bildern der Geräte
// (`geraet-klangbild.js`, `geraet-modulbild.js`, `geraet-bild-*.js`).

const klemme = (v, a, b) => Math.min(b, Math.max(a, v));
const zahl = (v, rueckfall) => (Number.isFinite(Number(v)) ? Number(v) : rueckfall);

// ---------------------------------------------------------------------------------------------
// Welle
// ---------------------------------------------------------------------------------------------

/** Welle über zwei Perioden: Säge steigt je Periode und fällt senkrecht, Rechteck springt. */
export function wellenPunkte(werte = {}, n = 128) {
  const form = werte.form === 'square' ? 'square' : 'saw';
  const oben = 0.82;
  const unten = 0.18;
  const punkte = [];
  if (form === 'square') {
    // Senkrechte Flanken als doppelte Punkte, damit die Linie sie scharf zeichnet.
    for (let p = 0; p < 2; p += 1) {
      const a = p / 2;
      const m = a + 0.25;
      const e = a + 0.5;
      punkte.push({ x: a, y: oben }, { x: m, y: oben }, { x: m, y: unten }, { x: e, y: unten });
    }
    return punkte;
  }
  const schritte = Math.max(2, Math.floor(n / 2));
  for (let p = 0; p < 2; p += 1) {
    for (let i = 0; i <= schritte; i += 1) {
      const t = i / schritte;
      punkte.push({ x: (p + t) / 2, y: unten + (oben - unten) * t });
    }
    punkte.push({ x: (p + 1) / 2, y: unten });
  }
  return punkte;
}

// ---------------------------------------------------------------------------------------------
// Filter
// ---------------------------------------------------------------------------------------------

export const FILTER_MIN_HZ = 20;
export const FILTER_MAX_HZ = 20000;
/** dB-Fenster der Filterkurve: unten −48 dB, oben +18 dB (Platz für den Resonanzbuckel). */
export const FILTER_DB_UNTEN = -48;
export const FILTER_DB_OBEN = 18;

/** x (0..1) einer Frequenz auf der logarithmischen Achse 20 Hz bis 20 kHz. */
export function frequenzX(hz) {
  const f = klemme(zahl(hz, 1000), FILTER_MIN_HZ, FILTER_MAX_HZ);
  return Math.log(f / FILTER_MIN_HZ) / Math.log(FILTER_MAX_HZ / FILTER_MIN_HZ);
}

/**
 * Betrag des Vierpols im analogen Vorbild `(1 + halten·k) / ((1 + s)⁴ + k)` bei `s = j·f/fc` (Lethe, wie `lethe.rs`); `halten`
 * ist „Bass halten“: bei 1 behält der Ton trotz Resonanz seinen ganzen Bass, bei 0 dünnt sie ihn aus.
 */
export function vierpolBetrag(f, fc, k, halten = 0.5) {
  const x = f / fc;
  const r = (1 + x * x) ** 2;
  const th = 4 * Math.atan(x);
  return (1 + halten * k) / Math.hypot(r * Math.cos(th) + k, r * Math.sin(th));
}

/**
 * Betrag des Tiefpasses in dB bei `hz`: zwei Tiefpässe 2. Ordnung in Reihe (Butterworth 4. Ordnung, Güten 0,5412 und
 * 1,3066), die zweite Güte wächst mit der Resonanz.
 */
export function filterDb(hz, grenzHz, resonanz = 0, modell = '', guete = null) {
  if (modell === 'vierpol') {
    const k = 4.2 * klemme(zahl(resonanz, 0), 0, 1);
    const betrag = vierpolBetrag(zahl(hz, 1000), Math.max(1, zahl(grenzHz, 1000)), k);
    // Der Boden liegt weit unter dem Bild: Die 12-dB-Stellung rechnet darauf weiter, ein hoher Boden stiege dort wieder an.
    return 20 * Math.log10(Math.max(betrag, 1e-18));
  }
  const hoch = modell === 'hp24' || modell === 'hp12';
  const lage = zahl(hz, 1000) / Math.max(1, zahl(grenzHz, 1000));
  const w = hoch ? 1 / Math.max(lage, 1e-6) : lage;
  const q1 = 0.5412;
  const q2 = guete ?? (modell === 'hp12' ? 0.7071 : 1.3066) + 8 * klemme(zahl(resonanz, 0), 0, 1);
  const teil = (q) => 1 / ((1 - w * w) ** 2 + (w / q) ** 2);
  const betrag2 = modell === 'hp12' ? teil(q2) : teil(q1) * teil(q2);
  return 10 * Math.log10(Math.max(betrag2, 1e-12));
}

/** Filterkurve (log 20 Hz–20 kHz, dB von −48 bis +18) als Punkte in 0..1. */
export function filterPunkte(werte = {}, n = 128) {
  const grenzHz = klemme(zahl(werte.grenzHz, 1000), FILTER_MIN_HZ, FILTER_MAX_HZ);
  const resonanz = zahl(werte.resonanz, 0);
  const modell = ['vierpol', 'hp24', 'hp12'].includes(werte.modell) ? werte.modell : '';
  const anzahl = Math.max(2, n);
  const punkte = [];
  for (let i = 0; i < anzahl; i += 1) {
    const x = i / (anzahl - 1);
    const hz = FILTER_MIN_HZ * (FILTER_MAX_HZ / FILTER_MIN_HZ) ** x;
    const db = filterDb(hz, grenzHz, resonanz, modell);
    punkte.push({ x, y: klemme((db - FILTER_DB_UNTEN) / (FILTER_DB_OBEN - FILTER_DB_UNTEN), 0, 1) });
  }
  return punkte;
}

/** Grenzfrequenz, bis zu der die Hüllkurve das Filter öffnet: grenzHz · 2^huellOkt (geklemmt). */
export function oeffnungHz(werte = {}) {
  const grenzHz = zahl(werte.grenzHz, 1000);
  const okt = zahl(werte.huellOkt, 0);
  return klemme(grenzHz * 2 ** okt, FILTER_MIN_HZ, FILTER_MAX_HZ);
}

// ---------------------------------------------------------------------------------------------
// Abklingen über vier Schritte
// ---------------------------------------------------------------------------------------------

/** Hauptverlauf bei Akzent, höchstens so lang wie der normale (charon.rs AKZENT_ABKLINGEN_S). */
export const AKZENT_ABKLINGEN_S = 0.065;

/**
 * Verlauf der Hüllkurve E über vier Schritte (Sinnbild der Acid-Phrase). Liefert [{ x, y, ton }] in
 * 0..1; `ton` ist die Tonlinie (Gleitbogen), y die Hüllkurve.
 */
export function abklingPunkte(werte = {}, n = 128) {
  const abklingS = Math.max(0.001, zahl(werte.abklingS, 0.2));
  const akzent = klemme(zahl(werte.akzent, 0.5), 0, 1);
  const gleitenS = Math.max(0.0005, zahl(werte.gleitenS, 0.06));
  const schrittS = Math.max(0.01, zahl(werte.schrittS, 60 / 128 / 4));
  const akzentS = Math.min(abklingS, AKZENT_ABKLINGEN_S);
  const skala = 0.92 / 1.8;
  const toene = [0.3, 0.62, 0.3, 0.46];
  const anzahl = Math.max(8, n);
  const punkte = [];
  for (let i = 0; i < anzahl; i += 1) {
    const x = i / (anzahl - 1);
    const schritt = Math.min(3, Math.floor(x * 4));
    const t = (x * 4 - schritt) * schrittS;
    let e;
    let hoehe = skala;
    let ton = toene[schritt];
    if (schritt === 0) {
      e = Math.exp(-t / abklingS);
    } else if (schritt === 1) {
      e = Math.exp(-(t + schrittS) / abklingS);
      ton = toene[1] + (toene[0] - toene[1]) * Math.exp(-t / gleitenS);
    } else if (schritt === 2) {
      e = Math.exp(-t / akzentS);
      hoehe = skala * (1 + 0.8 * akzent * e);
    } else {
      e = Math.exp(-t / abklingS);
    }
    punkte.push({ x, y: klemme(hoehe * e, 0, 1), ton });
  }
  return punkte;
}

// ---------------------------------------------------------------------------------------------
// Drive-Kennlinie (wörtlich aus charon_drive.rs)
// ---------------------------------------------------------------------------------------------

export const DRIVE_BIAS = 0.3;
/** y-Skala der Kennlinie: ±1,35, damit die asymmetrische (bis −1,29) ganz im Bild bleibt. */
const KENN_SKALA = 1.35;

/** Die Kennlinie der Engine: weich tanh, hart clip, asymmetrisch tanh(v + 0,3) − tanh(0,3). */
export function kennlinie(art, v) {
  if (art === 'hard') return klemme(v, -1, 1);
  if (art === 'asym') return Math.tanh(v + DRIVE_BIAS) - Math.tanh(DRIVE_BIAS);
  return Math.tanh(v);
}

/**
 * Übertragungskennlinie für Eingang −1..1 (x 0..1) und Ausgang ±1,35 (y 0..1). driveDb ≤ 0
 * heißt Drive aus.
 */
export function kennlinienPunkte(werte = {}, n = 128) {
  const driveDb = zahl(werte.driveDb, 0);
  const art = werte.art === 'hard' || werte.art === 'asym' ? werte.art : 'soft';
  const aus = !(driveDb > 0);
  const d = 10 ** (driveDb / 20);
  const anzahl = Math.max(3, n | 1);
  const punkte = [];
  for (let i = 0; i < anzahl; i += 1) {
    const x = i / (anzahl - 1);
    const ein = x * 2 - 1;
    const aus2 = aus ? ein : kennlinie(art, d * ein);
    punkte.push({ x, y: klemme(0.5 + aus2 / (2 * KENN_SKALA), 0, 1) });
  }
  punkte.aus = aus;
  return punkte;
}

// ---------------------------------------------------------------------------------------------
// Lethe: Oszillator, Mischung, Hüllkurve, LFO, Gleiten oszillator { stimmung, breite, intervall, osz2, tonhub,
// tonzeit[, dauerS] } lethe.tuneSemitones, pulseWidth, osc2Semitones, osc2Level, pitchEnvSemitones, pitchEnvSeconds
//   mischung   { saege, puls, osz2, sub, rauschen, breite, intervall, subArt }   Mischerpegel, subMode 0..4
//   adsr       { anstieg, abfall, halten, ausklang, tor }                       attack/decay/sustain/release, vcaMode
//   lfo        { form }                                                         lfoWave 0..3
//   gleiten    { gleitenS, art }                                                glideSeconds, glideMode 0..2
//   filter     wie oben, dazu modell: 'vierpol'

/** Das Oszillatorbild ist ein Oszilloskop: 25 ms ab dem Anschlag bei 110 Hz · 2^(Stimmung/12). */
export const OSZ_GRUND_HZ = 110;
export const OSZ_DAUER_S = 0.025;
const HOCH = 0.8;
const TIEF = 0.2;

const frac = (v) => v - Math.floor(v);

/** Ein Zufallsstrom für Bilder: immer dieselben Werte, damit ein Bild in Ruhe ruht. */
function zufallsstrom(saat = 0x2f6b) {
  let s = saat;
  return () => {
    s = (Math.imul(s, 1103515245) + 12345) >>> 0;
    return ((s >>> 8) / 0xffffff) * 2 - 1;
  };
}

/** Der Sub aus der Phase von Oszillator 1, wie in der Engine (`lethe.rs`), ohne Bandbegrenzung. */
function subWelle(art, u) {
  switch (art) {
    case 0: return frac(u / 2) < 0.5 ? 1 : -1;
    case 1: return frac(u / 4) < 0.5 ? 1 : -1;
    case 2: return (frac(u / 4) < 0.25 ? 1 : -1) + 0.5;
    case 3: return Math.sin(Math.PI * u);
    default: return Math.sin(2 * Math.PI * u);
  }
}

/**
 * Phase in Perioden an n + 1 gleichmäßigen Stützen über `dauerS`: Momentanfrequenz f(t) = f₀ · 2^(Tonhub · e^(−t/τ) / 12),
 * die Phase als Summe (Mittelpunktregel).
 */
function phasen(f0, hub, tau, dauerS, n) {
  const dt = dauerS / n;
  const ph = [0];
  let p = 0;
  for (let i = 1; i <= n; i += 1) {
    p += f0 * 2 ** ((hub * Math.exp(-((i - 0.5) * dt) / tau)) / 12) * dt;
    ph.push(p);
  }
  return ph;
}

/**
 * Oszilloskop ab dem Anschlag: Oszillator 1 als Puls mit Tastverhältnis = Breite (Flanken als doppelte Punkte), Oszillator 2 als
 * Säge im Intervall (`punkte.zweite`, `punkte.zweiteAn` nur bei Pegel > 0). Der Tonhub verdichtet die ersten Perioden. Jeder der
 * fünf Oszillatorknöpfe bewegt das Bild.
 */
export function oszillatorPunkte(werte = {}, n = 256) {
  const f0 = OSZ_GRUND_HZ * 2 ** (klemme(zahl(werte.stimmung, 0), -48, 48) / 12);
  const breite = klemme(zahl(werte.breite, 0.5), 0.01, 0.99);
  const r2 = 2 ** (zahl(werte.intervall, 0) / 12);
  const hub = zahl(werte.tonhub, 0);
  const tau = Math.max(0.0005, zahl(werte.tonzeit, 0.05));
  const dauerS = Math.max(0.001, zahl(werte.dauerS, OSZ_DAUER_S)), start = zahl(werte.start, 0);
  const anzahl = Math.max(16, n);
  const ph = phasen(f0, hub, tau, dauerS, anzahl);
  const punkte = [];
  const zweite = [];
  let vorher = null;
  for (let i = 0; i <= anzahl; i += 1) {
    const x = i / anzahl;
    const y = frac(ph[i] + start) < breite ? HOCH : TIEF;
    if (vorher !== null && y !== vorher) punkte.push({ x, y: vorher });
    punkte.push({ x, y });
    vorher = y;
    zweite.push({ x, y: TIEF + (HOCH - TIEF) * frac(ph[i] * r2 + start) });
  }
  punkte.zweite = zweite;
  punkte.zweiteAn = zahl(werte.osz2, 0) > 0;
  return punkte;
}

/** Die Mischung über vier Perioden von Oszillator 1 (der Sub zwei Oktaven tiefer zeigt so eine ganze Periode). */
export function mischungPunkte(werte = {}, n = 256) {
  const saege = zahl(werte.saege, 1);
  const puls = zahl(werte.puls, 0);
  const osz2 = zahl(werte.osz2, 0);
  const sub = zahl(werte.sub, 0);
  const rausch = zahl(werte.rauschen, 0);
  const breite = klemme(zahl(werte.breite, 0.5), 0.05, 0.5);
  const r2 = 2 ** (zahl(werte.intervall, 0) / 12);
  const art = Math.round(zahl(werte.subArt, 0));
  const anzahl = Math.max(8, n);
  const zufall = zufallsstrom();
  const roh = [];
  let max = 0;
  for (let i = 0; i <= anzahl; i += 1) {
    const u = (i / anzahl) * 4;
    const u1 = frac(u);
    let s = saege * (2 * u1 - 1) + puls * ((u1 < breite ? 1 : -1) - (2 * breite - 1));
    s += osz2 * (2 * frac(u * r2) - 1) + sub * subWelle(art, u) + rausch * zufall();
    roh.push(s);
    max = Math.max(max, Math.abs(s));
  }
  const teiler = max > 1e-9 ? max : 1;
  return roh.map((s, i) => ({ x: i / anzahl, y: 0.5 + (s / teiler) * 0.42 }));
}

/**
 * ADSR: Anstieg bis 1, Abfall und Ausklang über drei Zeitkonstanten, Halten als feste Strecke (20 % der Breite); die
 * Zeiten logarithmisch gestaucht, damit 2 ms und 10 s im selben Bild lesbar sind. `halteAnfang`/`halteEnde` (x) und
 * `tor` (Gate-Verstärker: die Hüllkurve wirkt nur aufs Filter, das Tor zeigt den Verstärker) am Ergebnis.
 */
export function adsrPunkte(werte = {}, n = 128) {
  const a = Math.max(0.0015, zahl(werte.anstieg, 0.002));
  const d = Math.max(0.002, zahl(werte.abfall, 0.25));
  const s = klemme(zahl(werte.halten, 0.4), 0, 1);
  const r = Math.max(0.002, zahl(werte.ausklang, 0.08));
  const lw = (t) => Math.log1p(t / 0.004);
  const halte = 0.2;
  const skala = (1 - halte) / (lw(a) + lw(3 * d) + lw(3 * r));
  const xa = lw(a) * skala;
  const xd = xa + lw(3 * d) * skala;
  const xs = xd + halte;
  const y = (p) => 0.06 + p * 0.88;
  const k = Math.max(8, Math.round(n / 4));
  const punkte = [];
  for (let i = 0; i <= k; i += 1) {
    const t = (i / k) * a;
    punkte.push({ x: (i / k) * xa, y: y(Math.min(1, 1.2 * (1 - Math.exp((-t * 1.791759469) / a)))) });
  }
  for (let i = 1; i <= k; i += 1) punkte.push({ x: xa + (i / k) * (xd - xa), y: y(s + (1 - s) * Math.exp(-3 * (i / k))) });
  const ende = s + (1 - s) * Math.exp(-3);
  punkte.push({ x: xs, y: y(ende) });
  for (let i = 1; i <= k; i += 1) punkte.push({ x: xs + (i / k) * (1 - xs), y: y(ende * Math.exp(-3 * (i / k))) });
  punkte.halteAnfang = xd;
  punkte.halteEnde = xs;
  punkte.tor = Boolean(werte.tor);
  return punkte;
}

/** Drei Perioden des LFO in seiner Form: Dreieck, Rechteck, Zufall (gehaltene Stufen), Rauschen. */
export function lfoPunkte(werte = {}, n = 192) {
  const form = Math.round(zahl(werte.form, 0));
  const perioden = 3;
  const y = (v) => 0.5 + v * 0.4;
  const anzahl = Math.max(12, n);
  const zufall = zufallsstrom(0x51a7);
  const punkte = [];
  if (form === 2) {
    for (let p = 0; p < perioden * 2; p += 1) {
      const wert = zufall();
      punkte.push({ x: p / (perioden * 2), y: y(wert) }, { x: (p + 1) / (perioden * 2), y: y(wert) });
    }
    return punkte;
  }
  if (form === 3) {
    const k = Math.max(12, Math.round(anzahl / 3));
    for (let i = 0; i <= k; i += 1) punkte.push({ x: i / k, y: y(zufall() * 0.9) });
    return punkte;
  }
  let vorher = null;
  for (let i = 0; i <= anzahl; i += 1) {
    const x = i / anzahl;
    const u = frac(x * perioden);
    const wert = form === 1 ? (u < 0.5 ? 1 : -1) : u < 0.25 ? 4 * u : u < 0.75 ? 2 - 4 * u : 4 * u - 4;
    if (form === 1 && vorher !== null && wert !== vorher) punkte.push({ x, y: y(vorher * 0.9) });
    punkte.push({ x, y: y(wert * 0.9) });
    vorher = wert;
  }
  return punkte;
}

/**
 * Zwei Töne und die Tonlinie dazwischen: „aus“ springt, „gebunden“ gleitet aus dem gehaltenen Ton (die Balken
 * überlappen), „immer“ gleitet auch zwischen getrennten Tönen. Die Notenbalken stehen in `punkte.balken`.
 */
export function gleitPunkte(werte = {}, n = 128) {
  const tau = Math.max(0, zahl(werte.gleitenS, 0));
  const art = Math.round(zahl(werte.art, 1));
  const fenster = 0.6;
  const t0 = 0.2;
  const xt = t0 / fenster;
  const tief = 0.25;
  const hoch = 0.75;
  const k = Math.max(16, n);
  const punkte = [{ x: 0, y: tief }, { x: xt, y: tief }];
  for (let i = 1; i <= k; i += 1) {
    const x = xt + ((1 - xt) * i) / k;
    const t = x * fenster - t0;
    const rest = art === 0 || tau <= 0 ? 0 : Math.exp(-t / tau);
    punkte.push({ x, y: hoch + (tief - hoch) * rest });
  }
  punkte.balken = [
    { von: 0.02, bis: art === 1 ? xt + 0.05 : xt - 0.05, y: 0.08 },
    { von: xt, bis: 0.98, y: 0.92 },
  ];
  return punkte;
}

// ---------------------------------------------------------------------------------------------
// Fächer: die sieben Sägen über Verstimmung oder Stereolage
// ---------------------------------------------------------------------------------------------

/** Relative Frequenzversätze der sieben Sägen bei D = 1 (Tab. 1 der Quelle) — wie `geraete/elysion.rs`. */
const VERSATZ = Object.freeze([-0.11002313, -0.06288439, -0.01952356, 0, 0.01991221, 0.06216538, 0.10745242]);
/** Die 17 Messpunkte der Verstimmungskennlinie (Tab. 2 der Quelle) — wie `geraete/elysion.rs`. */
const KENNLINIE = Object.freeze([0, 0.00967268, 0.0220363, 0.0339636, 0.0467636, 0.0591273, 0.0714909, 0.0838545,
  0.0967273, 0.121527, 0.147127, 0.193455, 0.243418, 0.2933815, 0.343345, 0.3928, 1]);
/** Lage jeder Säge im Stereobild bei Breite 1 (Paare gespiegelt, `FAECHER` in `geraete/elysion.rs`). */
const LAGE = Object.freeze([-1, 0.61, -0.24, 0, 0.24, -0.61, 1]);

/** Die Verstimmung D zum Regler 0 … 1, stückweise linear wie die Engine (Regler 0,1 gibt außen ±3,4 Cent). */
export function verstimmung(regler) {
  const m = klemme(zahl(regler, 0), 0, 1) * 127;
  if (m <= 7) return KENNLINIE[1] * (m / 7);
  const lage = (m - 7) / 8;
  const i = Math.min(14, Math.floor(lage));
  return KENNLINIE[i + 1] + (KENNLINIE[i + 2] - KENNLINIE[i + 1]) * (lage - i);
}

/**
 * Das Bild „Fächer“ als Punkte in 0..1 (reine Funktion, in Node prüfbar): sieben schmale Spitzen. Ansicht `verstimmung`:
 * x = Abstand der Säge vom Ton in Cent (die Achse wächst mit der Verstimmung, mindestens ±25 Cent); Ansicht `breite`: x =
 * Lage im Stereobild. Höhe: Gewicht der Säge nach der Mischkurve (Mitte gegen Seiten).
 * @param {{ ansicht?: string, detune?: number, mix?: number, breite?: number }} werte
 */
export function faecherPunkte(werte = {}, n = 192) {
  const mix = klemme(zahl(werte.mix, 0.75), 0, 1);
  const mitte = -0.55366 * mix + 0.99785;
  const seite = -0.73764 * mix * mix + 1.2841 * mix + 0.044372;
  const oben = Math.max(mitte, seite, 1e-6);
  const d = verstimmung(werte.detune);
  const cent = VERSATZ.map((o) => 1200 * Math.log2(1 + o * d));
  const spanne = Math.max(25, 1.15 * Math.max(...cent.map(Math.abs)));
  const breite = klemme(zahl(werte.breite, 0.7), 0, 1);
  const spitzen = VERSATZ.map((_, i) => ({
    x: werte.ansicht === 'breite' ? 0.5 + 0.45 * breite * LAGE[i] : 0.5 + (0.45 * cent[i]) / spanne,
    h: (0.9 * (i === 3 ? mitte : seite)) / oben,
  }));
  const anzahl = Math.max(2, n);
  const punkte = [];
  for (let j = 0; j < anzahl; j += 1) {
    const x = j / (anzahl - 1);
    let y = 0;
    for (const s of spitzen) y = Math.max(y, s.h * Math.max(0, 1 - Math.abs(x - s.x) / 0.02));
    punkte.push({ x, y });
  }
  return punkte;
}

// ---------------------------------------------------------------------------------------------
// Styx: Fahrt, Puls, Schlag, Stimmen und Farbe — Sinnbilder nach den Formeln von `geraete/styx.rs`
// ---------------------------------------------------------------------------------------------

const LOG2_20 = Math.log2(FILTER_MIN_HZ);
const LOG2_20K = Math.log2(FILTER_MAX_HZ);
const stufeHz = (l) => klemme((l - LOG2_20) / (LOG2_20K - LOG2_20), 0, 1);
const stufeDb = (db) => klemme((db + 60) / 60, 0, 1);

/** Die Bias-Kurve wie in `styx.rs`: `q = p/(1 + s·(1 − p))`, `s = 1/b − 2`, `b = 0,5 − 0,4·Kurve`; der Bogen
 *  läuft hin und zurück. */
export function styxKurve(p, kurve = 0, bogen = false) {
  const b = 0.5 - 0.4 * klemme(zahl(kurve, 0), -1, 1);
  const s = 1 / b - 2;
  const x = klemme(p, 0, 1);
  const pp = bogen ? 4 * x * (1 - x) : x;
  return pp / (1 + s * (1 - pp));
}

/**
 * Die Fahrt eines Übergangs als Punkte in 0..1. `y` ist der Pegel (−60 … 0 dB), `f` die Eckfrequenz (20 Hz … 20 kHz
 * logarithmisch), `ton` die Tonhöhe (±48 HT um die Note, `null` ohne Tonfahrt). `pegelLinear`: Der Pegel folgt der
 * Zeit statt der Kurve (die Fahne des Einschlags).
 * @param {{ dauerS?: number, fahneS?: number, kurve?: number, bogen?: boolean, startHz?: number, endHz?: number,
 * startDb?: number, endDb?: number, dunkel?: number, startHt?: number|null, pegelLinear?: boolean }} werte
 */
export function fahrtPunkte(werte = {}, n = 128) {
  const dauer = Math.max(0.01, zahl(werte.dauerS, 7));
  const fahne = Math.max(0.01, zahl(werte.fahneS, 0.5));
  const l0 = Math.log2(Math.max(1, zahl(werte.startHz, 180)));
  const l1 = Math.log2(Math.max(1, zahl(werte.endHz, 9000)));
  const d0 = zahl(werte.startDb, -20);
  const d1 = zahl(werte.endDb, 0);
  const dunkel = Math.max(0, zahl(werte.dunkel, 2));
  const ht = werte.startHt === null || werte.startHt === undefined ? null : zahl(werte.startHt, 0);
  const ende = klemme(dauer / (dauer + fahne), 0.55, 0.9);
  const tonY = (h) => (ht === null ? null : klemme(0.5 + h / 96, 0, 1));
  const anzahl = Math.max(8, n);
  const punkte = [];
  for (let i = 0; i <= anzahl; i += 1) {
    const x = i / anzahl;
    const p = Math.min(1, x / ende);
    const q = styxKurve(p, werte.kurve, werte.bogen);
    const pegel = werte.pegelLinear ? d0 + (d1 - d0) * p : d0 + (d1 - d0) * q;
    const nach = x > ende ? (x - ende) / (1 - ende) : 0;
    punkte.push({
      x,
      y: stufeDb(pegel - 60 * nach),
      f: stufeHz(l0 + (l1 - l0) * q - dunkel * nach),
      ton: tonY((ht ?? 0) * (1 - q)),
    });
  }
  punkte.ende = ende;
  return punkte;
}

/**
 * Der Puls über ein Fenster von höchstens vier Sekunden: `1 − Tiefe·(1 − h(φ))` mit `h = 16φ²(1 − φ)²` (Tal auf dem
 * Schlag, Gipfel im Offbeat), die Rate läuft von Start nach Ende. Tiefe 0 ist eine Gerade oben.
 */
export function pulsPunkte(werte = {}, n = 192) {
  const tiefe = klemme(zahl(werte.tiefe, 0), 0, 1);
  const r0 = Math.max(0.1, zahl(werte.startHz, 2.3));
  const r1 = Math.max(0.1, zahl(werte.endHz, 9.2));
  const fenster = klemme(6 / r0, 1, 4);
  const anzahl = Math.max(32, n);
  const dt = fenster / anzahl;
  const punkte = [];
  let phi = 0;
  for (let i = 0; i <= anzahl; i += 1) {
    const u = phi * (1 - phi);
    punkte.push({ x: i / anzahl, y: 0.08 + 0.84 * (1 - tiefe * (1 - 16 * u * u)) });
    phi = frac(phi + (r0 + ((r1 - r0) * i) / anzahl) * dt);
  }
  return punkte;
}

/**
 * Der Einschlag: Hüllkurve des Subs in dB (`y`, 60 dB je Abklingzeit), der Körper dreimal so schnell (`koerper`) und
 * der Tonfall (`ton`), der nach vier Zeitkonstanten genau auf der Note landet (wie `styx.rs`).
 */
export function schlagPunkte(werte = {}, n = 128) {
  const abklingen = Math.max(0.05, zahl(werte.abklingenS, 1.2));
  const tau = Math.max(0.003, zahl(werte.tonfallS, 0.07));
  const hub = Math.max(0, zahl(werte.tonfallHt, 19));
  const fenster = klemme(abklingen * 1.1, 6 * tau, 6);
  const e4 = Math.exp(-4);
  const anzahl = Math.max(16, n);
  const punkte = [];
  for (let i = 0; i <= anzahl; i += 1) {
    const t = (i / anzahl) * fenster;
    const x = t >= 4 * tau ? 0 : (Math.exp(-t / tau) - e4) / (1 - e4);
    punkte.push({
      x: i / anzahl,
      y: stufeDb((-60 * t) / abklingen),
      koerper: stufeDb((-180 * t) / abklingen),
      ton: klemme(0.06 + (0.88 * hub * x) / 48, 0, 1),
    });
  }
  return punkte;
}

/** Die drei Stimmen der Tonfahrt als schmale Spitzen über ihrer Verstimmung (±60 Cent), die Seiten so hoch wie
 *  „Stimmen“ sie mischt. */
export function stimmenPunkte(werte = {}, n = 192) {
  const cent = klemme(zahl(werte.cent, 14), 0, 60);
  const spread = klemme(zahl(werte.stimmen, 0.8), 0, 1);
  const spitzen = [
    { x: 0.5, h: 0.9 },
    { x: 0.5 - (0.42 * cent) / 60, h: 0.9 * spread },
    { x: 0.5 + (0.42 * cent) / 60, h: 0.9 * spread },
  ];
  const anzahl = Math.max(2, n);
  const punkte = [];
  for (let j = 0; j < anzahl; j += 1) {
    const x = j / (anzahl - 1);
    let y = 0;
    for (const s of spitzen) y = Math.max(y, s.h * Math.max(0, 1 - Math.abs(x - s.x) / 0.025));
    punkte.push({ x, y });
  }
  return punkte;
}

/**
 * Die Farbe des Rauschens als Pegel über der Frequenz (log 20 Hz–20 kHz, −24 … +12 dB, 0 dB bei 1 kHz): weiß ist
 * flach, rosa fällt 3 dB je Oktave über zwei Glieder (Pole 320 und 2560 Hz, Nullstellen √8-fach darüber, wie
 * `styx.rs`). Analog gerechnet, darum ein Sinnbild.
 */
export function farbePunkte(werte = {}, n = 128) {
  const c = klemme(zahl(werte.farbe, 0.7), 0, 1);
  const glied = (f) => [320, 2560].reduce((m, p) => m * Math.sqrt((f * f + 8 * p * p) / (f * f + p * p)), 1);
  const bezug = glied(1000);
  const anzahl = Math.max(2, n);
  const punkte = [];
  for (let i = 0; i < anzahl; i += 1) {
    const x = i / (anzahl - 1);
    const hz = FILTER_MIN_HZ * (FILTER_MAX_HZ / FILTER_MIN_HZ) ** x;
    const betrag = 1 - c + (c * glied(hz)) / bezug;
    punkte.push({ x, y: klemme((20 * Math.log10(Math.max(betrag, 1e-6)) + 24) / 36, 0, 1) });
  }
  return punkte;
}
