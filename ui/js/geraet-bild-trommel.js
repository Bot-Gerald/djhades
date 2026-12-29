// Die Bilder der Trommelgeräte Kerberos, Hypnos, Thanatos und Asphodelos: Jede Reglergruppe einer Stimme zeigt, was sie am Schlag
// ändert.
//
//   schlag        der ganze Schlag als Schwingung über der Zeit. Greifen: am Ende das Abklingen, oben den Halt, links den Anschlag
//   anschlagzeit  die ersten zwanzig Millisekunden: der Stoß vor dem Ton
//   druck         die Kennlinie und was sie aus einer Schwingung macht, davor (gestrichelt) und danach
//   schlagklang   der Klang über der Frequenz mit seinen Teiltönen, dahinter das Lauteste jedes Bandes im letzten Schlag
//   kammer        der Raum hinter dem Clap: Vorlauf, Nachhall der Tiefen und der Höhen, rechts sein Filter
//   blech         die Stufen des Rasters auf der Welle der Tafel
//   staerken      wie laut und wie hell leise, feste und betonte Schläge der Aufnahmen klingen
//   kit           die Regler des ganzen Geräts: wie weit ein Akzent über dem festen Schlag steht, und die Lage des Metalls
import { BAENDER } from './abgriff.js';
import { bandVonHz } from './fahrt-klang.js';
import { anschlagLaut } from './geraet-bild-bank.js';
import { bogenBei, maleZeichnung, rasterZeichnung, zeichenGriffe, zeitStelle } from './geraet-bild-tonkurve.js';
import { bildAnmelden, bildWerkzeug as W } from './geraet-modulbild.js';
import { klemme } from './geraet-klangbild.js';
import { notenName } from './piano-roll.js';
import { fensterVon, former, gedrueckt, huellenzug, schlagModell, schlagpegel, wellenzug, zeitText, zeitmarken } from './trommel-modell.js';

const { OBEN, UNTEN, zug, haar, senkrecht, waagerecht, schrift, punkt, jetztPunkt, beruehrt, rgba, ort, tonleiste, ueberLeiste } = W;
const logLage = (f, von, bis) => Math.log(f / von) / Math.log(bis / von);
const hoch = (z) => z.h - OBEN - UNTEN;
const farbeVon = (z, an) => (an ? z.f.hell : z.f.licht);
/** Immer dasselbe Rauschen, damit ein Bild im Stand ruht. */
const RAUSCHEN = (() => { let s = 7; return Float32Array.from({ length: 2048 }, () => { s = (Math.imul(s, 1664525) + 1013904223) >>> 0; return s / 2147483648 - 1; }); })();

/** Das Rechenmodell der Stimme zu den Werten von `z`, je Zeichnung einmal. Ein Modul kann sein eigenes mitbringen (`r.modell`). */
function modell(z) {
  z.modellMerk ??= z.r.modell?.(z) ?? schlagModell(z.r.rolle, (id) => (z.hat(id) ? z.wert(id) : undefined), { note: (z.hat('vcokick.followNote') && z.wert('vcokick.followNote') >= 0.5 && z.wert('spur.note')) || 36 });
  return z.modellMerk;
}

/**
 * Das gezeigte Fenster in Zeit und Tonhöhe. Beim Drehen soll die Linie wandern und nicht die Skala: Darum bleibt es stehen, solange der
 * Klang hineinpasst, und wird höchstens weiter, wenn die Linie an seinen Rand stößt. Enger wird es erst, wenn keine Hand mehr da ist
 * und viel zu viel leer bliebe.
 */
function blick(z) {
  const f = (z.merke.blick ??= { zeit: 0, ton: 0, unten: 0, oben: 0 });
  if (z.geist) return f;
  const m = modell(z), frei = !z.greift && !z.hand?.length, zeit = fensterVon(m), passt = (soll, ist, noetig) => ist && !(noetig > ist * 0.97) && !(frei && soll < ist * 0.6);
  if (!passt(zeit, f.zeit, m.zeit?.t)) f.zeit = zeit;
  // Unter der Hand steht das Papier still, auch wenn ein Punkt seinen Rand erreicht.
  if (!m.ton || (m.ton.zeichnung && z.greift && f.oben)) return f;
  const ton = [0.05, 0.1, 0.2, 0.3, 0.5].find((t) => t >= m.ton.dauer * 1.5) ?? 0.5;
  if (!passt(ton, f.ton, m.ton.dauer)) f.ton = ton;
  const gezogen = m.ton.zeichnung?.punkte.map((p) => m.ton.grund * 2 ** (p.ht / 12)) ?? [];
  const spitze = Math.max(...m.ton.griffe.map((g) => g.hz), ...m.toene.map((x) => x.hz(0)), ...gezogen), tief = Math.min(m.ton.grund, ...m.toene.map((x) => x.hz(f.ton)), ...gezogen);
  const soll = { unten: tief < 90 ? Math.min(30, tief * 0.75) : tief * 0.6, oben: Math.max(tief < 90 ? 400 : tief * 3, spitze * 1.35) }, weite = (a) => Math.log(a.oben / a.unten);
  if (!f.oben || (frei && weite(f) > 1.5 * weite(soll))) return Object.assign(f, soll);
  f.unten = Math.min(f.unten, tief * 0.85);
  f.oben = Math.max(f.oben, spitze * 1.12);
  return f;
}

// ── Schlag ──────────────────────────────────────────────────────────────────────────────────────────────────────
const gehoert = (z) => (z.live.schlag?.spitze ?? 0) > 0;
/** Punkte einer Hülle, oben (`seite` 1) oder unten (−1) um die Mitte. */
const huellZug = (werte, seite) => Array.from(werte, (v, i) => ({ x: i / (werte.length - 1), y: 0.5 + seite * 0.5 * v }));
const schlag = {
  /** Der gemessene Schlag bleibt stehen, bis der nächste kommt. */
  bleibt: true,
  raster(g, z) {
    const f = blick(z);
    waagerecht(g, z, 0.5, z.f.gitter);
    for (const t of zeitmarken(f.zeit)) {
      senkrecht(g, z, t / f.zeit, z.f.fein);
      // Rechts oben steht der Pegel: Dort trägt der Strich keine Zahl.
      if (t / f.zeit * z.b < z.b - 88) schrift(g, z, zeitText(t), t / f.zeit * z.b + 3, OBEN + 5);
    }
  },
  kurve(g, z) {
    const m = modell(z), f = blick(z), n = Math.max(80, Math.round(z.b * 2)), grob = huellenzug(m, 4 * f.zeit / (n - 1), Math.ceil(n / 4));
    const an = Boolean(z.hand?.length) && !z.geist, da = gehoert(z);
    for (const seite of [1, -1]) zug(g, z, huellZug(grob, seite), { a: da || m.decke ? 0.9 : 0.35, dick: da || m.decke ? 1.25 : 1, flaeche: da ? 0.05 : 0.09, boden: 0.5, farbe: farbeVon(z, an) });
    if (z.geist) return;
    if (m.decke) malePegelbild(g, z, m, f, da);
    // Solange nichts gespielt ist, steht die gerechnete Schwingung da; danach die gemessene (`mess`), davor nur die Hülle.
    else if (!da) {
      const { y, huelle } = wellenzug(m, f.zeit, n);
      let ende = n - 1;
      while (ende > 8 && huelle[ende] < 0.005) ende -= 1;
      zug(g, z, Array.from({ length: ende + 1 }, (_, i) => ({ x: i / (n - 1), y: 0.5 + 0.48 * y[i] })), { farbe: farbeVon(z, an), dick: m.rausch && !m.toene.length ? 1 : 1.5 });
    }
    for (const q of griffe(z)) if (q.punkt.y !== null) punkt(g, z, q.punkt.x, q.punkt.y, z.greift === q.kennung);
  },
  /** Der gemessene Schlag, auf seine Spitze gestellt; deren Pegel steht oben rechts. */
  mess(g, z) {
    const s = z.live.schlag;
    if (!s?.t.length || s.spitze <= 0) return;
    const f = blick(z), mitte = OBEN + hoch(z) / 2, hub = hoch(z) / 2 / s.spitze, jePx = f.zeit * 1000 / z.b;
    g.fillStyle = rgba(z.f.mess, 0.82);
    const n = s.t.length, weit = n > 2 && s.t[2] - s.t[1] > jePx;
    let i = 0, vonAlt = 0, bisAlt = 0;
    for (let x = 0; x < z.b && i < n; x += 1) {
      let u = 1, o = -1;
      if (weit) {
        // Eine Scheibe ist breiter als ein Pixel: Dann läuft eine Linie durch ihre Mitten, sonst stünde dort eine Treppe.
        const t = (x + 0.5) * jePx;
        while (i < n && s.t[i] < t) i += 1;
        if (i >= n) break;
        [u, o] = zwischen(s, Math.max(0, i - 1), i, t);
      } else while (i < n && s.t[i] < (x + 1) * jePx) { u = Math.min(u, s.tal[i]); o = Math.max(o, s.oben[i]); i += 1; }
      if (o < u) { u = vonAlt; o = bisAlt; }
      // Nachbarspalten berühren sich, sonst zerfiele eine steile Flanke in Striche.
      const y1 = mitte - Math.max(o, vonAlt) * hub, y2 = mitte - Math.min(u, bisAlt) * hub;
      vonAlt = u;
      bisAlt = o;
      g.fillRect(x, y1 - 0.5, 1, Math.max(1.25, y2 - y1 + 0.5));
    }
    const db = 20 * Math.log10(s.spitze);
    schrift(g, z, `${db < -0.05 ? '−' : ''}${Math.abs(db).toFixed(1).replace('.', ',')} dB`, z.b - 5, OBEN + 5, 'right');
  },
  /** Wo der Schlag gerade geschrieben wird. */
  jetzt(g, z) {
    const s = z.live.schlag, f = blick(z), x = (s?.seit ?? Infinity) / (f.zeit * 1000);
    if (x > 1) return;
    haar(g, x * z.b, OBEN, x * z.b, z.h - UNTEN, rgba(z.f.jetzt, 0.9));
  },
  griffe: (z) => griffe(z),
};
/** Die Mitte der Scheibe `i` und ihre halbe Breite, ohne das, was nur die Steigung der Schwingung ausmacht: Die geht von Mitte zu Mitte. */
const mitteVon = (s, i) => { const k = klemme(i, 0, s.t.length - 1); return (s.tal[k] + s.oben[k]) / 2; };
const halbVon = (s, i) => Math.max(0, s.oben[i] - s.tal[i] - Math.abs(mitteVon(s, i + 1) - mitteVon(s, i - 1)) / 2) / 2;
/** Tal und Spitze an der Zeit `t` zwischen den Scheiben `a` und `b`: eine runde Kurve durch die Mitten (Catmull-Rom). */
function zwischen(s, a, b, t) {
  const q = b > a ? klemme((t - s.t[a]) / (s.t[b] - s.t[a]), 0, 1) : 0;
  const [m0, m1, m2, m3] = [mitteVon(s, a - 1), mitteVon(s, a), mitteVon(s, b), mitteVon(s, b + 1)];
  const m = m1 + 0.5 * q * (m2 - m0 + q * (2 * m0 - 5 * m1 + 4 * m2 - m3 + q * (3 * (m1 - m2) + m3 - m0)));
  const halb = halbVon(s, a) + (halbVon(s, b) - halbVon(s, a)) * q;
  return [m - halb, m + halb];
}
/** Das Wellenbild einer Aufnahme unter der eingestellten Hülle. */
function malePegelbild(g, z, m, f, blass) {
  if (!m.probe) return;
  const spalten = m.probe.werte.length / 2, mitte = OBEN + hoch(z) / 2;
  g.fillStyle = rgba(z.f.licht, blass ? 0.28 : 0.6);
  for (let x = 0; x < z.b; x += 1) {
    const c = Math.floor(x / z.b * f.zeit / m.probe.dauer * spalten);
    if (c >= spalten) break;
    const d = m.decke(x / z.b * f.zeit) * hoch(z) / 2, y1 = mitte - m.probe.werte[2 * c + 1] * d;
    g.fillRect(x, y1, 1, Math.max(1, mitte - m.probe.werte[2 * c] * d - y1));
  }
}
function griffe(z) {
  const m = modell(z), f = blick(z), o = ort(z), aus = [];
  const zeitGriff = (kennung, id, t, y, wertVon) => aus.push({ kennung, ids: [id], punkt: { x: klemme(t / f.zeit * z.b, 4, z.b - 4), y },
    rechne: (s, dx) => [[id, wertVon(klemme(t / f.zeit + dx / z.b, 0.0005, 1) * f.zeit)]] });
  if (m.zeit) { zeitGriff('ende', m.zeit.id, m.zeit.t, o.y(0.5), m.zeit.wertVon); aus[0].flaeche = true; }
  for (const w of m.weitere) zeitGriff(w.kennung, w.id, w.t, o.y(w.hoch), w.wertVon);
  if (m.anschlag && z.hat(m.anschlag.id)) {
    const { id, umgekehrt } = m.anschlag, a = z.anteil(id), lage = umgekehrt ? 1 - a : a;
    aus.push({ kennung: 'anschlag', ids: [id], punkt: { x: 5, y: o.y(0.5 + 0.44 * lage) },
      rechne: (s, dx, dy) => [[id, z.ausAnteil(id, s.a[0] + (umgekehrt ? 1 : -1) * dy / (0.44 * hoch(z)))]] });
  }
  return aus;
}

// ── Tonfahrt ────────────────────────────────────────────────────────────────────────────────────────────────────
const tonfahrt = {
  raster(g, z) {
    const m = modell(z), f = blick(z), o = ort(z);
    if (m.ton?.zeichnung) rasterZeichnung(g, z, m, f);
    else for (const t of zeitmarken(f.ton)) {
      senkrecht(g, z, t / f.ton, z.f.fein);
      if (z.b > 130 && t / f.ton < 0.8) schrift(g, z, zeitText(t), t / f.ton * z.b + 3, OBEN + 5);
    }
    for (const hz of [50, 100, 200, 400, 800, 1600, 3200]) {
      const y = logLage(hz, f.unten, f.oben);
      if (y < 0.04 || y > 0.9) continue;
      waagerecht(g, z, y, z.f.gitter);
      schrift(g, z, hz < 1000 ? String(hz) : `${String(hz / 1000).replace('.', ',')}k`, z.b - 4, o.y(y) - 2, 'right');
    }
  },
  kurve(g, z) {
    const m = modell(z), f = blick(z), an = Boolean(z.hand?.length) && !z.geist, n = Math.max(40, Math.round(z.b / 2));
    if (m.ton?.zeichnung) { maleZeichnung(g, z, m, f, z.geist ? '' : grundNote(m.ton.grund)); return; }
    const y = (t, x) => logLage(Math.max(1, x.hz(t)), f.unten, f.oben), laut = Math.max(...m.toene.map((x) => x.h(0.0005)), 0.05);
    // Das ganze Weg in einem Zug und blass, darüber so hell, wie der Ton an der Stelle noch klingt.
    const linie = (x) => Array.from({ length: n + 1 }, (_, i) => ({ x: i / n, y: klemme(y(i / n * f.ton, x), 0, 1) }));
    m.toene.forEach((x, k) => {
      const p = linie(x);
      zug(g, z, p, { a: 0.28, dick: 1, flaeche: k ? 0 : 0.1, farbe: farbeVon(z, an) });
      if (z.geist) return;
      const stufen = 18, je = Math.ceil(n / stufen);
      for (let i = 0; i < n; i += je) {
        const h = x.h((i + je / 2) / n * f.ton) / laut;
        if (h > 0.02) zug(g, z, p.slice(i, Math.min(n, i + je) + 1), { a: klemme(0.25 + 0.85 * Math.sqrt(h), 0, 1), dick: k ? 1.25 : 1.75, farbe: farbeVon(z, an) });
      }
    });
    if (z.geist || !m.ton) return;
    // Unter der Linie steht die Note frei; ist dort kein Platz mehr, darüber.
    const linieY = ort(z).y(klemme(logLage(m.ton.grund, f.unten, f.oben), 0, 1)), wortY = linieY + 12 <= z.h - UNTEN - 1 ? linieY + 12 : linieY - 5;
    schrift(g, z, grundNote(m.ton.grund), z.b * 0.55, wortY, 'left', rgba(z.f.mess, 0.95));
    for (const q of tonGriffe(z)) punkt(g, z, q.punkt.x, q.punkt.y, z.greift === q.kennung);
  },
  /** Der Ton, den der Schwinger gerade spielt. */
  jetzt(g, z) {
    const { innen, schlag: s } = z.live, f = blick(z), t = (s?.seit ?? Infinity) / 1000, x = modell(z).ton?.zeichnung ? zeitStelle(f, t) : t / f.ton;
    if (!(innen?.tonHz > 0) || !(innen.huelle > 0.004) || x > 1) return;
    jetztPunkt(g, z, x * z.b, ort(z).y(klemme(logLage(innen.tonHz, f.unten, f.oben), 0, 1)));
  },
  griffe: (z) => tonGriffe(z),
  // Gezeichnet haben die Punkte keinen Knopf unter sich: Die Tasten erreichen sie im Bild, das Rad biegt die Linie unter dem Zeiger.
  tasten: (z) => Boolean(modell(z).ton?.zeichnung),
  rad(z, x) { const m = modell(z); return m.ton?.zeichnung ? bogenBei(m, blick(z), x / z.b) : null; },
};
/** Der Grundton als Note mit den Cent daneben: So stimmt man die Trommel auf das Stück. */
function grundNote(hz) {
  const lage = 69 + 12 * Math.log2(hz / 440), note = Math.round(lage), cent = Math.round(100 * (lage - note));
  return note < 12 || note > 127 ? '' : `${notenName(note)}${cent ? ` ${cent > 0 ? '+' : '−'}${Math.abs(cent)}` : ''}`;
}
function tonGriffe(z) {
  const m = modell(z), f = blick(z), o = ort(z);
  if (m.ton?.zeichnung) return zeichenGriffe(z, m, f);
  return (m.ton?.griffe ?? []).map((q) => {
    const px = klemme(q.t / f.ton * z.b, 5, z.b - 5), ly = logLage(q.hz, f.unten, f.oben), ids = [q.x?.id, q.y?.id].filter((id) => id && z.hat(id));
    return { kennung: q.name, ids, flaeche: true, punkt: { x: px, y: o.y(klemme(ly, 0, 1)) }, rechne(s, dx, dy) {
      const aus = [];
      if (q.x && z.hat(q.x.id)) aus.push([q.x.id, q.x.wertVon(klemme(q.t / f.ton + dx / z.b, 0.004, 1) * f.ton)]);
      if (q.y && z.hat(q.y.id)) aus.push([q.y.id, q.y.wertVon(f.unten * (f.oben / f.unten) ** klemme(ly - dy / hoch(z), -0.05, 1.1))]);
      return aus;
    } };
  }).filter((q) => q.ids.length);
}

// ── Anschlag ────────────────────────────────────────────────────────────────────────────────────────────────────
const STOSS_S = 0.02, FS = 48000;
/** Der Stoß am Anfang als Schwingung über 20 ms: Impuls und Rauschen durch dasselbe Filter (Bandpass Q 0,7 oder Tiefpass). */
export function stossWelle({ menge, hz, t60, art, impuls }) {
  const n = Math.round(STOSS_S * FS), w = 2 * Math.PI * Math.min(hz, 20000) / FS, alpha = Math.sin(w) / (2 * 0.7), c = Math.cos(w), a0 = 1 + alpha;
  const b = art === 'band' ? [alpha, 0, -alpha] : [(1 - c) / 2, 1 - c, (1 - c) / 2];
  const y = new Float32Array(n);
  let x1 = 0, x2 = 0, y1 = 0, y2 = 0;
  for (let i = 0; i < n; i += 1) {
    const x = (i === 0 ? impuls : 0) + RAUSCHEN[i & 2047] * 10 ** (-3 * i / FS / t60);
    const v = (b[0] * x + b[1] * x1 + b[2] * x2 + 2 * c * y1 - (1 - alpha) * y2) / a0;
    x2 = x1; x1 = x; y2 = y1; y1 = v;
    y[i] = v * menge;
  }
  return y;
}
const anschlagzeit = {
  raster(g, z) {
    waagerecht(g, z, 0.5, z.f.gitter);
    for (const t of [0.005, 0.01, 0.015]) { senkrecht(g, z, t / STOSS_S, z.f.fein); if (t === 0.01) schrift(g, z, zeitText(t), z.b / 2 + 3, OBEN + 5); }
  },
  kurve(g, z) {
    const m = modell(z), n = Math.max(60, Math.round(z.b)), an = Boolean(z.hand?.length) && !z.geist;
    // Der Ton ohne seinen Stoß: dünn dahinter, damit man sieht, wovor der Anschlag steht.
    const { y } = wellenzug({ ...m, rausch: null, klick: null }, STOSS_S, n);
    zug(g, z, Array.from(y, (v, i) => ({ x: i / (n - 1), y: 0.5 + 0.4 * v })), { a: m.klick ? 1 : 0.5, dick: m.klick ? 1.5 : 1, flaeche: m.klick ? 0.08 : 0, boden: 0.5, farbe: farbeVon(z, m.klick && beruehrt(z, 'kick.secondPulse')) });
    if (m.klick) {
      const p = Array.from({ length: n }, (_, i) => ({ x: i / (n - 1), y: 0.5 + 0.44 * klemme(m.klick(i / (n - 1) * STOSS_S), -1, 1) }));
      zug(g, z, p, { dick: 1.5, farbe: farbeVon(z, beruehrt(z, 'kick.clickAmount')) });
    } else if (m.stoss && !z.geist) {
      const w = stossWelle(m.stoss), je = w.length / z.b, mitte = OBEN + hoch(z) / 2;
      g.fillStyle = rgba(farbeVon(z, an), 0.95);
      for (let x = 0; x < z.b; x += 1) {
        let u = 1, o = -1;
        for (let i = Math.floor(x * je); i <= Math.min(w.length - 1, Math.ceil((x + 1) * je)); i += 1) { u = Math.min(u, w[i]); o = Math.max(o, w[i]); }
        const y1 = mitte - klemme(o, -1, 1) * 0.46 * hoch(z);
        g.fillRect(x, y1, 1, Math.max(1, mitte - klemme(u, -1, 1) * 0.46 * hoch(z) - y1));
      }
    }
    if (!z.geist) for (const q of anschlagzeit.griffe(z)) punkt(g, z, q.punkt.x, q.punkt.y, z.greift === q.kennung);
  },
  griffe(z) {
    const id = z.r.menge, zweit = z.r.zweit, a = z.anteil(id);
    return [{ kennung: 'stoss', ids: [id, ...(zweit ? [zweit] : [])], flaeche: true, punkt: { x: 7, y: ort(z).y(0.5 + 0.44 * a) },
      rechne: (s, dx, dy) => [[id, z.ausAnteil(id, s.a[0] - dy / (0.44 * hoch(z)))], ...(zweit ? [[zweit, z.ausAnteil(zweit, s.a[1] + dx / z.b)]] : [])] }];
  },
  rad: (z) => z.r.zweit ?? null,
};

// ── Druck ───────────────────────────────────────────────────────────────────────────────────────────────────────
const kennBreite = (z) => Math.min(0.44, hoch(z) * 1.1 / z.b);
const druck = {
  raster(g, z) { waagerecht(g, z, 0.5, z.f.gitter); const q = kennBreite(z); senkrecht(g, z, q, z.f.gitter); senkrecht(g, z, q / 2, z.f.fein); },
  kurve(g, z) {
    const m = modell(z), q = kennBreite(z), form = m.toene[0]?.form ?? 1, anDruck = beruehrt(z, z.r.druck, z.r.art), anForm = beruehrt(z, z.r.form), n = Math.max(60, Math.round(z.b));
    const y = (v) => 0.5 + 0.43 * klemme(v, -1, 1);
    zug(g, z, Array.from({ length: 61 }, (_, i) => ({ x: q * i / 60, y: y(gedrueckt(2 * i / 60 - 1, m.druck, m.druckArt)) })), { farbe: farbeVon(z, anDruck), dick: anDruck ? 2 : 1.5 });
    const welle = (f) => Array.from({ length: n + 1 }, (_, i) => ({ x: q + (1 - q) * i / n, y: y(f(2 * i / n)) }));
    if (!z.geist && (m.druck > 0.1 || form > 1.02)) zug(g, z, welle((u) => 0.75 * former(u, 1)), { a: 0.45, dick: 1, strich: [2, 3], farbe: z.f.mess });
    zug(g, z, welle((u) => gedrueckt(0.75 * former(u, form), m.druck, m.druckArt)), { flaeche: 0.08, boden: 0.5, farbe: farbeVon(z, anDruck || anForm), dick: anDruck || anForm ? 2 : 1.5 });
  },
  griffe: (z) => [{ kennung: 'druck', ids: [z.r.druck, ...(z.r.form ? [z.r.form] : [])], flaeche: true, punkt: { x: z.b / 2, y: null },
    rechne: (s, dx, dy) => [[z.r.druck, z.ausAnteil(z.r.druck, s.a[0] - dy / 100)], ...(z.r.form ? [[z.r.form, z.ausAnteil(z.r.form, s.a[1] + dx / z.b)]] : [])] }],
};

// ── Klang ───────────────────────────────────────────────────────────────────────────────────────────────────────
const KLANG_DB = 42;
const dbHoehe = (v) => klemme(1 + 20 * Math.log10(Math.max(1e-5, v)) / KLANG_DB, 0, 1) * 0.93;
/** Die höchste Stelle der Kurve oder eines Teiltons steht oben. */
function teiler(k) {
  let spitze = 1e-3;
  for (let i = 0; i <= 80; i += 1) spitze = Math.max(spitze, k.kurve(k.von * (k.bis / k.von) ** (i / 80)));
  for (const l of k.linien) spitze = Math.max(spitze, l.pegel);
  return spitze * 1.02;
}
const schlagklang = {
  bleibt: true,
  raster(g, z) {
    const { von, bis } = modell(z).klang;
    for (const [hz, wort] of [[30], [50], [100, '100'], [200], [500], [1000, '1k'], [2000], [5000], [10000, '10k']]) {
      if (hz < von * 1.1 || hz > bis * 0.9) continue;
      const x = logLage(hz, von, bis);
      senkrecht(g, z, x, wort ? z.f.gitter : z.f.fein);
      if (wort && z.b > 130 && x * z.b < z.b - 26) schrift(g, z, wort, x * z.b + 3, OBEN + 5);
    }
    waagerecht(g, z, 0.5, z.f.fein);
  },
  kurve(g, z) {
    const m = modell(z), k = m.klang, t = teiler(k), n = Math.max(80, Math.min(260, Math.round(z.b / 2))), an = Boolean(z.hand?.length) && !z.geist;
    // Ohne eigenen Regler ist das Bild nur ein Blick auf den Klang: in Knochen wie jede Messung, ohne Griff.
    const farbe = z.r.nurBlick ? z.f.mess : farbeVon(z, an);
    const linie = (f) => Array.from({ length: n + 1 }, (_, i) => ({ x: i / n, y: dbHoehe(f(k.von * (k.bis / k.von) ** (i / n)) / t) }));
    if (k.zweite && !z.geist) zug(g, z, linie(k.zweite), { a: an ? 0.85 : 0.45, dick: 1, strich: [4, 3], farbe });
    if (!z.geist) {
      const o = ort(z), unten = o.y(0);
      for (const l of k.linien) {
        if (l.hz < k.von || l.hz > k.bis || dbHoehe(l.pegel / t) <= 0) continue;
        const x = logLage(l.hz, k.von, k.bis) * z.b;
        haar(g, x, o.y(dbHoehe(l.pegel / t)), x, unten, rgba(farbe, z.r.nurBlick || k.linien.length > 16 ? 0.4 : 0.85));
      }
    }
    zug(g, z, linie(k.kurve), { a: z.r.nurBlick ? 0.6 : 1, flaeche: z.r.nurBlick ? 0 : 0.1, farbe, dick: z.r.nurBlick ? 1 : an ? 1.75 : 1.5 });
    if (z.geist) return;
    for (const q of klangGriffe(z)) punkt(g, z, q.punkt.x, q.punkt.y, z.greift === q.kennung);
  },
  /** Das Lauteste jedes Bandes im letzten Schlag, seine höchste Stelle auf der Höhe der Kurve. */
  mess(g, z) {
    const s = z.live.schlag;
    if (!s) return;
    const { von, bis } = modell(z).klang, o = ort(z), a = bandVonHz(von), e = bandVonHz(bis);
    let oben = 1;
    for (let i = Math.max(0, Math.floor(a)); i < Math.min(BAENDER, e); i += 1) oben = Math.max(oben, s.baender[i]);
    if (oben < 40) return;
    g.beginPath();
    for (let x = 0; x <= z.b; x += 2) {
      const band = klemme(bandVonHz(von * (bis / von) ** (x / z.b)), 0, BAENDER - 1), i = Math.floor(band);
      const v = s.baender[i] + (s.baender[Math.min(BAENDER - 1, i + 1)] - s.baender[i]) * (band - i);
      // Am untersten Rand der Messung ist nichts zu hören: Dort fällt die Linie auf den Boden, auch bei einem leisen Schlag.
      g.lineTo(x, o.y(klemme(1 + (v - oben) / 255 * 96 / KLANG_DB, 0, 1) * 0.93 * klemme((v - 2) / 8, 0, 1)));
    }
    g.lineWidth = 1;
    g.strokeStyle = rgba(z.f.mess, 0.9);
    g.stroke();
    g.lineTo(z.b, o.y(0));
    g.lineTo(0, o.y(0));
    g.closePath();
    g.fillStyle = rgba(z.f.mess, 0.22);
    g.fill();
  },
  griffe: (z) => klangGriffe(z),
  rad: (z) => z.r.rad ?? null,
};
function klangGriffe(z) {
  if (z.r.nurBlick) return [];
  const m = modell(z), k = m.klang, t = teiler(k), o = ort(z);
  return k.griffe.filter((q) => z.hat(q.x.id)).map((q) => {
    const x = logLage(q.hz, k.von, k.bis), zweit = z.r.senkrecht?.[q.x.id];
    return { kennung: q.name, ids: [q.x.id, ...(zweit ? [zweit] : [])], flaeche: true, punkt: { x: klemme(x, 0, 1) * z.b, y: o.y(dbHoehe((q.linie ?? k.kurve(q.hz)) / t)) },
      rechne: (s, dx, dy) => [[q.x.id, q.x.wertVon(k.von * (k.bis / k.von) ** klemme(x + dx / z.b, 0, 1))], ...(zweit ? [[zweit, z.ausAnteil(zweit, s.a[1] - dy / 90)]] : [])] };
  });
}

// ── Pumpen ──────────────────────────────────────────────────────────────────────────────────────────────────────
const pumpen = {
  raster(g, z) {
    waagerecht(g, z, 0.03, z.f.gitter);
    waagerecht(g, z, 0.93, z.f.fein);
    for (const [x, wort] of [[0.125], [0.25], [0.375], [0.5, '1/4'], [0.625], [0.75], [0.875]]) { senkrecht(g, z, x, wort ? z.f.gitter : z.f.fein); if (wort) schrift(g, z, wort, x * z.b + 3, OBEN + 5); }
  },
  kurve(g, z) {
    const { tiefe, rueck } = modell(z).pumpen, viertel = 60 / z.live.bpm, n = 120, an = Boolean(z.hand?.length) && !z.geist;
    // Zwei Viertel: Jeder Schlag drückt den Nachhall weg, dann kommt er wieder.
    const p = (x) => 1 - tiefe * Math.exp(-3 * ((x * 2) % 1) * viertel / rueck);
    zug(g, z, Array.from({ length: n + 1 }, (_, i) => ({ x: i / n, y: 0.03 + 0.9 * p(Math.min(i / n, 0.99999)) })), { flaeche: 0.12, boden: 0.03, farbe: farbeVon(z, an), dick: an ? 2 : 1.5 });
  },
  /** Wie weit das Grollen gerade offen ist: Solange es klingt, wandert der Punkt mit dem Takt. */
  jetzt(g, z) {
    const { innen, tick } = z.live;
    if (!(innen?.huelle >= 0) || !Number.isFinite(tick)) return;
    const x = (tick % 1920) / 1920;
    jetztPunkt(g, z, x * z.b, ort(z).y(0.03 + 0.9 * klemme(innen.huelle, 0, 1)));
  },
  griffe: (z) => [{ kennung: 'pumpen', ids: [z.r.tiefe, z.r.rueck], flaeche: true, punkt: { x: z.b / 4, y: null },
    rechne: (s, dx, dy) => [[z.r.tiefe, s.w[0] + dy / hoch(z)], [z.r.rueck, z.ausAnteil(z.r.rueck, s.a[1] + dx / z.b)]] }],
};

// ── Kammer ──────────────────────────────────────────────────────────────────────────────────────────────────────
const KAMMER_TEIL = 0.66;
/** Mittlere Länge der sechs Kämme in Sekunden (`KAMM_44K1` in `thanatos.rs`). */
const KAMM_S = 1308.3 / 44100;
/** Nachhallzeit bei `hz`: Bei jedem Umlauf nimmt der Tiefpass der Dämpfung den Höhen etwas weg. */
export const nachhallBei = (hz, t60, daempf) => 3 * KAMM_S / (3 * KAMM_S / t60 + 0.5 * Math.log10(1 + (hz / daempf) ** 2));
/** Höhe eines Pegels im Raumbild: 60 dB von unten nach oben. */
const raumHoch = (db) => 0.03 + 0.9 * klemme(1 + db / 60, 0, 1);
const mengeDb = (menge) => 20 * Math.log10(Math.max(menge, 1e-3));
const kammer = {
  raster(g, z) {
    waagerecht(g, z, 0.03, z.f.gitter);
    const lang = raumFenster(z);
    for (const t of zeitmarken(lang)) { senkrecht(g, z, KAMMER_TEIL * t / lang, z.f.fein); if (z.b > 180 && t / lang < 0.8) schrift(g, z, zeitText(t), KAMMER_TEIL * t / lang * z.b + 3, OBEN + 5); }
  },
  kurve(g, z) {
    const { menge, t60, vor, daempf, tief } = modell(z).raum, lang = raumFenster(z), o = ort(z), unten = o.y(0.03);
    const laut = mengeDb(menge), stelle = (t) => KAMMER_TEIL * t / lang, blass = menge > 0.005 ? 1 : 0.35;
    const linie = (zeit) => [{ x: stelle(vor), y: 0.03 }, ...Array.from({ length: 41 }, (_, i) => { const t = vor + (lang - vor) * i / 40; return { x: stelle(t), y: raumHoch(laut - 60 * (t - vor) / zeit) }; })];
    const anZeit = beruehrt(z, z.r.zeit, z.r.menge), anVor = beruehrt(z, z.r.vor), anFilter = beruehrt(z, z.r.daempf, z.r.tief);
    zug(g, z, linie(t60), { a: blass, flaeche: 0.1, boden: 0.03, farbe: farbeVon(z, anZeit), dick: anZeit ? 1.75 : 1.5 });
    zug(g, z, linie(nachhallBei(6000, t60, daempf)), { a: 0.6 * blass, dick: 1, strich: [3, 3], farbe: farbeVon(z, beruehrt(z, z.r.daempf)) });
    if (!z.geist) {
      // Der Clap selbst, davor der Vorlauf.
      g.fillStyle = rgba(z.f.mess, 0.9);
      g.fillRect(0, o.y(0.93), 2, unten - o.y(0.93));
      if (vor > 0.001) {
        if (anVor) { g.fillStyle = rgba(z.f.hell, 0.14); g.fillRect(2, o.y(0.93), Math.max(0, stelle(vor) * z.b - 2), unten - o.y(0.93)); }
        haar(g, 2, o.y(0.12), stelle(vor) * z.b, o.y(0.12), rgba(farbeVon(z, anVor), anVor ? 1 : 0.6));
      }
      punkt(g, z, stelle(vor) * z.b, o.y(raumHoch(laut)), z.greift === 'raum');
    }
    // Rechts, was vom Raum übrig bleibt: Hochpass am Eingang, Dämpfung in der Schleife.
    const filter = Array.from({ length: 41 }, (_, i) => { const hz = 60 * (18000 / 60) ** (i / 40), h = tief > 0 ? (hz / tief) / Math.hypot(1, hz / tief) : 1; return { x: KAMMER_TEIL + (1 - KAMMER_TEIL) * i / 40, y: 0.03 + 0.8 * klemme(1 + 20 * Math.log10(h / Math.hypot(1, hz / daempf)) / 30, 0, 1) }; });
    zug(g, z, filter, { a: blass, flaeche: 0.1, boden: 0.03, farbe: farbeVon(z, anFilter), dick: anFilter ? 1.75 : 1.5 });
    if (z.geist) return;
    // Links läuft die Zeit, rechts steht die Tonhöhe: Dazwischen ist eine Fuge, und die rechte Hälfte hat ihre eigene Skala.
    const fuge = KAMMER_TEIL * z.b;
    g.fillStyle = rgba(z.f.grund, 1);
    g.fillRect(fuge - 2.5, 0, 5, z.h);
    for (const x of [fuge - 3, fuge + 3]) haar(g, x, OBEN, x, unten, z.f.gitter);
    for (const [hz, wort] of [[1000, '1k'], [10000, '10k']]) {
      const x = fuge + (1 - KAMMER_TEIL) * z.b * Math.log(hz / 60) / Math.log(18000 / 60);
      haar(g, x, OBEN, x, unten, z.f.fein);
      if (z.b > 180) schrift(g, z, wort, x - 3, OBEN + 5, 'right');
    }
  },
  /** Wo der Nachhall des letzten Schlags gerade steht. */
  jetzt(g, z) {
    const x = KAMMER_TEIL * (z.live.schlag?.seit ?? Infinity) / 1000 / raumFenster(z);
    if (x <= KAMMER_TEIL) haar(g, x * z.b, OBEN, x * z.b, z.h - UNTEN, rgba(z.f.jetzt, 0.9));
  },
  griffe: (z) => {
    const { menge, vor } = modell(z).raum, lang = raumFenster(z), o = ort(z);
    return [{ kennung: 'raum', ids: [z.r.vor, z.r.menge], flaeche: true, breite: 2 * KAMMER_TEIL * z.b, punkt: { x: KAMMER_TEIL * vor / lang * z.b, y: o.y(raumHoch(mengeDb(menge))) },
      rechne: (s, dx, dy) => [[z.r.vor, s.w[0] + dx / (KAMMER_TEIL * z.b) * lang * 1000], [z.r.menge, mengeAus(mengeDb(s.w[1]) - 60 * dy / (0.9 * hoch(z)))]] },
    { kennung: 'raumfilter', ids: [z.r.daempf, z.r.tief], flaeche: true, breite: 2 * (1 - KAMMER_TEIL) * z.b, punkt: { x: z.b, y: null },
      rechne: (s, dx, dy) => [[z.r.daempf, z.ausAnteil(z.r.daempf, s.a[0] + dx / (0.5 * z.b))], [z.r.tief, z.ausAnteil(z.r.tief, s.a[1] - dy / 100)]] }];
  },
  rad: (z) => z.r.zeit,
};
/** Unter −58 dB ist der Raum aus. */
const mengeAus = (db) => (db <= -58 ? 0 : 10 ** (Math.min(0, db) / 20));
/** Das Zeitfenster des Raums: bis er auf −40 dB gefallen ist. */
const raumFenster = (z) => { const { t60, vor } = modell(z).raum; return [0.1, 0.2, 0.5, 1, 2, 4, 6].find((t) => t >= vor + 0.7 * t60) ?? 6; };

// ── Blech ───────────────────────────────────────────────────────────────────────────────────────────────────────
/** Die Welle der Tafel mit gerundeten Stufen (`thanatos.rs`): 31 Stufen je Seite, eingeblendet mit dem Regler. Gezeigt sind acht. */
const blech = {
  raster(g, z) { for (let k = 1; k < 8; k += 1) waagerecht(g, z, k / 8, z.f.fein); },
  kurve(g, z) {
    const r = z.wert(z.r.raster), n = Math.max(80, Math.round(z.b * 1.5)), an = beruehrt(z, z.r.raster, z.r.tafel), breit = Math.round(z.wert(z.r.tafel)) === 1;
    const roh = (x) => 0.5 + 0.3 * Math.sin(2 * Math.PI * (breit ? 1.5 : 2.5) * x) + 0.16 * Math.sin(2 * Math.PI * (breit ? 4.2 : 6.4) * x + 1);
    // Abgetastet und gehalten: Zwischen zwei Werten steht die Welle, je mehr Raster, desto fester.
    const halten = 26, welle = (x) => { const q = (v) => v + r * (Math.round(v * 8) / 8 - v), h = Math.floor(x * halten) / halten, glatt = q(roh(x)); return glatt + 0.5 * r * (q(roh(h)) - glatt); };
    if (!z.geist && r > 0.02) zug(g, z, Array.from({ length: n + 1 }, (_, i) => ({ x: i / n, y: roh(i / n) })), { a: 0.45, dick: 1, strich: [2, 3], farbe: z.f.mess });
    zug(g, z, Array.from({ length: n + 1 }, (_, i) => ({ x: i / n, y: klemme(welle(i / n), 0, 1) })), { farbe: farbeVon(z, an), dick: an ? 2 : 1.5, flaeche: 0.07 });
  },
  griffe: (z) => [{ kennung: 'raster', ids: [z.r.raster], flaeche: true, punkt: { x: z.b / 2, y: null }, rechne: (s, dx, dy) => [[z.r.raster, s.w[0] + (dx - dy) / 120]] }],
};

// ── Stärken ─────────────────────────────────────────────────────────────────────────────────────────────────────
/** Vier Anschläge: leise, mittel, fest, betont. */
const SCHLAEGE = Object.freeze([40, 80, 100, 127]);
const staerken = {
  raster(g, z) { waagerecht(g, z, 0.03, z.f.gitter); for (const x of [0.25, 0.5, 0.75]) senkrecht(g, z, x, z.f.fein); },
  kurve(g, z) {
    const faerbt = z.wert(z.r.faerbt), an = Boolean(z.hand?.length) && !z.geist, laut = SCHLAEGE.map((v) => anschlagLaut(z.wert, v / 127)), oben = Math.max(...laut, 1e-3);
    SCHLAEGE.forEach((v, i) => {
      // Je Anschlag ein kleiner Klang: so hoch, wie er laut ist, und so flach, wie er hell ist (`farbe_ab` in `probenspiel.rs`).
      const h = 0.03 + 0.88 * klemme(1 + 20 * Math.log10(laut[i] / oben) / 26, 0.02, 1), x = v / 127, hell = faerbt * (x - 0.787) * (x < 0.787 ? 1.27 : 4.69);
      const fall = 1.35 * 2 ** (-1.6 * hell - 0.8 * (x - 0.787)), p = Array.from({ length: 21 }, (_, k) => ({ x: (i + 0.1 + 0.8 * k / 20) / 4, y: 0.03 + (h - 0.03) * Math.exp(-fall * k / 20) }));
      zug(g, z, [{ x: p[0].x, y: 0.03 }, ...p, { x: p[20].x, y: 0.03 }], { a: 0.5 + 0.5 * x, flaeche: 0.12, farbe: farbeVon(z, an) });
      // Ohne „Dämpfen“ klingt ein Schlag unter dem nächsten weiter, mit ihm endet er dort.
      if (i < 3 && z.r.daempft && z.wert(z.r.daempft) < 0.5) zug(g, z, Array.from({ length: 21 }, (_, k) => ({ x: (i + 0.9 + k / 20) / 4, y: 0.03 + (h - 0.03) * Math.exp(-fall * (1 + 1.25 * k / 20)) })), { a: 0.45, dick: 1, strich: [3, 3], farbe: z.f.licht });
    });
  },
  griffe: (z) => [{ kennung: 'staerken', ids: [z.r.anschlag, z.r.faerbt], flaeche: true, punkt: { x: z.b / 2, y: null },
    rechne: (s, dx, dy) => [[z.r.anschlag, s.w[0] - dy / 90], [z.r.faerbt, s.w[1] + dx / (0.5 * z.b)]] }],
};

// ── Kit ─────────────────────────────────────────────────────────────────────────────────────────────────────────
const kit = {
  raster(g, z) { waagerecht(g, z.r.lage ? ueberLeiste(z) : z, 0.03, z.f.gitter); },
  kurve(g, ganz) {
    // Die Stimmung des ganzen Kits steht als Leiste darunter.
    if (ganz.r.lage) tonleiste(g, ganz, ganz.r.lage);
    const z = ganz.r.lage ? ueberLeiste(ganz) : ganz, { r } = z, o = ort(z), boden = 0.03, akzent = r.akzent ? z.wert(r.akzent) : 0, anA = beruehrt(z, r.akzent, r.staerke);
    const pegel = r.akzent ? [60, 100, 127].map((v) => schlagpegel(v, akzent)) : [60, 100, 127].map((v) => anschlagLaut((id) => z.wert(id === 'sample.dynamics' ? r.staerke : id), v / 127));
    const ohne = r.akzent ? schlagpegel(127, 0) : null;
    [0, 1, 2].forEach((i) => {
      const x0 = (i + 0.2) / 3 * z.b, breit = 0.6 / 3 * z.b, y = (p) => o.y(boden + (0.82 - boden) * klemme(p, 0, 1)), oben = y(pegel[i]);
      // Je lauter, desto voller: Der Balken ist der Wert selbst, nicht der Körper unter einer Kurve.
      g.fillStyle = rgba(farbeVon(z, anA && i === 2), z.geist ? 0.12 : [0.45, 0.62, 0.8][i]);
      g.fillRect(x0, oben, breit, o.y(boden) - oben);
      if (z.geist) return;
      haar(g, x0, oben, x0 + breit, oben, rgba(farbeVon(z, anA), 1));
      if (z.b >= 100) schrift(g, z, ['leise', 'fest', r.akzent ? 'Akzent' : 'hart'][i], x0 + breit / 2, oben - 4, 'center');
      // Was der Akzent dem festen Schlag gleicher Stärke voraus hat.
      if (i === 2 && ohne !== null && akzent > 0.01) { const m = y(ohne); g.fillStyle = rgba(z.f.jetzt, 0.85); g.fillRect(x0, oben, breit, Math.max(1.5, m - oben)); }
    });
  },
  griffe: (z) => [{ kennung: 'kit', ids: [z.r.akzent ?? z.r.staerke, ...(z.r.lage ? [z.r.lage] : [])], flaeche: true, punkt: { x: z.b / 2, y: null },
    rechne: (s, dx, dy) => [[z.r.akzent ?? z.r.staerke, s.w[0] - dy / 90], ...(z.r.lage ? [[z.r.lage, z.ausAnteil(z.r.lage, s.a[1] + dx / z.b)]] : [])] }],
};

/** Ein Bild, unter dem die Stimmung als Leiste steht, wenn sein Modul sie führt (`r.lage`). */
const mitStimmung = (bild) => {
  const kurz = (z) => (z.r.lage ? ueberLeiste(z) : z), aus = { ...bild, kurve(g, z) { if (z.r.lage) tonleiste(g, z, z.r.lage); bild.kurve(g, kurz(z)); }, griffe: (z) => bild.griffe(kurz(z)) };
  for (const k of ['raster', 'mess', 'jetzt']) aus[k] = (g, z) => bild[k](g, kurz(z));
  return aus;
};
for (const [kennung, bild] of Object.entries({ schlag: mitStimmung(schlag), tonfahrt, anschlagzeit, druck, schlagklang, pumpen, kammer, blech, staerken, kit })) bildAnmelden(kennung, bild);
