// Was die Felder links in der Anzeige eines Instruments gemeinsam haben (Chor, Übergänge): Zeilen aus Tasten mit einem Bild,
// ein Stift in CSS-Pixeln und eine Kurve. Maße und Farben stehen in `geraet.css` (`gi-zeilen`).

import { groessenWaechter } from './dock-zug.js';

export const rgba = ([r, g, b], a) => `rgba(${r}, ${g}, ${b}, ${a})`;

const MASSE = new WeakMap();
const waechter = typeof ResizeObserver === 'function' ? groessenWaechter((liste) => {
  const rufe = new Set();
  for (const { target } of liste) {
    const m = MASSE.get(target);
    m.b = target.clientWidth;
    m.h = target.clientHeight;
    if (m.neu) rufe.add(m.neu);
  }
  for (const neu of rufe) neu();
}) : null;
/**
 * Breite und Höhe eines Elements in CSS-Pixeln von einem Beobachter: Je Bild am Element gelesen, setzt der Browser jedes Mal
 * erst die Seite.
 */
export function masse(el, neu = null) {
  if (!waechter) return { b: el.clientWidth, h: el.clientHeight };
  let m = MASSE.get(el);
  if (!m) { MASSE.set(el, m = { b: 0, h: 0, neu }); waechter.observe(el); }
  return m;
}

/** Der Stift einer Leinwand in CSS-Pixeln auf leerem Grund, oder null, solange sie keine Größe hat. */
export function stift(c) {
  const { b, h } = masse(c);
  if (!b || !h) return null;
  const d = Math.min(3, globalThis.devicePixelRatio || 1);
  c.width = Math.round(b * d);
  c.height = Math.round(h * d);
  const g = c.getContext('2d');
  g.scale(d, d);
  g.lineJoin = 'round';
  g.lineCap = 'round';
  return { g, b, h };
}

/** Eine Linie über 0 bis 1 in `n` Schritten; mit `boden` und `fuellung` auch die Fläche darunter. `farbe(deckung)` gibt CSS. */
export function kurve(g, n, x, y, farbe, breite, boden = null, fuellung = 0) {
  g.beginPath();
  for (let i = 0; i <= n; i += 1) g[i ? 'lineTo' : 'moveTo'](x(i / n), y(i / n));
  if (breite) { g.strokeStyle = farbe(1); g.lineWidth = breite; g.stroke(); }
  if (!fuellung) return;
  g.lineTo(x(1), boden);
  g.lineTo(x(0), boden);
  g.closePath();
  g.fillStyle = farbe(fuellung);
  g.fill();
}

/**
 * Glättet, was nur gerundet ist: Die Verläufe liegen in 86 Stufen vor, auf einer hohen Taste wäre jede eine Treppe von drei
 * Pixeln. Wo Nachbarn höchstens anderthalb Stufen auseinander liegen, gilt ihr Mittel; ein Anschlag oder eine Kerbe bleibt.
 */
export function ohneTreppen(verlauf, stufe = 0.036) {
  let v = verlauf;
  for (let runde = 0; runde < 4; runde += 1) {
    const alt = v;
    v = alt.map((p, i) => {
      const l = alt[i - 1], r = alt[i + 1];
      if (!l || !r) return p;
      return p.map((w, k) => (Math.abs(w - l[k]) < stufe && Math.abs(w - r[k]) < stufe ? (l[k] + 2 * w + r[k]) / 4 : w));
    });
  }
  return v;
}

/**
 * Der Tonverlauf einer Aufnahme (je Spalte Tal und Spitze, −1 bis 1) als gefüllte Form. Nachbarn sind verbunden: Einzelne
 * Striche mit Lücken dazwischen flimmern auf einem Schirm mit 125 % als Kamm. Ein Ausklang bleibt als Linie von einem Pixel.
 */
export function huellform(g, roh, b, h, farbe) {
  const verlauf = ohneTreppen(roh), n = verlauf.length, mitte = h / 2, x = (i) => i / Math.max(1, n - 1) * b;
  g.beginPath();
  for (let i = 0; i < n; i += 1) g[i ? 'lineTo' : 'moveTo'](x(i), mitte - Math.max(0.5, verlauf[i][1] * mitte));
  for (let i = n - 1; i >= 0; i -= 1) g.lineTo(x(i), mitte - Math.min(-0.5, verlauf[i][0] * mitte));
  g.closePath();
  g.fillStyle = farbe;
  g.fill();
}

/** Das Feld mit seinen Zeilen: links das gedruckte Wort, rechts die Tasten oder eine Leinwand. */
export function baueZeilen(anzeige, klasse) {
  const baue = (tag, k, eltern, text = '') => {
    const e = document.createElement(tag);
    e.className = k;
    if (text) e.textContent = text;
    eltern.append(e);
    return e;
  };
  const leinwand = (eltern) => { const c = baue('canvas', '', eltern); c.setAttribute('aria-hidden', 'true'); return c; };
  const feld = baue('div', `gi-zeilen ${klasse}`, anzeige);
  return {
    feld, leinwand,
    zeile(name, k) {
      baue('span', 'gi-sa-rand', feld, name).setAttribute('aria-hidden', 'true');
      const r = baue('div', `gi-zeile ${k}`, feld);
      r.setAttribute('role', 'group');
      r.setAttribute('aria-label', name);
      return r;
    },
    /** Eine Taste mit Bild; `ohneBild`: nur das Wort. */
    taste(reihe, wort, satz, { ohneBild = false } = {}) {
      const b = baue('button', 'gi-spielart', reihe);
      b.type = 'button';
      b.title = satz;
      b.setAttribute('aria-label', satz);
      const c = ohneBild ? null : leinwand(b);
      if (wort) baue('span', 'gi-wort', b, wort).setAttribute('aria-hidden', 'true');
      return { knopf: b, leinwand: c };
    },
  };
}
