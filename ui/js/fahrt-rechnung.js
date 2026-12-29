// Die Rechnung hinter „Behalten“ und „Fahrtschleife“, rein und ohne DOM.

import { fxAus } from './effekt-fahrt.js';
import { anteilZuWert, wertZuAnteil } from './geraet-katalog.js';
import { PEGELBAHNEN, bahnenImMuster } from './geraet-musterklang.js';
import { abschnittErsetzen, istStufig, punkteSchreiben, punkteVon, stueck } from './fahrt-abschnitt.js';
import { BAHNEN_MAX, PUNKTE_MAX } from './fahrt-grenzen.js';
import { anderswo, fahrtLokal, vermerke } from './fahrt-tat.js';

/** Fehlergrenze der Ausdünnung: ein halbes Prozent des Reglerwegs. */
export const FEHLERGRENZE = 0.005;
/** Gröbere Versuche, wenn die Bewegung nicht passt. Danach wäre es über ein Zehntel des Reglerwegs, also eine andere. */
const VERSUCHE = 9;
/** Eine Pegelbahn trägt nur Stufen. So dicht stehen sie (20 ms bei 120 BPM), in einer schnellen Schleife doppelt so dicht; die
 * Engine glättet dazwischen. */
const PEGEL_RASTER = 40, PEGEL_SCHNELL = 480;
/** Wählbare Längen in Takten. */
export const TAKTLAENGEN = Object.freeze([1, 2, 4, 8]);
/** Längen einer Fahrtschleife in Schlägen. */
export const SCHLAEGE = Object.freeze([1, 2, 3, 4, 6, 8, 12, 16, 32]);

const rest = (a, b) => ((a % b) + b) % b;
export { rest };

/** Hin und zurück in den Raum, in dem die Engine fährt; 0 bis 1 über den ganzen Bereich. */
export function fahrtRaum(p) {
  const log = p?.kurve === 'log' && p.min > 0 && p.max > p.min && !istStufig(p);
  const a = log ? Math.log2(p.min) : p.min;
  const weite = (log ? Math.log2(p.max) : p.max) - a || 1;
  return {
    hin: (w) => ((log ? Math.log2(Math.max(p.min, w)) : w) - a) / weite,
    her: (x) => {
      const w = a + x * weite;
      return Math.min(p.max, Math.max(p.min, log ? 2 ** w : w));
    },
  };
}

/**
 * Zählt die Stelle im klingenden Muster über Umläufe weiter. `lage` ist `{ muster, abs, tick, zeit }` oder null; das
 * Ergebnis trägt zusätzlich `neu`, wenn ein neuer Abschnitt beginnt (anderes Muster, Sprung, Pause). `tempo` in Ticks
 * je Millisekunde.
 */
export function ortFortsetzen(lage, { muster, tick, laenge, zeit, tempo, kreis = null }) {
  const anfang = { muster, abs: tick, tick, zeit, luecke: 0, neu: true };
  if (!lage || lage.muster !== muster || !(laenge > 0)) return anfang;
  const erwartet = Math.max(0, (zeit - lage.zeit) * tempo);
  const roh = tick - lage.tick;
  const weite = kreis && tick >= kreis.von && tick < kreis.bis ? kreis.bis - kreis.von : laenge;
  const umlauf = Math.max(0, Math.round((erwartet - roh) / weite));
  const weiter = roh + umlauf * weite, weg = umlauf * (laenge - weite);
  // Mehr als einen halben Takt daneben ist ein Sprung, keine Ungenauigkeit der Anzeige.
  if (Math.abs(weiter - erwartet) > 1920 || weiter < -480) return anfang;
  return { muster, abs: Math.max(lage.abs, lage.abs + weiter + weg), tick, zeit, luecke: (lage.luecke ?? 0) + weg, neu: false };
}

/** Die wievielte Runde eines Kreises: In `abs` liegt jede eine Musterlänge hinter der vorigen. Der Weg in den Kreis hinein
 * zählt zu der Runde, in die er führt. */
const rundeBei = (t, kreis, laenge) => Math.floor((t - kreis.bis) / laenge) + 1;

/** Punkte in gespielter Zeit: Was ein Kreis zwischen ihnen übersprang, fällt heraus. Die Runde von `bezug` bleibt, wo sie ist. */
export function ohneLuecken(punkte, bezug, kreis, laenge) {
  const luecke = laenge - (kreis.bis - kreis.von), hier = rundeBei(bezug, kreis, laenge);
  return punkte.map((q) => ({ ...q, t: q.t + (hier - rundeBei(q.t, kreis, laenge)) * luecke }));
}

/**
 * `gruppe` ist `{ anfang, letzte }`.
 */
export function kreisRunde(gruppe, kreis, laenge) {
  const runde = rundeBei(gruppe.letzte, kreis, laenge);
  if (rundeBei(gruppe.anfang, kreis, laenge) === runde) return null;
  const anfang = kreis.von + laenge * runde, ende = anfang + kreis.bis - kreis.von;
  const ab = Math.max(gruppe.anfang, gruppe.letzte - laenge), schluss = ende - laenge;
  return { anfang, ende, falte(punkte) {
    const neu = [{ t: anfang, w: wertBei(punkte, anfang) }, ...punkte.filter((q) => q.t > anfang && q.t < ende)];
    const alt = punkte.filter((q) => q.t >= ab && q.t < schluss).map((q) => ({ t: q.t + laenge, w: q.w }));
    if (alt.length && alt[0].t - neu.at(-1).t > 1) neu.push({ t: alt[0].t - 1, w: neu.at(-1).w });
    return [...neu, ...alt.filter((q) => q.t > neu.at(-1).t)];
  } };
}

/** Der Wert einer Punktliste `[{t, w}]` (aufsteigend) an der Stelle `t`; davor der erste, dahinter der letzte. */
export function wertBei(punkte, t, raum = null, stufig = false) {
  if (!punkte.length) return undefined;
  let lo = 0, hi = punkte.length - 1;
  if (t <= punkte[0].t) return punkte[0].w;
  if (t >= punkte[hi].t) return punkte[hi].w;
  while (hi - lo > 1) {
    const m = (lo + hi) >> 1;
    if (punkte[m].t <= t) lo = m; else hi = m;
  }
  const a = punkte[lo], b = punkte[hi];
  if (stufig || a.w === b.w) return a.w;
  const u = (t - a.t) / (b.t - a.t);
  if (!raum) return a.w + (b.w - a.w) * u;
  return raum.her(raum.hin(a.w) + (raum.hin(b.w) - raum.hin(a.w)) * u);
}

/** Linienvereinfachung (Ramer, Douglas, Peucker) nach dem senkrechten Abstand; ohne Rekursion. `punkte` [{t, x}]. */
export function ausduennen(punkte, grenze) {
  if (punkte.length < 3) return punkte.slice();
  const bleibt = new Uint8Array(punkte.length);
  bleibt[0] = bleibt[punkte.length - 1] = 1;
  const offen = [[0, punkte.length - 1]];
  while (offen.length) {
    const [a, b] = offen.pop();
    const pa = punkte[a], pb = punkte[b], weite = pb.t - pa.t;
    let fern = 0, bei = -1;
    for (let i = a + 1; i < b; i++) {
      const soll = weite > 0 ? pa.x + (pb.x - pa.x) * (punkte[i].t - pa.t) / weite : pa.x;
      const d = Math.abs(punkte[i].x - soll);
      if (d > fern) { fern = d; bei = i; }
    }
    if (bei > 0 && fern > grenze) { bleibt[bei] = 1; offen.push([a, bei], [bei, b]); }
  }
  return punkte.filter((_, i) => bleibt[i]);
}

/**
 * Das Fenster einer Bewegung: `ende` ist die letzte Bewegung, auf den Takt aufgerundet; `takte` die kleinste wählbare
 * Länge, die alles ab `anfang` fasst, höchstens das Muster und höchstens acht Takte.
 */
export function fensterFuer(anfang, letzte, takt, laenge) {
  const ende = Math.max(takt, Math.ceil((letzte + 1) / takt) * takt);
  const grenze = Math.max(1, Math.floor(laenge / takt));
  const wahl = TAKTLAENGEN.filter((n) => n <= grenze);
  const takte = wahl.find((n) => ende - n * takt <= anfang + takt / 8) ?? wahl.at(-1) ?? 1;
  return { ende, takte };
}

/** Eine freie Bewegungslänge auf die nächste musikalische Länge in Schlägen (im Verhältnis, nicht im Abstand). */
export function schlaegeRasten(ticks, ppq, hoechstens = 32) {
  const b = Math.max(0.5, ticks / ppq);
  let beste = 1;
  for (const s of SCHLAEGE) {
    if (s > hoechstens) break;
    if (Math.abs(Math.log(s / b)) < Math.abs(Math.log(beste / b))) beste = s;
  }
  return beste;
}

/** Wo die Periode einer Schleife im Muster beginnt. */
export const schleifenVersatz = (ende, weite, laenge) => rest(rest(ende - 1, laenge) + 1, weite);

/** So viele Ticks vor dem Ende eines Stücks beginnt der Weg zu dem, was danach kommt; ein Sprung knackte. */
const nahtVon = (weite) => Math.min(120, weite / 4);

/**
 * Was „Nur hier“ aus dem Fenster `[von, ende)` nimmt: die Bewegung ab dem Griff, `{ von, weite, periode }`. Der Punkt
 * `davor` am Anfang einer Aufzeichnung ist kein Griff.
 */
export function griffStueck(punkte, von, ende, param) {
  const erster = punkte[0].davor && punkte[1] ? punkte[1] : punkte[0], ab = Math.max(von, Math.floor(erster.t)), weite = Math.max(1, ende - ab);
  return { von: ab, weite, periode: alsPeriode(punkte, ab, weite, param, 0) };
}

/**
 * Ein Fenster einer Aufzeichnung als Periode `[0, weite)`: `{ t, w }`, am Anfang und am Ende gestützt. Die letzten
 * `naht` Ticks führen zum Anfangswert zurück, damit der Umlauf nicht knackt und doch als Rücklauf klingt; mit 0 endet sie,
 * wo die Bewegung endet.
 */
export function alsPeriode(punkte, von, weite, param, naht = nahtVon(weite)) {
  const raum = fahrtRaum(param), stufig = istStufig(param);
  const heraus = [{ t: 0, w: wertBei(punkte, von, raum, stufig) }];
  const schluss = stufig ? weite : weite - (naht || 1);
  for (const q of punkte) {
    const t = q.t - von;
    if (t > 0 && t < schluss) heraus.push({ t, w: q.w });
  }
  if (!stufig) {
    heraus.push({ t: schluss, w: wertBei(punkte, von + schluss, raum, stufig) });
    if (naht) heraus.push({ t: weite - 1, w: heraus[0].w });
  }
  return heraus;
}

/** Eine Periode auf eine andere Länge ziehen (Fahrtschleife: 1 bis 8). */
export function strecken(periode, alt, neu) {
  const f = neu / alt;
  return periode.map((q) => ({ t: q.t * f, w: q.w }));
}

/** Die Punkte einer Bewegung, so wenige, wie die Grenze erlaubt; bei Stufen nur die Wechsel. */
function duenn(punkte, param, grenze) {
  const raum = fahrtRaum(param);
  if (istStufig(param)) {
    const heraus = [];
    for (const q of punkte) {
      const w = anteilZuWert(param, wertZuAnteil(param, q.w));
      if (heraus.at(-1)?.w !== w) heraus.push({ t: q.t, w, kurve: 'gehalten' });
    }
    return heraus;
  }
  return ausduennen(punkte.map((q) => ({ t: q.t, x: raum.hin(q.w), w: q.w })), grenze).map(({ t, w }) => ({ t, w, kurve: 'linear' }));
}

/** Der Pegel als Stufen im Abstand `raster`, auf ein Zwanzigstel dB; gleiche Werte entfallen. */
function treppe(wert, weite, raster) {
  const heraus = [];
  for (let t = 0; t < weite; t += raster) {
    const w = Math.round(wert(t) * 20) / 20;
    if (heraus.at(-1)?.w !== w) heraus.push({ t, w, kurve: 'gehalten' });
  }
  return heraus;
}

/** Die Periode immer wieder, bis das Muster voll ist; ihre Null liegt bei `start`. */
function wiederholt(kern, weite, start, laenge, param) {
  const runden = [];
  for (let ab = start - weite; ab < laenge; ab += weite) for (const q of kern) runden.push({ ...q, t: ab + q.t });
  const punkte = stueck(runden, param, 0, laenge);
  // Auf der Länge steht nur, was dort noch unterwegs ist.
  if (punkte.at(-1)?.t === laenge && punkte.at(-2)?.w === punkte.at(-1).w) punkte.pop();
  return punkte;
}

/**
 * Die Punkte einer Fahrt über ein ganzes Muster. Passt es nicht in `hoechstens` Punkte, wird das Neue gröber, nie das Alte; sonst
 * null. `genau`: Die Periode trägt schon so wenige Punkte wie möglich (`regler-bewegung.js`) und bleibt, wie sie ist.
 */
export function musterPunkte({ periode, weite, param, laenge, versatz = 0, art = 'schleife', alt = [], davor, hoechstens = PUNKTE_MAX, genau = false }) {
  const hier = art === 'hier', pegel = param?.id === 'pegelDb', start = rest(versatz, hier ? laenge : weite);
  // Fährt hinter „Nur hier“ die alte Fahrt weiter, führt das letzte Stück zu ihr hinüber. Den Pegel glättet die Engine.
  const naht = weite - nahtVon(weite), hinueber = hier && alt.length > 0 && !pegel && !istStufig(param);
  const form = hinueber ? [...periode.filter((q) => q.t < naht), { t: naht, w: wertBei(periode, naht, fahrtRaum(param)) }] : periode;
  for (let i = 0; i < VERSUCHE; i++) {
    let neu;
    if (pegel) neu = treppe((t) => wertBei(form, hier ? t : rest(t - start, weite)), hier ? weite : laenge, (weite <= PEGEL_SCHNELL ? PEGEL_RASTER / 2 : PEGEL_RASTER) * 2 ** i);
    else {
      neu = genau ? form.map((q) => ({ ...q, kurve: 'linear' })) : duenn(form, param, FEHLERGRENZE * 1.4 ** i);
      if (!hier) neu = wiederholt(neu, weite, start, laenge, param);
    }
    const steht = (t, w) => ({ t, w, kurve: 'gehalten' }), liess = steht(start, neu.at(-1)?.w);
    const neben = alt.length || !neu.length ? alt : start > 0 && start + weite <= laenge ? [steht(0, davor ?? neu[0].w), liess] : [{ ...liess, t: 0 }];
    // Nur ein Pegel gilt vor seinem ersten Punkt nicht mit dessen Wert, sondern mit dem gespeicherten.
    const fertig = abschnittErsetzen(hier ? { alt: neben, neu, von: start, weite, laenge, param, davor: pegel ? davor : undefined } : { neu, weite: laenge, laenge, param });
    // Eine Pegelbahn darf beliebig viele Punkte tragen; begrenzt wird nur, was hier neu entsteht.
    if ((pegel ? neu : fertig).length <= hoechstens) return fertig;
  }
  return null;
}

/**
 * Die Fahrt, die ein Regler in diesem Muster schon trägt, an oder aus: `{ bahn, gilt }`, sonst null. Das Loslassen hat sie
 * meist gerade ausgeschaltet. Weiß es niemand, gilt sie auch: Eine Fahrt zu viel ist zu hören, eine still gelöschte nicht.
 */
export function alteFahrt(projekt, musterId, spur, kennung, war) {
  const [id] = [true, false].flatMap((an) => bahnenImMuster(projekt, [spur], kennung, musterId, an));
  const bahn = id && projekt.automation.find((b) => b.id === id);
  return bahn ? { bahn, gilt: bahn.enabled !== false || war === undefined || war === id } : null;
}

/**
 * Bewegungen werden Fahrten eines Musters. `was` ist `[{ e, periode, weite, versatz, art, schleife, genau }]`; `e` kommt aus dem
 * Ring: `{ spuren, kennung, param, war, grund }`, `war` und `grund` (der gespeicherte Pegel vor dem Griff) je Spur. Stellt ein
 * Regler mehrere Stimmen, rechnet jede mit ihrer eigenen alten Fahrt.
 */
export function bewegungenEinsetzen(projekt, musterId, was, kennungNeu, hoechstens = PUNKTE_MAX) {
  const laenge = projekt.patterns?.find((m) => m.id === musterId)?.length?.tick ?? 0;
  const eintraege = [], laengen = {};
  for (const { e, periode, weite, versatz, art, schleife, genau } of was) {
    for (const spur of e.spuren) {
      const war = e.war?.[spur], alt = art === 'hier' ? alteFahrt(projekt, musterId, spur, e.kennung, war) : null;
      const punkte = musterPunkte({ periode, weite, param: e.param, laenge, versatz, art, alt: alt?.gilt ? punkteVon(alt.bahn) : [],
        davor: e.grund?.[spur], hoechstens, genau });
      if (!punkte?.length) throw Error(`Die Bewegung an „${e.param.name}“ ist zu fein für ein Muster dieser Länge. Länger wählen.`);
      // Was nicht weiterläuft, wird aufgehoben.
      eintraege.push({ spur, kennung: e.kennung, param: e.param, punkte, war, aufheben: !alt?.gilt });
      if (schleife) laengen[`${spur}|${e.kennung}`] = weite;
    }
  }
  return fahrtenEinsetzen(projekt, musterId, eintraege, kennungNeu, laengen);
}

/**
 * Fahrten für ein Muster: je Eintrag `{ spur, kennung, param, punkte, aufheben, war }` genau eine Bahn, die jede vorhandene
 * desselben Reglers ablöst, auch eine ausgeschaltete. `laengen` nennt je `spur|kennung` die Länge einer Schleife. Zwei
 * Einträge für denselben Regler: Der spätere gilt.
 */
export function fahrtenEinsetzen(projekt, musterId, eintraege, kennungNeu, laengen = null) {
  const muster = projekt.patterns?.find((m) => m.id === musterId);
  if (!muster) throw Error('Das Muster gibt es nicht mehr.');
  const hier = new Set(muster.automationIds ?? []), da = vermerke(projekt);
  const rumpf = { muster: musterId, setzen: [], weg: [], schleifen: {}, vorher: {} };
  for (const e of new Map(eintraege.map((x) => [`${x.spur}|${x.kennung}`, x])).values()) {
    const fx = fxAus(e.kennung), pegel = e.kennung === 'pegelDb', id = kennungNeu();
    const alte = (projekt.automation ?? []).filter((b) => hier.has(b.id) && b.targetId === e.spur && (b.effectId || null) === (fx?.effektId ?? null)
      && (pegel ? PEGELBAHNEN.includes(b.parameter) : b.parameter === (fx?.feld ?? e.kennung)));
    const ziel = { targetId: e.spur, ...(fx ? { effectId: fx.effektId } : {}), parameter: pegel ? alte[0]?.parameter ?? 'linearGain' : fx?.feld ?? e.kennung };
    const imBereich = (q) => (pegel || q.quelle ? q : { ...q, w: Math.min(e.param.max, Math.max(e.param.min, q.w)) });
    rumpf.weg.push(...alte.map((b) => b.id));
    rumpf.setzen.push({ id, ...ziel, enabled: true, mode: 'read', points: punkteSchreiben(e.punkte.map(imBereich), ziel, (_, i) => `${id}:${i}`) });
    const laenge = laengen?.[`${e.spur}|${e.kennung}`];
    if (laenge) rumpf.schleifen[id] = laenge;
    for (const b of alte) {
      if (da.vorher[b.id]) rumpf.vorher[id] = da.vorher[b.id];
      else if (e.aufheben && da.laengen[b.id] === undefined && b.points?.length) rumpf.vorher[id] = { ...b, enabled: b.enabled !== false || e.war === b.id };
    }
  }
  const danach = fahrtLokal(rumpf)(projekt), spielt = new Set(danach.patterns.find((m) => m.id === musterId).automationIds);
  for (const [art, passt] of [['', (b) => !b.effectId && b.parameter.includes('.')], [' an Effekten', (b) => b.effectId]]) {
    if (danach.automation.filter((b) => spielt.has(b.id) && b.enabled !== false && passt(b)).length > BAHNEN_MAX) {
      throw Error(`Dieses Muster trägt schon ${BAHNEN_MAX} Fahrten${art}. Zuerst eine löschen.`);
    }
  }
  return rumpf;
}

/**
 * Die Fahrtschleifen, die ein Regler in diesem Muster gerade fährt: `[{ spur, bahn, weite }]`. Stellt er mehrere Stimmen,
 * hat jede ihre eigene Bahn.
 */
export function schleifenAm(projekt, musterId, spuren, kennung) {
  const { laengen } = vermerke(projekt), an = new Set(bahnenImMuster(projekt, spuren, kennung, musterId));
  return (projekt?.automation ?? []).filter((b) => an.has(b.id) && laengen[b.id]).map((b) => ({ spur: b.targetId, bahn: b, weite: laengen[b.id] }));
}

/**
 * Gesicherte Schleifen (`schleifenAm`) wieder als Bewegungen: `[{ spuren, war, periode, weite }]`. Stimmen, die dasselbe
 * fahren, bleiben beieinander. `war` nennt je Stimme die Bahn, aus der sie kommt.
 */
export function alsBewegungen(gesicherte, param) {
  const heraus = new Map();
  for (const { spur, bahn, weite } of gesicherte) {
    const periode = [], stufe = weite <= PEGEL_SCHNELL ? PEGEL_RASTER / 2 : PEGEL_RASTER;
    for (const { t, w, kurve } of stueck(punkteVon(bahn), param, 0, weite - 1)) {
      // Ein gehaltener Pegel steht bis kurz vor die nächste Stufe.
      const letzter = periode.at(-1);
      if (kurve === 'gehalten' && !istStufig(param) && letzter && t - letzter.t > stufe) periode.push({ t: t - stufe, w: letzter.w });
      periode.push({ t, w });
    }
    const gleich = JSON.stringify([weite, periode]), da = heraus.get(gleich);
    if (da) { da.spuren.push(spur); da.war[spur] = bahn.id; }
    else heraus.set(gleich, { spuren: [spur], war: { [spur]: bahn.id }, periode, weite });
  }
  return [...heraus.values()];
}

/**
 * Holt die Fahrt davor auch dann zurück, wenn aus der Schleife durch Nachzeichnen eine gewöhnliche geworden ist. Gibt
 * den Rumpf von `fahrtSetzen`, alles ein Rückgängig-Schritt; `null`: nichts zu tun.
 */
export function schleifenBeenden(projekt, musterId, bahnIds, kennungNeu, wiederAn = []) {
  const hier = new Set(projekt.patterns?.find((m) => m.id === musterId)?.automationIds ?? []), bahnen = projekt.automation ?? [];
  const { laengen, vorher } = vermerke(projekt);
  const weg = new Set([...bahnIds, ...wiederAn.filter((id) => laengen[id])].filter((id) => hier.has(id)));
  const an = new Set(wiederAn.filter((id) => hier.has(id) && !weg.has(id))), fremd = anderswo(projekt, musterId);
  const belegt = new Set(bahnen.filter((b) => !weg.has(b.id) || fremd.has(b.id)).map((b) => b.id));
  const setzen = bahnen.filter((b) => an.has(b.id) && b.enabled === false).map((b) => ({ ...b, enabled: true }));
  for (const b of bahnen) {
    if (!weg.has(b.id) || !vorher[b.id]) continue;
    // Spur und Effekt nennt die Schleife.
    const { effectId: _, ...alt } = vorher[b.id], id = belegt.has(alt.id) ? kennungNeu() : alt.id;
    setzen.push({ ...alt, ...(b.effectId ? { effectId: b.effectId } : {}), id, targetId: b.targetId,
      points: id === alt.id ? alt.points : alt.points.map((q, i) => ({ ...q, id: `${id}:${i}` })) });
  }
  return weg.size || setzen.length ? { muster: musterId, setzen, weg: [...weg] } : null;
}
