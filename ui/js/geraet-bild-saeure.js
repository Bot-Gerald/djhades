// Das Zeitbild des Säurebasses: ein ganzer Takt aus den Noten, die wirklich klingen.
//
//   oben    der gespielte Ton als untere Linie, darüber die Ecke des Filters; dazwischen, was hindurchgeht. Betonte Noten tragen das
//           Akzentzeichen, gebundene gleiten.
//   unten   wie laut der Verstärker jede Note macht.
import { charonBei, klemme, tonfolgeOkt } from './geraet-klangbild.js';
import { TAKT, laufWerkzeug as L } from './geraet-bild-lauf.js';
import { bildAnmelden, bildWerkzeug as W } from './geraet-modulbild.js';

const { OBEN, UNTEN, satt, haar, schrift, rgba, beruehrt } = W;
const log2 = Math.log2;

// ── Charon, Note für Note ───────────────────────────────────────────────────────────────────────────────────────

/** Ab diesem Anschlag ist eine Note betont (`AKZENT_AB` in `katalog.rs`). */
const AKZENT_AB = 120;
/** Zeitkonstanten aus `charon.rs`, in Sekunden: die schnelle Akzentstufe, der Sog (kurz; Treppe laden und entladen), das Loslassen. */
const FAST_S = 0.001, SOG_S = 0.024, TREPPE_S = [0.147, 0.15], ZU_S = 0.012;
/** Kürzer steigt kein Anschlag; ab dreißig Sekunden hält der Ton; darunter ist der Verstärker still. */
const RAMPE_S = 0.002, HAELT_S = 30, STILL = 1e-6;
/** So viele Noten vor dem Takt rechnen mit: Der Sog lädt sich über mehrere auf. */
const VORLAUF = 8;

/**
 * Was Charon zwischen `von` und `von + spanne` (Ticks im Muster) aus diesen Noten macht.
 * @param {(id: string) => number} w Reglerwerte
 * @param {{ an, aus, ton, kraft }[]} noten der Reihe nach, auch die davor
 * @returns {{ n, ecke, ton, pegel, laut, eckeWeit, tonWeit: Float32Array, note: (object|null)[], gebunden: Set<object> }} je Stelle
 * Filterecke und Ton als Zweierlogarithmus der Hertz, der Verstärker (0 bis 1), der Pegel samt Akzent und die Note, die klingt
 */
export function charonLauf(w, noten, { von, spanne, bpm, stellen = 0 }) {
  const jeS = bpm * 16, n = stellen || 400, reihe = () => new Float32Array(n + 1);
  const l = { n, ecke: reihe(), ton: reihe(), pegel: reihe(), laut: reihe(), eckeWeit: reihe(), tonWeit: reihe(), note: new Array(n + 1).fill(null), gebunden: new Set() };
  const menge = w('acid.accentAmount') || 0, abklingen = Math.max(1e-4, w('acid.decaySeconds')), akzentzeit = Math.max(1e-4, w('acid.accentDecaySeconds'));
  const anstieg = Math.max(RAMPE_S, w('acid.attackSeconds') || 0), offen = w('acid.ampDecaySeconds'), gleiten = Math.max(1e-4, w('acid.slideTauSeconds') || 0);
  const r = klemme(w('filter.resonance') || 0, 0, 1), [laedt, leert] = Math.round(w('acid.sweepSpeed') || 0) === 1 ? TREPPE_S : [SOG_S, SOG_S];
  const hoert = klemme(w('acid.velocity') || 0, 0, 1), stimmung = w('acid.tuneSemitones') || 0;
  let e = 0, v = 0, fast = 0, sog = 0, p = 0, ziel = 0, rampe = 0, gate = false, betont = false, laut = 1, dunkel = 1, note = null;
  let naechste = 0;
  while (naechste < noten.length && noten[naechste].an <= von) naechste += 1;
  naechste = Math.max(0, naechste - VORLAUF);
  let t = noten[naechste] ? Math.min(von, noten[naechste].an) : von;
  const weiter = (dauer) => {
    // In kurzen Stücken: Wer lädt und wer entlädt, kann mitten in einem Ton wechseln.
    for (let dt = dauer; dt > 1e-9;) {
      const s = Math.min(dt, 0.004, rampe || Infinity), tau = gate && betont ? akzentzeit : abklingen, schub = gate && betont ? menge * e : 0, faellt = Math.exp(-s / tau);
      /** Ein Glätter mit der Zeit `k`, der dem abklingenden Schub folgt. */
      const folgt = (y, k) => { const q = Math.exp(-s / k); return y * q + schub * (Math.abs(tau - k) < 1e-6 ? s / k * q : tau / (tau - k) * (faellt - q)); };
      fast = folgt(fast, FAST_S);
      sog = folgt(sog, schub > sog ? laedt : leert);
      e *= faellt;
      if (rampe) { v += (1 - v) * s / rampe; rampe = rampe - s > 1e-9 ? rampe - s : 0; } else if (!gate) v *= Math.exp(-s / ZU_S); else if (offen < HAELT_S) v *= Math.exp(-s / Math.max(1e-4, offen));
      if (v < STILL) v = 0;
      p = ziel + (p - ziel) * Math.exp(-s / gleiten);
      dt -= s;
    }
  };
  const schlage = (k) => {
    const bindet = gate && note.aus > k.an, kraft = Math.min(k.kraft / 100, 1);
    // Nach der Stille beginnt eine neue Stimme, ohne Rest vom Akzent davor.
    if (!bindet && v === 0) fast = sog = 0;
    [ziel, betont, gate, note] = [k.ton, k.kraft >= AKZENT_AB, true, k];
    [laut, dunkel] = [kraft ** (1.4 * hoert), 1 - 0.5 * hoert * (1 - kraft)];
    if (bindet) l.gebunden.add(k);
    else [p, e, rampe] = [k.ton, 1, anstieg];
  };
  for (let i = 0; i <= n; i += 1) {
    const hier = von + spanne * i / n;
    // Alle Anschläge und Enden bis hierher, jedes an seiner Stelle.
    for (;;) {
      const k = noten[naechste], ende = gate ? note.aus : Infinity, ziel1 = Math.min(hier, k ? k.an : Infinity, ende);
      if (ziel1 > t) { weiter((ziel1 - t) / jeS); t = ziel1; }
      if (k && k.an <= hier && k.an <= ende) { schlage(k); naechste += 1; } else if (ende <= hier) { gate = false; rampe = 0; } else break;
    }
    const ton = p + stimmung;
    l.pegel[i] = v * laut;
    l.laut[i] = v * laut * (1 + 0.55 * fast + 0.25 * sog);
    l.ecke[i] = log2(charonBei(w, e, (1 - r) * fast + r * sog, note ? tonfolgeOkt('acid', w, ton) : 0, dunkel));
    l.ton[i] = note ? L.A4 + (ton - 69) / 12 : NaN;
    l.note[i] = note;
  }
  return l;
}

// ── Das Bild ────────────────────────────────────────────────────────────────────────────────────────────────────

/** Ohne Noten steht hier eine Beispielphrase mit allem, was die Regler treffen: betont, gebunden, leise. */
const N = TAKT / 16, spielt = (schritt, dauer, ton, kraft = 100) => Object.freeze({ an: schritt * N, aus: (schritt + dauer) * N, ton, kraft });
const BEISPIEL = Object.freeze({ kick: Object.freeze([]), laenge: TAKT, noten: Object.freeze([
  spielt(0, 0.7, 33), spielt(2, 0.7, 33, 45), spielt(3, 1.3, 36), spielt(4, 1.7, 45, 124), spielt(6, 0.7, 33, 45), spielt(8, 1.3, 33), spielt(9, 0.7, 40),
  spielt(10, 0.7, 33, 45), spielt(12, 1.3, 43, 124), spielt(13, 1.7, 33), spielt(15, 0.7, 31)]) });
/** Der lauteste mögliche Ton (voller Akzent) steht oben, dreißig Dezibel darunter ist der Boden. */
const VOLL = 1.8, PEGEL_DB = 30;
/** Unter dieser Höhe bleibt der Pegel weg. */
const AB_HOEHE = 150;
/** So viele Ticks fasst eine Stelle des gemessenen Pegels, und über so viele Stellen reicht die Kuppe einer tiefen Schwingung. */
const FACH = 8, FAECHER = TAKT / FACH, KUPPE = 5;

/** Die beiden Felder: Ton und Filter, darunter der Pegel. Über dem ersten liegen die Akzentzeichen. */
function felder(z) {
  const y = OBEN + 9, boden = z.h - UNTEN, h = z.h >= AB_HOEHE ? Math.round(0.26 * z.h) : 0;
  return { f: { y, h: boden - y - (h ? h + 6 : 0) }, p: h ? { y: boden - h, h } : null, boden };
}
const pegelY = (p, v) => p.y + p.h * (1 - klemme(1 + 20 * Math.log10(Math.max(1e-6, v / VOLL)) / PEGEL_DB, 0, 1));
/** Die Teile der Strecken `s`, in denen eine Note klingt, auf die `passt` zutrifft. */
function teile(l, s, passt) {
  const aus = [];
  for (const [von, bis] of s) for (let i = von, ab = -1; i <= bis + 1; i += 1) {
    const an = i <= bis && l.note[i] !== null && passt(l.note[i]);
    if (an && ab < 0) ab = i;
    if (!an && ab >= 0) { if (i - 1 > ab) aus.push([ab, i - 1]); ab = -1; }
  }
  return aus;
}
/** Der gerechnete Pegel als Hügel je Strecke. */
function huegel(g, z, p, l, s, { farbe, flaeche, a, dick }) {
  if (!s.length) return;
  const x = (i) => z.b * i / l.n, boden = p.y + p.h;
  g.beginPath();
  for (const [von, bis] of s) { g.moveTo(x(von), boden); for (let i = von; i <= bis; i += 1) g.lineTo(x(i), pegelY(p, l.laut[i])); g.lineTo(x(bis), boden); }
  if (flaeche) { g.fillStyle = rgba(farbe, satt(flaeche)); g.fill(); }
  g.strokeStyle = rgba(farbe, a);
  g.lineWidth = dick;
  g.lineJoin = 'round';
  g.stroke();
}
/** Das Akzentzeichen der Notenschrift über einer betonten Note. */
function akzentzeichen(g, x, farbe) {
  g.beginPath();
  g.moveTo(x, OBEN);
  g.lineTo(x + 7, OBEN + 3);
  g.lineTo(x, OBEN + 6);
  g.strokeStyle = farbe;
  g.lineWidth = 1.5;
  g.lineJoin = 'miter';
  g.stroke();
}

const zeit = {
  lauf: true,
  raster(g, ganz) {
    const z = L.neben(ganz), { p, boden } = felder(z);
    for (let i = 1; i <= 16; i += 1) haar(g, z.b * i / 16, OBEN, z.b * i / 16, boden, i % 4 ? z.f.fein : z.f.gitter);
    if (p) haar(g, 0, p.y - 4, z.b, p.y - 4, z.f.gitter);
  },
  kurve(g, ganz) {
    const z = L.neben(ganz), { f, p } = felder(z), m = z.merke, { r } = z;
    if (z.geist) {
      if (!m.lauf || !m.achse) return;
      const alt = charonLauf(z.wert, m.lauf.spiel.noten, m.lauf.wo), s = L.strecken(alt), fein = { farbe: z.f.licht, a: 0.45, dick: 1, strich: [2, 3] };
      L.linie(g, z, alt, s, L.hoehen(f, m.achse, alt.ecke), fein);
      if (p) L.linie(g, z, alt, s, alt.laut.map((v) => pegelY(p, v)), fein);
      return;
    }
    const eigene = Boolean(z.spiel?.noten.length), { spiel, nr } = L.fensterVon(z, TAKT, eigene ? z.spiel : BEISPIEL), wo = { von: nr * TAKT, spanne: TAKT, bpm: z.live.bpm, stellen: L.stellenVon(z.b, TAKT, z.live.bpm) };
    const gelesen = new Map(), l = charonLauf((id) => { const w = z.wert(id); gelesen.set(id, w); return w; }, spiel.noten, wo), a = L.ausschnitt(z, l), marke = [...gelesen.values()].join();
    // Was die Hand hier ändert, macht die weiße Spur von davor ungültig.
    if (z.zieht && m.lauf?.werte !== marke) m.alt = m.neu = m.laut = null;
    m.lauf = { ...l, spanne: TAKT, wo, spiel, nr, jeTakt: 0, werte: marke };
    const s = L.strecken(l), yEcke = L.hoehen(f, a, l.ecke), yTon = L.hoehen(f, a, l.ton), letzte = s.at(-1)?.[1];
    // Jede Linie trägt ihr Wort neben ihrem Ende; die Zahlen der Höhe weichen ihm aus.
    const worte = [];
    if (letzte !== undefined) {
      const unten = f.y + f.h, ton = klemme(yTon[letzte] + 3, f.y + 32, unten), ecke = klemme(Math.min(yEcke[letzte] + 3, ton - 12), f.y + 20, unten - 12);
      worte.push(['Filter', ecke, [r.abklingen, r.akzent, r.akzentzeit, r.sog, r.anschlag]], ['Ton', ton, [r.gleiten]]);
    }
    if (p) worte.push(['Pegel', p.y + 10, [r.ausklang, r.anstieg, r.akzent, r.anschlag]]);
    L.hertzlinien(g, z, f, a, (y) => worte.every(([, w]) => Math.abs(w - y - 3) > 12));
    for (const [wort, y, ids] of worte) schrift(g, z, wort, z.rechts, y, 'right', beruehrt(z, ...ids) ? rgba(z.f.hell, 1) : z.f.schrift);
    schrift(g, z, '1 Takt', z.rechts, OBEN + 8, 'right');
    if (!eigene) schrift(g, z, 'Beispiel', 4, OBEN + 8);
    L.koerper(g, z, l, s, yEcke, yTon);
    if (p) huegel(g, z, p, l, s, { farbe: z.f.licht, flaeche: 0.16, a: 0.85, dick: 1.25 });
    L.linie(g, z, l, s, yTon, { farbe: z.f.licht, a: 0.6, dick: 1.25 });
    L.linie(g, z, l, s, yEcke, { farbe: z.f.licht, a: 1, dick: 1.5 });
    // Wen der Regler unter der Hand trifft, der wird hell.
    const betont = (k) => k.kraft >= AKZENT_AB, hell = (y, passt, dick = 2.25) => L.linie(g, z, l, teile(l, s, passt), y, { farbe: z.f.hell, a: 1, dick }), anAkzent = beruehrt(z, r.akzent, r.akzentzeit, r.sog);
    if (beruehrt(z, r.abklingen)) hell(yEcke, (k) => !betont(k));
    if (anAkzent) hell(yEcke, betont);
    if (beruehrt(z, r.anschlag)) hell(yEcke, (k) => k.kraft < 100);
    if (beruehrt(z, r.gleiten)) hell(yTon, (k) => l.gebunden.has(k), 2);
    if (p) {
      const trifft = beruehrt(z, r.ausklang, r.anstieg) ? () => true : beruehrt(z, r.anschlag) ? (k) => k.kraft < 100 : beruehrt(z, r.akzent, r.akzentzeit) ? betont : null;
      if (trifft) huegel(g, z, p, l, teile(l, s, trifft), { farbe: z.f.hell, flaeche: 0, a: 1, dick: 2 });
    }
    for (const k of spiel.noten) if (betont(k) && k.an >= wo.von && k.an < wo.von + TAKT) akzentzeichen(g, z.b * (k.an - wo.von) / TAKT + 1, rgba(anAkzent ? z.f.hell : z.f.licht, 1));
  },
  jetzt(g, ganz) {
    const z = L.neben(ganz), { f, p, boden } = felder(z), m = z.merke;
    if (!m.lauf) return;
    if (z.live.lebt) {
      if (p) klang(g, z, p, m);
      L.gemessen(g, z, f);
    }
    if (m.laeuft && Number.isFinite(m.kopf)) haar(g, z.b * m.kopf / TAKT, OBEN, z.b * m.kopf / TAKT, boden, rgba(z.f.jetzt, 0.9));
  },
  nimm(m, d, u) {
    const wird = L.nimmLinien(m, d, u);
    // Von Hand angespielt, beginnt mit jedem Anschlag ein neues Bild.
    if (!m.laeuft && m.neu?.length === 1) m.laut = null;
    if (m.laeuft || m.neu?.length) sammle(m, d, u.bpm * 16);
    return wird;
  },
  griffe: (z) => [{ kennung: 'zeit', ids: ['acid.decaySeconds', 'acid.accentAmount'], flaeche: true, punkt: { x: z.b / 2, y: null },
    rechne: (s, dx, dy) => [['acid.decaySeconds', z.ausAnteil('acid.decaySeconds', s.a[0] + dx / z.b)], ['acid.accentAmount', s.w[1] - dy / 120]] }],
};

/** Legt die gemessene Hüllkurve des fertigen Klangs an ihre Stelle im Takt. Jede Stelle weiß, aus welchem Durchgang sie stammt. */
function sammle(m, d, jeS) {
  if (!(d.huelleS > 0) || !d.huelleFein || !Number.isFinite(m.kopf)) return;
  const k = (m.laut ??= { hoch: new Float32Array(FAECHER), gang: new Int32Array(FAECHER).fill(-9), voll: 0 }), je = d.huelleS * jeS / 32, gang = m.gang ?? 0;
  k.voll *= 0.9995;
  for (let i = 0; i < 32; i += 1) {
    // Eine Scheibe zählt an ihrem Ende, wie bei der Kick in `geraet-bild-lauf.js`.
    const t = m.kopf - (31 - i) * je, ihrer = t < 0 ? gang - 1 : gang, s = Math.min(FAECHER - 1, Math.floor(L.rest(t, TAKT) / FACH));
    const v = d.da ? Math.max(Math.abs(d.huelleFein[2 * i]), Math.abs(d.huelleFein[2 * i + 1])) : 0;
    k.hoch[s] = k.gang[s] === ihrer ? Math.max(k.hoch[s], v) : v;
    k.gang[s] = ihrer;
    k.voll = Math.max(k.voll, v);
  }
}
/** Der gemessene Pegel als weiße Linie. */
function klang(g, z, p, m) {
  const k = m.laut;
  if (!k || !(k.voll > 1e-4)) return;
  const gang = m.gang ?? 0, mal = Math.max(1e-3, ...m.lauf.laut) / k.voll;
  for (const [ihrer, deck] of [[gang - 1, 0.3], [gang, 0.95]]) {
    if (ihrer !== gang && m.altMarke !== m.marke) continue;
    g.beginPath();
    let auf = false;
    for (let s = 0; s < FAECHER; s += 1) {
      if (k.gang[s] !== ihrer) { auf = false; continue; }
      // Die Kuppe der Schwingung trägt über ihre Täler; nach vorn reicht sie nicht, sonst begänne ein Ton vor seinem Anschlag.
      let v = 0;
      for (let j = Math.max(0, s - KUPPE); j <= s; j += 1) if (k.gang[j] === ihrer) v = Math.max(v, k.hoch[j]);
      const x = z.b * (s + 0.5) / FAECHER, y = pegelY(p, v * mal);
      if (auf) g.lineTo(x, y); else g.moveTo(x, y);
      auf = true;
    }
    g.strokeStyle = rgba(z.f.mess, deck);
    g.lineWidth = 1.25;
    g.lineJoin = 'round';
    g.stroke();
  }
}

bildAnmelden('saeurezeit', zeit);
