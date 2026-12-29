// Die Tonart des Stücks: Eine Wahl für alle Werkzeuge (Tonkreis, Arpeggio, Umwandeln, Tasten, Würfel).
//
// Gesichert wird sie als `extensions.tonart = { grundton: 0..11, leiter: Kennung }` im Projekt.

/** Die sechs Leitern: Halbtöne über dem Grundton, je sieben Stufen. */
export const LEITERN = Object.freeze([
  { id: 'moll', name: 'Moll', kurz: 'Moll', stufen: [0, 2, 3, 5, 7, 8, 10], hinweis: 'Moll: ernst und treibend' },
  { id: 'dur', name: 'Dur', kurz: 'Dur', stufen: [0, 2, 4, 5, 7, 9, 11], hinweis: 'Dur: hell und offen' },
  { id: 'phrygisch', name: 'Phrygisch', kurz: 'Phryg.', stufen: [0, 1, 3, 5, 7, 8, 10], hinweis: 'Phrygisch: dunkel, der Halbton über dem Grundton drückt' },
  { id: 'dorisch', name: 'Dorisch', kurz: 'Dorisch', stufen: [0, 2, 3, 5, 7, 9, 10], hinweis: 'Dorisch: Moll mit heller Sechste, schwebend' },
  { id: 'harmonischmoll', name: 'harmonisch Moll', kurz: 'Harm. Moll', stufen: [0, 2, 3, 5, 7, 8, 11], hinweis: 'Harmonisch Moll: der Leitton zieht zum Grundton' },
  { id: 'phrygischdominant', name: 'phrygisch-dominant', kurz: 'Phr. dom.', stufen: [0, 1, 4, 5, 7, 8, 10], hinweis: 'Phrygisch-dominant: orientalisch, für treibende Läufe' },
].map((l) => Object.freeze({ ...l, stufen: Object.freeze(l.stufen) })));

const NAMEN = Object.freeze(['C', 'Cis', 'D', 'Dis', 'E', 'F', 'Fis', 'G', 'Gis', 'A', 'Ais', 'H']);
const NAMEN_B = Object.freeze(['C', 'Des', 'D', 'Es', 'E', 'F', 'Ges', 'G', 'As', 'A', 'B', 'H']);
// Auf dem Schirm: Das deutsche H heißt englisch B, das deutsche B heißt B♭. Gerechnet und an die Engine geschrieben wird immer mit den
// deutschen Namen (`tonKennung`).
const ENGLISCH = globalThis.hadesSprache?.sprache === 'en';
const SCHIRM = ENGLISCH ? ['C', 'C♯', 'D', 'D♯', 'E', 'F', 'F♯', 'G', 'G♯', 'A', 'A♯', 'B'] : NAMEN;
const SCHIRM_B = ENGLISCH ? ['C', 'D♭', 'D', 'E♭', 'E', 'F', 'G♭', 'G', 'A♭', 'A', 'B♭', 'B'] : NAMEN_B;
const LEITER_ENGLISCH = { moll: 'minor', dur: 'major', phrygisch: 'Phrygian', dorisch: 'Dorian', harmonischmoll: 'harmonic minor', phrygischdominant: 'Phrygian dominant' };
export const klasse = (ton) => ((Math.round(ton) % 12) + 12) % 12;
export const leiterVon = (id) => LEITERN.find((l) => l.id === id) ?? LEITERN[0];

/** Schreibt man diese Tonart mit b? Es gilt die Schreibweise, in der jede der sieben Stufen ihren eigenen Buchstaben hat. */
const mitB = new Map();
function schreibtMitB(t) {
  const schluessel = t.grundton * 10 + LEITERN.findIndex((l) => l.id === t.leiter);
  if (!mitB.has(schluessel)) {
    const klassen = leiterVon(t.leiter).stufen.map((s) => (t.grundton + s) % 12);
    const buchstaben = (namen) => new Set(klassen.map((k) => (namen[k] === 'B' ? 'H' : namen[k][0]))).size;
    mitB.set(schluessel, buchstaben(NAMEN_B) >= buchstaben(NAMEN) && klassen.some((k) => NAMEN[k] !== NAMEN_B[k]));
  }
  return mitB.get(schluessel);
}

/** Eine gültige Tonart oder null. */
export function tonartPruefen(t) {
  if (!t || !Number.isInteger(t.grundton) || t.grundton < 0 || t.grundton > 11) return null;
  return LEITERN.some((l) => l.id === t.leiter) ? { grundton: t.grundton, leiter: t.leiter } : null;
}

/** Die feste Kennung einer Tonklasse, wie Engine und Projekte sie schreiben: immer deutsch, immer mit Kreuz. */
export const tonKennung = (ton) => NAMEN[klasse(ton)];

/** Name einer Tonklasse für den Schirm, geschrieben wie in dieser Tonart üblich (b oder Kreuz). */
export function tonName(ton, tonart = null) {
  const pc = klasse(ton);
  if (!tonart) return SCHIRM[pc];
  return (schreibtMitB(tonart) ? SCHIRM_B : SCHIRM)[pc];
}

/** Die Tonart, in deren Schreibweise die Oberfläche gerade Töne nennt: die geltende des offenen Stücks. Reine Anzeige. */
let schreibt = null;

/** Tonhöhe mit Oktave, 36 = „C2“: ohne eigene Tonart so geschrieben wie im offenen Stück, mit `null` neutral. */
export function tonhoeheName(ton, tonart = schreibt) {
  const n = Math.round(Number(ton));
  return Number.isFinite(n) ? `${tonName(n, tonart)}${Math.floor(n / 12) - 1}` : '?';
}

/** „a-Moll“, „C-Dur“, „E phrygisch“. */
export function tonartName(tonart) {
  const t = tonartPruefen(tonart);
  if (!t) return 'keine Tonart';
  const n = tonName(t.grundton, t);
  if (ENGLISCH) return `${n} ${LEITER_ENGLISCH[t.leiter]}`;
  if (t.leiter === 'moll') return `${n.toLowerCase()}-Moll`;
  if (t.leiter === 'dur') return `${n}-Dur`;
  if (t.leiter === 'harmonischmoll') return `${n.toLowerCase()} harmonisch Moll`;
  return `${n} ${leiterVon(t.leiter).name.toLowerCase()}`;
}

/** Die sieben Tonklassen der Tonart, aufsteigend ab dem Grundton. */
export const tonartKlassen = (tonart) => leiterVon(tonart.leiter).stufen.map((s) => (tonart.grundton + s) % 12);
export const inTonart = (tonart, ton) => !tonart || tonartKlassen(tonart).includes(klasse(ton));

/** Eine Tonhöhe als fortlaufende Stufe: ganze Zahl, 7 je Oktave; `rest` sind Halbtöne über der Stufe (leiterfremd). */
export function stufeVon(tonart, ton) {
  const stufen = leiterVon(tonart.leiter).stufen;
  const rel = Math.round(ton) - tonart.grundton, okt = Math.floor(rel / 12), halb = rel - okt * 12;
  let i = stufen.length - 1;
  while (i > 0 && stufen[i] > halb) i -= 1;
  return { stufe: okt * 7 + i, rest: halb - stufen[i] };
}

/** Die Tonhöhe einer fortlaufenden Stufe. */
export function tonVonStufe(tonart, stufe) {
  const stufen = leiterVon(tonart.leiter).stufen, okt = Math.floor(stufe / 7);
  return tonart.grundton + okt * 12 + stufen[stufe - okt * 7];
}

/** Schiebt um `n` Leiterstufen. Ein leiterfremder Ton behält seinen Abstand zur Stufe, solange er unter der nächsten bleibt. */
export function stufeSchieben(tonart, ton, n) {
  const { stufe, rest } = stufeVon(tonart, ton);
  const unten = tonVonStufe(tonart, stufe + n), oben = tonVonStufe(tonart, stufe + n + 1);
  return Math.min(unten + rest, Math.max(unten, oben - 1));
}

/** Der nächste Ton der Tonart (bei gleichem Abstand der tiefere). */
export function aufTonart(tonart, ton) {
  if (inTonart(tonart, ton)) return Math.round(ton);
  return inTonart(tonart, ton - 1) ? Math.round(ton) - 1 : Math.round(ton) + 1;
}

/** Leitereigener Akkord auf einer Stufe (0 = Grundton): `art` ist 3 (Dreiklang), 7, 9 (mit None, ohne Septime), 4 (Vorhalt), 5
 * (Grundton und Quinte). 8 ist der Durdreiklang auf dieser Stufe, auch wo die Leiter ihn nicht hat: E in a-Moll. Der Grundton liegt bei
 * `lage` oder darüber. */
export function akkordAufStufe(tonart, stufe, art = 3, lage = 48) {
  const grund = tonVonStufe(tonart, stufe);
  const hebe = Math.ceil((lage - grund) / 12) * 12;
  if (art === 8) return [0, 4, 7].map((h) => grund + hebe + h);
  const schritte = { 3: [0, 2, 4], 7: [0, 2, 4, 6], 9: [0, 2, 4, 8], 4: [0, 3, 4], 5: [0, 4, 7] }[art] ?? [0, 2, 4];
  return schritte.map((s) => tonVonStufe(tonart, stufe + s) + hebe);
}

const AKKORDE = Object.freeze([
  [[0, 4, 7], ''], [[0, 3, 7], 'm'], [[0, 3, 6], 'dim'], [[0, 4, 8], '+'], [[0, 5, 7], 'sus4'], [[0, 2, 7], 'sus2'], [[0, 6, 7], 'sus♯4'], [[0, 5, 6], 'sus4♭5'],
  [[0, 7], '5'], [[0, 1, 7], 'sus♭2'],
  [[0, 4, 7, 11], 'maj7'], [[0, 4, 7, 10], '7'], [[0, 3, 7, 10], 'm7'], [[0, 3, 6, 10], 'm7♭5'], [[0, 3, 7, 11], 'm(maj7)'], [[0, 3, 6, 9], 'dim7'],
  [[0, 4, 8, 11], '+maj7'], [[0, 4, 8, 10], '+7'],
  [[0, 2, 4, 7], 'add9'], [[0, 2, 3, 7], 'm(add9)'], [[0, 1, 4, 7], 'add♭9'], [[0, 1, 3, 7], 'm(add♭9)'], [[0, 2, 3, 6], 'dim(add9)'], [[0, 1, 3, 6], 'dim(add♭9)'],
  [[0, 2, 4, 8], '+(add9)'], [[0, 3, 4, 7], 'add♯9'],
].map(([k, n]) => [k.join(), n]));

/** Name eines Akkords („Am“, „F“, „Gsus4“), der tiefste Ton zuerst als Grundton versucht; unbekannt: die Tonnamen. */
export function akkordName(toene, tonart = null) {
  if (!toene?.length) return '–';
  const tief = Math.min(...toene), klassen = [...new Set(toene.map(klasse))];
  if (klassen.length === 1) return tonName(tief, tonart);
  for (const grund of [klasse(tief), ...klassen.filter((k) => k !== klasse(tief))]) {
    const bild = klassen.map((k) => (k - grund + 12) % 12).sort((a, b) => a - b).join();
    const fund = AKKORDE.find(([k]) => k === bild);
    if (fund) return tonName(grund, tonart) + fund[1] + (grund === klasse(tief) ? '' : `/${tonName(tief, tonart)}`);
  }
  return klassen.map((k) => tonName(k, tonart)).join(' ');
}

const ROEMISCH = ['I', 'II', 'III', 'IV', 'V', 'VI', 'VII'];
/** Stufe als römische Zahl, klein bei kleiner Terz. */
export function stufenName(tonart, stufe) {
  const s = ((stufe % 7) + 7) % 7, a = akkordAufStufe(tonart, s, 3);
  return a[1] - a[0] === 3 ? ROEMISCH[s].toLowerCase() : ROEMISCH[s];
}

// ── Vorschlag aus den Noten ───────────────────────────────────────────────────────────────────────────────────────────

const leereGewichte = () => ({ alle: new Array(12).fill(0), bass: new Array(12).fill(0) });
function waege(n, { alle, bass }) {
  const d = Number(n.duration?.tick ?? n.dauer ?? 240) || 240;
  const g = Math.sqrt(Math.min(d, 3840) / 240) * (0.5 + (n.velocity ?? 100) / 254);
  alle[klasse(n.pitch)] += g;
  if (n.pitch < 48) bass[klasse(n.pitch)] += g;
}
function normiert({ alle, bass }) {
  const norm = (a) => { const s = a.reduce((x, y) => x + y, 0); return s > 0 ? a.map((x) => x / s) : a; };
  return { alle: norm(alle), bass: norm(bass) };
}

/** Gewicht je Tonklasse aus Noten `{ pitch, duration|dauer, velocity }`; tiefe Töne zählen für den Grundton extra. */
export function tonGewichte(noten) {
  const summe = leereGewichte();
  for (const n of noten ?? []) waege(n, summe);
  return normiert(summe);
}

/** Die wahrscheinlichsten Tonarten, beste zuerst: `[{ grundton, leiter, guete 0..1 }]`; ohne Noten leer. Was in der Leiter liegt,
 * spricht dafür, was daneben liegt, doppelt dagegen; unter gleichen Leitern entscheiden Grundton und Quinte, zuerst im Bass. */
export const tonartVorschlaege = (noten, hoechstens = 3) => ausGewichten(tonGewichte(noten), hoechstens);
function ausGewichten({ alle, bass }, hoechstens) {
  if (!alle.some((x) => x > 0)) return [];
  const hang = { moll: 0.03, dur: 0.015, phrygisch: 0.01, dorisch: 0.005, harmonischmoll: 0, phrygischdominant: 0 };
  const liste = [];
  for (const l of LEITERN) for (let g = 0; g < 12; g++) {
    const drin = l.stufen.reduce((s, h) => s + alle[(g + h) % 12], 0);
    const terz = alle[(g + l.stufen[2]) % 12], quinte = alle[(g + 7) % 12];
    // Eine Leiter, deren kennzeichnende Töne gar nicht vorkommen, behauptet zu viel.
    const leer = l.stufen.filter((h) => alle[(g + h) % 12] === 0).length;
    const punkte = drin - 2 * (1 - drin) + 0.55 * alle[g] + 0.45 * bass[g] + 0.12 * quinte + 0.18 * terz - 0.012 * leer + hang[l.id];
    liste.push({ grundton: g, leiter: l.id, punkte, guete: Math.max(0, Math.min(1, drin)) });
  }
  return liste.sort((a, b) => b.punkte - a.punkte).slice(0, hoechstens).map(({ grundton, leiter, guete }) => ({ grundton, leiter, guete }));
}

// ── Was das Stück selbst sagt ─────────────────────────────────────────────────────────────────────────────────────────

/**
 * Gewichte je Notenliste und Spur. Eine Liste wird nie verändert, nur ersetzt: Wer eine Note setzt, zahlt nur für ihr Muster.
 * Sind alle Listen dieselben, bleibt auch die Antwort dasselbe Objekt.
 */
const jeListe = new WeakMap(), jeProjekt = new WeakMap();
let zuletzt = null;
function listenGewichte(noten) {
  let g = jeListe.get(noten);
  if (g) return g;
  jeListe.set(noten, g = new Map());
  for (const n of noten) {
    let s = g.get(n.trackId);
    if (!s) g.set(n.trackId, s = leereGewichte());
    if (n.silbe > 0) s.worte = true;
    waege(n, s);
  }
  return g;
}

/**
 * Die Tonart des Stücks aus den Noten aller Muster, ohne Schlagspuren. Rolle und Ideen lesen diese eine Antwort: `{ vorschlaege:
 * [beste, zweitbeste], gewichte: [12 Werte], sicher }`. `sicher` heißt, es klingen mindestens drei verschiedene Töne.
 */
export function stueckTonart(projekt) {
  if (!projekt) return { vorschlaege: [], gewichte: new Array(12).fill(0), sicher: false };
  const da = jeProjekt.get(projekt);
  if (da) return da;
  const quellen = new Map((projekt.tracks ?? []).map((t) => [t.id, tonquelle(t)]).filter(([, q]) => q !== 'nie')), marke = [...quellen].join(), listen = (projekt.patterns ?? []).map((m) => m.notes ?? []);
  let antwort = zuletzt && zuletzt.marke === marke && zuletzt.listen.length === listen.length && zuletzt.listen.every((l, i) => l === listen[i]) ? zuletzt.antwort : null;
  if (!antwort) {
    const summe = leereGewichte();
    for (const liste of listen) for (const [spur, g] of listenGewichte(liste)) {
      const q = quellen.get(spur);
      if (q === 'immer' || (q === 'worte' && g.worte)) for (let k = 0; k < 12; k++) { summe.alle[k] += g.alle[k]; summe.bass[k] += g.bass[k]; }
    }
    const g = normiert(summe);
    antwort = Object.freeze({ vorschlaege: ausGewichten(g, 2), gewichte: g.alle, sicher: g.alle.filter((x) => x > 0).length >= 3 });
    zuletzt = { marke, listen, antwort };
  }
  jeProjekt.set(projekt, antwort);
  return antwort;
}

/** Die geltende Tonart des Stücks: die gewählte, sonst die aus den Noten erkannte, sonst null. */
export const geltendeTonart = (projekt) => tonartVon(projekt) ?? tonartPruefen(stueckTonart(projekt).vorschlaege[0]);

/** Ab jetzt nennt die Oberfläche Töne so, wie dieses Stück sie schreibt (As in f-Moll, Gis in E-Dur). Gespeichert bleiben Zahlen. */
export function schreibeWieStueck(projekt) { schreibt = geltendeTonart(projekt); return schreibt; }

// ── Die gemeinsame Wahl ───────────────────────────────────────────────────────────────────────────────────────────────

/** Eben gewählt, noch nicht in der Datei: `{ projekt: Kennung, tonart }`. */
let gewaehlt = null;
const hoerer = new Set();

/** Die Tonart, die für dieses Projekt gilt: die eben gewählte, sonst die gesicherte, sonst null. */
export function tonartVon(projekt) {
  if (gewaehlt && gewaehlt.projekt === (projekt?.id ?? null)) return gewaehlt.tonart;
  return tonartPruefen(projekt?.extensions?.tonart);
}

/** Wählt eine Tonart; alle Werkzeuge hören es sofort. Sichern übernimmt der Aufrufer mit `tonartEintragen`. */
export function tonartWaehlen(projekt, tonart) {
  const t = tonartPruefen(tonart);
  if (!t) return false;
  gewaehlt = { projekt: projekt?.id ?? null, tonart: t };
  schreibt = t;
  for (const h of [...hoerer]) { try { h(t); } catch { /* Ein Zuhörer hält die anderen nicht auf. */ } }
  return true;
}

/** Der Eintrag ins Projekt (verändert die übergebene Kopie). */
export function tonartEintragen(projekt, tonart) {
  projekt.extensions ??= {};
  projekt.extensions.tonart = tonartPruefen(tonart);
  return projekt;
}

export function tonartBeobachten(h) { hoerer.add(h); return () => hoerer.delete(h); }

// ── Welche Spur Töne spielt ───────────────────────────────────────────────────────────────────────────────────────────

const GERAEUSCH = /^(kick|snare|hihat|hat|clap|drum|vco|kickrumble|roomclap|threerim|table|fx|noise|rausch|riser|impact)/i;
/** Klang der Spur ist ein Schlag oder Geräusch: Tonhöhen sagen dort nichts über die Tonart. Das Schlagwerk spielt aus derselben
 * Klangbankstimme wie Chor und Streicher (Bank 6, `familieVon` in `seq-fahrt-modell.js`), ist aber keine Tonspur. */
export function istSchlagspur(spur) {
  const i = spur?.content?.instrument;
  if (!i) return true;
  if (i.name === 'bankpoly' && Math.round(i.parameters?.['sample.bank'] ?? 0) === 6) return true;
  return GERAEUSCH.test(i.name ?? '') && !i.sampleSourceId ? true : i.noteMode === 'oneShot' && !!i.sampleSourceId;
}
/**
 * Wann die Noten einer Spur Töne sind: `'immer'`, `'nie'` oder `'worte'`, nämlich wo sie eine Silbe nennen. Schnipsel liegen einer je Taste,
 * dort ist die Tonhöhe eine Nummer; eine Note mit Silbe singt ihre Höhe. In „Ton“ (1) spielen alle Tasten Töne, in der Schleife (2) keine.
 */
function tonquelle(spur) {
  const i = spur?.content?.instrument;
  if (istSchlagspur(spur)) return 'nie';
  return i.name !== 'slicepoly' ? 'immer' : ['worte', 'immer'][Math.round(i.parameters?.['slice.mode'] ?? 0)] ?? 'nie';
}
/** Sagen die Noten dieser Spur etwas über die Tonart? `noten`: die Liste, um die es geht. */
export function traegtTonart(spur, noten = []) {
  const q = tonquelle(spur);
  return q === 'immer' || (q === 'worte' && noten.some((n) => n.silbe > 0 && n.trackId === spur.id));
}
/** Spielt die Spur nur einen Ton zugleich? Dann keine Akkorde. */
export function istEinstimmig(spur) {
  const i = spur?.content?.instrument;
  return !i || /^mono|legato|glide/i.test(i.voiceMode ?? '') || i.voiceLimit === 1;
}
