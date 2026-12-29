// Die Fahrt in der Zeile: Hinter den Noten jeder Spur steht im Raster, wie ihr Hauptregler durch das Muster fährt.
//
// Höhe ist Knopfstellung, wie in der großen Bahn unter „Fahrten“.
import { stufenVon } from './geraet-katalog.js';
import { bahnenVon, hauptfahrt, hoertBei, stelleVon } from './seq-fahrt-modell.js';

/** So viele Stücke bekommt eine Strecke, die im Bild krumm ist. */
const BOGEN = 16;
/** Die Luft einer Zeile über und unter dem Weg des Reglers, in Pixeln. */
const RAND = 3;

// ── Der Zug ──

/**
 * Ein Sprung sind zwei Ecken auf demselben Schritt.
 */
export function fahrtZug(bahn, ticks, jeSchritt) {
  const { param: p, punkte } = bahn, stufig = !!stufenVon(p), zug = [];
  const ecke = (t, h) => { zug.push(t / jeSchritt, h); };
  if (!punkte.length || !(ticks > 0)) return zug;
  if (punkte[0].t > 0) for (const t of [0, punkte[0].t]) ecke(t, stelleVon(p, hoertBei(bahn, 0)));
  punkte.forEach((q, i) => {
    const h = stelleVon(p, q.w), naechster = punkte[i + 1], bis = naechster?.t ?? Math.max(ticks, q.t);
    ecke(q.t, h);
    if (!naechster || q.kurve === 'gehalten') { ecke(bis, h); return; }
    if (q.kurve !== 'exponentiell' && p.kurve !== 'quadratisch' && !stufig) return;
    for (let k = 1, vor = h; k < BOGEN; k += 1) {
      const t = q.t + (bis - q.t) * k / BOGEN, hier = stelleVon(p, hoertBei(bahn, t));
      if (stufig && hier !== vor) ecke(t, vor);
      ecke(t, hier); vor = hier;
    }
  });
  return zug;
}

function platz(zug, s) {
  let a = -1, b = zug.length / 2;
  while (b - a > 1) { const m = (a + b) >> 1; if (zug[2 * m] <= s) a = m; else b = m; }
  return a;
}
const dazwischen = (zug, i, s) => {
  const s0 = zug[2 * i], h0 = zug[2 * i + 1], weg = zug[2 * i + 2] - s0;
  return weg > 0 ? h0 + (zug[2 * i + 3] - h0) * (s - s0) / weg : h0;
};

/** Die Knopfstellung beim Schritt `s`, genau auf der gemalten Linie. */
export const stellungBei = (zug, s) => dazwischen(zug, Math.max(0, platz(zug, s)), s);

/** Ein Strich der Hand über dem Zug: `hoehen`, gleichmäßig vom Schritt `von` bis `bis`. */
export function mitStrich(zug, von, bis, hoehen) {
  const n = zug.length / 2, aus = [], ende = zug[2 * n - 2];
  let i = 0;
  for (; i < n && zug[2 * i] < von; i += 1) aus.push(zug[2 * i], zug[2 * i + 1]);
  if (von > 0) aus.push(von, stellungBei(zug, von));
  hoehen.forEach((h, k) => aus.push(von + (bis - von) * k / Math.max(1, hoehen.length - 1), h));
  if (bis < ende) aus.push(bis, stellungBei(zug, bis));
  for (; i < n; i += 1) if (zug[2 * i] > bis) aus.push(zug[2 * i], zug[2 * i + 1]);
  return aus;
}

/** Die Ecken zwischen `von` und `bis`, an beiden Rändern geschnitten. */
export function imBild(zug, von, bis) {
  const n = zug.length / 2;
  if (!n || !(bis > von)) return [];
  let i = Math.max(0, platz(zug, von));
  const aus = [von, dazwischen(zug, i, von)];
  for (i += 1; i < n && zug[2 * i] < bis; i += 1) aus.push(zug[2 * i], zug[2 * i + 1]);
  aus.push(bis, dazwischen(zug, i - 1, bis));
  return aus;
}

const grenzen = (zug) => {
  let tief = Infinity, hoch = -Infinity;
  for (let i = 1; i < zug.length; i += 2) { if (zug[i] < tief) tief = zug[i]; if (zug[i] > hoch) hoch = zug[i]; }
  return [tief, hoch];
};
/** Fährt der Knopf über so viel seines Wegs, füllt die Linie die Zeile; darunter wird sie nur langsam flacher. */
const VOLL = 0.4, STEIL = 0.4;
/**
 * Legt einen Zug in die Höhe seiner Zeile (0 bis 1). Eine Filterfahrt über eine halbe Oktave bewegt den Knopf um ein Zwanzigstel seines
 * Wegs, in einer Zeile einen Bildpunkt: Man hörte sie und sähe nichts. Darum werden kleine Wege gestreckt, eine große bleibt größer als
 * eine kleine, und jede bleibt so hoch in der Zeile, wie der Knopf steht.
 */
export function inZeile(zug) {
  const [tief, hoch] = grenzen(zug), weg = hoch - tief;
  if (!(weg > 1e-3)) return zug;
  const weit = Math.max(weg, Math.min(1, weg / VOLL) ** STEIL), mitte = (tief + hoch) / 2, dort = Math.max(weit / 2, Math.min(1 - weit / 2, mitte));
  return zug.map((v, i) => (i % 2 ? dort + (v - mitte) * weit / weg : v));
}

/**
 * Die ganze Fahrt für ihr Zeichen im Kopf, als Ecken (Ort und Höhe abwechselnd, je 0 bis 1): nur die Form, von ihrem tiefsten zu ihrem
 * höchsten Wert. Gezogen wird sie wie die Linie, nicht aus Stichproben. Wo mehr als vier Ecken in eine der `spalten` Bildpunkte fallen,
 * bleiben die erste, die tiefste, die höchste und die letzte; dasselbe Bild, und viele Umläufe werden ein dichtes Band.
 */
export function form(zug, bis, spalten) {
  const ecken = imBild(zug, 0, bis), [tief, hoch] = grenzen(ecken), weg = hoch - tief, aus = [], spalte = (i) => Math.floor(ecken[i] / bis * spalten);
  for (let i = 0, ende = 0; i < ecken.length; i = ende) {
    let unten = i, oben = i;
    for (; ende < ecken.length && spalte(ende) === spalte(i); ende += 2) {
      if (ecken[ende + 1] < ecken[unten + 1]) unten = ende;
      if (ecken[ende + 1] > ecken[oben + 1]) oben = ende;
    }
    for (const k of new Set([i, Math.min(unten, oben), Math.max(unten, oben), ende - 2])) aus.push(ecken[k] / bis, weg > 1e-3 ? (ecken[k + 1] - tief) / weg : 0.5);
  }
  return aus;
}

/** Wechselt eine Bewegung im Zeichen öfter die Richtung, verschwimmt sie zu einem Klotz, und der sähe aus wie die Lampe im Reiter. */
const WENDEN = 4;
/**
 * Bis zu welchem Schritt das Zeichen eine Fahrt zeigt. Was kreist („Schwingen“, Fahrtschleife; `umlauf` in Schritten), zeigt nur so viele
 * Umläufe, dass man seine Form erkennt: Welle, Rampe und Treppe zwei, eine Feder, die ausschwingt, einen.
 */
function zeichenBis(zug, bis, umlauf) {
  if (!umlauf) return bis;
  const ecken = imBild(zug, 0, umlauf);
  let wenden = 0, richtung = 0;
  for (let i = 3; i < ecken.length; i += 2) { const r = Math.sign(ecken[i] - ecken[i - 2]); if (r && r !== richtung) { wenden += 1; richtung = r; } }
  return Math.min(bis, umlauf * Math.max(1, Math.floor(WENDEN / Math.max(2, wenden))));
}

/** Die Höhe einer Stelle des Zugs in einer Zeile von `h` Pixeln, ab ihrem oberen Rand. */
export const fahrtY = (stellung, h) => h - RAND - stellung * (h - 2 * RAND);

// ── Welche Fahrt für ihre Spur steht ──

const geoeffnet = new Map(), hoerer = new Set();
const heisst = ({ spur, kennung }) => `${spur}|${kennung}`;
let nummer = 0, letzte = '';
export const fahrtSeit = (fahrt) => geoeffnet.get(heisst(fahrt)) ?? 0;
/** An diesen Fahrten (`{spur, kennung}`) arbeitet er gerade: Ab jetzt steht jede für ihre Spur, unter mehreren einer Spur nach dem Rang. */
export function fahrtMerken(...fahrten) {
  const namen = fahrten.map(heisst), diese = namen.join();
  if (!diese || diese === letzte) return;
  letzte = diese; nummer += 1;
  for (const name of namen) geoeffnet.set(name, nummer);
  for (const fn of hoerer) fn();
}
/** Was in einem Muster in einer Zeile steht, je Nummer der jüngsten Fahrt darin. */
const dort = new Map();
/**
 * Die eine Fahrt aus `bahnen`, die in diesem Muster für ihre Zeile steht, im Raster wie im Reiter. `zeile` ist die Kennung der Spur, an einem
 * zugeklappten Gerät die aller seiner Spuren.
 *
 * Was dasteht, bleibt, auch wenn es ausgeht.
 */
export function stehtFuer(projekt, musterId, zeile, bahnen, gilt = true) {
  const seit = bahnen.reduce((s, b) => Math.max(s, fahrtSeit(b)), 0), ort = `${projekt?.id}|${musterId}|${zeile}|${seit}`, name = dort.get(ort);
  const steht = bahnen.filter((b) => heisst(b) === name), b = hauptfahrt(steht.length ? steht : bahnen, fahrtSeit);
  if (b && gilt) dort.set(ort, heisst(b));
  return b;
}
/** Ruft `fn`, sobald eine andere Fahrt für ihre Spur stehen kann, und bei jedem Zug an einer. */
export function beiFahrtWahl(fn) { hoerer.add(fn); return () => hoerer.delete(fn); }

/** Zieht im Reiter gerade eine Hand an einer Fahrt, geht ihre Linie im Raster mit, bevor etwas geschrieben ist: `{id, punkte, strich}`,
 * `strich` ist der gemalte Zug (`{t0, t1, h}`). `null`: Es gilt wieder der Stand. */
let unterHand = null;
export function fahrtUnterHand(neu) {
  if (!neu && !unterHand) return;
  unterHand = neu;
  for (const fn of hoerer) fn();
}

const dieselbe = (a, b) => a.id === b.id && a.an === b.an && a.malt === b.malt && a.name === b.name && a.bis === b.bis && a.zeichen === b.zeichen && a.alle.length === b.alle.length && a.alle.every((x, i) => x.id === b.alle[i].id)
  && a.zug.length === b.zug.length && a.zug.every((v, i) => v === b.zug[i]);

/** Welche Fahrt ein Druck auf das Zeichen öffnet: die, die es zeigt; steht genau sie schon offen da (`offen`), die nächste dieser Zeile. */
export function naechste({ id, spur, alle }, offen) {
  return offen === id ? alle[(alle.findIndex((x) => x.id === id) + 1) % alle.length] : { id, spur };
}

/**
 * `malt`: Die Hand malt gerade an ihr, und zu hören ist noch die alte. `alle` sind sämtliche Fahrten dieser Spuren (`{id, spur}`) in der
 * Reihenfolge des Reiters, `bis` ist das Musterende in Schritten, `zeichen` der Schritt, bis zu dem ihr Zeichen reicht (`zeichenBis`). Solange
 * eine Linie dieselbe ist, bleibt auch ihr Objekt dasselbe: Daran erkennt das Raster, dass nichts zu malen ist.
 */
export function rackFahrten() {
  let marke = [], hand = null, jeSpur = new Map(), vorn = new Map(), steht = null, schleifen = {}, je = new Map(), davor = new Map(), ticks = 0, jeSchritt = 240;
  const zugVon = (b) => {
    if (hand?.id !== b.id) return fahrtZug(b, ticks, jeSchritt);
    const zug = fahrtZug({ ...b, punkte: hand.punkte }, ticks, jeSchritt), s = hand.strich;
    return s ? mitStrich(zug, s.t0 / jeSchritt, s.t1 / jeSchritt, s.h) : zug;
  };
  return {
    lies(projekt, musterId, katalog) {
      const muster = projekt?.patterns?.find((m) => m.id === musterId);
      const neu = [musterId, projekt?.automation, muster?.automationIds, muster?.length.tick, projekt?.tracks, projekt?.extensions, katalog, nummer];
      const gleich = neu.length === marke.length && neu.every((x, i) => x === marke[i]);
      if (gleich && hand === unterHand) return false;
      if (gleich) {
        const betrifft = [hand?.id, unterHand?.id];
        hand = unterHand;
        for (const [name, f] of je) if (f?.alle.some((x) => betrifft.includes(x.id))) { davor.set(name, f); je.delete(name); }
        return true;
      }
      hand = unterHand; davor = je; je = new Map();
      marke = neu; ticks = Number(muster?.length.tick) || 0; jeSchritt = (projekt?.ppq ?? 960) / 4; jeSpur = new Map();
      // Solange der Katalog fehlt, kennt niemand den Weg dieses Reglers, und eine Linie auf falscher Höhe wäre gelogen.
      for (const b of bahnenVon(projekt, musterId, katalog)) if (katalog || !b.fest) { const l = jeSpur.get(b.spur); if (l) l.push(b); else jeSpur.set(b.spur, [b]); }
      steht = (zeile, bahnen) => stehtFuer(projekt, musterId, zeile, bahnen, !!katalog);
      vorn = new Map([...jeSpur].map(([spur, bahnen]) => [spur, steht(spur, bahnen)])); schleifen = projekt?.extensions?.fahrtschleifen ?? {};
      return true;
    },
    von(ids) {
      const name = ids.join();
      if (je.has(name)) return je.get(name);
      const bahnen = ids.flatMap((id) => jeSpur.get(id) ?? []), eigene = ids.flatMap((id) => vorn.get(id) ?? []), alt = davor.get(name);
      const b = ids.length > 1 && eigene.length ? steht(name, eigene) : eigene[0] ?? null;
      // Zieht die Hand an einer Schleife, zeigt das Zeichen sie ganz: Danach ist sie eine gewöhnliche Fahrt, und die Stelle, an der sie zieht, ist zu sehen.
      const unter = !!b && hand?.id === b.id, zug = b && inZeile(zugVon(b)), bis = ticks / jeSchritt;
      let fahrt = b && { id: b.id, spur: b.spur, kennung: b.kennung, name: b.param.name, an: b.an, malt: unter && !!hand.strich, alle: bahnen.map((x) => ({ id: x.id, spur: x.spur })),
        zug, bis, zeichen: zeichenBis(zug, bis, unter ? 0 : (schleifen[b.id] ?? 0) / jeSchritt) };
      if (fahrt && alt && dieselbe(alt, fahrt)) fahrt = alt;
      je.set(name, fahrt); return fahrt;
    },
  };
}
