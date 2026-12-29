// Was eine Spur ohne Gerät auf der Wand hat: je Klangart ihre Module und Regler, dazu der Weg vom Bericht der Engine zum Regler
// und vom Regler zum Befehl. Rein, ohne DOM; gebaut wird die Front in `geraet-front-einfach.js`.
import { FILTERARTEN, GUETE_NEUTRAL, stellungBei } from './einfach-modell.js';
import { PEGEL_PARAM } from './geraet-regler.js';
import { AUS_KLANGART, familie, istSchlag } from './klang-liste.js';
import { CHOKE_GRUPPEN, KLANGARTEN, KLANG_REGLER, neueId, seqKlangParam, seqVoiceEq, seqVoiceFilter, seqVoiceSend, SPIELWEISEN, stimmwahl } from './protocol.js';
import { klangText } from './seq-mixer-modell.js';

const klemme = (x, a, b) => Math.min(b, Math.max(a, x));
const FEST = String.fromCharCode(0xa0), MINUS = String.fromCharCode(0x2212);

// ── Wie ein Wert dasteht und gelesen wird ───────────────────────────────────────────────────────────────────────
const komma = (w, stellen) => (w < 0 ? MINUS : '') + Math.abs(w).toFixed(stellen).replace('.', ',');
/** Eine getippte Zahl und ihre Einheit, klein geschrieben; null, wenn keine dasteht. */
function getippt(text) {
  const m = /^([+-]?)(\d+(?:[.,]\d*)?|[.,]\d+)(k?)([a-z%]*)$/i.exec(String(text ?? '').replace(/\s/g, '').replaceAll(MINUS, '-'));
  if (!m) return null;
  return { zahl: Number(m[2].replace(',', '.')) * (m[1] === '-' ? -1 : 1) * (m[3] ? 1000 : 1), einheit: m[4].toLowerCase() };
}
const gelesen = (wert) => ({ ok: true, wert, satz: null });
/** Liest eine Zahl in dieser Einheit (oder ohne) und rechnet sie um. */
const liest = (einheit, um) => (text) => { const z = getippt(text); return z && (z.einheit === '' || z.einheit === einheit) ? gelesen(um(z.zahl)) : null; };
/** Ein Regler, dessen eigene Zahl niemandem etwas sagt, steht als Prozent seines Wegs da. */
const alsProzent = (min, max, log = false) => ({
  wort: (w) => komma(100 * klemme(log ? Math.log(w / min) / Math.log(max / min) : (w - min) / (max - min), 0, 1), 0) + FEST + '%',
  lies: liest('%', (z) => { const t = klemme(z / 100, 0, 1); return log ? min * (max / min) ** t : min + (max - min) * t; }),
});

// ── Die Regler ──────────────────────────────────────────────────────────────────────────────────────────────────
const regler = (id, name, min, max, vorgabe, mehr = {}) => ({ id, name, einheit: '', min, max, vorgabe, kurve: 'linear', mitte: null, stufen: null, fein: 0.01, ...mehr });
const LOG = { kurve: 'log' }, ZEIT = { einheit: 's', kurve: 'log', fein: 0.001 };
/** Die drei Bänder der Klangregelung nennen dB. */
const band = (id, name) => regler(id, name, 0, 1, 0.5, { mitte: 0.5, neutral: 0.5, fein: 0.001, wort: (w) => klangText(id.slice(6), w) + FEST + 'dB',
  lies: liest('db', (db) => (db >= 0 ? klemme(0.5 + db / 12, 0.5, 1) : db < -46 ? 0 : 0.5 * 10 ** (db / 40))) });
const DRUCK = regler('druck', 'Druck', 0, 1, 0), LAENGE = { einheit: 'x', kurve: 'log', mitte: 1, neutral: 1 };
const KLANG = Object.freeze({
  bass: [DRUCK, regler('dauer', 'Ausklang', 0.25, 4, 1, LAENGE)],
  sub: [regler('oktave', 'Oktave', 0, 1, 0), regler('tiefe', 'Ausklang', 0.05, 2, 0.35, ZEIT)],
  acid: [regler('hoehe', 'Öffnung', 0, 7, 4, { kurve: 'quadratisch', wort: (w) => komma(Math.log2(1 + klemme(w, 0, 7)), 1) + FEST + 'Okt', lies: liest('okt', (o) => 2 ** klemme(o, 0, 3) - 1) }),
    regler('guete', 'Resonanz', 0.7, 8, 4, { ...LOG, ...alsProzent(0.7, 8, true) }), regler('abfall', 'Abfall', 0.02, 2, 0.2, ZEIT)],
  epiano: [regler('anschlag', 'Anschlag\u2060', 0, 12, 4, alsProzent(0, 12)), regler('abklingen', 'Abklingen', 0.01, 1, 0.12, ZEIT)],
  pad: [regler('spreizung', 'Verstimmung', 0, 1, 0.4, { wort: (w) => komma(1200 * Math.log2(1 + 0.04 * w), 0) + FEST + 'ct', lies: liest('ct', (ct) => klemme((2 ** (ct / 1200) - 1) / 0.04, 0, 1)) }),
    regler('ausklang', 'Ausklang', 0.05, 3, 0.5, ZEIT)],
  pluck: [regler('haerte', 'Härte', 0, 1, 0.5), regler('daempfung', 'Ausklang', 0.1, 4, 1.5, ZEIT)],
  schlag: [regler('ton', 'Tonhöhe', -12, 12, 0, { einheit: 'HT', mitte: 0, fein: 0.1 }), regler('dauer', 'Länge', 0.25, 4, 1, LAENGE), DRUCK],
  sample: [regler('stimmung', 'Tonhöhe', -24, 24, 0, { einheit: 'HT', mitte: 0 })],
});
/** Wo der Filter der Spur nichts tut, je Art; ein Bandpass wirkt überall. */
const RUHT = Object.freeze([0, 1, -1, null]);
/** Wohin der Doppelklick ihn stellt. */
export const filterVorgabe = (art) => RUHT[art] ?? 0.1;

/**
 * Die Reglertafel einer Klangart: Kennung → Parameter in der Form des Gerätekatalogs.
 * @param {string} art Klangart, `sample` oder `stumm`
 * @param {() => number} filterart die gerade gewählte Art des Filters
 */
export function einfachTafel(art, filterart = () => 0) {
  const eigene = KLANG[istSchlag(art) ? 'schlag' : art === 'lead' ? 'pad' : art] ?? [];
  const filter = regler('kanal.filter', 'Filter', -1, 1, 0, { mitte: 0, fein: 0.001, wort: (w) => klangText('filter', w, FILTERARTEN[filterart()]),
    lies: (text) => (/^\s*aus\s*$/i.test(text) ? gelesen(filterVorgabe(filterart()))
      // Ohne gewählte Art meint eine Zahl den Tiefpass.
      : liest('hz', (hz) => stellungBei(Math.log(klemme(hz, 20, 20000) / 20) / Math.log(1000), filterart(), -1))(text)) });
  // Wo er ruht, wechselt mit der Art.
  Object.defineProperty(filter, 'neutral', { enumerable: true, get: () => RUHT[filterart()] });
  return new Map([...eigene, band('kanal.tief', 'Tiefen'), band('kanal.mitte', 'Mitten'), band('kanal.hoch', 'Höhen'), filter,
    regler('kanal.guete', 'Resonanz', GUETE_NEUTRAL, 4, GUETE_NEUTRAL, { ...LOG, fein: 0.001, neutral: GUETE_NEUTRAL, ...alsProzent(GUETE_NEUTRAL, 4, true) }),
    regler('raum', 'Raum', 0, 1, 0), { ...PEGEL_PARAM, vorgabe: 0 }].map((p) => [p.id, p]));
}

// ── Die Tasten in den Köpfen ────────────────────────────────────────────────────────────────────────────────────
const SPIEL_BILD = { poly: 'poly', mono: 'mono', legato: 'legato', glide: 'gleiten' }, FILTER_BILD = ['kanalfilter', 'tiefpass', 'hochpass', 'bandpass'];
const FILTER_NAME = ['Ein Regler: links Tiefpass, rechts Hochpass', 'Tiefpass', 'Hochpass', 'Bandpass'];
/** Je Wahl ihr Name und ihre Tasten; `symbol` trägt ein Bild, `kurz` ein kurzes Wort, `vorwort` steht davor. */
export const WAHLEN = Object.freeze({
  stimmen: { name: 'Zahl der Sägen', eintraege: [3, 5, 7].map((n) => ({ wert: n, kurz: String(n), beschriftung: `${n} Sägen` })) },
  verhaeltnis: { name: 'Verhältnis der beiden Schwinger', eintraege: KLANG_REGLER.epiano[0].stufen.map((s) => ({ wert: s.wert, kurz: s.name, beschriftung: `Verhältnis ${s.name}` })) },
  spielweise: { name: 'Spielweise', eintraege: SPIELWEISEN.map((s) => ({ wert: s.wert, symbol: SPIEL_BILD[s.wert], beschriftung: `${s.name}: ${s.satz}` })) },
  'kanal.art': { name: 'Art des Filters', eintraege: FILTERARTEN.map((_, i) => ({ wert: i, symbol: FILTER_BILD[i], beschriftung: FILTER_NAME[i] })) },
  choke: { name: 'Choke-Gruppe: Ein Schlag schneidet die anderen seiner Gruppe ab', vorwort: 'Choke',
    eintraege: Array.from({ length: CHOKE_GRUPPEN + 1 }, (_, i) => ({ wert: i, kurz: i ? String(i) : '–', beschriftung: i ? `Choke-Gruppe ${i}` : 'Keine Choke-Gruppe' })) },
});

// ── Der Plan ────────────────────────────────────────────────────────────────────────────────────────────────────
const modul = (kennung, name, symbol, bild, regler, mehr = {}) => Object.freeze({ kennung, name, symbol, bild, regler, wahl: [], ...mehr });
/** Was klingt, ist nie „aus“, auch wenn sein Regler auf null steht. */
const KLINGT = { aus: null, breit: 1.5 };
const FILTER = modul('filter', 'EQ und Filter', 'eq', 'kanalfilter', ['kanal.tief', 'kanal.mitte', 'kanal.hoch', 'kanal.filter', 'kanal.guete'], { wahl: ['kanal.art'], breit: 1.5 });
const AUSGANG = modul('ausgang', 'Ausgang', 'ausgang', 'ausgang', ['raum', 'pegelDb'], { aus: null, breit: 1.2 });
const verlauf = (id) => modul('verlauf', 'Verlauf', 'huellkurve', 'einfachverlauf', [id], { ...KLINGT, wahl: ['spielweise'] });
const TON = Object.freeze({
  bass: [modul('ton', 'Schwingung', 'saege', 'einfachwelle', ['druck'], KLINGT), verlauf('dauer')],
  sub: [modul('ton', 'Schwingung', 'sinus', 'einfachwelle', ['oktave'], KLINGT), verlauf('tiefe')],
  acid: [modul('ton', 'Säurefilter', 'huellkurvetiefe', 'einfachfilter', ['hoehe', 'guete'], KLINGT), verlauf('abfall')],
  epiano: [modul('ton', 'Schwingung', 'tafelfm', 'einfachwelle', ['anschlag'], { ...KLINGT, wahl: ['verhaeltnis'] }), verlauf('abklingen')],
  pad: [modul('ton', 'Sägen', 'saege', 'einfachfaecher', ['spreizung'], { ...KLINGT, wahl: ['stimmen'] }), verlauf('ausklang')],
  pluck: [modul('ton', 'Saite', 'tafelsaite', 'einfachteile', ['haerte'], KLINGT), verlauf('daempfung')],
});
const SCHLAG = modul('schlag', 'Schlag', 'familietrommeln', 'schlag', ['ton', 'dauer', 'druck'], { aus: null, breit: 2, wahl: ['choke'] });
const AUFNAHME = modul('aufnahme', 'Sample', 'audio', 'aufnahme', ['stimmung'], { aus: null, breit: 2.4, wahl: ['choke'] });

/**
 * Der Plan einer Klangart; null, wenn es keine einfache ist.
 * @param {string} art Klangart der Engine, `sample` (ein Clip liegt auf der Spur) oder `stumm`
 * @returns {{ art: string, name: string, familie: string|null, gruppen: object[], wand: object[], haupt: string[] }|null}
 */
export function einfachPlan(art) {
  if (art === 'stumm') return { art, name: 'Leere Spur', familie: null, gruppen: [], wand: [], haupt: [] };
  if (art === 'sample') return { art, name: 'Sample', familie: 'familie-instrument', gruppen: [AUFNAHME, FILTER, AUSGANG], wand: ['aufnahme', 'filter', 'ausgang'], haupt: ['stimmung', 'kanal.filter'] };
  const name = KLANGARTEN.find((k) => k.wert === art)?.name, ton = TON[art === 'lead' ? 'pad' : art];
  if (!name || !(ton || istSchlag(art))) return null;
  const vorn = ton ?? [SCHLAG];
  return { art, name, familie: familie(AUS_KLANGART[art])?.farbe ?? null, gruppen: [...vorn, FILTER, AUSGANG],
    wand: [...vorn, FILTER, AUSGANG].map((g) => g.kennung), haupt: [...vorn.map((g) => g.regler[0]), 'kanal.filter'] };
}

// ── Bericht und Befehl ──────────────────────────────────────────────────────────────────────────────────────────
const PLATZ = new Map(Object.values(KLANG_REGLER).flat().map((r) => [r.wert, r.platz])), BAND = { 'kanal.tief': ['low', 0], 'kanal.mitte': ['mid', 1], 'kanal.hoch': ['high', 2] };
/** Was der Bericht der Engine zu einem Regler oder einer Wahl sagt; undefined, wenn nichts dasteht. */
export function berichtWert(seq, nr, id) {
  if (PLATZ.has(id)) return seq?.klangWerte?.[nr]?.[PLATZ.get(id)];
  const k = seq?.kanalzug;
  if (BAND[id]) return k?.seqStimmeEq?.[nr]?.[BAND[id][1]];
  switch (id) {
    case 'kanal.filter': return k?.seqStimmeFilter?.[nr];
    case 'kanal.guete': return k?.seqStimmeGuete?.[nr];
    case 'kanal.art': return Math.max(0, FILTERARTEN.indexOf(k?.seqStimmeFilterTyp?.[nr]));
    case 'raum': return k?.seqStimmeSend?.[nr];
    case 'pegelDb': return k?.seqStimmeGainDb?.[nr];
    case 'stimmung': return k?.seqClipTonhoehe?.[nr];
    case 'spielweise': return seq?.spielweisen?.[nr]?.modus ?? 'poly';
    case 'choke': return seq?.choke?.[nr] ?? 0;
    default: return undefined;
  }
}
/** Der Befehl zu einem Regler. Ecke und Resonanz des Filters gehen immer zusammen: `wert` liest die andere. */
export function reglerBefehl(id, nr, w, wert) {
  if (PLATZ.has(id)) return seqKlangParam(neueId(), nr, id, w);
  if (BAND[id]) return seqVoiceEq(neueId(), nr, BAND[id][0], w, true);
  switch (id) {
    case 'kanal.filter': return seqVoiceFilter(neueId(), nr, w, wert('kanal.guete'));
    case 'kanal.guete': return seqVoiceFilter(neueId(), nr, wert('kanal.filter'), w);
    case 'raum': return seqVoiceSend(neueId(), nr, w);
    case 'pegelDb': return { type: 'seqStimmeGain', id: neueId(), stimme: stimmwahl(nr), gainDb: w };
    case 'stimmung': return { type: 'seqClipTonhoehe', id: neueId(), stimme: nr, halbtoene: w };
    default: return null;
  }
}

/** So lange liegt eine Note, wenn das Muster keine nennt, und so lange zeigt das Bild sie höchstens (Sekunden). */
const HALT = Object.freeze({ lead: 0.3, pad: 1.6 }), HALT_SONST = 0.11, HALT_BIS = 0.6, HALT_BIS_PAD = 1.5;
/** Die mittlere Länge der Noten einer Spur im Muster, in Sekunden: So lang steht im Verlauf die Taste. */
export function notenHalt(art, noten, bpm) {
  const liste = noten.map((n) => n?.duration?.tick).filter((t) => t > 0).sort((a, b) => a - b);
  const s = liste.length ? liste[liste.length >> 1] / 960 * 60 / klemme(bpm || 128, 40, 300) : HALT[art] ?? HALT_SONST;
  return klemme(s, 0.02, art === 'pad' ? HALT_BIS_PAD : HALT_BIS);
}
