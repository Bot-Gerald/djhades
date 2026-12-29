// Die Bilder von Hekate, dem großen Satz: sechs Module, jedes zeigt, was seine Regler am Satz ändern.
//
//   satz          das Dreieck der drei Chöre, jede Ecke über ihrem Knopf: Der Punkt in der Mitte ist der Griff und mischt sie,
//                 die Kugel an der Ecke ist so groß wie ihr Pegel; live füllt sie sich so weit, wie die Engine an diesem Chor misst
//   satzlage      wer welchen Ton spielt: eine Klaviatur, darüber je Chor ein Streifen so lang wie sein Umfang, hell über jeder
//                 Taste, die er zum Akkord des Musters spielt; live füllt er sich mit dem gemessenen Pegel, die gespielten
//                 Tasten stehen in Bernstein
//   satzbuehne    die Spieler im Stereobild: Besetzung holt die zweiten dazu, Breite zieht sie auseinander, Bewegung lässt
//                 sie schweben
//   satzfarbe     die gemessene Klangfarbe des Chors nach Vokal, Stärke und Wärme
//   satzanschlag  drei Anschläge, leise, normal, fest: wie laut sie sind und wie weit sie das Filter öffnen
//   satzschwelle  der Weg der Schwelle über ihre Takte
import { klangfarbeDb } from './chor-bilder.js';
import { bildAnmelden, bildWerkzeug } from './geraet-modulbild.js';
import { maleTasten, tastenlage } from './geraet-tasten.js';

const { OBEN, UNTEN, satt, zug, haar, senkrecht, waagerecht, schrift, jetztPunkt, beruehrt, rgba, ort } = bildWerkzeug;
const klemme = (w, a = 0, b = 1) => Math.min(b, Math.max(a, w));
const glatt = (x) => { const t = klemme(x); return t * t * (3 - 2 * t); };

// ── Rechnung ────────────────────────────────────────────────────────────────────────────────────────────────────
/** Die drei Chöre in der Reihenfolge ihrer Pegel; `ecke` im Dreieck, x nach rechts, y nach oben. */
export const CHOERE = Object.freeze([
  { name: 'Chor', regler: 'hekate.choir', ecke: [0.5, 1], umfang: [40, 84], bild: 0 },
  { name: 'Streicher', regler: 'hekate.strings', ecke: [0, 0], umfang: [28, 98], bild: -0.16 },
  { name: 'Blech', regler: 'hekate.brass', ecke: [1, 0], umfang: [28, 88], bild: 0.16 },
]);
const REGLER = CHOERE.map((c) => c.regler);

/** Was jeder Chor zur Leistung beiträgt, zusammen 1. */
export function satzAnteile(pegel) {
  const summe = pegel.reduce((a, g) => a + g * g, 0);
  return summe > 1e-9 ? pegel.map((g) => g * g / summe) : [1 / 3, 1 / 3, 1 / 3];
}
/** Wo der Punkt im Dreieck steht. */
export function satzPunkt(pegel) {
  const b = satzAnteile(pegel);
  return { x: b.reduce((a, v, i) => a + v * CHOERE[i].ecke[0], 0), y: b.reduce((a, v, i) => a + v * CHOERE[i].ecke[1], 0) };
}
/** Die Gesamtstärke des Satzes; ein stummer Satz bekommt beim Greifen die volle. */
export const satzKraft = (pegel) => Math.hypot(...pegel) || 1;
/** Die drei Pegel für einen Punkt: leistungsgleich, also überall gleich laut. Außerhalb rutscht er auf den Rand. */
export function satzPegel({ x, y }, kraft) {
  const roh = [y, 1 - 0.5 * y - x, x - 0.5 * y].map((v) => Math.max(0, v));
  const summe = roh[0] + roh[1] + roh[2] || 1;
  return roh.map((v) => Math.min(1, kraft * Math.sqrt(v / summe)));
}

/** Welche Töne jeder Chor zu einer Note spielt: Er bleibt in seinem Umfang, Oktaven außerhalb lässt er weg. */
export function satzToene(note, { lage = 0, tiefer = 0, hoeher = 0 }) {
  return CHOERE.map(({ umfang: [tief, hoch] }) => {
    let ton = klemme(note + lage, 0, 127);
    for (let i = 0; i < 8; i += 1) { if (ton < tief) ton += 12; else if (ton > hoch) ton -= 12; }
    const toene = [{ ton, stark: 1 }];
    if (tiefer > 0.001 && ton - 12 >= tief) toene.push({ ton: ton - 12, stark: 0.85 * tiefer });
    if (hoeher > 0.001 && ton + 12 <= hoch) toene.push({ ton: ton + 12, stark: 0.6 * hoeher });
    return toene;
  });
}

/** Die Spieler eines Chors im Stereobild (−1 links, 1 rechts vor der Breite) mit ihrem Anteil. */
export function satzSpieler(besetzung) {
  const z = 0.75 * glatt(besetzung), zweiter = z / Math.sqrt(1 + z * z), haupt = Math.sqrt(1 - zweiter * zweiter);
  return [
    // Der zweite Sänger steht je Ton links oder rechts, darum beide Plätze, jeder halb.
    [[0, haupt], [-0.42, zweiter / Math.SQRT2], [0.42, zweiter / Math.SQRT2]],
    [[-0.16, haupt], [-0.58, zweiter]],
    [[0.16, haupt], [0.58, zweiter]],
  ].map((l) => l.map(([x, anteil]) => ({ x, anteil })));
}

/** Die Stufen von „Schwellen“ in Takten. */
export const SCHWELL_TAKTE = Object.freeze([0, 0.5, 1, 2, 4, 8, 16]);
/** Der Weg der Schwelle: `x` durch die Spanne, `db` unter dem Ziel, `okt` weniger offenes Filter. */
export function schwellWeg({ hub, staerke }, n = 96) {
  const pegel = (tief) => 6.0206 * ((klemme(staerke - 0.7 * tief) - 1) * 1.495 - 2.33 * tief);
  return Array.from({ length: n + 1 }, (_, i) => {
    const x = i / n, tief = hub * (1 - x * Math.sqrt(x));
    return { x, db: pegel(tief) - pegel(0), okt: -3.2 * tief };
  });
}

/** Ein Anschlag über `dauer` Sekunden: Pegel (1 = voller Ton ohne Anschlag) und Öffnung des Filters in Oktaven. */
export function anschlagWeg({ v, wucht, anschlag, staerke }, dauer = 0.32, n = 40) {
  const grund = staerke + wucht * (v - 0.787) * 1.5, okt = wucht * (v - 0.787) * (v < 0.787 ? 2.5 : 7);
  const laut = 1 - 0.5 * anschlag + 0.5 * anschlag * (v / 0.787) ** 1.4;
  return Array.from({ length: n + 1 }, (_, i) => {
    const t = dauer * i / n, biss = 0.7 * wucht * v * v * Math.exp(-t / 0.07);
    return { x: i / n, pegel: glatt(t / 0.012) * laut * 2 ** ((klemme(grund + 0.45 * biss) - 1) * 1.495) * (1 + 0.5 * biss), okt: okt + 1.2 * biss };
  });
}
/** Lauter wird kein Anschlag. */
const ANSCHLAG_MAX = 1.65;

// ── Das Dreieck ─────────────────────────────────────────────────────────────────────────────────────────────────
/** Achse der Messung: von −42 bis −6 dBFS am Chor. */
const messWeite = (p) => klemme((20 * Math.log10(Math.max(1e-6, p)) + 42) / 36);

/** Die Fläche des Dreiecks in Pixeln und die Umrechnung hinein: die drei Ecken stehen über den drei Knöpfen. */
function dreieck(z) {
  const rund = klemme(0.13 * z.h, 6, 24), oben = OBEN + rund, unten = z.h - UNTEN - rund - 1;
  const breit = (2 / 3) * z.b, hoch = Math.max(8, unten - oben), auf = (x, y) => [z.b / 6 + x * breit, unten - y * hoch];
  return { rund, breit, hoch, auf, ecken: CHOERE.map((c) => auf(...c.ecke)) };
}
/** So groß ist die Kugel eines Chors: ihre Fläche folgt dem Pegel. */
const kugel = (d, pegel) => 2 + (d.rund - 2) * Math.sqrt(klemme(pegel));
function scheibe(g, [x, y], r, farbe, a, strich = 0) {
  g.beginPath();
  g.arc(x, y, r, 0, 2 * Math.PI);
  if (!strich) { g.fillStyle = rgba(farbe, a); g.fill(); return; }
  g.strokeStyle = rgba(farbe, a);
  g.lineWidth = strich;
  g.stroke();
}

/** Ab dieser Höhe hat das Dreieck Platz für sein Raster und die Namen. */
const SATZ_GROSS = 110;
/** Der Griff des Satzes: ein Ring um den Punkt. Er sieht aus wie das, was man anfasst, auch ohne Zeiger. */
function griffRing(g, z, x, y, an) {
  const gross = z.h >= SATZ_GROSS, r = gross ? 9 : 5;
  scheibe(g, [x, y], r + (z.nah || an ? 1.5 : 0), z.f.grund, 1);
  scheibe(g, [x, y], r + (z.nah || an ? 1.5 : 0), an ? z.f.hell : z.f.licht, 1, an || z.nah ? 2 : 1.5);
  scheibe(g, [x, y], gross ? 3.5 : 2, an || z.nah ? z.f.hell : z.f.licht, 1);
}
const satz = {
  raster(g, z) {
    const d = dreieck(z), linie = (a, b, farbe) => { g.strokeStyle = farbe; g.lineWidth = 1; g.beginPath(); g.moveTo(...a); g.lineTo(...b); g.stroke(); };
    if (z.h >= SATZ_GROSS) {
      // Je Seite drei Linien: Auf jeder trägt der Chor gegenüber gleich viel.
      const [chor, links, rechts] = d.ecken, auf = (a, b, t) => [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
      for (const t of [0.25, 0.5, 0.75]) {
        linie(auf(links, chor, t), auf(rechts, chor, t), z.f.fein);
        linie(auf(chor, links, t), auf(rechts, links, t), z.f.fein);
        linie(auf(chor, rechts, t), auf(links, rechts, t), z.f.fein);
      }
    }
    d.ecken.forEach((e, i) => linie(e, d.ecken[(i + 1) % 3], z.f.gitter));
    if (z.h >= SATZ_GROSS) {
      const [chor, links, rechts] = d.ecken, neben = d.rund + 7;
      schrift(g, z, CHOERE[0].name, chor[0] + neben, chor[1] + 4);
      schrift(g, z, CHOERE[1].name, links[0], links[1] - neben, 'center');
      schrift(g, z, CHOERE[2].name, rechts[0], rechts[1] - neben, 'center');
    }
  },
  kurve(g, z) {
    const d = dreieck(z), pegel = REGLER.map((id) => klemme(z.wert(id))), b = satzAnteile(pegel), p = satzPunkt(pegel), [px, py] = d.auf(p.x, p.y);
    if (z.geist) {
      d.ecken.forEach((e, i) => scheibe(g, e, kugel(d, pegel[i]), z.f.licht, 0.34, 1));
      scheibe(g, [px, py], 2.5, z.f.licht, 0.34, 1);
      return;
    }
    // Vom Punkt zu jedem Chor: je mehr er trägt, desto kräftiger. Die Linie endet am Rand seiner Kugel.
    d.ecken.forEach((e, i) => {
      const an = beruehrt(z, REGLER[i]) || z.greift === 'satz', farbe = an ? z.f.hell : z.f.licht, r = kugel(d, pegel[i]);
      const weit = Math.hypot(e[0] - px, e[1] - py), bis = weit > r ? 1 - r / weit : 0;
      g.strokeStyle = rgba(farbe, 0.18 + 0.72 * b[i]);
      g.lineWidth = 1 + 2 * b[i];
      g.lineCap = 'round';
      g.beginPath(); g.moveTo(px, py); g.lineTo(px + bis * (e[0] - px), py + bis * (e[1] - py)); g.stroke();
      scheibe(g, e, d.rund, z.f.licht, 0.16, 1);
      scheibe(g, e, r, z.f.grund, 1);
      scheibe(g, e, r, farbe, 0.2 + 0.25 * pegel[i]);
      scheibe(g, e, r, farbe, 1, 1.5);
    });
    griffRing(g, z, px, py, z.greift === 'satz');
  },
  /** Was an jedem Chor gerade herauskommt: So weit füllt sich seine Kugel. */
  mess(g, z) {
    const pegel = z.live.innen?.eigen;
    if (!pegel) return;
    const d = dreieck(z);
    d.ecken.forEach((e, i) => { const w = pegel[i] > 0 ? messWeite(pegel[i]) : 0; if (w > 0.01) scheibe(g, e, d.rund * w, z.f.mess, 0.85); });
  },
  griffe(z) {
    const d = dreieck(z), p = satzPunkt(REGLER.map((id) => z.wert(id))), [x, y] = d.auf(p.x, p.y);
    return [{ kennung: 'satz', ids: REGLER, flaeche: true, punkt: { x, y },
      rechne(s, dx, dy) {
        const von = satzPunkt(s.w), neu = satzPegel({ x: von.x + dx / d.breit, y: von.y - dy / d.hoch }, satzKraft(s.w));
        return REGLER.map((id, i) => [id, neu[i]]);
      } }];
  },
};

// ── Wer spielt welchen Ton ──────────────────────────────────────────────────────────────────────────────────────
/** Die Klaviatur reicht von der tiefsten Lage der Streicher bis zu ihrer höchsten (C1 bis E7). */
const TASTE_VON = 24, TASTE_BIS = 100;
/** Links steht der Name des Chors: ganz, wo Platz ist, sonst wie in der Partitur. */
const KURZ = Object.freeze(['Chor', 'Str.', 'Blech']);
const nameBreite = (z) => (z.b > 230 ? 52 : z.b > 120 ? 32 : 0);
const nameVon = (z, i) => (nameBreite(z) > 40 ? CHOERE[i].name : KURZ[i]);
/** Streifen und Tasten in Pixeln, auf ganzen Bildpunkten: drei Streifen oben, darunter die Klaviatur. */
function klaviatur(z) {
  const links = nameBreite(z), lage = tastenlage(TASTE_VON, TASTE_BIS, z.b - links - 1), ganz = z.h - OBEN - UNTEN;
  const tasten = Math.round(klemme(0.4 * ganz, 14, 46)), je = (ganz - tasten - 3) / 3, hoch = Math.max(3, Math.round(je - Math.max(2, 0.22 * je)));
  return { links, lage, tasten, hoch, yTasten: z.h - UNTEN - tasten, y: (i) => Math.round(OBEN + i * je),
    /** Linker Rand und Breite über der Taste `note`; auch eine schmale Obertaste bleibt sichtbar. */
    x(note) { const [x, b] = lage.taste(note); return [Math.round(links + x), Math.max(2, Math.round(b))]; } };
}
const lageWerte = (z) => ({ lage: Math.round(z.wert(z.r.lage)), tiefer: z.wert(z.r.tiefer), hoeher: z.wert(z.r.hoeher) });
const satzlage = {
  raster(g, z) {
    const o = klaviatur(z);
    CHOERE.forEach((c, i) => {
      if (o.links) schrift(g, z, nameVon(z, i), 2, o.y(i) + o.hoch / 2 + 3.5);
      // So weit reicht dieser Chor.
      const von = o.x(c.umfang[0])[0], [ende, b] = o.x(c.umfang[1]);
      g.fillStyle = rgba(z.f.licht, satt(0.08));
      g.fillRect(von, o.y(i), ende + b - von, o.hoch);
    });
    g.save();
    g.translate(o.links, 0);
    maleTasten(g, o.lage, o.yTasten, o.tasten, { weiss: rgba(z.f.mess, 0.3), schwarz: rgba(z.f.grund, 1), grund: rgba(z.f.grund, 1) });
    g.restore();
  },
  /** Der erste Akkord des Musters: über jeder Taste, die ein Chor dazu spielt, ist sein Streifen hell. */
  kurve(g, z) {
    const o = klaviatur(z), r = z.r, w = lageWerte(z), an = [beruehrt(z, r.lage), beruehrt(z, r.tiefer), beruehrt(z, r.hoeher)];
    for (const note of r.akkord()) {
      satzToene(note, w).forEach((toene, i) => {
        const pegel = klemme(z.wert(REGLER[i]));
        for (const t of toene) {
          const art = t.ton === toene[0].ton ? 0 : t.ton < toene[0].ton ? 1 : 2, hell = an[0] || an[art], [x, b] = o.x(t.ton);
          if (z.geist) { g.strokeStyle = rgba(z.f.licht, 0.34); g.lineWidth = 1; g.strokeRect(x + 0.5, o.y(i) + 0.5, b - 1, o.hoch - 1); continue; }
          g.fillStyle = rgba(hell ? z.f.hell : z.f.licht, 0.12 + 0.88 * Math.sqrt(pegel) * t.stark);
          g.fillRect(x, o.y(i), b, o.hoch);
        }
      });
    }
  },
  /** Was jetzt klingt: die gespielten Tasten in Bernstein, darüber je Chor seine Töne, so hoch gefüllt, wie die Engine an ihm misst. */
  jetzt(g, z) {
    const o = klaviatur(z), noten = z.r.klingend(), w = lageWerte(z), eigen = z.live.innen?.eigen;
    g.save();
    g.translate(o.links, 0);
    maleTasten(g, o.lage, o.yTasten, o.tasten, null, (n) => (noten.includes(n) ? rgba(z.f.jetzt, 1) : null));
    g.restore();
    for (const note of noten) satzToene(note, w).forEach((toene, i) => {
      const misst = eigen?.[i] > 0 ? messWeite(eigen[i]) : 0;
      if (misst < 0.02) return;
      g.fillStyle = rgba(z.f.mess, 0.92);
      for (const t of toene) { const [x, b] = o.x(t.ton), h = Math.max(1, Math.round(o.hoch * misst * Math.sqrt(t.stark))); g.fillRect(x, o.y(i) + o.hoch - h, b, h); }
    });
  },
  /** Links nach oben gezogen kommt die tiefere Oktave dazu, rechts die höhere. */
  griffe: (z) => [['tiefer', z.r.tiefer, 0.25], ['hoeher', z.r.hoeher, 0.75]].map(([kennung, id, x]) => ({ kennung, ids: [id], flaeche: true, punkt: { x: x * z.b, y: null },
    rechne: (s, dx, dy) => [[id, s.w[0] - dy / 80]] })),
};

// ── Die Bühne ───────────────────────────────────────────────────────────────────────────────────────────────────
/** Höhe je Chor im Bild, in derselben Reihenfolge wie bei den Oktaven. */
const TIEFE = Object.freeze([0.84, 0.51, 0.18]);
const satzbuehne = {
  raster(g, z) {
    senkrecht(g, z, 0.5, z.f.gitter);
    for (const x of [-1, 1]) senkrecht(g, z, 0.5 + 0.3 * x, z.f.fein);
    const o = ort(z), links = nameBreite(z);
    CHOERE.forEach((c, i) => {
      if (links) schrift(g, z, nameVon(z, i), 2, o.y(TIEFE[i]) + 3);
      haar(g, links, o.y(TIEFE[i]), z.b, o.y(TIEFE[i]), z.f.fein);
    });
    schrift(g, z, 'L', 0.2 * z.b - 4, z.h - UNTEN - 1, 'right');
    schrift(g, z, 'R', 0.8 * z.b + 4, z.h - UNTEN - 1);
  },
  kurve(g, z) {
    const o = ort(z), r = z.r, breite = z.wert(r.breite), bew = z.wert(r.bewegung), schweb = beruehrt(z, r.bewegung);
    const zweite = beruehrt(z, r.besetzung);
    satzSpieler(z.wert(r.besetzung)).forEach((liste, i) => {
      const pegel = klemme(z.wert(REGLER[i])), hell = beruehrt(z, r.breite, REGLER[i]);
      liste.forEach(({ x, anteil }, n) => {
        if (anteil < 0.01) return;
        const px = o.x(0.5 + 0.3 * x * breite), py = o.y(TIEFE[i]), gross = 1.5 + 5.5 * anteil * Math.sqrt(pegel);
        const farbe = hell || (zweite && n) ? z.f.hell : z.f.licht;
        if (bew > 0.01 && !z.geist) {
          // Das Schweben: so weit wandert der Spieler hin und her.
          g.strokeStyle = rgba(schweb ? z.f.hell : z.f.licht, schweb ? 0.95 : 0.4);
          g.lineWidth = 1;
          g.beginPath(); g.ellipse(px, py, gross + 2 + 13 * bew, 1.5 + 3 * bew, 0, 0, 2 * Math.PI); g.stroke();
        }
        g.beginPath();
        g.arc(px, py, gross, 0, 2 * Math.PI);
        if (z.geist) { g.strokeStyle = rgba(z.f.licht, 0.34); g.lineWidth = 1; g.stroke(); return; }
        g.fillStyle = rgba(farbe, n ? 0.45 : 0.9);
        g.fill();
        if (n) { g.strokeStyle = rgba(farbe, 1); g.lineWidth = 1; g.stroke(); }
      });
    });
  },
  griffe: (z) => [{ kennung: 'buehne', ids: [z.r.breite, z.r.besetzung], flaeche: true, punkt: { x: 0.5 * z.b, y: null },
    rechne: (s, dx, dy) => [[z.r.breite, s.w[0] + dx / (0.3 * z.b) * (s.x >= z.b / 2 ? 1 : -1)], [z.r.besetzung, s.w[1] - dy / 90]] }],
};

// ── Die Klangfarbe ──────────────────────────────────────────────────────────────────────────────────────────────
const farbHz = (x) => 80 * 125 ** x;
const farbY = (db) => klemme((db + 38) / 46, 0.02, 0.98);
const satzfarbe = {
  raster(g, z) {
    for (const [hz, wort] of [[100, '100'], [200], [500], [1000, '1k'], [2000], [5000, '5k']]) {
      const x = Math.log(hz / 80) / Math.log(125);
      senkrecht(g, z, x, wort ? z.f.gitter : z.f.fein);
      if (wort && z.b > 150) schrift(g, z, wort, x * z.b + 3, OBEN + 5);
    }
    waagerecht(g, z, farbY(0), z.f.fein);
  },
  kurve(g, z) {
    const r = z.r, w = { farbe: klemme(z.wert(r.vokal)), kraft: z.wert(r.staerke), tiefpass: 20000, resonanz: 0, hochpass: 20, waerme: z.wert(r.waerme), groesse: 0 };
    const n = Math.max(80, Math.min(220, Math.round(z.b / 2)));
    const an = beruehrt(z, r.vokal, r.staerke, r.waerme);
    zug(g, z, Array.from({ length: n + 1 }, (_, i) => ({ x: i / n, y: farbY(klangfarbeDb(farbHz(i / n), w)) })), { flaeche: 0.11, farbe: an ? z.f.hell : z.f.licht, dick: an ? 1.75 : 1.5 });
  },
  griffe: (z) => [{ kennung: 'farbe', ids: [z.r.vokal, z.r.staerke], flaeche: true, punkt: { x: 0.5 * z.b, y: null },
    rechne: (s, dx, dy) => [[z.r.vokal, s.w[0] + dx / (0.8 * z.b)], [z.r.staerke, s.w[1] - dy / 90]] }],
};

// ── Der Anschlag ────────────────────────────────────────────────────────────────────────────────────────────────
/** Leise, wie gewohnt und fest gespielt (Anschlag 45, 100, 127). */
const ANSCHLAEGE = Object.freeze([['leise', 45 / 127], ['normal', 0.787], ['fest', 1]]);
/** Darüber steht das Wort. */
const ANSCHLAG_HOCH = 0.8;
const satzanschlag = {
  raster(g, z) {
    waagerecht(g, z, 0.03, z.f.gitter);
    for (const i of [1, 2]) senkrecht(g, z, i / 3, z.f.fein);
    if (z.b > 110) ANSCHLAEGE.forEach(([wort], i) => schrift(g, z, wort, (i + 0.5) / 3 * z.b, OBEN + 5, 'center'));
  },
  kurve(g, z) {
    const r = z.r, an = beruehrt(z, r.wucht), laut = beruehrt(z, r.anschlag);
    ANSCHLAEGE.forEach(([, v], i) => {
      const weg = anschlagWeg({ v, wucht: z.wert(r.wucht), anschlag: z.wert(r.anschlag), staerke: z.wert(r.staerke) });
      const x = (t) => (i + 0.08 + 0.84 * t) / 3;
      zug(g, z, weg.map((q) => ({ x: x(q.x), y: 0.03 + (ANSCHLAG_HOCH - 0.03) * klemme(q.pegel / ANSCHLAG_MAX) })), { farbe: laut || an ? z.f.hell : z.f.licht, dick: laut ? 2 : 1.5, flaeche: 0.12, boden: 0.03 });
      // Wie weit das Filter dabei aufgeht: die Mitte ist die Stellung am Knopf.
      if (!z.geist) zug(g, z, weg.map((q) => ({ x: x(q.x), y: klemme(0.42 + q.okt / 6, 0.03, ANSCHLAG_HOCH) })), { farbe: an ? z.f.hell : z.f.licht, a: an ? 0.95 : 0.45, dick: 1, strich: [3, 3] });
    });
  },
};

// ── Die Schwelle ────────────────────────────────────────────────────────────────────────────────────────────────
const schwellTakte = (z) => SCHWELL_TAKTE[Math.round(z.wert(z.r.stufe))] ?? 0;
const schwellY = (db) => 0.96 + klemme(db / 24, -1, 0) * 0.9;
const satzschwelle = {
  raster(g, z) {
    const n = schwellTakte(z), teile = n === 0 ? 4 : n < 2 ? n * 4 : n;
    waagerecht(g, z, schwellY(0), z.f.fein);
    waagerecht(g, z, schwellY(-24), z.f.gitter);
    for (let i = 1; i < teile; i += 1) senkrecht(g, z, i / teile, n >= 8 && i % 4 ? z.f.fein : z.f.gitter);
  },
  kurve(g, z) {
    const n = schwellTakte(z), r = z.r, an = beruehrt(z, r.hub, r.stufe);
    const weg = schwellWeg({ hub: n ? z.wert(r.hub) : 0, staerke: z.wert(r.staerke) });
    if (n && !z.geist) zug(g, z, weg.map((q) => ({ x: q.x, y: 0.96 + q.okt / 3.2 * 0.9 })), { a: an ? 0.8 : 0.42, dick: 1, strich: [3, 3], farbe: an ? z.f.hell : z.f.licht });
    zug(g, z, weg.map((q) => ({ x: q.x, y: schwellY(q.db) })), { a: n ? 1 : 0.4, flaeche: n ? 0.12 : 0.03, boden: schwellY(-24), farbe: an ? z.f.hell : z.f.licht, dick: an ? 1.75 : 1.5 });
    if (n && !z.geist && z.b > 90) schrift(g, z, n === 0.5 ? '½ Takt' : n === 1 ? '1 Takt' : `${n} Takte`, 5, OBEN + 7);
  },
  /** Wo die Spanne gerade steht. */
  jetzt(g, z) {
    const n = schwellTakte(z), lage = z.r.takte?.();
    if (!n || !Number.isFinite(lage)) return;
    const x = (lage / n) % 1, q = schwellWeg({ hub: z.wert(z.r.hub), staerke: z.wert(z.r.staerke) })[Math.round(x * 96)], o = ort(z);
    haar(g, o.x(x), OBEN, o.x(x), z.h - UNTEN, rgba(z.f.jetzt, 0.45));
    jetztPunkt(g, z, o.x(x), o.y(schwellY(q.db)));
  },
  griffe: (z) => (schwellTakte(z) ? [{ kennung: 'schwelle', ids: [z.r.hub], flaeche: true, punkt: { x: 0, y: null },
    rechne: (s, dx, dy) => [[z.r.hub, s.w[0] + dy / (z.h - OBEN - UNTEN)]] }] : []),
};

for (const [kennung, bild] of Object.entries({ satz, satzlage, satzbuehne, satzfarbe, satzanschlag, satzschwelle })) bildAnmelden(kennung, bild);
