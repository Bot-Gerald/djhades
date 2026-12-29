// Der Klang hinter der Fahrt: Läuft das Muster, schreibt der Abspielkopf in die große Bahn, was ihre Spur gerade tut.
//
// Die Höhe eines Bildpunkts ist die der Kurve.
import { BAENDER, abonniere } from './abgriff.js';

const klemme = (x, a, b) => Math.max(a, Math.min(b, x));
/** Deckkraft zu jedem Byte des Spektrums (0 = −96 dBFS, 255 = 0 dBFS): bis −80 nichts, ab −26 voll. */
export const DECK = Uint8Array.from({ length: 256 }, (_, v) => Math.round(200 * klemme((v / 255 * 96 - 16) / 54, 0, 1) ** 1.5));
/** Lage einer Frequenz unter den 160 logarithmischen Bändern von 20 Hz bis 20 kHz. */
export const bandVonHz = (hz) => klemme(Math.log(hz / 20) / Math.log(1000) * BAENDER - 0.5, 0, BAENDER - 1);

/** Leere Breite vor dem Kopf in px, damit alt und neu sich nicht berühren. */
const SPALT = 10;
const LUECKE_MS = 120;
/** Ticks je Schlag auf der Zeitachse der Messbilder (`abgriff.js`), und ab wann ein Abstand ein Sprung im Lied ist. */
const PPQ = 960, SPRUNG_MS = 1000;
/** Die Linie der Filterecke und ihr dunkler Saum in px; darunter ist eine Stimme verklungen und hat keine Ecke mehr (−52 dB). */
const ECKE_PX = 1.5, SAUM_PX = 4, HOERBAR = 0.0025;

/**
 * Wie lange ein Messbild auf die Seite gewartet hat, in Millisekunden. Stockt sie kurz, kommen danach alle wartenden auf einmal.
 * Ohne Stelle (Halt, ältere Engine) gilt jedes als frisch.
 */
export function wartezeit() {
  let ueblich = null, tempo = 0;
  return ({ tick, bpm }, jetzt) => {
    if (!Number.isFinite(tick) || !(bpm > 0)) { ueblich = null; return 0; }
    const weg = jetzt - tick / PPQ * 60_000 / bpm;
    if (ueblich === null || tempo !== bpm || weg < ueblich || weg - ueblich > SPRUNG_MS) { ueblich = weg; tempo = bpm; }
    const alter = weg - ueblich; ueblich += alter * 0.002; return alter;
  };
}

/**
 * Was ein Messbild an Spalte `x` tut: `neu` (Anfang oder Sprung), `gleich` (noch dieselbe Spalte), `luecke` oder `weiter`.
 * `letzt` ist die Spalte davor mit ihrer Zeit, `null` am Anfang.
 */
export function schritt(letzt, x, zeitMs, breite) {
  const n = letzt ? x - letzt.x : -1;
  if (!letzt || n < 0 || n > breite / 4) return 'neu';
  if (n === 0) return 'gleich';
  return zeitMs - letzt.zeit > LUECKE_MS ? 'luecke' : 'weiter';
}

/**
 * @param {HTMLCanvasElement} leinwand die Fläche hinter der Kurve
 * @param {(alterMs: number, daten: object) => number|null} stelle wo ein Messbild steht, das `alterMs` gewartet hat, in der Einheit
 *   der Bahn (Ticks oder Millisekunden); `null` ohne Lauf und für alles vor ihrem Anfang
 * @param {{ hole?: typeof abonniere, bereich?: () => [number, number], gemalt?: (ab: number, von: number, bis: number, vor: number) => void }} [woher]
 *   der Weg zum Abgriff; die Proben reichen einen eigenen herein. `bereich` nennt die Höhen in px der Bahn, zwischen denen der
 *   Klang gerade steht; ohne ihn alle. `gemalt` hört in Bildpunkten, was sich tat: Von `ab` bis `vor` ist das Alte weg, von
 *   `von` bis `bis` steht jetzt Gemessenes, und am `bis` steht der Kopf. War die Quelle still, sind `von` und `bis` gleich: Ob dort
 *   Pause ist oder die Spur stumm geschaltet, sagt das Messbild nicht
 */
export function fahrtKlang(leinwand, stelle, { hole = abonniere, bereich = null, gemalt = null } = {}) {
  const stift = leinwand.getContext('2d');
  let ab = null, quelle = '', letzt = null, gewartet = wartezeit();
  let bild = { breite: 0, hoch: 0, dpr: 1, tick: 0, px: 0, name: '' }, zeilen = null, pegelY = null, eckeY = null, farbe = [200, 200, 200];
  let ecken = [];
  /** Die Spalte davor, die laufende und was sich in ihr gesammelt hat, je Bildzeile von 0 bis 255. */
  let alt = new Float32Array(0), neu = alt, voll = alt;

  /** Der Klang eines Messbildes nach `neu`. */
  function reihe(daten) {
    neu.set(voll);
    if (!daten.da) return;
    if (pegelY) {
      const oben = Math.max(0, Math.round(pegelY(Math.max(daten.spitzeL, daten.spitzeR)) * bild.dpr));
      for (let y = oben; y < neu.length; y += 1) neu[y] = Math.max(neu[y], y < oben + 2 ? 215 : 130);
      return;
    }
    const s = daten.spektrum, [oben, unten] = bereich?.() ?? [0, Infinity], bis = Math.min(neu.length, Math.round(unten * bild.dpr));
    for (let y = Math.max(0, Math.round(oben * bild.dpr)); y < bis; y += 1) {
      const b = zeilen[y];
      if (b < 0) continue;
      const i = Math.floor(b), t = b - i;
      neu[y] = Math.max(neu[y], s[i] + (s[Math.min(BAENDER - 1, i + 1)] - s[i]) * t);
    }
  }
  function male(von, n) {
    const h = neu.length, feld = stift.createImageData(n, h), p = feld.data;
    for (let y = 0; y < h; y += 1) {
      const a = alt[y], weg = (neu[y] - a) / n;
      if (a < 1 && neu[y] < 1) continue;
      for (let k = 0; k < n; k += 1) {
        const o = (y * n + k) * 4;
        p[o] = farbe[0]; p[o + 1] = farbe[1]; p[o + 2] = farbe[2];
        p[o + 3] = DECK[Math.round(a + weg * (k + 1))];
      }
    }
    stift.putImageData(feld, von, 0);
  }
  /** Die Ecke bringt ihre eigene Stelle mit (`innen.tick`): Bis zu einem Messbild liegt sie vor dem Ende der Welle. */
  function merkeEcke({ da, innen, tick: ende }, tick) {
    if (!eckeY) return;
    if (!da || !(innen?.filterHz > 0) || !(innen.huelle >= HOERBAR)) { if (ecken.length && ecken.at(-1)) ecken.push(null); return; }
    const vor = Number.isFinite(innen.tick - ende) ? innen.tick - ende : 0;
    ecken.push([(tick + vor - bild.tick) * bild.px * bild.dpr, eckeY(innen.filterHz) * bild.dpr]);
  }
  /** Zieht die Linie bis zur Spalte `bis`; der letzte Punkt bleibt stehen, dort geht sie weiter. */
  function zieheEcke(bis) {
    const n = ecken.findIndex((q) => q && q[0] > bis), fertig = n < 0 ? ecken.length : n;
    if (fertig > 1) {
      stift.beginPath();
      let da = false;
      for (const q of ecken.slice(0, fertig)) { if (q) stift[da ? 'lineTo' : 'moveTo'](q[0], q[1]); da = !!q; }
      stift.lineJoin = stift.lineCap = 'round';
      stift.strokeStyle = 'rgba(16, 16, 14, 0.5)'; stift.lineWidth = SAUM_PX * bild.dpr; stift.stroke();
      stift.strokeStyle = `rgb(${farbe.join()})`; stift.lineWidth = ECKE_PX * bild.dpr; stift.stroke();
    }
    ecken.splice(0, Math.max(0, fertig - 1));
  }
  function schreibe(daten) {
    const jetzt = performance.now(), alter = gewartet(daten, jetzt), tick = stelle(alter, daten), b = leinwand.width, h = leinwand.height;
    if (tick === null || !b || !h || !zeilen) { letzt = null; ecken = []; return; }
    const zeit = jetzt - alter, x = Math.floor((tick - bild.tick) * bild.px * bild.dpr), art = schritt(letzt, x, zeit, b);
    const spalt = Math.round(SPALT * bild.dpr);
    if (art === 'neu') { voll.fill(0); ecken = []; } else if (art === 'luecke') ecken = [];
    reihe(daten); merkeEcke(daten, tick);
    if (art === 'gleich') { voll.set(neu); letzt.zeit = zeit; return; }
    // Ein Sprung setzt neu an, statt quer durchs Bild zu malen; am Anfang der Schleife bleibt vorn nichts Altes stehen.
    if (art === 'neu') { const von = x < spalt ? 0 : x; stift.clearRect(von, 0, x - von + spalt, h); gemalt?.(von, x, x, x + spalt); }
    else {
      const von = art === 'luecke' ? x - 1 : letzt.x;
      stift.clearRect(letzt.x, 0, x - letzt.x + spalt, h);
      if (art === 'luecke') alt.fill(0);
      if (x > 0 && von < b) male(von, x - von);
      zieheEcke(x);
      gemalt?.(letzt.x, daten.da ? von : x, x, x + spalt);
    }
    [alt, neu] = [neu, alt]; voll.fill(0);
    letzt = { x, zeit };
  }

  return {
    /**
     * Stellt Ausschnitt, Skala und Farbe. Ein anderer Ausschnitt derselben Bahn (`name`) nimmt das Bild gestreckt mit.
     * `hz(y)` und `pegelY(db)` rechnen in px der Bahn; `hz` gibt außerhalb der Skala `null`.
     */
    stelle({ name, breite, hoch, dpr, tick, px, hz, pegel, ecke, rgb }) {
      const b = Math.round(breite * dpr), h = Math.round(hoch * dpr), gleich = name === bild.name;
      if (gleich && leinwand.width === b && leinwand.height === h && tick === bild.tick && px === bild.px && rgb.join() === farbe.join()) return;
      let vorher = null;
      if (gleich && leinwand.width && leinwand.height && bild.px) {
        vorher = document.createElement('canvas'); vorher.width = leinwand.width; vorher.height = leinwand.height;
        vorher.getContext('2d').drawImage(leinwand, 0, 0);
      }
      const davor = bild;
      bild = { breite, hoch, dpr, tick, px, name }; farbe = rgb; letzt = null; ecken = [];
      leinwand.width = b; leinwand.height = h;
      if (alt.length !== h) { alt = new Float32Array(h); neu = new Float32Array(h); voll = new Float32Array(h); }
      pegelY = pegel ?? null; eckeY = ecke ?? null;
      zeilen = Float32Array.from({ length: h }, (_, y) => { const f = hz((y + 0.5) / dpr); return f === null ? -1 : bandVonHz(f); });
      if (vorher) stift.drawImage(vorher, (davor.tick - tick) * px * dpr, 0, vorher.width * px / davor.px * dpr / davor.dpr, h);
    },
    /** Hört eine Quelle des Abgriffs oder die Spur mit dieser Nummer im globalen Sequenzer; `null` hört auf. */
    hoere(ziel) {
      const q = typeof ziel === 'number' ? { quelle: 'spur', seqDeck: 'global', stimme: ziel } : ziel, name = q ? `${q.seqDeck} ${q.stimme}` : '';
      if (name === quelle) return;
      ab?.(); ab = null; quelle = name; letzt = null; ecken = []; gewartet = wartezeit();
      if (q) ab = hole(q, schreibe, { bilder: 60 });
    },
    vergiss(von, bis) { stift.clearRect(von, 0, bis - von, leinwand.height); },
    weg() { ab?.(); ab = null; quelle = ''; },
  };
}
