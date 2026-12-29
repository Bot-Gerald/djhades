// Der Weg vom Singen ins Muster: der eingesungene Satz als Noten, und „Der Reihe nach“.
//
// Welcher Schnipsel klingt, steht an der Note selbst: So bleibt es dieselbe Silbe, wohin man sie auch schiebt.
import { nurPunkte, punkteVon, tickVonZeit } from './fahrt-abschnitt.js';
import { PUNKTE_MAX } from './fahrt-grenzen.js';
import { fahrtKurve, streckenWert } from './geraet-fahrtwert.js';
import { alteFahrt } from './fahrt-rechnung.js';
import { anderswo } from './fahrt-tat.js';
import { EIN_ANSCHLAG, mitSilbe } from './noten-silbe.js';
import { musterPlatz, musterSicht } from './geraet-musterklang.js';
import { seqPatternName } from './seq-anzeigenamen.js';

const REGLER = 'slice.select';

/** Die Noten einer Spur in einem Muster. */
const notenDer = (projekt, musterId, spur) => (projekt?.patterns?.find((m) => m.id === musterId)?.notes ?? []).filter((n) => n.trackId === spur);
/** Die Anfänge der Anschläge einer Spur in einem Muster, in Ticks. */
export function anschlaege(projekt, musterId, spur) {
  const alle = notenDer(projekt, musterId, spur).map((n) => Math.floor(tickVonZeit(n.start))).sort((a, b) => a - b);
  return alle.filter((t, i) => i === 0 || t - alle[i - 1] > EIN_ANSCHLAG);
}
/** Der wievielte Anschlag eine Note ist, ab null. */
const nummer = (starts, n) => { const t = Math.floor(tickVonZeit(n.start)); let i = starts.length - 1; while (i > 0 && starts[i] > t) i -= 1; return i; };
/** Die Zählung „Der Reihe nach“: `(note) => Silbe`, eine Formel für das Setzen und das Erkennen. Sie beginnt beim ersten Anschlag des Musters, in
 * einer gelegten Zeile (`satzLegen`) bei ihrer ersten Silbe: Vor der Eins gesungen steht die am Ende des Musters. */
function zaehlung(noten, starts, zahl) {
  const erste = noten.find((n) => /-satz[0-9a-z]+-0$/.test(n.id)), ab = erste ? nummer(starts, erste) : 0, viele = starts.length;
  return (n) => 1 + (((nummer(starts, n) - ab + viele) % viele) % Math.max(1, zahl));
}
function alteReihe(projekt, musterId, spur) {
  const bahn = projekt && musterId && spur ? alteFahrt(projekt, musterId, spur, REGLER)?.bahn : null, punkte = punkteVon(bahn), n = Math.max(0, ...punkte.map((q) => q.w));
  return punkte.length && bahn.enabled !== false && punkte.every((q, i) => q.kurve === 'gehalten' && q.w === 1 + ((punkte[0].w - 1 + i) % n)) ? bahn : null;
}

/** Was die Noten der Spur in diesem Muster singen: `'keine'` Silben, der `'reihe'` nach, oder `'eigene'`. `zahl`: so viele Schnipsel gibt es. */
export function reiheAm(projekt, musterId, spur, zahl) {
  const noten = notenDer(projekt, musterId, spur), starts = anschlaege(projekt, musterId, spur);
  if (!noten.some((n) => n.silbe > 0)) return alteReihe(projekt, musterId, spur) && noten.length ? 'reihe' : 'keine';
  const soll = zaehlung(noten, starts, zahl);
  return noten.every((n) => n.silbe === soll(n)) ? 'reihe' : 'eigene';
}
/** Jeder Anschlag singt den nächsten der `zahl` Schnipsel; mit `zahl` 0 gehen die Silben wieder. `(projekt) => neue Fassung`. */
export function reiheSetzen(musterId, spur, zahl) {
  return (projekt) => {
    const starts = anschlaege(projekt, musterId, spur), alt = alteReihe(projekt, musterId, spur), fremd = alt && anderswo(projekt, musterId).has(alt.id);
    if (!starts.length) throw Error('Auf dieser Spur stehen in diesem Muster noch keine Noten.');
    const soll = zahl ? zaehlung(notenDer(projekt, musterId, spur), starts, zahl) : () => 0;
    const patterns = projekt.patterns.map((m) => (m.id !== musterId ? m : { ...m, ...(alt ? { automationIds: m.automationIds.filter((id) => id !== alt.id) } : {}),
      notes: m.notes.map((n) => (n.trackId === spur ? mitSilbe(n, soll(n)) : n)) }));
    return { ...projekt, patterns, ...(alt && !fremd ? { automation: projekt.automation.filter((b) => b.id !== alt.id) } : {}) };
  };
}

// ── Der Satz im Muster ──────────────────────────────────────────────────────────────────────────────────────────
/** So lang wird ein Muster höchstens (16 Takte), in Ticks. */
export const SATZ_TICKS_MAX = 61440;
/** Der Ton, auf dem ein Satz in der Spielart „Ton“ liegt: Dort klingt die Aufnahme in ihrer eigenen Lage. */
const EIGENLAGE = 60;

/** Eine Silbe steht so lange (Sekunden) über diesem Anteil der lautesten Stelle: Ein Atemzug ist leiser, ein Klick kürzer. Eine
 * Lücke bis `PERIODE_S` zählt nicht, so weit liegen die Ausschläge einer tiefen Stimme auseinander. */
const SILBE_S = 0.04, SILBE_PEGEL = 0.15, PERIODE_S = 0.0125;
/** Der Vokal beginnt bei der Hälfte seiner Spitze. */
const VOKAL_PEGEL = 0.5, VOKAL_S = 0.2;
/** So knapp vor dem Ende des Musters (Sekunden) gilt ein Vokal als auf der Eins gesungen. */
const NAH_S = 0.06;
/** So viel später als gesungen steht ein Laut in der Aufnahme (Sekunden, geschätzt): der Weg durch Mikrofon und Quittung. */
const SPAET_S = 0.025;
/** Weiter rückt ein Satz nicht auf die Sechzehntel (Sekunden); so laut ist eine Silbe, die dabei zählt; so einig müssen sie sein. */
const RUECKEN_S = 0.08, KRAEFTIG = 0.3, EINIG = 0.3;
const SCHLAG = 960, SECHZEHNTEL = 240;

/** Um wie viele Ticks alle Stellen zusammen rücken, damit sie im Mittel auf Sechzehnteln liegen; 0, wenn sie sich nicht einig sind. */
function aufsRaster(stellen) {
  let x = 0, y = 0;
  for (const t of stellen) { const w = 2 * Math.PI * t / SECHZEHNTEL; x += Math.cos(w); y += Math.sin(w); }
  return Math.hypot(x, y) > EINIG * stellen.length ? -Math.atan2(y, x) / (2 * Math.PI) * SECHZEHNTEL : 0;
}

/**
 * Was in jedem Schnipsel klingt: `[{ spitze, silbe, vokal }]`. `spitze`: gegen die lauteste Stelle (0 bis 1), `silbe`: ob jemand singt,
 * `vokal`. `w`: die Hülle (`huelleAus`), `ab` und `frames`: das Fenster.
 */
export function silben(w, { ab, grenzen, frames, rate }) {
  const spalte = (f) => Math.min(w.n, Math.max(0, Math.round((ab + f - w.ab) / w.je))), pegel = (s) => Math.max(w.spitze[s], -w.tal[s]) / w.hoechst;
  return grenzen.map((g, i) => {
    const von = spalte(g), bis = spalte(grenzen[i + 1] ?? frames), luecke = Math.max(1, PERIODE_S * rate / w.je);
    let spitze = 0, an = Infinity, seit = von, zuletzt = -Infinity, lang = 0, vokal = von;
    for (let s = von; s < bis; s += 1) {
      const p = pegel(s);
      spitze = Math.max(spitze, p);
      if (!(p > SILBE_PEGEL)) continue;
      an = Math.min(an, s);
      if (s - zuletzt > luecke) seit = s;
      zuletzt = s;
      lang = Math.max(lang, s + 1 - seit);
    }
    while (vokal < bis && pegel(vokal) < VOKAL_PEGEL * spitze) vokal += 1;
    const da = an < bis && (vokal - an) * w.je <= VOKAL_S * rate && 2 * (vokal - von) <= bis - von;
    return { spitze, silbe: lang * w.je >= SILBE_S * rate, vokal: da ? (vokal - von) * w.je : 0 };
  });
}

/**
 * Wo der Satz beginnt: `{ erster, einsatz, vokale }`. `erster`: sein erster Schnipsel; ohne Silbe der erste, in dem etwas klingt. In
 * „Ton“ (`art` 1) spielt die Reihe jeden Schnipsel, dort liegt der Atem davor.
 */
export function satzLage({ welle, ab, grenzen, frames, rate, bpm, musterTicks, art = 0, dort = null, gesungen = false }) {
  if (!welle?.hoechst) return { erster: 0, einsatz: 0, vokale: null };
  const s = silben(welle, { ab, grenzen, frames, rate }), silbe = gesungen ? 0 : s.findIndex((x) => x.silbe), i = silbe < 0 ? Math.max(0, s.findIndex((x) => x.spitze > 0.01)) : silbe;
  const anlaut = !gesungen && grenzen[i + 1] - grenzen[i] <= VOKAL_S * rate && s[i].spitze <= VOKAL_PEGEL * s[i + 1].spitze;
  const eins = anlaut ? grenzen[i + 1] + s[i + 1].vokal : grenzen[i] + s[i].vokal, erster = art === 1 ? 0 : i, jeFrame = bpm * 16 / rate, vokale = s.map((x) => x.vokal);
  if (!dort) return { erster, einsatz: (grenzen[erster] - eins) * jeFrame, vokale };
  const roh = dort.tick + ((ab + grenzen[erster]) / rate - SPAET_S) * dort.bpm * 16, weit = RUECKEN_S * bpm * 16;
  const vokalTicks = grenzen.flatMap((g, k) => (k >= i && s[k].spitze >= KRAEFTIG ? [roh + (g + vokale[k] - grenzen[erster]) * jeFrame] : []));
  const einsatz = roh + Math.min(weit, Math.max(-weit, aufsRaster(vokalTicks)));
  return { erster, einsatz: einsatz - musterTicks * Math.floor(einsatz / musterTicks), vokale };
}

/**
 * Die Schnipsel ab `erster` als Noten: `{ noten: [{ tick, dauer, ton }], fehlen, laenge }`. Was vor der Eins liegt, steht am Ende
 * des Musters. `laenge` ist die Musterlänge, die der Satz braucht: `musterTicks`, sonst das Doppelte davon und so weiter bis
 * `hoechst`; `fehlen` zählt, was auch dann keinen Platz hat.
 */
export function satzNoten({ grenzen, frames, rate, bpm, musterTicks, ersteTaste, erster = 0, art = 0, einsatz = 0, vokale = null, hoechst = SATZ_TICKS_MAX, toene = null, enden = null }) {
  const jeFrame = bpm * 16 / rate, nah = NAH_S * bpm * 16, ende = (n, l) => l * (Math.floor(n.von / l) + 1);
  const rutscht = (n, l) => n.bis > ende(n, l) && n.vokal >= ende(n, l) - nah && ende(n, l) < n.anfang + l;
  const reisst = (n, l) => !rutscht(n, l) && n.bis - ende(n, l) > ende(n, l) - n.von;
  /** Der Satz ab dem Tick `anfang` in dem kürzesten Muster, das ihn trägt. */
  const passend = (anfang) => {
    const tick = (f) => anfang + (f - grenzen[erster]) * jeFrame;
    const alle = grenzen.slice(erster).map((g, i) => ({ anfang: Math.round(anfang), von: Math.round(tick(g)), bis: Math.round(tick(enden?.[erster + i] ?? grenzen[erster + i + 1] ?? frames)), vokal: tick(g + (vokale?.[erster + i] ?? 0)), ton: toene?.[erster + i] ?? (art === 1 ? EIGENLAGE : ersteTaste + erster + i), ...(toene || art === 1 ? { silbe: erster + i + 1 } : {}) }));
    const muss = (alle.at(-1).von + alle.at(-1).bis) / 2 - alle[0].von;
    let laenge = musterTicks;
    while ((laenge < muss || alle.some((n) => reisst(n, laenge))) && 2 * laenge <= hoechst) laenge *= 2;
    return { alle, laenge };
  };
  // Ein Auftakt gehört zu der Eins, die er ankündigt: Wächst das Muster, steht er an dessen Ende und nicht mitten darin.
  const hier = passend(einsatz), auftakt = einsatz >= musterTicks - SCHLAG - SECHZEHNTEL ? passend(einsatz - musterTicks) : hier;
  const { alle, laenge } = auftakt.laenge > hier.laenge ? hier : auftakt;
  const liegt = alle.map((n) => (rutscht(n, laenge) ? { ...n, von: ende(n, laenge) } : n)), schluss = liegt[0].von + laenge;
  const noten = liegt.filter((n) => n.von < schluss).map((n) => ({ tick: n.von - ende(n, laenge) + laenge, dauer: Math.max(1, Math.min(n.bis, ende(n, laenge), schluss) - n.von), ton: n.ton, ...(n.silbe ? { silbe: n.silbe } : {}) }));
  return { noten, fehlen: alle.length - noten.length, laenge };
}

/** Eine kurze Prüfsumme über Stelle, Länge, Ton und, wo sie eine tragen, Silbe der Noten. */
function summeVon(noten) {
  let h = 2166136261;
  for (const z of noten.map((n) => `${n.tick},${n.dauer},${n.ton}${n.silbe ? `,${n.silbe}` : ''}`).sort().join(';')) h = Math.imul(h ^ z.charCodeAt(0), 16777619);
  return (h >>> 0).toString(36);
}
const summeDer = (noten) => summeVon(noten.map((n) => ({ tick: tickVonZeit(n.start), dauer: tickVonZeit(n.duration), ton: n.pitch, silbe: n.silbe })));
/** Liegt auf der Spur nur ein Satz, wie `satzLegen` ihn legte, und seitdem unberührt? Den darf ein neuer ersetzen. */
export function istSatz(noten) {
  const marken = new Set(noten.map((n) => /^(seq-note:.+-satz([0-9a-z]+))-\d+$/.exec(n.id)?.[1] ?? ''));
  return marken.size === 1 && noten.every((n) => n.velocity === 100) && [...marken][0].endsWith(`-satz${summeDer(noten)}`);
}

/**
 * Teilt, vereint oder verschiebt jemand die Schnipsel einer Aufnahme, zählen die dahinter anders. Jede Note soll weiter ihr Stück singen, also
 * das, das ihr altes am meisten deckt. `alt`, `neu`: `{ ab, frames, grenzen }`, wie `materialVon` sie nennt.
 */
export function silbenNach(projekt, spur, alt, neu) {
  const kante = (s, i) => s.ab + (s.grenzen[i] ?? s.frames);
  const karte = alt.grenzen.map((_, i) => {
    let best = 0, viel = -Infinity;
    for (let j = 0; j < neu.grenzen.length; j += 1) {
      const deckt = Math.min(kante(alt, i + 1), kante(neu, j + 1)) - Math.max(kante(alt, i), kante(neu, j));
      if (deckt > viel) { viel = deckt; best = j; }
    }
    return best + 1;
  });
  const anders = (n) => n.trackId === spur && n.silbe > 0 && (karte[n.silbe - 1] ?? n.silbe) !== n.silbe;
  if (!projekt?.patterns?.some((m) => m.notes.some(anders))) return null;
  return (p) => ({ ...p, patterns: p.patterns.map((m) => {
    if (!m.notes.some(anders)) return m;
    const meine = (l) => l.filter((n) => n.trackId === spur), satz = istSatz(meine(m.notes)), notes = m.notes.map((n) => (anders(n) ? mitSilbe(n, karte[n.silbe - 1]) : n));
    if (!satz) return { ...m, notes };
    const summe = summeDer(meine(notes));
    return { ...m, notes: notes.map((n) => (n.trackId === spur ? { ...n, id: n.id.replace(/-satz[0-9a-z]+(-\d+)$/, `-satz${summe}$1`) } : n)) };
  }) });
}

/**
 * Die anderen Muster desselben Sequenzers, in denen diese Spur spielt, in der Folge des Pults: `[{ id, name, worte }]`. `name` nennt zuerst
 * die Nummer, denn die steht auf den Kacheln: „Muster 4 („Build“)“. Aufnahme und Schnitt gehören der Spur, also ihnen allen.
 */
export function andereMuster(projekt, musterId, spur) {
  const wem = projekt?.patterns?.find((m) => m.id === musterId)?.ownerId;
  const alle = (projekt?.patterns ?? []).filter((m) => m.ownerId === wem).sort((a, b) => musterPlatz(projekt, a.id) - musterPlatz(projekt, b.id));
  const schleife = (id) => Math.round(musterSicht(projekt, id).tracks?.find((t) => t.id === spur)?.content?.instrument?.parameters?.['slice.mode'] ?? 0) === 2;
  const name = (m) => { const nr = `Muster ${alle.indexOf(m) + 1}`, eigen = seqPatternName(m.id, alle); return eigen === nr ? nr : `${nr} („${eigen}“)`; };
  return alle.filter((m) => m.id !== musterId && m.notes.some((n) => n.trackId === spur))
    .map((m) => ({ id: m.id, name: name(m), worte: m.notes.some((n) => n.trackId === spur && n.silbe > 0) && !schleife(m.id) }));
}

/** Die Punkte einer Bahn als ein Umlauf `[0, alt)`, der hinter sich selbst stehen kann: `[erster Umlauf, jeder weitere]`. Was auf
 * der Länge oder dahinter steht, rückt auf den letzten Tick davor, sonst träfe es den ersten Punkt des nächsten Umlaufs. */
function umlaeufe(bahn, alt) {
  const stufen = nurPunkte(bahn), alle = bahn.points, n = alle.findIndex((q) => tickVonZeit(q.at) >= alt), runde = n < 0 ? alle.slice() : alle.slice(0, n), vor = runde.at(-1);
  if (!vor) runde.push({ ...alle[0], at: { tick: 0, subTick: 0 } });
  else if (n >= 0 && !stufen && tickVonZeit(vor.at) < alt - 1) {
    const a = tickVonZeit(vor.at), b = alle[n];
    runde.push({ ...b, at: { tick: alt - 1, subTick: 0 }, value: streckenWert(fahrtKurve(vor.curve), vor.value, b.value, (alt - 1 - a) / (tickVonZeit(b.at) - a)) });
  }
  runde.push({ ...runde.pop(), curve: 'gehalten' });
  const erster = runde[0], davor = stufen || tickVonZeit(erster.at) === 0 ? [] : [{ ...erster, id: `${erster.id}-0`, at: { tick: 0, subTick: 0 }, curve: 'gehalten' }];
  return [runde, [...davor, ...runde]];
}

/** Das Muster auf `laenge` gebracht: Noten und eigene Fahrten wiederholen sich, wie sie es im Kreis taten. Eine Fahrt, die auch ein
 * anderes Muster benutzt, oder eine zu dichte bleibt, wie sie ist. `lauf` macht die neuen Kennungen eindeutig. */
export function musterStrecken(projekt, musterId, laenge, lauf) {
  const muster = projekt.patterns.find((m) => m.id === musterId), alt = muster?.length?.tick ?? 0, runden = Math.round(laenge / alt);
  if (!muster || !(runden > 1)) return projekt;
  const wieder = (erste, weitere, zeit) => Array.from({ length: runden }, (_, r) => (r ? weitere.map((x) => ({ ...x, id: `${x.id}:${lauf}-${r}`,
    [zeit]: { ...x[zeit], tick: x[zeit].tick + r * alt }, ...(x.originalStart ? { originalStart: null } : {}) })) : erste)).flat();
  const fremd = anderswo(projekt, musterId), eigene = new Set((muster.automationIds ?? []).filter((id) => !fremd.has(id)));
  const automation = (projekt.automation ?? []).map((b) => {
    if (!eigene.has(b.id) || !b.points?.length || (b.points.length + 1) * runden > PUNKTE_MAX) return b;
    return { ...b, points: wieder(...umlaeufe(b, alt), 'at') };
  });
  const notes = wieder(muster.notes, muster.notes, 'start');
  return { ...projekt, automation, patterns: projekt.patterns.map((m) => (m === muster ? { ...m, length: { ...m.length, tick: laenge }, notes } : m)) };
}

/** Legt den Satz auf die Spur: `(projekt) => neue Fassung`. */
export function satzLegen({ musterId, spur, noten, laenge, lauf }) {
  return (projekt) => {
    const muster = projekt?.patterns?.find((m) => m.id === musterId), alt = alteReihe(projekt, musterId, spur), fremd = alt && anderswo(projekt, musterId).has(alt.id);
    if (!muster) return null;
    const ohne = { ...projekt, ...(alt && !fremd ? { automation: projekt.automation.filter((b) => b.id !== alt.id) } : {}),
      patterns: projekt.patterns.map((m) => (m === muster ? { ...m, ...(alt ? { automationIds: m.automationIds.filter((id) => id !== alt.id) } : {}), notes: m.notes.filter((n) => n.trackId !== spur) } : m)) };
    const lang = musterStrecken(ohne, musterId, laenge, lauf), marke = `seq-note:${lauf}-satz${summeVon(noten)}`;
    const neu = noten.map((n, i) => ({ id: `${marke}-${i}`, trackId: spur, start: { tick: n.tick, subTick: 0 }, duration: { tick: n.dauer, subTick: 0 }, pitch: n.ton, velocity: 100, releaseVelocity: 64, mode: 'gate', ratchet: 1, originalStart: null, ...(n.silbe ? { silbe: n.silbe } : {}) }));
    return { ...lang, patterns: lang.patterns.map((m) => (m.id === musterId ? { ...m, notes: [...m.notes, ...neu] } : m)) };
  };
}
