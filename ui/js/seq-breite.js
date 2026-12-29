/**
 * Die Breite im Mixer: ein Regler für jeden Klang und ein Griff für das ganze Stück.
 *
 * Bis 100 % dreht „Breite“ an der Seite, die ein Klang mitbringt (`breite`). Die meisten Trommeln, Lethe und Charon bringen
 * keine mit: Links und rechts steht dieselbe Zahl.
 */
import { liveZug } from './live-zug.js';
import { ablaufZeilen } from './seq-ablauf-modell.js';
import { breitePaar, breiteZahl, griffBefehle, mixVon, schlagMsVon, spurRumpf, spurenVon, zuegeVon } from './seq-mixer-modell.js';

const rund = w => Math.round(w * 1000) / 1000;
const klangName = spur => spur?.content?.instrument?.name ?? '';
const klangartVon = (spur, katalog) => katalog?.klangarten?.find(k => k.name === klangName(spur)) ?? null;

/** Die einfachen Klänge: Alle spielen links und rechts dasselbe (`Klangzustand::ist_stereo` in der Engine). */
const EINFACH = new Set(['kick', 'snare', 'hihat', 'bass', 'sub', 'acid', 'epiano', 'pad', 'lead', 'pluck', 'clap', 'tom', 'rim', 'cowbell', 'metalhat', 'noise']);

/** Für welche Spur eine eingefrorene steht, sonst `null`. Eine einzelne liegt trocken in ihrer Datei (`einzelspur` in
 * `seq_freeze.rs`), Breite und Weite kommen beim Abspielen dazu; mehrere und jede mit einer Fahrt sind samt ihrer Breite gerechnet. */
function eingefroren(projekt, spur) {
  const id = spur?.content?.instrument?.sampleSourceId, von = id ? projekt?.sources?.find(q => q.id === id)?.origin : null;
  const v = von?.operation === 'seqFreeze' ? von.parameters?.editSource : null; if (!v?.pattern || v.pattern.automationIds?.length) return null;
  const blieb = new Set((v.frozenPattern?.notes ?? []).map(n => n.id)), ids = new Set((v.pattern.notes ?? []).filter(n => !blieb.has(n.id)).map(n => n.trackId));
  return ids.size === 1 ? v.tracks?.find(t => ids.has(t.id)) ?? null : null;
}

/** Ob ein Klang keine eigene Seite hat. Ein Sample mit zwei Kanälen und jeder unbekannte Klang gelten als
   stereo. */
export function istMono(projekt, spur, katalog) {
  const davor = eingefroren(projekt, spur); if (davor) return istMono(projekt, davor, katalog);
  const art = klangartVon(spur, katalog), quelle = spur?.content?.instrument?.sampleSourceId;
  if (art) return art.stereo !== true;
  if (quelle) return projekt?.sources?.find(q => q.id === quelle)?.format?.channels === 1;
  return EINFACH.has(klangName(spur));
}

// ── Der Regler einer Spur ───────────────────────────────────────────────────

/**
 * Was ein Griff an „Breite“ je Spur ergibt, als Zahl am Regler (0 bis 2). `alt`: Liste von `[spurId, wert, weite]`, `tafel`: je
 * Spur ohne eigene Seite ihre Weite aus [`offeneWeiten`]. Über 100 % behält ein Gerät seine Verhältnisse, und solange es zu ist,
 * gilt die Tafel: Am Trommelgerät gehen die Hats auf, die Kick bleibt stehen.
 */
export function breiteWerte(alt, ziel, tafel) {
  const b = Math.max(0, Math.min(2, ziel));
  if (alt.length === 1 || b <= 1) return new Map(alt.map(([id]) => [id, rund(b)]));
  const mono = alt.filter(([id]) => tafel.has(id)), offen = mono.some(([, , weite]) => weite > 0);
  const grund = new Map(mono.map(([id, , weite = 0]) => [id, offen ? weite : tafel.get(id)])), hoch = Math.max(0, ...grund.values());
  return new Map(alt.map(([id]) => [id, rund(1 + (b - 1) * (grund.has(id) && hoch > 0 ? grund.get(id) / hoch : 1))]));
}

/** Jede Zahl am Regler als die zwei Werte des Dokuments. */
function inTeilen(projekt, besitzer, werte, tafel) {
  const da = mixVon(projekt, besitzer).spuren ?? {};
  return new Map([...werte].map(([id, b]) => {
    const alt = breitePaar(da[id]);
    const neu = b === breiteZahl(da[id]) ? alt : tafel.has(id) ? {breite: Math.min(1, b), weite: rund(Math.max(0, b - 1))} : {breite: b, weite: 0};
    return [id, {alt, neu}];
  }));
}

/** Ein Griff live: je Wert höchstens ein Befehl für alle Spuren, die ihn bekommen. */
export function breiteBefehle(projekt, besitzer, werte, tafel) {
  const teile = inTeilen(projekt, besitzer, werte, tafel), je = feld => new Map([...teile].map(([id, {neu}]) => [id, neu[feld]]));
  return [...griffBefehle(projekt, 'breite', je('breite')), ...griffBefehle(projekt, 'weite', je('weite'))];
}

/** Und als Tat: nur, was sich im Dokument ändert. */
export function breiteRumpf(projekt, besitzer, name, werte, tafel) {
  const rumpf = spurRumpf(besitzer, name, 'breite', new Map());
  for (const [id, {alt, neu}] of inTeilen(projekt, besitzer, werte, tafel)) {
    const anders = Object.entries(neu).filter(([k, w]) => w !== alt[k]);
    if (anders.length) rumpf.spuren[id] = Object.fromEntries(anders);
  }
  return rumpf;
}

// ── Das ganze Stück ─────────────────────────────────────────────────────────

/** Wie weit eine Spur ohne Rolle im Katalog offen stünde: nach ihrer Aufgabe im Stück, ein Wort im Namen geht vor. */
const AUFGABE = Object.freeze({clap: 0.55, hats: 0.4, schlagwerk: 0.35, melodie: 0.5, chor: 0.5, flaeche: 0.5, uebergang: 0.5});
const WORT = Object.freeze([[/kick|bassdrum|grollen/i, 0], [/snare/i, 0.2], [/rim|tom/i, 0.35], [/ride|crash|cymbal|becken/i, 0.65], [/offen|open/i, 0.55]]);
/** Dieselbe Tafel wie `geraete/grundweite.rs`, für Spuren ohne Gerät. */
export const nachAufgabe = (aufgabe, worte = '') => { const w = AUFGABE[aufgabe] ?? 0; return w && (WORT.find(([wort]) => wort.test(worte))?.[1] ?? w); };

/**
 * Je Spur ohne eigene Seite ihre Weite im offenen Stück; 0 heißt, sie bleibt in der Mitte. Trommeln eines Geräts nennt der Katalog
 * (`rollen[].weite`), alles mit Tonhöhe entscheidet sein Ort im Stück: tief ist Bass, hoch ist Melodie. Wer schon eine Weite trägt,
 * gehört dazu, gleich welcher Klang: Sonst nähme der nächste Zug an seinem Regler sie ihm wieder.
 */
export function offeneWeiten(projekt, besitzer, katalog) {
  const nach = new Map(spurenVon(projekt, besitzer).map(s => [s.id, s])), aufgabe = new Map(), aus = new Map(), {duckQuelle: ausloeser, spuren: zug = {}} = mixVon(projekt, besitzer);
  if (!nach.size) return aus;
  for (const z of ablaufZeilen(projekt, besitzer, {katalog})) for (const id of z.ids) aufgabe.set(id, z.rolle);
  for (const z of zuegeVon(projekt, besitzer)) {
    const rollen = z.geraet ? katalog?.geraetearten?.find(a => a.art === z.geraet.art)?.rollen : null;
    for (const {id, rolle, name} of z.spuren) {
      const spur = nach.get(id); if (!(zug[id]?.weite > 0) && !istMono(projekt, spur, katalog)) continue;
      const art = klangartVon(spur, katalog), da = aufgabe.get(id);
      aus.set(id, id === ausloeser ? 0 : !art && !eingefroren(projekt, spur) ? nachAufgabe(da, `${name} ${klangName(spur)}`) : art?.tonhoehe ? nachAufgabe(da) : rollen?.find(r => r.rolle === rolle)?.weite ?? 0);
    }
  }
  return aus;
}

/**
 * Was der eine Griff jetzt täte: `offen` sagt, ob er schließt, `werte` nennt je Spur ihre neue Weite. Eine Spur, die jemand
 * selbst geöffnet hat, behält beim Öffnen ihren Wert; geschlossen werden alle. `rat`: Noch steht gar keine Spur offen.
 */
export function oeffnung(projekt, besitzer, katalog, damals = null) {
  const spuren = mixVon(projekt, besitzer).spuren ?? {}, steht = id => spuren[id]?.weite > 0, stehen = Object.keys(spuren).filter(steht);
  const weit = [...offeneWeiten(projekt, besitzer, katalog)].filter(([, w]) => w > 0), alle = weit.map(([id]) => id), zu = weit.filter(([id]) => !steht(id));
  const haelt = damals?.auf.some(steht) === true, gemerkt = !zu.length && alle.length ? {alle, auf: haelt ? damals.auf : alle} : haelt ? damals : null;
  const offen = gemerkt !== null && zu.every(([id]) => gemerkt.alle.includes(id));
  return {offen, gemerkt, rat: alle.length > 0 && !stehen.length, werte: new Map(offen ? stehen.map(id => [id, 0]) : zu)};
}

/**
 * Der eine Griff: Das Stück geht über einen Schlag auf oder zu, zu hören und am Regler zu sehen, danach steht es als eine Tat im
 * Verlauf. Ein zweiter Druck mittendrin macht den ersten fertig und kehrt ihn um.
 * @param {{ projekt: () => object, adresse: () => string, katalog: () => object|null, sende: Function, tat: (rumpf: object) => unknown,
 *   zeige: (weiten: Map<string, number>) => void, stueck?: () => string, melde?: (satz: string) => void }} w  `zeige` stellt die
 *   Regler der Spuren auf diese Weiten, ohne etwas zu senden; `stueck` nennt das offene Stück: je Stück bleibt gemerkt, was offen
 *   stand; `uhr`, `bild`, `warte`, `ruhig` und `zug` nur für Prüfungen ohne Browser
 */
export function breitGriff({projekt, adresse, katalog, sende, tat, zeige, stueck = () => '', melde = () => {}, uhr = () => performance.now(), bild = f => requestAnimationFrame(f),
  warte = (f, ms) => setTimeout(f, ms), zug = liveZug,
  ruhig = () => globalThis.document?.visibilityState === 'hidden' || globalThis.matchMedia?.('(prefers-reduced-motion: reduce)').matches === true}) {
  let lauf = null, ort = 'global'; const damals = new Map();
  /** Ohne Katalog sind die Trommeln noch unbekannt: Dann gilt der Blick, und gemerkt wird nichts. */
  function stand() { const k = katalog(), o = oeffnung(projekt(), adresse(), k, damals.get(stueck())); if (k) damals.set(stueck(), o.gemerkt); return o; }
  const hoeren = zug({sende, beiFehler: melde, live: weiten => griffBefehle(projekt(), 'weite', weiten), ende: weiten => void tat(spurRumpf(ort, null, 'weite', weiten))});
  function fertig(meiner = lauf) {
    if (!lauf || lauf !== meiner) return;
    const auf = [...meiner.nach.keys()].filter(id => meiner.nach.get(id) > 0); if (auf.length) damals.set(stueck(), {alle: damals.get(stueck())?.alle ?? auf, auf});
    lauf = null; zeige(meiner.nach); hoeren.ende(meiner.nach);
  }
  function schritt(meiner) {
    if (lauf !== meiner) return;
    const t = (uhr() - meiner.ab) / meiner.dauer; if (t >= 1) { fertig(); return; }
    // Weich an, weich aus: Es geht auf, es schaltet nicht um.
    const k = t * t * (3 - 2 * t), weiten = new Map([...meiner.nach].map(([id, w]) => [id, rund(meiner.von.get(id) + (w - meiner.von.get(id)) * k)]));
    zeige(weiten); hoeren.wert(weiten); bild(() => schritt(meiner));
  }
  return {
    laeuft: () => lauf !== null,
    /** Ob das Stück offen ist und was der nächste Druck täte (`oeffnung`). */
    stand,
    /** Auf oder zu; `false`, wenn hier nichts zu öffnen ist. */
    druecke() {
      const p = projekt(), alt = lauf; if (!p) return false;
      const spuren = mixVon(p, adresse()).spuren ?? {}, nach = alt ? alt.von : stand().werte;
      if (!nach.size) return false;
      const von = new Map([...nach.keys()].map(id => [id, alt ? alt.nach.get(id) : spuren[id]?.weite ?? 0]));
      fertig(); ort = adresse();
      const neu = lauf = {von, nach, ab: uhr(), dauer: Math.max(250, Math.min(700, schlagMsVon(p, ort)))};
      if (ruhig()) { fertig(); return true; }
      // Steht das Bild (Fenster verdeckt), geht es trotzdem zu Ende.
      warte(() => fertig(neu), neu.dauer + 200); schritt(neu);
      return true;
    },
    /** Zurück, solange es fährt: Alles steht sofort wieder wie vor dem Druck, geschrieben wird nichts. `false`: Hier fährt nichts. */
    zurueck() {
      const {von} = lauf ?? {}; if (!von) return false;
      lauf = null; zeige(von); hoeren.abbrechen(von);
      return true;
    },
    zerstoere() { lauf = null; hoeren.zerstoere?.(); },
  };
}
