// Die Zeichen des Reiters „Ideen“: Formen des Arpeggios und Umwandlungen, als kleine Notenbilder gezeichnet.
// Ein Zeichen ist eine Reihe von Strichen `[x, y, breite]` im Kasten 24 × 16 (Noten) und wahlweise ein Pfad (Pfeil).
const NS = 'http://www.w3.org/2000/svg';
const n = (...noten) => noten;
const BILD = Object.freeze({
  grund: { n: n([1.5, 11, 3.6], [7.3, 11, 3.6], [13.1, 11, 3.6], [18.9, 11, 3.6]) },
  auf: { n: n([2, 12, 4], [7, 9, 4], [12, 6, 4], [17, 3, 4]) },
  ab: { n: n([2, 3, 4], [7, 6, 4], [12, 9, 4], [17, 12, 4]) },
  aufab: { n: n([1, 12, 3], [5.5, 7.5, 3], [10, 3, 3], [14.5, 7.5, 3], [19, 12, 3]) },
  gespielt: { n: n([2, 9, 4], [7, 3, 4], [12, 12, 4], [17, 6, 4]) },
  zufall: { p: 'M6 2.5h12a2 2 0 012 2v7a2 2 0 01-2 2H6a2 2 0 01-2-2v-7a2 2 0 012-2z', k: [[8, 5.6], [16, 5.6], [12, 8], [8, 10.4], [16, 10.4]] },
  linie: { n: n([1.5, 12.5, 3], [5.8, 12.5, 2.4], [9.4, 5.5, 3], [13.6, 9, 4]), p: 'M17.6 9c2.2 0 1.6-5.6 4.6-5.6' },
  block: { n: n([2, 3, 3], [2, 7.5, 3], [2, 12, 3], [10, 3, 3], [10, 7.5, 3], [10, 12, 3], [18, 3, 3], [18, 7.5, 3], [18, 12, 3]) },
  halten: { n: n([2, 3, 20], [2, 7.5, 20], [2, 12, 20]) },
  chorsatz: { n: n([1.5, 3.4, 9], [13, 1.6, 9.5], [1.5, 7, 21], [1.5, 10.4, 21], [1.5, 14.6, 9], [13, 13.4, 9.5]) },
  oberstimme: { n: n([1.5, 4.6, 6], [9, 2, 6], [16.5, 4.6, 6]), leer: n([1.5, 9.4, 21], [1.5, 13.6, 21]) },
  links: { n: n([11, 4, 5], [16, 11, 5]), p: 'M8.5 8H2.5M5 5.2L2.3 8 5 10.8' },
  rechts: { n: n([2, 4, 5], [7, 11, 5]), p: 'M15.5 8h6M19 5.2L21.7 8 19 10.8' },
  spiegeln: { n: n([3, 2.5, 5], [10, 5, 5], [3, 13.5, 5], [10, 11, 5]), g: 'M1.5 8h21', b: 2 },
  rueckwaerts: { n: n([8, 12.5, 4], [13, 9, 4], [18, 5.5, 4]), p: 'M20 2.2H4.5M7 .6L4.2 2.4 7 4.4' },
  stufehoch: { n: n([2, 11, 6], [10, 7.5, 6]), p: 'M20 13V4M17.4 6.6L20 3.8l2.6 2.8' },
  stufetief: { n: n([2, 5, 6], [10, 8.5, 6]), p: 'M20 3v9M17.4 9.4L20 12.2l2.6-2.8' },
  oktavehoch: { n: n([2, 13.5, 8], [2, 2.5, 8]), p: 'M18 13.5v-10M14.8 6.6L18 3.4l3.2 3.2M14.8 10.6L18 7.4l3.2 3.2' },
  oktavetief: { n: n([2, 13.5, 8], [2, 2.5, 8]), p: 'M18 2.5v10M14.8 9.4L18 12.6l3.2-3.2M14.8 5.4L18 8.6l3.2-3.2' },
  doppelt: { n: n([2, 11, 2.4], [5, 5, 2.4], [8, 8, 2.4], [13.5, 11, 2.4], [16.5, 5, 2.4], [19.5, 8, 2.4]), g: 'M12 1.5v13' },
  halb: { n: n([2, 11, 5.5], [9, 5, 5.5], [16, 8, 5.5]) },
  dichter: { n: n([2, 11, 3], [10.5, 5, 3], [19, 11, 3]), h: n([6.2, 8, 3], [14.8, 8, 3]) },
  duenner: { n: n([2, 11, 3], [10.5, 5, 3], [19, 11, 3]), leer: n([6.2, 8, 3], [14.8, 8, 3]) },
  herein: { n: n([2, 3, 5], [2, 8, 5], [2, 13, 5]), p: 'M10 8h11M17.8 4.8L21.2 8l-3.4 3.2' },
});
const el = (tag, attr) => { const e = document.createElementNS(NS, tag); for (const [k, v] of Object.entries(attr)) e.setAttribute(k, v); return e; };

/** Ein Zeichen als SVG, `hoehe` in Pixeln (die Breite ist das Anderthalbfache). */
export function notenZeichen(name, hoehe = 16) {
  const b = BILD[name], s = el('svg', { viewBox: '0 0 24 16', width: hoehe * 1.5, height: hoehe, 'aria-hidden': 'true', focusable: 'false', class: 'nt-zeichen' });
  if (!b) return s;
  for (const [x, y, w] of b.n ?? []) s.append(el('rect', { x, y: y - 1.2, width: w, height: 2.4, rx: 1.1, fill: 'currentColor', class: 'nt-note' }));
  for (const [x, y, w] of b.h ?? []) s.append(el('rect', { x, y: y - 1.2, width: w, height: 2.4, rx: 1.1, fill: 'currentColor', opacity: 0.5, class: 'nt-note' }));
  for (const [x, y, w] of b.leer ?? []) s.append(el('rect', { x: x + 0.4, y: y - 0.9, width: w - 0.8, height: 1.8, rx: 0.9, fill: 'none', stroke: 'currentColor', 'stroke-width': 0.8, opacity: 0.55 }));
  if (b.g) s.append(el('path', { d: b.g, fill: 'none', stroke: 'currentColor', 'stroke-width': 1, 'stroke-dasharray': '1.6 1.6', opacity: 0.6 }));
  if (b.p) s.append(el('path', { d: b.p, fill: 'none', stroke: 'currentColor', 'stroke-width': 1.5, 'stroke-linecap': 'round', 'stroke-linejoin': 'round' }));
  for (const [cx, cy] of b.k ?? []) s.append(el('circle', { cx, cy, r: 1.15, fill: 'currentColor' }));
  return s;
}

/** Eine Schlagfigur als Reihe: je Schritt ein Strich so hoch wie sein Anschlag, Pausen als Punkt, ein Strich je Viertel dazwischen. */
export function schlagBild(reihe) {
  const B = 6, H = 20, s = el('svg', { viewBox: `0 0 ${reihe.length * B} ${H}`, preserveAspectRatio: 'none', 'aria-hidden': 'true', focusable: 'false', class: 'nt-schlagbild' });
  reihe.forEach((v, i) => {
    if (i && i % 4 === 0) s.append(el('rect', { x: i * B - 0.25, y: 0, width: 0.5, height: H, class: 'nt-schlagtakt' }));
    const h = v ? Math.max(3, (v / 127) * (H - 1)) : 1.2;
    s.append(el('rect', { x: i * B + 1.2, y: H - h, width: B - 2.4, height: h, class: v ? 'nt-schlag' : 'nt-schlagpause' }));
  });
  return s;
}

/** Ein Akkord als Griffbild: zwei Oktaven Klaviatur (C bis H), gedrückte Tasten farbig. Wer ihn sieht, muss ihn nicht lesen. */
const WEISS = Object.freeze([0, 2, 4, 5, 7, 9, 11]);
export function klaviaturBild(toene) {
  const B = 7.5, H = 21, s = el('svg', { viewBox: `0 0 ${14 * B} ${H}`, width: 14 * B, height: H, preserveAspectRatio: 'none', 'aria-hidden': 'true', focusable: 'false', class: 'nt-klaviatur' });
  // Liegt der Akkord außerhalb, wandert er als Ganzes um Oktaven herein.
  const tief = Math.min(...toene), heben = 12 * Math.floor(tief / 12), an = new Set(toene.map((t) => (t - heben) % 24));
  for (let k = 0; k < 24; k++) {
    const i = WEISS.indexOf(k % 12);
    if (i >= 0) s.append(el('rect', { x: ((k >= 12 ? 7 : 0) + i) * B + 0.5, y: 0, width: B - 1, height: H, rx: 0.8, class: an.has(k) ? 'nt-an' : 'nt-weiss' }));
  }
  for (let k = 0; k < 24; k++) {
    if (WEISS.includes(k % 12)) continue;
    const links = (k >= 12 ? 7 : 0) + WEISS.indexOf((k - 1) % 12) + 1;
    s.append(el('rect', { x: links * B - 2.6, y: 0, width: 5.2, height: 12.5, rx: 0.6, class: an.has(k) ? 'nt-an nt-schwarz' : 'nt-schwarz' }));
  }
  return s;
}
