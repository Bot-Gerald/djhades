/**
 * Die Effektwahl der Kette: vier Gruppen, je Effekt eine Kachel auf Glas mit dem Bild, an dem man ihn erkennt.
 *
 * Das Bild sagt, was der Effekt mit dem Klang macht, in der Sprache der Module: in Knochen, was hineingeht, in Blau, was er daraus
 * macht, satt der Unterschied. Es ist ein Zeichen und steht still; das Bild mit den eigenen Werten trägt das Modul in der Kette
 * (`seq-effektkette-bilder.js`).
 */
import { filterDb } from './effekt-bild.js';

const BREITE = 100, HOEHE = 56, TAU = Math.PI * 2;
const klemme = (w, a = 0, b = 1) => Math.max(a, Math.min(b, w));
const xy = (x, y) => `${(x * BREITE).toFixed(1)} ${((1 - klemme(y)) * HOEHE).toFixed(1)}`;

// ── Pfade ─────────────────────────────────────────────────────────────────────────────────────────────────────
/** Eine Funktion von links nach rechts, beide Achsen von 0 bis 1. */
const kurve = (f, n = 72) => Array.from({ length: n + 1 }, (_, i) => `${i ? 'L' : 'M'}${xy(i / n, f(i / n))}`).join('');
/** Die Fläche zwischen zwei Funktionen, von `ab` bis `bis`. */
const zwischen = (f, g, n = 72, ab = 0, bis = 1) => { const x = (i) => ab + (bis - ab) * i / n; return `${Array.from({ length: n + 1 }, (_, i) => `${i ? 'L' : 'M'}${xy(x(i), f(x(i)))}`).join('')}${Array.from({ length: n + 1 }, (_, i) => `L${xy(x(n - i), g(x(n - i)))}`).join('')}Z`; };
const boden = () => 0, hoehe = (y) => () => y;
/** Ein Frequenzgang in dB über 30 Hz bis 19 kHz; 0 dB liegt bei drei Vierteln der Höhe. */
const gang = (db) => (x) => klemme((db(30 * 2 ** (x * 9.3)) + 34) / 46), NULL_DB = 34 / 46;
/** Ein Rechteck. */
const kasten = (x, y, b, h) => `M${xy(x, y)}L${xy(x + b, y)}L${xy(x + b, y + h)}L${xy(x, y + h)}Z`;
/** Ein Schlag, der ausklingt: `auf` und `ab` um die Mitte `m`, steil oder mit langer Fahne. */
const klingt = (x, b, m, auf, ab, steil = 3) => { const f = (u) => Math.exp(-steil * (u - x) / b) * (1 - (u - x) / b); return zwischen((u) => m + auf * f(u), (u) => m - ab * f(u), 14, x, x + b); };
const kante = (x, m, auf, ab) => kasten(x, m - ab, 0.026, auf + ab);
const glocke = (f, mitte, okt, db) => db * Math.exp(-((Math.log2(f / mitte) / okt) ** 2));
/** Eine feste Folge, damit eine Kachel immer gleich aussieht. */
function folge(saat) { let s = saat; return () => { s ^= s << 13; s ^= s >>> 17; s ^= s << 5; return (s >>> 0) / 0xffffffff; }; }

/** Ein Gang über der Frequenz. */
const frequenz = (f) => ({ koerper: zwischen(f, boden), tat: zwischen((x) => Math.max(f(x), NULL_DB), hoehe(NULL_DB)), fein: kurve(hoehe(NULL_DB), 1), linie: kurve(f) });
const wandel = (vor, nach, m = null) => ({ koerper: m === null ? '' : zwischen(nach, hoehe(m)), tat: zwischen(vor, nach), fein: kurve(vor), linie: kurve(nach) });
const TON = [0.03, 0.2, 0.37, 0.54, 0.71], SCHRITTE = [1, 1, 0, 0.55, 1, 0, 1, 0.55], SCHLAEGE = [[0.02, 1], [0.35, 0.42], [0.68, 0.76]];

/** Je Effekt die Teile seines Bildes: `klang` ist gefüllter Knochen (was hineingeht), `koerper` die Form, die herauskommt, `tat` der
 * Unterschied, `linie` die Kante der Form, `fein` gestrichelt der Vergleich. */
const ZEICHEN = Object.freeze({
  filter: () => frequenz(gang((f) => filterDb('lowpass', f, 900, 3))),
  // Ein Griff, zwei Filter: links nimmt er die Höhen, rechts die Tiefen.
  clubFilter: () => { const tief = gang((f) => filterDb('lowpass', f, 520, 2)), hoch = gang((f) => filterDb('highpass', f, 1100, 2)); return { koerper: zwischen(tief, boden) + zwischen(hoch, boden), linie: kurve(tief) + kurve(hoch), fein: kurve(hoehe(NULL_DB), 1) }; },
  // Drei Schläge, verschieden laut; was über die Schwelle ragt, geht weg, und danach sind alle gleich laut.
  compressor: () => ({ klang: SCHLAEGE.map(([x, h]) => klingt(x, 0.3, 0, h, 0, 1.6)).join(''), tat: SCHLAEGE.map(([x, h]) => klingt(x, 0.3, 0, 0.46 + 0.1 * h, 0, 0.7)).join(''), linie: SCHLAEGE.map(([x, h]) => kante(x, 0, 0.46 + 0.1 * h, 0)).join(''), fein: kurve(hoehe(0.57), 1), voll: true }),
  // Zwei Schläge; der Anschlag bleibt, sein leiser Ausklang kommt hoch.
  density: () => { const wo = [0.02, 0.51], hoch = (x, u) => { const p = klemme((u - x) / 0.47); return 0.94 * Math.max(Math.exp(-9 * p), 0.6 * Math.min(1, p * 16) * (1 - p) ** 0.45); }; return { tat: wo.map((x) => zwischen((u) => hoch(x, u), boden, 48, x, x + 0.47)).join(''), klang: wo.map((x) => klingt(x, 0.47, 0, 0.94, 0, 8)).join(''), linie: wo.map((x) => kante(x, 0, 0.94, 0)).join(''), voll: true }; },
  movement: () => { const w = (p) => (x) => 0.5 + 0.4 * Math.sin(TAU * (1.5 * x + p)); return { koerper: zwischen(w(0.25), hoehe(0.5)), tat: zwischen(w(0), hoehe(0.5)), fein: kurve(hoehe(0.5), 1), linie: kurve(w(0)) }; },
  gate: () => ({ tat: SCHRITTE.map((h, i) => (h ? kasten((i + 0.1) / 8, 0, 0.72 / 8, 0.92 * h) : '')).join(''), linie: SCHRITTE.map((h, i) => (h ? kasten((i + 0.1) / 8, 0.92 * h - 0.05, 0.72 / 8, 0.05) : '')).join(''), fein: kurve(hoehe(0.94), 1), voll: true }),
  frequencyShifter: () => ({ klang: TON.map((x, i) => kasten(x, 0, 0.045, 0.94 - i * 0.14)).join(''), linie: TON.map((x, i) => kasten(x + 0.085, 0, 0.055, 0.94 - i * 0.14)).join(''), voll: true }),
  vowel: () => frequenz(gang((f) => Math.max(glocke(f, 420, 0.7, 22), glocke(f, 1500, 0.4, 17), glocke(f, 3600, 0.38, 13)) - 14 * klemme(Math.log2(f / 140) / 1.3))),
  distortionChain: () => wandel((x) => 0.5 + 0.44 * Math.sin(TAU * 1.5 * x), (x) => 0.5 + 0.42 * klemme(4 * Math.sin(TAU * 1.5 * x), -1, 1), 0.5),
  saturation: () => wandel((x) => 0.04 + 0.92 * x, (x) => 0.5 + 0.46 * Math.tanh(3 * (2 * x - 1)) / Math.tanh(3)),
  amplifier: () => frequenz(gang((f) => -10 * Math.log10(1 + (85 / f) ** 4) + glocke(f, 130, 0.8, 6) + glocke(f, 520, 1, -11) + glocke(f, 2700, 0.75, 9) - 10 * Math.log10(1 + (f / 5200) ** 8))),
  // Sechs Saiten auf ihren Tönen, unten breit, wo sie eben angeschlagen sind.
  resonator: () => { const saite = ([x, h]) => zwischen((u) => h * (1 - (Math.abs(u - x) / 0.045) ** 0.45), boden, 24, x - 0.045, x + 0.045); return { tat: [[0.08, 0.94], [0.25, 0.86], [0.42, 0.9], [0.59, 0.76], [0.76, 0.7], [0.92, 0.6]].map(saite).join(''), klang: kasten(0, 0, 1, 0.09), linie: '', voll: true }; },
  echo: () => ({ klang: klingt(0.01, 0.2, 0.5, 0.48, 0.48) + kante(0.01, 0.5, 0.48, 0.48), tat: [1, 2, 3, 4].map((i) => klingt(0.01 + i * 0.205, 0.19, 0.5, 0.42 * 0.72 ** i, 0.42 * 0.72 ** i)).join(''), linie: [1, 2, 3, 4].map((i) => kante(0.01 + i * 0.205, 0.5, 0.42 * 0.72 ** i, 0.42 * 0.72 ** i)).join(''), voll: true }),
  // Dasselbe auf einem Band, das leiert; die Wiederholungen wechseln die Seite.
  tapeEcho: () => { const band = (x) => 0.5 + 0.07 * Math.sin(TAU * 1.7 * x + 0.4), wie = (i) => [0.01 + i * 0.205, band(0.01 + i * 0.205), 0.52 * 0.8 ** i * (i % 2 ? 1 : 0.28), 0.52 * 0.8 ** i * (i % 2 ? 0.28 : 1)]; return { klang: klingt(0.01, 0.2, band(0.01), 0.42, 0.42) + kante(0.01, band(0.01), 0.42, 0.42), tat: [1, 2, 3, 4].map((i) => { const [x, m, a, b] = wie(i); return klingt(x, 0.19, m, a, b); }).join(''), linie: [1, 2, 3, 4].map((i) => { const [x, m, a, b] = wie(i); return kante(x, m, a, b); }).join(''), fein: kurve(band), voll: true }; },
  hall: () => { const w = folge(0x1b873593), fahne = (x) => 0.46 * Math.exp(-3.1 * (x - 0.05)); return { klang: klingt(0.01, 0.07, 0.5, 0.48, 0.48) + kante(0.01, 0.5, 0.48, 0.48), koerper: zwischen((x) => 0.5 + fahne(x), (x) => 0.5 - fahne(x), 48, 0.05, 1), tat: Array.from({ length: 24 }, (_, i) => { const x = 0.06 + i * 0.039, h = fahne(x) * (0.45 + 0.55 * w()); return kasten(x, 0.5 - h, 0.022, 2 * h); }).join(''), linie: '', voll: true }; },
  grainCloud: () => { const w = folge(0x2c9277b5); return { klang: kasten(0, 0.93, 1, 0.05), tat: Array.from({ length: 26 }, () => { const x = 0.02 + w() * 0.86, y = 0.8 - w() ** 1.3 * 0.74, b = 0.075 + w() * 0.05, h = 0.045 + w() * 0.03; return `M${xy(x, y)}L${xy(x + b / 2, y + h)}L${xy(x + b, y)}L${xy(x + b / 2, y - h)}Z`; }).join(''), linie: '', voll: true }; },
});

/** Welche Effekte zusammengehören, in dieser Reihenfolge. */
export const GRUPPEN = Object.freeze([
  ['Ton', ['filter', 'clubFilter', 'compressor', 'density']],
  ['Bewegung', ['movement', 'gate', 'frequencyShifter', 'vowel']],
  ['Charakter', ['distortionChain', 'saturation', 'amplifier', 'resonator']],
  ['Raum', ['echo', 'tapeEcho', 'hall', 'grainCloud']],
]);
/** Verteilt die bekannten Arten; was noch keine Gruppe hat, steht beim Ton. */
export function gruppiere(arten) {
  const fest = new Set(GRUPPEN.flatMap(([, liste]) => liste));
  return GRUPPEN.map(([name, liste], i) => [name, [...liste.filter((a) => arten.includes(a)), ...(i ? [] : arten.filter((a) => !fest.has(a)))]]);
}

const SVG = 'http://www.w3.org/2000/svg';
/** Von hinten nach vorn; `voll`: Die Kante einer Form ist selbst eine Fläche (Schläge und Balken), kein Strich. */
const TEILE = Object.freeze(['koerper', 'klang', 'tat', 'fein', 'linie']);
function bildVon(art) {
  const z = ZEICHEN[art]?.(); if (!z) return null;
  const svg = document.createElementNS(SVG, 'svg');
  for (const [k, w] of [['viewBox', `0 0 ${BREITE} ${HOEHE}`], ['preserveAspectRatio', 'none'], ['aria-hidden', 'true'], ['class', 'fw-bild'], ['data-voll', String(z.voll === true)]]) svg.setAttribute(k, w);
  for (const teil of TEILE) if (z[teil]) { const p = document.createElementNS(SVG, 'path'); p.setAttribute('class', `fw-${teil}`); p.setAttribute('d', z[teil]); svg.append(p); }
  return svg;
}

/** Baut die Wahl in `host`.
 * `arten`: bekannte Arten · `nameVon(art)`, `zeichenVon(art)`: Wort und Symbol · `setze(art, platz | null)`: die Tat
 * `ziel`: `platzBei(x, y)` nennt den Platz in der Kette unter dem Zeiger (ab 1) oder null, `zeige(platz | null)` malt die Lücke. */
export function baueEffektwahl({ host, arten, nameVon, zeichenVon, setze, ziel }) {
  const teil = (tag, klasse, text) => { const e = document.createElement(tag); e.className = klasse; if (text) e.textContent = text; return e; };
  const wurzel = teil('div', 'fw'), kacheln = new Map();
  for (const [name, liste] of gruppiere(arten)) {
    if (!liste.length) continue;
    const gruppe = teil('section', 'fw-gruppe'), reihe = teil('div', 'fw-reihe'); gruppe.setAttribute('aria-label', name);
    gruppe.append(teil('h4', 'fw-name', name), reihe); wurzel.append(gruppe);
    for (const art of liste) {
      const k = teil('button', 'fw-kachel'); k.type = 'button'; k.dataset.art = art; k.title = `${nameVon(art)} ans Ende setzen, oder in die Kette ziehen`;
      k.append(bildVon(art) ?? zeichenVon(art), teil('span', 'fw-wort', nameVon(art))); reihe.append(k); kacheln.set(art, k);
      ruesteZug(k, art);
    }
  }
  host.append(wurzel);

  function ruesteZug(k, art) {
    let z = null, gezogen = false;
    k.addEventListener('pointerdown', (e) => {
      gezogen = false; if (e.button !== 0 || k.disabled) return;
      // Schon jetzt festhalten: Eine schnelle Hand ist nach einem Bild von der Kachel herunter.
      k.setPointerCapture(e.pointerId); z = { x: e.clientX, y: e.clientY, platz: null };
    });
    k.addEventListener('pointermove', (e) => {
      if (!z || !(e.buttons & 1)) return;
      const dx = e.clientX - z.x, dy = e.clientY - z.y;
      if (!gezogen) { if (Math.hypot(dx, dy) < 6) return; gezogen = true; k.dataset.wandert = 'true'; }
      k.style.transform = `translate(${dx}px, ${dy}px)`;
      const platz = ziel.platzBei(e.clientX, e.clientY); if (platz !== z.platz) { z.platz = platz; ziel.zeige(platz); }
    });
    const schluss = (gut) => {
      if (!z) return; const { platz } = z; z = null; if (!gezogen) return;
      k.style.transform = ''; delete k.dataset.wandert; ziel.zeige(null);
      if (gut && platz !== null) setze(art, platz);
    };
    k.addEventListener('pointerup', () => schluss(true)); k.addEventListener('pointercancel', () => schluss(false));
    // Nach einem Zug schickt der Browser noch einen Klick; der von der Tastatur (`detail` 0) zählt immer.
    k.addEventListener('click', (e) => { if (!gezogen || e.detail === 0) setze(art, null); gezogen = false; });
  }

  return {
    /** `voll`: Es passt keiner mehr dazu. `drin`: die Arten, die schon in der Kette stehen. */
    stelle({ voll, drin }) { for (const [art, k] of kacheln) { if (k.disabled !== voll) k.disabled = voll; const an = String(drin.has(art)); if (k.dataset.drin !== an) k.dataset.drin = an; } },
  };
}
