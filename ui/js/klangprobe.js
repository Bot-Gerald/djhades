// „Anhören“ in der Klangliste: eine kurze Phrase, gerechnet von der Engine, ohne das Stück anzufassen.
//
// Die Engine hat keine Vorhörstimme, die einen Klang spielt, der auf keiner Spur liegt.
import { dateivorschauSteuerung } from './dateivorschau-stand.js';
import { materialVon } from './geraet-bild-schnipsel.js';
import { liveBefehle } from './geraet-regler.js';
import { einfachesInstrument, klangphrase, neuerSpurname, phraseImMuster } from './klang-liste.js';
import { bpmVon } from './muster-tempo.js';
import { dateivorschauStop, musterVorhoeren, neueId } from './protocol.js';
import { unberuehrteSpuren, vermerken } from './seq-besetzung-modell.js';
import { geraeteListe } from './seq-geraete-rack.js';
import { beobachteEreignisse, sendeBefehl } from './websocket.js';

const NAME = 'Klangprobe Hilfsdokument';
const KENNUNG = 'klangprobe:';
const TAKT = 3840;
/**
 * Kokytos spielt eine Aufnahme; ohne sie wäre seine Hörprobe Stille. Hat das Stück keine, singt die Übungsstimme: acht selbst
 * gerechnete Silben, gespeichert neben der Oberfläche und nur im Hilfsdokument der Probe zu hören. Die Zahlen sind die
 * Anfänge der Silben in Frames der Datei.
 */
export const UEBUNGSSTIMME = Object.freeze({ datei: ['klang', 'uebungsstimme.wav'], name: 'Übungsstimme', schnipsel: [0, 10304, 19072, 29376, 41440, 52064, 60448, 71072] });
/** Die Aufnahme, mit der sich Kokytos in diesem Stück vorstellt: die des genannten Geräts, sonst die erste, die da ist. */
export function aufnahmeDes(projekt, zuerst = null) {
  const da = geraeteListe(projekt).filter((g) => g.art === 'slicer').sort((a, b) => (b.id === zuerst) - (a.id === zuerst));
  for (const g of da) { const m = materialVon(projekt, g.rollen?.[0]?.spur); if (m) return m; }
  return null;
}
const JSON_KOPF = { 'Content-Type': 'application/json' };

/** Das Dokument einer Probe eines einfachen Klangs: Spur 1 des leeren Projekts bekommt den Klang. */
function setzeEinfach(doc, e) {
  const spur = doc.tracks[0];
  Object.assign(spur.content.instrument, einfachesInstrument(e, e.noten));
  Object.assign(spur.content.instrument.parameters, e.werte);
  spur.channel.gainDb = e.pegelDb ?? 0;
  return { '': spur.id };
}

const alsNoten = (noten, spurJeRolle, kennung) => noten.filter((n) => spurJeRolle[n.rolle]).map((n, i) => ({
  id: kennung(i), trackId: spurJeRolle[n.rolle], start: { tick: Math.round(n.tick), subTick: 0 }, duration: { tick: Math.max(1, Math.round(n.laenge)), subTick: 0 },
  pitch: n.ton, velocity: n.anschlag, releaseVelocity: 64, mode: n.modus, ratchet: 1, originalStart: null,
}));

/**
 * Die Phrase eines Klangs auf Spuren, die es schon gibt: `(projekt) => Fassung | null` für `schreibweg.dokument`, also ein
 * Rückgängig-Schritt. `spurJeRolle` nennt je Rolle des Geräts die Spur, ein einfacher Klang hat die Rolle ''. `null` heißt, es
 * gibt nichts zu schreiben.
 */
export function phraseAuf(e, katalog, spurJeRolle, { muster, tonart = null }) {
  return (p) => {
    const ziel = p.patterns.find((m) => m.id === muster);
    if (!ziel) return null;
    const phrase = klangphrase(e, katalog, bpmVon(p, 'global', muster)), lauf = crypto.randomUUID();
    const noten = alsNoten(phraseImMuster(e, katalog, phrase, { ticks: ziel.length.tick, tonart }), spurJeRolle, (i) => `seq-note:${lauf}-${i}`);
    if (!noten.length) return null;
    // Ein einfacher Klang hält seine Töne nur, wenn die Spur es ihm sagt; ein Gerät weiß es selbst.
    const tracks = e.quelle !== 'einfach' ? p.tracks : p.tracks.map((t) => (t.id !== spurJeRolle[''] ? t
      : { ...t, content: { ...t.content, instrument: { ...t.content.instrument, ...einfachesInstrument(e, phrase.noten) } } }));
    return { ...p, tracks, patterns: p.patterns.map((m) => (m.id === muster ? { ...m, notes: [...m.notes, ...noten] } : m)) };
  };
}

function setzeNoten(doc, phrase, spurJeRolle, kennung = (i) => `klangprobe-${i}`) {
  const muster = doc.patterns[0];
  muster.length = { tick: phrase.takte * TAKT, subTick: 0 };
  muster.notes = alsNoten(phrase.noten, spurJeRolle, kennung);
  return muster.id;
}

/**
 * Hilfsdokumente auf der Platte: Die Engine setzt darin Geräte ein, rechnet und prüft; danach verschwinden sie wieder. `namen` sind
 * die Dateinamen, die sie der Reihe nach versucht. Zwei Nutzer nehmen verschiedene, sonst löschte der eine das des anderen.
 */
function hilfsdokumente(holen, fenster, namen) {
  const adresse = (name, mehr = {}) => `/projekt?${new URLSearchParams({ name, ...mehr })}`;
  async function anfrage(ziel, o) {
    const r = await holen(ziel, o);
    if (!r.ok) throw Object.assign(new Error((await r.text().catch(() => '')).slice(0, 160) || `Antwort ${r.status}`), { status: r.status });
    return r;
  }
  const schreibe = (name, format, erwartet, inhalt) => anfrage(adresse(name, { format, erwartet }), { method: 'PUT', headers: JSON_KOPF, body: JSON.stringify(inhalt) });
  /** Die eigenen Dokumente, die gerade auf der Platte liegen. Geht die Seite zu, räumt sie noch auf: Ein Rest stünde in der Projektliste. */
  const liegt = new Set();
  const loesche = (name, mehr = {}) => { liegt.delete(name); return holen(adresse(name), { method: 'DELETE', ...mehr }).catch(() => null); };
  const zuBeimGehen = () => { for (const name of [...liegt]) void loesche(name, { keepalive: true }); };
  fenster?.addEventListener('pagehide', zuBeimGehen);

  /** Legt das Dokument an. Liegt schon eines da, weicht es nur, wenn es von einer Probe stammt. */
  async function anlegen(doc) {
    const neu = async (name) => { const r = await schreibe(name, 'kanonisch', 'neu', doc); liegt.add(name); return { name, r }; };
    for (const name of namen) {
      doc.name = name;
      try { return await neu(name); } catch (e) {
        if (e.status !== 409 && e.status !== 412) throw e;
        const alt = await (await anfrage(adresse(name, { format: 'kanonisch' }))).json();
        if (!String(alt?.id ?? '').startsWith(KENNUNG)) continue;
        await loesche(name);
        return await neu(name);
      }
    }
    throw new Error('Für das Hilfsdokument ist kein Name frei');
  }

  const stelle = (r) => ({ rev: r.headers.get('x-hades-revision'), editRevision: Number(r.headers.get('x-hades-edit-revision')) });

  /** Setzt das Gerät eines Klangs in ein eigenes Dokument, mit Preset oder Vorlage; liefert Stand und Gerät. */
  async function setzeGeraet(name, rev, e, heisst = null) {
    const inhalt = e.quelle === 'werk' ? { preset: e.kennung } : e.quelle === 'vorlage' ? { vorlage: e.kennung } : {};
    let neu = stelle(await schreibe(name, 'bearbeitung', rev, { tat: 'geraetAnlegen', art: e.art, besitzer: 'global', ...(heisst ? { name: heisst } : {}), ...inhalt })).rev;
    // Das neue Gerät steht am Ende der Liste (`geraete.liste.push`).
    const geraet = (await (await anfrage(adresse(name, { format: 'kanonisch' }))).json()).extensions.beatgeraete.liste.at(-1);
    if (e.quelle === 'eigen') neu = stelle(await schreibe(name, 'bearbeitung', neu, { tat: 'geraetPreset', geraet: geraet.id, quelle: 'eigen', kennung: e.kennung })).rev;
    return { rev: neu, geraet };
  }

  /** Das leere Stück der Engine: acht Muster, vier einfache Klänge. */
  async function leeres() {
    const d = await (await anfrage(`/seq-projekt?${new URLSearchParams({ name: namen[0], vorlage: 'leer' })}`)).json();
    delete d.klangHerkunft;
    return d;
  }
  return { adresse, anfrage, schreibe, loesche, anlegen, stelle, setzeGeraet, leeres, weg: () => fenster?.removeEventListener('pagehide', zuBeimGehen) };
}

/** Kennung und Tempo eines Hilfsdokuments. */
function bereite(doc, bpm) {
  Object.assign(doc, { id: KENNUNG + crypto.randomUUID(), editRevision: 0 });
  doc.tempo[0].bpm = bpm;
  doc.globalSequencer.state.tempoBpm = bpm;
  return doc;
}

/**
 * Womit ein Stück aus Kick und Bass beginnt. Beide stehen auf G: Die Kick fällt auf 49 Hz, der Bass spielt diesen Ton, und seine
 * Filterbasis ist für ihn eingestellt. Mit 288 ms Tonfahrt schwingt die Kick in jedem Sechzehntel, in dem der Bass federt, mit ihm
 * statt gegen ihn; mit 295 ms verlöre der mittlere Bogen 2,8 dB.
 */
export const FUNDAMENT = Object.freeze({
  bpm: 142, takte: 8, pegelDb: 0, kick: { quelle: 'werk', art: 'clubdrums', kennung: 'thanatos-gummiball' },
  bass: { quelle: 'werk', art: 'monosynth', kennung: 'lethe-spannband' }, bassName: 'Spannband', bassDb: -13.8, ton: 31, hebung: 34,
  duckDb: 9, summe: { aktiv: true, preset: 'sauber', fassung: 2 },
  duck: { 'duck.releaseMs': 120, 'duck.velocity': 1 }, regler: { 'sat.driveDb': 3, 'limit.boostDb': 0.5 },
});
const TONFAHRT = 'vcokick.sweepMs';
/**
 * Die Tonfahrt der Kick zum Tempo, in Millisekunden: Wird das Stück langsamer, setzt der Bass später ein, und die Kick stünde dort an einer
 * anderen Stelle ihrer Schwingung. Eine Millisekunde je Schlag in der Minute hält beide zusammen.
 */
export const fundamentFahrt = (bpm) => Math.min(300, Math.round(288 + bpm - FUNDAMENT.bpm));
/** Kick und Tonfahrt des Startstücks bei diesem Tempo, solange sie noch steht, wo das Programm sie hingestellt hat. Wer selbst daran
 * gedreht oder ein anderes Preset gewählt hat, behält seinen Wert: Dann `null`. */
function fundamentKick(projekt, bpm) {
  const f = projekt?.extensions?.fundament, steht = projekt?.tracks?.find((t) => t.id === f?.kick)?.content?.instrument?.parameters?.[TONFAHRT], ms = fundamentFahrt(bpm);
  return f && (steht === f.fahrtMs || steht === ms) ? { spur: f.kick, ms } : null;
}
/** Dreht jemand am Tempo, geht die Kick des Startstücks sofort mit. */
export function fundamentBefehle(projekt, bpm) {
  const kick = fundamentKick(projekt, bpm);
  return kick ? liveBefehle(projekt, [kick.spur], TONFAHRT, kick.ms) : [];
}
/** Dasselbe im Dokument, in derselben Änderung wie das Tempo: im Grundklang und in jedem Muster mit eigenem Klang, das noch denselben Wert trägt. */
export function fundamentStellen(projekt, bpm) {
  const kick = fundamentKick(projekt, bpm);
  if (!kick) return;
  const { fundament, musterKlang } = projekt.extensions, geraete = Object.values(musterKlang?.muster ?? {}).flatMap((m) => Object.values(m?.geraete ?? {}));
  for (const w of [projekt.tracks.find((t) => t.id === kick.spur).content.instrument.parameters, ...geraete.map((g) => g?.spuren?.[kick.spur]?.werte)]) if (w?.[TONFAHRT] === fundament.fahrtMs) w[TONFAHRT] = kick.ms;
  fundament.fahrtMs = kick.ms;
}
/** Je Schlag eine Kick und dahinter ein Basston auf dem Grundton; am Ende von Takt 4 und 8 hebt er sich um eine kleine Terz. */
const fundamentNoten = () => Array.from({ length: FUNDAMENT.takte * 4 }, (_, i) => [
  { rolle: 'kick', tick: i * 960, laenge: 240, ton: 36, anschlag: 127, modus: 'oneShot' },
  { rolle: 'bass', tick: i * 960 + 240, laenge: 720, ton: i % 16 === 15 ? FUNDAMENT.hebung : FUNDAMENT.ton, anschlag: i % 2 ? 100 : 115, modus: 'gate' },
]).flat();

/**
 * Das Dokument eines neuen Stücks mit Kick und Bass in Muster 1. Geräte und Ausweichen setzt die Engine, sie nimmt auch die Noten an,
 * bevor es zurückkommt. Gesichert ist es damit noch nicht: Das tut, wer es bestellt.
 */
export async function kickUndBass({ holen, fenster = globalThis.window }) {
  const { adresse, anfrage, schreibe, loesche, anlegen, stelle, setzeGeraet, leeres, weg } = hilfsdokumente(holen, fenster, [`${NAME} 3`]);
  try {
    const leer = await leeres(), einfache = leer.tracks.map((s) => s.id);
    const { name, r } = await anlegen(bereite(leer, FUNDAMENT.bpm));
    try {
      const kick = await setzeGeraet(name, stelle(r).rev, FUNDAMENT.kick), bass = await setzeGeraet(name, kick.rev, FUNDAMENT.bass, FUNDAMENT.bassName);
      const spuren = { kick: kick.geraet.rollen.find((x) => x.rolle === 'kick').spur, bass: bass.geraet.rollen[0].spur };
      let rev = bass.rev;
      for (const rumpf of [
        { tat: 'geraetWerte', geraet: kick.geraet.id, werte: { kick: { [TONFAHRT]: fundamentFahrt(FUNDAMENT.bpm) } } },
        { tat: 'geraetWerte', geraet: bass.geraet.id, pegelDb: { [bass.geraet.rollen[0].rolle]: FUNDAMENT.bassDb } },
        ...einfache.map((spur) => ({ tat: 'seqSpurEntfernen', spur })),
        { tat: 'seqMix', duckQuelle: spuren.kick, spuren: { [spuren.bass]: { duckDb: FUNDAMENT.duckDb } }, summe: FUNDAMENT.summe, regler: { ...FUNDAMENT.duck, ...FUNDAMENT.regler } },
      ]) rev = stelle(await schreibe(name, 'bearbeitung', rev, rumpf)).rev;
      const antwort = await anfrage(adresse(name, { format: 'kanonisch' })), stueck = await antwort.json(), lauf = crypto.randomUUID();
      stueck.globalSequencer.state.gainDb = FUNDAMENT.pegelDb;
      stueck.extensions.fundament = { kick: spuren.kick, fahrtMs: fundamentFahrt(FUNDAMENT.bpm) };
      setzeNoten(stueck, { takte: FUNDAMENT.takte, noten: fundamentNoten() }, spuren, (i) => `seq-note:${lauf}-${i}`);
      // Beide gelten als gelegt: Der Pfeil ihrer Kachel bringt gleich einen anderen Bass oder eine andere Kickfigur.
      const wo = { muster: stueck.patterns[0].id, nr: 0 };
      const gelegt = vermerken(vermerken(stueck, { ...wo, aufgabe: 'kick', spuren: [spuren.kick] }), { ...wo, aufgabe: 'bass', spuren: [spuren.bass], neu: true });
      await schreibe(name, 'kanonisch', stelle(antwort).rev, gelegt);
      return gelegt;
    } finally { await loesche(name); }
  } finally { weg(); }
}

/** Was „Raum“ am Gerät in diesem Stück öffnet: sein Effektpaar, ohne eigenen Kanalzug das Echo der Engine. */
export function effektpaarVon(projekt) {
  const zug = projekt?.extensions?.seqArbeitsplatz?.kanalzug ?? {};
  return { seqFxTyp: zug.seqFxTyp ?? 'echo', seqFxBeats: zug.seqFxBeats ?? 0.5, seqFxLaenge: zug.seqFxLaenge ?? 2, seqFxDaempfung: zug.seqFxDaempfung ?? 0.5 };
}

/**
 * Der Klang als neue Spur im Stück, samt der Phrase, die man gehört hat. Die Engine setzt ihn in eine Kopie des Stücks ein; sie
 * trägt keine Noten und bleibt darum klein. Zurück kommt `(projekt) => Fassung | null` für `schreibweg.dokument`: Spur, Klang und
 * Noten sind eine Änderung und ein Rückgängig-Schritt.
 */
async function baueSpur(w, e, katalog, projekt, { muster, tonart, noten = null, statt = null, taten = () => [], ticks = null, raeumen = false, danach = (p) => p }) {
  const { adresse, anfrage, schreibe, loesche, anlegen, stelle, setzeGeraet, leeres } = w;
  const ziel = projekt.patterns.find((m) => m.id === muster);
  if (!ziel) throw new Error('das Muster fehlt');
  const bpm = bpmVon(projekt, 'global', muster), phrase = noten ? null : klangphrase(e, katalog, bpm), spurJeRolle = {}, laenge = ticks ?? ziel.length.tick;
  const { name, r } = await anlegen({ ...projekt, id: KENNUNG + crypto.randomUUID(), editRevision: 0, patterns: projekt.patterns.map((m) => ({ ...m, notes: [] })) });
  let fertig;
  try {
    let { rev } = stelle(r);
    const tat = async (rumpf) => { rev = stelle(await schreibe(name, 'bearbeitung', rev, rumpf)).rev; };
    if (statt) await tat({ tat: 'geraetEntfernen', geraet: statt, spurenBehalten: false });
    if (e.quelle === 'einfach') {
      const id = `spur:${crypto.randomUUID()}`, preset = e.wert.startsWith('preset:') ? { presetId: e.wert.slice(7) } : {};
      spurJeRolle[''] = id;
      await tat({ tat: 'projektTransaktion', titel: 'Neue Spur', operationen: [{ aktion: 'spurAnlegen', besitzer: projekt.globalSequencer.id, id, name: `global ${projekt.globalSequencer.trackIds.length + 1}`,
        instrument: { rootNote: 36, sampleSourceId: null, glideMs: 0, chokeGroup: 0, ...einfachesInstrument(e, phrase.noten), parameters: { ...e.werte, ...preset } } }] });
    } else {
      const da = await setzeGeraet(name, rev, e, neuerSpurname(e, projekt));
      rev = da.rev;
      for (const x of da.geraet.rollen) spurJeRolle[x.rolle] = x.spur;
      for (const rumpf of taten(da.geraet, spurJeRolle)) await tat(rumpf);
      if (raeumen) for (const spur of unberuehrteSpuren(projekt, await leeres())) await tat({ tat: 'seqSpurEntfernen', spur });
    }
    fertig = await (await anfrage(adresse(name, { format: 'kanonisch' }))).json();
  } finally { await loesche(name); }
  if (e.quelle === 'einfach') fertig.tracks.find((t) => t.id === spurJeRolle['']).channel.gainDb = e.pegelDb ?? 0;
  const lauf = crypto.randomUUID(), neu = alsNoten(noten ?? phraseImMuster(e, katalog, phrase, { ticks: laenge, tonart }), spurJeRolle, (i) => `seq-note:${lauf}-${i}`);
  const weg = statt ? projekt.globalSequencer.trackIds.filter((id) => !fertig.globalSequencer.trackIds.includes(id)) : [], neue = Object.values(spurJeRolle);
  // Wer ein Gerät ersetzt, sitzt auf dessen Platz: Keine andere Zeile rückt, und im Lauf klingt es ohne Unterbrechung.
  if (weg.length === neue.length) fertig.globalSequencer.trackIds = projekt.globalSequencer.trackIds.map((id) => (weg.includes(id) ? neue[weg.indexOf(id)] : id));
  const ohne = (m) => (weg.length && m.notes.some((n) => weg.includes(n.trackId)) ? { ...m, notes: m.notes.filter((n) => !weg.includes(n.trackId)) } : m);
  return (p) => (p.editRevision !== projekt.editRevision ? null
    : danach({ ...fertig, id: p.id, name: p.name, editRevision: p.editRevision, patterns: p.patterns.map(ohne).map((m) => (m.id !== muster ? m
      : { ...m, ...(m.length.tick < laenge ? { length: { tick: laenge, subTick: 0 } } : {}), notes: [...m.notes, ...neu] })) }, spurJeRolle));
}

/**
 * Was die Engine für diese Klänge anlegt: Kennung → `{ geraet, spur }`, gebaut in einem leeren Hilfsdokument. Die Kacheln holen es,
 * sobald die Hand in die Nähe kommt, und setzen es beim Drücken selbst ein; der Druck kostet dann nur noch das Schreiben.
 */
export async function bauteile({ holen, fenster = globalThis.window }, eintraege) {
  const { adresse, anfrage, schreibe, loesche, anlegen, stelle, leeres, weg } = hilfsdokumente(holen, fenster, [`${NAME} 6`, `${NAME} 7`]);
  try {
    const { name, r } = await anlegen(bereite(await leeres(), FUNDAMENT.bpm));
    try {
      let { rev } = stelle(r);
      for (const e of eintraege) rev = stelle(await schreibe(name, 'bearbeitung', rev, { tat: 'geraetAnlegen', art: e.art, besitzer: 'global', preset: e.kennung })).rev;
      const doc = await (await anfrage(adresse(name, { format: 'kanonisch' }))).json(), spuren = new Map(doc.tracks.map((t) => [t.id, t]));
      return new Map(doc.extensions.beatgeraete.liste.map((g) => [g.preset.kennung, { geraet: g, spur: spuren.get(g.rollen[0].spur) }]));
    } finally { await loesche(name); }
  } finally { weg(); }
}

/** Dasselbe wie `alsSpur` ohne Hörprobe, mit eigenem Hilfsdokument: für die Kacheln der Besetzung, die da sind, bevor jemand „Klänge“ öffnet. */
export async function alsNeueSpur({ holen, fenster = globalThis.window }, ...a) {
  const { weg, ...w } = hilfsdokumente(holen, fenster, [`${NAME} 4`, `${NAME} 5`]);
  try { return await baueSpur(w, ...a); } finally { weg(); }
}

/**
 * @param {{ holen: (adresse: string, o?: object) => Promise<Response>, tempo?: () => number, geaendert?: () => void }} w
 *   `holen` ergänzt das Token; `tempo` und `paar` sind Tempo und Effektpaar des Stücks: Die Probe klingt, wie der Klang darin
 *   klingen wird; `aufnahme` nennt die Aufnahme, mit der sich Kokytos vorstellt (`materialVon`), oder `null`; `fenster` meldet,
 *   wann die Seite zugeht
 */
export function ruesteKlangprobe({ holen, tempo = () => 128, paar = () => null, aufnahme = () => null, geaendert = () => {}, sende = sendeBefehl, beobachte = beobachteEreignisse, fenster = globalThis.window }) {
  const wecker = new Set();
  const steuerung = dateivorschauSteuerung({ neueId, sende, stopBefehl: dateivorschauStop, geaendert: () => { for (const w of [...wecker]) w(); geaendert(); } });
  let leer = null, nr = 0, kette = Promise.resolve(), stand = { phase: 'still', id: null, satz: '' };

  const abmelden = beobachte((e) => {
    if (e?.type === 'hello') { nr += 1; leer = null; stand = { phase: 'still', id: null, satz: '' }; steuerung.getrennt(); return false; }
    return steuerung.empfange(e);
  });

  /** Wartet auf einen Stand der Vorschau, höchstens `ms`. */
  const bis = (gut, ms) => new Promise((ok) => {
    if (gut(steuerung.bild())) { ok(true); return; }
    const uhr = setTimeout(() => { wecker.delete(sieh); ok(false); }, ms);
    const sieh = () => { if (gut(steuerung.bild())) { clearTimeout(uhr); wecker.delete(sieh); ok(true); } };
    wecker.add(sieh);
  });

  const { weg: raeumeAuf, ...hilfe } = hilfsdokumente(holen, fenster, [NAME, `${NAME} 2`]), { adresse, anfrage, schreibe, loesche, anlegen, stelle, setzeGeraet, leeres } = hilfe;

  /** Was Kokytos in der Probe spielt: die Aufnahme des Stücks, sonst die Übungsstimme. */
  async function material() {
    const a = aufnahme();
    if (a) return { quelle: { pfad: a.pfad, name: a.name }, ausschnitt: { anfang: a.ab, laenge: a.frames }, schnipsel: a.grenzen };
    const { uiDirectory: ordner } = await (await anfrage('/laufzeit')).json();
    return { quelle: { pfad: [ordner, ...UEBUNGSSTIMME.datei].join(ordner.includes('\\') ? '\\' : '/'), name: UEBUNGSSTIMME.name }, schnipsel: UEBUNGSSTIMME.schnipsel };
  }

  /** Schreibt das Hilfsdokument einer Probe; liefert Name, Muster und Stand. */
  async function baue(e, katalog) {
    leer ??= await leeres();
    const bpm = Math.max(60, Math.min(200, Number(tempo()) || 128)), phrase = klangphrase(e, katalog, bpm);
    const doc = bereite(structuredClone(leer), bpm);
    Object.assign(doc.extensions?.seqArbeitsplatz?.kanalzug ?? {}, paar());
    if (e.quelle === 'einfach') {
      const muster = setzeNoten(doc, phrase, setzeEinfach(doc, { ...e, noten: phrase.noten }));
      const { name, r } = await anlegen(doc);
      return { name, muster, ...stelle(r) };
    }
    const { name, r } = await anlegen(doc);
    try {
      let { rev, geraet } = await setzeGeraet(name, stelle(r).rev, e);
      if (e.art === 'slicer') rev = stelle(await schreibe(name, 'bearbeitung', rev, { tat: 'geraetMaterial', geraet: geraet.id, ...await material() })).rev;
      const antwort = await anfrage(adresse(name, { format: 'kanonisch' })), fertig = await antwort.json();
      const spuren = Object.fromEntries(fertig.extensions.beatgeraete.liste[0].rollen.map((x) => [x.rolle, x.spur]));
      const muster = setzeNoten(fertig, phrase, spuren);
      return { name, muster, ...stelle(await schreibe(name, 'kanonisch', stelle(antwort).rev ?? rev, fertig)) };
    } catch (x) {
      await loesche(name);
      throw x;
    }
  }

  async function spiele(meine, e, katalog) {
    const da = await baue(e, katalog);
    try {
      // Rechnet die vorige Probe noch oder läuft ihr Stopp, wartet diese: Die Vorschau nimmt einen Auftrag nach dem anderen.
      if (meine !== nr || !(await bis((b) => !b.beschäftigt && !b.stopOffen, 20000)) || meine !== nr) return;
      const r = steuerung.starten((id) => musterVorhoeren(id, da.name, { muster: da.muster }, da.editRevision, null, { studio: true }), e.name);
      if (r.grund) throw new Error(r.grund);
      await bis((b) => !b.beschäftigt, 30000);
      if (meine === nr) { const b = steuerung.bild(); stand = { phase: b.phase === 'fehler' ? 'fehler' : 'spielt', id: e.id, satz: b.phase === 'fehler' ? b.text : '' }; geaendert(); }
    } finally { await loesche(da.name); }
  }

  return {
    /** Die Aufnahme, die Kokytos in der Probe spielt; `null` heißt: die Übungsstimme. */
    aufnahme,
    /** Die Phrase dieses Klangs spielen. Eine laufende Probe wird überblendet; von mehreren schnellen Wünschen gilt der letzte. */
    spiele(e, katalog) {
      nr += 1;
      const meine = nr;
      stand = { phase: 'baut', id: e.id, satz: '' };
      geaendert();
      kette = kette.then(() => (meine === nr ? spiele(meine, e, katalog) : null)).catch((x) => {
        if (meine === nr) { stand = { phase: 'fehler', id: e.id, satz: `Hörprobe nicht möglich: ${x?.message ?? x}` }; geaendert(); }
      });
      return kette;
    },
    /** Siehe `baueSpur`. Wartet auf eine Probe, die noch rechnet: Beide benutzen dasselbe Hilfsdokument. */
    alsSpur(...a) {
      const bau = kette.then(() => baueSpur(hilfe, ...a));
      kette = bau.catch(() => null);
      return bau;
    },
    stoppe() {
      const war = stand.phase;
      nr += 1;
      stand = { phase: 'still', id: null, satz: '' };
      if (war !== 'still' && ['rechnet', 'angenommen', 'spielt'].includes(steuerung.bild().phase)) steuerung.stoppen();
      if (war !== 'still') geaendert();
    },
    /** `{ phase: 'still' | 'baut' | 'spielt' | 'fehler', id, anteil: 0..1, satz }` */
    bild() {
      if (stand.phase !== 'spielt') return { ...stand, anteil: 0 };
      const b = steuerung.bild();
      if (!['angenommen', 'spielt'].includes(b.phase)) { stand = { phase: 'still', id: null, satz: '' }; return { ...stand, anteil: 0 }; }
      return { ...stand, anteil: b.frames ? Math.min(1, (b.position ?? 0) / b.frames) : 0, frames: b.frames, abtastrate: b.abtastrate };
    },
    weg() { this.stoppe(); abmelden(); raeumeAuf(); },
  };
}
