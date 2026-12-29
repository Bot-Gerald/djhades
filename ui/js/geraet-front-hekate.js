// Die Front von Hekate, dem großen Satz: Chor, Streicher und Blech auf einem Griff.
//
// Links groß das Dreieck der drei Chöre: Ein Griff mischt sie.
import './geraet-bild-satz.js';
import { vokalWort } from './chor-bilder.js';
import { frontAcid } from './geraet-front-acid.js';
import { baueInstrument } from './geraet-instrument.js';
import { adresseVonSpur, anspielenAn, musterJetzt } from './geraet-regler.js';
import { klingt } from './noten-wurf.js';
import { neueId, seqNoteAn, seqNoteAus } from './protocol.js';

/** Welche Klangbänke der Satz braucht (`nummer` in `GET /klangbaenke`), in der Reihenfolge der drei Pegel. */
export const SATZ_BAENKE = Object.freeze([0, 2, 4]);
/** Der Akkord im leeren Muster: a-Moll, weit gesetzt. */
const AKKORD = Object.freeze([45, 52, 57, 60, 64]);
/** Länger hält ein Griff den Akkord nie, auch wenn das Loslassen verloren geht. */
const HALTEN_MS = 20000;
/** So lange klingt der Akkord nach einem kurzen Tipper weiter: Man will hören, was man gestellt hat. */
const NACH_MS = 700;

const SCHWELLE = Object.freeze({ aus: ['sprung'], '1/2': ['fxriser', '½'], ...Object.fromEntries(['1', '2', '4', '8', '16'].map((n) => [n, ['fxriser', n]])) });

/** Der Plan des Instruments (`geraet-instrument.js`). Jede Kennung der Tafel `tuttipoly` steht in genau einem Modul. */
export const HEKATE_PLAN = Object.freeze({
  kennung: 'hekate', modell: 'bank',
  wand: ['satz', [['lage', 'buehne', 'klang'], ['anschlag', 'schwelle', 'verlauf', 'ausgang']], 'filter'],
  haupt: ['hekate.strings', 'hekate.choir', 'hekate.brass'],
  gruppen: [
    { kennung: 'satz', name: 'Satz', symbol: 'geraethekate', schalter: 'hekate.articulation', bild: 'satz', breit: 2.4,
      regler: ['hekate.strings', 'hekate.choir', 'hekate.brass'] },
    { kennung: 'lage', name: 'Oktaven', symbol: 'klaviatur', bild: 'satzlage',
      r: { lage: 'pitch.transposeSemitones', tiefer: 'hekate.octaveDown', hoeher: 'hekate.octaveUp' },
      regler: ['hekate.octaveDown', 'hekate.octaveUp', 'pitch.transposeSemitones'] },
    { kennung: 'buehne', name: 'Bühne', symbol: 'breite', bild: 'satzbuehne',
      r: { breite: 'sample.width', bewegung: 'sample.motion', besetzung: 'sample.players' }, regler: ['sample.players', 'sample.motion', 'sample.width'] },
    { kennung: 'klang', name: 'Klang', symbol: 'spektrum', bild: 'satzfarbe',
      r: { vokal: 'sample.color', staerke: 'sample.dynamics', waerme: 'sample.warmth' }, regler: ['sample.color', 'sample.dynamics', 'sample.warmth'] },
    { kennung: 'anschlag', name: 'Anschlag', symbol: 'anschlag', bild: 'satzanschlag',
      r: { wucht: 'hekate.impact', anschlag: 'sample.velocity', staerke: 'sample.dynamics' }, regler: ['hekate.impact', 'sample.velocity'] },
    { kennung: 'filter', name: 'Filter', symbol: 'tiefpass', bild: 'filter', breit: 2, regler: ['filter.baseHz', 'filter.resonance', 'filter.lowCutHz'] },
    { kennung: 'verlauf', name: 'Verlauf', symbol: 'huellkurve', bild: 'huelle',
      r: { a: 'amp.attackSeconds', d: 'amp.decaySeconds', s: 'amp.sustain', r: 'amp.releaseSeconds' },
      regler: ['amp.attackSeconds', 'amp.decaySeconds', 'amp.sustain', 'amp.releaseSeconds'] },
    { kennung: 'schwelle', name: 'Aufbau', symbol: 'fxriser', schalter: 'hekate.swellBars', bild: 'satzschwelle',
      aus: (w) => Math.round(w('hekate.swellBars')) === 0, r: { stufe: 'hekate.swellBars', hub: 'hekate.swellDepth', staerke: 'sample.dynamics' }, regler: ['hekate.swellDepth'] },
  ],
  stufenJe: { 'hekate.articulation': { gehalten: ['singlang', 'gehalten'], Tremolo: ['wirbel', 'Tremolo'], kurz: ['singkurz', 'kurz'], gezupft: ['singruf', 'gezupft'] }, 'hekate.swellBars': SCHWELLE },
  namen: { 'hekate.octaveDown': 'Tiefer', 'hekate.octaveUp': 'Höher', 'hekate.swellBars': 'Aufbau', 'hekate.swellDepth': 'Steigerung', pegelDb: 'Pegel' },
  // Der Vokal steht als Buchstabe da, wie am Chor.
  worte: { 'sample.color': vokalWort },
  // Der Pegel im Gerät steht nicht neben dem der Spur (`BANK_OHNE`).
  ohne: ['amp.levelDb'],
});

/** Derselbe Plan mit dem, was die Bilder zur Laufzeit wissen müssen. */
const mitLaufzeit = (akkord, klingend, takte) => ({ ...HEKATE_PLAN, gruppen: HEKATE_PLAN.gruppen.map((g) => (g.kennung === 'lage' ? { ...g, r: { ...g.r, akkord, klingend } }
  : g.kennung === 'schwelle' ? { ...g, r: { ...g.r, takte } } : g)) });

/** Was über die Aufnahmen zu sagen ist: lädt, fehlt, oder nichts. */
export function bankSatz(baenke) {
  const meine = SATZ_BAENKE.map((n) => baenke?.find((b) => b.nummer === n)).filter(Boolean);
  const fehlt = meine.filter((b) => b.zustand === 'fehlt');
  if (fehlt.length) return `${fehlt.map((b) => `„${b.name}“`).join(' und ')} ${fehlt.length > 1 ? 'fehlen' : 'fehlt'}: ${fehlt.length === meine.length ? 'Der Satz bleibt still.' : 'Der Rest spielt.'}`;
  return meine.some((b) => b.zustand === 'laedt') ? 'Aufnahmen laden …' : '';
}

/**
 * Die Front des großen Satzes.
 * @param {HTMLElement} huelle
 * @param {object} ctx wie `frontAcid`, dazu `holen` (liest `/klangbaenke`)
 */
export function frontHekate(huelle, ctx) {
  const { sende = () => {}, schreibweg, ort, geraet } = ctx;
  const ac = new AbortController();
  let haelt = null;
  const still = () => {
    if (!haelt) return;
    clearTimeout(haelt.uhr);
    for (const t of haelt.toene) { const b = seqNoteAus(neueId(), haelt.a.stimme, t.note, t.nr, haelt.a.seqDeck); if (!haelt.a.seqDeck) b.seqDeck = null; sende(b); }
    haelt = null;
  };

  const front = frontAcid(huelle, ctx, {
    klasse: 'gf-hekate',
    regler(platz, hilfen) {
      const meine = (id) => (schreibweg?.noten?.(id) ?? []).filter((n) => n.trackId === hilfen.spurId());
      /** Der erste Akkord des bearbeiteten Musters, höchstens sechs Töne. */
      const akkord = () => {
        const noten = meine(musterJetzt(ort, schreibweg?.projekt?.()).id);
        if (!noten.length) return AKKORD;
        const ab = noten.reduce((m, n) => Math.min(m, n.start.tick), Infinity);
        return [...new Set(noten.filter((n) => n.start.tick === ab).map((n) => n.pitch))].slice(0, 6);
      };
      /** Die Töne, die gerade klingen. */
      const klingend = () => {
        const o = ort?.aktuell?.();
        if (!o?.laeuft) return haelt ? haelt.toene.map((t) => t.note) : [];
        const id = o.klingt ?? o.musterId, tick = o.klingtTick ?? o.tick, saat = schreibweg?.projekt?.()?.patterns?.find((m) => m.id === id)?.groove?.seed ?? 0;
        // Die Runde des klingenden Musters: `runde` gibt es nur, solange genau dieses offen ist, in der Kette klingt oft ein anderes.
        const runde = o.klingtRunde ?? o.runde, dran = (n) => !Number.isInteger(runde) || klingt(n, saat, runde);
        return id ? meine(id).filter((n) => n.start.tick <= tick && tick < n.start.tick + (n.duration?.tick ?? 0) && dran(n)).map((n) => n.pitch) : [];
      };
      const takte = () => { const tick = ort?.aktuell?.()?.klingtTick; return Number.isFinite(tick) ? tick / 3840 : NaN; };
      function halte() {
        if (haelt) { clearTimeout(haelt.uhr); haelt.uhr = setTimeout(still, HALTEN_MS); return; }
        if (ort?.aktuell?.()?.laeuft || !anspielenAn(geraet.id)) return;
        const a = adresseVonSpur(schreibweg?.projekt?.(), hilfen.spurId());
        if (!a) return;
        const toene = akkord().map((note, i) => ({ note, nr: 7200 + i }));
        for (const t of toene) { const b = seqNoteAn(neueId(), a.stimme, t.note, 100, t.nr, a.seqDeck); if (!a.seqDeck) b.seqDeck = null; sende(b); }
        haelt = { a, toene, uhr: setTimeout(still, HALTEN_MS) };
      }
      const teil = baueInstrument(platz, ctx, mitLaufzeit(akkord, klingend, takte), hilfen);
      // Jeder Griff an einen Knopf oder in ein Bild klingt; losgelassen wird überall.
      platz.addEventListener('pointerdown', (e) => {
        if (e.button !== 0 || !e.target.closest?.('.dreh, .gi-bild')) return;
        halte();
        const los = new AbortController();
        const ende = () => { los.abort(); if (haelt) { clearTimeout(haelt.uhr); haelt.uhr = setTimeout(still, NACH_MS); } };
        for (const art of ['pointerup', 'pointercancel']) window.addEventListener(art, ende, { signal: AbortSignal.any([los.signal, ac.signal]), capture: true });
      }, { signal: ac.signal });
      zeigeBaenke(platz.querySelector?.('.gi-modul[data-modul="satz"] .gi-bild'));
      // Ohne Aufbau steigert nichts: Der Regler tritt zurück, bis eine Länge gewählt ist.
      const steigerung = platz.querySelector?.('[data-regler="hekate.swellDepth"]');
      const zeigeAufbau = () => { if (steigerung) steigerung.dataset.wirkt = Math.round(teil.wert('hekate.swellBars')) > 0 ? 'ja' : 'nein'; };
      zeigeAufbau();
      const { aktualisiere, neuesGeraet } = teil;
      teil.aktualisiere = () => { aktualisiere(); zeigeAufbau(); };
      teil.neuesGeraet = () => { neuesGeraet(); zeigeAufbau(); };
      return teil;
    },
  });

  /** Solange die Engine die Aufnahmen lädt oder eine fehlt, steht es im Bild des Satzes; sonst nichts. */
  function zeigeBaenke(bild) {
    if (!bild || !ctx.holen) return;
    const satz = document.createElement('span');
    satz.className = 'gi-sa-satz';
    satz.setAttribute('role', 'status');
    satz.hidden = true;
    bild.append(satz);
    let versuch = 0;
    const frage = async () => {
      let baenke = null;
      try { const r = await ctx.holen('/klangbaenke'); if (r.ok) baenke = (await r.json()).baenke ?? null; } catch { /* beim nächsten Mal */ }
      if (ac.signal.aborted) return;
      const text = bankSatz(baenke);
      satz.textContent = text;
      satz.hidden = !text;
      if ((text.startsWith('Aufnahmen') || !baenke) && (versuch += 1) < 60) setTimeout(() => { void frage(); }, 400);
    };
    void frage();
  }

  const zerstoere = front.zerstoere?.bind(front);
  return { ...front, zerstoere() { still(); ac.abort(); zerstoere?.(); } };
}
