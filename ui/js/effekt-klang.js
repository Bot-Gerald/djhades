/**
 * Der gemessene Klang im Bild eines Filters: was hineingeht, was durchkommt und, in Blau, was das Filter davon nimmt oder dazugibt.
 *
 * Gemessen ist das Spektrum hinter der Kette.
 *
 * Die Messung kommt später als die Kurve: Befehl, Vorrat, ein Fenster von 85 ms und der Weg zum Ohr sind am Funkkopfhörer zusammen
 * über 0,4 s, und hinter einem Hall klingt der Klang von vorhin sekundenlang nach.
 */
import { BAENDER } from './abgriff.js';
import { TAT, WEG, anteilHz, fuelle } from './effekt-zeichnen.js';

const TREU = new Set(['compressor', 'gate', 'echo', 'hall']), HALLT = new Set(['echo', 'hall']);
export const klangtreu = art => TREU.has(art);
/** Diese klingen nach, wenn das Filter davor längst anders steht. */
export const hallend = art => HALLT.has(art);

/** Die Mitte jedes gemessenen Bands und wie viel höher es im Bild steht. */
const HZ = Float64Array.from({length: BAENDER}, (_, i) => anteilHz((i + 0.5) / BAENDER)), HEBUNG = HZ.map(hz => 3 * Math.log2(hz / 1000));
/** Ein Byte des Spektrums in Dezibel; darunter (−88 dBFS) misst die Engine nur noch ihr Fenster. */
const BYTE_DB = 96 / 255, KLINGT = 21;
/** Der Klang von jetzt fällt schnell, der davor langsam: Er ist, was im Lauf eines Takts hineingeht. Unter der Hand steht er fast still. */
const FALL_JETZT = 70, FALL_VOR = 5, FALL_HAND = 1;
/** So lange kann ein Messbild noch eine frühere Kurve tragen, ohne und mit Nachhall dahinter; gemerkt wird das in so vielen Fächern. */
const NACH_S = 0.64, NACHHALL_S = 6.4, FAECHER = 8;
/** Weniger ist Ruhe. Und so tief nimmt kein Filter einen Klang, der danach noch zu messen wäre. */
const NAH_DB = 1.5, TIEFSTE_DB = -60;
const NICHTS = -200;

export function klangstand() {
  const vor = new Float32Array(BAENDER).fill(NICHTS), jetzt = new Float32Array(BAENDER).fill(NICHTS), gang = new Float32Array(BAENDER);
  const reihe = () => Array.from({length: FAECHER}, () => new Float32Array(BAENDER)), auf = reihe(), zu = reihe();
  let null0 = NICHTS, gibt = false, neu = true, fach = 0, fachS = 0, voll = 0;
  /** Bis eben gilt das Filter als offen. */
  const warOffen = () => { for (let k = 0; k < FAECHER; k++) for (let i = 0; i < BAENDER; i++) { auf[k][i] = Math.max(0, gang[i]); zu[k][i] = gang[i]; } };
  return {
    vor, jetzt, gang,
    /** Ob schon etwas zu zeigen ist. */
    da: () => gibt,
    /** Wo die lauteste Stelle des Klangs davor steht, in dBFS: Sie liegt auf der Nulllinie der Kurve. */
    nullDb: () => null0,
    /** Die Kurve des Filters, `bei(hz)` in dB: gilt sofort. */
    kurve(bei) { for (let i = 0; i < BAENDER; i++) gang[i] = Math.max(-90, bei(HZ[i])); if (neu) { neu = false; voll = 0; warOffen(); } },
    /** Ein Messbild: 160 Byte. `hallt`: Hinter dem Filter steht etwas, das nachklingt. `wartet`: Die Engine spielt noch nicht, was die Kurve zeigt. */
    nimm(spektrum, dt, hallt = false, wartet = false) {
      let klingt = false, hoch = NICHTS; for (let i = 0; i < BAENDER && !klingt; i++) klingt = spektrum[i] > KLINGT;
      if (!wartet && (fachS += dt) >= (hallt && voll >= FAECHER ? NACHHALL_S : NACH_S) / FAECHER) { fachS = 0; voll++; fach = (fach + 1) % FAECHER; auf[fach].set(gang); zu[fach].set(gang); }
      const a = auf[fach], z = zu[fach];
      for (let i = 0; i < BAENDER; i++) {
        const misst = spektrum[i] > KLINGT, db = misst ? spektrum[i] * BYTE_DB - 96 + HEBUNG[i] : NICHTS, g = gang[i]; let offen = g, eng = g;
        if (g > a[i]) a[i] = g; if (g < z[i]) z[i] = g; for (let k = 0; k < FAECHER; k++) { if (auf[k][i] > offen) offen = auf[k][i]; if (zu[k][i] < eng) eng = zu[k][i]; }
        jetzt[i] = Math.max(db, jetzt[i] - FALL_JETZT * dt);
        vor[i] = Math.max(misst && offen > TIEFSTE_DB ? db - offen : NICHTS, klingt ? vor[i] - (offen - eng < NAH_DB ? FALL_VOR : FALL_HAND) * dt : vor[i]);
        if (vor[i] > hoch) hoch = vor[i];
      }
      if (hoch > -110) { null0 = gibt ? null0 + (hoch - null0) * (1 - Math.exp(-dt / (hoch > null0 ? 0.06 : 0.9))) : hoch; gibt = true; }
    },
    /** Ab jetzt geht der Klang durch dieses Filter, eben tat er es noch nicht. Das ist gewiss: Auch ein Nachhall trägt ihn noch offen. */
    beginnt() { vor.fill(NICHTS); jetzt.fill(NICHTS); gibt = neu = false; fachS = 0; voll = FAECHER; warOffen(); },
  };
}

/** Die Züge eines Klangbilds über `b` Bildpunkte. `y(db)`: die Höhe von Dezibel auf der Achse der Kurve, `boden`: ihr unterer Rand. */
function stifte(ctx, t, b, boden, y, s) {
  const x = i => (i + 0.5) * b / BAENDER, null0 = s.nullDb(), h = db => Math.min(boden, y(db - null0));
  return {
    h, hin: w => { ctx.beginPath(); ctx.moveTo(0, w(0)); for (let i = 0; i < BAENDER; i++) ctx.lineTo(x(i), w(i)); ctx.lineTo(b, w(BAENDER - 1)); },
    bis: (w, farbe, deckung) => { ctx.lineTo(b, w(BAENDER - 1)); for (let i = BAENDER - 1; i >= 0; i--) ctx.lineTo(x(i), w(i)); ctx.lineTo(0, w(0)); fuelle(ctx, farbe, deckung); },
    strich: deckung => { ctx.globalAlpha = deckung; ctx.strokeStyle = t.mess; ctx.lineWidth = 1; ctx.lineJoin = 'round'; ctx.stroke(); ctx.globalAlpha = 1; },
  };
}
/** Was hineingeht, und in Blau, was das Filter ihm nimmt oder dazugibt. Das ändert sich langsam und gehört zum ruhenden Bild. */
export function maleVorher(ctx, t, b, boden, y, s) {
  const {h, hin, bis, strich} = stifte(ctx, t, b, boden, y, s), V = i => h(s.vor[i]), N = i => h(s.vor[i] + s.gang[i]);
  hin(V); bis(i => Math.max(V(i), N(i)), t.linie, WEG + 0.08);
  hin(i => Math.min(V(i), N(i))); bis(V, t.linie, TAT);
  hin(V); strich(0.5);
}
/** Was gerade durchkommt, je Bildschirmbild darüber. */
export function maleJetzt(ctx, t, b, boden, y, s) {
  const {h, hin, strich} = stifte(ctx, t, b, boden, y, s), J = i => h(s.jetzt[i]);
  hin(J); strich(0.95); ctx.lineTo(b, boden); ctx.lineTo(0, boden); fuelle(ctx, t.mess, 0.26);
}
