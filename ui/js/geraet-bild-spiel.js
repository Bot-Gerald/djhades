// Das Feld „Spiel“: die Töne, die diese Spur wirklich spielt, und wie fest sie angeschlagen sind.
//
//   oben    jeder Ton auf seiner Höhe, so lang, wie die Taste liegt. Wo die Stimme gleitet, biegt die Linie. Steht die Lage anders,
//           liegen fein dahinter die Töne, wie sie geschrieben sind.
//   unten   je Anschlag eine Säule: so laut macht das Gerät ihn nach „Anschlag“, darauf der Akzent.
import { klemme } from './geraet-klangbild.js';
import { TAKT, chorSpanne, laufWerkzeug as L, letheLauf, stimmenVon } from './geraet-bild-lauf.js';
import { bildAnmelden, bildWerkzeug as W } from './geraet-modulbild.js';

const { OBEN, UNTEN, haar, schrift, jetztPunkt, vorzeichen, rgba, beruehrt } = W;
/** Ab diesem Anschlag ist eine Note betont (`AKZENT_AB` in `katalog.rs`). */
const BETONT = 120;

/** Ohne Noten steht hier, was die Regler treffen: gebunden, getrennt; leise, fest, betont. */
const N = TAKT / 16, spielt = (schritt, dauer, ton, kraft) => Object.freeze({ an: schritt * N, aus: (schritt + dauer) * N, ton, kraft });
const BEISPIEL = Object.freeze({ noten: Object.freeze([spielt(0, 5.5, 45, 45), spielt(5, 4, 52, 100), spielt(10, 5, 48, 124)]), laenge: TAKT, kick: Object.freeze([]) });

/** Zwei Drittel für die Töne, darunter die Anschläge. */
function felder(z) {
  const h = z.h - OBEN - UNTEN, s = Math.round(klemme(0.3 * h, 12, 54));
  return { toene: { y: OBEN + 3, h: h - s - 9 }, schlaege: { y: z.h - UNTEN - s, h: s } };
}

/** Lethe rechnet jede Note der Reihe nach; hier zählen nur der Ton und wie lange er steht, nicht Filter und LFO. */
const LETHE_LIEST = new Set(['lethe.attackSeconds', 'lethe.decaySeconds', 'lethe.sustain', 'lethe.releaseSeconds', 'lethe.vcaMode', 'lethe.phaseMode', 'lethe.glideMode', 'lethe.glideSeconds', 'lethe.tuneSemitones']);
function linienLethe(z, s, von, spanne) {
  const n = Math.round(klemme(z.b, 120, 600)), l = letheLauf((id) => (LETHE_LIEST.has(id) ? z.wert(id) : 0), s.noten, { von, spanne, bpm: z.live.bpm, stellen: n }), alle = [];
  s.noten.forEach((k, i) => {
    const aus = Math.min(k.aus, s.noten[i + 1]?.an ?? Infinity, von + spanne), ab = Math.max(0, Math.ceil((k.an - von) / spanne * n - 1e-6)), bis = Math.floor((aus - von) / spanne * n);
    if (k.an >= von + spanne || bis < 0 || bis <= ab) return;
    const p = [];
    for (let j = ab; j <= bis; j += 1) if (Number.isFinite(l.ton[j])) p.push([j / n, 69 + 12 * (l.ton[j] - L.A4)]);
    if (p.length > 1) alle.push({ p, gleitet: Math.abs(p[0][1] - p[p.length - 1][1]) > 0.2 });
  });
  return alle;
}
/** Eine Klangbank führt jede Stimme eines Akkords für sich zum nächstgelegenen Ton (`probenspiel.rs`). */
function linienBank(z, s, von, spanne) {
  const jeS = z.live.bpm * 16, zeit = z.wert(z.r.gleiten) || 0, weg = Math.max(0.02, zeit) * jeS, lage = z.r.lage ? z.wert(z.r.lage) || 0 : 0, alle = [];
  for (const k of stimmenVon(s.noten, zeit > 0, jeS)) k.forEach((n, i) => {
    const aus = Math.min(n.aus, k[i + 1]?.an ?? Infinity), vor = k[i - 1], p = [];
    if (n.an >= von + spanne || aus <= von) return;
    const bei = (t) => { const q = klemme((t - n.an) / weg, 0, 1); return n.ton + lage + (vor ? (vor.ton - n.ton) * (1 - q * q * (3 - 2 * q)) : 0); };
    if (vor) for (let q = 0; q <= 1; q += 1 / 16) { const t = n.an + q * weg; if (t < aus) p.push([(t - von) / spanne, bei(t)]); }
    else p.push([(n.an - von) / spanne, bei(n.an)]);
    p.push([(aus - von) / spanne, bei(aus)]);
    alle.push({ p, gleitet: Boolean(vor) });
  });
  return alle;
}

function schlagVon(z, kraft) {
  const { r, wert } = z;
  if (r.laut) return [klemme(r.laut(wert, kraft / 127), 0.03, 1), 0];
  const ak = r.akzent ? wert(r.akzent) || 0 : 0;
  return [0.66 * klemme((kraft / 127) ** (1.4 * klemme(wert(r.anschlag) || 0, 0, 1)), 0.05, 1), kraft >= BETONT ? 0.34 * ak : 0];
}
/** Die Anschläge dieses Stücks; ein Akkord ist einer, so fest wie sein stärkster und so lang wie sein längster Ton. */
function anschlaege(s, von, spanne) {
  const alle = [];
  for (const n of s.noten) {
    if (n.an < von || n.an >= von + spanne) continue;
    const letzter = alle[alle.length - 1];
    if (letzter && n.an - letzter.an < 40) [letzter.kraft, letzter.aus] = [Math.max(letzter.kraft, n.kraft), Math.max(letzter.aus, n.aus)]; else alle.push({ an: n.an, aus: n.aus, kraft: n.kraft });
  }
  return alle;
}
const hoehe = (f, [u, o], ton) => f.y + (o - klemme(ton, u, o)) / (o - u) * f.h;

const spiel = {
  lauf: true,
  raster(g, z) {
    const s = z.spiel?.noten.length ? z.spiel : BEISPIEL, teile = 4 * Math.round((z.r.laut ? chorSpanne(s) : TAKT) / TAKT), { schlaege } = felder(z);
    for (let i = 1; i < teile; i += 1) haar(g, z.b * i / teile, OBEN, z.b * i / teile, z.h - UNTEN, i % 4 ? z.f.fein : z.f.gitter);
    haar(g, 0, schlaege.y + schlaege.h, z.b, schlaege.y + schlaege.h, z.f.gitter);
  },
  kurve(g, z) {
    const { r } = z, m = z.merke, eigene = Boolean(z.spiel?.noten.length), quelle = eigene ? z.spiel : BEISPIEL, spanne = r.laut ? chorSpanne(quelle) : TAKT;
    const { spiel: s, nr } = L.fensterVon(z, spanne, quelle), von = nr * spanne, { toene, schlaege } = felder(z), lage = r.lage ? z.wert(r.lage) || 0 : 0;
    const linien = (r.laut ? linienBank : linienLethe)(z, s, von, spanne);
    // Die Höhe fasst das ganze Muster samt den geschriebenen Tönen: Von Takt zu Takt und unter der Hand bleibt der Maßstab stehen.
    let u = Infinity, o = -Infinity;
    const stimmung = r.lage ? lage : z.wert('lethe.tuneSemitones') || 0;
    for (const n of s.noten) { u = Math.min(u, n.ton + Math.min(stimmung, r.lage ? 0 : stimmung)); o = Math.max(o, n.ton + Math.max(stimmung, r.lage ? 0 : stimmung)); }
    const luft = Math.max(1, (9 - (o - u)) / 2);
    [u, o] = [u - luft, o + luft];
    if (m.achse && (z.zieht || z.geist)) [u, o] = [Math.min(u, m.achse[0]), Math.max(o, m.achse[1])];
    const achse = [u, o], y = (ton) => hoehe(toene, achse, ton), x = (t) => z.b * t;
    if (!z.geist) { m.achse = achse; m.lauf = { spanne, von, spiel: s }; }
    const lege = (l) => { g.beginPath(); for (const { p } of l) p.forEach(([t, ton], i) => (i ? g.lineTo(x(t), y(ton)) : g.moveTo(x(t), y(ton)))); };
    g.lineJoin = 'round';
    g.lineCap = 'butt';
    if (z.geist) {
      lege(linien);
      g.setLineDash([2, 3]);
      g.lineWidth = 1;
      g.strokeStyle = rgba(z.f.licht, 0.45);
      g.stroke();
      g.setLineDash([]);
    } else {
      if (Math.abs(lage) > 0.04) {
        // Fein dahinter, was in den Noten steht.
        for (const n of s.noten) if (n.an < von + spanne && n.aus > von) haar(g, x((n.an - von) / spanne), y(n.ton), x((n.aus - von) / spanne), y(n.ton), rgba(beruehrt(z, r.lage) ? z.f.hell : z.f.mess, 0.45));
        schrift(g, z, vorzeichen(lage), 4, OBEN + 8, 'left', beruehrt(z, r.lage) ? rgba(z.f.hell, 1) : z.f.schrift);
      }
      const anTon = beruehrt(z, r.lage), anGleiten = beruehrt(z, r.gleiten, r.art);
      for (const [l, farbe, dick] of [[linien.filter((q) => !(anGleiten && q.gleitet)), anTon ? z.f.hell : z.f.licht, 2], [linien.filter((q) => anGleiten && q.gleitet), z.f.hell, 2.5]]) {
        if (!l.length) continue;
        lege(l);
        g.lineWidth = dick;
        g.strokeStyle = rgba(farbe, 1);
        g.stroke();
      }
      if (!eigene && Math.abs(lage) <= 0.04) schrift(g, z, 'Beispiel', 4, OBEN + 8);
    }
    const unten = schlaege.y + schlaege.h;
    for (const { an, aus, kraft } of anschlaege(s, von, spanne)) {
      const [laut, akzent] = schlagVon(z, kraft), xs = x((an - von) / spanne) + 1, breit = klemme(0.7 * x((aus - an) / spanne), 4, 20), h = schlaege.h * laut, ha = schlaege.h * akzent;
      if (z.geist) { haar(g, xs, unten - h - ha, xs + breit, unten - h - ha, rgba(z.f.licht, 0.45)); continue; }
      const farbe = beruehrt(z, r.anschlag) ? z.f.hell : z.f.licht, oben = beruehrt(z, r.akzent) ? z.f.hell : z.f.licht;
      g.fillStyle = rgba(farbe, 0.5);
      g.fillRect(xs, unten - h, breit, h);
      if (ha > 0.5) { g.fillStyle = rgba(oben, 0.9); g.fillRect(xs, unten - h - ha, breit, ha); }
      g.fillStyle = rgba(ha > 0.5 ? oben : farbe, 1);
      g.fillRect(xs, unten - h - ha - 0.75, breit, 1.5);
    }
  },
  jetzt(g, z) {
    const m = z.merke;
    if (!m.lauf || !m.laeuft || !Number.isFinite(m.kopf)) return;
    const x = z.b * m.kopf / m.lauf.spanne, { tonHz, huelle } = z.live.innen ?? {};
    haar(g, x, OBEN, x, z.h - UNTEN, rgba(z.f.jetzt, 0.9));
    if (tonHz > 0 && huelle > 0.02) jetztPunkt(g, z, x, hoehe(felder(z).toene, m.achse, 69 + 12 * Math.log2(tonHz / 440)));
  },
  nimm: L.nimmKopf,
  // Quer gezogen gleitet es länger, nach oben gezogen zählt der Anschlag mehr.
  griffe: (z) => [{ kennung: 'spiel', ids: [z.r.gleiten, z.r.anschlag], flaeche: true, punkt: { x: z.b / 2, y: null },
    rechne: (s, dx, dy) => [[z.r.gleiten, z.ausAnteil(z.r.gleiten, s.a[0] + dx / z.b)], [z.r.anschlag, s.w[1] - dy / 90]] }],
};
bildAnmelden('spiel', spiel);
