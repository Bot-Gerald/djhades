// Ein Abschnitt einer Fahrt wird ersetzt. Die eine Rechnung für alle, die Punkte schreiben: „Nur hier“, „Ganzes Muster“ und
// die Fahrtschleife (`fahrt-rechnung.js`), der Strich im Editor und die Kopie in ein anderes Muster (`seq-fahrt-modell.js`).
import { fahrtKurve, streckenWert } from './geraet-fahrtwert.js';
import { PEGELBAHNEN } from './geraet-musterklang.js';

const SUBTICKS_JE_TICK = 4294967296;
/** Gerade Stücke für eine ganze exponentielle Strecke; der größte Fehler ist 0,381 / n² ihres Wegs. */
const BOGEN = 16;
const E2 = Math.E ** 2;

export const tickVonZeit = (z) => Number(z?.tick ?? 0) + Number(z?.subTick ?? 0) / SUBTICKS_JE_TICK;
export const faktorDb = (f) => (f > 0 ? Math.max(-60, 20 * Math.log10(f)) : -60);
export const dbFaktor = (db) => (db <= -60 ? 0 : 10 ** (db / 20));

/** Fährt dieser Regler in ganzen Stufen? */
export const istStufig = (p) => Array.isArray(p?.stufen) && p.stufen.length > 0;
/** Trägt die Bahn einen Pegel? */
export const istPegelbahn = (bahn) => !bahn?.effectId && PEGELBAHNEN.includes(bahn?.parameter);
/** Setzt die Engine diese Bahn nur an ihren Punkten? Der Pegel und die alten Kanalzugnamen: alles ohne Punkt im Namen
 * (`ist_geraeteregler` in `planung/bindung.rs`). Zwischen zwei Punkten hält der Wert, gleich welche Form dort steht. */
export const nurPunkte = (bahn) => !bahn?.effectId && !String(bahn?.parameter ?? '').includes('.');

// ── Dokument und Punkt ────────────────────────────────────────────────────────────────────────────────────────────

const lies = (q, pegel, haelt) => ({ id: q.id, t: tickVonZeit(q.at), w: pegel ? faktorDb(q.value) : q.value,
  kurve: haelt ? 'gehalten' : fahrtKurve(q.curve), quelle: q });

/** Die Punkte einer Bahn des Dokuments in der Reihenfolge der Zeit. */
export function punkteVon(bahn) {
  const pegel = istPegelbahn(bahn), haelt = nurPunkte(bahn);
  return (bahn?.points ?? []).map((q) => lies(q, pegel, haelt)).sort((a, b) => a.t - b.t);
}

/** Die Punkte fürs Dokument; `kennung(q, i)` nennt ihre Kennungen, `ziel` ist die Bahn mit `parameter` und `effectId`. */
export function punkteSchreiben(punkte, ziel, kennung) {
  const pegel = istPegelbahn(ziel), haelt = nurPunkte(ziel);
  return punkte.map((q, i) => {
    const id = kennung(q, i), alt = q.quelle && lies(q.quelle, pegel, haelt);
    if (alt && alt.t === q.t && alt.w === q.w && alt.kurve === q.kurve) return { ...q.quelle, id };
    return { id, at: { tick: q.t, subTick: 0 }, value: pegel ? dbFaktor(q.w) : q.w, curve: q.kurve ?? 'linear' };
  });
}

// ── Wert ──────────────────────────────────────────────────────────────────────────────────────────────────────────

/** Der Platz des letzten Punkts bis `t`; −1, wenn `t` vor allen liegt. */
function platz(punkte, t) {
  let a = -1, b = punkte.length;
  while (b - a > 1) { const m = (a + b) >> 1; if (punkte[m].t <= t) a = m; else b = m; }
  return a;
}

/** Der Wert beim Tick `t`, ungerundet. Vor dem ersten Punkt gilt `davor`, ohne Angabe dessen Wert; `null`: niemand weiß es. */
function wertGenau(punkte, p, t, davor) {
  const i = platz(punkte, t);
  if (i < 0) return davor === undefined ? punkte[0]?.w ?? null : davor;
  const a = punkte[i], b = punkte[i + 1];
  return b ? streckenWert(a.kurve, a.w, b.w, (t - a.t) / (b.t - a.t), p?.kurve === 'log') : a.w;
}

/** Der Wert einer Bahn beim Tick `t`, wie die Engine ihn fährt; ohne Punkte `null`. `davor` siehe `wertGenau`. */
export function wertBei(punkte, p, t, davor) {
  if (!punkte.length) return null;
  const w = wertGenau(punkte, p, t, davor);
  return istStufig(p) && w !== null ? Math.round(w) : w;
}

// ── Schneiden ─────────────────────────────────────────────────────────────────────────────────────────────────────

/** Gerade Stücke statt des Bogens zwischen `a` und `b`, dort wo `von < t < bis` gilt; gleich dicht, wo er gleich krumm ist. */
function bogen(a, b, von, bis, p) {
  const weg = b.t - a.t, mass = (t) => (E2 ** ((t - a.t) / weg) - 1) / (E2 - 1);
  const m0 = mass(von), m1 = mass(bis), n = Math.max(1, Math.ceil((m1 - m0) * BOGEN)), heraus = [];
  let letzter = von;
  for (let i = 1; i < n; i++) {
    const t = Math.round(a.t + weg * Math.log(1 + (m0 + (m1 - m0) * i / n) * (E2 - 1)) / 2);
    if (t <= letzter || t >= bis) continue;
    heraus.push({ t, w: streckenWert(a.kurve, a.w, b.w, (t - a.t) / weg, p?.kurve === 'log'), kurve: 'linear' });
    letzter = t;
  }
  return heraus;
}

/**
 * Die Bahn zwischen `von` und `bis` (beide eingeschlossen), so wie sie klingt: ihre Punkte dort, unverändert, und an einem
 * Schnitt, der keinen trifft, eine Stütze. Eine offene Seite (−∞, ∞) ist kein Schnitt. `davor` siehe `wertGenau`.
 */
export function stueck(punkte, p, von = -Infinity, bis = Infinity, davor) {
  if (!punkte.length || bis < von) return [];
  const i0 = platz(punkte, von), i1 = platz(punkte, bis);
  const links = Number.isFinite(von) && punkte[i0]?.t !== von, rechts = Number.isFinite(bis) && punkte[i1]?.t !== bis;
  const krumm = (i) => (links && i === i0 || rechts && i === i1) && i >= 0 && i + 1 < punkte.length
    && punkte[i].kurve === 'exponentiell' && punkte[i].w !== punkte[i + 1].w;
  const heraus = [];
  /** `q` beginnt das Stück der Strecke `i`; ist sie krumm und geschnitten, wird sie ab hier gerade gebaut. */
  const beginne = (i, q) => {
    if (krumm(i)) heraus.push({ ...q, kurve: 'linear' }, ...bogen(punkte[i], punkte[i + 1], q.t, Math.min(bis, punkte[i + 1].t), p));
    else heraus.push(q);
  };
  const form = (i) => (punkte[Math.max(0, i)].kurve === 'gehalten' ? 'gehalten' : 'linear');
  if (links) {
    const w = wertGenau(punkte, p, von, davor);
    if (w !== null) beginne(i0, { t: von, w, kurve: form(i0) });
  }
  for (let i = Math.max(0, links ? i0 + 1 : i0); i < punkte.length && punkte[i].t <= bis; i++) if (punkte[i].t >= von) beginne(i, punkte[i]);
  if (rechts && heraus.at(-1)?.kurve !== 'gehalten') {
    const w = wertGenau(punkte, p, bis, davor);
    if (w !== null && heraus.at(-1)?.t !== bis) heraus.push({ t: bis, w, kurve: form(i1) });
  }
  return heraus;
}

/** Ganze, streng steigende Ticks in `[0, weite]`; auf demselben Tick gilt der spätere Punkt. Der erste steht am Anfang. */
function ganze(neu, weite) {
  const heraus = [];
  for (const q of neu) {
    const t = Math.round(q.t);
    if (t < 0 || t > weite || t < (heraus.at(-1)?.t ?? 0)) continue;
    if (heraus.at(-1)?.t === t) heraus.pop();
    heraus.push(q.t === t ? q : { ...q, t });
  }
  if (heraus.length && heraus[0].t > 0) heraus.unshift({ ...heraus[0], t: 0 });
  return heraus;
}

/**
 * Ersetzt in der Bahn `alt` eines Musters der Länge `laenge` den Abschnitt `[von, von + weite)` durch `neu` und gibt die
 * ganze Bahn zurück. `neu` zählt ab dem Anfang des Abschnitts und darf über das Musterende laufen; dann geht er am
 * Musteranfang weiter. Reicht der Abschnitt über das ganze Muster, bleibt vom alten nichts, und `neu` darf einen Punkt genau
 * auf der Länge tragen.
 */
export function abschnittErsetzen({ alt = [], neu, von = 0, weite, laenge, param, davor, mitEnde = false }) {
  const ganz = weite >= laenge, bis = von + weite;
  const kern = ganze(neu, ganz && von === 0 ? laenge : Math.min(weite, laenge) - 1);
  const haelt = kern.length > 0 && kern.every((q) => q.kurve === 'gehalten');
  const verschoben = (liste, um) => (um === 0 ? liste : liste.map((q) => ({ ...q, t: q.t + um })));
  if (bis <= laenge) {
    if (ganz) return kern;
    const links = von > 0 ? stueck(alt, param, davor === undefined ? -Infinity : 0, von - 1, davor) : [];
    // Hinter dem Ende spielt nichts mehr: Eine Stütze genau dort braucht nur eine Strecke, die auf sie zuläuft.
    const rechts = mitEnde && bis === laenge ? [] : bis === laenge && haelt ? alt.filter((q) => q.t >= laenge) : stueck(alt, param, bis, Infinity, davor);
    return [...links, ...verschoben(kern, von), ...rechts];
  }
  const rest = laenge - von, am = wertGenau(kern, param, rest), vorne = verschoben(kern.filter((q) => q.t >= rest), -rest);
  if (vorne[0]?.t !== 0) vorne.unshift({ t: 0, w: am, kurve: haelt ? 'gehalten' : 'linear' });
  return [...vorne, ...(ganz ? [] : stueck(alt, param, bis - laenge, von - 1, davor)), ...verschoben(kern.filter((q) => q.t < rest), von),
    ...(haelt ? [] : [{ t: laenge, w: am, kurve: 'linear' }])];
}

// ── Dieselbe Bahn in einer anderen Länge ──────────────────────────────────────────────────────────────────────────

/** Die Bahn für ein Muster anderer Länge: Was dahinter liegt, fällt weg; an der Schnittkante steht der Wert, den sie dort hat.
 * Eine Bahn aus lauter gehaltenen Werten braucht dort nichts. */
export function aufLaenge(punkte, p, laenge) {
  if (!punkte.some((q) => q.t > laenge)) return punkte;
  return punkte.every((q) => q.kurve === 'gehalten') ? punkte.filter((q) => q.t < laenge) : stueck(punkte, p, -Infinity, laenge);
}
