// Die Bilder der Module von Kokytos: Jedes zeigt, was seine Regler an der Aufnahme ändern.
//
//   schnipselteil   der gewählte oder klingende Schnipsel groß: Start und Länge sind Griffe, der Pfeil sagt die Richtung
//   tastenweg       was ein Druck auf die Taste macht: Anstieg, Halten, Ausklang; dünn derselbe Ton leise gespielt
//   kehle           die Obertöne des Tons unter der Form der Kehle; darunter, wie lang der Schnipsel dabei wird; mit „Synth“
//                   die Bänder, durch die das Wort den Akkord formt, der Hauch als Korn darin, darüber der gemessene Pegel;
//                   mit „Chor“ dasselbe, nur singt jeden Oberton eine kleine Gruppe, die nie genau gleich hoch steht;
//                   mit „Rau“ wachsen zwischen den Obertönen die des halben Tons
//   chorfaecher     wer singt und wo er steht: vorn der erste, dahinter die übrigen zwischen links und rechts
//   stottertakt     ein Takt: die Zellen des Stotterns, so voll wie das Tor offen ist; dahinter die gemessene Schwingung
//   koernung        eine Welle, wie die Körnung sie rastert; singt der Stimmkern, steht davor der Zischlaut, so laut wie „Atem“
import { BAENDER } from './abgriff.js';
import { STOTTER_TAKTE, ausschlag, hoerbar, huelleBei, schleifenTakte, stueck } from './geraet-bild-schnipsel.js';
import { hzZuX } from './geraet-klangbild.js';
import { bildAnmelden, bildWerkzeug } from './geraet-modulbild.js';
import { SINGHARMONIEN, SINGLEITERN, harmonieton, leiterton } from './singleiter.js';
import { streuwert } from './streuung.js';

const { OBEN, UNTEN, satt, zug, haar, senkrecht, waagerecht, schrift, punkt, jetztPunkt, beruehrt, rgba, ort, dbY } = bildWerkzeug;
const klemme = (w, a = 0, b = 1) => Math.min(b, Math.max(a, w));
const glatt = (x) => { const t = klemme(x); return t * t * (3 - 2 * t); };

// ── Rechnung ────────────────────────────────────────────────────────────────────────────────────────────────────
/** Wie laut ein Anschlag spielt; `v` 0..1, 0,787 ist der gewohnte. */
export const anschlagPegel = (v, staerke) => 1 - staerke + staerke * (v / 0.787) ** 1.4;

/** Wie Tonhöhe und Kehle klingen: `ton` und `form` in Halbtönen, `dauer` als Anteil der aufgenommenen; `synth`: ein Synth oder der
 * Chor der Klangbank spricht das Wort, beide durch dieselben Bänder. */
export function kehlenlage({ wiedergabe, ton, kehle, spielart, rueckwaerts }) {
  const singt = wiedergabe >= 2 && spielart !== 2 && !rueckwaerts;
  return { ton, form: singt ? kehle : ton, dauer: wiedergabe === 0 && spielart !== 2 ? 2 ** (-ton / 12) : 1, singt, synth: singt && wiedergabe >= 3 };
}
/** Die zwanzig Bänder, durch die das Wort spricht, von 110 Hz bis 10 kHz in gleichen Schritten: `[unten, Mitte, oben]` in Hertz (`kern.rs`). */
const BANDSCHRITT = (10000 / 110) ** (1 / 19);
export const SPRECHBAENDER = Object.freeze(Array.from({ length: 20 }, (_, k) => { const mitte = 110 * BANDSCHRITT ** k; return Object.freeze([mitte / BANDSCHRITT ** 0.5, mitte, mitte * BANDSCHRITT ** 0.5]); }));
/** Wo die Sänger neben dem ersten im Bild stehen, −1 links bis 1 rechts (`kokytos_chor.rs`). */
export function saengerPlaetze(saenger) {
  const andere = Math.min(7, Math.max(0, Math.round(saenger) - 1));
  return Array.from({ length: andere }, (_, j) => (andere === 1 ? 0 : andere === 2 ? 1.1 * j - 0.55 : 1.7 * j / (andere - 1) - 0.85));
}
/** Die Form der Kehle, ein offenes „a“ um `verschoben` Halbtöne gerückt, 0..1. */
const FORMANTEN = Object.freeze([[730, 130, 1], [1090, 150, 0.72], [2440, 260, 0.4], [3400, 340, 0.26]]);
export function kehlenform(hz, verschoben) {
  const f = hz / 2 ** (verschoben / 12);
  return klemme(FORMANTEN.reduce((a, [mitte, breit, hoch]) => a + hoch / (1 + ((f - mitte) / breit) ** 2), 0.05 / (1 + (f / 1200) ** 2)));
}

/** Ob diese Harmonie Grundton und Leiter braucht; Oktaven liegen überall gleich. */
export const brauchtLeiter = (harmonie) => (SINGHARMONIEN[harmonie] ?? [0]).some((s) => s % 7 !== 0);
/** Der Grundton, wie ihn das Bild und der Stimmkern vor der „Tonhöhe“ brauchen (`tonfang` in `kokytos.rs`): So liegt in der Leiter, was klingt. */
export const grundVorTonhoehe = (grund, tonhoehe) => (grund - Math.round(tonhoehe) + 48) % 12;
/** Eine schief gesungene Zeile zum Zeigen: vier Töne von je 0,45 s, keiner getroffen, mit Rutschen und Vibrato. */
const ZEILE = Object.freeze([57.35, 59.6, 61.4, 58.65]), TON_S = 0.45, TASTE = 60;
function zeileBei(t) {
  const i = Math.min(ZEILE.length - 1, Math.floor(t / TON_S)), drin = t - i * TON_S, vor = ZEILE[Math.max(0, i - 1)];
  return { mitte: vor + (ZEILE[i] - vor) * glatt(drin / 0.09), schwankt: 0.22 * Math.sin(2 * Math.PI * 5.5 * t) * klemme((drin - 0.12) * 6) };
}
/**
 * Dieselbe Zeile, wie der Stimmkern sie zieht (`kern.rs`, `kokytos.rs`): je Punkt `[gesungen, klingend, Ton, von dem aus Harmonien zählen]`. `natur`
 * stellt, wie viel vom eigenen Schwanken bleibt, `vibrato` (Cent) und `tempo` (Hz) das zugegebene. Bei „Synth“ singt immer die Taste.
 */
export function tonfanglinie({ fang, grund, leiter, art, natur = 1, vibrato = 0, tempo = 5.5, synth = false }, n = 180) {
  const dt = ZEILE.length * TON_S / n, stufen = SINGLEITERN[leiter] ?? SINGLEITERN[0], t95 = 0.4 * (1 - fang) ** 3, h = 0.4 + 0.6 * fang;
  let weg = 0, ziel = 0;
  return Array.from({ length: n + 1 }, (_, i) => {
    const t = i * dt, { mitte, schwankt } = zeileBei(t), roh = mitte + schwankt, eigen = mitte + natur * schwankt;
    // „Stimme“ blendet das Vibrato nach 0,2 s ein, „Synth“ schwingt sofort.
    const welle = 0.01 * vibrato * (synth ? 1 : klemme((t - 0.2) / 0.4)) * Math.sin(2 * Math.PI * tempo * t);
    if (synth) return [roh, TASTE + welle, TASTE];
    if (art === 1) return [roh, TASTE + (1 - h * h) * natur * schwankt + welle, TASTE];
    if (!(fang > 0)) return [roh, eigen + welle, Math.round(eigen)];
    const neu = leiterton(stufen, grund, eigen, ziel), wechsel = Math.abs(neu - ziel) > 0.01;
    ziel = neu;
    weg = t95 < 0.0005 || (wechsel && t95 < 0.03) ? ziel - eigen : weg + (1 - Math.exp(-3 * dt / t95)) * (ziel - eigen - weg);
    return [roh, eigen + weg + welle, ziel];
  });
}

/** Ein Takt mit seinen Zellen: Anfang und Ende jedes klingenden Stücks, 0..1. */
export function zellen({ stottern, tor, spielart, grenzen, frames, takte }) {
  const zelle = STOTTER_TAKTE[Math.round(stottern)] ?? 0, offen = tor >= 0.995 ? 1 : tor;
  if (zelle > 0) return Array.from({ length: Math.round(1 / zelle) }, (_, i) => [i * zelle, (i + offen) * zelle]);
  if (spielart !== 2 || !grenzen?.length) return [[0, 1]];
  // In der Schleife schließt das Tor nach einem Teil jedes Schnipsels; gezeigt ist ihr erster Takt.
  const aus = [], runden = Math.max(1, Math.ceil(1 / takte));
  for (let r = 0; r < runden; r += 1) grenzen.forEach((_, i) => {
    const [von, bis] = stueck(grenzen, i, frames).map((g) => (r + g / frames) * takte);
    if (von < 1 - 1e-6) aus.push([von, Math.min(1, von + offen * (bis - von))]);
  });
  return aus;
}

/** Eine Welle (−1 bis 1), wie die Körnung sie rastert, an `n` Stellen; eine Schwingung hat hier 220 Frames. */
export function koernen(k, n = 240) {
  const je = 1 / (1 + 15 * k * k), stufe = 2 ** (10 * k) / 32768, misch = Math.min(1, 10 * k);
  let phase = 1, halt = 0;
  return Array.from({ length: n }, (_, i) => {
    const u = i / n, x = 0.78 * Math.sin(2 * Math.PI * u) + 0.2 * Math.sin(6 * Math.PI * u + 0.7);
    if (k <= 0.0005) return x;
    phase += je;
    if (phase >= 1) { phase -= 1; halt = Math.round(x / stufe) * stufe; }
    return x + misch * (halt - x);
  });
}

/** Wie laut „S“ und Atem gegen den Ton klingen (1: wie aufgenommen); „Synth“ und „Chor“ rechnen die Dezibel halb und nicht unter −24. */
export const zischpegel = (db, synth = false) => 10 ** ((synth ? 0.5 * Math.max(-24, db) : db) / 20);

// ── Der Schnipsel ───────────────────────────────────────────────────────────────────────────────────────────────
const zahlMs = (s) => (s < 1 ? `${Math.round(1000 * s)} ms` : `${s.toFixed(2).replace('.', ',')} s`);
/** Der Schnipsel im Bild: in „Ton“ der gewählte, sonst der zuletzt gewählte; in der Schleife die ganze Aufnahme. */
function teil(z) {
  // Eine neue Aufnahme, andere Grenzen, eine andere Wahl: Der Zähler ändert sich, und die Wand malt neu.
  z.wert(z.r.fassung);
  const m = z.r.stoff.material(), w = z.r.stoff.welle();
  if (!m || !w) return null;
  const schleife = Math.round(z.wert(z.r.art)) === 2, i = z.r.stoff.gewaehlt();
  const [von, bis] = schleife ? [0, m.frames] : stueck(m.grenzen, i, m.frames);
  return { m, w, i, von, bis, schleife, hoert: schleife ? [von, bis] : hoerbar([von, bis], z.wert(z.r.start), z.wert(z.r.laenge)) };
}
const schnipselteil = {
  raster(g, z) { waagerecht(g, z, 0.5, z.f.fein); },
  kurve(g, z) {
    const t = teil(z);
    if (!t) { if (!z.geist) schrift(g, z, 'noch keine Aufnahme', z.b / 2, z.h / 2 + 3, 'center'); return; }
    const o = ort(z), lang = Math.max(1, t.bis - t.von), auf = (f) => (f - t.von) / lang * z.b, mitte = o.y(0.5), halb = (z.h - OBEN - UNTEN) / 2 - 1;
    const [ab, bis] = t.hoert.map(auf);
    if (z.geist) { for (const x of [ab, bis]) haar(g, klemme(x, 0.5, z.b - 0.5), OBEN, klemme(x, 0.5, z.b - 0.5), z.h - UNTEN, rgba(z.f.licht, 0.4)); return; }
    // Die Aufnahme ist gemessen, also Knochen; was klingt, ist kräftig, das Abgeschnittene blass.
    const je = lang / z.b, balken = (x0, x1, farbe, a) => {
      g.fillStyle = rgba(farbe, a);
      g.beginPath();
      for (let x = Math.floor(x0); x < x1; x += 1) {
        const a0 = Math.max(x, x0), a1 = Math.min(x + 1, x1), [tal, spitze] = huelleBei(t.w, t.m.ab + t.von + a0 * je, t.m.ab + t.von + a1 * je);
        const hoch = halb * ausschlag(spitze, t.w.hoechst), tief = -halb * ausschlag(tal, t.w.hoechst);
        g.rect(a0, mitte - Math.max(0.5, hoch), a1 - a0, Math.max(0.5, hoch) + Math.max(0.5, tief));
      }
      g.fill();
    };
    balken(0, ab, z.f.mess, 0.2);
    balken(ab, bis, z.f.mess, 0.78);
    balken(bis, z.b, z.f.mess, 0.2);
    if (t.schleife) return;
    const r = z.r, an = [beruehrt(z, r.start), beruehrt(z, r.laenge)];
    for (const [x, hand] of [[ab, an[0]], [bis, an[1]]]) {
      const q = klemme(x, 1, z.b - 1);
      g.fillStyle = rgba(hand ? z.f.hell : z.f.licht, 1);
      g.fillRect(q - (hand ? 1 : 0.5), OBEN - 2, hand ? 2 : 1, z.h - OBEN - UNTEN + 2);
      punkt(g, z, klemme(x, 3, z.b - 3), mitte, z.greift === (x === ab ? 'start' : 'laenge'));
    }
    // Die Richtung: kleine Winkel am unteren Rand, so weit wie der klingende Teil.
    const rueck = z.wert(r.richtung) >= 0.5, yy = z.h - UNTEN - 3, farbe = rgba(beruehrt(z, r.richtung) ? z.f.hell : z.f.licht, 0.9);
    g.strokeStyle = farbe;
    g.lineWidth = 1.25;
    g.beginPath();
    for (let x = ab + 9; x < bis - 7; x += Math.max(14, (bis - ab) / 7)) { const v = rueck ? 1 : -1; g.moveTo(x + 2.5 * v, yy - 3); g.lineTo(x, yy); g.lineTo(x + 2.5 * v, yy + 3); }
    g.stroke();
    if (z.b > 120) schrift(g, z, `${t.i + 1} · ${zahlMs((t.hoert[1] - t.hoert[0]) / t.m.rate)}`, z.b - 6, OBEN + 7, 'right', rgba(z.f.mess, 0.95));
  },
  /** Wo die Engine gerade liest, wenn dieser Schnipsel klingt. */
  jetzt(g, z) {
    const e = z.live.innen?.eigen, t = e && Number.isFinite(e[0]) ? teil(z) : null;
    if (!t) return;
    const f = e[0] * t.m.frames;
    if (f < t.von || f > t.bis) return;
    const x = (f - t.von) / Math.max(1, t.bis - t.von) * z.b, o = ort(z);
    g.fillStyle = rgba(z.f.jetzt, 1);
    g.fillRect(klemme(x, 1, z.b - 1) - 1, OBEN, 2, z.h - OBEN - UNTEN);
    jetztPunkt(g, z, klemme(x, 4, z.b - 4), o.y(0.5));
  },
  griffe(z) {
    const t = teil(z);
    if (!t || t.schleife) return [];
    const r = z.r, lang = Math.max(1, t.bis - t.von), [ab, bis] = t.hoert.map((f) => (f - t.von) / lang * z.b), y = ort(z).y(0.5);
    // Der Anfang lässt das Ende stehen: Die Länge zählt ab dem Start.
    return [
      { kennung: 'start', ids: [r.start, r.laenge], flaeche: true, breite: 2 * Math.max(12, bis - ab), punkt: { x: klemme(ab, 3, z.b - 3), y },
        rechne(s, dx) { const s0 = klemme(s.w[0] + dx / z.b, 0, 0.95), ende = s.w[0] + s.w[1] * (1 - s.w[0]); return [[r.start, s0], [r.laenge, klemme((ende - s0) / (1 - s0), 0.02, 1)]]; } },
      { kennung: 'laenge', ids: [r.laenge], flaeche: true, breite: 2 * Math.max(12, bis - ab), punkt: { x: klemme(bis, 3, z.b - 3), y },
        rechne: (s, dx) => [[r.laenge, klemme(s.w[0] + dx / z.b / Math.max(0.05, 1 - z.wert(r.start)), 0.02, 1)]] },
    ];
  },
};

// ── Die Taste ───────────────────────────────────────────────────────────────────────────────────────────────────
/** So viel der Breite gehört dem Anstieg, bis wohin die Taste liegt, und so viel dem Ausklang. */
const AN = 0.3, LIEGT = 0.64, AUS = 0.34;
function tastenPunkte(z, hoehe = 1) {
  const r = z.r, a = z.anteil(r.a) * AN, halten = Math.round(z.wert(r.halten)), ganz = halten === 1;
  // „ganz“: Die Taste wird nur getippt, der Schnipsel spielt bis an sein Ende und endet dort mit dem Schnitt.
  const ende = ganz ? 0.9 : LIEGT, aus = ganz ? 0.02 : Math.max(0.012, z.anteil(r.r) * AUS), y = (v) => 0.14 + 0.8 * v * hoehe;
  const p = Array.from({ length: 17 }, (_, i) => ({ x: a * i / 16, y: y(a > 0.004 ? glatt(i / 16) : 1) }));
  p.push({ x: ende, y: y(1) });
  for (let i = 1; i <= 20; i += 1) p.push({ x: ende + aus * i / 20, y: y(Math.exp(-3.6 * i / 20) * (1 - i / 20 * 0.4)) });
  p.push({ x: ende + aus, y: y(0) });
  return { p, a, ende, aus, halten, y };
}
const tastenweg = {
  raster(g, z) { waagerecht(g, z, 0.14, z.f.gitter); senkrecht(g, z, LIEGT, z.f.fein); },
  kurve(g, z) {
    const r = z.r, k = tastenPunkte(z), o = ort(z), laut = beruehrt(z, r.anschlag);
    zug(g, z, k.p, { flaeche: 0.1 });
    if (z.geist) return;
    // Derselbe Ton leise gespielt (Anschlag 45): Der Abstand ist, was „Anschlag“ ausmacht.
    const leise = klemme(anschlagPegel(45 / 127, z.wert(r.anschlag)));
    if (leise < 0.98 || laut) zug(g, z, tastenPunkte(z, leise).p, { a: laut ? 1 : 0.5, dick: laut ? 1.75 : 1, farbe: laut ? z.f.hell : z.f.licht });
    if (beruehrt(z, r.a)) zug(g, z, k.p.slice(0, 17), { farbe: z.f.hell, dick: 2.25 });
    if (beruehrt(z, r.r) && k.halten !== 1) zug(g, z, k.p.slice(17), { farbe: z.f.hell, dick: 2.25 });
    // Unten die Taste: So lange liegt der Finger.
    const hand = beruehrt(z, r.halten), bis = k.halten === 1 ? 0.12 : LIEGT;
    g.fillStyle = rgba(hand ? z.f.hell : z.f.licht, hand ? 0.95 : 0.6);
    g.fillRect(0, o.y(0.075), bis * z.b, 3);
    if (k.halten === 2) {
      // „wiederholen“: Solange die Taste liegt, beginnt der Schnipsel immer wieder von vorn.
      for (const x of [LIEGT / 3, 2 * LIEGT / 3]) haar(g, x * z.b, o.y(k.y(0.94)), x * z.b, o.y(0.14), rgba(hand ? z.f.hell : z.f.licht, 0.75));
    }
    punkt(g, z, o.x(Math.max(0.012, k.a)), o.y(k.y(1)), z.greift === 'a');
    if (k.halten !== 1) punkt(g, z, o.x(k.ende + k.aus), o.y(k.y(0)), z.greift === 'r');
  },
  jetzt(g, z) {
    const w = z.live.innen?.huelle;
    if (!Number.isFinite(w) || w <= 0.002 || !z.live.lebt) return;
    // Nur die Höhe ist gemessen: eine Marke am linken Rand, keine erfundene Stelle in der Zeit.
    const o = ort(z), y = o.y(tastenPunkte(z).y(klemme(w)));
    g.fillStyle = rgba(z.f.jetzt, 1);
    g.fillRect(0, y - 1, z.b, 1.25);
  },
  griffe(z) {
    const r = z.r, k = tastenPunkte(z), o = ort(z);
    return [
      { kennung: 'a', ids: [r.a], punkt: { x: o.x(k.a), y: o.y(k.y(1)) }, rechne: (s, dx) => [[r.a, z.ausAnteil(r.a, s.a[0] + dx / (AN * z.b))]] },
      ...(k.halten === 1 ? [] : [{ kennung: 'r', ids: [r.r], punkt: { x: o.x(k.ende + k.aus), y: o.y(k.y(0)) }, rechne: (s, dx) => [[r.r, z.ausAnteil(r.r, s.a[0] + dx / (AUS * z.b))]] }]),
    ];
  },
};

// ── Ton und Kehle ───────────────────────────────────────────────────────────────────────────────────────────────
const HZ_VON = 90, HZ_WEIT = Math.log(6500 / 90), hzX = (hz) => Math.log(hz / HZ_VON) / HZ_WEIT;
/** Darunter liegt der Streifen der Dauer. */
const FORM_UNTEN = 0.2;
/** Wo eine Höhe 0..1 über dem Streifen der Dauer steht; die Säulen lassen den Zahlen darüber Platz. */
const formY = (v, hoch = 0.92) => FORM_UNTEN + (hoch - FORM_UNTEN) * v, SAEULE_HOCH = 0.84;
const lageVon = (z) => kehlenlage({ wiedergabe: Math.round(z.wert(z.r.wiedergabe)), ton: z.wert(z.r.ton), kehle: z.wert(z.r.kehle), spielart: Math.round(z.wert(z.r.art)), rueckwaerts: z.wert(z.r.richtung) >= 0.5 });
/** Ein Band als Säule: linker und rechter Rand im Bild, `null` außerhalb. */
const saeule = (z, [unten, mitte, oben]) => (mitte > 6500 ? null : [Math.max(0, hzX(unten) * z.b) + 0.5, Math.min(1, hzX(oben)) * z.b - 0.5]);
/** So weit (px) stehen drei Sänger bei „Chor“ neben jedem Oberton; der Synth trifft ihn genau. */
const CHORBREITE = Object.freeze([-1.5, 0, 1.5]), GENAU = Object.freeze([0]);
/** „Synth“ und „Chor“: Das Wort öffnet je Band eine Säule. Darin stehen die Obertöne der Taste; der Hauch ersetzt sie durch Rauschen. */
function maleSprechbaender(g, z, l, grund) {
  const { r, wert } = z, stimmen = Math.round(wert(r.wiedergabe)) === 4 ? CHORBREITE : GENAU, kraft = stimmen === GENAU ? 1 : 0.62, o = ort(z), boden = o.y(FORM_UNTEN), hauch = klemme(wert(r.hauch)), anTon = beruehrt(z, r.ton), anHauch = beruehrt(z, r.hauch), anKehle = beruehrt(z, r.kehle);
  for (const band of SPRECHBAENDER) {
    const s = saeule(z, band);
    if (!s) continue;
    const [x0, x1] = s, oben = o.y(formY(kehlenform(band[1], l.form), SAEULE_HOCH));
    g.fillStyle = rgba(anKehle ? z.f.hell : z.f.licht, z.geist ? 0.4 : 1);
    g.fillRect(x0, oben - 0.75, x1 - x0, anKehle ? 2 : 1.5);
    if (z.geist) continue;
    g.fillStyle = rgba(z.f.licht, satt(0.1));
    g.fillRect(x0, oben, x1 - x0, boden - oben);
    for (let k = Math.max(1, Math.ceil(band[0] / grund)); hauch < 0.995 && k * grund < Math.min(6400, band[2]); k += 1) {
      const x = hzX(k * grund) * z.b;
      if (x > 0) for (const v of stimmen) haar(g, x + v, boden, x + v, oben, rgba(anTon ? z.f.hell : z.f.licht, kraft * (anTon ? 1 : 0.8) * Math.min(1, 5 / k + 0.25) * (1 - hauch)));
    }
    if (hauch < 0.005) continue;
    g.fillStyle = rgba(anHauch ? z.f.hell : z.f.licht, 0.2 + 0.6 * Math.sqrt(hauch));
    for (let x = Math.ceil(x0); x < x1; x += 2) { const hoch = (boden - oben) * streuwert(x) * Math.sqrt(hauch); g.fillRect(x, boden - hoch, 1, hoch); }
  }
}
const kehle = {
  raster(g, z) {
    for (const [hz, wort] of [[100], [200], [500, '500'], [1000, '1k'], [2000], [5000, '5k']]) {
      const x = hzX(hz);
      haar(g, x * z.b, OBEN, x * z.b, ort(z).y(FORM_UNTEN), wort ? z.f.gitter : z.f.fein);
      if (!wort || z.b <= 130) continue;
      // Am rechten Rand steht die Zahl links von ihrem Strich, sonst schneidet das Bild sie ab.
      const passt = (1 - x) * z.b > 20;
      schrift(g, z, wort, x * z.b + (passt ? 3 : -3), OBEN + 5, passt ? 'left' : 'right');
    }
    waagerecht(g, z, FORM_UNTEN, z.f.gitter);
  },
  kurve(g, z) {
    const r = z.r, l = lageVon(z), o = ort(z), n = Math.max(60, Math.min(160, Math.round(z.b / 1.5)));
    const anTon = beruehrt(z, r.ton), anKehle = beruehrt(z, r.kehle) && l.singt, grund = 130.8 * 2 ** (l.ton / 12);
    if (l.synth) maleSprechbaender(g, z, l, grund);
    else zug(g, z, Array.from({ length: n + 1 }, (_, i) => ({ x: i / n, y: formY(kehlenform(HZ_VON * Math.exp(HZ_WEIT * i / n), l.form)) })), { flaeche: 0.1, boden: FORM_UNTEN, farbe: anKehle ? z.f.hell : z.f.licht, dick: anKehle ? 2 : 1.5 });
    if (z.geist) return;
    // Die Obertöne der gespielten Taste: Sie wandern mit der Tonhöhe, die Kehle bleibt stehen, wenn „Stimme“ gewählt ist.
    for (let k = 1; !l.synth && k * grund < 6400; k += 1) {
      const hz = k * grund, x = hzX(hz);
      if (x < 0) continue;
      haar(g, x * z.b, o.y(FORM_UNTEN), x * z.b, o.y(formY(kehlenform(hz, l.form))), rgba(anTon ? z.f.hell : z.f.licht, (anTon ? 1 : 0.8) * Math.min(1, 5 / k + 0.25)));
    }
    // „Rau“: Jede zweite Welle ist leiser, das sind Obertöne des halben Tons, mitten zwischen denen der Taste.
    const rau = l.singt && !l.synth ? klemme(z.wert(r.rau)) : 0, anRau = beruehrt(z, r.rau);
    for (let k = 0.5; rau > 0.005 && k * grund < 6400; k += 1) {
      const hz = k * grund, x = hzX(hz);
      if (x >= 0) haar(g, x * z.b, o.y(FORM_UNTEN), x * z.b, o.y(formY(rau * kehlenform(hz, l.form))), rgba(anRau ? z.f.hell : z.f.licht, anRau ? 1 : 0.75));
    }
    // Die Dauer: Auf „Band“ läuft ein höherer Ton schneller durch.
    const lang = 0.5 * z.b, yy = z.h - UNTEN - 5;
    g.fillStyle = z.f.fein;
    g.fillRect(2, yy, lang, 3);
    g.fillStyle = rgba(beruehrt(z, r.wiedergabe) || anTon ? z.f.hell : z.f.licht, 0.85);
    g.fillRect(2, yy, Math.min(z.b - 4, lang * l.dauer), 3);
    haar(g, 2 + lang, yy - 2, 2 + lang, yy + 5, z.f.gitter);
    // Kehle und Hauch formen nur die zerlegte Stimme; ein gestellter Wert ohne Wirkung sagt es.
    if (!l.singt && (beruehrt(z, r.kehle) || Math.abs(z.wert(r.kehle)) >= 0.05)) schrift(g, z, 'Kehle: erst ab „Stimme“', z.b - 5, OBEN + 16, 'right', rgba(z.f.hell, 0.9));
    else if (anRau && (l.synth || !l.singt)) schrift(g, z, 'Rau: „Stimme“', z.b - 5, OBEN + 16, 'right', rgba(z.f.hell, 0.9));
    else if (!l.synth && beruehrt(z, r.hauch)) schrift(g, z, 'Hauch: „Synth“ oder „Chor“', z.b - 5, OBEN + 16, 'right', rgba(z.f.hell, 0.9));
  },
  /** Mit „Synth“ und „Chor“ über jeder Säule ein Strich: So laut klingt ihr Band gerade wirklich. */
  mess(g, z) {
    if (!lageVon(z).synth) return;
    const o = ort(z);
    g.fillStyle = rgba(z.f.mess, 0.95);
    for (const band of SPRECHBAENDER) {
      const s = saeule(z, band);
      if (!s) continue;
      let hoechst = 0;
      for (let i = Math.floor(hzZuX(band[0]) * BAENDER); i < hzZuX(band[2]) * BAENDER; i += 1) hoechst = Math.max(hoechst, z.live.band[i] ?? 0);
      const v = dbY(hoechst * 96 / 255 - 82);
      if (v > 0) g.fillRect(s[0] + 1, o.y(formY(v, SAEULE_HOCH)) - 0.75, s[1] - s[0] - 2, 1.5);
    }
  },
  /** Die Zerlegung läuft im Hintergrund; bis sie fertig ist, spielt der Schnipsel gedehnt. */
  jetzt(g, z) {
    const w = Math.round(z.wert(z.r.wiedergabe)), singt = z.live.innen?.eigen?.[2], satz = w >= 2 && singt === 0 ? 'Stimme wird vorbereitet …' : w === 4 && singt === 2 ? 'Noch spricht der Synth' : '';
    if (satz) schrift(g, z, satz, z.b - 5, OBEN + 16, 'right', rgba(z.f.jetzt, 1));
  },
  griffe: (z) => [{ kennung: 'ton', ids: [z.r.ton, z.r.kehle], flaeche: true, punkt: { x: 0.5 * z.b, y: null }, preset: [z.r.ton, z.r.kehle],
    // Waagerecht die Tonhöhe, in ganzen Halbtönen; senkrecht die Kehle.
    rechne: (s, dx, dy, e) => [[z.r.ton, Math.round(s.w[0] + dx / z.b * 24)], [z.r.kehle, e?.altKey ? s.w[1] : s.w[1] - dy / 9]] }],
};

// ── Der Tonfang ─────────────────────────────────────────────────────────────────────────────────────────────────
/** Der tiefste und der höchste Ton im Bild; Harmonien rücken die Grenzen hinaus. Über so viele Halbtöne steht nur noch der Grundton da. */
const TON_AB = 55.4, TON_BIS = 63.2, TON_WEIT = 16;
const tonfang = {
  raster(g, z) { for (let i = 1; i < ZEILE.length; i += 1) senkrecht(g, z, i / ZEILE.length, z.f.fein); },
  kurve(g, z) {
    const r = z.r, l = lageVon(z), wirkt = l.singt && !l.synth, art = Math.round(z.wert(r.art)), fang = klemme(z.wert(r.fang)), leiter = Math.round(z.wert(r.leiter));
    const grund = grundVorTonhoehe(Math.round(z.wert(r.grund)), z.wert(r.ton));
    const natur = z.wert(r.natur), vibrato = z.wert(r.vibrato), schwingt = l.singt && vibrato >= 0.05, aufTaste = art === 1 || (l.synth && schwingt);
    const anNatur = beruehrt(z, r.natur), anVibrato = beruehrt(z, r.vibrato, r.tempo), anFang = beruehrt(z, r.fang), anLeiter = beruehrt(z, r.grund, r.leiter), anLinie = anFang || anNatur || anVibrato;
    const harmonie = wirkt ? Math.round(z.wert(r.harmonie)) : 0, anHarmonie = beruehrt(z, r.harmonie, r.dazu);
    const o = ort(z), linie = tonfanglinie({ fang, grund, leiter, art, natur, vibrato, tempo: z.wert(r.tempo), synth: l.synth }), zieht = schwingt || (wirkt && (fang > 0 || art === 1 || Math.abs(natur - 1) >= 0.005));
    const dazu = (SINGHARMONIEN[harmonie] ?? [0]).slice(1).map((s) => linie.map(([, klingt, ton]) => klingt + harmonieton(leiter, grund, ton, s) - ton));
    let tief = TON_AB, hoch = TON_BIS;
    for (const l of dazu) for (const ton of l) { tief = Math.min(tief, ton - 0.8); hoch = Math.max(hoch, ton + 0.8); }
    const tonLage = (ton) => 0.05 + 0.9 * (ton - tief) / (hoch - tief), alsZug = (l) => l.map((ton, i) => ({ x: i / (l.length - 1), y: tonLage(ton) }));
    const auf = (platz) => alsZug(linie.map((p) => p[platz])), nurTaste = aufTaste && !brauchtLeiter(harmonie);
    if (z.geist) { if (zieht) zug(g, z, auf(1), {}); return; }
    // Die Töne, auf denen die Zeile landen darf, der Grundton kräftiger; in „Ton“ ist es die gespielte Taste.
    for (let ton = Math.ceil(tief); ton <= hoch; ton += 1) {
      const k = (ton - grund + 120) % 12, y = o.y(tonLage(ton));
      if (nurTaste ? ton !== TASTE : !SINGLEITERN[leiter]?.includes(k) || (k !== 0 && hoch - tief > TON_WEIT)) continue;
      haar(g, 0, y, z.b, y, rgba(anLeiter ? z.f.hell : z.f.licht, (nurTaste || k === 0 ? 0.62 : 0.26) * (anLeiter ? 1.4 : 1)));
    }
    // Die Stimmen dazu, so hell wie ihr Pegel.
    for (const l of dazu) zug(g, z, alsZug(l), { farbe: anHarmonie ? z.f.hell : z.f.licht, dick: 1.25, a: 0.12 + 0.78 * klemme(z.wert(r.dazu)) });
    zug(g, z, auf(0), zieht ? { a: 0.55, dick: 1, strich: [2, 3] } : { a: wirkt ? 1 : 0.55, dick: 1.5 });
    if (zieht) zug(g, z, auf(1), { farbe: anLinie ? z.f.hell : z.f.licht, dick: anLinie ? 2.25 : 1.75 });
    const ohne = !wirkt && (anFang || anLeiter) ? 'Tonfang: „Stimme“' : !wirkt && anNatur ? 'Natur: „Stimme“' : !l.singt && anVibrato ? 'Vibrato: erst ab „Stimme“' : !wirkt && anHarmonie ? 'Harmonie: „Stimme“' : '';
    if (ohne) schrift(g, z, ohne, z.b - 5, OBEN + 5, 'right', rgba(z.f.hell, 0.9));
  },
  griffe: (z) => [{ kennung: 'fang', ids: [z.r.fang], flaeche: true, punkt: { x: 0.5 * z.b, y: null }, rechne: (s, dx, dy) => [[z.r.fang, s.w[0] - dy / 80]] }],
};

// ── Stottern und Tor ────────────────────────────────────────────────────────────────────────────────────────────
/** Der Platz der gemessenen Schwingung endet so weit vor dem Rand (`gi-takt` im Stilblatt). */
const TAKT_RAND = 17;
const stottertakt = {
  takt: true,
  raster(g, z) {
    const breit = z.b - TAKT_RAND;
    for (let i = 0; i <= 4; i += 1) haar(g, i / 4 * breit, OBEN, i / 4 * breit, z.h - UNTEN, i % 4 ? z.f.fein : z.f.gitter);
  },
  kurve(g, z) {
    const r = z.r, breit = z.b - TAKT_RAND, spielart = Math.round(z.wert(r.art)), m = r.stoff.material();
    z.wert(r.fassung);
    const stottern = Math.round(z.wert(r.stottern)), tor = z.wert(r.tor), takte = m ? schleifenTakte(z.wert(r.takte), m.frames / m.rate, z.live.bpm || 120) : 1;
    const wirkt = stottern > 0 || spielart === 2, hand = beruehrt(z, r.stottern, r.tor, r.takte), hoch = z.h - OBEN - UNTEN;
    for (const [von, bis] of zellen({ stottern, tor, spielart, grenzen: m?.grenzen, frames: m?.frames ?? 1, takte })) {
      const x = von * breit, w = Math.max(1, (bis - von) * breit - 1), rund = Math.min(2, w / 2);
      g.beginPath();
      g.roundRect(x + 0.5, OBEN + 1, w, hoch - 2, rund);
      if (z.geist) { g.strokeStyle = rgba(z.f.licht, 0.34); g.lineWidth = 1; g.stroke(); continue; }
      g.fillStyle = rgba(hand && wirkt ? z.f.hell : z.f.licht, satt(wirkt ? 0.12 : 0.03));
      g.fill();
      g.strokeStyle = rgba(hand && wirkt ? z.f.hell : z.f.licht, wirkt ? 0.8 : 0.3);
      g.lineWidth = 1;
      g.stroke();
    }
  },
  griffe: (z) => (Math.round(z.wert(z.r.stottern)) > 0 || Math.round(z.wert(z.r.art)) === 2 ? [{ kennung: 'tor', ids: [z.r.tor], flaeche: true, punkt: { x: 0.5 * z.b, y: null },
    rechne: (s, dx) => [[z.r.tor, s.w[0] + dx / (0.6 * z.b)]] }] : []),
};

// ── Wer singt ──────────────────────────────────────────────────────────────────────────────────
const strahl = (z) => Math.min(z.h - OBEN - UNTEN - 3, 0.45 * z.b);
/** Der halbe Öffnungswinkel des Stereobilds bei `breite` (0 bis 1,5), im Bogenmaß; dasselbe Maß wie bei den Klangbänken. */
const offen = (breite) => klemme(breite / 1.5) * 0.47 * Math.PI;
const chorfaecher = {
  raster(g, z) {
    const o = ort(z), r = strahl(z), x = o.x(0.5), y = o.y(0.03);
    for (const k of [1, 0.68, 0.36]) { g.strokeStyle = k === 1 ? z.f.gitter : z.f.fein; g.lineWidth = 1; g.beginPath(); g.arc(x, y, r * k, Math.PI, 2 * Math.PI); g.stroke(); }
    haar(g, x, y - r, x, y, z.f.fein);
    if (z.b < 2 * r + 24) return;
    schrift(g, z, 'L', x - r - 5, y, 'right');
    schrift(g, z, 'R', x + r + 5, y);
  },
  kurve(g, z) {
    const r = z.r, o = ort(z), lang = strahl(z), x = o.x(0.5), y = o.y(0.03), weit = offen(z.wert(r.breite)), breit = beruehrt(z, r.breite), viele = beruehrt(z, r.saenger);
    g.beginPath();
    g.moveTo(x, y);
    g.arc(x, y, lang, -Math.PI / 2 - weit, -Math.PI / 2 + weit);
    g.closePath();
    if (!z.geist) { g.fillStyle = rgba(z.f.licht, satt(0.1)); g.fill(); }
    g.strokeStyle = rgba(breit ? z.f.hell : z.f.licht, z.geist ? 0.34 : breit ? 1 : 0.6);
    g.lineWidth = breit ? 1.5 : 1;
    g.setLineDash(z.geist ? [2, 3] : []);
    g.stroke();
    g.setLineDash([]);
    if (z.geist) return;
    const farbe = viele ? z.f.hell : z.f.licht, plaetze = saengerPlaetze(z.wert(r.saenger));
    const kopf = (platz, weg, dick, voll) => {
      const w = -Math.PI / 2 + 0.85 * platz * weit, kx = x + Math.cos(w) * weg * lang, ky = y + Math.sin(w) * weg * lang;
      g.beginPath();
      g.arc(kx, ky, dick, 0, 2 * Math.PI);
      g.fillStyle = rgba(z.f.grund, 1); g.fill();
      g.fillStyle = rgba(farbe, voll); g.fill();
      g.strokeStyle = rgba(farbe, 1); g.lineWidth = 1.5; g.stroke();
    };
    // Abwechselnd weiter vorn und hinten, damit acht nebeneinander Platz haben.
    plaetze.forEach((p, i) => kopf(p, i % 2 ? 0.66 : 0.86, 3.5, 0.45));
    kopf(0, plaetze.length ? 0.4 : 0.68, plaetze.length ? 5.5 : 7, 0.8);
  },
  /** Jetzt: wo der gemessene Klang im Bild steht, als Marke auf dem Bogen. */
  jetzt(g, z) {
    const { links, rechts, lebt } = z.live;
    if (!lebt || !(links + rechts > 1e-4)) return;
    const o = ort(z), w = -Math.PI / 2 + klemme((rechts - links) / (rechts + links) * 1.6, -1, 1) * 0.47 * Math.PI, r = strahl(z), x = o.x(0.5), y = o.y(0.03);
    g.strokeStyle = rgba(z.f.jetzt, 1);
    g.lineWidth = 2;
    g.lineCap = 'round';
    g.beginPath(); g.moveTo(x + Math.cos(w) * (r - 6), y + Math.sin(w) * (r - 6)); g.lineTo(x + Math.cos(w) * r, y + Math.sin(w) * r); g.stroke();
  },
  // Waagerecht die Breite, senkrecht einer mehr oder weniger.
  griffe: (z) => [{ kennung: 'chor', ids: [z.r.breite, z.r.saenger], flaeche: true, punkt: { x: 0.5 * z.b, y: null },
    rechne: (s, dx, dy) => [[z.r.breite, s.w[0] + 1.5 * dx / (0.45 * z.b) * (s.x >= z.b / 2 ? 1 : -1)], [z.r.saenger, Math.round(s.w[1] - dy / 12)]] }],
};

// ── Körnung ────────────────────────────────────────────────────────────────────────────────────
/** So viel vom Bild gehört dem Zischlaut vor dem Ton; bei 0 dB füllt er gut ein Drittel der Höhe. */
const ZISCH_TEIL = 0.26, ZISCH_HOCH = 0.36;
const koernung = {
  raster(g, z) { waagerecht(g, z, 0.5, z.f.gitter); senkrecht(g, z, 0.5, z.f.fein); },
  kurve(g, z) {
    const k = z.wert(z.r.koernung), an = beruehrt(z, z.r.koernung), n = Math.max(60, Math.min(240, Math.round(z.b)));
    const l = lageVon(z), ab = l.singt ? ZISCH_TEIL : 0, anAtem = beruehrt(z, z.r.atem);
    const auf = (w) => w.map((v, i) => ({ x: ab + (1 - ab) * i / (w.length - 1), y: 0.5 + 0.46 * v }));
    if (l.singt && !z.geist) {
      const mitte = ort(z).y(0.5), hoch = Math.min(1, ZISCH_HOCH * zischpegel(z.wert(z.r.atem), l.synth)) * (ort(z).y(0) - ort(z).y(1)) / 2, bis = ab * z.b - 4;
      g.fillStyle = rgba(anAtem ? z.f.hell : z.f.licht, anAtem ? 1 : 0.8);
      for (let x = 3; x < bis; x += 2) {
        const h = Math.max(0.5, hoch * (0.35 + 0.65 * streuwert(x)) * Math.sin(Math.PI * x / (bis + 3)) ** 0.5);
        g.fillRect(x, mitte - h, 1, 2 * h);
      }
    } else if (anAtem && !z.geist) schrift(g, z, 'Atem: erst ab „Stimme“', z.b - 5, OBEN + 5, 'right', rgba(z.f.hell, 0.9));
    if (!z.geist && k > 0.02) zug(g, z, auf(koernen(0, n)), { a: 0.35, dick: 1, strich: [2, 3] });
    zug(g, z, auf(koernen(k, n)), { farbe: an ? z.f.hell : z.f.licht, dick: an ? 2 : 1.5 });
  },
  griffe: (z) => [{ kennung: 'koernung', ids: [z.r.koernung], flaeche: true, punkt: { x: 0.5 * z.b, y: null }, rechne: (s, dx, dy) => [[z.r.koernung, s.w[0] - dy / 80]] }],
};

for (const [kennung, bild] of Object.entries({ schnipselteil, tastenweg, kehle, tonfang, chorfaecher, stottertakt, koernung })) bildAnmelden(kennung, bild);
