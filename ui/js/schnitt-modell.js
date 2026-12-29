import { schnittUhr, sekundenAnTakt, taktAnSekunde, taktSpanneSekunden, sekundenSpanneTakte } from './schnitt-uhr.js';
import { warpKontextVon, warpAbbildung, warpQuelleBei, warpAktiveFelder, warpAusschnitt, warpPhase, warpTaktBeiQuelle } from './schnitt-warp-modell.js';
// Die Spurfolge: wohin ein Platz wandert, wenn eine Spur umzieht.
import { spurPlatzNach, spurVorgabeName } from './schnitt-spurfolge.js';
/**
 * Das Modell der Schnittfläche — Clips auf Spuren, gemessen in Takten.
 *
 * Keine Zeile DOM. Dieselbe Trennung wie bei `blatt.js`: Das Modell rechnet,
 * die Oberfläche zeigt.
 */

// Importiert, nicht nachgebaut. `pegel.js` fasst kein DOM an, läuft also auch in
// Node.
import { DB_MIN, DB_MAX, linearZuDb } from './pegel.js';

/** Speicherschlüssel. Eigener Raum, nichts vom Blatt oder der Pinnwand. */
export const SCHLUESSEL = 'hades-schnitt';

/**
 * Vorgabe: acht Spuren — und nur die Vorgabe.
 *
 * Mit `spurHinzu`/`spurWeg` ist die Zahl zur Laufzeit veränderlich (1…16). Sie
 * steht an dieser einen Stelle; wer eine leere Fläche öffnet, bekommt acht, und
 * nichts sonst im Programm rechnet mit dieser Acht.
 */
export const SPUREN_VORGABE = 8;

/**
 * So viele feste Spurfarben gibt es — `--spur-farbe-0` bis `--spur-farbe-7`.
 *
 * Ein Index in eine Tafel, kein freier Hexwert. Eine frei gewählte Farbe lässt
 * sich nicht in hellem und dunklem Thema gegen die 3,0:1 aus WCAG 1.4.11 messen —
 * acht gemessene Werte je Thema schon.
 */
export const SPUR_FARBEN = 8;

/** Länger wird ein Spurname nicht — er steht in 162 px Kopfbreite. */
export const NAME_MAX = 32;

/**
 * Wie hoch eine Spur gezeichnet wird, in Pixeln — und warum das im Modell steht.
 *
 * Weil es zur Fläche gehört und nicht zur Sitzung. Wer die Spur mit den Anschlägen auf 220 px zieht und die daneben
 * schmal lässt, hat eine Entscheidung über diese Anordnung getroffen; sie gehört in dieselbe Datei wie Name, Farbe und
 * Pegel.
 */
export const SPUR_HOEHE_VORGABE = 110;
export const SPUR_HOEHE_MIN = 36;
export const SPUR_HOEHE_MAX = 300;

/**
 * Die Höhe der Spuren einer frischen Fläche: 36 px — eine Zeile im Kopf mit Streifen, Nummer, Name, M und S. Pegel,
 * Panorama, Isolator, Filter und der Modus der Automation einer so kleinen Spur stehen im Inspektor.
 *
 * Das ist nicht `SPUR_HOEHE_VORGABE`.
 */
export const SPUR_HOEHE_NEU = SPUR_HOEHE_MIN;

/** Länger wird der Name eines Clips nicht — er steht im Inspektor in 256 px und als Titelleiste in der Kachel. */
export const CLIP_NAME_MAX = 64;

/** Länger wird ein Markenname nicht — er steht als Fähnchen im Lineal. */
export const MARKE_NAME_MAX = 24;

/** Mehr Marken trägt kein Lineal, ohne unlesbar zu werden. */
export const MARKEN_MAX = 200;

/**
 * Länger wird ein Regionsname nicht — dieselbe Zahl wie beim Markennamen.
 *
 * Und das ist kein Zufall, sondern dieselbe Sache. Beide stehen als
 * Beschriftung auf der Zeitachse, beide in derselben Schriftgrösse, beide werden
 * bei Platzmangel mit Ellipse gekürzt.
 */
export const REGION_NAME_MAX = 24;

/**
 * Mehr Regionen trägt das Band nicht, ohne unlesbar zu werden.
 *
 * Die Hälfte von `MARKEN_MAX`, weil eine Region Breite hat: 200 Marken
 * sind 200 Striche, 200 Regionen wären 200 Kästen auf derselben Bahn.
 */
export const REGIONEN_MAX = 100;

/**
 * Die Grenzen für jeden Pegel dieser Fläche, importiert statt nachgebaut.
 *
 * `pegel.js` definiert sie für die Anzeigen des Hauptfensters; zwei Skalen
 * für dasselbe Dezibel wären zwei Wahrheiten. `−60` heisst dabei überall
 * exakte Stille, nicht „sehr leise".
 */
export { DB_MIN, DB_MAX };

/**
 * Der Pegel eines Clips reicht bis +24 dB — der Fader der Fläche endet bei +6.
 *
 * Das ist `GAIN_MAX_DB` aus `engine/src/projekt/pegel.rs`, und es ist die Grenze
 * der Pegel-Klappe: Eine Aufnahme mit −30 LUFS erreicht −14 LUFS erst mit +16 dB.
 * Spurfader und Summenregler bleiben bei +6.
 */
export const CLIP_DB_MAX = 24;

/** Panorama: −1 ganz links, 0 Mitte, +1 ganz rechts. */
export const PAN_MIN = -1;
export const PAN_MAX = 1;

/**
 * Höchstens so viele Spuren je Arrangement.
 *
 * Wer sie ändert, ändert die Rust-Konstante mit.
 */
export const SPUREN_MAX = 64;

/**
 * Die Zahl steht hier, damit die Fläche die Grenze vor der Aktion
 * nennen kann, statt die Absage der Engine zu übersetzen.
 */
export const TIEFE_MAX = 4;

/**
 * Die vier Filterarten je Spur — dieselben Namen wie auf dem Draht und
 * dieselben wie am Deck.
 *
 * `sweep` ist die Vorgabe und tut in der Mitte nichts; die drei anderen
 * sperren den Regler auf einen Typ und geben ihm dafür den ganzen Weg.
 */
export const FILTER_ARTEN = ['sweep', 'lp', 'hp', 'bp'];

/**
 * Die neutrale Güte des Spurfilters — Butterworth, `1/sqrt(2)`.
 *
 * Dieselbe Zahl, die die Engine als `Q_NEUTRAL` führt (`dsp/sweep.rs`).
 * Sie steht hier, weil das Modell sie beim Anlegen einer Spur braucht; die
 * Grenzen stehen bewusst nicht hier, sondern in der Engine
 * (`schnitt_kette::Kette::geheilt`) — zwei Klemmungen für dieselbe Skala
 * wären zwei Wahrheiten.
 */
export const GUETE_NEUTRAL = Math.SQRT1_2;

/**
 * Die neutrale Stellung eines Bandreglers der Spurkette.
 *
 * 0,5 und nicht 0. Die Skala läuft von 0 (Kill) über 0,5 (neutral) bis 1 (+6
 * dB) — dieselbe wie bei `seqStimmeEq`.
 */
export const BAND_NEUTRAL = 0.5;

/**
 * Die feinste Rasterstufe: ein Sechzehntel.
 *
 * Dieselbe Auflösung, in der der Sequenzer seine Schritte zählt
 * (`SCHRITTE = 16` je Takt). Zwei verschiedene Raster für dieselbe Musik
 * wären eine zweite Sprache für dieselbe Sache.
 */
export const RASTER_FEIN = 16;

/**
 * Wie kurz ein Clip sein darf — in Millisekunden, nicht in Takten.
 *
 * 12 ms lassen den 5-ms-Hüllen beider Kanten ihre volle Länge und zwei
 * Millisekunden Luft dazwischen.
 */
export const LAENGE_MIN_S = 0.012;

/**
 * Die Mindestlänge in Takten, für dieses Tempo.
 *
 * Ohne brauchbares Tempo gilt die Vorgabe (120 bpm) — eine Fläche ohne
 * Tempo gibt es nicht, `tempoSauber` sorgt dafür; die Klammer steht für
 * den Aufruf, der das Modell noch nicht hat.
 */
export function laengeMinTakte(tempo) {
  const t = Number(tempo);
  const bpm = Number.isFinite(t) && t >= TEMPO_MIN && t <= TEMPO_MAX ? t : TEMPO_VORGABE;
  return rund(sekundenInTakte(LAENGE_MIN_S, bpm));
}

/**
 * Wie kurz eine Region sein darf — ein Sechzehntel Takt.
 *
 * Ein Clip ist Ton und wird geschnitten; eine Region ist eine Ansage über Musik
 * („Refrain", „Break") und wird geschleift.
 */
export const REGION_MIN_TAKTE = 1 / RASTER_FEIN;

/**
 * Ab wann zwei Clips als Ueberblendung gemeint sind — eine Zeit, kein Bruchteil des Takts.
 *
 * Eine kurze Blende ist die bessere Antwort auf das Pegelloch einer getrennten Naht und begrenzt den
 * Schlechtfall auf ihre Laenge.
 */
export const BERUEHRUNG_MIN_S = 0.010;

/**
 * Die Untergrenze einer Ueberblendung in Takten, fuer dieses Tempo.
 *
 * Ohne brauchbares Tempo gilt die Vorgabe (120 bpm) — `sekundenInTakte` greift auf `tempoSauber`
 * zurueck, wie bei `laengeMinTakte`.
 */
export function beruehrungMinTakte(tempo) {
  return sekundenInTakte(BERUEHRUNG_MIN_S, tempo);
}

/**
 * So lang darf die ganze Fläche werden.
 */
export const TAKTE_MAX = 4096;

/**
 * Die drei Kurvenformen einer Blende.
 *
 * Mit `x` von 1 (voll) nach 0 (stumm) — genau dem Argument, das
 * `schnitt::kurvenwert` in der Engine bekommt:
 *
 * | Name | `g(x)` | mit dem Partner `g(1−x)` zusammen |
 * |---|---|---|
 * | `linear` | `x` | konstante Amplitude |
 * | `equalPower` | `sin(x·π/2)` | konstante Leistung |
 * | `sKurve` | `sin²(x·π/2)` | konstante Amplitude, glatt an beiden Enden |
 *
 * In der Mitte sind `linear` und `sKurve` gleich — beide stehen dort bei 0,5 +
 * 0,5, also −3,010 dB bei unkorreliertem Material.
 */
export const KURVEN = ['linear', 'equalPower', 'sKurve'];

/**
 * Der Ruhezustand einer Kurvenwahl: leer heisst automatisch.
 *
 * Und automatisch heisst nicht „linear", sondern hängt von der Art der Kante
 * ab: `linear` an der freien (sie blendet gegen Stille, und die 5-ms-Hülle
 * ist bereits linear), `equalPower` an der überlappten (dort gibt es einen
 * Partner).
 */
export const KURVE_AUTO = '';

/**
 * Der Wert einer Kurve an der Stelle `x` — der Zwilling von
 * `schnitt::kurvenwert` in der Engine.
 *
 * `x` läuft von 1 (voll) nach 0 (stumm), genau wie drüben. Die ausgehende
 * Kante fragt nach `1 − u`, die eingehende nach `u`; alle drei Kurven sind
 * unter dieser einen Funktion komplementär, und deshalb braucht weder das
 * Zeichnen noch der Bounce einen Sonderfall.
 */
export function kurvenwert(art, x) {
  const t = Math.min(1, Math.max(0, Number(x) || 0));
  if (art === 'equalPower') return Math.sin((t * Math.PI) / 2);
  if (art === 'sKurve') {
    const s = Math.sin((t * Math.PI) / 2);
    return s * s;
  }
  return t;
}

/**
 * Das Tempo der Fläche, in Schlägen je Minute.
 *
 * Warum die Fläche überhaupt eines braucht. Sie misst in Takten, und ein Takt
 * ist keine Dauer, solange kein Tempo dabeisteht.
 */
export const TEMPO_VORGABE = 120;

/** Unter 20 und über 300 ist es kein Tempo mehr, sondern ein Tippfehler. */
export const TEMPO_MIN = 20;
export const TEMPO_MAX = 300;

/** Der Viervierteltakt. Gesetzt, nicht gemessen — das Protokoll kennt
 *  keine Taktart, und eine zu erfinden wäre ein Feld auf Vorrat. */
export const SCHLAEGE_JE_TAKT = 4;

/**
 * So viele Nachkommastellen behält ein Taktwert.
 *
 * ```
 *   120 bpm, 48 kHz   ->  1 Takt   = 96 000 Samples
 *   1e-4 Takt         ->  9,6 Samples     die Speicherstufe
 *   1 Sample          ->  1,04e-5 Takt    rundet auf 0 — der Schritt fällt aus
 * ```
 *
 * Sechs Stellen sind selbst bei 300 bpm und 192 kHz noch 0,077 Samples — die genannte
 * Samplenummer ist damit die, an der die Engine wirklich schneidet
 * (`schnitt.rs::lage_in_samples`: `round(takt · je_takt)`).
 *
 * Damit ist es dieselbe Genauigkeit wie `NACHKOMMA_S`.
 */
const NACHKOMMA = 6;
const STELLEN = 10 ** NACHKOMMA;

/**
 * Rundet einen Taktwert auf die Speichergenauigkeit.
 *
 * Warum überhaupt runden, wenn die Zahl frei sein soll? Weil sonst jede
 * Zugbewegung Fliesskomma-Schrott anhäuft.
 */
function rund(x) {
  return Math.round(x * STELLEN) / STELLEN;
}

/**
 * Sekundengenauigkeit des Modells — sechs Stellen. `NACHKOMMA` ist für Taktwerte
 * gemacht und dort begründet.
 */
const NACHKOMMA_S = 6;
const STELLEN_S = 10 ** NACHKOMMA_S;

function rundS(x) {
  return Math.round(x * STELLEN_S) / STELLEN_S;
}

/**
 * Rastet einen Taktwert auf die nächste Stufe — oder eben nicht.
 *
 * @param {number} wert Freier Taktwert.
 * @param {number} teilung Wie viele Stufen je Takt (1 = ganze Takte,
 *   4 = Viertel, 16 = Sechzehntel). 0 oder kleiner heisst: nicht rasten.
 */
export function raste(wert, teilung) {
  if (!Number.isFinite(wert)) return 0;
  if (!Number.isFinite(teilung) || teilung <= 0) return rund(wert);
  return rund(Math.round(wert * teilung) / teilung);
}

/** Hält eine Zahl in ihren Grenzen. */
function klemme(x, min, max) {
  return Math.max(min, Math.min(max, x));
}

/** Eine Nachkommastelle — die Auflösung jedes Dezibelwerts der Fläche. */
function runde1(x) {
  return Math.round(x * 10) / 10;
}

/**
 * Kürzt einen Text auf höchstens `max` UTF-16-Einheiten — ohne ein Zeichenpaar zu zerreissen.
 *
 * `text.slice(0, max)` schneidet mitten durch ein Emoji, wenn dessen erste Hälfte auf Index `max - 1`
 * liegt, und lässt eine einzelne Hälfte stehen: Aus dem Text wird kein gültiges Unicode, und
 * `serde_json` der Engine weist einen Rumpf mit einer solchen Hälfte ab — das ganze Sichern scheitert
 * an einem Namen. Die Grenze gilt der Anzeige und der Eingabe, nicht dem Dokument.
 */
function kuerze(text, max) {
  const s = String(text).slice(0, max);
  const letzter = s.charCodeAt(s.length - 1);
  return letzter >= 0xd800 && letzter <= 0xdbff ? s.slice(0, -1) : s;
}

/**
 * Ein Name, wie die Anzeige ihn zeigt: getrimmt, gekürzt, und danach noch einmal getrimmt —
 * damit die Anzeige ein Fixpunkt ist.
 */
function anzeigeName(text, max) {
  return kuerze(String(text).trim(), max).trim();
}

/** Zwei Nachkommastellen — die Auflösung des Panoramas. */
function runde2(x) {
  return Math.round(x * 100) / 100;
}

/**
 * Bringt einen Dezibelwert in den gültigen Bereich.
 *
 * Unsinn ergibt 0 dB und nicht NaN: Ein Tippfehler soll eine Spur nicht
 * verstummen lassen und die Fläche nicht anhalten.
 */
function dbSauber(wert, vorgabeWert = 0) {
  const d = Number(wert);
  if (!Number.isFinite(d)) return vorgabeWert;
  return runde1(klemme(d, DB_MIN, DB_MAX));
}

/**
 * Dezibel zu einem linearen Faktor — die Gegenrichtung zu `linearZuDb`.
 *
 * Warum sie hier steht und nicht in `pegel.js`. Dort geht es um Anzeigen: Die Engine
 * schickt lineare Pegel, das Auge liest Dezibel, und die Richtung ist immer dieselbe.
 *
 * @param {number} db
 * @param {number} [max] Obere Klemme in dB.
 */
export function dbZuLinear(db, max = DB_MAX) {
  const d = Number(db);
  if (!Number.isFinite(d)) return 1;
  if (d <= DB_MIN) return 0;
  return 10 ** (klemme(d, DB_MIN, max) / 20);
}

/**
 * Hier liegt die Migration des Clippegels v1 → v2, und sie entscheidet
 * wie überall nach der Form:
 *
 * | Vorgefunden | Ergebnis |
 * |---|---|
 * | `db` (v2) | geklemmt auf −60…+6, eine Nachkommastelle |
 * | `gain` (v1, linear) | `linearZuDb(gain)`, bei `gain <= 0` genau −60 |
 * | keines von beiden | 0 dB |
 *
 * Kontrollwerte: `1,0 → 0,0` · `0,5 → −6,0` · `0,25 → −12,0` · `0 → −60`.
 *
 * Der Sonderfall bei 0 ist keiner, sondern der Grund für diese Funktion.
 */
function clipDbSauber(roh) {
  const q = roh && typeof roh === 'object' ? roh : {};
  // `q.db !== null` ausdrücklich: `Number(null)` ist 0 und wäre eine
  // gültige Zahl — ein `db: null` neben einem echten `gain` verlöre den
  // Pegel still. Dieselbe Vorsicht wie bei `spurenSauber`.
  if (q.db !== null && Number.isFinite(Number(q.db))) return dbSauber(q.db, 0);
  const g = q.gain === null ? NaN : Number(q.gain);
  if (!Number.isFinite(g)) return 0;
  return g > 0 ? dbSauber(linearZuDb(g), 0) : DB_MIN;
}

/**
 * Bringt eine Blendenlänge in Form — repariert, nicht abgelehnt.
 *
 * Wer eine Blende ausdrücklich setzt, geht durch `clipBlende`, und die weist
 * Unsinn ab, statt ihn stillschweigend zu begradigen — der Unterschied ist
 * derselbe wie überall im Haus: Fremde Daten werden geheilt, eigene Befehle werden
 * beim Wort genommen.
 */
function blendeSauber(wert) {
  const b = Number(wert);
  if (!Number.isFinite(b) || b <= 0) return 0;
  return rund(b);
}

/**
 * Bringt eine Kurvenwahl in Form — repariert, nicht abgelehnt.
 *
 * Dieselbe Aufteilung wie bei `blendeSauber` daneben: Was aus einer Datei oder aus
 * dem Speicher kommt, wird geheilt. Wer eine Kurve ausdrücklich setzt, geht durch
 * `clipKurve`, und die weist einen unbekannten Namen ab.
 */
function kurveSauber(wert) {
  return KURVEN.includes(wert) ? wert : KURVE_AUTO;
}

// ── Anzeigegenauigkeit und gespeicherte Genauigkeit
//
// Das Modell hält, was angezeigt und eingestellt wird: die Skala des Faders (−60 bis
// +6 dB in Zehnteln), Takte und Sekunden auf sechs Stellen. Der gespeicherte Wert
// reist daneben mit (`roh`).

/** Wie viele Schläge je Takt das Dokument kennt (`clamp(1, 32)` in `import_cut`). */
const SCHLAEGE_ROH_MAX = 32;

/** Der Master im Dokument: −60 bis +14 dB (`validate`); der Fader der Fläche endet bei +6. */
const MASTER_ROH_MAX = 14;

const ZAHL = (r) => typeof r === 'number' && Number.isFinite(r);

/** Die Felder eines Clips, die das Modell auf Anzeigegenauigkeit bringt. */
const CLIP_ROH = {
  startTakt: { ok: (r) => ZAHL(r) && r >= 0, norm: (r,c) => warpKontextVon(c) ? r : rund(r) },
  laengeTakte: { ok: (r) => ZAHL(r) && r > 0, norm: (r,c) => warpKontextVon(c) ? r : rund(r) },
  quelleStartS: { ok: (r) => ZAHL(r) && r >= 0, norm: (r,c) => (r > 0 ? (warpKontextVon(c) ? r : rund(r)) : 0) },
  dauerS: { ok: (r) => ZAHL(r) && r >= 0, norm: (r) => (r > 0 ? rund(r) : 0) },
  // Auch ausserhalb der Skala: Die Pegel-Klappe stellt bis +24 dB.
  db: { ok: (r) => ZAHL(r), norm: (r) => dbSauber(r, 0) },
  einblendTakte: { ok: (r) => ZAHL(r) && r >= 0, norm: (r) => blendeSauber(r) },
  ausblendTakte: { ok: (r) => ZAHL(r) && r >= 0, norm: (r) => blendeSauber(r) },
  ankerS: { ok: (r) => ZAHL(r) && r >= 0, norm: (r) => rundS(r) },
  intervallS: { ok: (r) => ZAHL(r) && r > 0, norm: (r) => rundS(r) },
  schlaegeJeTakt: {
    ok: (r) => Number.isInteger(r) && r > 0 && r <= SCHLAEGE_ROH_MAX,
    norm: (r) => (r <= 16 ? r : SCHLAEGE_JE_TAKT),
  },
  name: { ok: (r) => typeof r === 'string', norm: (r, clip) => (r || clip.pfad) },
};

/**
 * Ob eine Kette in der Form steht, in der die Engine sie in der Sicht schreibt
 * (`export_cut_v2`): `eq` als Liste, `isolator` als Wahrheitswert, `filter` als Zahl, dazu
 * `guete` und `filterTyp`. Die Fläche hält sie als `isolator: {tief, mitte, hoch}` und
 * `filter: {art, wert, resonanz}`.
 */
function ketteIstSicht(r) {
  if (!r || typeof r !== 'object' || Array.isArray(r)) return false;
  return Array.isArray(r.eq) || typeof r.isolator === 'boolean' || typeof r.filter === 'number'
    || 'guete' in r || 'filterTyp' in r;
}

/**
 * Die Felder einer Spur. Name, Farbe, Stumm und Solo haben nichts zu runden.
 *
 * Die Kette der Sicht geht unverändert zurück, solange niemand sie anfasst: Das
 * Modell kann sie nicht lesen.
 */
const SPUR_ROH = {
  // Name und Farbe. Das Dokument hält einen freien Namen (`name: String`, keine Längengrenze) und
  // eine Farbe als `u32`; die Fläche zeigt höchstens 32 Zeichen und eine von acht Farben.
  name: { ok: (r) => typeof r === 'string', norm: (r, s) => (r.trim() ? anzeigeName(r, NAME_MAX) : s.name) },
  farbe: {
    ok: (r) => Number.isInteger(r) && r >= 0 && r <= 4294967295,
    norm: (r, s) => (r < SPUR_FARBEN ? r : s.farbe),
  },
  db: { ok: (r) => ZAHL(r), norm: (r) => dbSauber(r, 0) },
  pan: { ok: (r) => ZAHL(r) && Math.abs(r) <= PAN_MAX, norm: (r) => runde2(klemme(r, PAN_MIN, PAN_MAX)) },
  hoehe: {
    ok: (r) => ZAHL(r) && r > 0,
    norm: (r) => klemme(Math.round(r), SPUR_HOEHE_MIN, SPUR_HOEHE_MAX),
  },
  kette: {
    ok: ketteIstSicht,
    norm: (r) => ketteSauber(r),
    gleich: (a, b) => JSON.stringify(a) === JSON.stringify(b),
  },
};

/**
 * Die Wurzel der Fläche: Tempo und Master.
 *
 * Das Tempo nur, solange es ein Tempo der Fläche ist (20 bis 300): Ein Dokument
 * kann mehr, aber die Fläche spielt und rechnet mit dem geklemmten Wert — ein anderes
 * Tempo in der Datei als im Ohr wäre schlimmer als eine Heilung.
 */
const WURZEL_ROH = {
  tempo: { ok: (r) => ZAHL(r) && r >= TEMPO_MIN && r <= TEMPO_MAX, norm: (r) => tempoSauber(r) },
  masterDb: { ok: (r) => ZAHL(r) && r >= DB_MIN && r <= MASTER_ROH_MAX, norm: (r) => dbSauber(r, 0) },
};

/**
 * Die Felder einer Marke und einer Region: die Lage auf sechs Stellen (das Dokument kennt Tick und
 * Subtick, `engine/src/projekt/zeit.rs`) und der Name, getrimmt und auf die Zeichen der Anzeige gekürzt
 * (das Dokument kennt keine Grenze). Ein leerer Regionsname ist auf der Fläche „Region N" — für ihn ist
 * der Modellwert der abgeleitete (`norm` gibt ihn zurück: die Nummer kennt nur die Liste).
 */
const MARKE_ROH = {
  takt: { ok: (r) => ZAHL(r) && r >= 0, norm: (r) => rund(r) },
  name: { ok: (r) => typeof r === 'string', norm: (r) => anzeigeName(r, MARKE_NAME_MAX) },
};
const REGION_ROH = {
  vonTakt: { ok: (r) => ZAHL(r) && r >= 0, norm: (r) => rund(r) },
  bisTakt: { ok: (r) => ZAHL(r) && r > 0, norm: (r) => rund(r) },
  name: { ok: (r) => typeof r === 'string', norm: (r, region) => anzeigeName(r, REGION_NAME_MAX) || region.name },
};

/**
 * Ob der Rohwert noch zum Modellwert gehört: plausibel, anders als der Modellwert
 * und genau der Wert, aus dem die Fläche diesen Modellwert macht.
 */
function rohGehoertZu(tafel, feld, roh, modellwert, objekt) {
  const t = tafel[feld];
  if (t === undefined || !t.ok(roh)) return false;
  // Zahlen und Texte vergleicht `Object.is`; ein Feld, das ein Objekt ist (die Kette), nennt
  // seinen eigenen Vergleich.
  const gleich = t.gleich || Object.is;
  return !Object.is(roh, modellwert) && gleich(t.norm(roh, objekt), modellwert);
}

function rohErfassen(tafel, quelle, objekt) {
  let roh;
  for (const feld of Object.keys(tafel)) {
    if (!(feld in quelle)) continue;
    if (rohGehoertZu(tafel, feld, quelle[feld], objekt[feld], objekt)) {
      roh = roh || {};
      roh[feld] = quelle[feld];
    }
  }
  return roh;
}

/** Nimmt den Rohwert mit, soweit er zum neuen Modellwert noch gehört. */
function rohUebernehmen(tafel, vorher, objekt) {
  if (!vorher || typeof vorher !== 'object') return undefined;
  let roh;
  for (const feld of Object.keys(tafel)) {
    if (!(feld in vorher)) continue;
    if (rohGehoertZu(tafel, feld, vorher[feld], objekt[feld], objekt)) {
      roh = roh || {};
      roh[feld] = vorher[feld];
    }
  }
  return roh;
}

/**
 * Der Wert eines Feldes, wie er gilt: der gespeicherte, solange er noch zum Modellwert gehört —
 * sonst der Modellwert.
 *
 * Die eine Regel hinter `schreiben()` (was in die Datei kommt) und hinter allem, was spielt
 * und zeigt: Wer sie an zwei Stellen von Hand schriebe, liesse die Datei etwas anderes halten
 * als der Abspielkopf spielt.
 */
function rohWert(tafel, feld, objekt) {
  const roh = objekt.roh;
  if (roh && typeof roh === 'object' && feld in roh
    && rohGehoertZu(tafel, feld, roh[feld], objekt[feld], objekt)) {
    return roh[feld];
  }
  return objekt[feld];
}

/** Das Objekt, wie es in die Datei kommt: der gespeicherte Wert, wo er noch gilt. */
function rohAnwenden(tafel, objekt) {
  const { roh, ...rest } = objekt;
  if (roh && typeof roh === 'object') {
    for (const feld of Object.keys(tafel)) {
      if (feld in roh) rest[feld] = rohWert(tafel, feld, objekt);
    }
  }
  return rest;
}

/** Der Rohwert ohne dieses Feld — `undefined`, wenn nichts übrig bleibt. */
function rohOhne(roh, feld) {
  if (!roh || !(feld in roh)) return roh;
  const { [feld]: _weg, ...rest } = roh;
  return Object.keys(rest).length ? rest : undefined;
}

/**
 * Bringt einen Bandregler der Spurkette in Form — 0…1, Unsinn in die Mitte.
 *
 * Repariert, nicht abgelehnt, wie jedes andere Feld hier: Ein
 * Tippfehler in einer von Hand veränderten Datei soll eine Spur nicht
 * stumm schalten.
 */
function bandSauber(wert) {
  const b = Number(wert);
  if (!Number.isFinite(b)) return BAND_NEUTRAL;
  return Math.round(klemme(b, 0, 1) * 1000) / 1000;
}

/**
 * Zwei Untergruppen und keine sechs flachen Felder: `isolator` und
 * `filter` sind zwei Geräte, und die Klappe im Spurkopf zeigt sie auch so.
 * Dieselbe Form steht auf dem Draht (`spuren[].kette`).
 *
 * Fehlt die Kette, ist sie neutral — und neutral heisst, dass die Engine sie
 * überspringt.
 */
export function ketteSauber(roh) {
  const q = roh && typeof roh === 'object' ? roh : {};
  const iso = q.isolator && typeof q.isolator === 'object' ? q.isolator : {};
  const flt = q.filter && typeof q.filter === 'object' ? q.filter : {};
  const wertRoh = Number(flt.wert);
  const gueteRoh = Number(flt.resonanz);
  return {
    isolator: {
      tief: bandSauber(iso.tief),
      mitte: bandSauber(iso.mitte),
      hoch: bandSauber(iso.hoch),
    },
    filter: {
      art: FILTER_ARTEN.includes(flt.art) ? flt.art : 'sweep',
      wert: Number.isFinite(wertRoh) ? Math.round(klemme(wertRoh, -1, 1) * 1000) / 1000 : 0,
      resonanz: Number.isFinite(gueteRoh) ? gueteRoh : GUETE_NEUTRAL,
    },
  };
}

/**
 * Ob eine Kette nichts tut — dann überspringt die Engine sie.
 *
 * Der Zwilling von `schnitt_kette::Kette::umgangen`, und wie dort
 * exakt verglichen: 0,5 ist die Mitte, und eine Toleranz hier hiesse, dass
 * ein leiser Schnitt in der Anzeige verschluckt wird. Die Oberfläche
 * benutzt das nur, um den Griff zu kennzeichnen — gerechnet wird drüben.
 */
export function ketteNeutral(kette) {
  const k = ketteSauber(kette);
  const baender = [k.isolator.tief, k.isolator.mitte, k.isolator.hoch];
  if (baender.some((b) => b !== BAND_NEUTRAL)) return false;
  // Nur `sweep` hat eine neutrale Stellung; die Totzone ist +/- 0,02
  // (`dsp/sweep.rs`, `TOTZONE`). Eine feste Art filtert immer.
  return k.filter.art === 'sweep' && Math.abs(k.filter.wert) < 0.02;
}

/**
 * Jedes Feld einzeln, mit Vorgabe. Dieselbe Vorsicht wie bei
 * `clipSetzen`: Was aus dem Speicher oder aus einer Datei kommt, wird nicht
 * geglaubt, sondern geprüft.
 *
 * @param {object|null} roh Was dastand.
 * @param {number} index Die Spurnummer — sie bestimmt Vorgabename und -farbe.
 */
export function spurSauber(roh, index) {
  const i = Number.isFinite(index) && index >= 0 ? Math.round(index) : 0;
  const q = roh && typeof roh === 'object' ? roh : {};
  const name = typeof q.name === 'string' && q.name.trim()
    ? anzeigeName(q.name, NAME_MAX)
    : `Spur ${i + 1}`;
  const farbeRoh = Math.round(Number(q.farbe));
  const farbe = Number.isFinite(farbeRoh) && farbeRoh >= 0 && farbeRoh < SPUR_FARBEN
    ? farbeRoh
    : i % SPUR_FARBEN;
  const panRoh = Number(q.pan);
  // Die Höhe wird geheilt, nicht abgelehnt — wie jedes andere Feld hier. Eine
  // Spur, die wegen einer kaputten Zahl gar nicht erst entsteht, nähme alle ihre
  // Clips mit.
  const hoeheRoh = Math.round(Number(q.hoehe));
  const s = {
    name,
    farbe,
    db: dbSauber(q.db, 0),
    pan: Number.isFinite(panRoh) ? runde2(klemme(panRoh, PAN_MIN, PAN_MAX)) : 0,
    hoehe: Number.isFinite(hoeheRoh)
      ? klemme(hoeheRoh, SPUR_HOEHE_MIN, SPUR_HOEHE_MAX)
      : SPUR_HOEHE_VORGABE,
    // Strikt `true`/`false`. Eine `1` oder ein `"ja"` aus einer von Hand
    // veränderten Datei wäre in JavaScript wahr und im Rust-Bounce ein
    // Typfehler — hier wird es zu einem echten Wahrheitswert.
    stumm: q.stumm === true,
    solo: q.solo === true,
    kette: ketteSauber(q.kette),
  };
  // Eingefroren ist ein Zustand, den die Fläche liest und nie selbst setzt: Die Engine nennt ihn in der Sicht
  // (`spuren[i].eingefroren`), und das Feld steht nur da, wo es wahr ist. Eine eingefrorene Spur klingt nur über
  // ihren Stem; die Nutzlast schickt das Feld mit (`nutzlast()`), damit ihre Stufe nicht zweimal wirkt.
  if (q.eingefroren === true) s.eingefroren = true;
  // Die gespeicherte Genauigkeit reist mit, soweit sie noch zu den Werten gehört.
  // Erfasst wird sie nur von `spurenSauber` beim Lesen, nie hier.
  const gespeichert = rohUebernehmen(SPUR_ROH, q.roh, s);
  if (gespeichert) s.roh = gespeichert;
  return s;
}

/**
 * Hier liegt die ganze Migration v1 → v2, und sie entscheidet nach der
 * Form:
 *
 * | Vorgefunden | Ergebnis |
 * |---|---|
 * | Liste (v2) | jeder Eintrag durch `spurSauber`, auf 1…16 geklemmt |
 * | Zahl `n` (v1) | `n` Vorgabespuren, auf 1…16 geklemmt |
 * | nichts oder Unsinn | `SPUREN_VORGABE` Vorgabespuren |
 *
 * Eine Datei, die wörtlich `spuren: 0` sagt, bekommt eine Spur — die Zahl wird
 * geklemmt, nicht verworfen.
 *
 * @param {boolean} [lesend] Nur für `lesen()`: Die gespeicherte Genauigkeit von Pegel,
 *   Panorama und Höhe wird erfasst und geht beim Schreiben zurück.
 */
function spurenSauber(roh, lesend = false) {
  if (Array.isArray(roh)) {
    const bauen = (s, i) => {
      if (!lesend) return spurSauber(s, i);
      // Ein Feld `roh` im Dokument ist kein gespeicherter Wert, sondern Fremdkörper.
      const q = s && typeof s === 'object' ? { ...s } : {};
      delete q.roh;
      const sp = spurSauber(q, i);
      const gespeichert = rohErfassen(SPUR_ROH, q, sp);
      if (gespeichert) sp.roh = gespeichert;
      return sp;
    };
    const liste = roh.slice(0, SPUREN_MAX).map((s, i) => bauen(s, i));
    return liste.length ? liste : [spurSauber(null, 0)];
  }
  // `typeof === 'number'` und nicht `Number(roh)`. `Number(null)` ist 0 und
  // `Number('')` auch.
  const n = typeof roh === 'number' ? roh : NaN;
  const anzahl = Number.isFinite(n)
    ? klemme(Math.round(n), 1, SPUREN_MAX)
    : SPUREN_VORGABE;
  return Array.from({ length: anzahl }, (_, i) => spurSauber(null, i));
}

/**
 * Das Schema bleibt v2, und das ist kein Versehen. Eine fehlende Markenliste ist keine andere
 * Form derselben Sache, sondern eine Fläche ohne Marken. Ein v3 wäre eine Versionsnummer für ein
 * Feld, das keinen alten Wert ablöst.
 *
 * @param {Array} roh Was dastand.
 * @param {boolean} [lesend] Nur für `lesen()`: Rohwerte erfassen und das Nicht-Gezeigte sammeln.
 * @returns {{liste: Array, aussen: Array}}
 */
function markenZerlegen(roh, lesend = false) {
  const liste = [];
  const aussen = [];
  if (!Array.isArray(roh)) return { liste, aussen };
  const belegt = new Set();
  for (const r of roh) {
    const q = r && typeof r === 'object' ? r : {};
    const takt = rund(Number(q.takt));
    const darstellbar = Number.isFinite(takt) && takt >= 0 && takt <= TAKTE_MAX
      && !belegt.has(takt) && liste.length < MARKEN_MAX;
    if (!darstellbar) {
      // Ein Marker des Dokuments, den die Fläche nicht zeigen kann (doppelte Stelle, hinter Takt 4096,
      // über der 200. Marke), geht unverändert durch — wie ein Clip, den sie nicht zeigen kann.
      if (lesend && Number.isFinite(Number(q.takt)) && Number(q.takt) >= 0) aussen.push(r);
      continue;
    }
    belegt.add(takt);
    const name = typeof q.name === 'string' ? anzeigeName(q.name, MARKE_NAME_MAX) : '';
    const eintrag = { takt, name };
    if (lesend) {
      const gespeichert = rohErfassen(MARKE_ROH, q, eintrag);
      if (gespeichert) eintrag.roh = gespeichert;
    }
    liste.push(eintrag);
  }
  liste.sort((a, b) => a.takt - b.takt);
  return { liste, aussen };
}

/** Die Markenliste der Anzeige — ohne gespeicherte Genauigkeit und ohne das Nicht-Gezeigte. */
function markenSauber(roh) {
  return markenZerlegen(roh).liste;
}

/**
 * Das Schema bleibt v2, aus demselben Grund wie bei `markenSauber`. Eine Datei ohne Regionsliste
 * ist keine ältere Form derselben Sache, sondern eine Fläche ohne Regionen.
 *
 * Geheilt, nicht verworfen — die Aufteilung des Hauses: Was aus einer
 * Datei kommt, wird zurechtgerückt; wer eine Region ausdrücklich setzt, geht
 * durch `regionSetzen`, und die lehnt ab.
 *
 * @param {Array} roh Was dastand.
 * @param {boolean} [lesend] Nur für `lesen()`: Rohwerte erfassen und das Nicht-Gezeigte sammeln.
 * @returns {{liste: Array, aussen: Array}}
 */
function regionenZerlegen(roh, lesend = false) {
  const liste = [];
  const aussen = [];
  if (!Array.isArray(roh)) return { liste, aussen };
  /** Ein Eintrag des Dokuments, den die Fläche nicht zeigt: unverändert durchreichen, wenn er gültig ist. */
  const durchreichen = (r) => {
    const q = r && typeof r === 'object' ? r : {};
    const von = Number(q.vonTakt);
    const bis = Number(q.bisTakt);
    if (lesend && Number.isFinite(von) && Number.isFinite(bis) && von >= 0 && bis > von) aussen.push(r);
  };
  const kandidaten = [];
  const belegt = new Set();
  for (const r of roh) {
    const q = r && typeof r === 'object' ? r : {};
    const vonTakt = rund(Number(q.vonTakt));
    const bisTakt = rund(Number(q.bisTakt));
    const darstellbar = Number.isFinite(vonTakt) && vonTakt >= 0 && vonTakt <= TAKTE_MAX
      && Number.isFinite(bisTakt) && bisTakt <= TAKTE_MAX
      && rund(bisTakt - vonTakt) >= REGION_MIN_TAKTE && !belegt.has(vonTakt);
    if (!darstellbar) { durchreichen(r); continue; }
    belegt.add(vonTakt);
    const name = typeof q.name === 'string' ? anzeigeName(q.name, REGION_NAME_MAX) : '';
    kandidaten.push({ eintrag: { vonTakt, bisTakt, name }, q, r });
  }
  kandidaten.sort((a, b) => a.eintrag.vonTakt - b.eintrag.vonTakt);
  for (const k of kandidaten) {
    const vorige = liste[liste.length - 1];
    if (liste.length >= REGIONEN_MAX || (vorige && k.eintrag.vonTakt < vorige.bisTakt)) {
      durchreichen(k.r);
      continue;
    }
    const eintrag = k.eintrag.name ? k.eintrag : { ...k.eintrag, name: `Region ${liste.length + 1}` };
    if (lesend) {
      const gespeichert = rohErfassen(REGION_ROH, k.q, eintrag);
      if (gespeichert) eintrag.roh = gespeichert;
    }
    liste.push(eintrag);
  }
  return { liste, aussen };
}

/** Die Regionsliste der Anzeige — ohne gespeicherte Genauigkeit und ohne das Nicht-Gezeigte. */
function regionenSauber(roh) {
  return regionenZerlegen(roh).liste;
}

/**
 * Ein leeres Modell.
 *
 * @param {number|Array} spuren Wie viele Spuren — oder eine fertige Liste.
 *   `0` und Unsinn ergeben hier die Vorgabe: Wer nach „null Spuren" fragt,
 *   hat sich vertan. (Beim lesen einer Datei gilt die Klemmung aus
 *   `spurenSauber`, weil dort eine Null wirklich dastand.)
 */
export function vorgabe(spuren = SPUREN_VORGABE, tempo = TEMPO_VORGABE) {
  const wunsch = Array.isArray(spuren) ? spuren : (Math.round(Number(spuren)) || SPUREN_VORGABE);
  return {
    v: 2,
    spuren: spurenSauber(wunsch),
    tempo: tempoSauber(tempo),
    // Summenpegel der ganzen Fläche. Ein Skalar, kein Objekt: Ein
    // Namensraum für ein einziges Feld wäre Vorrat.
    masterDb: 0,
    // Marken auf der Zeitachse — leer, bis jemand M drückt.
    marken: [],
    // Benannte Abschnitte der Fläche — leer, bis jemand R drückt.
    regionen: [],
    // Verschachtelte Abschnitte. Die Fläche zeigt sie, schreibt sie aber nicht:
    // Angelegt, aufgelöst und getrimmt werden sie über `PUT
    // /projekt?format=bearbeitung`, damit es nur eine Fassung dieser Rechnung gibt
    // (`projekt/bearbeitung/struktur.rs`).
    gruppen: [],
    clips: [],
  };
}

/**
 * Die Abschnittsliste aus der Engine, auf das Nötige beschnitten.
 *
 * Nur Lesen: Was hier durchfällt, ist ein Eintrag, den die Fläche nicht
 * zeichnen könnte — kein Grund, das Dokument zu verwerfen.
 */
export function gruppenSauber(roh) {
  if (!Array.isArray(roh)) return [];
  const liste = [];
  for (const g of roh) {
    const start = Number(g?.startTakt);
    const laenge = Number(g?.laengeTakte);
    const spur = Number(g?.spur);
    if (!g || typeof g.id !== 'string' || !g.id) continue;
    if (!Number.isFinite(start) || start < 0 || start > TAKTE_MAX) continue;
    if (!Number.isFinite(laenge) || laenge <= 0) continue;
    if (!Number.isInteger(spur) || spur < 0 || spur >= SPUREN_MAX) continue;
    liste.push({
      id: g.id,
      arrangement: typeof g.arrangement === 'string' ? g.arrangement : '',
      name: typeof g.name === 'string' ? kuerze(g.name, NAME_MAX) : 'Abschnitt',
      spur,
      startTakt: rund(start),
      laengeTakte: rund(laenge),
      versatzTakte: Number.isFinite(Number(g.versatzTakte)) ? rund(Number(g.versatzTakte)) : 0,
      wiederholungen: Number.isInteger(g.wiederholungen) && g.wiederholungen > 0
        ? g.wiederholungen
        : 1,
      innenLaengeTakte: Number.isFinite(Number(g.innenLaengeTakte))
        ? rund(Number(g.innenLaengeTakte))
        : rund(laenge),
      innereSpuren: Number.isInteger(g.innereSpuren) ? g.innereSpuren : 0,
      innereClips: Number.isInteger(g.innereClips) ? g.innereClips : 0,
      verknuepft: g.verknuepft === true,
    });
  }
  return liste;
}

/**
 * Die eine Wahrheit über Hörbarkeit — und sie hat einen Zwilling in Rust.
 *
 * Mute schlägt Solo.
 */
export function hoerbar(m, i) {
  const s = m && Array.isArray(m.spuren) ? m.spuren[i] : null;
  if (!s) return false;
  const irgendwoSolo = m.spuren.some((x) => x.solo === true);
  return !s.stumm && (!irgendwoSolo || s.solo === true);
}

/**
 * Bringt ein Tempo in den gültigen Bereich.
 *
 * Kein Wurf bei Unsinn: Ein leeres Feld, ein Wort oder eine Null ergeben
 * die Vorgabe. Die Fläche soll bei einem Tippfehler weiterrechnen, nicht
 * stehenbleiben.
 */
export function tempoSauber(wert) {
  const t = Number(typeof wert === 'object' ? wert?.tempo : wert);
  if (!Number.isFinite(t) || t <= 0) return TEMPO_VORGABE;
  return rund(Math.max(TEMPO_MIN, Math.min(TEMPO_MAX, t)));
}

/**
 * Wie viele Takte dauern diese Sekunden bei diesem Tempo?
 *
 * Sekunden mal Schläge je Minute durch 60 sind Schläge; durch vier sind
 * es Takte. Das ist die eine Umrechnung, an der die ganze Fläche hängt —
 * sie steht deshalb im Modell und nicht in der Oberfläche.
 */
export function sekundenInTakte(sekunden, tempo, startTakt = 0) {
  const s = Number(sekunden);
  if (!Number.isFinite(s) || s <= 0) return 0;
  if (tempo?.tempoKarte || Array.isArray(tempo)) return sekundenSpanneTakte(startTakt, s, tempo);
  return rund((s * tempoSauber(tempo)) / 60 / SCHLAEGE_JE_TAKT);
}

/** Setzt das Tempo. Neues Modell, wie jede andere Operation auch. */
export function tempoSetzen(m, tempo) {
  const neu = kopie(m);
  neu.tempo = tempoSauber(tempo);
  // Der Regler setzt das erste Tempo; spätere Ereignisse bleiben an ihren Originalpositionen.
  if (neu.tempoKarte?.length) neu.tempoKarte = neu.tempoKarte.map((p,i) => i === 0 ? {...p,bpm:neu.tempo} : p);
  const gespeichert = rohOhne(neu.roh, 'tempo');
  if (gespeichert) neu.roh = gespeichert;
  else delete neu.roh;
  return neu;
}

/**
 * Tiefe Kopie — jede Operation liefert ein neues Modell.
 *
 * Hier geht jedes Feld verloren, das man vergisst.
 */
function kopie(m) {
  const neu = {
    v: 2,
    // Die Kette wird tief geklont. Ein flaches `{ ...s }` reichte für Name, Farbe
    // und Pegel; `kette` ist ein Objekt, und die beiden Modelle teilten sich sonst
    // dasselbe — ein `spurSetzen` änderte rückwirkend die Vergangenheit.
    spuren: (Array.isArray(m.spuren) ? m.spuren : []).map((s) => ({
      ...s,
      kette: ketteSauber(s && s.kette),
    })),
    tempo: tempoSauber(m.tempo),
    ...(m.tempoKarte ? { tempoKarte: JSON.parse(JSON.stringify(m.tempoKarte)) } : {}),
    ...(m.renderMaster ? { renderMaster: JSON.parse(JSON.stringify(m.renderMaster)) } : {}),
    ...(m.projektMaster ? { projektMaster: JSON.parse(JSON.stringify(m.projektMaster)) } : {}),
    masterDb: dbSauber(m.masterDb, 0),
    marken: (Array.isArray(m.marken) ? m.marken : []).map((k) => ({ ...k })),
    regionen: (Array.isArray(m.regionen) ? m.regionen : []).map((r) => ({ ...r })),
    // Abschnitte reist die Fläche nur mit; geändert werden sie in der Engine. Ohne
    // diese Zeile fiele die Liste bei der ersten Clipbewegung heraus.
    gruppen: (Array.isArray(m.gruppen) ? m.gruppen : []).map((g) => ({ ...g })),
    clips: m.clips.map((c) => ({ ...c })),
  };
  // Zwei Felder, die nur da sind, wenn es etwas zu tragen gibt: die gespeicherte
  // Genauigkeit von Tempo und Master (`roh`) und die Clips, die die Fläche nicht zeigen
  // kann (`durchgereicht`).
  if (m.roh) neu.roh = { ...m.roh };
  if (Array.isArray(m.durchgereicht) && m.durchgereicht.length) neu.durchgereicht = [...m.durchgereicht];
  // Der Rohstand der Clips, die die Fläche nicht lesen kann — auch die leere Liste: Sie ist
  // das ausdrückliche Verwerfen und muss jede Kopie überleben, sonst käme der Rohstand mit dem
  // nächsten Sichern zurück.
  if (Array.isArray(m.reparatur)) neu.reparatur = m.reparatur.map((e) => ({ ...e }));
  // Dasselbe für Marker und Regionen.
  if (Array.isArray(m.markenAussen) && m.markenAussen.length) neu.markenAussen = [...m.markenAussen];
  if (Array.isArray(m.regionenAussen) && m.regionenAussen.length) neu.regionenAussen = [...m.regionenAussen];
  if (m.rohListen) neu.rohListen = { ...m.rohListen };
  return neu;
}

/** Gibt es diese Spur? */
function gueltigeSpur(m, i) {
  return Array.isArray(m?.spuren) && Number.isInteger(i) && i >= 0 && i < m.spuren.length;
}

/**
 * Ändert einzelne Felder einer Spur.
 *
 * Nimmt genau die sieben bekannten Felder entgegen; alles andere wird
 * stillschweigend nicht übernommen. Ein neues Modell, wie jede Operation.
 *
 * @param {object} teilfelder `{name?, farbe?, db?, pan?, stumm?, solo?, hoehe?}`
 * @returns {object|null} `null`, wenn es diese Spur nicht gibt.
 */
export function spurSetzen(m, i, teilfelder) {
  if (!gueltigeSpur(m, i)) return null;
  const neu = kopie(m);
  const alt = neu.spuren[i];
  const q = teilfelder && typeof teilfelder === 'object' ? teilfelder : {};
  // Was ausdrücklich gestellt wird, verliert seinen gespeicherten Wert: Wer den
  // Pegel zieht, hat 0,1 dB gemeint und nicht den Rohwert dahinter. Alles, was dieser
  // Aufruf nicht anfasst — das Panorama beim Stummschalten —, behält ihn.
  let gespeichert = alt.roh;
  for (const feld of Object.keys(SPUR_ROH)) {
    if (feld in q) gespeichert = rohOhne(gespeichert, feld);
  }
  neu.spuren[i] = spurSauber({
    name: 'name' in q ? q.name : alt.name,
    farbe: 'farbe' in q ? q.farbe : alt.farbe,
    db: 'db' in q ? q.db : alt.db,
    pan: 'pan' in q ? q.pan : alt.pan,
    stumm: 'stumm' in q ? q.stumm === true : alt.stumm,
    solo: 'solo' in q ? q.solo === true : alt.solo,
    hoehe: 'hoehe' in q ? q.hoehe : alt.hoehe,
    kette: 'kette' in q ? q.kette : alt.kette,
    // Eingefroren stellt hier niemand: Es bleibt, wie die Sicht es nannte.
    eingefroren: alt.eingefroren,
    roh: gespeichert,
  }, i);
  return neu;
}

/**
 * Ist diese Spur eingefroren? Sie klingt dann nur über ihren Stem.
 *
 * @param {object} m Die Fläche.
 * @param {number} i Die Spurnummer.
 */
export function spurEingefroren(m, i) {
  return Array.isArray(m && m.spuren) && Number.isInteger(i) && m.spuren[i] !== undefined
    && m.spuren[i].eingefroren === true;
}

/**
 * Der Satz, wenn jemand eine eingefrorene Spur bearbeiten will: Bearbeiten heisst Auftauen — und die
 * Fläche sagt es, statt still zu verweigern. `null`, wenn die Spur nicht eingefroren ist.
 */
export function eingefrorenSatz(m, i) {
  if (!spurEingefroren(m, i)) return null;
  return `Spur ${i + 1} ist eingefroren — sie klingt nur über ihren Stem. Zum Bearbeiten erst auftauen (Bahn der Spur, „Auftauen“)`;
}

/**
 * Der Satz, der die Regler einer eingefrorenen Spur als unwirksam erklärt: Pegel, Panorama und Kette stecken
 * schon im Stem, und die Engine nimmt für die Spur die neutrale Stufe — ein Zug am Fader klänge also nicht, und
 * nach dem Auftauen gälte er plötzlich für die Originale. Darum sind die Regler gedämpft und gesperrt, und dieser
 * Satz sagt, warum.
 *
 * Ein eigener Satz neben `eingefrorenSatz`, nicht dessen Wiederholung: Der sagt, dass sich der Stem nicht
 * anfassen lässt; dieser sagt, was am Kopf der Spur nichts mehr bewirkt.
 *
 * @param {object} m Die Fläche.
 * @param {number} i Die Spurnummer.
 */
export function eingefrorenReglerSatz(m, i) {
  if (!spurEingefroren(m, i)) return null;
  return `Spur ${i + 1} ist eingefroren — Pegel, Panorama und Kette stecken im Stem. Zum Ändern erst auftauen`;
}

/**
 * Ändert einen Teil der Kette einer Spur.
 *
 * Zwei Ebenen tief zusammengeführt, weil `kette` zwei Untergruppen hat: Wer nur `{
 * isolator: { tief: 0 } }` schickt, will Mitte und Hoch behalten.
 *
 * @param {object} teil `{isolator?: {tief?,mitte?,hoch?}, filter?: {art?,wert?,resonanz?}}`
 * @returns {object|null} `null`, wenn es diese Spur nicht gibt.
 */
export function spurKette(m, i, teil) {
  if (!gueltigeSpur(m, i)) return null;
  const alt = ketteSauber(m.spuren[i].kette);
  const q = teil && typeof teil === 'object' ? teil : {};
  return spurSetzen(m, i, {
    kette: {
      isolator: { ...alt.isolator, ...(q.isolator || {}) },
      filter: { ...alt.filter, ...(q.filter || {}) },
    },
  });
}

/** Schaltet die Spur stumm — oder wieder laut. */
export function spurStumm(m, i) {
  if (!gueltigeSpur(m, i)) return null;
  return spurSetzen(m, i, { stumm: !m.spuren[i].stumm });
}

/**
 * Schaltet Solo an dieser Spur.
 *
 * Additiv, und das ist die eigentliche Entscheidung. Mehrere Spuren dürfen
 * zugleich solo stehen: Additiv ist die einzige Geste, die derselbe Klick
 * vollständig zurücknimmt.
 */
export function spurSolo(m, i, exklusiv = false) {
  if (!gueltigeSpur(m, i)) return null;
  const neu = kopie(m);
  if (!exklusiv) {
    neu.spuren[i].solo = !neu.spuren[i].solo;
    return neu;
  }
  const stehtAllein = neu.spuren.every((s, k) => (k === i) === (s.solo === true));
  for (let k = 0; k < neu.spuren.length; k += 1) {
    neu.spuren[k].solo = !stehtAllein && k === i;
  }
  return neu;
}

/**
 * Nimmt jedes Solo zurück.
 *
 * Der Ausweg aus dem Fall, der sonst eine halbe Stunde Suchen kostet: Eine
 * Spur steht solo, sie ist weit heruntergerollt, und alles andere schweigt.
 */
export function soloAlleAus(m) {
  const neu = kopie(m);
  for (const s of neu.spuren) s.solo = false;
  return neu;
}

/**
 * Hängt unten eine weitere Spur an.
 *
 * Unten und nirgendwo sonst. Eine Spur in der Mitte einzuschieben würde jeden `clip.spur` darunter um eins verschieben
 * — der Index in der Liste ist die Spurnummer, es gibt also keine Kennung, hinter der sich das verstecken liesse.
 *
 * @returns {object|null} `null` ab `SPUREN_MAX` — mehr Spuren machen die
 * Fläche unlesbar, und ein stilles Nichtstun sähe aus wie ein Fehler.
 */
export function spurHinzu(m) {
  if (!m || !Array.isArray(m.spuren) || m.spuren.length >= SPUREN_MAX) return null;
  const neu = kopie(m);
  const hoehe = neu.spuren[0]?.hoehe;
  const gemeinsam = neu.spuren.length > 0 && neu.spuren.every((s) => s.hoehe === hoehe);
  neu.spuren.push(spurSauber(gemeinsam ? { hoehe } : null, neu.spuren.length));
  return neu;
}

/**
 * Nimmt die letzte Spur weg — und nur, wenn sie leer ist.
 *
 * 1. Eine mittlere zu entfernen hiesse, jeden Clip darunter um eine Spur nach oben
 *    zu rücken — die Liste trägt keine Kennung, ihr Index ist die Spurnummer.
 * 2. Nur wenn sie leer ist.
 *
 * @returns {object|null} `null`, wenn nichts wegzunehmen ist. Die
 * Oberfläche sperrt den Knopf dann und sagt im Titel, warum.
 */
export function spurWeg(m) {
  if (!m || !Array.isArray(m.spuren) || m.spuren.length <= 1) return null;
  const letzte = m.spuren.length - 1;
  if (!Array.isArray(m.clips)) return null;
  if (m.clips.some((c) => c.spur === letzte)) return null;
  const neu = kopie(m);
  neu.spuren.pop();
  return neu;
}

/**
 * Stellt die Spur von Platz `von` auf Platz `nach` — mit allem, was an ihr hängt.
 *
 * Der Platz ist die Spurnummer, und darum genügt es nicht, die Liste umzustellen: Jede Zahl im Modell, die einen
 * Platz meint, wird nachgeführt — `spur` an jedem Clip, an jedem Abschnitt und an jedem Clip, den die Fläche nur
 * durchreicht. Die Spur selbst zieht als ganzes Objekt um: Name, Farbe, Pegel, Panorama, Höhe, Stumm, Solo, die Kette
 * aus Isolator und Filter, das Kennzeichen „eingefroren“ und ihre gespeicherte Genauigkeit (`roh`).
 *
 * @returns {object|null} `null`, wenn es einen der Plätze nicht gibt oder die Spur schon dort steht.
 */
export function spurVerschieben(m, von, nach) {
  if (!gueltigeSpur(m, von) || !gueltigeSpur(m, nach) || von === nach) return null;
  const neu = kopie(m);
  const mitPlatz = neu.spuren.map((spur, alterPlatz) => ({ spur, alterPlatz }));
  const [gezogen] = mitPlatz.splice(von, 1);
  mitPlatz.splice(nach, 0, gezogen);
  neu.spuren = mitPlatz.map(({ spur, alterPlatz }, platz) => {
    if (alterPlatz !== platz && spur.name === spurVorgabeName(alterPlatz)) spur.name = spurVorgabeName(platz);
    return spur;
  });
  for (const c of neu.clips) c.spur = spurPlatzNach(c.spur, von, nach);
  for (const g of neu.gruppen) g.spur = spurPlatzNach(g.spur, von, nach);
  if (Array.isArray(neu.durchgereicht)) {
    neu.durchgereicht = neu.durchgereicht.map((c) => (c && typeof c === 'object' && Number.isInteger(c.spur)
      ? { ...c, spur: spurPlatzNach(c.spur, von, nach) }
      : c));
  }
  return neu;
}

/**
 * Setzt den Summenpegel der Fläche.
 *
 * Ein Skalar, kein Objekt — es gibt genau einen Master, und ein
 * Namensraum für ein einziges Feld wäre Vorrat. Er läuft auf derselben
 * Skala wie jeder Spurfader (`DB_MIN` bis `DB_MAX` aus `pegel.js`), und
 * `dbSauber` klemmt ihn dort hinein: Zwei Dezibelskalen in einer Fläche
 * wären zwei Wahrheiten.
 *
 * @returns {object} Neues Modell, wie bei jeder Operation.
 */
export function masterSetzen(m, db) {
  const neu = kopie(m);
  neu.masterDb = dbSauber(db, 0);
  const gespeichert = rohOhne(neu.roh, 'masterDb');
  if (gespeichert) neu.roh = gespeichert;
  else delete neu.roh;
  return neu;
}

/** Das Ende eines Clips auf der Zeitachse, in Takten. */
function ende(c) {
  return rund(c.startTakt + c.laengeTakte);
}

/**
 * Wie weit überlappen sich zwei Clips derselben Spur? In Takten, 0 heisst
 * kein Kontakt.
 *
 * Auf verschiedenen Spuren immer 0: Zwei Clips, die sich nicht hören
 * können, überlappen nicht — sie liegen nur untereinander.
 */
export function ueberlappung(a, b) {
  if (!a || !b || a.spur !== b.spur) return 0;
  const frueh = a.startTakt <= b.startTakt ? a : b;
  const spaet = frueh === a ? b : a;
  return Math.max(0, rund(ende(frueh) - spaet.startTakt));
}

/**
 * Ob die Berührung von `a` und `b` dieselbe ist wie die von `c` und `d` — dieselbe Strecke, nicht nur
 * dieselbe Länge.
 *
 * Zwei Berührungen gleicher Länge an verschiedenen Stellen sind verschiedene Berührungen: Ein Clip, der 0,03
 * Takte in den Nachbarn *rechts* ragte und nach einem Zug 0,03 Takte in einen *links* ragt, hat eine neue
 * geschaffen. Wer „gleich“ an der Länge allein festmachte, hielte sie für vorhanden und liesse sie durch.
 */
function beruehrungGleich(a, b, c, d) {
  const strecke = (x, y) => {
    if (ueberlappung(x, y) <= 0) return null;
    return [Math.max(x.startTakt, y.startTakt), Math.min(ende(x), ende(y))];
  };
  const links = strecke(a, b);
  const rechts = strecke(c, d);
  if (links === null || rechts === null) return links === rechts;
  return links[0] === rechts[0] && links[1] === rechts[1];
}

/**
 * Was an der Lage zweier Clips derselben Spur nicht stimmt — oder `null`.
 *
 * Die vier Invarianten, in dieser Reihenfolge geprüft:
 *
 * @param {object} m Die Fläche.
 * @returns {string|null} Der Grund, oder `null` wenn die Lage geht.
 */
function lageKlage(m, a, b, lesend = false) {
  const ue = ueberlappung(a, b);
  if (ue <= 0) return null;
  const grenze = beruehrungMinTakte(m && m.tempo);
  if (ue < grenze && !lesend) {
    return `beruehren sich nur um ${ue} Takte, weniger als ${grenze}`;
  }
  if (ue > a.laengeTakte / 2 || ue > b.laengeTakte / 2) {
    return `liegen um ${ue} Takte zu tief aufeinander `
      + `(hoechstens die halbe Laenge beider, also `
      + `${Math.min(a.laengeTakte, b.laengeTakte) / 2})`;
  }
  const frueh = a.startTakt <= b.startTakt ? a : b;
  const spaet = frueh === a ? b : a;
  if (ende(spaet) <= ende(frueh)) {
    return 'liegen ineinander - der spaetere Clip wird verschluckt';
  }
  return null;
}

/**
 * Die wirksame Hüllkurve eines Clips an beiden Kanten — der Zwilling von
 * `wirksame_fades()` in `engine/src/schnitt.rs`.
 *
 * Es gibt kein gespeichertes Crossfade-Feld. Der Crossfade ist die Überlappung
 * mit dem Nachbarn; eine zweite Zahl daneben wäre eine zweite Wahrheit über
 * dieselbe Zeitspanne, und sie liefe auseinander, sobald jemand einen Clip zieht.
 *
 * @returns {object|null} `{ einTakte, einArt, einKante, ausTakte, ausArt,
 * ausKante }` — oder `null`, wenn es den Clip nicht gibt.
 */
export function wirksameFades(m, clipId) {
  const i = stelle(m, clipId);
  if (i < 0) return null;
  const c = m.clips[i];
  const w = {
    einTakte: c.einblendTakte,
    einArt: c.einblendKurve || 'linear',
    einKante: 'frei',
    ausTakte: c.ausblendTakte,
    ausArt: c.ausblendKurve || 'linear',
    ausKante: 'frei',
  };
  for (const n of m.clips) {
    if (n.id === c.id) continue;
    if (n.stumm === true) continue;
    const ue = ueberlappung(c, n);
    if (ue <= 0) continue;
    // Links oder rechts?
    if (n.startTakt < c.startTakt) {
      w.einTakte = ue;
      w.einArt = c.einblendKurve || 'equalPower';
      w.einKante = 'ueberlappt';
    } else {
      w.ausTakte = ue;
      w.ausArt = n.einblendKurve || 'equalPower';
      w.ausKante = 'ueberlappt';
    }
  }
  return w;
}

/**
 * Alle Überblendungen der Fläche — was die Oberfläche zeichnen muss.
 *
 * Je Paar ein Eintrag mit den beiden Kennungen, der Spur, dem Fenster in
 * Takten und seiner Länge. Aus derselben Rechnung wie `wirksameFades`,
 * damit gezeichnet wird, was auch klingt.
 *
 * @returns {Array<object>} `{ frueh, spaet, spur, vonTakt, bisTakt, takte }`
 */
export function ueberlappungen(m) {
  const liste = [];
  if (!m || !Array.isArray(m.clips)) return liste;
  for (let i = 0; i < m.clips.length; i += 1) {
    for (let j = i + 1; j < m.clips.length; j += 1) {
      const a = m.clips[i];
      const b = m.clips[j];
      const takte = ueberlappung(a, b);
      if (takte <= 0) continue;
      const frueh = a.startTakt <= b.startTakt ? a : b;
      const spaet = frueh === a ? b : a;
      liste.push({
        frueh: frueh.id,
        spaet: spaet.id,
        spur: a.spur,
        vonTakt: spaet.startTakt,
        bisTakt: ende(frueh),
        takte,
      });
    }
  }
  return liste;
}

// ── Nähte: neutrales Teilen und gewollte Nahtbearbeitung
//
// Jede Clipkante bekommt im Bounce die 5-ms-Mindesthülle; an einer neuen Naht liefe damit das
// linke Stück in 5 ms auf null und das rechte in 5 ms herauf — ein Pegelloch. Darum braucht die
// Engine die Auskunft, welche Naht neutral ist.

/**
 * Die drei Arten, wie zwei direkte Nachbarn einer Spur aneinanderliegen.
 */
export const NAHT_KLASSEN = ['innen', 'getrennt', 'crossfade'];

/**
 * Wie weit die Quellstelle des rechten Stücks von der Fortsetzung des linken abweichen darf,
 * in Quellsekunden — ein Wert für Fläche und Engine.
 *
 * `quelleStartS` und die Quellspanne stehen auf `NACHKOMMA_S` = 6 Stellen: beide Rundungen
 * und die des rechten Stücks zusammen sind höchstens 1,5e-6 s.
 */
export const NAHT_QUELLE_TOL_S = 2e-6;

/** Was zwei Stücke gleich haben müssen, damit ihre Naht neutral sein kann — in der Reihenfolge der Begründung. */
function behandlungAnders(m, a, b) {
  const anders = [];
  if (clipGain(a) !== clipGain(b)) anders.push('pegel');
  if (clipDehnung(a, m.tempo) !== clipDehnung(b, m.tempo) || JSON.stringify(warpAktiveFelder(a).warpKontext?.punkte) !== JSON.stringify(warpAktiveFelder(b).warpKontext?.punkte)) anders.push('warp');
  if (m.tempoKarte && !anders.includes('warp')) {
    const A=warpAbbildung(a,m,clipDehnung(a,m)),B=warpAbbildung(b,m,clipDehnung(b,m));
    if (A && B && A.kontext.punkte.some((p,i) => Math.abs(A.ausgabe(p.quelleS)-B.ausgabe(B.kontext.punkte[i].quelleS)) > 1e-10)) anders.push('warp');
  }
  if (a.polaritaet !== b.polaritaet) anders.push('polaritaet');
  if (a.versatzMs !== b.versatzMs) anders.push('zeitlage');
  if (a.tonhoeheHalbtoene !== b.tonhoeheHalbtoene || a.tonhoeheModus !== b.tonhoeheModus) {
    anders.push('tonhoehe');
  }
  return anders;
}

/**
 * Die Naht zwischen zwei direkten Nachbarn derselben Spur (`a` beginnt nicht nach `b`).
 *
 * @returns {{spur: number, links: string, rechts: string, takt: number, klasse: string,
 *   grund: string|null, luecke: number, ueberlappung: number, quelleSprungS: number|null,
 *   blende: boolean}}
 */
function nahtZwischen(m, a, b) {
  const ue = ueberlappung(a, b);
  const luecke = rund(b.startTakt - ende(a));
  const naht = {
    spur: a.spur,
    links: a.id,
    rechts: b.id,
    takt: b.startTakt,
    klasse: 'getrennt',
    grund: null,
    luecke,
    ueberlappung: ue,
    quelleSprungS: null,
    blende: false,
  };
  if (ue > 0) {
    // Die Überlappung gewinnt, die gesetzten Blenden ruhen (`wirksameFades`).
    naht.klasse = 'crossfade';
    return naht;
  }
  naht.blende = a.ausblendTakte > 0 || b.einblendTakte > 0;
  if (luecke !== 0) {
    naht.grund = 'luecke';
    return naht;
  }
  if (a.pfad !== b.pfad) {
    naht.grund = 'quelle';
    return naht;
  }
  const sprung = b.quelleStartS - (a.quelleStartS + clipQuelleSpanneS(a, m));
  naht.quelleSprungS = Math.round(sprung * 1e9) / 1e9;
  if (Math.abs(sprung) > NAHT_QUELLE_TOL_S) {
    naht.grund = 'quelle';
    return naht;
  }
  if (behandlungAnders(m, a, b).length) {
    naht.grund = 'behandlung';
    return naht;
  }
  naht.klasse = 'innen';
  return naht;
}

/**
 * Alle Nähte der Fläche: je Spur die direkten Nachbarn in der Reihenfolge ihres Beginns —
 * dieselbe Nachbarschaft wie `reihe.windows(2)` in `wirksame_fades` (`engine/src/schnitt.rs`),
 * damit Fläche und Engine über dieselben Paare reden.
 *
 * Gleich beginnende Clips ordnet die Kennung — in der Engine gilt die Eingabereihenfolge; beide
 * Fälle liegen ausserhalb dessen, was das Modell zulässt (der spätere endet später).
 *
 * @returns {Array<object>} `{ spur, links, rechts, takt, klasse, grund, luecke, ueberlappung,
 * quelleSprungS, blende }` je Naht, sortiert nach Spur und Lage. `klasse` ist eine aus
 * {@link NAHT_KLASSEN}; `grund` sagt bei `getrennt`, was fehlt (`luecke`, `quelle`, `behandlung`);
 * `blende` heisst: an dieser Naht ist von Hand eine Blende gesetzt — sie bleibt, was sie ist.
 */
export function naehte(m) {
  const liste = [];
  if (!m || !Array.isArray(m.clips)) return liste;
  const jeSpur = new Map();
  for (const c of m.clips) {
    if (!jeSpur.has(c.spur)) jeSpur.set(c.spur, []);
    jeSpur.get(c.spur).push(c);
  }
  for (const spur of [...jeSpur.keys()].sort((x, y) => x - y)) {
    const reihe = jeSpur.get(spur).slice()
      .sort((x, y) => x.startTakt - y.startTakt || (x.id < y.id ? -1 : (x.id > y.id ? 1 : 0)));
    for (let i = 0; i + 1 < reihe.length; i += 1) liste.push(nahtZwischen(m, reihe[i], reihe[i + 1]));
  }
  return liste;
}

/**
 * Was „Schnitt hören" meint: genau die Naht (oder Nähte) des letzten Schnitts und der
 * Bereich um sie — nicht „irgendwo in der Nähe" und nicht die Auswahl von jetzt.
 *
 * Der Schnitt (`teilenPlan`) nennt die Kennungen seiner neuen rechten Stücke; die Nähte, die er gemacht hat,
 * sind die, deren rechtes Stück eine davon ist — so ergibt sich die Spurmenge des Schnitts aus dem
 * Modell und nicht aus dem, was gerade gewählt ist. Gespielt wird auf dem gewöhnlichen Weg (dieselbe
 * Wiedergabe, dasselbe Routing wie die ganze Fläche).
 *
 * @param {{stelle: number, neue: string[]}} schnitt Stelle in Takten und Kennungen der neuen rechten Stücke.
 * @param {number} luftTakte Wie weit vor und hinter der Stelle, in Takten.
 * @returns {{stelle: number, vonTakt: number, bisTakt: number, spuren: number[], naehte: object[]}|null}
 * `null`, wenn es keinen Schnitt gibt oder seine Stelle keine Zahl ist.
 */
export function schnittHoerplan(m, schnitt, luftTakte) {
  const stelle = rund(schnitt && typeof schnitt.stelle === 'number' ? schnitt.stelle : NaN);
  if (!Number.isFinite(stelle)) return null;
  const luft = Number.isFinite(luftTakte) && luftTakte > 0 ? luftTakte : 0;
  const neue = new Set(Array.isArray(schnitt && schnitt.neue) ? schnitt.neue : []);
  const gemacht = naehte(m).filter((n) => neue.has(n.rechts));
  return {
    stelle,
    vonTakt: Math.max(0, rund(stelle - luft)),
    bisTakt: rund(stelle + luft),
    spuren: [...new Set(gemacht.map((n) => n.spur))].sort((a, b) => a - b),
    naehte: gemacht,
  };
}

/**
 * Findet den Clip mit dieser Kennung.
 * @returns {number} Index, oder -1.
 */
function stelle(m, id) {
  return m.clips.findIndex((c) => c.id === id);
}

// ── Die Kollisionsregel
//
// Was geschieht, wenn ein Clip beim Ablegen einen Nachbarn nur um weniger als eine Überblendung
// überlappt? (unter einem Sechzehntel Takt ist es ein verrutschter Zug, kein Crossfade.)

/** „An die Kante rücken“ — die Vorgabe. */
export const KOLLISION_RUECKEN = 'ruecken';
/** „Absagen“ — die Ablage geht nicht, und die Fläche nennt den Grund. */
export const KOLLISION_ABSAGEN = 'absagen';
/** Die zwei Regeln, in der Reihenfolge der Auswahl. */
export const KOLLISIONSREGELN = [KOLLISION_RUECKEN, KOLLISION_ABSAGEN];

let kollisionsregel = KOLLISION_RUECKEN;

/** Stellt die Regel. Etwas anderes als eine der zwei gilt als die Vorgabe. */
export function setzeKollisionsregel(regel) {
  kollisionsregel = KOLLISIONSREGELN.includes(regel) ? regel : KOLLISION_RUECKEN;
  return kollisionsregel;
}

/** Die Regel, die gerade gilt. */
export function kollisionsregelLesen() {
  return kollisionsregel;
}

/** Sekunden als Millisekunden mit deutschem Komma: „3,2 ms“. */
function msDe(s) {
  return `${(s * 1000).toFixed(1).replace('.', ',')} ms`;
}

/**
 * Der Satz zu einem Rücken: Clipname, Nachbar und Weg in ms.
 *
 * @param {object} m Das Modell, das `clipSetzen` geliefert hat (es trägt `gerueckt`).
 * @returns {string|null} `null`, wenn nichts gerückt wurde.
 */
export function kollisionsText(m) {
  const g = m && m.gerueckt;
  if (!g || !Array.isArray(g.wege) || !g.wege.length) return null;
  const erster = g.wege[0];
  const ms = msDe(takteInSekunden(erster.takte, m.tempo));
  const grenze = BERUEHRUNG_MIN_S;
  const mehr = g.wege.length > 1
    ? `; danach noch an ${g.wege.length - 1} weitere Kante${g.wege.length === 2 ? '' : 'n'}`
    : '';
  // Beim Kürzen rückt die Kante, nicht der Clip: „die rechte Kante von ‚Bass‘ ist … gerückt“.
  const was = erster.kante === 'rechts'
    ? `die rechte Kante von „${g.name}“ ist um ${ms} an den Anfang von „${erster.nachbar}“ gerückt`
    : `„${g.name}“ ist um ${ms} an die Kante von „${erster.nachbar}“ gerückt`;
  return `${was} — sie hätten sich nur um ${ms} überlappt, eine Überblendung beginnt bei ${msDe(grenze)}${mehr}`;
}

/**
 * Der Grund, warum die Regel „Absagen“ eine Ablage ablehnt — mit der Überlappung in ms und der Grenze. `null`,
 * wenn dieser Clip an dieser Stelle keinen Nachbarn nur knapp überlappt. Unter „An die Kante rücken“ nennt
 * derselbe Satz, warum auch das Rücken nicht geht.
 *
 * @param {object} m Die Fläche.
 * @param {object} clip Der Clip, wie er abgelegt werden soll (Kennung, Spur, Anfang, Länge, Name).
 */
export function kollisionsKlage(m, clip) {
  if (!m || !Array.isArray(m.clips) || !clip) return null;
  const neuer = { ...clip, startTakt: rund(Number(clip.startTakt)), laengeTakte: rund(Number(clip.laengeTakte)) };
  const vorher = m.clips.find((c) => c.id === neuer.id) || null;
  const grenze = beruehrungMinTakte(m.tempo);
  for (const c of m.clips) {
    if (c.id === neuer.id) continue;
    const ue = ueberlappung(c, neuer);
    if (ue <= 0 || ue >= grenze) continue;
    if (vorher && beruehrungGleich(c, vorher, c, neuer)) continue;
    // Der Schluss sagt, welche Regel gilt: Unter „Absagen“ ist es die Regel; unter „An die Kante rücken“
    // kommt dieser Satz nur, wenn auch das Rücken nicht geht (der Clip stieße an einen anderen Nachbarn oder an
    // den Rand), und dann wäre „Die Regel ‚Absagen‘ legt ihn nicht ab“ gelogen.
    const schluss = kollisionsregel === KOLLISION_ABSAGEN
      ? 'Die Regel „Absagen“ legt ihn nicht ab'
      : 'Auch an die Kante rücken geht hier nicht — der Platz reicht nicht';
    return `„${neuer.name || neuer.pfad || 'Clip'}“ überlappt „${c.name}“ nur um ${msDe(takteInSekunden(ue, m.tempo))} — `
      + `eine Überblendung beginnt bei ${msDe(BERUEHRUNG_MIN_S)}. ${schluss}`;
  }
  return null;
}

/**
 * Legt einen Clip ab.
 *
 * Es wird nichts verdrängt. Das ist der Unterschied zum Blatt, und er ist Absicht: Im Raster darf eine
 * Kachel eine andere wegschieben, weil dort keine Zeit vergeht.
 *
 * @param {boolean} [lesend] Nur für `lesen()`: ein Clip des Dokuments, kein Befehl.
 * @param {object|null} [erbt] Der Clip, dessen Lage dieser hier erbt — beim Teilen das Original: Ein
 *   Stück, das mit dem Ende des Originals auch dessen Berührung mit dem Nachbarn dahinter übernimmt, hat sie
 *   nicht neu geschaffen. Ohne `erbt` gilt, wer schon unter derselben Kennung liegt.
 * @returns {object|null} Neues Modell, oder `null` wenn es nicht passt.
 */
export function clipSetzen(m, clip, lesend = false, erbt = null) {
  if (!clip || typeof clip.id !== 'string' || !clip.id) return null;
  if (typeof clip.pfad !== 'string' || !clip.pfad) return null;

  // `m.spuren.length`, nicht `m.spuren`. Seit v2 ist das Feld eine
  // Liste; ein Vergleich gegen die Liste selbst wäre immer falsch.
  const spur = Math.round(clip.spur);
  if (!Number.isFinite(spur) || spur < 0 || spur >= m.spuren.length) return null;

  const lokal = !!warpKontextVon(clip);
  const start = lokal ? clip.startTakt : rund(clip.startTakt);
  const laenge = lokal ? clip.laengeTakte : rund(clip.laengeTakte);
  const min = laengeMinTakte(m.tempo);
  if (!Number.isFinite(start) || start < 0) return null;
  if (!Number.isFinite(laenge) || (lesend ? laenge <= 0 : laenge < min)) return null;
  if (start + laenge > TAKTE_MAX) return null;
  if (!lesend && clip.warp === true && warpKontextVon(clip)) {
    try { warpAbbildung(clip,m,clipDehnung(clip,m)); } catch { return null; }
  }

  // Die Blenden werden hier geklemmt, und die AUSblende weicht zuerst.
  //
  // Der Fall, für den das gebaut ist, ist das Kürzen: Wer einen acht Takte langen
  // Clip mit zwei Takten Ein- und zwei Takten Ausblende auf drei Takte zieht, hat
  // vier Takte Blende auf drei Takten Clip.
  let ein = blendeSauber(clip.einblendTakte);
  if (ein > laenge) ein = laenge;
  let aus = blendeSauber(clip.ausblendTakte);
  if (ein + aus > laenge) aus = rund(laenge - ein);

  const neuer = {
    id: clip.id,
    ...(clip.analyseHerkunft ? {analyseHerkunft:JSON.parse(JSON.stringify(clip.analyseHerkunft))} : {}),
    ...(Object.hasOwn(clip, 'stumm') ? { stumm: clip.stumm === true } : {}),
    ...(Object.hasOwn(clip, 'farbe') ? { farbe: Number.isInteger(clip.farbe) && clip.farbe >= 0 && clip.farbe < SPUR_FARBEN ? clip.farbe : null } : {}),
    pfad: clip.pfad,
    name: typeof clip.name === 'string' && clip.name ? clip.name : clip.pfad,
    spur,
    startTakt: start,
    laengeTakte: laenge,
    // Wo im Quellmaterial der Clip beginnt. Getrennt von `startTakt`:
    // Das eine sagt, wann er klingt, das andere, was von ihm klingt.
    quelleStartS: Number.isFinite(clip.quelleStartS) && clip.quelleStartS > 0
      ? (lokal ? clip.quelleStartS : rund(clip.quelleStartS)) : 0,
    // Wie lang die Quelldatei ist, in Sekunden. 0 heisst „unbekannt".
    dauerS: Number.isFinite(clip.dauerS) && clip.dauerS > 0
      ? rund(clip.dauerS) : 0,
    // Polarität und Zeitlage. Beide wirken in der Engine an einer Stelle für
    // Bounce und Abspielkopf; die Fläche trägt sie nur weiter.
    polaritaet: clip.polaritaet === true,
    versatzMs: Number.isFinite(clip.versatzMs) ? clip.versatzMs : 0,
    // Nach dem Rendern steht hier 0.
    tonhoeheHalbtoene: Number.isFinite(clip.tonhoeheHalbtoene) ? clip.tonhoeheHalbtoene : 0,
    tonhoeheModus: clip.tonhoeheModus === 'dauer' ? 'dauer' : 'geschwindigkeit',
    ...(Object.hasOwn(clip,'warpMarker') ? {warpMarker:JSON.parse(JSON.stringify(clip.warpMarker))} : {}),
    ...(Object.hasOwn(clip,'warpKontext') ? {warpKontext:clip.warpKontext?JSON.parse(JSON.stringify(clip.warpKontext)):null} : {}),
    ...(typeof clip.warpHinweis==='string' ? {warpHinweis:clip.warpHinweis} : {}),
    // Der Pegel dieses Clips, in Dezibel. Er löst das lineare `gain` aus v1 ab,
    // und zwar nur im Modell: Auf dem Draht bleibt `clips[].gain` linear und
    // unverändert, `nutzlast()` rechnet beim Absenden um.
    db: clipDbSauber(clip),
    // Ein- und Ausblende, in Takten. Warum nicht in Sekunden, steht im
    // Kopf dieser Datei: Die ganze Fläche misst in Takten, und eine Blende
    // soll beim Tempowechsel musikalisch bleiben.
    einblendTakte: ein,
    ausblendTakte: aus,
    // ── Das Beatgrid des Quelltracks
    //
    // Der Clip trägt es selbst, er fragt nicht die Bibliothek. Genau
    // wie `dauerS`: Eine gesicherte Fläche muss ohne Bibliotheksantwort
    // zeichnen können, und ein Clip, dessen Striche erst nach dem
    // `bibliothek`-Ereignis erscheinen, wäre eine Fläche, die beim Öffnen
    // zweimal anders aussieht.
    ankerS: Number.isFinite(clip.ankerS) && clip.ankerS >= 0
      ? rundS(clip.ankerS) : 0,
    intervallS: Number.isFinite(clip.intervallS) && clip.intervallS > 0
      ? rundS(clip.intervallS) : 0,
    schlaegeJeTakt: Number.isInteger(clip.schlaegeJeTakt)
      && clip.schlaegeJeTakt > 0 && clip.schlaegeJeTakt <= 16
      ? clip.schlaegeJeTakt : SCHLAEGE_JE_TAKT,
    // Ob die Eins dieses Clips rastet. Vorgabe: ja — wer nichts anfasst, bekommt,
    // was er meint.
    ankerAn: clip.ankerAn !== false,
    // Ob dieser Clip auf das Projekttempo gedehnt wird.
    //
    // Vorgabe: an, aber nur wenn es etwas nuetzt.
    warp: typeof clip.warp === 'boolean'
      ? clip.warp
      : warpVorgabe(clip, m ? m.tempo : TEMPO_VORGABE),
    // Die Kurvenform je Kante, und leer heisst automatisch.
    //
    // Sie wird nicht geklemmt wie die Länge daneben, weil es nichts zu klemmen gibt:
    // Eine Kurve ist eine Form, keine Strecke.
    einblendKurve: kurveSauber(clip.einblendKurve),
    ausblendKurve: kurveSauber(clip.ausblendKurve),
  };

  // Die gespeicherte Genauigkeit reist mit. Beim Lesen wird sie aus dem Dokument
  // erfasst; bei jedem anderen Aufruf nur weitergereicht, und nur, soweit sie noch
  // zu dem Wert gehört, den dieser Aufruf daraus gemacht hat.
  const roh = lesend
    ? rohErfassen(CLIP_ROH, clip, neuer)
    : rohUebernehmen(CLIP_ROH, clip.roh, neuer);
  if (roh) neuer.roh = roh;

  const neu = kopie(m);
  const alt = stelle(neu, neuer.id);
  // Nur eine neue Berührung ist eine Handbewegung. Wer einen Clip nur anders einstellt (Pegel,
  // Name, Blende, Warp) oder an seiner anderen Kante zieht, legt ihn dort nicht neu ab.
  const vorher = alt >= 0 ? neu.clips[alt] : erbt;
  const bestehend = (c) => vorher !== null && beruehrungGleich(c, vorher, c, neuer);
  // Bearbeiten heisst Auftauen: Auf eine eingefrorene Spur kommt kein Clip, und ein Clip, der auf einer
  // liegt, wird nicht verändert. Gelesen wird sie trotzdem (`lesend`).
  if (!lesend && (spurEingefroren(m, neuer.spur) || (vorher && spurEingefroren(m, vorher.spur)))) return null;
  if (alt >= 0) neu.clips.splice(alt, 1);

  // Eine Überlappung unter einem Sechzehntel — die Kollisionsregel entscheidet.
  //
  // Drei Samples Überlappung sind ein verrutschter Zug und keine Absicht; eine Überblendung von
  // dieser Länge wäre ein Knacken mit Anlauf.
  const wege = [];
  const darfRuecken = !lesend && kollisionsregel === KOLLISION_RUECKEN;
  const beruehrungMin = beruehrungMinTakte(m.tempo);
  for (const c of darfRuecken ? neu.clips : []) {
    const ue = ueberlappung(c, neuer);
    if (ue <= 0 || ue >= beruehrungMin || bestehend(c)) continue;
    const davor = neuer.startTakt;
    neuer.startTakt = neuer.startTakt >= c.startTakt
      ? ende(c)
      : Math.max(0, rund(c.startTakt - neuer.laengeTakte));
    wege.push({ nachbar: c.name, nachbarId: c.id, takte: rund(Math.abs(neuer.startTakt - davor)) });
  }

  if (neu.clips.some((c) => lageKlage(m, c, neuer, lesend || bestehend(c)))) return null;
  neu.clips.push(neuer);
  // Nur das Ergebnis dieses Aufrufs trägt die Auskunft: `kopie` nimmt sie nicht mit, die nächste
  // Änderung am Modell ist also wieder ohne.
  if (wege.length) neu.gerueckt = { id: neuer.id, name: neuer.name, wege };
  return neu;
}

/**
 * Verschiebt einen Clip — auf eine andere Spur, an eine andere Stelle.
 *
 * @param {number} teilung Rasterstufe; 0 heisst frei (Alt gedrückt).
 * @returns {object|null} Neues Modell, oder `null` wenn es nicht passt.
 */
export function clipVerschieben(m, id, spur, startTakt, teilung = 1) {
  const i = stelle(m, id);
  if (i < 0) return null;
  const c = m.clips[i];
  return clipSetzen(m, {
    ...c,
    spur,
    startTakt: Math.max(0, raste(startTakt, teilung)),
  });
}

// ── Eine Gruppe verschieben

/**
 * Das Delta einer Gruppe, an der ganzen Gruppe begrenzt.
 *
 * Zeit: Der früheste Clip darf nicht vor Takt 0, der späteste nicht über
 * `TAKTE_MAX`. Spuren: Der oberste darf nicht über die erste, der unterste nicht
 * unter die letzte Spur.
 *
 * @returns {{dTakt:number, dSpur:number}}
 */
export function gruppeBegrenzen(m, ids, dTakt, dSpur = 0) {
  const dt = Number(dTakt);
  const ds = Number(dSpur);
  const roh = {
    dTakt: Number.isFinite(dt) ? rund(dt) : 0,
    dSpur: Number.isFinite(ds) ? Math.round(ds) : 0,
  };
  if (!m || !Array.isArray(m.clips) || !Array.isArray(m.spuren)) return roh;
  const wunsch = new Set(Array.isArray(ids) ? ids : []);
  const ziele = m.clips.filter((c) => wunsch.has(c.id));
  if (!ziele.length) return roh;
  const frueh = Math.min(...ziele.map((c) => c.startTakt));
  const spaet = Math.max(...ziele.map((c) => ende(c)));
  const oben = Math.min(...ziele.map((c) => c.spur));
  const unten = Math.max(...ziele.map((c) => c.spur));
  // `0 - x` und nicht `-x`: Bei `x === 0` ergäbe das ein negatives Null, das
  // `Object.is` von der Null unterscheidet und als „−0" in einer Meldung stünde.
  return {
    dTakt: rund(klemme(roh.dTakt, 0 - frueh, TAKTE_MAX - spaet)) + 0,
    dSpur: klemme(roh.dSpur, 0 - oben, m.spuren.length - 1 - unten) + 0,
  };
}

/**
 * Die Rechnung hinter der Gruppenverschiebung — ein Entwurf, ein Urteil.
 *
 * @returns {{modell: object}|{klage: string}} Entweder die neue Fläche oder
 *   der Grund der Absage; nie beides, nie ein halbes Ergebnis.
 */
function verschiebenRechnen(m, ids, dTakt, dSpur) {
  if (!m || !Array.isArray(m.clips) || !Array.isArray(m.spuren)) return { klage: 'es gibt keine Fläche' };
  const wunsch = new Set(Array.isArray(ids) ? ids : []);
  if (!wunsch.size) return { klage: 'es ist nichts gewählt' };
  // Eine unbekannte Kennung ist ein ungültiges Ziel, und ein ungültiges Ziel
  // verändert nichts — dieselbe Regel wie beim Ripple.
  const bekannt = new Set(m.clips.map((c) => c.id));
  for (const id of wunsch) {
    if (!bekannt.has(id)) return { klage: 'einen der gewählten Clips gibt es nicht mehr' };
  }
  const dt = Number(dTakt);
  const ds = Number(dSpur);
  if (!Number.isFinite(dt) || !Number.isFinite(ds)) return { klage: 'die Verschiebung ist keine Zahl' };
  const dT = rund(dt);
  const dS = Math.round(ds);

  // Der Entwurf behält die Reihenfolge der Liste (anders als `clipVerschieben`, das den Clip ans Ende hängt) und
  // ändert an jedem Ziel genau zwei Felder.
  const entwurf = m.clips.map((c) => (
    wunsch.has(c.id)
      ? { ...c, startTakt: rund(c.startTakt + dT), spur: c.spur + dS }
      : { ...c }
  ));

  // Jedes Ziel für sich: auf der Fläche, auf einer Spur, die es gibt.
  for (const c of entwurf) {
    if (!wunsch.has(c.id)) continue;
    // Eine eingefrorene Spur verliert und bekommt keinen Clip: weder der Stem zieht weg, noch zieht ein
    // Clip auf sie — erst auftauen.
    const vorherige = m.clips.find((k) => k.id === c.id);
    const gesperrt = [c.spur, vorherige ? vorherige.spur : -1].find((i) => spurEingefroren(m, i));
    if (gesperrt !== undefined) return { klage: eingefrorenSatz(m, gesperrt) };
    if (c.startTakt < 0) return { klage: `"${c.name}" käme vor den Anfang der Fläche zu liegen` };
    if (c.startTakt + c.laengeTakte > TAKTE_MAX) {
      return { klage: `"${c.name}" käme hinter Takt ${TAKTE_MAX} zu liegen` };
    }
    if (c.spur < 0 || c.spur >= m.spuren.length) {
      return { klage: `"${c.name}" käme auf Spur ${c.spur + 1}, die es nicht gibt` };
    }
  }

  // Der Gesamtentwurf wird als Ganzes geprüft — alle Paare derselben Spur, an
  // denen mindestens ein Ziel beteiligt ist. Die Reihenfolge der Paare ist die der
  // Liste, nicht die der Auswahl: Der Grund hängt nicht davon ab, in welcher Folge
  // man wählte.
  const paarKlage = gruppenPaareKlage(m, entwurf, (c) => wunsch.has(c.id));
  if (paarKlage) return { klage: paarKlage };

  const neu = kopie(m);
  neu.clips = entwurf;
  return { modell: neu };
}

/**
 * Die Paare derselben Spur, an denen ein Ziel beteiligt ist. `null`, wenn kein Paar stört, sonst der Satz
 * (`gruppenKlage`).
 *
 * @param {object} m Die Fläche vor der Änderung.
 * @param {object[]} entwurf Alle Clips nach der Änderung.
 * @param {(c: object) => boolean} istZiel Ob ein Clip des Entwurfs zur Gruppe gehört.
 * @param {boolean} [zielZuerst] Der Satz nennt den Clip der Gruppe vor seinem Nachbarn (beim Einfügen: der eingefügte
 * Clip, „welcher Clip, welcher Nachbar“) — sonst die Reihenfolge der Liste.
 * @returns {string|null}
 */
function gruppenPaareKlage(m, entwurf, istZiel, zielZuerst = false) {
  for (let i = 0; i < entwurf.length; i += 1) {
    for (let j = i + 1; j < entwurf.length; j += 1) {
      const a = entwurf[i];
      const b = entwurf[j];
      if (a.spur !== b.spur) continue;
      if (!istZiel(a) && !istZiel(b)) continue;
      // Beide Ziele: dasselbe Delta, dieselbe Spurverschiebung. (Nicht „gleiche Überlappungslänge“: Ein
      // Ziel, das auf der anderen Seite eines Nachbarn mit derselben Länge hineinragt, hat eine neue
      // Berührung geschaffen.)
      const geerbt = istZiel(a) && istZiel(b);
      const grund = lageKlage(m, a, b, geerbt);
      if (grund) return zielZuerst && istZiel(b) && !istZiel(a) ? gruppenKlage(m, b, a, grund) : gruppenKlage(m, a, b, grund);
    }
  }
  return null;
}

/**
 * Der Satz zur Absage einer Gruppe, wenn zwei Clips sich nach der Verschiebung stören.
 *
 * Eine knappe Berührung (unter einem Sechzehntel Takt) nennt die Überlappung in ms und die Grenze wie die
 * Absage des Einzelclips unter „Absagen“ — und sagt dazu, warum die Gruppe auch unter „An die Kante rücken“
 * nicht rückt: Ein einzelner Clip an die Kante zu stossen bräche das gemeinsame Delta. Jeden anderen Grund
 * (zu tief, ineinander) nennt `lageKlage`.
 */
function gruppenKlage(m, a, b, grund) {
  const ue = ueberlappung(a, b);
  if (ue > 0 && ue < beruehrungMinTakte(m.tempo)) {
    return `„${a.name}“ überlappt „${b.name}“ nur um ${msDe(takteInSekunden(ue, m.tempo))} — `
      + `eine Überblendung beginnt bei ${msDe(BERUEHRUNG_MIN_S)}. `
      + 'Eine Gruppe rückt nie an eine Kante, ihr Abstand bleibt';
  }
  return `"${a.name}" und "${b.name}" ${grund}`;
}

/**
 * Verschiebt eine Gruppe von Clips um ein gemeinsames Delta — alles oder
 * nichts.
 *
 * @param {object} m Die Fläche.
 * @param {string[]} ids Die Ziele; Reihenfolge und doppelte Kennungen ändern
 *   nichts.
 * @param {number} dTakt Um wie viele Takte (frei, nicht gerastet: Wer rasten
 *   will, rastet vorher und reicht das Delta herein).
 * @param {number} [dSpur] Um wie viele Spuren.
 * @returns {object|null} Die neue Fläche, oder `null`; den Grund nennt
 *   `verschiebenKlage`.
 */
export function clipsVerschieben(m, ids, dTakt, dSpur = 0) {
  const r = verschiebenRechnen(m, ids, dTakt, dSpur);
  return r.klage ? null : r.modell;
}

/**
 * Warum `clipsVerschieben` ablehnt — oder `null`, dann geht es.
 *
 * Beide rufen dieselbe Rechnung; ihre Antworten können nicht
 * auseinanderlaufen.
 *
 * @returns {string|null}
 */
export function verschiebenKlage(m, ids, dTakt, dSpur = 0) {
  return verschiebenRechnen(m, ids, dTakt, dSpur).klage ?? null;
}

/**
 * Kürzt oder verlängert einen Clip an seiner rechten Kante.
 *
 * Die linke Kante bleibt dabei, wo sie ist.
 */
export function clipKuerzen(m, id, laengeTakte, teilung = RASTER_FEIN) {
  const i = stelle(m, id);
  if (i < 0) return null;
  const c = m.clips[i];
  let laenge = Math.max(laengeMinTakte(m.tempo), raste(laengeTakte, teilung));
  // Wer die rechte Kante zieht, verschiebt nicht den Clip. Stösst die Kante um weniger als eine
  // Überblendung in den Nachbarn rechts, gilt die Kollisionsregel an der Kante: „An die Kante
  // rücken“ legt sie an den Anfang des Nachbarn (der Clip bleibt, wo er liegt, und das Modell
  // vermerkt es); „Absagen“ lässt `clipSetzen` ablehnen.
  const wunsch = laenge;
  let letzter = null;
  if (kollisionsregel === KOLLISION_RUECKEN) {
    // Jede Runde verkürzt die Länge strikt, also endet die Schleife; ein Stück unter der Mindestlänge
    // lehnt `clipSetzen` ab.
    const beruehrungMin = beruehrungMinTakte(m.tempo);
    for (let runde = 0; runde <= m.clips.length; runde += 1) {
      let bewegt = false;
      for (const n of m.clips) {
        if (n.id === c.id || n.spur !== c.spur || !(n.startTakt > c.startTakt)) continue;
        const ue = ueberlappung(n, { ...c, laengeTakte: laenge });
        if (ue <= 0 || ue >= beruehrungMin || ue === ueberlappung(n, c)) continue;
        laenge = rund(n.startTakt - c.startTakt);
        letzter = n;
        bewegt = true;
      }
      if (!bewegt) break;
    }
  }
  const neu = clipSetzen(m, warpAusschnitt(c, { laengeTakte: laenge }, m, clipDehnung(c,m)));
  // Kürzen verschiebt den Clip nie. Geriet die Kante so weit nach links, dass der Clip ganz in der knappen
  // Berührung mit seinem Vorgänger läge, rückte `clipSetzen` ihn — den ganzen Clip — hinter dessen Ende: Das
  // ist kein Kürzen mehr.
  if (neu && neu.clips.find((x) => x.id === c.id).startTakt !== c.startTakt) return null;
  if (neu && letzter) {
    neu.gerueckt = {
      id: c.id,
      name: c.name,
      wege: [{ nachbar: letzter.name, nachbarId: letzter.id, takte: rund(wunsch - laenge), kante: 'rechts' }],
    };
  }
  return neu;
}

/**
 * Kürzt oder verlängert einen Clip an seiner linken Kante.
 *
 * Das Ende bleibt, und der Ton bleibt liegen. Wandert die Kante nach rechts,
 * beginnt der Clip später und sein Ausschnitt in der Quelle um genau so viel
 * später.
 *
 * @param {object} m Die Fläche.
 * @param {string} id Der Clip.
 * @param {number} startTakt Wohin die linke Kante soll, auf der Zeitachse.
 * @param {number} [teilung] Rasterstufe; 0 = frei.
 * @returns {object|null} Die neue Fläche — dieselbe, wenn die Kante schon
 * dort steht — oder `null`, wenn es den Clip nicht gibt oder die Lage
 * nicht geht.
 */
export function clipKuerzenLinks(m, id, startTakt, teilung = RASTER_FEIN) {
  const i = stelle(m, id);
  if (i < 0) return null;
  const c = m.clips[i];
  const wunsch = Number(startTakt);
  if (!Number.isFinite(wunsch)) return null;
  const lokal = !!warpKontextVon(c);
  const endeTakt = c.startTakt + c.laengeTakte;
  const dehnung = clipDehnung(c, m);
  // Das Ende bleibt: mindestens die Mindestlänge muss stehen bleiben.
  let start = Math.min(Math.max(0, raste(wunsch, teilung)), endeTakt - laengeMinTakte(m.tempo));
  // Mehr Quelle gibt es links nicht. Der lokale Takt, an dem die Quelle bei 0 beginnt, ist die Grenze.
  const quellAnfang = c.startTakt + warpTaktBeiQuelle(c, 0, m, dehnung);
  if (start < quellAnfang) start = Math.min(Math.max(0, quellAnfang), c.startTakt);
  // Der Vorgänger auf derselben Spur: eine knappe Berührung legt die Kante an sein Ende.
  let letzter = null;
  if (kollisionsregel === KOLLISION_RUECKEN && start < c.startTakt) {
    const beruehrungMin = beruehrungMinTakte(m.tempo);
    for (const n of m.clips) {
      if (n.id === c.id || n.spur !== c.spur || !(n.startTakt < c.startTakt)) continue;
      const ue = ueberlappung(n, { ...c, startTakt: start, laengeTakte: endeTakt - start });
      if (ue <= 0 || ue >= beruehrungMin || ue === ueberlappung(n, c)) continue;
      const kante = n.startTakt + n.laengeTakte;
      if (kante > start) { start = Math.min(kante, c.startTakt); letzter = n; }
    }
  }
  if (!lokal) start = rund(start);
  const delta = start - c.startTakt;
  if (delta === 0) return m;
  // Der Quellanfang wandert um genau die Quellzeit, die `delta` Takte an dieser Stelle verbrauchen.
  const spanne = clipQuelleSpanneS({ ...c, startTakt: Math.min(start, c.startTakt), laengeTakte: Math.abs(delta) }, m);
  const quelleStartS = lokal && c.warp === true
    ? Math.max(0, warpQuelleBei(c, delta, m, dehnung))
    : Math.max(0, rund(c.quelleStartS + Math.sign(delta) * spanne));
  const neu = clipSetzen(m, warpAusschnitt(c, {
    ...c,
    startTakt: start,
    laengeTakte: lokal ? endeTakt - start : rund(endeTakt - start),
    quelleStartS,
  }, m, dehnung, delta), false, c);
  if (!neu) return null;
  const danach = neu.clips.find((x) => x.id === c.id);
  // Das Ende hat sich nicht bewegt.
  if (!danach || rund(danach.startTakt + danach.laengeTakte) !== rund(endeTakt)) return null;
  if (letzter) {
    neu.gerueckt = {
      id: c.id,
      name: c.name,
      wege: [{ nachbar: letzter.name, nachbarId: letzter.id, takte: rund(start - Math.max(0, raste(wunsch, teilung))), kante: 'links' }],
    };
  }
  return neu;
}

/**
 * Setzt den Pegel eines Clips.
 *
 * Der dritte Regler auf derselben Skala — Spurfader, Master und Clip laufen alle
 * von `DB_MIN` bis `DB_MAX`, und `dbSauber` klemmt alle drei dort hinein.
 *
 * Der Weg über `clipSetzen` ist Absicht: Er prüft die Lage gleich mit,
 * und ein Clip, der nur seinen Pegel ändert, kann dabei nicht anstossen.
 *
 * @returns {object|null} `null`, wenn es diesen Clip nicht gibt.
 */
export function clipPegel(m, id, db) {
  const i = stelle(m, id);
  if (i < 0) return null;
  const c = m.clips[i];
  // Der gespeicherte Wert fällt weg, auch wenn er zum neuen Modellwert noch „passte": Ein
  // Clip mit +12 dB hat den Modellwert +6 (der Anschlag des Faders), und wer ausdrücklich
  // +6 stellt, will +6, nicht die +12, die der Rohwert danach weiter ergäbe.
  return clipSetzen(m, { ...c, db: dbSauber(db, 0), roh: rohOhne(c.roh, 'db') });
}

/**
 * Gibt einem Clip einen Namen.
 *
 * Leer heisst „wieder wie die Datei“. Der Vorgabename eines Clips ist sein Pfad (`clipSetzen`; die Engine benennt Clips
 * ohne Namen ebenso, `migration.rs`), und die Fläche zeigt dann den Dateinamen (`clipAnzeigeName`).
 *
 * @param {object} m Die Fläche.
 * @param {string} id Der Clip.
 * @param {string} name Der neue Name.
 * @returns {object|null} die neue Fläche, dieselbe, wenn sich nichts ändert — oder `null`, wenn es den Clip nicht gibt oder
 * die Fläche ihn nicht verändern lässt.
 */
export function clipUmbenennen(m, id, name) {
  const i = stelle(m, id);
  if (i < 0) return null;
  const c = m.clips[i];
  const roh = typeof name === 'string' ? anzeigeName(name, CLIP_NAME_MAX) : '';
  if (roh === clipAnzeigeName(c)) return m;
  return clipSetzen(m, { ...c, name: roh || c.pfad });
}

/** Stumm und Farbe sind Eigenschaften des Clips; Pegel und Spur bleiben erhalten. */
export function clipEigenschaften(m, id, teil) {
  const c = m.clips.find(c => c.id === id);
  if (!c) return null;
  return clipSetzen(m, { ...c,
    ...(Object.hasOwn(teil, 'stumm') ? { stumm: teil.stumm === true } : {}),
    ...(Object.hasOwn(teil, 'farbe') ? { farbe: teil.farbe } : {}),
  });
}

/**
 * Der Pegel, den dieser Clip spielt, in dB: der gespeicherte Wert, solange er noch zum
 * Modellwert gehört (dieselbe Regel wie beim Sichern, `rohWert`), geklemmt auf die Skala
 * des Clips (`DB_MIN` bis `CLIP_DB_MAX`).
 *
 * Der Modellwert `c.db` ist die Reglerstellung (−60 bis +6, ein Zehntel); dieser Wert ist
 * das, was in der Datei steht und was Abspielkopf und Export spielen. Ein Clip, den die
 * Pegel-Klappe auf +12 dB normalisiert hat, steht im Modell auf +6 und spielt +12.
 */
export function clipDbGespielt(c) {
  const d = Number(rohWert(CLIP_ROH, 'db', c));
  if (!Number.isFinite(d)) return 0;
  return klemme(d, DB_MIN, CLIP_DB_MAX);
}

/**
 * Liegt der gespielte Pegel über der Skala des Reglers (+6 dB)? Dann zeigt die Fläche die
 * Zahl und sagt es, statt eine Reglerstellung zu behaupten, die den Pegel nicht trifft.
 */
export function clipUeberSkala(c) {
  return clipDbGespielt(c) > DB_MAX;
}

/**
 * Der lineare Faktor, den die Fläche an die Engine schickt (`clips[].gain`): aus dem gespielten
 * Pegel, von exakter Stille bei `DB_MIN` bis `CLIP_DB_MAX`. Die eine Umrechnung für
 * Abspielkopf und Export (`nutzlast()` in `schnitt.js` ruft sie).
 */
export function clipGain(c) {
  return dbZuLinear(clipDbGespielt(c), CLIP_DB_MAX);
}

/**
 * Der Schnappschuss einer Spur: alles, was ihren Klang bestimmt.
 *
 * Kennungen und Namen gehören nicht dazu: Zwei Clips, die nur anders heißen, klingen gleich.
 *
 * @param {object} m Die Fläche.
 * @param {number} i Die Spurnummer.
 * @returns {{tempo: number, spur: object, clips: object[]}}
 */
export function spurSchnappschuss(m, i) {
  const alle = [
    ...(Array.isArray(m && m.clips) ? m.clips : []),
    ...(Array.isArray(m && m.durchgereicht) ? m.durchgereicht : []),
  ].filter((c) => c && c.spur === i);
  const s = Array.isArray(m && m.spuren) && m.spuren[i] ? m.spuren[i] : {};
  const zahl = (x, vorgabe = 0) => (Number.isFinite(x) ? x : vorgabe);
  const tempo = tempoSauber(m && m.tempo);
  return {
    tempo,
    ...(m.tempoKarte ? {tempoKarte:JSON.parse(JSON.stringify(m.tempoKarte))} : {}),
    spur: {
      db: zahl(s.db),
      pan: zahl(s.pan),
      stumm: s.stumm === true,
      solo: s.solo === true,
      kette: s.kette ?? null,
    },
    clips: alle.map((c) => ({
      pfad: String(c.pfad ?? ''),
      stumm: c.stumm === true,
      startTakt: zahl(c.startTakt),
      laengeTakte: zahl(c.laengeTakte),
      quelleStartS: zahl(c.quelleStartS),
      db: zahl(c.db),
      polaritaet: c.polaritaet === true,
      versatzMs: zahl(c.versatzMs),
      tonhoeheHalbtoene: zahl(c.tonhoeheHalbtoene),
      tonhoeheModus: c.tonhoeheModus === 'dauer' ? 'dauer' : 'geschwindigkeit',
      einblendTakte: zahl(c.einblendTakte),
      ausblendTakte: zahl(c.ausblendTakte),
      einblendKurve: typeof c.einblendKurve === 'string' ? c.einblendKurve : '',
      ausblendKurve: typeof c.ausblendKurve === 'string' ? c.ausblendKurve : '',
      warp: c.warp === true,
      // Der wirkende Faktor: Er hängt von Gitter, Tempo und Schalter ab und ist, was der Bounce bekommt.
      dehnung: zahl(clipDehnung(c, tempo), 1),
      ...warpAktiveFelder(c),
    })),
  };
}

/**
 * Setzt Ein- und Ausblende eines Clips, in Takten.
 *
 * Hier wird abgelehnt, nicht geklemmt — anders als in `clipSetzen`, und der
 * Unterschied ist Absicht. `clipSetzen` liest fremde Daten (eine Datei, den
 * Speicher, einen gekürzten Clip) und heilt, was es findet; diese Funktion nimmt
 * einen ausdrücklichen Befehl entgegen.
 *
 * @returns {object|null} `null`, wenn es den Clip nicht gibt oder die Werte
 * nicht passen.
 */
export function clipBlende(m, id, ein, aus) {
  const i = stelle(m, id);
  if (i < 0) return null;
  const c = m.clips[i];
  const e = Number(ein);
  const a = Number(aus);
  if (!Number.isFinite(e) || !Number.isFinite(a) || e < 0 || a < 0) return null;
  // Gerundet wird vor dem Vergleich.
  const eGerundet = rund(e);
  const aGerundet = rund(a);
  if (rund(eGerundet + aGerundet) > c.laengeTakte) return null;
  return clipSetzen(m, {
    ...c,
    einblendTakte: eGerundet,
    ausblendTakte: aGerundet,
  });
}

/**
 * Setzt die Kurvenform einer Clipkante.
 *
 * Hier wird abgelehnt, nicht geheilt — dieselbe Aufteilung wie bei
 * `clipBlende` darüber: `clipSetzen` liest fremde Daten und repariert, was
 * es findet; diese Funktion nimmt einen ausdrücklichen Befehl entgegen. Ein
 * Tippfehler im Kurvennamen, der stillschweigend zu „automatisch" würde,
 * sähe aus, als hätte es geklappt.
 *
 * @param {'ein'|'aus'} seite Welche Kante.
 * @param {string} kurve Einer aus `KURVEN`, oder `KURVE_AUTO`.
 * @returns {object|null} `null`, wenn es den Clip, die Seite oder die Kurve
 * nicht gibt.
 */
export function clipKurve(m, id, seite, kurve) {
  const i = stelle(m, id);
  if (i < 0) return null;
  if (seite !== 'ein' && seite !== 'aus') return null;
  if (kurve !== KURVE_AUTO && !KURVEN.includes(kurve)) return null;
  return clipSetzen(m, {
    ...m.clips[i],
    [`${seite}blendKurve`]: kurve,
  });
}

/**
 * Teilt einen Clip an einer Stelle in zwei.
 *
 * Die Handlung, nach der ein Schnittprogramm heisst. Kürzen ist auch kein
 * Ersatz: Es wirft das Hintere weg, statt es zu behalten.
 *
 * @param {number} taktAbsolut Schnittstelle auf der Zeitachse, nicht im Clip.
 * @param {number} teilung Rasterstufe; 0 (frei) ist die Vorgabe. Wer rasten
 *   will, rastet vorher — die Oberfläche tut genau das (`rasteAuf`).
 * @returns {object|null} Neues Modell, oder `null` wenn dort nicht zu teilen ist.
 *   Warum sagt `teilKlage()` für die Mindestlänge und die Blenden, und zwar
 *   mit denselben Zahlen — der Aufrufer soll es weitersagen können, statt still
 *   einen Knopf grau zu machen. Liegt es an der Lage zu einem Nachbarn (ein
 *   Stück, das zu tief in eine Überblendung geriete), kennt `teilKlage` es nicht:
 *   Das sagt `teilenPlan()`, die Zielfunktion der Fläche.
 */
export function clipTeilen(m, id, taktAbsolut, neueId, teilung = 0) {
  const i = stelle(m, id);
  if (i < 0) return null;
  if (typeof neueId !== 'string' || !neueId || stelle(m, neueId) >= 0) return null;

  const c = m.clips[i];
  const min = laengeMinTakte(m.tempo);
  const schnitt = warpKontextVon(c) && !teilung ? Number(taktAbsolut) : raste(Number(taktAbsolut), teilung);
  const { links, rechts, vorne, hinten } = teilStuecke(m, c, schnitt, neueId);
  // Beide Stücke müssen ein Stück bleiben. Ein Schnitt auf der Kante
  // gäbe eines mit Länge 0, und das ist kein Clip, sondern ein Verlust.
  if (!(links >= min) || !(rechts >= min)) return null;
  // Und der Verlauf einer gesetzten Blende wird nicht geteilt.
  if (huellenKlage(m, c, links, rechts)) return null;

  const erst = clipSetzen(m, vorne);
  if (!erst) return null;
  // Das hintere Stück erbt die Lage des Originals: Eine Berührung des Originals mit dem Nachbarn
  // dahinter geht mit dem Ende auf das Stück über, und die Regel „An die Kante rücken“ schöbe es sonst um
  // genau diese Überlappung nach links — ein Schnitt, der Ton verschiebt.
  return clipSetzen(erst, hinten, false, c);
}

/**
 * Warum ein Schnitt den Verlauf einer gesetzten Blende teilen würde — oder `null`.
 *
 * Liegt die Schnittstelle innerhalb der Einblende oder der Ausblende, hat jedes der zwei Stücke nur
 * noch einen Teil davon, und eine Blende gibt es nur an einer Kante: Bei einem Schnitt in der
 * Ausblende verlöre das linke Stück den Anfang ihres Abfalls, das rechte finge bei vollem Pegel an und
 * fiele dann in kürzerer Zeit. Ein neutraler Schnitt erhält sie oder sagt ab.
 *
 * @param {number} links Länge des linken Stücks in Takten.
 * @param {number} rechts Länge des rechten Stücks in Takten.
 */
function huellenKlage(m, c, links, rechts) {
  const w = wirksameFades(m, c.id);
  if (w.einKante === 'frei' && c.einblendTakte > 0 && rund(c.einblendTakte - links) > 0) {
    return `der Schnitt liegt in der Einblende (bis Takt ${rund(c.startTakt + c.einblendTakte + 1)}) - `
      + 'erst die Blende kürzen oder dahinter schneiden';
  }
  if (w.ausKante === 'frei' && c.ausblendTakte > 0 && rund(c.ausblendTakte - rechts) > 0) {
    return `der Schnitt liegt in der Ausblende (ab Takt ${rund(ende(c) - c.ausblendTakte + 1)}) - `
      + 'erst die Blende kürzen oder davor schneiden';
  }
  return null;
}

/**
 * Die zwei Stücke eines Schnitts — eine Stückelung für jeden Weg zum Teilen.
 *
 * `clipTeilen` (ein Clip, Stück für Stück gegen die Nachbarn geprüft) und
 * `teilenPlan` (alle Ziele zugleich, als ganzer Entwurf geprüft) bauen ihre Stücke
 * hier.
 *
 * Es sind Rohstücke: Sie gehen danach durch `clipSetzen`, das Rundung und
 * Blendenklemmung besorgt.
 *
 * @returns {{links:number, rechts:number, vorne:object, hinten:object}}
 */
function teilStuecke(m, c, schnitt, neueId) {
  const lokal = !!warpKontextVon(c);
  const links = lokal ? schnitt - c.startTakt : rund(schnitt - c.startTakt);
  const rechts = lokal ? c.laengeTakte - links : rund(c.laengeTakte - links);
  return {
    links,
    rechts,
    // Die Blenden gehen an die Kanten, die es noch gibt. Die vordere Hälfte behält die
    // Einblende und verliert die Ausblende, die hintere umgekehrt — an der frischen
    // Schnittkante steht auf beiden Seiten keine.
    vorne: warpAusschnitt(c, { laengeTakte: links, ausblendTakte: 0, ausblendKurve: KURVE_AUTO }, m, clipDehnung(c,m)),
    hinten: warpAusschnitt(c, {
      ...c,
      id: neueId,
      startTakt: lokal ? c.startTakt + links : rund(c.startTakt + links),
      laengeTakte: rechts,
      // Wie viel Quelle das vordere Stueck verbraucht - mit Tempo-Angleich weniger
      // als seine Laenge auf der Flaeche. `takteInSekunden` allein liesse das hintere
      // Stueck um genau die Dehnung zu spaet einsetzen.
      quelleStartS: lokal && c.warp === true ? warpQuelleBei(c,links,m,clipDehnung(c,m)) : rund(c.quelleStartS
        + clipQuelleSpanneS({ ...c, laengeTakte: links }, m)),
      einblendTakte: 0,
      einblendKurve: KURVE_AUTO,
      // Polarität, Zeitlage und Tonhöhe reisen mit: `...c` oben nimmt sie vom
      // Ursprung, und die Engine liest sie beim Sichern aus der Sicht — der rechte Teil
      // klingt wie der linke.
    }, m, clipDehnung(c,m), links),
  };
}

/**
 * Warum an dieser Stelle nicht geteilt werden kann — oder `null`.
 *
 * Sie sagt, warum „teilen" grau ist. `clipTeilen` liefert `null`, und `null`
 * ist keine Auskunft.
 *
 * @returns {string|null} Der Grund in einem Satz, oder `null` — dann geht es.
 */
export function teilKlage(m, id, taktAbsolut) {
  const i = stelle(m, id);
  if (i < 0) return 'diesen Clip gibt es nicht';
  const c = m.clips[i];
  const schnitt = rund(Number(taktAbsolut));
  if (!Number.isFinite(schnitt)) return 'die Stelle ist keine Zahl';
  const min = laengeMinTakte(m.tempo);
  const links = rund(schnitt - c.startTakt);
  const rechts = rund(c.laengeTakte - links);
  if (links <= 0 || rechts <= 0) {
    return `die Einfügestelle liegt nicht in "${c.name}" — dort ist nichts zu teilen`;
  }
  const ms = (t) => Math.round(takteInSekunden(t, m.tempo) * 1000);
  const minMs = Math.round(LAENGE_MIN_S * 1000);
  if (links < min) return `das linke Stück wäre ${ms(links)} ms lang, mindestens sind ${minMs} ms`;
  if (rechts < min) return `das rechte Stück wäre ${ms(rechts)} ms lang, mindestens sind ${minMs} ms`;
  return huellenKlage(m, c, links, rechts);
}

// ── Teilen: eine Zielfunktion für Vorschau, Knopf und Schnitt
//
// Eine Funktion rechnet, und alle drei lesen ihr Ergebnis:
//
// die Vorschau (Zahl der Ziele), der Knopf (die Klage) und der Schnitt (das
// Modell).

/** Die drei Wirkbereiche des Teilens, in der Reihenfolge, in der das Band sie zeigt. */
export const TEIL_WIRKUNGEN = ['auswahl', 'spur', 'alle'];

/**
 * Plant einen Schnitt an einer Stelle — und rechnet ihn, ohne etwas zu ändern.
 *
 * Ein Entwurf, ein Urteil (wie `clipsRipple`): Die Stücke aller Ziele werden
 * zugleich gebaut und als Ganzes geprüft, nicht Clip für Clip gegen einen
 * Zwischenzustand.
 *
 * @param {object} m Die Fläche.
 * @param {number} stelleTakt Wo geschnitten wird, in Takten.
 * @param {'auswahl'|'spur'|'alle'} wirkung Welche Clips gemeint sind.
 * @param {object} [kontext]
 * @param {string[]} [kontext.auswahl] Die gewählten Kennungen.
 * @param {number|null} [kontext.spur] Die Spur der Marke — für `spur` und für den
 * Rückfall von `auswahl`.
 * @param {boolean} [kontext.bahnZuerst] Ob der Rückfall bei leerer Auswahl die Spur
 * der Marke bevorzugt (`T`) oder alles unter der Stelle nimmt (`S`).
 * @param {string} [kontext.idBasis] Vorsilbe der neuen Kennungen, wie bei
 * `clipsEinfuegen`: Eine reine Funktion würfelt nicht.
 * @returns {{
 * stelle: number, wirkung: string,
 * ziele: string[], spuren: number[],
 * neue: Array<{von: string, id: string}>,
 * gewaehlt: number, ausserhalb: number,
 * klage: string|null, modell: object|null
 * }} `modell` ist genau dann gesetzt, wenn `klage` `null` ist.
 */
export function teilenPlan(m, stelleTakt, wirkung, kontext = {}) {
  const k = kontext && typeof kontext === 'object' ? kontext : {};
  const idBasis = typeof k.idBasis === 'string' && k.idBasis ? k.idBasis : 'teil';
  const antwort = (klage, teil = {}) => ({
    stelle: 0,
    wirkung,
    ziele: [],
    spuren: [],
    neue: [],
    gewaehlt: 0,
    ausserhalb: 0,
    klage,
    modell: null,
    ...teil,
  });
  if (!TEIL_WIRKUNGEN.includes(wirkung)) return antwort(`„${wirkung}“ ist kein Wirkbereich`);
  if (!m || !Array.isArray(m.clips) || !Array.isArray(m.spuren)) return antwort('es gibt keine Fläche');
  const s = rund(Number(stelleTakt));
  if (!Number.isFinite(s)) return antwort('die Stelle ist keine Zahl');

  // Dieselbe Rundung wie `teilKlage`: Eine Stelle, die dort „nicht im
  // Clip" heisst, ist hier kein Ziel — sonst nennte der Knopf einen Clip,
  // den der Schnitt dann doch nicht anfasst.
  const drin = (c) => rund(s - c.startTakt) > 0 && rund(ende(c) - s) > 0;
  const gewaehlteIds = new Set(
    (Array.isArray(k.auswahl) ? k.auswahl : []).filter((id) => stelle(m, id) >= 0),
  );
  const bahn = Number.isInteger(k.spur) && k.spur >= 0 && k.spur < m.spuren.length ? k.spur : null;
  const gewaehlt = gewaehlteIds.size;

  let ziele;
  if (wirkung === 'alle') {
    ziele = m.clips.filter(drin);
  } else if (wirkung === 'spur') {
    if (bahn === null) return antwort('keine Spur gewählt — erst in eine Spur klicken', { stelle: s });
    ziele = m.clips.filter((c) => drin(c) && c.spur === bahn);
  } else if (gewaehlt) {
    ziele = m.clips.filter((c) => drin(c) && gewaehlteIds.has(c.id));
  } else {
    const aufBahn = k.bahnZuerst === true && bahn !== null
      ? m.clips.filter((c) => drin(c) && c.spur === bahn)
      : [];
    ziele = aufBahn.length ? aufBahn : m.clips.filter(drin);
  }
  const ausserhalb = wirkung === 'auswahl' && gewaehlt ? gewaehlt - ziele.length : 0;
  const spuren = [...new Set(ziele.map((c) => c.spur))].sort((a, b) => a - b);
  const meldung = (klage, teil = {}) => antwort(klage, {
    stelle: s, ziele: ziele.map((c) => c.id), spuren, gewaehlt, ausserhalb, ...teil,
  });
  const gefroren = ziele.find((c) => spurEingefroren(m, c.spur));
  if (gefroren) return meldung(eingefrorenSatz(m, gefroren.spur));

  if (!ziele.length) {
    if (wirkung === 'auswahl' && gewaehlt) {
      return meldung(`kein gewählter Clip liegt an dieser Stelle (${gewaehlt} gewählt)`);
    }
    if (wirkung === 'spur') return meldung(`auf Spur ${bahn + 1} liegt an dieser Stelle kein Clip`);
    return meldung('an dieser Stelle liegt kein Clip');
  }

  // Jedes Ziel für sich: Mindestlänge (`teilKlage` sagt es in Millisekunden).
  // Der erste Grund wird genannt, die übrigen gezählt.
  const hindernisse = ziele
    .map((c) => ({ c, grund: teilKlage(m, c.id, s) }))
    .filter((x) => x.grund);
  if (hindernisse.length) {
    const erster = hindernisse[0];
    const mehr = hindernisse.length > 1 ? ` — und ${hindernisse.length - 1} weitere gehen ebenfalls nicht` : '';
    return meldung(`"${erster.c.name}": ${erster.grund}${mehr}`);
  }

  // Die Reihenfolge der Teilungen ist die der Fläche (Spur, Start, Kennung),
  // nicht die der Auswahl: Gleiche Fläche, gleiche Kennungen.
  const reihenfolge = [...ziele].sort((a, b) => a.spur - b.spur
    || a.startTakt - b.startTakt
    || (a.id < b.id ? -1 : (a.id > b.id ? 1 : 0)));
  const neueId = new Map(reihenfolge.map((c, i) => [c.id, `${idBasis}${i}`]));
  const neue = reihenfolge.map((c) => ({ von: c.id, id: neueId.get(c.id) }));
  const vorhanden = neue.find((n) => stelle(m, n.id) >= 0);
  if (vorhanden) return meldung(`die Kennung „${vorhanden.id}“ ist schon vergeben`, { neue });

  // Die Stücke werden ohne Nachbarn normalisiert (Rundung, Blendenklemmung)
  // und erst danach als Ganzes geprüft.
  const ohneNachbarn = { ...m, clips: [] };
  const stuecke = new Map();
  for (const c of reihenfolge) {
    const t = teilStuecke(m, c, s, neueId.get(c.id));
    const links = clipSetzen(ohneNachbarn, t.vorne)?.clips[0];
    const rechts = clipSetzen(ohneNachbarn, t.hinten)?.clips[0];
    if (!links || !rechts) return meldung(`"${c.name}": die Teilstücke sind ungültig`, { neue });
    stuecke.set(c.id, [links, rechts]);
  }
  const entwurf = m.clips.flatMap((c) => (stuecke.has(c.id) ? stuecke.get(c.id) : [{ ...c }]));

  // Der Gesamtentwurf wird als Ganzes geprüft: alle Paare derselben Spur, an denen
  // ein neues Stück beteiligt ist. Ein Schnitt in eine Überblendung kann den
  // Nachbarn verschlucken oder zu tief überblenden.
  const betroffen = new Set();
  const herkunft = new Map();
  for (const c of reihenfolge) {
    const [links, rechts] = stuecke.get(c.id);
    betroffen.add(links.id);
    betroffen.add(rechts.id);
    herkunft.set(links.id, c);
    herkunft.set(rechts.id, c);
  }
  // Ein Schnitt erbt die Lage seines Originals: Berührte der Clip einen Nachbarn schon knapp (unter einem
  // Sechzehntel, im Dokument so gelesen), berührt das Stück, das diese Kante trägt, ihn genauso — es hat die
  // Berührung nicht geschaffen.
  const stammt = (x) => herkunft.get(x.id) ?? x;
  const klagen = [];
  for (let i = 0; i < entwurf.length; i += 1) {
    for (let j = i + 1; j < entwurf.length; j += 1) {
      const a = entwurf[i];
      const b = entwurf[j];
      if (a.spur !== b.spur) continue;
      if (!betroffen.has(a.id) && !betroffen.has(b.id)) continue;
      const geerbt = beruehrungGleich(a, b, stammt(a), stammt(b));
      const grund = lageKlage(m, a, b, geerbt);
      if (grund) klagen.push(`"${a.name}" und "${b.name}" ${grund}`);
    }
  }
  if (klagen.length) {
    const mehr = klagen.length > 1 ? ` (und ${klagen.length - 1} weitere Stellen)` : '';
    return meldung(`die Teilstücke lägen ungültig zum Nachbarn: ${klagen[0]}${mehr}`, { neue });
  }

  const neu = kopie(m);
  neu.clips = entwurf;
  return meldung(null, { neue, modell: neu });
}

/**
 * Setzt eine Marke auf diesen Takt — oder benennt die, die dort schon steht.
 *
 * Eine Marke ist eine Stelle, kein Objekt mit Kennung. Der Takt ist ihre
 * Kennung; zwei Marken auf demselben Takt wären zwei Wahrheiten über dieselbe
 * Stelle.
 *
 * @returns {object|null} Neues Modell — `null`, wenn der Takt ausserhalb
 * der Fläche liegt oder `MARKEN_MAX` erreicht ist.
 */
export function markeSetzen(m, takt, name = '') {
  const t = rund(Number(takt));
  if (!Number.isFinite(t) || t < 0 || t > TAKTE_MAX) return null;
  const neu = kopie(m);
  const da = neu.marken.findIndex((k) => k.takt === t);
  if (da < 0 && neu.marken.length >= MARKEN_MAX) return null;
  const wort = typeof name === 'string' ? anzeigeName(name, MARKE_NAME_MAX) : '';
  const eintrag = { takt: t, name: wort };
  if (da >= 0) {
    // Ausdrücklich benannt heisst ausdrücklich: Der gespeicherte Name fällt weg, die
    // gespeicherte Lage nicht — die Stelle ist dieselbe, nur der Name ist neu.
    const gespeichert = rohUebernehmen(MARKE_ROH, rohOhne(neu.marken[da].roh, 'name'), eintrag);
    if (gespeichert) eintrag.roh = gespeichert;
    neu.marken[da] = eintrag;
  } else {
    neu.marken.push(eintrag);
  }
  neu.marken.sort((a, b) => a.takt - b.takt);
  return neu;
}

/**
 * Nimmt die Marke an dieser Stelle weg.
 *
 * Über den Takt und nicht über einen Index. Die Liste wird bei jedem
 * `markeSetzen` neu sortiert; ein Index, den die Oberfläche eine Sekunde lang
 * festhält, zeigt danach womöglich auf die Nachbarin.
 *
 * @returns {object|null} `null`, wenn dort keine steht.
 */
export function markeWeg(m, takt) {
  const t = rund(Number(takt));
  const neu = kopie(m);
  const da = neu.marken.findIndex((k) => k.takt === t);
  if (da < 0) return null;
  neu.marken.splice(da, 1);
  return neu;
}

/**
 * Gibt der Marke an dieser Stelle einen Namen — oder nimmt ihn ihr.
 *
 * Geht über `markeSetzen`, damit Klemmung und Sortierung an genau einer Stelle
 * stehen.
 *
 * @returns {object|null} `null`, wenn dort keine steht.
 */
export function markeBenennen(m, takt, name) {
  const t = rund(Number(takt));
  if (!Array.isArray(m?.marken) || !m.marken.some((k) => k.takt === t)) return null;
  return markeSetzen(m, t, name);
}

// ── Regionen: benannte Abschnitte der Fläche
//
// Der Unterschied zur Marke in einem Satz: Eine Marke ist ein Punkt,
// eine Region ist eine Strecke mit einem Namen. Und der Unterschied zur
// Auswahl: Die Auswahl spannt die Kanten der gewählten Clips auf, die Region
// steht für sich — ein Refrain, der mit zwei Takten Stille beginnt, fängt
// bei der Auswahl zwei Takte zu spät an.

/** Die Region, in der dieser Takt liegt — oder `null`. */
export function regionBei(m, takt) {
  const t = Number(takt);
  if (!Number.isFinite(t) || !Array.isArray(m?.regionen)) return null;
  for (const r of m.regionen) {
    if (t >= r.vonTakt && t < r.bisTakt) return r;
  }
  return null;
}

/**
 * Was einer Strecke im Weg steht — oder `null`.
 *
 * Eine Klage und kein Wahrheitswert, wörtlich die Begründung von
 * `verbindenKlage`. Die Standzeile sagt es hin.
 */
export function regionKlage(m, vonTakt, bisTakt, ausserVon = null) {
  const von = rund(Number(vonTakt));
  const bis = rund(Number(bisTakt));
  if (!Number.isFinite(von) || !Number.isFinite(bis)) return 'keine Zahlen';
  if (von < 0 || bis > TAKTE_MAX) return `liegt nicht zwischen Takt 0 und ${TAKTE_MAX}`;
  if (rund(bis - von) < REGION_MIN_TAKTE) return `ist kürzer als ${REGION_MIN_TAKTE} Takte`;
  const aus = ausserVon === null ? null : rund(Number(ausserVon));
  for (const r of m?.regionen ?? []) {
    if (aus !== null && r.vonTakt === aus) continue;
    // Kante an Kante ist erlaubt — genau so entsteht die Folge, für die Regionen
    // gebaut sind.
    if (von < r.bisTakt && bis > r.vonTakt) {
      return `überschneidet "${r.name || 'Region'}" (Takt ${rund(r.vonTakt + 1)} bis ${rund(r.bisTakt + 1)})`;
    }
  }
  return null;
}

/**
 * Legt eine Region an — oder ersetzt die, die an derselben Stelle beginnt.
 *
 * Abgelehnt wird, nicht verschoben. Wer eine Region über eine bestehende legen
 * will, bekommt `null` und die Klage aus `regionKlage`; der Nachbar bleibt, wo er
 * ist.
 *
 * @returns {object|null} Neues Modell, oder `null` mit einem Grund in
 * `regionKlage`.
 */
export function regionSetzen(m, vonTakt, bisTakt, name = '') {
  const von = rund(Number(vonTakt));
  const bis = rund(Number(bisTakt));
  if (regionKlage(m, von, bis, von)) return null;
  const neu = kopie(m);
  const da = neu.regionen.findIndex((r) => r.vonTakt === von);
  if (da < 0 && neu.regionen.length >= REGIONEN_MAX) return null;
  // Ohne Namen behält eine bestehende Region ihren. Sonst hiesse ein
  // Zug an ihrer rechten Kante, der über `regionSetzen` liefe, zugleich
  // „und nenn sie um" — zwei Wirkungen auf einer Geste.
  const vorhanden = da >= 0 ? neu.regionen[da].name : '';
  const benannt = typeof name === 'string' && name.trim() !== '';
  const wort = benannt
    ? anzeigeName(name, REGION_NAME_MAX)
    : (vorhanden || `Region ${neu.regionen.length + 1}`);
  const eintrag = { vonTakt: von, bisTakt: bis, name: wort };
  if (da >= 0) {
    const alt = neu.regionen[da].roh;
    const gespeichert = rohUebernehmen(REGION_ROH, benannt ? rohOhne(alt, 'name') : alt, eintrag);
    if (gespeichert) eintrag.roh = gespeichert;
    neu.regionen[da] = eintrag;
  } else {
    neu.regionen.push(eintrag);
  }
  neu.regionen.sort((a, b) => a.vonTakt - b.vonTakt);
  return neu;
}

/**
 * Nimmt die Region weg, die an dieser Stelle beginnt.
 *
 * Über `vonTakt` und nicht über einen Index — dieselbe Begründung wie bei
 * `markeWeg`: Die Liste wird bei jeder Änderung neu sortiert.
 *
 * @returns {object|null} `null`, wenn dort keine beginnt.
 */
export function regionWeg(m, vonTakt) {
  const von = rund(Number(vonTakt));
  const neu = kopie(m);
  const da = neu.regionen.findIndex((r) => r.vonTakt === von);
  if (da < 0) return null;
  neu.regionen.splice(da, 1);
  return neu;
}

/**
 * Gibt der Region an dieser Stelle einen anderen Namen.
 *
 * Ein leerer Name wird abgelehnt, nicht übernommen. Anders als bei der
 * Marke, und aus dem Grund, der schon in `regionSetzen` steht: Der Kasten im
 * Band braucht eine Beschriftung, sonst ist er ein Rechteck ohne Auskunft.
 *
 * @returns {object|null} `null`, wenn dort keine Region beginnt oder der
 *   Name leer ist.
 */
export function regionBenennen(m, vonTakt, name) {
  const von = rund(Number(vonTakt));
  if (typeof name !== 'string' || !name.trim()) return null;
  const da = (m?.regionen ?? []).find((r) => r.vonTakt === von);
  if (!da) return null;
  const neu = kopie(m);
  const i = neu.regionen.findIndex((r) => r.vonTakt === von);
  const eintrag = {
    vonTakt: von,
    bisTakt: da.bisTakt,
    name: anzeigeName(name, REGION_NAME_MAX),
  };
  // Umbenannt heisst: der gespeicherte Name fällt weg, die gespeicherten Kanten bleiben.
  const gespeichert = rohUebernehmen(REGION_ROH, rohOhne(da.roh, 'name'), eintrag);
  if (gespeichert) eintrag.roh = gespeichert;
  neu.regionen[i] = eintrag;
  return neu;
}

/**
 * Verschiebt die Kanten einer Region — eine, beide, oder die ganze Strecke.
 *
 * Abgelehnt und nicht geklemmt, anders als beim Slip: Ein Zug, der in den
 * Nachbarn liefe, hat kein sinnvolles „so weit wie es geht". Der Aufrufer zeigt
 * den Zug ohnehin live an und kann ihn beim Loslassen verwerfen.
 *
 * @returns {object|null} `null`, wenn es die Region nicht gibt oder die
 * neue Strecke nicht geht (Grund über `regionKlage`).
 */
export function regionKanten(m, vonTakt, neuVon, neuBis) {
  const alt = rund(Number(vonTakt));
  const da = (m?.regionen ?? []).find((r) => r.vonTakt === alt);
  if (!da) return null;
  const von = rund(Number(neuVon));
  const bis = rund(Number(neuBis));
  if (regionKlage(m, von, bis, alt)) return null;
  // Eine andere Region, die schon auf dem neuen `vonTakt` beginnt, gäbe zwei
  // Kennungen für eine Stelle. `regionKlage` fängt das über die Überlappung
  // nur ab, wenn sie Länge hat — hier steht die Prüfung ausdrücklich.
  if (von !== alt && (m.regionen ?? []).some((r) => r.vonTakt === von)) return null;
  const neu = kopie(m);
  const i = neu.regionen.findIndex((r) => r.vonTakt === alt);
  const eintrag = { vonTakt: von, bisTakt: bis, name: da.name };
  // Der Name bleibt und mit ihm sein gespeicherter Wert; eine gestellte Kante wirft ihren ab, eine
  // unberührte behält ihn.
  const gespeichert = rohUebernehmen(REGION_ROH, da.roh, eintrag);
  if (gespeichert) eintrag.roh = gespeichert;
  neu.regionen[i] = eintrag;
  neu.regionen.sort((a, b) => a.vonTakt - b.vonTakt);
  return neu;
}

/**
 * Verschiebt den Inhalt eines Clips, ohne seine Kanten zu bewegen — Slip.
 *
 * Der Unterschied zu `clipVerschieben` in einem Satz: Dort wandert das
 * Fenster über dem Band, hier wandert das Band unter dem Fenster. Der Clip
 * klingt danach an derselben Stelle und für dieselbe Dauer — nur eben eine
 * andere Stelle des Stücks.
 *
 * @param {number} deltaS Um wie viele Sekunden das Band wandert. Positiv
 * heisst „später im Stück".
 * @returns {object|null} `null`, wenn es den Clip nicht gibt oder `deltaS`
 * keine Zahl ist.
 */
export function clipSlip(m, id, deltaS) {
  const i = stelle(m, id);
  if (i < 0) return null;
  const d = Number(deltaS);
  if (!Number.isFinite(d)) return null;
  const c = m.clips[i];
  // Der rechte Anschlag misst in QUELLsekunden, also mit Dehnung - sonst verboete er
  // bei einem gedehnten Clip Stellen, die es sehr wohl gibt.
  const clipS = clipQuelleSpanneS(c, m);
  let ziel = warpKontextVon(c) ? c.quelleStartS + d : rund(c.quelleStartS + d);
  if (ziel < 0) ziel = 0;
  if (c.dauerS > 0 && !(c.warp === true && warpKontextVon(c))) ziel = Math.min(ziel, Math.max(0, rund(c.dauerS - clipS)));
  if (c.warp === true && warpKontextVon(c)) {
    const map = warpAbbildung(c,m,clipDehnung(c,m)),p=map.kontext.punkte;
    const ende = c.dauerS > 0 ? c.dauerS : p.at(-1).quelleS;
    const max = Math.min(p.at(-1).quelleS,map.quelle(map.ausgabe(ende)-taktSpanneSekunden(c.startTakt,c.laengeTakte,m)));
    ziel = Math.max(p[0].quelleS,Math.min(ziel,max));
  }
  const basis = clipDehnung(c,m.tempo),map=warpAbbildung(c,m,basis);
  const phaseDelta=map?map.taktAnAusgabe(map.ausgabe(ziel))-map.phase:0;
  return clipSetzen(m, warpAusschnitt(c, { quelleStartS: ziel }, m, basis, phaseDelta));
}

/**
 * Was dem Verbinden dieser Clips im Weg steht — oder `null`.
 *
 * Dieselbe Bauart wie `lageKlage`, und aus demselben Grund: Eine
 * Prüfung, die nur `false` sagt, lässt die Oberfläche „geht nicht" melden,
 * ohne sagen zu können, was zu tun wäre.
 *
 * Fünf Bedingungen, und jede einzelne hat denselben Grund: Verbinden darf den Klang nicht ändern.
 *
 * @param {string[]} ids Die Kennungen, in beliebiger Reihenfolge.
 * @returns {string|null}
 */
export function verbindenKlage(m, ids) {
  const liste = Array.isArray(ids) ? [...new Set(ids)] : [];
  if (liste.length < 2) return 'zum Verbinden braucht es mindestens zwei Clips';
  const clips = liste.map((id) => m.clips[stelle(m, id)]);
  if (clips.some((c) => !c)) return 'einen dieser Clips gibt es nicht mehr';
  clips.sort((a, b) => a.startTakt - b.startTakt);
  const erste = clips[0];
  for (const c of clips) {
    if (c.spur !== erste.spur) return 'sie liegen auf verschiedenen Spuren';
    if (c.pfad !== erste.pfad) return 'sie kommen aus verschiedenen Dateien';
    if ((c.stumm === true) !== (erste.stumm === true)) return 'sie haben verschiedene Stummzustände - erst angleichen';
    if ((c.farbe ?? null) !== (erste.farbe ?? null)) return 'sie haben verschiedene Clipfarben - erst angleichen';
    // Verglichen wird, was gespielt wird: Zwei Clips mit +12 und +8 dB stehen im Modell
    // beide auf dem Anschlag +6, klingen aber verschieden — und der Verbundene behielte den
    // Pegel des ersten.
    if (clipDbGespielt(c) !== clipDbGespielt(erste)) return 'sie haben verschiedene Pegel - erst angleichen';
  }
  for (let i = 1; i < clips.length; i += 1) {
    const links = clips[i - 1];
    const rechts = clips[i];
    const luecke = rund(rechts.startTakt - ende(links));
    if (luecke > 0) return `zwischen zweien liegt eine Luecke von ${luecke} Takten`;
    if (luecke < 0) return 'zwei ueberlappen sich - dort blendet es ueber';
    // Die Quelle muss weiterlaufen. Ein Sechzehntel Takt Toleranz waere hier zu grob -
    // gerechnet wird in Sekunden, auf eine Millisekunde genau.
    const soll = rund(links.quelleStartS + clipQuelleSpanneS(links, m));
    if (Math.abs(rund(rechts.quelleStartS - soll)) > 0.001) {
      return 'die Quelle laeuft nicht durch - der hintere Teil spraenge im Stueck';
    }
    // Beide muessen gleich gedehnt sein. Ein gedehnter und ein ungedehnter Clip
    // derselben Datei sind zwei verschiedene Quellen; sie zu einem Eintrag
    // zusammenzufassen hiesse, eine der beiden Haelften still umzurechnen - genau das,
    // was Verbinden nicht darf.
    if (clipDehnung(links, m.tempo) !== clipDehnung(rechts, m.tempo)) {
      return 'einer ist auf das Projekttempo gedehnt und der andere nicht';
    }
  }
  return null;
}

/**
 * Sagt, ob beim Verbinden Blenden an der Naht verlorengehen.
 *
 * Eigene Funktion, damit die Oberfläche es melden kann, statt es
 * stillschweigend geschehen zu lassen — und damit `clipsVerbinden` selbst
 * keine Meldung erfindet.
 */
export function verbindenNahtBlenden(m, ids) {
  const liste = Array.isArray(ids) ? [...new Set(ids)] : [];
  const clips = liste.map((id) => m.clips[stelle(m, id)]).filter(Boolean);
  clips.sort((a, b) => a.startTakt - b.startTakt);
  for (let i = 1; i < clips.length; i += 1) {
    if (clips[i - 1].ausblendTakte > 0 || clips[i].einblendTakte > 0) return true;
  }
  return false;
}

/**
 * Verbindet angrenzende Clips derselben Spur und Quelle zu einem — Glue.
 *
 * Consolidate/Glue liegt auf Strg+J, wie in verbreiteten Schnittprogrammen.
 *
 * Der erste Clip bleibt, die anderen verschwinden.
 *
 * @param {string[]} ids Die Kennungen, in beliebiger Reihenfolge.
 * @returns {object|null} Neues Modell, oder `null` mit dem Grund in
 * `verbindenKlage`.
 */
export function clipsVerbinden(m, ids) {
  if (verbindenKlage(m, ids)) return null;
  const liste = [...new Set(ids)];
  const clips = liste.map((id) => m.clips[stelle(m, id)]).sort((a, b) => a.startTakt - b.startTakt);
  const erste = clips[0];
  const letzte = clips[clips.length - 1];
  let neu = m;
  for (const c of clips) neu = clipWeg(neu, c.id);
  const verbunden = {
    ...erste,
    laengeTakte: rund(ende(letzte) - erste.startTakt),
    einblendTakte: erste.einblendTakte,
    ausblendTakte: letzte.ausblendTakte,
    // Die Kurve reist mit ihrer Kante. Die linke Kante ist die des ersten Clips,
    // die rechte die des letzten — also gehören auch deren Kurvenwahlen dorthin.
    einblendKurve: erste.einblendKurve,
    ausblendKurve: letzte.ausblendKurve,
  };
  // Verbinden schafft keine Berührung: Der verbundene Clip deckt genau die Zeit der Stücke ab, und was eines
  // von ihnen schon mit einem Nachbarn berührte, berührt der verbundene weiter. Der Clip erbt seine eigene Lage.
  return clipSetzen(neu, verbunden, false, verbunden);
}

/**
 * Die Gegenrichtung zu `sekundenInTakte`.
 *
 * Steht daneben und nicht im Aufrufer: Wer eine Umrechnung an zwei Stellen
 * schreibt, schreibt sie beim nächsten Tempowechsel an einer davon falsch.
 */
export function takteInSekunden(takte, tempo, startTakt = 0) {
  const t = Number(takte);
  if (!Number.isFinite(t) || t <= 0) return 0;
  if (tempo?.tempoKarte || Array.isArray(tempo)) return taktSpanneSekunden(startTakt, t, tempo);
  return rund((t * SCHLAEGE_JE_TAKT * 60) / tempoSauber(tempo));
}

/**
 * Die Rundungsluft beim Vergleich zweier Taktwerte im Ripple.
 *
 * Beide Seiten stehen auf `NACHKOMMA` Stellen (`rund`); ein Rest von 1e-9
 * ist Fliesskommarauschen und kein Takt. Es ist bewusst kleiner als die
 * kleinste darstellbare Stufe (1e-6): Ein Clip, der eine Stufe vor einer
 * Kante beginnt, liegt vor ihr und nicht auf ihr.
 */
const RIPPLE_LUFT = 1e-9;

/**
 * Fasst Zeitbereiche zu disjunkten, aufsteigenden zusammen.
 *
 * Gleiche, überlappende und aneinanderstossende Bereiche werden einer —
 * das ist die ganze Zusage hinter „die Zeit wird genau einmal entfernt":
 * Zwei gewählte Clips, die beide `[2, 4)` belegen (zwei Spuren, dieselbe
 * Säule), entfernen zwei Takte und nicht vier.
 *
 * @param {Array<[number, number]>} bereiche `[von, bis)` in Takten.
 * @returns {Array<[number, number]>} Neue Liste, die Eingabe bleibt heil.
 */
function bereicheVereinigen(bereiche) {
  const sortiert = bereiche
    .map(([von, bis]) => [von, bis])
    .sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  const aus = [];
  for (const [von, bis] of sortiert) {
    const letzter = aus[aus.length - 1];
    if (letzter && von <= letzter[1] + RIPPLE_LUFT) {
      if (bis > letzter[1]) letzter[1] = bis;
    } else {
      aus.push([von, bis]);
    }
  }
  return aus;
}

/**
 * Wie viel Zeit liegt vor diesem Takt in entfernten Bereichen?
 *
 * Nur Bereiche, die ganz vor `takt` enden, zählen — ein Bereich, der `takt`
 * überspannt, gehört einem kreuzenden Clip (siehe `rippleRechnen`) und kommt hier
 * nie an. Die Bereiche sind aufsteigend und disjunkt.
 */
function entfernteZeitVor(bereiche, takt) {
  let summe = 0;
  for (const [von, bis] of bereiche) {
    if (bis > takt + RIPPLE_LUFT) break;
    summe += bis - von;
  }
  return rund(summe);
}

/**
 * Welcher entfernte Bereich schneidet das Innere dieses Clips — oder
 * `null`? Kante an Kante schneidet nichts.
 */
function kreuzenderBereich(bereiche, c) {
  const von = c.startTakt;
  const bis = ende(c);
  return bereiche.find(([a, b]) => von < b - RIPPLE_LUFT && bis > a + RIPPLE_LUFT) ?? null;
}

/**
 * Der Satz hinter einer Absage.
 *
 * Eine Sorte wird genannt, mit ihrem Ausweg; was darüber hinaus im Weg liegt,
 * wird gezählt. Die Standzeile ist eine Zeile (bei 1600 px passen gut 150
 * Zeichen), und ein Satz, der beide Sorten ausschriebe, würde dort genau hinter
 * dem Ausweg gekappt.
 *
 * @param {{clips: Array<{clip: object, bereich: number[]}>,
 * quer: Array<{gruppe: object, bereich: number[]}>, hinten: object[]}} imWeg
 * Kreuzende Clips, kreuzende Abschnitte, Abschnitte, die nachrücken müssten.
 * @returns {string}
 */
function rippleKlageSatz(imWeg) {
  const takte = ([von, bis]) => `Takt ${rund(von + 1)} bis ${rund(bis + 1)}`;
  const ausweg = (wohin) => `${wohin} oder ohne Nachrücken löschen`;
  // Nicht dargestellte Clips: Man sieht sie nicht, also lassen sie sich auch nicht teilen — der
  // Ausweg ist allein das Löschen ohne Nachrücken.
  const versteckt = Array.isArray(imWeg.versteckt) ? imWeg.versteckt : [];
  const dazu = (abschnitte, verstecktAnzahl) => {
    const teile = [];
    if (abschnitte > 0) teile.push(`${abschnitte} Abschnitt${abschnitte === 1 ? '' : 'e'}`);
    if (verstecktAnzahl > 0) {
      teile.push(`${verstecktAnzahl} nicht dargestellte${verstecktAnzahl === 1 ? 'r Clip' : ' Clips'}`);
    }
    return teile.length ? ` (dazu ${teile.join(', ')} im Weg)` : '';
  };
  if (imWeg.clips.length) {
    const { clip, bereich } = imWeg.clips[0];
    const wer = imWeg.clips.length > 1
      ? `"${clip.name}" und ${imWeg.clips.length - 1} weitere ragen`
      : `"${clip.name}" ragt`;
    const satz = `${wer} in die entfernte Zeit hinein (${takte(bereich)}) - ${ausweg('dort erst teilen')}`;
    return satz + dazu(imWeg.quer.length + imWeg.hinten.length, versteckt.length);
  }
  if (imWeg.quer.length) {
    const { gruppe, bereich } = imWeg.quer[0];
    const wer = imWeg.quer.length > 1
      ? `Abschnitt "${gruppe.name}" und ${imWeg.quer.length - 1} weitere ragen`
      : `Abschnitt "${gruppe.name}" ragt`;
    const satz = `${wer} in die entfernte Zeit hinein (${takte(bereich)}) - ${ausweg('erst auflösen')}`;
    return satz + dazu(imWeg.hinten.length, versteckt.length);
  }
  if (versteckt.length) {
    const { clip, bereich } = versteckt[0];
    const name = durchgereichterName(clip);
    const wer = versteckt.length > 1
      ? `"${name}" (nicht dargestellt) und ${versteckt.length - 1} weitere ragen`
      : `"${name}" (nicht dargestellt) ragt`;
    const satz = `${wer} in die entfernte Zeit hinein (${takte(bereich)}) - `
      + 'ein Clip, den man nicht sieht, lässt sich nicht teilen; ohne Nachrücken löschen geht';
    return satz + dazu(imWeg.hinten.length, 0);
  }
  // Der Satz sagt, dass es nicht geht, und womit.
  const g = imWeg.hinten[0];
  const ab = `Abschnitt "${g.name}" (ab Takt ${rund(g.startTakt + 1)})`;
  const wer = imWeg.hinten.length > 1
    ? `${ab} und ${imWeg.hinten.length - 1} weitere können`
    : `${ab} kann`;
  return `${wer} nicht mitrücken - ${ausweg('erst auflösen')}`;
}

function durchgereichterName(c) {
  if (typeof c.name === 'string' && c.name) return c.name;
  const datei = String(c.pfad ?? '').split(/[\\/]/).pop();
  return datei || String(c.id);
}

/**
 * Die Rechnung hinter dem Ripple — ein Entwurf, ein Urteil.
 *
 * @param {[number, number]|null} [zeit] Der Zeitbereich in Takten; dann gilt immer „alle Spuren“.
 * @returns {{modell: object}|{klage: string}} Entweder die neue Fläche oder
 * der Grund der Absage; nie beides, nie ein halbes Ergebnis.
 */
function rippleRechnen(m, ids, alleSpuren, zeit = null) {
  if (!m || !Array.isArray(m.clips)) return { klage: 'es gibt keine Fläche' };
  const wunsch = new Set(Array.isArray(ids) ? ids : []);
  if (!wunsch.size && !zeit) return { klage: 'es ist nichts gewählt' };
  // Eine unbekannte Kennung ist ein ungültiges Ziel, und ein ungültiges
  // Ziel verändert nichts. Sie still zu überspringen hiesse, eine
  // Teilmenge der Auswahl zu bearbeiten und es nicht zu sagen.
  const bekannt = new Set(m.clips.map((c) => c.id));
  for (const id of wunsch) {
    if (!bekannt.has(id)) return { klage: 'einen der gewählten Clips gibt es nicht mehr' };
  }
  // Eine eingefrorene Spur rückt nicht mit. Wer es will, taut sie auf — oder rückt nur die eigene Spur nach.
  if (alleSpuren) {
    const durchSchutz = Array.isArray(m.durchgereicht) ? m.durchgereicht : [];
    const gefroren = m.spuren.findIndex((s, i) => s.eingefroren === true
      && (m.clips.some((c) => c.spur === i) || durchSchutz.some((c) => c.spur === i)));
    if (gefroren >= 0) {
      return {
        klage: `Spur ${gefroren + 1} ist eingefroren und rückt nicht mit — erst auftauen, `
          + 'oder nur die eigene Spur nachrücken lassen',
      };
    }
  }

  // Die entfernte Zeit kommt aus dem unveränderten Ausgangszustand und wird
  // einmal normalisiert. Global gibt es eine Menge für alle Spuren, sonst je Spur
  // eine eigene.
  const nachSpur = new Map();
  for (const c of m.clips) {
    if (!wunsch.has(c.id)) continue;
    const schluessel = alleSpuren ? -1 : c.spur;
    if (!nachSpur.has(schluessel)) nachSpur.set(schluessel, []);
    nachSpur.get(schluessel).push([c.startTakt, ende(c)]);
  }
  for (const [schluessel, liste] of nachSpur) {
    nachSpur.set(schluessel, bereicheVereinigen(liste));
  }
  // Der gezogene Zeitbereich ersetzt die Spanne der Clips: Eine Menge für alle Spuren, genau `[von, bis)`.
  if (zeit) {
    nachSpur.clear();
    nachSpur.set(-1, [[zeit[0], zeit[1]]]);
  }
  const bereicheFuer = (c) => nachSpur.get(alleSpuren ? -1 : c.spur) ?? [];

  const entwurf = [];
  const kreuzend = [];
  let rueckt = 0;
  for (const c of m.clips) {
    if (wunsch.has(c.id)) continue;
    const bereiche = bereicheFuer(c);
    const quer = kreuzenderBereich(bereiche, c);
    if (quer) {
      kreuzend.push({ clip: c, bereich: quer });
      entwurf.push({ alt: c, versatz: 0 });
      continue;
    }
    const versatz = entfernteZeitVor(bereiche, c.startTakt);
    if (versatz > 0) rueckt += 1;
    entwurf.push({ alt: c, versatz });
  }

  // Durchgereichte Clips sind Audio und rücken wie sichtbare. Gewählt sein können sie nie (die
  // Auswahl besteht aus sichtbaren Kennungen); also ist jeder ein „anderer".
  const durch = Array.isArray(m.durchgereicht) ? m.durchgereicht : [];
  const durchEntwurf = [];
  const durchKreuzend = [];
  for (const d of durch) {
    const bereiche = bereicheFuer(d);
    const quer = kreuzenderBereich(bereiche, d);
    if (quer) {
      durchKreuzend.push({ clip: d, bereich: quer });
      durchEntwurf.push({ alt: d, versatz: 0 });
      continue;
    }
    const versatz = entfernteZeitVor(bereiche, d.startTakt);
    if (versatz > 0) rueckt += 1;
    durchEntwurf.push({ alt: d, versatz });
  }

  // Die Politik für kreuzende Clips: atomare Absage.
  //
  // Ein ungewählter Clip, der in eine entfernte Zeitspanne hineinragt, ist weder
  // „davor" noch „dahinter".
  const abschnittQuer = [];
  const abschnittHinten = [];
  for (const g of Array.isArray(m.gruppen) ? m.gruppen : []) {
    const bereiche = bereicheFuer(g);
    const quer = kreuzenderBereich(bereiche, g);
    if (quer) abschnittQuer.push({ gruppe: g, bereich: quer });
    else if (entfernteZeitVor(bereiche, g.startTakt) > 0) abschnittHinten.push(g);
  }
  const etwasRueckt = rueckt > 0 || abschnittHinten.length > 0;
  const imWeg = {
    clips: etwasRueckt ? kreuzend : [],
    quer: etwasRueckt ? abschnittQuer : [],
    versteckt: etwasRueckt ? durchKreuzend : [],
    hinten: abschnittHinten,
  };
  if (imWeg.clips.length || imWeg.quer.length || imWeg.versteckt.length || imWeg.hinten.length) {
    return { klage: rippleKlageSatz(imWeg) };
  }

  const neu = kopie(m);
  neu.clips = entwurf.map(({ alt, versatz }) => (
    versatz > 0 ? { ...alt, startTakt: rund(alt.startTakt - versatz) } : { ...alt }
  ));
  // Die durchgereichten rücken um dieselbe Zeit — und nur ihr Anfang ändert sich; wer nicht rückt,
  // bleibt dasselbe Objekt, Byte für Byte.
  if (durch.length) {
    neu.durchgereicht = durchEntwurf.map(({ alt, versatz }) => (
      versatz > 0 ? { ...alt, startTakt: rund(alt.startTakt - versatz) } : alt
    ));
  }

  // Der Gesamtentwurf wird als Ganzes geprüft, bevor irgendetwas zurückgegeben
  // wird.
  //
  // Geprüft werden alle Paare derselben Spur, deren relative Lage sich geändert
  // hat, also die mit verschiedenem Versatz.
  const jeSpur = new Map();
  neu.clips.forEach((c, i) => {
    if (!jeSpur.has(c.spur)) jeSpur.set(c.spur, []);
    jeSpur.get(c.spur).push({ clip: c, versatz: entwurf[i].versatz });
  });
  for (const liste of jeSpur.values()) {
    for (let a = 0; a < liste.length; a += 1) {
      for (let b = a + 1; b < liste.length; b += 1) {
        if (liste[a].versatz === liste[b].versatz) continue;
        const grund = lageKlage(m, liste[a].clip, liste[b].clip);
        if (grund) return { klage: `${liste[a].clip.id} und ${liste[b].clip.id} ${grund}` };
      }
    }
  }
  // Die Vorschau zeigt genau diese Zahlen; eine zweite Rechnung dafür gäbe es nicht.
  const entfernt = [];
  for (const [schluessel, liste] of nachSpur) {
    for (const [von, bis] of liste) entfernt.push({ spur: schluessel === -1 ? null : schluessel, von, bis });
  }
  return { modell: neu, entfernt };
}

/**
 * Was ein Ripple täte — vor dem Auslösen: welche Zeit entfernt wird und wohin die Folgeclips rücken, global wie lokal. Rein,
 * aus derselben Rechnung wie [`clipsRipple`] (`rippleRechnen`): Was die Vorschau zeigt, ist, was das Löschen danach tut — oder,
 * wenn es nicht geht, der Grund (`klage`, derselbe Satz wie `rippleKlage`).
 *
 * @param {object} m Die Fläche.
 * @param {string[]} ids Was weg soll.
 * @param {boolean} [alleSpuren] Nachrücken über alle Spuren statt nur der eigenen.
 * @returns {{klage: string|null, weg: number,
 * entfernt: {spur: number|null, von: number, bis: number}[],
 * rueckt: {id: string, name: string, spur: number, von: number, nach: number, laenge: number}[]}}
 * `entfernt`: die Zeit, die verschwindet (`spur: null` = alle Spuren); `rueckt`: je Folgeclip von wo nach wo.
 */
export function rippleVorschau(m, ids, alleSpuren = false) {
  const r = rippleRechnen(m, ids, alleSpuren);
  if (r.klage) return { klage: r.klage, weg: 0, entfernt: [], rueckt: [] };
  const alt = new Map(m.clips.map((c) => [c.id, c]));
  const wunsch = new Set(Array.isArray(ids) ? ids : []);
  const rueckt = r.modell.clips
    .filter((c) => alt.has(c.id) && alt.get(c.id).startTakt !== c.startTakt)
    .map((c) => ({
      id: c.id, name: c.name, spur: c.spur, von: alt.get(c.id).startTakt, nach: c.startTakt, laenge: c.laengeTakte,
    }));
  return { klage: null, weg: wunsch.size, entfernt: r.entfernt, rueckt };
}

/**
 * Ripple-Delete: die gewählten Clips weg, und was dahinter beginnt, rückt
 * um die entfernte Zeit nach — die Lücke schliesst sich.
 *
 * Die Zeit wird einmal entfernt, nicht je Clip. Aus den Zeitbereichen aller
 * gewählten Clips wird im unveränderten Ausgangszustand die Vereinigungsmenge
 * gebildet; gleiche, überlappende und aneinander stossende Bereiche sind einer.
 *
 * @param {object} m Die Fläche.
 * @param {string[]} ids Was weg soll.
 * @param {boolean} [alleSpuren] Nachrücken über alle Spuren statt nur der eigenen.
 * @returns {object|null} Die neue Fläche, oder `null`, wenn etwas nicht passt.
 */
export function clipsRipple(m, ids, alleSpuren = false) {
  const r = rippleRechnen(m, ids, alleSpuren);
  return r.klage ? null : r.modell;
}

/**
 * Warum `clipsRipple` hier ablehnt — oder `null`, dann geht es.
 *
 * Derselbe Weg wie `verbindenKlage`/`teilKlage`. Beide Funktionen rufen dieselbe
 * Rechnung, ihre Antworten können nicht auseinanderlaufen.
 *
 * @returns {string|null}
 */
export function rippleKlage(m, ids, alleSpuren = false) {
  return rippleRechnen(m, ids, alleSpuren).klage ?? null;
}

/**
 * Zeit herausnehmen: Der Bereich `[von, bis)` verschwindet auf allen Spuren, was dahinter beginnt, rückt um
 * seine Länge nach — auch wenn in ihm nur Stille liegt. `ids` sind die Clips, die ganz in ihm liegen und mit ihm
 * gehen; alles andere, das hineinragt, sagt die Tat ab (erst an den Kanten teilen — das tut `bereichLoeschen` in
 * `schnitt-zeitbereich.js` selbst).
 *
 * Dieselbe Rechnung wie `clipsRipple` (`rippleRechnen`): Abschnitte rücken nicht mit, eine eingefrorene Spur auch
 * nicht, nicht dargestellte Clips rücken wie sichtbare.
 *
 * @returns {{modell: object, klage: null}|{modell: null, klage: string}}
 */
export function zeitRipple(m, ids, von, bis) {
  const a = rund(Number(von));
  const b = rund(Number(bis));
  if (!Number.isFinite(a) || !Number.isFinite(b) || !(b > a) || a < 0) {
    return { modell: null, klage: 'der Bereich hat keine Länge' };
  }
  const r = rippleRechnen(m, ids, true, [a, b]);
  if (r.klage) return { modell: null, klage: r.klage };
  const zeit = t => t < a ? t : t < b ? a : rund(t - (b - a));
  for (const key of ['marken', 'markenAussen']) if (Array.isArray(r.modell[key])) {
    r.modell[key] = r.modell[key].filter(m => m.takt < a || m.takt >= b).map(m => ({ ...m, takt: zeit(m.takt) }));
  }
  for (const key of ['regionen', 'regionenAussen']) if (Array.isArray(r.modell[key])) {
    r.modell[key] = r.modell[key].map(region => ({ ...region, vonTakt: zeit(region.vonTakt), bisTakt: zeit(region.bisTakt) }))
      .filter(region => region.bisTakt > region.vonTakt);
  }
  return { modell: r.modell, klage: null };
}

// ── Kopieren und Einfuegen
//
// Zwei reine Funktionen, und die Ablage ist ein einfaches Objekt. Sie könnte
// auch im Modell liegen — dann läge sie im `localStorage`, wäre nach einem
// Neustart noch da und stünde in jeder gespeicherten Fläche.

/**
 * Die genannten Clips in eine Ablage — relativ zu ihrer eigenen linken
 * oberen Ecke.
 *
 * Relativ, nicht absolut. Die Kopie soll überall einsetzbar sein: am Kopf, auf
 * einer anderen Spur, zweimal hintereinander.
 *
 * @param {string[]} ids Welche Clips.
 * @returns {{clips: object[]}|null} Die Ablage, oder `null` bei leerer Auswahl.
 */
export function clipsKopieren(m, ids) {
  const gewollt = new Set(ids);
  const clips = m.clips.filter((c) => gewollt.has(c.id));
  if (!clips.length) return null;
  const vonTakt = Math.min(...clips.map((c) => c.startTakt));
  const vonSpur = Math.min(...clips.map((c) => c.spur));
  return {
    clips: clips.map((c) => ({
      ...c,
      startTakt: rund(c.startTakt - vonTakt),
      spur: c.spur - vonSpur,
    })),
  };
}

/**
 * Die Ablage bei `zielTakt` auf `zielSpur` einsetzen.
 *
 * Alles oder nichts: Passt einer der Clips nicht, wird keiner eingesetzt.
 *
 * @param {{clips: object[]}} ablage Was `clipsKopieren` geliefert hat.
 * @param {number} zielTakt Wohin die linke Kante kommt.
 * @param {number} zielSpur Auf welche Spur die oberste Zeile kommt.
 * @param {string} idBasis Vorsilbe der neuen Bezeichner.
 * @returns {object|null} Neues Modell, oder `null`.
 */
export function clipsEinfuegen(m, ablage, zielTakt, zielSpur, idBasis) {
  const r = einfuegenRechnen(m, ablage, zielTakt, zielSpur, idBasis);
  return r.klage === undefined ? r.modell : null;
}

/**
 * Warum `clipsEinfuegen` ablehnt — mit dem Satz der Gruppe, wenn eine Gruppe nicht eingefügt werden kann: welcher
 * Clip, welcher Nachbar, um wie viel er überlappt, wo eine Überblendung beginnt, und dass eine Gruppe nicht rückt.
 * `null`, wenn es geht oder wenn es keinen eigenen Satz gibt (ein einzelner Clip, eine Zielspur, die es nicht gibt: die
 * Oberfläche sagt dann ihren allgemeinen Satz).
 *
 * Beide rufen dieselbe Rechnung (`einfuegenRechnen`); ihre Antworten können nicht auseinanderlaufen.
 *
 * @returns {string|null}
 */
export function einfuegenKlage(m, ablage, zielTakt, zielSpur, idBasis) {
  const k = einfuegenRechnen(m, ablage, zielTakt, zielSpur, idBasis).klage;
  return typeof k === 'string' && k ? k : null;
}

/**
 * Entsteht für eines ihrer Mitglieder eine neue knappe Berührung mit einem Clip, der nicht zur Ablage gehört (unter einem
 * Sechzehntel), wird nichts eingefügt — alles oder nichts —, und die Absage nennt den Gruppensatz in ms. Welche Lagen zu
 * fremden Clips erlaubt sind, prüft dieselbe Funktion wie beim Gruppenzug (`gruppenPaareKlage`).
 *
 * Eine Ablage aus genau einem Clip folgt weiter der gewählten Kollisionsregel.
 *
 * @returns {{modell: object}|{klage: string|null}} Das neue Modell, oder die Absage (mit Satz oder `null` ohne).
 */
function einfuegenRechnen(m, ablage, zielTakt, zielSpur, idBasis) {
  const clips = Array.isArray(ablage?.clips) ? ablage.clips : [];
  if (!clips.length) return { klage: null };
  const takt = rund(zielTakt);
  const spur = Math.round(zielSpur);
  if (!Number.isFinite(takt) || takt < 0) return { klage: null };
  if (!Number.isFinite(spur) || spur < 0) return { klage: null };
  if (clips.length > 1) return gruppeEinfuegen(m, clips, takt, spur, idBasis);
  const modell = clipEinfuegen(m, clips, takt, spur, idBasis);
  return modell ? { modell } : { klage: null };
}

/** Eine Gruppe einfügen: ein Entwurf, ein Urteil — sie rückt nie. */
function gruppeEinfuegen(m, clips, takt, spur, idBasis) {
  // Jedes Mitglied für sich: die Normalisierung und die Grenzen eines Clips (Länge, Fläche, Spur), gegen eine Fläche ohne
  // Nachbarn — wer sonst im Weg liegt, entscheidet erst der Entwurf unten, nach der Regel der Gruppe.
  const leer = { ...kopie(m), clips: [] };
  const neue = [];
  for (let i = 0; i < clips.length; i += 1) {
    const c = clips[i];
    const ziel = { ...c, id: `${idBasis}${i}`, spur: spur + c.spur, startTakt: rund(takt + c.startTakt) };
    // Auf eine eingefrorene Spur kommt kein Clip: Bearbeiten heisst Auftauen.
    const gesperrt = eingefrorenSatz(m, ziel.spur);
    if (gesperrt) return { klage: gesperrt };
    const gesetzt = clipSetzen(leer, ziel);
    if (!gesetzt) {
      return { klage: `„${ziel.name || ziel.pfad}“ käme dort nicht auf die Fläche (Spur ${ziel.spur + 1}, `
        + `Takt ${rund(ziel.startTakt + 1)}) — es wird alles oder nichts eingefügt` };
    }
    neue.push(gesetzt.clips[0]);
  }
  const entwurf = [...m.clips.map((c) => ({ ...c })), ...neue];
  const neueIds = new Set(neue.map((c) => c.id));
  const klage = gruppenPaareKlage(m, entwurf, (c) => neueIds.has(c.id), true);
  if (klage) return { klage };
  const neu = kopie(m);
  neu.clips = entwurf;
  return { modell: neu };
}

/** Ein einzelner Clip aus der Ablage: Er folgt der gewählten Kollisionsregel wie jeder abgelegte Clip. */
function clipEinfuegen(m, clips, takt, spur, idBasis) {
  let neu = m;
  const wege = [];
  let erster = null;
  for (let i = 0; i < clips.length; i += 1) {
    const c = clips[i];
    const versuch = clipSetzen(neu, {
      ...c,
      id: `${idBasis}${i}`,
      spur: spur + c.spur,
      startTakt: rund(takt + c.startTakt),
      // Polarität, Zeitlage und Tonhöhe stehen am Clip der Ablage und reisen mit: eine
      // Kopie, die anders klingt als ihr Original, wäre keine.
    });
    if (!versuch) return null;
    // Das Rücken des eingefügten Clips wird vermerkt: Das Ergebnis nennt es. Hierher kommt nur ein einzelner Clip —
    // eine Ablage aus mehr als einem Clip ist eine Gruppe und rückt nie.
    if (versuch.gerueckt) {
      erster = erster ?? versuch.gerueckt;
      wege.push(...versuch.gerueckt.wege);
    }
    neu = versuch;
  }
  if (erster) neu.gerueckt = { id: erster.id, name: erster.name, wege };
  return neu;
}

/**
 * Wo der Abspielkopf steht, in beiden Einheiten: `Takt.Schlag · mm:ss.mmm`.
 *
 * Zwei Einheiten, eine Quelle. Musikalisch zählt der Takt, für die Länge einer
 * Aufnahme zählt die Uhr; beide beschreiben denselben Punkt.
 *
 * @param {number} takt Position in Takten, 0-basiert.
 * @param {number} tempo Projekttempo (bpm) — nur für den Rückfallweg.
 * @param {number} [sekunden] Was die Engine gemessen hat, wenn bekannt.
 * @returns {string} z. B. `3.2 · 00:04.615`
 */
export function kopfAnzeige(takt, tempo, sekunden) {
  const roh = Number(takt);
  const t = Number.isFinite(roh) ? Math.max(0, roh) : 0;
  const schlagNr = Math.floor(t * SCHLAEGE_JE_TAKT + 1e-6);
  const takte = Math.floor(schlagNr / SCHLAEGE_JE_TAKT);
  const schlag = (schlagNr % SCHLAEGE_JE_TAKT) + 1;
  const gemessen = Number(sekunden);
  const sek = Number.isFinite(gemessen) && gemessen > 0 ? gemessen : takteInSekunden(t, tempo);
  const ms = Math.max(0, Math.round(sek * 1000));
  const min = Math.floor(ms / 60000);
  const restMs = ms - min * 60000;
  const uhr = `${String(min).padStart(2, '0')}:${String(Math.floor(restMs / 1000)).padStart(2, '0')}`
    + `.${String(restMs % 1000).padStart(3, '0')}`;
  return `${takte + 1}.${schlag} · ${uhr}`;
}

/**
 * Wie lang eine Blende ist — in Takten, Schlägen und Millisekunden.
 *
 * Gespeichert wird eine Blende in Takten, weil sie beim Tempowechsel musikalisch
 * bleiben soll; gehört wird sie in Millisekunden. Beide Zahlen kommen deshalb
 * aus derselben Zahl und demselben Tempo — dieselbe Bauart wie `kopfAnzeige`
 * darüber, und aus demselben Grund.
 *
 * @returns {string} z. B. `0,5 Takte · 2 Schläge · 1000 ms`
 */
export function blendeAnzeige(takte, tempo, startTakt = 0) {
  const roh = Number(takte);
  const t = Number.isFinite(roh) && roh > 0 ? roh : 0;
  const schlaege = Math.round(t * SCHLAEGE_JE_TAKT * 10) / 10;
  const ms = Math.round(takteInSekunden(t, tempo, startTakt) * 1000);
  const zahl = (x) => String(x).replace('.', ',');
  return `${zahl(rund(t))} Takte · ${zahl(schlaege)} Schläge · ${ms} ms`;
}

/** Nimmt einen Clip von der Fläche. */
export function clipWeg(m, id) {
  const i = stelle(m, id);
  if (i < 0) return m;
  // Der Stem einer eingefrorenen Spur wird nicht weggenommen — erst auftauen.
  if (spurEingefroren(m, m.clips[i].spur)) return m;
  const neu = kopie(m);
  neu.clips.splice(i, 1);
  return neu;
}

/**
 * Wie lang ist die Anordnung, in Takten?
 *
 * Das Ende des letzten Clips, nicht die Zahl der Clips: Eine Fläche mit
 * einem Clip bei Takt 60 ist 61 Takte lang, auch wenn sonst nichts liegt.
 */
export function dauerTakte(m) {
  let ende = 0;
  for (const c of m.clips) ende = Math.max(ende, c.startTakt + c.laengeTakte);
  // Abschnitte zaehlen mit. Nach dem Gruppieren liegen die Clips innen; eine
  // Flaeche, die dann „0 Takte" lang waere, haette keine Uebersicht, kein
  // Fit-to-song und keinen Export-Bereich mehr.
  for (const g of (Array.isArray(m.gruppen) ? m.gruppen : [])) {
    ende = Math.max(ende, g.startTakt + g.laengeTakte);
  }
  return rund(ende);
}

/**
 * Prüft ein Modell und sagt, was nicht stimmt.
 *
 * Eine Prüffunktion, die nur `true`/`false` sagt, ist im Fehlerfall
 * wertlos — man weiss dann, dass etwas kaputt ist, aber nicht was.
 * Wörtlich dieselbe Begründung wie bei `blattPruefen`.
 *
 * @returns {string[]} Leer heisst: alles in Ordnung.
 */
export function pruefe(m) {
  const klagen = [];
  if (!m || typeof m !== 'object') return ['kein Modell'];
  // Ohne eine Spurliste ist nichts weiter zu prüfen: Jede Clipprüfung darunter fragt
  // nach ihrer Länge.
  if (!Array.isArray(m.spuren) || m.spuren.length < 1 || m.spuren.length > SPUREN_MAX) {
    return [...klagen, `spuren ist keine Liste von 1 bis ${SPUREN_MAX} Eintraegen`];
  }
  // Der Summenpegel.
  if (!Number.isFinite(m.masterDb) || m.masterDb < DB_MIN || m.masterDb > DB_MAX) {
    klagen.push(`masterDb ${m.masterDb} liegt nicht zwischen ${DB_MIN} und ${DB_MAX}`);
  }

  m.spuren.forEach((s, i) => {
    const wer = `Spur ${i + 1}`;
    if (!s || typeof s !== 'object') { klagen.push(`${wer}: kein Objekt`); return; }
    if (typeof s.name !== 'string' || !s.name || s.name.length > NAME_MAX) {
      klagen.push(`${wer}: Name "${s.name}"`);
    }
    if (!Number.isInteger(s.farbe) || s.farbe < 0 || s.farbe >= SPUR_FARBEN) {
      klagen.push(`${wer}: farbe ${s.farbe}, erlaubt sind 0 bis ${SPUR_FARBEN - 1}`);
    }
    if (!Number.isFinite(s.db) || s.db < DB_MIN || s.db > DB_MAX) {
      klagen.push(`${wer}: db ${s.db}`);
    }
    if (!Number.isFinite(s.pan) || s.pan < PAN_MIN || s.pan > PAN_MAX) {
      klagen.push(`${wer}: pan ${s.pan}`);
    }
    // Genau `true` oder `false`. Eine `1` wäre in JavaScript wahr und
    // sähe richtig aus; im Rust-Bounce ist sie ein Typfehler.
    if (s.stumm !== true && s.stumm !== false) klagen.push(`${wer}: stumm ist kein Wahrheitswert`);
    if (s.solo !== true && s.solo !== false) klagen.push(`${wer}: solo ist kein Wahrheitswert`);
    // Die Zeilenhöhe. Ganzzahlig, weil sie als Pixel in eine CSS-Variable geht; ein
    // halber Pixel wäre eine Zahl, die kein Schirm zeichnet.
    if (!Number.isInteger(s.hoehe) || s.hoehe < SPUR_HOEHE_MIN || s.hoehe > SPUR_HOEHE_MAX) {
      klagen.push(`${wer}: hoehe ${s.hoehe}, erlaubt sind ${SPUR_HOEHE_MIN} bis ${SPUR_HOEHE_MAX}`);
    }
  });

  // Die Marken. Eine Liste, jede auf der Fläche, keine doppelt und aufsteigend
  // sortiert: `naechsteKante` in der Oberfläche sucht die nächste, und eine
  // unsortierte Liste fände die falsche.
  if (!Array.isArray(m.marken)) {
    klagen.push('marken ist keine Liste');
  } else {
    if (m.marken.length > MARKEN_MAX) klagen.push(`mehr als ${MARKEN_MAX} Marken`);
    let vorher = -1;
    m.marken.forEach((k, i) => {
      if (!k || typeof k !== 'object') { klagen.push(`Marke ${i + 1}: kein Objekt`); return; }
      if (!Number.isFinite(k.takt) || k.takt < 0 || k.takt > TAKTE_MAX) {
        klagen.push(`Marke ${i + 1}: takt ${k.takt}`);
      }
      if (typeof k.name !== 'string' || k.name.length > MARKE_NAME_MAX) {
        klagen.push(`Marke ${i + 1}: Name "${k.name}"`);
      }
      if (k.takt === vorher) klagen.push(`zwei Marken auf Takt ${k.takt}`);
      else if (k.takt < vorher) klagen.push(`Marke ${i + 1} steht vor ihrer Vorgaengerin`);
      vorher = k.takt;
    });
  }

  // Die Regionen. Eine Liste, jede eine Strecke auf der Flaeche, sortiert und ohne
  // Ueberschneidung: Auf dem Band gibt es genau eine Bahn, und `regionBei` liefert
  // genau eine Antwort.
  if (!Array.isArray(m.regionen)) {
    klagen.push('regionen ist keine Liste');
  } else {
    if (m.regionen.length > REGIONEN_MAX) klagen.push(`mehr als ${REGIONEN_MAX} Regionen`);
    let bisVorher = null;
    let vonVorher = null;
    m.regionen.forEach((r, i) => {
      if (!r || typeof r !== 'object') { klagen.push(`Region ${i + 1}: kein Objekt`); return; }
      if (!Number.isFinite(r.vonTakt) || r.vonTakt < 0 || r.vonTakt > TAKTE_MAX) {
        klagen.push(`Region ${i + 1}: vonTakt ${r.vonTakt}`);
      }
      if (!Number.isFinite(r.bisTakt) || r.bisTakt > TAKTE_MAX) {
        klagen.push(`Region ${i + 1}: bisTakt ${r.bisTakt}`);
      }
      if (rund(r.bisTakt - r.vonTakt) < REGION_MIN_TAKTE) {
        klagen.push(`Region ${i + 1}: kuerzer als ${REGION_MIN_TAKTE} Takte`);
      }
      if (typeof r.name !== 'string' || !r.name || r.name.length > REGION_NAME_MAX) {
        klagen.push(`Region ${i + 1}: Name "${r.name}"`);
      }
      if (vonVorher !== null && r.vonTakt < vonVorher) {
        klagen.push(`Region ${i + 1} steht vor ihrer Vorgaengerin`);
      } else if (bisVorher !== null && r.vonTakt < bisVorher) {
        klagen.push(`Region ${i + 1} ueberschneidet ihre Vorgaengerin`);
      }
      bisVorher = r.bisTakt;
      vonVorher = r.vonTakt;
    });
  }

  if (!Array.isArray(m.clips)) return [...klagen, 'clips ist keine Liste'];

  const kennungen = new Set();
  for (const c of m.clips) {
    if (!c.id || kennungen.has(c.id)) klagen.push(`doppelte Kennung ${c.id}`);
    kennungen.add(c.id);
    if (!c.pfad) klagen.push(`${c.id}: kein Pfad`);
    if (!Number.isFinite(c.spur) || c.spur < 0 || c.spur >= m.spuren.length) {
      klagen.push(`${c.id}: Spur ${c.spur} gibt es nicht`);
    }
    if (!Number.isFinite(c.startTakt) || c.startTakt < 0) {
      klagen.push(`${c.id}: Start ${c.startTakt}`);
    }
    if (!Number.isFinite(c.laengeTakte) || c.laengeTakte < laengeMinTakte(m.tempo)) {
      klagen.push(klageLaenge(c));
    }
    if (c.startTakt + c.laengeTakte > TAKTE_MAX) {
      klagen.push(`${c.id} ragt ueber Takt ${TAKTE_MAX} hinaus`);
    }
    // Der Clippegel, auf derselben Skala wie Spurfader und Master.
    if (!Number.isFinite(c.db) || c.db < DB_MIN || c.db > DB_MAX) {
      klagen.push(`${c.id}: db ${c.db}`);
    }
    // Beide Blenden sind endliche Längen, keine Rückwärtsblenden.
    if (!Number.isFinite(c.einblendTakte) || c.einblendTakte < 0) {
      klagen.push(`${c.id}: Einblende ${c.einblendTakte}`);
    }
    if (!Number.isFinite(c.ausblendTakte) || c.ausblendTakte < 0) {
      klagen.push(`${c.id}: Ausblende ${c.ausblendTakte}`);
    }
    // Sie dürfen sich berühren, aber nicht kreuzen. Gekreuzt wäre ein Clip, der seinen
    // Pegel nie erreicht — und ein Modell, das den Bounce zum Reparieren zwingt, ist
    // ein falsches Modell.
    if (rund(c.einblendTakte + c.ausblendTakte) > c.laengeTakte) {
      klagen.push(`${c.id}: Blenden ${c.einblendTakte} + ${c.ausblendTakte} `
        + `passen nicht in ${c.laengeTakte} Takte`);
    }
    // Die Kurvenwahl ist ein bekannter Name oder leer. Leer ist der Ruhezustand und
    // heisst „automatisch"; ein erfundener Name wäre eine Kurve, die die Engine nicht
    // zeichnen kann.
    for (const seite of ['ein', 'aus']) {
      const k = c[`${seite}blendKurve`];
      if (k !== KURVE_AUTO && !KURVEN.includes(k)) {
        klagen.push(`${c.id}: ${seite}blendKurve "${k}" gibt es nicht`);
      }
    }
  }

  // Die Lage zweier Clips derselben Spur.
  //
  // Paarweise und nicht zu dritt.
  for (let i = 0; i < m.clips.length; i++) {
    for (let j = i + 1; j < m.clips.length; j++) {
      const grund = lageKlage(m, m.clips[i], m.clips[j]);
      if (grund) klagen.push(klagePaar(m.clips[i], m.clips[j], grund));
    }
  }
  return klagen;
}

/** Die Zeile von `pruefe` zu einem Clip, der zu kurz ist — eine Fassung, damit `standHinweise` sie erkennt. */
function klageLaenge(c) {
  return `${c.id}: Laenge ${c.laengeTakte}`;
}

/** Die Zeile von `pruefe` zu zwei Clips, deren Lage nicht stimmt. */
function klagePaar(a, b, grund) {
  return `${a.id} und ${b.id} ${grund}`;
}

/**
 * Was die Fläche an gültigen, aber ungewöhnlichen Daten bemerkt — in Zahlen, für die Standzeile.
 *
 * `pruefe` ist für Entwickler: Seine Zeilen heissen „kurz: Laenge 0.0053", mit Punkt, ohne Einheit und
 * ohne zu sagen, ob etwas verloren geht. Ein Dokument darf aber Clips halten, die kürzer sind als die
 * Mindestlänge der Bearbeitung (12 ms), und Clips, die sich nur um Winzigkeiten berühren.
 *
 * @returns {{zuKurz:number, kuerzesteS:number|null, mindestS:number, knapp:number,
 * knappTakte:number|null, rest:string[]}}
 */
export function standHinweise(m) {
  const clips = Array.isArray(m && m.clips) ? m.clips : [];
  const mindest = laengeMinTakte(m && m.tempo);
  const zuKurz = clips.filter((c) => Number.isFinite(c.laengeTakte) && c.laengeTakte < mindest);
  // Knapp ist, was unter einer Ueberblendung liegt.
  const grenze = beruehrungMinTakte(m && m.tempo);
  const knapp = [];
  for (let i = 0; i < clips.length; i += 1) {
    for (let j = i + 1; j < clips.length; j += 1) {
      const ue = ueberlappung(clips[i], clips[j]);
      if (ue > 0 && ue < grenze) knapp.push({ a: clips[i], b: clips[j], takte: ue });
    }
  }
  const erklaert = new Set([
    ...zuKurz.map(klageLaenge),
    ...knapp.map(({ a, b }) => klagePaar(a, b, lageKlage(m, a, b))),
  ]);
  return {
    zuKurz: zuKurz.length,
    kuerzesteS: zuKurz.length
      ? Math.min(...zuKurz.map((c) => takteInSekunden(c.laengeTakte, m.tempo)))
      : null,
    mindestS: LAENGE_MIN_S,
    knapp: knapp.length,
    knappTakte: knapp.length ? knapp[0].takte : null,
    rest: pruefe(m).filter((k) => !erklaert.has(k)),
  };
}

/**
 * Liest die Fläche aus dem Speicher.
 *
 * Jeder Clip wird geprüft, statt dem Speicher zu glauben. Ein Eintrag
 * ohne Pfad wäre ein Clip, der nichts zeigt und nichts kann — dieselbe
 * Vorsicht wie in `pinnwand.js`.
 */
export function lesen(roh) {
  try {
    if (!roh) return vorgabe();
    const d = JSON.parse(roh);
    // Das Tempo gehört zur Fläche, nicht zur Sitzung. Nach der Form, nicht nach `d.v`.
    const marken = markenZerlegen(d && d.marken, true);
    const regionen = regionenZerlegen(d && d.regionen, true);
    const m = {
      v: 2,
      spuren: spurenSauber(d ? d.spuren : undefined, true),
      tempo: tempoSauber(d && d.tempo),
      ...(d?.tempoKarte ? { tempoKarte: JSON.parse(JSON.stringify(d.tempoKarte)) } : {}),
      ...(d?.renderMaster ? { renderMaster: JSON.parse(JSON.stringify(d.renderMaster)) } : {}),
      ...(d?.projektMaster ? { projektMaster: JSON.parse(JSON.stringify(d.projektMaster)) } : {}),
      masterDb: dbSauber(d && d.masterDb, 0),
      // Vorgabe `[]`, und das Schema bleibt v2. Eine Datei ohne
      // Markenliste ist keine ältere Form derselben Sache, sondern eine
      // Fläche ohne Marken.
      marken: marken.liste,
      // Vorgabe `[]`, Schema weiterhin v2. Eine Datei ohne Regionsliste ist eine
      // Fläche ohne Regionen, keine ältere Form.
      regionen: regionen.liste,
      gruppen: gruppenSauber(d && d.gruppen),
      clips: [],
    };
    // Die beiden Felder gibt es nur, wenn es etwas zu tragen gibt.
    if (marken.aussen.length) m.markenAussen = marken.aussen;
    if (regionen.aussen.length) m.regionenAussen = regionen.aussen;
    // Die Listen, wie sie dastanden — solange die Fläche sie nicht ändert, geht jede Liste Bit für
    // Bit zurück (Reihenfolge, Kennzahlen, Doppelte, ferne Einträge, krumme Lagen). Nur wenn die
    // Anzeige etwas zu ändern hätte, wird sie gemerkt: Das ist der Rundlauf Öffnen → ohne Bearbeitung
    // sichern → Öffnen ohne fachlichen Unterschied.
    const rohListen = {};
    if (Array.isArray(d && d.marken) && !listeGleich(marken.liste, d.marken, MARKE_ROH)) rohListen.marken = d.marken;
    if (Array.isArray(d && d.regionen) && !listeGleich(regionen.liste, d.regionen, REGION_ROH)) rohListen.regionen = d.regionen;
    if (Object.keys(rohListen).length) m.rohListen = rohListen;
    // Was gespeichert ist, geht beim Schreiben zurück.
    const wurzel = d && typeof d === 'object' ? rohErfassen(WURZEL_ROH, d, m) : undefined;
    if (wurzel) m.roh = wurzel;
    // Der Bericht, den die Datei schon trägt. Er geht mit, auch wenn die Datei sonst keine
    // Clipliste hat.
    const gesendet = reparaturEintraege(d && d.reparatur, m.spuren.length);
    if (!d || !Array.isArray(d.clips)) {
      if (gesendet.length) m.reparatur = gesendet;
      return m;
    }
    let ergebnis = m;
    const uebrig = [];
    const rohstand = [];
    for (const c of d.clips) {
      // Eine Kennung kommt nur einmal vor. Der zweite Clip mit derselben Kennung hätte
      // den ersten aus der Fläche gedrängt (`clipSetzen` ersetzt nach Kennung), und die
      // Engine weist ein Dokument mit doppelter Kennung ab.
      const kennung = c && typeof c === 'object' && typeof c.id === 'string' ? c.id : '';
      if (kennung && (ergebnis.clips.some((x) => x.id === kennung) || uebrig.some((x) => x.id === kennung))) {
        rohstand.push({ grund: REPARATUR_KENNUNG_DOPPELT, roh: c });
        continue;
      }
      // Erst prüfen, dann umwandeln: Die Frage „nähme die Engine diesen Clip an?“ gilt dem Wert, wie er in
      // der Datei steht.
      //
      // Was auch die Engine nicht annähme, geht in den Bericht, nicht verloren: keine Spur, keine Dauer,
      // kein Pfad — und kein Wert von der falschen Art. Der Rohstand geht vollständig zurück, samt allem, was
      // am Clip hing.
      const mangel = clipUngueltig(c, ergebnis.spuren.length);
      if (mangel !== null) {
        rohstand.push({ grund: mangel, roh: c });
        continue;
      }
      // `lesend`: Das Dokument wird gelesen, nicht bearbeitet.
      const versuch = clipSetzen(ergebnis, c, true);
      if (versuch) {
        ergebnis = versuch;
      } else {
        // Gültig, nur nicht darstellbar: Es geht vollständig durch: Zu tief überlappt oder hinter
        // Takt 4096.
        uebrig.push(c);
      }
    }
    // Eine Kennung kommt nie zweimal in die Datei (oben geprüft), also gibt es hier nichts zu
    // streichen: Was durchgereicht wird, geht Bit für Bit zurück.
    if (uebrig.length) ergebnis.durchgereicht = uebrig;
    const bericht = reparaturListe(gesendet, rohstand);
    if (bericht.length) ergebnis.reparatur = bericht;
    return ergebnis;
  } catch {
    // Privater Modus oder Schrott in der Ablage.
    return vorgabe();
  }
}

/**
 * Schreibt die Fläche in eine Zeichenkette.
 *
 * Immer v2. Ein geöffnetes v1-Projekt ist nach dem nächsten Sichern eine
 * v2-Datei — einmalig, in eine Richtung.
 */
export function schreiben(m) {
  const tempo = tempoSauber(m.tempo);
  const masterDb = dbSauber(m.masterDb, 0);
  const wurzel = m.roh || {};
  return JSON.stringify({
    v: 2,
    // Der gespeicherte Wert, solange er noch zum Modellwert gehört — sonst der
    // Modellwert, also das, was jemand eingestellt hat.
    tempo: rohGehoertZu(WURZEL_ROH, 'tempo', wurzel.tempo, tempo, m) ? wurzel.tempo : tempo,
    masterDb: rohGehoertZu(WURZEL_ROH, 'masterDb', wurzel.masterDb, masterDb, m)
      ? wurzel.masterDb
      : masterDb,
    ...(m.tempoKarte ? { tempoKarte: m.tempoKarte } : {}),
    ...(m.renderMaster ? { renderMaster: m.renderMaster } : {}),
    ...(m.projektMaster ? { projektMaster: m.projektMaster } : {}),
    spuren: m.spuren.map((s) => rohAnwenden(SPUR_ROH, s)),
    marken: listeSchreiben(m.marken, m.rohListen && m.rohListen.marken, m.markenAussen, markenZerlegen, MARKE_ROH),
    regionen: listeSchreiben(m.regionen, m.rohListen && m.rohListen.regionen, m.regionenAussen, regionenZerlegen, REGION_ROH),
    // Unverändert zurück. `import_cut` liest dieses Feld nicht; es steht im Rumpf,
    // damit ein Zwischenspeichern in der Ablage denselben Stand wiederfindet wie die
    // Engine.
    gruppen: gruppenSauber(m.gruppen),
    // Danach, was die Fläche nicht zeigen kann.
    clips: [
      ...m.clips.map((c) => rohAnwenden(CLIP_ROH, c)),
      ...(Array.isArray(m.durchgereicht) ? m.durchgereicht : []),
    ],
    // Der Rohstand der Clips, die die Fläche nicht lesen kann, geht Wort für Wort zurück
    // — auch als leere Liste: Das ist das ausdrückliche Verwerfen, und die Engine liest es
    // so.
    ...(Array.isArray(m.reparatur) ? { reparatur: m.reparatur } : {}),
  });
}

/**
 * Ob eine Liste der Anzeige dieselben Einträge hält wie eine andere — Feld für Feld (`tafel` nennt die
 * Felder), in derselben Reihenfolge, genau (`Object.is`). `andere` darf die Liste aus dem Dokument sein
 * (dann zählt jeder Eintrag, auch der, den die Anzeige nicht zeigt) oder eine zerlegte.
 */
function listeGleich(modell, andere, tafel) {
  if (!Array.isArray(andere) || modell.length !== andere.length) return false;
  const felder = Object.keys(tafel);
  return modell.every((e, i) => {
    const q = andere[i] && typeof andere[i] === 'object' ? andere[i] : {};
    return felder.every((f) => Object.is(e[f], q[f]));
  });
}

/** Die Liste, wie sie in die Datei kommt. */
function listeSchreiben(liste, rohListe, aussen, zerlegen, tafel) {
  const jetzt = Array.isArray(liste) ? liste : [];
  if (Array.isArray(rohListe) && listeGleich(jetzt, zerlegen(rohListe).liste, tafel)) return rohListe;
  return [...jetzt.map((e) => rohAnwenden(tafel, e)), ...(Array.isArray(aussen) ? aussen : [])];
}

/**
 * Warum dieser Clip einer Datei ungültig ist — `null`, wenn die Engine ihn aus einer Sicht annähme
 * (`import_cut`): eine Kennung, ein Pfad, eine Spur, die es gibt, ein Anfang ab 0 und eine positive Dauer, jeweils
 * vom richtigen Typ. Ein gültiger Clip, den die Fläche nicht zeigen kann, wird durchgereicht; alles andere ist
 * kein Clip des Dokuments, sondern Schrott in der Datei und kommt vollständig in den Bericht.
 *
 * Geprüft wird der Rohwert, und zwar bevor `clipSetzen` ihn rundet oder umwandelt.
 *
 * @param {number} spuren So viele Spuren hat die Fläche.
 * @returns {string|null}
 */
function clipUngueltig(c, spuren) {
  const grund = clipAblehnung(c, spuren);
  if (grund !== null) return grund;
  return typeof c.id === 'string' && c.id ? null : 'ohne Kennung';
}

// ── Der Reparaturbericht
//
// Ungültiges geht nie still verloren.

/** Der Grund für einen Clip, dessen Kennung schon ein anderer trägt (die Engine weist das ab). */
export const REPARATUR_KENNUNG_DOPPELT = 'Kennung kommt doppelt vor';

/**
 * Warum die Engine einen Clip einer Sicht nicht annimmt (`import_cut`, `cut_clip_rejection` in
 * `engine/src/projekt/migration.rs`) — `null`, wenn sie ihn annähme.
 *
 * Dieselben Sätze wie die Engine, in derselben Reihenfolge: Ein Bericht, den die Fläche aus
 * einer Datei schreibt, und einer, den die Engine aus dem Dokument schreibt, sagen dasselbe über
 * denselben Clip.
 *
 * @param {number} spuren So viele Spuren hat die Fläche.
 * @returns {string|null}
 */
export function clipAblehnung(c, spuren) {
  const o = c && typeof c === 'object' ? c : {};
  if (typeof o.pfad !== 'string' || !o.pfad) return 'ohne Pfad';
  if (!(ZAHL(o.laengeTakte) && o.laengeTakte > 0)) return 'keine positive Dauer';
  if (!(ZAHL(o.startTakt) && o.startTakt >= 0)) return 'Anfang fehlt oder ist negativ';
  if (!Number.isInteger(o.spur) || o.spur < 0) return 'ohne gültige Spur';
  if (o.spur >= spuren) return `Spur ${o.spur + 1} gibt es nicht`;
  return null;
}

/**
 * Die Einträge einer Liste `reparatur` aus einer Datei, jeder als `{ grund, roh }` — wie die
 * Engine sie liest (`cut_repair_sent`): Ein Eintrag ohne `roh` ist ein Clip, den jemand
 * unmittelbar in die Liste gelegt hat, und wird eingewickelt, nicht verworfen.
 */
function reparaturEintraege(liste, spuren) {
  if (!Array.isArray(liste)) return [];
  const geraten = (roh) => clipAblehnung(roh, spuren) ?? 'nicht geprüft';
  return liste.map((e) => {
    if (e && typeof e === 'object' && 'roh' in e) {
      return { grund: typeof e.grund === 'string' ? e.grund : geraten(e.roh), roh: e.roh };
    }
    return { grund: geraten(e), roh: e };
  });
}

/** Die gesendete Liste und was neu dazukam — derselbe Rohstand nur einmal. */
function reparaturListe(gesendet, neu) {
  const liste = [...gesendet];
  const schon = new Set(liste.map((e) => JSON.stringify(e.roh)));
  for (const e of neu) {
    const schluessel = JSON.stringify(e.roh);
    if (schon.has(schluessel)) continue;
    schon.add(schluessel);
    liste.push(e);
  }
  return liste;
}

function reparaturName(roh, i) {
  const o = roh && typeof roh === 'object' ? roh : {};
  if (typeof o.name === 'string' && o.name) return o.name;
  if (typeof o.pfad === 'string' && o.pfad) return o.pfad.split(/[\\/]/).pop() || o.pfad;
  return `Eintrag ${i + 1}`;
}

/** Warum die Fläche einen Clip nicht zeigt, den die Engine annähme. */
function durchgereichtGrund(c) {
  return ZAHL(c.startTakt) && ZAHL(c.laengeTakte) && c.startTakt + c.laengeTakte > TAKTE_MAX
    ? `endet hinter Takt ${TAKTE_MAX}`
    : 'liegt zu tief auf einem anderen Clip';
}

/**
 * Die Clips einer Spur, die die Fläche nicht zeigt, aber hält (`durchgereicht`) — mit Namen und Grund. Das Einfrieren
 * braucht sie: Der Renderauftrag besteht aus `modell.clips`, die Engine nimmt danach aber alle Originale der Spur aus dem
 * Klang. Wo es solche Clips gibt, sagt das Einfrieren vor dem Schreiben ab (`einfrieren`, `schnitt-automation.js`).
 *
 * @param {object} m Die Fläche.
 * @param {number} i Die Spurnummer.
 * @returns {{name: string, grund: string}[]}
 */
export function spurNichtDargestellt(m, i) {
  const durch = Array.isArray(m && m.durchgereicht) ? m.durchgereicht : [];
  return durch.filter((c) => c && c.spur === i)
    .map((c) => ({ name: durchgereichterName(c), grund: durchgereichtGrund(c) }));
}

/**
 * Welche durchgereichten Clips klingen — für Export und Abspielkopf.
 *
 * Auch einen zu tief überlappten Clip nimmt die Engine an.
 *
 * @param {object} m Die Fläche.
 * @returns {{klingen: object[], fehlen: {name: string, grund: string}[]}} `klingen`: die Clips, die mit hinausgehen;
 * `fehlen`: die, die die Engine nicht rechnen kann — mit Namen und Grund.
 */
export function durchgereichteFuerKlang(m) {
  const durch = Array.isArray(m && m.durchgereicht) ? m.durchgereicht : [];
  if (!durch.length) return { klingen: [], fehlen: [] };
  const leer = kopie(m);
  leer.clips = [];
  delete leer.durchgereicht;
  const klingen = [];
  const fehlen = [];
  for (const c of durch) {
    const allein = clipSetzen(leer, c, true);
    const eigen = allein ? allein.clips.find((k) => k.id === c.id) : null;
    if (eigen) klingen.push(eigen);
    else fehlen.push({ name: durchgereichterName(c), grund: durchgereichtGrund(c) });
  }
  return { klingen, fehlen };
}

/**
 * Was die Fläche an Clips nicht zeigen kann — für den Bericht.
 *
 * `rohstand`: Clips, die auch die Engine nicht annähme; sie bleiben Wort für Wort in der Datei und
 * lassen sich verwerfen. `durchgereicht`: Clips, die die Engine annähme und die Fläche nur nicht
 * zeigt; sie bleiben Clips des Dokuments.
 *
 * @returns {{rohstand: {name: string, grund: string}[], durchgereicht: {name: string, grund: string}[]}}
 */
export function reparaturBericht(m) {
  const roh = Array.isArray(m && m.reparatur) ? m.reparatur : [];
  const durch = Array.isArray(m && m.durchgereicht) ? m.durchgereicht : [];
  return {
    rohstand: roh.map((e, i) => ({
      name: reparaturName(e.roh, i),
      grund: typeof e.grund === 'string' ? e.grund : '',
    })),
    durchgereicht: durch.map((c) => ({ name: durchgereichterName(c), grund: durchgereichtGrund(c) })),
  };
}

/**
 * Verwirft den Rohstand — die ausdrückliche Tat. Sie schreibt die leere Liste, und die geht an die
 * Engine; ein Strg+Z der Fläche holt den Rohstand mit dem Stand davor zurück.
 *
 * @returns {object|null} `null`, wenn es nichts zu verwerfen gibt.
 */
export function reparaturVerwerfen(m) {
  if (!Array.isArray(m.reparatur) || m.reparatur.length === 0) return null;
  const neu = kopie(m);
  neu.reparatur = [];
  return neu;
}

// ── Der Name eines Schrittes
//
// Eine Rückgängig-Aktion nennt, was sie zurücknimmt — gleich ob der Schritt in der Fläche liegt oder in der Engine. Die Engine
// nennt ihre Schritte aus dem Unterschied zweier Stände (`engine/src/projekt/bearbeitung/marke.rs`: „Clip verschoben“, „3 Clips
// verschoben“, „Clip geteilt“).

/** Die Schreibweise der Engine (`zaehlung` in `marke.rs`): „Clip geteilt“, „3 Clips geteilt“. */
function zaehlung(n, ein, mehr, tat) {
  return n === 1 ? `${ein} ${tat}` : `${n} ${mehr} ${tat}`;
}

/** Hält die Liste aus Teilen als ein Satz: bis zu drei, mit Komma und „und“ — wie die Engine („A, B und C geändert“). */
function teileSatz(teile) {
  const t = teile.slice(0, 3);
  if (t.length <= 1) return t[0] ?? '';
  return `${t.slice(0, -1).join(', ')} und ${t[t.length - 1]}`;
}

/**
 * Der Unterschied entscheidet, nicht die Taste. Ein Schritt aus Ziehen, Kürzen und Löschen heisst, was er wirklich
 * änderte; die Reihenfolge der Teile ist die Bedeutung (geteilt vor verschoben vor gekürzt vor Pegel). Ein Stand ohne
 * erkennbaren Unterschied heisst „Änderung der Fläche“ — der Name sagt nie etwas, was nicht geschah.
 *
 * @param {string} vorher Der Stand davor.
 * @param {string} nachher Der Stand danach.
 * @returns {string}
 */
/**
 * War der Schritt von `a` nach `b` der Umzug einer Spur? Dann von wo nach wo — sonst `null`.
 *
 * Ohne das hiesse der Schritt nach seiner Zerlegung: „3 Clips verschoben und Spurpegel von 2 Spuren geändert“ für
 * einen einzigen Zug am Griff.
 */
function spurUmzug(a, b) {
  const n = a.spuren.length;
  if (n < 2 || n !== b.spuren.length) return null;
  const bild = (s) => JSON.stringify({ ...s, name: '' });
  const vorher = a.spuren.map(bild);
  const nachher = b.spuren.map(bild);
  let oben = 0;
  while (oben < n && vorher[oben] === nachher[oben]) oben += 1;
  if (oben === n) return null;
  let unten = n - 1;
  while (vorher[unten] === nachher[unten]) unten -= 1;
  const ziel = schreiben(b);
  for (const [von, nach] of [[oben, unten], [unten, oben]]) {
    const versuch = spurVerschieben(a, von, nach);
    if (versuch && schreiben(versuch) === ziel) return { von, nach };
  }
  return null;
}

/**
 * Dasselbe für zwei gespeicherte Stände — für Rückgängig und Wiederholen: Die Fläche führt damit nach, was sie je
 * Platz hält (gewählte Spur, Zielspur der Einfügestelle, offene Bahnen), wenn ein Schritt eine Spur umziehen lässt.
 *
 * @returns {{von: number, nach: number}|null}
 */
export function spurUmzugZwischen(vorher, nachher) {
  if (typeof vorher !== 'string' || typeof nachher !== 'string' || vorher === nachher) return null;
  return spurUmzug(lesen(vorher), lesen(nachher));
}

export function schrittName(vorher, nachher) {
  const a = lesen(vorher);
  const b = lesen(nachher);
  const umzug = spurUmzug(a, b);
  if (umzug) return `Spur von Platz ${umzug.von + 1} auf Platz ${umzug.nach + 1} gestellt`;
  const alt = new Map(a.clips.map((c) => [c.id, c]));
  const jetzt = new Map(b.clips.map((c) => [c.id, c]));
  const dazu = b.clips.filter((c) => !alt.has(c.id));
  const weg = a.clips.filter((c) => !jetzt.has(c.id));
  const bleiben = b.clips.filter((c) => alt.has(c.id));
  const gleich = (c, f) => Object.is(alt.get(c.id)[f], c[f]);
  const aendert = (c, felder) => felder.some((f) => !gleich(c, f));
  const teile = [];

  const kuerzer = bleiben.filter((c) => c.laengeTakte < alt.get(c.id).laengeTakte);
  const geteilt = dazu.length > 0 && weg.length === 0 ? Math.min(dazu.length, kuerzer.length) : 0;
  if (geteilt > 0) teile.push(zaehlung(geteilt, 'Clip', 'Clips', 'geteilt'));
  if (dazu.length - geteilt > 0) {
    const n = dazu.length - geteilt;
    teile.push(weg.length > 0 ? zaehlung(n, 'Clip', 'Clips', 'ersetzt') : zaehlung(n, 'Clip', 'Clips', 'hinzugefügt'));
  }
  if (weg.length > 0 && !(dazu.length - geteilt > 0 && teile[teile.length - 1].endsWith('ersetzt'))) {
    teile.push(zaehlung(weg.length, 'Clip', 'Clips', 'gelöscht'));
  }
  // Verschoben: Anfang oder Spur anders, aber derselbe Ausschnitt in derselben Länge.
  const verschoben = bleiben.filter((c) => aendert(c, ['startTakt', 'spur']) && gleich(c, 'laengeTakte') && gleich(c, 'quelleStartS'));
  if (verschoben.length > 0) teile.push(zaehlung(verschoben.length, 'Clip', 'Clips', 'verschoben'));
  const laenger = bleiben.filter((c) => c.laengeTakte > alt.get(c.id).laengeTakte);
  const nurKuerzer = kuerzer.length - geteilt;
  if (nurKuerzer > 0) teile.push(zaehlung(nurKuerzer, 'Clip', 'Clips', 'gekürzt'));
  if (laenger.length > 0) teile.push(zaehlung(laenger.length, 'Clip', 'Clips', 'verlängert'));
  const slip = bleiben.filter((c) => gleich(c, 'laengeTakte') && !gleich(c, 'quelleStartS') && gleich(c, 'startTakt'));
  if (slip.length > 0) teile.push(zaehlung(slip.length, 'Ausschnitt', 'Ausschnitte', 'verschoben'));
  // Die Quelle ersetzt: derselbe Clip an derselben Stelle, ein anderer Pfad. Der Name, der dabei dem neuen Pfad folgt (die
  // Vorgabe), ist keine eigene Handlung und steht nicht noch einmal da.
  const quelle = bleiben.filter((c) => aendert(c, ['pfad']));
  if (quelle.length > 0) teile.push(quelle.length === 1 ? 'Quelle ersetzt' : `Quelle von ${quelle.length} Clips ersetzt`);
  // Eigenschaften eines Clips, die bei sonst gleicher Lage anders sind.
  const eigen = [
    [['db'], 'Pegel'], [['einblendTakte', 'ausblendTakte', 'einblendKurve', 'ausblendKurve'], 'Blende'],
    [['polaritaet'], 'Polarität'], [['versatzMs'], 'Zeitlage'], [['tonhoeheHalbtoene', 'tonhoeheModus'], 'Tonhöhe'],
    [['warp'], 'Tempoangleich'], [['name'], 'Name'], [['stumm'], 'Stumm'], [['farbe'], 'Clipfarbe'],
  ];
  for (const [felder, wort] of eigen) {
    const n = bleiben.filter((c) => aendert(c, felder) && !(wort === 'Name' && aendert(c, ['pfad']))).length;
    if (n > 0) teile.push(n === 1 ? `${wort} eines Clips geändert` : `${wort} von ${n} Clips geändert`);
  }
  // Die Spuren, das Tempo, der Summenpegel, die Marken, die Regionen.
  if (a.spuren.length !== b.spuren.length) {
    const d = b.spuren.length - a.spuren.length;
    teile.push(d > 0 ? zaehlung(d, 'Spur', 'Spuren', 'angelegt') : zaehlung(-d, 'Spur', 'Spuren', 'entfernt'));
  } else {
    const spur = (felder, wort) => {
      const n = b.spuren.filter((s, i) => felder.some((f) => JSON.stringify(s[f]) !== JSON.stringify(a.spuren[i][f]))).length;
      if (n > 0) teile.push(n === 1 ? `${wort} geändert` : `${wort} von ${n} Spuren geändert`);
    };
    spur(['db'], 'Spurpegel');
    spur(['pan'], 'Panorama');
    spur(['stumm', 'solo'], 'Stumm/Solo');
    spur(['kette'], 'Spurkette');
    spur(['name', 'farbe'], 'Spurname');
  }
  if (a.tempo !== b.tempo) teile.push('Tempo geändert');
  if (a.masterDb !== b.masterDb) teile.push('Summenpegel geändert');
  if (JSON.stringify(a.marken) !== JSON.stringify(b.marken)) {
    teile.push(b.marken.length > a.marken.length ? 'Marke gesetzt' : (b.marken.length < a.marken.length ? 'Marke entfernt' : 'Marke geändert'));
  }
  if (JSON.stringify(a.regionen) !== JSON.stringify(b.regionen)) {
    teile.push(b.regionen.length > a.regionen.length ? 'Region angelegt' : (b.regionen.length < a.regionen.length ? 'Region entfernt' : 'Region geändert'));
  }
  return teile.length ? teileSatz(teile) : 'Änderung der Fläche';
}

// ── Das Beatgrid eines Clips
//
// Drei reine Funktionen, und sie stehen hier und nicht in der Zeichenroutine:
// Dieselbe Rechnung beantwortet „wo male ich die Striche" und „worauf rastet
// dieser Clip".

/**
 * Das Gitter eines Clips — oder gar keins.
 *
 * Der eine Leseweg, wie `Eintrag::gitter()` in der Engine: Ein halbes Gitter gilt
 * als keines. Ein Strich an einem erfundenen Ort wäre schlimmer als kein Strich.
 *
 * @returns {{ankerS:number, intervallS:number, schlaegeJeTakt:number}|null}
 */
export function clipGitter(clip) {
  const intervallS = Number(clip?.intervallS);
  const ankerS = Number(clip?.ankerS);
  if (!Number.isFinite(intervallS) || intervallS <= 0) return null;
  if (!Number.isFinite(ankerS)) return null;
  const takt = Number(clip.schlaegeJeTakt);
  return {
    ankerS,
    intervallS,
    schlaegeJeTakt: Number.isInteger(takt) && takt > 0 ? takt : SCHLAEGE_JE_TAKT,
  };
}

/**
 * Wie weit hinter der linken Kante die erste Eins des Clips liegt —
 * in Takten der Fläche.
 *
 * Das ist die ganze Rechnung hinter dem Clip-Anker:
 *
 * ```
 *   periode = intervallS * schlaegeJeTakt        Sekunden je Quelltakt
 *   k       = ceil((quelleStartS - ankerS) / periode)
 *   ersterS = ankerS + k * periode               erste Eins IM Clip
 *   versatz = (ersterS - quelleStartS) / sekJeTakt
 * ```
 *
 * Damit wird aus dem Rasten eine Zeile: `raste(roh + versatz) - versatz` legt die
 * Eins auf die Rasterstelle statt die Kante.
 *
 * @returns {number|null} `null`, wenn der Clip kein Gitter hat.
 */
export function ankerVersatzTakte(clip, tempo) {
  const g = clipGitter(clip);
  if (!g) return null;
  const periode = g.intervallS * g.schlaegeJeTakt;
  const q = Number(clip.quelleStartS) || 0;
  const k = Math.ceil((q - g.ankerS) / periode - 1e-9);
  const ersterS = g.ankerS + k * periode;
  const sekJeTakt = (60 / tempoSauber(tempo)) * SCHLAEGE_JE_TAKT;
  // Mit Zeitdehnung ist eine Quellsekunde `dehnung` Flaechensekunden. Bei
  // wirkendem Angleich faellt der Versatz dadurch auf ganze Takte: Die Eins liegt
  // dann ohnehin auf einer Taktlinie, und der Anker hat nichts mehr zu schieben.
  if ((clip.warp === true && warpKontextVon(clip)) || tempo?.tempoKarte) return warpTaktBeiQuelle(clip, ersterS, tempo, clipDehnung(clip, tempo));
  return rund(((ersterS - q) * clipDehnung(clip, tempo)) / sekJeTakt);
}

/**
 * Die Schläge des Clips im Fenster `[vonS, bisS]` — in Quellsekunden.
 *
 * Für die Striche in der Kachel. Zurück kommt je Schlag seine Quellzeit und
 * ob er eine Eins ist; die Umrechnung auf Pixel macht die Zeichenroutine,
 * weil nur sie die Breite kennt.
 *
 * @returns {Array<{s:number, eins:boolean}>} leer, wenn es kein Gitter gibt.
 */
export function gridSchlaege(clip, vonS, bisS, hoechstens = 4096) {
  const g = clipGitter(clip);
  if (!g) return [];
  const von = Number(vonS);
  const bis = Number(bisS);
  if (!Number.isFinite(von) || !Number.isFinite(bis) || !(bis > von)) return [];
  const heraus = [];
  const k0 = Math.ceil((von - g.ankerS) / g.intervallS - 1e-9);
  for (let k = k0; heraus.length < hoechstens; k += 1) {
    const s = g.ankerS + k * g.intervallS;
    if (s > bis) break;
    // `((k % n) + n) % n`, damit auch negative k richtig fallen: In
    // JavaScript ist `-1 % 4` gleich `-1`, nicht `3`.
    const rest = ((k % g.schlaegeJeTakt) + g.schlaegeJeTakt) % g.schlaegeJeTakt;
    heraus.push({ s, eins: rest === 0 });
  }
  return heraus;
}

/**
 * Schaltet den Clip-Anker eines Clips an oder aus.
 *
 * Wie jede andere Operation: neues Modell, oder `null`, wenn es den Clip
 * nicht gibt.
 */
export function clipAnkerSetzen(m, id, an) {
  const i = stelle(m, id);
  if (i < 0) return null;
  return clipSetzen(m, { ...m.clips[i], ankerAn: an !== false });
}

// ── Der Tempo-Angleich je Clip
//
// Vier Funktionen, und sie stehen neben den Gitterfunktionen, weil sie
// dieselbe Frage von der anderen Seite beantworten: Das Gitter sagt, wo die
// Schläge der Quelle liegen; die Dehnung sagt, wie lang eine Quellsekunde
// auf der Fläche ist. Beide Antworten müssen zusammenpassen, sonst zeichnet
// die Kachel Striche an Stellen, an denen nichts klingt.

/**
 * Wie weit die Dehnung höchstens von 1 abweichen darf — ±8 %.
 */
export const WARP_ABWEICHUNG_MAX = 0.08;

/**
 * Die Rundungsluft an der Grenze — die sechs Nachkommastellen, auf die
 * Gitter und Dehnung gerundet werden.
 *
 * `Math.abs(1.08 - 1)` ist 0,08000000000000007 — der Wert auf der Grenze fällt
 * sonst durch seine eigene Grenze.
 */
const WARP_LUFT = 1e-6;

/**
 * Was der Tempo-Angleich für diesen Clip bedeutet — eine Auskunft, kein
 * Schalter.
 *
 * Zurück kommt immer ein Objekt, auch ohne Gitter. Wer nur die Zahl will,
 * nimmt [`clipDehnung`]; wer der Kachel etwas hinschreiben will, braucht
 * `grund` und `prozent`.
 *
 * @returns {{an:boolean, gitter:boolean, clipBpm:number, roh:number,
 *            dehnung:number, prozent:number, wirkt:boolean, grund:string}}
 */
function warpBasisLage(clip, tempo) {
  const an = clip && clip.warp === true;
  const g = clipGitter(clip);
  const projekt = tempoSauber(tempo);
  if (!g) {
    return {
      an,
      gitter: false,
      clipBpm: 0,
      roh: 1,
      dehnung: 1,
      prozent: 0,
      wirkt: false,
      grund: 'kein Beatgrid',
    };
  }
  // Ein Schlag dauert `intervallS` Sekunden, die Quelle hat also
  // 60/intervallS Schläge je Minute.
  const clipBpm = 60 / g.intervallS;
  const roh = clipBpm / projekt;
  const drin = Number.isFinite(roh) && roh > 0
    && Math.abs(roh - 1) <= WARP_ABWEICHUNG_MAX + WARP_LUFT;
  return {
    an,
    gitter: true,
    clipBpm: runde1(clipBpm),
    roh,
    // Gerundet wie das Gitter selbst, sechs Stellen: Bei vier wäre 1,032258 zu
    // 1,0323 geworden — nach 300 Schlägen 0,7 ms daneben. Und dieselbe gerundete
    // Zahl geht an die Engine und in `clipQuelleSpanneS`, sonst zeichnete die Kachel
    // eine Spur anders, als die Engine rechnet.
    dehnung: an && drin ? rundS(roh) : 1,
    prozent: runde1((roh - 1) * 100),
    wirkt: an && drin,
    grund: drin ? '' : 'zu weit',
  };
}

/**
 * Der wirkende Streckfaktor eines Clips: Flächensekunden je Quellsekunde.
 *
 * `1` heißt „nichts tun“ — kein Gitter, Schalter aus, oder weiter als ±8 %
 * vom Projekttempo entfernt. Genau diese Zahl geht als `clips[].dehnung`
 * an die Engine.
 */
export function clipDehnung(clip, tempo) {
  return warpBasisLage(clip, tempo).dehnung;
}

/**
 * Die eine Umrechnung von Takten in Quellzeit, und sie steht hier, weil
 * drei Zeichenroutinen sie brauchen: die Detailwelle, die Miniatur und die
 * Beatgrid-Striche. Ohne Dehnung ist eine Quellsekunde eine Flächensekunde;
 * mit Dehnung ist sie `dehnung` Flächensekunden, der Clip verbraucht also
 * entsprechend weniger Quelle.
 *
 * Und daran liegt es, dass die Striche mit Angleich auf dem Lineal
 * landen, ohne dass jemand sie dorthin schiebt:
 * `intervallS * dehnung = 60 / projekt_bpm`.
 */
export function clipQuelleSpanneS(clip, tempo) {
  const sekJeTakt = (60 / tempoSauber(tempo)) * SCHLAEGE_JE_TAKT;
  const laenge = Number(clip && clip.laengeTakte) || 0;
  if (clip?.warp === true && warpKontextVon(clip)) return warpQuelleBei(clip,laenge,tempo,clipDehnung(clip,tempo)) - (clip.quelleStartS||0);
  if (tempo?.tempoKarte || Array.isArray(tempo)) return taktSpanneSekunden(clip.startTakt||0,laenge,tempo)/clipDehnung(clip,tempo);
  return rundS((laenge * sekJeTakt) / clipDehnung(clip, tempo));
}

/**
 * Die Vorgabe des Schalters für einen frisch abgelegten Clip.
 *
 * An, sobald ein Gitter da ist und die Abweichung ins Fenster passt —
 * „wer nichts anfasst, bekommt, was er meint“. Ein Clip ohne Gitter oder
 * mit 21 % Abweichung startet aus; einzuschalten, was ohnehin nicht wirkt,
 * wäre ein Schalter, der lügt.
 */
function warpVorgabe(clip, tempo) {
  // Nur `intervallS` zählt hier. Der rohe Clip hat seine Felder noch nicht durch
  // `clipSetzen` gebracht; ein fehlendes `ankerS` liesse `clipGitter` `null` sagen
  // und die Vorgabe für einen Clip ausfallen, der sehr wohl ein Gitter bekommt.
  const intervallS = Number(clip && clip.intervallS);
  if (!Number.isFinite(intervallS) || intervallS <= 0) return false;
  return warpLage({ intervallS: rundS(intervallS), ankerS: 0, warp: true }, tempo).wirkt;
}

/**
 * Schaltet den Tempo-Angleich eines Clips an oder aus.
 *
 * Der Schalter lässt sich auch dann umlegen, wenn er gerade nicht wirkt
 * — wer das Projekttempo danach passend stellt, soll nicht noch einmal
 * klicken müssen. Was er tut, sagt `warpLage`.
 */
export function clipWarpSetzen(m, id, an) {
  const i = stelle(m, id);
  if (i < 0) return null;
  return clipSetzen(m, { ...m.clips[i], warp: an === true });
}

// ── Automationspunkte je Spur
//
// Reine Rechnung, und sie steht hier und nicht in `schnitt-automation.js`: Die
// Bahn zeichnet und schickt, gerechnet wird an einer Stelle — und diese Stelle
// lässt sich ohne Browser prüfen.
//
// Die Punkte selbst gehören nicht ins Flächenmodell.

/** Die drei Kurven, wortgleich mit `Kurve::wort` in `projekt/automation.rs`. */
export const AUTO_KURVEN = ['linear', 'gehalten', 'exponentiell'];

/**
 * Dieselbe Zahl wie `EXP_KRUEMMUNG` in `engine/src/projekt/automation.rs`,
 * und dieselbe Formel. Eine zweite Krümmung hier hiesse, dass die Linie im
 * Bild etwas anderes sagt als der Wert, den die Engine rechnet.
 */
const AUTO_EXP = 4.0;

/** Das Wort, das gilt — Unbekanntes wird linear, wie in der Engine. */
export function autoKurve(wort) {
  return AUTO_KURVEN.includes(wort) ? wort : 'linear';
}

/**
 * Der Wert zwischen zwei Punkten, `anteil` von 0 bis 1.
 *
 * Zwilling von `Kurve::mische`. Die Kurve gehört dem linken Punkt: Sie
 * beschreibt das Stück, das von ihm zum nächsten führt.
 */
export function autoMische(kurve, von, bis, anteil) {
  const t = Math.min(1, Math.max(0, Number(anteil) || 0));
  if (autoKurve(kurve) === 'gehalten') return von;
  if (autoKurve(kurve) === 'exponentiell') {
    const form = Math.expm1(AUTO_EXP * t) / Math.expm1(AUTO_EXP);
    return von + (bis - von) * form;
  }
  return von + (bis - von) * t;
}

/**
 * Der Wert einer Punktliste zu einem Takt — oder `null`, wenn sie leer ist.
 *
 * Zwilling von `wert_zur_zeit`. Vor dem ersten und hinter dem letzten Punkt
 * hält die Liste ihren Rand; das ist die einzige Wahl, die nichts erfindet.
 */
export function autoWert(punkte, takt) {
  const liste = Array.isArray(punkte) ? punkte : [];
  if (!liste.length) return null;
  const erster = liste[0];
  const letzter = liste[liste.length - 1];
  if (takt <= erster.takt) return erster.wert;
  if (takt >= letzter.takt) return letzter.wert;
  for (let i = 0; i + 1 < liste.length; i += 1) {
    const links = liste[i];
    const rechts = liste[i + 1];
    if (takt < links.takt || takt >= rechts.takt) continue;
    const spanne = rechts.takt - links.takt;
    if (spanne <= 0) return rechts.wert;
    return autoMische(links.kurve, links.wert, rechts.wert, (takt - links.takt) / spanne);
  }
  return letzter.wert;
}

/** Ein Takt auf ganze Ticks gerundet (960 je Viertel, 3840 je Takt). */
export const AUTO_TICKS_JE_TAKT = 3840;

/**
 * Derselbe Takt, aber auf einem ganzen Tick.
 *
 * Warum gerundet wird: Das Dokument hält die Zeit als ganzen Tick plus
 * einen Subtick-Bruch. Zwei Punkte, die sich nur im Bruch unterscheiden,
 * sind für das Auge derselbe Punkt und für den Validator zwei — und ein
 * Tick ist 1/3840 Takt, bei 120 px je Takt also ein Dreissigstel Pixel.
 */
export function autoRaste(takt) {
  const t = Number(takt);
  if (!Number.isFinite(t)) return 0;
  return Math.max(0, Math.round(t * AUTO_TICKS_JE_TAKT)) / AUTO_TICKS_JE_TAKT;
}

/** Ein Wert im erlaubten Parameterbereich; ohne Grenzen bleibt es 0 bis 1. */
export function autoWertSauber(wert, min = 0, max = 1) {
  const w = Number(wert);
  const unten = Number.isFinite(Number(min)) ? Number(min) : 0;
  const oben = Number.isFinite(Number(max)) && Number(max) >= unten ? Number(max) : 1;
  if (!Number.isFinite(w)) return unten;
  return Math.min(oben, Math.max(unten, w));
}

/** Die Liste aufsteigend, ohne zwei Punkte auf demselben Tick. */
function autoGeordnet(punkte, min = 0, max = 1) {
  const sauber = punkte
    .filter((p) => p && Number.isFinite(p.takt) && Number.isFinite(p.wert))
    .map((p) => ({
      id: String(p.id || ''),
      takt: autoRaste(p.takt),
      wert: autoWertSauber(p.wert, min, max),
      kurve: autoKurve(p.kurve),
    }))
    .sort((a, b) => a.takt - b.takt);
  const aus = [];
  for (const p of sauber) {
    // Der letzte auf derselben Zeit gewinnt — dieselbe Regel wie `geordnet`
    // in der Engine. Ein Fehler wäre hier eine Absage für eine Geste, die
    // die Oberfläche gar nicht verhindern kann.
    if (aus.length && aus[aus.length - 1].takt === p.takt) aus[aus.length - 1] = p;
    else aus.push(p);
  }
  return aus;
}

/**
 * Setzt einen Punkt. Liegt schon einer auf diesem Tick, gewinnt der neue.
 *
 * @returns {Array} die neue, geordnete Liste
 */
export function autoPunktSetzen(punkte, takt, wert, kurve, min = 0, max = 1) {
  const liste = Array.isArray(punkte) ? punkte : [];
  const t = autoRaste(takt);
  const neu = {
    id: `p${Math.round(t * AUTO_TICKS_JE_TAKT)}`,
    takt: t,
    wert: autoWertSauber(wert, min, max),
    kurve: autoKurve(kurve),
  };
  return autoGeordnet([...liste.filter((p) => autoRaste(p.takt) !== t), neu], min, max);
}

/** Nimmt den Punkt an dieser Stelle weg. */
export function autoPunktWeg(punkte, index, min = 0, max = 1) {
  const liste = Array.isArray(punkte) ? punkte : [];
  if (index < 0 || index >= liste.length) return null;
  return autoGeordnet(liste.filter((_, i) => i !== index), min, max);
}

/**
 * Wie weit ein Punkt wandern darf, ohne seine Nachbarn zu überholen.
 *
 * Er darf sie nicht überholen, und das ist keine Bequemlichkeit. Eine
 * Punktliste im Dokument muss streng aufsteigend sein (`projekt/validation.rs`);
 * ein Punkt, der über seinen Nachbarn hinausrutscht, ergäbe ein Dokument,
 * das die Engine abweist — und zwar erst beim Sichern, lange nach der Geste.
 */
export function autoGrenzen(punkte, index) {
  const liste = Array.isArray(punkte) ? punkte : [];
  if (index < 0 || index >= liste.length) return null;
  const ein = 1 / AUTO_TICKS_JE_TAKT;
  return {
    min: index > 0 ? autoRaste(liste[index - 1].takt) + ein : 0,
    max: index + 1 < liste.length ? autoRaste(liste[index + 1].takt) - ein : Number.POSITIVE_INFINITY,
  };
}

/** Verschiebt einen Punkt, geklemmt zwischen seine Nachbarn und den Parameterbereich. */
export function autoPunktVerschieben(punkte, index, takt, wert, min = 0, max = 1) {
  const liste = Array.isArray(punkte) ? punkte : [];
  const grenzen = autoGrenzen(liste, index);
  if (!grenzen) return null;
  const t = Math.min(grenzen.max, Math.max(grenzen.min, autoRaste(takt)));
  const neu = liste.map((p, i) => (i === index
    ? { ...p, takt: autoRaste(t), wert: autoWertSauber(wert, min, max) }
    : p));
  return autoGeordnet(neu, min, max);
}

/** Setzt die Kurve eines Punktes — das Stück zu seinem Nachfolger. */
export function autoKurveSetzen(punkte, index, kurve, min = 0, max = 1) {
  const liste = Array.isArray(punkte) ? punkte : [];
  if (index < 0 || index >= liste.length) return null;
  return autoGeordnet(liste.map((p, i) => (i === index ? { ...p, kurve: autoKurve(kurve) } : p)), min, max);
}

/**
 * Reine Übersetzung, kein Zustand: Die Punkte sind die gesicherten der Bahn (`schnitt-automation.js` hält sie),
 * `takt` steht in Takten wie überall auf dieser Fläche, `wert` ist der lineare Faktor des Spurpegels (0 bis 1: die Fahrt
 * senkt, sie hebt nicht), `kurve` eines der drei Wörter. Keine Kennung geht mit hinaus: Der Punkt des Drahts kennt
 * nur diese drei Felder und weist jedes andere ab (`deny_unknown_fields`).
 *
 * `null` heisst, dass das Feld gar nicht in den Auftrag kommt.
 *
 * @param {Array<{takt:number, wert:number, kurve?:string}>} punkte
 * @param {boolean} [aktiv] `false`, wenn die Bahn im Dokument ausgeschaltet ist (`enabled`)
 * @param {number} [min=0] Untere Parametergrenze
 * @param {number} [max=1] Obere Parametergrenze
 * @returns {Array<{takt:number, wert:number, kurve:string}>|null}
 */
export function autoFahrt(punkte, aktiv = true, min = 0, max = 1) {
  if (aktiv === false) return null;
  const fahrt = (Array.isArray(punkte) ? punkte : [])
    .filter((p) => p && Number.isFinite(p.takt) && Number.isFinite(p.wert))
    .map((p) => ({ takt: p.takt, wert: autoWertSauber(p.wert, min, max), kurve: autoKurve(p.kurve) }));
  return fahrt.length ? fahrt : null;
}

// ── Eine fehlende Quelle zuordnen
//
// Reine Rechnung, ohne Browser. Ein Tausch ersetzt diesen Bezug an den gewählten Clips — nichts sonst: Anfang, Länge,
// Ausschnitt, Pegel, Blenden, Tonhöhe, Polarität und Zeitlage bleiben, wie sie sind.

/** Zwei Pfade, die dieselbe Datei meinen — in der Schreibweise der Engine (`vereinheitliche`: nur der Schrägstrich). */
export function quellePfadGleich(a, b) {
  const glatt = (p) => String(p ?? '').replace(/\\/g, '/');
  return glatt(a) !== '' && glatt(a) === glatt(b);
}

/**
 * Alle Clips, die diese Quelle benutzen: die sichtbaren (die die Fläche zeigt und ändert) und die verdeckten (gültig,
 * aber zu tief überlappt — `durchgereicht`; die Fläche zeigt sie nicht und fasst sie hier nicht an, sie werden gezählt).
 *
 * @returns {{sichtbar: string[], verdeckt: number}} die Kennungen der sichtbaren, die Zahl der verdeckten
 */
export function clipsDerQuelle(m, pfad) {
  const sichtbar = (Array.isArray(m && m.clips) ? m.clips : []).filter((c) => quellePfadGleich(c.pfad, pfad)).map((c) => c.id);
  const verdeckt = (Array.isArray(m && m.durchgereicht) ? m.durchgereicht : []).filter((c) => quellePfadGleich(c && c.pfad, pfad)).length;
  return { sichtbar, verdeckt };
}

/** Sekunden mit Komma, wie überall in der Oberfläche: „3,00 s“. */
function sekundenText(s) {
  return `${s.toFixed(2).replace('.', ',')} s`;
}

/** Eine Zahl mit Tausendertrennung (geschütztes Leerzeichen): „48 000“. */
export function tausenderText(n) {
  return String(Math.round(Number(n))).replace(/\B(?=(\d{3})+(?!\d))/g, ' ');
}

/**
 * Was sich beim Tausch ändert — gesagt, bevor er geschieht.
 *
 * Verglichen werden Dauer, Abtastrate und Kanäle der alten mit denen der neuen Quelle. Was eine Seite nicht kennt, wird als unbekannt
 * gesagt und nicht als gleich gewertet: Die alte Datei ist ja gerade nicht da, und die Fläche kennt von ihr nur, was sie beim Ablegen
 * mitgenommen hat (die Dauer) oder was das Projekt festhält (`sources[].format`).
 *
 * @param {{dauerS?: number, abtastrate?: number, kanaele?: number}} alt
 * @param {{dauerS?: number, abtastrate?: number, kanaele?: number}} neu
 * @param {Array<{quelleStartS?: number, laengeTakte?: number}>} betroffene die Clips, die den Tausch bekämen
 * @param {number} tempo Schläge je Minute
 * @returns {{urteil: 'gleich'|'abweichend'|'offen', zeilen: Array<{was: string, stand: 'gleich'|'anders'|'unbekannt', text: string}>, satz: string}}
 */
export function quelleVergleich(alt, neu, betroffene = [], tempo = 120) {
  const A = alt || {};
  const N = neu || {};
  const gut = (x) => Number.isFinite(x) && x > 0;
  const zeilen = [];

  if (gut(N.dauerS) && gut(A.dauerS)) {
    const d = N.dauerS - A.dauerS;
    zeilen.push(Math.abs(d) <= 0.05
      ? { was: 'Dauer', stand: 'gleich', text: `Dauer ${sekundenText(N.dauerS)}, gleich lang` }
      : {
        was: 'Dauer',
        stand: 'anders',
        text: `Dauer ${sekundenText(N.dauerS)} statt ${sekundenText(A.dauerS)} (${d > 0 ? '+' : '−'}${sekundenText(Math.abs(d))})`,
      });
  } else if (gut(N.dauerS)) {
    zeilen.push({ was: 'Dauer', stand: 'unbekannt', text: `Dauer ${sekundenText(N.dauerS)} (die der alten Quelle ist nicht bekannt)` });
  } else {
    zeilen.push({ was: 'Dauer', stand: 'unbekannt', text: 'Dauer nicht ermittelbar' });
  }

  const ganzzahl = (was, einheit, a, n, nichtDa) => {
    if (gut(n) && gut(a)) {
      return a === n
        ? { was, stand: 'gleich', text: `${was} ${tausenderText(n)} ${einheit}, gleich` }
        : { was, stand: 'anders', text: `${was} ${tausenderText(n)} ${einheit} statt ${tausenderText(a)} ${einheit}` };
    }
    if (gut(n)) {
      return { was, stand: 'unbekannt', text: `${was} ${tausenderText(n)} ${einheit} (${nichtDa})` };
    }
    return { was, stand: 'unbekannt', text: `${was} der neuen Datei nicht ermittelbar` };
  };
  zeilen.push(ganzzahl('Abtastrate', 'Hz', A.abtastrate, N.abtastrate, 'die der alten Quelle hält das Projekt nicht fest'));
  zeilen.push(ganzzahl('Kanäle', '', A.kanaele, N.kanaele, 'die der alten Quelle hält das Projekt nicht fest'));

  // Reichweite: Der Clip braucht `quelleStartS + Länge in Sekunden` aus der Quelle (ohne Dehnung gerechnet: 4 Schläge je Takt).
  if (gut(N.dauerS) && gut(tempo) && betroffene.length) {
    const sekJeTakt = 240 / tempo;
    const zuLang = betroffene.filter((c) => (Number(c.quelleStartS) || 0) + (Number(c.laengeTakte) || 0) * sekJeTakt > N.dauerS + 0.05).length;
    zeilen.push(zuLang > 0
      ? {
        was: 'Reichweite',
        stand: 'anders',
        text: zuLang === 1 && betroffene.length === 1
          ? 'der Clip reicht über das Ende der neuen Quelle hinaus'
          : `${zuLang} von ${betroffene.length} Clips reichen über das Ende der neuen Quelle hinaus`,
      }
      : { was: 'Reichweite', stand: 'gleich', text: betroffene.length === 1 ? 'der Clip passt in die neue Quelle' : 'alle Clips passen in die neue Quelle' });
  }

  const anders = zeilen.some((z) => z.stand === 'anders');
  const offen = zeilen.some((z) => z.stand === 'unbekannt');
  const urteil = anders ? 'abweichend' : (offen ? 'offen' : 'gleich');
  const kopf = { gleich: 'Gleiches Material', abweichend: 'Abweichendes Material', offen: 'Soweit prüfbar passt es' }[urteil];
  return { urteil, zeilen, satz: `${kopf}: ${zeilen.map((z) => z.text).join(' · ')}` };
}

/**
 * Der Dateiname ohne Ordner — oder der Pfad selbst, wenn er keinen Ordner hat.
 * @param {string} pfad
 * @returns {string}
 */
export function dateiName(pfad) {
  const s = String(pfad ?? '');
  return s.split(/[\\/]/).pop() || s;
}

/**
 * Der Name, den die Fläche an einem Clip zeigt.
 *
 * Ein Clip ohne eigenen Namen trägt seinen Pfad als Vorgabe (`clipSetzen`; die Engine benennt Altclips ohne Namen ebenso,
 * `migration.rs`: `text(clip, "name", path)`). Angezeigt wird dann der Dateiname — nicht „C:/Users/.../ton.wav“ in einer Kachel, die
 * 90 px breit ist.
 *
 * @param {{name?: string, pfad?: string}|null|undefined} clip
 * @returns {string}
 */
export function clipAnzeigeName(clip) {
  const n = clip && typeof clip.name === 'string' ? clip.name : '';
  return !n || n === clip.pfad ? dateiName(clip && clip.pfad) : n;
}

/**
 * Setzt an den gewählten Clips die Quelle: derselbe Clip, ein anderer Pfad — ein Modellstand, also ein Schritt im Verlauf.
 *
 * Geändert werden `pfad` und die Dauer der Quelle (`dauerS`, wenn die neue bekannt ist). Alles andere bleibt.
 *
 * @param {object} m die Fläche
 * @param {string[]} ids die Clips, die den Tausch bekommen
 * @param {string} neuerPfad
 * @param {number} [neueDauerS]
 * @returns {object|null}
 */
export function quelleErsetzen(m, ids, neuerPfad, neueDauerS = NaN) {
  if (typeof neuerPfad !== 'string' || !neuerPfad || !Array.isArray(ids) || !ids.length) return null;
  let jetzt = m;
  for (const id of ids) {
    const i = jetzt.clips.findIndex((c) => c.id === id);
    if (i < 0) return null;
    const c = jetzt.clips[i];
    const neu = { ...c, pfad: neuerPfad, analyseHerkunft: null };
    if (Number.isFinite(neueDauerS) && neueDauerS > 0) neu.dauerS = neueDauerS;
    if (c.name === c.pfad) neu.name = neuerPfad;
    jetzt = clipSetzen(jetzt, neu);
    if (!jetzt) return null;
  }
  return jetzt;
}

export function warpLage(clip,tempo){
  const basis=warpBasisLage(clip,tempo);if(!warpKontextVon(clip))return basis;
  try{const map=warpAbbildung({...clip,warp:true},tempo,warpBasisLage({...clip,warp:true},tempo).dehnung);return {...basis,lokal:true,wirkt:clip.warp===true,grund:clip.warp===true?'':'aus',intervalle:map.intervalle};}
  catch(e){return {...basis,lokal:true,wirkt:false,grund:e.message,intervalle:[]};}
}
