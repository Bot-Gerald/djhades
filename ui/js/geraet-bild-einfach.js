// Die Bilder der einfachen Klänge: Eine Spur ohne Gerät zeigt genauso, was jeder Regler tut.
//
//   einfachwelle    Bass, Sub, E-Piano: zwei Schwingungen, wie sie das Gerät verlassen; gestrichelt die Form ohne den Regler
//   einfachfaecher  Fläche und Lead: die verstimmten Sägen, eine Linie je Säge
//   einfachteile    Zupfer: wie stark der Anschlag jeden Teilton der Saite anregt
//   einfachfilter   Acid: sein Tiefpass in Ruhe und (gestrichelt) so weit, wie ihn der Anschlag aufreißt; Bezug ist der Ton A1
//   einfachverlauf  die Note über der Zeit: ihre Lautstärke und das, was ihr Regler stellt; darunter die zuletzt gespielte
//   kanalfilter     Klangregelung und Filter der Spur in einem Bild: drei Bänder und die Ecke, alle zu greifen
import { bildAnmelden, bildVon, bildWerkzeug as W } from './geraet-modulbild.js';
import './geraet-bild-trommel.js';
import { acidOeffnung, abfall, einfacherTon, filterStelle, kanalDb, rechneTon, saitenTeilton, stapel, stellungBei, verlaufModell } from './einfach-modell.js';
import { hzZuX, klemme, xZuHz } from './geraet-klangbild.js';
import { bandDb } from './seq-mixer-modell.js';
import { fensterVon, zeitmarken, zeitText } from './trommel-modell.js';

const { OBEN, UNTEN, balken, zug, haar, senkrecht, waagerecht, schrift, punkt, jetztPunkt, beruehrt, rgba, ort, dbY } = W;
const hoch = (z) => z.h - OBEN - UNTEN;
const farbeVon = (z, an) => (an ? z.f.hell : z.f.licht);
/** Liest einen Regler; `sonst`, wenn der Klang ihn nicht hat. */
const lies = (z) => (id, sonst) => { const w = z.wert(id); return Number.isFinite(w) ? w : sonst; };
/** So viele Pixel senkrecht sind ein ganzer Reglerweg. */
const WEG = 110;
/** Ein Griff über die ganze Fläche, der einen Regler hebt und senkt. */
const hebeGriff = (z, id) => [{ kennung: id, ids: [id], flaeche: true, punkt: { x: z.b / 2, y: null }, rechne: (s, dx, dy) => [[id, z.ausAnteil(id, s.a[0] - dy / WEG)]] }];

// ── Schwingung ──────────────────────────────────────────────────────────────────────────────────────────────────
/** Je Klang der Regler, der die Schwingung formt, und seine Ruhe. */
const FORMT = Object.freeze({ bass: ['druck', 0], sub: ['oktave', 0], epiano: ['anschlag', 0.8] });
const einfachwelle = {
  raster(g, z) { waagerecht(g, z, 0.5, z.f.gitter); senkrecht(g, z, 0.5, z.f.fein); },
  kurve(g, z) {
    const { klang } = z.r, [id, ruhe] = FORMT[klang], w = lies(z), n = Math.max(160, Math.round(z.b * 1.5));
    const linie = (lese) => Array.from(rechneTon({ ...einfacherTon(klang, lese), huelle: () => 1 }, 2, n, () => 0).welle, (y, i) => ({ x: i / (n - 1), y: 0.5 + 0.45 * y }));
    const an = beruehrt(z, id);
    if (!z.geist && Math.abs(w(id, ruhe) - ruhe) > 0.01) zug(g, z, linie((k, sonst) => (k === id ? ruhe : w(k, sonst))), { a: 0.42, dick: 1, strich: [3, 3] });
    zug(g, z, linie(w), { flaeche: 0.1, boden: 0.5, farbe: farbeVon(z, an), dick: an ? 2 : 1.5 });
  },
  griffe: (z) => hebeGriff(z, FORMT[z.r.klang][0]),
};

// ── Stapel ──────────────────────────────────────────────────────────────────────────────────────────────────────
/** Bei vollem Regler liegt die äußerste Säge knapp 68 Cent neben dem Ton. */
const CENT_WEIT = 70, centX = (ct) => 0.5 + 0.46 * ct / CENT_WEIT;
const einfachfaecher = {
  raster(g, z) {
    for (const ct of [-50, 0, 50]) {
      senkrecht(g, z, centX(ct), ct ? z.f.fein : z.f.gitter);
      if (ct && z.b > 150) schrift(g, z, `${ct > 0 ? '+' : '−'}50 ct`, centX(ct) * z.b + 3, OBEN + 5);
    }
    waagerecht(g, z, 0.03, z.f.gitter);
  },
  kurve(g, z) {
    const w = lies(z), o = ort(z), an = beruehrt(z, 'spreizung');
    const saegen = stapel(w('stimmen', 7), w('spreizung', 0.4)).map((s) => ({ x: centX(1200 * Math.log2(s.faktor)), y: 0.03 + 0.84 * s.gewicht, mitte: s.versatz === 0 }));
    zug(g, z, [{ x: saegen[0].x, y: 0.03 }, ...saegen, { x: saegen[saegen.length - 1].x, y: 0.03 }], { a: 0.5, dick: 1, flaeche: 0.09 });
    if (z.geist) return;
    g.lineWidth = 2;
    g.lineCap = 'round';
    for (const s of saegen) {
      g.strokeStyle = rgba(farbeVon(z, an && !s.mitte), 1);
      g.beginPath(); g.moveTo(o.x(s.x), o.y(0.03)); g.lineTo(o.x(s.x), o.y(s.y)); g.stroke();
    }
  },
  griffe: (z) => [{ kennung: 'spreizung', ids: ['spreizung'], flaeche: true, punkt: { x: z.b / 2, y: null },
    rechne: (s, dx) => [['spreizung', klemme(s.w[0] + dx / (0.46 * z.b) * (s.x >= z.b / 2 ? 1 : -1), 0, 1)]] }],
};

// ── Saite ───────────────────────────────────────────────────────────────────────────────────────────────────────
const TEILTOENE = 20, teilY = (db) => 0.03 + 0.9 * klemme(1 + db / 30, 0, 1);
const einfachteile = {
  raster(g, z) { waagerecht(g, z, 0.03, z.f.gitter); for (const db of [0, -12, -24]) waagerecht(g, z, teilY(db), z.f.fein); },
  kurve(g, z) {
    const haerte = lies(z)('haerte', 0.5), an = beruehrt(z, 'haerte'), o = ort(z), je = z.b / TEILTOENE, breit = Math.max(2, Math.min(9, je * 0.42));
    const erster = saitenTeilton(haerte, 1);
    for (let k = 1; k <= TEILTOENE; k += 1) {
      const y = o.y(teilY(20 * Math.log10(saitenTeilton(haerte, k) / erster))), x = (k - 0.5) * je - breit / 2;
      if (z.geist) { haar(g, x - 2, y, x + breit + 2, y, rgba(z.f.licht, 0.5)); continue; }
      g.fillStyle = rgba(farbeVon(z, an), balken(an));
      g.fillRect(x, y, breit, o.y(0.03) - y);
      g.fillStyle = rgba(farbeVon(z, an), 1);
      g.fillRect(x, y - 0.75, breit, 1.75);
    }
  },
  griffe: (z) => hebeGriff(z, 'haerte'),
};

// ── Acid ────────────────────────────────────────────────────────────────────────────────────────────────────────
/** Wo sein Filter beim Ton A1 ruht: auf dem Sechsfachen von 55 Hz. */
const RUHE_HZ = 330;
const tiefpass = (ecke, guete, n) => Array.from({ length: n + 1 }, (_, i) => { const r = xZuHz(i / n) / ecke; return { x: i / n, y: dbY(-20 * Math.log10(Math.hypot(1 - r * r, r / guete))) }; });
const einfachfilter = {
  raster: (g, z) => bildVon('filter').raster(g, z),
  kurve(g, z) {
    const w = lies(z), guete = w('guete', 4), offen = RUHE_HZ * acidOeffnung(w('hoehe', 4)), n = Math.max(90, Math.min(260, Math.round(z.b / 2)));
    const anWeg = beruehrt(z, 'hoehe'), anGuete = beruehrt(z, 'guete');
    zug(g, z, tiefpass(offen, guete, n), { a: anWeg ? 1 : 0.6, dick: anWeg ? 1.75 : 1.25, strich: [4, 3], farbe: farbeVon(z, anWeg) });
    zug(g, z, tiefpass(RUHE_HZ, guete, n), { flaeche: 0.1, farbe: farbeVon(z, anGuete), dick: anGuete ? 1.75 : 1.5 });
    if (z.geist) return;
    const p = offenPunkt(z);
    if (anWeg && p.x - hzZuX(RUHE_HZ) * z.b > 8) {
      // Der Weg des Anschlags: von der Ruhe bis zur offenen Ecke.
      const y = ort(z).y(dbY(-24));
      haar(g, hzZuX(RUHE_HZ) * z.b, y, p.x, y, rgba(z.f.hell, 0.8));
      g.beginPath(); g.moveTo(p.x, y + 0.5); g.lineTo(p.x - 5, y - 2.5); g.lineTo(p.x - 5, y + 3.5); g.closePath();
      g.fillStyle = rgba(z.f.hell, 0.9);
      g.fill();
    }
    punkt(g, z, p.x, p.y, z.greift === 'offen');
  },
  jetzt(g, z) {
    const t = seitAnschlag(z);
    if (t === null) return;
    const w = lies(z), hz = RUHE_HZ * (1 + (acidOeffnung(w('hoehe', 4)) - 1) * abfall(t, w('abfall', 0.2))), x = klemme(hzZuX(hz), 0, 1) * z.b;
    haar(g, x, OBEN, x, z.h - UNTEN, rgba(z.f.jetzt, 0.9));
  },
  griffe: (z) => [{ kennung: 'offen', ids: ['hoehe', 'guete'], flaeche: true, punkt: offenPunkt(z),
    rechne: (s, dx, dy) => [['hoehe', klemme(xZuHz(klemme(hzZuX(RUHE_HZ * acidOeffnung(s.w[0])) + dx / z.b, 0, 1)) / RUHE_HZ - 1, 0, 7)], ['guete', z.ausAnteil('guete', s.a[1] - dy / WEG)]] }],
  rad: () => 'hoehe',
};
const offenPunkt = (z) => { const w = lies(z); return { x: klemme(hzZuX(RUHE_HZ * acidOeffnung(w('hoehe', 4))) * z.b, 5, z.b - 5), y: ort(z).y(dbY(20 * Math.log10(w('guete', 4)))) }; };

// ── Verlauf ─────────────────────────────────────────────────────────────────────────────────────────────────────
function seitAnschlag(z) {
  if (!z.live.lebt) return null;
  const t = z.live.innen?.seitS, s = Number.isFinite(t) ? t : (z.live.schlag?.seit ?? Infinity) / 1000;
  return Number.isFinite(s) ? s : null;
}
const modellVon = (z) => (z.verlaufMerk ??= verlaufModell(z.r.klang, lies(z), lies(z)('halt', 0.12)));
/** Das gezeigte Zeitfenster. Solange die Hand in diesem Bild zieht, steht es still. */
function fenster(z) {
  const f = (z.merke.fenster ??= { s: 0 });
  if (z.geist) return f.s;
  const m = modellVon(z);
  if (!z.greift || !f.s || m.t > f.s * 0.97) f.s = fensterVon({ zeit: { t: Math.max(m.t, m.lang / 1.45) } });
  return f.s;
}
const VERLAUF_Y = (v) => 0.03 + 0.9 * klemme(v, 0, 1);
/** So weit schaut die gemessene Hülle um sich: Darunter liest man einzelne Schwingungen. */
const HUELL_MS = 11;
const einfachverlauf = {
  /** Die gemessene Note bleibt stehen, bis die nächste kommt. */
  bleibt: true,
  raster(g, z) {
    const lang = fenster(z), m = modellVon(z);
    waagerecht(g, z, 0.03, z.f.gitter);
    waagerecht(g, z, VERLAUF_Y(1), z.f.fein);
    for (const t of zeitmarken(lang)) {
      senkrecht(g, z, t / lang, z.f.fein);
      if (t / lang * z.b < z.b - 34) schrift(g, z, zeitText(t), t / lang * z.b + 3, OBEN + 5);
    }
    // Hier lässt die Note los; der Strich beginnt unter den Zeiten, damit er keine durchstreicht.
    if (m.halt > 0 && m.halt < lang) haar(g, m.halt / lang * z.b, OBEN + 15, m.halt / lang * z.b, z.h - UNTEN, z.f.gitter);
  },
  kurve(g, z) {
    const m = modellVon(z), lang = fenster(z), n = Math.max(120, Math.min(420, Math.round(z.b))), an = beruehrt(z, m.id);
    const zeile = (f) => Array.from({ length: n + 1 }, (_, i) => ({ x: i / n, y: VERLAUF_Y(f(i / n * lang)) }));
    if (m.linie !== m.laut) zug(g, z, zeile(m.laut), { a: 0.4, dick: 1, flaeche: 0.07 });
    zug(g, z, zeile(m.linie), { flaeche: m.linie === m.laut ? 0.12 : 0, farbe: farbeVon(z, an), dick: an ? 2 : 1.5, strich: m.linie === m.laut ? null : [4, 3] });
    if (z.geist) return;
    const [q] = verlaufGriff(z);
    punkt(g, z, q.punkt.x, q.punkt.y, z.greift === 'zeit');
  },
  /** Die zuletzt gespielte Note: ihr Ausschlag, auf ihre Spitze gestellt. */
  mess(g, z) {
    const s = z.live.schlag;
    if (!s?.t.length || s.spitze <= 0) return;
    const jePx = fenster(z) * 1000 / z.b, spalten = new Float32Array(Math.ceil(z.b));
    let ende = 0;
    for (let i = 0; i < s.t.length && s.t[i] < spalten.length * jePx; i += 1) {
      const a = Math.max(s.oben[i], -s.tal[i]) / s.spitze;
      for (let x = Math.max(0, Math.floor((s.t[i] - HUELL_MS) / jePx)); x <= (s.t[i] + HUELL_MS) / jePx && x < spalten.length; x += 1) if (a > spalten[x]) spalten[x] = a;
      ende = Math.min(spalten.length - 1, Math.ceil(s.t[i] / jePx));
    }
    const o = ort(z), boden = o.y(0.03);
    g.beginPath();
    g.moveTo(0, boden);
    for (let x = 0; x <= ende; x += 1) g.lineTo(x + 0.5, o.y(VERLAUF_Y(spalten[x])));
    g.lineTo(ende + 0.5, boden);
    g.closePath();
    g.fillStyle = rgba(z.f.mess, 0.2);
    g.fill();
    g.beginPath();
    for (let x = 0; x <= ende; x += 1) g.lineTo(x + 0.5, o.y(VERLAUF_Y(spalten[x])));
    g.lineWidth = 1;
    g.strokeStyle = rgba(z.f.mess, 0.75);
    g.stroke();
  },
  jetzt(g, z) {
    const t = seitAnschlag(z), lang = fenster(z);
    if (t === null || t > lang) return;
    const m = modellVon(z), o = ort(z);
    jetztPunkt(g, z, o.x(t / lang), o.y(VERLAUF_Y(m.linie(t))));
  },
  griffe: (z) => verlaufGriff(z),
};
function verlaufGriff(z) {
  const m = modellVon(z), lang = fenster(z), o = ort(z);
  return [{ kennung: 'zeit', ids: [m.id], flaeche: true, punkt: { x: klemme(m.t / lang * z.b, 5, z.b - 5), y: o.y(VERLAUF_Y(m.linie(m.t))) },
    rechne: (s, dx) => [[m.id, m.wertVon(klemme(m.t / lang + dx / z.b, 0.0005, 1) * lang)]] }];
}

// ── Klangregelung und Filter der Spur ───────────────────────────────────────────────────────────────────────────
/** Je Band sein Regler, die Stelle seines Punkts und der tiefste Pegel, bevor es ganz zu ist. */
const BAND = Object.freeze([['kanal.tief', 90], ['kanal.mitte', 790], ['kanal.hoch', 7000]]), ZU_DB = -46;
const kanalWerte = (z) => { const w = lies(z); return { tief: w('kanal.tief', 0.5), mitte: w('kanal.mitte', 0.5), hoch: w('kanal.hoch', 0.5), filter: w('kanal.filter', 0), guete: w('kanal.guete', 0.7071), art: Math.round(w('kanal.art', 0)) }; };
/** Ein geschlossenes Band liegt am Boden: Sein Punkt bleibt trotzdem ganz zu sehen. */
const punktY = (z, db) => Math.min(z.h - 6, ort(z).y(dbY(db)));
const kanalLinie = (k, n) => Array.from({ length: n + 1 }, (_, i) => ({ x: i / n, y: dbY(kanalDb(k, xZuHz(i / n))) }));
const kanalfilter = {
  raster: (g, z) => bildVon('filter').raster(g, z),
  mess: (g, z) => bildVon('filter').mess(g, z),
  kurve(g, z) {
    const k = kanalWerte(z), n = Math.max(90, Math.min(260, Math.round(z.b / 2))), an = beruehrt(z, 'kanal.filter', 'kanal.guete'), offen = filterStelle(k.filter, k.art) === null;
    // Greift das Filter, bleibt die Klangregelung davor als feine Linie stehen: Auf ihr sitzen die Punkte der Bänder.
    if (!offen && !z.geist) zug(g, z, kanalLinie({ ...k, filter: 0, art: 0 }, n), { a: 0.34, dick: 1 });
    zug(g, z, kanalLinie(k, n), { flaeche: 0.1, farbe: farbeVon(z, an), dick: an ? 1.75 : 1.5 });
    if (z.geist) return;
    for (const q of kanalGriffe(z)) {
      if (q.ids.length === 1 && beruehrt(z, q.ids[0])) {
        g.beginPath(); g.arc(q.punkt.x, q.punkt.y, 7.5, 0, 2 * Math.PI); g.strokeStyle = rgba(z.f.hell, 0.5); g.lineWidth = 1; g.stroke();
      }
      if (!q.ruht || z.nah || z.greift === q.kennung) punkt(g, z, q.punkt.x, q.punkt.y, z.greift === q.kennung);
    }
    if (an && !offen) senkrecht(g, z, filterStelle(k.filter, k.art), rgba(z.f.hell, 0.35));
  },
  griffe: (z) => kanalGriffe(z),
  rad: () => 'kanal.guete',
};
function kanalGriffe(z) {
  const k = kanalWerte(z), stelle = filterStelle(k.filter, k.art), aus = [];
  for (const [id, hz] of BAND) {
    const db = bandDb(z.wert(id));
    aus.push({ kennung: id, ids: [id], punkt: { x: hzZuX(hz) * z.b, y: punktY(z, Math.max(-48, db)) },
      rechne: (s, dx, dy) => { const ziel = Math.max(ZU_DB - 2, bandDb(s.w[0])) - dy / hoch(z) * 66; return [[id, ziel <= ZU_DB ? 0 : ziel >= 0 ? Math.min(1, 0.5 + ziel / 12) : 0.5 * 10 ** (ziel / 40)]]; } });
  }
  // Ein ruhendes Filter liegt an beiden Rändern bereit: rechts als Tiefpass, links als Hochpass.
  const ecke = (kennung, x, seite, ruht) => aus.push({ kennung, ids: ['kanal.filter', 'kanal.guete'], flaeche: true, ruht,
    punkt: { x: klemme(x * z.b, 6, z.b - 6), y: punktY(z, kanalDb(k, xZuHz(x))) },
    rechne: (s, dx, dy) => [['kanal.filter', stellungBei(x + dx / z.b, k.art, seite)], ['kanal.guete', klemme(s.w[1] * (4 / 0.7071) ** (-dy / WEG), 0.7071, 4)]] });
  if (stelle === null) { ecke('tiefpass', 1, -1, true); ecke('hochpass', 0, 1, true); } else ecke('filter', stelle, k.filter < 0 ? -1 : 1, false);
  return aus;
}

// ── Sample ──────────────────────────────────────────────────────────────────────────────────────────────────────
/** Das Fenster eines Samples (`r.lang`): Es wächst, bis der längste gehörte Schlag hineinpasst. */
const STUFEN = [0.2, 0.4, 0.6, 1, 1.5, 2.5, 4, 6, 10];
function aufnahmeFenster(z) {
  const f = z.r.lang, s = z.live.schlag;
  if (s?.t.length && s.spitze > 0) {
    let letzte = 0;
    for (let i = s.t.length - 1; i >= 0 && !letzte; i -= 1) if (Math.max(s.oben[i], -s.tal[i]) > 0.03 * s.spitze) letzte = s.t[i] / 1000;
    if (letzte > f.s * 0.98) f.s = STUFEN.find((t) => t >= letzte * 1.05) ?? 10;
  }
  return f.s;
}
const schlagBild = () => bildVon('schlag');
const aufnahme = {
  bleibt: true,
  /** Nur hier wird `lang` gelesen: Wächst das Fenster beim Mitschreiben, malt die Wand darum auch die Zeitachse neu. */
  raster(g, z) { z.wert('lang'); schlagBild().raster(g, z); },
  kurve(g, z) { if (!((z.live.schlag?.spitze ?? 0) > 0) && !z.geist) schrift(g, z, 'Spielt der Beat, steht hier der Schlag', z.b / 2, OBEN + hoch(z) / 2 - 8, 'center'); },
  mess(g, z) { schlagBild().mess(g, z); },
  jetzt(g, z) { schlagBild().jetzt(g, z); },
};
/** Was das Bild `schlag` von einem Sample wissen muss: nur sein Fenster. */
export const aufnahmeModell = (z) => ({ zeit: { id: null, t: aufnahmeFenster(z) / 1.46 }, toene: [], weitere: [], probe: null, ton: null, anschlag: null });

for (const [kennung, bild] of Object.entries({ einfachwelle, einfachfaecher, einfachteile, einfachfilter, einfachverlauf, kanalfilter, aufnahme })) bildAnmelden(kennung, bild);
