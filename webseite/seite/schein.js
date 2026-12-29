// Der Schein über null weht, kippt mit der Maus und dreht sich auf einen Druck um. Ein Gitter biegt sich wie Papier, das Licht folgt der
// Neigung, der Folienstreifen schillert nach dem Winkel, die Neonröhre leuchtet aus sich selbst.
const VERTEX = `#version 300 es
precision highp float;
in vec2 ort; out vec2 uv; out vec3 lage, senkrecht; uniform float zeit, seite, zug, passt; uniform vec2 neigung;
// Eine lange Welle läuft durch, eine kurze antwortet; links ruhiger, als hielte ihn jemand.
float hoch(vec2 p) { float halt = mix(0.30, 1.0, smoothstep(0.0, 0.8, p.x)); return halt * (0.080 * sin(p.x * 5.2 - zeit * 1.45 + p.y * 1.3) + 0.024 * sin(p.x * 10.5 + p.y * 3.6 - zeit * 2.2) + zug * 0.06 * sin(p.x * 13.0 - zeit * 7.0)); }
void main() {
  vec2 p = ort * 0.5 + 0.5; uv = vec2(p.x, 1.0 - p.y); float e = 0.004, h = hoch(p);
  vec3 q = vec3(ort.x, ort.y * 0.46341, h), dx = vec3(2.0 * e, 0.0, hoch(p + vec2(e, 0.0)) - h), dy = vec3(0.0, 2.0 * e * 0.46341, hoch(p + vec2(0.0, e)) - h), n = normalize(cross(dx, dy));
  float a = neigung.x, b = neigung.y; mat3 r = mat3(1.0, 0.0, 0.0, 0.0, cos(b), sin(b), 0.0, -sin(b), cos(b)) * mat3(cos(a), 0.0, -sin(a), 0.0, 1.0, 0.0, sin(a), 0.0, cos(a));
  q = r * q; senkrecht = r * n; lage = q; float w = 3.6 - q.z; gl_Position = vec4(q.x * 3.6 * passt, q.y * 3.6 * passt * seite, (q.z - 0.2) * 0.4, w);
}`;
const FARBE = `#version 300 es
precision highp float;
in vec2 uv; in vec3 lage, senkrecht; out vec4 farbe; uniform sampler2D vorn, hinten; uniform float zeit, neon, blick;
vec3 bunt(float t) { return 0.62 + 0.38 * cos(6.28318 * (t + vec3(0.0, 0.33, 0.67))); }
void main() {
  vec3 n = normalize(senkrecht) * (gl_FrontFacing ? 1.0 : -1.0), licht = normalize(vec3(-0.45, 0.65, 1.15)), auge = normalize(vec3(0.0, 0.0, 3.6) - lage), halb = normalize(licht + auge);
  vec2 p = uv * vec2(1640.0, 760.0), rand = abs(p - vec2(820.0, 380.0)) - vec2(804.0, 364.0); float weg = length(max(rand, 0.0)) - 16.0, deckt = 1.0 - smoothstep(-0.7, 0.7, weg);
  float hell = 0.44 + 0.70 * max(dot(n, licht), 0.0), glanz = pow(max(dot(n, halb), 0.0), 60.0); vec3 c;
  if (gl_FrontFacing) {
    vec3 t = texture(vorn, uv, -0.5).rgb; c = t * hell + glanz * 0.10;
    // Folie: Farbe nach Winkel und Höhe, die Zeichen darin bleiben weiß
    if (p.x > 1058.0 && p.x < 1108.0) { float g = dot(n, vec3(0.8, 0.5, 0.2)) * 3.2 + uv.y * 1.7 + zeit * 0.02; vec3 s = bunt(g) * (0.72 + 0.5 * pow(max(sin(g * 9.0 + uv.x * 60.0), 0.0), 3.0)); c = mix(s * (0.72 + 0.5 * hell), vec3(1.0), smoothstep(0.86, 0.98, min(t.r, min(t.g, t.b))) * 0.9) + pow(max(dot(n, halb), 0.0), 26.0) * 0.5; }
    // Die Röhre streicht die Null durch: Schein auf dem Papier, heller Rand, Glas, glühender Kern
    vec2 a = vec2(92.0, 640.0), ab = vec2(452.0, 116.0) - a; float d = length(p - a - clamp(dot(p - a, ab) / dot(ab, ab), 0.0, 1.0) * ab);
    c += vec3(1.0, 0.10, 0.18) * neon * (0.62 * exp(-d * d / 1500.0) + 0.16 * exp(-d / 70.0)); c = mix(c, vec3(0.95, 0.92, 0.87) * hell, smoothstep(16.0, 14.5, d));
    c = mix(c, mix(vec3(0.40, 0.08, 0.12), vec3(1.0, 0.18, 0.28), neon), smoothstep(10.8, 9.4, d)); c = mix(c, mix(vec3(0.46, 0.14, 0.18), vec3(1.0, 0.90, 0.91), neon), smoothstep(4.6, 2.2, d));
    c += vec3(0.05, 0.75, 0.85) * smoothstep(0.25, 0.55, t.b - t.r) * step(0.70, uv.x) * smoothstep(0.50, 0.30, uv.y) * blick;
  } else c = texture(hinten, vec2(1.0 - uv.x, uv.y), -0.4).rgb * hell + glanz * 0.10;
  farbe = vec4(min(c, 1.0) * deckt, deckt);
}`;

/** Belebt `platz` (darin liegt schon das stehende Bild). `da()` sagt, ob gezeichnet werden soll. Gibt `null`, wo es nicht geht; dann bleibt das Bild. */
export async function belebe(platz, vornBild, hintenBild) {
  const leinwand = document.createElement('canvas'), gl = leinwand.getContext('webgl2', { alpha: true, antialias: true, premultipliedAlpha: true }); if (!gl) return null;
  const bilder = await Promise.all([vornBild, hintenBild].map(async (a) => { const b = new Image(); b.src = a; await b.decode(); return b; }));
  const p = gl.createProgram(), bau = (art, text) => { const s = gl.createShader(art); gl.shaderSource(s, text); gl.compileShader(s); gl.attachShader(p, s); };
  bau(gl.VERTEX_SHADER, VERTEX); bau(gl.FRAGMENT_SHADER, FARBE); gl.linkProgram(p); if (!gl.getProgramParameter(p, gl.LINK_STATUS)) return null; gl.useProgram(p);
  const u = Object.fromEntries(['zeit', 'seite', 'neigung', 'zug', 'passt', 'neon', 'blick', 'vorn', 'hinten'].map((n) => [n, gl.getUniformLocation(p, n)])), scharf = gl.getExtension('EXT_texture_filter_anisotropic');
  bilder.forEach((b, i) => { gl.activeTexture(gl.TEXTURE0 + i); gl.bindTexture(gl.TEXTURE_2D, gl.createTexture()); gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGB, gl.RGB, gl.UNSIGNED_BYTE, b); gl.generateMipmap(gl.TEXTURE_2D); gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR); for (const w of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) gl.texParameteri(gl.TEXTURE_2D, w, gl.CLAMP_TO_EDGE); if (scharf) gl.texParameterf(gl.TEXTURE_2D, scharf.TEXTURE_MAX_ANISOTROPY_EXT, 8); });
  gl.uniform1i(u.vorn, 0); gl.uniform1i(u.hinten, 1); gl.uniform1f(u.passt, 1 / 1.12);
  const NX = 90, NY = 30, punkte = [], ecken = []; for (let y = 0; y <= NY; y += 1) for (let x = 0; x <= NX; x += 1) punkte.push(x / NX * 2 - 1, y / NY * 2 - 1);
  for (let y = 0; y < NY; y += 1) for (let x = 0; x < NX; x += 1) { const i = y * (NX + 1) + x; ecken.push(i, i + 1, i + NX + 1, i + 1, i + NX + 2, i + NX + 1); }
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer()); gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(punkte), gl.STATIC_DRAW); gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, gl.createBuffer()); gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, new Uint16Array(ecken), gl.STATIC_DRAW);
  const o = gl.getAttribLocation(p, 'ort'); gl.enableVertexAttribArray(o); gl.vertexAttribPointer(o, 2, gl.FLOAT, false, 0, 0); gl.enable(gl.DEPTH_TEST); gl.enable(gl.BLEND); gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);

  let da = false, an = 0, zx = 0, zy = 0, nx = 0, ny = 0, zug = 0, dreh = 0, ziel = 0, seit = 0, vor = 0;
  // Die Röhre geht flackernd an und zuckt danach selten einmal.
  const neon = (s) => { if (s < 0.4) return 0; if (s < 1.6) return [0.9, 0.05, 0.8, 0, 0, 1, 0.1, 0.9, 0.95, 0.2, 1, 1][Math.floor((s - 0.4) * 10)] ?? 1; const z = s % 9; return z > 8.55 && z < 8.63 ? 0.25 : z > 8.72 && z < 8.76 ? 0.5 : 1; };
  const male = (ms) => {
    an = 0; if (!da) return;
    const s = ms / 1000, dt = Math.min(0.05, s - vor); seit += dt; vor = s;
    const d = Math.min(devicePixelRatio, 2), w = Math.round(leinwand.clientWidth * d), h = Math.round(leinwand.clientHeight * d); if (leinwand.width !== w || leinwand.height !== h) { leinwand.width = w; leinwand.height = h; } gl.viewport(0, 0, w, h);
    nx += (zx * 0.40 + 0.09 * Math.sin(seit * 0.42) - nx) * Math.min(1, dt * 4); ny += (zy * 0.24 - 0.07 + 0.05 * Math.sin(seit * 0.31) - ny) * Math.min(1, dt * 4); dreh += (ziel - dreh) * Math.min(1, dt * 4.2); zug *= Math.exp(-dt * 1.5);
    gl.uniform1f(u.seite, w / h); gl.uniform1f(u.zeit, seit); gl.uniform2f(u.neigung, nx + dreh, ny); gl.uniform1f(u.zug, zug); gl.uniform1f(u.neon, neon(seit)); gl.uniform1f(u.blick, 0.30 + 0.22 * Math.sin(seit * 1.7));
    gl.clearColor(0, 0, 0, 0); gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT); gl.drawElements(gl.TRIANGLES, ecken.length, gl.UNSIGNED_SHORT, 0);
    if (!leinwand.dataset.da) leinwand.dataset.da = 'true'; an = requestAnimationFrame(male);
  };
  platz.addEventListener('pointermove', (e) => { const r = platz.getBoundingClientRect(); zx = (e.clientX - r.left) / r.width * 2 - 1; zy = (e.clientY - r.top) / r.height * 2 - 1; zug = Math.min(1, zug + 0.03); }); platz.addEventListener('pointerleave', () => { zx = 0; zy = 0; });
  platz.append(leinwand);
  return { laufe(wie) { da = wie; if (da && !an) { vor = performance.now() / 1000; an = requestAnimationFrame(male); } }, drehe() { ziel += Math.PI; zug = 1; } };
}
