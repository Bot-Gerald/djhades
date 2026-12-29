// Das Bild der gezeichneten Tonfahrt: Fünf Punkte liegen auf der Linie, und alles daran lässt sich anfassen.
//
//   ein Punkt     Zeit und Ton; der erste stellt, wie hoch die Kick beginnt, der letzte streckt die ganze Fahrt und stimmt sie
//   die Linie     biegt sich zwischen zwei Punkten und bleibt dabei unter dem Zeiger
//   Doppelklick   ein Punkt oder ein Bogen geht dorthin zurück, wo ihn das Preset hat
import { hzText } from './frequenz.js';
import { bildWerkzeug as W } from './geraet-modulbild.js';
import { BOGEN, HOEHE, HOEHE_MAX, HOEHE_MIN, STELLEN, ZEICHNEN, ZEIT, bogenDurch, halbton, legePunkte, stelleZeit, tonkurve, zuHalbton } from './tonkurve.js';
import { zeitText } from './trommel-modell.js';

const { OBEN, UNTEN, zug, haar, schrift, punkt, rgba, ort } = W;
const klemme = (x, a, b) => Math.min(b, Math.max(a, x));
/** So nah muss der Zeiger einem Punkt oder der Linie sein; daneben beginnt das Papier. */
const PUNKT_NAH = 13, LINIE_NAH = 8;
/** So breit ist ein Zeichen der Beschriftung (px), im Mittel. */
const ZEICHEN_PX = 5.3;
/** Näher rückt kein Punkt an seinen Nachbarn (s). */
const LUECKE_S = 0.0004;
/** Regler der Fahrt, die auch ohne Zeichnung gelten, und die Grenzen der Dauer in Sekunden. */
const TIEFE = 'vcokick.sweepSemitones', SCHNALZ = 'vcokick.snapSemitones', DAUER = 'vcokick.sweepMs', SCHNALZ_ZEIT = 'vcokick.snapMs', TON = 'vcokick.tuneHz';
const DAUER_MIN = 0.005, DAUER_MAX = 0.3;
/** Der Strich der Hand: seine Stellen über die Breite, so nah am Grundton (HT) gilt die Fahrt als gelandet, und so weit (px) fährt sie, bevor
 * sie malt: Darunter ist es ein Tipp, und am ersten Punkt ist noch offen, ob sie ihn zieht. */
const STRICH = 128, GELANDET = 0.7, MALT_AB = 6;
/** Wer so nah am linken Rand (px) ansetzt, meint den Anfang der Kick. */
const ANFANG_PX = 16;

/** Zeit und Ort: `x` und `t` sind Umkehrungen voneinander, `y` steht in Halbtönen über dem Grundton. */
function achsen(f, grund) {
  const spanne = Math.log2(f.oben / f.unten), fuss = Math.log2(grund / f.unten);
  return { x: (t) => Math.sqrt(Math.max(0, t) / f.ton), t: (x) => f.ton * Math.max(0, x) ** 2,
    y: (ht) => (fuss + ht / 12) / spanne, ht: (y) => 12 * (y * spanne - fuss) };
}
/** Die Stelle im Bild zu einer Zeit, für alles, was sonst noch darin steht. */
export const zeitStelle = (f, t) => Math.sqrt(Math.max(0, t) / f.ton);

/** Der Bogen der Linie an dieser Stelle des Bilds; hinter dem letzten Punkt keiner. */
export const bogenBei = (m, f, x) => { const t = f.ton * x * x; return t < m.ton.dauer ? BOGEN[m.ton.zeichnung.abschnitt(t)] : null; };

/** Ob ein Regler unter der Hand oder dem Zeiger steht. */
const beruehrt = (z, ...ids) => Boolean(z.hand?.some((id) => ids.includes(id)));

const MARKEN = Object.freeze([1, 2, 5, 10, 20, 50, 100, 200, 300, 500].map((ms) => ms / 1000));
/** Zeitmarken in runden Schritten, beschriftet, solange zwischen zweien Platz ist, und die Linie, auf der die Fahrt landet. Ganz links
 * beginnt die Kick: Dort bleibt die Zeile frei für den Ton des ersten Punkts. */
export function rasterZeichnung(g, z, m, f) {
  const a = achsen(f, m.ton.grund);
  let frei = 52;
  for (const t of MARKEN) {
    const x = a.x(t), wort = zeitText(t), ab = x * z.b + 3;
    if (x > 0.985) break;
    W.senkrecht(g, z, x, z.f.fein);
    if (ab < frei || ab > z.b - 71) continue;
    schrift(g, z, wort, ab, OBEN + 5);
    frei = ab + ZEICHEN_PX * wort.length + 9;
  }
  W.waagerecht(g, z, a.y(0), z.f.gitter);
}

/** Sechzehntel nach dem Schlag, die am unteren Rand stehen. */
const TAKTMARKEN = Object.freeze([[1, '1/16'], [2, '1/8'], [3, ''], [4, '1/4']]);
function taktmarken(g, z, f) {
  const je = 15 / z.live.bpm, unten = z.h - UNTEN;
  for (const [n, wort] of TAKTMARKEN) {
    const x = zeitStelle(f, n * je) * z.b, rechts = x + ZEICHEN_PX * wort.length + 9 < z.b;
    if (!(x < z.b - 6)) break;
    haar(g, x, unten - (wort ? 9 : 5), x, unten, z.f.schrift);
    if (wort) schrift(g, z, wort, x + (rechts ? 3 : -3), unten - 2, rechts ? 'left' : 'right');
  }
}

/** Der Ton zu einer Höhe über dem Grundton. */
const tonText = (grund, ht) => hzText(grund * halbton(ht));

/** Die Linie, so hell, wie die Kick an jeder Stelle noch klingt: ein Zug mit einem Verlauf, kein Stückwerk. */
function verlauf(g, z, p, hell) {
  const o = ort(z), w = new Path2D(), stufen = 14, farbe = g.createLinearGradient(0, 0, z.b, 0);
  p.forEach((q, i) => (i ? w.lineTo(o.x(q.x), o.y(q.y)) : w.moveTo(o.x(q.x), o.y(q.y))));
  for (let i = 0; i <= stufen; i += 1) farbe.addColorStop(i / stufen, rgba(z.f.licht, klemme(hell(i / stufen), 0, 1)));
  g.strokeStyle = farbe;
  g.lineWidth = 1.75;
  g.lineJoin = g.lineCap = 'round';
  g.setLineDash([]);
  g.stroke(w);
}

/** Welcher Punkt gemeint ist, unter der Hand, unter dem Zeiger oder über seinen Regler; beim Malen keiner. */
function gemeint(z) {
  if (z.merke.strich) return -1;
  return punktNr(z.greift) ?? [0, 1, 2, 3, 4].findIndex((i) => (i === 0 ? beruehrt(z, TIEFE, SCHNALZ) : i === 4 ? beruehrt(z, DAUER, TON) : beruehrt(z, ZEIT[i - 1])));
}

/** `note`: der Grundton, wie er heißt. Er steht neben dem letzten Punkt: So stimmt man die Kick auf das Stück. */
export function maleZeichnung(g, z, m, f, note = '') {
  const { grund, zeichnung } = m.ton, a = achsen(f, grund), o = ort(z), ton = m.toene[0], laut = Math.max(ton.h(0.0005), 0.05), n = Math.max(80, Math.round(z.b)), malt = Boolean(z.merke.strich);
  const linie = (von, bis) => { const k = Math.max(2, Math.round((bis - von) * n)); return Array.from({ length: k + 1 }, (_, i) => { const x = von + (bis - von) * i / k; return { x, y: klemme(a.y(zuHalbton(zeichnung.faktor(a.t(x)))), 0, 1) }; }); };
  const { punkte } = zeichnung, stellen = [...punkte.map((p) => a.x(p.t)), 1];
  // Jeder andere Regler unter der Hand bewegt die ganze Linie: Dann leuchtet sie ganz.
  const teile = [...ZEIT, ...HOEHE, ...BOGEN], ganz = malt || Boolean(z.hand?.some((id) => !teile.includes(id)));
  const an = (i) => beruehrt(z, BOGEN[i], ZEIT[i], HOEHE[i], ZEIT[i - 1], HOEHE[i - 1]), alles = linie(0, 1);
  zug(g, z, alles, { a: 0.28, dick: 1, flaeche: 0.1 });
  if (z.geist) return;
  taktmarken(g, z, f);
  if (ganz) zug(g, z, alles, { dick: 2, farbe: z.f.hell });
  else {
    verlauf(g, z, alles, (x) => 0.3 + 0.8 * Math.sqrt(ton.h(a.t(x)) / laut));
    BOGEN.forEach((_, i) => { if (an(i) && stellen[i + 1] - stellen[i] > 1e-4) zug(g, z, linie(stellen[i], stellen[i + 1]), { dick: 2.25, farbe: z.f.hell }); });
  }
  if (malt) maleStrich(g, z, z.merke.strich);
  // Die Punkte sind Griffe, also immer als Ringe zu sehen. Beim Malen folgen sie der Hand, keiner ist gemeint.
  const wer = gemeint(z), y = (p) => o.y(klemme(a.y(p.ht), 0, 1)), schild = wer >= 0 && z.nah;
  punkte.forEach((p, i) => punkt(g, { ...z, nah: true }, klemme(stellen[i] * z.b, 5, z.b - 5), y(p), i === wer));
  if (note && !(schild && wer >= 3)) {
    const x = stellen[4] * z.b, rechts = x + 12 + ZEICHEN_PX * note.length < z.b - 30;
    schrift(g, z, note, x + (rechts ? 12 : -12), y(punkte[4]) - 5, rechts ? 'left' : 'right', rgba(z.f.mess, 0.95));
  }
  if (!schild) { z.merke.schild = undefined; return; }
  beschrifte(g, z, punktText(punkte[wer], grund) + (wer === 4 && note ? `  ${note}` : ''), klemme(stellen[wer] * z.b, 5, z.b - 5), y(punkte[wer]), (px) => y({ ht: zuHalbton(zeichnung.faktor(a.t(px / z.b))) }));
}
const punktNr = (kennung) => { const n = /^punkt(\d)$/.exec(kennung ?? '')?.[1]; return n ? n - 1 : null; };
/** Zeit und Ton eines Punkts; am Anschlag nur der Ton. */
const punktText = (p, grund, dazwischen = '  ') => (p.t > 0 ? `${p.t < 0.01 ? `${(p.t * 1000).toFixed(1).replace('.', ',')} ms` : zeitText(p.t)}${dazwischen}` : '') + tonText(grund, p.ht);
/** Was der Punkt unter der Hand gerade stellt: rechts über ihm, sonst dort, wo die Linie nicht durch die Schrift läuft. Wo es einmal
 * steht, bleibt es, solange dort Platz ist: Unter der Hand springt kein Schild. */
function beschrifte(g, z, text, x, y, linieY) {
  const breit = ZEICHEN_PX * text.length, rand = z.b - 32 - breit, erster = x < 10, oberst = OBEN + (erster ? 5 : 16), unterst = z.h - UNTEN - 4;
  const linie = (px) => Array.from({ length: 9 }, (_, i) => linieY(px + breit * i / 8)), mitte = klemme(x - breit / 2, 4, rand);
  const orte = [[x + 11, Math.max(oberst, y - (erster ? 2 : 5))], [x + 11, y + 15], [mitte, Math.min(y - 8, ...linie(mitte)) - 5], [mitte, Math.max(y + 8, ...linie(mitte)) + 14]];
  const frei = ([px, py]) => px <= rand && py >= oberst && py <= unterst && !linie(px).some((ly) => ly > py - 11 && ly < py + 4);
  const bisher = z.merke.schild, nr = bisher !== undefined && frei(orte[bisher]) ? bisher : Math.max(0, orte.findIndex(frei)), px = Math.min(orte[nr][0], rand), py = klemme(orte[nr][1], oberst, unterst);
  z.merke.schild = nr;
  g.fillStyle = rgba(z.f.grund, 0.82);
  g.fillRect(px - 2, py - 10, breit + 4, 13);
  schrift(g, z, text, px, py, 'left', rgba(z.f.hell, 1));
}
/** Was die Hand eben gezogen hat: dünn und hell über der Linie, die daraus wird. */
function maleStrich(g, z, s) {
  const o = ort(z);
  g.beginPath();
  s.weg.forEach(([x, y], i) => (i ? g.lineTo(x * z.b, o.y(y)) : g.moveTo(x * z.b, o.y(y))));
  g.strokeStyle = rgba(z.f.hell, 0.55);
  g.lineWidth = 1;
  g.stroke();
}

// ── Griffe ──────────────────────────────────────────────────────────────────────────────────────────────────────
export function zeichenGriffe(z, m, sicht) {
  // Eingefroren, wie es beim Zufassen steht: Unter der Hand wandert keine Skala.
  const f = { ...sicht }, { grund, zeichnung, schnalz, kurve, folgt, dauer } = m.ton, a = achsen(f, grund), o = ort(z), hoch = z.h - OBEN - UNTEN, { punkte } = zeichnung;
  const x = (t) => klemme(a.x(t) * z.b, 5, z.b - 5), y = (ht) => o.y(klemme(a.y(ht), 0, 1)), zeitBei = (t, dx) => a.t(a.x(t) + dx / z.b), hoeheBei = (ht, dy) => a.ht(klemme(a.y(ht) - dy / hoch, 0, 1));
  const aus = [], griff = (nr, ids, rechne, mehr) => aus.push({ kennung: `punkt${nr + 1}`, ids, nah: PUNKT_NAH, wort: `Punkt ${nr + 1}: ${punktText(punkte[nr], grund, ', ')}`, danach: `bogen${nr + 1}`, punkt: { x: x(punkte[nr].t), y: y(punkte[nr].ht) }, rechne, ...mehr });
  const alle = [TIEFE, SCHNALZ, DAUER, SCHNALZ_ZEIT, ...ZEIT, ...HOEHE, ...BOGEN].filter((id) => z.hat(id)), hoeheVon = (py) => klemme(1 - (py - OBEN) / hoch, 0, 1);
  // `merke.strich` zeigt den Strich im Bild, solange die Hand ihn zieht; mit ihr geht er.
  const beginne = (s) => { z.merke.strich = s.strich = neuerStrich(a, zeichnung, klemme(s.x / z.b, 0, 1), hoeheVon(s.y), ANFANG_PX / z.b); }, lass = () => { z.merke.strich = null; };
  const male = (s) => { ziehe(s.strich, a, klemme(s.letztX / z.b, 0, 1), hoeheVon(s.letztY)); return ausStrich(s.strich, a, m.ton, z.wert(SCHNALZ_ZEIT)); };
  // Der Anfang gehört Tiefe und Schnalz gemeinsam: Erst gibt die Tiefe nach, dann der Schnalz. Wer zuerst weiter zur Seite fährt als hinauf oder
  // hinunter, malt.
  griff(0, alle, (s, dx, dy) => {
    const quer = Math.abs(s.letztX - s.x), auf = Math.abs(s.letztY - s.y);
    if (s.malt === undefined && Math.hypot(quer, auf) >= MALT_AB) { s.malt = quer > auf; if (s.malt) beginne(s); }
    if (s.malt) return male(s);
    const ht = klemme(hoeheBei(punkte[0].ht, dy), 0, HOEHE_MAX);
    return [[TIEFE, Math.max(0, ht - schnalz)], [SCHNALZ, Math.min(schnalz, ht)]];
  }, { zeigt: [TIEFE, SCHNALZ], ende: lass, preset: [TIEFE, SCHNALZ] });
  ZEIT.forEach((id, i) => {
    const p = punkte[i + 1], [von, bis] = [punkte[i].t + LUECKE_S, punkte[i + 2].t - LUECKE_S];
    griff(i + 1, [id, HOEHE[i]], (s, dx, dy) => [[id, klemme(zeitBei(p.t, dx), Math.min(von, bis), Math.max(von, bis)) / dauer], [HOEHE[i], klemme(hoeheBei(p.ht, dy), HOEHE_MIN, HOEHE_MAX)]],
      { zurueck: () => { const d = daheim(z, m); return [[id, d.zeit[i]], [HOEHE[i], d.hoehe[i]]]; } });
  });
  // Das Ende streckt die ganze Zeichnung. Ein Schnalz, der länger wäre als sie, wird mit ihr kurz.
  const lang = z.hat(SCHNALZ_ZEIT) && z.wert(SCHNALZ_ZEIT) > z.wert(DAUER);
  griff(4, [DAUER, ...(lang ? [SCHNALZ_ZEIT] : []), ...(folgt ? [] : [TON])], (s, dx, dy) => {
    const ms = 1000 * klemme(zeitBei(dauer, dx), DAUER_MIN, DAUER_MAX);
    return [[DAUER, ms], ...(lang ? [[SCHNALZ_ZEIT, ms]] : []), ...(folgt ? [] : [[TON, grund * halbton(hoeheBei(0, dy))]])];
  }, { seitwaerts: true });
  BOGEN.forEach((id, i) => {
    const [p, q] = [punkte[i], punkte[i + 1]], [von, bis] = [a.x(p.t), a.x(q.t)];
    if (!(bis - von > 0.01) || Math.abs(q.ht - p.ht) < 0.5) return;
    const bei = (stelle) => zuHalbton(zeichnung.faktor(a.t(stelle))), mitte = (von + bis) / 2;
    aus.push({ kennung: `bogen${i + 1}`, ids: [id], nah: LINIE_NAH, zeiger: 'bogen', punkt: { x: mitte * z.b, y: y(bei(mitte)) },
      linie: (px, py) => (px / z.b > von && px / z.b < bis ? Math.abs(py - y(bei(px / z.b))) : Infinity),
      // Die Stelle, an der die Hand die Linie gefasst hat, folgt ihr.
      rechne: (s, dx, dy) => { const stelle = klemme(s.x / z.b, von + 0.004, bis - 0.004), t = a.t(stelle); return [[id, bogenDurch(p.ht, q.ht, (t - p.t) / (q.t - p.t), hoeheBei(bei(stelle), dy), kurve)]]; },
      zurueck: () => [[id, daheim(z, m).bogen[i]]] });
  });
  aus.push({ kennung: 'strich', ids: alle, zeigt: [], flaeche: true, zeiger: 'stift', ruhe: MALT_AB, punkt: { x: z.b / 2, y: null }, beginn: beginne, rechne: male, ende: lass,
    // Zweimal schnell getippt ist die Trommel gespielt, nicht die Zeichnung gelöscht.
    zurueck: () => [] });
  return aus;
}

/** Wo Punkte und Bögen hingehören, wenn die Hand sie loslässt: in die Zeichnung des Presets, sonst auf die Fahrt aus den Reglern. */
function daheim(z, m) {
  if (z.preset?.(ZEICHNEN) >= 0.5) return { zeit: ZEIT.map(z.preset), hoehe: HOEHE.map(z.preset), bogen: BOGEN.map(z.preset) };
  return aufDerFahrt(m.ton);
}
/** Die Zeichnung, die genau auf der Fahrt aus den Reglern liegt. */
export function aufDerFahrt({ fahrt, grund, dauer, kurve }) {
  return legePunkte(Float64Array.from({ length: STELLEN + 1 }, (_, k) => (k === STELLEN ? 0 : zuHalbton(fahrt(stelleZeit(k) * dauer) / grund))), kurve);
}
/** Eine Zeichnung als Werte ihrer Regler. */
export const alsWerte = ({ zeit, hoehe, bogen }) => Object.fromEntries([...ZEIT.map((id, i) => [id, zeit[i]]), ...HOEHE.map((id, i) => [id, hoehe[i]]), ...BOGEN.map((id, i) => [id, bogen[i]])]);

// ── Der Strich ──────────────────────────────────────────────────────────────────────────────────────────────────
/**
 * Die Linie, wie sie jetzt ist, als Papier über die ganze Breite; die Hand malt hinein. `weg` ist ihr Zug, zum Zeichnen. Setzt sie vor
 * `anfang` an, beginnt die Kick auf ihrer Höhe.
 */
export function neuerStrich(a, zeichnung, x, y, anfang = 0) {
  const ht = Float64Array.from({ length: STRICH + 1 }, (_, i) => zuHalbton(zeichnung.faktor(a.t(i / STRICH))));
  if (x <= anfang) ht.fill(klemme(a.ht(y), HOEHE_MIN, HOEHE_MAX), 0, Math.round(x * STRICH) + 1);
  return { ht, weg: [[x, y]], letzter: a.x(zeichnung.punkte.at(-1).t), amEnde: false };
}
/** Die Hand zieht weiter nach (x, y), beides 0..1: Alles, was sie dabei überstreicht, gilt neu. */
export function ziehe(s, a, x, y) {
  const [x0, y0] = s.weg.at(-1);
  if (Math.abs(x - x0) + Math.abs(y - y0) < 1e-6) return;
  s.weg.push([x, y]);
  const [i0, i1] = [x0, x].map((v) => klemme(Math.round(v * STRICH), 0, STRICH)), n = Math.abs(i1 - i0), r = Math.sign(i1 - i0) || 1;
  for (let k = n ? 1 : 0; k <= n; k += 1) s.ht[i0 + r * k] = klemme(a.ht(y0 + (y - y0) * (n ? k / n : 1)), HOEHE_MIN, HOEHE_MAX);
  // Wer den Grundton erreicht, ist gelandet.
  const gelandet = r > 0 && Math.abs(s.ht[i1]) < GELANDET;
  if (gelandet) s.ht.fill(0, i1);
  if (gelandet || Math.max(x0, x) >= s.letzter) s.amEnde = true;
}
/** Die Regler, mit denen die Kick den Strich fährt. */
export function ausStrich(s, a, { schnalz, kurve, dauer: bisher }, schnalzMs = 0) {
  let ende = STRICH;
  while (ende > 1 && Math.abs(s.ht[ende - 1]) < GELANDET / 2) ende -= 1;
  const dauer = s.amEnde ? klemme(a.t(ende / STRICH), DAUER_MIN, DAUER_MAX) : bisher, weit = a.x(dauer) * STRICH;
  const bei = (v) => { const i = Math.min(STRICH - 1, Math.floor(v)); return s.ht[i] + (s.ht[i + 1] - s.ht[i]) * (v - i); };
  const linie = Float64Array.from({ length: STELLEN + 1 }, (_, k) => (k === STELLEN ? 0 : bei(k / STELLEN * weit))), start = Math.max(0, linie[0]);
  const lang = s.amEnde ? [[DAUER, dauer * 1000], ...(schnalzMs > dauer * 1000 ? [[SCHNALZ_ZEIT, dauer * 1000]] : [])] : [];
  return [[TIEFE, Math.max(0, start - schnalz)], [SCHNALZ, Math.min(schnalz, start)], ...lang, ...Object.entries(alsWerte(legePunkte(linie, kurve)))];
}

// ── Die Formtasten ──────────────────────────────────────────────────────────────────────────────────────────────
/** Das Zeichen einer fertigen Form ist ihre eigene Linie, gerechnet wie die Kick. */
export function formZeichen(form) {
  const NS = 'http://www.w3.org/2000/svg', bild = document.createElementNS(NS, 'svg'), linie = document.createElementNS(NS, 'path'), start = 36;
  const { faktor } = tonkurve({ start, dauer: 1, kurve: 0.5, zeit: form.zeit, hoehe: form.hoehe.map((h) => h * start), bogen: form.bogen });
  const punkte = Array.from({ length: 33 }, (_, i) => { const x = i / 32; return `${(1 + 18 * x).toFixed(1)} ${(9.6 - 8.4 * zuHalbton(faktor(x * x)) / start).toFixed(1)}`; });
  linie.setAttribute('d', `M${punkte.join('L')}`);
  for (const [k, v] of Object.entries({ fill: 'none', stroke: 'currentColor', 'stroke-width': '1.5', 'stroke-linecap': 'round', 'stroke-linejoin': 'round' })) linie.setAttribute(k, v);
  for (const [k, v] of Object.entries({ class: 'gi-form', viewBox: '0 0 20 13', width: '20', height: '13', 'aria-hidden': 'true', focusable: 'false' })) bild.setAttribute(k, v);
  bild.append(linie);
  return bild;
}
