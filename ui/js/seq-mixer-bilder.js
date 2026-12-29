/**
 * Die Bilder der Mixerseite: die Antwort eines Raums, die Echos im Takt, die Pumpkurve und die Pegel. Jedes Bild zeigt zuerst seine
 * Einstellung, auch ohne Ton; was gemessen ist, steht daneben als Pegel. Gezeichnet wird nur, solange die Seite zu sehen ist
 * (`seq-mixer.js`).
 */
import { groessenWaechter } from './dock-zug.js';
import { legeWort } from './leinwand-wort.js';
import { KOERPER, TAT, balken, fahne, gluehe, schlagform, zwischen } from './satte-flaechen.js';
import { absenkungDb, echoPunkte, faderAnteil, neigungDb, pegelAnteil, pegelFall, pumpKurve, weichKurve } from './seq-mixer-modell.js';

const TAU = Math.PI * 2;
export const klemme = (w, a = 0, b = 1) => Math.max(a, Math.min(b, w));
export const SCHRIFT = '11px Bahnschrift, "Segoe UI", sans-serif';

/** Flächen, deren Maß noch keiner gemeldet hat. Die erste, die malen will, misst sie alle in einem Zug. */
const ungemessen = new Set();

/** Eine Zeichenfläche, die der Größe ihres Feldes folgt (Pixeldichte bis 2). Das Maß kommt von einem Beobachter. */
export function flaeche(canvas) {
  const ctx = canvas.getContext('2d'), beobachtet = typeof globalThis.ResizeObserver === 'function';
  const f = {ctx, b: 0, h: 0, d: 1, neu: true};
  let b = 0, h = 0;
  const nimm = () => { b = canvas.clientWidth; h = canvas.clientHeight; if (beobachtet) ungemessen.delete(nimm); };
  ungemessen.add(nimm);
  if (beobachtet) groessenWaechter(nimm).observe(canvas);
  f.messen = () => {
    if (!beobachtet) nimm(); else if (ungemessen.has(nimm)) for (const hole of [...ungemessen]) hole();
    const d = Math.min(2, globalThis.devicePixelRatio || 1);
    if (!b || !h) return false;
    if (b !== f.b || h !== f.h || canvas.width !== Math.round(b * d)) {
      f.b = b; f.h = h; f.d = d; f.neu = true;
      canvas.width = Math.round(b * d); canvas.height = Math.round(h * d);
      ctx.setTransform(d, 0, 0, d, 0, 0);
    }
    return true;
  };
  return f;
}

let gelesen = null, gelesenThema = null;
/** Die Farben der Seite, je Thema einmal aus dem Stilblatt. */
export function tinte(el) {
  const thema = document.documentElement.dataset.thema ?? '';
  if (gelesen && gelesenThema === thema) return gelesen;
  const stil = getComputedStyle(el), lies = (name, sonst) => stil.getPropertyValue(name).trim() || sonst;
  gelesenThema = thema;
  gelesen = {thema, glas: lies('--mx-glas', '#0c0c0b'), linie: lies('--mx-linie', '#6aa6ff'), mess: lies('--mx-mess', '#d8d2c3'), jetzt: lies('--mx-jetzt', '#e6a23c'),
    gut: lies('--mx-gut', '#6fb27b'), rot: lies('--mx-rot', '#dc5a4e'), gitter: lies('--mx-gitter', 'rgba(222,216,200,.13)'),
    fein: lies('--mx-gitter-fein', 'rgba(222,216,200,.055)'), zahl: lies('--mx-achse', '#8b887f'), bass: lies('--familie-bass-display', '#35d7ff')};
  return gelesen;
}

export function grund(f, t) {
  const {ctx} = f; ctx.globalAlpha = 1; ctx.fillStyle = t.glas; ctx.fillRect(0, 0, f.b, f.h); ctx.lineWidth = 1;
}
/** Ein Wort in der Schrift dieser Bilder; Farbe und Ausrichtung stehen an `ctx`. */
export const wort = (ctx, text, x, y) => legeWort(ctx, SCHRIFT, text, x, y);
/** Eine Haarlinie, ein Bildpunkt breit und auf ganzen Gerätepixeln, auch bei 125 %. */
const haar = ctx => { const d = ctx.getTransform?.()?.a || 1; return {auf: v => Math.round(v * d) / d, dick: Math.max(1, Math.floor(d)) / d}; };
export const senkrecht = (ctx, x, y0, y1, farbe) => { const {auf, dick} = haar(ctx); ctx.fillStyle = farbe; ctx.fillRect(auf(x), y0, dick, y1 - y0); };
export const waagerecht = (ctx, y, x0, x1, farbe) => { const {auf, dick} = haar(ctx); ctx.fillStyle = farbe; ctx.fillRect(x0, auf(y), x1 - x0, dick); };
/** Der Griff eines Bildes, derselbe kleine Ring wie an den Geräten. */
export function ring(ctx, t, x, y) {
  ctx.fillStyle = t.glas; ctx.strokeStyle = t.linie; ctx.lineWidth = 1.2; ctx.beginPath(); ctx.arc(x, y, 3.6, 0, TAU); ctx.fill(); ctx.stroke();
}

/** Das stehende Bild einer Fläche: einmal gemalt, danach nur aufgelegt. Darüber malt je Bildschirmbild nur, was sich bewegt. */
function ruhebild(f, canvas) {
  const r = {ctx: document.createElement('canvas').getContext('2d'), b: 0, h: 0}, c = r.ctx.canvas; let stand = '';
  return (marke, male) => {
    const {ctx, d} = f;
    if (marke !== stand || f.neu) { stand = marke; f.neu = false; c.width = canvas.width; c.height = canvas.height; r.ctx.setTransform(d, 0, 0, d, 0, 0); r.b = f.b; r.h = f.h; male(r); }
    ctx.setTransform(1, 0, 0, 1, 0, 0); ctx.drawImage(c, 0, 0); ctx.setTransform(d, 0, 0, d, 0, 0);
  };
}
/** Der gemessene Pegel eines Rückwegs: ein schmaler Streifen am rechten Rand, in der Teilung der Fader. */
function streifen(ctx, t, x, oben, hoch, wert) {
  ctx.fillStyle = t.fein; balken(ctx, x, oben, 3, hoch);
  const a = Math.round(pegelAnteil(wert) * hoch); if (a < 1) return;
  const null0 = Math.round(faderAnteil(0) * hoch), warn = Math.round(faderAnteil(-6) * hoch);
  ctx.fillStyle = t.gut; balken(ctx, x, oben + hoch - Math.min(a, warn), 3, Math.min(a, warn));
  if (a > warn) { ctx.fillStyle = t.jetzt; balken(ctx, x, oben + hoch - Math.min(a, null0), 3, Math.min(a, null0) - warn); }
  if (a > null0) { ctx.fillStyle = t.rot; balken(ctx, x, oben + hoch - a, 3, a - null0); }
}
const glaette = (alt, neu, dt) => neu > alt ? neu : alt * Math.exp(-dt / 0.2);

const ZEITEN = [0.5, 1, 2, 4, 8, 16, 40];
const zahl = w => w.toLocaleString('de-DE', {maximumFractionDigits: 2});

/** Die Antwort eines Nachhalls auf einen Schlag: links der Schlag, nach dem Vorlauf setzt der Raum ein und klingt über die
 * eingestellte Fahne um 60 dB ab. `schimmer` (0 bis 1) legt die Lage darüber, die später aufgeht. Bei Freeze steht er. */
export function raumBild(canvas) {
  const f = flaeche(canvas), lege = ruhebild(f, canvas); let stand = 0, marke = '';
  return {
    ruht: () => stand < 0.001,
    zeichne(dt, d) {
      stand = glaette(stand, d.pegel, dt);
      if (!f.messen()) return;
      const t = tinte(canvas), raum = [t.thema, d.fahne, d.vorlaufS, d.schimmer, d.freeze].join(), neu = `${raum} ${Math.round(pegelAnteil(stand) * f.h)}`;
      if (neu === marke && !f.neu) return;
      marke = neu; lege(raum, r => male(r, t, d)); streifen(f.ctx, t, f.b - 5, 0, f.h - 15, stand);
    },
  };
  function male(r, t, d) {
    const {ctx, b, h} = r, unten = 15, links = 8, br = b - links - 14, ho = h - unten, my = Math.round(ho / 2);
    const vor = Math.max(0, d.vorlaufS || 0), ende = vor + d.fahne, bereich = ZEITEN.find(z => z >= ende) ?? 40, x = s => links + br * s / bereich;
    grund(r, t);
    ctx.textBaseline = 'alphabetic';
    for (let i = 0; i <= 4; i++) {
      senkrecht(ctx, x(bereich * i / 4), 0, ho, i ? t.fein : t.gitter);
      if (i && (i % 2 === 0 || br > 220)) { ctx.fillStyle = t.zahl; ctx.textAlign = i === 4 ? 'right' : 'center'; wort(ctx, i === 4 ? `${zahl(bereich)} s` : zahl(bereich * i / 4), i === 4 ? links + br + 4 : x(bereich * i / 4), h - 4); }
    }
    waagerecht(ctx, my, links, links + br, t.gitter);
    // Der Schlag selbst, dann der Raum: seine Hülle nach der Fahne (Wurzel, sonst sähe man nur den Anfang), darin die Reflexionen.
    const ab = Math.max(links + 3, x(vor)), rechts = links + br, voll = ho * 0.42, s = a => (ab + a * (rechts - ab) - links) / br * bereich;
    const raum = a => voll * (d.freeze ? 0.8 : Math.min(1, 10 ** (-1.5 * (s(a) - vor) / d.fahne))), glanz = a => voll * d.schimmer * Math.min(1, (s(a) - vor) / Math.max(0.15, d.fahne * 0.18)) * 10 ** (-1.1 * (s(a) - vor) / d.fahne);
    const fuelle = (hoch, koerper, dicht) => { zwischen(ctx, Math.round(br / 3), a => ab + a * (rechts - ab), a => my - hoch(a), a => my + hoch(a), t.linie, koerper); fahne(ctx, ab, rechts, my, hoch, t.linie, dicht); };
    if (d.schimmer > 0) fuelle(glanz, KOERPER / 2, 0.4);
    fuelle(raum, KOERPER, 0.9);
    schlagform(ctx, links, my, voll, voll, 8, t.mess);
    ring(ctx, t, Math.min(links + br - 2, d.freeze ? links + br - 2 : x(ende)), my);
  }
}

/** Das Echo: vier Schläge als Zeitachse, jede Wiederholung ein Strich an ihrer Stelle, links nach oben, rechts nach unten.
 * Der laufende Schlag wandert darüber; was er erreicht, steht einen Augenblick in Bernstein. */
export function echoBild(canvas) {
  const f = flaeche(canvas), lege = ruhebild(f, canvas); let glut = [], letzte = null, stand = 0;
  /** Lage und Höhe der Wiederholungen auf dieser Fläche. */
  const ort = ({b, h}, d) => {
    const links = 8, br = b - links - 14, ho = h - 15, my = Math.round(ho / 2), x = beat => links + br * beat / 4, breit = klemme(d.timeBeats * br / 4 * 0.82, 4, 40);
    return {links, br, ho, my, x, breit, punkte: echoPunkte(d).map(p => { const hoch = Math.max(2, Math.sqrt(p.staerke) * ho * 0.42); return {...p, hoch, px: Math.round(x(p.beat)), auf: p.seite <= 0 ? hoch : 0, ab: p.seite >= 0 ? hoch : 0}; })};
  };
  function male(r, t, d) {
    const {ctx, h} = r, {links, br, ho, my, x, breit, punkte} = ort(r, d);
    grund(r, t); ctx.textBaseline = 'alphabetic'; ctx.textAlign = 'center';
    for (let s = 0; s <= 16; s++) senkrecht(ctx, x(s / 4), s % 4 ? my - 3 : 0, s % 4 ? my + 4 : ho, s % 4 ? t.gitter : s ? t.fein : t.gitter);
    for (let s = 0; s < 4; s++) { ctx.fillStyle = t.zahl; wort(ctx, String(s + 1), x(s) + (s ? 0 : 3), h - 4); }
    waagerecht(ctx, my, links, links + br, t.gitter);
    schlagform(ctx, links, my, ho * 0.42, ho * 0.42, breit, t.mess);
    for (const p of punkte) schlagform(ctx, p.px, my, p.auf, p.ab, breit, t.linie, 0.5 + 0.5 * Math.sqrt(p.staerke));
    if (punkte.length) { const p = punkte[0]; ring(ctx, t, p.px + 1, p.seite === 1 ? my + p.hoch : my - p.hoch); }
  }
  return {
    ruht: () => stand < 0.001 && glut.every(g => g < 0.02),
    zeichne(dt, d) {
      stand = glaette(stand, d.pegel, dt);
      if (!f.messen()) return;
      const t = tinte(canvas), {ctx} = f, {ho, my, x, breit, punkte} = ort(f, d), beat = d.laeuft ? ((d.beat % 4) + 4) % 4 : null;
      lege([t.thema, d.timeBeats, d.feedback, d.mode].join(), r => male(r, t, d));
      if (glut.length !== punkte.length) glut = punkte.map(() => 0);
      punkte.forEach((p, i) => {
        if (beat !== null && letzte !== null && ((beat - p.beat + 4) % 4) < ((beat - letzte + 4) % 4 || 1e-9)) glut[i] = 1;
        glut[i] = Math.max(0, glut[i] - dt * 4); if (glut[i] > 0.02) gluehe(ctx, t, p.px, my, p.auf, p.ab, breit, glut[i]);
      });
      if (beat !== null) senkrecht(ctx, x(beat), 0, ho, t.jetzt);
      streifen(ctx, t, f.b - 5, 0, ho, stand);
      letzte = beat;
    },
  };
}

/** Das Pumpen: die Verstärkung über einen Schlag, so wie sie an den Zügen ankommt, gestrichelt an den Rückwegen. Der Strich
 * ist der laufende Schlag, der Streifen rechts die gemessene Absenkung auf derselben Achse (von oben). Die Engine meldet die
 * Höhe der Kurve, nicht die Absenkung: Die folgt erst aus der gestellten Tiefe. */
export function pumpenBild(canvas) {
  const f = flaeche(canvas), unten = 15, links = 24, oben = 7; let zuletzt = 0;
  const mass = () => ({breite: f.b - links - 14, hoehe: f.h - unten - oben});
  return {
    ruht: () => zuletzt < 0.004,
    /** Die Fläche der Kurve in Pixeln, für die Hand am Bild (`pumpZug`). */
    mass,
    zeichne(_dt, d) {
      zuletzt = d.duck;
      if (!f.messen()) return;
      const t = tinte(canvas), {ctx, b, h} = f, {breite: br, hoehe: ho} = mass();
      const y = v => oben + ho * klemme(-20 * Math.log10(Math.max(1e-3, v)) / 30);
      grund(f, t); f.neu = false;
      ctx.textBaseline = 'middle'; ctx.textAlign = 'right';
      // Auf niedriger Fläche fällt die Zahl weg, die in der vorigen stünde; ihre Linie bleibt.
      let zeile = -Infinity;
      for (const db of [0, 6, 12, 24]) {
        const py = oben + ho * db / 30; waagerecht(ctx, py, links, links + br, db ? t.fein : t.gitter);
        if (py - zeile < 10) continue;
        zeile = py; ctx.fillStyle = t.zahl; wort(ctx, db ? `−${db}` : '0', links - 5, py + 0.5);
      }
      ctx.textBaseline = 'alphabetic'; ctx.textAlign = 'center';
      for (let s = 0; s <= 4; s++) senkrecht(ctx, links + br * s / 4, oben, oben + ho, s % 4 ? t.fein : t.gitter);
      ctx.fillStyle = t.zahl; wort(ctx, '1 Schlag', links + br / 2, h - 4);
      const linie = (tiefe, kurve = d.kurve, gipfel = 1) => { ctx.beginPath(); for (let i = 0; i <= 120; i++) ctx[i ? 'lineTo' : 'moveTo'](links + br * i / 120, y(pumpKurve(kurve, tiefe, i / 120 * d.schlagMs, gipfel))); };
      const an = d.tiefe > 0 && d.quelle, rueck = d.rueckTiefe > 0 && d.quelle;
      ctx.strokeStyle = t.linie; ctx.lineJoin = 'round';
      // Fein: die anderen Spuren in ihrer Länge. Gepunktet: derselbe Schlag, leise gespielt.
      ctx.lineWidth = 1; ctx.globalAlpha = 0.4;
      if (d.quelle) for (const e of d.andere ?? []) { linie(e.tiefe, e.kurve); ctx.stroke(); }
      if (an && d.leise < 0.995) { linie(d.tiefe, d.kurve, d.leise); ctx.setLineDash([1, 2.5]); ctx.globalAlpha = 0.9; ctx.stroke(); ctx.setLineDash([]); }
      ctx.globalAlpha = 1;
      if (rueck) { linie(d.rueckTiefe, d.grund ?? d.kurve); ctx.lineWidth = 1; ctx.globalAlpha = 0.6; ctx.setLineDash([3, 3]); ctx.stroke(); ctx.setLineDash([]); ctx.globalAlpha = 1; }
      // Satt, was der Schlag wegnimmt.
      if (an) { linie(d.tiefe); ctx.lineTo(links + br, oben); ctx.lineTo(links, oben); ctx.closePath(); ctx.globalAlpha = TAT - 0.1; ctx.fillStyle = t.linie; ctx.fill(); ctx.globalAlpha = 1; }
      linie(an ? d.tiefe : 0); ctx.globalAlpha = an ? 1 : 0.4; ctx.lineWidth = 1.5; ctx.stroke(); ctx.globalAlpha = 1;
      if (an || rueck) {
        const ms = Math.min(d.schlagMs, d.kurve.attackMs + d.kurve.holdMs + d.kurve.releaseMs);
        ring(ctx, t, links + br * ms / d.schlagMs, y(pumpKurve(d.kurve, an ? d.tiefe : d.rueckTiefe, ms)));
        if (d.laeuft) senkrecht(ctx, links + br * (((d.beat % 1) + 1) % 1), oben, oben + ho, t.jetzt);
      }
      const gesenkt = absenkungDb(d.quelle ? d.messTiefe ?? Math.max(d.tiefe, d.rueckTiefe) : 0, d.duck);
      ctx.fillStyle = t.fein; balken(ctx, b - 5, oben, 3, ho); ctx.fillStyle = t.jetzt; balken(ctx, b - 5, oben, 3, ho * klemme(gesenkt / 30));
    },
  };
}

/**
 * Kick gegen Bass, gemessen: die Kick in Knochen, der Bass in seiner Farbe, der Einsatz als Strich. Die Fläche ist beides
 * zusammen: Laufen die Wellen gleich, wird sie groß; laufen sie gegeneinander, bleibt wenig übrig. Steht das Stück, bleibt die
 * letzte Messung matt stehen und sagt es (`ruht`).
 */
export function nahtBild(canvas) {
  const f = flaeche(canvas); let gemalt = '', kurven = null;
  return {
    /** Welche der beiden Wellen an dieser Stelle liegt, `kick` oder `bass`; `null`, solange keine zu sehen ist. */
    welche: (x, y) => kurven && f.b ? nahtWelche(kurven, x / f.b, (f.h / 2 - y) / (f.h / 2 - 2)) : null,
    zeichne(k, ruht = false, hoert = false) {
      if (!f.messen()) return;
      const t = tinte(canvas), marke = `${t.thema} ${ruht} ${hoert}`; if (kurven === k && gemalt === marke && !f.neu) return;
      kurven = k; gemalt = marke; f.neu = false;
      const {ctx, b, h} = f, mitte = h / 2; grund(f, t); waagerecht(ctx, mitte, 0, b, t.fein); ctx.textBaseline = 'alphabetic';
      if (!k) { ctx.fillStyle = t.zahl; ctx.textAlign = 'center'; wort(ctx, hoert ? 'hört zu' : 'misst, sobald es läuft', b / 2, mitte - 5); return; }
      const n = k.kick.length, x = i => b * i / (n - 1), hoechste = nahtHoehe(k), kraft = ruht ? 0.5 : 1;
      const zug = wert => { ctx.beginPath(); for (let i = 0; i < n; i++) ctx[i ? 'lineTo' : 'moveTo'](x(i), mitte - (h / 2 - 2) * wert(i) / hoechste); };
      senkrecht(ctx, b * k.einsatz, 0, h, t.gitter); ctx.lineJoin = 'round';
      zug(i => k.kick[i] + k.bass[i]); ctx.lineTo(b, mitte); ctx.lineTo(0, mitte); ctx.closePath(); ctx.globalAlpha = 0.36 * kraft; ctx.fillStyle = t.mess; ctx.fill(); ctx.globalAlpha = kraft;
      ctx.lineWidth = 1.2; zug(i => k.bass[i]); ctx.strokeStyle = t.bass; ctx.stroke(); zug(i => k.kick[i]); ctx.strokeStyle = t.mess; ctx.stroke(); ctx.globalAlpha = 1;
      if (ruht) { ctx.fillStyle = t.zahl; ctx.textAlign = 'right'; wort(ctx, 'zuletzt gemessen', b - 5, h - 4); }
    },
  };
}
/** Der höchste Ausschlag im Bild, damit nichts anstößt. */
const nahtHoehe = k => { let hoch = 1e-6; for (let i = 0; i < k.kick.length; i++) hoch = Math.max(hoch, Math.abs(k.kick[i]), Math.abs(k.bass[i]), Math.abs(k.kick[i] + k.bass[i])); return hoch; };
/** Welche Welle näher an einem Punkt des Bildes liegt: `x` von 0 bis 1, `y` von -1 bis 1. Gesucht wird ein Stück weit nach beiden
 * Seiten; an steilen Stellen läge sonst die falsche näher. */
export function nahtWelche(k, x, y) {
  const n = k.kick.length, i = Math.round(klemme(x) * (n - 1)), hoch = nahtHoehe(k), weit = Math.max(1, Math.round(n * 0.04));
  const abstand = welle => { let d = Infinity; for (let j = Math.max(0, i - weit); j <= Math.min(n - 1, i + weit); j++) d = Math.min(d, Math.hypot((j - i) / n * 2, welle[j] / hoch - y)); return d; };
  return abstand(k.kick) <= abstand(k.bass) ? 'kick' : 'bass';
}

/** Das Weichen: eine Phrase der führenden Spur (die Schiene oben) und darunter die drei Rückwege, wie sie ihr Platz machen und
 * in ihrer Pause wiederkommen: Raum ausgezogen, Echo gestrichelt, Glanz gepunktet. Der Streifen rechts ist gemessen: um wie viel
 * dB der am tiefsten gestellte gerade gewichen ist, auf derselben Achse (von oben). `vorschlag` steht an seiner Stelle, solange nichts
 * eingestellt ist: matt und gestrichelt, denn es klingt noch nicht. */
const WEICH_MARKEN = {9: [0, 3, 6], 15: [0, 6, 12], 27: [0, 6, 12, 24]};
/** So viele dB zeigt das Bild: die kleinste Skala, in der die tiefste Absenkung noch Luft unter sich hat. */
export const weichUmfang = tiefen => { const tief = absenkungDb(Math.max(0, ...tiefen), 1); return [9, 15].find(u => tief <= u * 0.82) ?? 27; };
export function weichenBild(canvas) {
  const f = flaeche(canvas), STRICH = [[], [4, 3], [1, 2.5]], WORT = ['R', 'E', 'G']; let zuletzt = 0, marke = '', umfang = 0, ziel = 0;
  return {
    ruht: () => zuletzt < 0.004 && umfang === ziel,
    zeichne(dt, stand) {
      const v = stand.vorschlag ?? null, d = v ? {...stand, ...v} : stand;
      zuletzt = d.weich;
      // Die Skala reicht nur so tief, wie es die tiefste Absenkung braucht; sie gleitet, damit das Bild unter der Hand nicht springt.
      ziel = weichUmfang(d.tiefen); umfang = !umfang || Math.abs(ziel - umfang) < 0.05 ? ziel : umfang + (ziel - umfang) * (1 - Math.exp(-dt / 0.07));
      if (!f.messen()) return;
      const t = tinte(canvas), {ctx, b, h} = f, unten = 15, links = 24, br = b - links - 14, oben = 11, ho = h - unten - oben, lebt = Math.round(ho * klemme(absenkungDb(Math.max(0, ...d.tiefen), d.weich) / umfang));
      const neu = [t.thema, umfang, d.tiefen, d.kurve.anstiegMs, d.kurve.rueckkehrMs, d.fuehrt, !!v, lebt].join();
      if (neu === marke && !f.neu) return;
      marke = neu; f.neu = false;
      const dauer = Math.max(0.4, d.kurve.anstiegMs * 0.003), rueck = d.kurve.rueckkehrMs / 1000, bereich = ZEITEN.find(z => z >= dauer * 1.15 + rueck * 1.2) ?? 8, vor = bereich * 0.06;
      const x = s => links + br * (s + vor) / bereich, y = v => oben + ho * klemme(-20 * Math.log10(Math.max(1e-3, v)) / umfang);
      grund(f, t);
      ctx.textBaseline = 'middle'; ctx.textAlign = 'right';
      for (const db of WEICH_MARKEN[ziel]) { const py = oben + ho * db / umfang; if (py > oben + ho) continue; waagerecht(ctx, py, links, links + br, db ? t.fein : t.gitter); ctx.fillStyle = t.zahl; wort(ctx, db ? `−${db}` : '0', links - 5, py + 0.5); }
      ctx.textBaseline = 'alphabetic';
      for (let i = 0; i <= 4; i++) senkrecht(ctx, links + br * i / 4, oben, oben + ho, i % 4 ? t.fein : t.gitter);
      ctx.fillStyle = t.zahl; ctx.textAlign = 'center'; wort(ctx, `${zahl(bereich / 2)} s`, links + br / 2, h - 4); ctx.textAlign = 'right'; wort(ctx, `${zahl(bereich)} s`, links + br + 4, h - 4);
      // Die Phrase: solange sie klingt, weichen die Rückwege.
      const an = d.fuehrt && d.tiefen.some(w => w > 0), a = Math.round(x(0)), e = Math.round(x(dauer));
      ctx.fillStyle = t.fein; ctx.fillRect(a, oben, e - a, ho); ctx.globalAlpha = d.fuehrt ? 1 : 0.35; ctx.fillStyle = t.mess; ctx.fillRect(a, 4, e - a, 3); ctx.globalAlpha = 1;
      const wert = (tiefe, s) => weichKurve(d.kurve, tiefe, dauer * 1000, s * 1000);
      ctx.strokeStyle = t.linie; ctx.lineJoin = 'round';
      d.tiefen.forEach((tiefe, w) => {
        if (!(tiefe > 0) && (w || d.tiefen.some(z => z > 0))) return;
        zwischen(ctx, 140, a => links + br * a, a => y(wert(tiefe, bereich * a - vor)), () => oben, t.linie, (v ? 0.5 : an ? 1 : 0.6) * (w ? KOERPER / 2 : KOERPER + 0.06));
        ctx.beginPath(); for (let i = 0; i <= 140; i++) { const s = bereich * i / 140 - vor; ctx[i ? 'lineTo' : 'moveTo'](links + br * i / 140, y(wert(tiefe, s))); }
        ctx.setLineDash(v ? [2, 3] : STRICH[w]); ctx.lineWidth = w ? 1.2 : 1.5; ctx.globalAlpha = an ? 1 : v ? 0.55 : 0.4; ctx.stroke(); ctx.setLineDash([]); ctx.globalAlpha = 1;
        if (!v && tiefe > 0 && ho > 40) { ctx.fillStyle = t.mess; ctx.textAlign = 'center'; wort(ctx, WORT[w], a + (e - a) * (0.3 + 0.24 * w), y(wert(tiefe, dauer * 0.98)) - 4); }
      });
      if (!v && d.tiefen.some(w => w > 0)) { const tief = Math.max(...d.tiefen), griff = d.tiefen[0] > 0 ? d.tiefen[0] : tief; ring(ctx, t, x(dauer + rueck), y(wert(griff, dauer + rueck))); }
      ctx.fillStyle = t.fein; balken(ctx, b - 5, oben, 3, ho); ctx.fillStyle = t.jetzt; balken(ctx, b - 5, oben, 3, lebt);
    },
  };
}

/** Die Klangneigung der Summe, solange kein lebendes Spektrum da ist: zwei Regale um 0 dB, gerechnet wie in der Engine. */
export function neigungsBild(canvas) {
  const f = flaeche(canvas);
  return {
    zeichne({an, ...neigung}) {
      if (!f.messen()) return;
      const t = tinte(canvas), {ctx, b, h} = f, unten = 15, ho = h - unten, y = db => ho / 2 - db / 12 * ho;
      grund(f, t); f.neu = false; ctx.textBaseline = 'alphabetic'; ctx.textAlign = 'center';
      for (const [hz, name] of [[100, '100'], [1000, '1k'], [10000, '10k']]) { const px = b * Math.log(hz / 20) / Math.log(1000); senkrecht(ctx, px, 0, ho, t.fein); ctx.fillStyle = t.zahl; wort(ctx, name, px, h - 4); }
      waagerecht(ctx, ho / 2, 0, b, t.gitter);
      zwischen(ctx, 100, a => a * b, a => y(neigungDb(20 * 1000 ** a, neigung)), () => y(0), t.linie, an ? TAT - 0.1 : 0.2);
      ctx.strokeStyle = t.linie; ctx.lineWidth = 1.5; ctx.globalAlpha = an ? 1 : 0.4; ctx.beginPath();
      for (let i = 0; i <= 100; i++) ctx[i ? 'lineTo' : 'moveTo'](b * i / 100, y(neigungDb(20 * 1000 ** (i / 100), neigung)));
      ctx.stroke(); ctx.globalAlpha = 1;
    },
  };
}

/** Der Nachlauf fällt 20 dB in 1,7 s. Die Kerben teilen ihn und den Balken. */
const NACHLAUF_S = 0.74, NACHLAUF_DECK = 0.42, KERBEN = Object.freeze([-6, -12, -18, -24, -36, -48]);
/**
 * Ein Pegel: grün, ab −6 dB bernstein, über 0 dB rot, darüber sein Nachlauf und ein Strich für die Spitze. Dieselbe Teilung
 * wie die Faderbahn daneben, alle Kanten auf Gerätepixeln. Malt nur, wenn sich einer bewegt.
 */
function pegelSaeule(spalten) {
  const reihe = () => new Float32Array(spalten), wert = reihe(), nach = reihe(), halt = reihe(), bis = new Float64Array(spalten);
  const alle = [wert, nach, halt], lagen = [[nach, NACHLAUF_DECK], [wert, 1]]; let bild = '';
  return {
    ruht: () => alle.every(r => r.every(w => w < 0.004)),
    /** @param {number|number[]} ziel linear, je Spalte  */
    folge(dt, ziel, jetzt) {
      for (let i = 0; i < spalten; i++) {
        const z = (Array.isArray(ziel) ? ziel[i] : ziel) || 0;
        wert[i] = pegelFall(wert[i], z, dt); nach[i] = Math.max(wert[i], nach[i] * Math.exp(-dt / NACHLAUF_S));
        if (wert[i] >= halt[i]) { halt[i] = wert[i]; bis[i] = jetzt + 1200; } else if (jetzt > bis[i]) halt[i] *= Math.exp(-dt / 0.35);
      }
    },
    /** Die Leinwand ist leer: Das nächste Mal wird auf jeden Fall gemalt. */
    vergiss() { bild = ''; },
    /** Malt den Pegel in die Spalten `X` bis `X + B` einer Leinwand der Höhe `H`, alles in Gerätepixeln; `deck` unter 1 lässt ihn zurücktreten. */
    male(ctx, t, d, X, B, H, deck = 1) {
      const stelle = linear => Math.round(pegelAnteil(linear) * H); let neu = `${t.thema} ${deck}`;
      for (let i = 0; i < spalten; i++) neu += `|${stelle(wert[i])},${stelle(nach[i])},${stelle(halt[i])}`;
      if (neu === bild) return;
      bild = neu;
      const warn = Math.round(faderAnteil(-6) * H), null0 = Math.round(faderAnteil(0) * H), eins = Math.max(1, Math.round(d)), breit = Math.floor((B - (spalten - 1) * eins) / spalten), x = i => i * (breit + eins);
      // `von` und `zu` zählen von unten.
      const stueck = (x, b, von, zu, farbe) => { if (zu > von) { ctx.fillStyle = farbe; ctx.fillRect((X + x) / d, (H - zu) / d, b / d, (zu - von) / d); } };
      stueck(0, B, 0, H, t.glas);
      for (const [r, deckung] of lagen) {
        ctx.globalAlpha = deckung;
        for (let i = 0; i < spalten; i++) { const a = stelle(r[i]); stueck(x(i), breit, 0, Math.min(a, warn), t.gut); stueck(x(i), breit, warn, Math.min(a, null0), t.jetzt); stueck(x(i), breit, null0, a, t.rot); }
      }
      for (const db of KERBEN) { const y = Math.round(faderAnteil(db) * H); stueck(0, B, y - eins, y, t.glas); }
      for (let i = 0; i < spalten; i++) { const s = stelle(halt[i]); if (s > 2 * eins) stueck(x(i), breit, s - 2 * eins, s, s > null0 ? t.rot : s > warn ? t.jetzt : t.mess); }
      if (deck >= 1) return;
      // Der ganze Pegel tritt zurück wie sein Zug: erst voll gemalt, dann als ein Stück durchscheinend.
      ctx.save(); ctx.beginPath(); ctx.rect(X / d, 0, B / d, H / d); ctx.clip();
      ctx.globalCompositeOperation = 'destination-in'; ctx.globalAlpha = deck; ctx.fillRect(X / d, 0, B / d, H / d); ctx.restore();
    },
  };
}
/** Ein Pegel auf seiner eigenen Leinwand: die Summe, die Glieder einer Effektkette. */
export function pegelBild(canvas, spalten = 1) {
  const f = flaeche(canvas), s = pegelSaeule(spalten);
  return {
    ruht: s.ruht,
    zeichne(dt, ziel, jetzt) {
      s.folge(dt, ziel, jetzt);
      if (!f.messen()) return;
      if (f.neu) { f.neu = false; s.vergiss(); }
      s.male(f.ctx, tinte(canvas), f.d, 0, canvas.width, canvas.height);
    },
  };
}
/**
 * Die Pegel aller Züge auf einer Leinwand über ihrer Reihe. Gemalt wird ein Pegel weiter nur, wenn er sich bewegt, und nur an seinem
 * Platz: dem Feld in seiner Bahn, das auch seinen Rahmen trägt. Gemessen wird nach dem Setzen der Seite.
 */
export function pegelWand(canvas) {
  const ctx = canvas.getContext('2d'), beobachtet = typeof globalThis.ResizeObserver === 'function';
  let orte = [], b = 0, h = 0, d = 1, neu = true;
  function miss() {
    const r = canvas.getBoundingClientRect(); b = r.width; h = r.height; d = Math.min(2, globalThis.devicePixelRatio || 1); neu = true;
    for (const o of orte) { const p = o.platz.getBoundingClientRect(); o.x = p.left - r.left; o.b = p.width; }
  }
  const waechter = beobachtet ? groessenWaechter(miss) : null;
  // Neu beobachtet meldet er sich nach dem nächsten Setzen, auch wenn die Reihe gleich breit bleibt.
  const nochmal = () => { if (waechter) { waechter.unobserve(canvas); waechter.observe(canvas); } else miss(); };
  function richte() {
    neu = false;
    const w = Math.round(b * d), hh = Math.round(h * d);
    if (canvas.width !== w || canvas.height !== hh) { canvas.width = w; canvas.height = hh; }
    ctx.setTransform(d, 0, 0, d, 0, 0); ctx.clearRect(0, 0, b, h);
    for (const o of orte) o.s.vergiss();
  }
  return {
    leere() { orte = []; neu = true; },
    /** Ein Pegel mehr, am Platz `platz`. */
    dazu(platz) { const o = {platz, x: 0, b: 0, s: pegelSaeule(1)}; orte.push(o); nochmal(); return o; },
    /** `true`: Er bewegt sich noch. */
    zeichne(o, dt, ziel, jetzt, deck = 1) {
      o.s.folge(dt, ziel, jetzt);
      if (b && h && o.b) {
        if (neu) richte();
        const X = Math.round(o.x * d);
        o.s.male(ctx, tinte(canvas), d, X, Math.round((o.x + o.b) * d) - X, canvas.height, deck);
      }
      return !o.s.ruht();
    },
    weg() { waechter?.disconnect(); orte = []; },
  };
}
