// Der Inspektor der Schnittseite — die reine Rechnung.
//
// Keine Zeile DOM, kein Modellzugriff.

import { SCHLAEGE_JE_TAKT, RASTER_FEIN } from './schnitt-modell.js';

/** Sechzehntel je Takt — die feinste Stufe, die das Modell exakt speichert. */
const JE_TAKT = RASTER_FEIN;
/** Sechzehntel je Schlag. */
const JE_SCHLAG = JE_TAKT / SCHLAEGE_JE_TAKT;
/** Luft gegen 1,9999999 statt 2: dieselbe Grösse, mit der `stelleKurz` und `kopfAnzeige` rechnen. */
const LUFT = 1e-6;

/**
 * Welche Ansicht der Inspektor zeigt — eine Frage, eine Antwort.
 *
 * Clips gehen vor der Spur: Wer einen Clip gewählt hat, will ihn sehen, auch wenn die Spur noch angeklickt ist (die
 * Fläche leert die eine Wahl, wenn die andere beginnt — das hier ist der Rückhalt, falls beides je zugleich da ist).
 * Ohne beides gilt das Projekt.
 *
 * @param {{clipIds?: string[], spur?: number|null}} z
 * @returns {'projekt'|'clip'|'clips'|'spur'|'zeitbereich'}
 */
export function ansichtArt(z) {
  if (Number.isFinite(z?.bereich?.von) && Number.isFinite(z?.bereich?.bis) && z.bereich.bis > z.bereich.von) return 'zeitbereich';
  const n = Array.isArray(z?.clipIds) ? z.clipIds.length : 0;
  if (n === 1) return 'clip';
  if (n > 1) return 'clips';
  if (Number.isInteger(z?.spur) && z.spur >= 0) return 'spur';
  return 'projekt';
}

/**
 * Die Überschrift der Ansicht — ein bis zwei Wörter.
 *
 * @param {'projekt'|'clip'|'clips'|'spur'|'zeitbereich'} art
 * @param {{n?: number, spur?: number}} [daten]
 */
export function ansichtTitel(art, daten = {}) {
  if (art === 'zeitbereich') return 'Zeitbereich';
  if (art === 'clip') return 'Clip';
  if (art === 'clips') return `${daten.n ?? 0} Clips`;
  if (art === 'spur') return `Spur ${(daten.spur ?? 0) + 1}`;
  return 'Projekt';
}

/**
 * Zerlegt eine Stelle in Sechzehntel — ganz und als Hundertstel eines Sechzehntels.
 *
 * Der Bruchteil ist die Genauigkeit der freien Stelle: Alt beim Ziehen setzt einen Clip zwischen zwei Rasterlinien
 * (2,3 Takte sind 36,8 Sechzehntel), und das Feld soll es sagen, statt auf 3.2.1 zu runden.
 */
function zerlege(takte) {
  const s = Math.max(0, Number(takte) || 0) * JE_TAKT;
  let ganz = Math.floor(s + LUFT);
  let rest = s - ganz;
  if (rest < 1e-4) rest = 0;
  let hundertstel = Math.round(rest * 100);
  // Aus 0,996 wird ein volles Sechzehntel mehr, nicht „,100“.
  if (hundertstel >= 100) { ganz += 1; hundertstel = 0; }
  return { ganz, hundertstel };
}

/** Der Bruchteil als Anhang „,25“ — ohne Null am Ende, leer, wenn keiner da ist. */
function bruch(hundertstel) {
  if (!hundertstel) return '';
  return `,${String(hundertstel).padStart(2, '0').replace(/0$/, '')}`;
}

/**
 * Eine Stelle auf der Fläche, wie das Lineal sie zählt: `Takt.Schlag.Sechzehntel`, alles ab 1.
 * Takt 0 heisst „1.1.1“; liegt sie zwischen zwei Sechzehnteln, steht der Bruchteil hinten dran („3.2.1,8“).
 *
 * @param {number} takt 0-basiert, wie im Modell.
 * @returns {string}
 */
export function positionText(takt) {
  const { ganz, hundertstel } = zerlege(takt);
  const takte = Math.floor(ganz / JE_TAKT);
  const imTakt = ganz % JE_TAKT;
  return `${takte + 1}.${Math.floor(imTakt / JE_SCHLAG) + 1}.${(imTakt % JE_SCHLAG) + 1}${bruch(hundertstel)}`;
}

/**
 * Eine Länge als `Takte.Schläge.Sechzehntel` — gezählt ab 0, wie jede Dauer: „3.0.0“ sind drei Takte, „0.2.0“ zwei
 * Schläge. Der Anfang eines Clips zählt ab 1 (er ist ein Ort), seine Länge ab 0 (sie ist ein Weg).
 *
 * @param {number} takte
 * @returns {string}
 */
export function laengeText(takte) {
  const { ganz, hundertstel } = zerlege(takte);
  const imTakt = ganz % JE_TAKT;
  return `${Math.floor(ganz / JE_TAKT)}.${Math.floor(imTakt / JE_SCHLAG)}.${imTakt % JE_SCHLAG}${bruch(hundertstel)}`;
}

/**
 * Teilt einen getippten Text in seine Zahlen: bis zu drei Teile am Punkt, jeder mit einem Komma als Dezimalzeichen.
 * `null`, wenn etwas anderes als Ziffern, Punkt und Komma dasteht.
 */
function zerteile(text) {
  const w = String(text ?? '').trim().replace(/\s+/g, '');
  if (!/^\d+(,\d+)?(\.\d+(,\d+)?){0,2}$/.test(w)) return null;
  return w.split('.').map((teil) => Number(teil.replace(',', '.')));
}

const rund6 = (x) => Math.round(x * 1e6) / 1e6;

/**
 * Liest eine getippte Stelle — das Gegenstück zu {@link positionText}.
 *
 * `5` heisst Takt 5, `5.2` den zweiten Schlag, `5.2.3` das dritte Sechzehntel darin; ein Komma macht einen Teil
 * gebrochen (`5,5` ist die Mitte von Takt 5). Ein Schlag oder Sechzehntel ab 5 ist keiner — der Takt hat vier —, und
 * eine Stelle vor Takt 1 gibt es nicht: `null`, damit das Feld es sagt statt zu raten.
 *
 * @param {string} text
 * @returns {number|null} die Stelle in Takten, 0-basiert.
 */
export function positionLesen(text) {
  const teile = zerteile(text);
  if (!teile) return null;
  const [takt, schlag = 1, sechzehntel = 1] = teile;
  if (!(takt >= 1)) return null;
  if (!(schlag >= 1 && schlag < SCHLAEGE_JE_TAKT + 1)) return null;
  if (!(sechzehntel >= 1 && sechzehntel < JE_SCHLAG + 1)) return null;
  return rund6(((takt - 1) * JE_TAKT + (schlag - 1) * JE_SCHLAG + (sechzehntel - 1)) / JE_TAKT);
}

/**
 * Liest eine getippte Länge — das Gegenstück zu {@link laengeText}, ab 0 gezählt: `2` sind zwei Takte, `0.2` zwei
 * Schläge, `1,5` anderthalb Takte. Null und weniger ist keine Länge: `null`.
 *
 * @param {string} text
 * @returns {number|null} die Länge in Takten.
 */
export function laengeLesen(text) {
  const teile = zerteile(text);
  if (!teile) return null;
  const [takte, schlaege = 0, sechzehntel = 0] = teile;
  const summe = takte * JE_TAKT + schlaege * JE_SCHLAG + sechzehntel;
  if (!(summe > 0)) return null;
  return rund6(summe / JE_TAKT);
}

/**
 * Wie weit ein Pfeildruck in einem Zahlenfeld geht, in Takten: ein Schlag; mit Umschalt ein Takt, mit Strg ein
 * Sechzehntel. Dieselben drei Stufen wie das Lineal und das Raster — wer dort zählt, zählt hier genauso.
 *
 * @param {{shiftKey?: boolean, ctrlKey?: boolean}} e
 * @returns {number}
 */
export function pfeilSchritt(e) {
  if (e?.ctrlKey) return 1 / JE_TAKT;
  if (e?.shiftKey) return 1;
  return 1 / SCHLAEGE_JE_TAKT;
}

/**
 * Sekunden als `m:ss` — für die Länge des Projekts. Eine halbe Sekunde zählt nach oben, der Rest bleibt ganz.
 *
 * @param {number} sekunden
 * @returns {string}
 */
export function uhrText(sekunden) {
  const s = Math.max(0, Math.round(Number(sekunden) || 0));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
}

/**
 * Der Wert, den alle gleich haben — oder `null`, wenn sie sich unterscheiden. Für die Felder der Mehrfachauswahl: Ein Feld
 * zeigt eine Zahl nur dann, wenn sie für jeden gewählten Clip stimmt („gemischt“ lügt nicht).
 *
 * @param {number[]} werte
 * @param {number} [luft]
 * @returns {number|null}
 */
export function gemeinsamerWert(werte, luft = 1e-9) {
  if (!Array.isArray(werte) || !werte.length) return null;
  const erster = werte[0];
  return werte.every((w) => Math.abs(w - erster) <= luft) ? erster : null;
}

/**
 * Die Spanne einer Mehrfachauswahl. Die Lücken dazwischen zählen mit — die Spanne ist der Bereich, den die Auswahl auf der
 * Zeitachse belegt, nicht die Summe der Cliplängen. Leer ergibt `null`.
 *
 * @param {{startTakt: number, laengeTakte: number, spur: number}[]} clips
 * @returns {{von: number, bis: number, takte: number, spuren: number}|null}
 */
export function auswahlSpanne(clips) {
  if (!Array.isArray(clips) || !clips.length) return null;
  let von = Infinity;
  let bis = -Infinity;
  const spuren = new Set();
  for (const c of clips) {
    von = Math.min(von, c.startTakt);
    bis = Math.max(bis, c.startTakt + c.laengeTakte);
    spuren.add(c.spur);
  }
  return { von, bis, takte: bis - von, spuren: spuren.size };
}

/**
 * Der gemeinsame Pegel einer Mehrfachauswahl, relativ: Alle gehen denselben Weg, die Abstände bleiben.
 *
 * Darum endet der Weg dort, wo der erste Clip an der Skala anschlägt — ein Weg von +10 dB auf Clips bei 0 und −20 dB wird
 * zu +6 dB für beide (0 → +6, −20 → −14), nicht zu „+6 und −10“: Das zweite hätte den Abstand von 20 auf 16 dB gekürzt,
 * und der Rückweg um −10 dB hätte ihn nicht wiederhergestellt.
 *
 * @param {number[]} dbs die Pegel der gewählten Clips (Reglerstellung des Modells)
 * @param {number} weg der gewünschte Weg in dB
 * @param {number} min der untere Anschlag der Skala
 * @param {number} max der obere Anschlag der Skala
 * @returns {{weg: number, dbs: number[]}} der Weg, der geht, und die Pegel danach — in derselben Reihenfolge
 */
export function pegelGemeinsam(dbs, weg, min, max) {
  const liste = Array.isArray(dbs) ? dbs.filter((d) => Number.isFinite(d)) : [];
  if (!liste.length || !Number.isFinite(weg)) return { weg: 0, dbs: liste };
  const hoch = max - Math.max(...liste);
  const runter = min - Math.min(...liste);
  // Ein Clip, der schon ausserhalb der Skala steht, lässt in dieser Richtung keinen Weg — nie einen in die Gegenrichtung.
  const geht = weg >= 0 ? Math.max(0, Math.min(weg, hoch)) : Math.min(0, Math.max(weg, runter));
  const rund = Math.round(geht * 10) / 10;
  return { weg: rund, dbs: liste.map((d) => Math.round((d + rund) * 10) / 10) };
}

// ── Die Quelle eines Clips: Tempo und Tonart
//
// Das Quelltempo ist, was die Bibliothek über die Datei weiss (gemessen oder von Hand gesetzt), und wo sie nichts weiss,
// das Raster, das der Clip selbst mitbringt.

/** Ab wie vielen BPM Unterschied zwei Tempi „verschieden“ sind: Die Bibliothek rundet auf eine Stelle, das Raster auf sechs. */
export const QUELLE_LUFT_BPM = 0.2;
/** Ab wie vielen BPM Abstand zum Projekttempo ein Hinweis nötig wird (darunter ist es dasselbe Tempo). */
const PROJEKT_LUFT_BPM = 0.05;

/** Eine Tempozahl wie in der Bibliothek: eine Stelle, deutsches Komma. */
export function bpmText(bpm) {
  return (Math.round(bpm * 10) / 10).toFixed(1).replace('.', ',');
}

/** Ist das eine Camelot-Lage (`1A` … `12B`)? Dieselbe Form, die die Engine annimmt (`ist_camelot`). */
export function istCamelot(text) {
  return typeof text === 'string' && /^(?:[1-9]|1[0-2])[AB]$/.test(text.trim().toUpperCase());
}

/**
 * Die Camelot-Lage nach einer Verschiebung um Halbtöne. Ein Halbton hinauf ist sieben Schritte im Rad (Quintenzirkel: ein
 * Halbton = 7 Quinten, 7 · 7 = 49 ≡ 1 mod 12): 8A (a-Moll) plus ein Halbton ist 3A (b-Moll). Der Buchstabe bleibt.
 *
 * @param {string} camelot
 * @param {number} halbtoene ganze Halbtöne, auch negativ
 * @returns {string|null} `null`, wenn die Eingabe keine Camelot-Lage ist
 */
export function camelotVersetzt(camelot, halbtoene) {
  if (!istCamelot(camelot)) return null;
  const t = camelot.trim().toUpperCase();
  const zahl = Number(t.slice(0, -1));
  const n = Math.round(Number(halbtoene) || 0);
  const neu = ((((zahl - 1) + 7 * n) % 12) + 12) % 12 + 1;
  return `${neu}${t.slice(-1)}`;
}

/** Eine Camelot-Lage als Grundton und Leiter: 8A ist a-Moll, 8B ist C-Dur, ein Schritt im Rad ist eine Quinte. */
export function camelotTonart(camelot) {
  if (!istCamelot(camelot)) return null;
  const t = camelot.trim().toUpperCase(), moll = t.endsWith('A');
  return { grundton: ((((moll ? 9 : 0) + 7 * (Number(t.slice(0, -1)) - 8)) % 12) + 12) % 12, skala: moll ? 'moll' : 'dur' };
}

/** So viele Dateien entscheiden über die Tonart des Stücks: das Fundament, nicht die Einwürfe. Jede kostet eine Frage an die Bibliothek. */
const TONART_DATEIEN = 4;

/**
 * Die Tonart des Stücks: die, die in den übrigen Clips am längsten klingt, mit ihrer Verschiebung. `null`, solange die Bibliothek
 * keine kennt.
 *
 * @param {object[]} clips
 * @param {(pfad: string) => {eintrag: object|null}} quelle was die Bibliothek über eine Datei weiß
 * @param {string|null} ausser der Clip, der gerade geformt wird
 * @returns {{grundton: number, skala: string}|null}
 */
export function stueckTonart(clips, quelle, ausser = null) {
  const takte = (liste) => liste.reduce((s, c) => s + (Number(c.laengeTakte) || 0), 0);
  const dateien = new Map();
  for (const c of clips) {
    if (c.pfad && c.id !== ausser && c.stumm !== true) dateien.set(c.pfad, [...(dateien.get(c.pfad) ?? []), c]);
  }
  const lagen = new Map();
  for (const [pfad, liste] of [...dateien].sort((a, b) => takte(b[1]) - takte(a[1])).slice(0, TONART_DATEIEN)) {
    const camelot = quelle(pfad)?.eintrag?.camelot;
    for (const c of liste) {
      const lage = camelotVersetzt(camelot, c.tonhoeheHalbtoene);
      if (lage) lagen.set(lage, (lagen.get(lage) ?? 0) + takte([c]));
    }
  }
  const [laengste] = [...lagen].sort((a, b) => b[1] - a[1]);
  return laengste ? camelotTonart(laengste[0]) : null;
}

/** Die Tonart, in der eine Stimme singt: von Hand gewählt, sonst die des Stücks, sonst die aus der gesungenen Zeile. */
export function stimmTonart({ wahl, stueck, erkannt }) {
  const frei = stueck ?? erkannt ?? null;
  return Number.isInteger(wahl.grundton) ? { grundton: wahl.grundton, skala: wahl.skala ?? frei?.skala ?? 'moll' } : frei;
}

/**
 * Womit das Stimmfenster einen Clip beginnt. Ein Stück ohne Namen hat kein Gedächtnis, dort wandert die Wahl im offenen Fenster
 * mit.
 */
export function stimmTonartVorgabe({ wahl, geformt, projekt, gemerkt }) {
  const bleibt = !projekt || (geformt && Number.isInteger(wahl.grundton));
  const t = bleibt ? wahl : gemerkt[projekt];
  return { grundton: t?.grundton ?? null, skala: t?.skala ?? null };
}

/** Das Gedächtnis nach einer Wahl von Hand; „Auto“ (kein Grundton) nimmt den Eintrag heraus. Die letzten achtzig Stücke bleiben. */
export function stimmTonartMerken(gemerkt, projekt, { grundton, skala }) {
  const rest = Object.entries(gemerkt).filter(([name]) => name !== projekt);
  if (Number.isInteger(grundton)) rest.push([projekt, { grundton, skala }]);
  return Object.fromEntries(rest.slice(-80));
}

/** Prozent mit Vorzeichen und deutschem Komma: „+6,7 %“, „−6,3 %“. */
function prozentText(p) {
  const r = Math.round(p * 10) / 10;
  return `${r > 0 ? '+' : (r < 0 ? '−' : '±')}${Math.abs(r).toFixed(1).replace('.', ',')} %`;
}

/**
 * Was der Inspektor über Tempo und Tonart der Quelle eines Clips sagt — Wörter, keine Fläche.
 *
 * @param {{
 * bibliothek: 'offen'|'da'|'fehlt',
 * eintrag?: {bpm?: number|null, camelot?: string|null, vonHand?: boolean}|null,
 * gitterBpm: number|null,
 * projektBpm: number,
 * warp: {an: boolean, wirkt: boolean, grund?: string, lokal?: boolean},
 * tonhoeheHalbtoene?: number,
 * }} d `gitterBpm` ist das Tempo des Rasters im Clip (`60 / intervallS`), `null` ohne Raster.
 * @returns {{
 * tempo: {bpm: number|null, stand: string, wort: string},
 * tonart: {camelot: string|null, stand: string, wort: string, klingt: string|null},
 * spielt: {bpm: number|null, stand: string, wort: string},
 * raster: {bpm: number}|null,
 * warnungen: {art: string, text: string}[],
 * }}
 */
export function quelleLesen(d) {
  const eintrag = d.bibliothek === 'da' && d.eintrag && typeof d.eintrag === 'object' ? d.eintrag : null;
  const lade = d.bibliothek === 'offen';
  const projekt = Number(d.projektBpm);
  const gitter = Number.isFinite(d.gitterBpm) && d.gitterBpm > 0 ? d.gitterBpm : null;
  const warp = d.warp ?? { an: false, wirkt: false };
  const handarbeit = eintrag?.vonHand === true;

  // ── Tempo ──
  const bibBpm = eintrag && Number.isFinite(Number(eintrag.bpm)) && Number(eintrag.bpm) > 0 ? Number(eintrag.bpm) : null;
  let tempo;
  if (bibBpm !== null) tempo = { bpm: bibBpm, stand: handarbeit ? 'hand' : 'gemessen', wort: handarbeit ? 'von Hand' : 'gemessen' };
  else if (gitter !== null) tempo = { bpm: gitter, stand: 'raster', wort: lade ? 'aus dem Raster, Bibliothek wird gelesen' : 'aus dem Raster' };
  else if (lade) tempo = { bpm: null, stand: 'laedt', wort: 'wird gelesen' };
  else tempo = { bpm: null, stand: 'unbekannt', wort: d.bibliothek === 'fehlt' ? 'unbekannt, nicht in der Bibliothek' : 'unbekannt' };

  // ── Tonart ──
  const camelot = eintrag && istCamelot(eintrag.camelot) ? String(eintrag.camelot).trim().toUpperCase() : null;
  let tonart;
  if (camelot !== null) {
    const n = Math.round(Number(d.tonhoeheHalbtoene) || 0);
    tonart = {
      camelot, stand: handarbeit ? 'hand' : 'gemessen', wort: handarbeit ? 'von Hand' : 'gemessen',
      klingt: n !== 0 ? camelotVersetzt(camelot, n) : null,
    };
  } else if (lade) tonart = { camelot: null, stand: 'laedt', wort: 'wird gelesen', klingt: null };
  else tonart = { camelot: null, stand: 'unbekannt', wort: d.bibliothek === 'fehlt' ? 'unbekannt, nicht in der Bibliothek' : 'unbekannt', klingt: null };

  // ── Das Raster, wenn es der Bibliothek widerspricht ──
  const rasterWeicht = bibBpm !== null && gitter !== null && Math.abs(bibBpm - gitter) > QUELLE_LUFT_BPM;
  const raster = rasterWeicht ? { bpm: gitter } : null;

  // ── Womit der Clip läuft: Der Angleich rechnet mit dem Raster, darum zählt hier das Raster, nicht die Bibliothek. ──
  let spielt;
  if (warp.lokal === true && warp.wirkt) spielt = { bpm: null, stand: 'warpmarker', wort: 'folgt den Warpmarkern' };
  else if (warp.wirkt && gitter !== null) spielt = { bpm: projekt, stand: 'angeglichen', wort: `angeglichen von ${bpmText(gitter)}` };
  else if (gitter !== null) spielt = { bpm: gitter, stand: 'quelle', wort: 'Quelltempo, ungedehnt' };
  else if (tempo.bpm !== null) spielt = { bpm: tempo.bpm, stand: 'quelle', wort: 'Quelltempo, ungedehnt' };
  else spielt = { bpm: null, stand: lade ? 'laedt' : 'unbekannt', wort: lade ? 'wird gelesen' : 'unbekannt' };

  // ── Die Warnungen: höchstens eine je Art, die wichtigste zuerst. Solange die Bibliothek nicht geantwortet hat, steht kein
  // Urteil da (kein „Tempo unbekannt“ in der Sekunde, die die Antwort braucht).
  const warnungen = [];
  const projektText = Number.isFinite(projekt) ? bpmText(projekt) : '?';
  if (rasterWeicht) {
    warnungen.push({
      art: 'raster-weicht-ab',
      text: `Die Bibliothek nennt ${bpmText(bibBpm)} BPM${handarbeit ? ' (von Hand)' : ''}, das Raster dieses Clips rechnet mit `
        + `${bpmText(gitter)} — der Angleich folgt dem Raster.`,
    });
  }
  if (warp.lokal !== true && gitter !== null && Number.isFinite(projekt) && projekt > 0) {
    const abstand = gitter - projekt;
    const prozent = (gitter / projekt - 1) * 100;
    if (Math.abs(abstand) > PROJEKT_LUFT_BPM) {
      if (warp.grund === 'zu weit') {
        warnungen.push({
          art: 'zu-weit',
          text: `Quelle ${bpmText(gitter)} BPM, Projekt ${projektText}: ${prozentText(prozent)} liegen ausserhalb der Grenze von `
            + `±8 % — der Clip läuft ungedehnt.`,
        });
      } else if (warp.an !== true) {
        warnungen.push({
          art: 'angleich-aus',
          text: `Tempo-Angleich aus: Der Clip läuft mit ${bpmText(gitter)} BPM, das Projekt mit ${projektText} (${prozentText(prozent)}).`,
        });
      }
    }
  } else if (gitter === null && !lade) {
    if (tempo.bpm === null) {
      warnungen.push({
        art: 'tempo-unbekannt',
        text: 'Tempo unbekannt: Titel noch analysieren',
      });
    } else if (Number.isFinite(projekt) && Math.abs(tempo.bpm - projekt) > PROJEKT_LUFT_BPM) {
      warnungen.push({
        art: 'kein-raster',
        text: `Kein Beatgrid: Der Clip läuft in seinem Quelltempo (${bpmText(tempo.bpm)} BPM), das Projekt hat ${projektText}.`,
      });
    }
  }
  return { tempo, tonart, spielt, raster, warnungen };
}
