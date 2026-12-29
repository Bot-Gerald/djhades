/**
 * Die Leuchtbühne der Teilchen-Ansichten (3D-Ansicht eines Decks, Stile „Kugel“ und „Galaxie“).
 *
 * Beide Ansichten bestehen aus leuchtenden Teilchen, durch die man hindurchsieht.
 */

import { MISCH } from './welle3d-galaxie.js';
import { HELL_GLSL, hellFarbe } from './welle3d-thema.js';

/** Die Textureinheiten der Bühne. */
const EINHEIT = Object.freeze({ voll: 4, weich: 5, schein1: 6, schein2: 7 });

/** Der gemeinsame Kopf der Teilchen-Vertexshader: Kreiszahl und der Mischer, der aus einer Nummer Zufall macht. */
export const ZUFALL_GLSL = `
const float TAU = 6.28318530718;
const uint M_E = ${MISCH.e}u;
const uint M_PI = ${MISCH.pi}u;
const uint M_PHI = ${MISCH.phi}u;
const uint M_W2 = ${MISCH.wurzel2}u;

// Ganzzahl-Mischer (Xorshift mit Multiplikation, Faktoren aus e und pi), derselbe wie zufall() in welle3d-galaxie.js:
// unkorrelierte Teilchen aus ihrer Nummer, ohne Eckpuffer und ohne Attribut.
float zufall(uint i, uint salz) {
  uint x = i * M_PHI + salz * M_W2 + salz;
  x ^= x >> 16u;
  x *= M_E;
  x ^= x >> 15u;
  x *= M_PI;
  x ^= x >> 16u;
  return float(x >> 8u) * (1.0 / 16777216.0);
}

// Ungefaehr normalverteilt mit Streuung 1: die Summe dreier Zufallszahlen.
float gauss(uint i, uint salz) {
  return 2.0 * (zufall(i, salz) + zufall(i, salz + 101u) + zufall(i, salz + 202u) - 1.5);
}
`;

/**
 * Der Fragmentshader aller Teilchen: ein Sprite, dessen Rand in einer Gaußglocke genau auf null ausläuft (keine Kante,
 * keine Treppe, keine Mehrfachabtastung nötig). `vMass.x` ist die halbe Länge eines Strichs (0: ein Punkt), `vMass.y`
 * der Radius; `vForm` über 0,5 heißt heller Stern: enger Kern, weiter Hof und ein Beugungskreuz. `vFarbe.a` ist
 * optische Tiefe (Staub).
 */
export const TEILCHEN_FS = `#version 300 es
precision highp float;
in vec2 vLokal;
in vec2 vMass;
in vec4 vFarbe;
in float vForm;
out vec4 farbe;
void main() {
  // Abstand zum Kernstueck in Radien.
  float x = max(abs(vLokal.x) - vMass.x, 0.0);
  float d2 = (x * x + vLokal.y * vLokal.y) / (vMass.y * vMass.y);
  float rand = max(1.0 - d2, 0.0);
  float a = exp(-4.0 * d2) * rand;
  if (vForm > 0.5) {
    vec2 q = vLokal / vMass.y;
    float kern = exp(-30.0 * d2);
    float hof = 0.09 * exp(-3.0 * d2);
    // Die Arme des Kreuzes sind gut einen Bildpunkt breit, gleich wie gross der Stern ist: Schmaler fiele er zwischen
    // die Bildpunkte und flackerte.
    float schmal = 1.5 * vMass.y;
    float kreuz = 0.5 * (exp(-2.6 * abs(q.x) - schmal * abs(q.y)) + exp(-2.6 * abs(q.y) - schmal * abs(q.x)));
    a = (kern + hof + kreuz) * rand;
  }
  farbe = vec4(vFarbe.rgb * a, vFarbe.a * a);
}
`;

const FLAECHE_VS = `#version 300 es
// Ein Dreieck ueber den ganzen Puffer.
void main() {
  vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2)) * 2.0 - 1.0;
  gl_Position = vec4(p, 0.0, 1.0);
}
`;

const RUNTER_FS = `#version 300 es
// Verkleinern um den Faktor 4 oder 2: vier Proben, je zwischen vier Quelltexeln - zusammen der ganze Block.
precision highp float;
uniform sampler2D uBild;
uniform vec2 uQuelleInv;
uniform float uFaktor;
uniform float uVersatz;
uniform vec2 uMaxUv;
out vec4 farbe;
void main() {
  vec2 m = gl_FragCoord.xy * uFaktor * uQuelleInv;
  vec2 d = uVersatz * uQuelleInv;
  vec4 s = texture(uBild, clamp(m + vec2(-d.x, -d.y), vec2(0.0), uMaxUv))
    + texture(uBild, clamp(m + vec2(d.x, -d.y), vec2(0.0), uMaxUv))
    + texture(uBild, clamp(m + vec2(-d.x, d.y), vec2(0.0), uMaxUv))
    + texture(uBild, clamp(m + vec2(d.x, d.y), vec2(0.0), uMaxUv));
  farbe = 0.25 * s;
}
`;

const WEICH_FS = `#version 300 es
// Weichzeichnen in einer Richtung: Gauss ueber neun Texel mit fuenf Abrufen (je zwei Texel ueber die lineare Filterung).
precision highp float;
uniform sampler2D uBild;
uniform vec2 uInv;
uniform vec2 uRichtung;
uniform vec2 uMaxUv;
out vec4 farbe;
void main() {
  vec2 uv = gl_FragCoord.xy * uInv;
  vec2 a = uRichtung * uInv * 1.3846153846;
  vec2 b = uRichtung * uInv * 3.2307692308;
  vec4 s = texture(uBild, clamp(uv, vec2(0.0), uMaxUv)) * 0.2270270270;
  s += (texture(uBild, clamp(uv + a, vec2(0.0), uMaxUv)) + texture(uBild, clamp(uv - a, vec2(0.0), uMaxUv))) * 0.3162162162;
  s += (texture(uBild, clamp(uv + b, vec2(0.0), uMaxUv)) + texture(uBild, clamp(uv - b, vec2(0.0), uMaxUv))) * 0.0702702703;
  farbe = s;
}
`;

const ABBILD_FS = `#version 300 es
// Das Abbild: Licht zusammenzaehlen, Staub abziehen, weich begrenzen, auf den Grund legen, kodieren.
precision highp float;
precision highp int;
uniform sampler2D uVoll;
uniform sampler2D uWeich;
uniform sampler2D uSchein1;
uniform sampler2D uSchein2;
uniform vec2 uZiel;
uniform vec4 uUvVoll;
uniform vec4 uUvWeich;
uniform vec4 uUvSchein1;
uniform vec4 uUvSchein2;
uniform vec3 uGrund;
uniform vec3 uTiefe;
uniform vec2 uSchein;
uniform float uSkala;
uniform float uHell;
out vec4 farbe;
float kodiere(float x) { return x <= 0.0031308 ? 12.92 * x : 1.055 * pow(x, 1.0 / 2.4) - 0.055; }
${HELL_GLSL}
void main() {
  vec2 t = gl_FragCoord.xy / uZiel;
  vec4 w = texture(uWeich, min(t * uUvWeich.xy, uUvWeich.zw));
  vec3 c = texture(uVoll, min(t * uUvVoll.xy, uUvVoll.zw)).rgb + w.rgb;
  c += uSchein.x * texture(uSchein1, min(t * uUvSchein1.xy, uUvSchein1.zw)).rgb;
  c += uSchein.y * texture(uSchein2, min(t * uUvSchein2.xy, uUvSchein2.zw)).rgb;
  // Die Spur des weichen Puffers ist optische Tiefe: Staub schluckt, was hinter ihm leuchtet.
  c = max(c, vec3(0.0)) * uSkala * exp(-max(w.a, 0.0) * uSkala);
  // Halb farbtreu (nach dem staerksten Kanal: der Farbton bleibt), halb je Kanal (dichtes Licht wird heiss und hell).
  float m = max(max(c.r, c.g), c.b);
  vec3 treu = m > 1e-6 ? c * ((1.0 - exp(-m)) / m) : vec3(0.0);
  vec3 film = vec3(1.0) - exp(-c);
  vec3 ton = mix(treu, film, 0.5);
  // Der Grund: die Displayfarbe, zur Bildmitte ein Hauch Tiefe.
  vec2 q = t - 0.5;
  vec3 grund = uGrund + uTiefe * exp(-4.5 * dot(q, q));
  vec3 lin = grund + ton * (vec3(1.0) - grund);
  vec3 s = vec3(kodiere(lin.r), kodiere(lin.g), kodiere(lin.b));
  // Ein halber Schritt Rauschen gegen Stufen in dunklen Verlaeufen.
  uvec2 pix = uvec2(gl_FragCoord.xy);
  uint h = pix.x * 1779033704u + pix.y * 2654435769u;
  h ^= h >> 13u;
  h *= 2654435769u;
  h ^= h >> 16u;
  s += (float(h >> 8u) * (1.0 / 16777216.0) - 0.5) / 255.0;
  s = clamp(s, 0.0, 1.0);
  if (uHell > 0.5) s = hellFarbe(s);
  farbe = vec4(s, 1.0);
}
`;

/** Die Programme der Bühne. */
export const LEUCHT_SHADER = Object.freeze({
  runter: Object.freeze({ name: 'Verkleinern', vertex: FLAECHE_VS, fragment: RUNTER_FS }),
  weich: Object.freeze({ name: 'Weichzeichnen', vertex: FLAECHE_VS, fragment: WEICH_FS }),
  abbild: Object.freeze({ name: 'Abbild', vertex: FLAECHE_VS, fragment: ABBILD_FS }),
});

function zahl(wert, ersatz) { return typeof wert === 'number' && Number.isFinite(wert) ? wert : ersatz; }
function klemme(x, a, b) { return Math.min(b, Math.max(a, x)); }
function kuerze(text, n) {
  const t = String(text ?? '').replace(/\s+/g, ' ').trim();
  return t.length > n ? t.slice(0, n - 1) + '…' : t;
}
function farbe3(wert, ersatz) {
  return wert && wert.length >= 3 && Number.isFinite(wert[0]) && Number.isFinite(wert[1]) && Number.isFinite(wert[2]) ? wert : ersatz;
}

/** Uniform-Orte eines gelinkten Programms nach Grundnamen (`uRing[0]` heißt hier `uRing`). */
function orteVon(gl, p) {
  const orte = {};
  const n = Number(gl.getProgramParameter(p, gl.ACTIVE_UNIFORMS)) || 0;
  for (let i = 0; i < n; i += 1) {
    const aktiv = gl.getActiveUniform(p, i);
    if (!aktiv) continue;
    const name = aktiv.name.endsWith('[0]') ? aktiv.name.slice(0, -3) : aktiv.name;
    orte[name] = gl.getUniformLocation(p, aktiv.name);
  }
  return orte;
}

/**
 * Der Bau einer Programmliste in drei Schritten, damit der Bildtakt nie auf den Treiber wartet: `schritt()` startet das
 * Übersetzen und fragt danach, ohne zu warten (`KHR_parallel_shader_compile`; ohne die Erweiterung eine Sekunde nach dem
 * Start); `sicher()` bringt den Bau zu Ende, wenn nötig wartend.
 *
 * @param {WebGL2RenderingContext} gl
 * @param {Object<string, {name: string, vertex: string, fragment: string}>} texte
 * @param {string} wer der Anfang des Fehlersatzes („Die Kugel“)
 */
export function neuerBau(gl, texte, wer) {
  let zustand = 'ungebaut';
  let roh = null;
  let programme = null;
  let fehler = '';
  let seitMs = 0;
  let parallel = null;

  function starte() {
    parallel = gl.getExtension('KHR_parallel_shader_compile');
    const liste = [];
    for (const [schluessel, text] of Object.entries(texte)) {
      const vs = gl.createShader(gl.VERTEX_SHADER);
      const fs = gl.createShader(gl.FRAGMENT_SHADER);
      const p = gl.createProgram();
      if (!vs || !fs || !p) {
        for (const r of liste) { gl.deleteShader(r.vs); gl.deleteShader(r.fs); gl.deleteProgram(r.p); }
        zustand = 'fehler';
        fehler = wer + ' ließ sich nicht aufbauen — der Grafikkontext ist verloren.';
        return;
      }
      gl.shaderSource(vs, text.vertex);
      gl.compileShader(vs);
      gl.shaderSource(fs, text.fragment);
      gl.compileShader(fs);
      gl.attachShader(p, vs);
      gl.attachShader(p, fs);
      gl.linkProgram(p);
      liste.push({ schluessel, name: text.name, vs, fs, p });
    }
    roh = liste;
    zustand = 'baut';
    seitMs = performance.now();
  }

  function vollende() {
    const aus = {};
    let text = '';
    for (const r of roh) {
      if (!text && !gl.getProgramParameter(r.p, gl.LINK_STATUS)) {
        const protokoll = [gl.getShaderInfoLog(r.vs), gl.getShaderInfoLog(r.fs), gl.getProgramInfoLog(r.p)]
          .map((t) => String(t ?? '').trim()).filter(Boolean).join(' · ');
        text = r.name + ': ' + (protokoll || (gl.isContextLost() ? 'der Grafikkontext ist verloren' : 'ohne Meldung des Treibers'));
      }
      if (!text) aus[r.schluessel] = { p: r.p, o: orteVon(gl, r.p) };
      gl.detachShader(r.p, r.vs);
      gl.detachShader(r.p, r.fs);
      gl.deleteShader(r.vs);
      gl.deleteShader(r.fs);
    }
    if (text) {
      for (const r of roh) gl.deleteProgram(r.p);
      zustand = 'fehler';
      fehler = wer + ' ließ sich nicht aufbauen — ' + kuerze(text, 400);
    } else {
      programme = aus;
      zustand = 'bereit';
    }
    roh = null;
  }

  return {
    /** Ein Schritt, ohne zu warten; gibt den Zustand zurück ('ungebaut', 'baut', 'bereit', 'fehler'). */
    schritt() {
      if (zustand === 'ungebaut') { starte(); return zustand; }
      if (zustand === 'baut') {
        const fertig = parallel ? roh.every((r) => gl.getProgramParameter(r.p, parallel.COMPLETION_STATUS_KHR) === true) : null;
        if (fertig === true || (fertig === null && performance.now() - seitMs > 1000)) vollende();
      }
      return zustand;
    },
    /** Bringt den Bau zu Ende (wartet, wenn nötig); `true`, wenn die Programme stehen. */
    sicher() {
      if (zustand === 'ungebaut') starte();
      if (zustand === 'baut') vollende();
      return zustand === 'bereit';
    },
    zustand() { return zustand; },
    fehler() { return fehler; },
    programme() { return programme; },
    /** Der Kontext ist verloren: Alle Griffe sind mit ihm gegangen. */
    vergiss() {
      zustand = 'ungebaut';
      roh = null;
      programme = null;
      fehler = '';
      parallel = null;
    },
    /** Gibt die Programme frei (solange der Kontext lebt). */
    verwerfen() {
      if (!gl.isContextLost()) {
        if (roh) for (const r of roh) { gl.deleteShader(r.vs); gl.deleteShader(r.fs); gl.deleteProgram(r.p); }
        if (programme) for (const p of Object.values(programme)) gl.deleteProgram(p.p);
      }
      zustand = 'ungebaut';
      roh = null;
      programme = null;
    },
  };
}

/**
 * Der Schein über dem Bild: Gewicht des engen (Viertel) und des weiten (Achtel) Hofs. Im hellen Erscheinungsbild ist er
 * schwächer: Auf Papier wäre ein weiter Hof kein Leuchten, sondern ein grauer Schleier um jede Linie.
 */
const SCHEIN = Object.freeze([0.55, 0.8]);
const SCHEIN_HELL = Object.freeze([0.3, 0.35]);

/** Je Grafikkontext eine Bühne: Kugel und Galaxie teilen sich ihre Puffer. */
const BUEHNEN = new WeakMap();

/**
 * Die Leuchtbühne des Kontexts `gl` — beim ersten Ruf angelegt, danach dieselbe.
 *
 * @param {WebGL2RenderingContext} gl
 */
export function leuchtBuehne(gl) {
  let b = BUEHNEN.get(gl);
  if (!b) {
    b = erzeugeBuehne(gl);
    BUEHNEN.set(gl, b);
  }
  return b;
}

/** Gibt die Leuchtbühne des Kontexts frei, wenn es eine gibt — ohne erst eine anzulegen. */
export function verwerfeLeuchtBuehne(gl) {
  BUEHNEN.get(gl)?.verwerfen();
}

function erzeugeBuehne(gl) {
  const canvas = gl.canvas;
  const bau = neuerBau(gl, LEUCHT_SHADER, 'Die Leuchtbühne');
  let verworfen = false;
  let vao = null;
  /** Die Puffer: `b` × `h` wie der Puffer der Seite; je `{textur, fbo, b, h}`. */
  let ziele = null;
  let zielFehler = '';
  /** Die Maße des laufenden Bilds zwischen `beginne()` und `schliesse()`. */
  let lauf = null;
  let vorVao = null;
  let gewaermt = false;

  function vergiss() {
    bau.vergiss();
    vao = null;
    ziele = null;
    zielFehler = '';
    lauf = null;
    vorVao = null;
    gewaermt = false;
  }
  if (canvas && typeof canvas.addEventListener === 'function') canvas.addEventListener('webglcontextlost', vergiss);

  function neuesZiel(b, h, hdr) {
    const t = gl.createTexture();
    const f = gl.createFramebuffer();
    if (!t || !f) return null;
    gl.bindTexture(gl.TEXTURE_2D, t);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.texStorage2D(gl.TEXTURE_2D, 1, hdr ? gl.RGBA16F : gl.RGBA8, b, h);
    gl.bindFramebuffer(gl.FRAMEBUFFER, f);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, t, 0);
    if (gl.checkFramebufferStatus(gl.FRAMEBUFFER) !== gl.FRAMEBUFFER_COMPLETE) {
      gl.deleteFramebuffer(f);
      gl.deleteTexture(t);
      return null;
    }
    return { textur: t, fbo: f, b, h };
  }

  function loescheZiele() {
    if (ziele && !gl.isContextLost()) {
      for (const z of [ziele.voll, ziele.weich, ziele.sA, ziele.sB, ziele.tA, ziele.tB]) {
        if (z) { gl.deleteFramebuffer(z.fbo); gl.deleteTexture(z.textur); }
      }
    }
    ziele = null;
  }

  /** Die sechs Puffer zur Größe `vb` × `vh`: erst Halbfloat (mit Erweiterung), dann RGBA8. */
  function legeZieleAn(vb, vh) {
    loescheZiele();
    const versuche = gl.getExtension('EXT_color_buffer_float') ? [true, false] : [false];
    const vq = Math.max(1, Math.ceil(vb / 4));
    const hq = Math.max(1, Math.ceil(vh / 4));
    const va = Math.max(1, Math.ceil(vb / 8));
    const ha = Math.max(1, Math.ceil(vh / 8));
    gl.activeTexture(gl.TEXTURE0 + EINHEIT.voll);
    for (const hdr of versuche) {
      gl.getError();
      const z = {
        b: vb, h: vh, hdr,
        voll: neuesZiel(vb, vh, hdr), weich: neuesZiel(vq, hq, hdr),
        sA: neuesZiel(vq, hq, hdr), sB: neuesZiel(vq, hq, hdr),
        tA: neuesZiel(va, ha, hdr), tB: neuesZiel(va, ha, hdr),
      };
      const alle = [z.voll, z.weich, z.sA, z.sB, z.tA, z.tB];
      if (alle.every(Boolean) && gl.getError() === gl.NO_ERROR) {
        ziele = z;
        break;
      }
      for (const x of alle) if (x) { gl.deleteFramebuffer(x.fbo); gl.deleteTexture(x.textur); }
    }
    gl.bindTexture(gl.TEXTURE_2D, null);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    if (!ziele) zielFehler = 'Die Puffer der Leuchtbühne ließen sich auf dieser Grafikkarte nicht anlegen.';
    return Boolean(ziele);
  }

  /** Programme und Puffer stehen (für die jetzige Größe)? Legt an, was fehlt. */
  function steht() {
    if (!bau.sicher()) return false;
    if (!vao) vao = gl.createVertexArray();
    if (!vao) return false;
    const vb = gl.drawingBufferWidth;
    const vh = gl.drawingBufferHeight;
    if (!(vb > 0 && vh > 0)) return false;
    if (zielFehler) return false;
    if (!ziele || ziele.b !== vb || ziele.h !== vh) return legeZieleAn(vb, vh);
    return true;
  }

  /** Ein Filterdurchgang: `quelle` an Einheit `schein1`, Ziel `ziel` im Ausschnitt `w` × `h`. */
  function filtere(programm, quelle, ziel, w, h) {
    gl.bindFramebuffer(gl.FRAMEBUFFER, ziel.fbo);
    gl.viewport(0, 0, w, h);
    gl.scissor(0, 0, w, h);
    gl.useProgram(programm.p);
    gl.activeTexture(gl.TEXTURE0 + EINHEIT.schein1);
    gl.bindTexture(gl.TEXTURE_2D, quelle.textur);
    gl.uniform1i(programm.o.uBild, EINHEIT.schein1);
  }

  /** `a` weichzeichnen: waagerecht nach `b`, senkrecht zurück nach `a`; der Ausschnitt ist `w` × `h`. */
  function weichzeichne(a, b, w, h) {
    const p = bau.programme().weich;
    filtere(p, a, b, w, h);
    gl.uniform2f(p.o.uInv, 1 / a.b, 1 / a.h);
    gl.uniform2f(p.o.uMaxUv, (w - 0.5) / a.b, (h - 0.5) / a.h);
    gl.uniform2f(p.o.uRichtung, 1, 0);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    filtere(p, b, a, w, h);
    gl.uniform2f(p.o.uInv, 1 / a.b, 1 / a.h);
    gl.uniform2f(p.o.uMaxUv, (w - 0.5) / a.b, (h - 0.5) / a.h);
    gl.uniform2f(p.o.uRichtung, 0, 1);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  }

  const buehne = {
    /**
     * Baut Programme und Puffer im Hintergrund (ein Schritt je Ruf, ohne zu warten). `true`, wenn nichts mehr zu tun
     * ist — bereit oder gescheitert.
     */
    vorbereiten() {
      if (verworfen || gl.isContextLost()) return false;
      const z = bau.schritt();
      if (z === 'fehler') return true;
      if (z !== 'bereit') return false;
      steht();
      return true;
    },

    /** Stehen Programme und Puffer? (Fragt nur, baut nichts.) */
    bereit() {
      return !verworfen && bau.zustand() === 'bereit' && Boolean(ziele) && Boolean(vao);
    },

    /**
     * Beginnt ein Bild: Der scharfe Puffer ist gebunden und im Ausschnitt geleert, gemischt wird additiv, Tiefe und
     * Rückseiten sind aus, das leere VAO der Bühne ist gebunden. `pufferPx` ist der Ausschnitt der Qualitätsstufe in
     * Gerätepixeln zur Größe des Canvas. Gibt die Maße zurück — `bw`, `bh` der Ausschnitt des scharfen Puffers, `wq`,
     * `hq` der des weichen, `kuerzung` (falls der Browser den Puffer der Seite verkleinert hat) und `skala` (1 mit
     * Halbfloat, 0,25 mit RGBA8: mit ihr malen die Teilchen) — oder `null`, wenn nichts gezeichnet werden kann.
     */
    beginne(pufferPx) {
      if (verworfen || gl.isContextLost() || !steht()) return null;
      const vb = ziele.b;
      const vh = ziele.h;
      const kuerzung = canvas && canvas.width > 0 ? vb / canvas.width : 1;
      const bw = klemme(Math.round(zahl(pufferPx?.[0], vb) * kuerzung), 1, vb);
      const bh = klemme(Math.round(zahl(pufferPx?.[1], vh) * kuerzung), 1, vh);
      lauf = {
        vb, vh, bw, bh,
        wq: Math.max(1, Math.ceil(bw / 4)), hq: Math.max(1, Math.ceil(bh / 4)),
        wa: Math.max(1, Math.ceil(bw / 8)), ha: Math.max(1, Math.ceil(bh / 8)),
        kuerzung, skala: ziele.hdr ? 1 : 0.25,
      };
      vorVao = gl.getParameter(gl.VERTEX_ARRAY_BINDING);
      gl.bindVertexArray(vao);
      gl.bindFramebuffer(gl.FRAMEBUFFER, ziele.voll.fbo);
      gl.viewport(0, 0, bw, bh);
      gl.enable(gl.SCISSOR_TEST);
      gl.scissor(0, 0, bw, bh);
      gl.disable(gl.DEPTH_TEST);
      gl.disable(gl.CULL_FACE);
      gl.colorMask(true, true, true, true);
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT);
      gl.enable(gl.BLEND);
      gl.blendEquation(gl.FUNC_ADD);
      gl.blendFunc(gl.ONE, gl.ONE);
      return lauf;
    },

    /** Wechselt in den weichen Puffer (ein Viertel der Kantenlänge), im Ausschnitt geleert; gemischt wird weiter additiv. */
    weich() {
      if (!lauf) return null;
      gl.bindFramebuffer(gl.FRAMEBUFFER, ziele.weich.fbo);
      gl.viewport(0, 0, lauf.wq, lauf.hq);
      gl.scissor(0, 0, lauf.wq, lauf.hq);
      gl.clear(gl.COLOR_BUFFER_BIT);
      return lauf;
    },

    /**
     * Schließt das Bild: Schein rechnen und alles in den Puffer der Seite abbilden. `grund` ist die Displayfarbe (linear),
     * `tiefe` ein Hauch Licht in der Bildmitte (linear), `hell` das helle Erscheinungsbild. Mit `probe` geht das Abbild in
     * einen eigenen Bildpunkt statt in den Puffer der Seite (Vorwärmen).
     */
    schliesse({ grund, tiefe, hell = false, schein = hell ? SCHEIN_HELL : SCHEIN, probe = false } = {}) {
      if (!lauf) return false;
      const { vb, vh, bw, bh, wq, hq, wa, ha, skala } = lauf;
      const pr = bau.programme();
      gl.disable(gl.BLEND);
      // Der enge Schein: der scharfe Puffer auf ein Viertel, weichgezeichnet.
      const runter = pr.runter;
      filtere(runter, ziele.voll, ziele.sA, wq, hq);
      gl.uniform2f(runter.o.uQuelleInv, 1 / vb, 1 / vh);
      gl.uniform1f(runter.o.uFaktor, 4);
      gl.uniform1f(runter.o.uVersatz, 1);
      gl.uniform2f(runter.o.uMaxUv, (bw - 0.5) / vb, (bh - 0.5) / vh);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      weichzeichne(ziele.sA, ziele.sB, wq, hq);
      // Der weite Schein: der enge auf die Hälfte, noch einmal weichgezeichnet.
      filtere(runter, ziele.sA, ziele.tA, wa, ha);
      gl.uniform2f(runter.o.uQuelleInv, 1 / ziele.sA.b, 1 / ziele.sA.h);
      gl.uniform1f(runter.o.uFaktor, 2);
      gl.uniform1f(runter.o.uVersatz, 0.5);
      gl.uniform2f(runter.o.uMaxUv, (wq - 0.5) / ziele.sA.b, (hq - 0.5) / ziele.sA.h);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      weichzeichne(ziele.tA, ziele.tB, wa, ha);

      // Das Abbild über die ganze Bühne.
      gl.disable(gl.SCISSOR_TEST);
      gl.bindFramebuffer(gl.FRAMEBUFFER, probe ? ziele.sB.fbo : null);
      gl.viewport(0, 0, probe ? 1 : vb, probe ? 1 : vh);
      const ab = pr.abbild;
      const o = ab.o;
      gl.useProgram(ab.p);
      const lege = (einheit, ziel, ort) => {
        gl.activeTexture(gl.TEXTURE0 + einheit);
        gl.bindTexture(gl.TEXTURE_2D, ziel.textur);
        gl.uniform1i(ort, einheit);
      };
      lege(EINHEIT.voll, ziele.voll, o.uVoll);
      lege(EINHEIT.weich, ziele.weich, o.uWeich);
      lege(EINHEIT.schein1, ziele.sA, o.uSchein1);
      lege(EINHEIT.schein2, ziele.tA, o.uSchein2);
      gl.uniform2f(o.uZiel, vb, vh);
      gl.uniform4f(o.uUvVoll, bw / vb, bh / vh, (bw - 0.5) / vb, (bh - 0.5) / vh);
      gl.uniform4f(o.uUvWeich, wq / ziele.weich.b, hq / ziele.weich.h, (wq - 0.5) / ziele.weich.b, (hq - 0.5) / ziele.weich.h);
      gl.uniform4f(o.uUvSchein1, bw / (4 * ziele.sA.b), bh / (4 * ziele.sA.h), (wq - 0.5) / ziele.sA.b, (hq - 0.5) / ziele.sA.h);
      gl.uniform4f(o.uUvSchein2, bw / (8 * ziele.tA.b), bh / (8 * ziele.tA.h), (wa - 0.5) / ziele.tA.b, (ha - 0.5) / ziele.tA.h);
      const g = farbe3(grund, [0, 0, 0]);
      const tf = farbe3(tiefe, [0, 0, 0]);
      gl.uniform3f(o.uGrund, g[0], g[1], g[2]);
      gl.uniform3f(o.uTiefe, tf[0], tf[1], tf[2]);
      gl.uniform2f(o.uSchein, zahl(schein?.[0], SCHEIN[0]), zahl(schein?.[1], SCHEIN[1]));
      gl.uniform1f(o.uSkala, 1 / skala);
      gl.uniform1f(o.uHell, hell ? 1 : 0);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      for (const einheit of [EINHEIT.schein2, EINHEIT.schein1, EINHEIT.weich, EINHEIT.voll]) {
        gl.activeTexture(gl.TEXTURE0 + einheit);
        gl.bindTexture(gl.TEXTURE_2D, null);
      }
      gl.activeTexture(gl.TEXTURE0);
      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      gl.bindVertexArray(vorVao);
      lauf = null;
      vorVao = null;
      return true;
    },

    /**
     * Leert den Puffer der Seite in der Displayfarbe (sRGB `[r, g, b]`, im hellen Erscheinungsbild gewandelt), wenn eine
     * Ansicht nichts zeichnen kann: Das letzte Bild des vorigen Stils darf nicht unter ihrer Meldung stehen bleiben.
     */
    leere(grundSrgb, hell = false) {
      if (gl.isContextLost()) return;
      const dunkel = farbe3(grundSrgb, [0, 0, 0]);
      const g = hell ? hellFarbe(dunkel) : dunkel;
      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      gl.disable(gl.SCISSOR_TEST);
      gl.viewport(0, 0, gl.drawingBufferWidth, gl.drawingBufferHeight);
      gl.colorMask(true, true, true, true);
      gl.clearColor(g[0], g[1], g[2], 1);
      gl.clear(gl.COLOR_BUFFER_BIT);
    },

    /** Wurde die Bühne schon vorgewärmt? Die Ansichten wärmen ihre Programme mit dem ersten Probebild selbst. */
    gewaermt() { return gewaermt; },
    merkeGewaermt() { gewaermt = true; },

    /** Zustand der Programme, Fehlersatz, ob die Puffer Gleitkomma sind. */
    info() {
      return {
        zustand: zielFehler ? 'fehler' : bau.zustand(),
        fehler: zielFehler || bau.fehler(),
        hdr: Boolean(ziele?.hdr),
      };
    },

    /** Gibt alles frei; danach tut die Bühne nichts mehr (der Kontext gehört dem Zeichner der Seite). */
    verwerfen() {
      if (verworfen) return;
      verworfen = true;
      if (canvas && typeof canvas.removeEventListener === 'function') canvas.removeEventListener('webglcontextlost', vergiss);
      bau.verwerfen();
      if (!gl.isContextLost() && vao) gl.deleteVertexArray(vao);
      loescheZiele();
      vao = null;
      lauf = null;
      BUEHNEN.delete(gl);
    },
  };
  return buehne;
}
