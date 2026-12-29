// Die gezeichnete Tonfahrt der Kick als Rechnung, mit den Formeln der Engine (`geraete/tonkurve.rs`).
//
// Fünf Punkte: der erste auf dem Anschlag, der letzte am Ende der Fahrt auf dem Grundton.

/** Krümmung bei vollem Bogen, und darunter ist er eine Gerade (wie in `tonkurve.rs`). */
const KAPPA_MAX = 6, KAPPA_MIN = 1e-3;
/** Die Regler der Zeichnung, in der Reihenfolge der Tafel. */
export const ZEICHNEN = 'vcokick.curveMode';
export const ZEIT = Object.freeze([2, 3, 4].map((i) => `vcokick.curveTime${i}`));
export const HOEHE = Object.freeze([2, 3, 4].map((i) => `vcokick.curveSemitones${i}`));
export const BOGEN = Object.freeze([1, 2, 3, 4].map((i) => `vcokick.curveBend${i}`));
/** Höchste und tiefste Lage eines Punkts in Halbtönen über dem Grundton. */
export const HOEHE_MAX = 48, HOEHE_MIN = -12;

const klemme = (x, a, b) => Math.min(b, Math.max(a, x));
export const halbton = (ht) => 2 ** (ht / 12);
export const zuHalbton = (faktor) => 12 * Math.log2(faktor);
/** Wie weit ein Abschnitt an der Stelle `u` (0..1) seiner Zeit ist: über null erst schnell, dann langsam. */
const lage = (u, bogen) => { const k = KAPPA_MAX * bogen; return Math.abs(k) < KAPPA_MIN ? u : Math.expm1(-k * u) / Math.expm1(-k); };
/** Der Faktor auf den Grundton zwischen den Höhen `a` und `b`; `kurve` mischt zwischen Hertz und Halbtönen. */
function zwischen(a, b, p, kurve) {
  const von = halbton(a), hertz = von + (halbton(b) - von) * p;
  return hertz + kurve * (halbton(a + (b - a) * p) - hertz);
}

/**
 * Die Fahrt aus ihren Werten.
 * @param {{ start: number, dauer: number, zeit: number[], hoehe: number[], bogen: number[], kurve: number }} z `start` in Halbtönen,
 *   `dauer` in Sekunden
 * @returns {{ punkte: { t: number, ht: number }[], faktor: (t: number) => number, abschnitt: (t: number) => number }}
 */
export function tonkurve({ start, dauer, zeit, hoehe, bogen, kurve }) {
  const punkte = [{ t: 0, ht: start }];
  let davor = 0;
  zeit.forEach((x, i) => { davor = klemme(x, davor, 1); punkte.push({ t: davor * dauer, ht: hoehe[i] }); });
  punkte.push({ t: dauer, ht: 0 });
  /** Der Abschnitt, in dem `t` liegt; ein leerer wird übergangen. */
  const abschnitt = (t) => { let i = bogen.length - 1; while (i > 0 && t < punkte[i].t) i -= 1; return i; };
  const faktor = (t) => {
    if (!(t < dauer)) return 1;
    const i = abschnitt(t), a = punkte[i], b = punkte[i + 1];
    return zwischen(a.ht, b.ht, lage((t - a.t) / (b.t - a.t), bogen[i]), kurve);
  };
  return { punkte, faktor, abschnitt };
}

/** Der Bogen, mit dem ein Abschnitt von `a` nach `b` an der Stelle `u` durch die Höhe `ht` geht. */
export function bogenDurch(a, b, u, ht, kurve) {
  if (Math.abs(b - a) < 0.01 || !(u > 0 && u < 1)) return 0;
  const soll = halbton(ht), auf = b > a ? 1 : -1;
  let unten = -1, oben = 1;
  for (let i = 0; i < 24; i += 1) { const m = (unten + oben) / 2; if ((zwischen(a, b, lage(u, m), kurve) - soll) * auf < 0) unten = m; else oben = m; }
  return (unten + oben) / 2;
}

/** So viele Stellen hat das Raster einer Linie, vorn dichter als hinten: Dort fällt die Kick am schnellsten. */
export const STELLEN = 48;
/** So weit liegen zwei gelegte Punkte mindestens auseinander: Näher beieinander ließe sich keiner mehr greifen. */
const ABSTAND = 6;
/** Die Zeit einer Rasterstelle als Anteil der Dauer. */
export const stelleZeit = (k, n = STELLEN) => (k / n) ** 2;

/**
 * Legt die drei freien Punkte und die vier Bögen auf eine Linie: von allen Lagen der Punkte auf dem Raster die mit dem kleinsten
 * Fehler im Quadrat.
 * @param {ArrayLike<number>} linie Höhe in Halbtönen an den Stellen 0 bis n; die letzte liegt auf dem Grundton
 * @param {number} kurve der Regler „Kurve“
 * @returns {{ zeit: number[], hoehe: number[], bogen: number[], fehler: number }} `fehler`: die größte Abweichung in Halbtönen
 */
export function legePunkte(linie, kurve) {
  const n = linie.length - 1, t = Float64Array.from({ length: n + 1 }, (_, k) => stelleZeit(k, n)), ABSCHNITTE = BOGEN.length;
  /** Die Linie zu jeder Zeit. */
  const bei = (x) => { const s = klemme(Math.sqrt(klemme(x, 0, 1)) * n, 0, n), k = Math.min(n - 1, Math.floor(s)); return linie[k] + (linie[k + 1] - linie[k]) * (s - k); };
  /** Der Bogen, der den Abschnitt in seiner Mitte trifft. */
  const mitte = (i, j) => bogenGrob(linie[i], linie[j], bei((t[i] + t[j]) / 2));
  // Die Suche rechnet in Halbtönen: Den Rest, den „Kurve“ daran ändert, nimmt danach der Bogen auf. Mit ihr wäre sie viermal so teuer.
  const grob = (i, j) => { const b = mitte(i, j), a = linie[i], weit = linie[j] - a, zeit = t[j] - t[i]; let s = 0; for (let k = i + 1; k < j; k += 1) { const d = a + weit * lage((t[k] - t[i]) / zeit, b) - linie[k]; s += d * d; } return s; };
  const genau = (i, j, b, f) => { let s = 0; for (let k = i + 1; k < j; k += 1) s = f(s, zuHalbton(zwischen(linie[i], linie[j], lage((t[k] - t[i]) / (t[j] - t[i]), b), kurve)) - linie[k]); return s; };
  const quadrat = (s, d) => s + d * d;
  // Je Zahl der Abschnitte und je Ende der kleinste Fehler bis dorthin, und wo der letzte Abschnitt beginnt.
  let bis = Float64Array.from({ length: n + 1 }, (_, j) => (j >= ABSTAND ? grob(0, j) : Infinity));
  const woher = [];
  for (let a = 1; a < ABSCHNITTE; a += 1) {
    const neu = new Float64Array(n + 1).fill(Infinity), von = new Uint8Array(n + 1);
    for (let j = a === ABSCHNITTE - 1 ? n : (a + 1) * ABSTAND; j <= n; j += 1) for (let i = a * ABSTAND; i <= j - ABSTAND; i += 1) {
      if (bis[i] >= neu[j]) continue;
      const e = bis[i] + grob(i, j);
      if (e < neu[j]) { neu[j] = e; von[j] = i; }
    }
    woher.push(von);
    bis = neu;
  }
  const knoten = [n];
  for (const von of woher.toReversed()) knoten.unshift(von[knoten[0]]);
  knoten.unshift(0);
  const bogen = [];
  let fehler = 0;
  for (let a = 0; a < ABSCHNITTE; a += 1) {
    const [i, j] = [knoten[a], knoten[a + 1]];
    // Fein: um den Bogen der Mitte herum der beste.
    let [u, o] = [mitte(i, j) - 0.35, mitte(i, j) + 0.35].map((x) => klemme(x, -1, 1));
    for (let s = 0; s < 14; s += 1) { const [p, q] = [u + (o - u) / 3, o - (o - u) / 3]; if (genau(i, j, p, quadrat) <= genau(i, j, q, quadrat)) o = q; else u = p; }
    bogen.push((u + o) / 2);
    fehler = Math.max(fehler, genau(i, j, bogen[a], (s, d) => Math.max(s, Math.abs(d))));
  }
  return { zeit: knoten.slice(1, -1).map((k) => t[k]), hoehe: knoten.slice(1, -1).map((k) => linie[k]), bogen, fehler };
}
/** Der Bogen, der in der Mitte seiner Zeit `m` erreicht: aus `p(½) = 1/(1 + e^(−κ/2))`. Gerechnet in Halbtönen, darum nur grob. */
function bogenGrob(a, b, m) {
  if (Math.abs(b - a) < 0.01) return 0;
  const p = klemme((m - a) / (b - a), 0.02, 0.98);
  return klemme(2 * Math.log(p / (1 - p)) / KAPPA_MAX, -1, 1);
}

/**
 * Fertige Formen. Zeiten sind Anteile der Dauer, Höhen Anteile des Anfangs: Sie legen sich auf die Kick, wie sie ist, und lassen Ton,
 * Anfang und Dauer, wo sie sind.
 */
export const FORMEN = Object.freeze([
  { kennung: 'peitsche', name: 'Peitsche', satz: 'schlägt hart an und steht schnell', zeit: [0.012, 0.07, 0.3], hoehe: [0.5, 0.15, 0.035], bogen: [0.3, 0.35, 0.3, 0.3] },
  { kennung: 'feder', name: 'Feder', satz: 'fällt, federt einmal hoch, landet', zeit: [0.06, 0.2, 0.5], hoehe: [0.16, 0.44, 0.06], bogen: [0.45, -0.1, 0.3, 0.3] },
  { kennung: 'stufe', name: 'Stufe', satz: 'hält den Ton und stürzt dann ab', zeit: [0.02, 0.3, 0.46], hoehe: [0.5, 0.42, 0.05], bogen: [0.3, 0, -0.2, 0.3] },
  { kennung: 'wippe', name: 'Wippe', satz: 'taucht unter den Grundton und kommt zurück', zeit: [0.07, 0.24, 0.5], hoehe: [0.3, -0.12, 0.05], bogen: [0.4, 0.3, 0, 0.2] },
].map(Object.freeze));
/** Die Regler einer Form auf einer Kick, die `start` Halbtöne über ihrem Grundton beginnt. Der Schalter kommt zuletzt. */
export const formWerte = ({ zeit, hoehe, bogen }, start) => ({ ...Object.fromEntries([...ZEIT.map((id, i) => [id, zeit[i]]), ...HOEHE.map((id, i) => [id, klemme(hoehe[i] * start, HOEHE_MIN, HOEHE_MAX)]), ...BOGEN.map((id, i) => [id, bogen[i]])]), [ZEICHNEN]: 1 });
