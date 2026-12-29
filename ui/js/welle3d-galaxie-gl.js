/**
 * Der Zeichner der Galaxie (3D-Ansicht eines Decks, Stil „Galaxie“; die Rechnung steht in welle3d-galaxie.js).
 *
 * Eine Spiralgalaxie, schräg von oben, die der Klang am Kopf zum Leuchten bringt — der Radius ist die Tonhöhe.
 */

import { ZONEN, PLAETZE, TON } from './welle3d-galaxie.js';
import { ZUFALL_GLSL, TEILCHEN_FS, leuchtBuehne, verwerfeLeuchtBuehne, neuerBau } from './welle3d-leucht-gl.js';

/** Eine Zahl als GLSL-Gleitkommaliteral (GLSL ES kennt keine stille Wandlung von Ganzzahlen). */
function glf(x) { return Number.isInteger(x) ? x.toFixed(1) : String(x); }

/**
 * Die Arme: `wicklung` ist der Kotangens des Steigungswinkels der logarithmischen Spirale (3,8 sind 14,7° — so eng wie
 * bei vielen Galaxien mit zwei ausgeprägten Armen), `r0` der Radius, an dem die Hauptarme am Balken ansetzen.
 */
export const ARME = Object.freeze({ wicklung: 3.8, r0: 0.16 });
/** Das Muster dreht sich einmal in 64 Schlägen (die Rechnung liefert eine Umdrehung je 16 Schläge). */
export const DREH_ANTEIL = 0.25;
/** Ein Hauch Licht in der Bildmitte hinter der Galaxie (linear): Der Raum hat Tiefe, auch wenn nichts klingt. */
const TIEFE = Object.freeze([0.0015, 0.0012, 0.0034]);

const GALAXIE_VS = `#version 300 es
// Galaxie: je Instanz ein weiches Sprite (vier Ecken aus gl_VertexID), alles Uebrige aus gl_InstanceID.
precision highp float;
precision highp int;

uniform mat4 uMvp;
uniform vec2 uPuffer;
uniform float uPx;
uniform float uWeltPx;
uniform float uAbstand;
uniform float uZeit;
uniform float uDreh;
uniform float uDrehFrei;
uniform int uArt;
uniform int uAnzahl;
uniform int uJePlatz;
uniform vec4 uPegel;
uniform vec4 uLage;
uniform vec2 uKontrast;
uniform vec4 uBahn[16];
uniform vec4 uHoch[4];
uniform vec4 uRing[6];
uniform vec4 uFunke[8];
uniform vec4 uGlitzer[8];
uniform vec4 uTon[${PLAETZE.toene}];
uniform vec4 uTonPhase[${PLAETZE.toene / 4}];
uniform vec4 uKommt;
uniform vec3 uFarbeBass;
uniform vec3 uFarbeBeat;
uniform vec3 uFarbeMelodie;
uniform vec3 uFarbeHoch;
uniform float uHell;
uniform float uSkala;

out vec2 vLokal;
out vec2 vMass;
out vec4 vFarbe;
out float vForm;
${ZUFALL_GLSL}
const float HALBKREIS = 3.14159265359;
// Die Zonen der Scheibe (Radius 1 ist der Rand): Kern, Band der Mitte, Rand der Hoehen, Weg der Stosswelle.
const float Z_KERN = ${glf(ZONEN.kern)};
const float Z_MITTE_VON = ${glf(ZONEN.mitteVon)};
const float Z_MITTE_BIS = ${glf(ZONEN.mitteBis)};
const float Z_HOCH_VON = ${glf(ZONEN.hochVon)};
const float Z_RAND = ${glf(ZONEN.rand)};
const float Z_RING_BIS = ${glf(ZONEN.ringBis)};
const float WICKLUNG = ${glf(ARME.wicklung)};
const float ARM_R0 = ${glf(ARME.r0)};
// Die Toene: Lebensdauer eines Sterns (Sekunden) und der Anteil der Rechendrehung, mit dem das Muster dreht.
const float TON_LEBEN = ${glf(TON.leben)};
const float DREH = ${glf(DREH_ANTEIL)};
// Sternfarben: alt und warm, wie die Sonne, jung und blauweiss.
const vec3 WARM = vec3(1.0, 0.78, 0.55);
const vec3 SONNE = vec3(1.0, 0.94, 0.86);
const vec3 KALT = vec3(0.68, 0.81, 1.0);

float komponente(vec4 v, int k) { return dot(v, vec4(k == 0, k == 1, k == 2, k == 3)); }

// Der Pegel der Melodie im Feld u (0 ... 1 ueber das Band der Mitte), zwischen zwei Feldern gemischt.
float bahnPegel(float u) {
  float f = clamp(u, 0.0, 1.0) * 63.0;
  int i0 = int(floor(f));
  int i1 = min(i0 + 1, 63);
  return mix(komponente(uBahn[i0 / 4], i0 - 4 * (i0 / 4)), komponente(uBahn[i1 / 4], i1 - 4 * (i1 / 4)), f - float(i0));
}

// Der Pegel der Hoehen im Feld u (0 ... 1 ueber den Rand).
float hochPegel(float u) {
  float f = clamp(u, 0.0, 1.0) * 15.0;
  int i0 = int(floor(f));
  int i1 = min(i0 + 1, 15);
  return mix(komponente(uHoch[i0 / 4], i0 - 4 * (i0 / 4)), komponente(uHoch[i1 / 4], i1 - 4 * (i1 / 4)), f - float(i0));
}

float kontrast(float n) { return smoothstep(uKontrast.x, uKontrast.y, n); }

// Winkelgeschwindigkeit bezogen auf Radius 0.5: innen schneller als das Muster, aussen langsamer.
float kreis(float r) { return clamp(0.5 / max(r, 0.05), 0.45, 1.8); }

// Der Winkel eines Hauptarms am Radius r: eine logarithmische Spirale, die der Drehung nachlaeuft.
float armWinkel(float r) { return uDreh - WICKLUNG * log(max(r, 0.03) / ARM_R0); }

// Die Breite der Arme als Winkel: innen fast geschlossen, aussen schmaler.
float armBreite(float r) { return 0.10 / max(r, 0.2) + 0.09; }

// Wie nah der Winkel w am Radius r an einem der zwei Hauptarme liegt: 1 auf dem Arm, 0 dazwischen.
float armNaehe(float r, float w) {
  float c = 0.5 + 0.5 * cos(2.0 * (w - armWinkel(r)));
  return c * c * c;
}

// Der Versatz quer zum Arm: innen (zum Kern hin) faellt die Dichte steil ab, nach aussen laeuft sie weich aus.
float armVersatz(float g, float breite) { return (g < 0.0 ? 0.5 : 1.25) * g * breite * 0.8; }

vec3 aufScheibe(float r, float w, float y) { return vec3(r * cos(w), y, r * sin(w)); }

// Eine gleichmaessig verteilte Richtung aus zwei Zufallszahlen.
vec3 irgendwohin(float u, float v) {
  float y = 1.0 - 2.0 * u;
  float rad = sqrt(max(1.0 - y * y, 0.0));
  return vec3(rad * cos(TAU * v), y, rad * sin(TAU * v));
}

// Um die Achse der Scheibe gedreht.
vec3 gedreht(vec3 d, float w) {
  float co = cos(w);
  float si = sin(w);
  return vec3(d.x * co - d.z * si, d.y, d.x * si + d.z * co);
}

vec3 sternFarbe(float t) {
  float x = clamp(t, 0.0, 1.0);
  return x < 0.5 ? mix(WARM, SONNE, x * 2.0) : mix(SONNE, KALT, x * 2.0 - 1.0);
}

// Der Radius der Stosswelle eines Kicks nach ihrem Alter x (0 ... 1): schnell hinaus, zum Rand hin langsamer.
float welleRadius(float x, bool ruhig) {
  float r0 = Z_KERN * 0.75;
  return ruhig ? Z_KERN + 0.03 + 0.04 * x : r0 + (Z_RING_BIS - r0) * (1.0 - (1.0 - x) * (1.0 - x));
}

// Die Stosswellen der Kicks am Radius r: jede laeuft binnen eines Schlags vom Kern zum Rand und verblasst.
float welleBei(float r, bool ruhig) {
  float s = 0.0;
  for (int k = 0; k < 6; k++) {
    vec4 ring = uRing[k];
    if (ring.y > 0.0 && ring.x >= 0.0 && ring.x < ring.z) {
      float x = ring.x / ring.z;
      float d = (r - welleRadius(x, ruhig)) / (0.03 + 0.06 * x);
      s += ring.y * pow(1.0 - x, 1.2) * exp(-d * d) * smoothstep(0.0, 0.03, ring.x);
    }
  }
  return s;
}

// Das Licht der Melodie am Radius r: der Pegel ihrer Bahn, vor allem dort, wo er sich ueber seine Nachbarn hebt.
float melodieBei(float r) {
  float u = (r - Z_MITTE_VON) / (Z_MITTE_BIS - Z_MITTE_VON);
  if (u < -0.05 || u > 1.05) return 0.0;
  float n = bahnPegel(u);
  float umfeld = 0.5 * (bahnPegel(u - 0.06) + bahnPegel(u + 0.06));
  float spitze = clamp((n - umfeld - 0.015) / 0.09, 0.0, 1.0);
  float rand = smoothstep(-0.05, 0.02, u) * (1.0 - smoothstep(0.98, 1.05, u));
  return kontrast(n) * (0.14 + 0.86 * spitze * spitze) * rand;
}

// Das Licht der Hoehen am Radius r: ihr Pegel am Rand der Scheibe, etwas davor schon schwach.
float hoehenBei(float r) {
  float u = (r - Z_HOCH_VON) / (Z_RAND - Z_HOCH_VON);
  return kontrast(hochPegel(u)) * smoothstep(-0.6, 0.0, u) * (1.0 - smoothstep(1.0, 1.6, u));
}

// Ein Einsatz der Hoehen: Ein Achtel der Teilchen gehoert zu jedem Platz und blitzt mit ihm auf.
float blitzBei(uint i) {
  vec4 g = uGlitzer[int(i % 8u)];
  return g.y > 0.0 && g.x >= 0.0 ? g.y * exp(-g.x / max(0.35 * g.z, 0.01)) : 0.0;
}

// Ein Ton (x Alter, y Staerke, z Radius, w Drehung seit der Geburt) steht auf seinem Arm (Phase 0 oder ein halber
// Kreis, dazu eine kleine Streuung) auf dem Radius seiner Tonhoehe. Seit der Geburt dreht er mit der Scheibe weiter:
// mit kreis(r) mal der Musterdrehung - so verlaesst er den Arm innen nach vorn und aussen nach hinten.
vec3 tonOrt(vec4 t, float phase) {
  float r = clamp(t.z, 0.05, 1.2);
  return aufScheibe(r, armWinkel(r) + phase + t.w * DREH * (kreis(r) - 1.0), 0.012);
}

// Sein Licht: ein sanftes Aufgluehen, dann ein langes Gluehen, am Ende ausgeblendet.
float tonHell(vec4 t) {
  float x = t.x;
  float glut = 0.4 * exp(-x / 0.3) + 0.6 * exp(-x / 1.4);
  return t.y * smoothstep(0.0, 0.06, x) * glut * (1.0 - smoothstep(0.75 * TON_LEBEN, TON_LEBEN, x));
}

void main() {
  uint i = uint(gl_InstanceID);
  vec2 ecke = vec2(float(gl_VertexID & 1), float(gl_VertexID >> 1)) * 2.0 - 1.0;
  bool ruhig = uLage.y > 0.5;
  // Der Klang zaehlt nur, solange das Deck laeuft; das eigene Licht der Galaxie bleibt als leises Standbild.
  float lebt = uLage.x;
  float natur = 0.38 + 0.62 * lebt;
  float tempo = ruhig ? 0.3 : 1.0;
  vec3 p = vec3(0.0);
  vec3 q = vec3(0.0);
  vec3 c = vec3(0.0);
  bool schweif = false;
  float staub = 0.0;
  float rpx = 1.0;
  float weltR = 0.0;
  float form = 0.0;
  float fern = 0.0;
  if (uArt == 0) {
    // Scheibe: Sterne der Arme (einzeln und in jungen Haufen) und alte Feldsterne, die durch die Arme wandern.
    uint hid = i / 12u;
    bool haufen = zufall(hid, 15u) < 0.3;
    bool imArm = haufen || zufall(i, 3u) < 0.58;
    float gr = pow(zufall(i, 4u), 6.0);
    float r = 0.5;
    float w = 0.0;
    float naehe = 1.0;
    if (imArm) {
      // Ein Haufen teilt sich seinen Ort am Arm; seine Sterne streuen eng um ihn.
      uint k = haufen ? hid : i;
      r = mix(0.11, 1.07, pow(zufall(k, 5u), 0.9));
      float phase = zufall(k, 7u) < 0.5 ? 0.0 : HALBKREIS;
      float breite = armBreite(r);
      if (zufall(k, 6u) < 0.18 && r > 0.36) {
        // Nebenarme: schwaecher besetzt, zwischen den Hauptarmen.
        phase += 0.5 * HALBKREIS;
        breite *= 0.7;
        r = min(r, 0.94);
      }
      w = armWinkel(r) + phase + armVersatz(gauss(k, 300u), breite);
      if (haufen) {
        float weite = 0.006 + 0.016 * zufall(hid, 16u);
        w += weite * gauss(i, 320u) / max(r, 0.2);
        r += weite * gauss(i, 310u);
      }
    } else {
      r = min(-0.23 * log(max(zufall(i, 1u) * zufall(i, 2u), 1e-7)), 1.2);
      w = TAU * zufall(i, 9u) + uDreh + uDrehFrei * (kreis(r) - 1.0);
      naehe = 0.3 + 1.2 * armNaehe(r, w);
    }
    float welle = welleBei(r, ruhig);
    float mel = melodieBei(r);
    float hoch = hoehenBei(r);
    // Die Welle des Kicks hebt die Scheibe an und schiebt sie ein Stueck nach aussen.
    float y = gauss(i, 330u) * (0.007 + 0.024 * exp(-r / 0.22)) + 0.05 * welle * (0.35 + 0.65 * zufall(i, 10u));
    p = aufScheibe(r + 0.02 * welle, w, y);
    float t = 0.2 + 0.45 * float(imArm) + 0.25 * float(haufen) + 0.3 * (r - 0.3) + 0.5 * (zufall(i, 11u) - 0.5);
    float profil = (0.35 + 0.65 * exp(-1.5 * r)) * (1.0 - smoothstep(1.0, 1.18, r));
    float flimmer = 0.3 + 0.7 * pow(0.5 + 0.5 * sin(TAU * ((1.2 + 4.0 * zufall(i, 12u)) * tempo * uZeit + zufall(i, 13u))), 6.0);
    // Das Licht der Melodie fliesst die Arme entlang nach aussen.
    float fluss = 0.6 + 0.4 * sin(11.0 * log(max(r, 0.05)) - 2.2 * tempo * uZeit);
    c = sternFarbe(t) * (0.10 * natur);
    c += uFarbeMelodie * (1.5 * mel * fluss * lebt);
    c += uFarbeHoch * ((1.25 * hoch * flimmer + 0.9 * blitzBei(i) * smoothstep(0.62, 0.9, r) * step(0.6, zufall(i, 14u))) * lebt);
    c += mix(uFarbeBass, vec3(1.0), 0.35) * (1.5 * welle * lebt);
    c *= (0.3 + 2.6 * gr) * naehe * profil;
    rpx = 0.8 + 1.7 * gr + 0.4 * welle + 0.25 * mel;
  } else if (uArt == 1) {
    // Kern: der Bass als dichte Wolke alter Sterne, zum Balken gestreckt, an dessen Enden die Arme ansetzen. Der
    // stehende Bass weitet sie, ein Kick laesst sie aufflammen.
    if (i == 0u) {
      // Der Blitz des Kicks: ein heller Punkt mitten im Kern, mit Beugungskreuz wie ein heller Stern im Fernrohr.
      c = mix(uFarbeBass, vec3(1.0), 0.7) * ((0.85 * uLage.z + 0.05 * uPegel.x) * (ruhig ? 0.3 : 1.0) * lebt);
      rpx = 24.0 + 40.0 * uLage.z;
      form = 1.0;
    } else {
      float a = Z_KERN * (0.30 + 0.15 * uLage.w) * (1.0 + 0.2 * uLage.z);
      float u = max(zufall(i, 21u), 1e-4);
      float rho = min(a / sqrt(max(pow(u, -0.6667) - 1.0, 1e-4)), 0.44);
      p = gedreht(irgendwohin(zufall(i, 22u), zufall(i, 23u)) * rho * vec3(1.45, 0.58, 0.85), uDreh);
      float tief = exp(-rho * rho / (2.0 * a * a));
      c = sternFarbe(0.5 * zufall(i, 24u)) * (0.085 * natur);
      // Der Bass leuchtet im Herzen am staerksten und dort fast weiss; nach aussen bleibt seine Farbe.
      c += mix(uFarbeBass, vec3(1.0), 0.6 * tief) * (((0.16 + 0.5 * tief) * uPegel.x + 1.0 * uLage.z * tief) * lebt);
      c *= 0.4 + 1.6 * pow(zufall(i, 25u), 4.0);
      rpx = 0.9 + 1.2 * zufall(i, 26u) + 0.7 * uLage.z * tief;
    }
  } else if (uArt == 2) {
    // Halo: alte Sterne weit um die Scheibe - sie geben dem Raum Tiefe.
    vec3 d = irgendwohin(zufall(i, 31u), zufall(i, 32u)) * (0.2 + 1.0 * pow(zufall(i, 33u), 1.6)) * vec3(1.0, 0.72, 1.0);
    p = gedreht(d, 0.3 * uDrehFrei);
    c = sternFarbe(0.45 * zufall(i, 34u)) * (0.05 * natur * (0.25 + 2.4 * pow(zufall(i, 35u), 5.0)));
    rpx = 0.75 + 0.8 * zufall(i, 36u);
  } else if (uArt == 3) {
    // Himmel: ferne Sterne hinter allem. Die hellsten tragen ein Beugungskreuz, ein Einsatz der Hoehen laesst einige blitzen.
    p = irgendwohin(zufall(i, 41u), zufall(i, 42u)) * 40.0;
    float gr = pow(zufall(i, 43u), 9.0);
    float flimmer = 0.78 + 0.22 * sin(TAU * (zufall(i, 44u) + uZeit * tempo * (0.3 + 1.1 * zufall(i, 45u))));
    c = sternFarbe(zufall(i, 46u)) * ((0.045 + 0.85 * gr) * flimmer * (0.6 + 0.4 * natur));
    c += uFarbeHoch * (0.45 * blitzBei(i) * step(0.8, zufall(i, 47u)) * lebt);
    rpx = 0.8 + 1.6 * gr;
    if (gr > 0.58) {
      form = 1.0;
      rpx = 5.0 + 11.0 * gr;
    }
    fern = 1.0;
  } else if (uArt == 4) {
    // Saum der Stosswelle: je Kick ein Ring aus Funken auf ihrem Radius, mit kurzem Schweif nach innen.
    int s = int(i % 6u);
    uint j = i / 6u;
    vec4 ring = uRing[s];
    if (ring.y > 0.0 && ring.x >= 0.0 && ring.x < ring.z) {
      float x = ring.x / ring.z;
      float r = welleRadius(x, ruhig) + gauss(j, 340u + uint(s)) * (0.005 + 0.022 * x);
      float w = TAU * zufall(j, 51u + uint(s)) + uDreh;
      float y = 0.012 + 0.07 * x * (1.0 - x) * zufall(j, 57u);
      p = aufScheibe(r, w, y);
      q = aufScheibe(r - 0.035 * (1.0 - x), w, y);
      schweif = !ruhig;
      float a = ring.y * pow(1.0 - x, 1.3) * smoothstep(0.0, 0.03, ring.x);
      c = mix(uFarbeBass, vec3(1.0), 0.45 * (1.0 - x)) * (0.6 * a * (0.3 + 0.7 * zufall(j, 58u)) * lebt);
      rpx = 1.0 + 0.9 * zufall(j, 59u);
    }
  } else if (uArt == 5) {
    // Supernova: Jeder Schlag des Beats laesst auf einem Arm einen Stern aufblitzen und Funken auswerfen.
    int s = int(i % 8u);
    uint j = i / 8u;
    vec4 f = uFunke[s];
    if (f.y > 0.0 && f.x >= 0.0 && f.x < f.z) {
      float x = f.x / f.z;
      // Der Ort: am Radius des Schwerpunkts auf einem Arm. Die Saat aus Radius und Staerke stellt jeden Schlag woandershin.
      uint saat = floatBitsToUint(f.w) ^ (floatBitsToUint(f.y) * 2654435769u) ^ uint(s);
      float r0 = clamp(f.w, 0.22, 0.98) + 0.06 * (zufall(saat, 61u) - 0.5);
      float w0 = armWinkel(r0) + (zufall(saat, 62u) < 0.5 ? 0.0 : HALBKREIS) + 0.6 * armBreite(r0) * (zufall(saat, 63u) - 0.5);
      vec3 ort = aufScheibe(r0, w0, 0.014);
      float an = smoothstep(0.0, 0.012, f.x);
      if (j == 0u) {
        // Der Stern selbst: blitzt auf und verglimmt.
        p = ort;
        c = mix(uFarbeBeat, vec3(1.0), 0.5) * (2.2 * (0.45 + 0.55 * f.y) * exp(-3.4 * x) * an * lebt);
        rpx = (4.0 + 8.0 * f.y) * (0.8 + 0.4 * x);
        form = 1.0;
      } else if (float(j) < (0.35 + 0.65 * f.y) * float(uJePlatz)) {
        // Der Auswurf: Funken in alle Richtungen, mit Schweif.
        vec3 d = irgendwohin(zufall(i, 64u), zufall(i, 65u)) * vec3(1.0, 0.6, 1.0);
        float v = 0.22 + 0.5 * zufall(i, 66u);
        float weg = ruhig ? 0.012 : v * f.x * (1.0 - 0.45 * x);
        p = ort + d * weg;
        q = ort + d * max(0.0, weg - v * 0.045);
        schweif = !ruhig;
        c = mix(uFarbeBeat, vec3(1.0), 0.25 * (1.0 - x)) * (0.9 * (1.0 - x) * (1.0 - x) * an * (0.5 + 0.5 * f.y) * lebt);
        rpx = 1.2;
      }
    }
  } else if (uArt == 6) {
    // Nebel (weicher Puffer): das unaufgeloeste Licht der Arme und ihre Gaswolken - blau das Sternlicht, rot der
    // Wasserstoff, tuerkis der Sauerstoff. Melodie, Hoehen und die Welle des Kicks lassen sie in ihren Farben gluehen.
    float r = mix(0.13, 1.04, pow(zufall(i, 71u), 0.85));
    float sorte = zufall(i, 73u);
    float breite = armBreite(r);
    // Das Gas leuchtet dort, wo Sterne entstehen: nah an der Innenkante des Arms.
    float dw = sorte < 0.6 ? armVersatz(gauss(i, 350u), breite) : (gauss(i, 350u) * 0.22 - 0.12) * breite;
    float w = armWinkel(r) + (zufall(i, 72u) < 0.5 ? 0.0 : HALBKREIS) + dw;
    vec3 gas = sorte < 0.6 ? vec3(0.50, 0.66, 1.0) : sorte < 0.9 ? vec3(1.0, 0.30, 0.46) : vec3(0.28, 0.95, 0.82);
    float welle = welleBei(r, ruhig);
    float profil = (0.4 + 0.6 * exp(-1.4 * r)) * (1.0 - smoothstep(0.98, 1.14, r));
    float fluss = 0.6 + 0.4 * sin(11.0 * log(max(r, 0.05)) - 2.2 * tempo * uZeit);
    p = aufScheibe(r + 0.02 * welle, w, 0.0);
    c = gas * (natur * (sorte < 0.6 ? 0.014 : 0.04));
    c += uFarbeMelodie * (0.045 * melodieBei(r) * fluss * lebt);
    c += uFarbeHoch * (0.014 * hoehenBei(r) * lebt);
    c += mix(uFarbeBass, vec3(1.0), 0.3) * (0.11 * welle * lebt);
    c *= profil * (0.5 + zufall(i, 75u));
    weltR = (sorte < 0.6 ? 0.05 : 0.03) * (0.6 + 0.9 * zufall(i, 74u));
  } else if (uArt == 7) {
    // Staub (weicher Puffer): dunkle Baender an der Innenkante der Arme. Er leuchtet nicht, er schluckt Licht.
    float r = mix(0.2, 0.99, zufall(i, 81u));
    float breite = armBreite(r);
    float w = armWinkel(r) + (zufall(i, 82u) < 0.5 ? 0.0 : HALBKREIS) + (gauss(i, 360u) * 0.26 - 0.62) * breite;
    p = aufScheibe(r, w, 0.0);
    // Viele flache Wolken, die sich ueberlagern: ein zusammenhaengendes Band mit Knoten, keine Perlenkette.
    staub = (0.035 + 0.13 * pow(zufall(i, 83u), 2.0)) * smoothstep(0.18, 0.32, r) * (1.0 - smoothstep(0.82, 1.0, r));
    weltR = 0.02 + 0.03 * zufall(i, 84u);
  } else if (uArt == 8) {
    // Gluehen (weicher Puffer): der Schein des Kerns - er atmet mit dem Bass - und das matte Licht der alten Scheibe.
    if (i < 40u) {
      // Kleine Scheine sind fast weiss, grosse tragen die Farbe des Basses: ein heisses Herz mit farbigem Hof.
      float gr = zufall(i, 88u);
      p = (vec3(zufall(i, 85u), zufall(i, 86u), zufall(i, 87u)) - 0.5) * 0.05;
      c = sternFarbe(0.2) * (0.0065 * natur) + mix(uFarbeBass, vec3(1.0), 0.5 * (1.0 - gr)) * ((0.022 * uPegel.x + 0.05 * uLage.z) * lebt);
      weltR = Z_KERN * (0.35 + 1.15 * gr) * (1.0 + 0.25 * uLage.w + 0.3 * uLage.z);
    } else {
      float r = min(-0.25 * log(max(zufall(i, 1u) * zufall(i, 2u), 1e-7)), 1.05);
      p = aufScheibe(r, TAU * zufall(i, 89u) + uDreh, 0.0);
      c = sternFarbe(0.3) * (0.0042 * natur);
      weltR = 0.09 + 0.08 * zufall(i, 90u);
    }
  } else if (uArt == 9) {
    // Was kommt: Setzt der Bass binnen zweier Takte ein, zieht sich ein Ring aus Funken auf den Kern zusammen.
    if (uKommt.x > 0.001) {
      float n = uKommt.y;
      float rr = mix(1.02, Z_KERN * 1.2, n * n) * (1.0 + 0.07 * (1.0 - n) * (zufall(i, 91u) - 0.5));
      float w = TAU * zufall(i, 92u) + uDreh;
      p = aufScheibe(rr, w, 0.01);
      q = aufScheibe(rr * (1.0 + 0.07 * n), w - 0.05, 0.01);
      schweif = !ruhig;
      c = uFarbeBass * (0.8 * uKommt.x * (0.3 + 0.7 * zufall(i, 93u)) * lebt);
      rpx = 1.1 + 0.6 * zufall(i, 94u);
    }
  } else if (uArt == 10) {
    // Was kommt (weicher Puffer): der Schein dieses Rings.
    if (uKommt.x > 0.001) {
      float n = uKommt.y;
      p = aufScheibe(mix(1.02, Z_KERN * 1.2, n * n), TAU * (float(i) + 0.5) / float(max(uAnzahl, 1)) + uDreh, 0.0);
      c = uFarbeBass * (0.05 * uKommt.x * lebt);
      weltR = 0.05 + 0.03 * n;
    }
  } else if (uArt == 11) {
    // Toene: Jeder einsetzende Ton entzuendet auf einem Arm einen jungen Stern - weiss im Kern, in der Farbe der
    // Melodie im Schein - und eine Handvoll kleiner Begleiter, wie ein junger Haufen. Kein Beugungskreuz: Er glimmt.
    int s = int(i % ${PLAETZE.toene}u);
    uint j = i / ${PLAETZE.toene}u;
    vec4 t = uTon[s];
    if (t.y > 0.0 && t.x >= 0.0 && t.x < TON_LEBEN) {
      float phase = komponente(uTonPhase[s / 4], s - 4 * (s / 4));
      uint saat = floatBitsToUint(phase) ^ (uint(s) * 2654435769u);
      vec3 ort = tonOrt(t, phase);
      float h = tonHell(t) * lebt;
      if (j == 0u) {
        p = ort;
        c = mix(uFarbeMelodie, vec3(1.0), 0.55) * (7.0 * h);
        rpx = 3.0 + 3.6 * t.y * (0.8 + 0.2 * exp(-t.x / 0.4));
      } else {
        uint k = saat + j;
        vec3 d = vec3(gauss(k, 112u), 0.35 * gauss(k, 113u), gauss(k, 114u)) * (0.005 + 0.009 * zufall(k, 111u));
        p = ort + d;
        c = mix(uFarbeMelodie, KALT, 0.35) * (0.5 * h * (0.35 + 0.65 * zufall(k, 115u)));
        rpx = 0.9 + 0.7 * zufall(k, 116u);
      }
    }
  } else {
    // Hof der Toene (weicher Puffer): ein zarter Schein in der Farbe der Melodie um jeden jungen Stern.
    int s = int(i % ${PLAETZE.toene}u);
    vec4 t = uTon[s];
    if (t.y > 0.0 && t.x >= 0.0 && t.x < TON_LEBEN) {
      float phase = komponente(uTonPhase[s / 4], s - 4 * (s / 4));
      p = tonOrt(t, phase);
      c = uFarbeMelodie * (0.16 * tonHell(t) * lebt);
      weltR = 0.02 + 0.02 * t.y;
    }
  }
  vec4 kopf = uMvp * vec4(p, 1.0);
  if (max(c.r, max(c.g, c.b)) + staub <= 1e-5 || kopf.w <= 1e-4) {
    // Nichts zu sehen: ausserhalb des Sichtvolumens, es wird nichts gezeichnet.
    gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
    vLokal = vec2(0.0);
    vMass = vec2(0.0, 1.0);
    vFarbe = vec4(0.0);
    vForm = 0.0;
    return;
  }
  // Ein Kick rueckt das Bild einen Hauch heran; der ferne Himmel bleibt fast stehen - daran liest das Auge die Tiefe.
  float schub = 1.0 + (ruhig ? 0.0 : 0.010) * uLage.z * lebt * (1.0 - 0.75 * fern);
  vec2 a = (kopf.xy / kopf.w * schub * 0.5 + 0.5) * uPuffer;
  vec2 b = a;
  if (schweif) {
    vec4 hinten = uMvp * vec4(q, 1.0);
    if (hinten.w > 1e-4) b = (hinten.xy / hinten.w * schub * 0.5 + 0.5) * uPuffer;
  }
  vec2 d = a - b;
  float lang = length(d);
  float laenge = min(lang, 60.0 * uPx);
  vec2 achse = lang > 1e-3 ? d / lang : vec2(1.0, 0.0);
  vec2 quer = vec2(-achse.y, achse.x);
  // Naehere Teilchen sind groesser (Perspektive), in Grenzen; der Himmel hat keine.
  float tiefe = fern > 0.5 ? 1.0 : clamp(uAbstand / kopf.w, 0.6, 1.7);
  float soll = weltR > 0.0 ? weltR * uWeltPx * tiefe : rpx * uPx * tiefe;
  float r = max(soll, weltR > 0.0 ? 1.0 : 0.9);
  // Ein Teilchen, das kleiner als ein Bildpunkt waere, wird stattdessen dunkler.
  float duenn = min(1.0, soll / r);
  float halb = 0.5 * laenge;
  vec2 mitte = a - achse * halb;
  vec2 lokal = vec2(ecke.x * (halb + r), ecke.y * r);
  vec2 px = mitte + achse * lokal.x + quer * lokal.y;
  gl_Position = vec4(px / uPuffer * 2.0 - 1.0, 0.0, 1.0);
  vLokal = lokal;
  vMass = vec2(halb, r);
  // Ein Strich verteilt sein Licht ueber seine Laenge: Sein Kern behaelt die Helligkeit eines Punkts gleicher Groesse.
  vFarbe = vec4(c * (uHell * duenn * duenn * r / (r + halb)), staub * uSkala);
  vForm = form;
}
`;

/** Die Shadertexte (für den Test der Zeichen und der Versionen). */
export const GALAXIE_SHADER = Object.freeze({
  teilchen: Object.freeze({ name: 'Teilchen der Galaxie', vertex: GALAXIE_VS, fragment: TEILCHEN_FS }),
});

/**
 * Die Durchgänge eines Bilds bei voller Qualität: Art im Shader, Zahl der Teilchen (oder Plätze mal Teilchen je Platz),
 * `dicht` (bei tieferer Stufe sinkt die Zahl, und die übrigen Teilchen leuchten dafür heller) und `weich` (gezeichnet in
 * den weichen Puffer, Größe in Welteinheiten).
 */
export const GALAXIE_DURCHGAENGE = Object.freeze([
  Object.freeze({ art: 3, name: 'Himmel', anzahl: 4200, dicht: false, weich: false }),
  Object.freeze({ art: 2, name: 'Halo', anzahl: 2400, dicht: true, weich: false }),
  Object.freeze({ art: 0, name: 'Scheibe', anzahl: 60000, dicht: true, weich: false }),
  Object.freeze({ art: 1, name: 'Kern', anzahl: 14000, dicht: true, weich: false }),
  Object.freeze({ art: 4, name: 'Saum der Stoßwelle', plaetze: 6, jePlatz: 420, dicht: true, weich: false }),
  Object.freeze({ art: 5, name: 'Supernovae', plaetze: 8, jePlatz: 90, dicht: false, weich: false }),
  Object.freeze({ art: 11, name: 'Töne', plaetze: PLAETZE.toene, jePlatz: 6, dicht: false, weich: false }),
  Object.freeze({ art: 9, name: 'Was kommt', anzahl: 1100, dicht: false, weich: false }),
  Object.freeze({ art: 8, name: 'Glühen', anzahl: 300, dicht: false, weich: true }),
  Object.freeze({ art: 6, name: 'Nebel', anzahl: 2600, dicht: false, weich: true }),
  Object.freeze({ art: 7, name: 'Staub', anzahl: 2600, dicht: false, weich: true }),
  Object.freeze({ art: 10, name: 'Schein dessen, was kommt', anzahl: 90, dicht: false, weich: true }),
  Object.freeze({ art: 12, name: 'Hof der Töne', plaetze: PLAETZE.toene, jePlatz: 1, dicht: false, weich: true }),
]);

/**
 * So viele Teilchen zeichnet der Durchgang `d` beim Anteil `anteil` (0,1 … 1) und wie viele je Platz: bei dichten die
 * gekürzte Zahl, sonst die volle — mit Plätzen immer ein Vielfaches davon.
 */
export function galaxieTeilchen(d, anteil) {
  const a = d.dicht ? Math.min(1, Math.max(0.1, Number.isFinite(anteil) ? anteil : 1)) : 1;
  if (d.plaetze) {
    const jePlatz = Math.max(1, Math.round(d.jePlatz * a));
    return { n: d.plaetze * jePlatz, jePlatz };
  }
  return { n: Math.max(1, Math.round(d.anzahl * a)), jePlatz: 0 };
}

function zahl(wert, ersatz) { return typeof wert === 'number' && Number.isFinite(wert) ? wert : ersatz; }
function klemme(x, a, b) { return Math.min(b, Math.max(a, x)); }

const NICHTS3 = Object.freeze([0, 0, 0]);
const TAU = 2 * Math.PI;

/** Ein leeres Bild für das Vorwärmen: Jede Art zeichnet einmal, ohne dass der Puffer der Seite etwas davon sieht. */
const PROBEBILD = Object.freeze({
  mvp: new Float32Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]), abstand: 4, mass: 1, weltPx: 0, pufferPx: [1, 1],
  dprSkala: 1, zeit: 0, dreh: 0, pegel: new Float32Array(4), lage: new Float32Array(4), bahn: new Float32Array(64),
  hoch: new Float32Array(16), ringe: new Float32Array(24).fill(-1), funken: new Float32Array(32).fill(-1),
  glitzer: new Float32Array(32).fill(-1), toene: new Float32Array(4 * PLAETZE.toene).fill(-1),
  tonPhase: new Float32Array(PLAETZE.toene), kommt: new Float32Array(4), anteil: 1, kontrast: { von: 0.22, bis: 0.62 },
  farben: {}, grund: NICHTS3, grundSrgb: NICHTS3, hell: false,
});

/**
 * Legt den Zeichner der Galaxie auf dem Kontext der Leinwand an. `null`, wenn die Leinwand keinen WebGL-2-Kontext hat.
 *
 * @param {HTMLCanvasElement} canvas die Leinwand, deren Kontext der Zeichner der Seite schon angelegt hat
 * @returns {{vorbereiten: () => boolean, zeichne: (bild: object) => boolean, info: () => object, verwerfen: () => void} | null}
 */
export function erzeugeGalaxie(canvas) {
  let gl = null;
  try {
    gl = canvas && typeof canvas.getContext === 'function' ? canvas.getContext('webgl2') : null;
  } catch {
    gl = null;
  }
  if (!gl) return null;
  const bau = neuerBau(gl, GALAXIE_SHADER, 'Die Galaxie');
  let verworfen = false;
  let gewaermt = false;
  let teilchen = 0;

  function nachVerlust() {
    // Mit dem Kontext sind die Programme weg; gebaut wird neu beim nächsten Vorbereiten oder Bild.
    bau.vergiss();
    gewaermt = false;
  }
  canvas.addEventListener('webglcontextlost', nachVerlust);

  /** Alle Durchgänge eines Bilds in die Puffer der Bühne (`m` sind ihre Maße); gibt die Zahl der Teilchen zurück. */
  function male(bild, m, buehne) {
    const pr = bau.programme().teilchen;
    const o = pr.o;
    const f = bild.farben ?? {};
    const farbe = (ort, wert) => {
      const c = Array.isArray(wert) && wert.length >= 3 ? wert : NICHTS3;
      gl.uniform3f(ort, c[0], c[1], c[2]);
    };
    const px = Math.max(0.25, zahl(bild.dprSkala, 1)) * m.kuerzung;
    const mass = klemme(zahl(bild.mass, 1), 0.3, 2);
    // Bildpunkte je Welteinheit: aus der Kamera, sonst aus der Höhe des Ausschnitts geschätzt.
    const weltPx = zahl(bild.weltPx, 0) > 0 ? bild.weltPx * px : 0.3 * m.bh;
    const anteil = klemme(zahl(bild.anteil, 1), 0.1, 1);
    const dreh = zahl(bild.dreh, 0) * DREH_ANTEIL;
    gl.useProgram(pr.p);
    gl.uniformMatrix4fv(o.uMvp, false, bild.mvp);
    gl.uniform1f(o.uAbstand, Math.max(0.1, zahl(bild.abstand, 4)));
    gl.uniform1f(o.uZeit, zahl(bild.zeit, 0));
    // Das Muster dreht in einem vollen Kreis (genau), die Feldsterne mit eigenem Tempo (ungekürzt).
    gl.uniform1f(o.uDreh, dreh % TAU);
    gl.uniform1f(o.uDrehFrei, dreh);
    gl.uniform4fv(o.uPegel, bild.pegel);
    gl.uniform4fv(o.uLage, bild.lage);
    gl.uniform2f(o.uKontrast, zahl(bild.kontrast?.von, 0.22), zahl(bild.kontrast?.bis, 0.62));
    gl.uniform4fv(o.uBahn, bild.bahn);
    gl.uniform4fv(o.uHoch, bild.hoch);
    gl.uniform4fv(o.uRing, bild.ringe);
    gl.uniform4fv(o.uFunke, bild.funken);
    gl.uniform4fv(o.uGlitzer, bild.glitzer);
    gl.uniform4fv(o.uTon, bild.toene);
    gl.uniform4fv(o.uTonPhase, bild.tonPhase);
    gl.uniform4fv(o.uKommt, bild.kommt);
    farbe(o.uFarbeBass, f.bass);
    farbe(o.uFarbeBeat, f.beat);
    farbe(o.uFarbeMelodie, f.melodie);
    farbe(o.uFarbeHoch, f.hoehen);
    gl.uniform1f(o.uSkala, m.skala);
    let summe = 0;
    const durchgang = (d, breite, hoehe, massstab) => {
      const { n, jePlatz } = galaxieTeilchen(d, anteil);
      gl.uniform2f(o.uPuffer, breite, hoehe);
      gl.uniform1f(o.uPx, px * mass * massstab);
      gl.uniform1f(o.uWeltPx, weltPx * massstab);
      gl.uniform1i(o.uArt, d.art);
      gl.uniform1i(o.uAnzahl, n);
      gl.uniform1i(o.uJePlatz, jePlatz);
      gl.uniform1f(o.uHell, m.skala * (d.dicht ? 1 / anteil : 1));
      gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, n);
      summe += n;
    };
    for (const d of GALAXIE_DURCHGAENGE) if (!d.weich) durchgang(d, m.bw, m.bh, 1);
    buehne.weich();
    for (const d of GALAXIE_DURCHGAENGE) if (d.weich) durchgang(d, m.wq, m.hq, m.wq / m.bw);
    return summe;
  }

  /** Das Vorwärmen, einmal je Kontext: Das Programm zeichnet jede Art einmal in einen Bildpunkt der Bühne. */
  function waerme(buehne) {
    const m = buehne.beginne(PROBEBILD.pufferPx);
    if (!m) return;
    male(PROBEBILD, m, buehne);
    buehne.schliesse({ grund: NICHTS3, probe: true });
    gewaermt = true;
  }

  return {
    /**
     * Baut die Programme im Hintergrund (ein Schritt je Ruf, ohne zu warten), legt danach die Puffer der Bühne an und
     * wärmt einmal vor: So wartet der erste Wechsel zur Galaxie auf nichts. `true`, wenn nichts mehr zu tun ist.
     */
    vorbereiten() {
      if (verworfen || gl.isContextLost()) return false;
      const buehne = leuchtBuehne(gl);
      const fertig = buehne.vorbereiten();
      const z = bau.schritt();
      if (z === 'fehler') return true;
      if (z !== 'bereit' || !fertig) return false;
      if (!gewaermt && buehne.bereit()) waerme(buehne);
      return true;
    },

    /** Zeichnet ein Bild der Galaxie in den Puffer der Seite. */
    zeichne(bild) {
      if (verworfen || !bild || gl.isContextLost()) return false;
      if (!bild.mvp || bild.mvp.length !== 16) return false;
      const buehne = leuchtBuehne(gl);
      const m = bau.sicher() ? buehne.beginne(bild.pufferPx) : null;
      if (!m) {
        // Gescheitert: Das letzte Bild des vorigen Stils darf nicht unter der Meldung stehen bleiben.
        buehne.leere(bild.grundSrgb, Boolean(bild.hell));
        return false;
      }
      teilchen = male(bild, m, buehne);
      return buehne.schliesse({ grund: bild.grund, tiefe: TIEFE, hell: Boolean(bild.hell) });
    },

    /** Bauzustand, Fehlersatz, ob die Puffer Gleitkomma sind, und die Teilchen des letzten Bilds. */
    info() {
      if (verworfen) return { zustand: 'ungebaut', fehler: '', hdr: false, teilchen: 0 };
      const b = leuchtBuehne(gl).info();
      const fehler = bau.fehler() || (b.zustand === 'fehler' ? b.fehler : '');
      return { zustand: fehler ? 'fehler' : bau.zustand(), fehler, hdr: b.hdr, teilchen };
    },

    /** Gibt alles frei; danach tut der Zeichner nichts mehr (der Kontext gehört dem Zeichner der Seite). */
    verwerfen() {
      if (verworfen) return;
      verworfen = true;
      canvas.removeEventListener('webglcontextlost', nachVerlust);
      bau.verwerfen();
      verwerfeLeuchtBuehne(gl);
    },
  };
}
