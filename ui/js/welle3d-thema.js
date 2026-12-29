/**
 * Das helle Erscheinungsbild der Bühne (3D-Ansicht eines Decks).
 *
 * Im hellen Thema steht sie auf hellem Grund — mit einer Rechnung an allen Orten: Gerechnet und gezeichnet wird weiter
 * wie für das dunkle Display (dunkel heißt leise, hell heißt laut), und erst am Ende kehrt `hellFarbe` die Helligkeit
 * jedes Bildpunkts um; der Farbton bleibt. Schwarz wird Papier, eine kräftige Farbe bleibt sie selbst, Weiß wird Tinte —
 * aus Licht auf Schwarz wird Farbe auf Papier, und keine Zeichenfolge und kein Shader eines Stils muss zwei Fassungen
 * kennen.
 */

/**
 * Eine Farbe `[r, g, b]` (0 … 1, sRGB) für das helle Erscheinungsbild: Helligkeit im HSL-Sinn umgekehrt (L wird 1 − L),
 * Farbton und Buntheit bleiben — jeder Kanal rückt um 1 − (größter + kleinster Kanal).
 *
 * @param {number[]} c
 * @returns {number[]}
 */
export function hellFarbe(c) {
  const oben = Math.max(c[0], c[1], c[2]);
  const unten = Math.min(c[0], c[1], c[2]);
  const v = 1 - oben - unten;
  const k = (x) => Math.min(1, Math.max(0, x + v));
  return [k(c[0]), k(c[1]), k(c[2])];
}

/** `#rgb` oder `#rrggbb` für das helle Erscheinungsbild (`hellFarbe`); was keine solche Farbe ist, bleibt, wie es ist. */
export function hellHex(hex) {
  let h = String(hex ?? '').trim().replace('#', '');
  if (h.length === 3) h = h.split('').map((z) => z + z).join('');
  if (!/^[0-9a-f]{6}$/i.test(h)) return hex;
  const n = Number.parseInt(h, 16);
  const c = hellFarbe([((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255]);
  return '#' + c.map((x) => Math.round(x * 255).toString(16).padStart(2, '0')).join('');
}

/** Dieselbe Rechnung für die Grafikkarte (reines ASCII). */
export const HELL_GLSL = `
// Helles Erscheinungsbild: die Helligkeit kehrt um, der Farbton bleibt (Schwarz wird Papier, Weiss wird Tinte).
vec3 hellFarbe(vec3 c) {
  float oben = max(c.r, max(c.g, c.b));
  float unten = min(c.r, min(c.g, c.b));
  return clamp(c + (1.0 - oben - unten), 0.0, 1.0);
}
`;

const WANDLER_VS = `#version 300 es
// Ein Dreieck ueber den ganzen Puffer.
void main() {
  vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2)) * 2.0 - 1.0;
  gl_Position = vec4(p, 0.0, 1.0);
}
`;

const WANDLER_FS = `#version 300 es
// Der aufgeloeste Ausschnitt, auf die ganze Buehne gezogen und fuer das helle Erscheinungsbild gewandelt.
precision highp float;
uniform sampler2D uBild;
uniform vec2 uZiel;
uniform vec2 uAusschnitt;
uniform vec2 uMaxUv;
out vec4 farbe;
${HELL_GLSL}
void main() {
  vec2 uv = min(gl_FragCoord.xy / uZiel * uAusschnitt, uMaxUv);
  farbe = vec4(hellFarbe(texture(uBild, uv).rgb), 1.0);
}
`;

/** Die zwei Shadertexte des Wandlers (für den Test der Zeichen und der Versionszeile). */
export const WANDLER_SHADER = Object.freeze({ vertex: WANDLER_VS, fragment: WANDLER_FS });

/**
 * Der Hellwandler eines Kontexts: eine Textur in der Größe des Puffers der Seite, ein Programm, ein leeres VAO — alles
 * erst beim ersten Gebrauch. Im dunklen Erscheinungsbild ruft ihn niemand, und es entsteht nichts.
 *
 * @param {WebGL2RenderingContext} gl
 * @param {number} format das Format des festen Zeichenpuffers (`gl.RGB8` oder `gl.RGBA8`): Eine mehrfach abgetastete
 *   Quelle löst `blitFramebuffer` nur in ein Ziel desselben Formats auf (OpenGL ES 3.0, 4.3.3).
 * @param {number} [einheit] die Textureinheit, die er während des Wandelns belegt (danach wieder frei)
 */
export function erzeugeHellwandler(gl, format, einheit = 8) {
  let programm = null;
  let orte = null;
  let vao = null;
  let textur = null;
  let fbo = null;
  let tb = 0;
  let th = 0;
  let gescheitert = false;

  function baue() {
    if (programm) return true;
    if (gescheitert) return false;
    const vs = gl.createShader(gl.VERTEX_SHADER);
    const fs = gl.createShader(gl.FRAGMENT_SHADER);
    const p = gl.createProgram();
    if (!vs || !fs || !p) return false;
    gl.shaderSource(vs, WANDLER_VS);
    gl.compileShader(vs);
    gl.shaderSource(fs, WANDLER_FS);
    gl.compileShader(fs);
    gl.attachShader(p, vs);
    gl.attachShader(p, fs);
    gl.linkProgram(p);
    const ok = Boolean(gl.getProgramParameter(p, gl.LINK_STATUS));
    gl.detachShader(p, vs);
    gl.detachShader(p, fs);
    gl.deleteShader(vs);
    gl.deleteShader(fs);
    if (!ok) {
      gl.deleteProgram(p);
      // Ein verlorener Kontext ist kein Urteil über den Shader: Dann baut der nächste Versuch neu.
      gescheitert = !gl.isContextLost();
      return false;
    }
    programm = p;
    orte = {
      bild: gl.getUniformLocation(p, 'uBild'),
      ziel: gl.getUniformLocation(p, 'uZiel'),
      ausschnitt: gl.getUniformLocation(p, 'uAusschnitt'),
      maxUv: gl.getUniformLocation(p, 'uMaxUv'),
    };
    vao = gl.createVertexArray();
    return Boolean(vao);
  }

  function loesche() {
    if (!gl.isContextLost()) {
      if (fbo) gl.deleteFramebuffer(fbo);
      if (textur) gl.deleteTexture(textur);
    }
    fbo = null;
    textur = null;
    tb = 0;
    th = 0;
  }

  function legeAn(b, h) {
    if (textur && tb === b && th === h) return true;
    loesche();
    gl.getError();
    const t = gl.createTexture();
    const f = gl.createFramebuffer();
    if (!t || !f) return false;
    gl.activeTexture(gl.TEXTURE0 + einheit);
    gl.bindTexture(gl.TEXTURE_2D, t);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.texStorage2D(gl.TEXTURE_2D, 1, format, b, h);
    gl.bindTexture(gl.TEXTURE_2D, null);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindFramebuffer(gl.FRAMEBUFFER, f);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, t, 0);
    const ok = gl.checkFramebufferStatus(gl.FRAMEBUFFER) === gl.FRAMEBUFFER_COMPLETE && gl.getError() === gl.NO_ERROR;
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    if (!ok) {
      gl.deleteFramebuffer(f);
      gl.deleteTexture(t);
      return false;
    }
    textur = t;
    fbo = f;
    tb = b;
    th = h;
    return true;
  }

  return {
    /**
     * Löst den Ausschnitt `bw` × `bh` des Ziels `quelle` auf (gleiches Rechteck) und zeichnet ihn gewandelt in den Puffer
     * der Seite (`vb` × `vh`). Die Schere muss aus sein.
     */
    wandle(quelle, bw, bh, vb, vh) {
      if (!quelle || gl.isContextLost() || !baue() || !legeAn(vb, vh)) return false;
      gl.bindFramebuffer(gl.READ_FRAMEBUFFER, quelle);
      gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, fbo);
      gl.blitFramebuffer(0, 0, bw, bh, 0, 0, bw, bh, gl.COLOR_BUFFER_BIT, gl.NEAREST);
      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      gl.viewport(0, 0, vb, vh);
      gl.disable(gl.DEPTH_TEST);
      gl.disable(gl.BLEND);
      gl.disable(gl.CULL_FACE);
      const vorVao = gl.getParameter(gl.VERTEX_ARRAY_BINDING);
      gl.bindVertexArray(vao);
      gl.useProgram(programm);
      gl.activeTexture(gl.TEXTURE0 + einheit);
      gl.bindTexture(gl.TEXTURE_2D, textur);
      gl.uniform1i(orte.bild, einheit);
      gl.uniform2f(orte.ziel, vb, vh);
      gl.uniform2f(orte.ausschnitt, bw / tb, bh / th);
      gl.uniform2f(orte.maxUv, (bw - 0.5) / tb, (bh - 0.5) / th);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      gl.bindTexture(gl.TEXTURE_2D, null);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindVertexArray(vorVao);
      return true;
    },

    /** Der Kontext ist verloren: Alle Griffe sind mit ihm gegangen; gebaut wird beim nächsten Gebrauch neu. */
    vergiss() {
      programm = null;
      orte = null;
      vao = null;
      textur = null;
      fbo = null;
      tb = 0;
      th = 0;
      gescheitert = false;
    },

    /** Gibt alles frei (solange der Kontext lebt). */
    verwerfen() {
      if (!gl.isContextLost()) {
        if (programm) gl.deleteProgram(programm);
        if (vao) gl.deleteVertexArray(vao);
      }
      loesche();
      programm = null;
      orte = null;
      vao = null;
    },
  };
}
