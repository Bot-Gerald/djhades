/**
 * Anzeigen im Effektfenster: die Filterkurve als großer Griff und das Schrittbild des Takttors.
 *
 * Beide zeichnen nur bei einer Änderung; im Lauf bewegt sich allein die Marke (`transform`). Werte gehen im Zug über
 * `live(feld, wert)` hinaus und werden beim Loslassen über `behalte(aenderung)` gesichert.
 */
import { hzText } from './frequenz.js';
import { TOR_SCHRITTE, TOR_VORLAGEN, alle32, schrittKode, torHuelle, vorlageAnwenden } from './takttor-modell.js';
import { FEIN } from './rad-regel.js';

const baue = (art, klasse, text = '') => { const e = document.createElement(art); if (klasse) e.className = klasse; if (text) e.textContent = text; return e; };
const grenze = (x, a, b) => Math.min(b, Math.max(a, x));
const farbe = (el, name) => getComputedStyle(el).getPropertyValue(name).trim();

/** Eine Leinwand, die ihrer CSS-Größe folgt; `zeichne(c, breite, hoehe)` in CSS-Pixeln. */
function leinwand(host, zeichne) {
  const l = baue('canvas', 'fx-bild-leinwand');
  l.setAttribute('aria-hidden', 'true');
  host.append(l);
  let wunsch = 0;
  const male = () => {
    wunsch = 0;
    const b = l.clientWidth, h = l.clientHeight, d = devicePixelRatio || 1;
    if (!b || !h) return;
    if (l.width !== Math.round(b * d)) l.width = Math.round(b * d);
    if (l.height !== Math.round(h * d)) l.height = Math.round(h * d);
    const c = l.getContext('2d');
    c.setTransform(d, 0, 0, d, 0, 0);
    c.clearRect(0, 0, b, h);
    zeichne(c, b, h);
  };
  const bestelle = () => { if (!wunsch) wunsch = requestAnimationFrame(male); };
  const beobachter = new ResizeObserver(bestelle);
  beobachter.observe(l);
  // Die Farben liest erst der Zeichner: Wechselt Hell und Dunkel, malt er neu.
  const thema = new MutationObserver(bestelle);
  thema.observe(document.documentElement, { attributes: true, attributeFilter: ['data-thema'] });
  return { el: l, bestelle, weg() { beobachter.disconnect(); thema.disconnect(); cancelAnimationFrame(wunsch); } };
}

/** Eine Linie mit Füllung darunter: 1,75 px, die Füllung läuft von 16 % auf 0 aus. */
function kurve(c, punkte, h, ton) {
  const verlauf = c.createLinearGradient(0, 0, 0, h);
  verlauf.addColorStop(0, ton); verlauf.addColorStop(1, 'transparent');
  c.beginPath();
  punkte.forEach(([x, y], i) => (i ? c.lineTo(x, y) : c.moveTo(x, y)));
  c.lineTo(punkte.at(-1)[0], h); c.lineTo(punkte[0][0], h); c.closePath();
  c.globalAlpha = 0.18; c.fillStyle = verlauf; c.fill(); c.globalAlpha = 1;
  c.beginPath();
  punkte.forEach(([x, y], i) => (i ? c.lineTo(x, y) : c.moveTo(x, y)));
  c.strokeStyle = ton; c.lineWidth = 1.75; c.lineJoin = 'round'; c.stroke();
}

// ── Filter ────────────────────────────────────────────────────────────────────────────────────────────────────────

const F_VON = 20, F_BIS = 20_000, Q_VON = 0.5, Q_BIS = 4, OBEN_DB = 15, UNTEN_DB = -36;
const xZuHz = (x) => F_VON * (F_BIS / F_VON) ** grenze(x, 0, 1);
const hzZuX = (f) => Math.log(f / F_VON) / Math.log(F_BIS / F_VON);
const qZuY = (q) => 1 - Math.log(q / Q_VON) / Math.log(Q_BIS / Q_VON);
const yZuQ = (y) => Q_VON * (Q_BIS / Q_VON) ** (1 - grenze(y, 0, 1));

/** Betrag eines Filters zweiter Ordnung in dB, gemischt mit dem trockenen Signal. */
export function filterDb(art, f, f0, q, mix = 1) {
  const s = f / f0, n = { re: 1 - s * s, im: s / q }, d = n.re ** 2 + n.im ** 2;
  // Zähler: Tiefpass 1, Hochpass −s², Bandpass j·s/q; geteilt durch den Nenner, dann mit 1 gemischt.
  const z = art === 'highpass' ? { re: -s * s, im: 0 } : art === 'bandpass' ? { re: 0, im: s / q } : { re: 1, im: 0 };
  const re = 1 - mix + mix * (z.re * n.re + z.im * n.im) / d, im = mix * (z.im * n.re - z.re * n.im) / d;
  return 10 * Math.log10(Math.max(1e-9, re * re + im * im));
}
/** Wo ein Filter der Engine mit der Mitte `mitte` bei `hz` auf dieser Kurve steht. Sie rechnet bilinear: Ein Tiefpass auf 700 Hz nimmt bei
 * 10 kHz drei Dezibel mehr als die Kurve und bei 15 kHz sieben. `rate`: mit wie vielen Werten je Sekunde er rechnet. */
export const bilinear = (hz, mitte, rate = 48_000) => { const t = (f) => Math.tan(Math.PI * Math.min(f / rate, 0.49)); return mitte * t(hz) / t(mitte); };

/**
 * Die Filterkurve als Griff: waagerecht Frequenz, senkrecht Resonanz. `lies()` gibt `{ mode, cutoffHz, resonanceQ, mix }`,
 * `zug` je Regler `{ wert(n), ende(n) }`. `zeige(fahrt)` zeichnet eine laufende Fahrt mit.
 */
export function baueFilterBild({ lies, zug }) {
  const host = baue('div', 'fx-bild fx-bild-filter');
  host.tabIndex = 0;
  host.setAttribute('role', 'slider');
  host.setAttribute('aria-label', 'Filterkurve: links und rechts Grenzfrequenz, hoch und runter Resonanz');
  host.setAttribute('aria-valuemin', String(F_VON));
  host.setAttribute('aria-valuemax', String(F_BIS));
  const zahl = baue('output', 'fx-bild-zahl');
  let jetzt = { ...lies() }, hand = false, geerbt = null;
  const bild = leinwand(host, (c, b, h) => {
    const ton = farbe(host, '--fx-farbe'), linie = farbe(host, '--rand');
    c.strokeStyle = linie; c.lineWidth = 1;
    for (const f of [50, 100, 200, 500, 1000, 2000, 5000, 10_000]) {
      const x = Math.round(hzZuX(f) * b) + 0.5;
      c.globalAlpha = f === 100 || f === 1000 || f === 10_000 ? 1 : 0.45;
      c.beginPath(); c.moveTo(x, 0); c.lineTo(x, h); c.stroke();
    }
    const y = (db) => (OBEN_DB - db) / (OBEN_DB - UNTEN_DB) * h;
    c.globalAlpha = 1; c.beginPath(); c.moveTo(0, Math.round(y(0)) + 0.5); c.lineTo(b, Math.round(y(0)) + 0.5); c.stroke();
    c.fillStyle = farbe(host, '--gedaempft'); c.font = `11px ${farbe(host, '--schriftart') || 'sans-serif'}`;
    for (const [f, wort] of [[100, '100'], [1000, '1 k'], [10_000, '10 k']]) c.fillText(wort, hzZuX(f) * b + 4, h - 5);
    const f0 = geerbt ?? jetzt.cutoffHz, punkte = [];
    for (let x = 0; x <= b; x += 2) punkte.push([x, grenze(y(filterDb(jetzt.mode, xZuHz(x / b), f0, jetzt.resonanceQ, jetzt.mix)), 1, h)]);
    kurve(c, punkte, h, ton);
    const px = hzZuX(f0) * b, py = grenze(y(filterDb(jetzt.mode, f0, f0, jetzt.resonanceQ, jetzt.mix)), 6, h - 6);
    c.beginPath(); c.arc(px, py, 5, 0, 2 * Math.PI);
    c.fillStyle = farbe(host, '--karte'); c.fill(); c.lineWidth = 2; c.strokeStyle = geerbt !== null ? farbe(host, '--fahrt-licht') || ton : ton; c.stroke();
  });
  host.append(zahl);
  const sage = () => {
    const f = geerbt ?? jetzt.cutoffHz;
    zahl.textContent = `${hzText(f)} · Q ${jetzt.resonanceQ.toFixed(2).replace('.', ',')}`;
    if (geerbt !== null) return;
    host.setAttribute('aria-valuenow', String(Math.round(jetzt.cutoffHz)));
    host.setAttribute('aria-valuetext', zahl.textContent);
  };
  const setze = (f, q, fertig) => {
    const cutoffHz = Math.round(grenze(f, F_VON, F_BIS)), resonanceQ = Math.round(grenze(q, Q_VON, Q_BIS) * 100) / 100;
    const anders = { cutoffHz: cutoffHz !== jetzt.cutoffHz, resonanceQ: resonanceQ !== jetzt.resonanceQ };
    geerbt = null;
    jetzt = { ...jetzt, cutoffHz, resonanceQ };
    for (const feld of ['cutoffHz', 'resonanceQ']) {
      if (anders[feld]) { beruehrt.add(feld); zug[feld].wert(jetzt[feld]); }
      if (fertig && beruehrt.has(feld)) zug[feld].ende(jetzt[feld]);
    }
    if (fertig) beruehrt.clear();
    sage(); bild.bestelle();
  };
  const beruehrt = new Set();
  let griff = null;
  host.addEventListener('pointerdown', (e) => {
    if (e.button !== 0) return;
    e.preventDefault(); host.focus({ preventScroll: true });
    host.setPointerCapture(e.pointerId);
    hand = true;
    griff = { x: e.clientX, y: e.clientY, fx: hzZuX(geerbt ?? jetzt.cutoffHz), qy: qZuY(jetzt.resonanceQ) };
    // Ein Griff neben den Punkt holt ihn her: Die Filterfahrt beginnt dort, wo die Hand ist.
    const r = host.getBoundingClientRect(), x = (e.clientX - r.left) / r.width;
    if (Math.abs(x - griff.fx) * r.width > 12) { griff.fx = x; setze(xZuHz(x), jetzt.resonanceQ, false); }
  });
  host.addEventListener('pointermove', (e) => {
    if (!griff) return;
    const r = host.getBoundingClientRect(), fein = e.shiftKey ? FEIN : 1;
    // Relativ, damit Umschalt fein stellt; waagerecht ein ganzer Weg über die Breite, senkrecht über die Höhe.
    griff.fx = grenze(griff.fx + (e.clientX - griff.x) / r.width * fein, 0, 1);
    griff.qy = grenze(griff.qy + (e.clientY - griff.y) / r.height * fein, 0, 1);
    griff.x = e.clientX; griff.y = e.clientY;
    setze(xZuHz(griff.fx), yZuQ(griff.qy), false);
  });
  const los = () => { if (!griff) return; griff = null; hand = false; setze(jetzt.cutoffHz, jetzt.resonanceQ, true); };
  host.addEventListener('pointerup', los);
  host.addEventListener('pointercancel', los);
  host.addEventListener('keydown', (e) => {
    const k = e.shiftKey ? FEIN : 1, w = { ArrowRight: [0.02, 0], ArrowLeft: [-0.02, 0], ArrowUp: [0, -0.05], ArrowDown: [0, 0.05], PageUp: [0.1, 0], PageDown: [-0.1, 0] }[e.key];
    if (!w) return;
    e.preventDefault(); e.stopPropagation();
    setze(xZuHz(hzZuX(jetzt.cutoffHz) + w[0] * k), yZuQ(qZuY(jetzt.resonanceQ) + w[1] * k), true);
  });
  sage();
  return {
    el: host,
    /** Werte von außen (Zahlenfeld, neuer Stand); unter der Hand gilt die Hand. */
    setze(neu) { if (hand) return; jetzt = { ...jetzt, ...neu }; sage(); bild.bestelle(); },
    /** Der gehörte Wert einer Fahrt auf die Grenzfrequenz, oder null. */
    fahrt(f) { if (hand || (f === null ? geerbt === null : geerbt !== null && Math.abs(f / geerbt - 1) < 0.004)) return; geerbt = f; sage(); bild.bestelle(); },
    weg: bild.weg,
  };
}

// ── Takttor ───────────────────────────────────────────────────────────────────────────────────────────────────────

const DAUERN = [[1, '1/4'], [0.5, '1/8'], [1 / 3, '1/8 Triole'], [0.25, '1/16'], [1 / 6, '1/16 Triole'], [0.125, '1/32']];

/**
 * Das Schrittbild: ein Klick schaltet, senkrecht ziehen stellt die Höhe, waagerecht über die Grenze ziehen bindet.
 * `quellen` sind die Spuren, deren Anschläge das Tor öffnen können. `live(feld, wert)` hört im Zug, `behalte(neu, wort)`
 * sichert die ganzen Parameter, `umbau(neu, wort)` ändert den Auslöser.
 */
export function baueTakttor({ parameters, quellen = [], bpm = () => 128, lage = () => null, live, behalte, umbau }) {
  let p = { ...parameters, steps: alle32(parameters.steps) };
  const wurzel = baue('div', 'fx-tor');

  // Zwölf Vorlagen: jede zeigt ihren eigenen Verlauf.
  const vorlagen = baue('div', 'fx-tor-vorlagen');
  vorlagen.setAttribute('role', 'group');
  vorlagen.setAttribute('aria-label', 'Vorlagen');
  const NS = 'http://www.w3.org/2000/svg';
  for (const v of TOR_VORLAGEN) {
    const k = baue('button', 'fx-tor-vorlage');
    k.type = 'button'; k.title = v.satz; k.dataset.vorlage = v.kennung;
    const svg = document.createElementNS(NS, 'svg'), weg = document.createElementNS(NS, 'path'), n = 120;
    svg.setAttribute('viewBox', `0 0 ${n} 20`); svg.setAttribute('preserveAspectRatio', 'none'); svg.setAttribute('aria-hidden', 'true');
    const h = torHuelle(v.parameters, 128, n);
    weg.setAttribute('d', `M0 20${Array.from(h, (y, x) => `L${x} ${(19.5 - 18 * y).toFixed(1)}`).join('')}L${n} 20Z`);
    svg.append(weg);
    k.append(svg, baue('span', '', v.wort));
    k.addEventListener('click', () => {
      const vorher = p;
      p = vorlageAnwenden(p, v.kennung);
      for (const feld of ['depth', 'openMs', 'closeMs', 'gloss', 'stepBeats', 'stepCount']) if (vorher[feld] !== p[feld]) live(feld, p[feld]);
      p.steps.forEach((s, i) => { if (schrittKode(i, s) !== schrittKode(i, vorher.steps[i])) live('step', schrittKode(i, s)); });
      zeige(); behalte(kopie(), `Vorlage „${v.wort}“ gesetzt`);
    });
    vorlagen.append(k);
  }

  const kopie = () => ({ ...p, steps: p.steps.map((s) => ({ ...s })) });
  const feld = baue('div', 'fx-bild fx-bild-tor');
  feld.setAttribute('role', 'group');
  feld.setAttribute('aria-label', 'Schritte des Takttors');
  const marke = baue('span', 'fx-tor-marke');
  marke.setAttribute('aria-hidden', 'true');
  const bild = leinwand(feld, (c, b, h) => {
    const ton = farbe(feld, '--fx-farbe'), linie = farbe(feld, '--rand'), n = p.stepCount, w = b / n, jeSchlag = 1 / p.stepBeats;
    for (let i = 1; i < n; i++) {
      const schlag = Math.abs(i / jeSchlag - Math.round(i / jeSchlag)) < 1e-6;
      c.globalAlpha = schlag ? 1 : 0.4; c.strokeStyle = linie; c.lineWidth = 1;
      c.beginPath(); c.moveTo(Math.round(i * w) + 0.5, 0); c.lineTo(Math.round(i * w) + 0.5, h); c.stroke();
    }
    c.globalAlpha = 1;
    const m = Math.min(1400, Math.round(b * 2)), wert = torHuelle(p, bpm(), m), punkte = [];
    for (let i = 0; i < m; i++) punkte.push([i / m * b, h - 2 - wert[i] * (h - 8)]);
    kurve(c, punkte, h, ton);
  });
  const griffe = Array.from({ length: TOR_SCHRITTE }, (_, i) => {
    const g = baue('div', 'fx-tor-schritt');
    g.setAttribute('role', 'slider'); g.setAttribute('aria-orientation', 'vertical');
    g.setAttribute('aria-valuemin', '0'); g.setAttribute('aria-valuemax', '100');
    g.setAttribute('aria-label', `Schritt ${i + 1}`);
    g.tabIndex = i === 0 ? 0 : -1;
    return g;
  });
  feld.append(marke, ...griffe);

  const setzeSchritt = (i, neu) => {
    const alt = p.steps[i], s = { ...alt, ...neu };
    if (schrittKode(i, s) === schrittKode(i, alt)) return false;
    p.steps[i] = s; live('step', schrittKode(i, s));
    return true;
  };
  const zeigeSchritt = (i) => {
    const s = p.steps[i], g = griffe[i];
    g.hidden = i >= p.stepCount;
    g.setAttribute('aria-valuenow', String(Math.round(s.level * 100)));
    g.setAttribute('aria-valuetext', s.level > 0 ? `${Math.round(s.level * 100)} %${s.tie ? ', gebunden' : ''}` : 'zu');
  };
  const sichere = (wort) => behalte(kopie(), wort);

  let zug = null, gemerkt = Array(TOR_SCHRITTE).fill(1);
  const platz = (e) => { const r = feld.getBoundingClientRect(); return { i: grenze(Math.floor((e.clientX - r.left) / r.width * p.stepCount), 0, p.stepCount - 1), y: grenze(1 - (e.clientY - r.top - 4) / (r.height - 8), 0, 1) }; };
  feld.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || p.sourceTrackId) return;
    e.preventDefault();
    const { i } = platz(e);
    waehle(i, true);
    feld.setPointerCapture(e.pointerId);
    zug = { i, x: e.clientX, y: e.clientY, art: null, vor: kopie().steps, geaendert: false };
  });
  feld.addEventListener('pointermove', (e) => {
    if (!zug) return;
    const dx = Math.abs(e.clientX - zug.x), dy = Math.abs(e.clientY - zug.y);
    if (!zug.art) { if (Math.max(dx, dy) < 5) return; zug.art = dy >= dx ? 'hoehe' : 'bindung'; }
    const { i, y } = platz(e);
    if (zug.art === 'hoehe') {
      const level = Math.round(y * 20) / 20;
      if (setzeSchritt(zug.i, { level })) { zug.geaendert = true; zeigeSchritt(zug.i); }
    } else {
      // Von Anfang bis hierher eine Bindung.
      const von = Math.min(zug.i, i), bis = Math.max(zug.i, i), hoehe = Math.max(0.05, zug.vor[zug.i].level || gemerkt[zug.i]);
      for (let k = 0; k < p.stepCount; k++) {
        const innen = von !== bis && k >= von && k <= bis;
        if (setzeSchritt(k, innen ? { level: hoehe, tie: k < bis } : zug.vor[k])) { zug.geaendert = true; zeigeSchritt(k); }
      }
    }
    bild.bestelle();
  });
  const los = (abbruch) => {
    if (!zug) return;
    const z = zug; zug = null;
    if (abbruch) { z.vor.forEach((s, k) => setzeSchritt(k, s)); zeige(); return; }
    if (!z.art) schalte(z.i);
    else if (z.geaendert) sichere(z.art === 'hoehe' ? `Schritt ${z.i + 1}: ${Math.round(p.steps[z.i].level * 100)} %` : 'Schritte gebunden');
  };
  feld.addEventListener('pointerup', () => los(false));
  feld.addEventListener('pointercancel', () => los(true));
  function schalte(i) {
    const s = p.steps[i];
    if (s.level > 0) gemerkt[i] = s.level;
    setzeSchritt(i, s.level > 0 ? { level: 0, tie: false } : { level: gemerkt[i] });
    zeigeSchritt(i); bild.bestelle();
    sichere(p.steps[i].level > 0 ? `Schritt ${i + 1} offen` : `Schritt ${i + 1} zu`);
  }
  function waehle(i, still = false) {
    griffe.forEach((g, k) => { g.tabIndex = k === i ? 0 : -1; });
    griffe[i]?.focus({ preventScroll: true });
    if (still) feld.dataset.zeiger = 'true'; else delete feld.dataset.zeiger;
  }
  feld.addEventListener('keydown', (e) => {
    const i = griffe.indexOf(e.target);
    if (i < 0 || p.sourceTrackId) return;
    const s = p.steps[i], n = p.stepCount;
    const tat = {
      ArrowRight: () => waehle((i + 1) % n), ArrowLeft: () => waehle((i + n - 1) % n), Home: () => waehle(0), End: () => waehle(n - 1),
      ArrowUp: () => stelle(Math.min(1, s.level + (e.shiftKey ? 0.05 : 0.1))), ArrowDown: () => stelle(Math.max(0, s.level - (e.shiftKey ? 0.05 : 0.1))),
      Enter: () => schalte(i), ' ': () => schalte(i),
      b: () => { setzeSchritt(i, { tie: !s.tie }); zeigeSchritt(i); bild.bestelle(); sichere(`Schritt ${i + 1} ${p.steps[i].tie ? 'gebunden' : 'gelöst'}`); },
    }[e.key];
    const stelle = (level) => { if (setzeSchritt(i, { level: Math.round(level * 20) / 20 })) { zeigeSchritt(i); bild.bestelle(); sichere(`Schritt ${i + 1}: ${Math.round(p.steps[i].level * 100)} %`); } };
    if (!tat || e.ctrlKey || e.altKey || e.metaKey) return;
    e.preventDefault(); e.stopPropagation();
    tat();
  });

  // Darunter eine Zeile: Auslöser, Schrittzahl, Schrittdauer, Länge.
  const leiste = baue('div', 'fx-tor-leiste');
  const mitWort = (wort, el, titel) => { const l = baue('label', 'fx-tor-feld'); l.title = titel; l.append(baue('span', '', wort), el); return l; };
  const wahl = (liste, wert) => { const s = baue('select', 'schnitt-fx-parameter-control'); for (const [w, wort] of liste) { const o = baue('option', '', wort); o.value = String(w); s.append(o); } s.value = String(wert); return s; };
  const quelle = wahl([['', 'Eigene Schritte'], ...quellen.map((q) => [q.wert, q.wort])], p.sourceTrackId ?? '');
  quelle.dataset.feld = 'sourceTrackId';
  quelle.addEventListener('change', () => {
    const neu = kopie();
    if (quelle.value) neu.sourceTrackId = quelle.value; else delete neu.sourceTrackId;
    umbau(neu, quelle.value ? `„${quelle.selectedOptions[0].textContent}“ öffnet das Tor` : 'Das Tor folgt seinen Schritten');
  });
  const anzahl = baue('input', 'schnitt-fx-parameter-control');
  anzahl.type = 'number'; anzahl.min = '1'; anzahl.max = '32'; anzahl.step = '1'; anzahl.dataset.feld = 'stepCount';
  anzahl.addEventListener('change', () => { const n = Math.round(grenze(Number(anzahl.value) || p.stepCount, 1, 32)); anzahl.value = String(n); if (n === p.stepCount) return; p.stepCount = n; live('stepCount', n); zeige(); sichere(`${n} Schritte`); });
  const naechste = DAUERN.reduce((a, d) => (Math.abs(d[0] - p.stepBeats) < Math.abs(a[0] - p.stepBeats) ? d : a));
  const dauer = wahl(DAUERN, naechste[0]);
  dauer.dataset.feld = 'stepBeats';
  dauer.addEventListener('change', () => { p.stepBeats = Number(dauer.value); live('stepBeats', p.stepBeats); bild.bestelle(); sichere(`Schritte zu ${dauer.selectedOptions[0].textContent}`); });
  const laenge = baue('input', 'schnitt-fx-parameter-control');
  laenge.type = 'range'; laenge.min = '0.05'; laenge.max = '1'; laenge.step = '0.01'; laenge.dataset.feld = 'length';
  let zeit = 0;
  laenge.addEventListener('input', () => {
    if (p.sourceTrackId) { p.holdBeats = 0.0625 * 64 ** ((Number(laenge.value) - 0.05) / 0.95); live('holdBeats', p.holdBeats); zeigeLaenge(); return; }
    const n = Number(laenge.value);
    for (const s of p.steps) s.length = n;
    zeigeLaenge(); bild.bestelle();
    // Bis zu 32 Befehle auf einmal: höchstens alle 80 ms, sonst griffe die Ratenbremse.
    if (!zeit) zeit = setTimeout(() => { zeit = 0; for (let i = 0; i < p.stepCount; i++) live('step', schrittKode(i, p.steps[i])); }, 80);
  });
  laenge.addEventListener('change', () => sichere(p.sourceTrackId ? 'Haltezeit geändert' : 'Schrittlänge geändert'));
  const laengeWort = baue('output', 'fx-tor-zahl');
  const laengeFeld = mitWort('Länge', laenge, 'Wie lange jeder Schritt offen bleibt');
  laengeFeld.classList.add('fx-tor-laenge'); laengeFeld.append(laengeWort);
  const zeigeLaenge = () => {
    if (p.sourceTrackId) { laenge.value = String(0.05 + 0.95 * Math.log(p.holdBeats / 0.0625) / Math.log(64)); laengeWort.textContent = `${p.holdBeats.toFixed(2).replace('.', ',')} Schl.`; return; }
    laenge.value = String(p.steps[0].length); laengeWort.textContent = `${Math.round(p.steps[0].length * 100)} %`;
  };
  if (quellen.length) leiste.append(mitWort('Öffnet mit', quelle, 'Was das Tor öffnet: die eigenen Schritte oder die Anschläge einer anderen Spur'));
  const anzahlFeld = mitWort('Schritte', anzahl, 'Wie viele Schritte laufen, auch ungerade'), dauerFeld = mitWort('je', dauer, 'Dauer eines Schritts');
  leiste.append(anzahlFeld, dauerFeld, laengeFeld);

  const fremd = baue('p', 'fx-tor-fremd');
  feld.append(fremd);
  wurzel.append(feld, leiste, vorlagen);

  function zeige() {
    const andere = Boolean(p.sourceTrackId);
    feld.style.setProperty('--fx-schritte', String(p.stepCount));
    feld.dataset.fremd = String(andere);
    fremd.textContent = andere ? `Jeder Anschlag von „${quellen.find((q) => q.wert === p.sourceTrackId)?.wort ?? 'einer anderen Spur'}“ öffnet das Tor.` : '';
    griffe.forEach((g, i) => { zeigeSchritt(i); g.setAttribute('aria-disabled', String(andere)); });
    vorlagen.hidden = andere; anzahlFeld.hidden = andere; dauerFeld.hidden = andere;
    anzahl.value = String(p.stepCount);
    dauer.value = String(DAUERN.reduce((a, d) => (Math.abs(d[0] - p.stepBeats) < Math.abs(a[0] - p.stepBeats) ? d : a))[0]);
    zeigeLaenge(); bild.bestelle();
  }
  zeige();
  let stelle = -2;
  return {
    el: wurzel,
    /** Ein Wert, den ein anderer Regler des Fensters stellt (Tiefe, Flanken, Glanz). */
    setze(feldName, wert) { p[feldName] = wert; bild.bestelle(); },
    parameter: kopie,
    /** Je Bild im Lauf: der klingende Schritt. Nur, wo der Umlauf in das Muster passt, ist er bekannt. */
    lauf() {
      const l = p.sourceTrackId ? null : lage();
      let i = -1;
      if (l) {
        const jeSchritt = p.stepBeats * l.ppq, umlauf = jeSchritt * p.stepCount;
        if (Math.abs(l.laenge / umlauf - Math.round(l.laenge / umlauf)) < 1e-6) i = Math.floor(l.tick / jeSchritt) % p.stepCount;
      }
      if (i === stelle) return;
      stelle = i;
      marke.hidden = i < 0;
      if (i >= 0) marke.style.transform = `translateX(${i * 100}%)`;
    },
    weg() { clearTimeout(zeit); bild.weg(); },
  };
}
