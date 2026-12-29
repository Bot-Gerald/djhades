// Ein ganzes Stück aus einem Muster.
import { clubKennung, clubWert } from './clubfilter-fahrt.js';
import { eigenerKlang, musterKlangSetzen } from './geraet-musterklang.js';
import { neueNote } from './geraet-noten.js';
import { eigenesTempo } from './muster-tempo.js';
import { umwandeln, wuerfel } from './noten-rechnen.js';
import { schlagTon } from './noten-schlag.js';
import { mitZufall, SICHER } from './noten-wurf.js';
import { FILTER, mitLinie } from './seq-ablauf-fahrt-modell.js';
import { TAKT, ablaufZeilen, gliedAusMuster, ketteTat, pauseSetzen, stueckTakte, tickVon } from './seq-ablauf-modell.js';
import { geraeteListe } from './seq-geraete-rack.js';
import { bpmVon, tore } from './seq-mixer-modell.js';
import { seqEingefroren, seqFreiePlaetze, seqMusterAnlegen, seqMusterVerdoppeln } from './seq-musterwerkzeuge.js';
import { seqBesitzer } from './seq-projekt.js';
import { seqTaktSpuren } from './seq-taktwahl.js';
import { seqAutomationKopieren, seqKlangSpuren } from './seq-varianten-modell.js';
import { aufbauLokal, baueAufbau, wirbelSchlaege, wirbelSpur } from './spielhilfe-aufbau.js';
import { DAUER_STUFEN, UEBERGANG_ROLLEN } from './spielhilfe-uebergang.js';
import { geltendeTonart, stufeSchieben, stufeVon, tonVonStufe } from './tonart.js';

const SCHLAG = TAKT / 4, ACHT = 8 * TAKT, PAUSE_TAKTE = 16;
/** Ein Muster ab dieser Länge ist schon ein ganzes Stück und bleibt es. */
const SCHON_STUECK = 64;
/** So viele klingen höchstens zugleich. */
const HOECHSTENS = 5;
/** So dicht muss Schlagwerk sein, damit es die Hats eine Weile ersetzt (Schläge je Takt). */
const DICHT = 3;

/** Ab so viel klingenden Takten führt eine Linie, darunter ist sie ein Zuruf; und so viele braucht eine Pause, sonst trägt sie der Bass. */
const FUEHRT_AB = 0.25, TRAEGT_AB = 0.75;

/**
 * Die Teile und je acht Takte ihre Besetzung: Kick, Bass, Hats, Clap, Schlagwerk, Melodie (`m`: als Frage, zwei Takte ja, zwei nein) und was
 * sich das Stück aufhebt, `X`: Chor oder Fläche. `luecke`: So lange setzt am Ende die Kick aus. `voll`: Fehlt eine Stimme, rückt nach, was das
 * Muster sonst noch hat.
 */
const form = (einstieg, aufbau, hoehepunkt) => Object.freeze([
  { name: 'Einstieg', bloecke: einstieg, gleiche: 2, luecke: 2 * SCHLAG },
  { name: 'Aufbau', bloecke: aufbau, gleiche: 2, luecke: TAKT, steigt: 4 * TAKT },
  { name: 'Höhepunkt', bloecke: hoehepunkt, gleiche: 4, luecke: TAKT, voll: true },
  { name: 'Pause' },
  { name: 'Höhepunkt', bloecke: ['KBHMC', 'KBHMC', 'KBXMC', 'KBXMC', 'KBHMC', 'KBHMC'], gleiche: 6, luecke: 2 * SCHLAG, voll: true, antwort: true },
  { name: 'Ausklang', bloecke: einstieg.toReversed(), gleiche: 2, allein: TAKT },
]);
/** Vier Wege durch dieselben fünf Minuten; jeder Wurf nimmt den nächsten. So klingt „Anders“ auch dort anders, wo für neue Töne kein Platz ist. */
const FORMEN = Object.freeze([
  // Die Hats zuerst; der Clap kehrt mit dem Höhepunkt zurück.
  form(['KB', 'KB', 'KBH', 'KBHC'], ['KBHm', 'KBHm', 'KBHM', 'KBHM'], ['KBHMC', 'KBHMC', 'KBSMC', 'KBSMC']),
  // Der Clap zuerst; mit dem Höhepunkt gehen die Hats auf.
  form(['KB', 'KB', 'KBC', 'KBCH'], ['KBCm', 'KBCm', 'KBCM', 'KBCM'], ['KBHMC', 'KBHMC', 'KBSMC', 'KBSMC']),
  // Lange warten lassen: Die Frage beginnt allein über Kick und Bass, und der erste Höhepunkt ist nur ein Vorgeschmack.
  form(['KB', 'KB', 'KBH', 'KBHC'], ['KBm', 'KBm', 'KBHm', 'KBHm', 'KBHM', 'KBHM'], ['KBHMC', 'KBHMC']),
  // Schnell da: ein kurzer Aufbau, dafür ein langer erster Höhepunkt.
  form(['KB', 'KB', 'KBC', 'KBCH'], ['KBCm', 'KBCM'], ['KBHMC', 'KBHMC', 'KBSMC', 'KBSMC', 'KBHMC', 'KBHMC']),
]);
/** Was am Ende eines Achterblocks kurz schweigt, damit man die Acht hört: wer und wie lange. */
const WENDUNGEN = Object.freeze([
  { wer: 'K', ticks: 2 * SCHLAG }, { wer: 'B', ticks: SCHLAG }, { wer: 'KBHCS', ticks: SCHLAG / 2 }, { wer: 'HS', ticks: TAKT },
]);
/** Die Filterfahrt der Pause. Eine Linie, von unten nach oben. Vor dem ersten Höhepunkt steigt sie nur halb so weit und halb so lang (240
   Hz). */
const FILTER_ZU = -0.6, FILTER_OBEN = 0.55, FILTER_HALB = 0.45;

const anfang = (n) => tickVon(n.start), dauer = (n) => tickVon(n.duration), zeit = (tick) => ({ tick: Math.round(tick), subTick: 0 });
const klemme = (x, a, b) => Math.min(b, Math.max(a, x));

// ── Was ein Muster spielt ──────────────────────────────────────────────────

/**
 * Je klingender Zeile des Ablaufs ihre Noten, ihre Spuren und ihr Gewicht (wie lang, wie laut). Die Aufgabe entscheidet allein dieses Muster:
 * Die langen Töne einer Pause machen aus einer Melodie noch keine Fläche. Was stumm geschaltet ist, zählt nicht.
 */
function inhalt(projekt, adresse, muster, merk) {
  const allein = { ...projekt, patterns: projekt.patterns.map((m) => (m === muster || !m.notes?.length ? m : { ...m, notes: [] })) }, offen = tore(projekt, adresse), { laut } = merk;
  merk.offen ??= new Set([...offen].flatMap(([id, an]) => (an ? [id] : [])));
  const pegel = laut.get(muster.id) ?? new Map(projekt.tracks.map((t) => [t.id, 10 ** ((t.channel?.gainDb ?? 0) / 20)])), ende = tickVon(muster.length);
  if (!laut.has(muster.id)) {
    for (const g of Object.values(eigenerKlang(projekt, muster.id)?.geraete ?? {})) for (const [id, s] of Object.entries(g?.spuren ?? {})) if (Number.isFinite(s.pegelDb)) pegel.set(id, 10 ** (s.pegelDb / 20));
    laut.set(muster.id, pegel);
  }
  return ablaufZeilen(allein, adresse).flatMap((zeile) => {
    const da = new Set(zeile.ids.filter((id) => offen.get(id) !== false || merk.offen.has(id))), noten = muster.notes.filter((n) => da.has(n.trackId) && anfang(n) < ende);
    if (!noten.length) return [];
    const gewicht = noten.reduce((s, n) => s + Math.min(dauer(n), ende - anfang(n)) * n.velocity * (pegel.get(n.trackId) ?? 1), 0);
    return [{ rolle: zeile.rolle, trommel: zeile.trommel, geraet: zeile.id, name: zeile.name, ids: [...new Set(noten.map((n) => n.trackId))], noten, gewicht, hoehe: noten.reduce((s, n) => s + n.pitch, 0) / noten.length, karte: taktkarte(noten, ende / TAKT) }];
  });
}
const teilt = (a, b) => !!a && !!b && a.ids.some((id) => b.ids.includes(id));
/** Je Takt des Musters, ob dort etwas von diesen Noten klingt. */
function taktkarte(noten, lang) {
  const da = new Uint8Array(Math.ceil(lang));
  for (const n of noten) for (let k = Math.floor(anfang(n) / TAKT); k < da.length && k * TAKT < anfang(n) + dauer(n); k++) da[k] = 1;
  return da;
}
/** In welchem Anteil der Takte `[0, takte)` klingt etwas von diesen Noten? */
const deckung = (noten, takte) => taktkarte(noten, takte).reduce((s, x) => s + x, 0) / Math.max(1, Math.floor(takte));
/** Tragen diese Noten eine Pause? Ein Takt Luft gehört zu einer Melodie; zwei am Stück oder mehr als ein Viertel im Ganzen sind ein Loch. Ist das Muster
 * kürzer (`lang`), beginnt es von vorn. */
function traegt(noten, takte, lang = takte) {
  const da = taktkarte(noten, lang), zahl = Math.max(1, Math.floor(takte));
  let leer = 0, reihe = 0;
  for (let k = 0; k < zahl; k++) { if (da[k % da.length]) { reihe = 0; continue; } leer++; if (++reihe > 1) return false; }
  return leer <= (1 - TRAEGT_AB) * zahl;
}

/** Wer im Stück welche Aufgabe hat. `melodie`: die Spuren, die führen sollen, die erste, die eine Linie ist (in der Antwort die des Themas). */
function stimmen(projekt, adresse, hat, takte, melodie) {
  const je = (rolle) => hat.filter((x) => x.rolle === rolle).sort((a, b) => b.gewicht - a.gewicht), eine = (rolle) => je(rolle)[0] ?? null;
  const spuren = seqBesitzer(projekt, adresse).spuren.map((s) => ({ id: s.id, name: s.name ?? '', spur: s })), noten = hat.flatMap((x) => x.noten);
  const tief = new Set(seqTaktSpuren(spuren, 'bass', noten, geraeteListe(projekt, adresse)).map((s) => s.id));
  const baesse = je('bass'), B = hat.filter((x) => x.rolle !== 'kick' && x.ids.some((id) => tief.has(id))).sort((a, b) => b.gewicht - a.gewicht)[0] ?? baesse.toSorted((a, b) => a.hoehe - b.hoehe)[0] ?? null;
  // Eine Säurelinie liegt oft so tief wie ein Bass. Führt sonst nichts, führt sie; ein Zuruf alle acht Takte führt nicht, wenn ein Chor da ist.
  const linien = [...je('melodie'), ...baesse].filter((x) => x !== B), fuehrt = (x) => deckung(x.noten, takte) >= FUEHRT_AB;
  const M = melodie.flatMap((id) => linien.filter((x) => x.ids.includes(id)))[0] ?? linien.find(fuehrt) ?? eine('chor') ?? linien[0] ?? eine('flaeche');
  const klangflaechen = [...je('chor'), ...je('flaeche')].filter((x) => x !== M && x !== B), S = eine('schlagwerk');
  return { K: eine('kick'), B, H: eine('hats'), C: eine('clap'), S, M, X: klangflaechen[0] ?? null, klangflaechen: klangflaechen.slice(0, 2), dicht: !!S && S.noten.length / takte >= DICHT,
    // Was sonst noch führen könnte: Damit singt der zweite Höhepunkt andere Töne, ohne dass eine Note dazukommt.
    weitere: linien.filter((x) => x !== M && fuehrt(x)).slice(0, 2) };
}

// ── Plätze und Kopien ──────────────────────────────────────────────────────

/** Ein Wert als Text: Felder nach Namen, ohne Kennungen und ohne Leeres. Die Engine schreibt sie in anderer Ordnung zurück und lässt Leeres weg. */
function wertText(w) {
  if (w === null || typeof w !== 'object') return String(w);
  if (Array.isArray(w)) return `[${w.map(wertText).join()}]`;
  return `{${Object.keys(w).sort().flatMap((k) => { const t = k === 'id' || w[k] == null ? '' : wertText(w[k]); return t && t !== '{}' && t !== '[]' ? [`${k}:${t}`] : []; }).join()}}`;
}
function streu(text) {
  let h = 0x811C9DC5;
  for (let i = 0; i < text.length; i++) h = Math.imul(h ^ text.charCodeAt(i), 0x01000193);
  return h >>> 0;
}
/** Der Fingerabdruck eines Musters über alles, was jemand an ihm ändern kann: Töne, Fahrten, seinen eigenen Klang, eigenes Tempo, Schwung, Länge, Namen und Sterne.
 * Die Reihenfolge der Noten und Fahrten zählt nicht. */
function pruefsumme(projekt, muster) {
  const fahrten = new Set(muster.automationIds ?? []), { name, length, groove } = muster, sterne = projekt.extensions?.variantRatings?.[muster.id] || null;
  return [{ name, length, groove, sterne, klang: eigenerKlang(projekt, muster.id), tempo: eigenesTempo(muster) }, ...(muster.notes ?? []), ...(projekt.automation ?? []).filter((b) => fahrten.has(b.id))]
    .reduce((summe, teil) => (summe + streu(wertText(teil))) >>> 0, 0);
}
/** Was frühere Bauten hingelegt haben, je Muster `{ aus, art, heil }`. */
function kopienVon(projekt, adresse) {
  const vermerkt = projekt.extensions?.stueckBau ?? {};
  return new Map(seqBesitzer(projekt, adresse).muster.filter((m) => vermerkt[m.id]).map((m) => [m.id, { ...vermerkt[m.id], heil: vermerkt[m.id].pruef === pruefsumme(projekt, m) }]));
}
/** Ist dieses Muster eine Pause oder Antwort zum Thema, an der jemand weitergearbeitet
   hat? */
const seine = (kopien, m, thema, art) => { const k = kopien.get(m.id); return !!k && !k.heil && k.aus === thema.id && k.art === art && m.notes?.length > 0; };

/** Plätze für neue Töne: zuerst die eigenen Kopien, dann die freien. */
function plaetze(projekt, adresse, platz, kopien) {
  const schutz = projekt.extensions?.favoriteProtection;
  if (adresse !== 'global' || schutz?.project || seqEingefroren(projekt)) return [];
  const eigene = seqBesitzer(projekt, adresse).muster.flatMap((m, i) => (i !== platz && kopien.get(m.id)?.heil && !schutz?.patternIds?.includes(m.id) ? [i] : []));
  return [...eigene, ...seqFreiePlaetze(projekt, adresse, platz).filter((i) => !eigene.includes(i))];
}

/** Neue Kennungen, in diesem Stand noch nicht vergeben. */
function kennungen(projekt, saat) {
  const da = new Set(), nimm = (x) => { if (String(x.id).startsWith('stueck:')) da.add(x.id); };
  for (const m of projekt.patterns) for (const n of m.notes ?? []) nimm(n);
  for (const b of projekt.automation ?? []) { nimm(b); for (const q of b.points ?? []) nimm(q); }
  let zaehler = 0;
  return () => { let id; do id = `stueck:${saat}:${++zaehler}`; while (da.has(id)); return id; };
}

/**
 * Eine vollständige Kopie wie `seqMusterKopieren`, doch neu wird nur, was sie anfasst: Das Dokument trägt schnell drei Megabyte, und auf
 * einen Druck soll das Bild sofort dastehen. `takte`: So lang wird sie, wiederholt oder gekürzt.
 */
function kopiere(projekt, adresse, von, nr, name, kennung, takte) {
  const p = { ...(seqBesitzer(projekt, adresse).muster[nr] ? projekt : seqMusterAnlegen(projekt, adresse, nr, von)) }, { muster } = seqBesitzer(p, adresse), quelle = muster[von];
  const ziel = { ...muster[nr], name: name.slice(0, 80), length: { ...quelle.length }, groove: structuredClone(quelle.groove), notes: quelle.notes.map((n) => ({ ...n, id: kennung() })) };
  // Auch ihr Tempo: Der Ablauf, in dem sie steht, spielt in einem.
  if (eigenesTempo(quelle) === null) delete ziel.tempoBpm; else ziel.tempoBpm = quelle.tempoBpm;
  Object.assign(p, { patterns: p.patterns.map((m) => (m.id === ziel.id ? ziel : m)), automation: [...(p.automation ?? [])], extensions: { ...p.extensions } });
  seqAutomationKopieren(p, quelle, ziel, new Map([[quelle.id, ziel.id]]), kennung);
  p.extensions.patternSounds = { ...p.extensions.patternSounds, [ziel.id]: seqKlangSpuren(p, adresse, quelle).map((t) => t.id) };
  musterKlangSetzen(p, ziel.id, eigenerKlang(p, quelle.id));
  if (p.extensions.variantRatings) { const { [ziel.id]: _weg, ...andere } = p.extensions.variantRatings; p.extensions.variantRatings = andere; }
  while (tickVon(ziel.length) < PAUSE_TAKTE * TAKT) seqMusterVerdoppeln(p, adresse, nr, kennung);
  if (takte && tickVon(ziel.length) > takte * TAKT) {
    const ende = takte * TAKT;
    ziel.length = zeit(ende);
    ziel.notes = ziel.notes.filter((n) => anfang(n) < ende).map((n) => (anfang(n) + dauer(n) > ende ? { ...n, duration: zeit(ende - anfang(n)) } : n));
  }
  return [p, ziel];
}

// ── Die Pause ──────────────────────────────────────────────────────────────

const einsaetze = (noten) => new Set(noten.map((n) => Math.round(anfang(n) / 30))).size;
/** Liegen auf dieser Zeile Akkorde? */
const haelt = (x) => ['chor', 'flaeche'].includes(x.rolle) && x.noten.length >= 1.5 * einsaetze(x.noten);

/**
 * Gehaltene Akkorde im halben Tempo: Je zwei Takte liegen die Töne, mit denen ein Takt des Musters einsetzt, höchstens vier. Derselbe
 * Akkord liegt weiter statt neu anzusetzen, bis zu vier Takte.
 */
function halte(noten, laenge, kennung) {
  const aus = [];
  let liegt = null;
  for (let t = 0; t < laenge; t += 2 * TAKT) {
    const ab = t / 2, hier = noten.filter((n) => anfang(n) >= ab && anfang(n) < ab + TAKT), erster = Math.min(...hier.map(anfang));
    const griff = hier.length ? hier.filter((n) => anfang(n) <= erster + SCHLAG / 8) : noten.filter((n) => anfang(n) < ab && anfang(n) + dauer(n) > ab + TAKT / 2);
    const hoehen = [...new Set(griff.map((n) => n.pitch))].sort((a, b) => a - b), toene = hoehen.length > 4 ? [hoehen[0], ...hoehen.slice(-3)] : hoehen;
    if (!toene.length) { liegt = null; continue; }
    if (liegt?.toene.join() === toene.join() && t - liegt.ab < 4 * TAKT) { for (const n of liegt.noten) n.duration = zeit(t + 2 * TAKT - liegt.ab); continue; }
    const staerke = Math.round(griff.reduce((s, n) => s + n.velocity, 0) / griff.length);
    liegt = { ab: t, toene, noten: toene.map((ton) => {
      const { flam: _f, ratchetShape: _r, ...vorbild } = griff.find((n) => n.pitch === ton);
      return { ...mitZufall(vorbild, { chance: SICHER, runde: null }), id: kennung(), start: zeit(t), duration: zeit(2 * TAKT), velocity: staerke, ratchet: 1, originalStart: null };
    }) };
    aus.push(...liegt.noten);
  }
  return aus;
}
/** Eine Linie im halben Tempo: Die erste Hälfte füllt den Bereich. */
function halb(noten, laenge) {
  const { weg = [], setzen = [] } = umwandeln('halb', noten, { von: 0, bis: laenge }), fort = new Set(weg);
  return setzen.filter((n) => !fort.has(n.id));
}

/** Der Bass zu den halb so schnellen Akkorden: jeder Takt zweimal, im eigenen Rhythmus. Was länger liegt als einen Takt, liegt doppelt so lang. */
const zweimal = (noten, laenge, kennung) => [...halb(noten.filter((n) => dauer(n) > TAKT), laenge),
  ...noten.filter((n) => anfang(n) < laenge / 2 && dauer(n) <= TAKT).flatMap((n) => [0, TAKT].map((um) => ({ ...n, id: kennung(), start: zeit(anfang(n) + Math.floor(anfang(n) / TAKT) * TAKT + um) })))];

/** Wer in der Pause bleibt: Melodie, Chor und Fläche. Gibt es nichts davon, der Bass, sonst was da ist. */
const bleibt = (s) => { const l = [s.M, ...s.klangflaechen].filter(Boolean); return l.length ? l : [s.B ?? s.H ?? s.S].filter(Boolean); };

/**
 * Die Pause als eigenes Muster: Kick, Bass und Becken gehen. Melodie, Chor und Fläche bleiben, alles im halben Tempo, so passen Töne und
 * Akkorde weiter zusammen. Im Anlauf kommt die Kick wieder, der Wirbel wird enger, das Rauschen steigt, einen Schlag lang ist es still.
 */
function pauseBauen(p, adresse, muster, takteThema, katalog, melodie, kennung, merk) {
  const hat = inhalt(p, adresse, muster, merk), s = stimmen(p, adresse, hat, takteThema, melodie), laenge = tickVon(muster.length), ab = laenge - ACHT, leise = bleibt(s);
  const noten = leise.flatMap((x) => (x === s.B || x.trommel ? zweimal(x.noten, laenge, kennung) : haelt(x) ? halte(x.noten, laenge, kennung) : halb(x.noten, laenge)));
  const mitBass = !!s.B && (leise.includes(s.B) || !traegt(noten, ab / TAKT));
  if (mitBass && !leise.includes(s.B)) noten.push(...zweimal(s.B.noten, laenge, kennung).filter((n) => anfang(n) < ab));
  noten.push(...(s.K?.noten ?? []).filter((n) => anfang(n) >= ab));
  muster.notes = noten;
  const zutaten = { kick: { an: true }, bass: { an: false }, wirbel: { an: true }, anlauf: { an: true }, stille: { an: true } };
  // Gewirbelt wird auf dem Clap, den man aus dem Thema kennt.
  const oft = (x) => x?.ids.toSorted((a, b) => x.noten.filter((n) => n.trackId === b).length - x.noten.filter((n) => n.trackId === a).length)[0] ?? null;
  const plan = baueAufbau({ projekt: p, musterId: muster.id, noten, katalog, spurId: oft(s.C), von: ab, bis: laenge, bpm: bpmVon(p, adresse, muster.id), zutaten, kennung });
  // Trägt das Stück einen Klang je Muster, gilt die Dauer des Anlaufs nur hier. Sonst dauerte jeder andere Anlauf im Stück danach ebenso
  // lang: Dann behält das Gerät seine Dauer, und der Anlauf beginnt so spät, dass sein Gipfel auf der Eins liegt.
  if (plan.werte && plan.anlauf.mitMuster) {
    const klang = p.tracks.find((t) => t.id === plan.anlauf.spuren.riser)?.content?.instrument?.parameters ?? {}, takte = DAUER_STUFEN[klang['styx.timeBars'] ?? 0] || (klang['styx.timeSeconds'] ?? 1) * bpmVon(p, adresse, muster.id) / 240;
    plan.werte = null;
    plan.noten.setzen = plan.noten.setzen.map((n) => (n.trackId === plan.anlauf.spuren.riser && takte < 8 ? { ...n, start: zeit(laenge - takte * TAKT), duration: zeit(takte * TAKT) } : n));
  }
  const fertig = aufbauLokal({ ...plan, drueben: [], fahrt: null })(p), einschlag = plan.anlauf.spuren.impact, r = UEBERGANG_ROLLEN.impact;
  if (!einschlag) return fertig;
  const schlag = neueNote({ id: kennung(), trackId: einschlag, startTick: laenge - 1, dauerTicks: 1, pitch: r.ton, velocity: 112, mode: r.modus });
  return { ...fertig, patterns: fertig.patterns.map((m) => (m.id === muster.id ? { ...m, notes: [...m.notes, schlag] } : m)) };
}

/** Dieselbe Pause, wenn kein Platz für ein Muster frei ist: Es schweigt, wer gehen soll, und die Filterfahrt macht den Rest. */
function pauseSchweigen(glied, hat, s) {
  const ende = glied.takte * glied.mal * TAKT, ab = anlaufAb(ende), leise = new Set(bleibt(s));
  const mitBass = !!s.B && (leise.has(s.B) || !traegt([...leise].flatMap((x) => x.noten), ab / TAKT, glied.takte));
  let pausen = glied.pausen;
  const still = (x, von, bis) => { pausen = pauseSetzen(pausen, x.ids, von, bis, true); };
  for (const x of hat) {
    if (x.rolle === 'uebergang') continue;
    if (x === s.K || x === s.C) still(x, 0, ab); else if (!leise.has(x) && !(x === s.B && mitBass)) still(x, 0, ende);
    if (x === s.K) still(x, ende - TAKT, ende);
    // Füllt der Bass nur die Lücken der Melodie, geht er mit dem Anlauf und kommt mit der Eins. Trägt er die Pause allein, rollt er bis zur Stille:
    // Ein ganzer leerer Takt klänge nach Abbruch.
    else if (x === s.B && mitBass && !leise.has(x)) still(x, ab, ende);
    still(x, ende - SCHLAG, ende);
  }
  return { ...glied, pausen };
}
/** Wo in der Pause der Anlauf beginnt: acht Takte vor ihrem Ende, in einer langen sechzehn. */
const anlaufAb = (ende) => ende - (ende > 3 * ACHT ? 2 * ACHT : ACHT);
/** Die Filterfahrt über die Pause; durch die Mitte geht sie, wo der Anlauf beginnt. `teil`: Ist er ein eigener Teil, fährt jeder seine Hälfte.
 * Was von selbst hält, braucht keinen Punkt: vor dem ersten gilt sein Wert, hinter dem letzten der des letzten. */
function pauseFahren(glied, teil = null) {
  const ende = Math.round(glied.takte * glied.mal * TAKT), anlauf = { pause: ende, anlauf: 0 }[teil] ?? anlaufAb(ende), punkt = (t, w) => ({ t, w, kurve: 'linear' });
  return mitLinie(glied, [...(anlauf > 0 ? [punkt(0, FILTER_ZU)] : []), punkt(anlauf, 0), ...(anlauf < ende ? [punkt(ende - SCHLAG, FILTER_OBEN)] : [])]);
}

/** Fährt dieses Muster den Clubfilter selbst? Dann bleibt es dabei, und das Stück legt keine Linie darüber. */
const faehrtSelbst = (projekt, muster) => (projekt.automation ?? []).some((b) => b.parameter === FILTER && b.enabled !== false && b.points?.length > 0 && !!muster.automationIds?.includes(b.id));

/**
 * Gibt es zu diesem Muster schon eine Pause: dieselbe Stimme, fast ohne Kick? Und einen Anlauf: dieselbe Stimme ohne Bass, und der Clap
 * wirbelt? Eine gebaute, an der jemand weitergearbeitet hat, geht vor; sie trägt ihren Anlauf in sich.
 */
function eigenePause(projekt, adresse, thema, s, takte, kopien, merk) {
  const { muster } = seqBesitzer(projekt, adresse), meine = muster.findIndex((m) => seine(kopien, m, thema, 'pause'));
  if (meine >= 0) return [[meine, Math.max(1, Math.round(PAUSE_TAKTE * TAKT / tickVon(muster[meine].length))), null]];
  if (!s.K || !s.M) return null;
  const dichte = (x, t) => (x ? x.noten.length / t : 0), pausen = [], anlaeufe = [];
  muster.forEach((m, platz) => {
    const lang = tickVon(m.length) / TAKT;
    if (m === thema || !m.notes?.length || lang > PAUSE_TAKTE || PAUSE_TAKTE % lang || kopien.get(m.id)?.heil) return;
    const hat = inhalt(projekt, adresse, m, merk), t = stimmen(projekt, adresse, hat, lang, s.M.ids), bass = hat.some((x) => teilt(x, s.B)), wirbelt = !bass && dichte(t.C, lang) >= 3 * Math.max(1, dichte(s.C, takte));
    if (!hat.some((x) => teilt(x, s.M))) return;
    if (wirbelt && lang <= 8) anlaeufe.push([platz, Math.max(1, 4 / lang), lang]);
    else if (dichte(t.K, lang) < 0.25 * dichte(s.K, takte)) pausen.push([platz, lang, hat.filter((x) => [s.M, ...s.klangflaechen].some((y) => teilt(x, y))).length]);
  });
  if (!pausen.length) return null;
  const [platz, lang] = pausen.sort((a, b) => b[2] - a[2])[0], anlauf = anlaeufe.find(([, mal, l]) => (PAUSE_TAKTE - mal * l) % lang === 0 && mal * l < PAUSE_TAKTE);
  return [[platz, (PAUSE_TAKTE - (anlauf ? anlauf[1] * anlauf[2] : 0)) / lang, anlauf ? 'pause' : null], ...(anlauf ? [[anlauf[0], anlauf[1], 'anlauf']] : [])];
}

/** Eine eigene Pause bleibt, wie sie ist; nur mehr als fünf klingen auch hier nicht zugleich, und vor der Eins ist es einen Schlag lang still. */
function stilleAmEnde(glied, hat, letzter) {
  const ende = glied.takte * glied.mal * TAKT, zuViel = hat.filter((x) => x.rolle !== 'uebergang').sort((a, b) => b.gewicht - a.gewicht).slice(HOECHSTENS);
  let pausen = glied.pausen;
  for (const x of zuViel) pausen = pauseSetzen(pausen, x.ids, 0, ende, true);
  if (letzter) for (const x of hat) if (x.rolle !== 'uebergang') pausen = pauseSetzen(pausen, x.ids, ende - SCHLAG, ende, true);
  return { ...glied, pausen };
}

// ── Die Antwort ────────────────────────────────────────────────────────────

/** Die Melodie bekommt einen anderen Schluss: In ihren letzten vier Takten steigt sie zwei Stufen, dann eine, und kommt heim (`steigen`), oder sie geht
 * jeden Weg in die andere Richtung (`spiegel`). Der letzte Ton ruht auf Grundton oder Quinte. */
function andererSchluss(noten, laenge, tonart, art) {
  let ab = laenge - 4 * TAKT;
  while (ab > laenge / 2 && !noten.some((n) => anfang(n) >= ab && anfang(n) < ab + 4 * TAKT)) ab -= 4 * TAKT;
  const teil = noten.filter((n) => anfang(n) >= ab && anfang(n) < ab + 4 * TAKT).sort((a, b) => anfang(a) - anfang(b));
  if (!teil.length) return [];
  const hoehen = noten.map((n) => n.pitch), tief = Math.min(...hoehen) - 5, hoch = Math.max(...hoehen) + (tonart ? 7 : 12), takt = (n) => Math.floor((anfang(n) - ab) / TAKT);
  const passe = (ton) => { let t = ton; while (t > hoch) t -= 12; while (t < tief) t += 12; return klemme(t, 0, 127); };
  const mitte = tonart ? stufeVon(tonart, teil[0].pitch).stufe : 0;
  const weg = !tonart ? (n) => n.pitch + (takt(n) < 2 ? 12 : 0)
    : art === 'spiegel' ? (n) => tonVonStufe(tonart, 2 * mitte - stufeVon(tonart, n.pitch).stufe) : (n) => stufeSchieben(tonart, n.pitch, [2, 2, 1, 0][takt(n)]);
  const neu = teil.map((n) => ({ ...n, pitch: passe(weg(n)) })), letzter = neu.at(-1);
  if (tonart && neu.filter((n) => anfang(n) === anfang(letzter)).length === 1) {
    const heim = [tonart.grundton, tonart.grundton + 7].flatMap((k) => [k % 12, k % 12 + 12].map((x) => x + 12 * Math.floor((letzter.pitch - 6) / 12)));
    letzter.pitch = passe(heim.reduce((best, t) => (Math.abs(t - letzter.pitch) < Math.abs(best - letzter.pitch) ? t : best)));
  }
  return neu;
}

/** Wie sehr sich diese Töne an dem reiben, was unter ihnen liegt: der Anteil ihrer Zeit in kleiner Sekunde, großer Septime oder Tritonus. */
function reibung(noten, darunter) {
  let hart = 0, ganz = 0;
  for (const n of noten) for (const u of darunter) {
    const zugleich = Math.min(anfang(n) + dauer(n), anfang(u) + dauer(u)) - Math.max(anfang(n), anfang(u));
    if (zugleich > 0) { ganz += zugleich; if ([1, 6, 11].includes(((n.pitch - u.pitch) % 12 + 12) % 12)) hart += zugleich; }
  }
  return ganz ? hart / ganz : 0;
}
/** Die Schlüsse, die es für dieses Thema gibt, der weichste zuerst. */
function schluesse(s, laenge, tonart) {
  if (!s.M || !tonart) return ['steigen'];
  const darunter = [s.B, ...s.klangflaechen].filter(Boolean).flatMap((x) => x.noten), je = (art) => reibung(andererSchluss(s.M.noten, laenge, tonart, art), darunter);
  return je('spiegel') < je('steigen') - 0.05 ? ['spiegel', 'steigen'] : ['steigen', 'spiegel'];
}

/** Der zweite Höhepunkt aus dem Thema: erst wie bekannt, vor der Mitte ein kurzer Wirbel, dann der andere Schluss, und der Bass läuft auf die
 * Eins zu. */
function antwortBauen(p, adresse, muster, takteThema, art, melodie, kennung, merk) {
  const hat = inhalt(p, adresse, muster, merk), s = stimmen(p, adresse, hat, takteThema, melodie), laenge = tickVon(muster.length), tonart = geltendeTonart(p), neu = new Map();
  if (s.M) for (const n of andererSchluss(s.M.noten, laenge, tonart, art)) neu.set(n.id, n);
  if (s.B && tonart) for (const n of s.B.noten) {
    const um = { 2: -1, 3: 1 }[Math.floor((anfang(n) - (laenge - TAKT)) / SCHLAG)], ton = um ? stufeSchieben(tonart, n.pitch, um) : n.pitch;
    if (ton !== n.pitch && ton >= 24) neu.set(n.id, { ...n, pitch: ton });
  }
  let noten = muster.notes.map((n) => neu.get(n.id) ?? n);
  const spuren = seqBesitzer(p, adresse).spuren.map((t) => ({ id: t.id, name: t.name ?? '', spur: t, noteMode: t.content?.instrument?.noteMode }));
  const trommel = s.C ? wirbelSpur(spuren, geraeteListe(p, adresse), noten) : null, bis = laenge / 2, von = bis - 2 * SCHLAG;
  if (trommel) {
    const da = noten.filter((n) => n.trackId === trommel.id), ton = schlagTon(trommel.spur, da), mode = da[0]?.mode ?? trommel.noteMode ?? 'oneShot';
    noten = [...noten.filter((n) => n.trackId !== trommel.id || anfang(n) < von || anfang(n) >= bis),
      ...wirbelSchlaege({ von, bis, kante: bis, dichte: 3 }).schlaege.map((x) => neueNote({ id: kennung(), trackId: trommel.id, startTick: x.t, dauerTicks: x.dauer, pitch: ton, velocity: x.staerke, mode }))];
  }
  muster.notes = noten;
}

/**
 * Muster, die jemand selbst zu diesem gebaut hat: dieselbe Kick, derselbe Bass, dieselbe Stimme, aber andere Töne. Vorn steht, wessen
 * Schlagzeug und Bass dem Thema am nächsten kommen, und noch davor eine gebaute Antwort, an der jemand weitergearbeitet hat. Höchstens drei.
 */
function verwandte(projekt, adresse, thema, s, takte, kopien, merk) {
  const { muster } = seqBesitzer(projekt, adresse), meine = muster.flatMap((m, platz) => (seine(kopien, m, thema, 'antwort') && tickVon(m.length) < SCHON_STUECK * TAKT ? [platz] : []));
  if (!s.K || !s.B || !s.M) return meine;
  const melodie = (x) => x.noten.map((n) => `${anfang(n)}|${n.pitch}`).sort().join(), eigene = melodie(s.M), dichte = (x, t) => (x ? x.noten.length / t : 0);
  return [...meine, ...muster.flatMap((m, platz) => {
    const lang = tickVon(m.length) / TAKT;
    if (m === thema || !m.notes?.length || !(lang < SCHON_STUECK) || kopien.get(m.id)?.heil || meine.includes(platz)) return [];
    const hat = inhalt(projekt, adresse, m, merk), t = stimmen(projekt, adresse, hat, lang, s.M.ids), kicks = dichte(t.K, lang) / dichte(s.K, takte);
    if (!teilt(t.K, s.K) || !teilt(t.B, s.B) || !teilt(t.M, s.M) || kicks < 0.7 || kicks > 1.45 || melodie(t.M) === eigene) return [];
    return [{ platz, abstand: ['C', 'H', 'B'].reduce((summe, b) => summe + Math.abs(Math.log2((dichte(t[b], lang) + 0.5) / (dichte(s[b], takte) + 0.5))), 0) }];
  }).sort((a, b) => a.abstand - b.abstand).map((x) => x.platz)].slice(0, 3);
}

// ── Die Besetzung ──────────────────────────────────────────────────────────

/** Wer in jedem Achterblock eines Teils spielt. `davor`: wer im Block davor spielte; zu ihm kommt höchstens einer dazu. */
function besetzen(teil, s, davor) {
  const ersatz = { H: s.S, C: s.S, S: s.dicht ? s.S : s.H, X: s.H }, bloecke = [];
  let gleiche = 0;
  for (const wunsch of teil.bloecke) {
    const liste = [], nimm = (x) => { if (x && !liste.includes(x)) liste.push(x); };
    for (const b of wunsch) nimm(b === 'S' ? ersatz.S : s[b.toUpperCase()] ?? ersatz[b]);
    if (teil.voll) for (const x of [s.S, s.X]) if (liste.length < wunsch.length) nimm(x);
    let neu = 0;
    const wer = davor ? liste.filter((x) => davor.some((y) => teilt(x, y)) || neu++ < 1) : liste, frage = wunsch.includes('m') && !!s.M;
    gleiche = davor?.length === wer.length && !neu && bloecke.at(-1)?.frage === frage ? gleiche + 1 : 1;
    davor = wer;
    if (gleiche <= teil.gleiche) bloecke.push({ wer, frage });
  }
  return bloecke;
}

/** Die Teile einer Form mit ihrer Besetzung, ohne die, die nichts dazubringen: Aus Kick und Bass allein wird kein Aufbau. `antwort`: wer im zweiten
 * Höhepunkt was tut. Aus einer Kick allein wird keine Pause (`pausiert`), dort wäre es nur still. */
function teileVon(form, s, antwort, pausiert) {
  const aus = [];
  let davor = null;
  for (const teil of form) {
    if (!teil.bloecke) { if (pausiert) { aus.push({ teil, plan: null }); davor = null; } continue; }
    const plan = besetzen(teil, teil.antwort ? antwort : s, davor);
    if (davor && !teil.allein && plan.every(({ wer, frage }) => !frage && wer.every((x) => davor.some((y) => teilt(x, y))))) continue;
    aus.push({ teil, plan });
    davor = plan.at(-1).wer;
  }
  return aus;
}
/** Die Formen, die aus diesen Stimmen wirklich etwas anderes machen. Ein Muster über sechzehn Takte geht in den kurzen Teilen der letzten beiden nicht auf. */
function formenVon(s, pausiert, takte) {
  const da = new Set();
  return FORMEN.slice(0, takte > PAUSE_TAKTE ? 2 : FORMEN.length).filter((f) => {
    const bild = teileVon(f, s, s, pausiert).map(({ teil, plan }) => `${teil.name}:${plan?.map(({ wer, frage }) => `${wer.map((x) => x.geraet)}${frage}`).join('|')}`).join('/');
    return !da.has(bild) && !!da.add(bild);
  });
}
/** Welchen von `a` und welchen von `b` der Wurf `i` (ab 0) nimmt: alle Paare einmal, möglichst beides zugleich anders als davor, dann von vorn. */
function paar(i, a, b) {
  let kreis = a; while (kreis % b) kreis += a;
  const j = i % (a * b);
  return [j % a, (j + Math.floor(j / kreis)) % b];
}

/**
 * Dieselbe Besetzung nach Gehör. Manche Muster bauen in sich selbst auf: Die Hats setzen erst in der zweiten Hälfte ein, oder acht Takte lang
 * schweigt die Kick. Neu ist darum, wen man im Stück noch nicht gehört hat; davon kommt in einem Block höchstens einer, der nächste wartet.
 */
function nachGehoer(wer, hat, takte, klingt, gehoert) {
  const kennt = (x) => x.ids.some((id) => gehoert.has(id)), hier = (x) => takte.some((t) => klingt(x, t)), beginn = !gehoert.size, fuellt = new Set();
  let neu = 0, liste = wer.filter((x) => beginn || kennt(x) || !hier(x) || neu++ < 1);
  for (let runde = 0; runde < 2 && liste.filter(hier).length < HOECHSTENS; runde++) {
    const leer = takte.filter((t) => !liste.some((x) => klingt(x, t))), hilft = (x) => leer.filter((t) => klingt(x, t)).length;
    const bester = leer.length ? hat.filter((x) => x.rolle !== 'uebergang' && !liste.includes(x) && hilft(x)).sort((a, b) => hilft(b) - hilft(a) || b.gewicht - a.gewicht)[0] : null;
    if (!bester) break;
    fuellt.add(bester);
    if (!beginn && !kennt(bester)) liste = liste.filter((x) => kennt(x) || !hier(x) || fuellt.has(x));
    liste.push(bester);
  }
  for (const x of liste) if (hier(x)) for (const id of x.ids) gehoert.add(id);
  return liste;
}

/**
 * Ein Teil aus einem Muster: Wer in einem Block nicht dran ist, schweigt dort, und am Ende jedes Blocks setzt etwas kurz aus. Geht das Muster
 * nicht in den Blöcken auf, teilen sie sich seine Durchgänge. `gehoert`: wen man im Stück schon kennt.
 */
function teilLegen(glied, teil, hat, s, plan, zufall, gebaut, gehoert, grund) {
  const takte = glied.takte * glied.mal, zahl = takte % 8 === 0 ? takte / 8 : plan.length, bloecke = Array.from({ length: zahl }, (_, k) => plan[Math.floor(k * plan.length / zahl)]);
  const linie = (k) => (k === zahl ? takte : Math.round(takte * k / zahl)) * TAKT;
  let pausen = glied.pausen, letzte = null;
  const still = (liste, von, bis) => { for (const x of liste) if (x) pausen = pauseSetzen(pausen, x.ids, von, bis, true); };
  // Eine Frage beginnt vorn und lässt dann Platz. Nur wer in den ersten zwei von je vier Takten kaum etwas zu sagen hat, fragt hinten.
  const vorn = (n) => Math.floor(anfang(n) / TAKT) % 4 < 2, hintenMehr = !!s.M && s.M.noten.filter(vorn).length * 3 < s.M.noten.length;
  // Geht das Muster nicht in Takten auf, wandert seine Taktkarte gegen die des Teils: Dann gilt, dass jeder überall klingt.
  const klingt = Number.isInteger(glied.takte) ? (x, t) => x.karte[t % x.karte.length] === 1 : () => true;
  bloecke.forEach(({ wer: dran, frage }, k) => {
    const von = linie(k), bis = linie(k + 1), hier = Array.from({ length: Math.ceil(bis / TAKT) - Math.floor(von / TAKT) }, (_, i) => Math.floor(von / TAKT) + i);
    const wer = nachGehoer(dran, hat, hier, klingt, gehoert), da = (b) => s[b] && wer.includes(s[b]), stumm = new Map();
    // Eine Lücke gibt es nur, wo danach noch jemand spielt: Ein ganzer leerer Takt klänge nach Abbruch.
    const luecke = (liste, ab, ende) => {
      const weg = liste.filter(Boolean), ganze = hier.filter((t) => t * TAKT >= ab && (t + 1) * TAKT <= ende);
      if (ganze.some((t) => !wer.some((x) => klingt(x, t) && !weg.includes(x) && !stumm.get(t)?.includes(x)))) return false;
      for (const t of ganze) stumm.set(t, [...(stumm.get(t) ?? []), ...weg]);
      still(weg, ab, ende);
      return true;
    };
    still(hat.filter((x) => !wer.includes(x) && (x.rolle !== 'uebergang' || !teil.voll)), von, bis);
    if (frage && da('M')) for (let t = von + (hintenMehr ? 0 : 2 * TAKT); t < bis; t += 4 * TAKT) luecke([s.M], t, Math.min(bis, t + 2 * TAKT));
    const schluss = k === zahl - 1;
    if (schluss && teil.luecke) { if (!luecke([s.K], bis - teil.luecke, bis)) luecke([s.K], bis - 2 * SCHLAG, bis); }
    else if (schluss && teil.allein && da('K')) luecke([s.B], bis - teil.allein, bis);
    // Die gebaute Antwort dreht sich selbst um: ein Wirbel in der Mitte, am Ende der Bass.
    else if (!schluss && !(teil.antwort && gebaut)) {
      const wahl = WENDUNGEN.filter((w) => w !== letzte && (w.wer.length > 2 ? da('K') : [...w.wer].some(da)));
      if (wahl.length) { letzte = wahl[Math.floor(zufall() * wahl.length)]; luecke([...letzte.wer].filter(da).map((b) => s[b]), bis - letzte.ticks, bis); }
    }
  });
  const fertig = { ...glied, name: teil.name, pausen }, ende = Math.round(takte * TAKT);
  if (!teil.steigt || grund === null || ende <= teil.steigt) return fertig;
  return mitLinie(fertig, [[ende - teil.steigt, grund], [ende - SCHLAG, FILTER_HALB]].map(([t, w]) => ({ t, w, kurve: 'linear' })));
}

// ── Der Bau ────────────────────────────────────────────────────────────────

function rechne(projekt, { adresse, themaId, saat, melodie, katalog, merk }) {
  const { muster } = seqBesitzer(projekt, adresse), platz = muster.findIndex((m) => m.id === themaId), thema = muster[platz];
  if (!thema) return null;
  const hat = inhalt(projekt, adresse, thema, merk), takte = tickVon(thema.length) / TAKT, nr = platz + 1, nichts = (satz) => ({ glieder: [], projekt, satz });
  if (!hat.length) return nichts(`Muster ${nr} ist leer`);
  if (!hat.some((x) => ['kick', 'bass'].includes(x.rolle))) return nichts(`In Muster ${nr} spielt noch keine Kick und kein Bass`);
  if (takte >= SCHON_STUECK) return nichts(`Muster ${nr} ist mit ${takte} Takten schon ein ganzes Stück`);
  const schreibe = (p, glieder) => ketteTat(adresse, glieder, true)[1](p);

  const kopien = kopienVon(projekt, adresse), s = stimmen(projekt, adresse, hat, takte, merk.fuehrt ?? melodie), frei = plaetze(projekt, adresse, platz, kopien), zufall = wuerfel(saat * 7919), kennung = kennungen(projekt, saat);
  const eigen = eigenePause(projekt, adresse, thema, s, takte, kopien, merk), [pauseZiel, antwortZiel] = eigen ? [undefined, frei[0]] : frei;
  const eigene = verwandte(projekt, adresse, thema, s, takte, kopien, merk), neue = antwortZiel !== undefined && (s.M || s.B) ? schluesse(s, tickVon(thema.length), geltendeTonart(projekt)) : [];
  const pausiert = bleibt(s).length > 0, formen = formenVon(s, pausiert, takte), antworten = [...(eigene.length + neue.length ? [...eigene, ...neue] : [platz]), ...s.weitere.map((linie) => ({ linie }))];
  // Ein Griff am Stück lässt die Wahl stehen, solange es sie noch gibt: Wer die Hats stumm schaltet, will dasselbe Stück ohne Hats.
  const [welche, weg] = paar(saat - 1, antworten.length, formen.length), kurz = (a) => a.linie?.geraet ?? a;
  const gewaehlt = antworten.find((a) => kurz(a) === merk.antwort) ?? antworten[welche], linie = gewaehlt.linie ?? null, antwort = linie ? platz : gewaehlt, form = merk.form ?? formen[weg];
  Object.assign(merk, { fuehrt: merk.fuehrt ?? s.M?.ids, form, antwort: merk.antwort ?? kurz(gewaehlt) });
  // Eine gebaute Antwort dreht sich selbst um, auch wenn jemand an ihr weitergearbeitet
  // hat.
  const gebaut = typeof antwort === 'string' || kopien.get(muster[antwort].id)?.art === 'antwort';
  let p = projekt, pauseNr = -1, antwortNr = typeof antwort === 'number' ? antwort : -1;
  const vermerke = [], lege = (ziel, wort, art, bauen, lang) => {
    const [q, kopie] = kopiere(p, adresse, platz, ziel, `${thema.name} · ${wort}`, kennung, lang);
    p = bauen(q, kopie) ?? q;
    vermerke.push([kopie.id, art]);
    return ziel;
  };
  if (antwortNr < 0) antwortNr = lege(antwortZiel, 'Antwort', 'antwort', (q, m) => { antwortBauen(q, adresse, m, takte, antwort, s.M?.ids ?? [], kennung, merk); });
  const mal = (soll, lang) => klemme(Math.round(soll / lang), 1, 64), glied = (nummer, soll) => gliedAusMuster(p, adresse, nummer, mal(soll, tickVon(seqBesitzer(p, adresse).muster[nummer].length) / TAKT));
  if (pauseZiel !== undefined && pausiert) pauseNr = lege(pauseZiel, 'Pause', 'pause', (q, m) => pauseBauen(schreibe(q, [pauseZiel, antwortNr].map((n) => gliedAusMuster(q, adresse, n))), adresse, m, takte, katalog, s.M?.ids ?? [], kennung, merk), PAUSE_TAKTE);

  const grund = faehrtSelbst(projekt, thema) ? null : clubWert(projekt, clubKennung(projekt, adresse), FILTER) ?? 0, glieder = [], gehoert = new Set();
  const antwortMuster = seqBesitzer(p, adresse).muster[antwortNr], dort = antwortNr === platz ? hat : inhalt(p, adresse, antwortMuster, merk), wer = antwortNr === platz ? { ...s, M: linie ?? s.M } : stimmen(p, adresse, dort, tickVon(antwortMuster.length) / TAKT, s.M?.ids ?? []);
  for (const { teil, plan } of teileVon(form, s, wer, pausiert)) {
    if (!plan) {
      if (eigen) for (const [nummer, mal, art] of eigen) {
        const g = stilleAmEnde({ ...gliedAusMuster(p, adresse, nummer, mal), name: art === 'anlauf' ? 'Anlauf' : teil.name }, inhalt(p, adresse, muster[nummer], merk), art !== 'pause');
        glieder.push(faehrtSelbst(p, muster[nummer]) ? g : pauseFahren(g, art));
        for (const x of inhalt(p, adresse, muster[nummer], merk)) for (const id of x.ids) gehoert.add(id);
      } else { const g = glied(pauseNr < 0 ? platz : pauseNr, PAUSE_TAKTE); glieder.push(pauseFahren({ ...(pauseNr < 0 ? pauseSchweigen(g, hat, s) : g), name: teil.name })); for (const x of [...bleibt(s), s.K, s.C]) for (const id of x?.ids ?? []) gehoert.add(id); }
      continue;
    }
    glieder.push(teilLegen(glied(teil.antwort ? antwortNr : platz, 8 * plan.length), teil, teil.antwort ? dort : hat, teil.antwort ? wer : s, plan, zufall, gebaut, gehoert, grund));
  }
  if (vermerke.length) {
    const da = new Map(p.patterns.map((m) => [m.id, m])), alt = Object.entries(p.extensions?.stueckBau ?? {}).filter(([id]) => da.has(id));
    p = { ...p, extensions: { ...p.extensions, stueckBau: Object.fromEntries([...alt, ...vermerke.map(([id, art]) => [id, { aus: themaId, art, pruef: pruefsumme(p, da.get(id)) }])]) } };
  }
  const wo = [`${Math.round(stueckTakte(glieder) * 100) / 100} Takte aus Muster ${nr}`.replace('.', ','),
    !pausiert ? 'ohne Pause' : eigen ? `Pause mit Muster ${eigen[0][0] + 1}` : pauseNr < 0 ? `${adresse === 'global' && !seqEingefroren(projekt) ? 'kein Platz frei: ' : ''}Pause ohne neue Töne` : `Pause auf Platz ${pauseNr + 1}`,
    ...(typeof antwort === 'string' ? [`Antwort auf Platz ${antwortNr + 1}`] : antwortNr !== platz ? [`zweiter Höhepunkt mit Muster ${antwortNr + 1}`] : linie ? [`zweiter Höhepunkt mit ${linie.name}`] : [])];
  return { glieder, projekt: schreibe(p, glieder), satz: wo.join(' · '), merk, wechselt: { form: formen.length > 1, antwort: antworten.length > 1 } };
}

/**
 * Baut das Stück. Nichts wird geschrieben: `lokal` rechnet dasselbe auf dem jüngsten Stand und gibt das ganze Dokument zurück, für
 * `schreibweg.dokument`, also einen Schritt zurück.
 * @param {object} projekt
 * @param {{ adresse?: string, platz?: number, saat?: number, spurId?: string|null, sonst?: string[], merk?: object|null, katalog?: object|null }} wahl
 * `platz`: das gezeigte Muster, `saat`: der wievielte Wurf (ab 1), `spurId`: Ist die gewählte Spur eine Melodie, führt sie, sonst eine aus `sonst`.
 * `merk`: der Merkzettel eines Ergebnisses. Mit ihm bleibt es auf einem geänderten Stand derselbe Wurf: wer führt, die Form und der zweite Höhepunkt.
 * @returns {{ glieder: object[], projekt: object, satz: string, merk: object, wechselt: { form: boolean, antwort: boolean }, lokal: (p: object) => object } | null}
 * `glieder` leer: Hier gibt es nichts zu bauen, `satz` sagt warum. `wechselt`: ob ein anderer Wurf Folge und Längen ändert und ob den zweiten Höhepunkt.
 */
export function baueStueck(projekt, { adresse = 'global', platz = 0, saat = 1, spurId = null, sonst = [], merk = null, katalog = null } = {}) {
  const themaId = seqBesitzer(projekt, adresse).muster[platz]?.id, wahl = { adresse, themaId, saat, melodie: [spurId, ...sonst].filter(Boolean), katalog, merk: merk ?? { laut: new Map() } }, r = rechne(projekt, wahl);
  return r && { ...r, lokal: (p) => {
    if (p === projekt) return r.projekt;
    const neu = rechne(p, wahl);
    if (!neu?.glieder.length) throw Error('Das Muster, aus dem dieses Stück entsteht, ist nicht mehr da.');
    return neu.projekt;
  } };
}
