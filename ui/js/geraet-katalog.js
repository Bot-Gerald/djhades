// Der Katalog der Hades-Beatgeräte in der Oberfläche: laden, Kennlinien, Formatierung, Eingabeleser.
//
// Eine Quelle.

import { hzText } from './frequenz.js';

/** Schmales geschütztes Leerzeichen: Tausendergruppen („12 000“). */
const SCHMAL = '\u202f';
/** Geschütztes Leerzeichen zwischen Zahl und Einheit: Die Einheit bricht nie allein um. */
const FEST = '\u00a0';
/** Das Minus der Oberfläche (U+2212), nicht der Bindestrich. */
const MINUS = '\u2212';

const STUFEN_NAMEN = Object.freeze({
  saw: 'Säge', square: 'Rechteck',
  soft: 'weich', hard: 'hart', asym: 'asymmetrisch',
  oct1: 'Rechteck eine Oktave tiefer', oct2: 'Rechteck zwei Oktaven tiefer', pulse2: 'Schmaler Puls zwei Oktaven tiefer',
  sine1: 'Sinus eine Oktave tiefer', sine0: 'Sinus im Grundton',
  env: 'Hüllkurve', gate: 'Gate',
  triangle: 'Dreieck', random: 'Zufall', noise: 'Rauschen',
  off: 'Gleiten aus', legato: 'Gleiten nur gebunden', always: 'Gleiten immer',
  // Lethe als Club-Bass
  free: 'frei', deg0: '0°', deg90: '90°', deg180: '180°', deg270: '270°', db24: '24 dB', db12: '12 dB',
  // Makaria; `off` der Schicht steht in STUFEN_JE_PARAM
  down12: '−12', up7: '+7', up12: '+12', up19: '+19', lp24: 'TP 24', lp12: 'TP 12', bp12: 'BP 12',
  // Thanatos
  closed: 'geschlossen', open: 'offen', crash: 'Crash', ride: 'Ride', on: 'an',
  // Styx: Form der Fahrt und Hochpass
  ramp: 'Rampe', arc: 'Bogen', hp12: 'HP 12', hp24: 'HP 24',
  // Regler im Takt (Styx, Lethe): Takte; Taktteilungen heissen, wie sie sind (T Triole, P punktiert)
  bar1_2: '1/2 Takt', bar1: '1 Takt', bar2: '2 Takte', bar4: '4 Takte', bar8: '8 Takte', bar16: '16 Takte', bar32: '32 Takte',
});

/**
 * Stufennamen, die nur für einen Parameter gelten: `off` heisst bei Lethes Gleitart „Gleiten aus“, bei der Schicht
 * von Makaria und bei „folgt der Note“ der Thanatos-Kick nur „aus“.
 */
const STUFEN_JE_PARAM = Object.freeze({
  'elysion.layer': Object.freeze({ off: 'aus' }),
  'styx.timeBars': Object.freeze({ off: 'Sekunden' }),
  'lethe.phaseMode': Object.freeze({ deg0: '0° nach Stille', deg90: '90° nach Stille', deg180: '180° nach Stille', deg270: '270° nach Stille',
    note0: '0° bei jeder Note', note90: '90° bei jeder Note', note180: '180° bei jeder Note', note270: '270° bei jeder Note' }),
  'lethe.lfoSync': Object.freeze({ off: 'frei' }),
  'lethe.lfoRestart': Object.freeze({ free: 'frei', note: 'je Note', bar: 'am Takt' }),
  'lethe.filterEnvMode': Object.freeze({ amp: 'folgt der Lautstärke', own: 'eigene Hüllkurve' }),
  'empusa.rebite': Object.freeze({ off: 'aus' }),
  'phlegethon.warpMode': Object.freeze({ off: 'gerade', bend: 'Biegen', sync: 'Synchron', mirror: 'Spiegeln', fm: 'FM aus Tafel B' }),
  'phlegethon.unison': Object.freeze({ 1: '1 Stimme', 2: '2 Stimmen', 3: '3 Stimmen', 4: '4 Stimmen', 5: '5 Stimmen', 6: '6 Stimmen', 7: '7 Stimmen' }),
  'phlegethon.subMode': Object.freeze({ sine1: 'Sinus, eine Oktave tiefer', square1: 'Rechteck, eine Oktave tiefer', sine2: 'Sinus, zwei Oktaven tiefer', square2: 'Rechteck, zwei Oktaven tiefer' }),
  'phlegethon.filter2Mode': Object.freeze({ off: 'aus', combSeries: 'Kamm danach', combParallel: 'Kamm daneben', vowelSeries: 'Vokal danach', vowelParallel: 'Vokal daneben' }),
  'phlegethon.lfo1Sync': Object.freeze({ off: 'frei' }),
  'phlegethon.lfo2Sync': Object.freeze({ off: 'frei' }),
  'phlegethon.lfo1Wave': Object.freeze({ sine: 'Sinus', saw: 'Säge fallend', ramp: 'Säge steigend', spring: 'Feder, beginnt mit der Note' }),
  'phlegethon.lfo2Wave': Object.freeze({ sine: 'Sinus', saw: 'Säge fallend', ramp: 'Säge steigend', spring: 'Feder, beginnt mit der Note' }),
  'phlegethon.lfo2Target': Object.freeze({ filter: 'Filter', warp: 'Biegung', pitch: 'Tonhöhe', volume: 'Lautstärke', filter2: 'Filter 2' }),
  'phlegethon.voiceMode': Object.freeze({ poly: 'mehrstimmig', mono: 'einstimmig, gleitet immer', legato: 'einstimmig, gleitet gebunden' }),
  'mod.divStart': Object.freeze({ off: 'frei' }),
  'mod.divEnd': Object.freeze({ off: 'frei' }),
  'vcokick.followNote': Object.freeze({ off: 'aus', on: 'an' }),
  'vcokick.curveMode': Object.freeze({ off: 'aus', on: 'an' }),
  'sample.vowelSync': Object.freeze({ off: 'aus' }),
  'sample.choke': Object.freeze({ off: 'klingt aus', on: 'dämpft den vorigen' }),
  'hekate.swellBars': Object.freeze({ '1/2': '½ Takt', 1: '1 Takt', 2: '2 Takte', 4: '4 Takte', 8: '8 Takte', 16: '16 Takte' }),
  'slice.loopBars': Object.freeze({ '1/2': '½ Takt', 1: '1 Takt', 2: '2 Takte', 4: '4 Takte', 8: '8 Takte', 16: '16 Takte', 32: '32 Takte' }),
});

// ── Einheiten ────────────────────────────────────────────────────────────────────────────────────────

/**
 * Die Grösse hinter einer Einheit und ihr Faktor zur Grundeinheit dieser Grösse. Der Katalog schreibt die
 * Einheit eines Parameters (`einheit`); Eingaben dürfen jede Einheit derselben Grösse benutzen („35 ms“ für
 * einen Parameter in Sekunden).
 */
const EINHEITEN = Object.freeze({
  hz: ['frequenz', 1], khz: ['frequenz', 1000],
  s: ['zeit', 1], ms: ['zeit', 0.001],
  ht: ['halbton', 1],
  db: ['pegel', 1],
  okt: ['oktave', 1], ok: ['oktave', 1],
  ct: ['cent', 1], cent: ['cent', 1],
  x: ['faktor', 1], '×': ['faktor', 1],
  '%': ['anteil', 0.01],
});

/** Kanonische Schreibweise einer Katalogeinheit (klein, ohne Leerzeichen); leer für „ohne Einheit“. */
function einheitVon(p) {
  const e = String(p?.einheit ?? '').trim().toLowerCase();
  if (e === 'faktor' || e === '×' || e === 'x') return 'x';
  if (e === 'okt' || e === 'ok' || e === 'oktaven') return 'okt';
  if (e === 'cent') return 'ct';
  return e;
}

/** Grösse und Faktor der Katalogeinheit eines Parameters; ohne Einheit: `['ohne', 1]`. */
function groesseVon(p) {
  const e = einheitVon(p);
  return EINHEITEN[e] || ['ohne', 1];
}

// ── Kennlinien ───────────────────────────────────────────────────────────────────────────────────────

/** Die Stufen eines Parameters als `[{ wert, name }]`, sonst null. */
export function stufenVon(p) {
  const s = p?.stufen;
  if (!Array.isArray(s) || s.length === 0) return null;
  const eigene = STUFEN_JE_PARAM[p?.id];
  return s.map((eintrag, i) => {
    if (eintrag && typeof eintrag === 'object') {
      const wert = Number.isFinite(eintrag.wert) ? eintrag.wert : i;
      const roh = String(eintrag.name ?? eintrag.anzeige ?? eintrag.kennung ?? wert);
      return { wert, name: eigene?.[roh] || STUFEN_NAMEN[roh] || roh, kennung: String(eintrag.kennung ?? roh) };
    }
    const roh = String(eintrag);
    return { wert: i, name: eigene?.[roh] || STUFEN_NAMEN[roh] || roh, kennung: roh };
  });
}

/** Welche Kurve gilt. Eine Log-Kurve ohne positiven Anfang wird linear (ln(0) gibt es nicht). */
function kurveVon(p) {
  if (stufenVon(p)) return 'stufen';
  const k = p?.kurve || 'lin';
  if (k === 'log' && !(p.min > 0 && p.max > p.min)) return 'lin';
  return k;
}

const klemme01 = (t) => (t < 0 ? 0 : t > 1 ? 1 : t);

/**
 * Wert → Stellung des Knopfes, 0…1, in der Kennlinie des Parameters. `log`: t = ln(w/min) /
 * ln(max/min); `quadratisch`: w = min + (max−min)·t².
 * @param {object} p Katalogparameter
 * @param {number} w
 * @returns {number}
 */
export function wertZuAnteil(p, w) {
  const { min, max } = p;
  if (!(max > min) || !Number.isFinite(w)) return 0;
  const kurve = kurveVon(p);
  if (kurve === 'stufen') {
    const stufen = stufenVon(p);
    if (stufen.length < 2) return 0;
    let beste = 0;
    for (let i = 1; i < stufen.length; i++) if (Math.abs(stufen[i].wert - w) < Math.abs(stufen[beste].wert - w)) beste = i;
    return beste / (stufen.length - 1);
  }
  const lin = klemme01((w - min) / (max - min));
  if (kurve === 'log') return w <= min ? 0 : klemme01(Math.log(w / min) / Math.log(max / min));
  if (kurve === 'quadratisch') return Math.sqrt(lin);
  return lin;
}

/**
 * Stellung 0…1 → Wert, Umkehrung von `wertZuAnteil`. Ungerundet; gerundet wird mit `runde`.
 * @param {object} p
 * @param {number} t
 * @returns {number}
 */
export function anteilZuWert(p, t) {
  const { min, max } = p;
  const a = klemme01(Number.isFinite(t) ? t : 0);
  const kurve = kurveVon(p);
  if (kurve === 'stufen') {
    const stufen = stufenVon(p);
    return stufen[Math.round(a * (stufen.length - 1))].wert;
  }
  if (kurve === 'log') return min * Math.pow(max / min, a);
  if (kurve === 'quadratisch') return min + (max - min) * a * a;
  return min + (max - min) * a;
}

/** Nachkommastellen eines Rasters: 0,01 → 2, 0,5 → 1, 1 → 0. */
function stellenVon(fein) {
  if (!(fein > 0) || fein >= 1) return 0;
  return Math.min(6, Math.ceil(-Math.log10(fein) - 1e-9));
}

/**
 * Begrenzt auf den Bereich und rundet auf das Raster `fein` (bei Stufen: auf die nächste Stufe).
 * @param {object} p
 * @param {number} w
 * @returns {number}
 */
export function runde(p, w) {
  if (!Number.isFinite(w)) return p.vorgabe ?? p.min;
  const stufen = stufenVon(p);
  if (stufen) return anteilZuWert(p, wertZuAnteil(p, w));
  let r = Math.min(p.max, Math.max(p.min, w));
  if (p.fein > 0) {
    r = Number((Math.round(r / p.fein) * p.fein).toFixed(stellenVon(p.fein)));
    // Das Raster darf den Bereich nicht verlassen (min 0,02 bei fein 0,05 gäbe sonst 0).
    if (r < p.min) r = p.min;
    if (r > p.max) r = p.max;
  }
  return r;
}

/** Der Rastpunkt eines Reglers mit `rasten` (steigende Werte), der `w` auf dem Weg des Knopfs am nächsten liegt. */
export function rastWert(p, w) {
  const t = wertZuAnteil(p, w), weit = (r) => Math.abs(wertZuAnteil(p, r) - t);
  return p.rasten.reduce((a, b) => (weit(b) < weit(a) ? b : a));
}

export function mittenAnteil(p) {
  return Number.isFinite(p?.mitte) ? wertZuAnteil(p, p.mitte) : null;
}

// ── Formatierung ─────────────────────────────────────────────────────────────────────────────────────

/** Zahl mit deutschem Komma, U+2212 als Minus und schmalen Tausendergruppen. */
function zahl(w, stellen, { vorzeichen = false } = {}) {
  const betrag = Math.abs(w);
  let text = betrag.toFixed(stellen);
  // −0,00 gibt es nicht: Was auf null rundet, ist null.
  const null_ = Number(text) === 0;
  let [ganz, rest] = text.split('.');
  if (ganz.length > 3) ganz = ganz.replace(/\B(?=(\d{3})+(?!\d))/g, SCHMAL);
  text = rest ? ganz + ',' + rest : ganz;
  if (null_) return text;
  if (w < 0) return MINUS + text;
  return vorzeichen ? '+' + text : text;
}

/**
 * Ein Anteil: ein Regler ohne Einheit oder in Prozent, dessen Wert ein Bruch ist (0 bis 1, auch −1 bis 1). Er steht überall
 * als Prozent da; `fest` ist eine Bahn, deren Regler niemand kennt, dort bleibt die Zahl der Datei.
 */
export const istAnteil = (p) => !!p && !p.fest && p.kurve !== 'pegel' && ['', '%'].includes(einheitVon(p)) && !stufenVon(p)
  && Math.max(Math.abs(p.min), Math.abs(p.max)) <= 1.5;

/** Regler, bei denen die Null ein Klang ist und nicht „tut nichts“: Färbung, Lage, Form, Breite, Haltepegel, Pegel. */
const NULL_IST_KLANG = /(?:color|colorTarget|position\d?|tone|shape|curve|table|circuit|sustain|width|spread|cast|hit|levelDb|startDb|endDb|pegelDb)$/i;
/**
 * Steht dieser Regler so, dass er nichts tut? Der Katalog nennt die Stelle (`neutral`; `null`: Es gibt keine), sonst ist es die
 * Null, wo sie nicht selbst ein Klang ist.
 */
export function istNeutral(p, w) {
  if (!p || !Number.isFinite(w)) return false;
  const da = p.neutral !== undefined, n = da ? p.neutral : 0;
  if (n === null || (!da && (p.min > 0 || p.max < 0 || NULL_IST_KLANG.test(p.id)))) return false;
  return Math.abs(w - n) <= Math.abs(p.max - p.min) * 0.001;
}

/**
 * Der Wert eines Parameters als Text mit Einheit, wie ihn die Wertanzeige unter dem Knopf zeigt:
 * „210 Hz“, „12 kHz“, „0,18 s“, „35 ms“, „−6,0 dB“, „+3 HT“, „×1,00“, „3,2 Okt“, „78 %“, „Säge“.
 * @param {object} p
 * @param {number} w
 * @returns {string}
 */
export function formatiere(p, w) {
  // Ein eigenes Wort, wo der Regler an dieser Stelle eines hat („steht“ ganz rechts), sonst die Zahl.
  const eigen = typeof p?.wort === 'function' && Number.isFinite(w) ? p.wort(w) : null;
  if (typeof eigen === 'string') return eigen;
  const stufen = stufenVon(p);
  if (stufen) return stufen[Math.round(wertZuAnteil(p, w) * (stufen.length - 1))].name;
  if (!Number.isFinite(w)) return '\u2013';
  const e = einheitVon(p);
  if (istAnteil(p)) {
    const v = w * 100, ganz = !(p.fein < 0.01) || Math.abs(v - Math.round(v)) < 0.05;
    return zahl(v, ganz ? 0 : 1, { vorzeichen: p.min < 0 }) + FEST + '%';
  }
  switch (e) {
    case 'hz':
      // Unter 100 Hz trägt die Kick ihre Zehntel (fein 0,1), ein langsamer LFO zeigt Hundertstel; sonst wie überall (`frequenz.js`).
      return hzText(w, Math.min(Math.abs(w) < 0.995 ? 2 : 1, stellenVon(p.fein)));
    case 's':
      // Kurze Zeiten in Millisekunden: „35 ms“ statt „0,04 s“ (Gleiten, Hat geschlossen).
      if (Math.abs(w) < 0.1) return zahl(w * 1000, Math.abs(w) < 0.01 && w !== 0 ? 1 : 0) + FEST + 'ms';
      return zahl(w, 2) + FEST + 's';
    case 'ms':
      return zahl(w, 0) + FEST + 'ms';
    case 'ht':
      // Nur so viele Stellen, wie der Wert hat: „−1,5 HT“, nicht „−1,50 HT“.
      return zahl(w, [0, 1].find((n) => Math.abs(w * 10 ** n - Math.round(w * 10 ** n)) < 1e-5) ?? 2, { vorzeichen: true }) + FEST + 'HT';
    case 'db':
      return zahl(w, 1, { vorzeichen: true }) + FEST + 'dB';
    case 'okt':
      return zahl(w, 1) + FEST + 'Okt';
    case 'x':
      return '×' + zahl(w, 2);
    case '%':
      return zahl(w, 0) + FEST + '%';
    // „Aglaope“ im Schnitt: Cent und Takte.
    case 'ct':
      // Unter zehn Cent zählt ein Zehntel: Dort liegt die Schwebung.
      return zahl(w, Math.abs(w) < 10 && Math.abs(w - Math.round(w)) > 0.05 ? 1 : 0) + FEST + 'ct';
    case 'takte':
      return zahl(w, Number.isInteger(w) ? 0 : 2) + FEST + 'T';
    default:
      return zahl(w, Math.max(2, stellenVon(p.fein)));
  }
}

// ── Eingabeleser ─────────────────────────────────────────────────────────────────────────────────────

/** Muster einer Eingabe: Vorzeichen, Zahl mit Komma oder Punkt, „k“ für tausend, Einheit. */
const EINGABE = /^([+-]?)(\d+(?:[.,]\d*)?|[.,]\d+)(k?)([a-zäöü%×]*)$/i;

/**
 * Liest eine getippte Zahl für einen Parameter. Versteht „210“, „210 Hz“, „1,2k“, „1,2 kHz“, „35 ms“ (für
 * einen Parameter in Sekunden), „−6 dB“ mit U+2212, „+3 HT“, „×1,5“ und bei Stufen den Namen („Säge“).
 * Ein Wert ausserhalb des Bereichs wird begrenzt und sagt es („auf 12 kHz begrenzt“).
 *
 * @param {object} p Katalogparameter
 * @param {string} text
 * @returns {{ ok: true, wert: number, satz: string | null } | { ok: false, satz: string }}
 */
export function liesEingabe(p, text) {
  const roh = String(text ?? '').trim();
  if (roh === '') return { ok: false, satz: 'Kein Wert eingegeben' };
  // „aus“ steht dort, wo null aus heißt (Hochpass, Clubfilter): Wer es bestätigt oder tippt, bekommt null.
  if (/^aus$/i.test(roh) && p.min <= 0 && p.max >= 0) return { ok: true, wert: 0, satz: null };

  const stufen = stufenVon(p);
  if (stufen) {
    const klein = roh.toLowerCase();
    const treffer = stufen.find((s) => s.name.toLowerCase() === klein || s.kennung.toLowerCase() === klein);
    if (treffer) return { ok: true, wert: treffer.wert, satz: null };
  }

  // U+2212 und der Gedankenstrich sind Minus; Leerzeichen jeder Art (auch die Tausendergruppen) fallen weg.
  let t = roh.replace(/[\u2212\u2013]/g, '-').replace(/[\s\u00a0\u202f\u2009]/g, '');
  // „×1,5“: das Malzeichen vorn gehört zum Faktor.
  let einheitVorn = '';
  if (/^[×x]/i.test(t)) {
    einheitVorn = 'x';
    t = t.slice(1);
  }
  const m = EINGABE.exec(t);
  if (!m) return { ok: false, satz: `„${roh}“ ist keine Zahl` };
  let wert = Number(m[2].replace(',', '.'));
  if (m[1] === '-') wert = -wert;
  if (m[3]) wert *= 1000;
  const einheit = (m[4] || einheitVorn).toLowerCase();
  // Ein Anteil steht als Prozent da und wird so getippt; „0,64“ meint weiter den Bruch.
  const anteil = istAnteil(p), bruch = anteil && !einheit && /[.,]/.test(m[2]) && Math.abs(wert) <= Math.max(Math.abs(p.min), Math.abs(p.max));
  if (anteil && (einheit === '%' || !einheit)) wert = bruch ? wert : wert / 100;

  if (einheit && !(anteil && einheit === '%')) {
    const [groesse, faktor] = EINHEITEN[einheit] || [];
    if (!groesse) return { ok: false, satz: `Einheit „${m[4]}“ ist unbekannt` };
    const [eigene, eigenerFaktor] = groesseVon(p);
    if (groesse !== eigene) return { ok: false, satz: `„${m[4] || '×'}“ passt nicht zu ${p.name || 'diesem Regler'}` };
    wert = (wert * faktor) / eigenerFaktor;
  }
  // Eine Tiefe steht mit Minus da und ist gespeichert ein Betrag: „−24 dB“ und „24“ meinen dasselbe.
  if (p.betrag) wert = Math.abs(wert);
  if (!Number.isFinite(wert)) return { ok: false, satz: `„${roh}“ ist keine Zahl` };

  const gerundet = runde(p, wert);
  let satz = null;
  if (wert > p.max || wert < p.min) satz = `auf ${formatiere(p, gerundet)} begrenzt`;
  return { ok: true, wert: gerundet, satz };
}

// ── Laden ────────────────────────────────────────────────────────────────────────────────────────────

/** Der geladene Katalog je Verbindung: eine Anfrage, auch wenn mehrere Fenster zugleich fragen. */
let geladen = null;

/**
 * Der Katalog der Engine nennt denselben Griff je Gerät anders („Öffnen“, „Filterlage“, „Tiefschnitt“, „Hochpass“); Geräte,
 * Fahrten und Menüs lesen hier. Kennungen bleiben, wie sie sind. Der Hall IN der Clap heißt Kammer: „Raum“ ist überall der
 * gemeinsame Hall der Spuren.
 */
export const WORT = Object.freeze({
  'roomclap.roomAmount': 'Kammer', 'roomclap.roomT60Seconds': 'Nachhall', 'roomclap.roomHighpassHz': 'Low-Cut',
  'filter.baseHz': 'Filter',
  'acid.envOctaves': 'Hülle', 'lethe.envOctaves': 'Hülle', 'elysion.envOctaves': 'Hülle', 'filter.envOctaves': 'Hülle',
  'filter.lowCutHz': 'Low-Cut', 'elysion.lowCutHz': 'Low-Cut', 'vcokick.highpassHz': 'Low-Cut', 'metal.highpassHz': 'Low-Cut', 'snare.bodyHighpassHz': 'Low-Cut',
  'amp.attackSeconds': 'Anstieg', 'noise.attackSeconds': 'Fahne Anstieg',
  'elysion.vibratoDelaySeconds': 'Beginn',
  // Der Pegel im Gerät gleicht Presets aus; „Pegel“ heißt nur der Regler der Spur.
  'amp.levelDb': 'Ausgleich',
  // Das Korn eines Beckens, nicht das Gitter der Schritte: im Englischen zwei Wörter.
  'metal.grit': 'Raster\u2060',
});

/**
 * Lädt `/beatgeraete` einmal je Verbindung.
 *
 * Wer auf die Anfrage eines anderen wartet, erbt nur ihren Erfolg. Schlägt sie fehl, fragt er selbst: Sonst nähme ein
 * Aufrufer ohne Token (die Engine antwortet ihm mit 404) allen übrigen den Katalog.
 *
 * @param {{ holen?: typeof fetch, adresse?: string }} [optionen]
 * @returns {Promise<{ ok: true, katalog: object } | { ok: false, satz: string }>}
 */
export async function ladeKatalog({ holen = globalThis.fetch, adresse = '/beatgeraete' } = {}) {
  while (geladen) {
    const r = await geladen;
    if (r.ok) return r;
  }
  geladen = (async () => {
    let antwort;
    try {
      antwort = await holen(adresse, { cache: 'no-store' });
    } catch {
      return { ok: false, satz: 'Die Engine antwortet nicht' };
    }
    if (antwort.status === 404) return { ok: false, satz: 'Diese Fassung der Engine kennt keine Beatgeräte' };
    if (!antwort.ok) return { ok: false, satz: `Katalog der Beatgeräte nicht lesbar (HTTP ${antwort.status})` };
    let katalog;
    try {
      katalog = await antwort.json();
    } catch {
      return { ok: false, satz: 'Katalog der Beatgeräte ist kein JSON' };
    }
    if (!katalog || !Array.isArray(katalog.geraetearten) || !Array.isArray(katalog.klangarten)) {
      return { ok: false, satz: 'Katalog der Beatgeräte hat eine unbekannte Form' };
    }
    for (const a of katalog.klangarten) for (const p of a.parameter ?? []) if (WORT[p.id]) p.name = WORT[p.id];
    return { ok: true, katalog };
  })();
  // Ein Fehlschlag wird nicht gemerkt: Der nächste Versuch fragt wieder.
  geladen.then((r) => {
    if (!r.ok) geladen = null;
  });
  return geladen;
}

/** Vergisst den geladenen Katalog (neue Verbindung). */
export function katalogVergessen() {
  geladen = null;
}

/** Die Geräteart mit dieser Kennung (`analogdrums` …) oder null. */
export function geraeteArt(katalog, art) {
  return katalog?.geraetearten?.find((g) => g.art === art) ?? null;
}

/**
 * Der Fingerabdruck einer Kennung wie in der Engine. Katalog und Klangpalette nennen frühere Kennungen
 * umbenannter Presets nur so (`frueher`).
 * @param {string} kennung
 */
export function fingerabdruck(kennung) {
  let h = 0x811c9dc5;
  for (const b of new TextEncoder().encode(String(kennung))) {
    h ^= b;
    h = Math.imul(h, 0x01000193);
  }
  return (h >>> 0).toString(16).padStart(8, '0');
}

/** Ob ein Katalog- oder Paletteneintrag `kennung` als frühere Kennung führt. */
export function hiessFrueher(eintrag, kennung) {
  return Array.isArray(eintrag?.frueher) && typeof kennung === 'string'
    && eintrag.frueher.includes(fingerabdruck(kennung));
}

/**
 * Das Werkspreset einer Geräteart nach seiner Kennung oder null. Eine frühere Kennung, die ein Projekt noch trägt
 * (`extensions.beatgeraete[].preset.kennung`), findet das umbenannte Preset.
 * @param {object|null} artInfo Eintrag aus `geraetearten`
 * @param {string} kennung
 */
export function werkPreset(artInfo, kennung) {
  const presets = artInfo?.presets ?? [];
  return presets.find((p) => p.kennung === kennung) ?? presets.find((p) => hiessFrueher(p, kennung)) ?? null;
}

/**
 * Die Werkspresets, die eine Auswahl zeigt.
 */
export const sichtbarePresets = (artInfo, gewaehlt = null) => (artInfo?.presets ?? []).filter((p) => !p.versteckt || p.kennung === gewaehlt);

/** Ein Parameter einer Klangart (`drumsnare`, `snare.snappy`) oder null. */
export function parameterVon(katalog, klangart, kennung) {
  const k = katalog?.klangarten?.find((x) => x.name === klangart);
  return k?.parameter?.find((x) => x.id === kennung) ?? null;
}

export function konstanten(katalog) {
  return {
    akzentAb: katalog?.akzentAb ?? 120,
    grundstaerke: katalog?.grundstaerke ?? 100,
    gleitenUeberlappungTicks: katalog?.gleitenUeberlappungTicks ?? 60,
    gateNeuTicks: katalog?.gateNeuTicks ?? 120,
  };
}

// ── Reglertafel je Klangart
// Der Klangmerge des Studios (`seq-projekt.js`) liest hier, welche Regler eine Gerätestimme trägt, statt eine eigene
// Kopie zu pflegen: Ein neuer Regler (Charon Drive) oder eine neue Klangart (Lethe) gilt, sobald die Engine ihn kennt.

let tafelMerk = null;

/**
 * Klangart → Liste ihrer Reglerkennungen aus einem geladenen Katalog (`klangarten[].parameter[].id`), sonst `null`.
 * Je Katalog einmal gerechnet.
 * @param {object | null} katalog
 * @returns {Map<string, string[]> | null}
 */
export function reglerTafel(katalog) {
  if (!katalog || !Array.isArray(katalog.klangarten)) return null;
  if (tafelMerk?.katalog === katalog) return tafelMerk.tafel;
  const tafel = new Map(katalog.klangarten
    .filter((k) => typeof k?.name === 'string' && Array.isArray(k.parameter))
    .map((k) => [k.name, k.parameter.map((p) => p?.id).filter((id) => typeof id === 'string')]));
  tafelMerk = { katalog, tafel };
  return tafel;
}
