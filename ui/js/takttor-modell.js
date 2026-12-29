/**
 * Das Takttor ohne DOM: Vorgabe, Schrittkode, Vorlagen und die Hülle für das Bild.
 *
 * Ein Schritt ist `{ level 0..1, length 0.05..1, tie }`: Höhe, Länge als Anteil des Schritts, gebunden in den nächsten.
 * Es liegen immer 32 Schritte im Projekt, `stepCount` sagt, wie viele laufen.
 */
export const TOR_SCHRITTE = 32;
/** Ohne Bindung schließt ein Schritt spätestens hier (`LAENGE_MAX` der Engine). */
const LAENGE_MAX = 0.92;

const schritt = (level, length = 0.6, tie = false) => ({ level, length, tie });
const voll = (liste) => Array.from({ length: TOR_SCHRITTE }, (_, i) => ({ ...liste[i % liste.length] }));
const zeile = (text, length) => [...text].map((z) => schritt(z === 'X' ? 1 : z === 'x' ? 0.8 : z === 'o' ? 0.45 : 0, length));

/** Die Vorgabe der Engine (`default_effekt_parameter`): Achtel, ganz offen. */
export const TOR_VORGABE = Object.freeze({ steps: voll([schritt(1), schritt(0)]), stepCount: 16, stepBeats: 0.25, depth: 1,
  openMs: 3, closeMs: 25, gloss: 0, holdBeats: 0.25 });

/** Ein Schritt als eine Zahl für den Live-Befehl (`dsp::takttor::schritt_kode`): Platz, Höhe %, Länge %, Bindung. */
export function schrittKode(index, s) {
  const prozent = (x) => Math.round(Math.min(1, Math.max(0, x)) * 100);
  return (index & 31) * 32768 + prozent(s.level) * 256 + prozent(s.length) * 2 + (s.tie ? 1 : 0);
}

/** Gültige Schritte: 1 bis 32, jede Zahl in ihrem Bereich. */
export function schritteGueltig(steps) {
  return Array.isArray(steps) && steps.length >= 1 && steps.length <= TOR_SCHRITTE && steps.every((s) => s && typeof s === 'object'
    && Number.isFinite(s.level) && s.level >= 0 && s.level <= 1 && Number.isFinite(s.length) && s.length >= 0.05 && s.length <= 1
    && typeof s.tie === 'boolean' && Object.keys(s).length === 3);
}

/** Auf 32 Schritte aufgefüllt (ein kürzeres Projekt wiederholt sich nicht, es bleibt zu). */
export const alle32 = (steps) => Array.from({ length: TOR_SCHRITTE }, (_, i) => ({ ...(steps?.[i] ?? schritt(0)) }));

const vorlage = (kennung, wort, satz, liste, rest = {}) => Object.freeze({ kennung, wort, satz,
  parameters: Object.freeze({ ...TOR_VORGABE, steps: voll(liste), stepCount: rest.stepCount ?? 16, ...rest }) });
const steigend = (n, von, tie) => Array.from({ length: n }, (_, i) => schritt(von + (1 - von) * i / (n - 1), 1, tie && i < n - 1));

/** Zwölf Vorlagen. Sie setzen Schritte und Flanken, die Auslöserspur bleibt. */
export const TOR_VORLAGEN = Object.freeze([
  vorlage('offbeat', 'Offbeat', 'Nur zwischen den Kicks', zeile('..X.', 0.92), { closeMs: 40 }),
  vorlage('achtel', 'Achtel', 'Gerade Achtel, kurz', zeile('X.x.', 0.7)),
  vorlage('rollen', 'Rollen', 'Drei Sechzehntel nach jedem Kick', zeile('.xxX', 0.62), { closeMs: 18 }),
  vorlage('galopp', 'Galopp', 'Lang, kurz, kurz', zeile('X.xx', 0.6), { closeMs: 20 }),
  vorlage('sechzehntel', 'Sechzehntel', 'Alle Schritte, die Zählzeit betont', zeile('XoxoXoxx', 0.55), { closeMs: 15, gloss: 1 }),
  vorlage('dreier', 'Drei drei zwei', 'Schiebt gegen den geraden Schlag', zeile('X..X..X.', 0.92), { closeMs: 60 }),
  vorlage('triolen', 'Triolen', 'Drei auf den Schlag', zeile('Xxo', 0.6), { stepCount: 12, stepBeats: 1 / 3 }),
  vorlage('fuenfer', 'Fünfer', 'Fünf Schritte, wandert über den Takt', zeile('X.xx.', 0.65), { stepCount: 5, gloss: 1 }),
  vorlage('siebener', 'Siebener', 'Sieben Schritte, kehrt nie gleich zurück', zeile('X.x.xX.', 0.65), { stepCount: 7, gloss: 1 }),
  vorlage('atem', 'Atem', 'Schwillt zu jedem Schlag an', steigend(4, 0.08, true), { openMs: 20, closeMs: 60, gloss: 2 }),
  vorlage('treppe', 'Treppe', 'Öffnet sich über den ganzen Takt', steigend(16, 0.15, false).map((s) => ({ ...s, length: 0.7 })), { gloss: 3 }),
  vorlage('stottern', 'Stottern', 'Zweiunddreißigstel am Taktende', [...zeile('X.X.X.X.X.X.', 0.92).map((s) => ({ ...s })), ...zeile('XxXx', 0.6)]
    .flatMap((s, i) => (i < 12 ? [{ ...s, tie: s.level > 0, length: 1 }, { ...s, length: 0.8 }] : [{ ...s }, { ...s, level: s.level * 0.7 }])),
  { stepCount: 32, stepBeats: 0.125, closeMs: 12 }),
]);

/** Die Parameter nach einer Vorlage; Auslöser und Haltezeit des Effekts bleiben. */
export function vorlageAnwenden(parameters, kennung) {
  const v = TOR_VORLAGEN.find((x) => x.kennung === kennung);
  if (!v) return null;
  return { ...parameters, ...v.parameters, steps: v.parameters.steps.map((s) => ({ ...s })), holdBeats: parameters.holdBeats };
}

/**
 * Der Pegel über einen Umlauf an `n` gleich weiten Stellen, so gerechnet wie in der Engine: Ziel je Schritt, Weg dorthin
 * `3t² − 2t³` in `openMs`/`closeMs`. Zwei Umläufe, der zweite zählt (dann stimmt auch der Anfang).
 */
export function torHuelle(p, bpm, n) {
  const umlauf = p.stepCount * p.stepBeats * 60_000 / Math.max(20, bpm);
  const je = umlauf / n, aus = new Float32Array(n);
  let a = 0, b = 0, seit = 1, dauer = 1;
  const wert = () => { const t = Math.min(1, seit / dauer); return a + (b - a) * t * t * (3 - 2 * t); };
  for (let i = 0; i < 2 * n; i++) {
    const stelle = ((i % n) + 0.5) / n * p.stepCount, index = Math.floor(stelle), s = p.steps[index] ?? { level: 0, length: 0.5, tie: false };
    const ziel = s.tie || stelle - index < Math.min(s.length, LAENGE_MAX) ? s.level : 0;
    if (ziel !== b) { a = wert(); dauer = Math.max(0.01, ziel > b ? p.openMs : p.closeMs); b = ziel; seit = 0; }
    seit += je;
    if (i >= n) aus[i - n] = 1 - p.depth * (1 - wert());
  }
  return aus;
}
