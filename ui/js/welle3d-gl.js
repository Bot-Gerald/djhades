/**
 * Der WebGL-2-Zeichner der 3D-Ansicht eines Decks.
 *
 * Eine Landschaft aus dem Spektral-Atlas des ganzen Tracks in einem festen Kasten: Zeit nach rechts, Frequenz in die Tiefe
 * (Bass hinten), Pegel nach oben. Fünf Programme für die Stile „Fläche“ und „Linien“, eine feste Zeichenfolge je Bild,
 * alle Ecken aus `gl_VertexID` und `gl_InstanceID` — kein Eckpuffer, kein Attribut, nur ein leeres VAO.
 */

import { erzeugeHellwandler } from './welle3d-thema.js';

/** Spalten je Atlasebene: die Mindestgarantie von WebGL 2 für `MAX_TEXTURE_SIZE`. */
const EBENE_SPALTEN = 2048;
/** Frequenzzeilen je Spalte (Breite einer Atlaszeile). */
const ZEILEN = 128;
/** Mehr Ebenen nimmt der Atlas nie, auch wenn die GPU mehr kann: 256 · 256 KiB = 64 MiB. */
const EBENEN_GRENZE = 256;
/** Sicherungen gegen einen verirrten Plan: so viele Gitterpunkte und Grate zeichnet ein Bild höchstens. */
const PUNKTE_MAX = 8192;
const GRATE_MAX = 2048;
/** „Liegt nicht in der Sicht“ für Zeiten im Shader: weit weg, aber für float noch genau genug. */
const FERN = -1e6;
/** Spätestens hier ist im Shader „gewiss“ zu Ende — statt unendlich, das GLSL nicht verlässlich vergleicht. */
const GEWISS_IMMER = 1e9;

const OHNE_WEBGL2 = 'Diese Ansicht braucht WebGL 2 — dieses Fenster bietet es nicht. Die Zeitachse funktioniert.';

/** So viele Proben nimmt der feste Puffer höchstens (mehr kann nicht jede iGPU, und mehr sieht man nicht). */
const PROBEN_WUNSCH = 4;

/** Stil „Puls“: Zahlen je Schritt (sechs Quellen zu vier Werten) und höchstens so viele Schritte je Bild. */
const PULS_QUELLWERTE = 24;
const PULS_SCHRITTE_GRENZE = 16;

// `antialias: false`: Die Kantenglättung macht der feste Puffer selbst (oben). `depth` bleibt für den Rückweg ohne
// festen Puffer.
const KONTEXT_MERKMALE = Object.freeze({
  alpha: false,
  depth: true,
  stencil: false,
  antialias: false,
  premultipliedAlpha: true,
  preserveDrawingBuffer: false,
  powerPreference: 'default',
  failIfMajorPerformanceCaveat: false,
});

// ── Shader ────────────────────────────────────────────────────────────────────────────────────────────────────────
// Jeder Text beginnt ohne Leerzeile mit der Versionszeile; zusammengesetzt wird nur mit `+`. Die Kommentare in den
// Shadern sind reines ASCII: Der Shader-Prüfer von WebGL lässt im Quelltext keine anderen Zeichen zu.

/** Gemeinsamer Kopf der Vertexshader: Zugriff auf den Atlas, Höhe in dB, Geomorphing zwischen zwei Stufen. */
const ATLAS = `#version 300 es
precision highp float;
precision highp int;
precision highp sampler2DArray;

uniform highp sampler2DArray uAtlas;  // R8: x = Frequenzzeile 0..127, y = Spalte & 2047, Ebene = Offset + (Spalte >> 11)
uniform int uOffset[4];               // erste Ebene der Stufen 0..3
uniform int uSpalten[4];              // Spalten der Stufen 0..3 im Track
uniform float uBodenByte;             // (boden + 96) / 96 * 255
uniform int uStufe;                   // Stufe der Flaeche
uniform float uMorph;                 // 0..1 Richtung Stufe + 1
const int ZEILEN = 128;

// Byte 0..255 einer Zelle; 0 heisst fehlt (auch ausserhalb des Tracks).
float roh(int k, int c, int z) {
  if (c < 0 || c >= uSpalten[k]) return 0.0;
  int zeile = clamp(z, 0, ZEILEN - 1);
  return texelFetch(uAtlas, ivec3(zeile, c & 2047, uOffset[k] + (c >> 11)), 0).r * 255.0;
}

// Hoehe 0..1, linear in dB zwischen Boden und 0 dBFS.
float hoeheAus(float b) {
  return clamp((b - uBodenByte) / (255.0 - uBodenByte), 0.0, 1.0);
}

// Wert an Gitterspalte c der Flaechenstufe; bei uMorph = 1 deckungsgleich mit der naechsten Stufe.
// Kind 2m liegt drei Viertel zwischen Eltern m-1 und m, Kind 2m+1 ein Viertel zwischen m und m+1.
float wertMorph(int c, int z) {
  float fein = roh(uStufe, c, z);
  if (uMorph <= 0.0 || fein < 0.5) return fein;
  int k1 = min(uStufe + 1, 3);
  int m = c >> 1;
  bool gerade = (c & 1) == 0;
  int ea = gerade ? m - 1 : m;
  int eb = gerade ? m : m + 1;
  float w = gerade ? 0.75 : 0.25;
  int letzte = uSpalten[k1] - 1;
  float ga = roh(k1, clamp(ea, 0, letzte), z);
  float gb = roh(k1, clamp(eb, 0, letzte), z);
  if (ga < 0.5 || gb < 0.5) return fein;
  return mix(fein, mix(ga, gb, w), uMorph);
}

float hBei(int c, int z) {
  float b = wertMorph(c, z);
  return b < 0.5 ? 0.0 : hoeheAus(b);
}
`;

/**
 * Derselbe Kopf für die zwei geglätteten Stile (Landschaft, Welle): Ihr Atlas hat zwei Kanäle (RG8), `uKanal` wählt einen
 * — (1, 0) die Landschaft, (0, 1) die Welle.
 */
const ATLAS_GLATT = genauEinmal(genauEinmal(genauEinmal(ATLAS,
  'uAtlas;  // R8:', 'uAtlas;  // RG8:'),
  'uniform int uOffset[4];', 'uniform vec2 uKanal;                  // (1, 0) Kanal R, (0, 1) Kanal G\nuniform int uOffset[4];'),
  'return texelFetch(uAtlas, ivec3(zeile, c & 2047, uOffset[k] + (c >> 11)), 0).r * 255.0;',
  'return dot(texelFetch(uAtlas, ivec3(zeile, c & 2047, uOffset[k] + (c >> 11)), 0).rg, uKanal) * 255.0;');

/** Landschaft, Vertexshader-Rumpf: Streifen je Zeilenpaar, an den Kastenkanten auf die Kante gemischt. */
const LANDSCHAFT_VS_RUMPF = `
uniform mat4 uMvp;
uniform vec3 uKasten;        // L, H, T
uniform int uBasis;          // erste Gitterspalte (Stufe uStufe, absolut, >= 0)
uniform float uBasisRelS;    // Mitte(uBasis) minus Sichtanfang, Sekunden
uniform float uSpalteS;      // Sekunden je Gitterspalte
uniform float uSpanneS;      // Kastenbreite in Sekunden

out float vRelS;
out float vHoehe;
out float vZeile;
out float vFehlt;
out vec3 vNormale;
out vec3 vWelt;

void main() {
  int i = gl_VertexID >> 1;                   // Gitterspalte im Streifen
  int z = gl_InstanceID + (gl_VertexID & 1);  // Zeile 0..127; Streifen zwischen z und z + 1
  int c = uBasis + i;
  float rel = uBasisRelS + float(i) * uSpalteS;
  float b = wertMorph(c, z);
  float fehlt = b < 0.5 ? 1.0 : 0.0;
  float h = fehlt > 0.5 ? 0.0 : hoeheAus(b);
  if (rel < 0.0) {                            // linke Kastenkante: auf die Kante mischen
    float bn = wertMorph(c + 1, z);
    h = mix(h, bn < 0.5 ? 0.0 : hoeheAus(bn), clamp(-rel / uSpalteS, 0.0, 1.0));
    fehlt = max(fehlt, bn < 0.5 ? 1.0 : 0.0);
    rel = 0.0;
  } else if (rel > uSpanneS) {                // rechte Kastenkante
    float bv = wertMorph(c - 1, z);
    h = mix(h, bv < 0.5 ? 0.0 : hoeheAus(bv), clamp((rel - uSpanneS) / uSpalteS, 0.0, 1.0));
    fehlt = max(fehlt, bv < 0.5 ? 1.0 : 0.0);
    rel = uSpanneS;
  }
  float dx = uKasten.x * uSpalteS / uSpanneS;
  float dz = uKasten.z / float(ZEILEN);
  float gx = (hBei(c + 1, z) - hBei(c - 1, z)) * uKasten.y / (2.0 * dx);
  float gz = (hBei(c, z + 1) - hBei(c, z - 1)) * uKasten.y / (2.0 * dz);
  vNormale = normalize(vec3(-gx, 1.0, -gz));
  vec3 p = vec3(rel / uSpanneS * uKasten.x, h * uKasten.y, (float(z) + 0.5) * dz);
  vRelS = rel;
  vHoehe = h;
  vZeile = float(z) + 0.5;
  vFehlt = fehlt;
  vWelt = p;
  gl_Position = uMvp * vec4(p, 1.0);
}
`;

/** Landschaft, Fragmentshader: Farbe, Licht, Schraffur, Raster, Schleife, Vergangenheit, Marken, Kopf, Nebel. */
const LANDSCHAFT_FS = `#version 300 es
precision highp float;

uniform vec3 uBand[3];          // Palette tief, mitte, hoch
uniform vec2 uBandZeile;        // Zeilenkoordinate von 600 Hz und 4 kHz
uniform float uBandWeich;       // halbe Uebergangsbreite in Zeilen
uniform vec3 uGrund;
uniform vec3 uRandFarbe;
uniform vec3 uSchlecht;
uniform vec3 uLinienFarbe;
uniform vec3 uKopfFarbe;
uniform vec3 uLicht;
uniform vec3 uAuge;
uniform vec2 uNebel;            // Abstand nah, fern
uniform float uStil;            // 0 Flaeche, 1 Linien
uniform float uKopfRelS;        // Kopf minus Sichtanfang, auch ausserhalb der Sicht
uniform vec4 uRaster;           // erster Taktanfang rel. (<= 0), Schlagdauer s, Schlaege je Takt, an
uniform vec2 uPhrase;           // erste Phrase rel. (<= 0), Phrasendauer s
uniform float uGewissBisRelS;   // dahinter halbe Deckkraft der Linien
uniform vec3 uSchleife;         // von rel., bis rel., an
uniform vec4 uMarke[16];        // Farbe rgb, Zeit rel. in w; leer: w = -1e6
uniform float uMarkeStaerke[16];
uniform float uKaputtVonRelS;   // nicht lesbarer Bereich in der Sicht (sonst von = bis = -1e6)
uniform float uKaputtBisRelS;

in float vRelS;
in float vHoehe;
in float vZeile;
in float vFehlt;
in vec3 vNormale;
in vec3 vWelt;
out vec4 farbe;

float linie(float abstandPx, float breitePx) {
  return 1.0 - smoothstep(0.5 * breitePx, 0.5 * breitePx + 1.0, abs(abstandPx));
}

vec3 bandfarbe(float zeile) {
  vec3 c = mix(uBand[0], uBand[1], smoothstep(uBandZeile.x - uBandWeich, uBandZeile.x + uBandWeich, zeile));
  return mix(c, uBand[2], smoothstep(uBandZeile.y - uBandWeich, uBandZeile.y + uBandWeich, zeile));
}

void main() {
  float pxS = max(fwidth(vRelS), 1e-6);       // Sekunden je Pixel, aus der stetigen Zeit
  vec3 c;
  if (uStil > 0.5) {
    c = uGrund * 1.15;
  } else {
    // Die Helligkeit kommt aus dem Pegel, das Licht formt nur leise: laut ist hell, leise dunkel. Mit
    // kraeftigem Licht truege jede 43-ms-Spalte eine helle und eine dunkle Flanke -
    // Facetten, die nichts sagen, denn der Pegel steht schon in der Hoehe.
    float licht = 0.80 + 0.20 * max(dot(normalize(vNormale), uLicht), 0.0);
    c = bandfarbe(vZeile) * (0.10 + 0.90 * pow(vHoehe, 1.4)) * licht;
  }
  if (vFehlt > 0.5) {
    bool kaputt = vRelS >= uKaputtVonRelS && vRelS < uKaputtBisRelS;
    vec3 strich = kaputt ? mix(uGrund, uSchlecht, 0.6) : uRandFarbe;
    c = mix(uGrund, strich, 0.6 * step(0.5, fract((vWelt.x + vWelt.z) * 24.0)));
  }
  if (uRaster.w > 0.5) {
    float schlaege = (vRelS - uRaster.x) / uRaster.y;
    float dTakt = abs(fract(schlaege / uRaster.z + 0.5) - 0.5) * uRaster.z * uRaster.y;
    float dSchlag = abs(fract(schlaege + 0.5) - 0.5) * uRaster.y;
    float dPhrase = abs(fract((vRelS - uPhrase.x) / uPhrase.y + 0.5) - 0.5) * uPhrase.y;
    // Zwei Stufen statt Gitterrauschen: Takte leise, die Phrase (16 Takte) kraeftig; Schlaege erst ab 32 px je Schlag.
    float schlagSichtbar = clamp(uRaster.y / pxS / 16.0 - 1.0, 0.0, 1.0);
    float gewiss = vRelS <= uGewissBisRelS ? 1.0 : 0.5;
    float a = max(max(0.22 * linie(dTakt / pxS, 1.0), 0.70 * linie(dPhrase / pxS, 2.0)),
                  0.10 * schlagSichtbar * linie(dSchlag / pxS, 1.0));
    c = mix(c, uLinienFarbe, gewiss * a);
  }
  // Die Schleife als Bereich: getoent in der Kopffarbe (laeuft gerade, wie am Pult), die Raender gestrichelt.
  if (uSchleife.z > 0.5) {
    float innen = step(uSchleife.x, vRelS) * step(vRelS, uSchleife.y);
    float rand = max(linie((vRelS - uSchleife.x) / pxS, 2.0), linie((vRelS - uSchleife.y) / pxS, 2.0));
    c = mix(c, uKopfFarbe, 0.24 * innen);
    c = mix(c, uKopfFarbe, 0.85 * rand * step(0.4, fract(vWelt.z * 12.0)));
  }
  float dKopfPx = (vRelS - uKopfRelS) / pxS;
  float vergangen = 1.0 - smoothstep(-0.5, 0.5, dKopfPx);
  vec3 grau = vec3(dot(c, vec3(0.299, 0.587, 0.114)));
  c = mix(c, mix(grau, c, 0.30) * 0.55, vergangen);
  // Marken mit dunklem Saum, damit sie auch auf ihrer eigenen Bandfarbe stehen; das Ziel (Platz 14) gestrichelt.
  for (int k = 0; k < 16; k++) {
    float st = uMarkeStaerke[k];
    if (st <= 0.0) continue;
    float dm = (vRelS - uMarke[k].w) / pxS;
    float kern = linie(dm, 2.5);
    if (k == 14) kern *= step(0.45, fract(vWelt.z * 14.0));
    c = mix(c, uGrund, 0.65 * st * linie(dm, 6.0));
    c = mix(c, uMarke[k].xyz, st * kern);
  }
  c = mix(c, uKopfFarbe, max(linie(dKopfPx, 2.0), 0.3 * linie(dKopfPx, 6.0)));
  float d = distance(vWelt, uAuge);
  float nebel = clamp((d - uNebel.x) / max(uNebel.y - uNebel.x, 1e-4), 0.0, 1.0) * 0.12;
  farbe = vec4(mix(c, uGrund, nebel), 1.0);
}
`;

/** Schnittflächen an beiden Zeitenden, Vertexshader-Rumpf. */
const SCHNITT_VS_RUMPF = `
uniform mat4 uMvp;
uniform vec3 uKasten;
uniform float uSpanneS;
uniform ivec2 uSchnittSpalten[2];   // je Seite die zwei Gitterspalten
uniform vec2 uSchnittLage[2];       // je Seite: Zeit rel. Sichtanfang, Mischung
out float vRelS;
out float vZeile;
out float vOben;
out vec3 vWelt;
void main() {
  int seite = gl_InstanceID;                  // 0 links, 1 rechts
  int z = gl_VertexID >> 1;
  float oben = float(gl_VertexID & 1);        // 0 Boden, 1 Profil
  ivec2 cs = uSchnittSpalten[seite];
  vec2 lage = uSchnittLage[seite];
  float h = mix(hBei(cs.x, z), hBei(cs.y, z), lage.y);
  vec3 p = vec3(lage.x / uSpanneS * uKasten.x, oben * h * uKasten.y, (float(z) + 0.5) * uKasten.z / float(ZEILEN));
  vRelS = lage.x;
  vZeile = float(z) + 0.5;
  vOben = oben;
  vWelt = p;
  gl_Position = uMvp * vec4(p, 1.0);
}
`;

/** Schnittflächen, Fragmentshader. */
const SCHNITT_FS = `#version 300 es
precision highp float;
uniform vec3 uBand[3];
uniform vec2 uBandZeile;
uniform float uBandWeich;
uniform vec3 uGrund;
uniform float uStil;
uniform float uKopfRelS;
uniform vec3 uAuge;
uniform vec2 uNebel;
in float vRelS;
in float vZeile;
in float vOben;
in vec3 vWelt;
out vec4 farbe;
vec3 bandfarbe(float zeile) {
  vec3 c = mix(uBand[0], uBand[1], smoothstep(uBandZeile.x - uBandWeich, uBandZeile.x + uBandWeich, zeile));
  return mix(c, uBand[2], smoothstep(uBandZeile.y - uBandWeich, uBandZeile.y + uBandWeich, zeile));
}
void main() {
  vec3 c = uStil > 0.5 ? uGrund * 1.15 : bandfarbe(vZeile) * (0.25 + 0.35 * vOben);
  if (vRelS < uKopfRelS) {
    float g = dot(c, vec3(0.299, 0.587, 0.114));
    c = mix(vec3(g), c, 0.30) * 0.55;
  }
  float d = distance(vWelt, uAuge);
  float nebel = clamp((d - uNebel.x) / max(uNebel.y - uNebel.x, 1e-4), 0.0, 1.0) * 0.12;
  farbe = vec4(mix(c, uGrund, nebel), 1.0);
}
`;

/** Bänder, Vertexshader-Rumpf: Grate im Stil „Linien“ und die Jetzt-Kurve am Kopf, quer zum Bild verbreitert. */
const BAND_VS_RUMPF = `
uniform mat4 uMvp;
uniform vec3 uKasten;
uniform float uSpanneS;
uniform vec2 uPuffer;           // Rueckpuffer in Geraetepixeln
uniform float uHalbPx;          // halbe Bandbreite in Geraetepixeln
uniform float uStufenSkala;     // Ausschnitt der Qualitaetsstufe (1 = Q0, 0.72 = Q2)
uniform int uArt;               // 0 Grat, 1 Jetzt
uniform int uGratStufe;
uniform int uGratBuendel;       // 1..8
uniform int uGratErste;         // erste Gratspalte der Gratstufe (absolut, Vielfaches des Buendels)
uniform int uGratParitaet;      // Paritaet des ersten Grats
uniform float uGratErsteRelS;
uniform float uGratAbstandS;
uniform float uFeinAnteil;
uniform int uJetztSpalte;       // Gitterspalte der Flaechenstufe links vom Kopf
uniform float uJetztW;
uniform float uKopfRelS;
uniform vec3 uKopfFarbe;
uniform vec3 uBand[3];
uniform vec2 uBandZeile;
uniform float uBandWeich;
out float vQuer;
out vec3 vFarbe;
out float vAlpha;

vec3 bandfarbe(float zeile) {
  vec3 c = mix(uBand[0], uBand[1], smoothstep(uBandZeile.x - uBandWeich, uBandZeile.x + uBandWeich, zeile));
  return mix(c, uBand[2], smoothstep(uBandZeile.y - uBandWeich, uBandZeile.y + uBandWeich, zeile));
}

// Maximum ueber das Buendel; ein fehlendes Kind laesst den Grat fehlen.
float gratByte(int ersteG, int z) {
  float m = 0.0;
  for (int i = 0; i < 8; ++i) {
    if (i >= uGratBuendel) break;
    float b = roh(uGratStufe, ersteG + i, z);
    if (b < 0.5) return 0.0;
    m = max(m, b);
  }
  return m;
}

bool ungerade() {
  return ((gl_InstanceID + uGratParitaet) & 1) == 1;
}

// x: Hoehe 0..1, y: 1 wenn fehlt
vec2 hoeheBei(int zRoh) {
  int z = clamp(zRoh, 0, ZEILEN - 1);
  if (uArt == 1) {
    float a = wertMorph(uJetztSpalte, z);
    float b = wertMorph(uJetztSpalte + 1, z);
    if (a < 0.5 || b < 0.5) return vec2(0.0, 1.0);
    return vec2(mix(hoeheAus(a), hoeheAus(b), uJetztW), 0.0);
  }
  int ersteG = uGratErste + gl_InstanceID * uGratBuendel;
  float eigen = gratByte(ersteG, z);
  if (eigen < 0.5) return vec2(0.0, 1.0);
  if (ungerade()) return vec2(hoeheAus(eigen) * uFeinAnteil, 0.0);
  float nachbar = gratByte(ersteG + uGratBuendel, z);
  return vec2(hoeheAus(max(eigen, (1.0 - uFeinAnteil) * nachbar)), 0.0);
}

float relSDerInstanz() {
  if (uArt == 1) return uKopfRelS;
  float r = uGratErsteRelS + float(gl_InstanceID) * uGratAbstandS;
  return ungerade() ? r : r + (1.0 - uFeinAnteil) * 0.5 * uGratAbstandS;
}

vec4 projBei(float relS, int z, float h) {
  vec3 p = vec3(relS / uSpanneS * uKasten.x, h * uKasten.y, (float(z) + 0.5) * uKasten.z / float(ZEILEN));
  return uMvp * vec4(p, 1.0);
}

void main() {
  int z = gl_VertexID >> 1;
  float seite = (gl_VertexID & 1) == 0 ? -1.0 : 1.0;
  float relS = relSDerInstanz();
  vec2 h0 = hoeheBei(z);
  vec2 hm = hoeheBei(z - 1);
  vec2 hp = hoeheBei(z + 1);
  vec4 p1 = projBei(relS, z, h0.x);
  vec4 p0 = projBei(relS, max(z - 1, 0), hm.x);
  vec4 p2 = projBei(relS, min(z + 1, ZEILEN - 1), hp.x);
  vec2 s0 = p0.xy / p0.w * uPuffer * 0.5;
  vec2 s1 = p1.xy / p1.w * uPuffer * 0.5;
  vec2 s2 = p2.xy / p2.w * uPuffer * 0.5;
  vec2 t = s2 - s0;
  t = dot(t, t) > 1e-8 ? normalize(t) : vec2(1.0, 0.0);
  vec2 n = vec2(-t.y, t.x);
  float alpha = (h0.y > 0.5 || relS < 0.0 || relS > uSpanneS) ? 0.0 : 1.0;
  vec3 ton;
  if (uArt == 1) {
    ton = uKopfFarbe;
  } else {
    if (ungerade()) alpha *= uFeinAnteil;
    vec4 q = projBei(relS + uGratAbstandS, z, h0.x);
    vec2 sq = q.xy / q.w * uPuffer * 0.5;
    // Zu dicht stehende Grate blenden aus - gemessen in Pixeln der Stufe Q0: Auf einer tiefen Stufe ist der Ausschnitt
    // kleiner, und dieselben Grate verloeschen dort sonst fast ganz. Bei Q0 ist kStufe = 1.
    float kStufe = max(uStufenSkala, 0.25);
    alpha *= smoothstep(1.5 * kStufe, 4.0 * kStufe, length(sq - s1));
    ton = bandfarbe(float(z) + 0.5) * (0.35 + 0.65 * h0.x);
  }
  gl_Position = p1;
  gl_Position.xy += n * seite * uHalbPx / (uPuffer * 0.5) * p1.w;
  gl_Position.z -= 2e-4 * p1.w;
  vQuer = seite;
  vFarbe = ton;
  vAlpha = alpha;
}
`;

/** Bänder, Fragmentshader: Kern und Saum, vormultipliert für die additive Mischung. */
const BAND_FS = `#version 300 es
precision highp float;
uniform float uHalbPx;
uniform float uKernPx;
uniform float uSaum;
in float vQuer;
in vec3 vFarbe;
in float vAlpha;
out vec4 farbe;
void main() {
  float d = abs(vQuer) * uHalbPx;
  float kern = 1.0 - smoothstep(uKernPx - 0.6, uKernPx + 0.6, d);
  float saum = uSaum * exp(-(d * d) / (0.35 * uHalbPx * uHalbPx));
  float a = clamp(kern + saum, 0.0, 1.0) * vAlpha;
  farbe = vec4(vFarbe * a, a);
}
`;

/**
 * Stil „Landschaft“, gemeinsamer Teil der zwei Vertexshader: der Ausschlag am Kopf und der Farbverlauf über die Tiefe.
 * Gelesen wird der geglättete Atlas (welle3d-glatt.js) über denselben Kopf `ATLAS` — `uAtlas` zeigt dafür auf Einheit 1.
 */
const GLATT_KOPF = `
uniform mat4 uMvp;
uniform vec3 uKasten;        // L, H, T
uniform float uSpanneS;
uniform float uKopfRelS;
uniform float uAusschlag[32];     // Ausschlag am Kopf je Stuetze (Zeilen 4 i .. 4 i + 3), Hoehe 0..1
uniform float uAusschlagHub;      // Hub in Kastenhoehen bei Ausschlag 1; 0 = aus
uniform float uAusschlagBreiteS;  // Gauss-Breite des Ausschlags um den Kopf, Sekunden
uniform vec3 uVerlauf[33];   // Farbverlauf ueber die Tiefe, linear sRGB, Stuetze s bei Zeile 4 s

float ausschlagBei(float zeile) {
  float t = clamp((zeile - 1.5) * 0.25, 0.0, 31.0);
  int i = int(t);
  return mix(uAusschlag[i], uAusschlag[min(i + 1, 31)], t - float(i));
}

vec3 verlaufBei(float zeile) {
  float t = clamp(zeile * 0.25, 0.0, 32.0);
  int i = min(int(t), 31);
  return mix(uVerlauf[i], uVerlauf[i + 1], t - float(i));
}

// Gewicht des Ausschlags an einer Zeit: Gauss um den Kopf.
float fensterBei(float rel) {
  float d = (rel - uKopfRelS) / uAusschlagBreiteS;
  return exp(-d * d);
}
`;

/** Stil „Landschaft“, Vertexshader-Rumpf: die geglättete Fläche, am Kopf um den Ausschlag gehoben, mit weichen Normalen. */
const GLATT_VS_RUMPF = `
uniform int uBasis;          // erste Gitterspalte (Stufe uStufe, absolut, >= 0)
uniform float uBasisRelS;    // Mitte(uBasis) minus Sichtanfang, Sekunden
uniform float uSpalteS;      // Sekunden je Gitterspalte
uniform float uGlutGrund;      // Leuchten um den Kopf ohne Ausschlag
uniform float uGlutAusschlag;  // Leuchten je Ausschlag

out float vRelS;
out float vHoehe;
out float vFehlt;
out float vGlut;
out vec3 vNormale;
out vec3 vWelt;
out vec3 vAlbedo;

void main() {
  int i = gl_VertexID >> 1;
  int z = gl_InstanceID + (gl_VertexID & 1);
  int c = uBasis + i;
  float rel = uBasisRelS + float(i) * uSpalteS;
  float b = wertMorph(c, z);
  float fehlt = b < 0.5 ? 1.0 : 0.0;
  float h = fehlt > 0.5 ? 0.0 : hoeheAus(b);
  if (rel < 0.0) {
    float bn = wertMorph(c + 1, z);
    h = mix(h, bn < 0.5 ? 0.0 : hoeheAus(bn), clamp(-rel / uSpalteS, 0.0, 1.0));
    fehlt = max(fehlt, bn < 0.5 ? 1.0 : 0.0);
    rel = 0.0;
  } else if (rel > uSpanneS) {
    float bv = wertMorph(c - 1, z);
    h = mix(h, bv < 0.5 ? 0.0 : hoeheAus(bv), clamp((rel - uSpanneS) / uSpalteS, 0.0, 1.0));
    fehlt = max(fehlt, bv < 0.5 ? 1.0 : 0.0);
    rel = uSpanneS;
  }
  float dx = uKasten.x * uSpalteS / uSpanneS;
  float dz = uKasten.z / float(ZEILEN);
  float gx = (hBei(c + 1, z) - hBei(c - 1, z)) / (2.0 * dx);
  float gz = (hBei(c, z + 1) - hBei(c, z - 1)) / (2.0 * dz);
  float zeile = float(z);
  float an = 1.0 - fehlt;
  float w = fensterBei(rel);
  float p = ausschlagBei(zeile);
  float hub = uAusschlagHub * w * an;
  h += hub * p;
  // Ableitungen des Ausschlags: in der Zeit vom Gauss, in der Tiefe von den Stuetzen.
  float dwdx = w * (-2.0 * (rel - uKopfRelS) / (uAusschlagBreiteS * uAusschlagBreiteS)) * (uSpanneS / uKasten.x);
  gx += uAusschlagHub * an * p * dwdx;
  gz += hub * (ausschlagBei(zeile + 1.0) - ausschlagBei(zeile - 1.0)) / (2.0 * dz);
  vNormale = normalize(vec3(-gx * uKasten.y, 1.0, -gz * uKasten.y));
  vec3 q = vec3(rel / uSpanneS * uKasten.x, h * uKasten.y, (zeile + 0.5) * dz);
  vRelS = rel;
  vHoehe = h;
  vFehlt = fehlt;
  vGlut = w * an * (uGlutGrund + uGlutAusschlag * p);
  vWelt = q;
  vAlbedo = verlaufBei(zeile + 0.5);
  gl_Position = uMvp * vec4(q, 1.0);
}
`;

/**
 * Stil „Landschaft“, Fragmentshader: weiches Licht in linearem Licht (halber Lambert, Satinglanz, Schimmer am Rand), Täler
 * dunkel, Kämme hell, die Glut um den Kopf; danach Raster, Marken und Kopf wie in der Landschaft, nur leiser.
 */
const GLATT_FS = `#version 300 es
precision highp float;

uniform vec3 uGrund;
uniform vec3 uRandFarbe;
uniform vec3 uSchlecht;
uniform vec3 uLinienFarbe;
uniform vec3 uKopfFarbe;
uniform vec3 uLicht;
uniform vec3 uAuge;
uniform vec2 uNebel;            // Abstand nah, fern
uniform float uKopfRelS;
uniform vec4 uRaster;           // erster Taktanfang rel. (<= 0), Schlagdauer s, Schlaege je Takt, an
uniform vec2 uPhrase;           // erste Phrase rel. (<= 0), Phrasendauer s
uniform float uGewissBisRelS;
uniform vec3 uSchleife;         // von rel., bis rel., an
uniform vec4 uMarke[16];
uniform float uMarkeStaerke[16];
uniform float uKaputtVonRelS;
uniform float uKaputtBisRelS;

in float vRelS;
in float vHoehe;
in float vFehlt;
in float vGlut;
in vec3 vNormale;
in vec3 vWelt;
in vec3 vAlbedo;
out vec4 farbe;

float linie(float abstandPx, float breitePx) {
  return 1.0 - smoothstep(0.5 * breitePx, 0.5 * breitePx + 1.0, abs(abstandPx));
}

vec3 linearAus(vec3 s) {
  return mix(s / 12.92, pow((s + 0.055) / 1.055, vec3(2.4)), step(0.04045, s));
}

vec3 srgbAus(vec3 c) {
  c = max(c, vec3(0.0));
  return mix(c * 12.92, 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, step(0.0031308, c));
}

void main() {
  float pxS = max(fwidth(vRelS), 1e-6);
  vec3 n = normalize(vNormale);
  vec3 v = normalize(uAuge - vWelt);
  float diffus = 0.5 + 0.5 * dot(n, uLicht);
  diffus *= diffus;
  // Glanz ohne Funkeln: Dreht sich die Normale von Pixel zu Pixel stark (feine Wogen, weite Spanne, flacher Blick),
  // wird der Glanz breiter und leiser statt zu flirren - der Exponent sinkt mit der Streuung der Normale im Pixel
  // (Toksvig-Naeherung ueber die Bildschirmableitungen), die Energie bleibt.
  vec3 dnx = dFdx(n);
  vec3 dny = dFdy(n);
  float streu = dot(dnx, dnx) + dot(dny, dny);
  float exponent = 40.0 / (1.0 + 40.0 * streu);
  float glanz = pow(max(dot(n, normalize(uLicht + v)), 0.0), exponent) * (exponent + 2.0) / 42.0;
  float rand = pow(1.0 - clamp(dot(n, v), 0.0, 1.0), 3.0);
  float kamm = smoothstep(0.02, 0.85, vHoehe);
  vec3 a = vAlbedo * mix(0.07, 1.0, kamm);
  vec3 c = a * (0.10 + 1.05 * diffus);
  // Der Glanz leise: Weisse Kratzer auf den Woegen lesen sich als Rauschen, nicht als Musik.
  c += (0.20 * vAlbedo + 0.06) * glanz * (0.20 + 0.80 * kamm);
  c += (0.55 * vAlbedo + 0.05) * rand * 0.45 * kamm;
  float vergangen = 1.0 - smoothstep(-0.25, 0.0, vRelS - uKopfRelS);
  float grau = dot(c, vec3(0.2126, 0.7152, 0.0722));
  c = mix(c, mix(vec3(grau), c, 0.45) * 0.30, vergangen);
  // Die Glut nach der Daempfung, aber klein: Eine ueberstrahlte Blase am Kopf verdeckt genau das Jetzt.
  c += vAlbedo * vGlut * 0.35 + linearAus(uKopfFarbe) * vGlut * 0.06;
  vec3 s = srgbAus(c / (1.0 + 0.18 * c));
  if (vFehlt > 0.5) {
    bool kaputt = vRelS >= uKaputtVonRelS && vRelS < uKaputtBisRelS;
    vec3 strich = kaputt ? mix(uGrund, uSchlecht, 0.6) : uRandFarbe;
    s = mix(uGrund, strich, 0.6 * step(0.5, fract((vWelt.x + vWelt.z) * 24.0)));
  }
  if (uRaster.w > 0.5) {
    float schlaege = (vRelS - uRaster.x) / uRaster.y;
    float dTakt = abs(fract(schlaege / uRaster.z + 0.5) - 0.5) * uRaster.z * uRaster.y;
    float dPhrase = abs(fract((vRelS - uPhrase.x) / uPhrase.y + 0.5) - 0.5) * uPhrase.y;
    float gewiss = vRelS <= uGewissBisRelS ? 1.0 : 0.5;
    float l = max(0.20 * linie(dTakt / pxS, 1.0), 0.60 * linie(dPhrase / pxS, 2.0));
    s = mix(s, uLinienFarbe, gewiss * l);
  }
  if (uSchleife.z > 0.5) {
    float innen = step(uSchleife.x, vRelS) * step(vRelS, uSchleife.y);
    float rand = max(linie((vRelS - uSchleife.x) / pxS, 2.0), linie((vRelS - uSchleife.y) / pxS, 2.0));
    s = mix(s, uKopfFarbe, 0.24 * innen);
    s = mix(s, uKopfFarbe, 0.85 * rand * step(0.4, fract(vWelt.z * 12.0)));
  }
  for (int k = 0; k < 16; k++) {
    float st = uMarkeStaerke[k];
    if (st <= 0.0) continue;
    float dm = (vRelS - uMarke[k].w) / pxS;
    float kern = linie(dm, 2.5);
    if (k == 14) kern *= step(0.45, fract(vWelt.z * 14.0));
    s = mix(s, uGrund, 0.65 * st * linie(dm, 6.0));
    s = mix(s, uMarke[k].xyz, st * kern);
  }
  float dKopfPx = (vRelS - uKopfRelS) / pxS;
  s = mix(s, uKopfFarbe, max(0.85 * linie(dKopfPx, 1.5), 0.25 * linie(dKopfPx, 5.0)));
  float d = distance(vWelt, uAuge);
  float nebel = clamp((d - uNebel.x) / max(uNebel.y - uNebel.x, 1e-4), 0.0, 1.0) * 0.12;
  farbe = vec4(mix(s, uGrund, nebel), 1.0);
}
`;

const GLATT_WAND_VS_RUMPF = `
uniform int uArtWand;               // 0 Zeitenden, 1 Vorderkante
uniform ivec2 uSchnittSpalten[2];   // je Seite die zwei Gitterspalten
uniform vec2 uSchnittLage[2];       // je Seite: Zeit rel. Sichtanfang, Mischung
uniform int uBasis;
uniform float uBasisRelS;
uniform float uSpalteS;
out float vRelS;
out float vOben;
out vec3 vWelt;
out vec3 vAlbedo;
void main() {
  float oben = float(gl_VertexID & 1);
  int z;
  float rel;
  float h;
  float an;
  if (uArtWand == 0) {
    int seite = gl_InstanceID;
    z = gl_VertexID >> 1;
    ivec2 cs = uSchnittSpalten[seite];
    vec2 lage = uSchnittLage[seite];
    an = (wertMorph(cs.x, z) < 0.5 || wertMorph(cs.y, z) < 0.5) ? 0.0 : 1.0;
    h = mix(hBei(cs.x, z), hBei(cs.y, z), lage.y);
    rel = lage.x;
  } else {
    z = ZEILEN - 1;
    int i = gl_VertexID >> 1;
    int c = uBasis + i;
    rel = uBasisRelS + float(i) * uSpalteS;
    float b = wertMorph(c, z);
    an = b < 0.5 ? 0.0 : 1.0;
    h = an * hoeheAus(b);
    if (rel < 0.0) {
      float bn = wertMorph(c + 1, z);
      h = mix(h, bn < 0.5 ? 0.0 : hoeheAus(bn), clamp(-rel / uSpalteS, 0.0, 1.0));
      an = min(an, bn < 0.5 ? 0.0 : 1.0);
      rel = 0.0;
    } else if (rel > uSpanneS) {
      float bv = wertMorph(c - 1, z);
      h = mix(h, bv < 0.5 ? 0.0 : hoeheAus(bv), clamp((rel - uSpanneS) / uSpalteS, 0.0, 1.0));
      an = min(an, bv < 0.5 ? 0.0 : 1.0);
      rel = uSpanneS;
    }
  }
  h += uAusschlagHub * an * fensterBei(rel) * ausschlagBei(float(z));
  vec3 q = vec3(rel / uSpanneS * uKasten.x, oben * h * uKasten.y, (float(z) + 0.5) * uKasten.z / float(ZEILEN));
  vRelS = rel;
  vOben = oben;
  vWelt = q;
  vAlbedo = verlaufBei(float(z) + 0.5);
  gl_Position = uMvp * vec4(q, 1.0);
}
`;

/** Stil „Landschaft“, Wände, Fragmentshader: der Verlauf gedämpft, unten fast Grund. */
const GLATT_WAND_FS = `#version 300 es
precision highp float;
uniform vec3 uGrund;
uniform float uKopfRelS;
uniform vec3 uAuge;
uniform vec2 uNebel;
in float vRelS;
in float vOben;
in vec3 vWelt;
in vec3 vAlbedo;
out vec4 farbe;
vec3 srgbAus(vec3 c) {
  c = max(c, vec3(0.0));
  return mix(c * 12.92, 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, step(0.0031308, c));
}
void main() {
  vec3 c = vAlbedo * (0.02 + 0.14 * vOben * vOben);
  float vergangen = 1.0 - smoothstep(-0.25, 0.0, vRelS - uKopfRelS);
  float g = dot(c, vec3(0.2126, 0.7152, 0.0722));
  c = mix(c, mix(vec3(g), c, 0.45) * 0.30, vergangen);
  float d = distance(vWelt, uAuge);
  float nebel = clamp((d - uNebel.x) / max(uNebel.y - uNebel.x, 1e-4), 0.0, 1.0) * 0.12;
  farbe = vec4(mix(srgbAus(c), uGrund, nebel), 1.0);
}
`;

/** Kasten, Vertexshader: Boden, Rückwand und die abgewandte Seitenwand als drei Rechtecke. */
const KASTEN_VS = `#version 300 es
precision highp float;
uniform mat4 uMvp;
uniform vec3 uKasten;
uniform float uZWand;           // 0 oder T
uniform float uXWand;           // 0 oder L
out vec3 vWelt;
out vec2 vUv;
flat out int vFlaeche;          // 0 Boden, 1 Rueckwand, 2 Seitenwand
const vec2 ECKE[6] = vec2[6](vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0));
void main() {
  int q = gl_VertexID / 6;
  vec2 uv = ECKE[gl_VertexID - q * 6];
  float boden = -0.004 * uKasten.y;
  vec3 p;
  if (q == 0) {
    p = vec3(uv.x * uKasten.x, boden, uv.y * uKasten.z);
  } else if (q == 1) {
    p = vec3(uv.x * uKasten.x, mix(boden, uKasten.y, uv.y), uZWand);
  } else {
    p = vec3(uXWand, mix(boden, uKasten.y, uv.y), uv.x * uKasten.z);
  }
  vWelt = p;
  vUv = uv;
  vFlaeche = q;
  gl_Position = uMvp * vec4(p, 1.0);
}
`;

/**
 * Kasten, Fragmentshader.
 */
const KASTEN_FS = `#version 300 es
precision highp float;
uniform vec3 uGrund;
uniform vec3 uRandFarbe;
uniform vec3 uKantenFarbe;
uniform vec3 uKasten;
uniform float uSpanneS;
uniform float uDbY[8];
uniform int uDbN;
uniform float uHzZ[10];
uniform int uHzN;
uniform vec2 uPhrase;
uniform float uRasterAn;
in vec3 vWelt;
in vec2 vUv;
flat in int vFlaeche;
out vec4 farbe;
float linie(float abstandPx, float breitePx) {
  return 1.0 - smoothstep(0.5 * breitePx, 0.5 * breitePx + 1.0, abs(abstandPx));
}
void main() {
  vec2 fw = max(fwidth(vUv), vec2(1e-6));
  float fy = max(fwidth(vWelt.y), 1e-6);
  float fz = max(fwidth(vWelt.z), 1e-6);
  float relS = vWelt.x / uKasten.x * uSpanneS;
  float pxS = max(fwidth(relS), 1e-6);
  vec3 c = uGrund * 1.08 + vec3(0.012);
  float a = 0.0;
  if (vFlaeche == 1) {
    for (int i = 0; i < 8; i++) {
      if (i >= uDbN) break;
      a = max(a, 0.22 * linie((vWelt.y - uDbY[i]) / fy, 1.0));
    }
  }
  if (vFlaeche == 0) {
    for (int i = 0; i < 10; i++) {
      if (i >= uHzN) break;
      a = max(a, 0.35 * linie((vWelt.z - uHzZ[i]) / fz, 1.0));
    }
  }
  if (vFlaeche == 1 && uRasterAn > 0.5) {
    float dP = abs(fract((relS - uPhrase.x) / uPhrase.y + 0.5) - 0.5) * uPhrase.y;
    a = max(a, 0.4 * linie(dP / pxS, 1.0));
  }
  c = mix(c, uRandFarbe, a);
  float kante = max(max(linie(vUv.x / fw.x, 1.0), linie((1.0 - vUv.x) / fw.x, 1.0)),
                    max(linie(vUv.y / fw.y, 1.0), linie((1.0 - vUv.y) / fw.y, 1.0)));
  farbe = vec4(mix(c, uKantenFarbe, 0.6 * kante), 1.0);
}
`;

/** Kopfscheibe, Vertexshader: eine senkrechte Fläche am Kopf über die ganze Tiefe. */
const KOPF_VS = `#version 300 es
precision highp float;
uniform mat4 uMvp;
uniform vec3 uKasten;
uniform float uKopfX;
out vec2 vUv;
const vec2 ECKE[6] = vec2[6](vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0));
void main() {
  vec2 uv = ECKE[gl_VertexID];
  vUv = uv;
  gl_Position = uMvp * vec4(uKopfX, uv.y * 1.05 * uKasten.y, uv.x * uKasten.z, 1.0);
}
`;

/** Kopfscheibe, Fragmentshader: unten kräftiger, oben zart, die Kanten hell. */
const KOPF_FS = `#version 300 es
precision highp float;
uniform vec3 uKopfFarbe;
uniform float uFlaeche;         // Deckkraft der Flaeche: 1 schraeg gesehen, gegen 0 frontal (Kanten bleiben)
in vec2 vUv;
out vec4 farbe;
float linie(float abstandPx, float breitePx) {
  return 1.0 - smoothstep(0.5 * breitePx, 0.5 * breitePx + 1.0, abs(abstandPx));
}
void main() {
  vec2 fw = max(fwidth(vUv), vec2(1e-6));
  // Ein Hauch statt eines Schleiers ueber den Daten; die senkrechten Kanten verschwinden mit der Flaeche (frontal im
  // Anflug standen sie sonst als zwei lose Pfosten im Bild), die Bodenkante bleibt.
  float a = mix(0.14, 0.03, vUv.y) * uFlaeche;
  float seiten = max(linie(vUv.x / fw.x, 1.5), linie((1.0 - vUv.x) / fw.x, 1.5)) * uFlaeche;
  float kante = max(linie(vUv.y / fw.y, 2.0), seiten);
  a = max(a, 0.9 * kante);
  farbe = vec4(uKopfFarbe * a, a);
}
`;

/**
 * Stil „Welle“, Vertexshader-Rumpf: die Wasserfläche. Gelesen wird dieselbe Adressierung wie der Atlas, aber aus der
 * Wellentextur (geglättete Hüllkurve, welle3d-welle.js) — `uAtlas` zeigt in diesem Programm auf Einheit 1. Frequenz quer
 * (x, Bass links), Zeit in die Tiefe (z = Tiefe beim Sichtanfang, 0 am Sichtende), Höhe gestaltet: Kontrast als Potenz,
 * vor dem Kopf eine Brandung, die die Welle aufsteilt, hinter ihm fällt sie zusammen.
 */
const WELLE_VS_RUMPF = `
uniform mat4 uMvp;
uniform vec3 uWelt;          // Breite (Frequenz), Hoehe, Tiefe (Zeit)
uniform int uBasis;          // erste Gitterspalte (Stufe uStufe, absolut, >= 0)
uniform float uBasisRelS;    // Mitte(uBasis) minus Sichtanfang, Sekunden
uniform float uSpalteS;      // Sekunden je Gitterspalte
uniform float uSpanneS;      // Sekunden der Sicht
uniform float uKopfRelS;     // Kopf minus Sichtanfang
uniform float uKontrast;     // Potenz der Hoehe
uniform vec3 uBrandung;      // Anhebung am Kopf, ihre Reichweite davor in s, Rest der Hoehe weit hinter dem Kopf
uniform float uBrechenS;     // so schnell faellt eine Welle hinter dem Kopf zusammen
uniform vec2 uFerne;         // zum Horizont: Rest der Hoehe dort, ab welchem Anteil der Spanne sie auslaeuft

out float vRelS;
out float vHoehe;
out float vZeile;
out float vFehlt;
out float vFerne;
out vec3 vNormale;
out vec3 vWelt;

// Wie weit draussen eine Stelle liegt: 0 bis zum Beginn des Auslaufs, 1 am Horizont.
float ferneBei(float rel) {
  return smoothstep(uFerne.y, 1.0, rel / uSpanneS);
}

// Die gestaltete Hoehe einer Stelle; stetig am Kopf. An beiden Raendern laeuft sie aus wie an einem Ufer - sonst ragte
// jeder Kamm seitlich als Zacke heraus: am Bass ueber fuenf Zeilen (darunter liegt kaum Musik), oben ueber zwoelf
// (rund eine Oktave unter hzMax), wo der Blick schraeg auf die Kante faellt. Zum Horizont hin laeuft die Duenung aus:
// Weit draussen stehen die Kaemme enger, als die Pixel sie trennen, und wuerden zu Streifen - so wachsen sie heran.
float gestalte(float h, float rel, int z) {
  float w = pow(max(h, 0.0), uKontrast);
  w *= smoothstep(0.0, 5.0, float(z)) * smoothstep(0.0, 12.0, float(ZEILEN - 1 - z));
  w *= mix(1.0, uFerne.x, ferneBei(rel));
  float vor = rel - uKopfRelS;
  if (vor >= 0.0) return w * (1.0 + uBrandung.x * exp(-vor / uBrandung.y));
  return w * mix(uBrandung.z, 1.0 + uBrandung.x, exp(vor / uBrechenS));
}

float wBei(int c, int zRoh, float rel) {
  int z = clamp(zRoh, 0, ZEILEN - 1);
  float b = wertMorph(c, z);
  return b < 0.5 ? 0.0 : gestalte(hoeheAus(b), rel, z);
}

void main() {
  int i = gl_VertexID >> 1;                   // Gitterspalte im Streifen (Zeit)
  int z = gl_InstanceID + (gl_VertexID & 1);  // Zeile 0..127 (Frequenz); Streifen zwischen z und z + 1
  int c = uBasis + i;
  float relI = uBasisRelS + float(i) * uSpalteS;
  float rel = relI;
  float b = wertMorph(c, z);
  float fehlt = b < 0.5 ? 1.0 : 0.0;
  float h = fehlt > 0.5 ? 0.0 : hoeheAus(b);
  if (rel < 0.0) {                            // vordere Kante der Sicht: auf die Kante mischen
    float bn = wertMorph(c + 1, z);
    h = mix(h, bn < 0.5 ? 0.0 : hoeheAus(bn), clamp(-rel / uSpalteS, 0.0, 1.0));
    fehlt = max(fehlt, bn < 0.5 ? 1.0 : 0.0);
    rel = 0.0;
  } else if (rel > uSpanneS) {                // Horizont
    float bv = wertMorph(c - 1, z);
    h = mix(h, bv < 0.5 ? 0.0 : hoeheAus(bv), clamp((rel - uSpanneS) / uSpalteS, 0.0, 1.0));
    fehlt = max(fehlt, bv < 0.5 ? 1.0 : 0.0);
    rel = uSpanneS;
  }
  float w = fehlt > 0.5 ? 0.0 : gestalte(h, rel, z);
  // Normale aus den Nachbarn: quer zwei Zeilen, in der Zeit zwei Spalten. Die Hoehe ueber der Zeit (dy/ds) wird in
  // die Tiefe umgerechnet: Eine Sekunde spaeter liegt Tiefe/Spanne weiter hinten.
  float dx = uWelt.x / float(ZEILEN);
  float gx = (wBei(c, z + 1, relI) - wBei(c, z - 1, relI)) * uWelt.y / (2.0 * dx);
  float gs = (wBei(c + 1, z, relI + uSpalteS) - wBei(c - 1, z, relI - uSpalteS)) * uWelt.y / (2.0 * uSpalteS);
  float gz = -gs * uSpanneS / uWelt.z;
  vNormale = normalize(vec3(-gx, 1.0, -gz));
  vec3 p = vec3((float(z) + 0.5) * dx, w * uWelt.y, uWelt.z * (1.0 - rel / uSpanneS));
  vRelS = rel;
  vHoehe = w;
  vZeile = float(z) + 0.5;
  vFehlt = fehlt;
  vFerne = ferneBei(rel);
  vWelt = p;
  gl_Position = uMvp * vec4(p, 1.0);
}
`;

/**
 * Stil „Welle“, Fragmentshader: Wasser. Die Farbe ist ein weicher Verlauf der Palette über die Frequenz (in linearem
 * Licht gemischt, damit die Mitte zweier Farben nicht trüb wird), Täler tief und dunkel, Kämme voll. Dazu ein Füllicht
 * von vorn, ein Glanz vom Licht über dem Horizont, Fresnel zum Dunst, Schaum auf steilen hohen Fronten, das Raster und
 * die Marken wie in der Landschaft, die Gegenwart als leuchtende Kante, die mit der Welle aufblitzt, und Dunst zum
 * Horizont.
 */
const WELLE_FS = `#version 300 es
precision highp float;

uniform vec3 uBand[3];
uniform vec2 uBandZeile;
uniform float uBandWeich;
uniform vec3 uGrund;
uniform vec3 uDunst;
uniform vec3 uRandFarbe;
uniform vec3 uSchlecht;
uniform vec3 uLinienFarbe;
uniform vec3 uKopfFarbe;
uniform vec3 uLicht;            // Fuellicht von vorn oben (zum Licht hin)
uniform vec3 uGlanzLicht;       // Licht ueber dem Horizont, nur fuer den Glanz
uniform vec3 uAuge;
uniform vec2 uNebel;            // Abstand nah, fern
uniform float uKopfRelS;
uniform vec4 uRaster;           // erster Taktanfang rel. (<= 0), Schlagdauer s, Schlaege je Takt, an
uniform vec2 uPhrase;           // erste Phrase rel. (<= 0), Phrasendauer s
uniform float uGewissBisRelS;
uniform vec3 uSchleife;         // von rel., bis rel., an
uniform vec4 uMarke[16];
uniform float uMarkeStaerke[16];
uniform float uKaputtVonRelS;
uniform float uKaputtBisRelS;
uniform float uDunstFerne;      // so viel Dunst liegt zusaetzlich ueber der auslaufenden Duenung am Horizont

in float vRelS;
in float vHoehe;
in float vZeile;
in float vFehlt;
in float vFerne;
in vec3 vNormale;
in vec3 vWelt;
out vec4 farbe;

float linie(float abstandPx, float breitePx) {
  return 1.0 - smoothstep(0.5 * breitePx, 0.5 * breitePx + 1.0, abs(abstandPx));
}

vec3 bandfarbe(float zeile) {
  vec3 t = uBand[0] * uBand[0];
  vec3 m = uBand[1] * uBand[1];
  vec3 o = uBand[2] * uBand[2];
  vec3 c = mix(t, m, smoothstep(uBandZeile.x - uBandWeich, uBandZeile.x + uBandWeich, zeile));
  c = mix(c, o, smoothstep(uBandZeile.y - uBandWeich, uBandZeile.y + uBandWeich, zeile));
  return sqrt(c);
}

void main() {
  float pxS = max(fwidth(vRelS), 1e-6);       // Sekunden je Pixel, aus der stetigen Zeit
  vec3 n = normalize(vNormale);
  vec3 v = normalize(uAuge - vWelt);
  float kamm = smoothstep(0.0, 0.85, vHoehe);
  vec3 c = bandfarbe(vZeile) * mix(0.14, 1.0, kamm);
  c *= 0.42 + 0.58 * max(dot(n, uLicht), 0.0);
  float fres = 0.03 + 0.97 * pow(1.0 - clamp(dot(n, v), 0.0, 1.0), 5.0);
  c = mix(c, uDunst, 0.6 * fres);
  vec3 hv = normalize(uGlanzLicht + v);
  float glanz = pow(max(dot(n, hv), 0.0), 40.0);
  c += vec3(0.85, 0.9, 1.0) * glanz * (0.12 + 0.3 * kamm);
  // Schaum in der aufgehellten Bandfarbe, nicht weiss: Weiss ist in Blau-Orange die Farbe der Hoehen.
  vec3 hell = min(bandfarbe(vZeile) * 1.45 + vec3(0.12), vec3(1.0));
  float front = smoothstep(0.3, 0.75, n.z) * smoothstep(0.6, 1.1, vHoehe);
  c = mix(c, hell, 0.40 * front);
  if (vFehlt > 0.5) {
    bool kaputt = vRelS >= uKaputtVonRelS && vRelS < uKaputtBisRelS;
    vec3 strich = kaputt ? mix(uGrund, uSchlecht, 0.6) : uRandFarbe;
    c = mix(uGrund, strich, 0.6 * step(0.5, fract((vWelt.x + vWelt.z) * 24.0)));
  }
  if (uRaster.w > 0.5) {
    float schlaege = (vRelS - uRaster.x) / uRaster.y;
    float dTakt = abs(fract(schlaege / uRaster.z + 0.5) - 0.5) * uRaster.z * uRaster.y;
    float dPhrase = abs(fract((vRelS - uPhrase.x) / uPhrase.y + 0.5) - 0.5) * uPhrase.y;
    float gewiss = vRelS <= uGewissBisRelS ? 1.0 : 0.5;
    // Takt- und Phrasenlinien wie Fahrbahnmarkierungen, die auf einen zukommen.
    float a = max(0.28 * linie(dTakt / pxS, 1.0), 0.55 * linie(dPhrase / pxS, 2.0));
    c = mix(c, uLinienFarbe, gewiss * a);
  }
  if (uSchleife.z > 0.5) {
    float innen = step(uSchleife.x, vRelS) * step(vRelS, uSchleife.y);
    float rand = max(linie((vRelS - uSchleife.x) / pxS, 2.0), linie((vRelS - uSchleife.y) / pxS, 2.0));
    c = mix(c, uKopfFarbe, 0.24 * innen);
    c = mix(c, uKopfFarbe, 0.85 * rand * step(0.4, fract(vWelt.x * 10.0)));
  }
  // Die Vergangenheit wird blass, aber kein Loch: Die Welle ist dort schon gebrochen und rollt unten aus dem Bild.
  float dKopfPx = (vRelS - uKopfRelS) / pxS;
  float vergangen = 1.0 - smoothstep(-0.5, 0.5, dKopfPx);
  vec3 grau = vec3(dot(c, vec3(0.299, 0.587, 0.114)));
  c = mix(c, mix(grau, c, 0.6) * 0.6, vergangen);
  // Gischt: Wo eine Welle eben gebrochen ist, schaeumt sie kurz auf - so hoch, wie sie war, in ihrer Bandfarbe.
  float gischt = vergangen * exp(min(vRelS - uKopfRelS, 0.0) / 0.09) * smoothstep(0.12, 0.55, vHoehe);
  c = mix(c, hell, 0.45 * gischt);
  for (int k = 0; k < 16; k++) {
    float st = uMarkeStaerke[k];
    if (st <= 0.0) continue;
    float dm = (vRelS - uMarke[k].w) / pxS;
    float kern = linie(dm, 2.5);
    if (k == 14) kern *= step(0.45, fract(vWelt.x * 12.0));
    c = mix(c, uGrund, 0.65 * st * linie(dm, 6.0));
    c = mix(c, uMarke[k].xyz, st * kern);
  }
  float kopf = max(linie(dKopfPx, 2.0), 0.35 * linie(dKopfPx, 9.0));
  c = mix(c, uKopfFarbe, clamp(kopf * (0.55 + 0.6 * vHoehe), 0.0, 1.0));
  float d = distance(vWelt, uAuge);
  float nebel = clamp((d - uNebel.x) / max(uNebel.y - uNebel.x, 1e-4), 0.0, 1.0);
  float dunst = max(0.7 * smoothstep(0.35, 1.0, nebel), uDunstFerne * vFerne);
  farbe = vec4(mix(c, uDunst, dunst), 1.0);
}
`;

/** Stil „Welle“, Himmel: ein Dreieck über das ganze Bild, ohne Tiefe. */
const HIMMEL_VS = `#version 300 es
precision highp float;
out float vY;
const vec2 ECKE[3] = vec2[3](vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
void main() {
  vec2 p = ECKE[gl_VertexID];
  vY = p.y;
  gl_Position = vec4(p, 0.0, 1.0);
}
`;

/**
 * Stil „Welle“, Himmel: der Grund wie in allen Stilen, nur am Horizont ein schmaler, nach beiden Seiten weich
 * auslaufender Schein Dunst.
 */
const HIMMEL_FS = `#version 300 es
precision highp float;
uniform vec3 uGrund;
uniform vec3 uDunst;
uniform float uHorizontY;       // NDC-y der hinteren Kante
in float vY;
out vec4 farbe;
void main() {
  float abstand = vY - uHorizontY;
  float schein = 0.28 * exp(-abs(abstand) * (abstand < 0.0 ? 16.0 : 8.0));
  farbe = vec4(mix(uGrund, uDunst, schein), 1.0);
}
`;

/**
 * Die fünf Programme der Stile „Fläche“ und „Linien“ in fertiger Form (Vertex- und Fragmenttext), nur lesend — für den
 * Aufbau und für statische Prüfungen der Texte. Reihenfolge wie in der Zeichenfolge.
 */
export const SHADERTEXTE = Object.freeze({
  landschaft: Object.freeze({ name: 'Landschaft', vertex: ATLAS + LANDSCHAFT_VS_RUMPF, fragment: LANDSCHAFT_FS }),
  schnitt: Object.freeze({ name: 'Schnittflächen', vertex: ATLAS + SCHNITT_VS_RUMPF, fragment: SCHNITT_FS }),
  band: Object.freeze({ name: 'Bänder', vertex: ATLAS + BAND_VS_RUMPF, fragment: BAND_FS }),
  kasten: Object.freeze({ name: 'Kasten', vertex: KASTEN_VS, fragment: KASTEN_FS }),
  kopf: Object.freeze({ name: 'Kopfscheibe', vertex: KOPF_VS, fragment: KOPF_FS }),
});

// ── Stil „Puls“: die schwingende Fläche ──────────────────────────────────────────────────────────────────────────
// RGBA16I ist nach OpenGL ES 3.0 (Tabelle der Formate, „color renderable“) ohne jede Erweiterung ein Zeichenziel —
// RGBA16F wäre es erst mit EXT_color_buffer_float. Ganze Zahlen sind nicht filterbar; gelesen wird nur mit texelFetch.

/** Ein Schritt der Wellengleichung, Vertexshader: ein Dreieck über das ganze Feld. */
const PULS_SCHRITT_VS = `#version 300 es
// Ein Dreieck ueber das ganze Feld, aus gl_VertexID (kein Eckpuffer).
void main() {
  vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
`;

/** Ein Schritt der Wellengleichung, Fragmentshader: je Texel und Feld ein Verlet-Schritt mit Schwamm und Quellen. */
const PULS_SCHRITT_FS = `#version 300 es
precision highp float;
precision highp int;
precision highp isampler2D;
uniform isampler2D uJetzt;     // Feld zum Schritt n (r tief, g mitte, b hoch)
uniform isampler2D uVor;       // Feld zum Schritt n - 1
uniform ivec2 uGroesse;        // Texel
uniform float uSkala;          // ganze Zahl je Feldeinheit
uniform float uC2;             // (c dt / dx)^2
uniform vec3 uHalt;            // 1 - Daempfung je Schritt, je Feld
uniform float uFeder;          // Rueckstellkraft je Schritt
uniform vec2 uRand;            // Breite des Schwamms in Texeln, Daempfung an der Kante
uniform vec4 uQuelle[6];       // x, y in Texeln, 1 / (2 sigma^2), Staerke je Schritt
out ivec4 neu;

// Welches Feld eine Quelle anstoesst: 0 tief, 1 und 2 mitte, 3 bis 5 hoch.
const vec3 FELD_DER_QUELLE[6] = vec3[6](vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), vec3(0.0, 1.0, 0.0),
                                       vec3(0.0, 0.0, 1.0), vec3(0.0, 0.0, 1.0), vec3(0.0, 0.0, 1.0));

vec3 lies(isampler2D t, ivec2 p) {
  return vec3(texelFetch(t, clamp(p, ivec2(0), uGroesse - 1), 0).rgb) / uSkala;
}

void main() {
  ivec2 p = ivec2(gl_FragCoord.xy);
  vec3 h = lies(uJetzt, p);
  vec3 vor = lies(uVor, p);
  vec3 lap = lies(uJetzt, p + ivec2(1, 0)) + lies(uJetzt, p - ivec2(1, 0))
           + lies(uJetzt, p + ivec2(0, 1)) + lies(uJetzt, p - ivec2(0, 1)) - 4.0 * h;
  vec2 m = vec2(p) + 0.5;
  float kante = min(min(m.x, float(uGroesse.x) - m.x), min(m.y, float(uGroesse.y) - m.y));
  float s = 1.0 - clamp(kante / uRand.x, 0.0, 1.0);
  vec3 f = h + (h - vor) * uHalt * (1.0 - uRand.y * s * s) + uC2 * lap - uFeder * h;
  for (int i = 0; i < 6; i++) {
    vec2 d = m - uQuelle[i].xy;
    f += FELD_DER_QUELLE[i] * (uQuelle[i].w * exp(-dot(d, d) * uQuelle[i].z));
  }
  neu = ivec4(clamp(f * uSkala, vec3(-32767.0), vec3(32767.0)), 0);
}
`;

/** Die Fläche, Vertexshader: das Feld als Gitter im Kasten, Höhe weich begrenzt, Normale und Energie je Ecke. */
const PULS_VS = `#version 300 es
precision highp float;
precision highp int;
precision highp isampler2D;
uniform isampler2D uFeld;      // neuestes Feld
uniform isampler2D uFeldVor;   // das Feld davor (fuer die Bewegung)
uniform ivec2 uGroesse;
uniform float uSkala;
uniform mat4 uMvp;
uniform vec3 uKasten;          // L, H, T
uniform vec3 uGewicht;         // Anteil je Feld an der Hoehe
uniform vec4 uForm;            // Ruhelage, Hub je Feldeinheit, Spielraum oben, unten (Anteile der Kastenhoehe)
uniform float uTraegheit;      // Gewicht der Bewegung in der Energie
out vec3 vWelt;
out vec3 vNormale;
out vec3 vEnergie;
out vec2 vLage;

vec3 feld(isampler2D t, ivec2 p) {
  return vec3(texelFetch(t, clamp(p, ivec2(0), uGroesse - 1), 0).rgb) / uSkala;
}

// Hoehe 0..1 im Kasten: Ruhelage plus ein weich begrenzter Ausschlag.
float hoehe(ivec2 p) {
  float d = dot(feld(uFeld, p), uGewicht) * uForm.y;
  float grenze = d > 0.0 ? uForm.z : uForm.w;
  return uForm.x + grenze * tanh(clamp(d / grenze, -6.0, 6.0));
}

void main() {
  int i = gl_VertexID >> 1;
  int j = gl_InstanceID + (gl_VertexID & 1);
  ivec2 p = ivec2(i, j);
  vec2 lage = vec2(p) / vec2(uGroesse - 1);
  float h = hoehe(p);
  float dx = uKasten.x / float(uGroesse.x - 1);
  float dz = uKasten.z / float(uGroesse.y - 1);
  float gx = (hoehe(p + ivec2(1, 0)) - hoehe(p - ivec2(1, 0))) * uKasten.y / (2.0 * dx);
  float gz = (hoehe(p + ivec2(0, 1)) - hoehe(p - ivec2(0, 1))) * uKasten.y / (2.0 * dz);
  vNormale = normalize(vec3(-gx, 1.0, -gz));
  vec3 f = feld(uFeld, p);
  vec3 b = f - feld(uFeldVor, p);
  vEnergie = f * f + uTraegheit * b * b;
  vec3 w = vec3(lage.x * uKasten.x, h * uKasten.y, lage.y * uKasten.z);
  vWelt = w;
  vLage = lage;
  gl_Position = uMvp * vec4(w, 1.0);
}
`;

/** Die Fläche, Fragmentshader: Bandfarbe nach der Bewegung der drei Felder, in Ruhe ein Hauch der Zonen, Licht, Glanz. */
const PULS_FS = `#version 300 es
precision highp float;
uniform vec3 uBand[3];         // Palette tief, mitte, hoch
uniform vec3 uGrund;
uniform vec3 uLicht;
uniform vec3 uAuge;
uniform vec2 uNebel;
uniform float uLeucht;
uniform vec3 uFarbGewicht;     // Gewicht jedes Felds in der Farbe: Die Hoehen sind kleine Tropfen, der Kick eine weite Welle
in vec3 vWelt;
in vec3 vNormale;
in vec3 vEnergie;
in vec2 vLage;
out vec4 farbe;

// Die Zonen der Quellen, auch in Ruhe zu ahnen: tief in der Mitte, mitte im inneren Ring, hoch aussen.
vec3 zone(vec2 lage) {
  float r = length((lage - 0.5) * 2.0);
  vec3 c = mix(uBand[0], uBand[1], smoothstep(0.2, 0.5, r));
  return mix(c, uBand[2], smoothstep(0.6, 0.9, r));
}

void main() {
  vec3 n = normalize(vNormale);
  vec3 e = max(vEnergie, vec3(0.0)) * uFarbGewicht;
  float summe = e.r + e.g + e.b;
  // Gemischt wird nach e^2.5: Das staerkste Band gibt die Farbe. Mit e^0.75 mischten sich gleich
  // starke Felder zu Braun, Oliv und Lila - Farben, die kein Band meinen.
  vec3 a = pow(e, vec3(2.5));
  vec3 band = (a.r * uBand[0] + a.g * uBand[1] + a.b * uBand[2]) / max(a.r + a.g + a.b, 1e-9);
  float leucht = 1.0 - exp(-summe * uLeucht);
  vec3 c = mix(uGrund + vec3(0.03) + zone(vLage) * 0.2, band, leucht);
  float licht = 0.35 + 0.75 * max(dot(n, uLicht), 0.0);
  vec3 sicht = normalize(uAuge - vWelt);
  float glanz = pow(max(dot(n, normalize(uLicht + sicht)), 0.0), 36.0);
  c = c * licht + glanz * (0.12 + 0.30 * leucht) * mix(vec3(1.0), band, 0.6);
  float d = distance(vWelt, uAuge);
  float nebel = clamp((d - uNebel.x) / max(uNebel.y - uNebel.x, 1e-4), 0.0, 1.0) * 0.12;
  farbe = vec4(mix(c, uGrund, nebel), 1.0);
}
`;

/**
 * Die Programme der drei weiteren Stile, je Stil zwei — eigens gebaut (`erzeugeZeichner`): Scheitert einer, bleiben die
 * anderen und Fläche und Linien unberührt. „Landschaft“ ersetzt in der Zeichenfolge `landschaft` und `schnitt` durch
 * `glatt` und `glattWand` (der Kasten und die Kopfscheibe bleiben), „Welle“ zeichnet nur Himmel und Wasser, „Puls“ seine
 * Schritte und die Fläche, ohne den Kasten.
 */
export const STILTEXTE = Object.freeze({
  landschaft: Object.freeze({
    glatt: Object.freeze({ name: 'Landschaft', vertex: ATLAS_GLATT + GLATT_KOPF + GLATT_VS_RUMPF, fragment: GLATT_FS }),
    glattWand: Object.freeze({ name: 'Landschaft, Wände', vertex: ATLAS_GLATT + GLATT_KOPF + GLATT_WAND_VS_RUMPF, fragment: GLATT_WAND_FS }),
  }),
  welle: Object.freeze({
    himmel: Object.freeze({ name: 'Welle, Himmel', vertex: HIMMEL_VS, fragment: HIMMEL_FS }),
    welle: Object.freeze({ name: 'Welle', vertex: ATLAS_GLATT + WELLE_VS_RUMPF, fragment: WELLE_FS }),
  }),
  puls: Object.freeze({
    schritt: Object.freeze({ name: 'Puls, Schritt', vertex: PULS_SCHRITT_VS, fragment: PULS_SCHRITT_FS }),
    flaeche: Object.freeze({ name: 'Puls, Fläche', vertex: PULS_VS, fragment: PULS_FS }),
  }),
});

/** Die Stile mit eigenen Programmen, in der Reihenfolge, in der sie nach dem Start gebaut werden. */
const EIGENE_STILE = Object.freeze(['landschaft', 'welle', 'puls']);

// ── Ersatzwerte ───────────────────────────────────────────────────────────────────────────────────────────────────
// Nur, wenn das Bildobjekt eine Farbe nicht trägt: die Displayfarben des dunklen Themas und die Originalpalette.

function hexKanaele(hex) {
  const v = parseInt(hex.slice(1), 16);
  return Object.freeze([((v >> 16) & 255) / 255, ((v >> 8) & 255) / 255, (v & 255) / 255]);
}

const ERSATZ = Object.freeze({
  grund: hexKanaele('#010409'),
  rand: hexKanaele('#30363d'),
  kante: hexKanaele('#6e7681'),
  schrift: hexKanaele('#c9d1d9'),
  kopf: hexKanaele('#d29922'),
  schlecht: hexKanaele('#f85149'),
  tief: hexKanaele('#1e5eff'),
  mitte: hexKanaele('#ff8a1e'),
  hoch: hexKanaele('#f0f0f0'),
});

/** Das feste Licht von links oben vorn, wenn das Bild keines trägt. */
const LICHT_ERSATZ = (() => {
  const l = Math.hypot(-0.35, 0.85, 0.4);
  return Object.freeze([-0.35 / l, 0.85 / l, 0.4 / l]);
})();

// ── Kleine Helfer ─────────────────────────────────────────────────────────────────────────────────────────────────

/**
 * Ersetzt `alt` genau einmal in einem Shadertext — sonst ein Fehler schon beim Laden des Moduls (die Tests laden es).
 * Eine Funktionsdeklaration: Sie gilt schon für die Shadertexte weiter oben.
 */
function genauEinmal(text, alt, neu) {
  const i = text.indexOf(alt);
  if (i < 0 || text.indexOf(alt, i + 1) >= 0) throw new Error('Shadertext: nicht genau einmal: ' + alt);
  return text.slice(0, i) + neu + text.slice(i + alt.length);
}

/** Eine endliche Zahl oder der Ersatz; `null`, Text und Wahrheitswerte zählen nicht als Zahl. */
function zahl(wert, ersatz) {
  return typeof wert === 'number' && Number.isFinite(wert) ? wert : ersatz;
}

/** Eine ganze Zahl (abgerundet) oder `NaN`. */
function ganz(wert) {
  return typeof wert === 'number' && Number.isFinite(wert) ? Math.floor(wert) : NaN;
}

function klemme(x, a, b) {
  return x < a ? a : x > b ? b : x;
}

function kuerze(text, n) {
  const t = String(text ?? '').replace(/\s+/g, ' ').trim();
  return t.length > n ? t.slice(0, n - 1) + '…' : t;
}

/**
 * Schreibt eine Farbe als drei Kanäle 0…1 nach `ziel[i…i+2]`. Verstanden werden `[r, g, b]` in 0…1 (der Vertrag des
 * Bildobjekts), `[r, g, b]` in 0…255, `#rrggbb` und `rgb(r, g, b)`; alles andere nimmt den Ersatz.
 */
function farbeNach(ziel, i, wert, ersatz) {
  let r = NaN;
  let g = NaN;
  let b = NaN;
  if (wert && typeof wert === 'object' && wert.length >= 3) {
    r = Number(wert[0]);
    g = Number(wert[1]);
    b = Number(wert[2]);
    if (r > 1 || g > 1 || b > 1) {
      r /= 255;
      g /= 255;
      b /= 255;
    }
  } else if (typeof wert === 'string') {
    const t = wert.trim();
    const hex = /^#([0-9a-f]{6})$/i.exec(t);
    const rgb = hex ? null : /^rgba?\(\s*([\d.]+)[\s,]+([\d.]+)[\s,]+([\d.]+)/i.exec(t);
    if (hex) {
      const v = parseInt(hex[1], 16);
      r = ((v >> 16) & 255) / 255;
      g = ((v >> 8) & 255) / 255;
      b = (v & 255) / 255;
    } else if (rgb) {
      r = Number(rgb[1]) / 255;
      g = Number(rgb[2]) / 255;
      b = Number(rgb[3]) / 255;
    }
  }
  if (!(Number.isFinite(r) && Number.isFinite(g) && Number.isFinite(b))) {
    r = ersatz[0];
    g = ersatz[1];
    b = ersatz[2];
  }
  ziel[i] = klemme(r, 0, 1);
  ziel[i + 1] = klemme(g, 0, 1);
  ziel[i + 2] = klemme(b, 0, 1);
}

/** Drei Zahlen aus `[x, y, z]` nach `ziel[0…2]`; `false` (und nichts geschrieben), wenn sie nicht stimmen. */
function vektorNach(ziel, wert) {
  const gut = Boolean(wert) && typeof wert === 'object' && wert.length >= 3
    && Number.isFinite(wert[0]) && Number.isFinite(wert[1]) && Number.isFinite(wert[2]);
  if (!gut) return false;
  ziel[0] = wert[0];
  ziel[1] = wert[1];
  ziel[2] = wert[2];
  return true;
}

/**
 * Füllt ein festes Feld aus einer Liste von Zahlen oder Objekten mit `feld` (`dbTicks()` liefert `{y}`, `hzTicks()`
 * liefert `{z}`); gibt die Zahl der gültigen Einträge zurück.
 */
function listeNach(ziel, liste, feld) {
  ziel.fill(0);
  if (!liste || typeof liste.length !== 'number') return 0;
  let n = 0;
  for (let i = 0; i < liste.length && n < ziel.length; i++) {
    const e = liste[i];
    const v = typeof e === 'number' ? e : e && typeof e === 'object' ? e[feld] : NaN;
    if (Number.isFinite(v)) ziel[n++] = v;
  }
  return n;
}

// ── Aufbau ────────────────────────────────────────────────────────────────────────────────────────────────────────

/** Uniform-Orte eines gelinkten Programms nach Grundnamen (`uMarke[0]` heißt hier `uMarke`). */
function orteVon(gl, p) {
  const orte = {};
  const n = Number(gl.getProgramParameter(p, gl.ACTIVE_UNIFORMS)) || 0;
  for (let i = 0; i < n; i++) {
    const aktiv = gl.getActiveUniform(p, i);
    if (!aktiv) continue;
    const name = aktiv.name.endsWith('[0]') ? aktiv.name.slice(0, -3) : aktiv.name;
    orte[name] = gl.getUniformLocation(p, aktiv.name);
  }
  return orte;
}

/**
 * Übersetzt und linkt Programme, ohne nach dem Ergebnis zu fragen: Bis zur ersten Frage darf der Treiber nebeneinander
 * und im Hintergrund übersetzen. `vollendeProgramme` fragt danach.
 *
 * @returns {{ok: true, roh: object[]} | {ok: false, text: string}}
 */
function starteProgramme(gl, texte) {
  const roh = [];
  for (const [schluessel, text] of Object.entries(texte)) {
    const vs = gl.createShader(gl.VERTEX_SHADER);
    const fs = gl.createShader(gl.FRAGMENT_SHADER);
    const p = gl.createProgram();
    if (!vs || !fs || !p) {
      for (const r of roh) { gl.deleteShader(r.vs); gl.deleteShader(r.fs); gl.deleteProgram(r.p); }
      return { ok: false, text: 'Die 3D-Grafik ließ sich nicht aufbauen — der Grafikkontext ist verloren.' };
    }
    gl.shaderSource(vs, text.vertex);
    gl.compileShader(vs);
    gl.shaderSource(fs, text.fragment);
    gl.compileShader(fs);
    gl.attachShader(p, vs);
    gl.attachShader(p, fs);
    gl.linkProgram(p);
    roh.push({ schluessel, name: text.name, vs, fs, p });
  }
  return { ok: true, roh };
}

/**
 * Ob der Treiber mit allen Programmen fertig ist — gefragt, ohne zu warten (`KHR_parallel_shader_compile`): `true` oder
 * `false`. Ohne die Erweiterung, oder wenn die Antwort kein Wahrheitswert ist, weiß es nur die blockierende Frage nach
 * `LINK_STATUS`: dann `null`.
 */
function fertigGelinkt(gl, roh, parallel) {
  if (!parallel) return null;
  let fertig = true;
  for (const r of roh) {
    const a = gl.getProgramParameter(r.p, parallel.COMPLETION_STATUS_KHR);
    if (typeof a !== 'boolean') return null;
    if (!a) fertig = false;
  }
  return fertig;
}

/** Übersetzt und linkt alle Programme der Liste und fragt dann nach dem Ergebnis (der Grundbau beim Start). */
function baueProgramme(gl, texte = SHADERTEXTE) {
  const start = starteProgramme(gl, texte);
  return start.ok ? vollendeProgramme(gl, start.roh) : start;
}

/**
 * Fragt nach dem Ergebnis gestarteter Programme — wartet also, bis der Treiber fertig ist —, liest die Uniform-Orte und
 * gibt die Shader frei. Scheitert eines, sind alle verworfen.
 *
 * @returns {{ok: true, programme: Object<string, {p: WebGLProgram, o: Object}>} | {ok: false, text: string}}
 */
function vollendeProgramme(gl, roh) {
  const programme = {};
  let fehler = '';
  for (const r of roh) {
    if (!fehler && !gl.getProgramParameter(r.p, gl.LINK_STATUS)) {
      const protokoll = [gl.getShaderInfoLog(r.vs), gl.getShaderInfoLog(r.fs), gl.getProgramInfoLog(r.p)]
        .map((t) => String(t ?? '').trim())
        .filter(Boolean)
        .join(' · ');
      fehler = r.name + ': ' + (protokoll || (gl.isContextLost() ? 'der Grafikkontext ist verloren' : 'ohne Meldung des Treibers'));
    }
    if (!fehler) programme[r.schluessel] = { p: r.p, o: orteVon(gl, r.p) };
    gl.detachShader(r.p, r.vs);
    gl.detachShader(r.p, r.fs);
    gl.deleteShader(r.vs);
    gl.deleteShader(r.fs);
  }
  if (fehler) {
    for (const r of roh) gl.deleteProgram(r.p);
    return { ok: false, text: 'Die 3D-Grafik ließ sich nicht aufbauen — ' + kuerze(fehler, 400) };
  }
  return { ok: true, programme };
}

/** Was der Kontext kann, einmal nach dem Aufbau gelesen: Ein verlorener Kontext antwortet auf nichts mehr. */
function liesKenndaten(gl) {
  let renderer = '';
  try {
    const ext = gl.getExtension('WEBGL_debug_renderer_info');
    const unmaskiert = ext ? gl.getParameter(ext.UNMASKED_RENDERER_WEBGL) : null;
    renderer = String(unmaskiert ?? gl.getParameter(gl.RENDERER) ?? '');
  } catch {
    renderer = '';
  }
  // Die Proben des festen Puffers: Die unterstützten Zahlen für RGB8 kommen absteigend (OpenGL ES 3.0,
  // getInternalformativ Samples); genommen wird die größte bis PROBEN_WUNSCH und bis MAX_SAMPLES.
  let proben = 0;
  try {
    const max = Number(gl.getParameter(gl.MAX_SAMPLES)) || 0;
    const liste = gl.getInternalformatParameter(gl.RENDERBUFFER, gl.RGB8, gl.SAMPLES);
    proben = Array.from(liste ?? []).find((n) => n <= PROBEN_WUNSCH && n <= max) ?? 0;
  } catch {
    proben = 0;
  }
  return {
    renderer,
    maxEbenen: Number(gl.getParameter(gl.MAX_ARRAY_TEXTURE_LAYERS)) || 0,
    maxTextur: Number(gl.getParameter(gl.MAX_TEXTURE_SIZE)) || 0,
    proben,
  };
}

/**
 * Ebenen und Offsets des Atlas für `[C0, C1, C2, C3]`: je Stufe `ceil(C_k / 2048)` Ebenen, mindestens eine,
 * fortlaufend; `null`, wenn die Summe über `grenze` liegt oder eine Zahl nicht stimmt.
 */
function atlasPlan(spalten, grenze) {
  if (!spalten || typeof spalten.length !== 'number' || spalten.length < 4) return null;
  const c = new Int32Array(4);
  const o = new Int32Array(4);
  let summe = 0;
  for (let k = 0; k < 4; k++) {
    const ck = ganz(spalten[k]);
    if (!(ck >= 0)) return null;
    c[k] = ck;
    o[k] = summe;
    summe += Math.max(1, Math.ceil(ck / EBENE_SPALTEN));
  }
  if (summe > grenze) return null;
  return { spalten: c, offsets: o, ebenen: summe };
}

// ── Der Zeichner ──────────────────────────────────────────────────────────────────────────────────────────────────

/**
 * Legt den WebGL-2-Kontext auf `canvas` an und baut alle Programme.
 *
 * @param {HTMLCanvasElement} canvas
 * @param {{beiVerlust?: () => void, beiZurueck?: (ergebnis: {ok: boolean, grund?: string, text?: string}) => void}} [optionen]
 *   `beiVerlust` läuft im Ereignis `webglcontextlost`; `beiZurueck` nach dem Neuaufbau im Ereignis
 *   `webglcontextrestored`. Programme, VAO und ein leerer Atlas derselben Größe stehen dann schon wieder — die Daten
 *   schreibt der Aufrufer aus seiner CPU-Kopie zurück; den festen Puffer legt das nächste Bild an. Neu abgerufen wird
 *   nichts.
 * @returns {{ok: true, zeichner: object} | {ok: false, grund: 'fehlt'|'fehler', text: string}}
 */
export function erzeugeZeichner(canvas, { beiVerlust, beiZurueck } = {}) {
  if (!canvas || typeof canvas.getContext !== 'function') return { ok: false, grund: 'fehlt', text: OHNE_WEBGL2 };

  // Der Grund einer Absage kommt als Ereignis, noch während getContext läuft.
  let absage = '';
  const merkeAbsage = (e) => { absage = String(e?.statusMessage ?? ''); };
  canvas.addEventListener('webglcontextcreationerror', merkeAbsage);
  let gl = null;
  try {
    gl = canvas.getContext('webgl2', KONTEXT_MERKMALE);
  } catch {
    gl = null;
  }
  canvas.removeEventListener('webglcontextcreationerror', merkeAbsage);
  if (!gl) {
    return { ok: false, grund: 'fehlt', text: absage ? OHNE_WEBGL2 + ' (' + kuerze(absage, 160) + ')' : OHNE_WEBGL2 };
  }

  const verlustHilfe = gl.getExtension('WEBGL_lose_context');
  // Fragen, ob der Treiber fertig gelinkt hat, ohne auf ihn zu warten (Khronos: COMPLETION_STATUS_KHR = 0x91B1).
  // Geholt in `aufbauen()`: Nach einer Wiederherstellung ist eine Erweiterung erst wieder an, wenn man sie neu holt.
  let parallel = null;
  let verloren = gl.isContextLost();
  let verworfen = false;
  /** @type {Object<string, {p: WebGLProgram, o: Object}> | null} */
  let programme = null;
  let vao = null;
  let atlas = null;
  /**
   * Der zweite Atlas (Stile „Landschaft“ und „Welle“): dieselbe Form, aber RG8 — Kanal R die geglättete Landschaft,
   * Kanal G die Wellenhöhe; `null`, wenn die GPU ihn verweigert (dann lesen beide den ersten).
   */
  let glatt = null;
  /** Die Spalten der letzten Anlage: Nach einem Kontextverlust entsteht der Atlas mit derselben Größe neu. */
  let atlasWunsch = null;
  let kenndaten = { renderer: '', maxEbenen: 0, maxTextur: 0, proben: 0 };
  /**
   * Die Programme der drei weiteren Stile, je Stil `{zustand, programme, fehler, roh, seitMs}`: 'ungebaut', 'baut'
   * (übersetzt und gelinkt, noch nicht abgefragt — `roh`), 'bereit' oder 'fehler'. Gebaut wird gleich nach dem Grundbau
   * (`starteStile`), abgefragt in `stileVorbereiten` oder spätestens beim ersten Bild des Stils.
   */
  const stilBau = {};
  for (const name of EIGENE_STILE) stilBau[name] = { zustand: 'ungebaut', programme: null, fehler: '', roh: null, seitMs: 0 };
  /**
   * Der feste Puffer: `b` × `h` wie der Puffer der Seite, `proben` 0 heißt ohne Mehrfachabtastung, `fMs` null heißt
   * „keiner“ (dann zeichnet `zeichne()` direkt). `b` 0 heißt: beim nächsten Bild anlegen.
   */
  const puffer = { b: 0, h: 0, proben: 0, fMs: null, farbeMs: null, tiefeMs: null, fEin: null, farbeEin: null };
  /** Das helle Erscheinungsbild: Der Wandler löst in dasselbe Format auf wie der feste Puffer (RGB8). */
  const hellwandler = erzeugeHellwandler(gl, gl.RGB8);
  /** Ob das laufende Bild für das helle Erscheinungsbild aufgelöst wird (`bild.farben.hell`). */
  let hellJetzt = false;

  // Feste Felder für die Uniforms: Ein Bild legt nichts Neues an.
  const offsets = new Int32Array(4);
  const spaltenJeStufe = new Int32Array(4);
  const farben = new Float32Array(18);   // grund, rand, kante, schrift, kopf, schlecht
  const band = new Float32Array(9);
  const auge = new Float32Array(3);
  const licht = new Float32Array(3);
  const glanzLicht = new Float32Array(3);
  const dunst = new Float32Array(3);
  const schnittSpalten = new Int32Array(4);
  const schnittLage = new Float32Array(4);
  const dbY = new Float32Array(8);
  const hzZ = new Float32Array(10);
  const markeLeer = new Float32Array(64);
  for (let i = 3; i < 64; i += 4) markeLeer[i] = FERN;
  const staerkeLeer = new Float32Array(16);
  const ausschlagLeer = new Float32Array(32);
  const verlaufErsatz = new Float32Array(99).fill(0.2);
  const pixel = new Uint8Array(4);
  const gitter = { stufe: 0, morph: 0, basis: 0, punkte: 0, basisRelS: 0, spalteS: 1 };
  const grat = { anzahl: 0, stufe: 0, buendel: 1, erste: 0, paritaet: 0, ersteRelS: 0, abstandS: 1, feinAnteil: 1 };
  /** Das Feld des Stils „Puls“ aus drei Texturen. */
  let feld = null;
  const nullen = new Int32Array(4);

  function grenzeEbenen() {
    return Math.min(kenndaten.maxEbenen > 0 ? kenndaten.maxEbenen : EBENEN_GRENZE, EBENEN_GRENZE);
  }

  /**
   * Eine Arraytextur nach dem Plan an der aktiven Einheit, im Format `format` (R8 der Atlas, RG8 der zweite); frisch ist
   * sie genullt, und 0 heißt „fehlt“. Sonst null.
   */
  function neueArraytextur(plan, format) {
    gl.getError();
    const textur = gl.createTexture();
    if (!textur) return null;
    gl.bindTexture(gl.TEXTURE_2D_ARRAY, textur);
    gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.texStorage3D(gl.TEXTURE_2D_ARRAY, 1, format, ZEILEN, EBENE_SPALTEN, plan.ebenen);
    if (gl.getError() !== gl.NO_ERROR) {
      gl.deleteTexture(textur);
      return null;
    }
    return textur;
  }

  /** Legt beide Atlanten nach einem fertigen Plan an; `false` nur, wenn der erste nicht entsteht. */
  function legeAtlasAn(plan) {
    if (atlas) gl.deleteTexture(atlas);
    if (glatt) gl.deleteTexture(glatt);
    atlas = null;
    glatt = null;
    gl.activeTexture(gl.TEXTURE0);
    const textur = neueArraytextur(plan, gl.R8);
    if (!textur) return false;
    // Der zweite erst danach: Ist der Speicher knapp, geht er leer aus, nicht der erste.
    gl.activeTexture(gl.TEXTURE1);
    glatt = neueArraytextur(plan, gl.RG8);
    gl.activeTexture(gl.TEXTURE0);
    atlas = textur;
    offsets.set(plan.offsets);
    spaltenJeStufe.set(plan.spalten);
    return true;
  }

  /**
   * Schreibt `anzahl` Spalten der Stufe `stufe` ab `spalteVon` in eine Textur nach dem Plan des Atlas (Einheit `einheit`,
   * danach wieder Einheit 0); `bytes` hält je Spalte 128 Zeilen zu `kanaele` Bytes (1: RED, 2: RG). Über eine
   * Ebenengrenze wird in Teilen geschrieben; was über die Spalten der Stufe hinausginge, fällt weg.
   */
  function schreibeSpalten(textur, einheit, kanaele, stufe, spalteVon, anzahl, bytes) {
    if (verworfen || verloren || !textur) return false;
    const k = ganz(stufe);
    if (!(k >= 0 && k <= 3) || !(bytes instanceof Uint8Array)) return false;
    let c = ganz(spalteVon);
    if (!(c >= 0)) return false;
    const jeSpalte = ZEILEN * kanaele;
    let n = Math.min(ganz(anzahl), spaltenJeStufe[k] - c, Math.floor(bytes.length / jeSpalte));
    if (!(n > 0)) return false;
    const format = kanaele === 2 ? gl.RG : gl.RED;
    gl.activeTexture(einheit);
    gl.bindTexture(gl.TEXTURE_2D_ARRAY, textur);
    let quelle = 0;
    while (n > 0) {
      const inEbene = c % EBENE_SPALTEN;
      const teil = Math.min(n, EBENE_SPALTEN - inEbene);
      const ebene = offsets[k] + Math.floor(c / EBENE_SPALTEN);
      gl.texSubImage3D(gl.TEXTURE_2D_ARRAY, 0, 0, inEbene, ebene, ZEILEN, teil, 1, format, gl.UNSIGNED_BYTE,
        bytes.subarray(quelle * jeSpalte, (quelle + teil) * jeSpalte));
      c += teil;
      quelle += teil;
      n -= teil;
    }
    if (einheit !== gl.TEXTURE0) gl.activeTexture(gl.TEXTURE0);
    return true;
  }

  /** Gibt den festen Puffer frei (nicht bei verlorenem Kontext: Dann ist er schon weg). */
  function loescheZiel() {
    if (!verloren && !gl.isContextLost()) {
      for (const f of [puffer.fMs, puffer.fEin]) if (f) gl.deleteFramebuffer(f);
      for (const r of [puffer.farbeMs, puffer.tiefeMs, puffer.farbeEin]) if (r) gl.deleteRenderbuffer(r);
    }
    puffer.fMs = null;
    puffer.farbeMs = null;
    puffer.tiefeMs = null;
    puffer.fEin = null;
    puffer.farbeEin = null;
  }

  /** Ein Versuch, den festen Puffer mit `proben` Proben anzulegen; `true`, wenn er vollständig ist. */
  function versucheZiel(b, h, proben) {
    const rb = (format, n) => {
      const r = gl.createRenderbuffer();
      gl.bindRenderbuffer(gl.RENDERBUFFER, r);
      if (n > 0) gl.renderbufferStorageMultisample(gl.RENDERBUFFER, n, format, b, h);
      else gl.renderbufferStorage(gl.RENDERBUFFER, format, b, h);
      return r;
    };
    gl.getError();
    puffer.farbeMs = rb(gl.RGB8, proben);
    puffer.tiefeMs = rb(gl.DEPTH_COMPONENT24, proben);
    puffer.fMs = gl.createFramebuffer();
    gl.bindFramebuffer(gl.FRAMEBUFFER, puffer.fMs);
    gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.RENDERBUFFER, puffer.farbeMs);
    gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.RENDERBUFFER, puffer.tiefeMs);
    let ok = gl.checkFramebufferStatus(gl.FRAMEBUFFER) === gl.FRAMEBUFFER_COMPLETE;
    if (ok && proben > 0) {
      // Das Ziel der Auflösung: gleiches Format, eine Probe.
      puffer.farbeEin = rb(gl.RGB8, 0);
      puffer.fEin = gl.createFramebuffer();
      gl.bindFramebuffer(gl.FRAMEBUFFER, puffer.fEin);
      gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.RENDERBUFFER, puffer.farbeEin);
      ok = gl.checkFramebufferStatus(gl.FRAMEBUFFER) === gl.FRAMEBUFFER_COMPLETE;
    }
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.bindRenderbuffer(gl.RENDERBUFFER, null);
    return ok && gl.getError() === gl.NO_ERROR;
  }

  /**
   * Legt den festen Puffer in `b` × `h` an — erst mit den Proben aus den Kenndaten, dann ohne. Geht beides nicht, bleibt
   * `fMs` null und `zeichne()` zeichnet direkt in den Puffer der Seite. Nur bei einer neuen Größe oder nach einem
   * Kontextverlust, nie beim Wechsel einer Qualitätsstufe.
   */
  function legeZielAn(b, h) {
    loescheZiel();
    puffer.b = b;
    puffer.h = h;
    puffer.proben = 0;
    for (const proben of kenndaten.proben > 0 ? [kenndaten.proben, 0] : [0]) {
      if (versucheZiel(b, h, proben)) { puffer.proben = proben; return true; }
      loescheZiel();
    }
    return false;
  }

  /** Startet den Bau der Programme der drei weiteren Stile, ohne nach dem Ergebnis zu fragen. */
  function starteStile() {
    for (const name of EIGENE_STILE) {
      const s = stilBau[name];
      if (s.zustand !== 'ungebaut') continue;
      const start = starteProgramme(gl, STILTEXTE[name]);
      if (start.ok) {
        s.zustand = 'baut';
        s.roh = start.roh;
        s.seitMs = performance.now();
      } else {
        s.zustand = 'fehler';
        s.fehler = start.text;
      }
    }
  }

  /** Fragt den Bau eines Stils ab (wartet also, falls der Treiber noch übersetzt) — einmal; ein Fehler bleibt beim Stil. */
  function vollendeStil(name) {
    const s = stilBau[name];
    if (s.zustand === 'ungebaut') {
      const start = starteProgramme(gl, STILTEXTE[name]);
      if (!start.ok) { s.zustand = 'fehler'; s.fehler = start.text; return; }
      s.roh = start.roh;
    }
    if (!s.roh) return;
    const bau = vollendeProgramme(gl, s.roh);
    s.roh = null;
    if (bau.ok) {
      s.zustand = 'bereit';
      s.programme = bau.programme;
    } else {
      s.zustand = 'fehler';
      s.fehler = bau.text;
    }
  }

  /** Die Programme eines Stils für dieses Bild — `null`, wenn er gescheitert ist (der Satz steht in `info()`). */
  function stilProgramme(name) {
    const s = stilBau[name];
    if (s.zustand === 'ungebaut' || s.zustand === 'baut') vollendeStil(name);
    return s.zustand === 'bereit' ? s.programme : null;
  }

  /** Mit dem Kontext sind die Programme aller Stile weg: Sie werden neu gebaut, wenn die Seite wieder vorbereitet. */
  function vergissStile() {
    for (const name of EIGENE_STILE) {
      Object.assign(stilBau[name], { zustand: 'ungebaut', programme: null, fehler: '', roh: null, seitMs: 0 });
    }
  }

  function loescheFeld() {
    if (feld && !verloren && !gl.isContextLost()) {
      for (const f of feld.fbos) if (f) gl.deleteFramebuffer(f);
      for (const t of feld.texturen) if (t) gl.deleteTexture(t);
    }
    feld = null;
  }

  /** Drei Texturen RGBA16I in `b` × `h` mit je einem Ziel, genullt; `false`, wenn die GPU sie nicht annimmt. */
  function legeFeldAn(b, h) {
    loescheFeld();
    gl.getError();
    feld = { texturen: [], fbos: [], n: 0, b, h };
    let ok = true;
    for (let i = 0; i < 3 && ok; i++) {
      const t = gl.createTexture();
      const f = gl.createFramebuffer();
      feld.texturen.push(t);
      feld.fbos.push(f);
      if (!t || !f) { ok = false; break; }
      gl.activeTexture(gl.TEXTURE1);
      gl.bindTexture(gl.TEXTURE_2D, t);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
      gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA16I, b, h);
      gl.bindFramebuffer(gl.FRAMEBUFFER, f);
      gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, t, 0);
      ok = gl.checkFramebufferStatus(gl.FRAMEBUFFER) === gl.FRAMEBUFFER_COMPLETE;
      // Ein ganzzahliges Ziel leert nur clearBufferiv; clear() wiese WebGL hier ab.
      if (ok) gl.clearBufferiv(gl.COLOR, 0, nullen);
    }
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.bindTexture(gl.TEXTURE_2D, null);
    gl.activeTexture(gl.TEXTURE0);
    if (!ok || gl.getError() !== gl.NO_ERROR) {
      loescheFeld();
      stilBau.puls.zustand = 'fehler';
      stilBau.puls.fehler = 'Das Feld des Stils „Puls“ ließ sich auf dieser Grafikkarte nicht anlegen (RGBA16I).';
      return false;
    }
    return true;
  }

  /**
   * Die Schritte eines Bilds, vor dem Zeichnen und in den Zielen des Felds (`w` ist `bild.puls`, `pp` die Programme des
   * Stils): Je Schritt ein Dreieck über das ganze Feld, die drei Texturen tauschen danach die Rollen. `false`, wenn es
   * kein Feld gibt.
   */
  function schwinge(w, pp) {
    const fb = ganz(w.feld?.breite);
    const fh = ganz(w.feld?.hoehe);
    // Ein Feld, das die GPU einmal abgewiesen hat, wird nicht in jedem Bild neu versucht: Der Satz steht in info().
    if (!(fb >= 4 && fh >= 4) || stilBau.puls.zustand === 'fehler') return false;
    // Die Schere aus dem letzten Bild begrenzte sonst auch clearBufferiv und die Schritte.
    gl.disable(gl.SCISSOR_TEST);
    gl.disable(gl.BLEND);
    gl.disable(gl.DEPTH_TEST);
    if ((!feld || feld.b !== fb || feld.h !== fh) && !legeFeldAn(fb, fh)) return false;
    if (w.leeren === true) {
      for (const f of feld.fbos) {
        gl.bindFramebuffer(gl.FRAMEBUFFER, f);
        gl.clearBufferiv(gl.COLOR, 0, nullen);
      }
      feld.n = 0;
    }
    const schritte = klemme(ganz(w.schritte) || 0, 0, PULS_SCHRITTE_GRENZE);
    const quellen = w.quellen;
    if (schritte > 0 && quellen instanceof Float32Array && quellen.length >= schritte * PULS_QUELLWERTE) {
      const ps = pp.schritt;
      const o = ps.o;
      const ph = w.physik ?? {};
      const halt = ph.halt ?? [];
      // Steht das Deck, bremst die Seite (bremse < 1): Die Fläche beruhigt sich, statt lange nachzuschwingen.
      const bremse = klemme(zahl(w.bremse, 1), 0.5, 1);
      gl.useProgram(ps.p);
      gl.viewport(0, 0, fb, fh);
      gl.uniform1i(o.uJetzt, 1);
      gl.uniform1i(o.uVor, 2);
      gl.uniform2i(o.uGroesse, fb, fh);
      gl.uniform1f(o.uSkala, Math.max(1, zahl(ph.skala, 4096)));
      gl.uniform1f(o.uC2, klemme(zahl(ph.courant2, 0.36), 0, 0.49));
      gl.uniform3f(o.uHalt, klemme(zahl(halt[0], 0.98), 0, 1) * bremse, klemme(zahl(halt[1], 0.98), 0, 1) * bremse,
        klemme(zahl(halt[2], 0.98), 0, 1) * bremse);
      gl.uniform1f(o.uFeder, klemme(zahl(ph.feder, 0), 0, 0.05));
      gl.uniform2f(o.uRand, Math.max(1, zahl(ph.randTexel, 12)), klemme(zahl(ph.randDaempfung, 0.1), 0, 1));
      for (let s = 0; s < schritte; s++) {
        const vor = feld.n;
        const jetzt = (feld.n + 1) % 3;
        const neu = (feld.n + 2) % 3;
        gl.activeTexture(gl.TEXTURE1);
        gl.bindTexture(gl.TEXTURE_2D, feld.texturen[jetzt]);
        gl.activeTexture(gl.TEXTURE2);
        gl.bindTexture(gl.TEXTURE_2D, feld.texturen[vor]);
        gl.bindFramebuffer(gl.FRAMEBUFFER, feld.fbos[neu]);
        gl.uniform4fv(o.uQuelle, quellen, s * PULS_QUELLWERTE, PULS_QUELLWERTE);
        gl.drawArrays(gl.TRIANGLES, 0, 3);
        feld.n = jetzt;
      }
      gl.activeTexture(gl.TEXTURE0);
    }
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    return true;
  }

  /** Programme, VAO, Kenndaten und — nach einem Verlust — der leere Atlas der letzten Größe. */
  function aufbauen() {
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
    const bau = baueProgramme(gl);
    if (!bau.ok) return { ok: false, grund: 'fehler', text: bau.text };
    programme = bau.programme;
    vao = gl.createVertexArray();
    gl.bindVertexArray(vao);
    kenndaten = liesKenndaten(gl);
    parallel = gl.getExtension('KHR_parallel_shader_compile');
    atlas = null;
    glatt = null;
    if (atlasWunsch) {
      const plan = atlasPlan(atlasWunsch, grenzeEbenen());
      if (!plan || !legeAtlasAn(plan)) atlasWunsch = null;
    }
    return { ok: true };
  }

  function beiKontextVerlust(e) {
    // Ohne preventDefault gibt der Browser den Kontext nie zurück.
    e.preventDefault();
    verloren = true;
    programme = null;
    vao = null;
    atlas = null;
    glatt = null;
    // Mit dem Kontext sind auch die Programme der Stile und das Feld des Pulses weg; neu gebaut wird nach der
    // Wiederherstellung (stileVorbereiten, spätestens das erste Bild des Stils).
    vergissStile();
    loescheFeld();
    // Der feste Puffer ist mit dem Kontext weg; das erste Bild nach der Wiederherstellung legt ihn neu an.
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
    if (!ergebnis.ok) programme = null;
    if (typeof beiZurueck === 'function') beiZurueck(ergebnis);
  }

  const erster = aufbauen();
  if (!erster.ok) return erster;
  canvas.addEventListener('webglcontextlost', beiKontextVerlust);
  canvas.addEventListener('webglcontextrestored', beiKontextZurueck);

  /**
   * 8 — Aus dem festen Puffer in den der Seite: auflösen (gleiches Rechteck), dann skalieren. Ohne festen Puffer steht
   * das Bild schon im Puffer der Seite.
   */
  function aufloesen(mitZiel, bw, bh, vb, vh) {
    if (!mitZiel) return;
    gl.disable(gl.SCISSOR_TEST);
    // Helles Erscheinungsbild: Der Wandler löst auf, skaliert und kehrt dabei die Helligkeit um. Geht es nicht, folgt
    // der gewohnte Weg.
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

  // ── Uniforms je Programm ────────────────────────────────────────────────────────────────────────────────────────

  function setzeAtlasUniforms(o, stufe, morph, bodenByte, einheit = 0) {
    gl.uniform1i(o.uAtlas, einheit);
    gl.uniform1iv(o.uOffset, offsets);
    gl.uniform1iv(o.uSpalten, spaltenJeStufe);
    gl.uniform1f(o.uBodenByte, bodenByte);
    gl.uniform1i(o.uStufe, stufe);
    gl.uniform1f(o.uMorph, morph);
  }

  function setzeBandfarben(o, tiefMitte, mitteHoch, weich) {
    gl.uniform3fv(o.uBand, band);
    gl.uniform2f(o.uBandZeile, tiefMitte, mitteHoch);
    gl.uniform1f(o.uBandWeich, weich);
  }

  /** Gitterplan lesen; die Schnittflächen rechnet der Zeichner selbst aus denselben Größen. */
  function liesGitter(g, spanneS) {
    if (!g || typeof g !== 'object') return null;
    const basis = ganz(g.basis);
    let punkte = ganz(g.punkte);
    if (!(punkte >= 0) && Number.isFinite(g.letzte)) punkte = Math.floor(g.letzte) - basis + 1;
    const basisRelS = zahl(g.basisRelS, NaN);
    const spalteS = zahl(g.spalteS, NaN);
    if (!(basis >= 0) || !(punkte >= 2) || !Number.isFinite(basisRelS) || !(spalteS > 0)) return null;
    gitter.punkte = Math.min(punkte, PUNKTE_MAX);
    gitter.basis = basis;
    gitter.basisRelS = basisRelS;
    gitter.spalteS = spalteS;
    gitter.stufe = klemme(ganz(g.stufe) || 0, 0, 3);
    gitter.morph = klemme(zahl(g.morph, 0), 0, 1);
    // Links: an der Kastenkante zwischen basis und basis + 1 gemischt, sonst an der Mitte der ersten Spalte.
    schnittSpalten[0] = basis;
    schnittSpalten[1] = basisRelS < 0 ? basis + 1 : basis;
    schnittLage[0] = Math.max(0, basisRelS);
    schnittLage[1] = basisRelS < 0 ? klemme(-basisRelS / spalteS, 0, 1) : 0;
    // Rechts: dasselbe mit der letzten Spalte und ihrer linken Nachbarin.
    const letzte = basis + gitter.punkte - 1;
    const relLetzte = basisRelS + (letzte - basis) * spalteS;
    schnittSpalten[2] = letzte;
    schnittSpalten[3] = letzte - 1;
    schnittLage[2] = relLetzte > spanneS ? spanneS : relLetzte;
    schnittLage[3] = relLetzte > spanneS ? klemme((relLetzte - spanneS) / spalteS, 0, 1) : 0;
    return gitter;
  }

  /**
   * Gratplan lesen. Verstanden werden die Namen der Uniforms (`gratStufe`, `gratBuendel`, `gratErste`,
   * `gratParitaet`, `gratErsteRelS`, `gratAbstandS`) und die des Plans (`W`, `erste0`, `ersteRelS`, `abstandS`,
   * `feinAnteil`, `anzahl`, dazu `stufe`/`buendel`); was fehlt, folgt aus `W` und `erste0`.
   */
  function liesGrat(gp) {
    if (!gp || typeof gp !== 'object') return null;
    const anzahl = Math.min(GRATE_MAX, ganz(gp.anzahl));
    const ersteRelS = zahl(gp.gratErsteRelS ?? gp.ersteRelS, NaN);
    const abstandS = zahl(gp.gratAbstandS ?? gp.abstandS, NaN);
    if (!(anzahl > 0) || !Number.isFinite(ersteRelS) || !(abstandS > 0)) return null;
    const weite = ganz(gp.W ?? gp.weite);
    let stufe = ganz(gp.gratStufe ?? gp.stufe ?? gp.g);
    if (!(stufe >= 0) && weite >= 1) stufe = Math.min(3, Math.round(Math.log2(weite)));
    let buendel = ganz(gp.gratBuendel ?? gp.buendel ?? gp.b);
    if (!(buendel >= 1) && weite >= 1 && stufe >= 0) buendel = Math.round(weite / 2 ** stufe);
    if (!(stufe >= 0 && stufe <= 3) || !(buendel >= 1)) return null;
    buendel = Math.min(buendel, 8);
    const erste0 = ganz(gp.erste0);
    let erste = ganz(gp.gratErste ?? gp.ersteG);
    if (!(erste >= 0) && erste0 >= 0) erste = Math.floor(erste0 / 2 ** stufe);
    if (!(erste >= 0)) return null;
    let paritaet = ganz(gp.gratParitaet ?? gp.paritaet);
    if (paritaet !== 0 && paritaet !== 1) paritaet = Math.floor(erste / buendel) & 1;
    grat.anzahl = anzahl;
    grat.stufe = stufe;
    grat.buendel = buendel;
    grat.erste = erste;
    grat.paritaet = paritaet;
    grat.ersteRelS = ersteRelS;
    grat.abstandS = abstandS;
    grat.feinAnteil = klemme(zahl(gp.feinAnteil, 1), 0, 1);
    return grat;
  }

  // ── Die Methoden ────────────────────────────────────────────────────────────────────────────────────────────────

  const zeichner = {
    /**
     * Legt den Atlas für `[C0, C1, C2, C3]` Spalten an (alles „fehlt“). `false`, wenn er mehr Ebenen bräuchte, als
     * `MAX_ARRAY_TEXTURE_LAYERS` oder 256 erlauben, oder die GPU den Speicher verweigert.
     */
    atlasAnlegen(spalten) {
      if (verworfen) return false;
      const plan = atlasPlan(spalten, grenzeEbenen());
      if (!plan) return false;
      if (verloren) {
        // Angelegt wird bei der Wiederherstellung.
        atlasWunsch = Array.from(plan.spalten);
        return true;
      }
      const ok = legeAtlasAn(plan);
      atlasWunsch = ok ? Array.from(plan.spalten) : null;
      return ok;
    },

    /**
     * Schreibt `anzahl` Spalten der Stufe `stufe` ab `spalteVon`; `bytes` hält je Spalte 128 Zeilen (Uint8Array).
     * Über eine Ebenengrenze wird in Teilen geschrieben; was über die Spalten der Stufe hinausginge, fällt weg.
     */
    atlasSchreiben(stufe, spalteVon, anzahl, bytes) {
      return schreibeSpalten(atlas, gl.TEXTURE0, 1, stufe, spalteVon, anzahl, bytes);
    },

    /**
     * Wie `atlasSchreiben`, aber in den zweiten Atlas: je Spalte 128 Zeilen zu zwei Bytes, R die geglättete Landschaft,
     * G die Wellenhöhe (beide 0 = fehlt). `false`, wenn es ihn nicht gibt — dann lesen beide Stile den ersten.
     */
    glattSchreiben(stufe, spalteVon, anzahl, bytesRG) {
      return schreibeSpalten(glatt, gl.TEXTURE1, 2, stufe, spalteVon, anzahl, bytesRG);
    },

    /**
     * Baut die Programme der drei weiteren Stile, ohne den Bildtakt zu bremsen: Der erste Ruf startet das Übersetzen, jeder
     * weitere fragt fertige Stile ab — mit `KHR_parallel_shader_compile` ohne zu warten, sonst einen Stil je Ruf und erst
     * eine Sekunde nach dem Start (dann ist der Treiber längst fertig). `true`, wenn kein Stil mehr baut.
     *
     * Steht der Puls, wärmt ihn derselbe Ruf einmal je Kontext vor (`feldGroesse` wie `bild.puls.feld`): Er legt das Feld
     * an — mit den Prüfungen, die auf die GPU warten — und rechnet einen Schritt ohne Quelle hinein; so zahlt das Öffnen
     * des Fensters, was sonst der erste Wechsel zum Puls zahlte.
     */
    stileVorbereiten(feldGroesse) {
      if (verworfen || verloren || gl.isContextLost()) return false;
      starteStile();
      for (const name of EIGENE_STILE) {
        const s = stilBau[name];
        if (s.zustand !== 'baut') continue;
        const fertig = fertigGelinkt(gl, s.roh, parallel);
        if (fertig === true) vollendeStil(name);
        else if (fertig === null && performance.now() - s.seitMs > 1000) { vollendeStil(name); break; }
      }
      const alle = EIGENE_STILE.every((n) => stilBau[n].zustand === 'bereit' || stilBau[n].zustand === 'fehler');
      if (alle && !feld && feldGroesse && stilBau.puls.zustand === 'bereit') {
        schwinge({ feld: feldGroesse, schritte: 1, quellen: new Float32Array(PULS_QUELLWERTE), leeren: true }, stilBau.puls.programme);
      }
      return alle;
    },

    /**
     * Setzt den Puffer der Seite auf `breiteGp` × `hoeheGp` Gerätepixel — nur bei einer echten Änderung; den festen
     * Puffer derselben Größe legt das nächste Bild an. Die Qualitätsstufe ruft das nie: Sie ändert nur den Ausschnitt.
     */
    groesse(breiteGp, hoeheGp) {
      const b = Math.max(1, Math.round(Number(breiteGp) || 0));
      const h = Math.max(1, Math.round(Number(hoeheGp) || 0));
      let geaendert = false;
      if (canvas.width !== b) {
        canvas.width = b;
        geaendert = true;
      }
      if (canvas.height !== h) {
        canvas.height = h;
        geaendert = true;
      }
      return geaendert;
    },

    zeichne(bild) {
      if (verworfen || verloren || !programme || !bild || gl.isContextLost()) return false;
      const vb = gl.drawingBufferWidth;
      const vh = gl.drawingBufferHeight;
      const mvp = bild.mvp;
      if (!(vb > 0 && vh > 0) || !mvp || mvp.length !== 16) return false;
      if (puffer.b !== vb || puffer.h !== vh) legeZielAn(vb, vh);
      // Der Ausschnitt der Stufe (`pufferPx`, Gerätepixel zur Größe des Canvas): gekürzt wie der Puffer der Seite,
      // falls der Browser ihn verkleinert hat, und nie größer als er. Ohne festen Puffer der ganze Puffer der Seite.
      const kuerzung = canvas.width > 0 ? vb / canvas.width : 1;
      const mitZiel = Boolean(puffer.fMs);
      const bw = mitZiel ? klemme(Math.round(zahl(bild.pufferPx?.[0], vb) * kuerzung), 1, vb) : vb;
      const bh = mitZiel ? klemme(Math.round(zahl(bild.pufferPx?.[1], vh) * kuerzung), 1, vh) : vh;

      const kasten = bild.kasten ?? {};
      const L = zahl(kasten.laenge, 3);
      const H = zahl(kasten.hoehe, 0.6);
      const T = zahl(kasten.tiefe, 1.2);
      const spanneS = Math.max(1e-6, zahl(bild.spanneS, 1));
      const kopfRelS = zahl(bild.kopfRelS, FERN);
      // 0 Fläche, 1 Linien, 2 Landschaft, 3 Welle, 4 Puls.
      const stil = bild.stil === 1 || bild.stil === 'linien' ? 1
        : bild.stil === 2 || bild.stil === 'landschaft' ? 2
          : bild.stil === 3 || bild.stil === 'welle' ? 3
            : bild.stil === 4 || bild.stil === 'puls' ? 4 : 0;
      const saum = bild.saum === 0 || bild.saum === false ? 0 : 1;
      // Vorgabe −72 dBFS: (−72 + 96) / 96 · 255.
      const bodenByte = klemme(zahl(bild.bodenByte, 63.75), 0, 254);
      // Gerätepixel des Ausschnitts je CSS-Pixel; kürzt der Browser den Puffer, schrumpfen die Bänder mit.
      const skala = Math.max(0.25, zahl(bild.dprSkala, 1)) * kuerzung;
      // Der Anteil der Qualitätsstufe allein (1 bei Q0).
      const stufenSkala = klemme(zahl(bild.stufenSkala, 1), 0.25, 1);

      const f = bild.farben ?? {};
      hellJetzt = f.hell === true;
      farbeNach(farben, 0, f.grund, ERSATZ.grund);
      farbeNach(farben, 3, f.rand, ERSATZ.rand);
      farbeNach(farben, 6, f.kante, ERSATZ.kante);
      farbeNach(farben, 9, f.schrift, ERSATZ.schrift);
      farbeNach(farben, 12, f.kopf, ERSATZ.kopf);
      farbeNach(farben, 15, f.schlecht, ERSATZ.schlecht);
      const palette = f.band ?? [];
      farbeNach(band, 0, palette[0], ERSATZ.tief);
      farbeNach(band, 3, palette[1], ERSATZ.mitte);
      farbeNach(band, 6, palette[2], ERSATZ.hoch);
      // Ersatz der Bandgrenzen: 600 Hz und 4 kHz bei 48 kHz, ¼ Oktave weich.
      const bz = bild.bandZeilen ?? {};
      const tiefMitte = zahl(bz.tiefMitte, 61.4);
      const mitteHoch = zahl(bz.mitteHoch, 95.65);
      const weich = zahl(bz.weich, 3.5);
      if (!vektorNach(auge, bild.auge)) {
        auge[0] = L / 2;
        auge[1] = H;
        auge[2] = T * 4;
      }
      if (!vektorNach(licht, bild.licht)) licht.set(LICHT_ERSATZ);
      const nebelNah = zahl(bild.nebel?.[0], 1e6);
      const nebelFern = zahl(bild.nebel?.[1], 1e6 + 1);

      const r = bild.raster;
      const rasterAn = r && (r.an === true || r.an === 1)
        && zahl(r.beatS, 0) > 0 && zahl(r.bpb, 0) > 0 && zahl(r.phraseS, 0) > 0 ? 1 : 0;
      const taktRelS = rasterAn ? zahl(r.taktRelS, 0) : 0;
      const beatS = rasterAn ? r.beatS : 1;
      const bpb = rasterAn ? r.bpb : 4;
      const phraseRelS = rasterAn ? zahl(r.phraseRelS, 0) : 0;
      const phraseS = rasterAn ? r.phraseS : 1;
      const gewissBisRelS = rasterAn ? Math.min(GEWISS_IMMER, zahl(r.gewissBisRelS, GEWISS_IMMER)) : GEWISS_IMMER;

      const schleife = bild.schleife;
      const schleifeAn = schleife && (schleife[2] === true || schleife[2] === 1) ? 1 : 0;
      const schleifeVon = schleifeAn ? zahl(schleife[0], FERN) : FERN;
      const schleifeBis = schleifeAn ? zahl(schleife[1], FERN) : FERN;
      const kaputtVon = zahl(bild.kaputt?.[0], FERN);
      const kaputtBis = zahl(bild.kaputt?.[1], FERN);
      const marke = bild.marken?.marke?.length === 64 ? bild.marken.marke : markeLeer;
      const staerke = bild.marken?.staerke?.length === 16 ? bild.marken.staerke : staerkeLeer;

      // Die Programme des Stils (null bei Fläche und Linien, die den Grundbau nehmen, und wenn der Stil gescheitert ist).
      const sp = stil === 2 ? stilProgramme('landschaft') : stil === 3 ? stilProgramme('welle')
        : stil === 4 ? stilProgramme('puls') : null;
      const g = atlas ? liesGitter(bild.gitter, spanneS) : null;
      // Die zwei geglätteten Stile lesen den zweiten Atlas (RG8) im eigenen Kanal; fehlt er, den ersten in Kanal R.
      const zweiter = glatt ?? atlas;
      const kanalG = stil === 3 && glatt ? 1 : 0;

      // 0 — Stil „Puls“: erst die Schritte der Fläche in ihren eigenen Zielen, dann wie immer weiter.
      const wb = stil === 4 && sp && bild.puls && typeof bild.puls === 'object' ? bild.puls : null;
      const pulsDa = wb ? schwinge(wb, sp) : false;

      // 1 — Puffer leeren, im festen Puffer nur den Ausschnitt (die Schere begrenzt auch `clear`). Die Tiefenmaske muss
      // dafür offen sein, sonst bleibt die Tiefe des letzten Bilds stehen.
      if (mitZiel) {
        gl.bindFramebuffer(gl.FRAMEBUFFER, puffer.fMs);
        gl.enable(gl.SCISSOR_TEST);
        gl.scissor(0, 0, bw, bh);
      } else {
        gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      }
      gl.viewport(0, 0, bw, bh);
      gl.disable(gl.BLEND);
      gl.disable(gl.CULL_FACE);
      gl.enable(gl.DEPTH_TEST);
      gl.depthFunc(gl.LESS);
      gl.depthMask(true);
      gl.clearColor(farben[0], farben[1], farben[2], 1);
      gl.clearDepth(1);
      gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
      gl.bindVertexArray(vao);
      if (atlas) {
        gl.activeTexture(gl.TEXTURE0);
        gl.bindTexture(gl.TEXTURE_2D_ARRAY, atlas);
      }

      // Der Stil „Welle“ hat seine eigene Folge: Himmel, Wasser. Kein Kasten, keine Schnittflächen, keine Bänder.
      if (stil === 3) {
        if (!sp) {
          aufloesen(mitZiel, bw, bh, vb, vh);
          return true;
        }
        const w = bild.welt ?? {};
        const W = zahl(w.breite, 2.4);
        const HW = zahl(w.hoehe, 0.5);
        const D = zahl(w.tiefe, 4);
        const gs = bild.welle ?? {};
        farbeNach(dunst, 0, gs.dunst, ERSATZ.rand);
        if (!vektorNach(glanzLicht, gs.glanzLicht)) glanzLicht.set(licht);
        // Der Himmel steht hinter allem: keine Tiefe prüfen, keine schreiben.
        const ph = sp.himmel;
        gl.useProgram(ph.p);
        gl.disable(gl.DEPTH_TEST);
        gl.depthMask(false);
        gl.uniform3f(ph.o.uGrund, farben[0], farben[1], farben[2]);
        gl.uniform3f(ph.o.uDunst, dunst[0], dunst[1], dunst[2]);
        gl.uniform1f(ph.o.uHorizontY, zahl(gs.horizontY, 0));
        gl.drawArrays(gl.TRIANGLES, 0, 3);
        gl.enable(gl.DEPTH_TEST);
        gl.depthMask(true);
        if (g) {
          const pw = sp.welle;
          const o = pw.o;
          gl.useProgram(pw.p);
          // Dieselbe Adressierung wie der Atlas, gelesen aus dem zweiten Atlas (Kanal G) auf Einheit 1.
          setzeAtlasUniforms(o, g.stufe, g.morph, bodenByte, 1);
          gl.uniform2f(o.uKanal, 1 - kanalG, kanalG);
          gl.activeTexture(gl.TEXTURE1);
          gl.bindTexture(gl.TEXTURE_2D_ARRAY, zweiter);
          gl.uniformMatrix4fv(o.uMvp, false, mvp);
          gl.uniform3f(o.uWelt, W, HW, D);
          gl.uniform1i(o.uBasis, g.basis);
          gl.uniform1f(o.uBasisRelS, g.basisRelS);
          gl.uniform1f(o.uSpalteS, g.spalteS);
          gl.uniform1f(o.uSpanneS, spanneS);
          gl.uniform1f(o.uKopfRelS, kopfRelS);
          gl.uniform1f(o.uKontrast, klemme(zahl(gs.kontrast, 1), 0.25, 4));
          gl.uniform3f(o.uBrandung, klemme(zahl(gs.brandung, 0), 0, 2), Math.max(0.01, zahl(gs.brandungS, 1)),
            klemme(zahl(gs.rest, 1), 0, 1));
          gl.uniform1f(o.uBrechenS, Math.max(0.01, zahl(gs.brechenS, 0.25)));
          gl.uniform2f(o.uFerne, klemme(zahl(gs.ferne, 1), 0, 1), klemme(zahl(gs.ferneAb, 1), 0, 0.99));
          gl.uniform1f(o.uDunstFerne, klemme(zahl(gs.dunstFerne, 0), 0, 1));
          setzeBandfarben(o, tiefMitte, mitteHoch, weich);
          gl.uniform3f(o.uGrund, farben[0], farben[1], farben[2]);
          gl.uniform3f(o.uDunst, dunst[0], dunst[1], dunst[2]);
          gl.uniform3f(o.uRandFarbe, farben[3], farben[4], farben[5]);
          gl.uniform3f(o.uSchlecht, farben[15], farben[16], farben[17]);
          gl.uniform3f(o.uLinienFarbe, farben[9], farben[10], farben[11]);
          gl.uniform3f(o.uKopfFarbe, farben[12], farben[13], farben[14]);
          gl.uniform3f(o.uLicht, licht[0], licht[1], licht[2]);
          gl.uniform3f(o.uGlanzLicht, glanzLicht[0], glanzLicht[1], glanzLicht[2]);
          gl.uniform3f(o.uAuge, auge[0], auge[1], auge[2]);
          gl.uniform2f(o.uNebel, nebelNah, nebelFern);
          gl.uniform4f(o.uRaster, taktRelS, beatS, bpb, rasterAn);
          gl.uniform2f(o.uPhrase, phraseRelS, phraseS);
          gl.uniform1f(o.uGewissBisRelS, gewissBisRelS);
          gl.uniform3f(o.uSchleife, schleifeVon, schleifeBis, schleifeAn);
          gl.uniform4fv(o.uMarke, marke);
          gl.uniform1fv(o.uMarkeStaerke, staerke);
          gl.uniform1f(o.uKaputtVonRelS, kaputtVon);
          gl.uniform1f(o.uKaputtBisRelS, kaputtBis);
          gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 2 * g.punkte, ZEILEN - 1);
          gl.activeTexture(gl.TEXTURE0);
        }
        aufloesen(mitZiel, bw, bh, vb, vh);
        return true;
      }

      if (g && stil === 2 && sp) {
        // 2 und 3 im Stil „Landschaft“: die geglättete Fläche und ihre Wände aus dem zweiten Atlas (Einheit 1, Kanal R),
        // am Kopf um den Ausschlag gehoben. Ohne zweiten Atlas lesen sie den ersten.
        gl.activeTexture(gl.TEXTURE1);
        gl.bindTexture(gl.TEXTURE_2D_ARRAY, zweiter);
        gl.activeTexture(gl.TEXTURE0);
        const w = bild.landschaft ?? {};
        const ausschlag = w.ausschlag?.length === 32 ? w.ausschlag : ausschlagLeer;
        const verlauf = w.verlauf?.length === 99 ? w.verlauf : verlaufErsatz;
        const hub = klemme(zahl(w.ausschlagHub, 0), 0, 1);
        const breiteS = Math.max(1e-3, zahl(w.ausschlagBreiteS, 1));
        const glattGemeinsam = (o) => {
          setzeAtlasUniforms(o, g.stufe, g.morph, bodenByte, 1);
          gl.uniform2f(o.uKanal, 1, 0);
          gl.uniformMatrix4fv(o.uMvp, false, mvp);
          gl.uniform3f(o.uKasten, L, H, T);
          gl.uniform1f(o.uSpanneS, spanneS);
          gl.uniform1f(o.uKopfRelS, kopfRelS);
          gl.uniform1fv(o.uAusschlag, ausschlag);
          gl.uniform1f(o.uAusschlagHub, hub);
          gl.uniform1f(o.uAusschlagBreiteS, breiteS);
          gl.uniform3fv(o.uVerlauf, verlauf);
          gl.uniform3f(o.uGrund, farben[0], farben[1], farben[2]);
          gl.uniform3f(o.uAuge, auge[0], auge[1], auge[2]);
          gl.uniform2f(o.uNebel, nebelNah, nebelFern);
        };
        const pw = sp.glatt;
        const ow = pw.o;
        gl.useProgram(pw.p);
        glattGemeinsam(ow);
        gl.uniform1i(ow.uBasis, g.basis);
        gl.uniform1f(ow.uBasisRelS, g.basisRelS);
        gl.uniform1f(ow.uSpalteS, g.spalteS);
        gl.uniform1f(ow.uGlutGrund, klemme(zahl(w.glutGrund, 0), 0, 1));
        gl.uniform1f(ow.uGlutAusschlag, klemme(zahl(w.glutAusschlag, 0), 0, 2));
        gl.uniform3f(ow.uRandFarbe, farben[3], farben[4], farben[5]);
        gl.uniform3f(ow.uSchlecht, farben[15], farben[16], farben[17]);
        gl.uniform3f(ow.uLinienFarbe, farben[9], farben[10], farben[11]);
        gl.uniform3f(ow.uKopfFarbe, farben[12], farben[13], farben[14]);
        gl.uniform3f(ow.uLicht, licht[0], licht[1], licht[2]);
        gl.uniform4f(ow.uRaster, taktRelS, beatS, bpb, rasterAn);
        gl.uniform2f(ow.uPhrase, phraseRelS, phraseS);
        gl.uniform1f(ow.uGewissBisRelS, gewissBisRelS);
        gl.uniform3f(ow.uSchleife, schleifeVon, schleifeBis, schleifeAn);
        gl.uniform4fv(ow.uMarke, marke);
        gl.uniform1fv(ow.uMarkeStaerke, staerke);
        gl.uniform1f(ow.uKaputtVonRelS, kaputtVon);
        gl.uniform1f(ow.uKaputtBisRelS, kaputtBis);
        gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 2 * g.punkte, ZEILEN - 1);

        // Die Wände: erst die zwei Zeitenden, dann die Vorderkante über dieselben Gitterspalten wie die Fläche.
        const pws = sp.glattWand;
        gl.useProgram(pws.p);
        glattGemeinsam(pws.o);
        gl.uniform2iv(pws.o.uSchnittSpalten, schnittSpalten);
        gl.uniform2fv(pws.o.uSchnittLage, schnittLage);
        gl.uniform1i(pws.o.uBasis, g.basis);
        gl.uniform1f(pws.o.uBasisRelS, g.basisRelS);
        gl.uniform1f(pws.o.uSpalteS, g.spalteS);
        gl.uniform1i(pws.o.uArtWand, 0);
        gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 2 * ZEILEN, 2);
        gl.uniform1i(pws.o.uArtWand, 1);
        gl.drawArrays(gl.TRIANGLE_STRIP, 0, 2 * g.punkte);
      } else if (g && stil <= 1) {
        // 2 — Landschaft.
        const pl = programme.landschaft;
        const o = pl.o;
        gl.useProgram(pl.p);
        setzeAtlasUniforms(o, g.stufe, g.morph, bodenByte);
        gl.uniformMatrix4fv(o.uMvp, false, mvp);
        gl.uniform3f(o.uKasten, L, H, T);
        gl.uniform1i(o.uBasis, g.basis);
        gl.uniform1f(o.uBasisRelS, g.basisRelS);
        gl.uniform1f(o.uSpalteS, g.spalteS);
        gl.uniform1f(o.uSpanneS, spanneS);
        setzeBandfarben(o, tiefMitte, mitteHoch, weich);
        gl.uniform3f(o.uGrund, farben[0], farben[1], farben[2]);
        gl.uniform3f(o.uRandFarbe, farben[3], farben[4], farben[5]);
        gl.uniform3f(o.uSchlecht, farben[15], farben[16], farben[17]);
        gl.uniform3f(o.uLinienFarbe, farben[9], farben[10], farben[11]);
        gl.uniform3f(o.uKopfFarbe, farben[12], farben[13], farben[14]);
        gl.uniform3f(o.uLicht, licht[0], licht[1], licht[2]);
        gl.uniform3f(o.uAuge, auge[0], auge[1], auge[2]);
        gl.uniform2f(o.uNebel, nebelNah, nebelFern);
        gl.uniform1f(o.uStil, stil);
        gl.uniform1f(o.uKopfRelS, kopfRelS);
        gl.uniform4f(o.uRaster, taktRelS, beatS, bpb, rasterAn);
        gl.uniform2f(o.uPhrase, phraseRelS, phraseS);
        gl.uniform1f(o.uGewissBisRelS, gewissBisRelS);
        gl.uniform3f(o.uSchleife, schleifeVon, schleifeBis, schleifeAn);
        gl.uniform4fv(o.uMarke, marke);
        gl.uniform1fv(o.uMarkeStaerke, staerke);
        gl.uniform1f(o.uKaputtVonRelS, kaputtVon);
        gl.uniform1f(o.uKaputtBisRelS, kaputtBis);
        gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 2 * g.punkte, ZEILEN - 1);

        // 3 — Schnittflächen an beiden Zeitenden.
        const ps = programme.schnitt;
        const os = ps.o;
        gl.useProgram(ps.p);
        setzeAtlasUniforms(os, g.stufe, g.morph, bodenByte);
        gl.uniformMatrix4fv(os.uMvp, false, mvp);
        gl.uniform3f(os.uKasten, L, H, T);
        gl.uniform1f(os.uSpanneS, spanneS);
        gl.uniform2iv(os.uSchnittSpalten, schnittSpalten);
        gl.uniform2fv(os.uSchnittLage, schnittLage);
        setzeBandfarben(os, tiefMitte, mitteHoch, weich);
        gl.uniform3f(os.uGrund, farben[0], farben[1], farben[2]);
        gl.uniform1f(os.uStil, stil);
        gl.uniform1f(os.uKopfRelS, kopfRelS);
        gl.uniform3f(os.uAuge, auge[0], auge[1], auge[2]);
        gl.uniform2f(os.uNebel, nebelNah, nebelFern);
        gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 2 * ZEILEN, 2);
      }

      // 2b — die schwingende Fläche: das neueste Feld und das davor (für die Bewegung) an den Einheiten 1 und 2.
      if (pulsDa && feld) {
        const pw = sp.flaeche;
        const ow = pw.o;
        const form = wb.form ?? {};
        const gw = form.gewicht ?? [];
        gl.useProgram(pw.p);
        gl.activeTexture(gl.TEXTURE1);
        gl.bindTexture(gl.TEXTURE_2D, feld.texturen[(feld.n + 1) % 3]);
        gl.activeTexture(gl.TEXTURE2);
        gl.bindTexture(gl.TEXTURE_2D, feld.texturen[feld.n]);
        gl.activeTexture(gl.TEXTURE0);
        gl.uniform1i(ow.uFeld, 1);
        gl.uniform1i(ow.uFeldVor, 2);
        gl.uniform2i(ow.uGroesse, feld.b, feld.h);
        gl.uniform1f(ow.uSkala, Math.max(1, zahl(wb.physik?.skala, 4096)));
        gl.uniformMatrix4fv(ow.uMvp, false, mvp);
        gl.uniform3f(ow.uKasten, L, H, T);
        gl.uniform3f(ow.uGewicht, zahl(gw[0], 1), zahl(gw[1], 1), zahl(gw[2], 1));
        gl.uniform4f(ow.uForm, zahl(form.ruhe, 0.3), zahl(form.hub, 0.2), Math.max(0.01, zahl(form.oben, 0.6)),
          Math.max(0.01, zahl(form.unten, 0.25)));
        gl.uniform1f(ow.uTraegheit, zahl(form.traegheit, 30));
        gl.uniform1f(ow.uLeucht, zahl(form.leucht, 3));
        const fg = form.farbe ?? [];
        gl.uniform3f(ow.uFarbGewicht, Math.max(0, zahl(fg[0], 1)), Math.max(0, zahl(fg[1], 1)), Math.max(0, zahl(fg[2], 1)));
        gl.uniform3fv(ow.uBand, band);
        gl.uniform3f(ow.uGrund, farben[0], farben[1], farben[2]);
        gl.uniform3f(ow.uLicht, licht[0], licht[1], licht[2]);
        gl.uniform3f(ow.uAuge, auge[0], auge[1], auge[2]);
        gl.uniform2f(ow.uNebel, nebelNah, nebelFern);
        gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 2 * feld.b, feld.h - 1);
      }

      // 4 — Kasten, nach der Landschaft: Was sie verdeckt, verwirft der Tiefentest früh. Nicht unter dem Puls: Er hat
      // keine Achsen, und ein Drahtkasten täuschte ein Koordinatensystem vor — seinen Rahmen gibt dort die Taktuhr der
      // Seite.
      if (!pulsDa) {
        const pk = programme.kasten;
        const ox = pk.o;
        gl.useProgram(pk.p);
        gl.uniformMatrix4fv(ox.uMvp, false, mvp);
        gl.uniform3f(ox.uKasten, L, H, T);
        gl.uniform1f(ox.uZWand, zahl(bild.waende?.zWand, 0));
        gl.uniform1f(ox.uXWand, zahl(bild.waende?.xWand, L));
        gl.uniform3f(ox.uGrund, farben[0], farben[1], farben[2]);
        gl.uniform3f(ox.uRandFarbe, farben[3], farben[4], farben[5]);
        gl.uniform3f(ox.uKantenFarbe, farben[6], farben[7], farben[8]);
        gl.uniform1f(ox.uSpanneS, spanneS);
        const dbN = listeNach(dbY, bild.dbY, 'y');
        const hzN = listeNach(hzZ, bild.hzZ, 'z');
        gl.uniform1fv(ox.uDbY, dbY);
        gl.uniform1i(ox.uDbN, Math.min(dbN, ganz(bild.dbN) >= 0 ? ganz(bild.dbN) : dbN));
        gl.uniform1fv(ox.uHzZ, hzZ);
        gl.uniform1i(ox.uHzN, Math.min(hzN, ganz(bild.hzN) >= 0 ? ganz(bild.hzN) : hzN));
        gl.uniform2f(ox.uPhrase, phraseRelS, phraseS);
        gl.uniform1f(ox.uRasterAn, rasterAn);
        gl.drawArrays(gl.TRIANGLES, 0, 18);
      }

      // 5 bis 7 — leuchtende Teile: Tiefe nur prüfen, nicht schreiben, additiv mischen.
      gl.enable(gl.BLEND);
      gl.blendFunc(gl.ONE, gl.ONE);
      gl.depthFunc(gl.LEQUAL);
      gl.depthMask(false);

      const pb = programme.band;
      const ob = pb.o;
      const bandGemeinsam = () => {
        gl.useProgram(pb.p);
        setzeAtlasUniforms(ob, g.stufe, g.morph, bodenByte);
        gl.uniformMatrix4fv(ob.uMvp, false, mvp);
        gl.uniform3f(ob.uKasten, L, H, T);
        gl.uniform1f(ob.uSpanneS, spanneS);
        gl.uniform2f(ob.uPuffer, bw, bh);
        gl.uniform1f(ob.uKopfRelS, kopfRelS);
        gl.uniform3f(ob.uKopfFarbe, farben[12], farben[13], farben[14]);
        setzeBandfarben(ob, tiefMitte, mitteHoch, weich);
      };

      // 5 — Grate, nur im Stil „Linien“.
      const gr = g && stil === 1 ? liesGrat(bild.grat) : null;
      if (gr) {
        bandGemeinsam();
        gl.uniform1i(ob.uArt, 0);
        gl.uniform1f(ob.uHalbPx, 2.5 * skala);
        gl.uniform1f(ob.uStufenSkala, stufenSkala);
        gl.uniform1f(ob.uKernPx, 0.8 * skala);
        gl.uniform1f(ob.uSaum, saum ? 0.35 : 0);
        gl.uniform1i(ob.uGratStufe, gr.stufe);
        gl.uniform1i(ob.uGratBuendel, gr.buendel);
        gl.uniform1i(ob.uGratErste, gr.erste);
        gl.uniform1i(ob.uGratParitaet, gr.paritaet);
        gl.uniform1f(ob.uGratErsteRelS, gr.ersteRelS);
        gl.uniform1f(ob.uGratAbstandS, gr.abstandS);
        gl.uniform1f(ob.uFeinAnteil, gr.feinAnteil);
        gl.uniform1i(ob.uJetztSpalte, 0);
        gl.uniform1f(ob.uJetztW, 0);
        gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 2 * ZEILEN, gr.anzahl);
      }

      // 6 — Kopfscheibe, nur wenn der Kopf in der Sicht liegt.
      if (kopfRelS >= 0 && kopfRelS <= spanneS) {
        const pc = programme.kopf;
        const oc = pc.o;
        gl.useProgram(pc.p);
        gl.uniformMatrix4fv(oc.uMvp, false, mvp);
        gl.uniform3f(oc.uKasten, L, H, T);
        gl.uniform1f(oc.uKopfX, (kopfRelS / spanneS) * L);
        gl.uniform3f(oc.uKopfFarbe, farben[12], farben[13], farben[14]);
        // Frontal gesehen (Blick Anflug) wird die Flaeche der Scheibe eine getoente Glasscheibe vor dem ganzen
        // Bild: Ihre Deckkraft folgt darum dem Winkel - 1 - (Anteil der Blickrichtung entlang der Zeitachse)^2:
        // schraeg 0,87, flach 1, Anflug 0,08. Die Kanten bleiben.
        const bx = auge[0] - L / 2;
        const bl = Math.hypot(bx, auge[1] - H / 2, auge[2] - T / 2) || 1;
        gl.uniform1f(oc.uFlaeche, 1 - (bx / bl) * (bx / bl));
        gl.drawArrays(gl.TRIANGLES, 0, 6);
      }

      // 7 — Jetzt-Band: das Spektrum am Kopf, auf der Fläche derselben Stufe und Mischung.
      // Nicht im Stil „Landschaft“: Dort zeigt die Kopflinie auf der gehobenen Fläche das Jetzt; das Band läge auf der rohen.
      const jetzt = g && stil !== 2 ? bild.jetzt : null;
      const jetztSpalte = jetzt ? ganz(jetzt.spalte) : NaN;
      if (Number.isFinite(jetztSpalte) && Number.isFinite(jetzt.w)) {
        bandGemeinsam();
        gl.uniform1i(ob.uArt, 1);
        gl.uniform1f(ob.uHalbPx, 5 * skala);
        gl.uniform1f(ob.uKernPx, 1.4 * skala);
        gl.uniform1f(ob.uSaum, saum ? 0.6 : 0);
        gl.uniform1i(ob.uJetztSpalte, jetztSpalte);
        gl.uniform1f(ob.uJetztW, klemme(jetzt.w, 0, 1));
        gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 2 * ZEILEN, 1);
      }

      gl.depthMask(true);
      gl.depthFunc(gl.LESS);
      gl.disable(gl.BLEND);

      aufloesen(mitZiel, bw, bh, vb, vh);
      return true;
    },

    /**
     * Liest Pixel des zuletzt gezeichneten Bilds: `[[x, y], …]` in Gerätepixeln von oben links → `[[r, g, b], …]`
     * (0…255). Nur im selben Task wie `zeichne()` verlässlich (der Puffer wird nicht aufbewahrt). Ist der Kontext
     * verloren, hält er kein Bild: dann `[0, 0, 0]` je Punkt.
     */
    lesePixel(punkte) {
      const aus = [];
      if (!punkte || typeof punkte.length !== 'number') return aus;
      const bw = gl.drawingBufferWidth;
      const bh = gl.drawingBufferHeight;
      const ohneBild = verworfen || verloren || gl.isContextLost() || !(bw > 0 && bh > 0);
      // Gelesen wird der Puffer der Seite: Dorthin hat zeichne() das Bild zuletzt skaliert.
      if (!ohneBild) gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      for (const p of punkte) {
        if (ohneBild) {
          aus.push([0, 0, 0]);
          continue;
        }
        const x = klemme(Math.floor(zahl(p?.[0], 0)), 0, bw - 1);
        const y = klemme(Math.floor(zahl(p?.[1], 0)), 0, bh - 1);
        gl.readPixels(x, bh - 1 - y, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel);
        aus.push([pixel[0], pixel[1], pixel[2]]);
      }
      return aus;
    },

    /**
     * Renderer-Text, größte Ebenenzahl und Texturgröße, die Proben des festen Puffers (vor dem ersten Bild die
     * geplanten), ob MSAA gilt, ob der Kontext verloren ist.
     */
    info() {
      const proben = puffer.b > 0 ? (puffer.fMs ? puffer.proben : 0) : kenndaten.proben;
      return {
        renderer: kenndaten.renderer,
        maxEbenen: kenndaten.maxEbenen,
        maxTextur: kenndaten.maxTextur,
        proben,
        msaa: proben > 0,
        // Zwischen dem Verlust und seinem Ereignis weiß es nur der Kontext selbst.
        verloren: verloren || gl.isContextLost(),
        // Ob der zweite Atlas (RG8) steht — ohne ihn lesen Landschaft und Welle den ersten.
        glatt: Boolean(glatt),
        // Die drei weiteren Stile: je 'ungebaut', 'baut', 'bereit' oder 'fehler' (der Satz in stilFehler).
        stile: Object.fromEntries(EIGENE_STILE.map((n) => [n, stilBau[n].zustand])),
        stilFehler: Object.fromEntries(EIGENE_STILE.map((n) => [n, stilBau[n].fehler])),
      };
    },

    /** Prüfweg: verliert den Kontext künstlich. `false` ohne `WEBGL_lose_context` oder wenn er schon verloren ist. */
    verliere() {
      if (verworfen || !verlustHilfe || gl.isContextLost()) return false;
      verlustHilfe.loseContext();
      return true;
    },

    /**
     * Prüfweg: gibt einen künstlich verlorenen Kontext zurück; der Neuaufbau folgt im Ereignis. Erst nach dem
     * Verlustereignis möglich.
     */
    stelleHer() {
      if (verworfen || !verlustHilfe || !verloren || !gl.isContextLost()) return false;
      verlustHilfe.restoreContext();
      return true;
    },

    /** Gibt alles frei; danach tut der Zeichner nichts mehr. Der Kontext wird aufgegeben, damit die GPU ihn freigibt. */
    verwerfen() {
      if (verworfen) return;
      verworfen = true;
      canvas.removeEventListener('webglcontextlost', beiKontextVerlust);
      canvas.removeEventListener('webglcontextrestored', beiKontextZurueck);
      if (!verloren && !gl.isContextLost()) {
        if (programme) for (const p of Object.values(programme)) gl.deleteProgram(p.p);
        for (const name of EIGENE_STILE) {
          const s = stilBau[name];
          if (s.programme) for (const p of Object.values(s.programme)) gl.deleteProgram(p.p);
          if (s.roh) for (const r of s.roh) { gl.deleteShader(r.vs); gl.deleteShader(r.fs); gl.deleteProgram(r.p); }
        }
        if (atlas) gl.deleteTexture(atlas);
        if (glatt) gl.deleteTexture(glatt);
        if (vao) gl.deleteVertexArray(vao);
        loescheFeld();
        loescheZiel();
        hellwandler.verwerfen();
        if (verlustHilfe) verlustHilfe.loseContext();
      }
      programme = null;
      vergissStile();
      feld = null;
      atlas = null;
      glatt = null;
      vao = null;
      atlasWunsch = null;
    },
  };

  return { ok: true, zeichner };
}
