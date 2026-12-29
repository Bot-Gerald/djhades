// Die Bilder der Griffe: was aus vier Schlägen Musik wird, solange man den Griff hält.
//
// Rein gerechnet, ohne DOM.

/** Stützstellen je Bild. */
const STUETZEN = 120;

/** Je Muster sechzehn Schritte und der offene Anteil eines Schritts. */
export const TORE = Object.freeze([
  { name: 'Achtel', schritte: [1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0], offen: 1 },
  { name: 'Sechzehntel, kurz', schritte: [1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1], offen: 0.55 },
  { name: 'Offbeat', schritte: [0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1], offen: 1 },
  { name: 'Galopp', schritte: [1, 0, 1, 1, 1, 0, 1, 1, 1, 0, 1, 1, 1, 0, 1, 1], offen: 0.7 },
  { name: 'Drei gegen vier', schritte: [1, 1, 0, 1, 1, 0, 1, 1, 0, 1, 1, 0, 1, 1, 0, 1], offen: 0.8 },
  { name: 'Pumpen', schritte: [0, 0.35, 0.7, 1, 0, 0.35, 0.7, 1, 0, 0.35, 0.7, 1, 0, 0.35, 0.7, 1], offen: 1 },
  { name: 'Lauf mit Lücken', schritte: [1, 0, 1, 1, 0, 1, 1, 0, 1, 0, 1, 1, 0, 1, 0.6, 1], offen: 0.75 },
  { name: 'Anrollen', schritte: [1, 1, 0, 0, 1, 1, 0, 0, 1, 0, 1, 0, 1, 0.7, 0.85, 1], offen: 0.8 },
]);

/**
 * Die Griffe in der Reihenfolge des Bretts. `griff` ist der Name am Draht (`Griff` in der Engine), `taste` der Platz auf
 * der Tastatur (gilt nur, solange das Brett den Fokus hat), `schlaege` die Länge des Bildes. Der Drop hat seine eigene Fläche
 * (`drop-flaeche.js`) und seine Taste überall.
 */
export const GRIFFE = Object.freeze([
  { griff: 'stottern4', gruppe: 'stottern', name: '1/4', lang: 'Stottern, Viertel', taste: 'Digit1', scheibe: 1, schlaege: 2 },
  { griff: 'stottern8', gruppe: 'stottern', name: '1/8', lang: 'Stottern, Achtel', taste: 'Digit2', scheibe: 1 / 2, schlaege: 2 },
  { griff: 'stottern16', gruppe: 'stottern', name: '1/16', lang: 'Stottern, Sechzehntel', taste: 'Digit3', scheibe: 1 / 4, schlaege: 2 },
  { griff: 'stottern32', gruppe: 'stottern', name: '1/32', lang: 'Stottern, Zweiunddreißigstel', taste: 'Digit4', scheibe: 1 / 8, schlaege: 2 },
  { griff: 'stottern8t', gruppe: 'stottern', name: '1/8T', lang: 'Stottern, Achteltriole', taste: 'Digit5', scheibe: 1 / 3, schlaege: 2 },
  { griff: 'stottern16t', gruppe: 'stottern', name: '1/16T', lang: 'Stottern, Sechzehnteltriole', taste: 'Digit6', scheibe: 1 / 6, schlaege: 2 },
  { griff: 'rueckwaerts', gruppe: 'band', name: 'Rückwärts', lang: 'Rückwärts, je zwei Schläge', taste: 'Digit7', schlaege: 4 },
  { griff: 'bandstopp', gruppe: 'band', name: 'Bandstopp', lang: 'Das Band läuft aus', taste: 'Digit8', schlaege: 4 },
  { griff: 'anlauf', gruppe: 'band', name: 'Anlauf\u2060\u2060', lang: 'Das Band läuft an', taste: 'Digit9', schlaege: 4 },
  { griff: 'takttor', gruppe: 'tor', name: 'Takttor', lang: 'Auf und zu im Takt, acht Muster', taste: 'KeyQ', schlaege: 4 },
  { griff: 'zerlegen', gruppe: 'form', name: 'Zerlegen', lang: 'Gröbere Abtastung, weniger Stufen', taste: 'KeyW', schlaege: 4 },
  { griff: 'hoehenflug', gruppe: 'form', name: 'Höhenflug', lang: 'Der Bass geht, der Hall bleibt stehen', taste: 'KeyE', schlaege: 4 },
  { griff: 'tauchgang', gruppe: 'form', name: 'Tauchgang', lang: 'Die Höhen tauchen ab, mit Resonanz', taste: 'KeyR', schlaege: 4 },
  { griff: 'echowurf', gruppe: 'form', name: 'Echo-Wurf', lang: 'Der letzte Schlag fliegt weiter, das Original schweigt', taste: 'KeyT', schlaege: 4 },
  { griff: 'drop', gruppe: 'drop', name: 'Drop', lang: 'Halten spannt, loslassen schlägt auf der Eins ein', taste: 'Digit0', schlaege: 16 },
]);

const rest = (x, m) => x - Math.floor(x / m) * m;

/** Der Beat, an dem alles gezeigt wird: Kick auf dem Schlag, ein kurzer Schlag dazwischen. */
function beat(lage) {
  const s = rest(lage, 1);
  const auf = s >= 0.5 ? 0.5 * Math.exp(-9 * (s - 0.5)) : 0;
  return Math.min(1, Math.exp(-3.4 * s) + auf);
}

/** Höhe des Balkens an der Lage `x` (in Schlägen): `[oben, unten]`. */
function hoehe(g, x, muster) {
  const anteil = x / g.schlaege;
  if (g.scheibe) {
    const s = rest(x, g.scheibe) / g.scheibe;
    const h = 0.94 * Math.exp(-2.2 * s);
    return [h, h];
  }
  switch (g.griff) {
    case 'rueckwaerts': { const h = 0.94 * beat(2 - rest(x, 2) - 1e-6); return [h, h]; }
    case 'bandstopp': { const lauf = (1 - anteil) ** 2; const h = 0.94 * beat(4 / 3 * (1 - (1 - anteil) ** 3)) * Math.sqrt(lauf); return [h, h]; }
    case 'anlauf': { const h = 0.94 * beat(4 / 3 * anteil ** 3 + 1 - 1 / 3) * Math.min(1, anteil * 1.7); return [h, h]; }
    case 'takttor': {
      const t = TORE[muster] ?? TORE[0];
      const s = x * 4;
      const i = Math.min(15, Math.floor(s));
      const h = s - i < t.offen ? t.schritte[i] * 0.8 : 0;
      return [h, h];
    }
    case 'zerlegen': { const h = Math.max(1, Math.round(beat(Math.floor(x * 4) / 4 + 0.02) * 4)) / 4 * 0.94; return [h, h]; }
    case 'hoehenflug': { const h = 0.94 * beat(x); return [h * (1 - anteil * 0.2), h * (1 - anteil) ** 1.6]; }
    case 'tauchgang': { const h = 0.94 * beat(x); return [h * (1 - anteil) ** 1.6, h * (1 - anteil * 0.2)]; }
    case 'echowurf': {
      const s = rest(x, 0.75) / 0.75;
      const h = 0.94 * 0.68 ** Math.floor(x / 0.75) * Math.exp(-3.4 * s);
      return [h, h];
    }
    default: return [0, 0];
  }
}

/**
 * Der Umriss eines Bildes als geschlossener Pfad.
 * @param {object} g ein Eintrag aus `GRIFFE`
 * @param {number} breite
 * @param {number} hoch
 * @param {number} muster
 */
export function griffUmriss(g, breite, hoch, muster = 0) {
  const mitte = hoch / 2;
  const oben = [];
  const unten = [];
  for (let i = 0; i <= STUETZEN; i += 1) {
    const [o, u] = hoehe(g, Math.min(0.9999, (i + 0.01) / STUETZEN) * g.schlaege, muster);
    const x = (i / STUETZEN * breite).toFixed(1);
    oben.push(`${x} ${(mitte - o * mitte).toFixed(1)}`);
    unten.push(`${x} ${(mitte + u * mitte).toFixed(1)}`);
  }
  return `M${oben.join('L')}L${unten.reverse().join('L')}z`;
}

/** Der Pfad eines Tormusters als kleine Säulen auf einer Grundlinie. */
export function torPfad(muster, breite, hoch) {
  const t = TORE[muster];
  const teil = breite / 16;
  return t.schritte.map((w, i) => (w > 0
    ? `M${(i * teil + 0.5).toFixed(1)} ${hoch}V${(hoch * (1 - w)).toFixed(1)}h${(teil * t.offen - 0.8).toFixed(1)}V${hoch}z` : '')).join('');
}

/** Das Feld eines Streifens unter dem Zeiger, 0 bis `anzahl` − 1. */
export function feldUnter(x, links, breite, anzahl) {
  return Math.min(anzahl - 1, Math.max(0, Math.floor((x - links) / Math.max(1, breite) * anzahl)));
}

/**
 * Stärke an der Stelle `y` einer Bahn: oben (und darüber) voll, unten der kleinste Wert, den die Engine nimmt.
 * @param {number} y
 * @param {number} oben Oberkante der Bahn
 * @param {number} hoch ihre Höhe
 */
export function staerkeBei(y, oben, hoch) {
  const s = 1 - (y - oben) / Math.max(1, hoch);
  return s > 0.96 ? 1 : Math.max(0.05, Math.round(s * 100) / 100);
}
