// Die Wellen des Pults: ein gemeinsamer Zeichner auf der Grafikkarte für alle Decks.
//
// Ein einziger WebGL2-Kontext zeichnet jede Welle in seine eigene, unsichtbare Fläche; `wellenform.js` legt das Bild mit
// `drawImage` auf die Leinwand des Decks.

/** Farben der Fläche, wenn der Aufrufer keine nennt: `--display`, `--display-signal`, `--display-live`. */
const GRUND = [0.047, 0.047, 0.043], LINIE = [0.847, 0.824, 0.765], KOPF = [0.902, 0.635, 0.235];
export const MIN_BILDPUNKTE = 17000;
const TEX_BREITE = 2048;
const MAX_TEXTUREN = 24;
export const MAX_MARKEN = 8;

/**
 * Was der Kanalzug von jedem Band übrig lässt, für das Bild (kein Messwert): `[Bass, Mitten, Höhen, Fader]`.
 * @param {{eq?: number[], isolator?: boolean, filter?: number, typ?: string, laut?: number}} k Reglerstellungen wie in der Mischung
 */
export function kanalBild({ eq, isolator = true, filter = 0, typ = 'sweep', laut = 1 } = {}) {
  const band = (u) => {
    if (!Number.isFinite(u)) return 1;
    if (u >= 0.5) return 1 + (u - 0.5) * 0.5;
    return isolator ? (u * 2) ** 1.5 : 10 ** ((-26 / 20) * (1 - u * 2));
  };
  const hz = (t) => 20 * 1000 ** t, mitten = [90, 700, 5200];
  const tief = (fc) => mitten.map((f) => 1 / Math.sqrt(1 + (f / fc) ** 4)), hoch = (fc) => mitten.map((f) => 1 / Math.sqrt(1 + (fc / f) ** 4));
  let f = [1, 1, 1];
  if (typ === 'sweep') { if (filter < -0.02) f = tief(hz(1 + filter)); else if (filter > 0.02) f = hoch(hz(filter)); }
  else {
    const fc = hz((filter + 1) / 2);
    f = typ === 'lp' ? tief(fc) : typ === 'hp' ? hoch(fc) : tief(fc * 1.5).map((v, i) => v * hoch(fc / 1.5)[i]);
  }
  return [band(eq?.[0]) * f[0], band(eq?.[1]) * f[1], band(eq?.[2]) * f[2], Math.max(0, Math.min(1, laut))];
}

/**
 * Die Stufen der Verkleinerung: jede fasst je zwei Werte zusammen, zur Hälfte als Mittel, zur Hälfte als Spitze. Reine
 * Spitzen machen aus der Übersicht einen Balken, reine Mittel verlieren die Anschläge.
 */
export function stufen(werte, buckets) {
  const lagen = [{ ab: 0, n: buckets }];
  let gesamt = buckets, n = buckets;
  while (n > 1 && lagen.length < 14) { n = Math.ceil(n / 2); lagen.push({ ab: gesamt, n }); gesamt += n; }
  const hoehe = Math.max(1, Math.ceil(gesamt / TEX_BREITE));
  const aus = new Uint8Array(TEX_BREITE * hoehe * 4);
  aus.set(werte.subarray(0, buckets * 4));
  for (let l = 1; l < lagen.length; l++) {
    const q = lagen[l - 1], z = lagen[l];
    for (let i = 0; i < z.n; i++) {
      const a = (q.ab + 2 * i) * 4, b = 2 * i + 1 < q.n ? a + 4 : a, c = (z.ab + i) * 4;
      for (let k = 0; k < 4; k++) {
        const x = aus[a + k], y = aus[b + k];
        aus[c + k] = (Math.max(x, y) + (x + y) / 2) / 2;
      }
    }
  }
  return { aus, hoehe, lagen, hub: hub(werte, buckets) };
}

/** Wie weit die Welle gestreckt wird, damit der lauteste Teil des Titels die Fläche füllt; leise Titel bleiben sichtbar leiser. */
export function hub(werte, buckets) {
  const zahl = [new Uint32Array(256), new Uint32Array(256), new Uint32Array(256)], schritt = Math.max(1, Math.floor(buckets / 20000));
  let n = 0;
  for (let i = 0; i < buckets; i += schritt, n++) for (let k = 0; k < 3; k++) zahl[k][werte[i * 4 + 1 + k]]++;
  const grenze = zahl.map((z) => { let rest = n * 0.015, v = 255; while (v > 0 && (rest -= z[v]) > 0) v--; return v / 255; });
  const a = grenze.map((v) => Math.exp((v - 1) * 3.3)), gross = Math.max(a[0], a[1] * 0.8, a[2] * 0.52);
  return Math.max(0.9, Math.min(2.6, 0.95 / Math.max(gross, 0.01)));
}

const ECKEN = `#version 300 es
void main() { vec2 p = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2); gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0); }`;

const BILD = `#version 300 es
precision highp float;
precision highp int;
precision highp sampler2D;
out vec4 aus;
uniform sampler2D uDaten;
uniform int uLage[14];
uniform int uLagen;
uniform vec4 uFlaeche;   // Breite, Hoehe, Mittellinie von oben, halbe Hoehe der vollen Welle
uniform vec4 uZeit;      // Kopf in px, Position in s, s je px, s je Wert
uniform vec4 uTitel;     // Dauer in s, Zahl der Werte, Bildpunkte je CSS-px, Art (0 nah, 1 kommt, 2 war)
uniform vec4 uRaster;    // Anker in s, Schlag in s (0 = keins), Schlaege je Takt, Eins
uniform vec3 uTief, uMitte, uHoch;
uniform vec3 uGrund, uLinie, uKopf;
uniform vec4 uKanal;     // was der Kanalzug von Bass, Mitten, Hoehen uebrig laesst; w: Fader
uniform float uHub;
uniform vec2 uSchleife;  // laufende Schleife in s; gleiche Werte = keine
uniform vec4 uMarke[${MAX_MARKEN}];
uniform int uMarken;
uniform bool uBaender;

vec4 wert(int lage, int i) {
  int n = max(1, int(ceil(uTitel.y / float(1 << lage))));
  i = clamp(i, 0, n - 1) + uLage[lage];
  return texelFetch(uDaten, ivec2(i & ${TEX_BREITE - 1}, i >> 11), 0);
}
vec4 glatt(int lage, float p) {
  float q = p / float(1 << lage) - 0.5, f = floor(q);
  return mix(wert(lage, int(f)), wert(lage, int(f) + 1), q - f);
}
// Die Werte sind Dezibel ueber 48 dB; fuer das Auge zaehlt der Ausschlag, nicht der Pegel.
vec4 probe(float t) {
  if (t < 0.0 || t > uTitel.x) return vec4(0.0);
  float l = clamp(log2(max(uZeit.z / uZeit.w, 1.0)), 0.0, float(uLagen - 1)), u = floor(l), p = t / uZeit.w;
  vec4 v = mix(glatt(int(u), p), glatt(min(int(u) + 1, uLagen - 1), p), l - u);
  if (!uBaender) v = v.rrrr;
  return min(exp((v - 1.0) * 3.3) * uHub, 1.0) * smoothstep(0.02, 0.10, v);
}
float strich(float abstand, float breite) { return clamp(breite * 0.5 + 0.5 - abstand, 0.0, 1.0); }

void main() {
  float dpr = uTitel.z, y = uFlaeche.y - gl_FragCoord.y, dx = gl_FragCoord.x - uZeit.x, t = uZeit.y + dx * uZeit.z;
  bool nah = uTitel.w < 0.5;
  // Eine Schleife steht im Bild, wie sie klingt: Hinter ihrem Ende kommt wieder ihr Anfang, das Bild springt nie.
  float lang = uSchleife.y - uSchleife.x, gang = 0.0, heute = 0.0;
  bool rund = nah && lang > 0.0 && uZeit.y < uSchleife.y + 0.3, drin = uZeit.y > uSchleife.x - 0.02;
  if (rund) {
    gang = (t - uSchleife.x) / lang;
    heute = drin ? max(0.0, floor((uZeit.y - uSchleife.x) / lang)) : 0.0;
    if (drin || gang >= 1.0) t = uSchleife.x + fract(gang) * lang;
  }
  float yr = uFlaeche.z < 1.0 ? gl_FragCoord.y : y;   // Abstand vom Aussenrand; die untere Haelfte der Beatphase steht kopf
  float rand = uFlaeche.z < 1.0 ? yr : min(y, 2.0 * uFlaeche.z - y);
  float a = abs(y - uFlaeche.z);                      // Bildpunkte von der Mittellinie
  vec4 v = probe(t);
  float hl = v.g, hm = v.b * 0.80, hh = v.a * 0.52, voll = max(hl, max(hm, hh));
  if (nah) { hl *= min(uKanal.x, 1.1); hm *= min(uKanal.y, 1.1); hh *= min(uKanal.z, 1.1); }
  vec3 hoehe = min(vec3(hl, hm, hh), 1.0) * uFlaeche.w;
  vec3 da = clamp(hoehe - a + 0.5, 0.0, 1.0);

  vec3 f = uGrund;
  if (nah) {
    float schatten = clamp(voll * uFlaeche.w - a + 0.5, 0.0, 1.0);
    f = mix(f, uGrund + 0.10 * uLinie, schatten);
  }
  // Jedes Band ist eine flache Farbe mit einer hellen Kante: So trennt es sich vom naechsten, und die Huellkurve
  // bleibt auch dort lesbar, wo Bass und Mitten gleich hoch stehen.
  f = mix(f, uTief * mix(0.62, 1.30, smoothstep(hoehe.x - 2.5 * dpr, hoehe.x - 0.5 * dpr, a)), da.x);
  f = mix(f, uMitte * mix(0.78, 1.16, smoothstep(hoehe.y - 2.5 * dpr, hoehe.y - 0.5 * dpr, a)), da.y);
  f = mix(f, uHoch, da.z);

  if (nah) {
    // Fader zu: dieselbe Form ohne Farbe. Lesbar bleibt sie, denn gerade dann wird eingepasst.
    f = mix(vec3(dot(f, vec3(0.28, 0.54, 0.18))) * vec3(1.0, 0.98, 0.93), f, 0.25 + 0.75 * uKanal.w);
    if (dx < 0.0) f *= 0.55;
  } else if (uTitel.w > 1.5) f *= 0.42;

  if (nah && uRaster.y > 0.0 && t >= 0.0 && t <= uTitel.x) {
    float s = (t - uRaster.x) / uRaster.y - uRaster.w, px = uRaster.y / uZeit.z, takt = max(1.0, uRaster.z), ts = s / takt;
    float schlag = strich(abs(s - floor(s + 0.5)) * px, dpr) * step(5.0 * dpr, px);
    float eins = strich(abs(ts - floor(ts + 0.5)) * takt * px, dpr) * step(5.0 * dpr, px * takt);
    f = mix(f, uLinie, max(schlag * step(rand, 5.0 * dpr) * 0.65, eins * (rand < 10.0 * dpr ? 0.95 : 0.30)) * (dx < 0.0 ? 0.6 : 1.0));
  }
  for (int i = 0; i < uMarken; i++) {
    float d = abs(uMarke[i].x - t) / uZeit.z;
    f = mix(f, uMarke[i].yzw, max(strich(d, 1.5 * dpr), clamp(6.0 * dpr - yr - d, 0.0, 1.0)));
  }
  if (rund) {
    // Der Durchgang, der gerade läuft, hat einen Rahmen; die nächsten zeigen nur, wo sie anfangen.
    float n = floor(gang + 0.5), kante = strich(abs(gang - n) * lang / uZeit.z, 1.5 * dpr) * float(drin || n >= 0.0);
    kante *= n == heute || n == heute + 1.0 ? 1.0 : 0.5 * smoothstep(12.0 * dpr, 40.0 * dpr, lang / uZeit.z);
    f = mix(f, uLinie, max(kante, floor(gang) == heute ? step(rand, 3.0 * dpr) : 0.0));
  }
  if (nah) {
    float d = abs(dx);
    f = mix(f, uGrund, strich(d, 4.0 * dpr) * 0.8);
    f = mix(f, uKopf, max(strich(d, 1.5 * dpr), clamp(5.0 * dpr - yr - d, 0.0, 1.0)));
  }
  aus = vec4(f, 1.0);
}`;

let zeichner; // undefined: noch nicht versucht, null: geht nicht

function baue(gl) {
  const teil = (art, text) => {
    const s = gl.createShader(art); gl.shaderSource(s, text); gl.compileShader(s);
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS) && !gl.isContextLost()) throw new Error('Wellenbild: ' + gl.getShaderInfoLog(s));
    return s;
  };
  const p = gl.createProgram();
  gl.attachShader(p, teil(gl.VERTEX_SHADER, ECKEN)); gl.attachShader(p, teil(gl.FRAGMENT_SHADER, BILD)); gl.linkProgram(p);
  if (!gl.getProgramParameter(p, gl.LINK_STATUS) && !gl.isContextLost()) throw new Error('Wellenbild: ' + gl.getProgramInfoLog(p));
  const orte = {};
  for (const n of ['uDaten', 'uLage', 'uLagen', 'uFlaeche', 'uZeit', 'uTitel', 'uRaster', 'uTief', 'uMitte', 'uHoch', 'uMarke', 'uMarken', 'uSchleife', 'uBaender', 'uKanal', 'uHub', 'uGrund', 'uLinie', 'uKopf']) orte[n] = gl.getUniformLocation(p, n);
  gl.useProgram(p); gl.uniform1i(orte.uDaten, 0); gl.bindVertexArray(gl.createVertexArray());
  gl.disable(gl.DEPTH_TEST); gl.disable(gl.BLEND);
  return orte;
}

function hole() {
  if (zeichner !== undefined) return zeichner && !zeichner.verloren ? zeichner : null;
  zeichner = null;
  try {
    const flaeche = document.createElement('canvas');
    flaeche.width = 1024; flaeche.height = 160;
    const gl = flaeche.getContext('webgl2', { alpha: false, antialias: false, depth: false, stencil: false, preserveDrawingBuffer: false, powerPreference: 'high-performance' });
    if (!gl) return null;
    const z = { flaeche, gl, orte: baue(gl), texturen: new Map(), verloren: false, lagen: new Int32Array(14), marken: new Float32Array(MAX_MARKEN * 4) };
    flaeche.addEventListener('webglcontextlost', (e) => { e.preventDefault(); z.verloren = true; z.texturen.clear(); });
    flaeche.addEventListener('webglcontextrestored', () => { try { z.orte = baue(gl); z.verloren = false; } catch { zeichner = null; } });
    zeichner = z;
  } catch (fehler) { console.error('Wellenbild ohne Grafikkarte', fehler); }
  return zeichner;
}

function textur(z, daten) {
  const { gl, texturen } = z;
  let t = texturen.get(daten);
  if (t) { texturen.delete(daten); texturen.set(daten, t); gl.bindTexture(gl.TEXTURE_2D, t.tex); return t; }
  while (texturen.size >= MAX_TEXTUREN) { const [k, alt] = texturen.entries().next().value; gl.deleteTexture(alt.tex); texturen.delete(k); }
  const s = stufen(daten.werte, daten.buckets);
  t = { tex: gl.createTexture(), lagen: s.lagen, hub: s.hub };
  gl.bindTexture(gl.TEXTURE_2D, t.tex);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, TEX_BREITE, s.hoehe, 0, gl.RGBA, gl.UNSIGNED_BYTE, s.aus);
  for (const [n, w] of [[gl.TEXTURE_MIN_FILTER, gl.NEAREST], [gl.TEXTURE_MAG_FILTER, gl.NEAREST], [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE]]) gl.texParameteri(gl.TEXTURE_2D, n, w);
  texturen.set(daten, t);
  return t;
}

export function vergiss(daten) {
  const t = zeichner?.texturen.get(daten);
  if (!t || zeichner.verloren) return;
  zeichner.gl.deleteTexture(t.tex); zeichner.texturen.delete(daten);
}

/**
 * Zeichnet eine Welle auf `ctx` (Bildpunkte 0..b, 0..h). Gibt `false` zurück, wenn es nicht geht.
 * @param {CanvasRenderingContext2D} ctx
 * @param {{b: number, h: number, daten: object, sek: number, art: 0|1|2, kopf: number, positionS: number, rate: number,
 * mitte: number, hoch: number, dpr: number, zielY?: number, farben: number[][], palette?: {grund?: number[], linie?: number[], kopf?: number[]}, raster: number[]|null, marken?: Array<{s: number, farbe: number[]}>, kanal?: number[],
 * schleife?: {an: boolean, von: number, bis: number}}} a
 */
export function zeichneWelle(ctx, a) {
  const z = hole();
  if (!z || !a.daten?.buckets) return false;
  const { gl, orte, flaeche } = z;
  if (flaeche.width < a.b || flaeche.height < a.h) { flaeche.width = Math.max(flaeche.width, a.b); flaeche.height = Math.max(flaeche.height, a.h); }
  const t = textur(z, a.daten);
  z.lagen.fill(0); t.lagen.forEach((l, i) => { z.lagen[i] = l.ab; });
  gl.viewport(0, 0, a.b, a.h);
  gl.uniform1iv(orte.uLage, z.lagen); gl.uniform1i(orte.uLagen, t.lagen.length);
  gl.uniform4f(orte.uFlaeche, a.b, a.h, a.mitte, a.hoch);
  gl.uniform4f(orte.uZeit, a.kopf, a.positionS, a.rate, a.sek);
  gl.uniform4f(orte.uTitel, a.daten.buckets * a.sek, a.daten.buckets, a.dpr, a.art);
  gl.uniform4f(orte.uRaster, a.raster?.[0] ?? 0, a.raster?.[1] ?? 0, a.raster?.[2] ?? 4, a.raster?.[3] ?? 0);
  gl.uniform3fv(orte.uTief, a.farben[0]); gl.uniform3fv(orte.uMitte, a.farben[1]); gl.uniform3fv(orte.uHoch, a.farben[2]);
  gl.uniform3fv(orte.uGrund, a.palette?.grund ?? GRUND); gl.uniform3fv(orte.uLinie, a.palette?.linie ?? LINIE); gl.uniform3fv(orte.uKopf, a.palette?.kopf ?? KOPF);
  gl.uniform4fv(orte.uKanal, a.kanal ?? [1, 1, 1, 1]); gl.uniform1f(orte.uHub, t.hub);
  gl.uniform1i(orte.uBaender, a.daten.baender === true ? 1 : 0);
  gl.uniform2f(orte.uSchleife, a.schleife?.an ? a.schleife.von : 0, a.schleife?.an ? a.schleife.bis : 0);
  const n = Math.min(MAX_MARKEN, a.marken?.length ?? 0);
  for (let i = 0; i < n; i++) { const m = a.marken[i]; z.marken.set([m.s, ...m.farbe], i * 4); }
  gl.uniform4fv(orte.uMarke, z.marken); gl.uniform1i(orte.uMarken, n);
  gl.drawArrays(gl.TRIANGLES, 0, 3);
  if (gl.isContextLost()) return false;
  // Mit `zielY` legt der Aufrufer mehrere Wellen untereinander auf dieselbe Leinwand; sonst ersetzt das Bild alles.
  ctx.globalCompositeOperation = a.zielY === undefined ? 'copy' : 'source-over';
  ctx.drawImage(flaeche, 0, flaeche.height - a.h, a.b, a.h, 0, a.zielY ?? 0, a.b, a.h);
  ctx.globalCompositeOperation = 'source-over';
  return true;
}
