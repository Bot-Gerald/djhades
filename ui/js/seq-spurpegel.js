/**
 * Pegel, Stumm und Solo im Zeilenkopf des Rasters: derselbe Wert wie der Kanalzug im Mixer.
 *
 * Es gibt keinen zweiten Zustand. Gelesen wird der Mix des Projekts, geschrieben über dieselbe Tat `seqMix` und dieselben
 * Live-Befehle (`seq-mixer-modell.js`): Wer hier zieht, sieht den Fader im Mixer an derselben Stelle.
 */
import { spurenVon, spurwerte, griffWerte, griffBefehle, anzeigeWert, spurRumpf, mixAnwenden, mixLokal, aendertMix, tore,
  torBefehle, faderAnteil, faderDb, liesSpur, SPUR_REGLER } from './seq-mixer-modell.js';

export const PEGEL_MIN = -60, PEGEL_MAX = 6;
export const pegelAnteil = faderAnteil, pegelAusAnteil = a => Math.round(faderDb(a) * 10) / 10;
export const pegelText = db => db <= PEGEL_MIN ? 'still' : `${db < 0 ? '−' : db > 0 ? '+' : ''}${Math.abs(db).toFixed(1).replace('.', ',')} dB`;

/** Der Pegel einer Rackzeile für das Menü am Regler: eine Zahl tippen, zurück auf 0 dB. */
export function pegelGriff(pegel, ids, titel, {bedienbar, sage}) {
  const auf = db => { if (bedienbar()) pegel.setzen(ids, titel, db, true); }, lies = text => liesSpur('pegelDb', text);
  return {parameter: SPUR_REGLER.pegelDb, wert: () => pegel.wert(ids), vorgabe: () => 0, text: pegelText, zahl: () => pegelText(pegel.wert(ids)), lies, sage,
    zurVorgabe: () => auf(0), tippe: text => { const r = lies(text); if (r.ok) { auf(r.wert); if (r.satz) sage(r.satz); } return r; }};
}

/** @param {{schreibweg:object, adresse:Function, sende:Function, melde?:Function, messung?:object}} o `messung` ist
 * `pegelmessung()` aus `seq-pegelmessung.js`; ohne sie (Modellproben) gibt es Fader, aber keinen Ausschlag. */
export function erstelleSpurpegel({schreibweg, adresse = () => 'global', sende = () => {}, melde = () => {}, messung = null}) {
  const hoerer = new Set();
  /** Der laufende Zug: seine Spuren und der gezeigte Wert, bis das Projekt ihn trägt. */
  let zug = null, gelesen = null, stand = null, gehoert = null;
  /** Züge über mehrere M- oder S-Knöpfe und gehaltene Kacheln, je Hand einer, als Rumpf der Tat, die er am Ende schriebe. */
  const wische = new Map(); let gesendet = null, sicht = null;
  const adr = () => adresse() || 'global', projekt = () => schreibweg?.projekt?.() ?? null;
  function mitWischen() {
    const p = projekt(); if (!p || !wische.size) return p;
    if (sicht?.von !== p) { let neu = p; for (const r of wische.values()) neu = mixAnwenden(neu, r) ?? neu; sicht = {von: p, neu}; }
    return sicht.neu;
  }
  const sage = () => { for (const fn of [...hoerer]) fn(); };
  /** Alles Gezeigte, einmal je Projektstand gerechnet (ein Stand wird nie verändert, nur ersetzt). */
  function lies() {
    const p = mitWischen(), a = adr();
    if (stand && gelesen?.p === p && gelesen.a === a) return stand;
    gelesen = {p, a}; stand = {werte: new Map(), tore: new Map(), nummern: new Map()};
    if (p) { spurenVon(p, a).forEach((t, nr) => { stand.werte.set(t.id, spurwerte(p, a, t)); stand.nummern.set(t.id, nr); }); stand.tore = tore(p, a); }
    return stand;
  }
  const alt = ids => ids.filter(id => lies().werte.has(id)).map(id => [id, lies().werte.get(id).pegelDb]);
  const deckt = (z, ids) => z && ids.length && ids.every(id => z.werte.has(id));
  const wert = ids => anzeigeWert('pegelDb', deckt(zug, ids) ? ids.map(id => zug.werte.get(id)) : alt(ids).map(([, w]) => w));
  async function tat(rumpf) {
    const p = projekt(); if (!p || !aendertMix(p, rumpf)) { sage(); return; }
    try { await schreibweg.tat(rumpf, mixLokal(rumpf)); } catch (e) { melde(String(e?.message ?? e)); }
    sage();
  }
  function schalte(art, ids, name, nur) {
    const p = projekt(); if (!p || !ids.length) return;
    const an = !ids.every(id => lies().werte.get(id)?.[art]), rumpf = spurRumpf(adr(), name, art, new Map(ids.map(id => [id, an])));
    if (nur && an) for (const [id, w] of lies().werte) if (w.solo && !ids.includes(id)) rumpf.spuren[id] = {solo: false};
    const neu = mixAnwenden(p, rumpf); if (!neu) return;
    for (const b of torBefehle(p, tore(p, adr()), tore(neu, adr()))) sende(b);
    void tat(rumpf); sage();
  }
  return {
    wert,
    stumm: ids => ids.length > 0 && ids.every(id => !!lies().werte.get(id)?.stumm),
    solo: ids => ids.length > 0 && ids.every(id => !!lies().werte.get(id)?.solo),
    hoerbar: id => lies().tore.get(id) !== false,
    /** Je Spur, ob sie klingt, auch solange ein Zug über M oder S noch läuft. Dieselbe Karte, bis sich etwas ändert. */
    tore: () => lies().tore,
    /** Je Bild einmal: holt den Stand der Messung. `false`, wenn hier niemand misst. */
    messe(jetzt) { gehoert = messung?.lies(adr(), jetzt) ?? null; return gehoert !== null; },
    /** Der lauteste gemessene Pegel dieser Spuren (linear) aus dem zuletzt geholten Stand. */
    gemessen(ids) {
      let laut = 0;
      if (gehoert) for (const id of ids) laut = Math.max(laut, gehoert.stimmen[lies().nummern.get(id)] ?? 0);
      return laut;
    },
    /** Ruft `fn`, solange etwas klingt. Gibt das Abmelden zurück. */
    beiTon: fn => messung?.beiTon(fn) ?? (() => {}),
    stummSchalten: (ids, name) => schalte('stumm', ids, name, false),
    /**
     * Wischen über M oder S: `ids` ist alles, was der Zug gerade überstreicht. Zu hören ist es sofort, geschrieben wird eine Tat
     * am Ende, also nimmt ein Strg+Z den ganzen Zug zurück. Am Ende ohne `ids` ist er verworfen.
     */
    wischen(art, ids, an, name = '', ende = false, hand = 'zug') {
      const p = projekt(), rumpf = spurRumpf(adr(), name, art, new Map(ids.map(id => [id, an])));
      if (!p || !mixAnwenden(p, rumpf)) { wische.clear(); gesendet = sicht = null; return; }
      const vorher = gesendet ?? tore(p, adr());
      if (ende) wische.delete(hand); else wische.set(hand, rumpf);
      sicht = null;
      // Ab hier trägt ihn das Projekt: Die Tat nimmt ihn vorweg, bevor sie auf die Engine wartet.
      if (ende) void tat(rumpf);
      const offen = tore(mitWischen(), adr());
      for (const b of torBefehle(p, vorher, offen)) sende(b);
      gesendet = wische.size ? offen : null;
      sage();
    },
    /** `nur` nimmt die anderen Solos weg (Strg oder Alt). */
    soloSchalten: (ids, name, nur = false) => schalte('solo', ids, name, nur),
    /** Ein Zug: live bei jedem Schritt, eine Tat am Ende. */
    setzen(ids, name, db, ende = true) {
      const p = projekt(), von = alt(ids); if (!p || !von.length) return;
      const werte = griffWerte('pegelDb', von, db);
      zug = {werte}; for (const b of griffBefehle(p, 'pegelDb', werte)) sende(b);
      if (ende) { zug = null; void tat(spurRumpf(adr(), name, 'pegelDb', werte)); }
      sage();
    },
    /** Escape: zurück auf den Stand des Projekts. */
    abbrechen(ids) {
      const p = projekt(), von = alt(ids); zug = null;
      if (p && von.length) for (const b of griffBefehle(p, 'pegelDb', new Map(von))) sende(b);
      sage();
    },
    abonniere(fn) {
      hoerer.add(fn); const ab = schreibweg?.abonniere?.(fn);
      return () => { hoerer.delete(fn); ab?.(); };
    },
  };
}
