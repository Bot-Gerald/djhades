/**
 * Der WebGL-2-Zeichner der Ansicht „Schichten“ (welle3d-schichten.js): vier Glasplatten übereinander, jede ein Relief
 * aus der Form ihrer Ebene, dazu die Ringe der Kick, der Blitz eines Schlags, das Glitzern der Höhen und der Schein
 * eines Einsatzes. Selbst geschrieben — keine Bibliothek, kein fremder Shader.
 *
 * Ein eigener Kontext auf einem eigenen Canvas: Der Zeichner der fünf Zeitstrahl-Stile (welle3d-gl.js) bleibt, wie er
 * ist, und keiner verstellt dem anderen den GL-Zustand.
 */

import { erzeugeHellwandler } from './welle3d-thema.js';

const PROBEN_WUNSCH = 4;
/** Software-WebGL und die tiefen Stufen bekommen ein gröberes Gitter. */
const GITTER = Object.freeze({ fein: Object.freeze([224, 56]), mittel: Object.freeze([160, 44]), grob: Object.freeze([112, 32]) });
const OHNE_WEBGL2 = 'Diese Ansicht braucht WebGL 2 — dieses Fenster bietet es nicht. Die Zeitachse funktioniert.';
const COMPLETION_STATUS_KHR = 0x91b1;

const KONTEXT_MERKMALE = Object.freeze({
  alpha: false,
  depth: false,
  stencil: false,
  antialias: false,
  premultipliedAlpha: true,
  preserveDrawingBuffer: false,
  powerPreference: 'default',
  failIfMajorPerformanceCaveat: false,
});

// ── Shader ──────────────────────────────────────────────────────────────────────────────────────────────────────

const FARBRAUM = `
vec3 linear(vec3 s) { return mix(s / 12.92, pow((s + 0.055) / 1.055, vec3(2.4)), step(0.04045, s)); }
vec3 kodiert(vec3 c) {
  c = clamp(c, 0.0, 1.0);
  return mix(c * 12.92, 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, step(0.0031308, c));
}
uint streue(uint x) {
  x ^= x >> 16u;
  x *= 2654435761u;
  x ^= x >> 13u;
  x *= 2654435761u;
  x ^= x >> 16u;
  return x;
}
`;

/** Der Grund: ein Dreieck über die ganze Bühne, ein schwacher Schein in der Mitte, Rauschen gegen Stufen im Verlauf. */
const VS_GRUND = `#version 300 es
precision highp float;
out vec2 vOrt;
void main() {
  vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
  vOrt = p;
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
`;

const FS_GRUND = `#version 300 es
precision highp float;
precision highp int;
in vec2 vOrt;
uniform vec3 uGrund;
uniform vec3 uSchein;
uniform float uAspekt;
out vec4 aus;
` + FARBRAUM + `
void main() {
  vec2 p = vOrt - vec2(0.56, 0.5);
  p.x *= uAspekt;
  float licht = exp(-dot(p, p) * 1.6);
  vec3 c = linear(uGrund) + linear(uSchein) * 0.055 * licht;
  uvec2 q = uvec2(gl_FragCoord.xy);
  float rausch = float(streue(q.x ^ streue(q.y)) >> 8u) / 16777216.0 - 0.5;
  aus = vec4(kodiert(c) + rausch / 255.0, 1.0);
}
`;

/**
 * Eine Platte als Gitter: Instanz r < uNz ist der Streifen zwischen den Reihen r und r + 1 (hinten nach vorn), die
 * letzte Instanz die Glaskante vorn. Höhe = Hub · Pegel · Form(u) · Querprofil(v) + Ringe; die Form ist ein
 * gleichmäßiger kubischer B-Spline über 32 Stützen (C2-stetig, ohne Überschwinger), die Normalen kommen aus
 * zentralen Differenzen derselben Funktion — keine Facetten.
 */
const VS_PLATTE = `#version 300 es
precision highp float;
precision highp int;
uniform mat4 uMvp;
uniform vec3 uUrsprung;
uniform vec3 uMass;
uniform int uNx;
uniform int uNz;
uniform float uForm[32];
uniform float uPegel;
uniform float uHub;
uniform float uLift;
uniform vec4 uRinge[4];
uniform float uRingHub;
uniform float uSpiegel;
out vec3 vWelt;
out vec3 vNormale;
out vec2 vUv;
out float vForm;
out float vHoehe;
out float vKamm;
out float vKante;

float formBei(float u) {
  float x = clamp(u, 0.0, 1.0) * 31.0;
  float i = floor(x);
  float t = x - i;
  int k = int(i);
  float p0 = uForm[max(k - 1, 0)];
  float p1 = uForm[k];
  float p2 = uForm[min(k + 1, 31)];
  float p3 = uForm[min(k + 2, 31)];
  float t2 = t * t;
  float t3 = t2 * t;
  float s = 1.0 - t;
  return (s * s * s * p0 + (3.0 * t3 - 6.0 * t2 + 4.0) * p1 + (-3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0) * p2 + t3 * p3) / 6.0;
}

float ringe(float u, float v) {
  float r = length(vec2((u - 0.5) * 2.0, v));
  float h = 0.0;
  for (int i = 0; i < 4; i++) {
    vec4 q = uRinge[i];
    if (q.y <= 0.0) continue;
    float d = (r - 1.5 * q.x) / 0.09;
    h += q.y * exp(-d * d) * exp(-q.x / 0.5);
  }
  return h * (1.0 - smoothstep(1.0, 1.42, r));
}

float ende(float u) { return smoothstep(0.0, 0.04, u) * (1.0 - smoothstep(0.96, 1.0, u)); }

// Der Kamm: schmal in der Mitte der Platte (Gauss in v), an den Raendern null.
float kammHoehe(float u, float v) {
  return uHub * clamp(uPegel, 0.0, 1.0) * formBei(u) * exp(-v * v * 12.5) * (1.0 - v * v) * ende(u);
}

float hoehe(float u, float v) {
  return kammHoehe(u, v) + uRingHub * ringe(u, v) * ende(u) * (1.0 - v * v);
}

void main() {
  int i = gl_VertexID >> 1;
  int seite = gl_VertexID & 1;
  float u = float(i) / float(uNx);
  vec3 p;
  vec3 n;
  float h;
  float k = 0.0;
  if (gl_InstanceID < uNz) {
    float v = -1.0 + 2.0 * float(gl_InstanceID + seite) / float(uNz);
    h = hoehe(u, v);
    k = kammHoehe(u, v);
    float du = 1.0 / float(uNx);
    float dv = 2.0 / float(uNz);
    float hx = (hoehe(u + du, v) - hoehe(u - du, v)) / (2.0 * du * uMass.x);
    float hz = (hoehe(u, v + dv) - hoehe(u, v - dv)) / (dv * uMass.y);
    n = normalize(vec3(-hx, 1.0, -hz));
    // Die Spiegelung im Glas: derselbe Kamm, flacher nach unten geklappt.
    float y = uSpiegel > 0.5 ? -0.6 * h : h;
    if (uSpiegel > 0.5) n.y = -n.y;
    p = vec3(uUrsprung.x + u * uMass.x, uUrsprung.y + uLift + y, uUrsprung.z + (0.5 * v + 0.5) * uMass.y);
    vUv = vec2(u, v);
    vKante = 0.0;
  } else {
    h = 0.0;
    p = vec3(uUrsprung.x + u * uMass.x, uUrsprung.y + uLift - float(seite) * uMass.z, uUrsprung.z + uMass.y);
    n = vec3(0.0, 0.0, 1.0);
    vUv = vec2(u, 1.0);
    vKante = 1.0;
  }
  vWelt = p;
  vNormale = n;
  vForm = formBei(u);
  vHoehe = uHub > 0.0 ? k / uHub : 0.0;
  vKamm = clamp(uPegel, 0.0, 1.0) * vForm * ende(u);
  gl_Position = uMvp * vec4(p, 1.0);
}
`;

/**
 * Rauchglas und ein leuchtender Kamm: Die Platte selbst ist fast schwarzes, durchscheinendes Glas mit einer feinen
 * Randlinie in der Farbe der Ebene (Distanzfeld der abgerundeten Platte); auf ihr steht der Kamm, der mit seiner Höhe
 * leuchtet, und entlang seines Grats eine dünne helle Linie — das Teilspektrum als Kurve. Unter dem Kamm ein schwacher
 * Schein auf dem Glas, dazu die Ringe der Kick, der Blitz eines Schlags, die Funken der Höhen und der Schein eines
 * Einsatzes am Rand. Schweigt die Ebene, bleibt eine dunkle Nulllinie.
 */
const FS_PLATTE = `#version 300 es
precision highp float;
precision highp int;
in vec3 vWelt;
in vec3 vNormale;
in vec2 vUv;
in float vForm;
in float vHoehe;
in float vKamm;
in float vKante;
uniform vec3 uFarbe;
uniform float uSpiegel;
uniform vec3 uGrau;
uniform vec3 uAuge;
uniform vec3 uLicht;
uniform vec3 uMass;
uniform float uEcke;
uniform float uPegel;
uniform float uAktiv;
uniform float uFehlt;
uniform float uBlitz;
uniform float uGlut;
uniform float uGlitzer;
uniform float uZeit;
uniform vec4 uRinge[4];
uniform float uRingHub;
uniform vec2 uNebel;
out vec4 aus;
` + FARBRAUM + `
float eckenAbstand(vec2 p, vec2 b, float r) {
  vec2 q = abs(p) - b + vec2(r);
  return length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

float zufall(vec2 zelle, uint salz) {
  uvec2 q = uvec2(ivec2(zelle) + ivec2(8192));
  return float(streue(q.x ^ streue(q.y ^ streue(salz))) >> 8u) / 16777216.0;
}

float ringKamm(float r, float breite) {
  float k = 0.0;
  for (int i = 0; i < 4; i++) {
    vec4 q = uRinge[i];
    if (q.y <= 0.0) continue;
    float d = (r - 1.5 * q.x) / breite;
    k += q.y * exp(-d * d) * exp(-q.x / 0.45);
  }
  return k * (1.0 - smoothstep(1.0, 1.42, r));
}

void main() {
  vec2 p = vec2((vUv.x - 0.5) * uMass.x, vUv.y * 0.5 * uMass.y);
  float d = vKante > 0.5 ? abs(p.x) - (0.5 * uMass.x - uEcke) : eckenAbstand(p, 0.5 * uMass.xy, uEcke);
  float aa = max(fwidth(d), 1e-5);
  float innen = 1.0 - smoothstep(-aa, aa, d);

  float aktiv = clamp(uAktiv, 0.0, 1.0) * (1.0 - uFehlt);
  vec3 farbe = linear(uFarbe);
  vec3 basis = mix(linear(uGrau), farbe, aktiv);
  float pegel = clamp(uPegel, 0.0, 1.0) * aktiv;

  vec3 n = normalize(vNormale);
  vec3 l = normalize(uLicht);
  vec3 v = normalize(uAuge - vWelt);
  float diffus = 0.55 + 0.45 * max(dot(n, l), 0.0);
  float fres = pow(1.0 - clamp(abs(dot(n, v)), 0.0, 1.0), 3.0);
  float glanz = pow(max(dot(n, normalize(l + v)), 0.0), 40.0);
  float hoch = clamp(vHoehe, 0.0, 1.5);
  float form = clamp(vForm, 0.0, 1.0);
  float kamm = clamp(vKamm, 0.0, 1.0);
  // t: 0 am Fuss des Kamms, 1 auf dem Grat - der Kamm leuchtet nach oben hin, sein Fuss bleibt durchsichtig.
  float t = clamp(hoch / max(kamm, 0.02), 0.0, 1.0);
  float flanke = smoothstep(0.0, 0.025, hoch) * aktiv;
  float leuchte = pow(kamm, 0.7);

  // Der Grat: eine Linie entlang v = 0, so breit wie anderthalb Bildpunkte, gleich wie steil man auf sie blickt, mit
  // einem weichen Hof; ihre Helligkeit folgt der Hoehe des Kamms an dieser Stelle.
  float bv = max(fwidth(vUv.y), 1e-5);
  float grat = 1.0 - smoothstep(0.7 * bv, 1.9 * bv, abs(vUv.y));
  float gratHof = exp(-pow(abs(vUv.y) / (6.0 * bv), 2.0));

  // Die Funken der Hoehen: je Zelle eines feinen Rasters auf der Platte hoechstens einer, an zufaelliger Stelle, mit
  // eigener Phase; wie dicht, sagt die Form an dieser Stelle, nahe dem Kamm dichter. Ausserhalb jeder Verzweigung, die
  // vom Fragment abhaengt: fwidth braucht einheitlichen Kontrollfluss.
  float funke = 0.0;
  if (uGlitzer > 0.0) {
    vec2 g = vec2(vUv.x * 96.0, (vUv.y * 0.5 + 0.5) * 26.0);
    vec2 zelle = floor(g);
    vec2 f = fract(g) - 0.5;
    float h1 = zufall(zelle, 1u);
    float h2 = zufall(zelle, 2u);
    float h3 = zufall(zelle, 3u);
    float naehe = exp(-vUv.y * vUv.y * 3.0);
    float dichte = form * pegel * (0.15 + 0.85 * naehe);
    float da = step(h3, dichte * 0.42);
    float funkeln = 0.5 + 0.5 * sin(uZeit * (3.0 + 8.0 * h1) + 6.2832 * h2);
    funkeln *= funkeln;
    funkeln *= funkeln;
    float r = length(f - (vec2(h1, h2) - 0.5) * 0.6);
    float ra = max(fwidth(r), 1e-4);
    float kern = 1.0 - smoothstep(0.07 - ra, 0.07 + ra, r);
    float hof = exp(-r * r / 0.018) * 0.45;
    funke = da * (kern + hof) * funkeln * uGlitzer * (1.0 - vKante);
  }

  vec3 c;
  float a;
  // Die Flanke des Kamms: nur nach oben hin hell (t hoch fuenf), so hell wie der Kamm an dieser Stelle hoch ist; die
  // abgewandte Seite schwaecher - durch das Glas sieht man sie sonst doppelt.
  float vorn = 0.35 + 0.65 * smoothstep(-0.1, 0.35, dot(n, v));
  float t3 = t * t * t;
  vec3 flankenFarbe = farbe * flanke * (0.002 + 0.8 * t3 * t * t) * leuchte * (0.62 + 0.38 * diffus) * vorn * (1.0 + 0.5 * uBlitz);
  float flankenDeckung = flanke * (0.01 + 0.3 * t3) * (0.35 + 0.65 * leuchte) * vorn;
  if (uSpiegel > 0.5) {
    // Die Spiegelung im Glas: nur die Flanke, schwach, und je tiefer unter dem Glas, desto blasser.
    float blass = 0.32 * exp(-2.2 * hoch / max(kamm, 0.05));
    c = flankenFarbe * blass + farbe * grat * 0.2 * leuchte * blass;
    a = flankenDeckung * blass;
  } else if (vKante > 0.5) {
    // Die Glaskante vorn: dunkel, mit dem Pegel leicht getoent.
    c = basis * (0.02 + 0.1 * pegel) * (0.75 + 0.25 * diffus) * (1.0 + 0.6 * uBlitz);
    a = 0.4;
  } else {
    float tief = max(-d, 0.0);
    float linie = exp(-pow(tief / (1.2 * aa + 0.004), 2.0));
    float schein = exp(-tief / 0.05);
    // Rauchglas: fast schwarz (linear 0,004 sind nach der sRGB-Kodierung schon 6 % - mehr faerbte die ganze Platte),
    // am flachen Blickwinkel dichter (Fresnel).
    c = basis * (0.003 + 0.01 * pegel) * diffus;
    a = 0.12 + 0.16 * fres;
    // Der Schein unter dem Kamm auf dem Glas.
    float fuss = exp(-vUv.y * vUv.y * 14.0) * form * pegel;
    c += farbe * fuss * 0.01;
    a += fuss * 0.03;
    // Der Kamm.
    c += flankenFarbe;
    a += flankenDeckung;
    c += mix(farbe, vec3(1.0), 0.35) * glanz * 0.28 * flanke * t;
    // Die Kammlinie: das Teilspektrum als helle Kurve; schweigt die Ebene, eine dunkle Nulllinie.
    float gratStaerke = (0.16 + 1.35 * leuchte) * (0.4 + 0.6 * aktiv) * (1.0 + 0.6 * uBlitz);
    c += mix(basis, vec3(1.0), 0.22 * kamm) * (grat + 0.45 * gratHof) * gratStaerke;
    a += grat * 0.5 + gratHof * 0.12 * leuchte;
    // Der Rand: feine Linie und weicher Schein, dazu der Schein eines Einsatzes.
    // (Der Schein eines Einsatzes in der Farbe der Ebene, auch wenn sie jetzt schweigt: Er kuendigt sie an.)
    c += basis * (linie * (0.24 + 0.7 * pegel) + schein * (0.015 + 0.05 * pegel));
    c += farbe * uGlut * (linie * 0.9 + schein * 0.35);
    a += linie * 0.5 + schein * (0.04 + 0.15 * uGlut);
    // Der Blitz eines Einsatzes ueber das ganze Glas.
    c += farbe * uBlitz * 0.07 * aktiv;
    a += uBlitz * 0.04 * aktiv;
    // Die Ringe der Kick: ein heller, feiner Ring auf dem Glas.
    if (uRingHub > 0.0) {
      float rr = length(vec2((vUv.x - 0.5) * 2.0, vUv.y));
      float kr = ringKamm(rr, 0.03) + 0.4 * ringKamm(rr, 0.11);
      c += mix(farbe, vec3(1.0), 0.15) * kr * 0.9 * aktiv;
      a += kr * 0.3 * aktiv;
    }
    c += mix(farbe, vec3(1.0), 0.35) * funke;
    a += funke * 0.6;
  }
  float weite = length(uAuge - vWelt);
  float nebel = clamp((weite - uNebel.x) / max(uNebel.y - uNebel.x, 1e-3), 0.0, 1.0);
  c *= 1.0 - 0.3 * nebel;
  float m = max(max(c.r, c.g), c.b);
  if (m > 1.0) c /= m;
  a = clamp(a, 0.0, 0.94) * innen;
  aus = vec4(kodiert(c) * innen, a);
}
`;

const PROGRAMME = Object.freeze({
  grund: Object.freeze({ vs: VS_GRUND, fs: FS_GRUND }),
  platte: Object.freeze({ vs: VS_PLATTE, fs: FS_PLATTE }),
});

// ── Hilfen ──────────────────────────────────────────────────────────────────────────────────────────────────────

function zahl(wert, ersatz) {
  const x = Number(wert);
  return Number.isFinite(x) ? x : ersatz;
}
function klemme(x, a, b) { return Math.min(b, Math.max(a, x)); }
function kuerze(text, n) {
  const t = String(text ?? '').replace(/\s+/g, ' ').trim();
  return t.length > n ? t.slice(0, n - 1) + '…' : t;
}
function farbeNach(ziel, i, wert, ersatz) {
  const f = Array.isArray(wert) || ArrayBuffer.isView(wert) ? wert : ersatz;
  for (let k = 0; k < 3; k++) ziel[i + k] = klemme(zahl(f[k], ersatz[k]), 0, 1);
}

/** Übersetzen und linken, ohne nach dem Ergebnis zu fragen (mit KHR_parallel_shader_compile läuft das im Treiber). */
function starte(gl) {
  const roh = {};
  for (const [name, t] of Object.entries(PROGRAMME)) {
    const vs = gl.createShader(gl.VERTEX_SHADER);
    const fs = gl.createShader(gl.FRAGMENT_SHADER);
    const p = gl.createProgram();
    if (!vs || !fs || !p) return null;
    gl.shaderSource(vs, t.vs);
    gl.shaderSource(fs, t.fs);
    gl.compileShader(vs);
    gl.compileShader(fs);
    gl.attachShader(p, vs);
    gl.attachShader(p, fs);
    gl.linkProgram(p);
    roh[name] = { vs, fs, p };
  }
  return roh;
}

/** `true`, wenn der Treiber mit allen Programmen fertig ist (oder ohne Erweiterung: `null`, man weiß es nicht). */
function fertig(gl, roh, parallel) {
  if (!parallel) return null;
  return Object.values(roh).every((r) => gl.getProgramParameter(r.p, COMPLETION_STATUS_KHR) === true);
}

/** Fragt den Bau ab (wartet also, falls der Treiber noch übersetzt) und holt die Orte der Uniforms. */
function vollende(gl, roh) {
  const aus = {};
  for (const [name, r] of Object.entries(roh)) {
    if (!gl.getProgramParameter(r.p, gl.LINK_STATUS)) {
      const text = gl.getShaderInfoLog(r.vs) || gl.getShaderInfoLog(r.fs) || gl.getProgramInfoLog(r.p) || 'Programm nicht gelinkt';
      for (const x of Object.values(roh)) { gl.deleteShader(x.vs); gl.deleteShader(x.fs); gl.deleteProgram(x.p); }
      return { ok: false, text: `Schichten (${name}): ${kuerze(text, 240)}` };
    }
    gl.detachShader(r.p, r.vs);
    gl.detachShader(r.p, r.fs);
    gl.deleteShader(r.vs);
    gl.deleteShader(r.fs);
    const o = {};
    const n = gl.getProgramParameter(r.p, gl.ACTIVE_UNIFORMS);
    for (let i = 0; i < n; i++) {
      const info = gl.getActiveUniform(r.p, i);
      if (!info) continue;
      const kurz = info.name.replace(/\[0\]$/, '');
      o[kurz] = gl.getUniformLocation(r.p, info.name);
    }
    aus[name] = { p: r.p, o };
  }
  return { ok: true, programme: aus };
}

// ── Der Zeichner ────────────────────────────────────────────────────────────────────────────────────────────────

/**
 * Legt den Kontext an und beginnt das Übersetzen. Fertig gefragt wird in `vorbereiten()` (ohne zu warten, wenn der
 * Treiber parallel übersetzt) oder spätestens beim ersten Bild.
 *
 * @param {HTMLCanvasElement} canvas
 * @param {{beiVerlust?: () => void, beiZurueck?: (ergebnis: {ok: boolean, text?: string}) => void}} [optionen]
 * @returns {{ok: true, zeichner: object} | {ok: false, grund: 'fehlt'|'fehler', text: string}}
 */
export function erzeugeSchichtenZeichner(canvas, { beiVerlust, beiZurueck } = {}) {
  if (!canvas || typeof canvas.getContext !== 'function') return { ok: false, grund: 'fehlt', text: OHNE_WEBGL2 };
  let gl = null;
  try {
    gl = canvas.getContext('webgl2', KONTEXT_MERKMALE);
  } catch {
    gl = null;
  }
  if (!gl) return { ok: false, grund: 'fehlt', text: OHNE_WEBGL2 };

  const verlustHilfe = gl.getExtension('WEBGL_lose_context');
  let parallel = null;
  let verloren = gl.isContextLost();
  let verworfen = false;
  let roh = null;
  let programme = null;
  let fehlerText = '';
  let vao = null;
  let renderer = '';
  let maxProben = 0;
  let seitMs = 0;
  const puffer = { b: 0, h: 0, proben: 0, fMs: null, farbeMs: null, fEin: null, farbeEin: null };
  /** Das helle Erscheinungsbild: Der Wandler löst in dasselbe Format auf wie der feste Puffer (RGBA8). */
  const hellwandler = erzeugeHellwandler(gl, gl.RGBA8);
  let hellJetzt = false;
  const farbe = new Float32Array(3);
  const grau = new Float32Array(3);
  const grund = new Float32Array(3);
  const schein = new Float32Array(3);
  const ERSATZ_GRUND = [0.004, 0.016, 0.035];
  const ERSATZ_GRAU = [0.43, 0.46, 0.51];

  function aufbauen() {
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
    parallel = gl.getExtension('KHR_parallel_shader_compile');
    vao = gl.createVertexArray();
    try {
      const dbg = gl.getExtension('WEBGL_debug_renderer_info');
      renderer = String(gl.getParameter(dbg ? dbg.UNMASKED_RENDERER_WEBGL : gl.RENDERER) ?? '');
    } catch {
      renderer = '';
    }
    maxProben = Number(gl.getParameter(gl.MAX_SAMPLES)) || 0;
    programme = null;
    fehlerText = '';
    roh = starte(gl);
    seitMs = performance.now();
    if (!roh) { fehlerText = 'Schichten: Programme ließen sich nicht anlegen'; return { ok: false, text: fehlerText }; }
    return { ok: true };
  }

  /** Fragt den Bau einmal ab; `true`, wenn die Programme stehen. */
  function vollendeJetzt() {
    if (programme) return true;
    if (!roh) return false;
    const bau = vollende(gl, roh);
    roh = null;
    if (!bau.ok) { fehlerText = bau.text; return false; }
    programme = bau.programme;
    return true;
  }

  function loescheZiel() {
    if (!verloren && !gl.isContextLost()) {
      for (const f of [puffer.fMs, puffer.fEin]) if (f) gl.deleteFramebuffer(f);
      for (const r of [puffer.farbeMs, puffer.farbeEin]) if (r) gl.deleteRenderbuffer(r);
    }
    puffer.fMs = null;
    puffer.farbeMs = null;
    puffer.fEin = null;
    puffer.farbeEin = null;
  }

  function versucheZiel(b, h, proben) {
    const rb = (n) => {
      const r = gl.createRenderbuffer();
      gl.bindRenderbuffer(gl.RENDERBUFFER, r);
      if (n > 0) gl.renderbufferStorageMultisample(gl.RENDERBUFFER, n, gl.RGBA8, b, h);
      else gl.renderbufferStorage(gl.RENDERBUFFER, gl.RGBA8, b, h);
      return r;
    };
    gl.getError();
    puffer.farbeMs = rb(proben);
    puffer.fMs = gl.createFramebuffer();
    gl.bindFramebuffer(gl.FRAMEBUFFER, puffer.fMs);
    gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.RENDERBUFFER, puffer.farbeMs);
    let ok = gl.checkFramebufferStatus(gl.FRAMEBUFFER) === gl.FRAMEBUFFER_COMPLETE;
    if (ok && proben > 0) {
      puffer.farbeEin = rb(0);
      puffer.fEin = gl.createFramebuffer();
      gl.bindFramebuffer(gl.FRAMEBUFFER, puffer.fEin);
      gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.RENDERBUFFER, puffer.farbeEin);
      ok = gl.checkFramebufferStatus(gl.FRAMEBUFFER) === gl.FRAMEBUFFER_COMPLETE;
    }
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.bindRenderbuffer(gl.RENDERBUFFER, null);
    return ok && gl.getError() === gl.NO_ERROR;
  }

  /** Der feste Puffer in `b` × `h`: erst mit Proben, dann ohne; geht beides nicht, zeichnet `zeichne()` direkt. */
  function legeZielAn(b, h) {
    loescheZiel();
    puffer.b = b;
    puffer.h = h;
    puffer.proben = 0;
    const wunsch = Math.min(PROBEN_WUNSCH, maxProben);
    for (const proben of wunsch > 0 ? [wunsch, 0] : [0]) {
      if (versucheZiel(b, h, proben)) { puffer.proben = proben; return true; }
      loescheZiel();
    }
    return false;
  }

  function beiKontextVerlust(e) {
    e.preventDefault();
    verloren = true;
    programme = null;
    roh = null;
    vao = null;
    loescheZiel();
    puffer.b = 0;
    puffer.h = 0;
    hellwandler.vergiss();
    if (typeof beiVerlust === 'function') beiVerlust();
  }

  function beiKontextZurueck() {
    if (verworfen) return;
    verloren = false;
    const ergebnis = aufbauen();
    if (ergebnis.ok && !vollendeJetzt()) { ergebnis.ok = false; ergebnis.text = fehlerText; }
    if (typeof beiZurueck === 'function') beiZurueck(ergebnis);
  }

  const erster = aufbauen();
  if (!erster.ok) return { ok: false, grund: 'fehler', text: erster.text };
  canvas.addEventListener('webglcontextlost', beiKontextVerlust);
  canvas.addEventListener('webglcontextrestored', beiKontextZurueck);

  /** Ausschnitt auflösen (gleiches Rechteck) und in den Puffer der Seite skalieren; die Schere muss dafür aus. */
  function aufloesen(mitZiel, bw, bh, vb, vh) {
    if (!mitZiel) return;
    gl.disable(gl.SCISSOR_TEST);
    // Helles Erscheinungsbild: Der Wandler löst auf, skaliert und kehrt dabei die Helligkeit um.
    if (hellJetzt && hellwandler.wandle(puffer.fMs, bw, bh, vb, vh)) return;
    let quelle = puffer.fMs;
    if (puffer.proben > 0) {
      gl.bindFramebuffer(gl.READ_FRAMEBUFFER, puffer.fMs);
      gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, puffer.fEin);
      gl.blitFramebuffer(0, 0, bw, bh, 0, 0, bw, bh, gl.COLOR_BUFFER_BIT, gl.NEAREST);
      quelle = puffer.fEin;
    }
    gl.bindFramebuffer(gl.READ_FRAMEBUFFER, quelle);
    gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, null);
    gl.blitFramebuffer(0, 0, bw, bh, 0, 0, vb, vh, gl.COLOR_BUFFER_BIT, bw === vb && bh === vh ? gl.NEAREST : gl.LINEAR);
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
  }

  const zeichner = {
    /** Fragt den Bau ab, ohne zu warten, wenn es geht; `true`, wenn nichts mehr baut (bereit oder gescheitert). */
    vorbereiten() {
      if (verworfen || verloren || gl.isContextLost()) return false;
      if (programme || fehlerText) return true;
      const f = fertig(gl, roh, parallel);
      if (f === true || (f === null && performance.now() - seitMs > 600)) vollendeJetzt();
      return Boolean(programme || fehlerText);
    },

    /** Setzt den Puffer der Seite auf `b` × `h` Gerätepixel — nur bei einer echten Änderung. */
    groesse(breiteGp, hoeheGp) {
      const b = Math.max(1, Math.round(Number(breiteGp) || 0));
      const h = Math.max(1, Math.round(Number(hoeheGp) || 0));
      if (canvas.width !== b) canvas.width = b;
      if (canvas.height !== h) canvas.height = h;
    },

    /**
     * Ein Bild. `bild`: `pufferPx` (Ausschnitt), `mvp`, `auge`, `licht`, `nebel`, `grund`, `grau`, `schein`, `aspekt`,
     * `masse` (Breite, Tiefe, Dicke, Ecke), `gitter` ([nx, nz]), `zeit` und `platten` — von hinten nach vorn, je
     * `{ursprung, farbe, form (32), pegel, hub, lift, aktiv, fehlt, blitz, glut, glitzer, ringe (16), ringHub}`.
     */
    zeichne(bild) {
      if (verworfen || verloren || gl.isContextLost() || !bild) return false;
      if (!programme && !vollendeJetzt()) return false;
      const vb = gl.drawingBufferWidth;
      const vh = gl.drawingBufferHeight;
      if (!(vb > 0 && vh > 0) || !bild.mvp || bild.mvp.length !== 16) return false;
      if (puffer.b !== vb || puffer.h !== vh) legeZielAn(vb, vh);
      const kuerzung = canvas.width > 0 ? vb / canvas.width : 1;
      const mitZiel = Boolean(puffer.fMs);
      const bw = mitZiel ? klemme(Math.round(zahl(bild.pufferPx?.[0], vb) * kuerzung), 1, vb) : vb;
      const bh = mitZiel ? klemme(Math.round(zahl(bild.pufferPx?.[1], vh) * kuerzung), 1, vh) : vh;
      hellJetzt = bild.hell === true;
      farbeNach(grund, 0, bild.grund, ERSATZ_GRUND);
      farbeNach(grau, 0, bild.grau, ERSATZ_GRAU);
      farbeNach(schein, 0, bild.schein, ERSATZ_GRAU);

      gl.bindFramebuffer(gl.FRAMEBUFFER, mitZiel ? puffer.fMs : null);
      if (mitZiel) {
        gl.enable(gl.SCISSOR_TEST);
        gl.scissor(0, 0, bw, bh);
      }
      gl.viewport(0, 0, bw, bh);
      gl.disable(gl.DEPTH_TEST);
      gl.disable(gl.CULL_FACE);
      gl.disable(gl.BLEND);
      gl.bindVertexArray(vao);

      // Der Grund.
      const pg = programme.grund;
      gl.useProgram(pg.p);
      gl.uniform3f(pg.o.uGrund, grund[0], grund[1], grund[2]);
      gl.uniform3f(pg.o.uSchein, schein[0], schein[1], schein[2]);
      gl.uniform1f(pg.o.uAspekt, bw / Math.max(1, bh));
      gl.drawArrays(gl.TRIANGLES, 0, 3);

      // Die Platten, von hinten nach vorn.
      const pp = programme.platte;
      const o = pp.o;
      gl.useProgram(pp.p);
      gl.enable(gl.BLEND);
      gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
      const masse = bild.masse ?? {};
      const nx = Math.max(8, Math.round(zahl(bild.gitter?.[0], GITTER.fein[0])));
      const nz = Math.max(4, Math.round(zahl(bild.gitter?.[1], GITTER.fein[1])));
      gl.uniformMatrix4fv(o.uMvp, false, bild.mvp);
      gl.uniform3f(o.uMass, zahl(masse.breite, 4), zahl(masse.tiefe, 1.15), zahl(masse.dicke, 0.04));
      gl.uniform1f(o.uEcke, zahl(masse.ecke, 0.12));
      gl.uniform1i(o.uNx, nx);
      gl.uniform1i(o.uNz, nz);
      const auge = bild.auge ?? [0, 2, 6];
      gl.uniform3f(o.uAuge, zahl(auge[0], 0), zahl(auge[1], 2), zahl(auge[2], 6));
      const licht = bild.licht ?? [-0.35, 0.85, 0.4];
      gl.uniform3f(o.uLicht, zahl(licht[0], -0.35), zahl(licht[1], 0.85), zahl(licht[2], 0.4));
      gl.uniform3f(o.uGrau, grau[0], grau[1], grau[2]);
      gl.uniform2f(o.uNebel, zahl(bild.nebel?.[0], 1e6), zahl(bild.nebel?.[1], 1e6 + 1));
      gl.uniform1f(o.uZeit, zahl(bild.zeit, 0) % 1000);
      for (const pl of bild.platten ?? []) {
        const u = pl.ursprung ?? [0, 0, 0];
        gl.uniform3f(o.uUrsprung, zahl(u[0], 0), zahl(u[1], 0), zahl(u[2], 0));
        farbeNach(farbe, 0, pl.farbe, ERSATZ_GRAU);
        gl.uniform3f(o.uFarbe, farbe[0], farbe[1], farbe[2]);
        gl.uniform1fv(o.uForm, pl.form);
        gl.uniform1f(o.uPegel, klemme(zahl(pl.pegel, 0), 0, 1));
        gl.uniform1f(o.uHub, Math.max(0, zahl(pl.hub, 0)));
        gl.uniform1f(o.uLift, zahl(pl.lift, 0));
        gl.uniform1f(o.uAktiv, klemme(zahl(pl.aktiv, 0), 0, 1));
        gl.uniform1f(o.uFehlt, pl.fehlt ? 1 : 0);
        gl.uniform1f(o.uBlitz, klemme(zahl(pl.blitz, 0), 0, 1));
        gl.uniform1f(o.uGlut, klemme(zahl(pl.glut, 0), 0, 1));
        gl.uniform1f(o.uGlitzer, klemme(zahl(pl.glitzer, 0), 0, 1));
        gl.uniform4fv(o.uRinge, pl.ringe);
        gl.uniform1f(o.uRingHub, Math.max(0, zahl(pl.ringHub, 0)));
        // Erst die Spiegelung des Kamms im Glas (nur, wenn ein Kamm steht), dann die Platte darüber.
        if (zahl(pl.pegel, 0) > 0.01 && !pl.fehlt) {
          gl.uniform1f(o.uSpiegel, 1);
          gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 2 * (nx + 1), nz);
        }
        gl.uniform1f(o.uSpiegel, 0);
        gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 2 * (nx + 1), nz + 1);
      }
      gl.disable(gl.BLEND);
      aufloesen(mitZiel, bw, bh, vb, vh);
      return true;
    },

    /** Renderer, Proben des festen Puffers, ob die Programme stehen, der Satz eines gescheiterten Baus. */
    info() {
      return {
        renderer,
        proben: puffer.b > 0 ? (puffer.fMs ? puffer.proben : 0) : Math.min(PROBEN_WUNSCH, maxProben),
        bereit: Boolean(programme),
        fehler: fehlerText,
        verloren: verloren || gl.isContextLost(),
      };
    },

    /** Prüfweg: verliert den Kontext künstlich. */
    verliere() {
      if (verworfen || !verlustHilfe || gl.isContextLost()) return false;
      verlustHilfe.loseContext();
      return true;
    },

    /** Prüfweg: gibt einen künstlich verlorenen Kontext zurück; der Neuaufbau folgt im Ereignis. */
    stelleHer() {
      if (verworfen || !verlustHilfe || !verloren || !gl.isContextLost()) return false;
      verlustHilfe.restoreContext();
      return true;
    },

    /** Gibt alles frei; danach tut der Zeichner nichts mehr, und der Kontext wird aufgegeben. */
    verwerfen() {
      if (verworfen) return;
      verworfen = true;
      canvas.removeEventListener('webglcontextlost', beiKontextVerlust);
      canvas.removeEventListener('webglcontextrestored', beiKontextZurueck);
      if (!verloren && !gl.isContextLost()) {
        if (programme) for (const p of Object.values(programme)) gl.deleteProgram(p.p);
        if (roh) for (const r of Object.values(roh)) { gl.deleteShader(r.vs); gl.deleteShader(r.fs); gl.deleteProgram(r.p); }
        if (vao) gl.deleteVertexArray(vao);
        loescheZiel();
        hellwandler.verwerfen();
        if (verlustHilfe) verlustHilfe.loseContext();
      }
      programme = null;
      roh = null;
      vao = null;
    },
  };

  return { ok: true, zeichner };
}

/** Das Gitter je Lage: fein, auf den tiefen Stufen mittel, ohne Grafikbeschleunigung grob. */
export function gitterFuer(nMax, software) {
  if (software) return GITTER.grob;
  return nMax >= 1024 ? GITTER.fein : nMax >= 640 ? GITTER.mittel : GITTER.grob;
}
