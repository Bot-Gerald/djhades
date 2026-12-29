/**
 * Was an den Bildern der Spureffekte fährt: der Weg des Clubfilters und wo es gerade steht, dazu die beiden Köpfe vor
 * dem letzten Kopf des Bandechos. Die Bilder selbst stehen in `spureffekt-bilder.js`.
 */
import { anteilHz, hzAnteil, linie, strich } from './effekt-zeichnen.js';
import { klemme } from './seq-mixer-bilder.js';
import { bandKoepfe, clubfilterGang, clubfilterHz, clubfilterSchritte, clubfilterWeg, gestaucht } from './spureffekt-rechnen.js';

/** Wie hoch der Maler sein Frequenzbild gerade zeichnet, je Wertesatz: Die Marke liegt auf derselben Teilung. */
const bildHoehe = new WeakMap();
const gangHoehe = (db, ho) => klemme((22 - gestaucht(db)) / 58 * ho, 1, ho);
/** Der Gang des Clubfilters bei einer anderen Stellung des Griffs, als Pfad. */
function gangPfad(ctx, w, b, ho, sweep) {
  const gang = clubfilterGang({...w, sweep}); linie(ctx, Math.round(b / 1.5), a => a * b, a => gangHoehe(gang.bei(anteilHz(a)).summe, ho)); return gang;
}

/** Der Weg des Griffs: am Fuß als Strecke auf der Frequenzachse, darüber fein der Gang an seinem Ende. Was der Takt bewegt,
 * ist durchgezogen und trägt für jedes Sechzehntel einen Strich, was die Lautstärke bewegt, ist gestrichelt. */
export function filterWege(ctx, t, w, b, ho) {
  bildHoehe.set(w, ho);
  [w.waveDepth, w.follow].forEach((weit, i) => {
    if (Math.abs(weit) < 0.005 || (!i && !(w.waveBeats > 0))) return;
    const ende = klemme(w.sweep + weit, -1, 1), muster = i ? [2, 3] : [], unten = ho - 6 - 5 * i;
    gangPfad(ctx, w, b, ho, ende); strich(ctx, t.linie, 1, 0.45, muster);
    for (const [von, bis] of clubfilterWeg(w.sweep, ende, w.mode)) { ctx.beginPath(); ctx.moveTo(klemme(hzAnteil(von)) * b, unten); ctx.lineTo(klemme(hzAnteil(bis)) * b, unten); strich(ctx, t.linie, 2, 0.75, muster); }
    if (!i) { ctx.globalAlpha = 0.75; ctx.fillStyle = t.linie; for (const hz of clubfilterSchritte(w)) ctx.fillRect(Math.floor(klemme(hzAnteil(hz)) * b), unten + 1, 1, 4); ctx.globalAlpha = 1; }
  });
}

/** Wo das Clubfilter gerade wirklich steht, solange es sich bewegt: sein Gang in Bernstein, der Punkt auf der Frequenz. Die
 * Lage kommt gemessen aus der Engine (`jetzt` in `clubfilter.rs`), hier in Tausendsteln des Griffs. */
const filterMarke = {
  lage: (_f, w, _ort, m) => (Number.isFinite(m?.jetzt) && clubfilterHz(m.jetzt, w.mode).art !== 'aus' ? [m.jetzt * 1000] : null),
  male({ctx, b, h}, t, w, [lage]) {
    const ho = bildHoehe.get(w) ?? h - 14, gang = gangPfad(ctx, w, b, ho, lage / 1000); strich(ctx, t.jetzt); ctx.fillStyle = t.jetzt;
    for (const hz of gang.abstand > 0.02 ? gang.spitzen : [gang.hz]) { const a = klemme(hzAnteil(hz), 0.01, 0.99); ctx.beginPath(); ctx.arc(a * b, gangHoehe(gang.bei(anteilHz(a)).summe, ho), 3, 0, Math.PI * 2); ctx.fill(); }
  },
};
export const SPURMARKEN = Object.freeze({clubFilter: filterMarke});

/** Was Kopf 1 und 2 vor jeder Wiederholung lesen: feine Striche auf demselben Band. `x` legt Schläge auf Bildpunkte, `band` ist
 * die Höhe des Bands, `hoch` die Höhe der ersten Wiederholung, `beat` die Stelle im Lauf (null: steht). */
export function kopfschlaege(ctx, t, w, bpm, {x, band, hoch, weite, beat}) {
  for (const [s, l, r] of bandKoepfe(w, bpm, weite)) {
    const px = Math.round(x(s)), oben = band(s) - Math.sqrt(l) * hoch, lang = (Math.sqrt(l) + Math.sqrt(r)) * hoch, nah = beat === null ? 0 : klemme(1 - ((beat - s + weite) % weite) * 4);
    ctx.globalAlpha = 0.8; ctx.fillStyle = t.linie; ctx.fillRect(px, oben, 1, lang);
    if (nah > 0) { ctx.globalAlpha = nah; ctx.fillStyle = t.jetzt; ctx.fillRect(px, oben, 1, lang); }
    ctx.globalAlpha = 1;
  }
}
