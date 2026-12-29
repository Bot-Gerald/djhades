/**
 * Die satten Flächen in den Bildern der Effektkette und des Mixers. Sie kennen nur ihren Stift und stehen darum allein.
 *
 * Knochen ist der Klang, der hineingeht.
 */

/** Drei Deckungen für Blau: die Form, die durchkommt; was der Effekt dazugibt, so satt wie ein Balken am Gerät; was er nimmt. Dort
 * klingt danach nichts mehr, darum leuchtet es schwächer. */
export const KOERPER = 0.3, TAT = 0.6, WEG = 0.34;
/** Dieselbe Form, solange der gemessene Klang auf ihr liegt: Sie tritt hinter ihn zurück. */
export const LEISE = 0.12;

/** Ein senkrechter Balken auf ganzen Gerätepixeln: Bei 125 % läge er sonst zwischen zweien und wäre grau statt scharf. */
export function balken(ctx, x, y, breit, hoch) { const d = ctx.getTransform?.()?.a || 1; ctx.fillRect(Math.round(x * d) / d, y, Math.max(1, Math.round(breit * d)) / d, hoch); }
export function fuelle(ctx, farbe, deckung) { ctx.closePath(); ctx.globalAlpha = deckung; ctx.fillStyle = farbe; ctx.fill(); ctx.globalAlpha = 1; }
/** Der Körper unter der eben gezogenen Linie, bis `boden`; danach ist der Pfad geschlossen. */
export function koerper(ctx, x0, x1, boden, farbe, deckung = KOERPER) { ctx.lineTo(x1, boden); ctx.lineTo(x0, boden); fuelle(ctx, farbe, deckung); }
/** Die Fläche zwischen zwei Linien über denselben Stellen. */
export function zwischen(ctx, n, x, y1, y2, farbe, deckung = TAT) {
  ctx.beginPath(); for (let i = 0; i <= n; i++) ctx[i ? 'lineTo' : 'moveTo'](x(i / n), y1(i / n)); for (let i = n; i >= 0; i--) ctx.lineTo(x(i / n), y2(i / n)); fuelle(ctx, farbe, deckung);
}
const schlagpfad = (ctx, x, my, auf, ab, breit) => {
  const n = Math.max(4, Math.round(breit / 2)), rest = i => Math.exp(-2.4 * i / n) * (1 - i / n) ** 0.7;
  ctx.beginPath(); for (let i = 0; i <= n; i++) ctx[i ? 'lineTo' : 'moveTo'](x + breit * i / n, my - auf * rest(i)); for (let i = n; i >= 0; i--) ctx.lineTo(x + breit * i / n, my + ab * rest(i));
};
/** Ein Schlag, der ausklingt: vorn eine volle Kante, dahinter seine Fahne. `auf` und `ab`: seine Höhe über und unter `my`. */
export function schlagform(ctx, x, my, auf, ab, breit, farbe, deckung = 1) {
  schlagpfad(ctx, x, my, auf, ab, breit); fuelle(ctx, farbe, TAT * deckung);
  ctx.globalAlpha = deckung; ctx.fillStyle = farbe; balken(ctx, x, my - auf, 2, auf + ab); ctx.globalAlpha = 1;
}
/** Derselbe Schlag, während er klingt, in Bernstein. Erst Glas darunter: Bernstein über Blau wäre Grau. */
export function gluehe(ctx, t, x, my, auf, ab, breit, kraft) {
  schlagpfad(ctx, x, my, auf, ab, breit); fuelle(ctx, t.glas, kraft); schlagpfad(ctx, x, my, auf, ab, breit); fuelle(ctx, t.jetzt, 0.7 * kraft);
  ctx.globalAlpha = kraft; ctx.fillStyle = t.jetzt; balken(ctx, x, my - auf, 2, auf + ab); ctx.globalAlpha = 1;
}
/** Eine Fahne aus Rauschen: scharfe Striche auf ganzen Gerätepixeln, zwei breit, einer frei. `hoch(anteil)`: ihre halbe Höhe. */
export function fahne(ctx, x0, x1, my, hoch, farbe, deckung) {
  const d = ctx.getTransform?.()?.a || 1, ab = Math.ceil(x0 * d); ctx.globalAlpha = deckung; ctx.fillStyle = farbe;
  for (let p = ab, i = 0; p < x1 * d; p += 3, i++) { const a = hoch((p / d - x0) / (x1 - x0)) * RAUSCHEN[(i * 7) & 1023]; if (a >= 0.4) ctx.fillRect(p / d, my - a, 2 / d, 2 * a); }
  ctx.globalAlpha = 1;
}
/** Festes Rauschen: Eine Fahne flimmert nicht. */
const RAUSCHEN = (() => { let s = 0x2545f491; return Float32Array.from({length: 1024}, () => { s ^= s << 13; s ^= s >>> 17; s ^= s << 5; return ((s >>> 0) / 0xffffffff) * 0.75 + 0.25; }); })();
