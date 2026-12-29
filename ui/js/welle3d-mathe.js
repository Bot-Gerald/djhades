// Die Mathematik der 3D-Ansicht eines Decks: Matrizen, Kamera, Einpassen, Projektion.
//
// Reine Rechnung, selbst geschrieben, ohne DOM und ohne fremde Bibliothek: Zahlen hinein, Zahlen heraus.

/**
 * Die Einheitsmatrix.
 * @param {Float32Array} [ziel]
 * @returns {Float32Array}
 */
export function mat4Einheit(ziel = new Float32Array(16)) {
  ziel.fill(0);
  ziel[0] = 1;
  ziel[5] = 1;
  ziel[10] = 1;
  ziel[15] = 1;
  return ziel;
}

/**
 * Das Produkt `ziel = a · b` (erst b, dann a anwenden). `ziel` darf `a` oder `b` sein.
 *
 * @param {ArrayLike<number>} a
 * @param {ArrayLike<number>} b
 * @param {Float32Array} [ziel]
 * @returns {Float32Array}
 */
export function mat4Mal(a, b, ziel = new Float32Array(16)) {
  const a00 = a[0], a10 = a[1], a20 = a[2], a30 = a[3];
  const a01 = a[4], a11 = a[5], a21 = a[6], a31 = a[7];
  const a02 = a[8], a12 = a[9], a22 = a[10], a32 = a[11];
  const a03 = a[12], a13 = a[13], a23 = a[14], a33 = a[15];
  for (let c = 0; c < 4; c++) {
    const b0 = b[c * 4], b1 = b[c * 4 + 1], b2 = b[c * 4 + 2], b3 = b[c * 4 + 3];
    ziel[c * 4] = a00 * b0 + a01 * b1 + a02 * b2 + a03 * b3;
    ziel[c * 4 + 1] = a10 * b0 + a11 * b1 + a12 * b2 + a13 * b3;
    ziel[c * 4 + 2] = a20 * b0 + a21 * b1 + a22 * b2 + a23 * b3;
    ziel[c * 4 + 3] = a30 * b0 + a31 * b1 + a32 * b2 + a33 * b3;
  }
  return ziel;
}

/**
 * Die Perspektive nach OpenGL: `f = 1 / tan(fovY / 2)`, `nf = 1 / (nah − fern)`. Ein Punkt bei z = −nah landet
 * auf NDC-z −1, einer bei z = −fern auf +1.
 *
 * @param {number} fovYRad senkrechter Öffnungswinkel
 * @param {number} aspekt Breite durch Höhe
 * @param {number} nah
 * @param {number} fern
 * @param {Float32Array} [ziel]
 * @returns {Float32Array}
 */
export function perspektive(fovYRad, aspekt, nah, fern, ziel = new Float32Array(16)) {
  const f = 1 / Math.tan(fovYRad / 2);
  const nf = 1 / (nah - fern);
  ziel.fill(0);
  ziel[0] = f / aspekt;
  ziel[5] = f;
  ziel[10] = (fern + nah) * nf;
  ziel[11] = -1;
  ziel[14] = 2 * fern * nah * nf;
  return ziel;
}

function minus(a, b) { return [a[0] - b[0], a[1] - b[1], a[2] - b[2]]; }
function kreuz(a, b) { return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]; }
function punkt(a, b) { return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]; }
function normiere(a) {
  const l = Math.hypot(a[0], a[1], a[2]);
  return l > 0 ? [a[0] / l, a[1] / l, a[2] / l] : [0, 0, 0];
}

/**
 * Die Ansichtsmatrix eines Auges, das auf `ziel` blickt: `fwd = normiere(ziel − auge)`, `s = normiere(fwd × oben)`,
 * `u = s × fwd`. Das Auge landet im Ursprung, das Ziel auf der negativen z-Achse.
 *
 * @param {number[]} auge [x, y, z]
 * @param {number[]} ziel [x, y, z]
 * @param {number[]} oben [x, y, z]
 * @param {Float32Array} [ergebnis]
 * @returns {Float32Array}
 */
export function blickAuf(auge, ziel, oben, ergebnis = new Float32Array(16)) {
  const fwd = normiere(minus(ziel, auge));
  const s = normiere(kreuz(fwd, oben));
  const u = kreuz(s, fwd);
  ergebnis[0] = s[0]; ergebnis[1] = u[0]; ergebnis[2] = -fwd[0]; ergebnis[3] = 0;
  ergebnis[4] = s[1]; ergebnis[5] = u[1]; ergebnis[6] = -fwd[1]; ergebnis[7] = 0;
  ergebnis[8] = s[2]; ergebnis[9] = u[2]; ergebnis[10] = -fwd[2]; ergebnis[11] = 0;
  ergebnis[12] = -punkt(s, auge); ergebnis[13] = -punkt(u, auge); ergebnis[14] = punkt(fwd, auge); ergebnis[15] = 1;
  return ergebnis;
}

/**
 * Die drei Achsen der Kamera aus Azimut α und Neigung ε. `zurueck` zeigt vom Ziel zum Auge: `(sin α · cos ε,
 * sin ε, cos α · cos ε)` — α = 0 frontal von vorn (+z), α = +90° von rechts (+x), α = −90° von links. `rechts =
 * normiere(−zurueck × (0, 1, 0))`, `oben = rechts × −zurueck`.
 *
 * @param {number} azimutRad
 * @param {number} neigungRad
 * @returns {{rechts: number[], oben: number[], zurueck: number[]}}
 */
export function kameraBasis(azimutRad, neigungRad) {
  const ce = Math.cos(neigungRad);
  const zurueck = [Math.sin(azimutRad) * ce, Math.sin(neigungRad), Math.cos(azimutRad) * ce];
  const fwd = [-zurueck[0], -zurueck[1], -zurueck[2]];
  const rechts = normiere(kreuz(fwd, [0, 1, 0]));
  const oben = kreuz(rechts, fwd);
  return { rechts, oben, zurueck };
}

/**
 * Wo das Auge steht: `zielPunkt + abstand · zurueck`.
 *
 * @param {number[]} zielPunkt
 * @param {number} abstand
 * @param {number} azimutRad
 * @param {number} neigungRad
 * @returns {number[]}
 */
export function augeAusWinkeln(zielPunkt, abstand, azimutRad, neigungRad) {
  const { zurueck } = kameraBasis(azimutRad, neigungRad);
  return [zielPunkt[0] + abstand * zurueck[0], zielPunkt[1] + abstand * zurueck[1], zielPunkt[2] + abstand * zurueck[2]];
}

/** So viel weniger als `rand` darf die Box oben und unten füllen: Platz für die Achsentitel (siehe `rahme`). */
const RAND_SENKRECHT_WENIGER = 0.06;

/** Die acht Ecken des Kastens, der bei (0, 0, 0) beginnt. */
function ecken(kasten) {
  const aus = [];
  for (const x of [0, kasten.laenge]) for (const y of [0, kasten.hoehe]) for (const z of [0, kasten.tiefe]) aus.push([x, y, z]);
  return aus;
}

/**
 * Der kleinste Abstand, bei dem alle acht Kastenecken im Bild liegen — höchstens bei `rand` der halben Bildbreite
 * und -höhe vom Mittelpunkt. Je Ecke `P`: `q = P − zielPunkt`, `qr`, `qu`, `qb` die Anteile entlang rechts, oben,
 * zurück; mit `t = tan(fovY / 2)` gilt `abstand ≥ qb + |qr| / (rand · t · aspekt)` und `abstand ≥ qb + |qu| /
 * (rand · t)`. Nie weniger als `max(qb) + 0,05`: Das Auge liegt nie im Kasten.
 *
 * @param {{laenge: number, hoehe: number, tiefe: number}} kasten
 * @param {number[]} zielPunkt
 * @param {number} azimutRad
 * @param {number} neigungRad
 * @param {number} fovYRad
 * @param {number} aspekt
 * @param {number} [rand]
 * @returns {number}
 */
export function passeEin(kasten, zielPunkt, azimutRad, neigungRad, fovYRad, aspekt, rand = 0.92) {
  const { rechts, oben, zurueck } = kameraBasis(azimutRad, neigungRad);
  const t = Math.tan(fovYRad / 2);
  let abstand = -Infinity;
  let groesstesQb = -Infinity;
  for (const p of ecken(kasten)) {
    const q = minus(p, zielPunkt);
    const qr = punkt(q, rechts);
    const qu = punkt(q, oben);
    const qb = punkt(q, zurueck);
    abstand = Math.max(abstand, qb + Math.abs(qr) / (rand * t * aspekt), qb + Math.abs(qu) / (rand * t));
    groesstesQb = Math.max(groesstesQb, qb);
  }
  return Math.max(abstand, groesstesQb + 0.05);
}

/**
 * Eine Matrix auf einen Punkt anwenden.
 * @param {ArrayLike<number>} m spaltenweise
 * @returns {number[]} [cx, cy, cz, cw]
 */
export function wende(m, x, y, z) {
  return [
    m[0] * x + m[4] * y + m[8] * z + m[12],
    m[1] * x + m[5] * y + m[9] * z + m[13],
    m[2] * x + m[6] * y + m[10] * z + m[14],
    m[3] * x + m[7] * y + m[11] * z + m[15],
  ];
}

/**
 * Ein Weltpunkt auf dem Schirm, in Pixeln mit y nach unten — in denselben Pixeln, in denen `breitePx` und
 * `hoehePx` gegeben sind. Hinter der Kamera (`cw ≤ 1e-6`) gibt es keine Stelle: `x` und `y` sind dann NaN und
 * `sichtbar` ist falsch.
 *
 * @returns {{x: number, y: number, tiefe: number, w: number, sichtbar: boolean}}
 */
export function projiziere(mvp, x, y, z, breitePx, hoehePx) {
  const [cx, cy, cz, cw] = wende(mvp, x, y, z);
  if (!(cw > 1e-6)) return { x: NaN, y: NaN, tiefe: NaN, w: cw, sichtbar: false };
  const nx = cx / cw;
  const ny = cy / cw;
  const nz = cz / cw;
  return {
    x: (nx * 0.5 + 0.5) * breitePx,
    y: (1 - (ny * 0.5 + 0.5)) * hoehePx,
    tiefe: nz,
    w: cw,
    sichtbar: Math.abs(nx) <= 1.2 && Math.abs(ny) <= 1.2 && nz <= 1,
  };
}

/**
 * Die Kamera eines Bildes: Sie blickt auf die Kastenmitte, passt den Kasten ein (`passeEin`), rückt den Ausschnitt so,
 * dass die Box der projizierten Ecken mittig steht und bis `rand` reicht (`rahme`), und legt Nah- und Fernebene um
 * seine Umkugel (`R = ½ · √(L² + H² + T²)`, mit 10 % Luft). `nebelNah` und `nebelFern` sind der kleinste und der größte
 * Abstand vom Auge zu einer Kastenecke.
 *
 * @param {object} p
 * @param {number} p.azimutGrad
 * @param {number} p.neigungGrad
 * @param {number} p.fovYRad
 * @param {number} p.breitePx
 * @param {number} p.hoehePx
 * @param {{laenge: number, hoehe: number, tiefe: number}} p.kasten
 * @param {number} [p.rand]
 * @returns {{mvp: Float32Array, ansicht: Float32Array, projektion: Float32Array, auge: number[], abstand: number,
 *   nah: number, fern: number, nebelNah: number, nebelFern: number, zielPunkt: number[]}}
 */
export function kamera({ azimutGrad, neigungGrad, fovYRad, breitePx, hoehePx, kasten, rand = 0.92 }) {
  const azimutRad = (azimutGrad * Math.PI) / 180;
  const neigungRad = (neigungGrad * Math.PI) / 180;
  const aspekt = breitePx > 0 && hoehePx > 0 ? breitePx / hoehePx : 1;
  const zielPunkt = [kasten.laenge / 2, kasten.hoehe / 2, kasten.tiefe / 2];
  const abstand = passeEin(kasten, zielPunkt, azimutRad, neigungRad, fovYRad, aspekt, rand);
  const auge = augeAusWinkeln(zielPunkt, abstand, azimutRad, neigungRad);
  const r = 0.5 * Math.hypot(kasten.laenge, kasten.hoehe, kasten.tiefe);
  const nah = Math.max(0.01, abstand - r * 1.1);
  const fern = abstand + r * 1.1;
  let nebelNah = Infinity;
  let nebelFern = 0;
  for (const p of ecken(kasten)) {
    const d = Math.hypot(p[0] - auge[0], p[1] - auge[1], p[2] - auge[2]);
    nebelNah = Math.min(nebelNah, d);
    nebelFern = Math.max(nebelFern, d);
  }
  const projektion = perspektive(fovYRad, aspekt, nah, fern);
  const ansicht = blickAuf(auge, zielPunkt, [0, 1, 0]);
  rahme(projektion, mat4Mal(projektion, ansicht), kasten, rand);
  const mvp = mat4Mal(projektion, ansicht);
  return { mvp, ansicht, projektion, auge, abstand, nah, fern, nebelNah, nebelFern, zielPunkt };
}

/**
 * Rückt den Kasten in die Bildmitte und lässt ihn das Bild füllen. `passeEin` hält die KASTENMITTE in der Bildmitte;
 * die Perspektive rückt den nahen Teil des Kastens aber nach unten. Hier wird der Bildausschnitt um die Mitte der Box
 * aus den acht projizierten Ecken verschoben und so vergrößert, dass die Box waagerecht bis `rand` oder senkrecht bis
 * `rand − 0,06` reicht, je nachdem, wo sie zuerst anstößt — wie eine verschobene Linse: Auge, Perspektive, Nah- und
 * Fernebene bleiben, nur der Ausschnitt rückt und zoomt (`ndc' = k · (ndc − mitte)`).
 *
 * @param {Float32Array} projektion
 * @param {Float32Array} mvp Projektion mal Ansicht vor dem Rücken
 * @param {{laenge: number, hoehe: number, tiefe: number}} kasten
 * @param {number} rand
 */
function rahme(projektion, mvp, kasten, rand) {
  let x0 = Infinity, x1 = -Infinity, y0 = Infinity, y1 = -Infinity;
  for (const p of ecken(kasten)) {
    const c = wende(mvp, p[0], p[1], p[2]);
    if (!(c[3] > 1e-6)) return;
    x0 = Math.min(x0, c[0] / c[3]); x1 = Math.max(x1, c[0] / c[3]);
    y0 = Math.min(y0, c[1] / c[3]); y1 = Math.max(y1, c[1] / c[3]);
  }
  const hx = (x1 - x0) / 2;
  const hy = (y1 - y0) / 2;
  if (!(hx > 1e-9) || !(hy > 1e-9)) return;
  const k = Math.min(rand / hx, (rand - RAND_SENKRECHT_WENIGER) / hy);
  const r = mat4Einheit();
  r[0] = k;
  r[5] = k;
  r[12] = -k * (x0 + x1) / 2;
  r[13] = -k * (y0 + y1) / 2;
  mat4Mal(r, projektion, projektion);
}
