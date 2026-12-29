// Die Front der echten Instrumente: Klotho, Misenos, Tisiphone, Elpenor.
//
// Sie spielen Aufnahmen.
import { BANK_HAUPT, BANK_NAMEN, BANK_OHNE, bankGruppen } from './geraet-bild-bank.js';
import { BANK_BILDER, bankVerlauf, raffe } from './klangbank-bilder.js';
import { BANK_FARBEN, bankFarbeDb } from './klangbank-farben.js';
import { frontAcid } from './geraet-front-acid.js';
import { frontTrommel } from './geraet-front-trommel.js';
import { baueInstrument } from './geraet-instrument.js';
import { anspielen, musterJetzt } from './geraet-regler.js';
import { huellform, masse } from './geraet-zeilen.js';
import { schieber } from './leichte-anzeige.js';
import { notenName } from './piano-roll.js';

/** Eine Zeile: Name, Bankbild, Nummer der Bank, Besetzung (nur Blech). Spalten: Kennung im Bankbild, Wort. */
const zeile = (name, bild, bank, cast) => ({ name, bild, bank, cast });
/** Je Geräteart die Zeilen und Spalten; `sample.color` rastet auf die Spielarten in der Reihenfolge ihrer Bank. */
export const SPIELARTEN = Object.freeze({
  strings: { reihen: [zeile('Geige', 'geige', 1), zeile('Streicher', 'streicher', 2)],
    spalten: [['gehalten', 'Gehalten'], ['tremolo', 'Tremolo'], ['spiccato', 'Spiccato'], ['pizzicato', 'Pizzicato']] },
  brass: { reihen: [zeile('Trompete', 'trompete', 3), zeile('Blechsatz', 'posaunen', 4, 0), zeile('Posaunen', 'posaunen', 4, -1),
    zeile('Hörner', 'hoerner', 4, 1)],
    spalten: [['gehalten', 'Gehalten'], ['staccato', 'Staccato'], ['vibrato', 'Vibrato'], ['gedaempft', 'Gedämpft'], ['nacht', 'Nacht']] },
  guitar: { reihen: [zeile('', 'gitarre', 5)],
    spalten: [['offen', 'Offen'], ['hand', 'Handkante'], ['kurz', 'Kurz'], ['tot', 'Abgestoppt']] },
  keys: { reihen: [zeile('Klavier', 'klavier', 7), zeile('Orgel', 'orgel', 8)], spalten: [['klang', '']] },
});

/** Alle Tasten eines Geräts: was es an dieser Stelle gibt, mit den Werten, die der Griff stellt. */
export function spielartTasten(art) {
  const plan = SPIELARTEN[art];
  if (!plan) return [];
  const tasten = [];
  plan.reihen.forEach((r, reihe) => {
    const kann = Object.keys(BANK_BILDER[r.bild]);
    plan.spalten.forEach(([kennung, wort], spalte) => {
      const i = kann.indexOf(kennung);
      if (i < 0) return;
      const werte = { 'sample.bank': r.bank, 'sample.color': kann.length > 1 ? Math.round(i / (kann.length - 1) * 1000) / 1000 : 0 };
      if (r.cast !== undefined) werte['sample.cast'] = r.cast;
      tasten.push({ reihe, spalte, werte, name: [r.name, wort].filter(Boolean).join(', '), farbe: BANK_FARBEN[r.bild]?.[kennung], ...BANK_BILDER[r.bild][kennung] });
    });
  });
  return tasten;
}

/** Die Taste, die den Werten am nächsten liegt: erst die Bank, dann die Spielart, dann die Besetzung. */
export function gewaehlteTaste(tasten, wert) {
  let best = null;
  let weit = Infinity;
  for (const t of tasten) {
    const w = (Math.round(wert('sample.bank')) === t.werte['sample.bank'] ? 0 : 100)
      + 10 * Math.abs(wert('sample.color') - t.werte['sample.color'])
      + (t.werte['sample.cast'] === undefined ? 0 : Math.abs(wert('sample.cast') - t.werte['sample.cast']));
    if (w < weit) { weit = w; best = t; }
  }
  return best;
}

/** So viele Sekunden eines Tons zeigt ein Bild (`klangbank-bilder.js`). */
const BILD_S = 1.2;
/** Der Tonverlauf als gefüllte Welle, so fein, wie die Taste breit ist. */
function maleVerlauf(leinwand, ganz, farbe) {
  const { b, h } = masse(leinwand);
  if (!b || !h) return;
  const d = Math.min(3, globalThis.devicePixelRatio || 1);
  leinwand.width = Math.round(b * d);
  leinwand.height = Math.round(h * d);
  const g = leinwand.getContext('2d');
  g.scale(d, d);
  huellform(g, raffe(ganz, b), b, h, farbe);
}

/**
 * Das Feld der Spielarten links in der Anzeige.
 * @param {HTMLElement} anzeige
 * @param {{ art: string, wert: (id: string) => number, stelle: (werte: object) => void, vorspielen: (t: object) => void,
 *   holen?: Function, farben: () => { farbe: number[], licht: number[] }, live: () => object, signal: AbortSignal }} o
 */
function baueSpielarten(anzeige, o) {
  const plan = SPIELARTEN[o.art];
  const tasten = spielartTasten(o.art);
  const feld = document.createElement('div');
  feld.className = 'gi-spielarten';
  feld.setAttribute('role', 'group');
  feld.setAttribute('aria-label', 'Spielart');
  feld.style.setProperty('--sa-spalten', String(plan.spalten.length));
  feld.style.setProperty('--sa-reihen', String(plan.reihen.length));
  feld.dataset.kopf = plan.spalten.some(([, wort]) => wort) ? 'ja' : 'nein';
  feld.dataset.rand = plan.reihen.some((r) => r.name) ? 'ja' : 'nein';
  const wort = (text, klasse, spalte, reihe) => {
    const s = document.createElement('span');
    s.className = klasse;
    s.textContent = text;
    s.style.gridArea = `${reihe} / ${spalte}`;
    feld.append(s);
    return s;
  };
  const koepfe = plan.spalten.map(([, text], i) => (text ? wort(text, 'gi-sa-kopf', i + 2, 1) : null));
  const raender = plan.reihen.map((r, i) => (r.name ? wort(r.name, 'gi-sa-rand', 1, i + 2) : null));
  for (const t of tasten) {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'gi-spielart';
    b.style.gridArea = `${t.reihe + 2} / ${t.spalte + 2}`;
    b.setAttribute('aria-label', t.name || 'Klang');
    b.title = `${t.name} · ${notenName(t.umfang[0])} bis ${notenName(t.umfang[1])}`;
    const c = document.createElement('canvas');
    c.setAttribute('aria-hidden', 'true');
    b.append(c);
    b.addEventListener('click', () => { o.stelle(t.werte); zeige(); o.vorspielen(t); void bankStand(); }, { signal: o.signal });
    // Die Anzeige darunter ist selbst ein Griff; ein Druck auf eine Taste gehört nur ihr.
    b.addEventListener('pointerdown', (e) => e.stopPropagation(), { signal: o.signal });
    feld.append(b);
    Object.assign(t, { knopf: b, leinwand: c, verlauf: bankVerlauf(t.bild) });
  }
  const satz = document.createElement('span');
  satz.className = 'gi-sa-satz';
  satz.setAttribute('role', 'status');
  satz.hidden = true;
  anzeige.append(feld, satz);

  let gewaehlt = null;
  let gemalt = '';
  const neuGemessen = () => zeige();
  function zeige(neu = false) {
    const t = gewaehlteTaste(tasten, o.wert);
    const f = o.farben();
    const m = masse(feld, neuGemessen);
    const marke = `${tasten.indexOf(t)}|${f.farbe}|${f.licht}|${m.b}x${m.h}`;
    if (!neu && marke === gemalt) return;
    gemalt = marke;
    gewaehlt = t;
    for (const x of tasten) {
      x.knopf.setAttribute('aria-pressed', String(x === t));
      maleVerlauf(x.leinwand, x.verlauf, x === t ? `rgb(${f.farbe})` : `rgba(${f.licht}, 0.42)`);
    }
    koepfe.forEach((k, i) => { if (k) k.dataset.an = i === t.spalte ? 'ja' : 'nein'; });
    raender.forEach((k, i) => { if (k) k.dataset.an = i === t.reihe ? 'ja' : 'nein'; });
  }

  // Die Lesestelle. Nach den gezeigten 1,2 Sekunden steht ein gehaltener Ton am rechten Rand, bis er verklungen ist.
  const strich = document.createElement('i');
  strich.className = 'gi-sa-jetzt';
  strich.setAttribute('aria-hidden', 'true');
  const lege = schieber(strich);
  let zuSehen = false;
  function lauf() {
    const { lebt, innen } = o.live(), an = Boolean(lebt && gewaehlt && innen?.seitS >= 0 && innen.huelle > 0.004);
    if (an) {
      if (strich.parentElement !== gewaehlt.knopf) gewaehlt.knopf.append(strich);
      lege(Math.min(1, innen.seitS / BILD_S) * Math.max(0, masse(gewaehlt.leinwand).b - 1.5));
    }
    if (an !== zuSehen) { zuSehen = an; strich.style.visibility = an ? 'visible' : 'hidden'; }
  }

  /** Solange die Engine die Aufnahmen lädt oder sie fehlen, steht es im Feld; sonst nichts. */
  let runde = 0;
  async function bankStand(versuch = 0) {
    if (!o.holen) return;
    const nr = versuch ? runde : (runde += 1);
    let bank = null;
    try {
      const r = await o.holen('/klangbaenke');
      if (r.ok) bank = (await r.json()).baenke?.find((b) => b.nummer === Math.round(o.wert('sample.bank'))) ?? null;
    } catch { /* später noch einmal, beim nächsten Griff */ }
    if (nr !== runde || o.signal.aborted) return;
    const text = bank?.zustand === 'fehlt' ? (bank.satz ?? `Die Aufnahmen „${bank.name}“ fehlen.`) : bank?.zustand === 'laedt' ? 'Aufnahmen laden …' : '';
    satz.textContent = text;
    satz.hidden = !text;
    if (bank?.zustand === 'laedt' && versuch < 50) setTimeout(() => { if (nr === runde) void bankStand(versuch + 1); }, 400);
  }
  void bankStand();
  return { zeige, lauf, verlauf: () => (gewaehlt ?? gewaehlteTaste(tasten, o.wert))?.verlauf ?? null };
}

/** Die Tafel ist die aller Klangbänke; was ein Instrument nicht hat (Vokalfahrt und Silbe des Chors, Schlag des Schlagwerks), steht nicht da. */
const OHNE = Object.freeze(['sample.bank', 'sample.color', 'sample.cast', 'sample.colorTarget', 'sample.colorSeconds', 'sample.velocityColor', 'sample.hit', 'sample.syllable', 'sample.syllableLevel',
  'sample.vowelSync', 'sample.vowel1', 'sample.vowel2', 'sample.vowel3', 'sample.vowel4', 'sample.air', 'sample.choke']);
/** Nur Gitarre, Klavier und Orgel haben eigene Aufnahmen für das Loslassen (`loslassen` in ihrer `bank.json`). */
const MIT_LOSLASSEN = Object.freeze(['guitar', 'keys']);

/** Der Plan des Instruments (`geraet-instrument.js`): links die Spielarten, daneben je Reglergruppe ein Modul (`geraet-bild-bank.js`). */
export function klangbankPlan(art) {
  const tasten = spielartTasten(art), los = MIT_LOSLASSEN.includes(art);
  const farbe = (wert) => { const f = gewaehlteTaste(tasten, wert)?.farbe; return { ton: f?.ton ?? 57, db: f ? (hz, kraft) => bankFarbeDb(f.paar, hz, kraft) : () => -60 }; };
  const m = bankGruppen({ farbe, los });
  return Object.freeze({
    kennung: `klangbank-${art}`, modell: 'bank', hub: 'filter.envOctaves', haupt: BANK_HAUPT,
    // Vorn die Spielart, daneben groß ihr Klang, rechts oben, wie ein Ton verläuft, darunter, wie gespielt wird.
    wand: ['klang', [['verlauf', 'spieler'], ['spiel', 'vibrato', 'ausgang']]],
    gruppen: [m.klang, m.verlauf, m.spieler, m.spiel, m.vibrato],
    stufenJe: { 'sample.startMode': Object.fromEntries([['natuerlich', 'singatem'], ['natürlich', 'singatem'], ['fest', 'singlang'],
      ['stich', 'singruf'], ['Stich', 'singruf'], ['natural', 'singatem'], ['fixed', 'singlang'], ['stab', 'singruf']].map(([k, v]) => [k, [v]])) },
    namen: BANK_NAMEN,
    ohne: [...OHNE, ...BANK_OHNE, ...(los ? [] : ['sample.releaseLayer'])],
    feld: baueSpielarten,
    art,
  });
}

/**
 * Die Front eines echten Instruments.
 * @param {HTMLElement} huelle
 * @param {object} ctx wie `frontAcid`
 */
export function frontKlangbank(huelle, ctx) {
  const art = ctx.artInfo?.art;
  if (!SPIELARTEN[art]) return frontTrommel(huelle, ctx);
  const plan = klangbankPlan(art);
  /** Im Stand klingt der Griff: der erste Ton der Spur im Muster, sonst die Mitte des Umfangs. */
  const vorspielen = (spurId) => (taste) => {
    if (ctx.ort?.aktuell?.()?.laeuft || !spurId()) return;
    const p = ctx.schreibweg?.projekt?.();
    const noten = (ctx.schreibweg?.noten?.(musterJetzt(ctx.ort, p).id) ?? []).filter((n) => n.trackId === spurId())
      .sort((a, b) => a.start.tick - b.start.tick);
    const [tief, hoch] = taste.umfang;
    const ton = noten[0]?.pitch ?? Math.round((tief + hoch) / 2);
    anspielen(ctx.sende, p, spurId(), Math.min(hoch, Math.max(tief, ton)), 100, taste.verlauf.at(-1)[1] > 0.05 ? 1100 : 400);
  };
  return frontAcid(huelle, ctx, {
    klasse: 'gf-klangbank',
    regler: (platz, hilfen) => baueInstrument(platz, ctx, { ...plan, vorspielen: vorspielen(hilfen.spurId) }, hilfen),
  });
}
