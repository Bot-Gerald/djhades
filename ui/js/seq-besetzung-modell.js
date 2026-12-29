// Die Besetzung des Beats, ohne DOM und ohne Draht: acht Aufgaben, je eine Kachel. Hier steht, was jede Kachel in einem Muster
// gerade tut und was ein Druck auf eine leere schreibt.
import { vorlageAnwenden } from './geraet-noten.js';
import { massVon, neuerSpurname, wertVon } from './klang-liste.js';
import { SCHLAGFIGUREN } from './noten-schlag.js';
import { reiheAus, stimmfuehrung } from './noten-rechnen.js';
import { TAKT, ablaufZeilen, tickVon } from './seq-ablauf-modell.js';
import { geraeteListe } from './seq-geraete-rack.js';
import { klangwerte, mixAnwenden, mixVon } from './seq-mixer-modell.js';
import { seqBesitzer } from './seq-projekt.js';
import { notenFuellen } from './toene-an-muster.js';
import { geltendeTonart, klasse, stufeVon, tonVonStufe } from './tonart.js';

const SCHRITT = TAKT / 16;
/** Die acht Aufgaben in der Reihenfolge, in der ein Beat wächst; die Ziffer der Taste ist ihr Platz. */
export const BESETZUNG = Object.freeze([
  { id: 'kick', name: 'Kick', symbol: 'kick' },
  { id: 'bass', name: 'Bass', symbol: 'familiebass' },
  { id: 'hats', name: 'Hats', symbol: 'hatzu' },
  { id: 'clap', name: 'Clap', symbol: 'clap' },
  { id: 'schlagwerk', name: 'Schlagwerk', symbol: 'geraetasphodelos' },
  { id: 'melodie', name: 'Lead', symbol: 'familiesynth' },
  { id: 'flaeche', name: 'Fläche', symbol: 'familieflaeche' },
  { id: 'chor', name: 'Chor', symbol: 'familiestimme' },
].map((r) => Object.freeze(r)));
const IDS = new Set(BESETZUNG.map((r) => r.id));
/** Ab so vielen klingenden Elementen wird es dicht. */
export const VOLL_AB = 5;
/** So lang wird ein leeres Muster, wenn die erste Kachel etwas hineinlegt. */
export const LEER_TAKTE = 8;

// ── Was gerade steht ─────────────────────────────────────────────────────────────────────────────────────────────────

const vermerkVon = (projekt) => projekt?.extensions?.besetzung ?? {};
const musterMit = (projekt, id) => projekt?.patterns?.find((m) => m.id === id) ?? null;

/** Spur → Aufgabe: zuerst, was eine Kachel angelegt hat, sonst was die Noten sagen. */
export function aufgabenKarte(projekt, adresse = 'global') {
  const karte = new Map(), eigen = vermerkVon(projekt).spuren ?? {};
  for (const z of ablaufZeilen(projekt, adresse)) for (const id of z.ids) {
    const aufgabe = IDS.has(eigen[id]) ? eigen[id] : z.rolle;
    if (IDS.has(aufgabe)) karte.set(id, aufgabe);
  }
  return karte;
}

const JE_SPUR = new WeakMap();
/** Spur → ihre Noten in diesem Muster, einmal je Musterstand. */
function notenJeSpur(muster) {
  let je = JE_SPUR.get(muster);
  if (je) return je;
  JE_SPUR.set(muster, je = new Map());
  for (const n of muster.notes ?? []) { const l = je.get(n.trackId); if (l) l.push(n); else je.set(n.trackId, [n]); }
  return je;
}

/**
 * Die acht Kacheln in diesem Muster.
 * @param {{ stumm?: (ids: string[]) => boolean, hoerbar?: (id: string) => boolean }} w Stumm und Solo wie im Raster
 * @returns {{ id: string, name: string, symbol: string, spuren: string[], noten: object[], zustand: 'leer'|'klingt'|'stumm',
 *   solo: boolean, eigen: { nr: number, von: number }|null }[]} `spuren` sind die mit Noten hier; `solo` heißt, sie schweigen nur, weil
 *   andere allein klingen; `eigen` nennt den Vorschlag, solange er unverändert dasteht.
 */
export function besetzungsStand(projekt, adresse, musterId, { stumm = () => false, hoerbar = () => true } = {}) {
  const muster = musterMit(projekt, musterId), karte = muster ? aufgabenKarte(projekt, adresse) : new Map(), je = muster ? notenJeSpur(muster) : new Map();
  return BESETZUNG.map((r) => {
    const spuren = [...karte].filter(([id, a]) => a === r.id && je.has(id)).map(([id]) => id);
    const aus = spuren.length > 0 && stumm(spuren), da = spuren.some(hoerbar);
    return { ...r, spuren, noten: spuren.flatMap((id) => je.get(id)),
      zustand: !spuren.length ? 'leer' : da ? 'klingt' : 'stumm', solo: spuren.length > 0 && !da && !aus, eigen: eigener(projekt, musterId, r.id, spuren) };
  });
}

/** Das nächste Muster davor (im Kreis), in dem diese Aufgabe spielt: `{ muster, spuren }` oder null. `zuletzt` geht vor. */
export function woanders(projekt, adresse, musterId, aufgabe, zuletzt = null) {
  const alle = seqBesitzer(projekt, adresse).muster, hier = alle.findIndex((m) => m.id === musterId), karte = aufgabenKarte(projekt, adresse);
  const spielt = (m) => { const je = notenJeSpur(m), spuren = [...karte].filter(([id, a]) => a === aufgabe && je.has(id)).map(([id]) => id); return spuren.length ? { muster: m.id, spuren } : null; };
  const vorn = alle.find((m) => m.id === zuletzt && m.id !== musterId), da = vorn && spielt(vorn);
  if (da) return da;
  for (let i = 1; i < alle.length; i++) { const s = spielt(alle[(hier - i + alle.length) % alle.length]); if (s) return s; }
  return null;
}

/** Steht `ist` noch da wie in der Vorlage? Was dort fehlt, gilt als leer, null oder aus. Ein Klangsichern rundet Zahlen und schreibt
 * Kopien der Kanalregler dazu (`legacyParameters`), ohne dass jemand etwas gestellt hätte. */
const wieVorlage = (ist, soll) => (typeof ist === 'number' && typeof soll === 'number' ? Math.abs(ist - soll) < 1e-3
  : ist && typeof ist === 'object' ? [...new Set([...Object.keys(ist), ...Object.keys(soll ?? {})])].every((k) => k === 'legacyParameters' || ist[k] === undefined || wieVorlage(ist[k], soll?.[k])) : (ist || null) === (soll || null));
export function unberuehrteSpuren(projekt, leer) {
  const mix = mixVon(projekt, 'global'), vorlage = new Map(leer.tracks.map((t) => [t.content.instrument.name, t])), je = new Map(projekt.tracks.map((t) => [t.id, t]));
  return projekt.globalSequencer.trackIds.filter((id) => {
    const t = je.get(id), v = vorlage.get(t?.content?.instrument?.name);
    return v && /^global \d+$/.test(t.name) && wieVorlage({ ...t, id: v.id, name: v.name, height: v.height }, v)
      && !projekt.automation?.some((f) => f.targetId === id) && mix.duckQuelle !== id && wieVorlage(mix.spuren?.[id] ?? {}, {});
  });
}

// ── Vermerk und Abdruck ──────────────────────────────────────────────────────────────────────────────────────────────

const rund = (w) => (typeof w === 'number' ? Math.round(w * 1000) / 1000 : w);
const stabil = (w) => JSON.stringify(w, (_k, v) => (v && typeof v === 'object' && !Array.isArray(v) ? Object.fromEntries(Object.entries(v).sort(([a], [b]) => (a < b ? -1 : 1))) : rund(v)));
/** Was eine Note mehr hat als Ort, Länge, Ton und Stärke. Fehlt es, steht es gar nicht im Dokument. */
const zier = (n) => (n.ratchet > 1 || n.ratchetShape || n.flam || n.chance || n.runde ? stabil([n.ratchet, n.ratchetShape, n.flam, n.chance, n.runde]) : '');
/** Die Fahrten einer Spur, die in diesem Muster gelten: seine eigenen und die über das ganze Stück. */
function fahrtenVon(projekt, musterId, spur) {
  const nebenan = new Set(projekt.patterns.flatMap((m) => (m.id === musterId ? [] : m.automationIds ?? [])));
  return (projekt.automation ?? []).filter((f) => f.targetId === spur && !nebenan.has(f.id)).map(({ id: _id, points, ...f }) => [f, points?.map((q) => [tickVon(q.at), q.value, q.curve])]);
}
/**
 * Was an diesen Spuren in diesem Muster zu hören ist, als kurze Marke: Noten, dazu Namen, Klang, Mischung und Fahrten angelegter Spuren.
 * Breite und Weite nicht: Die stellt ein Druck im Mixer für das ganze Stück, und der nächste Vorschlag behält sie.
 */
function abdruck(projekt, musterId, spuren, angelegt) {
  let h = 2166136261;
  const misch = (text) => { for (let i = 0; i < text.length; i++) h = Math.imul(h ^ text.charCodeAt(i), 16777619); };
  const platz = new Map(spuren.map((id, i) => [id, i])), noten = (musterMit(projekt, musterId)?.notes ?? []).filter((n) => platz.has(n.trackId))
    .map((n) => `${platz.get(n.trackId)}|${rund(tickVon(n.start))}|${rund(tickVon(n.duration))}|${n.pitch}|${n.velocity}|${n.mode}|${zier(n)}`).sort();
  misch(noten.join(';'));
  if (angelegt) for (const id of spuren) {
    const t = projekt.tracks.find((x) => x.id === id), k = t?.channel ?? {}, { breite: _b, weite: _w, ...zug } = mixVon(projekt, 'global').spuren?.[id] ?? {}, g = geraeteListe(projekt).find((x) => x.rollen?.some((r) => r.spur === id));
    misch(stabil([t?.name, g?.name, t?.content?.instrument?.parameters, k.gainDb, k.pan, k.effectSend, k.effects, zug, klangwerte(t), k.filter?.kind ?? 'sweep', fahrtenVon(projekt, musterId, id),
      projekt.extensions?.musterKlang?.muster?.[musterId]?.geraete?.[g?.id] ?? null]));
  }
  return (h >>> 0).toString(36);
}

function eigener(projekt, musterId, aufgabe, spuren) {
  const v = vermerkVon(projekt).gelegt?.[musterId]?.[aufgabe];
  if (!v || !Number.isInteger(v.nr) || spuren.length !== v.spuren?.length || !spuren.every((id) => v.spuren.includes(id))) return null;
  return abdruck(projekt, musterId, v.spuren, angelegt(projekt, v.spuren)) === v.abdruck ? { nr: v.nr, von: VORSCHLAEGE[aufgabe].length } : null;
}
const angelegt = (projekt, spuren) => spuren.length > 0 && spuren.every((id) => !!vermerkVon(projekt).spuren?.[id]);

/** Merkt, was die Kachel eben gelegt hat. */
export function vermerken(projekt, { muster, aufgabe, nr, spuren, neu = false }) {
  const alt = vermerkVon(projekt), da = new Set(projekt.tracks.map((t) => t.id)), lebt = new Set(projekt.patterns.map((m) => m.id));
  const eigen = Object.fromEntries(Object.entries({ ...alt.spuren, ...(neu ? Object.fromEntries(spuren.map((id) => [id, aufgabe])) : {}) }).filter(([id]) => da.has(id)));
  const gelegt = {};
  for (const [m, je] of Object.entries(alt.gelegt ?? {})) {
    const rest = Object.fromEntries(Object.entries(je).filter(([a, v]) => !(m === muster && a === aufgabe) && v?.spuren?.every((id) => da.has(id))));
    if (lebt.has(m) && Object.keys(rest).length) gelegt[m] = rest;
  }
  const p = { ...projekt, extensions: { ...projekt.extensions, besetzung: { spuren: eigen, gelegt } } };
  if (nr !== null) gelegt[muster] = { ...gelegt[muster], [aufgabe]: { nr, spuren, abdruck: abdruck(p, muster, spuren, angelegt(p, spuren)) } };
  if (!Object.keys(eigen).length && !Object.keys(gelegt).length) delete p.extensions.besetzung;
  return p;
}

// ── Tonart und Harmonie ──────────────────────────────────────────────────────────────────────────────────────────────

/** Der Grundton der Kick als Tonklasse: Solange nichts anderes klingt, steht das Stück auf ihr. */
function kickKlasse(projekt) {
  for (const t of projekt.tracks ?? []) {
    const p = t.content?.instrument?.parameters ?? {}, hz = p['vcokick.tuneHz'] ?? p['kick.tuneHz'];
    if (hz > 0) return klasse(69 + 12 * Math.log2(hz / 440));
  }
  return 7;
}
/** Die Tonart, in der eine Kachel schreibt: die gewählte, sonst die der Noten, sonst Moll auf dem Ton der Kick. */
export const tonartDerKachel = (projekt) => geltendeTonart(projekt) ?? { grundton: kickKlasse(projekt), leiter: 'moll' };

/** Welcher der acht Takte einer Figur in Takt `t` eines Musters von `takte` Takten steht: Ein kurzes Muster behält Anfang und Schluss. */
const figurTakt = (t, takte) => (takte === 4 ? [0, 1, 4, 7][t] : t % 8);
/** Klingt der Dreiklang auf dieser Stufe, oder reibt er (vermindert, übermäßig)? */
const traegt = (tonart, s) => { const q = tonVonStufe(tonart, s + 4) - tonVonStufe(tonart, s); return q === 7; };

/**
 * Je Takt die Stufe des Akkords. Wandert der Bass, gehen alle mit ihm. Liegt er auf dem Grundton, steht die erste Hälfte darauf, und
 * die zweite zieht über die sechste und siebte Stufe zurück: Es-Dur und F-Dur über einem liegenden G.
 */
export function harmonie(projekt, adresse, musterId, tonart) {
  const muster = musterMit(projekt, musterId), takte = Math.max(1, Math.ceil(tickVon(muster.length) / TAKT)), je = notenJeSpur(muster), aus = [];
  const bass = [...aufgabenKarte(projekt, adresse)].filter(([, a]) => a === 'bass').flatMap(([id]) => je.get(id) ?? []);
  for (let t = 0; t < takte; t++) {
    const gewicht = new Map();
    for (const n of bass) { const k = klasse(n.pitch), in_ = Math.min((t + 1) * TAKT, tickVon(n.start) + tickVon(n.duration)) - Math.max(t * TAKT, tickVon(n.start)); if (in_ > 0) gewicht.set(k, (gewicht.get(k) ?? 0) + in_); }
    const [ton] = [...gewicht].sort((a, b) => b[1] - a[1])[0] ?? [];
    const { stufe, rest } = ton === undefined ? { stufe: 0, rest: 0 } : stufeVon(tonart, tonart.grundton + ((ton - tonart.grundton + 12) % 12));
    aus.push(rest || !traegt(tonart, stufe) ? 0 : stufe);
  }
  if (aus.some(Boolean)) return aus;
  const [fuenf, sechs] = [[5, 6], [3, 6], [3, 4], [0, 0]].find((p) => p.every((s) => traegt(tonart, s)));
  return aus.map((_, t) => { const f = figurTakt(t, takte); return takte < 4 || f < 4 ? 0 : f < 6 ? fuenf : sechs; });
}

/** Der tiefste Grundton ab `lage`. */
const grundAb = (tonart, lage) => lage + ((tonart.grundton - lage) % 12 + 12) % 12;
/** Eine Stufe über dem Grundton ab `lage`, als Tonhöhe. */
const stufe = (tonart, lage, s) => grundAb(tonart, lage) + tonVonStufe(tonart, s) - tonart.grundton;
/** Der weite Griff (Grundton, Quinte, Oktave, Terz darüber) auf jeder Stufe der Folge; jeder Akkord liegt dem vorigen am nächsten. */
function griffe(tonart, lage, folge) {
  const grund = [0, 4, 7, 9].map((s) => stufe(tonart, lage, s));
  let vorher = grund;
  return folge.map((h) => {
    if (h === 0) return (vorher = grund);
    const toene = [0, 2, 4].map((s) => stufe(tonart, lage, h + s)), weit = stimmfuehrung(vorher.slice(1), toene);
    // Unten bleibt ein Ton des Akkords liegen, der dem Grundton am nächsten ist.
    const tief = [...new Set(toene.map(klasse))].map((k) => [-12, 0].map((o) => grund[0] + o + (((k - grund[0]) % 12) + 12) % 12)).flat().sort((a, b) => Math.abs(a - vorher[0]) - Math.abs(b - vorher[0]))[0];
    return (vorher = [...new Set([tief, ...weit])].sort((a, b) => a - b));
  });
}

// ── Vorschläge ───────────────────────────────────────────────────────────────────────────────────────────────────────

const figur = (id) => SCHLAGFIGUREN.find((f) => f.id === id).reihe;
/** Eine Trommelbahn: in welcher Rolle (die erste, die das Gerät hat und die frei ist), welche Reihe, wie laut. `schluss` gilt im achten Takt. */
const bahn = (rollen, reihe, mal = 1, schluss = null) => ({ rollen, reihe: typeof reihe === 'string' ? reiheAus(reihe) : reihe, mal, schluss: schluss ? reiheAus(schluss) : null });
const KLAPPER = ['clap', 'snare'], OFFEN = ['hatOpen', 'cymbal', 'ride'], ZU = ['hatClosed', 'ride'], TROMMEL = ['tomMid', 'tomHigh', 'tomLow'];

/** Was die Kachel an Tönen schreibt: `(tonart, folge) => [{ takt, schritt, laenge, ton, anschlag }]`, Schritte und Längen in Sechzehnteln, ab 0. */
const gehalten = (lage, wann = () => true, luft = 0) => (tonart, folge) => {
  const g = griffe(tonart, lage, folge), aus = [];
  for (let t = 0; t < folge.length; t++) {
    if (!wann(figurTakt(t, folge.length), folge.length)) continue;
    let bis = t + 1;
    // Derselbe Akkord ist ein langer Ton, kein neuer Anschlag.
    while (bis < folge.length && folge[bis] === folge[t] && wann(figurTakt(bis, folge.length), folge.length)) bis++;
    for (const ton of g[t]) aus.push({ takt: t, schritt: 0, laenge: (bis - t) * 16 - luft, ton, anschlag: 96 });
    t = bis - 1;
  }
  return aus;
};
const stoesse = (lage, je) => (tonart, folge) => {
  const g = griffe(tonart, lage, folge);
  return folge.flatMap((_, t) => (je[figurTakt(t, folge.length) % je.length] ?? []).flatMap(([schritt, laenge, anschlag]) => g[t].map((ton) => ({ takt: t, schritt, laenge, ton, anschlag }))));
};
/** Ein Lauf durch die Töne des Akkords: je Takt `[Schritt, Platz im Akkord, Anschlag]`; Platz 3 ist der Grundton eine Oktave höher. */
const lauf = (lage, laenge, je) => (tonart, folge) => folge.flatMap((h, t) => je[figurTakt(t, folge.length) % je.length].map(([schritt, i, anschlag]) => ({
  takt: t, schritt, laenge, anschlag, ton: stufe(tonart, lage, (h > 3 ? h - 7 : h) + [0, 2, 4][i % 3] + 7 * Math.floor(i / 3)) })));
/** Eine Melodie in Stufen der Tonart über acht Takte: `[Takt, Schritt, Länge, Stufe, Anschlag]`. */
const melodie = (lage, noten) => (tonart, folge) => folge.flatMap((_, t) => noten.filter(([takt]) => takt === figurTakt(t, folge.length)).map(([, schritt, laenge, s, anschlag]) => ({ takt: t, schritt, laenge, ton: stufe(tonart, lage, s), anschlag })));

/** Kick und Bass teilen sich den Schlag: Der Bass federt in den drei Sechzehnteln dahinter und hebt sich am Ende von Takt 4 und 8. Er
 * bleibt sonst auf dem Grundton: Was darüber zieht, tragen Fläche und Chor. */
const federnd = (tonart, folge) => folge.flatMap((_, t) => [0, 1, 2, 3].map((s) => ({ takt: t, schritt: 4 * s + 1, laenge: 3, anschlag: s % 2 ? 100 : 115, ton: stufe(tonart, 26, s === 3 && t % 4 === 3 ? 2 : 0) })));
const rollend = (tonart, folge) => folge.flatMap((_, t) => [1, 2, 3, 5, 6, 7, 9, 10, 11, 13, 14, 15].map((s) => ({ takt: t, schritt: s, laenge: 0.85, anschlag: s % 4 === 1 ? 118 : s % 4 === 2 ? 92 : 104, ton: stufe(tonart, 26, s === 15 && t % 4 === 3 ? 2 : 0) })));

const klang = (art, kennung, name, noten, mix) => Object.freeze({ art, kennung, name, noten, ...mix });
const RAUF = [[0, 0, 112], [2, 2, 92], [3, 3, 100], [5, 2, 88], [6, 4, 112], [8, 3, 96], [10, 2, 92], [11, 4, 104], [13, 3, 90], [14, 5, 108]];
const RUNTER = [[0, 5, 112], [2, 4, 92], [3, 3, 100], [5, 4, 88], [6, 2, 108], [8, 3, 96], [10, 2, 92], [11, 3, 104], [13, 1, 90], [14, 2, 104]];
const HYMNE = [[0, 0, 6, 4, 112], [0, 6, 4, 2, 100], [0, 10, 6, 4, 106], [1, 0, 6, 5, 112], [1, 6, 4, 4, 100], [1, 10, 6, 2, 102],
  [2, 0, 6, 4, 112], [2, 6, 4, 2, 100], [2, 10, 6, 1, 102], [3, 0, 11, 0, 108], [3, 12, 4, 2, 98],
  [4, 0, 6, 5, 114], [4, 6, 4, 4, 102], [4, 10, 6, 2, 104], [5, 0, 6, 5, 114], [5, 6, 4, 7, 110], [5, 10, 6, 5, 106],
  [6, 0, 6, 6, 114], [6, 6, 4, 5, 104], [6, 10, 6, 3, 104], [7, 0, 7, 3, 108], [7, 8, 4, 2, 100], [7, 12, 4, 1, 102]];

/** Eine Säurelinie, die oben antwortet und unten am Grundton klebt; was in den nächsten Ton hineinragt, gleitet. Zwei Takte. */
const SAEURE = [[0, 2, 0.55, 7, 124], [0, 5, 0.45, 0, 100], [0, 6, 1.25, 7, 124], [0, 7, 0.6, 9, 100], [0, 10, 0.55, 7, 124], [0, 12, 0.45, 0, 100], [0, 14, 1.25, 6, 100], [0, 15, 0.7, 7, 124],
  [1, 2, 0.55, 7, 124], [1, 5, 0.45, 0, 100], [1, 6, 1.25, 9, 124], [1, 7, 0.6, 7, 100], [1, 10, 0.55, 7, 124], [1, 11, 1.25, 9, 100], [1, 12, 0.6, 11, 124], [1, 14, 1.25, 9, 100], [1, 15, 0.7, 7, 124]];
const saeure = (tonart, folge) => folge.flatMap((_, t) => SAEURE.filter(([takt]) => takt === t % 2).map(([, schritt, laenge, s, anschlag]) => ({ takt: t, schritt, laenge, ton: stufe(tonart, 38, s), anschlag })));

/**
 * Je Aufgabe, was der Reihe nach kommt. Trommeln sind Bahnen im Gerät, das schon die Kick spielt. Ein Klang ist ein Gerät mit Preset und
 * Noten: `ziel` ist seine Lautheit in LUFS nach der Klangtafel, `duckDb` wie weit er der Kick ausweicht, `raum` sein Anteil Hall.
 */
export const VORSCHLAEGE = Object.freeze({
  kick: [
    { name: 'Gerade', bahnen: [bahn(['kick'], figur('viertel'), 1.03)] },
    { name: 'Mit Luft', bahnen: [bahn(['kick'], figur('viertel'), 1.03, 'X...X...X.......')] },
    { name: 'Mit Auftakt', bahnen: [bahn(['kick'], figur('viertel'), 1.03, 'X...X...X...X.x.')] },
  ],
  bass: [
    klang('monosynth', 'lethe-spannband', 'Spannband', federnd, { pegelDb: -13.8, duckDb: 9, raum: 0 }),
    klang('monosynth', 'lethe-trampolin', 'Trampolin', federnd, { ziel: -23, duckDb: 9, raum: 0 }),
    klang('monosynth', 'lethe-club-rollend', 'Rollend', rollend, { ziel: -26, duckDb: 9, raum: 0 }),
  ],
  hats: [
    { name: 'Offbeat', bahnen: [bahn(OFFEN, figur('offbeat'), 0.93)] },
    { name: 'Offbeat und Sechzehntel', bahnen: [bahn(OFFEN, figur('offbeat'), 0.93), bahn(ZU, 'xo.oxo.oxo.oxo.o', 0.75)] },
    { name: 'Rollend', bahnen: [bahn(ZU, figur('rollend'), 0.93)] },
  ],
  clap: [
    { name: 'Zwei und vier', bahnen: [bahn(KLAPPER, figur('zweivier'), 0.85)] },
    { name: 'Mit Geistern', bahnen: [bahn(KLAPPER, figur('zweivier'), 0.85), bahn(['rim', 'snare'], '.......o.o.....o', 0.95)] },
    { name: 'Halbe Zeit', bahnen: [bahn(KLAPPER, figur('halbezeit'), 0.9, '........X.....x.')] },
  ],
  schlagwerk: [
    { name: 'Drei gegen vier', bahnen: [bahn(TROMMEL, '...x..x....x..x.', 0.74), bahn(['tomHigh', 'tomLow'], '.......o.......o', 0.95)] },
    { name: 'Rollend', bahnen: [bahn(['tomLow'], '..x..x....x..x..', 0.58), bahn(['tomMid'], '...x..x....x..x.', 0.58), bahn(['tomHigh'], '.......x.......x', 0.58)] },
    { name: 'Holz', bahnen: [bahn(['bell', 'rim', 'wood'], figur('clave'), 1.05)] },
  ],
  melodie: [
    klang('supersaw', 'elysion-horizon-arp', 'Horizon Arp', lauf(55, 0.8, [RAUF, RUNTER]), { ziel: -28, duckDb: 3, raum: 0.15 }),
    klang('supersaw', 'elysion-trance-pluck', 'Trance-Pluck', lauf(55, 0.8, [RUNTER, RAUF, RUNTER, RUNTER]), { ziel: -28, duckDb: 3, raum: 0.15 }),
    klang('acidbass', 'charon-biss', 'Säure', saeure, { ziel: -30.5, duckDb: 3, raum: 0.1 }),
    klang('supersaw', 'elysion-hymne', 'Hymne', melodie(67, HYMNE), { ziel: -31.5, duckDb: 3, raum: 0.2 }),
  ],
  flaeche: [
    klang('supersaw', 'elysion-warmes-pad', 'Warmes Pad', gehalten(40, undefined, 1), { ziel: -32, duckDb: 6, raum: 0.3 }),
    klang('supersaw', 'elysion-breites-pad', 'Breites Pad', gehalten(52, undefined, 1), { ziel: -32, duckDb: 6, raum: 0.3 }),
    klang('supersaw', 'elysion-horizon-pad', 'Horizon Pad', gehalten(40, undefined, 1), { ziel: -32, duckDb: 6, raum: 0.3 }),
  ],
  chor: [
    klang('choir', 'threnos-gross', 'Großes Aah', gehalten(40, (f, takte) => takte < 4 || f % 4 < 2 || f > 5, 2), { ziel: -30, duckDb: 4, raum: 0.35 }),
    klang('choir', 'threnos-stich', 'Chorstich', stoesse(40, [[[0, 2, 118], [6, 2, 100]], [[10, 2, 104], [14, 2, 112]]]), { ziel: -31.5, duckDb: 4, raum: 0.35 }),
    klang('choir', 'threnos-ruf', 'Helle Rufe', stoesse(52, [[[0, 6, 112]], [[12, 4, 104]]]), { ziel: -32, duckDb: 4, raum: 0.35 }),
  ],
});
export const istTrommel = (aufgabe) => !!VORSCHLAEGE[aufgabe]?.[0]?.bahnen;

// ── Schreiben ────────────────────────────────────────────────────────────────────────────────────────────────────────

/** Ein leeres Muster wird so lang wie das, was hineinkommt; ein volles behält seine Länge. */
const laengeFuer = (muster, ticks) => (muster.notes?.length ? tickVon(muster.length) : Math.max(tickVon(muster.length), ticks));
const mitNoten = (projekt, musterId, noten, laenge) => ({ ...projekt, patterns: projekt.patterns.map((m) => (m.id !== musterId ? m
  : { ...m, ...(tickVon(m.length) < laenge ? { length: { tick: laenge, subTick: 0 } } : {}), notes: [...m.notes, ...noten] })) });
/** Was eine Kachel legt, will jemand hören. */
const hoerbar = (projekt, spuren) => (!projekt.tracks.some((t) => spuren.includes(t.id) && t.channel?.mute) ? projekt : { ...projekt, tracks: projekt.tracks.map((t) => (spuren.includes(t.id) && t.channel?.mute ? { ...t, channel: { ...t.channel, mute: false } } : t)) });
/** Das Muster ohne die Noten dieser Spuren. */
export const ohneNoten = (projekt, musterId, spuren) => ({ ...projekt, patterns: projekt.patterns.map((m) => (m.id !== musterId ? m : { ...m, notes: m.notes.filter((n) => !spuren.includes(n.trackId)) })) });

/** Das Trommelgerät, in das eine Trommelkachel schreibt: das, das in diesem Muster die Kick spielt, sonst eines, das sie kann. */
export function trommelGeraet(projekt, musterId) {
  const je = notenJeSpur(musterMit(projekt, musterId)), kits = geraeteListe(projekt).filter((g) => ['clubdrums', 'analogdrums', 'lightdrums'].includes(g.art));
  const kick = (g) => g.rollen?.find((r) => r.rolle === 'kick')?.spur, da = (g) => projekt.patterns.some((m) => notenJeSpur(m).has(kick(g)));
  return kits.find((g) => je.has(kick(g))) ?? kits.find(da) ?? kits[0] ?? null;
}

/**
 * Der Vorschlag `nr` einer Trommelkachel in den freien Rollen des Geräts `geraet`: `{ projekt, spuren }` oder null, wenn dort keine Rolle
 * frei ist. Vorhandene Noten bleiben, wie sie sind.
 */
export function trommelLegen(projekt, { muster, aufgabe, nr, geraet, neueId }) {
  const ziel = musterMit(projekt, muster), je = notenJeSpur(ziel), takte = Math.max(1, Math.floor(laengeFuer(ziel, LEER_TAKTE * TAKT) / TAKT)), rolleZuSpur = {}, noten = [], spuren = [];
  const frei = new Map((geraet.rollen ?? []).filter((r) => r?.spur && !je.has(r.spur)).map((r) => [r.rolle, r.spur]));
  for (const b of VORSCHLAEGE[aufgabe][nr].bahnen) {
    const rolle = b.rollen.find((r) => frei.has(r) && !(r in rolleZuSpur));
    if (!rolle) continue;
    rolleZuSpur[rolle] = frei.get(rolle); spuren.push(frei.get(rolle));
    for (let t = 0; t < takte; t++) (t % 8 === 7 && b.schluss ? b.schluss : b.reihe).forEach((v, s) => {
      if (v) noten.push({ rolle, schritt: t * 16 + s + 1, anschlag: Math.max(1, Math.min(127, Math.round(v * b.mal))), tonhoehe: 36, laengeTicks: SCHRITT, modus: 'oneShot' });
    });
  }
  if (!spuren.length) return null;
  const { setzen } = vorlageAnwenden({ noten }, { rolleZuSpur, musterTakte: takte, notenDerSpuren: Object.fromEntries(spuren.map((id) => [id, je.get(id) ?? []])), kennung: neueId });
  return { spuren, projekt: vermerken(hoerbar(mitNoten(projekt, muster, setzen, takte * TAKT), spuren), { muster, aufgabe, nr, spuren }) };
}

/** Was die Spuren einer Aufgabe in einem anderen Muster spielen, hierher geholt: wiederholt, bis das Muster voll ist. */
export function vonWoanders(projekt, { muster, quelle, neueId }) {
  const ziel = musterMit(projekt, muster), von = musterMit(projekt, quelle.muster), lang = tickVon(von.length), ende = laengeFuer(ziel, lang);
  return hoerbar(mitNoten(projekt, muster, notenFuellen(von.notes.filter((n) => quelle.spuren.includes(n.trackId)), lang, ende, neueId), ende), quelle.spuren);
}

/** Die Noten eines Klangs in der Form der Hörprobe (`alsNeueSpur`), in Ticks. */
export function klangNoten(projekt, { adresse = 'global', muster, vorschlag, rolle, umfang = [0, 127] }) {
  const ziel = musterMit(projekt, muster), ende = laengeFuer(ziel, LEER_TAKTE * TAKT), p = tickVon(ziel.length) === ende ? projekt : mitNoten(projekt, muster, [], ende);
  const tonart = tonartDerKachel(projekt), [tief, hoch] = umfang, da = new Set(), hol = (t) => { while (t < tief) t += 12; while (t > hoch) t -= 12; return t; };
  return vorschlag.noten(tonart, harmonie(p, adresse, muster, tonart)).map((n) => ({ rolle, tick: Math.round((n.takt * 16 + n.schritt) * SCHRITT), laenge: Math.round(n.laenge * SCHRITT), ton: hol(n.ton), anschlag: n.anschlag, modus: 'gate' }))
    // Ein Ton außerhalb des Umfangs rückt um eine Oktave herein; steht dort schon einer, genügt der.
    .filter((n) => n.tick < ende && !da.has(`${n.tick}|${n.ton}`) && da.add(`${n.tick}|${n.ton}`)).map((n) => ({ ...n, laenge: Math.min(n.laenge, ende - n.tick) }));
}
/** So lang wird das Muster, wenn ein Klang hineinkommt, in Ticks. */
export const klangLaenge = (projekt, muster) => laengeFuer(musterMit(projekt, muster), LEER_TAKTE * TAKT);

/** Der Pegel der neuen Spur: das Preset, verschoben auf die Ziellautheit der Aufgabe. Darüber hinaus hebt der Zug nichts an. */
export function klangPegel(vorschlag, eintrag, rolle) {
  const grund = eintrag.preset?.pegelDb?.[rolle] ?? 0, laut = massVon(eintrag)?.[2];
  if (Number.isFinite(vorschlag.pegelDb)) return vorschlag.pegelDb;
  return Number.isFinite(laut) ? Math.max(-60, Math.min(6, Math.round((grund + vorschlag.ziel - laut) * 10) / 10)) : grund;
}

/** Noten eines Klangs (`klangNoten`) als Noten dieser Spur. */
const alsSpurnoten = (noten, trackId, neueId) => noten.map((n) => ({ id: neueId(), trackId, start: { tick: n.tick, subTick: 0 }, duration: { tick: n.laenge, subTick: 0 }, pitch: n.ton, velocity: n.anschlag, releaseVelocity: 64, mode: n.modus, ratchet: 1, originalStart: null }));

/**
 * Ein Klang als neues Gerät am Ende, eingesetzt wie von `geraetAnlegen` (`geraete.rs`): Spur, Leitung zum Sequenzer, Platz im Stück.
 * `teil` ist, was die Engine dafür anlegt (`bauteile`); hier bekommt es eine eigene Kennung.
 */
export function klangEinsetzen(projekt, { muster, aufgabe, nr, teil, eintrag, noten, neueId, kennung }) {
  const { geraet, spur } = teil, [platz] = geraet.rollen, id = `geraet:${kennung}`, trackId = `${id}:${platz.rolle}`, seq = projekt.globalSequencer, b = projekt.extensions.beatgeraete, db = klangPegel(VORSCHLAEGE[aufgabe][nr], eintrag, platz.rolle);
  const neu = { ...geraet, id, name: neuerSpurname(eintrag, projekt) ?? geraet.name, rollen: [{ ...platz, spur: trackId }], preset: { ...geraet.preset, geaendert: db !== (eintrag.preset?.pegelDb?.[platz.rolle] ?? 0) } };
  const p = mitNoten({ ...projekt, tracks: [...projekt.tracks, { ...spur, id: trackId, channel: { ...spur.channel, gainDb: db } }],
    routes: [...projekt.routes, { id: `${trackId}:route`, from: { kind: 'track', id: trackId }, to: { kind: 'globalSequencer', id: seq.id }, gainDb: 0, enabled: true, preFader: false }],
    arrangements: projekt.arrangements.map((a) => (a.id === projekt.rootArrangementId ? { ...a, trackIds: [...a.trackIds, trackId] } : a)),
    globalSequencer: { ...seq, trackIds: [...seq.trackIds, trackId] }, extensions: { ...projekt.extensions, beatgeraete: { ...b, liste: [...b.liste, neu] } } }, muster, alsSpurnoten(noten, trackId, neueId), klangLaenge(projekt, muster));
  return klangFertig(p, { muster, aufgabe, nr, spuren: [trackId] });
}

/**
 * Ein anderer Klang auf demselben Gerät, mit neuen Noten in diesem Muster: wie `geraetPreset`, dazu Pegel und Raum der Aufgabe. Spur und
 * Platz bleiben, darum klingt es im Lauf ohne Unterbrechung.
 */
export function klangWechseln(projekt, { muster, aufgabe, nr, geraet, eintrag, katalog, noten, neueId }) {
  const v = VORSCHLAEGE[aufgabe][nr], art = katalog.geraetearten.find((a) => a.art === v.art), { rolle, klangart } = art.rollen[0], spur = geraet.rollen.find((r) => r.rolle === rolle).spur;
  const werte = Object.fromEntries(katalog.klangarten.find((k) => k.name === klangart).parameter.map((p) => [p.id, wertVon(katalog, art, eintrag.preset, rolle, p.id)])), db = klangPegel(v, eintrag, rolle);
  const ohne = ohneNoten(projekt, muster, [spur]), name = neuerSpurname(eintrag, projekt) ?? geraet.name;
  const liste = projekt.extensions.beatgeraete.liste.map((g) => (g.id !== geraet.id ? g : { ...g, name, preset: { ...g.preset, quelle: 'werk', kennung: v.kennung, geaendert: db !== (eintrag.preset?.pegelDb?.[rolle] ?? 0) } }));
  const p = mitNoten({ ...ohne, extensions: { ...ohne.extensions, beatgeraete: { ...ohne.extensions.beatgeraete, liste } },
    tracks: ohne.tracks.map((t) => (t.id !== spur ? t : { ...t, content: { ...t.content, instrument: { ...t.content.instrument, parameters: werte } }, channel: { ...t.channel, gainDb: db } })) }, muster, alsSpurnoten(noten, spur, neueId), 0);
  return klangFertig(p, { muster, aufgabe, nr, spuren: [spur] });
}

/** Steckt im Effektpaar des Stücks ein Echo? Dann ratterte ein Chor darin im Achtel; seinen Raum gibt ihm der Hall des Mixers. */
const istEcho = (projekt) => (projekt.extensions?.seqArbeitsplatz?.kanalzug?.seqFxTyp ?? 'echo') !== 'hall';

/** Ausweichen, Raum und Vermerk einer eben eingesetzten Spur: der letzte Schliff der Fassung aus `alsNeueSpur`. */
export function klangFertig(projekt, { muster, aufgabe, nr, spuren }) {
  const v = VORSCHLAEGE[aufgabe][nr], echo = istEcho(projekt), zug = { duckDb: v.duckDb, ...(echo && v.raum ? { raum: v.raum } : {}) };
  const p = { ...projekt, tracks: projekt.tracks.map((t) => (spuren.includes(t.id) ? { ...t, channel: { ...t.channel, effectSend: echo ? 0 : v.raum } } : t)) };
  return vermerken(hoerbar(mixAnwenden(p, { tat: 'seqMix', spuren: Object.fromEntries(spuren.map((id) => [id, zug])) }) ?? p, spuren), { muster, aufgabe, nr, spuren, neu: true });
}

/** Weicht im Stück noch niemand aus, löst es ab jetzt die Kick dieses Musters aus, mit `regler`. Hat es jemand eingestellt, bleibt es so. */
export function kickFuehrt(projekt, muster, regler) {
  const je = notenJeSpur(musterMit(projekt, muster)), kick = mixVon(projekt, 'global').duckQuelle ? null : [...aufgabenKarte(projekt)].find(([id, a]) => a === 'kick' && je.has(id))?.[0];
  return kick ? mixAnwenden(projekt, { tat: 'seqMix', duckQuelle: kick, regler }) ?? projekt : projekt;
}
