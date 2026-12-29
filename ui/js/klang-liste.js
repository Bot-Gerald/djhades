// Die Klangliste des Studios: alles, was eine Spur spielen kann, in einer Ordnung. Rein, ohne DOM.
import { MASS } from './klang-mass.js';
import { seqSchrittName } from './klang-name.js';
import { SOUND_PRESETS } from './klangpalette.js';
import { stufeVon, tonVonStufe } from './tonart.js';

/** Links im Reiter, von oben nach unten. Die Farbe ist die der Gerätefamilie; einfache Klänge haben keine. */
export const KLANGFAMILIEN = Object.freeze([
  { id: 'trommeln', name: 'Trommeln', symbol: 'familietrommeln', farbe: 'familie-trommeln' },
  { id: 'bass', name: 'Bass', symbol: 'familiebass', farbe: 'familie-bass' },
  { id: 'synth', name: 'Synth', symbol: 'familiesynth', farbe: 'familie-synth' },
  { id: 'flaechen', name: 'Flächen', symbol: 'familieflaeche', farbe: 'familie-synth' },
  { id: 'stimme', name: 'Stimme', symbol: 'familiestimme', farbe: 'familie-stimme' },
  { id: 'instrumente', name: 'Echte Instrumente', symbol: 'familieinstrument', farbe: 'familie-instrument' },
  { id: 'uebergaenge', name: 'Übergänge', symbol: 'familieuebergang', farbe: 'familie-uebergang' },
  { id: 'einfach', name: 'Einfache Klänge', symbol: 'familieeinfach', farbe: null },
].map((f) => Object.freeze(f)));
export const familie = (id) => KLANGFAMILIEN.find((f) => f.id === id) ?? null;

/** Familie des Katalogs → Familie der Liste. Was der Katalog neu mitbringt, landet beim Synth. */
const AUS_KATALOG = Object.freeze({ trommeln: 'trommeln', bass: 'bass', synth: 'synth', stimme: 'stimme', instrument: 'instrumente', uebergang: 'uebergaenge', effekt: 'uebergaenge' });
/** Klangart eines einfachen Klangs → Familie. */
export const AUS_KLANGART = Object.freeze({
  kick: 'trommeln', snare: 'trommeln', hihat: 'trommeln', clap: 'trommeln', tom: 'trommeln', rim: 'trommeln', cowbell: 'trommeln', metalhat: 'trommeln',
  noise: 'uebergaenge', bass: 'bass', sub: 'bass', acid: 'bass', epiano: 'synth', pluck: 'synth', lead: 'synth', pad: 'flaechen',
});
/** Klangarten, die einmal schlagen; alle übrigen halten einen Ton. */
const SCHLAG = new Set(['kick', 'snare', 'hihat', 'clap', 'tom', 'rim', 'cowbell', 'metalhat', 'noise']);
/** Klangart → ihre Aufgabe im Stück: Was hier zusammensteht, kann sich auf einer Spur vertreten. */
const AUFGABE = new Map([['kick'], ['snare', 'clap', 'rim'], ['hihat', 'metalhat'], ['tom', 'cowbell'], ['noise'], ['bass', 'sub', 'acid'], ['epiano', 'pluck', 'lead'], ['pad']]
  .flatMap((gruppe) => gruppe.map((k) => [k, gruppe[0]])));

/** So laut darf eine Spur im Projekt höchstens stehen (die Engine begrenzt sie dort): Angehört wird mit demselben Pegel. */
const HOECHSTPEGEL_DB = 6;
/** Ab diesem Anstieg klingt ein Synth als Fläche und wird mit einem gehaltenen Ton vorgestellt. */
const LANGSAM_S = 0.1;
const klein = (t) => String(t ?? '').toLocaleLowerCase('de');
/** Der Name, wie er auf dem Schirm steht, und beide Sprachen zum Suchen. */
const schirm = (t) => globalThis.hadesSprache?.text(t ?? '') ?? t, beides = (t) => globalThis.hadesSprache?.suche(t ?? '') ?? t ?? '';

/** Der Wert eines Presets für eine Rolle, sonst die Vorgabe der Klangart. */
export function wertVon(katalog, art, preset, rolle, kennung) {
  const w = preset?.werte?.[rolle]?.[kennung];
  if (Number.isFinite(w)) return w;
  const klangart = art?.rollen?.find((r) => r.rolle === rolle)?.klangart;
  const p = katalog?.klangarten?.find((k) => k.name === klangart)?.parameter?.find((x) => x.id === kennung);
  return Number.isFinite(p?.vorgabe) ? p.vorgabe : undefined;
}

/** Anstieg der Lautstärke in Sekunden: die Kennung heißt je Gerät anders, endet aber überall gleich. */
export function anstiegVon(katalog, art, preset) {
  const rolle = art?.rollen?.[0];
  const p = katalog?.klangarten?.find((k) => k.name === rolle?.klangart)?.parameter?.find((x) => /\.attackSeconds$/.test(x.id));
  return p ? wertVon(katalog, art, preset, rolle.rolle, p.id) ?? 0 : 0;
}

/**
 * Wohin ein Preset gehört. Trommeln, Stimme, Instrumente und Übergänge folgen dem Gerät; bei Bass und Synth zählt der
 * Klang: Ein Bassgerät mit dem Preset „Lead“ steht beim Synth, ein Synth mit langem Anstieg bei den Flächen.
 */
export function familieVonPreset(katalog, art, preset) {
  const grund = AUS_KATALOG[art?.familie] ?? 'synth';
  if (grund !== 'bass' && grund !== 'synth') return grund;
  const name = klein(preset?.name);
  if (/bass|sub(\b|-)/.test(name)) return 'bass';
  if (/pad\b|fläche/.test(name) || (grund === 'synth' && anstiegVon(katalog, art, preset) >= LANGSAM_S)) return 'flaechen';
  if (/lead|pluck|zupf|arp|stab|hook|zap|heuler|glocke/.test(name)) return 'synth';
  return grund;
}

const eintrag = (e) => Object.freeze({ ...e, suchtext: klein([e.name, e.gruppenname, e.wort, e.satz, familie(e.familie)?.name].map(beides).join(' ')) });

/**
 * Die Presets aller Geräte, ihre Vorlagen und die eigenen.
 * @param {object|null} katalog
 * @param {Record<string, {name: string}[]>} eigene je Geräteart die eigenen Presets
 * @param {{ vorlage: string, art: string, name: string, preset: string|null, satz: string }[]} vorlagen Geräte, die ihre
 * Effekte mitbringen (`GERAETE_VORLAGEN`); sie stehen in der Gruppe ihres Geräts und zeigen das Bild ihres Presets
 */
export function geraeteKlaenge(katalog, eigene = {}, vorlagen = []) {
  const aus = [];
  for (const art of katalog?.geraetearten ?? []) {
    const spuren = art.rollen?.length ?? 1;
    const mit = (preset, quelle) => aus.push(eintrag({
      id: `${quelle}:${art.art}:${preset.kennung ?? preset.name}`, quelle, familie: familieVonPreset(katalog, art, preset), art: art.art, front: art.front ?? null,
      kennung: preset.kennung ?? preset.name, name: preset.name, spuren, gruppenname: art.anzeigename, wort: art.untertitel ?? '', preset: quelle === 'werk' ? preset : null,
      versteckt: preset.versteckt === true,
    }));
    for (const p of art.presets ?? []) mit(p, 'werk');
    for (const v of vorlagen) {
      if (v.art !== art.art) continue;
      const preset = art.presets?.find((p) => p.kennung === v.preset) ?? art.presets?.[0] ?? null;
      aus.push(eintrag({
        id: `vorlage:${v.art}:${v.vorlage}`, quelle: 'vorlage', familie: familieVonPreset(katalog, art, { ...preset, name: v.name }), art: art.art, front: art.front ?? null,
        kennung: v.vorlage, name: v.name, spuren, gruppenname: art.anzeigename, wort: 'mit Effekten', satz: v.satz, preset,
      }));
    }
    for (const p of eigene[art.art] ?? []) if (p?.name) mit(p, 'eigen');
  }
  return aus;
}

/**
 * Die einfachen Klänge in der Reihenfolge des Klangwählers.
 * @param {{ wert: string, name: string, gruppe: string }[]} wahl Einträge des Wählers (`seqBrowserEintraege`)
 * @param {object[]} tafel die Klangtafel der Engine (`getEnginePalette`), leer: die eingebaute
 */
export function einfacheKlaenge(wahl, tafel = []) {
  const je = new Map(SOUND_PRESETS.map((p) => [p.id, { klang: p.kind, werte: p.parameters, pegelDb: 0 }]));
  for (const p of tafel) je.set(p.id, { klang: p.klang, werte: Object.fromEntries((p.parameter ?? []).map((w) => [w.param, w.wert])), pegelDb: p.ausgangspegelDb ?? 0 });
  return wahl.map((w) => {
    const p = w.wert.startsWith('preset:') ? je.get(w.wert.slice(7)) : { klang: w.wert, werte: {}, pegelDb: 0 };
    const klang = p?.klang ?? w.wert;
    return eintrag({ id: `einfach:${w.wert}`, quelle: 'einfach', familie: w.gruppe.startsWith('Bass') ? 'bass' : AUS_KLANGART[klang] ?? 'synth', art: null, wert: w.wert, name: w.name,
      klang, werte: p?.werte ?? {}, pegelDb: Math.min(HOECHSTPEGEL_DB, p?.pegelDb ?? 0), grund: !w.wert.startsWith('preset:'), spuren: 1, gruppenname: 'Einfach', wort: w.gruppe.split(' · ').pop() });
  });
}

/** So lang darf ein Gerät höchstens heißen (`NAME_MAX` in geraete.rs), abzüglich der Zahl eines zweiten. */
const NAME_LANG = 36;
/**
 * Wie die neue Spur eines Klangs heißt: wie der Klang, mit einer Zahl, wenn im Stück schon etwas so heißt. `null` heißt, die
 * Engine vergibt den Namen: Ein Gerät mit mehreren Spuren heißt wie das Gerät, eine Vorlage bringt ihren mit.
 */
export function neuerSpurname(e, projekt) {
  if (e.spuren !== 1 || (e.quelle !== 'werk' && e.quelle !== 'eigen')) return null;
  const da = new Set([...(projekt?.extensions?.beatgeraete?.liste ?? []).map((g) => g.name), ...(projekt?.tracks ?? []).map(seqSchrittName)].map(klein));
  const grund = [...e.name.trim()].slice(0, NAME_LANG).join('').trim();
  let name = grund;
  for (let zahl = 2; da.has(klein(name)); zahl++) name = `${grund} ${zahl}`;
  return name || null;
}

/** Alle Einträge als Gruppen: je Gerät und Familie eine, die einfachen Klänge je Familie eine. In Reihenfolge der Familien. */
export function klanggruppen(eintraege) {
  const je = new Map();
  for (const e of eintraege) {
    const quelle = e.quelle === 'vorlage' ? 'werk' : e.quelle, id = quelle === 'einfach' ? `einfach:${e.familie}` : `${quelle}:${e.art}:${e.familie}`;
    if (!je.has(id)) je.set(id, { id, familie: e.familie, quelle, art: e.art, name: e.gruppenname, spuren: e.spuren, eintraege: [] });
    je.get(id).eintraege.push(e);
  }
  const rang = (g) => KLANGFAMILIEN.findIndex((f) => f.id === g.familie) * 10 + (g.quelle === 'einfach' ? 5 : 0);
  // Die eigenen stehen direkt hinter ihrem Gerät, sonst gilt die Reihenfolge des Katalogs.
  const arten = [...new Set(eintraege.map((e) => e.art))];
  return [...je.values()].sort((a, b) => rang(a) - rang(b) || arten.indexOf(a.art) - arten.indexOf(b.art) || (a.quelle === 'eigen') - (b.quelle === 'eigen'));
}

/** Was am Render eines Klangs gemessen ist: `[Helligkeit in Hz, Bewegung in Oktaven, LUFS]`; null, wo nichts gemessen ist. */
export const massVon = (e) => MASS[{ einfach: e?.wert, werk: e?.kennung, vorlage: e?.preset?.kennung }[e?.quelle]] ?? null;
/** Dunkle Klänge vor hellen; was keine Messung hat, steht am Ende. */
export const dunkelZuerst = (a, b) => (massVon(a)?.[0] ?? 1e9) - (massVon(b)?.[0] ?? 1e9);
/** Der Streifen von dunkel bis hell geht logarithmisch von 50 Hz bis 2,5 kHz; darüber liegen nur Hats. */
const DUNKEL_HZ = 50, WEITE_OKT = Math.log2(2500 / DUNKEL_HZ);
/** Anfang und Ende eines Klangs auf diesem Streifen (0..1): Die Stelle ist seine Helligkeit, die Breite seine Bewegung. */
export function hellstreifen(e) {
  const m = massVon(e);
  if (!m) return null;
  const stelle = Math.min(1, Math.max(0, Math.log2(m[0] / DUNKEL_HZ) / WEITE_OKT)), halb = m[1] / WEITE_OKT / 2;
  return [Math.max(0, stelle - halb), Math.min(1, stelle + halb)];
}

/**
 * `sicht` ist eine Familie, `spur` (was auf die gewählte Spur passt: die Presets ihres Geräts oder die einfachen Klänge)
 * oder null für alles. Ein Suchtext grenzt die Ansicht ein; jedes Wort muss vorkommen. Ein Preset, das der Katalog
 * versteckt (es klingt wie ein anderes), fehlt überall, außer es liegt gerade auf der Spur (`liegt`).
 */
export function zeigt(e, { sicht = null, suche = '', geraetArt = null, liegt = null }) {
  if (e.versteckt && e.id !== liegt) return false;
  if (!klein(suche).split(/\s+/).every((w) => e.suchtext.includes(w))) return false;
  if (sicht === null) return true;
  if (sicht === 'spur') return geraetArt ? e.art === geraetArt : e.quelle === 'einfach';
  if (sicht === 'einfach') return e.quelle === 'einfach';
  return e.familie === sicht;
}

/**
 * Wie gut ein Klang zum Suchtext passt: je Wort 4, wenn ein Wort seines Namens so beginnt, 3, wenn es darin steckt, 2, wenn
 * sein Gerät, dessen Art oder die Familie so heißt, 1, wenn es nur im erklärenden Satz steht („breiter Chorus“). Wer genau so
 * heißt, steht davor; 0 heißt, er passt nicht.
 */
export function guete(e, suche) {
  const worte = klein(suche).split(/\s+/).filter(Boolean), name = klein(beides(e.name)), namen = name.split(/[\s-]+/);
  if (!worte.length || !worte.every((w) => e.suchtext.includes(w))) return 0;
  const art = klein([e.gruppenname, e.wort, familie(e.familie)?.name].map(beides).join(' '));
  return worte.reduce((n, w) => n + (namen.some((x) => x.startsWith(w)) ? 4 : name.includes(w) ? 3 : art.includes(w) ? 2 : 1), [klein(e.name), klein(schirm(e.name))].includes(worte.join(' ')) ? 1 : 0);
}

/**
 * Was mit einem Klang auf der gewählten Spur geht.
 * @param {object} e
 * @param {{ art: string, name: string }|null} geraet das Gerät der Spur, sonst null
 * @returns {{ geht: boolean, grund: string }}
 */
export function aufDieseSpur(e, geraet, geraetename = e.gruppenname) {
  if (e.quelle === 'einfach') return geraet ? { geht: false, grund: `Die Spur gehört zu ${geraet.name}` } : { geht: true, grund: '' };
  if (e.quelle === 'vorlage') return { geht: false, grund: 'Bringt Gerät und Effekte mit' };
  if (!geraet) return { geht: false, grund: `${geraetename} bringt ${e.spuren === 1 ? 'eine eigene Spur' : `${e.spuren} eigene Spuren`} mit` };
  return geraet.art === e.art ? { geht: true, grund: '' } : { geht: false, grund: `Die Spur gehört zu ${geraet.name}` };
}

/** Das Gerät im Stück, auf das ein Preset passt, wenn die gewählte Spur es nicht nimmt: das erste seiner Art, lieber eines,
 * das im Muster spielt. `geraete` sind `{ nr, name, art, spielt }`. */
export function anderesGeraet(e, geraete) {
  if (e?.quelle !== 'werk' && e?.quelle !== 'eigen') return null;
  const passend = geraete.filter((g) => g.art === e.art);
  return passend.find((g) => g.spielt) ?? passend[0] ?? null;
}

/** Je Spur, was ihre Noten über alle Muster sagen: wie viele, in wie vielen Tonhöhen, und ob sie im Muster `musterId` spielt. */
export function notenbild(muster, musterId = null) {
  const je = new Map();
  for (const m of muster ?? []) {
    for (const n of m.notes ?? []) {
      let s = je.get(n.trackId);
      if (!s) je.set(n.trackId, (s = { noten: 0, hoehen: new Set(), spielt: false }));
      s.noten += 1;
      s.hoehen.add(n.pitch);
      if (m.id === musterId) s.spielt = true;
    }
  }
  return new Map([...je].map(([id, s]) => [id, { noten: s.noten, toene: s.hoehen.size, spielt: s.spielt }]));
}

/**
 * Was gegen einen einfachen Klang auf einer einfachen Spur spricht, als Aussage über die Spur; leer, wenn er passt.
 *
 * Ein Schlag nimmt einer Melodie ihre Tonhöhen, und ein gehaltener Ton macht aus Schlägen einen Klangteppich. Gezählt wird
 * nur, was die Spur wirklich spielt: Ohne Noten passt alles.
 * @param {object} e Eintrag der Liste
 * @param {{ klang: string, sample?: boolean, noten?: number, toene?: number }|null} spur
 */
export function widerspruch(e, spur) {
  if (e?.quelle !== 'einfach' || !spur) return '';
  if (spur.sample) return 'spielt ein Sample';
  const { klang, noten = 0, toene = 0 } = spur, war = SCHLAG.has(klang), wird = SCHLAG.has(e.klang);
  if (!noten || war === wird || (toene > 1 ? war : klang === 'stumm')) return '';
  if (war) return `spielt ${noten === 1 ? 'einen Schlag' : `${noten} Schläge`}`;
  return `spielt ${noten === 1 ? 'eine Note' : `${noten} Noten`}${toene > 1 ? ` in ${toene} Tonhöhen` : ''}`;
}

/**
 * Die einfache Spur, die einen einfachen Klang schon spielt, wenn die gewählte (`nr`) ihn nicht nimmt: dieselbe Klangart
 * vor einer verwandten, eine, die im Muster spielt, vor einer stillen. `spuren` sind `{ nr, klang, sample, noten, toene, spielt }`.
 */
export function passendeSpur(e, spuren, nr = -1) {
  if (e?.quelle !== 'einfach') return null;
  const rang = (s) => (s.klang === e.klang ? 2 : 0) + (s.spielt ? 1 : 0);
  return spuren.filter((s) => s.nr !== nr && !s.sample && AUFGABE.get(s.klang) === AUFGABE.get(e.klang) && !(SCHLAG.has(e.klang) && s.toene > 1))
    .reduce((beste, s) => (beste && rang(beste) >= rang(s) ? beste : s), null);
}

/** Ob noch Platz ist: `frei` Spuren, `noetig` für diesen Klang. */
export function platzFuer(e, belegt, hoechstens) {
  const frei = Math.max(0, hoechstens - belegt);
  if (frei >= e.spuren) return { geht: true, grund: '' };
  return { geht: false, grund: frei === 0 ? `Alle ${hoechstens} Spuren belegt` : `Braucht ${e.spuren} Spuren, frei ${frei === 1 ? 'ist eine' : `sind ${frei}`}` };
}

// ── Die Phrase ───────────────────────────────────────────────────────────────────────────────────────────────────

const TAKT = 3840, SCHRITT = 240, VIERTEL = 960;
/** Regler, die ihre Zeit in Takten zählen, nennen eine Stufe dieser Reihe (Übergänge und das Anschwellen des Tuttis). */
const STUFEN_TAKTE = Object.freeze([0, 0.5, 1, 2, 4, 8, 16, 32]);
const takteVon = (stufe) => STUFEN_TAKTE[Math.round(stufe ?? 0)] ?? 0;
const note = (rolle, schritt, laenge, ton, anschlag = 100, modus = 'gate') => ({ rolle, tick: (schritt - 1) * SCHRITT, laenge, ton, anschlag, modus });
/** Vier Töne in Moll um c, in den Umfang der Rolle geschoben. */
const akkord = (rolle, takte, von, bis) => [48, 55, 60, 63].map((t) => {
  let ton = t;
  while (ton < von) ton += 12;
  while (ton > bis) ton -= 12;
  return note(rolle, 1, takte * TAKT - SCHRITT, ton, 96);
});

/** Je Klangart die Schritte, auf denen man sie im Takt erwartet. */
const EINFACH = Object.freeze({
  kick: [1, 5, 9, 13], snare: [5, 13], clap: [5, 13], hihat: [3, 7, 11, 15], metalhat: [3, 7, 11, 15], tom: [1, 4, 7, 11], rim: [1, 4, 7, 11, 14], cowbell: [1, 4, 7, 11, 14], noise: [1, 9],
});

/**
 * Synthklänge, die kein Bass sind, stellen sich in ihrer Lage vor: der Stab mit Akkorden neben dem Schlag, der Zupfer mit
 * laufenden Sechzehnteln, der Lead mit einer Melodie, deren Töne ineinander gleiten. Noten: [Schritt, Ton, Länge in
 * Schritten, Anschlag].
 */
const SYNTHPHRASEN = Object.freeze([
  { wort: /stab/, takte: 2, noten: [3, 7, 11, 14, 19, 23, 27, 30].flatMap((s) => (s < 17 ? [57, 60, 64] : [53, 57, 60]).map((t) => [s, t, 1.5, 105])) },
  { wort: /pluck|zupf|arp/, takte: 1, noten: [57, 64, 60, 69, 64, 57, 72, 67, 57, 64, 60, 69, 64, 72, 69, 67].map((t, i) => [i + 1, t, 0.8, i % 4 ? 96 : 118]) },
  { wort: /lead|heuler|glocke/, nurStattBass: true, takte: 2, noten: [[1, 57, 2.8, 110], [4, 60, 2.8, 100], [7, 64, 4.3, 110], [11, 62, 2.3, 100], [13, 60, 3.8, 104], [17, 57, 6.3, 110], [23, 55, 2.3, 96], [25, 57, 7.6, 106]] },
]);
const [STOESSE, LAUF, MELODIE] = SYNTHPHRASEN;
/** Was nach dem Anschlag von selbst verklingt, schlägt je halbem Takt einen neuen Akkord an. */
const HALBE = { takte: 2, noten: [[1, 57, 60, 64], [9, 53, 57, 60], [17, 55, 60, 64], [25, 55, 59, 62]].flatMap(([s, ...toene]) => toene.map((t) => [s, t, 7.6, 100])) };
/** Gesprochene Silben brauchen Anschläge, gehalten hörte man eine einzige: je Takt fünf, 3 + 3 + 4 + 3 + 3 Sechzehntel. */
const SILBEN = { takte: 2, noten: [1, 4, 7, 11, 14, 17, 20, 23, 27, 30].flatMap((s) => (s < 17 ? [57, 60, 64] : s < 27 ? [53, 57, 60] : [55, 59, 62]).map((t) => [s, t, 1.6, s % 16 === 1 ? 118 : 98])) };
/**
 * Chor, Streicher, Blech, Tasten und Gitarre folgen ihrer Spielart: Stiche stoßen Akkorde neben den Schlag, eine einzelne
 * Stimme singt die Melodie, ein Arpeggio läuft, ein Klavier wechselt den Akkord. Wer gezupft, gedämpft oder in Sechzehnteln spielt, behält die Vorlage seines
 * Geräts; alles andere hält einen Akkord über zwei Takte. Kokytos spielt seine Schnipsel, also immer seine Vorlage.
 */
const SPIELARTEN = Object.freeze([
  { wort: /zupf|ostinato|ketten|hack|tote saite|hand|bass/, phrase: null },
  { wort: /stich|achtel|satzschlag|rave|rufe/, phrase: STOESSE },
  { wort: /^ta /, phrase: SILBEN },
  { wort: /geige/, phrase: { ...MELODIE, noten: MELODIE.noten.map(([s, t, l, a]) => [s, t + 12, l, a]) } },
  { wort: /ruf|solo|fanfare|lead|melodie/, phrase: MELODIE },
  { wort: /arp/, phrase: LAUF },
  { wort: /klavier|^wand/, phrase: HALBE },
]);
/** Bässe, die von ihrer Bewegung leben: Schwebung und Wellen im Takt hört man nur auf einem gehaltenen Ton. */
const GEHALTEN = /schweb|takt|triol/;
/** Ein Zap sitzt in den Lücken des Takts: [Schritt, Ton, Länge in Schritten, Anschlag]. */
const SCHUESSE = { takte: 1, noten: [[3, 57, 0.9, 118], [7, 57, 0.9, 104], [10, 69, 0.9, 112], [12, 57, 0.9, 98], [15, 64, 0.9, 118], [16, 57, 0.9, 98]] };
const SCHUSS_AB = 24;
/** Gummibässe federn innerhalb einer Note: drei Schritte je Ton, zwischen den Schlägen der Kick. */
const FEDERT = /spannband|trampolin|dreier|gummiband|federbass|sprungbass|gummiseil|springseil/;
/** Eine Vorlage, die ganz unter c bleibt, ist eine Bassfigur. */
const istBassfigur = (vorlage) => vorlage.length > 0 && vorlage.every((n) => n.tonhoehe < 60) && vorlage.some((n) => n.tonhoehe < 48);

/**
 * Die kurze Phrase eines Klangs: `{ takte, noten: [{ rolle, tick, laenge, ton, anschlag, modus }] }`, Ticks zu 960 je Viertel.
 * Ein Gerät spielt seine eigenen Notenvorlagen, ein Trommelkit jede seiner Rollen; ein Klang mit langem Anstieg hält einen Ton
 * oder Akkord, sonst hörte man nur seinen Anfang; ein Übergang läuft auf die Eins zu und schlägt dort ein. Maßstab: Was man
 * beim Anhören hört, bekommt man auf der Spur.
 */
export function klangphrase(e, katalog = null, bpm = 128) {
  if (e.quelle === 'einfach') return GEHALTEN.test(klein(e.name)) ? { takte: 2, noten: [note('', 1, TAKT + 60, 36, 106), note('', 17, TAKT - SCHRITT, 39, 102)] } : einfachePhrase(e.klang);
  const art = katalog?.geraetearten?.find((a) => a.art === e.art);
  const rollen = art?.rollen ?? [];
  if (!rollen.length) return { takte: 1, noten: [] };
  if (art.familie === 'uebergang') return uebergang(e, katalog, art, bpm);
  const erste = rollen[0];
  const spiele = (p) => ({ takte: p.takte, noten: p.noten.map(([s, t, l, a]) => note(erste.rolle, s, Math.round(l * SCHRITT), t > (erste.tonBis ?? 84) ? t - 12 : t, a)) });
  if (rollen.length === 1 && (e.familie === 'stimme' || e.familie === 'instrumente') && e.art !== 'slicer') {
    const spielart = SPIELARTEN.find((x) => x.wort.test(klein(e.name)));
    if (spielart?.phrase) return spiele(spielart.phrase);
    // Wer sich über vier oder acht Takte öffnet, bekommt sie; nach zweien wäre er noch zu.
    const takte = /acht takte/.test(klein(e.name)) ? 8 : /vier takte/.test(klein(e.name)) ? 4 : 2;
    if (!spielart) return { takte, noten: akkord(erste.rolle, takte, erste.tonVon ?? 36, erste.tonBis ?? 84) };
  }
  if (rollen.length === 1 && e.preset && (e.familie === 'flaechen' || anstiegVon(katalog, art, e.preset) >= LANGSAM_S)) {
    const mehrstimmig = (erste.spur?.voiceLimit ?? 1) > 1;
    const tief = Math.min(Math.max(36, erste.tonVon ?? 24), erste.tonBis ?? 60);
    // Schwillt der Klang über Takte an, hält ihn die Probe so lange: Sonst bräche sie vor dem Höhepunkt ab.
    const takte = Math.max(2, Math.min(8, takteVon(wertVon(katalog, art, e.preset, erste.rolle, 'hekate.swellBars'))));
    return { takte, noten: mehrstimmig ? akkord(erste.rolle, takte, erste.tonVon ?? 36, erste.tonBis ?? 84) : [note(erste.rolle, 1, takte * TAKT - SCHRITT, tief)] };
  }
  if (rollen.length > 1) return kitPhrase(art);
  const vorlagen = (art.vorlagen ?? []).map((v) => v.noten ?? []), regler = (kennung) => wertVon(katalog, art, e.preset, erste.rolle, kennung) ?? 0;
  // Ein Bass stellt sich mit der Bassfigur seines Geräts vor, auch wenn vorn eine Leadfigur steht.
  const roh = (e.familie === 'bass' && vorlagen.find(istBassfigur)) || (vorlagen[0] ?? []), unten = Math.min(...roh.map((n) => n.tonhoehe));
  // Ein Bass stellt sich im Bass vor: Liegt die Figur seines Geräts zu hoch, rückt sie eine Oktave tiefer.
  const vorlage = e.familie === 'bass' && istBassfigur(roh) && unten > 40 ? roh.map((n) => ({ ...n, tonhoehe: n.tonhoehe - 12 })) : roh;
  // Wer im Takt nachbeißt, braucht Noten, die liegen bleiben; wer gleitet, eine Melodie, deren Töne sich berühren.
  const beisstNach = regler('empusa.rebite') > 0;
  if (e.familie === 'synth' && beisstNach) return spiele(HALBE);
  if (e.familie === 'synth' && Math.abs(regler('empusa.shotSemitones')) >= SCHUSS_AB) return spiele(SCHUESSE);
  const lage = e.familie === 'synth' && rollen.length === 1 && SYNTHPHRASEN.find((x) => x.wort.test(klein(e.name)) && (!x.nurStattBass || istBassfigur(vorlage) || regler('glide.seconds') > 0));
  if (lage) return spiele(lage);
  if (e.familie === 'bass' && rollen.length === 1 && istBassfigur(vorlage) && (beisstNach || GEHALTEN.test(klein(e.name)))) {
    const ton = vorlage[0].tonhoehe;
    return { takte: 2, noten: [note(erste.rolle, 1, TAKT + 60, ton, 106), note(erste.rolle, 17, TAKT - SCHRITT, ton + 3, 102)] };
  }
  if (e.familie === 'bass' && rollen.length === 1 && istBassfigur(vorlage) && FEDERT.test(klein(e.name))) {
    return { takte: 1, noten: [2, 6, 10, 14].map((s, i) => note(erste.rolle, s, 3 * SCHRITT, vorlage[0].tonhoehe + (i === 3 ? 3 : 0), i % 2 ? 100 : 115)) };
  }
  const noten = vorlage.filter((n) => n.schritt <= 16).map((n) => note(n.rolle, n.schritt, n.laengeTicks, n.tonhoehe, n.anschlag, n.modus));
  return { takte: 1, noten: noten.length ? noten : [note(erste.rolle, 1, TAKT / 2, 48)] };
}

/**
 * Die gehörte Phrase als Noten einer neuen Spur: wiederholt, bis das Muster voll ist, und in die gewählte Tonart gelegt. Jede
 * Phrase steht in Moll auf ihrem ersten Ton; der rückt auf den nächsten Grundton, und jede Stufe bleibt ihre Stufe. Trommeln,
 * Übergänge und Schnipsel haben keine Tonart.
 * @param {{ takte: number, noten: object[] }} phrase aus `klangphrase`
 * @param {number} ticks Länge des Musters
 * @returns {{ rolle: string, tick: number, laenge: number, ton: number, anschlag: number, modus: string }[]}
 */
export function phraseImMuster(e, katalog, phrase, { ticks, tonart = null }) {
  const art = katalog?.geraetearten?.find((a) => a.art === e.art), rollen = art?.rollen ?? [], { tonVon = 0, tonBis = 127 } = rollen[0] ?? {};
  if (rollen.length > 1 && art.familie !== 'uebergang' && art.vorlagen?.[0]?.noten.length) phrase = figurVon(art.vorlagen[0]);
  const fest = !tonart || rollen.length > 1 || e.art === 'slicer' || phrase.noten.every((n) => n.modus === 'oneShot');
  let lege = (ton) => ton;
  if (!fest && phrase.noten.length) {
    const beginn = Math.min(...phrase.noten.map((n) => n.tick)), grund = Math.min(...phrase.noten.filter((n) => n.tick === beginn).map((n) => n.ton));
    const auf = (((tonart.grundton - grund) % 12) + 12) % 12, weit = auf > 6 ? auf - 12 : auf, moll = { grundton: grund % 12, leiter: 'moll' };
    const neu = phrase.noten.map((n) => {
      const { stufe, rest } = stufeVon(moll, n.ton);
      // Ein Ton neben der Leiter behält seinen Abstand zur Stufe.
      return tonVonStufe({ grundton: grund % 12 + weit, leiter: tonart.leiter }, stufe) + rest;
    });
    const oktave = Math.min(...neu) < tonVon ? 12 : Math.max(...neu) > tonBis ? -12 : 0, karte = new Map(phrase.noten.map((n, i) => [n.ton, Math.max(tonVon, Math.min(tonBis, neu[i] + oktave))]));
    lege = (ton) => karte.get(ton);
  }
  const aus = [];
  for (let ab = 0; ab < ticks; ab += phrase.takte * TAKT) {
    for (const n of phrase.noten) if (ab + n.tick < ticks) aus.push({ ...n, tick: ab + n.tick, laenge: Math.min(n.laenge, ticks - ab - n.tick), ton: lege(n.ton) });
    if (!(phrase.takte > 0)) break;
  }
  return aus;
}

/** Eine Notenvorlage eines Geräts als Phrase in ganzen Takten. */
const figurVon = ({ noten }) => ({ takte: Math.ceil(Math.max(0, ...noten.map((n) => n.schritt)) / 16),
  noten: noten.map((n) => note(n.rolle, n.schritt, n.laengeTicks, n.tonhoehe, n.anschlag, n.modus)) });

/** Ein Gerät mit mehreren Rollen spielt alle seine Figuren nacheinander, danach jede Rolle, die darin fehlt, ein Viertel lang:
 * Ein Kit heißt oft nach der Trommel, die im ersten Takt nicht vorkommt. */
function kitPhrase(art) {
  const noten = [], gehoert = new Set();
  let takt = 0;
  for (const figur of (art.vorlagen ?? []).map(figurVon)) {
    for (const n of figur.noten) { noten.push({ ...n, tick: n.tick + takt * TAKT }); gehoert.add(n.rolle); }
    takt += figur.takte;
  }
  const fehlt = art.rollen.filter((r) => !gehoert.has(r.rolle));
  fehlt.forEach((r, i) => noten.push(note(r.rolle, takt * 16 + 1 + 4 * i, SCHRITT * 4, r.spur?.rootNote ?? 36, 110, r.spur?.noteMode ?? 'oneShot')));
  return { takte: takt + Math.ceil(fehlt.length / 4), noten };
}

function einfachePhrase(klang) {
  if (EINFACH[klang]) return { takte: 1, noten: EINFACH[klang].map((s, i) => note('', s, SCHRITT, 36, i ? 100 : 115, 'oneShot')) };
  if (klang === 'pad') return { takte: 2, noten: akkord('', 2, 36, 72) };
  if (['bass', 'sub', 'acid'].includes(klang)) {
    return { takte: 1, noten: [[1, 36, 115], [3, 36], [4, 48], [6, 36], [7, 39], [9, 36, 115], [11, 36], [12, 43], [14, 46], [15, 36]].map(([s, t, a]) => note('', s, 200, t, a ?? 100)) };
  }
  return { takte: 1, noten: [[1, 48], [4, 55], [7, 60], [9, 58], [12, 55], [15, 51]].map(([s, t]) => note('', s, 420, t)) };
}

/**
 * Wie ein einfacher Klang seine Noten spielt: Schläge und Akkorde klingen nebeneinander, alles andere löst sich ab. Einstimmig
 * blendet die Engine jede Note über 8 ms ein.
 */
export function einfachesInstrument(e, noten) {
  const schlag = noten.every((n) => n.modus === 'oneShot'), zugleich = noten.length > 1 && noten.every((n) => n.tick === noten[0].tick);
  return { name: e.klang, noteMode: schlag ? 'oneShot' : 'gate', voiceMode: schlag || zugleich ? 'poly' : 'monoRetrigger', voiceLimit: schlag || zugleich ? 8 : 1 };
}

/** Rauschen und Ton steigen zusammen bis zur Eins, dort Einschlag und Abstieg zugleich, danach Sweep und Drop. Wie lang ein
 * Teil ist, sagt sein Regler: in Takten, und nur wenn der auf „aus“ steht, in Sekunden. */
function uebergang(e, katalog, art, bpm) {
  const da = (rolle) => art.rollen.some((r) => r.rolle === rolle), wert = (rolle, id) => wertVon(katalog, art, e.preset, rolle, id);
  const jeS = Math.max(60, Math.min(200, bpm)) / 60 * VIERTEL;
  const zeit = (rolle) => takteVon(wert(rolle, 'styx.timeBars')) * TAKT || (wert(rolle, 'styx.timeSeconds') ?? 4) * jeS;
  const frei = (rolle, tick, laenge, anschlag = 100) => ({ ...note(rolle, 1, Math.round(laenge), 36, anschlag), tick: Math.round(tick) });
  const steigt = ['riser', 'tonriser'].filter(da), laengste = Math.max(0, ...steigt.map(zeit));
  const auf = laengste ? Math.max(1, Math.min(8, Math.ceil(laengste / TAKT - 0.02))) * TAKT : 0;
  const noten = steigt.map((rolle) => { const l = Math.min(auf, zeit(rolle)); return frei(rolle, auf - l, l); });
  let stelle = auf;
  if (da('impact')) noten.push(frei('impact', stelle, VIERTEL, 110));
  for (const rolle of ['down', 'sweep', 'drop'].filter(da)) {
    const l = Math.min(2 * TAKT, zeit(rolle));
    noten.push(frei(rolle, stelle, l));
    stelle += Math.ceil(l / VIERTEL - 0.05) * VIERTEL;
  }
  if (!noten.length) return kitPhrase(art);
  return { takte: Math.max(1, Math.ceil(stelle / TAKT)), noten };
}

export const istSchlag = (klang) => SCHLAG.has(klang);
