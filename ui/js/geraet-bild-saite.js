// Die Bilder von Tantalos: eine gespannte Saite, so wie die Regler sie spannen, zupfen und nachfedern lassen.
//
//   saite         die Saite zwischen ihren zwei Stegen: als Dreieck an der Zupfstelle gezogen, darin ihr Bauch nach jedem Sechzehntel.
//                 Das schmale Band ist, wo links und rechts gehört wird. Im Lauf schwingt sie selbst, in Zeitlupe
//   saitenfeder   das Gewicht an der Feder zeichnet seine Schwingung über denselben Schlag
//   saitenfilter  das Filter mit beiden Enden des Federwegs, dahinter die Teiltöne, die hindurchgehen
import { hzZuX, klemme } from './geraet-klangbild.js';
import { bildAnmelden, bildVon, bildWerkzeug as W } from './geraet-modulbild.js';
import { ABGRIFF, FEDER_JE_TAKT, FEDER_OKT, FEDER_WEG, SPREIZUNG, STELLEN, bauch, feder, gestalten, saite, saitenfilterDb, spektrum } from './saiten-modell.js';

const { OBEN, UNTEN, zug, haar, senkrecht, waagerecht, schrift, punkt, jetztPunkt, beruehrt, rgba, ort, dbY, vorstufe } = W;
const TAU = 2 * Math.PI;
const SPANNUNG = 'tantalos.tensionSemitones', ZUPF = 'tantalos.pluck', ZEIT = 'tantalos.relaxSeconds', KLINGT = 'tantalos.decaySeconds', HALTEN = 'tantalos.sustain',
  FEDERN = 'tantalos.spring', TEMPO = 'tantalos.springSync', BREITE = 'tantalos.width', DRIVE = 'tantalos.driveDb';

/** Ein Schlag in Sekunden: So viel Zeit zeigen Zug und Feder, und vier Bäuche der Saite liegen darin. */
const schlagS = (z) => 60 / (z.live.bpm || 120);
/** Die Saite, wie die Regler gerade stehen. */
const note = (z, kraft = 1) => saite(z.wert, { kraft, taktS: 4 * schlagS(z) });

// ── Was das Bild sich merkt ─────────────────────────────────────────────────────────────────────────────────────
/** So schnell schwingt die Saite im Bild: Ein höherer Ton schwingt schneller, aber immer so, dass man ihm folgen kann. */
const zeitlupe = (hz) => Math.min(15, 8 * (hz / 55) ** 0.4);
/** So lange bleiben gemessene Töne stehen. */
const SPUR_MS = 900;
/** Führt nach, was die Engine nennt. */
function nimm(m, d) {
  const i = d.innen, lebt = Boolean(d.da && i && i.tonHz > 0), jetzt = performance.now(), dt = klemme((jetzt - (m.zeit ?? jetzt)) / 1000, 0, 0.1);
  m.zeit = jetzt;
  let neu = lebt !== Boolean(m.lebt);
  m.lebt = lebt;
  if (!lebt) return neu ? 'neu' : false;
  const frisch = i.anschlaege !== m.nr || i.seitS < m.seitS;
  Object.assign(m, { nr: i.anschlaege, seitS: i.seitS, phase: frisch ? 0 : (m.phase ?? 0) + TAU * zeitlupe(i.tonHz) * dt });
  const ueber = i.eigen?.[0];
  if (!Number.isFinite(ueber)) return neu ? 'neu' : false;
  (m.spur ??= []).push({ zeit: jetzt, t: i.seitS, ton: ueber });
  while (m.spur.length > 90 || jetzt - m.spur[0].zeit > SPUR_MS) m.spur.shift();
  // Die gespielte Note ohne Zug, Feder und Gleiten: Auf ihr stehen die Teiltöne im Filterbild.
  const gemeint = Math.round(69 + 12 * Math.log2(i.tonHz / 440) - ueber);
  if (gemeint !== m.note) { m.note = gemeint; neu = true; }
  return neu ? 'neu' : false;
}

// ── Saite ───────────────────────────────────────────────────────────────────────────────────────────────────────
/** Seitlich so viel Platz für die Stege, unten für die Teilung der Saite. */
const STEG = 20, TEILUNG = 16;
/** Wo die Saite im Bild liegt; `hoch`: ein Ausschlag von 1 in Bildpunkten. */
function lage(z) {
  const h = z.h - OBEN - UNTEN - TEILUNG;
  return { x0: STEG, b: z.b - 2 * STEG, mitte: OBEN + h / 2, hoch: 0.4 * h, oben: OBEN, unten: OBEN + h };
}
const LETZTE = STELLEN - 1;
/** Eine Saite aus ihren Stellen, von Steg zu Steg. */
function faden(g, f, y, farbe, a, dick) {
  g.beginPath();
  for (let i = 0; i < STELLEN; i += 1) g.lineTo(f.x0 + f.b * i / LETZTE, f.mitte - f.hoch * y[i]);
  g.strokeStyle = rgba(farbe, a);
  g.lineWidth = dick;
  g.lineJoin = 'round';
  g.lineCap = 'round';
  g.stroke();
}
/** Der Raum, durch den sie schwingt: oben `y`, unten dasselbe an ihrer Mitte gespiegelt. */
function bauchForm(g, f, y, { farbe, flaeche, a, dick = 1 }) {
  g.beginPath();
  for (let i = 0; i < STELLEN; i += 1) g.lineTo(f.x0 + f.b * i / LETZTE, f.mitte - f.hoch * y[i]);
  for (let i = LETZTE; i >= 0; i -= 1) g.lineTo(f.x0 + f.b * i / LETZTE, f.mitte + f.hoch * y[LETZTE - i]);
  g.closePath();
  g.fillStyle = rgba(farbe, flaeche);
  g.fill();
  g.strokeStyle = rgba(farbe, a);
  g.lineWidth = dick;
  g.lineJoin = 'round';
  g.stroke();
}
/** Die Saite, an der Stelle `x` bis `y` ausgelenkt und gehalten: zwei gerade Stücke. */
function dreieck(g, f, x, y, farbe, dick, strich) {
  g.beginPath();
  g.moveTo(f.x0, f.mitte);
  g.lineTo(f.x0 + f.b * x, f.mitte - f.hoch * y);
  g.lineTo(f.x0 + f.b, f.mitte);
  g.strokeStyle = farbe;
  g.lineWidth = dick;
  g.lineJoin = 'round';
  g.setLineDash(strich);
  g.stroke();
  g.setLineDash([]);
}
/** Die Höhe der Saite `y` an der Stelle `x` (0..1). */
function hoeheBei(y, x) { const i = klemme(x, 0, 1) * LETZTE, a = Math.floor(i); return y[a] + ((y[a + 1] ?? y[a]) - y[a]) * (i - a); }

const saitenbild = {
  nimm,
  raster(g, z) {
    const f = lage(z), farbe = z.f.gitter;
    haar(g, f.x0, f.mitte, f.x0 + f.b, f.mitte, farbe);
    // Die Stege: Hier steht die Saite still.
    g.fillStyle = z.f.schrift;
    for (const x of [f.x0, f.x0 + f.b]) g.fillRect(x - 1.5, f.mitte - 0.16 * f.hoch, 3, 0.32 * f.hoch);
    // Die Teilung: Wer an einer dieser Stellen zupft, dem fehlt der Teilton, der dort seinen Knoten hat.
    haar(g, f.x0, f.unten + 2, f.x0 + f.b, f.unten + 2, farbe);
    for (const n of [2, 3, 4, 5, 8]) {
      const x = f.x0 + f.b / n;
      haar(g, x, f.unten - 2, x, f.unten + 2, farbe);
      if (z.b > 300) schrift(g, z, `1/${n}`, x, z.h - UNTEN, 'center');
    }
  },
  kurve(g, z) {
    const f = lage(z), s = note(z), zupft = beruehrt(z, ZUPF), klingt = beruehrt(z, KLINGT), haelt = beruehrt(z, HALTEN), breit = beruehrt(z, BREITE);
    const spitze = [f.x0 + f.b * s.stelle, f.mitte - f.hoch], halten = z.wert(HALTEN) || 0;
    if (!z.geist) {
      // Wo gehört wird: ein Band von links nach rechts, das mit der Breite aufgeht.
      const weit = f.b * SPREIZUNG * klemme(z.wert(BREITE) || 0, 0, 1), x = f.x0 + f.b * ABGRIFF, farbe = breit ? z.f.hell : z.f.licht;
      g.fillStyle = rgba(farbe, breit ? 0.34 : 0.1);
      g.fillRect(x - weit, f.oben, 2 * weit, f.unten - f.oben);
      for (const [seite, wort, wo] of [[-1, 'L', 'right'], [1, 'R', 'left']]) {
        if (weit < 1 && seite < 0) continue;
        haar(g, x + seite * weit, f.oben, x + seite * weit, f.unten, rgba(farbe, breit ? 1 : 0.5));
        if (weit > 4) schrift(g, z, wort, x + seite * (weit + 4), f.oben + 9, wo, breit ? rgba(z.f.hell, 1) : z.f.schrift);
      }
      if (beruehrt(z, FEDERN)) {
        // So weit zieht die Feder die Abgriffe mit: einmal zum Steg hin, halb so weit zurück.
        const auslenkung = z.wert(FEDERN) || 0, von = x + f.b * FEDER_WEG * auslenkung, bis = x - f.b * FEDER_WEG * auslenkung * -feder(0.5);
        haar(g, von, f.oben + 14, bis, f.oben + 14, rgba(z.f.hell, 0.9));
        for (const q of [von, bis]) haar(g, q, f.oben + 11, q, f.oben + 17, rgba(z.f.hell, 0.9));
      }
      // Ihr Bauch beim Anriss und nach jedem Sechzehntel: So verklingt sie.
      for (let i = 0; i < 5; i += 1) bauchForm(g, f, bauch(s, i * schlagS(z) / 4), { farbe: klingt ? z.f.hell : z.f.licht, flaeche: klingt ? 0.075 : 0.055, a: i ? (klingt ? 0.8 : 0.46) - 0.06 * i : 0 });
      dreieck(g, f, 1 - s.stelle, -1, rgba(z.f.licht, 0.42), 1, [3, 3]);
      // Auf „Halten“ hört sie nicht auf; bei null kommt sie auf der Mittellinie zur Ruhe.
      if (haelt && halten <= 0.005) haar(g, f.x0, f.mitte, f.x0 + f.b, f.mitte, rgba(z.f.hell, 1));
      if (halten > 0.005) bauchForm(g, f, bauch(s, 1e6), { farbe: haelt ? z.f.hell : z.f.licht, flaeche: haelt ? 0.3 : 0.16, a: haelt ? 1 : 0.7, dick: 1.25 });
    }
    // Gezogen und noch nicht losgelassen.
    const farbe = zupft ? z.f.hell : z.f.licht;
    dreieck(g, f, s.stelle, 1, rgba(farbe, z.geist ? 0.34 : 1), z.geist ? 1 : zupft ? 2.25 : 1.75, z.geist ? [2, 3] : []);
    if (z.geist) return;
    // Dieselbe Stelle an der Teilung.
    g.beginPath();
    g.moveTo(spitze[0], f.unten + 1); g.lineTo(spitze[0] - 4, f.unten - 6); g.lineTo(spitze[0] + 4, f.unten - 6); g.closePath();
    g.fillStyle = rgba(farbe, 1);
    g.fill();
    if (zupft) haar(g, spitze[0], spitze[1], spitze[0], f.unten - 6, rgba(z.f.hell, 0.5));
    punkt(g, z, ...spitze, z.greift === 'saite');
  },
  /** Jetzt: die Saite in Zeitlupe, so weit, wie sie wirklich ausschlägt, und die zwei Stellen, an denen man sie hört. */
  jetzt(g, z) {
    const i = z.live.innen, m = z.merke;
    if (!z.live.lebt || !m.lebt || !(i?.huelle >= 0)) return;
    const f = lage(z), s = note(z), kraft = klemme(i.eigen?.[1] || 1, 0.15, 1.25), laut = kraft * i.huelle / Math.max(1e-3, s.rest(1, i.seitS));
    const lagen = gestalten(s, i.seitS, [6, 5, 4, 3, 2, 1, 0].map((k) => (m.phase ?? 0) - 0.13 * k), laut), saiteJetzt = lagen[6];
    lagen.forEach((y, k) => faden(g, f, y, z.f.mess, k === 6 ? 1 : 0.05 + 0.05 * k, k === 6 ? 2.25 : 1.5));
    const weg = FEDER_WEG * (Number.isFinite(i.lfo) ? i.lfo : 0), weit = SPREIZUNG * klemme(z.wert(BREITE) || 0, 0, 1);
    for (const seite of weit > 0.004 ? [-1, 1] : [0]) {
      const x = ABGRIFF + weg + seite * weit, px = f.x0 + f.b * x;
      haar(g, px, f.oben, px, f.unten, rgba(z.f.jetzt, 0.45));
      jetztPunkt(g, z, px, f.mitte - f.hoch * hoeheBei(saiteJetzt, x));
    }
  },
  griffe(z) {
    const f = lage(z), weit = f.b * SPREIZUNG;
    return [
      { kennung: 'saite', ids: [ZUPF, KLINGT], flaeche: true, punkt: { x: f.x0 + f.b * klemme(z.wert(ZUPF), 0, 1), y: f.mitte - f.hoch },
        rechne: (s, dx, dy) => [[ZUPF, s.w[0] + dx / f.b], [KLINGT, z.ausAnteil(KLINGT, s.a[1] - dy / 110)]] },
      { kennung: 'breite', ids: [BREITE], punkt: { x: f.x0 + f.b * ABGRIFF + weit * klemme(z.wert(BREITE), 0, 1), y: f.oben + 8 }, rechne: (s, dx) => [[BREITE, s.w[0] + dx / weit]] },
    ];
  },
  rad: () => HALTEN,
};

// ── Zug ─────────────────────────────────────────────────────────────────────────────────────────────────────────
/** Die Tonachse in Halbtönen über der Note, unten gedehnt: Fünf Halbtöne stehen über der Mitte, zwölf knapp unter dem Rand. */
const HT_UNTEN = -1, HT_OBEN = 15, dehne = (ht) => Math.asinh(ht / 2), staucht = (y) => 2 * Math.sinh(y);
const htY = (ht) => klemme((dehne(ht) - dehne(HT_UNTEN)) / (dehne(HT_OBEN) - dehne(HT_UNTEN)), 0, 1);
const yHt = (y) => staucht(dehne(HT_UNTEN) + y * (dehne(HT_OBEN) - dehne(HT_UNTEN)));
/** Die Zeitachse ist vorn gedehnt: Der Ton fällt in Millisekunden, der Schlag dauert eine halbe Sekunde. */
const zeitX = (z, t) => Math.sqrt(klemme(t / schlagS(z), 0, 1));
/** Der Griff steht auf der Kurve, eine Zeitkonstante nach dem Anriss. */
function zugPunkt(z) { const t = z.wert(ZEIT); return { x: zeitX(z, t) * z.b, y: ort(z).y(htY(note(z).ton(t))) }; }
const zugbild = {
  nimm,
  raster(g, z) {
    waagerecht(g, z, htY(0), z.f.gitter);
    for (const ht of [5, 12]) {
      waagerecht(g, z, htY(ht), z.f.fein);
      if (z.b > 110) schrift(g, z, `+${ht}`, z.b - 3, ort(z).y(htY(ht)) + 9, 'right');
    }
    for (const [i, wort] of [[1, '1/16'], [2, '1/8'], [3]]) {
      const x = Math.sqrt(i / 4);
      senkrecht(g, z, x, wort ? z.f.gitter : z.f.fein);
      if (wort && z.b > 150) schrift(g, z, wort, x * z.b + 3, OBEN + 5);
    }
  },
  kurve(g, z) {
    const n = Math.max(80, Math.round(z.b / 2)), spanne = schlagS(z), hoch = beruehrt(z, SPANNUNG), zeit = beruehrt(z, ZEIT), farbe = hoch || zeit ? z.f.hell : z.f.licht;
    const linie = (kraft) => { const s = note(z, kraft); return Array.from({ length: n + 1 }, (_, i) => ({ x: i / n, y: htY(s.ton(spanne * (i / n) ** 2)) })); };
    if (!z.geist) for (const kraft of [1.27, 0.6]) zug(g, z, linie(kraft), { a: hoch ? 0.75 : 0.45, dick: 1, strich: [2, 3], farbe });
    zug(g, z, linie(1), { farbe, flaeche: 0.12, boden: htY(0), dick: hoch || zeit ? 2 : 1.5 });
    if (z.geist) return;
    const p = zugPunkt(z);
    if (zeit) haar(g, p.x, OBEN, p.x, z.h - UNTEN, rgba(z.f.hell, 0.5));
    punkt(g, z, p.x, p.y, z.greift === 'zug');
  },
  mess(g, z) {
    const o = ort(z), jetzt = performance.now();
    for (const q of z.merke.spur ?? []) {
      if (q.t > schlagS(z)) continue;
      g.fillStyle = rgba(z.f.mess, 0.95 * (1 - (jetzt - q.zeit) / SPUR_MS));
      g.fillRect(zeitX(z, q.t) * z.b - 1.5, o.y(htY(q.ton)) - 1.5, 3, 3);
    }
  },
  jetzt(g, z) {
    const i = z.live.innen, ton = i?.eigen?.[0];
    if (!z.live.lebt || !Number.isFinite(ton)) return;
    jetztPunkt(g, z, klemme(zeitX(z, i.seitS) * z.b, 4, z.b - 4), ort(z).y(htY(ton)));
  },
  griffe: (z) => [{
    kennung: 'zug', ids: [SPANNUNG, ZEIT], flaeche: true, punkt: zugPunkt(z),
    // Der Punkt liegt unter der Spannung, die er stellt: Nach einer Zeitkonstante ist davon knapp die Hälfte übrig.
    rechne(s, dx, dy) {
      const spanne = schlagS(z), jetzt = 0.45 * s.w[0], soll = yHt(htY(jetzt) - dy / (z.h - OBEN - UNTEN));
      return [[SPANNUNG, soll / 0.45], [ZEIT, spanne * klemme(Math.sqrt(s.w[1] / spanne) + dx / z.b, 0, 1) ** 2]];
    },
  }],
};

// ── Feder ───────────────────────────────────────────────────────────────────────────────────────────────────────
/** Links steht die Feder, so breit; daneben läuft die Zeit. */
const STEHT = 24, WINDUNGEN = 4;
const federY = (w) => 0.5 + 0.44 * klemme(w, -1.05, 1.05);
/** Die Feder vom Boden bis zu ihrem Gewicht auf der Höhe `w` (−1 bis 1): Beim Anschlag steht sie gestreckt. */
function stelleFeder(g, z, w, farbe, a) {
  const x = STEHT / 2 - 2, y = ort(z).y(federY(w)) + 3, boden = z.h - UNTEN, n = 2 * WINDUNGEN;
  g.beginPath();
  g.moveTo(x, boden);
  for (let i = 0; i < n; i += 1) g.lineTo(x + (i % 2 ? -5.5 : 5.5), boden + (y - boden) * (i + 0.5) / n);
  g.lineTo(x, y);
  g.strokeStyle = rgba(farbe, a);
  g.lineWidth = 1.25;
  g.lineJoin = 'round';
  g.stroke();
  g.fillStyle = rgba(farbe, a);
  g.fillRect(x - 6, y - 6, 12, 6);
}
const federX = (z, t) => STEHT + (z.b - STEHT) * klemme(t / schlagS(z), 0, 1);
/** Der Griff steht auf der ersten Wiederkehr der Feder. */
function federPunkt(z) { const s = note(z); return { x: klemme(federX(z, s.umlaufS), STEHT, z.b - 5), y: ort(z).y(federY((z.wert(FEDERN) || 0) * feder(1))) }; }
const federbild = {
  nimm,
  raster(g, z) {
    const o = ort(z);
    haar(g, STEHT, o.y(0.5), z.b, o.y(0.5), z.f.gitter);
    for (const [i, wort] of [[1, '1/16'], [2, '1/8'], [3]]) {
      const x = STEHT + (z.b - STEHT) * i / 4;
      haar(g, x, OBEN, x, z.h - UNTEN, i === 3 ? z.f.fein : z.f.gitter);
      if (wort && z.b > 150) schrift(g, z, wort, x + 3, OBEN + 5);
    }
  },
  kurve(g, z) {
    const s = note(z), weit = z.b - STEHT, n = Math.max(160, Math.round(weit)), staerke = beruehrt(z, FEDERN), tempo = beruehrt(z, TEMPO), farbe = staerke || tempo ? z.f.hell : z.f.licht;
    const p = Array.from({ length: n + 1 }, (_, i) => ({ x: (STEHT + weit * i / n) / z.b, y: federY(s.auslenkung(schlagS(z) * i / n)) }));
    if (!z.geist) {
      // Zwischen diesen Linien verklingt sie; nach jedem Umlauf bleibt gut die Hälfte.
      const huelle = (seite) => p.map((q, i) => ({ x: q.x, y: federY(seite * (z.wert(FEDERN) || 0) * feder(0) * 0.55 ** (schlagS(z) * i / n / s.umlaufS)) }));
      for (const seite of [1, -1]) zug(g, z, huelle(seite), { a: staerke ? 0.8 : 0.3, dick: 1, strich: [2, 3], farbe: staerke ? z.f.hell : z.f.licht });
      if (tempo) haar(g, federX(z, s.umlaufS), OBEN, federX(z, s.umlaufS), z.h - UNTEN, rgba(z.f.hell, 0.6));
    }
    zug(g, z, p, { farbe, flaeche: 0.12, boden: 0.5, dick: staerke || tempo ? 2 : 1.5 });
    if (z.geist) return;
    if (!z.merke.lebt) stelleFeder(g, z, z.wert(FEDERN) || 0, farbe, 0.9);
    const q = federPunkt(z);
    punkt(g, z, q.x, q.y, z.greift === 'feder');
  },
  jetzt(g, z) {
    const i = z.live.innen;
    if (!z.live.lebt || !z.merke.lebt || !Number.isFinite(i?.lfo)) return;
    stelleFeder(g, z, i.lfo, z.f.mess, 1);
    const y = ort(z).y(federY(i.lfo));
    haar(g, STEHT / 2 + 5, y, federX(z, i.seitS), y, rgba(z.f.jetzt, 0.4));
    jetztPunkt(g, z, Math.min(federX(z, i.seitS), z.b - 4), y);
  },
  griffe: (z) => [{
    kennung: 'feder', ids: [TEMPO, FEDERN], flaeche: true, punkt: federPunkt(z),
    rechne(s, dx, dy) {
      // Die Stufe, deren Umlauf am nächsten bei der Hand endet.
      const soll = Math.log2(Math.max(0.02, 4 / FEDER_JE_TAKT[Math.round(s.w[0])] + dx / (z.b - STEHT))), weit = (je) => Math.abs(Math.log2(4 / je) - soll);
      return [[TEMPO, FEDER_JE_TAKT.indexOf(FEDER_JE_TAKT.reduce((a, b) => (weit(b) < weit(a) ? b : a)))], [FEDERN, s.w[1] - dy / 60]];
    },
  }],
};

// ── Filter ──────────────────────────────────────────────────────────────────────────────────────────────────────
const grund = bildVon('filter');
/** Diese Note zeigt das Bild im Stand: A1. */
const RUHENOTE = 33;
const filterbild = {
  ...grund, nimm,
  kurve(g, z) {
    if (!z.geist) {
      const ecke = z.wert('filter.baseHz'), federn = z.wert(FEDERN) || 0, hz = 440 * 2 ** (((z.merke.note ?? RUHENOTE) - 69) / 12), heiss = beruehrt(z, DRIVE);
      // Die Teiltöne dahinter: der Grundton steht immer, Drive füllt auf, was an der Zupfstelle fehlt.
      const o = ort(z), boden = z.h - UNTEN, an = heiss || beruehrt(z, ZUPF);
      g.fillStyle = rgba(an ? z.f.hell : z.f.licht, an ? 0.8 : 0.42);
      spektrum(note(z), z.wert, hz, ecke).forEach((db, i) => {
        const y = o.y(dbY(db)), dick = i < 10 ? 2 : 1;
        if (y < boden - 1) g.fillRect(hzZuX((i + 1) * hz) * z.b - dick / 2, y, dick, boden - y);
      });
      // Der zweite Wendepunkt der Feder: So weit schließt sie das Filter.
      if (federn > 0.02) {
        const zu = ecke * 2 ** (FEDER_OKT * federn * feder(0.5)), n = Math.max(90, Math.round(z.b / 3)), hell = beruehrt(z, FEDERN);
        zug(g, z, Array.from({ length: n + 1 }, (_, i) => ({ x: i / n, y: dbY(saitenfilterDb(20 * 1000 ** (i / n), zu, z.wert('filter.resonance'))) })), { a: hell ? 0.9 : 0.32, dick: 1, strich: [2, 3], farbe: hell ? z.f.hell : z.f.licht });
      }
    }
    grund.kurve(g, z);
    vorstufe(g, z, DRIVE);
  },
};

bildAnmelden('saite', saitenbild);
bildAnmelden('saitenzug', zugbild);
bildAnmelden('saitenfeder', federbild);
bildAnmelden('saitenfilter', filterbild);
