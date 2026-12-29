// Ein Regler schwingt im Takt: vier Formen, acht Längen, rein gerechnet.
import { istStufig } from './fahrt-abschnitt.js';
import { PUNKTE_MAX } from './fahrt-grenzen.js';
import { fahrtRaum, rest, wertBei } from './fahrt-rechnung.js';
import { anteilZuWert, wertZuAnteil } from './geraet-katalog.js';

export const FORMEN = Object.freeze([
  { id: 'feder', name: 'Feder', symbol: 'feder' },
  { id: 'welle', name: 'Welle', symbol: 'sinus' },
  { id: 'rampe', name: 'Rampe', symbol: 'saege' },
  { id: 'treppe', name: 'Treppe', symbol: 'treppe' },
].map(Object.freeze));

/** Die Längen eines Umlaufs in Ticks (960 je Schlag). `wort` steht auf der Taste, `name` im Satz. */
export const LAENGEN = Object.freeze([[240, '1/16', '1/16'], [480, '1/8', '1/8'], [960, '1/4', '1/4'], [1920, '1/2', '1/2'], [3840, '1', '1 Takt'], [7680, '2', '2 Takte'],
  [15360, '4', '4 Takte'], [30720, '8', '8 Takte']].map(([ticks, wort, name]) => Object.freeze({ ticks, wort, name })));

const TAKT = 3840, KANTE = 24, FEHLER = 0.018;
/** Stellen je Schwingung, an denen Stützen liegen dürfen, und die Höhen, die eine Stütze im erlaubten Streifen haben kann. */
const RASTER = 60, HOEHEN = 5;
/** So viel Weg (Anteil des Reglers) braucht eine Bewegung; darunter ist keine. */
export const WEG_AB = 0.01;
/** So weit darf eine gelesene Fahrt neben der Form liegen, und so viele Stellen dürfen es nicht (Kanten nach dem Strecken). */
const ERKANNT = 0.06, DANEBEN = 0.15;

const kante = (weite) => Math.min(KANTE, weite / 16);
/** Schwingungen der Feder oder Stufen der Treppe je Umlauf. Nichts schwingt schneller als ein Sechzehntel, und keine Stufe ist
 * kürzer als ein Zweiunddreißigstel: Darunter hört man keine Bewegung mehr, sondern ein Schnarren. */
export function teileVon(form, weite) {
  if (form === 'feder') return weite <= 240 ? 1 : weite <= 960 ? 2 : 4;
  if (form === 'treppe') return weite <= 240 ? 2 : weite <= 960 ? 4 : 8;
  return 1;
}

/** Die Form an der Stelle `t` (Ticks) eines Umlaufs: 0 Ruhe, 1 Ziel. */
export function formBei(form, t, weite, teile = teileVon(form, weite)) {
  const x = rest(t, weite), k = kante(weite), um = weite - k;
  if (form === 'welle') return (1 - Math.cos(2 * Math.PI * x / weite)) / 2;
  if (form === 'rampe') return x < um ? x / um : (weite - x) / k;
  if (form === 'treppe') {
    const stufe = weite / teile, i = Math.min(teile - 1, Math.floor(x / stufe)), flanke = Math.min(k, stufe / 4), ab = (i + 1) * stufe - flanke;
    const jetzt = i / (teile - 1), dann = i + 1 < teile ? (i + 1) / (teile - 1) : 0;
    return x < ab ? jetzt : jetzt + (dann - jetzt) * (x - ab) / flanke;
  }
  const aus = (u) => Math.exp(-3 * u) * Math.cos(2 * Math.PI * teile * u);
  return x < um ? aus(x / weite) : aus(um / weite) + (1 - aus(um / weite)) * (x - um) / k;
}

/** Wo die erste Schwingung eines Umlaufs am Ziel ist, in Ticks: Dort sitzt der Griff. */
export const zielStelle = (form, weite) => ({ feder: 0, welle: weite / 2, rampe: weite - kante(weite), treppe: weite * 0.9 }[form]);

/** Was die Bewegung `{ form, weite, teile? }` zwischen `b` und `z` bei `t` stellt. */
export function bewegungWert(param, { form, weite, teile, b, z }, t) {
  const raum = fahrtRaum(param), a = raum.hin(b);
  return raum.her(a + (raum.hin(z) - a) * formBei(form, t, weite, teile));
}

/**
 * Die wenigsten geraden Stücke, die `f` an den Stellen `x` (aufsteigend) mit höchstens `fehler` folgen: `[[Stelle, Wert]]`. Anfang und
 * Ende stehen genau, dazwischen liegt jede Stütze irgendwo im Streifen um die Kurve. Von jeder Stütze aus zählt nur, welche
 * Steigungen bis hierher im Streifen bleiben; darum ist das in ein bis zwei Millisekunden getan.
 */
export function stuetzen(x, f, fehler = FEHLER, unten = -Infinity, oben = Infinity) {
  const n = x.length - 1, w = x.map(f), lo = w.map((v) => Math.max(unten, v - fehler)), hi = w.map((v) => Math.min(oben, v + fehler));
  const hoehe = (i, l) => (i === 0 || i === n ? w[i] : lo[i] + (hi[i] - lo[i]) * l / (HOEHEN - 1));
  const zahl = new Int32Array((n + 1) * HOEHEN).fill(1 << 30), her = new Int32Array(zahl.length).fill(-1);
  zahl[0] = 0;
  for (let i = 0; i < n; i++) for (let l = 0; l < HOEHEN; l++) {
    const hier = i * HOEHEN + l;
    if (zahl[hier] === 1 << 30) continue;
    const v = hoehe(i, l);
    for (let j = i + 1, a = -Infinity, b = Infinity; j <= n && a <= b; j++) {
      const d = x[j] - x[i];
      for (let m = 0; m < (j === n ? 1 : HOEHEN); m++) {
        const steigt = (hoehe(j, m) - v) / d, dort = j * HOEHEN + m;
        if (steigt >= a - 1e-12 && steigt <= b + 1e-12 && zahl[hier] + 1 < zahl[dort]) { zahl[dort] = zahl[hier] + 1; her[dort] = hier; }
      }
      a = Math.max(a, (lo[j] - v) / d); b = Math.min(b, (hi[j] - v) / d);
    }
  }
  const heraus = [];
  for (let k = n * HOEHEN; k >= 0; k = her[k]) heraus.unshift([x[Math.floor(k / HOEHEN)], hoehe(Math.floor(k / HOEHEN), k % HOEHEN)]);
  return heraus;
}

/** Die Enden des Reglers in der Einheit der Form, wenn die Ruhe bei `a` liegt und das Ziel `weg` weiter (beide 0 bis 1). */
const enden = (a, weg) => (weg > 0 ? [-a / weg, (1 - a) / weg] : [(1 - a) / weg, -a / weg]);

/** Die Stützen eines Umlaufs, `[[Tick, Form]]`; `unten` und `oben` siehe `enden`. */
function formStuetzen(form, weite, teile, unten = -Infinity, oben = Infinity) {
  const k = kante(weite), um = weite - k, f = (t) => Math.min(oben, Math.max(unten, formBei(form, t, weite, teile)));
  if (form === 'rampe') return [[0, 0], [um, 1], [weite, 0]];
  if (form === 'treppe') {
    const stufe = weite / teile, flanke = Math.min(k, stufe / 4);
    return [...Array.from({ length: teile }, (_, i) => [[i * stufe, i / (teile - 1)], [(i + 1) * stufe - flanke, i / (teile - 1)]]).flat(), [weite, 0]];
  }
  const n = RASTER * Math.max(2, teile), x = Array.from({ length: n + 1 }, (_, i) => i * weite / n);
  if (form === 'welle') return stuetzen(x, (t) => (t === weite ? 0 : f(t)), FEHLER, 0, 1);
  // Wo die Feder am Ende des Reglers anstößt, hat die Kurve eine Ecke: Dort darf eine Stütze stehen, auf den Tick genau.
  const frei = (t) => f(t) > unten && f(t) < oben, stellen = [...x.filter((t) => t < um), um];
  const ecken = stellen.slice(1).flatMap((bis, i) => {
    let a = stellen[i], b = bis;
    if (frei(a) === frei(b)) return [];
    while (b - a > 1) { const m = Math.round((a + b) / 2); if (frei(m) === frei(a)) a = m; else b = m; }
    return [a, b].filter((t) => t > stellen[i] && t < bis);
  });
  return [...stuetzen([...stellen, ...ecken].sort((a, b) => a - b), f, FEHLER, unten, oben), [weite, 1]];
}

/**
 * Ein Umlauf als Periode für `bewegungenEinsetzen`: `{ periode: [{ t, w }], weite, genau }`. `genau`: Die Punkte stehen schon so da, wie sie
 * ins Projekt sollen, niemand dünnt sie aus. Sieben Stellen je Wert genügen und machen die Datei kleiner.
 */
export function bewegungPeriode(param, bewegung) {
  const { form, weite, b, z, teile = teileVon(form, weite) } = bewegung;
  if (istStufig(param) || param?.id === 'pegelDb') {
    const raster = Math.max(5, weite / 192), n = Math.round(weite / raster);
    return { periode: Array.from({ length: n + 1 }, (_, i) => ({ t: i * raster, w: bewegungWert(param, bewegung, Math.min(i * raster, weite - 1e-6)) })), weite, genau: false };
  }
  const raum = fahrtRaum(param), a = raum.hin(b), weg = raum.hin(z) - a;
  if (!weg) return { periode: [{ t: 0, w: b }], weite, genau: true };
  const [unten, oben] = enden(a, weg);
  return { periode: formStuetzen(form, weite, teile, unten, oben).map(([t, f]) => ({ t, w: Number(raum.her(a + weg * f).toPrecision(7)) })), weite, genau: true };
}

/** Wie viele Punkte ein Umlauf kostet, wenn höchstens `hoechstens` frei sind. Ohne Anstoß am Ende des Reglers hängt das nur an Form und
 * Länge; eine Feder, die anstößt, braucht dort vielleicht zwei Stützen mehr je Schwingung. Genau gerechnet wird sie nur, wo es darauf
 * ankommt. */
const PUNKTE = new Map();
function punkteJeUmlauf(param, bewegung, hoechstens) {
  const { form, weite, b, z } = bewegung;
  if (istStufig(param)) {
    const stufe = (w) => anteilZuWert(param, wertZuAnteil(param, w)), { periode } = bewegungPeriode(param, bewegung);
    return periode.reduce((n, q, i) => n + (i > 0 && stufe(q.w) !== stufe(periode[i - 1].w) ? 1 : 0), 1);
  }
  const k = `${form}|${weite}`, raum = fahrtRaum(param), weg = raum.hin(z) - raum.hin(b), stoesst = form === 'feder' && weg && enden(raum.hin(b), weg)[0] > -1;
  if (!PUNKTE.has(k)) PUNKTE.set(k, formStuetzen(form, weite, teileVon(form, weite)).length - 1);
  const frei = PUNKTE.get(k);
  return stoesst && frei + 2 * teileVon(form, weite) > hoechstens ? bewegungPeriode(param, bewegung).periode.length - 1 : frei;
}

const taktSatz = (ticks) => { const n = ticks / TAKT; return n === 1 ? '1 Takt' : `${String(n).replace('.', ',')} Takte`; };
/** „1/8 passt“, „2 Takte passen“; eine Schleife von Hand kann auch drei Schläge lang sein. */
const mitTat = (ticks, eine, viele) => { const name = LAENGEN.find((x) => x.ticks === ticks)?.name ?? `${String(ticks / 960).replace('.', ',')} Schläge`; return `${name} ${/^1\b/.test(name) ? eine : viele}`; };
/** Warum Umläufe von `ticks` ein Muster von `laenge` Ticks sprengen; leer: Sie passen. `kostet(weite, hoechstens)`: so viele Punkte braucht
 * einer. Der Satz nennt die nächste Länge, die geht. */
export function umlaufSperre(ticks, laenge, kostet) {
  const passt = (weite) => laenge % weite === 0 && laenge / weite * kostet(weite, (PUNKTE_MAX - 1) * weite / laenge) + 1 <= PUNKTE_MAX;
  if (passt(ticks)) return '';
  const naechste = LAENGEN.find((x) => x.ticks > ticks && passt(x.ticks));
  return `${mitTat(ticks, 'passt', 'passen')} nicht in ${taktSatz(laenge)}.${naechste ? ` Nimm ${naechste.name}.` : ''}`;
}

/**
 * Warum ein Umlauf von `ticks` in ein Muster von `laenge` Ticks nicht passt; leer: Er passt. `regler` ist `{ param, b, z }`. Der Pegel
 * passt immer: Seine Stufen werden gröber, wenn es viele werden.
 */
export function laengeSperre(form, ticks, laenge, { param, b, z }) {
  if (!(laenge > 0)) return 'Das Muster ist leer';
  if (ticks > laenge) return `Das Muster hat nur ${taktSatz(laenge)}`;
  if (laenge % ticks) return `${mitTat(ticks, 'geht', 'gehen')} in ${taktSatz(laenge).replace('Takte', 'Takten')} nicht auf`;
  return umlaufSperre(ticks, laenge, (weite, hoechstens) => (param.id === 'pegelDb' ? 0 : punkteJeUmlauf(param, { form, weite, b, z }, hoechstens)));
}

/** Die Länge, die in dieses Muster passt und `wunsch` am nächsten liegt; `null`: keine. */
export function laengePasst(form, wunsch, laenge, regler) {
  const fern = (l) => Math.abs(Math.log2(l.ticks / wunsch)), frei = LAENGEN.filter((l) => !laengeSperre(form, l.ticks, laenge, regler));
  return frei.sort((x, y) => fern(x) - fern(y))[0]?.ticks ?? null;
}

/** Die Abstände, in denen der Pegel dieser Periode seine Stufen tragen kann (`musterPunkte`: zwanzig Ticks, bei vielen Stufen das Doppelte). */
function pegelRaster(periode, weite) {
  const wechsel = periode.filter((q, i) => i > 0 && q.w !== periode[i - 1].w);
  return [20, 40, 80, 160, 320].filter((r) => 2 * r <= weite && wechsel.every((q) => q.t % r === 0));
}

/**
 * Welche Form fährt diese Fahrtschleife? `{ form, weite, teile, b, z }`, sonst `null`. Es gibt keinen Vermerk im Projekt: Ruhe und Ziel
 * stehen an festen Stellen der Form, der Rest muss dazu passen.
 */
export function erkenne(periode, weite, param) {
  const raum = fahrtRaum(param), stufig = istStufig(param), pegel = param?.id === 'pegelDb', klemme = (a) => Math.min(1, Math.max(0, a));
  const lies = (t) => raum.hin(wertBei(periode, t, raum, stufig || pegel)), stufe = (a) => (stufig ? raum.hin(anteilZuWert(param, wertZuAnteil(param, raum.her(a)))) : a);
  let beste = null;
  for (const raster of pegel ? pegelRaster(periode, weite) : [weite / 96]) {
    const n = Math.min(192, Math.floor(weite / raster)), stellen = Array.from({ length: n }, (_, i) => (pegel ? Math.floor(i * weite / n / raster) * raster : (i + 0.5) * raster)), ist = stellen.map(lies);
    for (const { id: form } of FORMEN) for (const teile of form === 'feder' ? [1, 2, 4] : form === 'treppe' ? [2, 4, 8] : [1]) {
      const f = stellen.map((t) => formBei(form, t, weite, teile));
      // Ein Pegel trifft Ruhe und Ziel selten genau: Dort zählen die zwei Stufen, die ihnen am nächsten sind.
      const [ta, tz] = pegel ? [Math.abs, (x) => -x].map((fern) => stellen[f.reduce((k, x, i) => (fern(x) < fern(f[k]) ? i : k), 0)])
        : { feder: [weite / (4 * teile), 0], welle: [0, weite / 2], rampe: [0, weite * 0.75], treppe: [0, weite * 0.9] }[form];
      const fa = formBei(form, ta, weite, teile), wa = lies(ta), steigt = (lies(tz) - wa) / (formBei(form, tz, weite, teile) - fa), a = wa - steigt * fa;
      // Nur die Feder schwingt über die Ruhe hinaus. Bei den anderen ist das Ziel die fernste Stufe.
      const weg = stufig && form !== 'feder' ? ist.reduce((x, w) => (Math.abs(w - a) > Math.abs(x) ? w - a : x), 0) : steigt;
      if (!(Math.abs(weg) >= WEG_AB) || !Number.isFinite(a)) continue;
      let fern = 0, daneben = 0;
      for (let i = 0; i < n; i++) {
        const d = Math.abs(ist[i] - stufe(klemme(a + weg * f[i])));
        fern += d;
        if (d > ERKANNT * Math.abs(weg) + (pegel ? 0.001 : 0)) daneben++;
      }
      if (daneben <= DANEBEN * n && !(beste?.fern <= fern / n + 1e-9)) beste = { fern: fern / n, form, teile, a, weg };
    }
  }
  return beste && { form: beste.form, weite, teile: beste.teile, b: raum.her(beste.a), z: raum.her(beste.a + beste.weg) };
}
