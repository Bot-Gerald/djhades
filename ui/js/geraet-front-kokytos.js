// Die Front von Kokytos, der Aufnahme auf den Tasten.
//
// Oben die Aufnahme mit ihren Schnipseln und die Klaviatur (`geraet-bild-schnipsel.js`), darunter in einer Reihe, was mit
// ihnen geschieht: welcher Teil klingt, wie die Taste spielt, Ton und Kehle, der Takt, Filter, Färbung, Ausgang.
import { UNHOERBAR, passtSelbstAuf } from './aufnahme-stille.js';
import { brauchtLeiter, kehlenlage } from './geraet-bild-kokytos.js';
import { aufnahmewahlDa, waehleAufnahme } from './aufnahmewahl.js';
import { nimmtDateien } from './datei-einwurf.js';
import { ALS_MELODIE, INS_MUSTER, baueSchnipselfeld, fensterAus, huelleAus, kraeftigste, materialLokal, materialVon, stueck, vorgabeZahl, ERSTE_TASTE } from './geraet-bild-schnipsel.js';
import { frontAcid } from './geraet-front-acid.js';
import { baueInstrument } from './geraet-instrument.js';
import { abgriffVonSpur, adresseVonSpur, anspielenAn, liveSetzen, presetWert, spurWert, werteLokal } from './geraet-regler.js';
import { fragt, klaereMikrofon, oeffneMikrofon, schliesseMikrofon } from './mikrofon.js';
import { Aufnahmequelle, Ereignis, neueId, recStart, recStop, seqNoteAn, seqNoteAus, stimmwahl } from './protocol.js';
import { stimmAuftrag } from './schnitt-stimme-engine.js';
import { liesAusschnitt } from './schnitt-welle.js';
import { musterWerteLokal, traegtMusterKlang } from './geraet-musterklang.js';
import { umschalter } from './geraet-werkzeuge.js';
import { silben as silbenIn } from './silbenreihe.js';
import { bpmVon } from './seq-mixer-modell.js';
import { anschlaege, andereMuster, istSatz, reiheAm, reiheSetzen, satzLage, satzLegen, satzNoten, silbenNach } from './silbenreihe.js';
import { schnittAus, silbenAus, toeneIn } from './silbentoene.js';
import { geltendeTonart, tonKennung, tonName, tonartName, tonartVorschlaege } from './tonart.js';
import { beobachteEreignisse, token } from './websocket.js';

/** Kürzer gehalten gilt es als Tipp: Der Schnipsel spielt zu Ende, höchstens so lange (ms). */
const TIPP_MS = 180, TIPP_HOECHST_MS = 2500;
/** Länger hält ein Griff einen Ton nie, auch wenn das Loslassen verloren geht; länger läuft keine Aufnahme. */
const HALTEN_MS = 30000, AUFNAHME_MS = 5 * 60000;
/** So lange wartet Kokytos höchstens, bis die Engine eine Aufnahme zu Ende geschrieben hat, die jemand anderes beendet hat. */
const GESCHRIEBEN_MS = 3000;
/** So lange ruht die Aufnahme, bevor ihre Melodie im Hintergrund gelesen wird (ms). Singt weniger als dieser Anteil der Zeit, singt niemand. */
const HOERT_NACH_MS = 500, EINE_STIMME = 0.1;

const TAKTE = Object.freeze({ 'von selbst': ['schleife', 'auto'], '1/2': ['schleife', '½'], ...Object.fromEntries(['1', '2', '4', '8', '16', '32'].map((n) => [n, ['schleife', n]])) });
const TOENE = Object.freeze(Object.fromEntries(Array.from({ length: 12 }, (_, i) => [tonKennung(i), ['klaviatur', tonName(i)]])));
const LEITERN = Object.freeze(Object.fromEntries([['Moll', 'Moll'], ['Dur', 'Dur'], ['Harmonisch Moll', 'Harm.'], ['Phrygisch', 'Phryg.'], ['Dorisch', 'Dorisch'], ['Pentatonik', 'Pent.'], ['Chromatisch', 'Chrom.']].map(([name, kurz]) => [name, ['stimmung', kurz, 'wort']])));
const HARMONIEN = Object.freeze({ aus: ['spieler'], ...Object.fromEntries([['Terz', '+3'], ['Quinte', '+5'], ['Dreiklang', '3 5'], ['Dreiklang und tief', '3 5 8'], ['Oktaven', '±8'], ['Satz', 'Satz'], ['Sexte tief', '−6']].map(([name, kurz]) => [name, ['spieler', kurz, 'wort']])) });
const STOTTERN = Object.freeze({ aus: ['tor', 'aus'], ...Object.fromEntries(['1/4', '1/8', '1/8T', '1/16', '1/16T', '1/32', '1/64'].map((n) => [n, ['tor', n]])) });

/** Der Plan des Instruments (`geraet-instrument.js`). Jede Kennung der Tafel `slicepoly` steht in genau einem Modul. */
export const KOKYTOS_PLAN = Object.freeze({
  kennung: 'kokytos', modell: 'bank', form: 'fahrt', eineReihe: true,
  haupt: ['slice.start', 'slice.length', 'pitch.transposeSemitones', 'filter.baseHz'],
  gruppen: [
    { kennung: 'teil', name: 'Schnipsel', symbol: 'welle', schalter: ['slice.mode', 'slice.reverse'], bild: 'schnipselteil', breit: 1.2,
      r: { art: 'slice.mode', richtung: 'slice.reverse', start: 'slice.start', laenge: 'slice.length', fassung: 'schnipsel.fassung' },
      regler: ['slice.select', 'slice.start', 'slice.length'] },
    { kennung: 'taste', name: 'Taste', symbol: 'klaviatur', schalter: ['slice.hold', 'slice.mono'], bild: 'tastenweg',
      r: { a: 'amp.attackSeconds', r: 'amp.releaseSeconds', halten: 'slice.hold', anschlag: 'sample.velocity' },
      regler: ['amp.attackSeconds', 'amp.releaseSeconds', 'sample.velocity'] },
    { kennung: 'kehle', name: 'Stimme', symbol: 'stimme', schalter: 'slice.stretch', bild: 'kehle', breit: 1.35,
      r: { wiedergabe: 'slice.stretch', ton: 'pitch.transposeSemitones', kehle: 'formant.transposeSemitones', hauch: 'voice.breath', rau: 'voice.rough', art: 'slice.mode', richtung: 'slice.reverse' },
      regler: ['pitch.transposeSemitones', 'formant.transposeSemitones', 'voice.breath', 'voice.rough'] },
    { kennung: 'leiter', name: 'Leiter', symbol: 'stimmung', schalter: ['voice.root', 'voice.scale', 'voice.harmony'], bild: 'tonfang',
      r: { fang: 'voice.tune', natur: 'voice.natural', vibrato: 'vibrato.cents', tempo: 'vibrato.rateHz', grund: 'voice.root', leiter: 'voice.scale', harmonie: 'voice.harmony', dazu: 'voice.harmonyLevel', wiedergabe: 'slice.stretch', ton: 'pitch.transposeSemitones', kehle: 'formant.transposeSemitones', art: 'slice.mode', richtung: 'slice.reverse' },
      regler: ['voice.tune', 'voice.natural', 'vibrato.cents', 'vibrato.rateHz', 'voice.harmonyLevel'] },
    { kennung: 'chor', name: 'Sänger', symbol: 'spieler', bild: 'chorfaecher', r: { saenger: 'slice.singers', breite: 'sample.width' }, regler: ['slice.singers', 'sample.width'] },
    { kennung: 'takt', name: 'Takt', symbol: 'tor', schalter: ['slice.stutter', 'slice.loopBars'], bild: 'stottertakt', breit: 2,
      r: { stottern: 'slice.stutter', tor: 'slice.gate', takte: 'slice.loopBars', art: 'slice.mode', fassung: 'schnipsel.fassung' }, regler: ['slice.gate'] },
    { kennung: 'filter', name: 'Filter', symbol: 'tiefpass', bild: 'filter', breit: 1.3, regler: ['filter.baseHz', 'filter.resonance', 'filter.lowCutHz'] },
    { kennung: 'faerbung', name: 'Färbung', symbol: 'raster', bild: 'koernung',
      r: { koernung: 'slice.crush', atem: 'voice.sibilance', wiedergabe: 'slice.stretch', ton: 'pitch.transposeSemitones', kehle: 'formant.transposeSemitones', art: 'slice.mode', richtung: 'slice.reverse' },
      regler: ['slice.crush', 'voice.sibilance'] },
    { kennung: 'ausgang', name: 'Ausgang', symbol: 'fader', r: { ausgleich: 'amp.levelDb' }, regler: ['amp.levelDb', 'raum', 'pegelDb'] },
  ],
  offen: ['slice.stretch'],
  stufenJe: {
    'slice.mode': { Schnipsel: ['klinge'], Ton: ['klaviatur'], Schleife: ['schleife'] },
    'slice.reverse': { vorwärts: ['rechts'], rückwärts: ['links'] },
    'slice.hold': { Taste: ['anschlag'], ganz: ['halten'], wiederholen: ['schleife'] },
    'slice.mono': { mehrstimmig: ['poly'], einstimmig: ['mono'] },
    'slice.stretch': { Band: ['spule'], Dehnen: ['strecken'], Stimme: ['stimme'], Synth: ['saege'], Chor: ['chor'] },
    'slice.stutter': STOTTERN, 'slice.loopBars': TAKTE, 'voice.root': TOENE, 'voice.scale': LEITERN, 'voice.harmony': HARMONIEN,
  },
  worte: { 'slice.select': (w) => String(Math.round(w)), 'slice.singers': (w) => String(Math.round(w)) },
  namen: { 'slice.select': 'Schnipsel', 'pitch.transposeSemitones': 'Tonhöhe', 'vibrato.rateHz': 'Tempo', 'voice.sibilance': 'Atem', 'voice.harmonyLevel': 'Stimmen', pegelDb: 'Pegel' },
});

const stufe = (w, id) => Math.round(w(id));
/**
 * Regler, die in der gewählten Stellung nichts am Klang ändern (`kokytos.rs`). Je Kennung sagt der Satz, wann sie wirken;
 * leer heißt: Sie wirken. Wer nicht wirkt, tritt zurück.
 */
const lage = (w) => kehlenlage({ wiedergabe: stufe(w, 'slice.stretch'), spielart: stufe(w, 'slice.mode'), rueckwaerts: w('slice.reverse') >= 0.5, ton: 0, kehle: 0 });
/** Grundton und Leiter gelten für jede Harmonie außer Oktaven, und sobald „Tonfang“ an einem Schnipsel zieht; in „Ton“ sagt die Taste den Ton. */
const leiterRuht = (w) => {
  const l = lage(w);
  return l.singt && !l.synth && (brauchtLeiter(stufe(w, 'voice.harmony')) || (stufe(w, 'slice.mode') === 0 && w('voice.tune') > 0)) ? ''
    : 'Wirkt mit „Stimme“: für die Harmonie und, sobald „Tonfang“ aufgedreht ist, für Schnipsel.';
};
const NUR_STIMME = 'Wirkt mit „Stimme“, vorwärts und nicht in der Schleife.', GESUNGEN = 'Wirkt mit „Stimme“, „Synth“ und „Chor“, vorwärts und nicht in der Schleife.';
export const KOKYTOS_RUHT = Object.freeze({
  'slice.select': (w) => (stufe(w, 'slice.mode') === 1 ? '' : 'Wirkt in „Ton“: Dort spielen alle Tasten diesen Schnipsel.'),
  'slice.start': (w) => (stufe(w, 'slice.mode') === 2 ? 'Die Schleife spielt die ganze Aufnahme.' : ''),
  'slice.length': (w) => (stufe(w, 'slice.mode') === 2 ? 'Die Schleife spielt die ganze Aufnahme.' : ''),
  'formant.transposeSemitones': (w) => (lage(w).singt ? '' : GESUNGEN),
  'voice.breath': (w) => (lage(w).synth ? '' : 'Wirkt mit „Synth“ und „Chor“, vorwärts und nicht in der Schleife.'),
  'voice.tune': (w) => (lage(w).singt && !lage(w).synth ? '' : NUR_STIMME),
  'voice.natural': (w) => (!lage(w).singt || lage(w).synth ? NUR_STIMME : w('voice.tune') < 0.995 ? '' : 'Ganz aufgedreht zieht „Tonfang“ schon jedes Schwanken weg.'),
  'vibrato.cents': (w) => (lage(w).singt ? '' : GESUNGEN),
  'vibrato.rateHz': (w) => (!lage(w).singt ? GESUNGEN : w('vibrato.cents') >= 0.05 ? '' : 'Wirkt, sobald „Vibrato“ aufgedreht ist.'),
  'voice.sibilance': (w) => (lage(w).singt ? '' : GESUNGEN),
  'voice.rough': (w) => (lage(w).singt && !lage(w).synth ? '' : NUR_STIMME),
  'voice.root': (w) => leiterRuht(w), 'voice.scale': (w) => leiterRuht(w),
  'voice.harmony': (w) => (lage(w).singt && !lage(w).synth ? '' : NUR_STIMME),
  'voice.harmonyLevel': (w) => (!lage(w).singt || lage(w).synth ? NUR_STIMME : stufe(w, 'voice.harmony') > 0 ? '' : 'Wirkt, sobald eine Harmonie gewählt ist.'),
  'amp.releaseSeconds': (w) => (stufe(w, 'slice.hold') === 1 ? 'Mit „ganz“ spielt der Schnipsel zu Ende: Loslassen ändert nichts.' : ''),
  'slice.gate': (w) => (stufe(w, 'slice.stutter') > 0 || stufe(w, 'slice.mode') === 2 ? '' : 'Wirkt beim Stottern und in der Schleife.'),
  'slice.loopBars': (w) => (stufe(w, 'slice.mode') === 2 ? '' : 'Wirkt in der Schleife.'),
});

/** Grundton und Leiter des Tonfangs für eine Tonart des Stücks. Phrygisch-dominant hat dieselben Töne wie harmonisch Moll eine
 * Quarte höher; so steht es dann auch da. */
const STIMMLEITER = Object.freeze({ moll: 0, dur: 1, harmonischmoll: 2, phrygisch: 3, dorisch: 4 });
export function leiterFuer(tonart) {
  if (!tonart) return null;
  if (tonart.leiter === 'phrygischdominant') return { 'voice.root': (tonart.grundton + 5) % 12, 'voice.scale': 2 };
  return { 'voice.root': tonart.grundton, 'voice.scale': STIMMLEITER[tonart.leiter] ?? 0 };
}
/** Wer die Leiter braucht, und ab welchem Wert. */
const LEITERNUTZER = Object.freeze({ 'voice.tune': (w) => w > 0, 'voice.harmony': (w) => brauchtLeiter(Math.round(w)) });
/** Die Stufe „Chromatisch“: Für den Tonfang ist sie jede Tonart, die Harmonie zählt darin in Moll über dem Grundton (`MUTTER`). */
const CHROMATISCH = 6;
/** Was sie zuletzt je Spur vom Stück übernahmen: Steht es noch so da, folgen sie beim nächsten Einschalten wieder. */
const uebernommen = new Map();

/**
 * Tonfang und Harmonie folgen dem Stück: derselbe Kontext, nur dass Grundton und Leiter des Stücks mitkommen, wenn der Erste angeht
 * und wenn die Harmonie angeht, solange niemand eine eigene Leiter gewählt hat. `spur()` nennt die Spur des Geräts.
 */
export function mitTonart(aussen, spur) {
  const { sende = () => {}, schreibweg } = aussen, projekt = () => schreibweg?.projekt?.() ?? null;
  /** Grundton und Leiter des Stücks, wenn sie mit diesen Werten angehen und noch niemand eine eigene Leiter gewählt hat; sonst null. */
  function leiterDesStuecks(werte) {
    const p = projekt(), id = spur();
    if (!p || !id) return null;
    const an = (k) => LEITERNUTZER[k](spurWert(p, id, k) ?? 0), gehtAn = (k) => werte[k] !== undefined && LEITERNUTZER[k](werte[k]) && !an(k);
    // Die Harmonie braucht die Tonart auch, wenn der Tonfang schon läuft: „Gerade gezogen“ bringt ihn chromatisch mit.
    const singt = gehtAn('voice.harmony');
    if (!singt && (!gehtAn('voice.tune') || an('voice.harmony'))) return null;
    const neu = leiterFuer(geltendeTonart(p)), jetzt = p.extensions?.beatgeraete?.liste?.find((g) => g.id === aussen.geraet.id) ?? aussen.geraet, zuletzt = uebernommen.get(id);
    const eigen = Object.keys(neu ?? {}).some((k) => { const w = spurWert(p, id, k) ?? 0; return w !== (presetWert(aussen.artInfo, jetzt, 'schnipsel', k) ?? 0) && w !== zuletzt?.[k]; });
    return neu && (!eigen || (singt && Math.round(spurWert(p, id, 'voice.scale') ?? 0) === CHROMATISCH)) ? neu : null;
  }
  /** Im Zug klingt die Leiter mit dem ersten Wert über null, geschrieben wird sie in derselben Tat wie der Griff: ein Schritt zurück. */
  let zugLeiter = null;
  // Beide Hüllen erben: `aussen` wechselt sein Gerät, und der Schreibweg eines Fensters trägt seine Griffe selbst nur geerbt.
  return { __proto__: aussen,
    sende(b) {
      const stelle = (stand) => { for (const [param, wert] of Object.entries(stand)) { sende({ type: b.type, id: neueId(), stimme: b.stimme, param, wert, seqDeck: b.seqDeck }); liveSetzen(spur(), param, wert); } };
      if (b?.type === 'seqGeraetParam' && Object.hasOwn(LEITERNUTZER, b.param)) {
        const braucht = LEITERNUTZER[b.param](b.wert);
        if (braucht && !zugLeiter) { zugLeiter = leiterDesStuecks({ [b.param]: b.wert }); stelle(zugLeiter ?? {}); }
        // Zurück auf null oder abgebrochen: Die Leiter steht wieder, wie sie gesichert ist.
        else if (!braucht && zugLeiter) { stelle(Object.fromEntries(Object.keys(zugLeiter).map((k) => [k, spurWert(projekt(), spur(), k) ?? 0]))); zugLeiter = null; }
      }
      return sende(b);
    },
    schreibweg: schreibweg && { __proto__: schreibweg,
      tat(rumpf, lokal = null) {
        const w = rumpf?.tat === 'geraetWerte' ? rumpf.werte?.schnipsel : null;
        if (!w || !Object.keys(LEITERNUTZER).some((k) => w[k] !== undefined)) return schreibweg.tat(rumpf, lokal);
        const neu = leiterDesStuecks(w);
        zugLeiter = null;
        if (!neu) return schreibweg.tat(rumpf, lokal);
        uebernommen.set(spur(), neu);
        const mit = { ...rumpf, werte: { ...rumpf.werte, schnipsel: { ...neu, ...w } } };
        return schreibweg.tat(mit, lokal && werteLokal(aussen.geraet, mit));
      },
    } };
}

/** Die Stufe „Chor“ der Wiedergabe. */
const CHOR = 4;
/**
 * Was der Druck auf „Chor“ mitstellt, in derselben Tat: Ein neues Kokytos spielt je Taste einen Schnipsel, einen nach dem andern, und von
 * einem Akkord sänge nur die letzte Taste. Danach spielen die Tasten Töne, mehrere zugleich, und jeder hält, bis man loslässt. Wählt eine Note
 * ihren Schnipsel noch über die Taste, bleibt alles stehen: In „Ton“ sängen alle dieselbe Silbe.
 */
function chorStellung(projekt, spur, wert) {
  const ueberTaste = (projekt?.patterns ?? []).some((m) => (m.notes ?? []).some((n) => n.trackId === spur && !(n.silbe > 0)));
  if (Math.round(wert('slice.mode')) !== 0 || ueberTaste) return {};
  const soll = { 'slice.mode': 1, 'slice.mono': 0, ...(Math.round(wert('slice.hold')) === 1 ? { 'slice.hold': 0 } : {}) };
  return Object.fromEntries(Object.entries(soll).filter(([id, w]) => Math.round(wert(id)) !== w));
}

/** Der erste Schnipsel, in dem jemand kräftig singt, ab 0: Davor liegt oft nur Atem oder ein Anlaut. Ohne Hülle (`welle`) der erste. */
const ersteSilbe = (m, welle) => (m && welle?.hoechst ? Math.max(0, silbenIn(welle, m).findIndex((s) => s.silbe && s.spitze >= 0.3)) : 0);

/** Derselbe Plan mit dem, was die Bilder zur Laufzeit wissen müssen: die Aufnahme und welcher Schnipsel gewählt ist. */
const mitStoff = (stoff, mitStufe, feld) => ({ ...KOKYTOS_PLAN, feld, mitStufe,
  gruppen: KOKYTOS_PLAN.gruppen.map((g) => (g.kennung === 'teil' || g.kennung === 'takt' ? { ...g, r: { ...g.r, stoff } } : g)) });

/** Der Name einer eigenen Aufnahme. */
export function aufnahmeName(jetzt, quelle = Aufnahmequelle.MIKROFON) {
  const zwei = (n) => String(n).padStart(2, '0');
  const tag = `${jetzt.getFullYear()}-${zwei(jetzt.getMonth() + 1)}-${zwei(jetzt.getDate())}`;
  return { datei: `kokytos-${tag}-${zwei(jetzt.getHours())}-${zwei(jetzt.getMinutes())}-${zwei(jetzt.getSeconds())}`, name: `${quelle === Aufnahmequelle.RECHNER ? 'Vom Rechner' : 'Aufnahme'} ${zwei(jetzt.getHours())}:${zwei(jetzt.getMinutes())}` };
}

/** Gilt, solange die Seite offen ist. */
const gesungen = new Map();
/** Was eine Front noch zu sagen hat, deren Fenster schon zu ist, zeigt eine andere offene oder die nächste, die aufgeht. */
const offene = new Set();
let nachricht = '';

/**
 * Die Front von Kokytos.
 * @param {HTMLElement} huelle
 * @param {object} ctx wie `frontAcid`, dazu `holen` (liest Dateien und Hüllkurven der Engine)
 */
export function frontKokytos(huelle, aussen) {
  // `aussen.geraet` wechselt, wenn dieselbe Front ein anderes Gerät zeigt: Es wird bei jedem Griff gefragt.
  const { sende = () => {}, schreibweg, holen } = aussen;
  const ac = new AbortController(), projekt = () => schreibweg?.projekt?.() ?? null;
  let spur = () => null, feld = null, fassung = 0;
  const zeigeSatz = (satz) => feld?.sage(satz);
  const sage = (satz) => { if (!ac.signal.aborted) zeigeSatz(satz); else if (offene.size) [...offene].at(-1)(satz); else nachricht = satz; };
  /** Das Tempo des Sequenzers, der diese Spur spielt: der globale oder der eines Decks. */
  const tempo = () => bpmVon(projekt(), adresseVonSpur(projekt(), spur())?.seqDeck ?? 'global');

  const ctx = mitTonart(aussen, () => spur());

  const frage = fragt(sende);

  // ── Spielen ─────────────────────────────────────────────────────────────────────────────────────────────────
  let haelt = null, tasteNr = 7300;
  function lasse(t) {
    clearTimeout(t.uhr);
    const b = seqNoteAus(neueId(), t.a.stimme, t.note, t.nr, t.a.seqDeck);
    if (!t.a.seqDeck) b.seqDeck = null;
    sende(b);
  }
  /** Wie lange ein Tipp nachklingt: so lange wie der Schnipsel, damit man ihn ganz hört. */
  function tippDauer(note) {
    const m = stoffe(), wert = werte;
    if (!m || !wert) return TIPP_MS;
    if (Math.round(wert('slice.mode')) === 2) return TIPP_HOECHST_MS;
    const n = m.grenzen.length, i = Math.round(wert('slice.mode')) === 1 ? Math.round(wert('slice.select')) - 1 : (((note - ERSTE_TASTE) % n) + n) % n;
    const [von, bis] = stueck(m.grenzen, Math.min(n - 1, Math.max(0, i)), m.frames);
    return Math.min(TIPP_HOECHST_MS, Math.max(TIPP_MS, 1000 * (bis - von) / m.rate));
  }
  /** Hält eine Taste; `null` lässt los. Ein kurzer Tipp spielt seinen Schnipsel zu Ende, `sofort` schneidet ihn ab. */
  function spiele(note, sofort = false) {
    if (haelt) {
      const t = haelt, lag = performance.now() - t.seit;
      haelt = null;
      if (note !== null || sofort || lag >= TIPP_MS) lasse(t);
      else { clearTimeout(t.uhr); t.uhr = setTimeout(() => lasse(t), Math.max(0, tippDauer(t.note) - lag)); }
    }
    if (note === null) return;
    const a = adresseVonSpur(projekt(), spur());
    if (!a) return;
    tasteNr = tasteNr === 7300 ? 7301 : 7300;
    const b = seqNoteAn(neueId(), a.stimme, note, 100, tasteNr, a.seqDeck);
    if (!b) return;
    if (!a.seqDeck) b.seqDeck = null;
    sende(b);
    const t = { a, note, nr: tasteNr, seit: performance.now() };
    t.uhr = setTimeout(() => { if (haelt === t) haelt = null; lasse(t); }, HALTEN_MS);
    haelt = t;
  }

  // ── Schreiben ───────────────────────────────────────────────────────────────────────────────────────────────
  /** Dieselbe Aufnahme bleibt dasselbe Objekt, solange das Projekt dasselbe ist (Fahrten fragen je Bild). */
  let letztes = { p: undefined, spur: undefined, m: null };
  function stoffe() {
    const p = projekt(), id = spur();
    if (p !== letztes.p || id !== letztes.spur) letztes = { p, spur: id, m: p && id ? materialVon(p, id) : null };
    return letztes.m;
  }
  let werte = null;
  function schreibe(wunsch, lokal, ziel = aussen.geraet) {
    const auftrag = schreibweg?.tat?.({ tat: 'geraetMaterial', geraet: ziel.id, ...wunsch }, materialLokal(ziel.rollen?.find((r) => r.spur)?.spur ?? spur(), lokal));
    return Promise.resolve(auftrag).catch((e) => { sage(`Nicht gesichert: ${e?.message ?? e}`); throw e; });
  }
  /** Was ein Fenster im Dokument außer Anfang und Länge trägt. */
  const GANZES_FENSTER = Object.freeze({ einblendFrames: 0, ausblendFrames: 0, einblendKurve: 'linear', ausblendKurve: 'linear' });
  /** Eine Grenze kommt dazu, fällt oder das Fenster wandert: Zählen die Schnipsel danach anders, wandern die Silben der Noten in derselben
   * Fassung mit. Sonst bleibt es bei der kleinen Tat. */
  function schreibeSchnitt(wunsch, lokal) {
    // Ein Fenster `null` ist die ganze Datei, `undefined` lässt es, wie es ist.
    const m = stoffe(), a = lokal.ausschnitt, neu = m && { ab: a === undefined ? m.ab : a?.anfang ?? 0, frames: a === undefined ? m.frames : a?.laenge ?? m.dateiFrames, grenzen: lokal.schnipsel ?? m.grenzen };
    const um = neu && schreibweg?.dokument ? silbenNach(projekt(), spur(), m, neu) : null;
    if (!um) return schreibe(wunsch, lokal);
    const schnitt = materialLokal(spur(), { ...lokal, ausschnitt: a ? { ...GANZES_FENSTER, abtastrate: m.rate, ...a } : a });
    return Promise.resolve(schreibweg.dokument((p) => um(schnitt(p)))).catch((e) => { sage(`Nicht gesichert: ${e?.message ?? e}`); throw e; });
  }
  function live(grenzen) {
    const a = adresseVonSpur(projekt(), spur());
    if (!a) return;
    sende({ type: 'seqGeraetSchnipsel', id: neueId(), stimme: stimmwahl(a.stimme), schnipsel: grenzen, seqDeck: a.seqDeck ?? null });
  }

  // ── Der Reihe nach ─────────────────────────────────────────────────────────────────
  /** Die Taste am Kopf von „Schnipsel“: Im bearbeiteten Muster singt jeder Anschlag den nächsten Schnipsel (`silbenreihe.js`). */
  let reihe = null;
  const amMuster = () => reiheAm(projekt(), schreibweg?.musterId?.() ?? null, spur(), stoffe()?.grenzen.length ?? 0);
  function zeigeReihe() {
    if (!reihe) return;
    const art = amMuster(), knopf = reihe.knoepfe.get('reihe'), spielart = Math.round(werte?.('slice.mode') ?? 0);
    const zaehlt = spielart === 0 && (stoffe()?.grenzen.length ?? 0) > 1 && anschlaege(projekt(), schreibweg?.musterId?.() ?? null, spur()).length > 0;
    reihe.element.style.display = spielart === 1 || zaehlt ? '' : 'none';
    reihe.setze(art === 'reihe' ? 'reihe' : null);
    knopf.disabled = !stoffe() || !schreibweg?.dokument;
    knopf.title = art === 'reihe' ? 'Der Reihe nach: Jeder Anschlag singt den nächsten Schnipsel. Noch einmal drücken nimmt die Silben von den Noten.'
      : art === 'eigene' ? 'Der Reihe nach: Zählt die Silben dieser Noten neu, die erste singt den ersten Schnipsel.'
        : 'Der Reihe nach: Jeder Anschlag im Muster singt den nächsten Schnipsel';
  }
  function schalteReihe() {
    const muster = schreibweg?.musterId?.() ?? null, m = stoffe(), art = amMuster();
    if (!m || !muster) return;
    if (!anschlaege(projekt(), muster, spur()).length) { sage('Auf dieser Spur stehen in diesem Muster noch keine Noten.'); return; }
    Promise.resolve(schreibweg.dokument(reiheSetzen(muster, spur(), art === 'reihe' ? 0 : m.grenzen.length))).catch((e) => sage(`Nicht gesichert: ${e?.message ?? e}`));
    zeigeReihe();
  }

  // ── Der Satz im Muster ──────────────────────────────────────────────────────────────────────────────────────
  /** Mehrere Muster in einem Satz: beide mit Namen, ab dem dritten zählt er. */
  const nenne = (l, rest) => (l.length > 2 ? `${l[0].name} und noch ${l.length - 1} ${rest}` : l.map((m) => m.name).join(' und '));
  /** Nach dem Einsingen: Die Aufnahme gehört der Spur, also spielen auch die anderen Muster jetzt diese. `schritte`: so oft Strg + Z holt die vorige. */
  function auchDort(schritte) {
    const l = andereMuster(projekt(), schreibweg?.musterId?.() ?? null, spur());
    return l.length ? ` ${nenne(l, 'andere')} ${l.length > 1 ? 'spielen' : 'spielt'} jetzt auch diese Aufnahme. ${schritte > 1 ? 'Zweimal ' : ''}Strg + Z holt die vorige.` : '';
  }
  /** Ist das Muster für die Zeile gewachsen, läuft es in der Kette länger: Das sagt der Satz. */
  const gewachsen = (laenge, vorher) => (laenge > vorher ? ` Das Muster hat jetzt ${(laenge / 3840).toLocaleString('de-DE')} ${laenge === 3840 ? 'Takt' : 'Takte'}.` : '');
  /** Gehört das Muster zu dem Sequenzer, der diese Spur spielt? Ein Fenster bleibt offen, wenn das Studio auf ein Deck wechselt. */
  function eigenesMuster(id) {
    const p = projekt(), wem = p?.patterns?.find((m) => m.id === id)?.ownerId, haelt = [p?.globalSequencer, ...(p?.decks ?? [])].find((s) => s?.trackIds?.includes(spur()));
    return !wem || !haelt || haelt.id === wem;
  }
  /** Ob der Notenknopf (mit `melodie` die Taste daneben) darf, und was er sagt: Eigene Noten überschreibt er nie, einen gelegten Satz schon. */
  function legbar(melodie = false) {
    const id = schreibweg?.musterId?.() ?? null, da = id ? (schreibweg.noten?.(id) ?? []).filter((n) => n.trackId === spur()) : [], art = Math.round(werte?.('slice.mode') ?? 0);
    const warum = !id || !schreibweg.dokument || !eigenesMuster(id) ? 'Hier ist kein Muster offen.' : art === 2 && !melodie ? 'In der Schleife läuft die Aufnahme als Ganzes.'
      : da.length && !istSatz(da) ? 'Auf dieser Spur stehen in diesem Muster schon Noten.' : '';
    const satz = melodie ? (warum ? `Als Melodie legen geht hier nicht: ${warum}` : ALS_MELODIE) : warum ? `Ins Muster legen geht hier nicht: ${warum}` : da.length ? 'Neu ins Muster legen: Der Satz, der dort liegt, weicht' : INS_MUSTER;
    return { geht: !warum, neu: !warum && da.length > 0, satz };
  }
  /** Ein Griff, ein Schritt zurück: Noten und die Länge des Musters; in „Ton“ nennt jede ihren Schnipsel. `frisch`: die Hülle einer eben
   * gesungenen Aufnahme, deren Welle die Fläche noch liest; ihr Satz löst den vorigen ab. */
  function lege(frisch = null) {
    const m = stoffe(), p = projekt(), musterId = schreibweg?.musterId?.() ?? null, muster = p?.patterns?.find((x) => x.id === musterId);
    if (!m || !muster || !legbar().geht) return;
    const art = Math.round(werte('slice.mode')), stelle = gesungen.get(m.pfad), dort = stelle?.muster === musterId ? stelle : null;
    const was = { ...m, bpm: tempo(), art, welle: frisch ?? feld?.stoff.welle(), musterTicks: muster.length.tick, ersteTaste: ERSTE_TASTE };
    const s = satzNoten({ ...was, ...satzLage({ ...was, dort }) });
    const tat = satzLegen({ musterId, spur: spur(), ...s, lauf: crypto.randomUUID() });
    const auch = frisch ? auchDort(2) : '', mehr = gewachsen(s.laenge, muster.length.tick);
    try {
      Promise.resolve(schreibweg.dokument(tat)).catch((e) => sage(`Nicht gesichert: ${e?.message ?? e}`));
      sage(s.fehlen ? `${s.fehlen} ${s.fehlen === 1 ? 'Silbe passt' : 'Silben passen'} nicht mehr ins Muster.${mehr}${auch}`
        : frisch ? `Der neue Satz liegt im Muster.${mehr}${auch || ' Zweimal Strg + Z holt den vorigen.'}`
          : `${s.noten.length} ${s.noten.length === 1 ? 'Silbe liegt' : 'Silben liegen'} ${dort ? dort.wo : 'im Muster'}.${mehr}`);
    } catch (e) { sage(e?.message ?? String(e)); }
  }

  // ── Die Zeile als Melodie ───────────────────────────────────────────────────────────────────────────────────
  /** Was in der Aufnahme gesungen wird, in Sekunden der Datei: einmal gelesen, gleich nach dem Laden, damit der Druck auf nichts wartet. */
  let gehoert = null, hoertUhr = 0;
  function hoereHin(m) {
    const von = m.ab / m.rate, bis = (m.ab + m.frames) / m.rate;
    if (gehoert?.pfad === m.pfad && gehoert.von <= von + 1e-3 && gehoert.bis >= bis - 1e-3) return gehoert.zeile;
    const diese = gehoert = { pfad: m.pfad, von, bis, zeile: null }, dort = (l) => l.map((s) => ({ ...s, von: s.von + von, bis: s.bis + von }));
    diese.zeile = Promise.all([stimmAuftrag({ umfang: 'lesen', pfad: m.pfad, vonS: von, bisS: bis, wahl: { grundton: null } }, { token: token(), gilt: () => gehoert === diese && !ac.signal.aborted }), schlaege(m.pfad, von, bis)])
      .then(([e, alle]) => { const z = e && silbenAus(e.befund.linie, alle.map((x) => ({ ...x, s: x.s - von }))); return z && { ...z, silben: dort(z.silben) }; });
    diese.zeile.catch(() => { if (gehoert === diese) gehoert = null; });
    return diese.zeile;
  }
  function hoereVorab() {
    clearTimeout(hoertUhr);
    hoertUhr = setTimeout(() => { const m = stoffe(); if (m && !ac.signal.aborted && !nimmt && legbar(true).geht && Math.round(werte('slice.mode')) !== 2) hoereHin(m).catch(() => {}); }, HOERT_NACH_MS);
  }
  /** Wie Kokytos eine Melodie singt: die Kehle bleibt, der Vokal hält, solange die Note liegt, und Töne darunter singen mit. Die Tasten spielen
   * weiter Schnipsel; was eine Note singt, sagt ihre Silbe. */
  const SINGT = Object.freeze({ 'slice.hold': 0, 'slice.mono': 0, 'slice.reverse': 0 });
  /** So viel von seinem eigenen Schwanken behält der Gesang dabei, solange „Natur“ noch niemand gestellt hat: Er liegt ruhiger auf seinen
   * Noten, ein Vibrato bleibt. „Tonfang“ zöge auch die Tasten auf eine Leiter. */
  const RUHIG = 0.6;
  /**
   * Legt die gesungene Zeile als Noten: ein Griff, ein Schritt zurück. Die Aufnahme wird an ihren Silben geschnitten, Kokytos singt, und
   * jede Silbe liegt auf ihrem Ton in der Tonart des Stücks; `halbtoene` lässt die Töne, wie sie gesungen sind. `frisch`: gleich nach dem
   * Einsingen; dann bleibt Gesprochenes auf den Tasten.
   */
  async function melodie({ halbtoene = false, frisch = false } = {}) {
    const m = stoffe(), musterId = schreibweg?.musterId?.() ?? null, ziel = aussen.geraet;
    if (!m || !legbar(true).geht) return false;
    let z = null, welle = frisch ? null : feld?.stoff.welle();
    const warte = setTimeout(() => feld?.laedt('Die Zeile wird gehört …'), 120);
    // Eine eben gesungene Aufnahme liest die Fläche noch; ohne ihre Hülle wüsste niemand, wo der erste Vokal liegt.
    try { [z, welle] = await Promise.all([hoereHin(m), welle ?? huelleVon(m.pfad, m.ab / m.rate, (m.ab + m.frames) / m.rate, 8192)]); } catch (e) { sage(e?.message ?? String(e)); return false; } finally { clearTimeout(warte); feld?.laedt(''); }
    const p = projekt(), jetzt = stoffe(), muster = p?.patterns?.find((x) => x.id === musterId), neu = legbar(true);
    if (!z || ziel !== aussen.geraet || jetzt?.pfad !== m.pfad || jetzt.ab !== m.ab || jetzt.frames !== m.frames || schreibweg.musterId() !== musterId || !neu.geht) return false;
    const schnitt = z.stimmhaft < EINE_STIMME ? null : schnittAus(z.silben, m);
    if (!schnitt) { sage(`Hier singt keine einzelne Stimme. Die Schnipsel liegen auf den Tasten.${frisch ? auchDort(1) : ''}`); return false; }
    if (frisch && z.gesprochen) { sage(`Das ist gesprochen. „Melodie“ macht trotzdem Töne daraus.${auchDort(1)}`); return false; }
    // Ein Stück ohne Töne hat noch keine Tonart. Die Zeile, die hier gleich weicht, zählt nicht mit.
    const uebrig = neu.neu ? { ...p, patterns: p.patterns.map((x) => (x === muster ? { ...x, notes: x.notes.filter((n) => n.trackId !== spur()) } : x)) } : p;
    const { silben } = schnitt, tonart = halbtoene ? null : geltendeTonart(uebrig), eigene = () => tonartVorschlaege(toeneIn(silben, null).toene.map((pitch, i) => ({ pitch, dauer: 1920 * silben[i].dauer })))[0] ?? null;
    const { toene, versatz } = toeneIn(silben, halbtoene ? null : tonart ?? eigene()), stelle = gesungen.get(m.pfad), dort = stelle?.muster === musterId ? stelle : null;
    const was = { ...m, ...schnitt, toene, bpm: tempo(), art: 1, gesungen: true, welle, musterTicks: muster.length.tick, ersteTaste: ERSTE_TASTE };
    const s = satzNoten({ ...was, ...satzLage({ ...was, dort }) }), stufe = (k) => Math.round(werte(k));
    // Die Schleife kennt keine Silben, und nur „Stimme“ und „Synth“ singen.
    const anders = Object.fromEntries(Object.entries({ ...SINGT, 'slice.mode': stufe('slice.mode') % 2, 'slice.stretch': Math.max(2, stufe('slice.stretch')) }).filter(([k, w]) => stufe(k) !== w)), id = spur(), lauf = crypto.randomUUID();
    if (stufe('slice.stretch') <= 2 && (werte('voice.natural') ?? 1) === 1) anders['voice.natural'] = RUHIG;
    // Schnitt und Fenster gehören der Spur, ohne Klang je Muster auch die Regler. Was ein anderes Muster auf Tasten oder in der Schleife spielt,
    // klänge danach anders.
    const ruehrtAn = schnitt.ab !== m.ab || schnitt.grenzen.join() !== m.grenzen.join() || (Object.keys(anders).length > 0 && !traegtMusterKlang(p));
    const dagegen = frisch || !ruehrtAn ? [] : andereMuster(p, musterId, id).filter((x) => !x.worte);
    if (dagegen.length) { sage(`In ${nenne(dagegen, 'anderen')} spielt diese Aufnahme schon. Leg die Melodie auf ein zweites Kokytos.`); return false; }
    const fassung = (q) => {
      const geraet = q.extensions?.beatgeraete?.liste?.find((g) => g.id === ziel.id) ?? ziel, wunsch = { werte: { schnipsel: anders } };
      // In den anderen Mustern singt jede Note weiter ihr Stück. Nach dem Einsingen bleibt es bei der Nummer: Die dritte Silbe singt die dritte der neuen Zeile.
      const mit = frisch ? null : silbenNach(q, id, materialVon(q, id) ?? m, schnitt);
      const geschnitten = materialLokal(id, { schnipsel: schnitt.grenzen, ...(schnitt.ab === m.ab ? {} : { ausschnitt: { ...GANZES_FENSTER, abtastrate: m.rate, anfang: schnitt.ab, laenge: schnitt.frames } }) })(mit ? mit(q) : q);
      const singt = !Object.keys(anders).length ? geschnitten : (traegtMusterKlang(q) ? musterWerteLokal(geraet, musterId, wunsch) : werteLokal(geraet, wunsch))(geschnitten);
      return satzLegen({ musterId, spur: id, ...s, lauf })(singt);
    };
    try {
      Promise.resolve(schreibweg.dokument(fassung)).catch((e) => sage(`Nicht gesichert: ${e?.message ?? e}`));
      const weit = Math.round(versatz), wohin = halbtoene ? 'auf Halbtönen' : tonart ? `in ${tonartName(tonart)}` : 'im Muster', fehlen = s.fehlen + z.silben.length - silben.length, auch = frisch ? auchDort(2) : '';
      const mehr = gewachsen(s.laenge, muster.length.tick);
      const satz = fehlen ? `${fehlen} ${fehlen === 1 ? 'Silbe passt' : 'Silben passen'} nicht mehr ins Muster.${mehr}${auch}`
        : frisch && neu.neu ? `Die neue Zeile liegt im Muster.${mehr}${auch || ' Zweimal Strg + Z holt die vorige.'}`
        : `${s.noten.length} ${s.noten.length === 1 ? 'Silbe' : 'Silben'} ${wohin}${weit ? `, ${Math.abs(weit)} ${Math.abs(weit) === 1 ? 'Halbton' : 'Halbtöne'} ${weit > 0 ? 'höher' : 'tiefer'} als gesungen` : ''}.${mehr}${auch}`;
      sage(satz);
      // Gleich nimmt die Notenrolle dieser Leiste den Platz: Der Satz geht mit.
      huelle.dispatchEvent(new CustomEvent('seq-notenrolle', { bubbles: true, detail: { ...abgriffVonSpur(p, id), satz, warnt: fehlen > 0 } }));
    } catch (e) { sage(e?.message ?? String(e)); return false; }
    return true;
  }

  // ── Eine Aufnahme laden ─────────────────────────────────────────────────────────────────────────────────────
  const lies = async (weg) => { const r = await holen(weg); if (!r.ok) throw Error(r.status === 404 ? 'Diese Datei ist nicht zu lesen.' : `Die Engine antwortet mit ${r.status}.`); return r; };
  /** Die Schläge und Silben zwischen zwei Stellen der Datei (Sekunden), je mit ihrer Stärke (1 bis 255). */
  async function schlaege(pfad, von, bis) {
    const d = await (await lies(`/schnitt-slices?pfad=${encodeURIComponent(pfad)}&empfindlichkeit=0.85&von_s=${von}&bis_s=${bis}`)).json();
    return (d.einsaetze ?? []).map((s, i) => ({ s, staerke: d.staerken?.[i] ?? 255 }));
  }
  /** Die Hülle der Datei zwischen zwei Stellen (Sekunden). */
  const huelleVon = async (pfad, von, bis, spalten) => huelleAus(liesAusschnitt(await (await lies(`/wellen-ausschnitt?pfad=${encodeURIComponent(pfad)}&von_s=${von}&bis_s=${bis}&spalten=${spalten}`)).arrayBuffer()));
  /**
   * Eine eben gesungene Zeile (`frisch`) steht gleich als Melodie im Muster, wo ihre Spur leer ist oder die vorige Zeile liegt. Sonst: Steht
   * dort noch der Satz der vorigen Aufnahme, sängen die neuen Silben in seinem Rhythmus. Dann nimmt sie wenigstens seinen Platz ein; eine
   * gewählte Datei kann etwas anderes sein, da steht nur, was zu tun ist.
   */
  async function satzFolgt(frisch, ziel, eben) {
    if (frisch && ziel === aussen.geraet && await melodie({ frisch: true })) return '';
    const m = stoffe(), welle = frisch && m && legbar().neu ? await huelleVon(m.pfad, m.ab / m.rate, (m.ab + m.frames) / m.rate, 8192) : null;
    if (ziel !== aussen.geraet) return '';
    const { geht, neu } = legbar(), auch = eben && !(frisch && geht) ? auchDort(1) : '';
    if (!neu) { if (auch) sage(auch.trim()); } else if (welle) lege(welle); else sage(`Im Muster liegt noch der alte Satz. Die Note legt den neuen.${auch}`);
    return auch;
  }
  /**
   * Liest eine Datei, wählt ihr Fenster, schneidet an den Schlägen und schreibt alles als eine Tat an das Gerät `ziel`; sagt, ob sie dort
   * liegt. `gesungen`: Sie ist eine Zeile und will ins Muster. Was vom Rechner kommt, liegt auf den Tasten; Noten macht daraus erst ein
   * Druck.
   */
  async function lade({ pfad, name, bpm = 0, eigene = false, ausStueck = null, gesungen: zeile = false, ziel = aussen.geraet }) {
    let rest = 0;
    feld?.laedt(`„${name}“ wird geschnitten …`);
    try {
      const kopf = await (await lies(`/wellenform-datei?kopf=true&pfad=${encodeURIComponent(pfad)}`)).json(), rate = kopf.abtastrate, frames = kopf.frames;
      if (!(rate > 0) || !(frames > 0)) throw Error('In dieser Datei ist kein Ton.');
      const huelle = await huelleVon(pfad, 0, frames / rate, 2048);
      if (!huelle?.hoechst) throw Error('Diese Aufnahme ist still.');
      const f = fensterAus(huelle, { rate, frames, bpm, eigene }), alle = await schlaege(pfad, f.ab / rate, (f.ab + f.frames) / rate);
      const wunsch = { quelle: { pfad, name } };
      if (f.ab > 0 || f.frames < frames) wunsch.ausschnitt = { anfang: f.ab, laenge: f.frames };
      if (alle.length) wunsch.einsaetze = kraeftigste(alle, vorgabeZahl(alle) - 1);
      if (ausStueck ? projekt()?.id !== ausStueck : ac.signal.aborted) return false;
      if (zeile && !ac.signal.aborted) hoereHin({ pfad, rate, ...f }).catch(() => {});
      await schreibe(wunsch, {}, ziel);
      if (f.rest) rest = Math.floor(f.frames / rate);
    } finally { feld?.laedt(''); }
    const auch = await satzFolgt(zeile, ziel, ausStueck !== null);
    if (rest) sage(`${auch} Die ersten ${rest} Sekunden liegen auf den Tasten. Den Rest holst du unten am Streifen.`.trim());
    return true;
  }
  const versuche = (tat) => tat.catch((e) => sage(e?.message ?? String(e)));

  // ── Aufnehmen ───────────────────────────────────────────────────────────────────────────────────────────────
  /**
   * `null`, `'fragt'` oder `{ nr, quelle, pfad, name, ziel, stueck, dort, offen, luecken, klang, laeuft, geschrieben, ab, uhr }`, solange
   * aufgenommen wird.
   */
  let nimmt = null;
  /** Ein Mikrofon, das Kokytos geöffnet hat, geht danach wieder zu; eines aus den Einstellungen bleibt offen. `neu`: erst fragen, welches, auch
   * wenn eines vom letzten Mal feststeht. */
  async function beginne(knopf, neu) {
    nimmt = 'fragt';
    try { await klaereMikrofon(frage, { knopf, neu, sage, nimm: (g, eigenes) => { nimmt = 'fragt'; return starte(g, eigenes); } }); }
    catch (e) { sage(e?.message ?? String(e)); }
    finally { if (nimmt === 'fragt') nimmt = null; }
  }
  async function starte(mikrofon, eigenes, quelle = Aufnahmequelle.MIKROFON) {
    const ziel = aussen.geraet, stueck = projekt()?.id;
    let offen = false;
    try {
      if (mikrofon) { await oeffneMikrofon(frage, mikrofon); offen = eigenes; }
      const { datei, name } = aufnahmeName(new Date(), quelle), antwort = await frage(recStart(neueId(), datei, quelle)), seit = performance.now();
      /** Die gehörte Stelle im Muster, zurückgerechnet auf den Anfang der Aufnahme; null, solange der Beat steht. */
      const stelle = () => {
        const o = aussen.ort?.aktuell?.(), bpm = tempo();
        return o?.spielt && o.klingt && Number.isFinite(o.klingtTick) ? { muster: o.klingt, tick: o.klingtTick - (performance.now() - seit) / 1000 * bpm * 16, bpm } : null;
      };
      const lauf = { nr: antwort.aufnahmeId ?? null, quelle, pfad: antwort.pfade?.at(-1), name, ziel, stueck, dort: stelle(), offen, luecken: 0, klang: false, laeuft: false, geschrieben: false, uhr: setTimeout(() => { void beende(); }, AUFNAHME_MS) };
      lauf.ab = beobachteEreignisse((e) => {
        lauf.geschrieben ||= lauf.nr !== null && e.aufnahmeId === lauf.nr;
        if (e.type !== Ereignis.STATUS) return undefined;
        const gehoert = quelle === Aufnahmequelle.RECHNER ? e.rechner : e.mic;
        lauf.dort ??= stelle();
        lauf.luecken = gehoert?.luecken ?? lauf.luecken;
        lauf.klang ||= gehoert?.pegel?.gehalten >= UNHOERBAR;
        feld?.pegel(Math.max(0, Number(gehoert?.pegel?.spitze) || 0));
        // Auch die rote Lampe im Studiokopf beendet sie. Dann geht es weiter wie nach „Fertig“.
        if (lauf.nr !== null && e.audio?.aufnahmeId === lauf.nr) { lauf.laeuft = true; passtSelbstAuf(lauf.nr); } else if (lauf.laeuft && e.audio) void beende(true, false, true, e.audio.neuaufbau?.laeuft === true);
        return undefined;
      });
      nimmt = lauf;
      passtSelbstAuf(lauf.nr);
      feld?.nimmtAuf(quelle);
      if (ac.signal.aborted) void beende(false);
    } catch (e) { nimmt = null; if (offen) void schliesseMikrofon(frage); sage(e?.message ?? String(e)); }
  }
  /** Wartet, bis die Datei dieser Aufnahme zu ist. Dann nennt die Engine ihre Nummer: in der Antwort auf das Beenden und, für jedes Fenster, in
   * `aufnahmeGeprueft`. Fiel das Ausgabegerät weg, nennt sie keine; dann genügt die Frist. */
  const geschriebenIst = (nr) => new Promise((ja) => {
    const uhr = setTimeout(() => fertig(), GESCHRIEBEN_MS), ab = beobachteEreignisse((e) => { if (e.aufnahmeId === nr) fertig(); return undefined; });
    function fertig() { clearTimeout(uhr); ab(); ja(); }
  });
  /** Beendet die eigene Aufnahme (nie eine fremde: Sie hat eine andere Nummer) und legt sie auf die Tasten. */
  async function beende(behalten = true, fensterZu = false, schonZu = false, gewechselt = false) {
    const { nr, quelle, name, ziel, stueck, dort, offen, luecken, klang, geschrieben, ab, uhr } = nimmt, bekannt = nimmt.pfad;
    nimmt = null;
    clearTimeout(uhr);
    ab();
    feld?.nimmtAuf(null);
    try {
      const antwort = await (schonZu ? Promise.resolve({ pfade: [bekannt] }) : frage(recStop(neueId(), nr))).finally(() => { if (offen) void schliesseMikrofon(frage); }), pfad = antwort.pfade?.at(-1);
      // Hat die Lampe eine stille Aufnahme beendet, gibt es keine Datei, und den Satz dazu bekam die Lampe.
      if (schonZu && quelle === Aufnahmequelle.RECHNER && !klang) { sage('Es war nichts zu hören.'); return; }
      if (pfad && dort) gesungen.set(pfad, { ...dort, wo: quelle === Aufnahmequelle.RECHNER ? 'dort, wo es klang' : 'dort, wo du gesungen hast' });
      if (!behalten || !pfad) return;
      // Aus dem Bericht nimmt die Engine sie, bevor ihre Datei zu Ende geschrieben ist.
      if (schonZu && !geschrieben) { feld?.laedt(`„${name}“ wird geschnitten …`); await geschriebenIst(nr); }
      const liegt = await lade({ pfad, name, eigene: true, ausStueck: stueck, gesungen: quelle === Aufnahmequelle.MIKROFON, ziel });
      if (luecken) sage(`Der Rechner kam nicht nach: An ${luecken} ${luecken === 1 ? 'Stelle' : 'Stellen'} fehlt Ton. Nimm es am besten noch einmal auf.`);
      if (fensterZu || gewechselt) sage(`${fensterZu ? 'Das Fenster ging zu' : 'Das Ausgabegerät hat gewechselt'}, da endete die Aufnahme. Sie liegt ${liegt ? 'auf den Tasten' : 'unter „Eigene Aufnahmen“'}.`);
    } catch (e) { sage(e?.message ?? String(e)); }
  }
  function nimmAuf(knopf, quelle, neu = false) {
    if (nimmt === 'fragt') return;
    if (nimmt) { if (!neu) void beende(); return; }
    if (quelle !== Aufnahmequelle.RECHNER) { void beginne(knopf, neu); return; }
    nimmt = 'fragt';
    void starte(null, false, quelle);
  }

  // ── Zusammenbau ─────────────────────────────────────────────────────────────────────────────────────────────
  /** Blendet ab, was in dieser Stellung nichts bewirkt. Sätze einer Fahrt oder eines Fehlers am Knopf bleiben stehen. */
  function zeigeRuhende(platz, h) {
    for (const [id, warum] of Object.entries(KOKYTOS_RUHT)) {
      const e = h.griff(id)?.element ?? platz.querySelector(`[data-knopf$="/${id}"]`), satz = warum(h.wert);
      if (!e) continue;
      e.dataset.wirkt = satz ? 'nein' : 'ja';
      if (e.dataset.fahrt !== undefined || e.dataset.fehler !== undefined) continue;
      if (satz) e.title = satz; else e.removeAttribute('title');
    }
  }
  /** „Chor“ singt Akkorde: Der Druck stellt die Tasten darauf ein und sagt, wie es weitergeht. */
  function mitStufe(id, w) {
    if (id !== 'slice.stretch' || w !== CHOR || !werte) return null;
    const mit = chorStellung(projekt(), spur(), werte), dann = (k) => Math.round(mit[k] ?? werte(k));
    // Was angeklickt ist, gilt; sonst die erste Silbe, die man hört.
    if (mit['slice.mode'] === 1) { const i = stoff.gewaehlt() || ersteSilbe(stoffe(), stoff.welle()); if (i + 1 !== dann('slice.select')) mit['slice.select'] = i + 1; }
    if (stoffe()) sage(dann('slice.mode') === 1 && dann('slice.mono') === 0 ? 'Halte einen Akkord: Der Chor singt den gewählten Schnipsel.' : 'Für Akkorde stell „Ton“ und „mehrstimmig“ ein.');
    return mit;
  }
  /** Die Bilder der Module fragen immer dieses Objekt; das Feld dahinter entsteht erst mit dem Instrument. */
  const stoff = { welle: () => feld?.stoff.welle() ?? null, material: stoffe, gewaehlt: () => feld?.stoff.gewaehlt() ?? 0 };
  const front = frontAcid(huelle, ctx, {
    klasse: 'gf-kokytos',
    regler(platz, hilfen) {
      spur = hilfen.spurId;
      const teil = baueInstrument(platz, ctx, mitStoff(stoff, mitStufe, (vorn, h) => {
        werte = h.wert;
        feld = baueSchnipselfeld(vorn, {
          material: stoffe, wert: h.wert, stelle: h.stelle, farben: h.farben, holen, signal: h.signal,
          quelle: () => abgriffVonSpur(projekt(), spur()), bpm: tempo,
          schreibe: (wunsch, lokal) => { void schreibeSchnitt(wunsch, lokal).catch(() => {}); }, live, spiele, anspielen: () => anspielenAn(aussen.geraet.id),
          schlaege: (m) => schlaege(m.pfad, m.ab / m.rate, (m.ab + m.frames) / m.rate),
          waehle: aufnahmewahlDa() ? (knopf) => { const ziel = aussen.geraet; waehleAufnahme({ knopf, titel: `Aufnahme für ${ziel.name}`, waehle: (w) => void versuche(lade({ ...w, ziel })) }); } : null,
          nimmAuf: aussen.sende ? nimmAuf : null, legbar, lege, melodie: (halbtoene) => { void melodie({ halbtoene }); },
          // Die Bilder der Module malen neu, wenn sich ein gelesener Wert ändert: Der Zähler steht für die Aufnahme.
          beiStoff: () => { fassung += 1; liveSetzen(spur(), 'schnipsel.fassung', fassung); hoereVorab(); },
          // Ohne Aufnahme formen die Regler nichts: Kurven und Knöpfe treten zurück, bis eine da ist (`geraet-wand.css`).
          beiLeer: (leer) => { platz.querySelector('.gi-wand')?.toggleAttribute('data-leer', leer); },
        });
        h.signal.addEventListener('abort', () => feld.zerstoere(), { once: true });
        const { zeige } = feld;
        return { ...feld, zeige() { zeige(); zeigeRuhende(platz, h); zeigeReihe(); } };
      }), { ...hilfen, kopfteil(kopf, gruppe) {
        hilfen.kopfteil?.(kopf, gruppe);
        if (gruppe.kennung !== 'teil') return;
        reihe = umschalter(kopf, { beschriftung: 'Text', klasse: 'gi-wahl', wert: null, beiWahl: schalteReihe, eintraege: [{ wert: 'reihe', symbol: 'klingefolge', beschriftung: 'Der Reihe nach' }] });
        zeigeReihe();
      } });
      teil.element.style.gridTemplateRows = 'minmax(132px, 1.25fr) minmax(141px, 1fr)';
      teil.element.style.rowGap = '3px';
      const flaeche = teil.element.querySelector('.gi-feld');
      flaeche.style.borderRadius = '3px 3px 0 0';
      flaeche.style.boxShadow = 'inset 0 -1px 0 var(--gi-gitter)';
      return teil;
    },
  });

  const abmelden = nimmtDateien(huelle, {
    wort: () => (nimmt ? { nein: 'Erst die Aufnahme beenden' } : `Aufnahme für ${aussen.geraet.name}`),
    nimm() { const ziel = aussen.geraet; return (datei) => { void versuche(lade({ ...datei, ziel })); }; },
  });
  offene.add(zeigeSatz);
  if (nachricht) { zeigeSatz(nachricht); nachricht = ''; }
  const zerstoere = front.zerstoere?.bind(front);
  return { ...front, zerstoere() {
    if (haelt) { lasse(haelt); haelt = null; }
    offene.delete(zeigeSatz);
    abmelden();
    clearTimeout(hoertUhr);
    if (nimmt && nimmt !== 'fragt') void beende(true, true);
    ac.abort();
    zerstoere?.();
  } };
}
