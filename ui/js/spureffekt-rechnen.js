/** Was ein Spureffekt mit dem Klang macht, als Rechnung für Bild und Anzeige — dieselben Formeln und Zahlen wie in der
 * Engine (`engine/src/audio/dsp/`), ohne DOM. Wer dort eine Konstante ändert, ändert sie hier. */
import { tonKennung } from './tonart.js';

const klemme = (w, a = 0, b = 1) => Math.max(a, Math.min(b, w));
const db = x => 20 * Math.log10(Math.max(1e-6, x));

// ── Clubfilter (`clubfilter.rs`) ─────────────────────────────────────────────────
const TOTGANG = 0.004, DAEMPFUNG = {vor: 1.847759, steil: 0.7653669, sanft: Math.SQRT2, knapp: 0.03, frei: -0.06};

/** Wo das Filter bei der Stellung `p` steht: `art` ist aus, tief, hoch oder form. */
export function clubfilterHz(p, mode) {
  if (mode === 'morph') return {art: 'form', hz: 734.85 * 2 ** (4.6144 * p), anlauf: 1};
  if (Math.abs(p) < TOTGANG) return {art: 'aus', hz: p < 0 ? 28_000 : 10, anlauf: 0};
  return p < 0 ? {art: 'tief', hz: 28_000 * 2 ** (8.87 * p), anlauf: klemme(-p / 0.1)} : {art: 'hoch', hz: 10 * 2 ** (10.228819 * p), anlauf: klemme(p / 0.2)};
}
/** Die Dämpfung der Resonanz; am Anschlag schwingt es von selbst, im Bild steht dort die knappste gezeichnete. */
function daempfung(r, steil) {
  const offen = steil ? DAEMPFUNG.steil : DAEMPFUNG.sanft;
  return Math.max(0.02, r <= 0.9 ? offen * (DAEMPFUNG.knapp / offen) ** ((r / 0.9) ** 1.3) : DAEMPFUNG.knapp + (r - 0.9) * 10 * (DAEMPFUNG.frei - DAEMPFUNG.knapp));
}
/** Eine Stufe bei `u = f/f0`: `(Tief + j·Band·u − Hoch·u²) / (1 − u² + j·d·u)`, als [Re, Im]. */
function stufe(u, d, [tief, band, hoch]) {
  const zr = tief - hoch * u * u, zi = band * u, nr = 1 - u * u, ni = d * u, n = nr * nr + ni * ni;
  return [(zr * nr + zi * ni) / n, (zi * nr - zr * ni) / n];
}
const mal = ([a, b], [c, d]) => [a * c - b * d, a * d + b * c];

/**
 * Der Frequenzgang des Clubfilters. `bei(hz)` gibt Dezibel: `summe` samt Mischung, `unten` und `oben` je Stufe für sich.
 * @param {{sweep: number, resonance: number, spreadOct: number, morph: number, mode: string, slope: string, mix: number}} w
 */
export function clubfilterGang(w) {
  const lage = clubfilterHz(w.sweep, w.mode), steil = w.slope !== 'gentle', abstand = w.spreadOct * lage.anlauf, d = daempfung(w.resonance * lage.anlauf, steil);
  const form = lage.art === 'form' ? w.morph : lage.art === 'tief' ? -1 : 1, an = [Math.max(0, -form), 1 - Math.abs(form), Math.max(0, form)];
  const weit = Math.min(1, abstand), halb = 2 ** (abstand / 2), dUnten = steil ? DAEMPFUNG.vor + weit * (d - DAEMPFUNG.vor) : d;
  const erst = steil ? [an[0], an[1] * (DAEMPFUNG.vor + weit * (1 - DAEMPFUNG.vor)), an[2]] : an, neben = 0.5 * Math.min(1, 4 * abstand);
  return {
    ...lage, abstand, spitzen: [lage.hz / halb, lage.hz * halb],
    bei(hz) {
      if (lage.art === 'aus') return {summe: 0, unten: 0, oben: 0};
      const a = stufe(hz / (lage.hz / halb), dUnten, erst), b = stufe(hz / (lage.hz * halb), d, an);
      const h = steil ? mal(a, b) : [b[0] + neben * (a[0] - b[0]), b[1] + neben * (a[1] - b[1])];
      return {summe: db(Math.hypot(1 - w.mix + w.mix * h[0], w.mix * h[1])), unten: db(Math.hypot(...a)), oben: db(Math.hypot(...b))};
    },
  };
}
/** Der Biss davor: `G·x / √(1 + (G²−1)·x²)`, so ausgeglichen, dass eine Spitze von 0,35 bleibt. */
export const clubfilterBiss = w => { const g = 10 ** (w.driveDb / 20), rund = g * g - 1, laut = Math.sqrt(1 + rund * 0.1225); return x => laut * x / Math.sqrt(1 + rund * x * x); };
/** Über null staucht die Achse: Eine Resonanz von 30 dB bleibt im Bild und wird nie platt. */
export const gestaucht = x => (x > 0 ? 22 * Math.tanh(x / 22) : x);
/** Der Weg des Griffs von `von` nach `bis` als Strecken in Hertz. Über die Mitte hinweg geht der Tiefpass oben hinaus, und
 * der Hochpass kommt unten herein: zwei Strecken. */
export function clubfilterWeg(von, bis, mode) {
  const a = klemme(Math.min(von, bis), -1, 1), e = klemme(Math.max(von, bis), -1, 1), hz = p => clubfilterHz(p, mode).hz;
  if (mode === 'morph') return [[hz(a), hz(e)]];
  return [...(a < -TOTGANG ? [[hz(a), hz(Math.min(e, -TOTGANG))]] : []), ...(e > TOTGANG ? [[hz(Math.max(a, TOTGANG)), hz(e)]] : [])];
}

/** Wo die Schwingung auf jedem Sechzehntel ihres Hinwegs steht, in Hertz: ein langer Umlauf geht in vielen kleinen Schritten,
 * ein kurzer in wenigen weiten. Wo der Griff offen steht, ist nichts. */
export function clubfilterSchritte(w) {
  const aus = [];
  for (let k = 1; k <= Math.min(32, 2 * w.waveBeats + 1e-6); k++) {
    const g = clubfilterHz(klemme(w.sweep + w.waveDepth * (1 - Math.cos(Math.PI * k / 2 / w.waveBeats)) / 2, -1, 1), w.mode);
    if (g.art !== 'aus') aus.push(g.hz);
  }
  return aus;
}

// ── Bandecho (`bandecho.rs`) ─────────────────────────────────────────────────────
const SCHWANKUNG = [[0.55, 0.5], [0.89, 0.3], [1.43, 0.2], [6.1, 0.4], [9.7, 0.35], [15.3, 0.25]];
/** Wie weit die Tonhöhe nach `s` Sekunden daneben liegt, in Cent. */
export function bandCent(w, s) {
  const tiefe = [0.02 * w.wow ** 2, 0.006 * w.flutter ** 2]; let x = 0;
  for (let i = 0; i < 6; i++) x += tiefe[i < 3 ? 0 : 1] * SCHWANKUNG[i][1] * Math.sin(2 * Math.PI * SCHWANKUNG[i][0] * s);
  return 1200 * Math.log2(1 + x);
}
/** Der Abstand der Wiederholungen in Schlägen. */
export const bandSchlaege = (w, bpm) => (w.timeBeats > 0 ? w.timeBeats : w.timeMs / 60_000 * bpm);
/** Bis wohin das Echo hell ist, in Hz: Bei der Eimerkette fällt die Grenze mit der Zeit (ein Drittel ihres Takts). */
export const bandGrenze = (w, bpm) => (w.medium === 'bucket' ? Math.min(w.highCutHz, Math.max(900, 4096 / 6 * bpm / 60 / Math.max(bandSchlaege(w, bpm), 0.001))) : w.highCutHz);
/** Was ein Ton mit Spitze `v` auf dem Band wird (`bespiele` in `bandecho.rs`). Der Eimerkette hebt ein Kompressor alles unter
 * −12 dBFS an, und der Expander senkt es dahinter wieder: Was die Sättigung nimmt, fehlt dort doppelt. */
function bandTon(w) {
  const g = 10 ** (w.driveDb / 20), satt = v => v / Math.hypot(1, g * v);
  if (w.medium !== 'bucket') return satt;
  return v => { const b = satt(v * Math.min(4, Math.max(1, Math.sqrt(0.25 / v)))); return b * Math.min(1, Math.max(0.25, 4 * b)); };
}
/** Wie ein Umlauf eine Wiederholung staucht, bezogen auf die erste; der Schlag davor hat Spitze ein Halb. Zurück ins Band geht der
 * Ton vor dem Ausgleich des Pegels: Die Wiederholungen fallen mit der Rückkopplung, Wärme hält sie nicht auf. */
export const bandStauchung = w => { const ton = bandTon(w), erste = ton(0.5); return x => (x > 0 ? ton(x * erste) / erste : 0); };
/** Wie hoch die erste Wiederholung bei vollem Echo gegen diesen Schlag steht: Ausgeglichen ist das Band bei −12 dBFS, lauter wird
 * gestaucht. */
export const bandPegel = w => 2 * bandTon(w)(0.5) * Math.hypot(1, 10 ** (w.driveDb / 20) / 4) ** (w.medium === 'bucket' ? 1.5 : 1);
/** Was ein Umlauf je Frequenz durchlässt: Tiefen und Höhen, je zwölf Dezibel je Oktave. */
export const bandUmlauf = (w, bpm) => { const hoch = bandGrenze(w, bpm); return hz => { const u = (hz / w.lowCutHz) ** 2; return u / Math.hypot(1, u) / Math.hypot(1, (hz / hoch) ** 2); }; };
/** Die Wiederholungen als `[Schlag, links, rechts]`, die erste mit Höhe 1; mehr als 1 trägt das Band nicht. */
export function bandWiederholungen(w, bpm, bis, stauche = x => x) {
  const t = bandSchlaege(w, bpm), s = w.pingPong, g = 1 - s, haelt = w.hold >= 0.5, erste = Math.max(g + Math.SQRT2 * s, 1e-6), aus = [];
  if (!(t > 0.005)) return aus;
  let l = 1, r = g / erste;
  for (let k = 1; k * t <= bis + 1e-9 && k < 400; k++) {
    if (Math.max(l, r) < 0.004) break;
    aus.push([k * t, l, r]);
    // Gehalten läuft die Schleife unverändert um; ab halbem Ping-Pong tauscht jeder Umlauf ganz die Seiten.
    if (haelt) { if (s >= 0.5) [l, r] = [r, l]; continue; }
    const fb = haelt ? 1 : w.feedback;
    [l, r] = [fb * (g * l + s * r), fb * (s * l + g * r)].map(x => Math.min(1, haelt ? x : stauche(x)));
  }
  return aus;
}
/** Was Kopf 1 und 2 vor jeder Wiederholung lesen, in derselben Form: bei einem und zwei Dritteln der Zeit, Kopf 1 links,
 * Kopf 2 rechts, so weit wie `headWidth`. */
export function bandKoepfe(w, bpm, bis) {
  const t = bandSchlaege(w, bpm), breit = w.headWidth, mitte = breit * Math.SQRT1_2, aus = [];
  if (!(w.headOne > 0 || w.headTwo > 0)) return aus;
  for (const [ganz, l, r] of bandWiederholungen(w, bpm, bis + t)) [w.headOne, w.headTwo].forEach((auf, i) => {
    const s = ganz - t * (2 - i) / 3; if (!(auf > 0) || s > bis) return;
    const [hier, dort] = i ? [r, l] : [l, r], nah = auf * ((1 - breit + mitte) * hier + mitte * dort), fern = auf * (1 - breit) * dort;
    aus.push(i ? [s, fern, nah] : [s, nah, fern]);
  });
  return aus;
}

// ── Verstärker (`verstaerker/`) ──────────────────────────────────────────────────
/** Je Art, wie in der Engine: Vorstufen in dB an beiden Anschlägen, Arbeitspunkte, Hochpass (Hz) und Tiefpass (kHz) je
 * Stufe, Klangnetz, Endstufe in dB, die Farbe davor (Hz, Güte, dB; Glocke oder Höhen). */
export const VERSTAERKERARTEN = {
  crunch: {unten: [-10, -2, -4], oben: [6, 16, 9], punkt: [0.22, 0.26, 0.16], koppel: [40, 60, 40, 30], miller: [13, 9.5, 9, 9.5], netz: 0, endstufe: 3, farbe: [900, 0.5, 4], glocke: true},
  clean: {unten: [-16, -10, -6], oben: [-1, 5, 3], punkt: [0.18, 0.15, 0.1], koppel: [20, 30, 30, 28], miller: [15, 13, 12, 11], netz: 0, endstufe: 0, farbe: [2200, 0.6, 3]},
  lead: {unten: [-6, 4, 0], oben: [8, 20, 12], punkt: [0.22, 0.3, 0.18], koppel: [60, 110, 70, 32], miller: [10, 7, 6.5, 8.5], netz: 1, endstufe: 4, farbe: [820, 0.55, 5], glocke: true},
  wall: {unten: [-6, 6, 0], oben: [8, 24, 14], punkt: [0.16, 0.22, 0.14], koppel: [80, 150, 60, 34], miller: [10, 7.5, 7, 9], netz: 1, endstufe: 4, farbe: [2200, 0.6, 3]},
  bass: {unten: [-10, -4, -6], oben: [6, 15, 11], punkt: [0.26, 0.3, 0.2], koppel: [15, 20, 20, 18], miller: [11, 7, 6.5, 8], netz: 0, endstufe: 2, farbe: [700, 0.5, 2], glocke: true},
};
/** Die Boxen: Tiefton (Hz, Güte), Kurve (Hz, dB), Saat der Membran, Präsenz in dB. */
export const BOXEN = {
  stack: {tiefton: [92, 1.15], kurve: [[100, 0.5], [160, 0.5], [250, -1], [400, -3], [600, -2.8], [1000, -0.8], [1600, 1.5], [2300, 4], [3000, 5.5], [3800, 4.5], [4600, 1.5], [5500, -6], [7000, -17], [9000, -27], [12_000, -36], [20_000, -52]], saat: 3, praesenz: 3},
  combo: {tiefton: [98, 0.95], kurve: [[100, 0.5], [180, -0.5], [300, -2.5], [500, -1.5], [900, 0.5], [1500, -1.5], [2200, 3], [3200, 5], [4200, 3.5], [5200, -2], [7000, -13], [9000, -23], [12_000, -33], [20_000, -48]], saat: 4, praesenz: 3},
  tower: {tiefton: [52, 0.95], kurve: [[90, 0.5], [150, 0], [300, -1.5], [600, -2.5], [1200, 0], [2500, 2.5], [3500, 1.5], [5000, -2], [6500, -10], [9000, -22], [12_000, -32], [20_000, -48]], saat: 5, praesenz: 1.5},
  direct: {tiefton: [24, 0.71], kurve: [[100, 0], [9000, 0], [12_000, -3], [16_000, -7], [20_000, -12]], saat: 0, praesenz: 0},
};
export const BAUTEILE = [[250e3, 1e6, 25e3, 56e3, 250e-12, 20e-9, 20e-9], [220e3, 1e6, 22e3, 33e3, 470e-12, 22e-9, 22e-9]];
const GRENZEN = [[0.95, 1.3], [0.9, 1.35], [0.95, 1.2], [1, 1]], KATHODE = [0.55, 0.55, 0.45, 0], GITTER = [0.25, 0.5, 0.4, 0], EICHPEGEL = 0.14;
const linear = x => 10 ** (x / 20), betrag = z => db(Math.hypot(...z));
/** `x/√(1 + (x/Grenze)²)`, oben und unten mit eigener Grenze. */
const kennlinie = (x, stufe_) => x / Math.hypot(1, x / GRENZEN[stufe_][x < 0 ? 1 : 0]);

/** Die Verstärkung der vier Stufen (die Klangregelung nimmt im Mittel zwölf Dezibel) und was sie ausgleicht. */
function stufen(w) {
  const k = VERSTAERKERARTEN[w.channel] ?? VERSTAERKERARTEN.crunch, vor = i => linear(k.unten[i] + (k.oben[i] - k.unten[i]) * w.gain);
  const g = [8 * vor(0), -vor(1), -vor(2), -0.25 * linear(k.endstufe + w.powerDb + 9)]; let a = EICHPEGEL;
  for (const x of g) { a *= Math.abs(x); a /= Math.sqrt(1 + 0.6 * a * a); }
  return {g, punkt: [...k.punkt, 0], koppel: k.koppel, laut: EICHPEGEL / Math.max(1e-4, a * (1 - 0.4 * w.sag * a))};
}
/** Die Kennlinie aller vier Stufen in Ruhe: was aus einem Wert am Eingang wird. */
export function verstaerkerKennlinie(w) {
  const {g, punkt, laut} = stufen(w);
  return x => { for (let i = 0; i < 4; i++) x = kennlinie(x * g[i] + punkt[i], i) - kennlinie(punkt[i], i); return -x * laut; };
}
/** Dasselbe unter Last: ein lauter Ton nach einer Zehntelsekunde, seine letzte Periode als `[Eingang, Ausgang]`. Kathode,
 * Gitter, Koppelkondensatoren und Versorgung haben die Kennlinie dann verschoben. */
export function verstaerkerUnterLast(w, hoch = 0.5) {
  const {g, punkt, koppel, laut} = stufen(w), n = 48, dt = 1 / (110 * n), traege = s => 1 - Math.exp(-dt / s), t = [0.018, 0.003, 0.024, 0.012, 0.15].map(traege);
  const kathode = [0, 0, 0, 0], gitter = [0, 0, 0, 0], ladung = [0, 0, 0, 0], aus = []; let einbruch = 0;
  for (let i = 0; i < 12 * n; i++) {
    const ein = hoch * Math.sin(2 * Math.PI * i / n), spannung = 1 - 0.5 * w.sag * Math.min(1, einbruch); let x = ein;
    for (let s = 0; s < 4; s++) {
      const v = x * g[s] / (s === 3 ? spannung : 1) - ladung[s], p = v + punkt[s] - w.sag * (KATHODE[s] * kathode[s] + GITTER[s] * gitter[s]), zug = klemme(p - 0.45, 0, 2) - gitter[s];
      ladung[s] += 2 * Math.PI * koppel[s] * dt * v; x = kennlinie(p, s) - kennlinie(punkt[s], s); kathode[s] += (x - kathode[s]) * t[0]; gitter[s] += zug * t[zug > 0 ? 1 : 2];
    }
    const last = Math.abs(x) - einbruch; einbruch += last * t[last > 0 ? 3 : 4];
    if (i >= 11 * n) aus.push([ein, -x * spannung * laut]);
  }
  return aus;
}
/** Das passive Netz aus Höhen, Mitten und Bass (als Anteil seines Widerstands): `[Re, Im]` bei `hz`. */
export function klangnetz([r1, r2, r3, r4, c1, c2, c3], t, m, l) {
  const c12 = c1 * c2, c13 = c1 * c3, c23 = c2 * c3, c123 = c12 * c3, r33 = r3 * r3, lm = l * m, mm = m * m;
  const b1 = t * c1 * r1 + m * c3 * r3 + l * (c1 + c2) * r2 + (c1 + c2) * r3;
  const b2 = t * (c12 + c13) * r1 * r4 - mm * (c13 + c23) * r33 + m * (c13 * r1 * r3 + (c13 + c23) * r33) + l * (c12 * r1 * r2 + (c12 + c13) * r2 * r4) + lm * (c13 + c23) * r2 * r3 + c12 * r1 * r3 + (c12 + c13) * r3 * r4;
  const gemeinsam = lm * (r1 * r2 * r3 + r2 * r3 * r4) - mm * (r1 * r33 + r33 * r4);
  const b3 = c123 * (gemeinsam + m * (r1 * r33 + r33 * r4) + t * r1 * r3 * r4 - t * m * r1 * r3 * r4 + t * l * r1 * r2 * r4);
  const a1 = (c1 * (r1 + r3) + c2 * (r3 + r4) + c3 * r4) + m * c3 * r3 + l * (c1 + c2) * r2;
  const a2 = m * (c13 * r1 * r3 - c23 * r3 * r4 + (c13 + c23) * r33) + lm * (c13 + c23) * r2 * r3 - mm * (c13 + c23) * r33 + l * (c12 * r2 * r4 + c12 * r1 * r2 + (c13 + c23) * r2 * r4)
    + (c12 + c13) * r1 * r4 + c12 * r3 * r4 + c12 * r1 * r3 + (c13 + c23) * r3 * r4;
  const a3 = c123 * (gemeinsam + m * (r33 * r4 + r1 * r33 - r1 * r3 * r4) + l * r1 * r2 * r4 + r1 * r3 * r4);
  return hz => { const s = 2 * Math.PI * hz, u = -b2 * s * s, v = b1 * s - b3 * s ** 3, p = 1 - a2 * s * s, q = a1 * s - a3 * s ** 3, n = p * p + q * q; return [(u * p + v * q) / n, (v * p - u * q) / n]; };
}
/** Kubisch über `log₂ f` ohne Überschwingen, wie `kurve` in der Engine. */
function kurve(st, hz) {
  const x = Math.log2(Math.max(1, hz)), ort = i => Math.log2(st[i][0]), n = st.length;
  if (x <= ort(0)) return st[0][1];
  if (x >= ort(n - 1)) return st[n - 1][1];
  let i = 0; while (i < n - 2 && x > ort(i + 1)) i++;
  const steigung = k => (st[k + 1][1] - st[k][1]) / (ort(k + 1) - ort(k)), tangente = k => { if (k === 0 || k === n - 1) return 0; const a = steigung(k - 1), b = steigung(k); return a * b <= 0 ? 0 : 2 * a * b / (a + b); };
  const weit = ort(i + 1) - ort(i), t = (x - ort(i)) / weit, t2 = t * t, t3 = t2 * t;
  return (2 * t3 - 3 * t2 + 1) * st[i][1] + (t3 - 2 * t2 + t) * weit * tangente(i) + (3 * t2 - 2 * t3) * st[i + 1][1] + (t3 - t2) * weit * tangente(i + 1);
}
/** Die Eigenschwingungen der Membran aus der Saat: Hz, dB, Güte. */
function moden(saat) {
  const aus = []; let z = Math.imul(0x1d0c, saat) >>> 0, hz = 360;
  const zufall = () => { z = (z + 0x9e3779b9) >>> 0; let a = z; a = Math.imul(a ^ (a >>> 16), 0x21f0aaad); a = Math.imul(a ^ (a >>> 15), 0x735a2d97); a = (a ^ (a >>> 15)) >>> 0; return (a >>> 8) / 16_777_216; };
  while (saat > 0 && hz < 11_000) { const stark = 0.8 + 2.6 * Math.min(1, hz / 1400), hoehe = 2 * (2 * zufall() - 1) * stark; aus.push([hz, hoehe, 3 + 7 * zufall()]); hz *= 1.1 + 0.07 * zufall(); }
  return aus;
}
const boxModen = new Map();
/** Der Betrag einer Box in Dezibel samt Tiefton. */
export function boxDb(name, hz) {
  const b = BOXEN[name] ?? BOXEN.stack;
  if (!boxModen.has(name)) boxModen.set(name, moden(b.saat));
  let s = kurve(b.kurve, hz) + b.praesenz / (1 + (2600 / Math.max(20, hz)) ** 2) + betrag(stufe(hz / b.tiefton[0], 1 / b.tiefton[1], [0, 0, 1]));
  if (hz >= 40) for (const [f, hoehe, q] of boxModen.get(name)) s += hoehe / (1 + (q * (hz / f - f / hz)) ** 2);
  return s;
}
const glocke = (hz, [f, q, d]) => { const a = 10 ** (d / 40); return betrag(stufe(hz / f, 1 / (a * q), [1, a / q, 1])); };
const hoehen = (hz, [f, q, d]) => { const a = 10 ** (d / 40); return betrag(stufe(hz / f / Math.sqrt(a), 1 / q, [1, a / q, a * a])); };
/** Der Gang des ganzen Verstärkers bei leisem Spiel in Dezibel, im Mittel null: Straffung, Farbe, Stufen, Klangregelung,
 * Box, Mikrofon. */
export function verstaerkerGang(w) {
  const k = VERSTAERKERARTEN[w.channel] ?? VERSTAERKERARTEN.crunch, netz = klangnetz(BAUTEILE[k.netz], w.treble, w.middle, 0.004 * 250 ** w.bass), getrennt = w.cleanHz > 20.5;
  const bei = hz => {
    let s = betrag(stufe(hz / w.tightHz, 1 / 0.72, [0, 0, 1])) + (k.glocke ? glocke : hoehen)(hz, k.farbe) + betrag(netz(hz)) + boxDb(w.cabinet, hz) + hoehen(hz, [2500, 0.5, 2 - 11 * w.mic]);
    for (let i = 0; i < 4; i++) s -= 10 * Math.log10((1 + (k.koppel[i] / hz) ** 2) * (1 + (hz / k.miller[i] / 1000) ** 2));
    return getrennt ? s + betrag(stufe(hz / w.cleanHz, 2, [0, 0, 1])) : s;
  };
  let summe = 0; for (let i = 0; i < 48; i++) summe += 10 ** (bei(90 * 100 ** ((i + 0.5) / 48)) / 10);
  const mitte = 10 * Math.log10(summe / 48);
  return {bei: hz => bei(hz) - mitte, rein: getrennt ? hz => betrag(stufe(hz / w.cleanHz, 2, [1, 0, 0])) : null};
}

// ── Frequenzschieber (`frequenzschieber.rs`) ─────────────────────────────────────
/** Die Stellung des Griffs in Hertz. */
export const schiebeHz = (p, bereich) => (Math.abs(p) < TOTGANG ? 0 : bereich === 'wide' ? 2000 * p * Math.abs(p) : 10 * p);
/** Je Seite: um wie viele Hertz sie wandert, und ob beide Seitenbänder klingen. */
export function schieber(w) {
  const hz = schiebeHz(w.shift, w.range), v = w.sideband === 'down' ? [-1, -1] : w.sideband === 'opposed' ? [1, -1] : [1, 1];
  return {hz: [v[0] * hz - w.spreadHz / 2, v[1] * hz + w.spreadHz / 2], beide: w.sideband === 'both'};
}
export const VIERTELSCHWINGUNG = [-0.08130377, -0.2781483, -0.4988893, -0.681052, -0.8080015, -0.8882776, -0.9363043, -0.964179, -0.9801411, -0.989317, -0.99478926, -0.9984435];
function viertel(hz, rate = 48_000) {
  const w = 4 * Math.PI * hz / rate, zr = Math.cos(w), zi = -Math.sin(w); let h = [1, 0];
  for (let i = 0; i < 12; i += 2) { const a = VIERTELSCHWINGUNG[i], zaehler = [a + zr, zi], n = 1 + 2 * a * zr + a * a, nenner = [(1 + a * zr) / n, -a * zi / n]; h = mal(h, mal(zaehler, nenner)); }
  return h;
}
/** Bei kleiner Verschiebung ist der Schieber ein Kamm, der sich dreht: sein Gang in Dezibel, `s` Sekunden nach dem Start. */
export function schieberKamm(w, seite, s) {
  const {hz: weg, beide} = schieber(w), phi = 2 * Math.PI * weg[seite] * s, m = w.mix, rueck = Math.min(0.97, w.feedback), dreh = beide ? [Math.SQRT2 * Math.cos(phi), 0] : [Math.cos(phi), Math.sin(phi)];
  return hz => {
    const a = mal(viertel(hz), dreh), weit = -2 * Math.PI * hz * w.loopMs / 1000;
    const runde = mal(mal(a, [Math.cos(weit), Math.sin(weit)]), mal(stufe(hz / 60, Math.SQRT2, [0, 0, 1]), stufe(hz / 14_000, Math.SQRT2, [1, 0, 0])));
    const nr = 1 - rueck * runde[0], ni = -rueck * runde[1], n = nr * nr + ni * ni, h = [(a[0] * nr + a[1] * ni) / n, (a[1] * nr - a[0] * ni) / n];
    return db(Math.hypot(1 - m + m * h[0], m * h[1]));
  };
}
/** Bei grosser Verschiebung: wohin die Teiltöne von `grund` wandern, je Umlauf leiser. `[Hz, dB, Umlauf]`. */
export function schieberToene(w, seite, grund, teile = 16) {
  const {hz, beide} = schieber(w), aus = [], je = db(Math.min(1, w.feedback));
  for (let k = 1; k <= teile; k++) for (let n = 1; n <= 8; n++) {
    const pegel = -db(k) + (n - 1) * je; if (pegel < -42) break;
    for (const v of beide ? [1, -1] : [1]) aus.push([Math.abs(k * grund + v * n * hz[seite]), beide ? pegel - 3 : pegel, n]);
  }
  return aus;
}

// ── Körnerwolke (`koernerwolke.rs`) ──────────────────────────────────────────────
const KORN_SAAT = 0x5eed_c10d, KORN_ANLAUF = 0.002, KORN_SPEICHER = 5;
export const KORN_RASTER = {octaves: [-12, 12], fifths: [-12, -5, 7, 12]};
/** Trocken und nass: bis zur Hälfte kommt der Effekt dazu, danach geht das Trockene zurück. */
export const halbMischung = m => [Math.min(1, 2 - 2 * m), Math.min(1, 2 * m)];
/** Die Körner der ersten `bis` Sekunden eines Laufs, gewürfelt wie in der Engine: `ab` und `lang` in Sekunden, `tief` der
 * Abstand hinter „jetzt“ am Anfang, `sinkt` was je Sekunde dazukommt, `seiten` der Pegel links und rechts, `spitze` wo im
 * Korn es am lautesten ist. `schlag` ist die Länge eines Schlags in Sekunden (sonst ist `bis` ein Takt): Mit
 * `gridBeats` fallen die Körner darauf. */
export function koerner(w, bis, schlag = bis / 4) {
  const lang = w.grainMs / 1000, haelt = w.hold >= 0.5, pegel = 1 / Math.sqrt(Math.max(1, 0.406 * w.density)), ziele = KORN_RASTER[w.pitchMode], aus = [];
  let z = KORN_SAAT, ab = 0;
  const art = ([, , hoehe, richtung, seite], laut) => {
    const versatz = ziele ? ziele[Math.floor(hoehe / Math.max(1e-6, w.pitchSpread) * ziele.length)] ?? 0 : 12 * w.pitchSpread ** 2 * (2 * hoehe - 1), p = w.width * (2 * seite - 1);
    return {tempo: klemme(2 ** ((w.pitchSemis + versatz) / 12), 0.25, 4), zurueck: richtung < w.reverse, seiten: [laut * Math.sqrt(1 - p), laut * Math.sqrt(1 + p)]};
  };
  const wurf = () => { z ^= z << 13; z ^= z >>> 17; z ^= z << 5; return (z >>> 8) / 16_777_216; };
  const gitter = Math.round(klemme(w.gridBeats) * 96) / 96 * schlag;
  if (gitter > 0) {
    // Im Takt bestimmt die Nummer des Punkts den Zufall: null, ein oder zwei Körner, der Scheitel auf dem Punkt, vorwärts am
    // Anfang, rückwärts am Ende.
    const viele = 0.5 * Math.sqrt(w.density), anlauf = Math.min(KORN_ANLAUF, lang / 2), rest = lang - anlauf, je = 1 / Math.sqrt(Math.max(1, 0.406 * viele * lang / gitter));
    for (let p = 0; p * gitter < bis - 1e-9 && aus.length < 4000; p++) {
      z = ((KORN_SAAT ^ Math.imul(p, 0x9e37_79b9)) >>> 0) || 1;
      for (const schon of [0, 1]) {
        const wuerfe = [wurf(), wurf(), wurf(), wurf(), wurf()]; if (wuerfe[0] >= viele - schon) continue;
        const {tempo, zurueck, seiten} = art(wuerfe, je), sinkt = (haelt ? 0 : 1) - (zurueck ? -tempo : tempo), bisSpitze = zurueck ? rest : anlauf;
        const mindestens = Math.max(1, Math.ceil(Math.max(sinkt * bisSpitze, -sinkt * (lang - bisSpitze)) / gitter - 1e-9));
        const schritte = Math.max(mindestens, Math.min(Math.floor(KORN_SPEICHER / gitter), mindestens + Math.floor(wuerfe[1] * (Math.round(w.scatterMs / 1000 / gitter) + 1))));
        const punkt = zurueck ? p + Math.max(1, Math.ceil((rest - anlauf) / gitter)) : p;
        aus.push({ab: punkt * gitter - bisSpitze, lang, tief: schritte * gitter - sinkt * bisSpitze, sinkt, seiten, spitze: bisSpitze / lang});
      }
    }
    return aus;
  }
  while (ab < bis && aus.length < 4000) {
    const wuerfe = [wurf(), wurf(), wurf(), wurf(), wurf()], [abstand, stelle] = wuerfe, {tempo, zurueck, seiten} = art(wuerfe, pegel), weg = tempo * lang;
    const vorlauf = zurueck ? 0 : haelt ? weg : Math.max(0, weg - lang);
    aus.push({ab, lang, tief: vorlauf + stelle * w.scatterMs / 1000, sinkt: (haelt ? 0 : 1) - (zurueck ? -tempo : tempo), seiten, spitze: 0.5});
    ab += Math.max(lang / w.density * (0.5 + abstand), 1e-4);
  }
  return aus;
}
/** Das Fenster eines Korns, `u` von 0 bis 1, am lautesten bei `spitze`. */
export const kornFenster = (u, spitze = 0.5) => (1 - ((u - spitze) / (u < spitze ? spitze : 1 - spitze)) ** 2) ** 2;

// ── Sprechen (`sprechen.rs`) ─────────────────────────────────────────────────────
export const VOKALE = 'aeiou';
/** Je Vokal fünf Formanten: Mitte in Hz, Pegel in dB, Breite in Hz; dazu der Ausgleich der Lautheit in dB. */
export const STIMME = {
  a: [[650, 1080, 2650, 2900, 3250], [0, -6, -7, -8, -22], [80, 90, 120, 130, 140], 5],
  e: [[400, 1700, 2600, 3200, 3580], [0, -14, -12, -14, -20], [70, 80, 100, 120, 120], 4.5],
  i: [[290, 1870, 2800, 3250, 3540], [0, -15, -18, -20, -30], [40, 90, 100, 120, 120], 5.5],
  o: [[400, 800, 2600, 2800, 3000], [0, -10, -12, -12, -26], [70, 80, 100, 130, 135], 4],
  u: [[350, 600, 2700, 2900, 3300], [0, -20, -17, -14, -26], [40, 60, 100, 120, 120], 5.5],
};
const TRENN_HZ = 200, FORMANTEN = [0, 1, 2, 3, 4];
/** Dasselbe in den Einheiten, in denen der Mund gleitet: Mitte und Breite in Oktaven, Pegel samt Ausgleich in dB. */
const GESTALT = Object.fromEntries(Object.entries(STIMME).map(([v, [hz, pegel, breite, aus]]) => [v, [...hz, ...breite].map(x => Math.log2(x)).concat(pegel.map(d => d + aus))]));

export function mund(w, schritt, bpm) {
  const hier = Math.floor(schritt), bei = i => GESTALT[w.vowels?.[((i % 16) + 16) % 16]] ?? GESTALT.a;
  const dauer = w.stepBeats * 60_000 / bpm, ab = hier - klemme(Math.ceil(7 * w.glideMs / dauer), 1, 64); let x = bei(ab);
  for (let i = ab + 1; i <= hier; i++) {
    const rest = Math.exp(-(i < hier ? 1 : schritt - hier) * dauer / w.glideMs), ziel = bei(i);
    x = x.map((a, k) => ziel[k] + (a - ziel[k]) * rest);
  }
  return x;
}
/** Der Gang des ganzen Effekts in dB: unter 200 Hz trocken, darüber die Mischung mit den fünf Formanten. `hz`: ihre Mitten. */
export function sprechGang(w, form) {
  const m = w.mix, hz = FORMANTEN.map(i => 2 ** (form[i] + w.throat / 12)), eng = FORMANTEN.map(i => 2 ** (form[5 + i] + 2 * (1 - w.clarity)) / hz[i]), g = FORMANTEN.map(i => linear(form[10 + i] + 6 * w.clarity));
  return {hz, bei(f) {
    // Tief und hoch der Weiche teilen sich den Nenner, und dessen Betrag ist 1 + (f/200)⁴.
    const u = (f / TRENN_HZ) ** 4; let re = 0, im = 0;
    for (const i of FORMANTEN) { const q = hz[i] / f - f / hz[i], n = g[i] * eng[i] / (eng[i] ** 2 + q * q); re += n * eng[i]; im += n * q; }
    return db(Math.hypot(1 + u * (1 - m + m * re), u * m * im) / (1 + u));
  }};
}

// ── Klangkörper (`klangkoerper.rs`) ──────────────────────────────────────────────
/** Die zwölf Grundtöne, wie sie im Projekt stehen: der Name mit Kreuz, klein geschrieben. */
export const GRUNDTOENE = Object.freeze(Array.from({length: 12}, (_, i) => tonKennung(i).toLowerCase()));
/** Halbtöne der sechs Saiten über dem Grundton, je Wahl. */
export const SAITENAKKORDE = {minor: [0, 7, 12, 15, 19, 24], major: [0, 7, 12, 16, 19, 24], fifth: [0, 7, 12, 19, 24, 31], octaves: [0, 12, 12, 24, 24, 36], fourth: [0, 5, 12, 17, 24, 29], minor7: [0, 7, 10, 15, 19, 22]};
/** Die sechs Saiten: Frequenz, Tonhöhe und Anteil links und rechts. `teil(k)` ist ihr k-ter Teilton: sein Pegel am Ausgang, wenn ein
 * voller Ton ihn anschlägt, die Zeit, in der er um 60 dB fällt, und wann er unter −60 dB liegt. `noch(stufe)`: wie lange sie
 * klingt, wenn die Engine sie auf dieser Stufe misst (15 ist 0 dBFS, 0 ist −60). */
export function saiten(w, rate = 48_000) {
  const dreh = hz => Math.cos(2 * Math.PI * Math.min(hz / rate, 0.5)), innen = 0.25 * (1 - w.bright), auf = 1 - Math.exp(-2 * Math.PI * Math.min(1000 * 20 ** w.bright, 0.45 * rate) / rate), rest = 1 - auf;
  const winkel = (0.5 - 0.4 * w.width) * Math.PI / 2, seiten = [Math.cos(winkel), Math.sin(winkel)], nass = db(halbMischung(w.mix)[1]), grund = 48 + GRUNDTOENE.indexOf(w.root) + w.pitchSemis;
  return SAITENAKKORDE[w.chord].map((halb, i) => {
    const links = i % 2 === 0, hz = 440 * 2 ** ((grund + halb + (links ? -0.5 : 0.5) * w.detuneCents / 100 - 69) / 12), fall = 10 ** (-3 / (hz * w.decayS)), schleife = Math.min(fall / (1 - 2 * innen * (1 - dreh(hz))), Math.sqrt(fall));
    return {hz, ton: grund + halb, seiten: links ? seiten : [seiten[1], seiten[0]], teil(k) {
      const f = k * hz, u = (f / 180) ** 2, pegel = db(u / Math.hypot(1, u) * auf / Math.sqrt(1 - 2 * rest * dreh(f) + rest * rest)) + nass, t60 = -3 / (hz * Math.log10(Math.max(1e-6, schleife * (1 - 2 * innen * (1 - dreh(f))))));
      return {pegel, t60, bis: t60 * Math.max(0, 1 + pegel / 60)};
    }, noch: stufe => -3 / (hz * Math.log10(schleife * (1 - 2 * innen * (1 - dreh(hz))))) * Math.max(0, stufe / 15 + nass / 60)};
  });
}
/** Was auf dem Ton der Saite `i` klingt: sie selbst und jeder Teilton einer anderen, der auf denselben Ton fällt. Gibt je Seite
 * den Pegel nach `s` Sekunden, am Anfang höchstens 1. Liegen sie nicht genau aufeinander, schwebt er. */
export function saitenHuelle(alle, i) {
  const ton = alle[i].hz, da = alle.map(s => [s, Math.round(ton / s.hz)]).filter(([s, k]) => k >= 1 && Math.abs(Math.log2(k * s.hz / ton)) < 35 / 1200).map(([s, k]) => ({...s.teil(k), ab: k * s.hz - ton, seiten: s.seiten}));
  const stark = (p, c) => p.seiten[c] * 10 ** (p.pegel / 20), voll = Math.max(1e-9, ...[0, 1].map(c => da.reduce((x, p) => x + stark(p, c), 0)));
  return s => [0, 1].map(c => { let re = 0, im = 0; for (const p of da) { const a = stark(p, c) * 10 ** (-3 * s / p.t60), phi = 2 * Math.PI * p.ab * s; re += a * Math.cos(phi); im += a * Math.sin(phi); } return Math.hypot(re, im) / voll; });
}
/** Der Messwert der Engine: der Pegel jeder Saite von 0 (still) bis 15 (0 dBFS), je Stufe vier Dezibel. */
export const saitenStufen = wort => Array.from({length: 6}, (_, i) => (wort >> (4 * i)) & 15);

// ── Dichte (`dichte.rs`) ─────────────────────────────────────────────────────────
/** Je Band (Tiefen, Mitten, Höhen): Schwelle in dBFS, Halten und Loslassen in Millisekunden. */
export const DICHTE = {schwelle: [-22, -24, -30], halten: [22, 4, 2], loslassen: [60, 40, 25]};
/** Um wie viel Dezibel ein Band bei diesem Pegel steigt. */
export const dichteHub = (w, band, pegel) => w.amount * [w.lowLift, 1, w.highLift][band] * klemme((DICHTE.schwelle[band] - pegel) * 2 / 3, 0, 18) * klemme((pegel + 72) / 18);
/** Der Pegel, der dabei herauskommt; der Mix legt den unveränderten Ton gerade darunter. */
export const dichteLinie = (w, band) => pegel => pegel + db(1 - w.mix + w.mix * 10 ** (dichteHub(w, band, pegel) / 20));
/** Der Hub `ms` nach dem Beginn eines Schlags: Er klingt `DICHTE_SCHLAG` lang mit −6 dBFS, davor und danach liegt eine Fahne von −48 dBFS. */
export const DICHTE_SCHLAG = 60;
export function dichteRueckkehr(w, band) {
  const los = DICHTE_SCHLAG + DICHTE.halten[band], tau = DICHTE.loslassen[band] / w.speed;
  return ms => dichteHub(w, band, ms < 0 ? -48 : ms < los ? -6 : -48 + 42 * Math.exp(-(ms - los) / tau));
}
/** Der Messwert der Engine: wo die drei Fühler stehen, in dBFS; −90 heißt still. */
export const dichteFuehler = wort => [0, 8, 16].map(b => ((wort >> b) & 255) * 90 / 255 - 90);
