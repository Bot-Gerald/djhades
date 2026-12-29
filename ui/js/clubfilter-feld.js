// Der Clubfilter über alles außer der Kick: das Feld ganz links in den Griffen des Studios.
//
// Die Musik fährt durch das Filter, die Kick bleibt stehen.
import { CLUB_NAME, CLUB_REGLER, clubKennung } from './clubfilter-fahrt.js';
import { ruesteDrehregler } from './drehregler.js';
import { fahrtLokal } from './fahrt-tat.js';
import { fahrtBahn } from './geraet-fahrtwert.js';
import { hzZuX, xZuHz } from './geraet-klangbild.js';
import { wertZuAnteil } from './geraet-katalog.js';
import { bildAnmelden, bildVon, bildWerkzeug } from './geraet-modulbild.js';
import { bahnenImMuster, musterPlatz } from './geraet-musterklang.js';
import { abonniereLive, baueKnopf, liveBefehle, liveSetzen } from './geraet-regler.js';
import { baueWand } from './geraet-wand.js';
import { kettenfahrtFuehrt, kettenfahrtFuehrtGleich } from './kettenfahrt.js';
import { istGehalten, liveZug } from './live-zug.js';
import { familieVon } from './seq-fahrt-modell.js';
import { notenFarbe } from './seq-geraete-rack.js';
import { REGLER, VORBEI_REZEPTE, filterZurEins, griffBefehle, klangGruppe, mixLokal, mixRumpf, reglerBefehl, reglerWert, spurRumpf, spurenVon, vorbeiGruppen, vorbeiJetzt, vorbeiMenge, vorbeiRezept, vorbeiWerte } from './seq-mixer-modell.js';
import { clubfilterGang, gestaucht } from './spureffekt-rechnen.js';
import { symbol } from './symbole.js';

const ORT = 'clubfilter.position', RESONANZ = 'clubfilter.resonanz', BISS = 'clubfilter.bissDb';
const TAKT = 3840;
/** So weit fährt ein Zug über die ganze Breite: Die Grenze des Filters bleibt dabei unter der Hand. */
const JE_BREITE = 1.1;
/** So nah an der Mitte rastet ein Zug ein (mit Alt nicht). */
const RAST = 0.014;
const RESONANZ_PX = 170;
/** Die Farbe einer Spur auf der Karte: ihre Klangfamilie; ein Klang ohne Familie bleibt grau (Bernstein hieße „jetzt“). */
const farbeVon = spur => { const f = familieVon(spur) ?? klangGruppe(spur); return f ? `var(--${notenFarbe(`familie-${f}`)})` : 'var(--gedaempft)'; };

const klemme = (w, a, b) => Math.min(b, Math.max(a, w));
const el = (tag, klasse, text) => {
  const e = document.createElement(tag);
  if (klasse) e.className = klasse;
  if (text !== undefined) e.textContent = text;
  return e;
};

// ── Das Bild ────────────────────────────────────────────────────────────────────────────────────
const filter = bildVon('filter'), { zug, punkt, dbY, ort, beruehrt } = bildWerkzeug;
const gangVon = z => clubfilterGang({ sweep: z.wert(ORT), resonance: z.wert(RESONANZ), spreadOct: 0, morph: 0, mode: 'sweep', slope: 'steep', mix: 1 });
/** Der Griffpunkt: an der Grenze des Filters, in der Mitte auf der ungefilterten Linie. */
function griffpunkt(z, gang = gangVon(z)) {
  if (gang.art === 'aus') return { x: z.b / 2, y: ort(z).y(dbY(0)) };
  const x = klemme(hzZuX(gang.hz), 0.015, 0.985);
  return { x: x * z.b, y: ort(z).y(dbY(gestaucht(gang.bei(xZuHz(x)).summe))) };
}
bildAnmelden('musikfilter', {
  raster: filter.raster,
  mess: filter.mess,
  kurve(g, z) {
    const gang = gangVon(z), n = klemme(Math.round(z.b / 2), 90, 260), an = beruehrt(z, ORT, RESONANZ);
    const linie = Array.from({ length: n + 1 }, (_, i) => ({ x: i / n, y: dbY(gestaucht(gang.bei(xZuHz(i / n)).summe)) }));
    zug(g, z, linie, { flaeche: 0.1, farbe: an ? z.f.hell : z.f.licht, dick: an ? 1.75 : 1.5 });
    if (z.geist) return;
    const p = griffpunkt(z, gang);
    punkt(g, z, p.x, p.y, z.greift === 'fahrt');
  },
  griffe: z => [{
    kennung: 'fahrt', ids: [ORT, RESONANZ], flaeche: true, punkt: griffpunkt(z), preset: [ORT],
    rechne: (s, dx, dy, e) => {
      const p = s.w[0] + dx / z.b * JE_BREITE;
      return [[ORT, !e?.altKey && Math.abs(p) < RAST ? 0 : p], [RESONANZ, s.w[1] - dy / RESONANZ_PX]];
    },
  }],
});

/**
 * @param {HTMLElement} ziel
 * @param {object} studio das Objekt aus `seq-dock.js`
 * @returns {{ wurzel: HTMLElement, sichtbar: (ja: boolean) => void, weg: () => void }}
 */
export function clubfilterFeld(ziel, studio) {
  const wurzel = el('div', 'gi gi-farben clubfilter');
  wurzel.dataset.form = 'feld';
  ziel.append(wurzel);
  const projekt = () => studio.schreibweg?.projekt?.() ?? null, adr = () => studio.adresse() || 'global';
  const gespeichert = id => reglerWert(projekt(), adr(), id);
  const sende = b => studio.sende(b);
  /** Der Sequenzer als Ziel einer Fahrt, und das Muster, das man bearbeitet. */
  const musik = () => clubKennung(projekt(), adr()), musterHier = () => studio.ort?.aktuell?.()?.musterId ?? null;
  /** Wo das Stück gerade ist; im Stand `null`. */
  const kette = () => bild.kette;

  // ── Schreiben: Was im selben Griff endet, ist eine Tat ──────────────────────────────────────────
  let offen = null;
  async function tat(rumpf) {
    if (!projekt()) return;
    try { await studio.schreibweg.tat(rumpf, mixLokal(rumpf)); } catch (fehler) { melde(String(fehler?.message ?? fehler)); }
    stelle();
  }
  function behalte(id, w, bahnen = []) {
    if (!offen) { offen = { regler: {}, fahrtenAus: [] }; queueMicrotask(() => { const was = offen; offen = null; void tat(mixRumpf(adr(), was)); }); }
    offen.regler[id] = w;
    offen.fahrtenAus.push(...bahnen.filter(b => !offen.fahrtenAus.includes(b)));
  }
  /** Der Ring „Fahrt aus“: dieselben Bahnen wieder an, kein Wert. */
  function fahrtAn(ids) {
    const p = projekt(), setzen = (p?.automation ?? []).filter(b => ids.includes(b.id)).map(b => ({ ...b, enabled: true })), muster = musterHier();
    if (!setzen.length || !muster) return;
    const rumpf = { tat: 'fahrtSetzen', muster, setzen, weg: [] };
    studio.schreibweg.tat(rumpf, fahrtLokal(rumpf)).catch(fehler => melde(String(fehler?.message ?? fehler))).then(stelle);
  }
  let meldeUhr = 0;
  const meldung = el('p', 'clubfilter-meldung');
  meldung.setAttribute('role', 'alert'); meldung.hidden = true;
  function melde(satz) { meldung.textContent = satz; meldung.hidden = !satz; clearTimeout(meldeUhr); if (satz) meldeUhr = setTimeout(() => { meldung.hidden = true; }, 5000); }

  // ── Knöpfe ────────────────────────────────────────────────────────────────────────────────────
  /** Kennung → Knopf, wie ihn die Wand und ihre Bildgriffe kennen (`baueKnopf`). */
  const jeId = new Map();
  function knopf(eltern, id) {
    if (id === 'mitte') return mitteTaste(eltern);
    return CLUB_REGLER[id] ? fahrbar(eltern, id) : fest(eltern, id);
  }
  /** „Filter“ und „Resonanz“: der Knopf der Geräte, sein Ziel ist der Sequenzer. */
  function fahrbar(eltern, id) {
    const k = baueKnopf(eltern, { ziele: () => [musik()].filter(Boolean), param: REGLER[id], beschriftung: `${CLUB_NAME}: ${REGLER[id].name}`, knopfName: 'clubfilter',
      schreibweg: { projekt, musterId: musterHier }, sende, kette, vorgabe: () => REGLER[id].vorgabe, beiHinweis: melde, beiAnzeige: () => wand?.wache(),
      behalte: (w, bahnen) => behalte(id, w, bahnen), fahrtAn });
    if (id === ORT) k.element.dataset.rang = 'haupt';
    const bogen = el('span', 'gi-wander');
    bogen.setAttribute('aria-hidden', 'true');
    k.element.querySelector('.dreh').append(bogen);
    jeId.set(id, { element: k.element, param: REGLER[id], wert: k.wert, hand: k.hand, stelle: () => { k.aktualisiere(); zeigeBogen(k.element, id); }, weg: k.zerstoere });
    return k.element;
  }
  /** Der Bereich, in dem die Fahrt des Musters ihren Regler bewegt, als feiner Bogen außen am Ring (wie an jedem Gerät). */
  function zeigeBogen(spalte, id) {
    const dreh = spalte.querySelector('.dreh'), bahn = spalte.dataset.fahrt === 'true' ? fahrtBahn(projekt(), musik(), id, musterHier()) : null;
    if (!bahn) { delete dreh.dataset.wander; return; }
    const w = bahn.punkte.map(q => wertZuAnteil(REGLER[id], q.wert)), von = Math.min(...w);
    dreh.style.setProperty('--wander-von', von.toFixed(3));
    dreh.style.setProperty('--wander-bis', Math.max(von + 0.02, ...w).toFixed(3));
    dreh.dataset.wander = 'ja';
  }
  /** Der Biss: ein Regler ohne Fahrt. */
  function fest(eltern, id) {
    const r = REGLER[id], spalte = el('div', 'gf-knopf'), huelle = el('div', 'dreh'), feld = el('input'), zeiger = el('span', 'zeiger'), name = el('span', 'gf-knopf-name', r.name);
    feld.type = 'range';
    feld.setAttribute('aria-label', `${CLUB_NAME}: ${r.name}`);
    for (const e of [zeiger, name]) e.setAttribute('aria-hidden', 'true');
    huelle.append(zeiger, feld); spalte.append(huelle, name); eltern.append(spalte);
    const lz = liveZug({ element: feld, sende, beiFehler: melde, live: w => reglerBefehl(adr(), id, w), ende: w => behalte(id, w) });
    const hoert = w => { lz.wert(w); wand?.wache(); };
    const g = ruesteDrehregler(feld, { parameter: r, wert: gespeichert(id), vorgabe: r.vorgabe, beiZug: hoert, beiEnde: w => lz.ende(w), beiAbbruch: w => { lz.abbrechen(w); wand?.wache(); } });
    const setze = w => g.setze(w, { vonAussen: true });
    jeId.set(id, { element: spalte, param: r, wert: () => g.wert(), stelle: () => { if (!istGehalten(feld)) setze(gespeichert(id)); }, weg: () => g.zerstoere(),
      hand: { zug: w => { setze(w); hoert(w); }, ende: w => lz.ende(w), abbruch: w => { setze(w); lz.abbrechen(w); } } });
    return spalte;
  }

  // ── Mitte auf 1 ───────────────────────────────────────────────────────────────────────────────
  let warte = null, bild = { laeuft: false, tick: null, kette: null }, taste = null, strich = null;
  const MITTE = 'Auf der nächsten Eins zurück in die Mitte';
  function mitteTaste(eltern) {
    const spalte = el('div', 'clubfilter-rueck');
    strich = el('i', 'clubfilter-strich'); strich.hidden = true;
    taste = el('button', 'clubfilter-mitte');
    taste.type = 'button';
    taste.title = MITTE;
    taste.setAttribute('aria-pressed', 'false');
    taste.append(symbol('mitte', 17), el('span', '', 'Mitte auf 1'));
    taste.addEventListener('click', () => {
      // Ein zweiter Druck behält die Stellung.
      if (warte) { warteEnde(); sende(reglerBefehl(adr(), ORT, jeId.get(ORT).wert())); return; }
      if (Math.abs(jeId.get(ORT).wert()) < 1e-6) return;
      if (!bild.laeuft || bild.tick === null) { sende(reglerBefehl(adr(), ORT, 0)); angekommen(); return; }
      sende(filterZurEins(adr()));
      warte = { rest: 1 };
      taste.setAttribute('aria-pressed', 'true'); strich.hidden = false;
      zeigeWarten();
    });
    spalte.append(strich, taste); eltern.append(spalte);
    return spalte;
  }
  function warteEnde() {
    if (!warte) return;
    warte = null;
    taste.setAttribute('aria-pressed', 'false'); strich.hidden = true;
  }
  /** Wo das Stück den Filter fährt, gibt es keine Mitte auf der Eins. */
  function mitteSperren() {
    const zu = kettenfahrtFuehrtGleich(projekt(), musik(), ORT, kette());
    if (taste.disabled !== zu) { taste.disabled = zu; taste.title = zu ? 'Hier fährt das Stück den Filter (Reiter „Ablauf“)' : MITTE; }
  }
  /** Die Eins ist da (oder nichts läuft): Der Wert steht auf der Mitte. Eine Fahrt am Filter geht mit aus, sonst zöge sie es wieder weg. */
  function angekommen() {
    warteEnde();
    const p = projekt(), ziel = musik(), muster = musterHier(), bahnen = bahnenImMuster(p, [ziel], ORT, muster);
    if (bahnen.length) for (const b of liveBefehle(p, [ziel], ORT, 0, false, true, musterPlatz(p, muster))) sende(b);
    if (ziel) liveSetzen(ziel, ORT, 0, 'mitte');
    behalte(ORT, 0, bahnen);
    wand.wache();
  }
  function zeigeWarten() {
    const rest = 1 - (((bild.tick % TAKT) + TAKT) % TAKT) / TAKT;
    // Der Rest wächst nur, wenn die Eins vorbei ist.
    if (rest > warte.rest + 0.02) { angekommen(); return; }
    warte.rest = rest;
    strich.style.transform = `scaleX(${rest.toFixed(4)})`;
  }

  // ── Wer stehen bleibt ─────────────────────────────────────────────────────────────────────────
  let wahl = null, karte = null;
  function zeigeWahl() {
    if (!wahl) return;
    const p = projekt(), da = p ? spurenVon(p, adr()).filter(s => vorbeiJetzt(p, adr()).has(s.id)) : [], rezept = p ? vorbeiRezept(p, adr()) : null;
    wahl.textContent = rezept?.name ?? (da.length === 1 ? da[0].name : `${da.length} Spuren`);
    wahl.parentElement.title = da.length ? `Bleibt stehen, läuft am Filter vorbei: ${da.map(s => s.name).join(', ')}` : 'Alles läuft durch das Filter';
    karte?.zeige();
  }
  function lasse(menge) {
    const p = projekt(), { dokument, live } = vorbeiWerte(p, adr(), menge);
    for (const b of griffBefehle(p, 'vorbei', live)) sende(b);
    if (dokument.size) void tat(spurRumpf(adr(), null, 'vorbei', dokument));
  }
  function oeffne(knopf) {
    const p = projekt(), k = el('div', 'clubfilter-karte'), rezepte = el('div', 'clubfilter-rezepte'), spuren = el('div', 'clubfilter-spuren'), stand = [];
    if (!p) return;
    k.popover = 'auto';
    k.setAttribute('role', 'dialog'); k.setAttribute('aria-label', 'Was am Filter vorbeiläuft');
    const taste = (eltern, ids, name, drueckt) => {
      const t = el('button', ''); t.type = 'button'; t.append(...ids ? [el('i')] : [], el('span', '', name));
      t.addEventListener('click', drueckt); eltern.append(t);
      stand.push(da => { const an = ids?.filter(id => da.has(id)).length; t.setAttribute('aria-pressed', !ids ? String(vorbeiRezept(projekt(), adr())?.name === name) : an && an < ids.length ? 'mixed' : String(!!an)); });
      return t;
    };
    rezepte.append(el('span', '', 'Bleibt stehen'));
    for (const r of VORBEI_REZEPTE) taste(rezepte, null, r.name, () => lasse(vorbeiMenge(projekt(), adr(), r)));
    // Ein Druck auf den Kopf einer Gruppe nimmt sie ganz, ein Druck auf eine Spur nur diese.
    const schalte = ids => { const da = vorbeiJetzt(projekt(), adr()), alle = ids.every(id => da.has(id)); for (const id of ids) if (alle) da.delete(id); else da.add(id); lasse(da); };
    const gruppen = vorbeiGruppen(p, adr()), zeilen = gruppen.reduce((n, g) => n + g.spuren.length + 1.4, 0);
    for (const g of gruppen) {
      const box = el('section', 'clubfilter-gruppe'), ids = g.spuren.map(s => s.id);
      box.style.setProperty('--gruppe', farbeVon(g.spuren[0].spur));
      taste(box, ids, g.name, () => schalte(ids));
      for (const s of g.spuren) taste(box, [s.id], s.name, () => schalte([s.id])).style.setProperty('--gruppe', farbeVon(s.spur));
      spuren.append(box);
    }
    spuren.style.columnCount = String(klemme(Math.ceil(zeilen / 15), 1, 5));
    k.append(rezepte, spuren);
    k.addEventListener('keydown', e => {
      // Solange die Karte offen ist, gehört ihr jede Taste.
      e.stopPropagation();
      const schritt = { ArrowDown: 1, ArrowUp: -1 }[e.key], tasten = [...k.querySelectorAll('button')];
      if (schritt) { e.preventDefault(); tasten[(tasten.indexOf(document.activeElement) + schritt + tasten.length) % tasten.length].focus(); }
    });
    k.addEventListener('toggle', e => { if (e.newState === 'closed') { k.remove(); karte = null; knopf.setAttribute('aria-expanded', 'false'); } });
    karte = { zeige() { const da = vorbeiJetzt(projekt(), adr()); for (const s of stand) s(da); }, zu: () => k.hidePopover() };
    karte.zeige();
    // Neben das Feld: Seine Kurve bleibt zu sehen, während man wählt.
    document.body.append(k); k.showPopover();
    const r = wurzel.getBoundingClientRect(), g = k.getBoundingClientRect();
    k.style.left = `${Math.round(klemme(r.right + 4, 4, Math.max(4, innerWidth - g.width - 4)))}px`;
    k.style.top = `${Math.round(klemme(r.top, 4, Math.max(4, innerHeight - g.height - 4)))}px`;
    knopf.setAttribute('aria-expanded', 'true');
    k.querySelector('[aria-pressed="true"]')?.focus({ preventScroll: true });
  }
  function kopf(eltern) {
    const box = el('div', 'gi-auswahl'), k = el('button', 'gi-auswahl-knopf clubfilter-ohne');
    k.type = 'button'; k.setAttribute('aria-haspopup', 'dialog'); k.setAttribute('aria-expanded', 'false');
    wahl = el('b');
    k.append(symbol('ohnekick', 14), wahl, symbol('ab', 9));
    // Ein Druck neben die Karte schließt sie.
    let war = false;
    k.addEventListener('pointerdown', () => { war = !!karte; });
    k.addEventListener('click', () => { if (!war) oeffne(k); war = false; });
    box.append(k); eltern.append(box);
  }

  // ── Die Wand ──────────────────────────────────────────────────────────────────────────────────
  const wand = baueWand(wurzel, {
    gruppen: [{ kennung: 'clubfilter', name: 'Clubfilter', symbol: 'clubfilter', bild: 'musikfilter', regler: [ORT, RESONANZ, BISS, 'mitte'], aus: wert => Math.abs(wert(ORT)) < 0.004 }],
    wand: ['clubfilter'], modell: '', knopf, stufen: kopf, jeId,
    wert: id => jeId.get(id)?.wert() ?? REGLER[id]?.vorgabe ?? 0, param: id => REGLER[id] ?? null, preset: id => REGLER[id].vorgabe,
    quelle: () => (projekt() ? { quelle: 'ohneKick', seqDeck: adr() } : null),
    transport: () => ({ laeuft: bild.laeuft, tick: bild.tick, bpm: 120 }), darf: () => !!projekt(),
  });
  wurzel.append(meldung);

  /** Was im Projekt steht, an die Regler — außer dort, wo gerade eine Hand ist oder die Eins noch aussteht. */
  function stelle() {
    for (const [id, k] of jeId) if (!(warte && id === ORT)) k.stelle();
    wurzel.inert = !projekt();
    zeigeWahl();
    wand.hoere(); wand.wache();
  }
  /** Hinter einem anderen Reiter liest das Feld nichts; gezeigt holt es den Stand. */
  let sicht = false;
  const abWeg = studio.schreibweg?.abonniere?.(() => { if (!offen && sicht) stelle(); });
  // Ein anderes Muster: andere Fahrten. Ein Wert aus der Hand, aus „Behalten“ oder einer anderen Sitzung: ein anderes Bild.
  let gezeigt = musterHier();
  const abOrt = studio.ort?.abonniere?.(o => { if (o.musterId !== gezeigt) { gezeigt = o.musterId; if (sicht) stelle(); } });
  const abLive = abonniereLive((ziel, id, _wert, quelle) => {
    if (ziel !== musik() || !CLUB_REGLER[id]) return;
    if (id === ORT && quelle === 'zug') warteEnde();
    wand.wache();
  });
  const abBild = studio.beiBild?.(b => {
    // `spielt` heißt: Die Musik läuft; `laeuft` nur, dass ihr Kopf im gezeigten Muster steht.
    bild = { laeuft: !!b.spielt, tick: Number.isFinite(b.klingtTick) ? b.klingtTick : null, kette: b.spielt ? b.kette ?? bild.kette : null };
    // Nach einem Sprung in eine Fahrt des Stücks endet das Warten, hier und in der Engine: Der Griff geht an sie zurück.
    if (warte && kettenfahrtFuehrt(projekt(), [musik()], ORT, kette())) { warteEnde(); sende({ ...reglerBefehl(adr(), ORT, jeId.get(ORT).wert()), griff: false }); }
    else if (warte && (!bild.laeuft || bild.tick === null)) { sende(reglerBefehl(adr(), ORT, 0)); angekommen(); }
    else if (warte) zeigeWarten();
    if (sicht) mitteSperren();
  });
  stelle();

  return {
    wurzel,
    sichtbar(ja) { sicht = ja; if (ja) { stelle(); mitteSperren(); } },
    weg() {
      clearTimeout(meldeUhr); abWeg?.(); abOrt?.(); abLive(); abBild?.(); karte?.zu(); wand.weg();
      for (const k of jeId.values()) k.weg();
      wurzel.remove();
    },
  };
}
