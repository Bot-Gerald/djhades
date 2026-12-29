// Die Modulwand eines Geräts: Jede Reglergruppe ist ein Modul mit eigenem Display.
//
//   Kopf     Symbol und Name, rechts die Stufen als Tasten
//   Glas     oben das Bild der Gruppe (`geraet-modulbild.js`), darunter Name und Wert jedes Knopfs, genau über ihm
//   Knöpfe   auf der Platte, einer unter jedem Wert
import { groessenWaechter } from './dock-zug.js';
import { abonniere } from './abgriff.js';
import { anteilZuWert, istNeutral, wertZuAnteil } from './geraet-katalog.js';
import { klangStand } from './geraet-klangbild.js';
import { bildVon } from './geraet-modulbild.js';
import { ruesteGriffe } from './geraet-griff.js';
import { ruesteGriffTasten } from './geraet-griff-tasten.js';
import { sichtVon } from './sicht-melder.js';
import { erstelleTaktWelle } from './takt-welle.js';
import { symbol } from './symbole.js';

/** Bis so viele Knöpfe reicht eine Reihe: Dann sind Bilder und Knöpfe größer. */
const EINE_REIHE = 15;
/** So viel breiter steht das Filter, als seine Knöpfe es brauchen: Es hat die feinste Skala. */
const BREIT = 1.6;
/** So viel breiter steht ein großes Feld, als seine Knöpfe es brauchen. */
const GROSS = 1.8;
/** So nah muss der Zeiger einem Punkt sein. */
const REICHWEITE = 26;
/** Der gehaltene Höchstpegel fällt so schnell (dB je Sekunde). */
const HALT_FALL = 9;
const ALT_MS = 250;

const klemme = (w, a, b) => Math.min(b, Math.max(a, w));
const summe = (l) => l.reduce((a, n) => a + n, 0);

/**
 * Wo die zweite Reihe beginnt: so, dass beide gleich dicht stehen. `null`, wenn eine Reihe reicht.
 * @param {number[]} knoepfe Knöpfe je Modul
 */
export function zweiteReihe(knoepfe, eine = EINE_REIHE) {
  if (summe(knoepfe) <= eine || knoepfe.length < 4) return null;
  let best = 1, weit = Infinity;
  for (let i = 1; i < knoepfe.length; i += 1) {
    const oben = summe(knoepfe.slice(0, i)), w = Math.max(oben, summe(knoepfe) - oben);
    if (w < weit) { weit = w; best = i; }
  }
  return best;
}

/**
 * Der Bau der Wand aus dem Plan: große Felder über die volle Höhe und dazwischen Blöcke aus zwei Reihen.
 * @param {{ kennung: string, regler: string[] }[]} gruppen was dieses Gerät an Modulen hat
 * @param {(string|[string[], string[]])[]} wand eine Kennung: großes Feld; zwei Listen: obere und untere Reihe eines Blocks
 * @returns {({ gross: object }|{ reihen: object[][] })[]} Was der Plan nicht nennt, steht am Ende der kürzeren Reihe des
 *   letzten Blocks vor dem Ausgang: Ein neuer Regler geht nie verloren.
 */
export function wandBau(gruppen, wand) {
  const da = new Map(gruppen.map((g) => [g.kennung, g])), nimm = (k) => { const g = da.get(k); da.delete(k); return g; };
  const bau = [];
  for (const teil of wand) {
    if (typeof teil === 'string') { const g = nimm(teil); if (g) bau.push({ gross: g }); continue; }
    const reihen = teil.map((r) => r.map(nimm).filter(Boolean)).filter((r) => r.length);
    if (reihen.length) bau.push({ reihen });
  }
  if (!da.size) return bau;
  let block = bau.findLast((b) => b.reihen);
  if (!block) { block = { reihen: [[]] }; bau.push(block); }
  const knoepfe = (r) => summe(r.map((g) => Math.max(1, g.regler.length)));
  for (const g of da.values()) {
    const r = block.reihen.reduce((a, b) => (knoepfe(b) < knoepfe(a) ? b : a)), ende = r.findIndex((x) => x.kennung === 'ausgang');
    r.splice(ende < 0 ? r.length : ende, 0, g);
  }
  return bau;
}

let farbstift = null;
/** Eine CSS-Farbe als [r, g, b]. */
export function farbeAus(wort, ersatz) {
  const g = farbstift ??= document.createElement('canvas').getContext('2d');
  g.fillStyle = ersatz;
  g.fillStyle = wort || ersatz;
  const f = g.fillStyle;
  if (f.startsWith('#')) return [1, 3, 5].map((i) => parseInt(f.slice(i, i + 2), 16));
  const z = f.match(/[\d.]+/g)?.map(Number) ?? [90, 160, 210];
  return z.slice(0, 3);
}
const heller = (f, t) => f.map((c) => Math.round(c + (255 - c) * t));

/** Erscheinungsbild, Gerätefarbe und Front → die Farben des Glases. Nur davon hängen sie ab (`--gi-*` und die Farben der Fronten in
 *  `geraet.css`). */
const GLAS = new Map();
/** Die Farben des Glases, wie das Stilblatt sie an `element` nennt; je Front einmal gelesen. */
export function glasFarben(element) {
  const rahmen = element.isConnected ? element.closest?.('.geraet-fenster') : null, eigen = rahmen?.style?.getPropertyValue?.('--geraet-farbe-display');
  // Erst wenn der Rahmen seine Front nennt, steht seine Farbe fest.
  const wo = eigen && rahmen.dataset?.front ? `${document.documentElement?.dataset?.thema ?? ''} ${eigen} ${rahmen.dataset.front}` : '';
  if (!wo) return liesGlas(element);
  if (!GLAS.has(wo)) GLAS.set(wo, liesGlas(element));
  return GLAS.get(wo);
}
function liesGlas(element) {
  const st = getComputedStyle(element), lies = (n, e) => st.getPropertyValue(n).trim() || e;
  const licht = farbeAus(lies('--gi-licht'), '#5ac8f0');
  return {
    licht, farbe: licht, hell: heller(licht, 0.62), jetzt: farbeAus(lies('--gi-jetzt'), '#e6a23c'), mess: farbeAus(lies('--gi-mess'), '#d8d2c3'),
    grund: farbeAus(lies('--gi-glas'), '#0c0c0b'), schlecht: farbeAus(lies('--gi-schlecht'), '#dc5a4e'),
    gitter: lies('--gi-gitter', '#ffffff22'), fein: lies('--gi-gitter-fein', '#ffffff10'), schrift: lies('--gi-achse', '#8b887f'),
  };
}
const css = (f, a = 1) => `rgba(${f[0]},${f[1]},${f[2]},${a})`;

/**
 * Ob ein Bild neu zu malen ist: Der Regler `p` steht auf `jetzt`, gemalt ist `gemalt`. Eine langsame Fahrt ändert ihren Wert sechzigmal
 * in der Sekunde; weniger als ein Tausendstel des Reglerwegs ist auf keinem Glas ein halber Pixel.
 */
export function mussNeu(p, jetzt, gemalt) {
  if (jetzt === gemalt) return false;
  return !p || Array.isArray(p.stufen) || !(Math.abs(wertZuAnteil(p, jetzt) - wertZuAnteil(p, gemalt)) < 1 / 1000);
}

const teil = (eltern, klasse, art = 'div') => { const e = document.createElement(art); e.className = klasse; eltern.append(e); return e; };

/**
 * @param {HTMLElement} eltern
 * @param {object} o
 * @param {{ kennung: string, name: string, symbol: string, bild?: string, r?: object, regler: string[], breit?: number, fest?: string, aus?: Function }[]} o.gruppen
 * `fest`: eine feste Breite (CSS) statt eines Anteils; ohne `regler` füllt das Bild das ganze Modul; `aus(wert)`: ob das Modul
 * gerade nichts tut (ohne Angabe: wenn alle seine Regler neutral stehen; `null`: nie)
 * @param {(string|[string[], string[]])[]} [o.wand] der Bau mit großen Feldern (`wandBau`); sonst eine oder zwei Reihen
 * @param {string} [o.zweite] Kennung des Moduls, mit dem die zweite Reihe beginnt; sonst gleich dicht geteilt
 * @param {boolean} [o.eineReihe] alles in einer Reihe, so viele Knöpfe es auch sind (Styx: Darüber steht die Fahrt)
 * @param {string} o.modell Filtermodell (`geraet-klangbild.js`)
 * @param {string} [o.hub] der Regler der Hülltiefe am Filter
 * @param {(eltern: HTMLElement, id: string) => HTMLElement|null} o.knopf baut einen Knopf und nennt seine Spalte
 * @param {(eltern: HTMLElement, gruppe: object) => void} o.stufen baut die Stufentasten in den Kopf
 * @param {Map<string, object>} o.jeId Kennung → Knopf (`baueKnopf`)
 * @param {(id: string) => number} o.wert
 * @param {(id: string) => object|null} o.param
 * @param {(id: string) => number} o.preset
 * @param {() => object|null} o.quelle die Spur für den Abgriff
 * @param {() => { laeuft: boolean, tick: number|null, bpm: number }} o.transport
 * @param {() => object|null} [o.spiel] was die Spur spielt (`spielVon`), für Bilder am Takt; ein anderes Objekt heißt: andere Noten
 * @param {() => object|null} [o.gegen] die Messstelle der Kick, gegen die sich der Klang behaupten muss
 * @param {{ stand: object, nimm: Function, leere: Function }} [o.schreiber] schreibt den gemessenen Schlag mit (`schlag-schreiber.js`)
 * @param {() => void} [o.tipp] ein Tipp in ein Bild, ohne zu ziehen (Trommeln: anschlagen)
 * @param {() => boolean} o.darf ob es eine Spur zum Stellen gibt
 * @param {(farben: object) => void} [o.beiBild] nach jedem Bild mit neuen Werten
 * @param {() => void} [o.beiKlang] nach jeder Messung
 */
export function baueWand(eltern, o) {
  const { wert, param, jeId, transport } = o;
  const ac = new AbortController();
  const signal = ac.signal;
  const element = teil(eltern, 'gi-wand');
  const sicht = sichtVon(element, eltern, sehen);
  let farben = null, schlaeft = sicht.schlaeft, uhr = 0, klangNeu = false;
  const farbenJetzt = () => (farben ??= glasFarben(element));
  /** Die Regler unter Hand oder Zeiger; `vorher`: ihre Werte beim Zufassen. */
  let hand = null, vorher = null;
  /** Kennung → Spalte jedes Knopfs der Wand. Auch „Raum“ steht darin: Er gehört der Spur, nicht dem Gerät, und fehlt in `jeId`. */
  const jeSpalte = new Map();

  // ── Aufbau ──────────────────────────────────────────────────────────────────────────────────────────────────
  const zahl = (g) => Math.max(1, g.regler.length);
  /** Der Anteil eines Moduls am Rest. Was es mindestens braucht, sagt sein Inhalt (`geraet-wand.css`): Kopf, Namen, Knöpfe. */
  const anteilVon = (g) => Math.max(1.6, zahl(g)) * (g.breit ?? (g.bild === 'filter' ? BREIT : 1));
  const spalteVon = (fr) => `minmax(min-content, ${fr.toFixed(2)}fr)`;
  const module = [];
  function baueReihe(eltern, gruppen) {
    const reihe = teil(eltern, 'gi-wandreihe');
    for (const g of gruppen) module.push(baueModul(reihe, g, zahl(g)));
    reihe.style.gridTemplateColumns = gruppen.map((g) => g.fest ?? spalteVon(anteilVon(g))).join(' ');
  }
  if (o.wand) {
    element.dataset.bau = 'bloecke';
    const spalten = [];
    for (const b of wandBau(o.gruppen, o.wand)) {
      if (b.gross) {
        const m = baueModul(element, b.gross, zahl(b.gross));
        m.el.dataset.gross = zahl(b.gross) > 6 ? 'dicht' : 'ja';
        module.push(m);
        spalten.push(spalteVon(Math.max(3, zahl(b.gross)) * (b.gross.breit ?? GROSS)));
        continue;
      }
      const block = teil(element, 'gi-block');
      for (const r of b.reihen) baueReihe(block, r);
      spalten.push(spalteVon(Math.max(...b.reihen.map((r) => summe(r.map(anteilVon))))));
    }
    element.style.gridTemplateColumns = spalten.join(' ');
  } else {
    const eigene = o.zweite ? o.gruppen.findIndex((g) => g.kennung === o.zweite) : -1;
    const ab = o.eineReihe ? null : eigene > 0 ? eigene : zweiteReihe(o.gruppen.map(zahl));
    const reihen = ab === null ? [o.gruppen] : [o.gruppen.slice(0, ab), o.gruppen.slice(ab)];
    element.dataset.reihen = String(reihen.length);
    for (const r of reihen) baueReihe(element, r);
  }

  function baueModul(reihe, g, n) {
    const el = teil(reihe, 'gi-modul');
    el.dataset.modul = g.kennung;
    el.style.setProperty('--n', String(n));
    el.setAttribute('role', 'group');
    el.setAttribute('aria-label', g.name);
    const kopf = teil(el, 'gi-kopf');
    if (g.symbol) kopf.append(symbol(g.symbol, 15));
    teil(kopf, 'gi-name', 'span').textContent = g.name;
    o.stufen(kopf, g);
    teil(el, 'gi-glas');
    const platz = teil(el, 'gi-bild');
    const bild = bildVon(g.bild);
    const leinwand = (klasse) => { const c = teil(platz, klasse, 'canvas'); c.setAttribute('aria-hidden', 'true'); return c; };
    const m = { g, bild, el, platz, n, b: 0, h: 0, d: 1, pb: 0, ph: 0, neu: true, gelesen: new Map(), merke: {}, greift: null, nah: false, stillGemalt: true,
      unten: bild.mess || bild.takt ? leinwand(bild.takt ? 'gi-takt' : 'gi-mess') : null, ruhend: leinwand('gi-kurve'), oben: bild.jetzt ? leinwand('gi-jetzt') : null, welle: null, griffe: null };
    let platzNr = 0;
    for (const id of g.regler) {
      const spalte = o.knopf(el, id);
      if (!spalte) continue;
      // Das Glas liegt in denselben Zeilen: Ohne feste Spalte wiche der Knopf ihm aus.
      spalte.style.gridColumn = String(platzNr += 1);
      ruesteSpalte(spalte, id);
      // Dasselbe in einer anderen Zahl (Hertz, Takt): am selben Platz, zu sehen ist einer von beiden (`data-ruht`).
      const zwilling = g.zwilling?.get(id), zweite = zwilling ? o.knopf(el, zwilling) : null;
      if (!zweite) continue;
      zweite.style.gridColumn = String(platzNr);
      ruesteSpalte(zweite, zwilling);
    }
    if (bild.takt) {
      m.welle = erstelleTaktWelle(m.unten, { lies: transport, spanneTicks: () => (bild.spanneTicks?.() ?? 3840),
        farben: () => { const f = farbenJetzt(); return { welle: css(f.mess), alt: css(f.mess, 0.26), jetzt: css(f.jetzt), gitter: f.fein, zahl: f.schrift, grund: css(f.grund) }; } });
    }
    if (o.tipp) {
      let von = null;
      platz.addEventListener('pointerdown', (e) => { von = e.button === 0 ? [e.clientX, e.clientY] : null; }, { signal });
      platz.addEventListener('pointerup', (e) => { if (von && Math.hypot(e.clientX - von[0], e.clientY - von[1]) < (m.ruhe ?? 3)) o.tipp(); von = null; }, { signal });
    }
    if (bild.griffe || bild.rad) {
      platz.dataset.greifbar = 'nein';
      m.griffe = ruesteGriffe(platz, {
        finde: (x, y) => finde(m, x, y), knopf: (id) => jeId.get(id), darf: o.darf, preset: o.preset, signal,
        rad: (x) => bild.rad?.(lage(m), x) ?? null,
        beginn: (griff) => { m.greift = griff.kennung; m.ruhe = griff.ruhe; platz.dataset.greift = 'ja'; nimmHand(griff.zeigt?.length ? griff.zeigt : griff.ids); merkeVorher(); },
        bewegt: (griff, start) => { if (!start) nimmHand(griff.ids); else if (m.ruhe) m.ruhe = 0; wache(); },
        ende: () => { m.greift = null; m.ruhe = undefined; delete platz.dataset.greift; vorher = null; m.neu = true; wache(); },
        nah: (griff, x) => {
          const nah = x >= 0;
          if (m.nah !== nah) { m.nah = nah; m.neu = true; wache(); }
          platz.dataset.greifbar = griff ? griff.zeiger ?? 'ja' : 'nein';
          nimmHand(griff ? griff.zeigt ?? griff.ids : null);
        },
      });
    }
    if (bild.tasten) m.tasten = ruesteGriffTasten(platz, { name: g.name, griffe: () => (m.b ? bild.griffe(lage(m)) : []), hand: m.griffe, darf: o.darf, signal,
      zeige: (griff) => { m.nah = griff !== null; m.neu = true; nimmHand(griff ? griff.zeigt ?? griff.ids : null); wache(); } });
    return m;
  }
  /**
   * Der Griff an dieser Stelle: ein Punkt in Reichweite vor einer Linie, die vor einer ganzen Fläche. Ein Griff nennt mit `nah` seine
   * eigene Reichweite, mit `linie(x, y)` den Abstand zu einer Linie, mit `zeiger` die Form des Zeigers und mit `zeigt`,
   * welche Regler schon unter dem Zeiger leuchten, wenn es nicht alle seine `ids` sind.
   */
  function finde(m, x, y) {
    if (!m.b || !m.bild.griffe) return null;
    let punkt = null, linie = null, flaeche = null;
    for (const g of m.bild.griffe(lage(m))) {
      if (!g.ids.every((id) => jeId.has(id)) || (g.bereich && (y < g.bereich[0] || y > g.bereich[1]))) continue;
      if (g.linie) { const weit = g.linie(x, y); if (weit <= g.nah && weit < (linie?.weit ?? Infinity)) linie = { g, weit }; continue; }
      const weit = g.punkt.y === null ? Math.abs(g.punkt.x - x) : Math.hypot(g.punkt.x - x, g.punkt.y - y);
      if (g.punkt.y !== null && weit <= (g.nah ?? REICHWEITE) && weit < (punkt?.weit ?? Infinity)) punkt = { g, weit };
      if (g.flaeche && (!g.breite || weit <= g.breite / 2) && weit < (flaeche?.weit ?? Infinity)) flaeche = { g, weit };
    }
    return (punkt ?? linie ?? flaeche)?.g ?? null;
  }

  // ── Mitsehen: welcher Regler gerade gemeint ist ──────────────────────────────────────────────────────────────
  function ruesteSpalte(spalte, id) {
    spalte.dataset.regler = id;
    jeSpalte.set(id, spalte);
    spalte.addEventListener('pointerenter', () => { if (!vorher) nimmHand([id]); }, { signal });
    spalte.addEventListener('pointerleave', () => { if (!vorher) nimmHand(null); }, { signal });
    spalte.addEventListener('focusin', (e) => { if (!vorher && e.target.matches?.(':focus-visible')) nimmHand([id]); }, { signal });
    spalte.addEventListener('focusout', () => { if (!vorher) nimmHand(null); }, { signal });
    spalte.addEventListener('pointerdown', (e) => {
      if (e.button !== 0 || !e.target.closest?.('.dreh')) return;
      nimmHand([id]);
      merkeVorher();
      const los = new AbortController();
      const ende = () => { los.abort(); vorher = null; for (const m of module) if (m.gelesen.has(id)) m.neu = true; wache(); };
      for (const art of ['pointerup', 'pointercancel']) window.addEventListener(art, ende, { signal: AbortSignal.any([los.signal, signal]), capture: true });
    }, { signal, capture: true });
  }
  function nimmHand(ids) {
    if (hand === ids || (hand && ids && hand.join() === ids.join())) return;
    const alle = [...(hand ?? []), ...(ids ?? [])];
    hand = ids;
    for (const m of module) if (alle.some((id) => m.gelesen.has(id))) m.neu = true;
    for (const [id, spalte] of jeSpalte) spalte.toggleAttribute('data-gemeint', Boolean(ids?.includes(id)));
    wache();
  }
  function merkeVorher() { vorher = new Map([...jeId.keys(), ...jeSpalte.keys()].map((id) => [id, wert(id)])); }

  // ── Zeichnen ────────────────────────────────────────────────────────────────────────────────────────────────
  const klang = klangStand();
  /** `innen`: die Werte im Inneren des Geräts, falls die Engine sie nennt. */
  const live = { innen: null, band: klang.band, halt: klang.halt, lebt: false, spitzeDb: -120, haltDb: -120, links: 0, rechts: 0, gemessen: false, laeuft: false, bpm: 120, tick: null, kopf: null, schlag: o.schreiber?.stand ?? null };
  /** `einmal`: Eine Zeichnung liest jeden Regler einmal. Er steht darin still, und ein Bild fragt ihn für jede Stelle seiner Kurve neu. */
  function lage(m, geist = false, einmal = false) {
    const frisch = (id) => { const alt = m.gelesen.get(id); if (einmal && alt !== undefined) return alt; const w = wert(id); if (alt === undefined) m.gelesen.set(id, w); return w; };
    const lies = geist ? (id) => vorher?.get(id) ?? frisch(id) : frisch;
    return {
      b: m.b, h: m.h, d: m.d, n: m.n, r: m.g.r ?? {}, modell: o.modell, hub: o.hub, wert: lies, preset: o.preset,
      anteil: (id) => wertZuAnteil(param(id), lies(id)), ausAnteil: (id, t) => anteilZuWert(param(id), klemme(t, 0, 1)), hat: (id) => Boolean(id && param(id)),
      hand: geist ? null : hand, greift: m.greift, nah: m.nah, geist, merke: m.merke, f: farbenJetzt(), live,
      zieht: !geist && vorher !== null, spiel: m.bild.lauf ? o.spiel?.() ?? null : null,
      /** Ein Takt in Sekunden, wie er gerade läuft. */
      taktS: () => 240 / (o.transport?.().bpm || 120),
    };
  }
  /** Der Stift einer Leinwand in CSS-Pixeln auf leerem Grund; die Leinwand hat genau die Bildpunkte ihres Platzes. */
  function stift(c, m) {
    const g = c.getContext('2d');
    if (c.width !== m.pb || c.height !== m.ph) { c.width = m.pb; c.height = m.ph; }
    g.setTransform(m.pb / m.b, 0, 0, m.ph / m.h, 0, 0);
    g.clearRect(0, 0, m.b, m.h);
    return g;
  }
  const geaendert = (m) => { for (const [id, w] of m.gelesen) if (hand ? wert(id) !== w : mussNeu(param(id), wert(id), w)) return true; return m.bpm !== live.bpm || (m.bild.lauf && m.spiel !== (o.spiel?.() ?? null)); };
  /** Was aus ist, tritt zurück: die Knöpfe auf neutraler Stellung und das Bild eines Moduls, in dem nichts wirkt. */
  function zeigeRuhe(m, z) {
    let alle = m.g.regler.length > 0;
    for (const id of m.g.regler) {
      const k = jeId.get(id);
      if (!k) { alle = false; continue; }
      const neutral = istNeutral(param(id), z.wert(id));
      k.element.toggleAttribute('data-neutral', neutral);
      if (!neutral) alle = false;
    }
    const { aus } = m.g;
    m.el.toggleAttribute('data-aus', aus === undefined ? alle : Boolean(aus?.(z.wert)));
  }
  function maleRuhend(m) {
    m.neu = false;
    m.bpm = live.bpm;
    m.gelesen.clear();
    const g = stift(m.ruhend, m), z = lage(m, false, true);
    m.spiel = z.spiel;
    zeigeRuhe(m, z);
    m.tasten?.stelle(m.bild.tasten(z));
    m.bild.raster?.(g, z);
    if (vorher && hand?.some((id) => vorher.get(id) !== wert(id))) m.bild.kurve(g, lage(m, true, true));
    m.bild.kurve(g, z);
    // Ein stehendes Messbild (der letzte Schlag) folgt dem Fenster seines Bildes.
    if (m.bild.bleibt) m.stillGemalt = false;
  }
  function maleLauf(m) {
    if (!m.oben && !m.bild.mess) return;
    // Nach dem Ausklang einmal leeren, danach Ruhe. Ein Bild am Takt läuft mit dem Stück weiter, auch wenn die Spur schweigt.
    const imStueck = m.merke.laeuft === true, lebt = live.lebt || live.kopf !== null || imStueck;
    if (!lebt && m.stillGemalt) return;
    m.stillGemalt = !lebt;
    const z = lage(m);
    if (m.bild.mess) { const g = stift(m.unten, m); if (live.lebt || m.bild.bleibt || imStueck) m.bild.mess(g, z); }
    if (m.oben) { const g = stift(m.oben, m); if (lebt) m.bild.jetzt(g, z); }
  }
  function schritt(jetzt) {
    uhr = 0;
    // Vor dem ersten Maß gibt es nichts zu malen; die Farben jetzt zu lesen hieße, die neue Wand zweimal zu setzen.
    if (schlaeft || !module.some((m) => m.b && m.h)) return;
    farbenJetzt();
    const { bpm, tick, laeuft } = transport();
    live.bpm = bpm || 120;
    live.tick = tick;
    // Im Stück steht keine Rechnung für eine Spur, die schweigt.
    if (Boolean(laeuft) !== live.laeuft) { live.laeuft = Boolean(laeuft); for (const m of module) if (m.bild.takt || m.bild.lauf) m.neu = true; }
    const kopf = o.kopf?.() ?? null, lauf = klangNeu || kopf !== null || live.kopf !== null;
    live.kopf = kopf;
    let gemalt = false, weiter = kopf !== null;
    for (const m of module) {
      if (!m.b || !m.h) continue;
      if (m.neu || geaendert(m)) {
        if (m.welle && !live.lebt && live.gemessen && !m.neu) { m.welle.leere(); live.gemessen = false; }
        maleRuhend(m);
        gemalt = true;
      }
      if (lauf || (m.bild.bleibt && !m.stillGemalt)) maleLauf(m);
      if (m.welle?.male(jetzt)) weiter = true;
    }
    if (gemalt) o.beiBild?.(farben);
    if (klangNeu) o.beiKlang?.();
    klangNeu = false;
    if (weiter) wache();
  }
  function wache() {
    if (uhr || schlaeft || typeof requestAnimationFrame !== 'function') return;
    uhr = requestAnimationFrame(schritt);
  }

  // ── Hören ───────────────────────────────────────────────────────────────────────────────────────────────────
  let gehoert = '', abKlang = null, gegenWer = '', abGegen = null;
  /** Die Kick, für das Bild, das sie hinter seinen Klang legt. */
  function hoereGegen() {
    const q = schlaeft ? null : o.gegen?.() ?? null, wer = q ? `${q.seqDeck}/${q.stimme}` : '';
    if (wer === gegenWer) return;
    abGegen?.();
    gegenWer = wer;
    abGegen = q ? abonniere(q, (d) => { for (const m of module) m.bild.gegen?.(m.merke, d, live.bpm); }, { bilder: 30 }) : null;
  }
  function hoere() {
    hoereGegen();
    const q = schlaeft ? null : o.quelle();
    const wer = q ? `${q.seqDeck}/${q.stimme}` : '';
    if (wer === gehoert) return;
    abKlang?.();
    // Eine andere Spur, oder dieselbe nach einer Pause: Vom Klang davor bleibt nichts stehen.
    const andere = wer && gehoertZuletzt && wer !== gehoertZuletzt;
    if (andere) o.schreiber?.leere();
    if (andere || (wer && live.gemessen && performance.now() - zeit > ALT_MS)) leereMessung();
    gehoert = wer;
    if (wer) gehoertZuletzt = wer;
    abKlang = q ? abonniere(q, nimm, { bilder: 60, ausklang: true }) : null;
  }
  let gehoertZuletzt = '', zeit = 0, schlug = false;
  function leereMessung() {
    klang.leere();
    Object.assign(live, { innen: null, lebt: false, spitzeDb: -120, haltDb: -120, links: 0, rechts: 0, gemessen: false });
    for (const m of module) { m.welle?.leere(); m.merke = {}; m.neu = true; m.stillGemalt = false; }
    klangNeu = true;
    wache();
  }
  function nimm(daten) {
    const jetzt = performance.now(), dt = klemme((jetzt - zeit) / 1000, 0, 0.1), lebte = live.lebt;
    zeit = jetzt;
    let malen = klang.nimm(daten, jetzt);
    live.lebt = klang.lebt;
    live.innen = daten.da ? daten.innen ?? null : null;
    live.spitzeDb = klang.spitzeDb;
    // Die Lage im Stereobild, über rund 80 ms beruhigt.
    const weg = 1 - Math.exp(-dt / 0.08);
    live.links += ((daten.da ? 10 ** (daten.rmsL / 20) : 0) - live.links) * weg;
    live.rechts += ((daten.da ? 10 ** (daten.rmsR / 20) : 0) - live.rechts) * weg;
    live.haltDb = Math.max(klang.spitzeDb, live.haltDb - HALT_FALL * dt);
    if (live.lebt) live.gemessen = true;
    if (o.schreiber?.nimm(daten, jetzt)) malen = true;
    // Der erste gemessene Schlag nimmt der gerechneten Schwingung den Platz.
    const schlaegt = (live.schlag?.spitze ?? 0) > 0;
    if (schlaegt !== schlug) { schlug = schlaegt; for (const m of module) if (m.bild.bleibt) m.neu = true; }
    // Zwischen Rechnung und Messung wechselt auch das ruhende Bild, und das, das im Lauf zurücktritt.
    if (live.lebt !== lebte) for (const m of module) if (m.bild.takt || m.bild.lauf || m.bild.dimmt) m.neu = true;
    // Beginnt oder endet das Stück, zeichnet `schritt` neu, auch wenn diese Spur schweigt.
    if (Boolean(transport().laeuft) !== live.laeuft) malen = true;
    for (const m of module) {
      if (m.welle?.nimm(daten, jetzt)) malen = true;
      if (!m.bild.nimm) continue;
      const { tick, bpm } = transport(), neu = m.bild.nimm(m.merke, daten, { tick, bpm: bpm || 120, spiel: o.spiel?.() ?? null });
      if (neu) malen = true;
      if (neu === 'neu') m.neu = true;
    }
    if (!malen) return;
    klangNeu = true;
    wache();
  }

  // ── Maße, Farben, Sicht ─────────────────────────────────────────────────────────────────────────────────────
  function miss(m, b, h, pb, ph) {
    if (m.b === b && m.h === h && m.pb === pb && m.ph === ph) return;
    Object.assign(m, { b, h, pb, ph, d: b ? pb / b : 1, neu: true, stillGemalt: false });
  }
  const messer = typeof ResizeObserver === 'function' ? groessenWaechter((liste) => {
    for (const e of liste) {
      const m = module.find((x) => x.platz === e.target), r = e.contentRect, p = e.devicePixelContentBoxSize?.[0], d = globalThis.devicePixelRatio || 1;
      if (m) miss(m, r.width, r.height, p ? p.inlineSize : Math.round(r.width * d), p ? p.blockSize : Math.round(r.height * d));
    }
    // Hier ist die Seite gerade gesetzt, und die Farben kosten nichts.
    farbenJetzt();
    // Noch in diesem Bild: Eine neue Wand steht nie leer da.
    if (uhr) cancelAnimationFrame(uhr);
    schritt(performance.now());
  }) : null;
  for (const m of module) { try { messer?.observe(m.platz, { box: 'device-pixel-content-box' }); } catch { messer?.observe(m.platz); } }
  function nimmFarben() {
    farben = null;
    for (const m of module) { m.neu = true; m.stillGemalt = false; }
    wache();
  }
  const thema = typeof MutationObserver === 'function' ? new MutationObserver(nimmFarben) : null;
  thema?.observe(document.documentElement, { attributes: true, attributeFilter: ['data-thema'] });
  /** Gezeigt, malt sie sofort: Was sie im nächsten Bild malte, stünde ein Bild lang noch vom vorigen Gerät da. */
  function sehen(ja) {
    schlaeft = !ja;
    hoere();
    if (!ja) return;
    if (uhr) cancelAnimationFrame(uhr);
    schritt(performance.now());
  }

  return {
    element, wache, hoere,
    farben: farbenJetzt,
    /** Die letzte Messung der Spur, wie sie die Bilder bekommen. */
    live: () => live,
    weg() {
      for (const m of module) { m.griffe?.weg(); m.welle?.weg(); }
      schlaeft = true;
      if (typeof cancelAnimationFrame === 'function') cancelAnimationFrame(uhr);
      abKlang?.();
      abGegen?.();
      messer?.disconnect();
      sicht.weg();
      thema?.disconnect();
      ac.abort();
      element.remove();
    },
  };
}
