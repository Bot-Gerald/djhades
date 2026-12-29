// Die Bilder von Styx: Oben steht die ganze Fahrt in Takten (`geraet-fahrtbild.js`), hier zeigt jede Gruppe ihren
// Anteil daran.
//
//   fahrtweg     wie die Fahrt ihr Ziel erreicht: gerade, zögernd oder eilig, ein Strich je Takt; die Hand schiebt sie
//   fahrtfilter  die Filterkurve am Anfang (gestrichelt) und am Ziel, dazwischen der Weg; beide Enden sind Griffe
//   fahrtpegel   Einsatz, Pegel vom Start zum Ende und die Fahne; gestrichelt eine leise gespielte Note
//   fahrtpuls    das Pulsieren über die ganze Fahrt, vom ersten zum letzten Tempo
//   rauschklang  der Klang links und rechts: Farbe macht ihn rund oder rau, Drive dicht, Breite macht aus einem zwei
//   tonstimmen   die Welle der Tonfahrt und ihre drei Stimmen über der Verstimmung
//   einschlag    Tonfall und Abklingen des Schlags über der Zeit (logarithmisch: 3 ms bis 6 s)
//   aufprall     die ersten vierzig Millisekunden: Körper, Klick und Drive
//   fahne        das Rauschen nach dem Schlag, so laut und so lang, wie es gestellt ist
import { styxKurve } from './geraet-anzeige.js';
import { bildAnmelden, bildVon, bildWerkzeug as W } from './geraet-modulbild.js';
import { fahrtBei, hzZuX, klemme, xZuHz } from './geraet-klangbild.js';

const { OBEN, UNTEN, zug, haar, senkrecht, waagerecht, schrift, punkt, jetztPunkt, beruehrt, rgba, ort } = W;
const glatt = (x) => { const u = klemme(x, 0, 1); return u * u * (3 - 2 * u); };
const frac = (v) => v - Math.floor(v);
/** Sättigung wie `sat` in `styx.rs`. */
const satt = (x) => (x >= 3 ? 1 : x <= -3 ? -1 : x * (27 + x * x) / (27 + 9 * x * x));
const gesaettigt = (x, db, bezug = 1) => { if (db <= 0) return x; const k = 10 ** (db / 20); return satt(k * x) * bezug / satt(k * bezug); };
/** Immer dasselbe Rauschen, damit ein Bild im Stand ruht: `n` Werte −1..1. */
function rauschen(n, saat) {
  let s = saat >>> 0;
  return Float32Array.from({ length: n }, () => { s = (Math.imul(s, 1664525) + 1013904223) >>> 0; return s / 2147483648 - 1; });
}
const MITTE = rauschen(1024, 7), SEITE = rauschen(1024, 91);

const bogenVon = (z) => Boolean(z.r.form) && Math.round(z.wert(z.r.form)) === 1;
/** Wie weit die Fahrt an der Stelle `p` (0..1 ihrer Dauer) ist. */
const lageBei = (z, p) => styxKurve(p, z.wert('styx.curve'), bogenVon(z));
/** Wo der Kopf in der Fahrt steht, 0..1 ihrer Dauer; größer als 1 in der Fahne. `null`: Sie klingt nicht. */
const kopfIn = (z) => (Number.isFinite(z.live.kopf) ? z.live.kopf / Math.max(0.01, z.wert('styx.timeSeconds')) : null);

// ── Fahrt ───────────────────────────────────────────────────────────────────────────────────────────────────────
const wegY = (z, q) => {
  const steigt = z.r.ton ? z.wert(z.r.ton) <= 0 : z.wert('filter.endHz') >= z.wert('filter.startHz');
  return 0.16 + 0.6 * (steigt ? q : 1 - q) + 0.16 * z.wert(z.r.hand) / z.r.hub;
};
const fahrtweg = {
  raster(g, z) {
    // Ein Strich je Takt: Eine längere Fahrt hat mehr davon.
    const takte = z.wert('styx.timeSeconds') / (240 / z.live.bpm), je = takte <= 8 ? 1 : takte <= 16 ? 2 : takte <= 40 ? 4 : 16;
    for (let t = je; t < takte - 0.01; t += je) senkrecht(g, z, t / takte, z.f.gitter);
    waagerecht(g, z, 0.03, z.f.gitter);
  },
  kurve(g, z) {
    const hand = z.wert(z.r.hand), n = 80, p = (weg) => Array.from({ length: n + 1 }, (_, i) => ({ x: i / n, y: wegY(z, lageBei(z, i / n)) - weg }));
    const schub = 0.16 * hand / z.r.hub, an = beruehrt(z, 'styx.curve', 'styx.timeSeconds', z.r.form), anHand = beruehrt(z, z.r.hand);
    if (Math.abs(schub) > 0.003 && !z.geist) zug(g, z, p(schub), { a: anHand ? 0.9 : 0.4, dick: 1, strich: [3, 3] });
    zug(g, z, p(0), { flaeche: 0.1, farbe: an || anHand ? z.f.hell : z.f.licht, dick: an || anHand ? 2 : 1.5 });
    if (z.geist) return;
    const o = ort(z);
    punkt(g, z, o.x(0.5), o.y(wegY(z, lageBei(z, 0.5))), z.greift === 'kurve');
  },
  jetzt(g, z) {
    const p = kopfIn(z);
    if (p === null || p > 1) return;
    const o = ort(z);
    jetztPunkt(g, z, o.x(p), o.y(wegY(z, lageBei(z, p))));
  },
  griffe: (z) => [{
    kennung: 'kurve', ids: ['styx.curve'], flaeche: true, punkt: { x: 0.5 * z.b, y: ort(z).y(wegY(z, lageBei(z, 0.5))) },
    rechne: (s, dx, dy) => [['styx.curve', s.w[0] + (wegY(z, 1) >= wegY(z, 0) || bogenVon(z) ? 1 : -1) * dy / (0.6 * z.h)]],
  }],
  rad: (z) => z.r.hand,
};

// ── Filter von und bis ──────────────────────────────────────────────────────────────────────────────────────────
const DB_OBEN = 18, DB_UNTEN = -48;
const dbY = (db) => klemme((db - DB_UNTEN) / (DB_OBEN - DB_UNTEN), 0, 1);
/** Güteausgleich je Filterart bei mittlerer Farbe (`AUSGLEICH` in `styx.rs`). */
const AUSGLEICH = Object.freeze([1, 1.12, 0.5]);
/** Der Gang des Zustandsvariablenfilters mit `Q = 0,5 · 24^Resonanz`, dahinter der Tiefenschnitt (`pole` mal 6 dB). */
export function fahrtFilterDb(hz, ecke, { art = 0, reso = 0, tief = 20, pole = 3 }) {
  const w = hz / ecke, q = 0.5 * 24 ** klemme(reso, 0, 1), nenner = Math.hypot(1 - w * w, w / q), t = hz / tief;
  const h = (art === 1 ? w : art === 2 ? w * w : 1) / nenner;
  return 20 * Math.log10(Math.max(h * (0.8409 / Math.sqrt(q)) ** AUSGLEICH[art] * (t / Math.hypot(1, t)) ** pole, 1e-9));
}
const filterWerte = (z) => ({ art: z.r.art ? Math.round(z.wert(z.r.art)) : 0, reso: z.wert(z.r.reso), tief: z.wert(z.r.tief), pole: z.r.pole ?? 3 });
const eckpunkt = (z, id) => { const hz = z.wert(id), w = filterWerte(z); return { x: klemme(hzZuX(hz) * z.b, 5, z.b - 5), y: ort(z).y(dbY(fahrtFilterDb(hz, hz, w))) }; };
const fahrtfilter = {
  raster(g, z) {
    for (const [hz, wort] of [[50], [100, '100'], [200], [500], [1000, '1k'], [2000], [5000], [10000, '10k']]) {
      senkrecht(g, z, hzZuX(hz), wort ? z.f.gitter : z.f.fein);
      if (wort && z.b > 150) schrift(g, z, wort, hzZuX(hz) * z.b + 3, OBEN + 5);
    }
    waagerecht(g, z, dbY(0), z.f.fein);
  },
  kurve(g, z) {
    const { wert, r } = z, w = filterWerte(z), n = Math.max(80, Math.min(220, Math.round(z.b / 2)));
    const kurve = (ecke) => Array.from({ length: n + 1 }, (_, i) => ({ x: i / n, y: dbY(fahrtFilterDb(xZuHz(i / n), ecke, w)) }));
    const von = wert(r.von), bis = wert(r.bis), anVon = beruehrt(z, r.von), anBis = beruehrt(z, r.bis), beide = beruehrt(z, r.reso, r.tief, r.art);
    zug(g, z, kurve(von), { a: anVon || beide ? 1 : 0.5, dick: anVon ? 1.75 : 1, strich: [4, 3], farbe: anVon || beide ? z.f.hell : z.f.licht });
    zug(g, z, kurve(bis), { flaeche: 0.1, farbe: anBis || beide ? z.f.hell : z.f.licht, dick: anBis || beide ? 1.75 : 1.5 });
    if (z.geist) return;
    // Eine Oktave höher gespielt: So weit folgt das Ziel dem Ton.
    if (r.folge && beruehrt(z, r.folge) && wert(r.folge) > 0.01) zug(g, z, kurve(bis * 2 ** wert(r.folge)), { a: 0.9, dick: 1, strich: [2, 3], farbe: z.f.hell });
    // Der Weg vom Anfang zum Ziel als Pfeil.
    const y = ort(z).y(dbY(-30)), x0 = hzZuX(von) * z.b, x1 = hzZuX(bis) * z.b;
    if (Math.abs(x1 - x0) > 12) {
      const richtung = x1 > x0 ? 1 : -1, farbe = rgba(z.f.mess, anVon || anBis ? 1 : 0.55);
      haar(g, x0, y, x1, y, farbe);
      g.beginPath();
      g.moveTo(x1, y); g.lineTo(x1 - 5 * richtung, y - 3); g.lineTo(x1 - 5 * richtung, y + 3); g.closePath();
      g.fillStyle = farbe;
      g.fill();
    }
    for (const [id, kennung] of [[r.von, 'von'], [r.bis, 'bis']]) { const p = eckpunkt(z, id); punkt(g, z, p.x, p.y, z.greift === kennung); }
  },
  mess(g, z) { bildVon('filter').mess(g, z); },
  jetzt(g, z) {
    if (kopfIn(z) === null) return;
    const hz = fahrtBei(z.r.klangart, z.wert, z.live.kopf).hz * 2 ** (z.r.hand ? z.wert(z.r.hand) : 0), x = klemme(hzZuX(hz), 0, 1) * z.b;
    haar(g, x, OBEN, x, z.h - UNTEN, rgba(z.f.jetzt, 0.9));
  },
  griffe: (z) => [[z.r.von, 'von'], [z.r.bis, 'bis']].map(([id, kennung]) => ({
    kennung, ids: [id, z.r.reso], punkt: eckpunkt(z, id), flaeche: true,
    rechne: (s, dx, dy) => [[id, xZuHz(hzZuX(s.w[0]) + dx / z.b)], [z.r.reso, s.w[1] - dy / 110]],
  })),
  rad: (z) => z.r.reso,
};

// ── Pegel ───────────────────────────────────────────────────────────────────────────────────────────────────────
/** Bis hierher reicht die Fahrt, dahinter die Fahne (Anteile der Breite). */
const FAHRT_ENDE = 0.66, EINSATZ_WEIT = 0.26, FAHNE_WEIT = 0.31;
const pegelHoch = (db) => 0.03 + 0.92 * klemme((db + 60) / 60, 0, 1);
/** Der Pegelverlauf als Punkte 0..1; `leiser` in dB. */
function pegelZug(z, leiser = 0) {
  const { wert, r } = z, d0 = wert(r.start), d1 = wert(r.ende), xa = 0.004 + EINSATZ_WEIT * z.anteil(r.einsatz), p = [], n = 90;
  let db = -60;
  for (let i = 0; i <= n; i += 1) {
    const x = FAHRT_ENDE * i / n, s = glatt(x / xa);
    db = d0 + (d1 - d0) * lageBei(z, i / n) + leiser + (s < 1 ? 20 * Math.log10(Math.max(s, 1e-4)) : 0);
    p.push({ x, y: pegelHoch(db) });
  }
  // Die Fahne fällt gleichmäßig um 60 dB.
  const lang = 0.01 + FAHNE_WEIT * z.anteil(r.fahne);
  p.push({ x: FAHRT_ENDE + lang * klemme((db + 60) / 60, 0, 1), y: 0.03 });
  return { p, xa, lang, ende: db };
}
const fahrtpegel = {
  raster(g, z) {
    for (const db of [0, -20, -40]) waagerecht(g, z, pegelHoch(db), z.f.fein);
    waagerecht(g, z, 0.03, z.f.gitter);
    senkrecht(g, z, FAHRT_ENDE, z.f.gitter);
  },
  kurve(g, z) {
    const { wert, r } = z, k = pegelZug(z), an = (...ids) => beruehrt(z, ...ids);
    const leiser = -24 * (1 - 60 / 127) * wert(r.anschlag);
    if (leiser < -0.3 && !z.geist) zug(g, z, pegelZug(z, leiser).p, { a: an(r.anschlag) ? 1 : 0.34, dick: 1, strich: [2, 3], farbe: an(r.anschlag) ? z.f.hell : z.f.mess });
    zug(g, z, k.p, { flaeche: 0.1 });
    if (z.geist) return;
    const fahrt = k.p.slice(0, -1), fahne = k.p.slice(-2);
    if (an(r.start, r.ende)) zug(g, z, fahrt, { farbe: z.f.hell, dick: 2.25 });
    if (an(r.einsatz)) zug(g, z, fahrt.filter((q) => q.x <= k.xa + 0.02), { farbe: z.f.hell, dick: 2.25 });
    if (an(r.fahne)) zug(g, z, fahne, { farbe: z.f.hell, dick: 2.25 });
    // In der Fahne schließt sich das Filter: je dunkler, desto steiler fällt die zweite Linie.
    const zu = wert(r.dunkel) / 6;
    if (zu > 0.01) zug(g, z, [{ x: FAHRT_ENDE, y: 0.95 }, { x: FAHRT_ENDE + k.lang, y: 0.95 - 0.86 * zu }], { a: an(r.dunkel) ? 1 : 0.5, dick: an(r.dunkel) ? 2 : 1, farbe: an(r.dunkel) ? z.f.hell : z.f.mess });
    const o = ort(z);
    for (const q of pegelGriffe(z)) punkt(g, z, o.x(q.x), o.y(q.y), z.greift === q.kennung);
  },
  jetzt(g, z) {
    const kopf = kopfIn(z);
    if (kopf === null) return;
    const k = pegelZug(z), o = ort(z), nach = (z.live.kopf - z.wert('styx.timeSeconds')) / Math.max(0.02, z.wert(z.r.fahne));
    if (kopf <= 1) { const i = Math.round(kopf * 90); jetztPunkt(g, z, o.x(FAHRT_ENDE * kopf), o.y(k.p[i].y)); return; }
    const db = k.ende - 60 * nach;
    if (db > -60) jetztPunkt(g, z, o.x(FAHRT_ENDE + k.lang * nach), o.y(pegelHoch(db)));
  },
  griffe(z) {
    const r = z.r, o = ort(z), hoch = z.h - OBEN - UNTEN, db = (dy) => -dy / (0.92 * hoch) * 60;
    const weg = {
      start: { ids: [r.einsatz, r.start], rechne: (s, dx, dy) => [[r.einsatz, z.ausAnteil(r.einsatz, s.a[0] + dx / (EINSATZ_WEIT * z.b))], [r.start, s.w[1] + db(dy)]] },
      ende: { ids: [r.ende], rechne: (s, dx, dy) => [[r.ende, s.w[0] + db(dy)]] },
      fahne: { ids: [r.fahne], rechne: (s, dx) => [[r.fahne, z.ausAnteil(r.fahne, s.a[0] + dx / (FAHNE_WEIT * z.b))]] },
    };
    return pegelGriffe(z).map((q) => ({ kennung: q.kennung, punkt: { x: o.x(q.x), y: o.y(q.y) }, ...weg[q.kennung] }));
  },
};
function pegelGriffe(z) {
  const { p, xa } = pegelZug(z), i = Math.min(90, Math.ceil(xa / FAHRT_ENDE * 90));
  return [{ kennung: 'start', ...p[i] }, { kennung: 'ende', ...p[90] }, { kennung: 'fahne', ...p[91] }];
}

// ── Puls ────────────────────────────────────────────────────────────────────────────────────────────────────────
/** Dichter als so viele Pixel je Puls wird nicht gezeichnet; das Verhältnis der Tempi bleibt. */
const PULS_PX = 6;
/** Die Pulsrate an der Stelle `q` der Fahrt: im Takt in Verdopplungen (`rate_im_raster`), sonst gleitend. */
export function pulsRate(r0, r1, q, imTakt) {
  if (!imTakt) return r0 + (r1 - r0) * q;
  const steigt = r1 >= r0, weiter = (r) => (steigt ? r * 1.001 < r1 : r > r1 * 1.001);
  let stufen = 1;
  for (let r = r0; stufen < 7 && weiter(r); r *= steigt ? 2 : 0.5) stufen += 1;
  const r = r0 * (steigt ? 2 : 0.5) ** Math.floor(Math.min(klemme(q, 0, 1) * stufen, stufen - 1));
  return weiter(r) ? r : r1;
}
const fahrtpuls = {
  raster(g, z) { waagerecht(g, z, 0.03, z.f.gitter); waagerecht(g, z, 0.95, z.f.fein); for (const x of [0.25, 0.5, 0.75]) senkrecht(g, z, x, z.f.fein); },
  kurve(g, z) {
    const { wert, r } = z, tiefe = wert(r.tiefe), r0 = wert(r.von), r1 = wert(r.bis), dauer = wert('styx.timeSeconds');
    const takt = Math.round(wert(r.taktVon)) > 0 && Math.round(wert(r.taktBis)) > 0, n = Math.max(240, Math.round(z.b * 2));
    let zahl = 0;
    for (let i = 0; i < n; i += 1) zahl += pulsRate(r0, r1, lageBei(z, i / n), takt) * dauer / n;
    const dicht = Math.min(1, z.b / PULS_PX / Math.max(1, zahl)), p = [];
    let phi = 0;
    for (let i = 0; i <= n; i += 1) {
      const u = frac(phi), q = u * (1 - u);
      p.push({ x: i / n, y: 0.03 + 0.92 * (1 - tiefe * (1 - 16 * q * q)) });
      phi += pulsRate(r0, r1, lageBei(z, i / n), takt) * dauer / n * dicht;
    }
    const aus = tiefe < 0.004, an = beruehrt(z, r.tiefe), vorn = beruehrt(z, r.von, r.taktVon), hinten = beruehrt(z, r.bis, r.taktBis);
    zug(g, z, p, { a: aus ? 0.45 : 1, flaeche: aus ? 0.04 : 0.12, farbe: an ? z.f.hell : z.f.licht, dick: an ? 1.75 : 1.25 });
    if (vorn) zug(g, z, p.slice(0, Math.round(n * 0.4)), { farbe: z.f.hell, dick: 1.75 });
    if (hinten) zug(g, z, p.slice(Math.round(n * 0.6)), { farbe: z.f.hell, dick: 1.75 });
  },
  jetzt(g, z) { const p = kopfIn(z); if (p !== null && p <= 1) haar(g, p * z.b, OBEN, p * z.b, z.h - UNTEN, rgba(z.f.jetzt, 0.9)); },
  griffe: (z) => [{ kennung: 'puls', ids: [z.r.tiefe], flaeche: true, punkt: { x: 0.5 * z.b, y: null }, rechne: (s, dx, dy) => [[z.r.tiefe, s.w[0] - dy / 70]] }],
};

// ── Klang links und rechts ──────────────────────────────────────────────────────────────────────────────────────
/** Rauschen in der Farbe `c` (0 weiß, 1 rosa) an der Stelle `i`; `h`: zwei Gedächtnisse. */
function gefaerbt(x, c, h) {
  h[0] += 0.07 * (x - h[0]);
  h[1] += 0.3 * (x - h[1]);
  return (1 - c) * 0.75 * x + c * (2.1 * h[0] + 0.55 * h[1]);
}
/** Links und rechts stehen in einer eigenen schmalen Spalte vor der Kurve, wenn das Bild breit genug ist. */
const seitenspalte = (z) => (z.b > 110 ? 14 / z.b : 0);
const rauschklang = {
  raster(g, z) {
    waagerecht(g, z, 0.5, z.f.gitter);
    for (const [y, wort] of [[0.75, 'L'], [0.25, 'R']]) { waagerecht(g, z, y, z.f.fein); if (seitenspalte(z)) schrift(g, z, wort, 4, ort(z).y(y) + 3.5); }
  },
  kurve(g, z) {
    const { wert, r } = z, c = r.farbe ? wert(r.farbe) : 0, db = r.drive ? wert(r.drive) : 0, w = wert(r.breite), n = Math.min(1000, Math.max(120, Math.round(z.b)));
    const hm = [0, 0], hs = [0, 0], links = [], rechts = [], hoch = 0.22, vorn = seitenspalte(z);
    for (let i = 0; i <= n; i += 1) {
      let m, s;
      if (r.welle) {
        // Die Tonfahrt: Mitte und zwei verstimmte Stimmen, eine links, eine rechts.
        const form = wert(r.welle), ton = (ph) => { const u = frac(ph); return (1 - form) * Math.sin(2 * Math.PI * u) + form * (1 - 2 * u); };
        const u = 5 * i / n + 0.0001, cent = wert(r.cent) / 60, a = ton(u * (1 + 0.05 * cent)), b = ton(u * (1 - 0.05 * cent)), viel = wert(r.stimmen), norm = 1 / (1 + viel);
        m = norm * (ton(u) + 0.5 * viel * (a + b));
        s = norm * 0.5 * viel * (a - b);
      } else { m = gefaerbt(MITTE[i % 1024], c, hm); s = gefaerbt(SEITE[i % 1024], c, hs); }
      const auf = (x) => klemme(gesaettigt(klemme(x, -1, 1), db, r.welle ? 1 : 0.35), -1, 1);
      const x = vorn + (1 - vorn) * i / n;
      links.push({ x, y: 0.75 + hoch * auf(m + w * s) });
      rechts.push({ x, y: 0.25 + hoch * auf(m - w * s) });
    }
    const an = beruehrt(z, r.farbe, r.drive, r.breite);
    for (const [p, y] of [[links, 0.75], [rechts, 0.25]]) zug(g, z, p, { farbe: an ? z.f.hell : z.f.licht, dick: 1, flaeche: 0.14, boden: y });
  },
};

// ── Stimmen der Tonfahrt ────────────────────────────────────────────────────────────────────────────────────────
const tonstimmen = {
  raster(g, z) { senkrecht(g, z, 0.5, z.f.gitter); haar(g, 0, ort(z).y(0.5), z.b / 2, ort(z).y(0.5), z.f.fein); haar(g, z.b / 2, ort(z).y(0.03), z.b, ort(z).y(0.03), z.f.gitter); },
  kurve(g, z) {
    const { wert, r } = z, form = wert(r.welle), n = 120, p = [];
    for (let i = 0; i <= n; i += 1) {
      const u = frac(2 * i / n + 0.0001), v = (1 - form) * Math.sin(2 * Math.PI * u) + form * (1 - 2 * u);
      p.push({ x: 0.03 + 0.44 * i / n, y: 0.5 + 0.4 * v });
    }
    zug(g, z, p, { farbe: beruehrt(z, r.welle) ? z.f.hell : z.f.licht, flaeche: 0.1, boden: 0.5 });
    const o = ort(z), viel = wert(r.stimmen), weit = 0.21 * wert(r.cent) / 60, an = beruehrt(z, r.stimmen, r.cent);
    for (const [x, h] of [[0.75 - weit, viel], [0.75, 1], [0.75 + weit, viel]]) {
      const hell = an && x !== 0.75, y = o.y(0.03 + 0.86 * h);
      if (h < 0.01) continue;
      haar(g, o.x(x), y, o.x(x), o.y(0.03), rgba(hell ? z.f.hell : z.f.licht, z.geist ? 0.34 : 1));
      if (z.geist) continue;
      g.beginPath(); g.arc(o.x(x), y, hell ? 3 : 2.25, 0, 2 * Math.PI); g.fillStyle = rgba(hell ? z.f.hell : z.f.licht, 1); g.fill();
    }
  },
  griffe: (z) => [
    { kennung: 'welle', ids: [z.r.welle], flaeche: true, breite: z.b / 2, punkt: { x: 0.25 * z.b, y: null }, rechne: (s, dx, dy) => [[z.r.welle, s.w[0] - dy / 80]] },
    { kennung: 'stimmen', ids: [z.r.cent, z.r.stimmen], flaeche: true, breite: z.b / 2, punkt: { x: 0.75 * z.b, y: null },
      rechne: (s, dx, dy) => [[z.r.cent, s.w[0] + 60 * dx / (0.21 * z.b) * (s.x >= 0.75 * z.b ? 1 : -1)], [z.r.stimmen, s.w[1] - dy / 80]] },
  ],
};

// ── Einschlag ───────────────────────────────────────────────────────────────────────────────────────────────────
const LOG_VON = Math.log(0.003), LOG_BIS = Math.log(6);
const zeitX = (t) => klemme((Math.log(Math.max(t, 1e-4)) - LOG_VON) / (LOG_BIS - LOG_VON), 0, 1);
const xZeit = (x) => Math.exp(LOG_VON + klemme(x, 0, 1) * (LOG_BIS - LOG_VON));
const schlagHoch = (z, t) => 0.03 + 0.9 * z.wert(z.r.pegel) * 10 ** (-3 * t / z.wert(z.r.ausklang));
const tonHoch = (z, t) => 0.05 + 0.88 * z.wert(z.r.fall) / 48 * Math.exp(-t / z.wert(z.r.fallzeit));
const einschlag = {
  raster(g, z) {
    waagerecht(g, z, 0.03, z.f.gitter);
    for (const [t, wort] of [[0.01, '10 ms'], [0.1, '100 ms'], [1, '1 s']]) { senkrecht(g, z, zeitX(t), z.f.gitter); if (z.b > 170) schrift(g, z, wort, zeitX(t) * z.b + 3, OBEN + 5); }
  },
  kurve(g, z) {
    const { r } = z, n = 110, p = (f) => Array.from({ length: n + 1 }, (_, i) => ({ x: i / n, y: f(z, xZeit(i / n)) }));
    const laut = beruehrt(z, r.pegel, r.ausklang), ton = beruehrt(z, r.fall, r.fallzeit);
    zug(g, z, p(schlagHoch), { a: laut ? 1 : 0.6, dick: laut ? 2 : 1, flaeche: 0.12, farbe: laut ? z.f.hell : z.f.licht });
    zug(g, z, p(tonHoch), { farbe: ton ? z.f.hell : z.f.licht, dick: ton ? 2 : 1.5 });
    if (z.geist) return;
    for (const q of this.griffe(z)) punkt(g, z, q.punkt.x, q.punkt.y, z.greift === q.kennung);
  },
  jetzt(g, z) {
    const t = z.live.kopf;
    if (!Number.isFinite(t) || t > 2 * z.wert(z.r.ausklang)) return;
    const o = ort(z), x = o.x(zeitX(t));
    haar(g, x, OBEN, x, z.h - UNTEN, rgba(z.f.jetzt, 0.45));
    jetztPunkt(g, z, x, o.y(schlagHoch(z, t)));
  },
  griffe(z) {
    const { r } = z, o = ort(z), hoch = z.h - OBEN - UNTEN, tau = z.wert(r.fallzeit), halb = 0.1 * z.wert(r.ausklang);
    return [
      { kennung: 'ton', ids: [r.fallzeit, r.fall], punkt: { x: o.x(zeitX(tau)), y: o.y(tonHoch(z, tau)) },
        rechne: (s, dx, dy) => [[r.fallzeit, xZeit(zeitX(s.w[0]) + dx / z.b)], [r.fall, s.w[1] - dy / (0.88 * hoch) * 48 * Math.E]] },
      { kennung: 'schlag', ids: [r.ausklang, r.pegel], punkt: { x: o.x(zeitX(halb)), y: o.y(schlagHoch(z, halb)) },
        rechne: (s, dx, dy) => [[r.ausklang, 10 * xZeit(zeitX(0.1 * s.w[0]) + dx / z.b)], [r.pegel, s.w[1] - dy / (0.45 * hoch)]] },
    ];
  },
};

/** So lang zeigt der Aufprall. */
const AUFPRALL_S = 0.04;
const aufprall = {
  raster(g, z) {
    waagerecht(g, z, 0.5, z.f.gitter);
    for (const t of [0.01, 0.02, 0.03]) { senkrecht(g, z, t / AUFPRALL_S, z.f.fein); if (z.b > 170) schrift(g, z, `${Math.round(t * 1000)} ms`, t / AUFPRALL_S * z.b + 3, OBEN + 5); }
  },
  kurve(g, z) {
    const { wert, r } = z, n = Math.max(200, Math.round(z.b * 1.5)), dt = AUFPRALL_S / n, body = wert(r.koerper), klick = wert(r.klick), db = wert(r.drive);
    const fall = wert(r.fall) / 12, tau = wert(r.fallzeit), pegel = wert(r.pegel), welle = (gv) => {
      const p = [];
      let phi = 0, tief = 0;
      for (let i = 0; i <= n; i += 1) {
        const t = i * dt, e = pegel * gv * 10 ** (-3 * t / wert(r.ausklang)) * glatt(t / 0.001);
        const roh = e * (Math.sin(2 * Math.PI * phi) + body * e * e * Math.sin(4 * Math.PI * phi));
        // Der Klick: Rauschen über 1 kHz, in zwölf Millisekunden weg.
        const w = MITTE[(i * 3) % 1024];
        tief += 0.35 * (w - tief);
        p.push({ x: i / n, y: klemme(0.5 + 0.42 * (0.72 * gesaettigt(roh, db) + 0.62 * klick * gv * (w - tief) * 10 ** (-3 * t / 0.012)), 0.02, 0.98) });
        phi += 55 * 2 ** (fall * Math.exp(-t / tau)) * dt;
      }
      return p;
    };
    const leise = 10 ** (-24 * (1 - 60 / 127) * wert(r.anschlag) / 20), an = beruehrt(z, r.koerper, r.klick, r.drive);
    zug(g, z, welle(1), { farbe: an ? z.f.hell : z.f.licht, flaeche: 0.1, boden: 0.5 });
    if (!z.geist && leise < 0.97) zug(g, z, welle(leise), { a: beruehrt(z, r.anschlag) ? 1 : 0.4, dick: 1, farbe: beruehrt(z, r.anschlag) ? z.f.hell : z.f.mess });
  },
};

// ── Fahne ───────────────────────────────────────────────────────────────────────────────────────────────────────
const fahne = {
  raster(g, z) { waagerecht(g, z, 0.5, z.f.gitter); for (const x of [0.25, 0.5, 0.75]) senkrecht(g, z, x, z.f.fein); },
  kurve(g, z) {
    const { wert, r } = z, xa = 0.004 + 0.2 * z.anteil(r.einsatz), lang = 0.12 + 0.86 * z.anteil(r.lang), laut = wert(r.rauschen);
    const huelle = (x) => laut * glatt(x / xa) * 10 ** (-1.7 * x / lang) * (x <= lang ? 1 : Math.max(0, 1 - (x - lang) / 0.05));
    const an = beruehrt(z, r.rauschen, r.lang), rand = [1, -1].map((s) => Array.from({ length: 101 }, (_, i) => ({ x: i / 100, y: 0.5 + s * 0.45 * huelle(i / 100) })));
    if (z.geist) { for (const p of rand) zug(g, z, p); return; }
    // Das Rauschen als feine Stäbe unter der Hülle: hell und dicht bei weißer, ruhig bei dunkler Farbe.
    const o = ort(z), h = [0, 0], c = wert(r.farbe);
    for (let x = 0.75; x < z.b; x += 1.5) {
      const v = Math.min(1, Math.abs(gefaerbt(MITTE[Math.round(x * 2) % 1024], c, h)) * 1.15 + 0.08) * huelle(x / z.b);
      if (v > 0.004) haar(g, x, o.y(0.5 + 0.45 * v), x, o.y(0.5 - 0.45 * v), rgba(beruehrt(z, r.farbe) ? z.f.hell : z.f.licht, 0.62));
    }
    for (const p of rand) zug(g, z, p, { a: an ? 1 : 0.6, dick: an ? 1.75 : 1, farbe: an ? z.f.hell : z.f.licht });
    if (beruehrt(z, r.einsatz)) for (const p of rand) zug(g, z, p.filter((q) => q.x <= xa + 0.03), { farbe: z.f.hell, dick: 2.25 });
    // Der Weg des Filters darin, mit seiner Kurve.
    const faellt = wert('filter.endHz') < wert('filter.startHz'), weg = Array.from({ length: 41 }, (_, i) => { const q = styxKurve(i / 40, wert('styx.curve')); return { x: lang * i / 40, y: 0.08 + 0.84 * (faellt ? 1 - q : q) }; });
    zug(g, z, weg, { a: beruehrt(z, 'styx.curve') ? 1 : 0.7, dick: beruehrt(z, 'styx.curve') ? 2 : 1, farbe: beruehrt(z, 'styx.curve') ? z.f.hell : z.f.mess, strich: [4, 3] });
  },
  jetzt(g, z) {
    const p = kopfIn(z);
    if (p !== null && p <= 1.15) { const x = (0.12 + 0.86 * z.anteil(z.r.lang)) * p * z.b; haar(g, x, OBEN, x, z.h - UNTEN, rgba(z.f.jetzt, 0.9)); }
  },
  griffe: (z) => [{ kennung: 'fahne', ids: [z.r.lang, z.r.rauschen], flaeche: true, punkt: { x: 0.5 * z.b, y: null },
    rechne: (s, dx, dy) => [[z.r.lang, z.ausAnteil(z.r.lang, s.a[0] + dx / (0.86 * z.b))], [z.r.rauschen, s.w[1] - dy / 80]] }],
};

for (const [kennung, bild] of Object.entries({ fahrtweg, fahrtfilter, fahrtpegel, fahrtpuls, rauschklang, tonstimmen, einschlag, aufprall, fahne })) bildAnmelden(kennung, bild);
