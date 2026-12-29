// Das Modell der Fahrtenbahn: Bahnen eines Musters lesen, zwischen Wert und Höhe rechnen, einen gezeichneten Zug
// glätten und ausdünnen, und die Änderung als `{muster, setzen, weg}` formen.
//
// Höhe ist Knopfstellung.
import { formatiere, parameterVon, runde, stufenVon, wertZuAnteil, anteilZuWert } from './geraet-katalog.js';
import { PEGELBAHNEN, musterSicht } from './geraet-musterklang.js';
import { CLUB_NAME, CLUB_REGLER, clubZiel } from './clubfilter-fahrt.js';
import { fxAus, fxKennung, fxParam } from './effekt-fahrt.js';
import { abschnittErsetzen, aufLaenge, nurPunkte, punkteSchreiben, punkteVon, wertBei } from './fahrt-abschnitt.js';
import { PUNKTE_MAX } from './fahrt-grenzen.js';
import { vermerke } from './fahrt-tat.js';
import { notenFarbe } from './seq-geraete-rack.js';
import { BOGEN, HOEHE, ZEICHNEN, ZEIT } from './tonkurve.js';

/** Kurvenformen in der Reihenfolge des Griffs. */
export const KURVEN = Object.freeze(['linear', 'exponentiell', 'gehalten']);
export const KURVEN_NAMEN = Object.freeze({linear: 'gerade', exponentiell: 'weich', gehalten: 'gehalten'});
/** Der Pegel einer Spur als Regler; in der Bahn steht er als Faktor. */
export const PEGEL = Object.freeze({id: 'pegelDb', name: 'Pegel', einheit: 'dB', min: -60, max: 0, vorgabe: 0, kurve: 'pegel', fein: 0.1});
/** Bahnen des Mischwegs ohne Gerät. */
const FREMDE = Object.freeze({
  spurPegel: {id: 'spurPegel', name: 'Spurpegel', einheit: '', min: 0, max: 1, kurve: 'lin', fein: 0.01},
  filter: {id: 'filter', name: 'Filter', einheit: '', min: -1, max: 1, kurve: 'lin', fein: 0.01},
});

const klemme = (x, a, b) => Math.max(a, Math.min(b, x));

/** Wert → Höhe 0 (unten) bis 1 (oben) und zurück. */
export function stelleVon(p, w) {
  if (p.kurve === 'pegel') return klemme((w - p.min) / (p.max - p.min), 0, 1) ** 2;
  return wertZuAnteil(p, w);
}
export function wertVon(p, h) {
  const x = klemme(h, 0, 1);
  if (p.kurve === 'pegel') return runde({...p, kurve: 'lin'}, p.min + Math.sqrt(x) * (p.max - p.min));
  return runde(p, anteilZuWert(p, x));
}
/** Der Wert eines Reglers, wie ihn Bahn, Liste und Fahrtaufnahme nennen: Anteile sind Prozent, ein Bruch steht nirgends. */
export function text(p, w) {
  if (p.kurve === 'pegel' && w <= p.min) return 'still';
  return formatiere(p, w);
}

/** Das Symbol eines Reglers aus Kennung und Namen. */
const SYMBOLE = [[/^clubfilter\.position/, 'clubfilter'], [/^tantalos\.pluck/, 'tafelsaite'], [/^tantalos\.spring/, 'feder'], [/^empusa\.(bite|rebite)/, 'biss'], [/^empusa\.tooth/, 'tafelfm'], [/takttor/i, 'tor'], [/pegel|gain|level|volume/i, 'fader'], [/reso|guete/i, 'resonanz'], [/(env|huell).*(amount|okt|depth|tiefe)|envelope$/i, 'huellkurvetiefe'],
  [/highpass|hochpass|lowcut|\bhp/i, 'hochpass'], [/basehz|cutoff|filter.*hz|tiefpass|filter$/i, 'tiefpass'], [/filter/i, 'filter'],
  [/drive|biss|saett|dirt/i, 'drive'], [/decay|release|abkling|ausklang|nachlauf|tail/i, 'abklingen'], [/width|breite/i, 'breite'],
  [/detune|faecher|spread/i, 'geraetfaecher'], [/lfo|wobble|rate/i, 'sinus'], [/noise|rausch/i, 'rauschen'], [/accent|akzent/i, 'akzent'],
  [/glide|slide|gleit/i, 'gleiten'], [/tune|pitch|ton|stimm|semis/i, 'stimmung'], [/wave|form|shape/i, 'saege'], [/attack|klick|click|punch/i, 'huellkurve'],
  [/time|dauer|second/i, 'uhr'], [/mix|sub|osc/i, 'mixer'], [/hoehe|glanz|air|tone|hell/i, 'glanz'], [/send|raum|hall/i, 'raum']];
export function reglerSymbol(p) {
  const kennung = String(p?.id ?? '');
  for (const [re, name] of SYMBOLE) if (re.test(kennung)) return name;
  for (const [re, name] of SYMBOLE) if (re.test(String(p?.name ?? ''))) return name;
  return 'kurve';
}

const FAMILIE = {acid: 'acid', acidladder: 'acid', monoota: 'bass', tensionstring: 'bass', bass: 'bass', sub: 'bass', supersawpoly: 'synth', wavepoly: 'synth', phasepoly: 'synth',
  fxsweep: 'uebergang', fxtone: 'uebergang', fximpact: 'uebergang', tuttipoly: 'stimme', slicepoly: 'stimme'};
/** Die Gerätefamilie einer Spur (Name ihres Farbtokens) oder `null` für einen freien Klang. */
export function familieVon(spur) {
  const name = spur?.content?.instrument?.name ?? '';
  // Die Klangbänke tragen den Chor (Bank 0), das Schlagwerk (6) und die übrigen Instrumente.
  if (name === 'bankpoly') return { 0: 'stimme', 6: 'trommeln' }[Math.round(spur.content.instrument.parameters?.['sample.bank'] ?? 0)] ?? 'instrument';
  return FAMILIE[name] ?? (/^(drum|vco|kickrumble|roomclap|threerim|table)/.test(name) ? 'trommeln' : null);
}
/** Die Familienfarbe einer Spur als CSS-Wert, im Ton des Rasters. */
export const spurFarbe = spur => { const f = familieVon(spur); return f ? `var(--${notenFarbe(`familie-${f}`)})` : 'var(--fahrt-licht)'; };
/** Dieselbe Farbe auf dem Glas einer Anzeige: dort leuchtet sie; ein freier Klang bleibt Knochen. */
export const glasFarbe = farbe => { const f = /^var\(--(familie-[a-z]+)(?:-bogen)?\)$/.exec(farbe)?.[1]; return `var(--${f ? `${f}-display` : 'display-signal'})`; };

/** Was nie fährt: Mit einer anderen Klangbank schwiege die Spur. */
const FAEHRT_NIE = ['sample.bank'];
/** Am Gerät steht dieser Regler unter der Überschrift „Tonfahrt“; hier steht er allein, und „Fahrt fährt“ sagte nichts. Am Tom heißt er schon so. */
const ALLEIN = Object.freeze({'vcokick.sweepMs': 'Tonfahrt'});
/** Der Chor spielt die Bank der Stimmen: Seine Regler heißen hier wie am Gerät, und drei der Bank haben bei ihm keine Wirkung. */
const CHOR_NAMEN = Object.freeze({'sample.color': 'Vokal', 'sample.colorTarget': 'Zielvokal', 'sample.colorSeconds': 'Vokalweg', 'sample.motion': 'Schweben', 'sample.velocityColor': 'Anschlag färbt den Vokal'});
const CHOR_OHNE = ['sample.hit', 'sample.releaseLayer', 'sample.choke'];
/** An jeder anderen Klangbank spielt niemand „Sänger“; so heißen sie auch an ihrem Gerät. */
const BANK_NAMEN = Object.freeze({'sample.players': 'Spieler'});
/** Punkte und Bögen der gezeichneten Kick fahren erst, wenn sie zeichnet: Davor bewegte sich nichts. */
const GEZEICHNET = Object.freeze([...ZEIT, ...HOEHE, ...BOGEN]);
/** Je Klangart des Katalogs die fertige Liste, für den Chor und die Kick ohne Zeichnung eine eigene. */
const fahrbar = new WeakMap();
/**
 * Die Regler einer Spur, die fahren können, jeder mit einem Namen, der nur einmal vorkommt: „Filter · Abfall“ neben
 * „Lautstärke · Abfall“. Was das Gerät nie zeigt, steht auch hier nicht. `spur` trägt den Klang des Musters, um das es geht (`musterSicht`).
 */
export function fahrbareRegler(katalog, spur) {
  const klang = spur?.content?.instrument?.name, art = katalog?.klangarten?.find(k => k.name === klang);
  if (!art) return [];
  const chor = klang === 'bankpoly' && familieVon(spur) === 'stimme', ohne = chor ? CHOR_OHNE : klang === 'vcokick' && !(spur.content.instrument.parameters?.[ZEICHNEN] >= 0.5) ? GEZEICHNET : [], merk = fahrbar.get(art) ?? {};
  fahrbar.set(art, merk);
  return merk[chor ? 'chor' : ohne.length ? 'ohne' : 'art'] ??= (() => {
    const liste = art.parameter.filter(p => p.sichtbar !== 'nie' && !FAEHRT_NIE.includes(p.id) && !ohne.includes(p.id))
      .map(p => { const name = klang === 'bankpoly' ? (chor ? CHOR_NAMEN : BANK_NAMEN)[p.id] : null; return name ? {...p, name} : p; });
    const oft = new Map();
    for (const p of liste) oft.set(p.name, (oft.get(p.name) ?? 0) + 1);
    return liste.map(p => (oft.get(p.name) > 1 ? {...p, name: `${/filter/i.test(p.id) ? 'Filter' : 'Lautstärke'} · ${p.name}`} : ALLEIN[p.id] ? {...p, name: ALLEIN[p.id]} : p));
  })();
}

/**
 * Der Regler einer Bahn; ein unbekannter bekommt den Bereich seiner Punkte und bleibt nur Bild (`fest`). Solange der
 * Katalog fehlt, bleibt der Name leer: Eine Kennung wie `filter.baseHz` steht nie in der Oberfläche.
 */
function reglerVon(bahn, spur, katalog, projekt) {
  if (PEGELBAHNEN.includes(bahn.parameter)) {
    const laut = (bahn.points ?? []).some(q => q.value > 1.0001);
    return laut ? {...PEGEL, max: 6} : PEGEL;
  }
  if (bahn.effectId) {
    const fx = fxParam(projekt, bahn.targetId, {effektId: bahn.effectId, feld: bahn.parameter});
    if (fx) return fx;
  }
  if (CLUB_REGLER[bahn.parameter] && clubZiel(projekt, bahn.targetId)) return CLUB_REGLER[bahn.parameter];
  const p = fahrbareRegler(katalog, spur).find(x => x.id === bahn.parameter) ?? parameterVon(katalog, spur?.content?.instrument?.name, bahn.parameter);
  if (p) return p;
  if (!bahn.effectId && FREMDE[bahn.parameter]) return FREMDE[bahn.parameter];
  const w = (bahn.points ?? []).map(q => q.value), a = Math.min(0, ...w), b = Math.max(1, ...w);
  return {id: bahn.parameter, name: katalog ? bahn.parameter.replace(/^.*\./, '') : '', einheit: '', min: a, max: b, kurve: 'lin', fein: 0.01, fest: true};
}

/**
 * Die Bahnen eines Musters, die der Spur `zuerst` vorn, sonst in der Reihenfolge der Spuren:
 * `{id, spur, spurName, kennung, param, pegel, haelt, davor, an, farbe, symbol, fest, punkte: [{id, t, w, kurve}], roh}`, Pegel
 * in dB. `haelt`: Der Wert springt nur an den Punkten (Pegel, alte Kanalzugbahnen). `davor`: was vor ihrem ersten Punkt gilt,
 * beim Pegel der gespeicherte dieses Musters; `null` weiß es nicht, `undefined` heißt: ihr erster Punkt.
 */
export function bahnenVon(projekt, musterId, katalog, zuerst = null) {
  const muster = projekt?.patterns?.find(m => m.id === musterId);
  if (!muster?.automationIds?.length) return [];
  const ids = new Set(muster.automationIds), spuren = new Map((projekt.tracks ?? []).map((t, i) => [t.id, {t, i}]));
  const liste = [];
  let klang = null;
  for (const b of projekt.automation ?? []) {
    if (!ids.has(b.id)) continue;
    const spur = spuren.get(b.targetId), param = reglerVon(b, spur?.t, katalog, projekt), pegel = PEGELBAHNEN.includes(b.parameter), haelt = nurPunkte(b);
    if (pegel) klang ??= musterSicht(projekt, musterId);
    liste.push({id: b.id, spur: b.targetId, spurName: spur?.t.name ?? (CLUB_REGLER[b.parameter] ? CLUB_NAME : ''), kennung: pegel ? 'pegelDb' : b.effectId ? fxKennung(b.effectId, b.parameter) : b.parameter, param, pegel, haelt,
      davor: haelt ? (pegel ? klang.tracks?.find(t => t.id === b.targetId)?.channel?.gainDb : null) ?? null : undefined,
      an: b.enabled !== false, farbe: spurFarbe(spur?.t), symbol: reglerSymbol(param), fest: !!param.fest, roh: b,
      platz: (b.targetId === zuerst ? -1000 : 0) + (spur?.i ?? 999), punkte: punkteVon(b)});
  }
  return liste.sort((a, b) => a.platz - b.platz || a.param.name.localeCompare(b.param.name));
}

/** Weiß niemand, was vor dem ersten Punkt gilt, steht dort seiner. */
export const hoertBei = (bahn, t, punkte = bahn.punkte) => wertBei(punkte, bahn.param, t, bahn.davor ?? undefined);

/**
 * Was der Kopf der offenen Bahn nennt: im Lauf den Wert, der gerade klingt (`klingt` = Tick des Abspielkopfs), im Stand den
 * gewählten Punkt, sonst den Wert an der Stelle im Takt. Den Zeiger der Maus kennt diese Rechnung nicht: Sein Wert steht
 * neben ihm.
 */
export function kopfWert(bahn, {klingt = null, stelle = 0, punkt = -1, punkte = bahn.punkte} = {}) {
  if (klingt !== null) return {w: hoertBei(bahn, klingt, punkte), t: klingt, art: 'jetzt'};
  const q = punkte[punkt];
  return q ? {w: q.w, t: q.t, art: 'punkt'} : {w: hoertBei(bahn, stelle, punkte), t: stelle, art: 'stelle'};
}

/** Ein gleitendes Mittel über `radius` Plätze, zweimal; die Enden bleiben stehen, wo die Hand anfing und losließ. */
export function glaetten(hoehen, radius = 5) {
  let von = Float64Array.from(hoehen);
  const n = von.length;
  for (let runde = 0; runde < 2; runde++) {
    const nach = new Float64Array(n);
    for (let i = 0; i < n; i++) {
      const r = Math.min(radius, i, n - 1 - i);
      let s = 0;
      for (let k = i - r; k <= i + r; k++) s += von[k];
      nach[i] = s / (2 * r + 1);
    }
    von = nach;
  }
  return von;
}

/** Linienvereinfachung (Ramer, Douglas, Peucker) nach dem senkrechten Abstand: die Plätze, die bleiben. */
export function ausduennen(hoehen, grenze) {
  const n = hoehen.length;
  if (n < 3) return [...hoehen.keys()];
  const bleibt = new Uint8Array(n), offen = [[0, n - 1]];
  bleibt[0] = bleibt[n - 1] = 1;
  while (offen.length) {
    const [a, b] = offen.pop();
    let fern = grenze, bei = -1;
    for (let i = a + 1; i < b; i++) {
      const d = Math.abs(hoehen[i] - hoehen[a] - (hoehen[b] - hoehen[a]) * (i - a) / (b - a));
      if (d > fern) { fern = d; bei = i; }
    }
    if (bei > 0) { bleibt[bei] = 1; offen.push([a, bei], [bei, b]); }
  }
  const plaetze = [];
  for (let i = 0; i < n; i++) if (bleibt[i]) plaetze.push(i);
  return plaetze;
}

/**
 * Ein gezeichneter Zug wird Teil der Bahn. `zug` sind die Höhen je Platz (0 bis 1), gleichmäßig von `t0` bis `t1`; er wird
 * geglättet und mit einem halben Prozent Fehler ausgedünnt. Passt das Ganze nicht in `hoechstens` Punkte, wird nur der Zug gröber;
 * geht auch das nicht, `null`.
 */
export function zugEinsetzen(punkte, p, zug, t0, t1, laenge, {hoechstens = PUNKTE_MAX, haelt = false, gerade = false, davor} = {}) {
  const n = zug.length, stufig = !!stufenVon(p), von = klemme(Math.round(t0), 0, laenge - 1), weg = klemme(Math.round(t1), von, laenge - 1) - von;
  if (n < 2 || !weg) return punktSetzen(punkte, von, wertVon(p, zug[0] ?? 0), haelt || stufig ? 'gehalten' : 'linear', laenge);
  const glatt = gerade ? Float64Array.from(zug) : glaetten(zug, Math.max(2, Math.min(7, Math.round(n / 24))));
  // Ein Zug bis an den rechten Rand nimmt den Punkt am Musterende mit, sonst spränge die Bahn dort zurück.
  const einsetzen = neu => abschnittErsetzen({alt: punkte, neu, von, weite: weg + 1, laenge, param: p, davor, mitEnde: von + weg === laenge - 1});
  if (haelt || stufig) {
    // Zwischen zwei Punkten hält der Wert: Stufen im feinen Raster; ein Stufenregler trägt nur seine Wechsel.
    for (let raster = haelt ? 60 : weg / (n - 1); ; raster *= 1.5) {
      const neu = [], schritte = Math.max(1, Math.round(weg / raster));
      for (let k = 0; k <= schritte; k++) {
        const w = wertVon(p, glatt[Math.round(k / schritte * (n - 1))]);
        if (neu.at(-1)?.w !== w) neu.push({t: weg * k / schritte, w, kurve: 'gehalten'});
      }
      // Eine Bahn, die nur an ihren Punkten spielt, darf beliebig viele tragen; begrenzt wird, was hier entsteht.
      const ganz = einsetzen(neu);
      if ((haelt ? neu : ganz).length <= hoechstens) return ganz;
      if (schritte === 1) return null;
    }
  }
  for (let grenze = 0.006; ; grenze *= 1.35) {
    const neu = ausduennen(glatt, grenze).map(i => ({t: weg * i / (n - 1), w: wertVon(p, glatt[i]), kurve: 'linear'})), ganz = einsetzen(neu);
    if (ganz.length <= hoechstens) return ganz;
    if (neu.length <= 2) return null;
  }
}

/**
 * Die Griffe einer Bahn im Bild: `{i, mit, x, y, raum}` je Punkt, der sich einzeln fassen lässt. `x(t)` und `y(w)` rechnen ins
 * Bild, `raum` ist der Abstand zur nächsten Stelle mit einem Punkt.
 *
 * Punkte im Abstand eines Ticks sind eine Kante: Der Rand eines Strichs trägt einen Punkt mit dem alten und einen mit dem
 * neuen Wert.
 */
export function griffe(punkte, x, y, {ab = 5, wahl = -1} = {}) {
  const stellen = [], heraus = [];
  punkte.forEach((q, i) => {
    if (i && q.t - punkte[i - 1].t <= 1) stellen.at(-1).bis = i;
    else stellen.push({von: i, bis: i, x: x(q.t)});
  });
  let letzt = -Infinity;
  stellen.forEach((s, k) => {
    const links = s.x - (stellen[k - 1]?.x ?? -Infinity), rechts = (stellen[k + 1]?.x ?? Infinity) - s.x;
    if ((links < ab && rechts < ab || s.x - letzt < ab) && !(wahl >= s.von && wahl <= s.bis)) return;
    letzt = s.x;
    for (let i = s.von, g = null; i <= s.bis; i++) {
      const hoehe = y(punkte[i].w);
      if (g && Math.abs(hoehe - g.y) < ab) { g.mit.push(i); if (i === wahl) g.i = i; }
      else heraus.push(g = {i, mit: [i], x: s.x, y: hoehe, raum: Math.min(links, rechts)});
    }
  });
  return heraus;
}

/**
 * Ein Punkt verschoben, zwischen seinen Nachbarn: Punkte überholen einander nicht. Steht er in einer Kante, geht sie in der
 * Zeit als Ganzes mit; den Wert bekommen er und wer mit ihm auf einem Griff liegt (`mit`).
 */
export function punktVerschieben(punkte, i, t, w, laenge, mit = [i]) {
  let a = i, b = i;
  while (a > 0 && punkte[a].t - punkte[a - 1].t <= 1) a--;
  while (b + 1 < punkte.length && punkte[b + 1].t - punkte[b].t <= 1) b++;
  // Zwei Ticks Abstand: Einer allein klebte beide zu einer Kante zusammen.
  const links = (a > 0 ? punkte[a - 1].t + 2 : 0) - punkte[a].t, rechts = (b + 1 < punkte.length ? punkte[b + 1].t - 2 : Math.max(laenge - 1, punkte[b].t)) - punkte[b].t;
  const um = klemme(Math.round(t) - punkte[i].t, links, Math.max(links, rechts));
  return punkte.map((q, k) => (k < a || k > b ? q : {...q, t: q.t + um, w: mit.includes(k) ? w : q.w}));
}
/** Ein Punkt mehr; einer auf demselben Tick weicht, die übrigen bleiben, wie sie sind. */
export function punktSetzen(punkte, t, w, kurve = 'linear', laenge = Infinity) {
  const bei = klemme(Math.round(t), 0, Math.max(0, laenge - 1));
  return [...punkte.filter(q => q.t < bei), {t: bei, w, kurve}, ...punkte.filter(q => q.t > bei)];
}
export const naechsteKurve = k => KURVEN[(KURVEN.indexOf(k) + 1) % KURVEN.length];

const neueId = () => globalThis.crypto?.randomUUID?.() ?? `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`;

/** Der Datensatz einer Bahn mit ihren Punkten. */
export function bahnDatensatz(bahn, punkte, {id = bahn.id, an = bahn.an} = {}) {
  const kopf = {...(bahn.roh ?? {}), id, targetId: bahn.spur, parameter: bahn.roh?.parameter ?? (bahn.pegel ? 'linearGain' : bahn.kennung),
    enabled: an, mode: bahn.roh?.mode ?? 'read'};
  return {...kopf, points: punkteSchreiben(punkte, kopf, q => (id === bahn.id && q.id ? q.id : `fp:${neueId()}`))};
}
/** Eine Kennung für eine neue Bahn. */
export const fahrtKennung = () => `fahrt:${neueId()}`;
export function neueBahn(spur, param, wert) {
  // Ein Effektregler steht im Projekt als Effekt und Feld, nicht unter seiner Kennung in der Oberfläche.
  const pegel = param.id === 'pegelDb', fx = fxAus(param.id);
  return {id: fahrtKennung(), spur: spur.id, spurName: spur.name ?? '', kennung: param.id, param, pegel, haelt: pegel, davor: pegel ? wert : undefined, an: true,
    farbe: spurFarbe(spur), symbol: reglerSymbol(param), fest: false, roh: fx ? {effectId: fx.effektId, parameter: fx.feld} : null,
    punkte: [{t: 0, w: wert, kurve: pegel || stufenVon(param) ? 'gehalten' : 'linear'}]};
}

/**
 * Die Bahn für ein anderes Muster, als Rumpf von `fahrtSetzen`: Eine Bahn desselben Reglers dort weicht. Ist das Muster
 * kürzer, steht an der Schnittkante der Wert, den sie dort hat (`aufLaenge`). Eine Fahrtschleife bleibt eine.
 */
export function kopieFuer(projekt, bahn, zielMuster, laenge) {
  const dort = new Set(projekt.patterns.find(m => m.id === zielMuster)?.automationIds ?? []), effekt = bahn.roh?.effectId ?? null;
  const passt = b => dort.has(b.id) && b.targetId === bahn.spur && (b.effectId ?? null) === effekt
    && (bahn.pegel ? PEGELBAHNEN.includes(b.parameter) : b.parameter === (bahn.roh?.parameter ?? bahn.kennung));
  const id = fahrtKennung(), runde = vermerke(projekt).laengen[bahn.id];
  let punkte = aufLaenge(bahn.punkte, bahn.param, laenge);
  // Vor ihrem ersten Punkt hält eine Gerätefahrt dessen Wert, eine Pegelfahrt den gespeicherten Pegel.
  if (!punkte.length && !bahn.haelt) punkte = [{...bahn.punkte[0], t: 0}];
  return punkte.length ? {muster: zielMuster, setzen: [bahnDatensatz(bahn, punkte, {id})], weg: (projekt.automation ?? []).filter(passt).map(b => b.id),
    schleifen: runde <= laenge ? {[id]: runde} : {}} : null;
}

/** Bewegt diese Fahrt ihren Regler um mehr als ein Hundertstel seines Wegs? */
const bewegt = ({param: p, punkte, davor}) => {
  const h0 = stelleVon(p, davor ?? punkte[0]?.w);
  return punkte.some(q => Math.abs(stelleVon(p, q.w) - h0) > 0.01);
};
/** Was an einer Spur zuerst fährt, nach dem Zeichen des Reglers: der Filter, dann der Pegel, dahinter alles andere. */
const VORN = ['tiefpass', 'fader'];
/**
 * Die Rangfolge, nach der eine Fahrt für ihre Spur steht: die zuletzt geöffnete oder behaltene (`seit(bahn)` zählt hoch, 0 heißt nie). Sonst
 * eine eingeschaltete vor einer ausgeschalteten, eine bewegte vor einer, die nur steht, und der Filter vor dem Pegel. `null` ohne Fahrt.
 */
export function hauptfahrt(bahnen, seit = () => 0) {
  const rang = b => (b.an ? 0 : 100) + (bewegt(b) ? 0 : 10) + (VORN.indexOf(b.symbol) + 1 || VORN.length + 1);
  let beste = null, wann = 0, platz = Infinity;
  for (const b of bahnen) {
    const s = seit(b), r = rang(b);
    if (s > wann || (s === wann && r < platz)) { beste = b; wann = s; platz = r; }
  }
  return beste;
}

/**
 * Welche Bahn offen ist: immer die, die für ihre Spur steht (`fuer(spur, ihre Bahnen)`), dieselbe wie im Raster in ihrer Zeile. Es bleibt bei
 * der Spur der bisher offenen, auch im nächsten Muster, wenn ihr Regler dort fährt. Mit `folgt` (der Reiter geht auf, oder im Rack ist eine
 * andere Spur gewählt) gilt die gewählte.
 */
export function offeneBahn(bahnen, {gewaehlt = null, letzte = null, spur = null, folgt = false, fuer = (_, ihre) => hauptfahrt(ihre)} = {}) {
  const bisher = bahnen.find(b => b.id === gewaehlt) ?? bahnen.find(b => b.spur === letzte?.spur && b.kennung === letzte?.kennung) ?? null;
  const wo = bisher && (!folgt || !spur) ? bisher.spur : spur;
  return wo ? fuer(wo, bahnen.filter(b => b.spur === wo)) : bahnen[0] ?? null;
}
