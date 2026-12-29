// „Aglaope“: die zwei Anzeigen des Stimmfensters. Kurven und Linien sind gemessen und kommen aus der Engine.
import { masse } from './geraet-zeilen.js';
import { leiterVon, tonName } from './schnitt-stimme-regler.js';

const klemme = (x, a, b) => Math.min(b, Math.max(a, x));

/** Stellt die Zeichenfläche auf die Pixel des Bildschirms und gibt Kontext und CSS-Maße zurück; null, solange sie keine Größe hat. */
function flaeche(c) {
  const { b, h } = masse(c), dpr = Math.min(2, globalThis.devicePixelRatio || 1);
  if (!(b > 0 && h > 0)) return null;
  const pb = Math.round(b * dpr), ph = Math.round(h * dpr);
  if (c.width !== pb || c.height !== ph) { c.width = pb; c.height = ph; }
  const g = c.getContext('2d');
  g.setTransform(dpr, 0, 0, dpr, 0, 0);
  g.clearRect(0, 0, b, h);
  return { g, b, h };
}

/** Die Farben aus dem Stil des Fensters, einmal je Öffnen und Themenwechsel. */
export function liesFarben(el) {
  const s = getComputedStyle(el);
  const f = (n, sonst) => s.getPropertyValue(n).trim() || sonst;
  return {
    stimme: f('--agl-leucht', f('--display-live')), jetzt: f('--display-live'), text: f('--agl-text', f('--wf-gedaempft')), hell: f('--agl-hell', f('--wf-schrift')),
    schrift: s.fontFamily,
  };
}

/** Seitlicher Platz für die Tonnamen; unten der für die Taktzahlen und, bei einer langen Zeile, für ihren ganzen Verlauf. */
const RAND_LINKS = 34, OBEN = 5, UNTEN = 18, STREIFEN = 16;
/** So viele Halbtöne bleiben über und unter der Stimme zum Ziehen frei; enger als `EIN_BLICK` wird das Bild nicht. */
const LUFT = 4, EIN_BLICK = 14;
/** Dichter stehen zwei Tonnamen nicht untereinander. */
const NAME_PX = 13;

export function tonUmfang(plaetze, harmonien, vorher = []) {
  let tief = Infinity, hoch = -Infinity;
  const nimm = (t, luft) => { tief = Math.min(tief, t - luft); hoch = Math.max(hoch, t + luft); };
  for (const p of plaetze) { nimm(p.ton, 1.5); nimm(p.ziel, LUFT); }
  if (!plaetze.length) for (const t of vorher) if (t > 0) nimm(t, 1.5);
  for (const h of harmonien) for (const t of h.toene) nimm(t, 1);
  if (!Number.isFinite(tief)) return { tief: 54, hoch: 70 };
  const rest = Math.max(0, (EIN_BLICK - (hoch - tief)) / 2);
  return { tief: tief - rest, hoch: hoch + rest };
}

/** Derselbe Umfang, so weit geschoben, dass `ton` und zwei Halbtöne hinter ihm noch darin liegen: Man sieht, was als Nächstes kommt. */
export function umfangMit({ tief, hoch }, ton) {
  const weg = Math.max(0, ton + 2 - hoch) - Math.max(0, tief + 2 - ton);
  return { tief: tief + weg, hoch: hoch + weg };
}

/** Wo im Bild was liegt. Zeichnen und Treffen rechnen damit; `s` ist die Sekunde ab Clipanfang unter einer Stelle. */
export function melodieLage({ b, h, sicht, dauerS, umfang }) {
  const lang = sicht.bis - sicht.von < dauerS - 1e-6, x0 = RAND_LINKS, x1 = b - 6, unten = h - UNTEN - (lang ? STREIFEN : 0);
  const jeS = (x1 - x0) / Math.max(1e-3, sicht.bis - sicht.von), je = (unten - OBEN) / (umfang.hoch - umfang.tief), ganz = (x1 - x0) / Math.max(1e-3, dauerS);
  return {
    x0, x1, unten, je, halb: klemme(je * 0.42, 2.5, 6), streifen: lang ? { y: h - STREIFEN, h: STREIFEN - 4 } : null,
    x: (s) => x0 + (s - sicht.von) * jeS, s: (x) => klemme(sicht.von + (x - x0) / jeS, 0, dauerS), y: (t) => unten - (t - umfang.tief) * je,
    xGanz: (s) => x0 + s * ganz, sGanz: (x) => klemme((x - x0) / ganz, 0, dauerS),
  };
}

/** Der Umriss des Pegels über `a..e` Sekunden als Fläche auf dem Boden, je Pixel das Lauteste. */
function pegelflaeche(g, pegel, schrittS, a, e, x, boden, hub) {
  const von = Math.max(0, Math.floor(a / schrittS)), bis = Math.min(pegel.length, Math.ceil(e / schrittS) + 1), schritt = Math.max(1, Math.floor((bis - von) / Math.max(1, x(e) - x(a))));
  g.beginPath();
  g.moveTo(x(von * schrittS), boden);
  for (let i = von; i < bis; i += schritt) {
    let m = 0;
    for (let k = i; k < Math.min(bis, i + schritt); k++) m = Math.max(m, pegel[k]);
    g.lineTo(x(i * schrittS), boden - Math.sqrt(m) * hub);
  }
  g.lineTo(x(bis * schrittS), boden);
  g.fill();
}

/**
 * Die gesungene Zeile. `b`: `{ dauerS, sicht: {von, bis}, umfang: {tief, hoch}, plaetze, harmonien: [{ deckt, toene }], singt,
 * vorher, pegel, schrittS, nach: { vonS, werte, schrittS } | null, hoerVonS, hoerS, kopfS, startS, tonart, kunst, takte: [{ s, nr }],
 * unter, hand: { nr, wort } | null }`, alle Zeiten in Sekunden ab Clipanfang. Gibt zurück, wo was liegt (`melodieLage`).
 */
export function zeichneMelodie(c, b, farben) {
  const f = flaeche(c);
  if (!f) return null;
  const { g, b: B, h: H } = f, { sicht, umfang, plaetze, dauerS } = b, lage = melodieLage({ b: B, h: H, sicht, dauerS, umfang }), { x0, x1, unten, je, halb, x, y } = lage;
  const grund = b.tonart?.grundton ?? null, skala = b.tonart?.skala, hand = b.hand ? plaetze[b.hand.nr] : null;
  g.font = `11px ${farben.schrift}`;
  g.textBaseline = 'middle';

  // Tonzeilen: leitereigene heller, der Grundton am hellsten, die unter der Hand in Bernstein. Namen haben alle, die Platz haben.
  const eigen = grund === null ? null : new Set(leiterVon(skala).map((t) => (t + grund) % 12)), zeilen = [];
  for (let t = Math.ceil(umfang.tief); t <= Math.floor(umfang.hoch); t++) {
    const k = ((t % 12) + 12) % 12, istGrund = k === (grund ?? 0);
    if (eigen && !eigen.has(k)) continue;
    zeilen.push({ t, y: y(t), istGrund });
    g.fillStyle = eigen && istGrund ? 'rgba(255,255,255,0.10)' : 'rgba(255,255,255,0.038)';
    g.fillRect(x0, y(t) - Math.max(1, je * 0.42), x1 - x0, Math.max(1.5, je * 0.84));
    if (hand && Math.abs(hand.ziel - t) < 0.005) { g.globalAlpha = 0.16; g.fillStyle = farben.jetzt; g.fillRect(x0, y(t) - Math.max(1, je * 0.42), x1 - x0, Math.max(1.5, je * 0.84)); g.globalAlpha = 1; }
  }
  g.textAlign = 'right';
  const genannt = [];
  for (const z of [...zeilen.filter((r) => r.istGrund), ...zeilen.filter((r) => !r.istGrund)]) {
    if (genannt.some((n) => Math.abs(n - z.y) < NAME_PX) || z.y < 7) continue;
    genannt.push(z.y);
    g.fillStyle = z.istGrund ? farben.hell : farben.text;
    g.fillText(tonName(z.t, grund, skala), x0 - 6, z.y);
  }

  // Takte.
  g.textAlign = 'left';
  let vorigesWort = -99;
  const zahlen = unten + UNTEN / 2 + 1;
  for (const { s, nr } of b.takte ?? []) {
    const xx = x(s);
    if (xx < x0 - 0.5 || xx > x1) continue;
    g.fillStyle = 'rgba(255,255,255,0.13)';
    g.fillRect(Math.round(xx), 4, 1, unten - 4);
    if (xx - vorigesWort > 26 && xx < x1 - 12) { g.fillStyle = farben.text; g.fillText(String(nr), xx + 3, zahlen); vorigesWort = xx; }
  }

  g.save();
  g.beginPath(); g.rect(x0, 0, x1 - x0, unten + 4); g.clip();
  // Das Hörfenster.
  if (b.hoerS > 0) {
    const a = x(b.hoerVonS), e = x(Math.min(dauerS, b.hoerVonS + b.hoerS));
    g.fillStyle = 'rgba(255,255,255,0.055)';
    g.fillRect(a, 4, e - a, unten - 4);
    g.fillStyle = farben.stimme;
    g.fillRect(a, unten + 1, e - a, 2);
  }
  // Der Pegel als Boden: Man sieht, wo gesungen wird.
  const pegel = b.pegel ?? [], schrittS = b.schrittS || 0.02;
  if (pegel.length) { g.fillStyle = 'rgba(154,167,180,0.17)'; pegelflaeche(g, pegel, schrittS, sicht.von, sicht.bis, x, unten, (unten - 8) * 0.22); }

  const zuSehen = (p) => p.bisS > sicht.von && p.vonS < sicht.bis;
  const balken = (p, ton, hoch = 2 * halb) => { const a = Math.round(x(p.vonS)); g.fillRect(a, y(ton) - halb, Math.max(3, Math.round(x(p.bisS)) - a - 2), hoch); };
  // Harmonien tragen dieselbe Farbe, flach und so hell wie ihr Pegel: Es bleibt eine Stimme.
  g.fillStyle = farben.stimme;
  for (const h of b.harmonien) { g.globalAlpha = h.deckt; plaetze.forEach((p, i) => { if (zuSehen(p)) g.fillRect(Math.round(x(p.vonS)), Math.round(y(h.toene[i])) - 1, Math.max(2, Math.round(x(p.bisS)) - Math.round(x(p.vonS)) - 2), 2); }); }
  plaetze.forEach((p, i) => {
    if (!zuSehen(p)) return;
    const inHand = b.hand?.nr === i, klingt = b.kopfS >= p.vonS && b.kopfS < p.bisS;
    if (p.gezogen) { g.globalAlpha = 0.2; g.fillStyle = farben.hell; balken(p, p.ohne); }
    g.fillStyle = inHand || (klingt && b.singt) ? farben.jetzt : farben.stimme;
    g.globalAlpha = b.singt ? (p.gezogen ? 0.66 : 0.42) + (b.unter === i ? 0.14 : 0) : 0.14;
    balken(p, p.ziel);
    if (b.singt) { g.globalAlpha = 0.95; balken(p, p.ziel, 1); }
  });
  g.globalAlpha = 1;

  const linie = (werte, von, schritt) => {
    g.beginPath();
    let auf = true, alt = 0;
    // Höchstens zwei Punkte je Pixel.
    const dichte = Math.max(1, Math.floor(((sicht.bis - sicht.von) / Math.max(0.001, schritt)) / ((x1 - x0) * 2)));
    const a = Math.max(0, Math.floor((sicht.von - von) / schritt)), e = Math.min(werte.length, Math.ceil((sicht.bis - von) / schritt) + dichte);
    for (let i = a - (a % dichte); i < e; i += dichte) {
      const w = werte[i];
      if (!(w > 0) || Math.abs(w - alt) > 9) auf = true;
      if (w > 0) { const xx = x(von + i * schritt), yy = y(w); if (auf) g.moveTo(xx, yy); else g.lineTo(xx, yy); auf = false; alt = w; }
    }
    g.stroke();
  };
  g.lineJoin = 'round'; g.lineCap = 'round';
  const nach = b.nach?.werte ?? [];
  g.globalAlpha = nach.length ? 0.5 : 0.85; g.strokeStyle = farben.hell; g.lineWidth = 1.3;
  linie(b.vorher ?? [], 0, schrittS);
  g.globalAlpha = 1;
  if (nach.length) {
    g.strokeStyle = farben.stimme; g.lineWidth = 1.8;
    if (b.kunst === 'fluestern') g.setLineDash([1.5, 4]);
    linie(nach, b.nach.vonS, b.nach.schrittS);
    g.setLineDash([]);
  }
  // Der Kopf. Steht die Hörprobe, blass die Stelle, an der sie beginnt.
  const kopf = Number.isFinite(b.kopfS) ? b.kopfS : b.startS;
  if (Number.isFinite(kopf)) { g.globalAlpha = kopf === b.kopfS ? 1 : 0.5; g.fillStyle = farben.hell; g.fillRect(Math.round(x(kopf)), 4, 1.5, unten - 2); }
  g.restore();

  // Die ganze Zeile, wenn oben nur ein Teil davon steht: der Ausschnitt hell gerahmt, das Hörfenster in der Farbe der Stimme.
  if (lage.streifen) {
    const { y: sy, h: sh } = lage.streifen, ort = lage.xGanz, boden = sy + sh, spanne = umfang.hoch - umfang.tief;
    g.fillStyle = 'rgba(255,255,255,0.05)'; g.fillRect(x0, sy, x1 - x0, sh);
    g.fillStyle = 'rgba(154,167,180,0.28)'; if (pegel.length) pegelflaeche(g, pegel, schrittS, 0, dauerS, ort, boden, sh * 0.8);
    g.fillStyle = farben.stimme; g.globalAlpha = 0.8;
    for (const p of plaetze) g.fillRect(ort(p.vonS), sy + sh * klemme(1 - (p.ziel - umfang.tief) / spanne, 0.05, 0.9), Math.max(1, ort(p.bisS) - ort(p.vonS)), 1.5);
    g.globalAlpha = 1;
    if (b.hoerS > 0) g.fillRect(ort(b.hoerVonS), boden, ort(Math.min(dauerS, b.hoerVonS + b.hoerS)) - ort(b.hoerVonS), 2);
    g.strokeStyle = farben.hell; g.lineWidth = 1; g.strokeRect(Math.round(ort(sicht.von)) + 0.5, sy - 0.5, Math.round(ort(sicht.bis) - ort(sicht.von)) - 1, sh + 1);
    if (Number.isFinite(b.kopfS)) { g.fillStyle = farben.hell; g.fillRect(Math.round(ort(b.kopfS)), sy, 1, sh); }
  }

  // Was die Hand hält, steht daneben: über dem Balken, ganz oben rechts von ihm, am rechten Rand links.
  if (hand) {
    g.font = `600 13px ${farben.schrift}`; g.textAlign = 'left';
    const breit = g.measureText(b.hand.wort).width + 10, oben = y(hand.ziel) - halb - 19;
    const seite = x(hand.bisS) + 4 + breit > x1 ? x(hand.vonS) - breit - 4 : x(hand.bisS) + 4, xx = klemme(oben > 1 ? x(hand.vonS) : seite, x0 + 2, x1 - breit), yy = oben > 1 ? oben : Math.max(1, y(hand.ziel) - 8);
    g.fillStyle = 'rgba(12,12,11,0.86)'; g.fillRect(xx, yy, breit, 17);
    g.fillStyle = farben.jetzt; g.fillText(b.hand.wort, xx + 5, yy + 9);
  }
  return lage;
}

const HZ = [100, 200, 500, 1000, 2000, 5000, 10000];
const DB_TIEF = -48, DB_HOCH = 6;

/** Waagerechter Ort einer Frequenz im Klangbild und zurück. */
const ortHz = (hz, bild, B) => 10 + (Math.log(hz / bild.vonHz) / Math.log(bild.bisHz / bild.vonHz)) * (B - 20);

/** Der Formant, an dem man greift: die höchste Stelle des Originals zwischen 300 und 3000 Hz. */
function formant(bild) {
  const n = bild.vorher.length, hz = (i) => bild.vonHz * (bild.bisHz / bild.vonHz) ** (i / (n - 1));
  let best = 0, laut = -Infinity;
  for (let i = 0; i < n; i++) if (hz(i) > 300 && hz(i) < 3000 && bild.vorher[i] > laut) { laut = bild.vorher[i]; best = i; }
  return { hz: hz(best), db: laut };
}

/**
 * Das Klangbild: grau das gemittelte Spektrum der Aufnahme, farbig das der geformten Stimme. Solange die neue Kurve noch
 * gerechnet wird, steht die alte an ihrem neuen Ort (die Kehle schiebt alle Formanten um denselben Schritt).
 * `b`: `{ bild: { vonHz, bisHz, vorher, nachher }, kehle, glanz, zeigeNach }`.
 */
export function zeichneKlangbild(c, b, farben) {
  const f = flaeche(c);
  if (!f) return;
  const { g, b: B, h: H } = f, unten = H - UNTEN;
  g.font = `11px ${farben.schrift}`; g.textBaseline = 'middle'; g.textAlign = 'center';
  const bild = b.bild ?? { vonHz: 80, bisHz: 12000, vorher: [], nachher: [] };
  for (const hz of HZ) {
    const x = Math.round(ortHz(hz, bild, B));
    g.fillStyle = 'rgba(255,255,255,0.07)'; g.fillRect(x, 6, 1, unten - 6);
    if (hz !== 200 && hz !== 2000) { g.fillStyle = farben.text; g.fillText(hz >= 1000 ? `${hz / 1000} k` : String(hz), Math.min(x, B - 14), H - UNTEN / 2); }
  }
  const y = (db) => unten - ((klemme(db, DB_TIEF, DB_HOCH) - DB_TIEF) / (DB_HOCH - DB_TIEF)) * (unten - 8);
  for (const db of [-36, -24, -12, 0]) { g.fillStyle = 'rgba(255,255,255,0.045)'; g.fillRect(10, Math.round(y(db)), B - 20, 1); }
  if (!bild.vorher.length) return;
  g.save();
  g.beginPath(); g.rect(10, 0, B - 20, unten); g.clip();
  const kurve = (werte, schub, farbe, breite, fuellung) => {
    g.beginPath();
    werte.forEach((db, i) => { const x = 10 + (i / (werte.length - 1)) * (B - 20) + schub; if (i) g.lineTo(x, y(db)); else g.moveTo(x, y(db)); });
    g.strokeStyle = farbe; g.lineWidth = breite; g.lineJoin = 'round'; g.stroke();
    if (!fuellung) return;
    g.lineTo(B + 200, unten); g.lineTo(-200, unten); g.closePath();
    const v = g.createLinearGradient(0, 8, 0, unten); v.addColorStop(0, farbe); v.addColorStop(1, 'rgba(0,0,0,0)');
    g.globalAlpha = 0.14; g.fillStyle = v; g.fill(); g.globalAlpha = 1;
  };
  const oktave = ortHz(200, bild, B) - ortHz(100, bild, B);
  const fertig = b.zeigeNach && bild.nachher?.length;
  kurve(bild.vorher, 0, 'rgba(200,210,220,0.45)', 1.4, false);
  if (fertig) kurve(bild.nachher, 0, farben.stimme, 2, true); else if (b.zeigeNach) kurve(bild.vorher, (b.kehle / 12) * oktave, farben.stimme, 2, true);
  g.restore();
  const p = formant(bild), px = klemme(ortHz(p.hz, bild, B) + (b.kehle / 12) * oktave, 12, B - 12), py = klemme(y(p.db) - b.glanz * 26, 12, unten - 8);
  g.fillStyle = farben.hell; g.strokeStyle = farben.stimme; g.lineWidth = 2;
  g.beginPath(); g.arc(px, py, 4.5, 0, Math.PI * 2); g.fill(); g.stroke();
}
