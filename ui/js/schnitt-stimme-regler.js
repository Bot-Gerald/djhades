// „Aglaope“: die Regler, Leitern und Miniaturen des Stimmfensters. Rechnet ohne Browser.
import { SINGLEITERN } from './singleiter.js';
import { tonName as klassenName, tonhoeheName } from './tonart.js';

const p = (id, name, einheit, min, max, vorgabe, fein, rest = {}) => Object.freeze({
  id, name, einheit, min, max, vorgabe, kurve: 'lin', fein, mitte: null, stufen: null, ...rest,
});

/** Jeder Drehregler des Fensters: Feld der Engine → Parameter. `faktor` rechnet Anzeige → Engine (Prozent → 0…1). */
export const REGLER = Object.freeze({
  tonfang: p('tonfang', 'Tonfang', '%', 0, 100, 0, 1, { faktor: 0.01, satz: '0 lässt die Melodie frei, 30 zieht sanft nach, 100 setzt jeden Ton sofort auf die Leiter' }),
  vibrato: p('vibrato', 'Vibrato', '%', 0, 200, 100, 1, { faktor: 0.01, mitte: 100, satz: 'Wie viel vom Vibrato der Aufnahme bleibt' }),
  zittern: p('zittern', 'Zittern', 'ct', 0, 100, 0, 1, { satz: 'Eigenes, gleichmäßiges Vibrato in Cent' }),
  tonhoehe: p('tonhoehe', 'Tonhöhe', 'HT', -24, 24, 0, 0.5, { mitte: 0, satz: 'Die ganze Melodie höher oder tiefer; die Länge bleibt' }),
  kehle: p('kehle', 'Kehle', 'HT', -12, 12, 0, 0.5, { mitte: 0, satz: 'Die Größe der Kehle: rechts klein und hell, links groß und dunkel' }),
  dopplung: p('dopplung', 'Dopplung', '%', 0, 100, 0, 1, { faktor: 0.01, satz: 'Dieselbe Zeile noch zweimal, leicht verschoben, links und rechts' }),
  breite: p('breite', 'Breite', '%', 0, 100, 80, 1, { faktor: 0.01, satz: 'Wie weit die Harmonien im Raum stehen' }),
  artAnteil: p('artAnteil', 'Anteil', '%', 0, 100, 100, 1, { faktor: 0.01, satz: 'Wie viel Kunststimme statt Gesang' }),
  rauheit: p('rauheit', 'Rauheit', '%', 0, 100, 0, 1, { faktor: 0.01, satz: 'Knurren aus der Kehle' }),
  waerme: p('waerme', 'Sättigung', '%', 0, 100, 0, 1, { faktor: 0.01, satz: 'Weiche Verzerrung, macht dicht' }),
  hoehen: p('hoehen', 'Glanz', '%', -100, 100, 0, 1, { faktor: 0.01, mitte: 0, satz: 'Höhen anheben oder abdunkeln' }),
  atemDb: p('atemDb', 'Atem', 'dB', -36, 9, 0, 0.5, { mitte: 0, satz: '„S“, „T“ und Luft lauter oder leiser' }),
  zischbremse: p('zischbremse', 'Zischen', '%', 0, 100, 0, 1, { faktor: 0.01, satz: 'Nimmt scharfe „S“ zurück, nur solange sie da sind' }),
  schnipselTor: p('schnipselTor', 'Länge', '%', 10, 100, 90, 1, { faktor: 0.01, satz: 'Wie lange jeder Schnipsel offen ist' }),
  schnipselTreppe: p('schnipselTreppe', 'Treppe', 'HT', -12, 12, 0, 0.5, { mitte: 0, satz: 'Eine volle Viertel wiederholter Schnipsel steigt oder fällt um so viel' }),
  sog: p('sog', 'Sog', '%', 0, 100, 0, 1, { faktor: 0.01, satz: 'Rückwärtiger Hall zieht jeden neuen Einsatz heran; davor braucht die Stimme eine Pause' }),
  sogTakte: p('sogTakte', 'Zug\u2060', 'Takte', 0.25, 4, 1, 0.25, { kurve: 'log', satz: 'So viele Takte lang schwillt der Sog an' }),
  doppler: p('doppler', 'Vorbeiflug', '%', 0, 100, 0, 1, { faktor: 0.01, satz: 'Die Stimme fliegt am Ohr vorbei: erst höher, dann tiefer' }),
  dopplerTakte: p('dopplerTakte', 'Runde', 'Takte', 0.25, 16, 2, 0.25, { kurve: 'log', satz: 'Takte je Hin- und Rückflug' }),
  mischung: p('mischung', 'Mischung', '%', 0, 100, 100, 1, { faktor: 0.01, satz: '0 ist das Original, 100 nur die geformte Stimme' }),
  pegelDb: p('pegelDb', 'Pegel', 'dB', -24, 12, 0, 0.5, { mitte: 0, satz: 'Über oder unter der Lautheit des Originals' }),
});

/** Engine-Wert → Anzeige des Reglers und zurück. */
export const zeigeWert = (id, w) => Number(w) / (REGLER[id].faktor ?? 1);
export const engineWert = (id, w) => {
  const x = Number(w) * (REGLER[id].faktor ?? 1);
  return Math.round(x * 1e6) / 1e6;
};

/** Skala des Kerns → Tonart der Schreibweise (`tonart.js`): Dort stehen die Namen der Töne, hier keine zweite Liste. */
const LEITER_ZU = Object.freeze({ harmonisch: 'harmonischmoll', pentatonik: 'moll', chromatisch: 'moll' });
const tonartZu = (grund, skala) => (Number.isInteger(grund) ? { grundton: grund, leiter: LEITER_ZU[skala] ?? skala ?? 'moll' } : null);
/** Ein Grundton, geschrieben wie in seiner Skala üblich: Es in Moll, Cis in Moll, Des in Dur. */
export const grundName = (grund, skala = 'moll') => klassenName(grund, tonartZu(grund, skala));

/** Kennung, Name und Töne; der Platz ist die Nummer der Leiter im Kern. */
export const SKALEN = Object.freeze([
  ['moll', 'Moll'], ['dur', 'Dur'], ['harmonisch', 'Harmonisch Moll'], ['phrygisch', 'Phrygisch'], ['dorisch', 'Dorisch'], ['pentatonik', 'Pentatonik'], ['chromatisch', 'Alle Töne'],
].map(([kennung, name], i) => [kennung, name, SINGLEITERN[i]]));

export const leiterVon = (skala) => (SKALEN.find((s) => s[0] === skala) ?? SKALEN[0])[2];

/** Die Harmonien der Auswahl: Leiterschritte → Name. */
export const STUFEN = Object.freeze([
  [0, 'aus'], [2, 'Terz ↑'], [3, 'Quarte ↑'], [4, 'Quinte ↑'], [5, 'Sexte ↑'], [7, 'Oktave ↑'], [9, 'Dezime ↑'],
  [-2, 'Terz ↓'], [-3, 'Quarte ↓'], [-4, 'Quinte ↓'], [-5, 'Sexte ↓'], [-7, 'Oktave ↓'], [-14, '2 Oktaven ↓'],
]);

/** Tonname mit Oktave (MIDI 60 = C4), geschrieben wie in dieser Skala; ohne Grundton neutral. */
export const tonName = (n, grund = null, skala = 'moll') => tonhoeheName(n, tonartZu(grund, skala));

export const RASTER = Object.freeze([[8, 'Achtel'], [12, 'Achteltriolen'], [16, 'Sechzehntel'], [24, 'Sechzehnteltriolen'], [32, 'Zweiunddreißigstel'], [48, '32tel-Triolen'], [64, 'Vierundsechzigstel']]);
export const ARTEN = Object.freeze([['gesang', 'Aus', 'stimme'], ['vocoder', 'Vocoder', 'stimmvocoder'], ['fluestern', 'Flüstern', 'stimmhauch'], ['roboter', 'Automat', 'stimmautomat']]);
export const FARBEN = Object.freeze([['klar', 'Klar'], ['telefon', 'Telefon'], ['trichter', 'Trichter'], ['funk', 'Funk']]);
export const TRAEGER = Object.freeze([['melodie', 'Melodie'], ['akkord', 'Akkord'], ['akkordfolge', 'Akkordfolge']]);

/** Vorgaben plus das, was ein Preset nennt. Tonart, Tempo, Taktlage und gezogene Töne bleiben die des Clips. */
export function presetWahl(vorgaben, preset, bisher = null) {
  const w = structuredClone(vorgaben);
  for (const [k, v] of Object.entries(preset?.werte ?? {})) w[k] = structuredClone(v);
  if (bisher) { w.grundton = bisher.grundton; w.skala = bisher.skala; if (bisher.zuege?.length) w.zuege = bisher.zuege; }
  return w;
}

/** Ob zwei Wahlen klanglich gleich sind (ohne das, was dem Clip gehört). */
export function gleicheWahl(a, b) {
  const kern = (w) => JSON.stringify(Object.keys(w).filter((k) => !['bpm', 'takt', 'grundton', 'skala', 'zuege'].includes(k)).sort().map((k) => [k, w[k]]));
  return kern(a) === kern(b);
}

/**
 * Das Bild einer Einstellung für die Kachel, 56 × 20: eine gesungene Zeile, geformt wie die Einstellung es tut —
 * Tonfang macht aus Bögen Stufen, Harmonien legen Linien daneben, Schnipsel hacken, Rauheit zackt, Vorbeiflug schwillt.
 * Gibt Pfade `{ d, breite, deckt, strichel }` zurück.
 */
export function miniatur(w) {
  const B = 56, H = 20, N = 57;
  const fang = w.tonfang ?? 0, starr = w.art === 'roboter', rau = w.rauheit ?? 0, flug = w.doppler ?? 0;
  const sog = (w.sog ?? 0) > 0;
  const stimmen = [{ v: 0, deckt: 1 }];
  for (const h of w.harmonien ?? []) if (h?.stufen) stimmen.push({ v: h.stufen, deckt: 0.55 });
  if ((w.dopplung ?? 0) > 0.2) stimmen.push({ v: 0.7, deckt: 0.35 }, { v: -0.7, deckt: 0.35 });
  if (w.art === 'vocoder' && w.traeger !== 'melodie') stimmen.push({ v: 2.2, deckt: 0.8 }, { v: 4.4, deckt: 0.8 });
  const lage = (w.tonhoehe ?? 0) * 0.28;
  const spanne = Math.max(7, ...stimmen.map((s) => Math.abs(s.v) + 3));
  const teile = [];
  for (const s of stimmen) {
    let d = '', auf = true;
    for (let i = 0; i < N; i++) {
      const x = i / (N - 1), schritt = Math.floor(x * 15.999);
      if (sog && x < 0.52) continue;
      const hackt = w.schnipsel?.[schritt] === true;
      const q = hackt ? Math.floor(x * 16) / 16 + ((x * 16) % 1) / 40 : x;
      let y = 2.6 * Math.sin(q * 6.6 + 0.4) + 1.1 * Math.sin(q * 15) * (1 - fang);
      if (starr || (w.art === 'vocoder' && w.traeger !== 'melodie')) y = 0;
      else if (fang > 0.65) y = Math.round(y / 1.3) * 1.3;
      if (rau > 0) y += (i % 2 ? 1 : -1) * rau * 1.2;
      if (flug > 0) y += (0.5 - x) * 5 * flug;
      const zeile = H / 2 - ((y + s.v + lage) / (spanne + Math.abs(lage))) * (H / 2 - 1.5);
      if (hackt && (x * 16) % 1 > 0.62) { auf = true; continue; }
      d += `${auf ? 'M' : 'L'}${(x * B).toFixed(1)} ${zeile.toFixed(1)}`;
      auf = false;
    }
    teile.push({ d, breite: s.deckt === 1 ? 1.7 + Math.max(0, -(w.kehle ?? 0)) * 0.22 : 1.1, deckt: s.deckt, strichel: w.art === 'fluestern' ? '1.2 2.4' : '' });
  }
  // Farbe und Sog stehen neben der Zeile: das schmale Band, der Trichter, das Rauschen, der anschwellende Keil.
  const dazu = (d, deckt, strichel = '') => teile.push({ d, breite: 1, deckt, strichel });
  if (w.farbe === 'telefon') dazu('M2 3.5H54M2 16.5H54', 0.7);
  if (w.farbe === 'trichter') dazu('M2 8L54 1.5M2 12L54 18.5M54 1.5V18.5', 0.7);
  if (w.farbe === 'funk') dazu(Array.from({ length: 27 }, (_, i) => `M${2 + i * 2} ${(10 - 3 - ((i * 7) % 5)).toFixed(1)}V${(10 + 3 + ((i * 11) % 5)).toFixed(1)}`).join(''), 0.45);
  if ((w.sog ?? 0) > 0) for (let i = 0; i < 9; i++) dazu(`M${2 + i * 3} ${(10 - 0.9 * (i + 0.5)).toFixed(1)}V${(10 + 0.9 * (i + 0.5)).toFixed(1)}`, 0.25 + i * 0.07);
  return teile;
}
