// Der Reglerteil eines Tongeräts aus seinem Plan: die Modulwand (`geraet-wand.js`), in der jede Reglergruppe ihr eigenes
// Display hat, davor bei manchen Geräten ein Feld (Spielarten, Chor), bei Styx darüber die große Fahrt.
//
// Lethe, Charon, Makaria, die echten Instrumente und Styx beschreiben sich nur in einem Plan: welche Gruppen es gibt, welches
// Bild jede zeigt und welcher Regler darin welche Rolle spielt.
import { runde, stufenVon, wertZuAnteil } from './geraet-katalog.js';
import { baueFahrtbild } from './geraet-fahrtbild.js';
import { fahrtBahn } from './geraet-fahrtwert.js';
import { DAUER_STUFEN, PULS_STUFEN } from './spielhilfe-uebergang.js';
import { bahnenImMuster } from './geraet-musterklang.js';
import { RAUM_PARAM, baueRaumKnopf } from './geraet-raum.js';
import { neueId, stimmwahl } from './protocol.js';
import {
  PEGEL_PARAM, abgriffVonSpur, abonniereLive, baueKnopf, liveWert, musterJetzt, presetWert, spurWert, stimmeVonSpur, werteLokal,
} from './geraet-regler.js';
import * as W from './geraet-werkzeuge.js';
import { baueWand } from './geraet-wand.js';
import { bildVon } from './geraet-modulbild.js';
import { kickSpur, spielVon } from './geraet-bild-lauf.js';
import { flaecheSichtbar } from './sicht-melder.js';
import './geraet-bild-spiel.js';
import { bpmVon } from './muster-tempo.js';
import { ZUG_AB } from './regler-menue.js';
import { symbol } from './symbole.js';

const klemme = (w, a, b) => Math.min(b, Math.max(a, w));
const AUSGANG = Object.freeze(['raum', 'pegelDb']);

/**
 * Die Stufe, deren Teilung `hz` trifft (auf 2 %), sonst die nächste gerade: Wer etwas in den Takt setzt, meint selten Triolen,
 * und wer aus einer Triole kommt, landet wieder auf ihr.
 * @param {readonly number[]} je Perioden je Takt der Stufen, 0 an erster Stelle
 * @param {number} hz
 * @param {number} taktS
 */
export function teilungFuer(je, hz, taktS) {
  const soll = Math.log2(Math.max(1e-6, hz * taktS)), weit = (i) => Math.abs(Math.log2(je[i]) - soll);
  const naechste = (liste) => liste.reduce((a, b) => (weit(b) < weit(a) ? b : a));
  const alle = je.map((_, i) => i).slice(1), n = naechste(alle);
  return weit(n) <= 0.03 ? n : naechste(alle.filter((i) => Number.isInteger(Math.log2(je[i]))));
}
/** Ein Regler, der auf festen Stellen landet (`rasten` im Plan, steigende Werte): Knopf, Rad und Pfeiltasten gehen von einer zur nächsten,
 * eine Fahrt fährt frei hindurch. */
export const mitRasten = (plan, p) => (plan.rasten?.[p.id] ? { ...p, rasten: plan.rasten[p.id] } : p);
/** Der Taktregler, wie sein Knopf ihn kennt: nur die Teilungen. „Frei“ ist die Taste im Kopf, keine Raste am Anfang. */
const nurTeilungen = (p) => ({ ...p, min: 1, stufen: stufenVon(p).slice(1) });

/** Ein Feld, das eine von vielen Stufen zeigt und seine Liste auf Klick öffnet. */
function auswahl(eltern, { beschriftung, eintraege, wert, beiWahl, signal }) {
  const box = document.createElement('div');
  box.className = 'gi-auswahl';
  const knopf = document.createElement('button');
  knopf.type = 'button';
  knopf.className = 'gi-auswahl-knopf';
  knopf.setAttribute('aria-haspopup', 'listbox');
  knopf.setAttribute('aria-expanded', 'false');
  const bild = document.createElement('span');
  bild.className = 'gi-auswahl-bild';
  knopf.append(bild, symbol('ab', 12));
  const liste = document.createElement('div');
  liste.className = 'gi-auswahl-liste';
  liste.setAttribute('role', 'listbox');
  liste.setAttribute('aria-label', beschriftung);
  liste.popover = 'manual';
  box.append(knopf, liste);
  eltern.append(box);
  let jetzt = wert;
  const optionen = eintraege.map((e) => {
    const o = document.createElement('button');
    o.type = 'button';
    o.className = 'gi-auswahl-eintrag';
    o.setAttribute('role', 'option');
    o.dataset.wert = String(e.wert);
    const wort = document.createElement('span');
    wort.textContent = e.name;
    o.append(symbol(e.symbol, 16), wort);
    o.addEventListener('click', () => { zu(true); beiWahl(e.wert); }, { signal });
    liste.append(o);
    return { e, o };
  });
  const offen = () => knopf.getAttribute('aria-expanded') === 'true';
  function zu(fokus = false) {
    if (!offen()) return;
    knopf.setAttribute('aria-expanded', 'false');
    try { liste.hidePopover(); } catch { /* schon zu */ }
    if (fokus) knopf.focus({ preventScroll: true });
  }
  function auf() {
    knopf.setAttribute('aria-expanded', 'true');
    liste.showPopover();
    const r = knopf.getBoundingClientRect();
    const l = liste.getBoundingClientRect();
    liste.style.left = `${Math.round(Math.max(8, Math.min(innerWidth - l.width - 8, r.right - l.width)))}px`;
    liste.style.top = `${Math.round(r.bottom + 4 + l.height > innerHeight ? r.top - l.height - 4 : r.bottom + 4)}px`;
    (optionen.find((x) => x.e.wert === jetzt) ?? optionen[0]).o.focus({ preventScroll: true });
  }
  knopf.addEventListener('click', () => (offen() ? zu() : auf()), { signal });
  knopf.addEventListener('keydown', (e) => {
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    e.preventDefault();
    const i = optionen.findIndex((x) => x.e.wert === jetzt) + (e.key === 'ArrowDown' ? 1 : -1);
    if (optionen[i]) beiWahl(optionen[i].e.wert);
  }, { signal });
  liste.addEventListener('keydown', (e) => {
    const i = optionen.findIndex((x) => x.o === document.activeElement);
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); zu(true); return; }
    const n = { ArrowDown: i + 1, ArrowUp: i - 1, Home: 0, End: optionen.length - 1 }[e.key];
    if (n === undefined) return;
    e.preventDefault();
    e.stopPropagation();
    optionen[(n + optionen.length) % optionen.length].o.focus();
  }, { signal });
  document.addEventListener('pointerdown', (e) => { if (!box.contains(e.target)) zu(); }, { signal, capture: true });
  const setze = (w) => {
    jetzt = w;
    const x = optionen.find((q) => q.e.wert === w) ?? optionen[0];
    if (bild.dataset.wert === String(x.e.wert)) return;
    bild.dataset.wert = String(x.e.wert);
    const kurz = document.createElement('span');
    kurz.textContent = x.e.kurz ?? '';
    bild.replaceChildren(...(x.e.wortAllein ? [] : [symbol(x.e.symbol, 16)]), ...(x.e.kurz ? [kurz] : []));
    W.benenne(knopf, `${beschriftung}: ${x.e.name}`);
    for (const q of optionen) q.o.setAttribute('aria-selected', String(q === x));
  };
  setze(wert);
  return { element: box, setze };
}

/** So viele Instrumente hält eine Front mit mehreren Rollen gebaut: das gezeigte, das vorige und die zwei nächsten. */
const ROLLEN_GEBAUT = 4;
/**
 * Zeigt ein gebautes Instrument oder legt es schlafen. Verborgen behält es Stil und Maß und hört nichts, wie ein Gerätrahmen; gezeigt
 * liest es seine Werte neu und malt noch in demselben Bild. Es zu bauen kostet die ganze Wand, es zu zeigen fast nichts.
 */
function zeigeInstrument(instrument, ja) {
  const el = instrument.element;
  if (el.hidden === !ja) return;
  el.hidden = !ja;
  if (ja) instrument.aktualisiere();
  flaecheSichtbar(el, ja);
}
/**
 * Die Instrumente einer Front mit mehreren Rollen: Eines ist zu sehen, die anderen ruhen darunter. Eine schon besuchte Rolle wird gezeigt,
 * nicht noch einmal gebaut, und die Rollen daneben entstehen in der Ruhe (`nachbarn`): Der nächste Klick gilt meist ihnen.
 * @param {{ baue: (r: object) => { instrument: object }, weg: (w: object) => void }} o `baue` gibt zurück, was zur Rolle gehört
 */
export function rollenSpeicher({ baue, weg }) {
  /** Rolle → was zu ihr gebaut ist, die zuletzt gezeigte hinten. */
  const da = new Map();
  let vorn = null, zuletzt = null;
  /** Macht einem weiteren Instrument Platz, das älteste zuerst; `bleiben` steht nicht zur Wahl. */
  const platz = (bleiben) => {
    for (const [rolle, w] of [...da]) { if (da.size < ROLLEN_GEBAUT) break; if (!bleiben.includes(rolle)) { da.delete(rolle); weg(w); } }
    return da.size < ROLLEN_GEBAUT;
  };
  return {
    hat: (rolle) => da.has(rolle),
    /** Zeigt eine Rolle und gibt zurück, was zu ihr gehört; `null` verbirgt alle. */
    zeige(r) {
      const rolle = r?.rolle ?? null;
      if (rolle !== vorn) { const alt = da.get(vorn); if (alt) zeigeInstrument(alt.instrument, false); zuletzt = vorn; vorn = rolle; }
      if (!r) return null;
      let w = da.get(rolle);
      if (w) { da.delete(rolle); da.set(rolle, w); delete w.instrument.element.dataset.vorab; zeigeInstrument(w.instrument, true); return w; }
      platz([zuletzt]); w = baue(r); da.set(rolle, w);
      return w;
    },
    leere() { for (const w of da.values()) weg(w); da.clear(); vorn = zuletzt = null; },
    /** Baut die Rollen neben der gezeigten, je Schritt eine: verborgen, aber einmal gesetzt. */
    * nachbarn(rollen) {
      const mitte = vorn, i = rollen.findIndex((r) => r.rolle === mitte); if (i < 0) return;
      const nah = [1, -1, 2, -2, 3].map((d) => rollen[i + d]).filter(Boolean);
      const wunsch = [...rollen.filter((r) => r.rolle === zuletzt), ...nah].filter((r, k, l) => l.indexOf(r) === k).slice(0, ROLLEN_GEBAUT - 1);
      for (const r of wunsch) {
        if (da.has(r.rolle)) continue;
        if (!platz([mitte, ...wunsch.map((x) => x.rolle)])) return;
        const w = baue(r), el = w.instrument.element;
        el.dataset.vorab = 'true'; zeigeInstrument(w.instrument, false); da.set(r.rolle, w);
        try { yield; yield; } finally { delete el.dataset.vorab; }
        if (vorn !== mitte) return;
      }
    },
  };
}

/**
 * Die Gruppen eines Plans, wie die Wand sie zeigt: ohne leere, mit dem Ausgang am Ende. Was die Tafel über den Plan hinaus
 * trägt (ein späterer Regler), geht nicht verloren: Es steht in „Weitere“.
 */
export function modulGruppen(plan, tafel) {
  const da = (id) => id === 'raum' || id === 'pegelDb' || id.startsWith('kit:') || tafel.some((p) => p.id === id);
  const schalter = (g) => [g.schalter ?? []].flat().filter((id) => stufenVon(tafel.find((p) => p.id === id)));
  const eigener = plan.gruppen.some((g) => g.kennung === 'ausgang');
  const gruppen = plan.gruppen.map((g) => {
    // Hertz → Takt: Der zweite steht am Platz des ersten und zählt nicht als eigener Knopf.
    const zwilling = new Map((g.tempo?.paare ?? []).filter((paar) => paar.every((id) => g.regler.includes(id) && da(id))));
    const takte = new Set(zwilling.values());
    return { ...g, schalter: schalter(g), zwilling,
      ...(g.kennung === 'ausgang' ? { bild: g.bild ?? 'ausgang' } : {}),
      regler: g.regler.filter((id) => da(id) && !takte.has(id) && (eigener || !AUSGANG.includes(id))) };
  });
  if (!eigener) gruppen.push({ kennung: 'ausgang', name: 'Ausgang', symbol: 'ausgang', bild: 'ausgang', schalter: [], regler: [...AUSGANG] });
  const genannt = new Set([...(plan.ohne ?? []), ...(plan.still ?? []), ...plan.gruppen.flatMap((g) => [...g.regler, g.schalter].flat())]);
  const rest = tafel.filter((p) => p.sichtbar !== 'nie' && !genannt.has(p.id));
  if (rest.length) {
    gruppen.splice(gruppen.length - 1, 0, { kennung: 'weitere', name: 'Weitere', symbol: 'plus', bild: 'leer',
      schalter: rest.filter((p) => stufenVon(p)).map((p) => p.id), regler: rest.filter((p) => !stufenVon(p)).map((p) => p.id) });
  }
  return gruppen.filter((g) => g.regler.length || g.schalter.length || g.nurBild);
}

/**
 * @param {HTMLElement} platz
 * @param {object} ctx Kontext der Front
 * @param {{ kennung: string, modell: string, hub?: string, haupt?: string[], zweite?: string, gruppen: object[], stufeBild?: object,
 *           stufenJe?: object, namen?: object, symbole?: object, ohne?: string[], feld?: Function }} plan
 *   Eine Gruppe: `{ kennung, name, symbol, bild, r, regler, schalter?, breit?, aus?, tempo? }`; `bild` und die Rollen `r` stehen
 *   in `geraet-modulbild.js`; `tempo`: `{ paare: [[Hertz, Takt] …], je: Perioden je Takt }`, je Paar ein Platz. `haupt`: diese Knöpfe sind größer; `wand`: große Felder und Blöcke (`wandBau`); `zweite`: mit diesem
 *   Modul beginnt die zweite Reihe;
 *   `takt`: { Regler: Stufenregler }, der seinen Wert dem Takt überlässt, solange die Stufe nicht 0 ist; `offen`: Stufenregler, deren Tasten
 *   nebeneinander stehen, auch wenn es mehr als drei sind; `mitStufe(id, wert, lies, param, wo)`: weitere Werte, die der Druck auf eine Stufe in derselben Tat mitstellt, `wo` nennt Stück, Gerät, Spur und Muster und liest, was gespeichert ist; `ohne`: Regler der Tafel, die das Gerät nicht zeigt; `still`: Regler, die nur ein Griff des Felds führt; `worte`: { Regler: Wert → Wort } statt
 *   der Zahl; `stufenJe`: je Stufe `[Zeichen, Kurzwort, 'wort']`, mit `'wort'` steht im geschlossenen Feld nur das Kurzwort; `ruht`: { Regler: (wert, faehrt) → Satz }, wann er nichts bewirkt und was ihn weckt, sonst leer; `faehrt(id)`: eine Fahrt führt den
 *   Regler, er steht also nicht fest; `feld`: baut das Feld; `form`: eigene Maße im Stilblatt (Trommeln: `schlag`). Eine Gruppe mit `nurBild` steht auch ohne Regler da.
 * @param {{ geraetJetzt: () => object, spurId: () => string|null, rolle: object, melde: (satz: string) => void,
 *           name?: string, takt?: () => { bpm: number }, kit?: { id: string, param: object, rollen: string[] }[], schreiber?: object,
 *           tipp?: () => void, kopfteil?: (kopf: HTMLElement, gruppe: object) => void }} h
 *   `kit`: Knöpfe für das ganze Gerät (sie schreiben alle ihre Rollen), im Plan als `kit:<Regler>`; `kopfteil` ergänzt den Kopf
 *   eines Moduls; `schreiber` und `tipp` siehe `baueWand`.
 */
export function baueInstrument(platz, ctx, plan, h) {
  const { artInfo, katalog, schreibweg, sende = () => {} } = ctx;
  const { geraetJetzt, spurId, rolle, melde } = h;
  const ac = new AbortController();
  const projekt = () => schreibweg?.projekt?.();
  const tafel = katalog?.klangarten?.find((k) => k.name === rolle?.klangart)?.parameter ?? [];
  const jeParam = new Map(tafel.map((p) => [p.id, mitRasten(plan, p)]));
  jeParam.set('raum', RAUM_PARAM);
  jeParam.set('pegelDb', { ...PEGEL_PARAM });
  const kit = new Map((h.kit ?? []).map((k) => [k.id, k]));
  for (const k of kit.values()) jeParam.set(k.id, k.param);
  const gruppen = modulGruppen(plan, tafel);
  /** Je Tempo-Regler sein Gegenstück am selben Platz: `takt` nennt den Stufenregler, `frei` den in Hertz. */
  const tempo = new Map();
  for (const g of gruppen) {
    for (const [frei, takt] of g.zwilling ?? []) {
      jeParam.set(takt, nurTeilungen(jeParam.get(takt)));
      for (const id of [frei, takt]) tempo.set(id, { frei, takt, je: g.tempo.je });
    }
  }
  const param = (id) => jeParam.get(id) ?? null;
  const gespeichert = (id) => {
    const sp = spurId(), w = sp ? (liveWert(sp, id) ?? spurWert(projekt(), sp, id)) : undefined;
    return Number.isFinite(w) ? w : (param(id)?.vorgabe ?? 0);
  };
  const jeId = new Map();
  /** Der Wert, wie man ihn hört: Fahrt oder Hand am Knopf, sonst live oder gespeichert. */
  const wert = (id) => { if (h.eigene?.[id]) return h.eigene[id](); if (id === 'raum') return raumKnoepfe[0]?.wert() ?? 0; const w = jeId.get(id)?.wert(); return Number.isFinite(w) ? w : gespeichert(id); };
  const presetRoh = (id) => presetWert(artInfo, geraetJetzt(), kit.get(id)?.rollen[0] ?? rolle.rolle, kit.get(id)?.param.id ?? id) ?? param(id)?.vorgabe ?? 0;
  /** Der Wert des Presets. Ein Tempo bleibt dabei, wo es steht: in Hertz oder im Takt, umgerechnet beim jetzigen Tempo. */
  function preset(id) {
    const z = tempo.get(id);
    if (!z) return presetRoh(id);
    const n = Math.round(presetRoh(z.takt));
    if (id === z.takt) return n > 0 ? n : teilungFuer(z.je, presetRoh(z.frei), taktS());
    return n > 0 ? runde(param(id), z.je[n] / taktS()) : presetRoh(id);
  }
  const styx = plan.modell === 'styx';
  const nameVon = (id) => plan.namen?.[id] ?? param(id)?.name ?? id;
  const beschriftungVon = (id) => `${h.name ?? ctx.geraet.name} ${nameVon(id)}`;
  const bpm = () => h.takt?.().bpm || bpmVon(projekt());
  const taktS = () => 240 / Math.max(20, bpm());
  /** Styx: Dauer und Pulsraten, wie sie klingen; steht ihre Stufe, kommen sie aus dem Takt. */
  function imTakt(id) {
    const n = plan.takt?.[id] && param(plan.takt[id]) ? Math.round(wert(plan.takt[id])) : 0;
    if (!n) return wert(id);
    return id === 'styx.timeSeconds' ? DAUER_STUFEN[n] * taktS() : PULS_STUFEN[n] / taktS();
  }

  const wurzel = document.createElement('div');
  wurzel.className = 'gi';
  wurzel.dataset.geraet = plan.kennung;
  wurzel.dataset.form = plan.form ?? (styx ? 'fahrt' : plan.feld ? 'feld' : 'wand');
  platz.append(wurzel);

  let wand = null, fahrt = null, feld = null;

  // ── Knöpfe und Stufen ───────────────────────────────────────────────────────────────────────────────────────
  const wahlen = [], raumKnoepfe = [], taktTasten = [], hauptIds = new Set(plan.haupt ?? []);
  /** `sicht`: das Element, mit dem ein Regler ohne eigenen Platz gesehen wird; im Lauf rechnet er nur dann seine Fahrt. */
  function knopf(eltern, id, sicht = null) {
    const p = param(id);
    if (!p) return null;
    const rang = hauptIds.has(id) ? 'haupt' : 'klein';
    if (id === 'raum') {
      const k = baueRaumKnopf(eltern, { ctx, rolle, spurId, geraetJetzt, melde, beiAnzeige: () => wache() });
      k.element.dataset.rang = rang;
      raumKnoepfe.push(k);
      return k.element;
    }
    if (kit.has(id)) {
      const { rollen, param: q } = kit.get(id), k = baueKnopf(eltern, { geraet: ctx.geraet, geraetJetzt, artInfo, rollen, param: q, schreibweg, sende, knopfName: 'gruppe',
        beschriftung: `Kit ${q.name}`, beiHinweis: (satz) => melde(satz), beiAnzeige: () => wache() });
      k.element.dataset.rang = rang;
      jeId.set(id, k);
      return k.element;
    }
    const name = nameVon(id);
    const k = baueKnopf(eltern, { geraet: ctx.geraet, geraetJetzt, artInfo, rollen: [rolle.rolle],
      param: name === p.name && !plan.worte?.[id] ? p : { ...p, name, wort: plan.worte?.[id] }, schreibweg, sende, beschriftung: beschriftungVon(id), sicht,
      ...(tempo.has(id) ? { vorgabe: () => preset(id) } : {}), beiHinweis: (satz) => melde(satz), beiAnzeige: () => wache() });
    k.element.dataset.rang = rang;
    jeId.set(id, k);
    // Gibt der Takt den Wert vor, löst ein Griff an den Regler ihn davon, ohne dass sich der Klang ändert.
    const stufe = tempo.has(id) ? null : plan.takt?.[id];
    const loese = () => { if (Math.round(wert(stufe)) > 0) { stelleWerte({ [id]: runde(p, klemme(imTakt(id), p.min, p.max)), [stufe]: 0 }); k.aktualisiere(); } };
    if (stufe) k.element.addEventListener('pointerdown', (e) => {
      if (!e.button) loese();
      if (e.button !== 2) return;
      // Rechts öffnet nur das Menü. Erst wer dabei zieht, lässt den Regler schwingen, und dafür muss er los sein.
      const ende = new AbortController(), art = { signal: AbortSignal.any([ende.signal, ac.signal]), capture: true };
      document.addEventListener('pointermove', (m) => { if (Math.abs(m.clientY - e.clientY) >= ZUG_AB) { ende.abort(); loese(); } }, art);
      for (const weg of ['pointerup', 'pointercancel']) document.addEventListener(weg, () => ende.abort(), art);
    }, { signal: ac.signal, capture: true });
    return k.element;
  }
  /** Stellt Regler ohne Zug (eine Stufe, eine Spielart): jeder klingt sofort, wenn das bearbeitete Muster klingt, geschrieben wird eine Tat. */
  function stelleWerte(werte) {
    if (!spurId()) return;
    const stimme = stimmeVonSpur(projekt(), spurId());
    if (stimme && (schreibweg?.liveErlaubt?.() ?? true)) for (const [id, w] of Object.entries(werte)) sende({ type: 'seqGeraetParam', id: neueId(), stimme: stimmwahl(stimme), param: id, wert: w });
    // Dasselbe wie am Ende eines Zugs (`baueKnopf`): das bearbeitete Muster, und eine Fahrt auf diesen Reglern geht aus.
    const muster = schreibweg?.musterId?.() ?? null;
    const rumpf = { tat: 'geraetWerte', geraet: ctx.geraet.id, werte: { [rolle.rolle]: werte } };
    if (muster) rumpf.muster = muster;
    const aus = Object.keys(werte).flatMap((id) => bahnenImMuster(projekt(), [spurId()], id, muster));
    if (aus.length) rumpf.fahrtenAus = aus;
    schreibweg?.tat?.(rumpf, werteLokal(geraetJetzt(), rumpf));
    zeigeStufen();
  }
  /** Steht dieses Tempo im Takt? Eine Fahrt auf der Teilung zählt dazu: Sonst sähe man sie nicht. */
  const stehtImTakt = ({ takt }) => jeId.get(takt)?.element.dataset.fahrt === 'true' || Math.round(gespeichert(takt)) > 0;
  /** Alle Tempi einer Gruppe in den Takt oder heraus; das Tempo selbst bleibt, so gut die Teilungen es treffen. */
  function schalteTakt(gruppe) {
    const alle = [...gruppe.zwilling.values()].map((id) => tempo.get(id)), hinein = !alle.every(stehtImTakt), werte = {};
    for (const z of alle) {
      if (hinein) { if (!stehtImTakt(z)) werte[z.takt] = teilungFuer(z.je, gespeichert(z.frei), taktS()); continue; }
      // Erst die Hertz, dann die Stufe: Sonst klänge kurz das alte Tempo. Führt eine Fahrt die Hertz, übernimmt sie wieder.
      const p = param(z.frei), n = Math.round(gespeichert(z.takt));
      if (n > 0 && jeId.get(z.frei)?.element.dataset.fahrt !== 'true') werte[z.frei] = runde(p, klemme(z.je[n] / taktS(), p.min, p.max));
      werte[z.takt] = 0;
    }
    stelleWerte(werte);
    for (const id of Object.keys(werte)) jeId.get(id)?.aktualisiere();
    zeigeStufen();
  }
  function stufen(kopf, gruppe) {
    if (gruppe.zwilling?.size) {
      const u = W.umschalter(kopf, { beschriftung: `${gruppe.name}: Tempo`, klasse: 'gi-wahl', wert: null, beiWahl: () => schalteTakt(gruppe),
        eintraege: [{ wert: 'takt', symbol: 'tempo', beschriftung: 'Im Takt' }] });
      taktTasten.push({ gruppe, u });
    }
    for (const id of gruppe.schalter) {
      const p = param(id), liste = stufenVon(p);
      const bild = (st) => plan.stufenJe?.[id]?.[st.kennung] ?? plan.stufeBild?.[st.kennung] ?? ['frage'];
      const eintraege = liste.map((st) => ({ wert: st.wert, name: st.name, beschriftung: `${p.name}: ${st.name}`, symbol: bild(st)[0], kurz: bild(st)[1], wortAllein: bild(st)[2] === 'wort' }));
      const o = { beschriftung: p.name, wert: Math.round(gespeichert(id)), eintraege, beiWahl: (w) => { if (w !== Math.round(gespeichert(id))) stelleWerte({ ...plan.mitStufe?.(id, w, wert, param, { projekt: projekt(), geraet: geraetJetzt(), spur: spurId(), muster: schreibweg?.musterId?.() ?? null, gespeichert }), [id]: w }); } };
      let u;
      if (liste.length > 3 && !plan.offen?.includes(id)) u = auswahl(kopf, { ...o, signal: ac.signal });
      else {
        u = W.umschalter(kopf, { ...o, klasse: 'gi-wahl' });
        for (const e of eintraege) {
          const b = u.knoepfe.get(e.wert);
          if (!e.kurz || !b) continue;
          const t = document.createElement('span');
          t.className = 'gi-kurz';
          t.textContent = e.kurz;
          t.setAttribute('aria-hidden', 'true');
          b.append(t);
          b.dataset.kurz = 'ja';
        }
      }
      u.element.dataset.knopf = `${rolle.rolle}/${id}`;
      wahlen.push({ p, u });
    }
    h.kopfteil?.(kopf, gruppe);
  }

  // ── Zusammenbau ─────────────────────────────────────────────────────────────────────────────────────────────
  if (plan.still) {
    const still = document.createElement('div');
    still.hidden = true;
    wurzel.append(still);
    for (const id of plan.still) knopf(still, id, wurzel);
  }
  const quelle = () => abgriffVonSpur(projekt(), spurId());
  // Bilder am Takt rechnen aus den Noten: im Lauf aus dem Muster, das klingt, im Stand aus dem, das man sieht.
  const amTakt = gruppen.map((g) => bildVon(g.bild)).filter((b) => b.lauf), gegenKick = amTakt.some((b) => b.gegen);
  let gespielt = null;
  function spiel() {
    const p = projekt(), o = ctx.ort?.aktuell?.(), spur = spurId(), lauft = o?.spielt ?? o?.laeuft, id = (lauft ? o.klingt : null) ?? musterJetzt(ctx.ort, p).id;
    // Noten mit Chance: im Lauf die Runde, die klingt, im Stand die erste. Damit fängt das Stück an.
    const runde = lauft ? o.klingtRunde ?? o.runde ?? null : 0, dieselbe = gespielt?.id === id && gespielt.spur === spur && (gespielt.runde === runde || !gespielt.zufall);
    if (dieselbe && gespielt.projekt === p) return gespielt;
    const muster = p?.patterns?.find((m) => m.id === id) ?? null, kick = gegenKick ? kickSpur(p, spur) : null;
    // Dasselbe Objekt, solange die Noten dieselben sind: Daran sehen die Bilder, ob sie neu rechnen müssen.
    if (dieselbe && gespielt.muster === muster && gespielt.kickSpur === kick) gespielt.projekt = p;
    else gespielt = { ...spielVon(muster, spur, kick?.id, runde), projekt: p, id, muster, spur, runde, kickSpur: kick, kickWert: (nr) => spurWert(gespielt.projekt, kick?.id, nr) };
    return gespielt;
  }
  const vorn = styx || !plan.feld ? null : Object.assign(document.createElement('div'), { className: 'gi-feld' });
  if (vorn) wurzel.append(vorn);
  if (styx) fahrt = baueFahrtbild(wurzel, { klangart: rolle.klangart, links: plan.feld ? 0.44 : 0, wert, klingt: imTakt, param, jeId, preset, taktS, spurId, quelle,
    farben: () => wand.farben(), name: nameVon, beiBild: () => feld?.zeige() });
  wand = baueWand(wurzel, { gruppen, wand: plan.wand, zweite: plan.zweite, eineReihe: plan.eineReihe, kopf: () => fahrt?.kopf() ?? null, modell: plan.modell, hub: plan.hub, knopf, stufen, jeId, wert: styx ? imTakt : wert, param, preset, quelle,
    darf: () => Boolean(spurId()), beiKlang: () => feld?.lauf?.(), schreiber: h.schreiber, tipp: h.tipp,
    spiel: amTakt.length ? spiel : undefined, gegen: gegenKick ? () => { const k = spiel().kickSpur; return k ? abgriffVonSpur(projekt(), k.id) : null; } : undefined,
    transport() {
      const o = ctx.ort?.aktuell?.();
      return { laeuft: Boolean(o?.spielt ?? o?.laeuft) && Number.isFinite(o?.klingtTick), tick: o?.klingtTick ?? null, bpm: bpm() };
    } });
  feld = plan.feld?.(vorn ?? fahrt.element, { art: plan.art, wert, stelle: stelleWerte, vorspielen: plan.vorspielen ?? (() => {}), holen: ctx.holen,
    farben: () => { const f = wand.farben(); return { ...f, farbe: f.licht, licht: f.mess, gitter: { stark: f.gitter, fein: f.fein, schrift: f.schrift } }; },
    griff: (id) => jeId.get(id) ?? null, live: () => wand.live(), spurId, wache: () => wache(), signal: ac.signal }) ?? null;
  const knoepfe = [...jeId.values(), ...raumKnoepfe];

  let feldUhr = 0;
  function wache() {
    wand?.wache();
    fahrt?.wache();
    if (feld && !fahrt && !feldUhr && typeof requestAnimationFrame === 'function') feldUhr = requestAnimationFrame(() => { feldUhr = 0; feld.zeige(); });
  }
  /** Was in dieser Stellung nichts bewirkt, tritt zurück, sagt am Knopf warum und bleibt zu bedienen. Sätze einer Fahrt oder
   * eines Fehlers gehen vor. */
  const faehrt = (id) => jeId.get(id)?.element.dataset.fahrt === 'true', gesagt = new Map();
  function zeigeRuhende() {
    for (const [id, warum] of Object.entries(plan.ruht ?? {})) {
      const e = jeId.get(id)?.element, satz = e ? warum(wert, faehrt) : '';
      if (!e) continue;
      e.dataset.wirkt = satz ? 'nein' : 'ja';
      if (e.dataset.fahrt !== undefined || e.dataset.fehler !== undefined) continue;
      if (satz) e.title = satz; else if (e.title && e.title === gesagt.get(id)) e.removeAttribute('title');
      gesagt.set(id, satz);
    }
  }
  function zeigeStufen() {
    for (const { p, u } of wahlen) u.setze(Math.round(gespeichert(p.id)));
    for (const { gruppe, u } of taktTasten) {
      let alle = true;
      for (const id of gruppe.zwilling.values()) {
        const z = tempo.get(id), an = stehtImTakt(z);
        if (!an) alle = false;
        jeId.get(z.frei)?.element.toggleAttribute('data-ruht', an);
        jeId.get(z.takt)?.element.toggleAttribute('data-ruht', !an);
      }
      u.setze(alle ? 'takt' : null);
    }
    for (const [id, stufe] of Object.entries(plan.takt ?? {})) {
      const e = jeId.get(id)?.element;
      if (e) e.dataset.wirkt = Math.round(wert(stufe)) > 0 ? 'nein' : 'ja';
    }
    zeigeRuhende();
    wache();
  }
  /** Der Bereich, in dem eine Fahrt ihren Regler bewegt, als feiner Bogen außen am Ring. */
  let wanderStand = { projekt: undefined, muster: undefined };
  function zeigeWanderungen() {
    const p = projekt(), muster = schreibweg?.musterId?.() ?? null;
    if (p === wanderStand.projekt && muster === wanderStand.muster) return;
    wanderStand = { projekt: p, muster };
    for (const [id, k] of jeId) {
      const el = k.element.querySelector('.dreh');
      let bahn = null;
      if (k.element.dataset.fahrt === 'true' && muster) { try { bahn = fahrtBahn(p, spurId(), id, muster); } catch { bahn = null; } }
      const w = (bahn?.punkte ?? bahn?.points ?? []).map((q) => Number(q.wert ?? q.value)).filter(Number.isFinite);
      if (!w.length) { delete el.dataset.wander; continue; }
      const von = wertZuAnteil(k.param, Math.min(...w));
      if (!el.querySelector('.gi-wander')) {
        const bogen = document.createElement('span');
        bogen.className = 'gi-wander';
        bogen.setAttribute('aria-hidden', 'true');
        el.append(bogen);
      }
      el.style.setProperty('--wander-von', von.toFixed(3));
      el.style.setProperty('--wander-bis', Math.max(von + 0.02, wertZuAnteil(k.param, Math.max(...w))).toFixed(3));
      el.dataset.wander = 'ja';
    }
  }

  const abLive = abonniereLive((sp) => { if (sp === spurId()) wache(); });
  // Ein anderes Muster im Stand: andere Noten.
  const abOrt = amTakt.length ? ctx.ort?.abonniere?.(() => wache()) : null;
  zeigeStufen();
  zeigeWanderungen();
  wand.hoere();
  fahrt?.hoere();

  function folge() {
    zeigeStufen();
    zeigeWanderungen();
    wand.hoere();
    fahrt?.hoere();
  }

  return {
    element: wurzel,
    aktualisiere() {
      for (const k of knoepfe) k.aktualisiere();
      folge();
    },
    /** Ein anderes Gerät derselben Art (`ctx.geraet`): dieselben Knöpfe und Bilder, seine Werte und seine Messstelle. */
    neuesGeraet() {
      for (const [id, k] of jeId) k.neuesGeraet(kit.has(id) ? null : beschriftungVon(id));
      for (const k of raumKnoepfe) k.neuesGeraet();
      wanderStand = { projekt: undefined, muster: undefined };
      folge();
    },
    wert,
    /** Styx: Die Fahrt klingt (`lang` Sekunden im Ganzen, `seit` davon schon vorbei) auf `note`. */
    fahrtAb: (lang, note, seit = 0) => fahrt?.fahrtAb(lang, note, seit),
    /** Styx: Dauer der Fahrt in Sekunden, wie sie klingt. */
    dauer: () => imTakt('styx.timeSeconds'),
    zerstoere() {
      if (typeof cancelAnimationFrame === 'function') cancelAnimationFrame(feldUhr);
      wand.weg();
      fahrt?.weg();
      abLive();
      abOrt?.();
      ac.abort();
      for (const k of knoepfe) k.zerstoere();
      wurzel.remove();
    },
  };
}
