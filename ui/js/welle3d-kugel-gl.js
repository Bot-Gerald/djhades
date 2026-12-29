/**
 * Der WebGL-2-Zeichner der Klangkugel (3D-Ansicht eines Decks, Stil „Kugel“): eine Kugel aus Teilchen, durch die man
 * hindurchsieht — aus dem, was am Kopf klingt.
 *
 * Keine Fläche, kein Netz: Jedes Teilchen ist ein weiches, leuchtendes Sprite (je Instanz vier Ecken aus `gl_VertexID`,
 * alles Übrige aus `gl_InstanceID` — kein Eckpuffer, kein Attribut). Gemischt wird additiv, ohne Tiefe: Die Rückseite
 * scheint durch die Vorderseite, und weil die Schale strömt, wandern beide gegeneinander — daran liest das Auge die
 * Tiefe.
 */

import { ZUFALL_GLSL, TEILCHEN_FS, leuchtBuehne, verwerfeLeuchtBuehne, neuerBau } from './welle3d-leucht-gl.js';

/** Die Datentextur: Zeile 0 je Breitengrad (harmonisch, perkussiv, perkussiv alt, frei), Zeile 1 je Strahl (Länge). */
export const DATEN_BREITE = 64;
export const DATEN_HOEHE = 2;
/** Textureinheit der Datentextur — 0 bis 2 benutzt der Zeichner der Seite, 4 bis 7 die Leuchtbühne. */
const EINHEIT = 3;
/** Der Radius des Taktrings in Kugelradien (der Ring atmet nicht mit). */
export const TAKTRING_RADIUS = 1.52;

// ── Shader ────────────────────────────────────────────────────────────────────────────────────────────────────────
// Reines ASCII auch in den Kommentaren: Der Shader-Pruefer von WebGL laesst keine anderen Zeichen zu.

const KUGEL_VS = `#version 300 es
// Klangkugel aus Teilchen: je Instanz ein weiches Sprite (vier Ecken aus gl_VertexID), alles Uebrige aus gl_InstanceID.
precision highp float;
precision highp int;

uniform mat4 uMvp;
uniform vec2 uPuffer;
uniform float uPx;
uniform float uWeltPx;
uniform float uAbstand;
uniform vec3 uAuge;
uniform vec3 uRechts;
uniform vec3 uOben;
uniform float uZeit;
uniform float uDrehung;
uniform float uRadius;
uniform float uWelleHub;
uniform float uZackeHub;
uniform vec2 uSaat;
uniform vec2 uBreite;
uniform sampler2D uDaten;
uniform vec4 uPegel;
uniform float uKick;
uniform float uDatenAnteil;
uniform float uRuhig;
uniform vec2 uRinge[3];
uniform vec4 uKommt[2];
uniform vec3 uKommtFarbe[2];
uniform vec2 uTakt;
uniform vec3 uFarbeBass;
uniform vec3 uFarbeBeat;
uniform vec3 uFarbeMelodie;
uniform vec3 uFarbeHoch;
uniform vec3 uFarbeKopf;
uniform int uArt;
uniform int uAnzahl;
uniform float uHell;

out vec2 vLokal;
out vec2 vMass;
out vec4 vFarbe;
out float vForm;
${ZUFALL_GLSL}
const float TAKTRING = ${TAKTRING_RADIUS};

// Gitterzelle -> Zufallszahl: je Achse eine grosse Primzahl, verknuepft mit XOR (ein bekannter raeumlicher
// Hash aus der Kollisionserkennung), danach eigenes Durchmischen.
uint mische(ivec3 zelle) {
  uvec3 u = uvec3(zelle + 4096);
  uint h = u.x * 73856093u ^ u.y * 19349669u ^ u.z * 83492791u;
  h ^= h >> 13u;
  h *= 1274126177u;
  h ^= h >> 16u;
  return h;
}

// Das Profil der Mitten am Breitengrad: harmonisch, perkussiv, perkussiv des vorigen Schlags. Ausserhalb der Mitten 0.
vec3 profil(float breite) {
  float u = (breite - uBreite.x) / (uBreite.y - uBreite.x);
  float rand = smoothstep(-0.05, 0.0, u) * (1.0 - smoothstep(1.0, 1.05, u));
  vec2 st = vec2((clamp(u, 0.0, 1.0) * 63.0 + 0.5) / 64.0, 0.25);
  return texture(uDaten, st).rgb * rand;
}

// Weiche Wellen, die langsam um die Kugel wandern: 0 ... 1.
float welle(vec3 d, float breite) {
  float laenge = length(d.xz) > 1e-5 ? atan(d.z, d.x) : 0.0;
  float a = sin(6.0 * laenge - 0.9 * uZeit + 5.0 * breite);
  float b = sin(4.0 * laenge + 0.55 * uZeit - 3.0 * breite + 1.3);
  return 0.5 + 0.25 * (a + b);
}

// Scharfe Zacken: in gut der Haelfte der Gitterzellen ein Punkt, nahe ihm ein spitzer Kegel. Die Saat verschiebt das
// Gitter, so steht jeder Schlag woanders.
float zacken(vec3 d, float saat) {
  vec3 p = d * 4.2 + vec3(fract(saat * 0.6180) * 37.0, fract(saat * 0.3771) * 53.0, fract(saat * 0.7913) * 29.0);
  vec3 zelle = floor(p);
  vec3 f = p - zelle;
  float best = 0.0;
  for (int i = -1; i <= 1; i++) {
    for (int j = -1; j <= 1; j++) {
      for (int k = -1; k <= 1; k++) {
        ivec3 n = ivec3(zelle) + ivec3(i, j, k);
        uint h = mische(n);
        if (((h >> 27u) & 7u) < 3u) continue;
        vec3 punkt = vec3(i, j, k) + 0.15 + 0.7 * vec3(float(h & 1023u), float((h >> 10u) & 1023u), float((h >> 20u) & 1023u)) / 1023.0;
        float hoehe = float((h >> 7u) & 255u) / 255.0;
        float s = max(0.0, 1.0 - length(punkt - f) / 0.36);
        best = max(best, (0.45 + 0.55 * hoehe) * s * s);
      }
    }
  }
  return best;
}

// Eine gleichmaessig verteilte Richtung aus zwei Zufallszahlen.
vec3 irgendwohin(float u, float v) {
  float y = 1.0 - 2.0 * u;
  float rad = sqrt(max(1.0 - y * y, 0.0));
  return vec3(rad * cos(TAU * v), y, rad * sin(TAU * v));
}

// Um die Achse der Kugel gedreht.
vec3 umAchse(vec3 d, float w) {
  float co = cos(w);
  float si = sin(w);
  return vec3(d.x * co - d.z * si, d.y, d.x * si + d.z * co);
}

// Richtung Nummer i von n auf der Schale, noch ohne Stroemung: die Hoehe gleichmaessig, die Laenge im goldenen Winkel
// (ganzzahlig gerechnet: grosse Nummern verschmieren nicht), um einen Punktabstand verwuerfelt - gleichmaessig dicht,
// aber ohne die Reihen des Gitters.
vec3 richtung(uint i, int n, out float breite) {
  float fn = float(max(n, 1));
  float y = 1.0 - 2.0 * (float(i) + 0.5) / fn;
  float rad = sqrt(max(1.0 - y * y, 0.0));
  float laenge = TAU * float((i * 2654435769u) >> 8u) * (1.0 / 16777216.0);
  vec3 d = vec3(rad * cos(laenge), y, rad * sin(laenge));
  float weite = sqrt(12.566 / fn);
  d = normalize(d + weite * (vec3(zufall(i, 71u), zufall(i, 72u), zufall(i, 73u)) - 0.5));
  breite = asin(clamp(d.y, -1.0, 1.0));
  return d;
}

// Die Stroemung der Schale: Jeder Breitengrad zieht mit eigenem Tempo um die Achse, manche Baender gegen den Lauf - wie
// die Wolkenbaender eines Gasriesen. 1 ist das Tempo der Kugel selbst.
float stroemung(float breite) { return 0.6 + 0.9 * sin(5.0 * breite + 0.8); }

// Die Stosswelle eines Kicks: ihr Radius in Kugelradien nach dem Alter x (0 ... 1).
float stossRadius(float x) {
  return 0.2 + 1.75 * (1.0 - (1.0 - x) * (1.0 - x));
}

// Eine Flammenzunge der Krone: vom Fuss radial hinaus, zur Spitze hin leicht nach aussen gebogen, t von 0 bis 1.
vec3 bogen(vec3 fuss, vec3 aus, float hoch, float t) {
  return fuss * (uRadius * 1.02 + hoch * (1.15 * t - 0.3 * t * t)) + aus * (0.3 * hoch * t * t);
}

void main() {
  uint i = uint(gl_InstanceID);
  vec2 ecke = vec2(float(gl_VertexID & 1), float(gl_VertexID >> 1)) * 2.0 - 1.0;
  bool ruhig = uRuhig > 0.5;
  vec3 p = vec3(0.0);
  vec3 q = vec3(0.0);
  vec3 c = vec3(0.0);
  bool schweif = false;
  float rpx = 1.0;
  float weltR = 0.0;
  vec3 blick = normalize(uAuge);
  if (uArt == 0) {
    // Schale: stroemt in Baendern, atmet mit dem Bass; die Melodie hebt und faerbt ihre Breitengrade, der Beat schiesst
    // Stacheln heraus.
    float breite;
    vec3 d0 = richtung(i, uAnzahl, breite);
    float v = stroemung(breite);
    vec3 d = umAchse(d0, uDrehung * v);
    vec3 pr = profil(breite);
    float w = pr.r > 0.002 ? welle(d, breite) : 0.0;
    float z = 0.0;
    if (uZackeHub * max(pr.g, pr.b) > 1e-4) {
      z = pr.g * zacken(d, uSaat.x);
      if (pr.b > 0.002) z = max(z, pr.b * zacken(d, uSaat.y));
    }
    // Laeuft die Stosswelle eines Kicks durch die Schale, gibt sie kurz nach.
    float stoss = 0.0;
    for (int s = 0; s < 3; s++) {
      float x = uRinge[s].x;
      if (x < 1.0 && uRinge[s].y > 0.0) {
        float a = (stossRadius(x) - 1.0) / 0.16;
        stoss += uRinge[s].y * exp(-a * a) * (1.0 - x);
      }
    }
    // Die Teilchen eines Stachels verteilen sich ueber seine Hoehe: ein gefuellter Dorn, keine versetzte Kappe.
    float stachel = uZackeHub * z * sqrt(sqrt(z)) * (0.25 + 0.75 * zufall(i, 76u));
    float r = uRadius * (1.0 + uWelleHub * pr.r * (0.35 + 0.65 * w) + stachel + 0.06 * stoss);
    r *= 1.0 + 0.014 * (zufall(i, 74u) - 0.5);
    p = d * r;
    float band = clamp(pr.r * 1.4, 0.0, 1.0);
    float spitze = smoothstep(0.0, 0.25, z);
    // Klingende Baender ziehen ihre Teilchen zu Strichen entgegen der Stroemung; ein Stachel zieht ihn zur Oberflaeche.
    if (spitze > 0.3) {
      q = d * (r - 0.5 * uRadius * stachel);
    } else {
      float zug = (0.012 + 0.085 * band * w) * (ruhig ? 0.3 : 1.0) * sign(v);
      q = umAchse(d0, uDrehung * v - zug) * r;
    }
    schweif = true;
    vec3 grundton = mix(vec3(0.40, 0.50, 0.70), uFarbeBass, 0.4 * clamp(uPegel.x + uKick, 0.0, 1.0));
    c = grundton * (0.10 + 0.22 * uPegel.x + 0.45 * uKick + 0.8 * stoss);
    c += uFarbeMelodie * band * (0.55 + 1.2 * w);
    c = mix(c, uFarbeBeat * (1.7 + 1.3 * smoothstep(0.35, 0.95, z)), spitze);
    // Wenige helle, viele leise Teilchen.
    float gr = pow(zufall(i, 75u), 3.0);
    c *= 0.45 + 1.6 * gr;
    rpx = 0.85 + 1.5 * gr + 0.7 * band * w + 1.2 * spitze;
    // Die Rueckseite: dunkler und kleiner als die Vorderseite.
    float vorn = dot(normalize(d), blick);
    c *= 0.42 + 0.58 * smoothstep(-0.4, 0.5, vorn);
    rpx *= mix(0.72, 1.0, smoothstep(-0.5, 0.5, vorn));
  } else if (uArt == 1) {
    // Kern: der Bass als dichte Wolke in der Mitte; ein Kick laesst sie leuchten und wachsen.
    float ra = sqrt(-2.0 * log(max(zufall(i, 11u), 1e-6)));
    float rb = sqrt(-2.0 * log(max(zufall(i, 13u), 1e-6)));
    float wa = TAU * zufall(i, 12u) + 0.7 * uDrehung;
    vec3 g = vec3(ra * cos(wa), rb * cos(TAU * zufall(i, 14u)), ra * sin(wa));
    float sigma = uRadius * (0.075 + 0.07 * uPegel.x + 0.10 * uKick);
    p = g * sigma;
    float rho2 = dot(g, g);
    c = mix(uFarbeBass, vec3(1.0), 0.7 * exp(-0.8 * rho2));
    c *= (0.06 + 0.6 * uPegel.x + 1.3 * uKick) * (0.45 + 0.55 * zufall(i, 15u));
    rpx = 1.1 + 1.4 * zufall(i, 16u);
  } else if (uArt == 2) {
    // Stosswelle: je Kick eine duenne Kugelschale aus Funken, vom Kern nach aussen, mit kurzem Schweif nach innen.
    int s = int(i % 3u);
    uint j = i / 3u;
    vec2 ring = uRinge[s];
    if (ring.x < 1.0 && ring.y > 0.0) {
      float x = ring.x;
      vec3 d = irgendwohin(zufall(j, 21u + uint(s)), zufall(j, 24u + uint(s)));
      float rs = uRadius * stossRadius(x) * (1.0 + 0.02 * (zufall(j, 27u) - 0.5));
      p = d * rs;
      q = d * (rs - 0.10 * uRadius * (1.0 - x));
      schweif = true;
      float a = ring.y * pow(1.0 - x, 1.3) * smoothstep(0.0, 0.05, x);
      c = mix(uFarbeBass, vec3(1.0), 0.5 * (1.0 - x)) * (1.3 * a * (0.3 + 0.7 * zufall(j, 29u)));
      rpx = 0.9 + 0.8 * zufall(j, 28u);
    }
  } else if (uArt == 3) {
    // Krone: die Hoehen als Kranz aus 64 Flammenzungen um den Nordpol, je Zeile so lang, wie sie laut ist - das
    // Spektrum der Hoehen steht als Krone auf der Kugel.
    int j = int(i % 64u);
    uint k = i / 64u;
    int zeile = j < 32 ? j : 63 - j;
    float pegel = texelFetch(uDaten, ivec2(zeile, 1), 0).r;
    if (pegel > 0.015) {
      float laenge = TAU * (float(j) + 0.25 + 0.5 * zufall(k, 37u + uint(j))) / 64.0 + 0.6 * uDrehung;
      float pol = 0.38 + 0.07 * zufall(k, 31u + uint(j));
      vec3 fuss = vec3(sin(pol) * cos(laenge), cos(pol), sin(pol) * sin(laenge));
      // Vom Pol weg: die Richtung, in die sich die Zunge biegt.
      vec3 aus = vec3(cos(pol) * cos(laenge), -sin(pol), cos(pol) * sin(laenge));
      float tempo = (0.35 + 0.5 * zufall(k, 32u + uint(j))) * (ruhig ? 0.3 : 1.0);
      float t = fract(zufall(k, 33u + uint(j)) + uZeit * tempo);
      float hoch = pegel * (0.55 + 0.45 * zufall(k, 34u + uint(j))) * 0.8 * uRadius;
      p = bogen(fuss, aus, hoch, t);
      q = bogen(fuss, aus, hoch, max(t - 0.06, 0.0));
      schweif = true;
      c = uFarbeHoch * (1.1 * pegel * pow(1.0 - t, 1.1) * (0.3 + 0.7 * zufall(k, 35u + uint(j))));
      rpx = 0.8 + 0.6 * zufall(k, 36u + uint(j));
    }
  } else if (uArt == 4) {
    // Vorschau: ein gestrichelter Ring in der Farbe der Ebene, die gleich einsetzt; er naehert sich der Kugel.
    int s = int(i % 2u);
    uint k = i / 2u;
    vec4 kommt = uKommt[s];
    if (kommt.x > 0.0) {
      float n2 = float(max(uAnzahl / 2, 1));
      float a = TAU * (float(k) + 0.5) / n2 + (s == 0 ? 0.12 : -0.12) * uZeit;
      float strich = step(0.38, fract(a * 28.0 / TAU));
      float rr = uRadius * kommt.x * (1.0 + 0.012 * (zufall(k, 41u) - 0.5));
      p = (cos(a) * uRechts + sin(a) * uOben) * rr;
      c = uKommtFarbe[s] * (1.5 * kommt.y * strich);
      rpx = 1.15;
    }
  } else if (uArt == 5) {
    // Staub: feine Teilchen im Raum um die Kugel; sie funkeln mit den Hoehen.
    vec3 d = irgendwohin(zufall(i, 51u), zufall(i, 52u) + uDrehung * (0.04 + 0.08 * zufall(i, 53u)));
    p = vec3(d.x, d.y * 0.8, d.z) * (uRadius * (1.18 + 1.5 * pow(zufall(i, 54u), 1.6)));
    float funkeln = 0.35 + 0.65 * pow(0.5 + 0.5 * sin(TAU * (zufall(i, 55u) + uZeit * (0.2 + 0.9 * zufall(i, 56u)))), 4.0);
    c = mix(vec3(0.50, 0.58, 0.75), uFarbeHoch, 0.6) * ((0.04 + 0.5 * uPegel.w * funkeln) * funkeln);
    rpx = 0.8 + 0.9 * zufall(i, 57u);
  } else if (uArt == 6) {
    // Kernschein (weicher Puffer): das Leuchten des Basses um den Kern.
    p = (vec3(zufall(i, 62u), zufall(i, 63u), zufall(i, 64u)) - 0.5) * (0.3 * uRadius);
    c = uFarbeBass * (0.12 * (0.05 + 0.45 * uPegel.x + 0.9 * uKick));
    weltR = uRadius * (0.45 + 0.5 * zufall(i, 61u) + 0.25 * uKick);
  } else if (uArt == 7) {
    // Aura (weicher Puffer): ein Hauch um die Schale - Bass ueberall, Melodie auf ihren Breitengraden.
    vec3 d = irgendwohin(zufall(i, 66u), zufall(i, 67u) + uDrehung / TAU);
    vec3 pr = profil(asin(clamp(d.y, -1.0, 1.0)));
    p = d * (uRadius * 1.02);
    c = (uFarbeBass * (0.03 + 0.30 * uPegel.x + 0.5 * uKick) + uFarbeMelodie * (0.6 * pr.r)) * 0.05;
    weltR = uRadius * 0.28;
  } else if (uTakt.x >= 0.0) {
    // Taktring: ein feiner Ring um den Aequator, fest im Raum. Ein heller Kopf laeuft in jedem Takt einmal herum - vorn
    // in der Mitte ist die Eins, von dort nach rechts - und zieht einen Schweif nach; an den Schlaegen sitzen Marken, und
    // jeder Schlag laesst den Ring kurz aufleuchten.
    float u = (float(i) + zufall(i, 81u)) / float(max(uAnzahl, 1));
    float a = TAU * u;
    vec3 nah = vec3(-uRechts.z, 0.0, uRechts.x);
    float rr = TAKTRING * (1.0 + 0.012 * gauss(i, 400u));
    vec3 hoehe = vec3(0.0, 0.010 * gauss(i, 410u), 0.0);
    p = (cos(a) * nah + sin(a) * uRechts) * rr + hoehe;
    // Ein kurzer Strich entlang des Rings: Aus den Teilchen wird eine Linie.
    q = (cos(a - 0.014) * nah + sin(a - 0.014) * uRechts) * rr + hoehe;
    schweif = true;
    float hinter = fract(uTakt.x - u);
    float schlaege = max(uTakt.y, 1.0);
    float zurMarke = abs(fract(u * schlaege + 0.5) - 0.5) / schlaege;
    float marke = exp(-(zurMarke * zurMarke) / (0.004 * 0.004));
    float puls = exp(-6.0 * fract(uTakt.x * schlaege));
    float kopf = 0.8 * exp(-7.0 * hinter) + 1.8 * exp(-70.0 * hinter);
    c = uFarbeKopf * kopf + vec3(0.62, 0.70, 0.86) * (0.10 + 0.10 * puls + 0.55 * marke);
    // Hinter der Kugel ist der Ring dunkler als vorn.
    c *= (0.5 + 0.5 * zufall(i, 82u)) * (0.6 + 0.4 * cos(a));
    rpx = 0.8 + 0.5 * zufall(i, 83u) + 1.6 * exp(-70.0 * hinter) + 1.2 * marke;
  }
  // Ohne Daten am Kopf weicht die Farbe ins Grau.
  c = mix(vec3(dot(c, vec3(0.2126, 0.7152, 0.0722))), c, uDatenAnteil);
  vec4 kopfPunkt = uMvp * vec4(p, 1.0);
  if (max(c.r, max(c.g, c.b)) <= 1e-5 || kopfPunkt.w <= 1e-4) {
    // Nichts zu sehen: ausserhalb des Sichtvolumens, es wird nichts gezeichnet.
    gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
    vLokal = vec2(0.0);
    vMass = vec2(0.0, 1.0);
    vFarbe = vec4(0.0);
    vForm = 0.0;
    return;
  }
  vec2 a = (kopfPunkt.xy / kopfPunkt.w * 0.5 + 0.5) * uPuffer;
  vec2 b = a;
  if (schweif) {
    vec4 hinten = uMvp * vec4(q, 1.0);
    if (hinten.w > 1e-4) b = (hinten.xy / hinten.w * 0.5 + 0.5) * uPuffer;
  }
  vec2 strecke = a - b;
  float lang = length(strecke);
  float laenge = min(lang, 48.0 * uPx);
  vec2 achse = lang > 1e-3 ? strecke / lang : vec2(1.0, 0.0);
  vec2 quer = vec2(-achse.y, achse.x);
  // Naehere Teilchen sind groesser (Perspektive), in Grenzen.
  float tiefe = clamp(uAbstand / kopfPunkt.w, 0.6, 1.7);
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
  vFarbe = vec4(c * (uHell * duenn * duenn * r / (r + halb)), 0.0);
  vForm = 0.0;
}
`;

/** Die Shadertexte (für den Test der Zeichen und der Versionen). */
export const KUGEL_SHADER = Object.freeze({
  teilchen: Object.freeze({ name: 'Teilchen der Kugel', vertex: KUGEL_VS, fragment: TEILCHEN_FS }),
});

/**
 * Die Durchgänge eines Bilds bei voller Qualität: Art im Shader, Zahl der Teilchen, `plaetze` (die Zahl bleibt ein
 * Vielfaches davon: Stoßwellen, Ströme der Krone, Ringe der Vorschau), `dicht` (bei tieferer Stufe sinkt die Zahl, und die
 * übrigen Teilchen leuchten dafür heller) und `weich` (gezeichnet in den weichen Puffer, Größe in Welteinheiten).
 */
export const KUGEL_DURCHGAENGE = Object.freeze([
  Object.freeze({ art: 5, name: 'Staub', anzahl: 2600, plaetze: 1, dicht: true, weich: false }),
  Object.freeze({ art: 0, name: 'Schale', anzahl: 26000, plaetze: 1, dicht: true, weich: false }),
  Object.freeze({ art: 1, name: 'Kern', anzahl: 5200, plaetze: 1, dicht: true, weich: false }),
  Object.freeze({ art: 2, name: 'Stoßwelle', anzahl: 12000, plaetze: 3, dicht: true, weich: false }),
  Object.freeze({ art: 3, name: 'Krone', anzahl: 5760, plaetze: 64, dicht: true, weich: false }),
  Object.freeze({ art: 8, name: 'Taktring', anzahl: 4200, plaetze: 1, dicht: true, weich: false }),
  Object.freeze({ art: 4, name: 'Vorschau', anzahl: 720, plaetze: 2, dicht: false, weich: false }),
  Object.freeze({ art: 6, name: 'Kernschein', anzahl: 28, plaetze: 1, dicht: false, weich: true }),
  Object.freeze({ art: 7, name: 'Aura', anzahl: 220, plaetze: 1, dicht: false, weich: true }),
]);

/** Je Qualitätsstufe der Anteil der Teilchen (welle3d-qualitaet.js, Q0 … Q5). */
export const KUGEL_ANTEIL = Object.freeze([1, 0.85, 0.7, 0.55, 0.45, 0.35]);

/**
 * So viele Teilchen zeichnet der Durchgang `d` beim Anteil `anteil` (0,1 … 1): bei dichten die gekürzte Zahl, sonst die
 * volle — immer ein Vielfaches seiner Plätze und mindestens ein Teilchen je Platz.
 */
export function teilchenZahl(d, anteil) {
  const a = d.dicht ? Math.min(1, Math.max(0.1, Number.isFinite(anteil) ? anteil : 1)) : 1;
  const plaetze = Math.max(1, d.plaetze | 0);
  return plaetze * Math.max(1, Math.round((d.anzahl * a) / plaetze));
}

const NICHTS3 = Object.freeze([0, 0, 0]);
const EINHEITSMATRIX = new Float32Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]);

/** Ein leeres Bild für das Vorwärmen: Jede Art zeichnet ein Teilchen, das nichts zeigt. */
const PROBEBILD = Object.freeze({
  pufferPx: [1, 1], pxSkala: 1, mvp: EINHEITSMATRIX, auge: [0, 0, 4], rechts: [1, 0, 0], oben: [0, 1, 0], abstand: 4,
  weltAnteil: 0.25, radius: 1, zeit: 0, drehung: 0, welleHub: 0, zackeHub: 0, saat: [0, 0], breite: [-1, 1],
  daten: new Float32Array(DATEN_BREITE * DATEN_HOEHE * 4), pegel: new Float32Array(4), kick: 0, datenAnteil: 0, ruhig: false,
  ringe: new Float32Array([2, 0, 2, 0, 2, 0]), kommt: new Float32Array(8), kommtFarben: new Float32Array(6), takt: [-1, 4],
  anteil: 1,
  farben: { grund: NICHTS3, grundSrgb: NICHTS3, bass: NICHTS3, beat: NICHTS3, melodie: NICHTS3, hoch: NICHTS3, kopf: NICHTS3 },
  hell: false,
});

// ── Der Zeichner ──────────────────────────────────────────────────────────────────────────────────────────────────

/**
 * Der Zeichner der Kugel auf dem Kontext, den der Zeichner der Seite auf `canvas` angelegt hat. Erst rufen, wenn es ihn
 * gibt: Ein frischer Kontext hätte andere Merkmale.
 *
 * @param {HTMLCanvasElement} canvas
 * @returns {{ok: true, zeichner: object} | {ok: false, text: string}}
 */
export function erzeugeKugelZeichner(canvas) {
  let gl = null;
  try {
    gl = canvas?.getContext?.('webgl2') ?? null;
  } catch {
    gl = null;
  }
  if (!gl) return { ok: false, text: 'Die Kugel braucht WebGL 2.' };

  // Die Bühne teilt sich die Kugel mit der Galaxie; gefragt wird sie bei jedem Gebrauch neu (gibt eine der beiden sie
  // frei, entsteht beim nächsten Gebrauch eine frische).
  const buehne = () => leuchtBuehne(gl);
  const bau = neuerBau(gl, KUGEL_SHADER, 'Die Kugel');
  let verloren = gl.isContextLost();
  let verworfen = false;
  let daten = null;
  let datenFehler = '';
  let gewaermt = false;
  let teilchen = 0;

  function vergiss() {
    bau.vergiss();
    daten = null;
    datenFehler = '';
    gewaermt = false;
  }
  function beiVerlust() { verloren = true; vergiss(); }
  function beiZurueck() { if (!verworfen) { verloren = false; vergiss(); } }
  canvas.addEventListener('webglcontextlost', beiVerlust);
  canvas.addEventListener('webglcontextrestored', beiZurueck);

  function lebt() { return !verworfen && !verloren && !gl.isContextLost(); }

  /** Die Datentextur — einmal je Kontext. `false`, wenn die GPU sie verweigert. */
  function legeDatenAn() {
    if (daten) return true;
    if (datenFehler) return false;
    gl.getError();
    const t = gl.createTexture();
    gl.activeTexture(gl.TEXTURE0 + EINHEIT);
    gl.bindTexture(gl.TEXTURE_2D, t);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA16F, DATEN_BREITE, DATEN_HOEHE);
    gl.activeTexture(gl.TEXTURE0);
    if (!t || gl.getError() !== gl.NO_ERROR) {
      if (t) gl.deleteTexture(t);
      datenFehler = 'Die Kugel ließ sich auf dieser Grafikkarte nicht anlegen (RGBA16F).';
      return false;
    }
    daten = t;
    return true;
  }

  /** Alle Durchgänge eines Bilds in die Puffer der Bühne (`m` sind ihre Maße); gibt die Zahl der Teilchen zurück. */
  function male(bild, m) {
    const pr = bau.programme().teilchen;
    const o = pr.o;
    const f = bild.farben ?? {};
    const farbe = (ort, wert) => { const c = wert ?? NICHTS3; gl.uniform3f(ort, c[0], c[1], c[2]); };
    const px = Math.max(0.25, (bild.pxSkala ?? 1) * m.kuerzung);
    const weltPx = Math.max(0, bild.weltAnteil ?? 0.25) * m.bh;
    const anteil = Math.min(1, Math.max(0.1, bild.anteil ?? 1));
    gl.activeTexture(gl.TEXTURE0 + EINHEIT);
    gl.bindTexture(gl.TEXTURE_2D, daten);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, DATEN_BREITE, DATEN_HOEHE, gl.RGBA, gl.FLOAT, bild.daten);
    gl.useProgram(pr.p);
    gl.uniform1i(o.uDaten, EINHEIT);
    gl.uniformMatrix4fv(o.uMvp, false, bild.mvp);
    gl.uniform1f(o.uAbstand, Math.max(0.1, bild.abstand ?? 4));
    farbe(o.uAuge, bild.auge);
    farbe(o.uRechts, bild.rechts);
    farbe(o.uOben, bild.oben);
    gl.uniform1f(o.uZeit, bild.zeit ?? 0);
    gl.uniform1f(o.uDrehung, bild.drehung ?? 0);
    gl.uniform1f(o.uRadius, bild.radius ?? 1);
    gl.uniform1f(o.uWelleHub, bild.welleHub ?? 0);
    gl.uniform1f(o.uZackeHub, bild.zackeHub ?? 0);
    gl.uniform2f(o.uSaat, bild.saat[0], bild.saat[1]);
    gl.uniform2f(o.uBreite, bild.breite[0], bild.breite[1]);
    gl.uniform4fv(o.uPegel, bild.pegel);
    gl.uniform1f(o.uKick, bild.kick ?? 0);
    gl.uniform1f(o.uDatenAnteil, bild.datenAnteil ?? 0);
    gl.uniform1f(o.uRuhig, bild.ruhig ? 1 : 0);
    gl.uniform2fv(o.uRinge, bild.ringe);
    gl.uniform4fv(o.uKommt, bild.kommt);
    gl.uniform3fv(o.uKommtFarbe, bild.kommtFarben);
    gl.uniform2f(o.uTakt, bild.takt?.[0] ?? -1, bild.takt?.[1] ?? 4);
    farbe(o.uFarbeBass, f.bass);
    farbe(o.uFarbeBeat, f.beat);
    farbe(o.uFarbeMelodie, f.melodie);
    farbe(o.uFarbeHoch, f.hoch);
    farbe(o.uFarbeKopf, f.kopf);
    let summe = 0;
    const durchgang = (d, breite, hoehe, massstab) => {
      const n = teilchenZahl(d, anteil);
      gl.uniform2f(o.uPuffer, breite, hoehe);
      gl.uniform1f(o.uPx, px * massstab);
      gl.uniform1f(o.uWeltPx, weltPx * massstab);
      gl.uniform1i(o.uArt, d.art);
      gl.uniform1i(o.uAnzahl, n);
      gl.uniform1f(o.uHell, m.skala * (d.dicht ? 1 / anteil : 1));
      gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, n);
      summe += n;
    };
    for (const d of KUGEL_DURCHGAENGE) if (!d.weich) durchgang(d, m.bw, m.bh, 1);
    buehne().weich();
    for (const d of KUGEL_DURCHGAENGE) if (d.weich) durchgang(d, m.wq, m.hq, m.wq / m.bw);
    gl.bindTexture(gl.TEXTURE_2D, null);
    gl.activeTexture(gl.TEXTURE0);
    return summe;
  }

  /** Das Vorwärmen, einmal je Kontext: Jedes Programm zeichnet einmal, ohne dass der Puffer der Seite etwas davon sieht. */
  function waerme() {
    const m = buehne().beginne(PROBEBILD.pufferPx);
    if (!m) return;
    male(PROBEBILD, m);
    buehne().schliesse({ grund: NICHTS3, probe: true });
    gewaermt = true;
  }

  const zeichner = {
    /**
     * Baut die Programme, ohne den Bildtakt zu bremsen (ein Schritt je Ruf), legt danach Datentextur und Puffer an und
     * wärmt einmal vor: So wartet der erste Wechsel zur Kugel auf keinen Shader. Gibt den Zustand zurück.
     */
    vorbereiten() {
      if (!lebt()) return bau.zustand();
      const b = buehne();
      const fertig = b.vorbereiten();
      const z = bau.schritt();
      if (z === 'bereit' && fertig && !gewaermt && b.bereit() && legeDatenAn()) waerme();
      return datenFehler || b.info().zustand === 'fehler' ? 'fehler' : z;
    },

    /**
     * Ein Bild der Kugel (Felder siehe welle3d-kugel.js, `zeichne`).
     */
    zeichne(bild) {
      if (!lebt() || !bild) return false;
      const b = buehne();
      const m = bau.sicher() && legeDatenAn() ? b.beginne(bild.pufferPx) : null;
      if (!m) {
        // Gescheitert: Das letzte Bild des vorigen Stils darf nicht unter der Meldung stehen bleiben.
        b.leere(bild.farben?.grundSrgb, Boolean(bild.hell));
        return false;
      }
      teilchen = male(bild, m);
      return b.schliesse({ grund: bild.farben.grund, tiefe: bild.farben.tiefe, hell: Boolean(bild.hell) });
    },

    /** Zustand der Programme, ihr Fehlersatz, ob die Puffer Gleitkomma sind, und die Teilchen des letzten Bilds. */
    info() {
      if (verworfen) return { zustand: 'ungebaut', fehler: '', proben: 0, hdr: false, teilchen: 0, verloren: true };
      const b = buehne().info();
      const fehler = bau.fehler() || datenFehler || (b.zustand === 'fehler' ? b.fehler : '');
      return {
        zustand: fehler ? 'fehler' : bau.zustand(), fehler, proben: 0, hdr: b.hdr, teilchen,
        verloren: verloren || gl.isContextLost(),
      };
    },

    /** Den Kontext gibt der Zeichner der Seite auf. */
    verwerfen() {
      if (verworfen) return;
      if (lebt() && daten) gl.deleteTexture(daten);
      bau.verwerfen();
      verwerfeLeuchtBuehne(gl);
      verworfen = true;
      canvas.removeEventListener('webglcontextlost', beiVerlust);
      canvas.removeEventListener('webglcontextrestored', beiZurueck);
      daten = null;
    },
  };
  return { ok: true, zeichner };
}
