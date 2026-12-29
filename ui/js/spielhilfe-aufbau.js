// Aufbau und Drop in einem Griff: Aus einem Stück Zeit vor einer Linie und sechs Zutaten wird eine Änderung am Muster, also ein
// Schritt zurück.
//
// Die Linie ist die Eins, auf die alles zuläuft: das Ende des Bereichs.
import { abschnittErsetzen, punkteVon, wertBei } from './fahrt-abschnitt.js';
import { PUNKTE_MAX } from './fahrt-grenzen.js';
import { alteFahrt, fahrtenEinsetzen } from './fahrt-rechnung.js';
import { anderswo, fahrtLokal } from './fahrt-tat.js';
import { parameterVon } from './geraet-katalog.js';
import { musterSicht, musterWerteLokal, traegtMusterKlang } from './geraet-musterklang.js';
import { neueNote, tickVon } from './geraet-noten.js';
import { werteLokal } from './geraet-regler.js';
import { schlagTon } from './noten-schlag.js';
import { rolleAusMuster } from './piano-roll-quelle.js';
import { stelleVon, wertVon } from './seq-fahrt-modell.js';
import { geraeteListe, spurGeraete } from './seq-geraete-rack.js';
import { notenTeilAnwenden, notenTeilAusRolle, notenVergleich } from './seq-schreibweg.js';
import { seqTaktSpuren, seqTakteLeeren } from './seq-taktwahl.js';
import { TAKT_TICKS, dauerWerte, setzeUebergang } from './spielhilfe-uebergang.js';
import { istSchlagspur } from './tonart.js';

export const SCHLAG = 960;
const SCHRITT = 240;
export const FILTER = 'filter.baseHz';
export const LAENGEN = Object.freeze([1, 2, 4, 8]);
export const ZUTATEN = Object.freeze(['filter', 'kick', 'bass', 'wirbel', 'anlauf', 'stille']);
/** Die Schlagfolgen des Wirbels, von weit nach eng: Abstand in Ticks und wie man ihn nennt. */
export const STUFEN = Object.freeze([[SCHLAG, '1/4'], [SCHLAG / 2, '1/8'], [SCHLAG / 4, '1/16'], [SCHLAG / 8, '1/32']]);
/** Was ein Rezept einschaltet und wie lang es ist, wenn niemand Takte gewählt hat. */
export const REZEPTE = Object.freeze([
  Object.freeze({ id: 'fahrt', name: 'Filterfahrt', takte: 8, an: Object.freeze(['filter']) }),
  Object.freeze({ id: 'bruch', name: 'Kurzer Bruch', takte: 1, an: Object.freeze(['kick', 'wirbel', 'stille']) }),
  Object.freeze({ id: 'gross', name: 'Großer Aufbau', takte: 8, an: ZUTATEN }),
]);
/** So weit geht die Hand: Scheitel im Bereich, Stille in Ticks. */
export const SCHEITEL = Object.freeze([0.1, 0.95]), STILLE = Object.freeze([SCHLAG / 2, 4 * SCHLAG]);

const klemme = (x, a, b) => Math.min(b, Math.max(a, x));

/** Die Vorgaben für einen Bereich von `weite` Ticks. `ziel: null`: Die Fahrt sucht sich ihren Scheitel nach der Lage des Filters. */
export function vorgabe(weite) {
  const takte = weite / TAKT_TICKS, boden = takte <= 1 ? Math.min(weite, 2 * SCHLAG) : takte > 4 ? 2 * TAKT_TICKS : TAKT_TICKS;
  return {
    filter: { scheitel: 0.6, ziel: null },
    // Kick und Bass gehen zusammen, dann ist der Boden weg.
    kick: { weite: boden },
    bass: { weite: boden },
    wirbel: { dichte: takte <= 2 ? 3 : 4 },
    anlauf: {},
    stille: { weite: Math.min(SCHLAG, weite / 2) },
  };
}

/** Der Scheitel in Anteilen des Reglerwegs: Ein offenes Filter fährt zu, bis nur der Grund bleibt, ein geschlossenes auf. */
export const scheitelLage = (h) => (h > 0.5 ? Math.max(0.25, h - 0.42) : h + 0.36);

const HIN = (x) => (1 - Math.cos(Math.PI * x)) / 2, HER = (x) => 1 - Math.cos(Math.PI * x / 2);
/** Gerade Stücke je Seite; am logarithmischen Regler ist gerade in Oktaven dasselbe wie gerade am Knopf. */
const STUECKE = 8;

/** Die Fahrt im Bereich als Punkte ab seinem Anfang: weich hin, mit Schwung zurück. */
function fahrtForm(p, h0, h1, ziel, scheitel, ende) {
  const s = Math.round(ende * scheitel), heraus = [];
  for (let i = 0; i <= STUECKE; i++) heraus.push({ t: Math.round(s * i / STUECKE), w: wertVon(p, h0 + (ziel - h0) * HIN(i / STUECKE)), kurve: 'linear' });
  for (let i = 1; i <= STUECKE; i++) heraus.push({ t: s + Math.round((ende - s) * i / STUECKE), w: wertVon(p, ziel + (h1 - ziel) * HER(i / STUECKE)), kurve: 'linear' });
  return heraus;
}

/** Trägt die Spur ein Hauptfilter, das fahren kann? Eine Trommel aus der Klangbank hat zwar eines, ist aber keine Linie. */
export const filterVon = (katalog, spur) => (spur && !istSchlagspur(spur) ? parameterVon(katalog, spur.content?.instrument?.name, FILTER) : null);

function filter({ projekt, musterId, katalog, spur, von, bis, laenge, wunsch, kennungFahrt }) {
  if (!spur) return { grund: 'Keine Spur gewählt' };
  const p = filterVon(katalog, spur);
  if (!p) return { grund: `${spur.name ?? 'Spur'}: kein Filter`, wechseln: true };
  const da = alteFahrt(projekt, musterId, spur.id, FILTER), bahn = da && da.bahn.enabled !== false ? da.bahn : null;
  const steht = musterSicht(projekt, musterId).tracks.find((t) => t.id === spur.id)?.content?.instrument?.parameters?.[FILTER] ?? p.vorgabe;
  const alt = bahn?.points?.length ? punkteVon(bahn) : [{ t: 0, w: steht, kurve: 'linear' }];
  const anfang = wertBei(alt, p, von), ende = wertBei(alt, p, bis), h0 = stelleVon(p, anfang), weite = bis - von;
  const ziel = klemme(wunsch.ziel ?? scheitelLage(h0), 0, 1), ganz = von === 0 && bis >= laenge;
  const neu = fahrtForm(p, h0, stelleVon(p, ende), ziel, wunsch.scheitel, ganz ? laenge : weite - 1);
  // Anfang und Ende sind genau die Werte, die dort schon stehen, nicht ihre Rundung.
  neu[0].w = anfang; neu.at(-1).w = ende;
  const punkte = abschnittErsetzen({ alt, neu, von, weite, laenge, param: p });
  const heraus = { param: p, alt, punkte, anfang, ende, scheitel: neu[STUECKE].w, scheitelTick: von + neu[STUECKE].t, ziel, rumpf: null };
  const wieVorher = bahn && punkte.length === alt.length && punkte.every((q, i) => q.t === alt[i].t && Math.abs(q.w - alt[i].w) < 1e-9);
  if (wieVorher || !wunsch.an) return heraus;
  if (punkte.length > PUNKTE_MAX) return { ...heraus, grund: 'Die Fahrt trägt schon zu viele Punkte' };
  // Trägt das Muster schon so viele Fahrten, wie die Engine spielt, sagt sie es hier und nicht erst beim Schreiben. Eine Fahrt, die
  // nur dieses Muster spielt, behält Kennung und Platz.
  const bleibt = bahn && !anderswo(projekt, musterId).has(bahn.id);
  try {
    const r = fahrtenEinsetzen(projekt, musterId, [{ spur: spur.id, kennung: FILTER, param: p, punkte, war: bahn?.id ?? null, aufheben: !!da && !bahn }], bleibt ? () => bahn.id : kennungFahrt);
    heraus.rumpf = bleibt ? { ...r, weg: r.weg.filter((id) => id !== bahn.id) } : r;
  } catch (e) { return { ...heraus, grund: String(e?.message ?? e) }; }
  return heraus;
}

const WIRBELT = /^(snare|clap)$/, WIRBELKLANG = /snare|clap/i;
/** Snare oder Clap, auf der gewirbelt wird: die gewählte, sonst die, die in diesem Muster am meisten spielt. */
export function wirbelSpur(stimmen, geraete, noten, gewaehlt = null) {
  const zu = spurGeraete(geraete), zahl = new Map();
  for (const n of noten) zahl.set(n.trackId, (zahl.get(n.trackId) ?? 0) + 1);
  const taugt = stimmen.filter((s) => { const g = zu.get(s.id); return g ? WIRBELT.test(g.rolle) : WIRBELKLANG.test(`${s.spur?.content?.instrument?.name ?? ''} ${s.name}`) && istSchlagspur(s.spur); });
  return taugt.find((s) => s.id === gewaehlt) ?? [...taugt].sort((a, b) => (zahl.get(b.id) ?? 0) - (zahl.get(a.id) ?? 0))[0] ?? null;
}

/** Die Schläge des Wirbels: Viertel über die erste Hälfte, dann immer enger. Wo die Stille die letzte Stufe verschluckte,
 * rücken die Stufen vor; jede dauert wenigstens einen Schlag. */
export function wirbelSchlaege({ von, bis, kante, dichte }) {
  const weite = bis - von, grenzen = [0], heraus = [];
  for (let i = 1; i < dichte; i++) {
    const wo = weite * (1 - 0.5 ** i), spaet = kante - von - (dichte - i) * SCHLAG;
    grenzen.push(Math.max(0, Math.floor(Math.min(wo, spaet) / SCHLAG) * SCHLAG));
  }
  const stufen = grenzen.map((t, i) => ({ t: von + t, bis: von + (grenzen[i + 1] ?? kante - von), stufe: i })).filter((x) => x.bis > x.t);
  for (const x of stufen) {
    const [abstand] = STUFEN[x.stufe];
    for (let t = x.t; t < x.bis; t += abstand) {
      const u = (t - von) / Math.max(1, kante - von), schlag = (t - von) % SCHLAG === 0;
      heraus.push({ t, dauer: Math.min(abstand, x.bis - t), staerke: klemme(Math.round(46 + 66 * u + (schlag ? 12 : 0)), 1, 127) });
    }
  }
  return { stufen, schlaege: heraus };
}

/** Welche anderen Muster der Ablauf hinter diesem spielt; leer ohne Ablauf und wo es nur sich selbst folgt. Null Wiederholungen spielen nicht. */
export function musterDanach(projekt, musterId) {
  const z = projekt.globalSequencer?.state, kette = z?.chainEnabled ? (z.chain ?? []).filter((g) => g.repeats !== 0) : [], da = new Set(projekt.patterns.map((m) => m.id));
  return [...new Set(kette.flatMap((g, i) => (g.patternId === musterId ? [kette[(i + 1) % kette.length].patternId] : [])))].filter((id) => id !== musterId && da.has(id));
}

const lage = (n) => [tickVon(n.start), tickVon(n.start) + tickVon(n.duration)];
const gleichklang = (n) => `${n.trackId}|${tickVon(n.start)}|${n.start?.subTick ?? 0}|${tickVon(n.duration)}|${n.duration?.subTick ?? 0}|${n.pitch}|${n.velocity}|${n.mode}|${n.ratchet ?? 1}`;

/**
 * Rechnet den Aufbau. Nichts wird geschrieben: `aufbauLokal` macht daraus die eine Änderung.
 * @param {object} w  `projekt`, `musterId`, `noten` (die des Musters, wie der Schreibweg sie kennt), `katalog`, `spurId` (die
 *   gewählte), `von` und `bis` in Ticks, `bpm`, `zutaten` je Kennung `{ an, … }` (Felder wie `vorgabe`), `kennung` und
 *   `kennungFahrt` für neue Noten und Bahnen.
 * @returns je Zutat ihre Zeile (mit `grund`, wenn sie hier nichts tut), dazu `noten`, `drueben` (der Einschlag in den Mustern
 *   danach), `fahrt`, `werte` und `leer`.
 */
export function baueAufbau({ projekt, musterId, noten, katalog, spurId, von, bis, bpm, zutaten, kennung, kennungFahrt = kennung }) {
  const muster = projekt.patterns.find((m) => m.id === musterId), laenge = tickVon(muster.length), jeId = new Map(projekt.tracks.map((t) => [t.id, t]));
  const stimmen = (projekt.globalSequencer?.trackIds ?? []).flatMap((id) => { const t = jeId.get(id); return t ? [{ id, name: t.name ?? '', spur: t, noteMode: t.content?.instrument?.noteMode }] : []; });
  const geraete = geraeteListe(projekt), styx = geraete.find((g) => g.art === 'transitionfx') ?? null;
  const rolle = Object.fromEntries((styx?.rollen ?? []).filter((r) => r?.spur && jeId.has(r.spur)).map((r) => [r.rolle, r.spur]));
  const z = Object.fromEntries(ZUTATEN.map((k) => [k, { ...vorgabe(bis - von)[k], an: false, ...zutaten?.[k] }]));
  const kante = z.stille.an ? klemme(bis - z.stille.weite, von, bis) : bis;

  // Nur was im Bereich klingt, und die Spuren des Übergangsgeräts: Der Einschlag kann am Musteranfang liegen.
  const eigen = new Set(Object.values(rolle)), basis = noten.filter((n) => { const [a, e] = lage(n); return eigen.has(n.trackId) || a < bis && e > von; });
  const klingt = new Set(basis.filter((n) => { const [a, e] = lage(n); return a < bis && e > von; }).map((n) => n.trackId));

  const heraus = (art, fehlt, schweigt) => {
    const spuren = seqTaktSpuren(stimmen, art, noten, geraete), hier = spuren.filter((s) => klingt.has(s.id));
    return { spuren, hier, ab: klemme(bis - z[art].weite, von, bis), grund: !spuren.length ? fehlt : hier.length ? null : schweigt };
  };
  const kick = heraus('kick', 'Keine Kick im Stück', 'Hier spielt keine Kick'), bass = heraus('bass', 'Kein Bass im Stück', 'Hier spielt kein Bass');

  const trommel = wirbelSpur(stimmen, geraete, noten, spurId), wirbel = { spur: trommel, grund: trommel ? null : 'Keine Snare, keine Clap', stufen: [], schlaege: [] };
  if (trommel) Object.assign(wirbel, wirbelSchlaege({ von, bis, kante, dichte: z.wirbel.dichte }));

  const folger = bis >= laenge ? musterDanach(projekt, musterId) : [], drueben = [];
  const anlauf = { von, bis, einschlag: bis >= laenge ? 0 : bis, folger, sekunden: (bis - von) / TAKT_TICKS * 240 / bpm,
    grund: !styx ? 'Kein Übergangsgerät im Stück' : rolle.riser ? null : 'Das Übergangsgerät hat keinen Anlauf', geraet: styx, spuren: rolle, mit: [], mitMuster: 0 };
  const stille = { ab: klemme(bis - z.stille.weite, von, bis), grund: klingt.size ? null : 'Hier ist schon alles still' };

  let r = rolleAusMuster({ id: musterId, length: muster.length, notes: basis }, projekt.ppq ?? SCHLAG, null, kennung(), { verweis: true });
  const inSchritten = (t) => t / SCHRITT;
  for (const [k, teil] of [['kick', kick], ['bass', bass]]) if (z[k].an && !teil.grund && bis > teil.ab) r = seqTakteLeeren(r, new Set(teil.hier.map((s) => s.id)), inSchritten(teil.ab), inSchritten(bis));
  if (z.wirbel.an && trommel) r = seqTakteLeeren(r, new Set([trommel.id]), inSchritten(von), inSchritten(bis));
  // Nur der Anlauf darf durch die Stille; ein Riser, der schon dort steht, ebenso.
  if (z.stille.an && !stille.grund) r = seqTakteLeeren(r, new Set(stimmen.map((s) => s.id).filter((id) => id !== rolle.riser && id !== rolle.tonriser)), inSchritten(kante), inSchritten(bis));
  let liste = notenTeilAnwenden(basis, notenTeilAusRolle(r, basis));
  if (z.wirbel.an && trommel) {
    const vorhanden = noten.filter((n) => n.trackId === trommel.id), ton = schlagTon(trommel.spur, vorhanden), mode = vorhanden[0]?.mode ?? trommel.noteMode ?? 'oneShot';
    liste = liste.concat(wirbel.schlaege.map((s) => neueNote({ id: kennung(), trackId: trommel.id, startTick: s.t, dauerTicks: s.dauer, pitch: ton, velocity: s.staerke, mode })));
  }
  let werte = null;
  if (z.anlauf.an && !anlauf.grund) {
    const u = setzeUebergang({ noten: liste, laengeTicks: laenge, spuren: rolle, rollen: folger.length ? ['riser'] : ['riser', 'impact'], zielTakt: bis / TAKT_TICKS, takte: (bis - von) / TAKT_TICKS, bpm, kennung });
    if (u.gesperrt) anlauf.grund = u.gesperrt;
    else {
      liste = notenTeilAnwenden(liste, u);
      if (rolle.impact) for (const id of folger) {
        // Dieses Muster sieht gerade niemand: Dort kommt nur etwas hinzu. Ein Einschlag auf der Eins bleibt, wie er ist.
        const m = projekt.patterns.find((x) => x.id === id), lang = tickVon(m.length), dort = (m.notes ?? []).filter((x) => x.trackId === rolle.impact).map((x) => tickVon(x.start));
        const e = setzeUebergang({ noten: [], laengeTicks: lang, spuren: rolle, rollen: ['impact'], zielTakt: lang / TAKT_TICKS, takte: 1, bpm, kennung });
        if (!e.gesperrt && !dort.some((x) => x < 1)) drueben.push({ muster: id, noten: { weg: [], setzen: e.setzen.map((x) => ({ ...x, duration: { ...x.duration, tick: Math.floor(Math.min(tickVon(x.duration), ...dort)) } })) } });
      }
      // Die Dauer gilt im Takt, wo der Klang das kann; dann folgt sie später dem Tempo.
      const steht = (id) => musterSicht(projekt, musterId).tracks.find((t) => t.id === id)?.content?.instrument;
      const je = Object.fromEntries(Object.entries(u.werte).map(([name, w]) => { const i = steht(rolle[name]), s = w['styx.timeSeconds'];
        return [name, parameterVon(katalog, i?.name, 'styx.timeBars') ? dauerWerte(s, bpm) : { 'styx.timeSeconds': s }]; }));
      const anders = Object.entries(je).some(([name, w]) => Object.entries(w).some(([k, v]) => Math.abs((steht(rolle[name])?.parameters?.[k] ?? NaN) - v) < 1e-6 ? false : true));
      if (anders) {
        const jeMuster = traegtMusterKlang(projekt), weicht = new Set(u.weg), nutzt = (n) => n.trackId === rolle.riser;
        werte = jeMuster ? musterWerteLokal(styx, musterId, { werte: je }) : werteLokal(styx, { werte: je });
        // Die Dauer ist ein Regler des Geräts, kein Teil der Note: Jeder andere Anlauf, der ihn mitbenutzt, dauert danach
        // ebenso lang. Das Bild sagt, welcher.
        anlauf.mit = [...new Set(noten.filter((n) => nutzt(n) && !weicht.has(n.id)).map((n) => Math.floor(tickVon(n.start) / TAKT_TICKS) + 1))].sort((x, y) => x - y);
        anlauf.mitMuster = jeMuster ? 0 : projekt.patterns.filter((m) => m.id !== musterId && m.notes?.some(nutzt)).length;
      }
    }
  }
  // Steht schon alles so da, ist nichts zu tun: Neue Kennungen allein sind keine Änderung.
  const zaehle = (l) => l.map(gleichklang).sort().join('\n'), gleich = zaehle(basis) === zaehle(liste);
  const teil = gleich ? { weg: [], setzen: [] } : notenVergleich(basis, liste);
  const fahrt = filter({ projekt, musterId, katalog, spur: jeId.get(spurId) ?? null, von, bis, laenge, wunsch: z.filter, kennungFahrt });
  fahrt.spielt = klingt.has(spurId);
  return { musterId, von, bis, laenge, zutaten: z, filter: fahrt, kick, bass, wirbel, anlauf, stille, noten: teil, drueben, danach: gleich ? basis : liste, fahrt: fahrt.rumpf ?? null, werte,
    leer: gleich && !fahrt.rumpf && !werte && !drueben.length };
}

/** Die eine Änderung am ganzen Dokument, für `schreibweg.dokument`: Noten, Fahrt und die Dauer des Anlaufs in einem. */
export function aufbauLokal({ musterId, noten, drueben = [], fahrt, werte }) {
  const je = new Map([[musterId, noten], ...drueben.map((d) => [d.muster, d.noten])].filter(([, n]) => n.weg.length || n.setzen.length));
  return (p) => {
    let neu = p;
    if (je.size) neu = { ...neu, patterns: neu.patterns.map((m) => (je.has(m.id) ? { ...m, notes: notenTeilAnwenden(m.notes ?? [], je.get(m.id)) } : m)) };
    if (fahrt) neu = fahrtLokal(fahrt)(neu) ?? neu;
    return werte ? werte(neu) : neu;
  };
}
