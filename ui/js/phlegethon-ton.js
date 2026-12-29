// Phlegethons Klangweg für die Kacheln der Klangwahl, Wert für Wert wie in `phlegethon.rs`:
//
//   zwei Wellentafeln mit Biegung und Einklang → Vorstufe → Leiterfilter → zweites Filter (Kamm oder Vokal)
//   → der Unterton kommt dazu → Lautstärke → Ausgangsstufe
import { ABGRIFF, FORMEN, PUNKTE, VERSATZ, VOKALE, VOKAL_PEGEL, biegung, wellentafel } from './geraet-bild-wellentafel.js';
import { ANFANG, GRUND_HZ, eck, sinus } from './einfach-modell.js';
import { klemme } from './geraet-klangbild.js';

const weich = (u) => { const c = klemme(u, -1.5, 1.5); return c - 4 / 27 * c * c * c; };
/** Vorstufe und Ausgang: weiche Kennlinie, der Pegel dahinter hält die Lautheit; bei 0 dB geht der Wert durch. */
export function saettiger(db) {
  if (!(db > 0)) return (x) => x;
  const g = 10 ** (db / 20), anteil = Math.min(1, db / 3), nass = 2 * anteil * Math.sqrt((1 / (g * g) + 0.09) / 1.09);
  return (x) => (1 - anteil) * x + nass * weich(0.5 * g * x);
}

/** Das Leiterfilter: vier Einpole mit gelöster Rückführung, der Eingang der Schleife weich gesättigt. */
export function leiterfilter(art, resonanz, fs) {
  const a = ABGRIFF[art] ?? ABGRIFF[0], k = 4.7 * resonanz, laut = 2 * (art < 2 ? 1 + 0.45 * k : 1), s = [0, 0, 0, 0];
  return (x, hz) => {
    const t = Math.tan(Math.PI * Math.min(hz, 0.45 * fs) / fs), g = t / (1 + t), h = 1 - g, g4 = g ** 4, ein = 0.5 * x;
    let u = weich(ein - k * (g4 * ein + h * (g * g * (g * s[0] + s[1]) + g * s[2] + s[3])) / (1 + k * g4)), y = a[0] * u;
    for (let i = 0; i < 4; i += 1) {
      const v = g * u + h * s[i];
      s[i] = 2 * v - s[i];
      y += a[i + 1] * v;
      u = v;
    }
    return laut * y;
  };
}

/** Das zweite Filter: 1 und 2 Kamm (in Reihe, daneben), 3 und 4 Vokal; `lage()` darf wandern. */
export function zweitesFilter(art, anteil, fs) {
  const a = Math.abs(anteil), m = art < 3 ? Math.min(1, 1.6 * a) : a, trocken = art % 2 ? 1 - m : 1 - 0.5 * m;
  if (art < 3) {
    const ring = new Float32Array(2048), rueck = 0.97 * (1 - (1 - a) ** 2) * Math.sign(anteil), pegel = 1.1 * m * (1 - rueck * rueck);
    let i = 0, tief = 0;
    return (ein, y, lage) => {
      const lang = klemme(fs / (GRUND_HZ * 2 ** (4 * lage - 1)) - 1.22, 3, 2040), ab = (i - lang + 4096) % 2048, j = Math.floor(ab), u = ab - j;
      tief += 0.45 * (ring[j] + (ring[(j + 1) % 2048] - ring[j]) * u - tief);
      ring[i] = ein + rueck * tief;
      const aus = trocken * y + pegel * ring[i];
      i = (i + 1) % 2048;
      return aus;
    };
  }
  const z = new Float32Array(8);
  return (ein, y, lage) => {
    const s = klemme(lage, 0, 1) * (VOKALE.length - 1), i = Math.min(Math.floor(s), VOKALE.length - 2), u = s - i;
    let aus = trocken * y;
    for (let j = 0; j < 4; j += 1) {
      const zwischen = (t) => t[i][j] + (t[i + 1][j] - t[i][j]) * u, hz = zwischen(VOKALE), k = 1.3 * (60 + 0.05 * hz) / hz;
      const g = Math.tan(Math.PI * Math.min(hz, 0.45 * fs) / fs), d = 1 / (1 + g * (g + k)), v3 = ein - z[4 + j];
      const v1 = d * (z[j] + g * v3), v2 = z[4 + j] + g * v1;
      z[j] = 2 * v1 - z[j];
      z[4 + j] = 2 * v2 - z[4 + j];
      aus += 3 * m * zwischen(VOKAL_PEGEL) * k * v1;
    }
    return aus;
  };
}

/** Zieht den Mittelwert der letzten Schwingung ab: Eine verbogene Form hat einen, die Engine nimmt ihn heraus. */
function ohneMittel(n) {
  const ring = new Float32Array(n);
  let i = 0, summe = 0;
  return (x) => { summe += x - ring[i]; ring[i] = x; i = (i + 1) % n; return x - summe / n; };
}

/**
 * Quelle, Filter und Ausgang eines Tons für `rechneTon`.
 * @param {(id: string) => number} w  die Regler
 * @param {{ bewegt: Function, lfo1: Function, lfo2: Function }} b  Bewegung (0 bis 1) und beide LFO (−1 bis 1) an der Sekunde `t`
 * @returns dazu `ziel(nr)`, ob LFO 2 darauf wirkt (0 Filter, 1 Biegung, 2 Ton, 3 Pegel, 4 zweites Filter), und `auf(nr, t)`, um wie viel
 */
export function phlegethonKlang(w, { bewegt, lfo1, lfo2 }) {
  const lese = (n) => w(`phlegethon.${n}`), stufe = (n) => Math.round(lese(n));
  const tafeln = [wellentafel(lese('table1')), wellentafel(lese('table2'))], art = stufe('warpMode'), n = klemme(stufe('unison'), 0, 6);
  const pegel = [Math.cos(Math.PI / 2 * lese('mix')), Math.sin(Math.PI / 2 * lese('mix'))].map((g) => g / Math.sqrt(n + 1));
  const takt = 2 ** (lese('osc2Semitones') / 12), faden = VERSATZ[n].map((v, i) => ({ a: 2 ** (v * lese('detune') / 1200), b: 2 ** (-0.93 * v * lese('detune') / 1200), ab: n ? ANFANG[i] : 0 }));
  const lies = (t, lage, p) => {
    const s = klemme(lage, 0, 1) * (FORMEN - 1), i = Math.min(Math.floor(s), FORMEN - 2), u = s - i, q = (p - Math.floor(p)) * PUNKTE;
    const a = Math.floor(q) % PUNKTE, c = (a + 1) % PUNKTE, v = q - Math.floor(q), f = t[i], h = t[i + 1], x = f[a] + (f[c] - f[a]) * v;
    return x + (h[a] + (h[c] - h[a]) * v - x) * u;
  };
  const sub = stufe('subMode'), teiler = sub < 2 ? 0.5 : 0.25, unterton = sub % 2 ? (p) => 0.5 * eck(p) : sinus, rausch = lese('noiseLevel') ** 2;
  const tiefe = lese('lfo2Depth'), ziel = (nr) => stufe('lfo2Target') === nr, auf = (nr, t) => (ziel(nr) ? tiefe * lfo2(t) : 0);
  let saat = 1, unten = 0, lage2 = 0;
  const quelle = (p, t) => {
    const schub = bewegt(t) * lese('movePosition') + lfo1(t) * lese('lfo1Position'), l1 = lese('position1') + schub, l2 = lese('position2') + schub;
    const biegt = klemme(lese('warp') + bewegt(t) * lese('moveWarp') + auf(1, t), -1, 1);
    let y = 0;
    for (const f of faden) {
      const pb = p * f.b * takt + f.ab;
      if (pegel[0] > 0.0005) { const q = p * f.a + f.ab; y += pegel[0] * lies(tafeln[0], l1, art ? biegung(art, biegt, (x) => lies(tafeln[1], l2, x * takt))(q - Math.floor(q)) : q); }
      if (pegel[1] > 0.0005) y += pegel[1] * lies(tafeln[1], l2, pb);
    }
    if (rausch > 0) { saat = (saat * 16807) % 2147483647; y += rausch * (saat / 1073741823.5 - 1); }
    unten = lese('subLevel') * unterton(p * teiler);
    lage2 = lese('filter2Position') + auf(4, t);
    return y;
  };
  return {
    quelle, nach: saettiger(lese('outputDriveDb')), ziel, auf,
    filter(fs) {
      const mittel = ohneMittel(Math.round(fs / GRUND_HZ)), vor = saettiger(lese('driveDb')), leiter = leiterfilter(stufe('filterMode'), w('filter.resonance'), fs);
      const art2 = stufe('filter2Mode'), zwei = art2 ? zweitesFilter(art2, lese('filter2Amount'), fs) : null;
      return (x, hz) => {
        const heiss = vor(mittel(x)), y = leiter(heiss, hz);
        // Steht es daneben, hört das zweite Filter den Ton vor der Leiter.
        return (zwei ? zwei(art2 % 2 ? y : heiss, y, lage2) : y) + unten;
      };
    },
  };
}
