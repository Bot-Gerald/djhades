// Die Bilder von Empusa: eine Schwingung, deren Phase verbogen wird, und was der Biss mit ihr macht.
//
//   phasenwelle    zwei Umläufe der verbogenen Schwingung im Augenblick des Bisses, gestrichelt dieselbe, wenn er vorbei ist; daneben die
//                  Bahnen, um die „Breite“ sie auseinanderzieht. Unten die Zähne, auf denen man landen kann. Im Lauf reißt sie mit jedem
//                  Anschlag auf und wird wieder glatt
//   phasenfilter   das Filter, gestrichelt so weit offen, wie der Biss es reißt, dahinter die Teiltöne, die hindurchgehen
//   phasenverlauf  Lautstärke, Schuss und Gleiten über denselben Schlag
import { VERSATZ, ZAEHNE, phasenton, schwingung, teiltoene, zahnBei } from './empusa-modell.js';
import { hzZuX, klemme } from './geraet-klangbild.js';
import { bildAnmelden, bildVon, bildWerkzeug as W } from './geraet-modulbild.js';

const { OBEN, UNTEN, satt, zug, haar, senkrecht, waagerecht, schrift, punkt, jetztPunkt, beruehrt, rgba, ort, dbY } = W;
const ZAHN = 'empusa.tooth', KOERPER = 'empusa.body', RAUHEIT = 'empusa.rough', BREITE = 'empusa.width', BISS = 'empusa.bite', BISSZEIT = 'empusa.biteSeconds',
  NACHBISS = 'empusa.rebite', ABFALL = 'empusa.decaySeconds', SCHUSS = 'empusa.shotSemitones', GLEITEN = 'glide.seconds';

/** Ein Schlag in Sekunden: So viel Zeit zeigen Grat und Verlauf. */
const schlagS = (z) => 60 / (z.live.bpm || 120);
/** Diese Note zeigen die Bilder im Stand: C3. Dort steht das Filter genau auf seinem Regler; höher gespielt öffnet es weiter (feste Tonfolge). */
const RUHENOTE = 48;
/** Der Ton, wie die Regler gerade stehen; im Lauf ist es die Note, die klingt. */
const ton = (z) => phasenton(z.wert, { note: (z.live.lebt && z.merke.note) || RUHENOTE, taktS: 4 * schlagS(z) });

/** Führt nach, was die Engine nennt: ob ein Ton klingt, welche Note gemeint ist, wie weit der Zahn ausholt. Neu gemalt wird nur für eine
 * andere Note: Zwischen zwei kurzen Tönen verschwindet das Weiße, sonst nichts. */
function nimm(m, d) {
  const i = d.innen, lebt = Boolean(d.da && i && i.tonHz > 0 && Number.isFinite(i.eigen?.[0]));
  m.lebt = lebt;
  if (!lebt) { m.spur = null; return false; }
  if (i.anschlaege !== m.nr || i.seitS < m.seitS) m.spur = null;
  Object.assign(m, { nr: i.anschlaege, seitS: i.seitS });
  (m.spur ??= []).push(i.eigen[0]);
  if (m.spur.length > 5) m.spur.shift();
  // Die gespielte Note ohne Schuss und Gleiten: Auf ihr stehen die Teiltöne, auch wenn sie nur ein Sechzehntel dauert.
  const note = Math.round(69 + 12 * Math.log2(i.tonHz / 440) - i.eigen[2]);
  if (!Number.isFinite(note) || note === m.note) return false;
  m.note = note;
  return 'neu';
}

// ── Schwingung ──────────────────────────────────────────────────────────────────────────────────────────────────
/** So hoch steht unten die Leiste der Zähne. */
const LEISTE = 17;
function lage(z) { const h = z.h - OBEN - UNTEN - LEISTE; return { mitte: OBEN + h / 2, hoch: 0.46 * h, unten: OBEN + h }; }
const zahnX = (z, r) => 7 + (z.b - 14) * Math.log2(r / ZAEHNE[0]) / 5;
/** Eine Schwingung über zwei Umläufe, um `ab` Umläufe versetzt. */
function welle(g, z, p, hub, { farbe, a, dick = 1.5, strich = [], koerper = 0, ab = 0 }) {
  const f = lage(z), n = Math.round(Math.min(900, 2 * z.b)), w = new Path2D();
  for (let i = 0; i <= n; i += 1) { const x = z.b * i / n, y = f.mitte - f.hoch * schwingung(p, hub, 2 * i / n + ab); if (i) w.lineTo(x, y); else w.moveTo(x, y); }
  if (koerper) { const k = new Path2D(w); k.lineTo(z.b, f.mitte); k.lineTo(0, f.mitte); k.closePath(); g.fillStyle = rgba(farbe, koerper); g.fill(k); }
  g.strokeStyle = rgba(farbe, a);
  g.lineWidth = dick;
  g.lineJoin = 'round';
  g.lineCap = strich.length ? 'butt' : 'round';
  g.setLineDash(strich);
  g.stroke(w);
  g.setLineDash([]);
}
const wellenbild = {
  nimm, dimmt: true,
  raster(g, z) {
    const f = lage(z);
    haar(g, 0, f.mitte, z.b, f.mitte, z.f.gitter);
    haar(g, z.b / 2, OBEN, z.b / 2, f.unten, z.f.fein);
    haar(g, 7, f.unten + 5, z.b - 7, f.unten + 5, z.f.gitter);
    for (const r of ZAEHNE) {
      const x = zahnX(z, r), ganz = Number.isInteger(r);
      haar(g, x, f.unten + (ganz ? 2 : 3.5), x, f.unten + 5, z.f.gitter);
      if (z.b > 260 && [1, 2, 3, 4, 5, 7, 10, 16].includes(r)) schrift(g, z, String(r), Math.min(x, z.b - 6), z.h - UNTEN, 'center');
    }
  },
  kurve(g, z) {
    const p = ton(z), f = lage(z), biegt = beruehrt(z, ZAHN, KOERPER, RAUHEIT), farbe = biegt ? z.f.hell : z.f.licht, laeuft = z.live.lebt && !z.geist;
    if (!z.geist) {
      // Um so viel laufen die Bahnen in ein paar Umläufen auseinander. Im Lauf zeigt sie nur, wer die Breite anfasst: Sonst gehört das Bild dem Biss.
      const breit = beruehrt(z, BREITE);
      if (p.breite > 0.004 && (breit || !laeuft)) for (const v of VERSATZ) welle(g, z, p, p.hub(0), { farbe: breit ? z.f.hell : z.f.licht, a: breit ? 0.8 : 0.22, dick: 1, ab: 0.2 * v * p.breite });
      welle(g, z, p, p.hub(0), { farbe: z.f.licht, a: 0.75, dick: 1, strich: [3, 3] });
    }
    welle(g, z, p, p.hub(1), { farbe, a: z.geist ? 0.6 : laeuft ? 0.5 : 1, dick: z.geist ? 1 : biegt ? 2 : 1.5, strich: z.geist ? [2, 3] : [], koerper: z.geist ? 0 : satt(0.1) });
    // Der Zahn auf seiner Leiste.
    const x = zahnX(z, z.wert(ZAHN)), an = beruehrt(z, ZAHN);
    g.beginPath();
    g.moveTo(x, f.unten + 6); g.lineTo(x - 4.5, f.unten - 2); g.lineTo(x + 4.5, f.unten - 2); g.closePath();
    g.fillStyle = rgba(an ? z.f.hell : z.f.licht, z.geist ? 0.4 : 1);
    g.fill();
    if (an && !z.geist) haar(g, x, OBEN, x, f.unten - 2, rgba(z.f.hell, 0.35));
  },
  /** Jetzt: dieselbe Schwingung, so weit verbogen, wie der Zahn in diesem Augenblick ausholt, mit den Bildern davor als Spur. */
  jetzt(g, z) {
    const spur = z.merke.spur;
    if (!z.live.lebt || !z.merke.lebt || !spur?.length) return;
    const p = ton(z);
    spur.forEach((hub, k) => { const zuletzt = k === spur.length - 1; welle(g, z, p, hub, { farbe: z.f.mess, a: zuletzt ? 1 : 0.06 + 0.06 * k, dick: zuletzt ? 2 : 1.25 }); });
  },
  // Getrennt: Wer nach oben zieht, will mehr Körper, und nicht nebenbei einen halben Zahn mit seiner Unteroktave.
  griffe: (z) => [{ kennung: 'zahn', ids: [ZAHN, KOERPER], getrennt: true, flaeche: true, punkt: { x: zahnX(z, z.wert(ZAHN)), y: lage(z).unten },
    // Seitlich landet er auf dem nächsten Zahn wie der Knopf, mit Umschalt frei dazwischen.
    rechne(s, dx, dy, e) { const r = s.w[0] * 2 ** (5 * dx / (z.b - 14)); return [[ZAHN, dx && !e?.shiftKey ? zahnBei(r) : r], [KOERPER, s.w[1] - dy / 130]]; } }],
  rad: () => RAUHEIT,
};

// ── Biss ────────────────────────────────────────────────────────────────────────────────────────────────────────
/** Linien des Grats über einen Schlag, vier je Sechzehntel; so viele Teiltöne stehen nebeneinander. */
const LINIEN = 17, TEILE = 32;
/** Wo die Linie in der Tiefe `t` (0 vorn, 1 hinten) liegt: linker und rechter Rand, Boden, Höhe. */
const staffel = (t) => ({ l: 0.02 + 0.19 * t, r: 0.79 + 0.19 * t, y: 0.05 + 0.48 * t, h: 0.8 - 0.32 * t });
const HOCH_DB = 40;
/** Ein Teilton als Spitze: Stelle neben seiner Mitte und Anteil seiner Höhe. */
const SPITZE = [[-0.46, 0], [-0.17, 0.3], [0, 1], [0.17, 0.3], [0.46, 0]];
/** Die Punkte eines Grats in der Tiefe `t`: `a` die Pegel je halbem Teilton, `laut` die Lautstärke. */
function grat(z, a, laut, t) {
  const s = staffel(t), o = ort(z), dazu = 20 * Math.log10(Math.max(1e-4, laut)), p = [[o.x(s.l), o.y(s.y)]], halbe = a.some((v, j) => j % 2 === 1 && v > 0.01);
  const setze = (mitte, weit, pegel) => { const v = klemme(1 + (20 * Math.log10(Math.max(1e-5, pegel)) + dazu) / HOCH_DB, 0, 1.12); for (const [dx, y] of SPITZE) p.push([o.x(s.l + (s.r - s.l) * (mitte + dx * weit) / TEILE), o.y(s.y + s.h * v * y)]); };
  for (let j = halbe ? 1 : 2; j <= 2 * TEILE; j += halbe ? 1 : 2) setze(j / 2 - 0.5 + (halbe ? 0.25 : 0), halbe ? 0.5 : 1, a[j]);
  p.push([o.x(s.r), o.y(s.y)]);
  return p;
}
function legeGrat(g, z, p, { farbe, a, dick, koerper }) {
  const w = new Path2D();
  p.forEach(([x, y], i) => (i ? w.lineTo(x, y) : w.moveTo(x, y)));
  const k = new Path2D(w);
  k.closePath();
  // Erst der Grund, dann die Farbe: Was vorn steht, verdeckt, was dahinter liegt.
  g.fillStyle = rgba(z.f.grund, 0.9); g.fill(k);
  g.fillStyle = rgba(farbe, koerper); g.fill(k);
  g.strokeStyle = rgba(farbe, a);
  g.lineWidth = dick;
  g.lineJoin = 'round';
  g.stroke(w);
}
/** Der Griff steht am Ende der Linie, bei der der Riss auf ein Zehntel gefallen ist; vom Biss ist dann noch gut ein Viertel da. */
function bissPunkt(z) { const s = staffel(klemme(z.wert(BISSZEIT) / schlagS(z), 0, 1)), o = ort(z); return { x: o.x(s.r), y: o.y(s.y) }; }
const bissbild = {
  nimm, dimmt: true,
  raster(g, z) {
    const o = ort(z), v = staffel(0), h = staffel(1);
    g.strokeStyle = z.f.fein;
    g.lineWidth = 1;
    g.beginPath();
    g.moveTo(o.x(v.l), o.y(v.y)); g.lineTo(o.x(h.l), o.y(h.y)); g.moveTo(o.x(v.r), o.y(v.y)); g.lineTo(o.x(h.r), o.y(h.y));
    g.stroke();
    if (z.b > 200) for (const [i, wort] of [[4, '1/16'], [8, '1/8'], [16, '1/4']]) { const s = staffel(i / 16); schrift(g, z, wort, Math.min(o.x(s.r) + 5, z.b - 2), o.y(s.y) + (i === 16 ? 9 : 4), i === 16 ? 'right' : 'left'); }
  },
  kurve(g, z) {
    const p = ton(z), hart = beruehrt(z, BISS), lang = beruehrt(z, BISSZEIT), wieder = beruehrt(z, NACHBISS), laeuft = z.live.lebt, spanne = schlagS(z);
    const bei = (t) => { const r = p.riss(t), ht = p.schuss(t); return grat(z, teiltoene(p, p.hub(r, ht), p.ecke(r, ht), TEILE, ht), p.laut(t), t / spanne); };
    if (z.geist) { const w = new Path2D(); bei(0.002).forEach(([x, y], i) => (i ? w.lineTo(x, y) : w.moveTo(x, y))); g.strokeStyle = rgba(z.f.licht, 0.6); g.lineWidth = 1; g.setLineDash([2, 3]); g.stroke(w); g.setLineDash([]); return; }
    // Die Linie, bei der der Riss auf ein Zehntel gefallen ist, und die Linien, auf denen er im Takt wieder aufreißt.
    const zehntel = Math.round((LINIEN - 1) * z.wert(BISSZEIT) / spanne), je = p.abstand / spanne * (LINIEN - 1);
    for (let i = LINIEN - 1; i >= 0; i -= 1) {
      const t = i / (LINIEN - 1), beisst = i === 0 || (Number.isFinite(je) && Math.abs(i / je - Math.round(i / je)) < 0.5 / je), gemeint = (hart && i === 0) || (lang && i === zehntel) || (wieder && beisst && i > 0);
      const fern = 1 - 0.6 * t, vorn = i === 0, farbe = gemeint ? z.f.hell : z.f.licht;
      legeGrat(g, z, bei(Math.max(0.002, t * spanne)), { farbe, a: (laeuft ? 0.55 : 1) * (beisst || gemeint ? fern : 0.72 * fern), dick: gemeint || vorn ? 2 : beisst ? 1.5 : 1, koerper: vorn ? 0.42 : (gemeint ? 0.3 : 0.2) * fern });
    }
    const q = bissPunkt(z);
    punkt(g, z, q.x, q.y, z.greift === 'biss');
  },
  /** Jetzt: die Teiltöne dieses Augenblicks. Mit dem Anschlag stehen sie vorn und wandern mit der Zeit nach hinten. */
  jetzt(g, z) {
    const i = z.live.innen, hub = i?.eigen?.[0];
    if (!z.live.lebt || !z.merke.lebt || !Number.isFinite(hub)) return;
    const p = ton(z), spanne = schlagS(z), seit = Number.isFinite(p.abstand) ? i.seitS % spanne : i.seitS, t = klemme(seit / spanne, 0, 1);
    const punkte = grat(z, teiltoene(p, hub, i.filterHz, TEILE, i.eigen[2] || 0), i.huelle, t), w = new Path2D();
    punkte.forEach(([x, y], k) => (k ? w.lineTo(x, y) : w.moveTo(x, y)));
    const k = new Path2D(w);
    k.closePath();
    g.fillStyle = rgba(z.f.mess, 0.24); g.fill(k);
    g.strokeStyle = rgba(z.f.mess, 1);
    g.lineWidth = 1.75;
    g.lineJoin = 'round';
    g.stroke(w);
    const s = staffel(t), o = ort(z);
    jetztPunkt(g, z, o.x(s.l), o.y(s.y));
  },
  griffe: (z) => [{ kennung: 'biss', ids: [BISSZEIT, BISS], flaeche: true, punkt: bissPunkt(z),
    rechne: (s, dx, dy) => [[BISSZEIT, z.ausAnteil(BISSZEIT, s.a[0] + dx / (0.8 * z.b))], [BISS, s.w[1] - dy / 130]] }],
};

// ── Filter ──────────────────────────────────────────────────────────────────────────────────────────────────────
const grund = bildVon('filter');
const filterbild = {
  ...grund, nimm, dimmt: true,
  kurve(g, z) {
    if (!z.geist) {
      // Die Teiltöne hinter dem Filter: hell in Ruhe, blass davor, was der Anschlag dazureißt.
      const p = ton(z), o = ort(z), boden = z.h - UNTEN, an = beruehrt(z, BISS, ZAHN);
      const saeulen = (r, a, dick) => {
        g.fillStyle = rgba(an ? z.f.hell : z.f.licht, a);
        teiltoene(p, p.hub(r), p.ecke(r), 72).forEach((v, j) => { const y = o.y(dbY(20 * Math.log10(Math.max(1e-5, v)))); if (j && y < boden - 1) g.fillRect(hzZuX(j / 2 * p.hz) * z.b - dick / 2, y, dick, boden - y); });
      };
      saeulen(1, 0.3, 1);
      saeulen(0, 0.7, 2);
    }
    grund.kurve(g, z);
  },
  rad: () => BISS,
};

// ── Verlauf ─────────────────────────────────────────────────────────────────────────────────────────────────────
/** Die Tonachse in Halbtönen um die Note, zu den Rändern gestaucht: Eine Oktave steht auf halber Höhe. Und zurück von der Höhe zum Ton. */
const TON_WEIT = Math.asinh(36 / 5), tonY = (ht) => 0.5 + 0.47 * klemme(Math.asinh(ht / 5) / TON_WEIT, -1, 1), yTon = (y) => 5 * Math.sinh((y - 0.5) / 0.47 * TON_WEIT);
/** So nah an der Note rastet der Schuss auf ihr ein: Im Bild ist das ein Bildpunkt. */
const AUF_DER_NOTE = 0.5;
const lautY = (v) => 0.03 + 0.93 * klemme(v, 0, 1);
const verlaufbild = {
  nimm,
  raster(g, z) {
    waagerecht(g, z, 0.5, z.f.gitter);
    waagerecht(g, z, lautY(0), z.f.gitter);
    for (const [i, wort] of [[1, '1/16'], [2, '1/8'], [3]]) { senkrecht(g, z, i / 4, wort ? z.f.gitter : z.f.fein); if (wort && z.b > 150) schrift(g, z, wort, i / 4 * z.b + 3, OBEN + 6); }
  },
  kurve(g, z) {
    const p = ton(z), n = Math.max(120, Math.round(z.b)), spanne = schlagS(z), klingt = beruehrt(z, ABFALL), schiesst = beruehrt(z, SCHUSS), gleitet = beruehrt(z, GLEITEN), gleiten = z.wert(GLEITEN) || 0;
    const linie = (f) => Array.from({ length: n + 1 }, (_, i) => ({ x: i / n, y: f(spanne * i / n) }));
    zug(g, z, [{ x: 0, y: lautY(0) }, ...linie((t) => lautY(p.laut(t)))], { farbe: klingt ? z.f.hell : z.f.licht, flaeche: 0.1, boden: lautY(0), dick: klingt ? 2 : 1.5 });
    // Der Schuss: wo der Ton beginnt und wann er auf seiner Note ist.
    if (Math.abs(z.wert(SCHUSS)) > 0.05 || schiesst) zug(g, z, linie((t) => tonY(p.schuss(t))), { farbe: schiesst ? z.f.hell : z.f.licht, dick: schiesst ? 2 : 1.25 });
    // Gleiten: so kommt der Ton aus einer Note, die eine Quinte tiefer liegt.
    if (gleiten > 0.001 || gleitet) zug(g, z, linie((t) => tonY(gleiten > 0.001 ? -7 * Math.exp(-3 * t / gleiten) : 0)), { farbe: gleitet ? z.f.hell : z.f.licht, a: gleitet ? 1 : 0.6, dick: gleitet ? 2 : 1, strich: [3, 2] });
    if (z.geist) return;
    for (const [q, kennung] of [[abfallPunkt(z), 'abfall'], [schussPunkt(z), 'schuss']]) punkt(g, z, q.x, q.y, z.greift === kennung);
  },
  jetzt(g, z) {
    const i = z.live.innen;
    if (!z.live.lebt || !z.merke.lebt || !(i?.huelle >= 0)) return;
    const spanne = schlagS(z), nachbiss = Math.round(z.wert(NACHBISS)) > 0, x = klemme((nachbiss ? i.seitS % spanne : i.seitS) / spanne, 0, 1) * z.b;
    jetztPunkt(g, z, klemme(x, 4, z.b - 4), ort(z).y(lautY(i.huelle)));
  },
  // Zwei Griffe, je einer für seine Linie.
  griffe: (z) => [
    { kennung: 'abfall', ids: [ABFALL], flaeche: true, punkt: abfallPunkt(z), rechne: (s, dx) => [[ABFALL, z.ausAnteil(ABFALL, s.a[0] + dx / z.b)]] },
    { kennung: 'schuss', ids: [SCHUSS], punkt: schussPunkt(z),
      rechne(s, dx, dy) { const ht = yTon(tonY(s.w[0]) - dy / (z.h - OBEN - UNTEN)); return [[SCHUSS, Math.abs(ht) < AUF_DER_NOTE ? 0 : ht]]; } },
  ],
};
/** Der Abfall steht auf der Lautstärke, wo sie auf ein Drittel gefallen ist, höchstens am Rand. */
function abfallPunkt(z) { const t = Math.min(z.wert(ABFALL) / 2, 0.96 * schlagS(z)); return { x: t / schlagS(z) * z.b, y: ort(z).y(lautY(ton(z).laut(t))) }; }
/** Der Schuss steht am Anfang seiner Linie: so weit neben der Note beginnt der Ton. */
const schussPunkt = (z) => ({ x: 5, y: ort(z).y(tonY(z.wert(SCHUSS) || 0)) });

bildAnmelden('phasenwelle', wellenbild);
bildAnmelden('phasenbiss', bissbild);
bildAnmelden('phasenfilter', filterbild);
bildAnmelden('phasenverlauf', verlaufbild);
