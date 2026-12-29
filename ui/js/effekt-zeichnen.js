/** Was die Bilder der Effekte gemeinsam haben: die Frequenzachse, eine Linie durch Werte, ein Strich, die Flächen. Den Grund
 * und den Ring bringt `seq-mixer-bilder.js` mit, die Flächen `satte-flaechen.js`. */
import { KOERPER, LEISE, koerper, zwischen } from './satte-flaechen.js';
import { senkrecht, wort } from './seq-mixer-bilder.js';

export * from './satte-flaechen.js';

export const HZ_VON = 20, HZ_BIS = 20_000;
export const hzAnteil = hz => Math.log(hz / HZ_VON) / Math.log(HZ_BIS / HZ_VON);
export const anteilHz = a => HZ_VON * (HZ_BIS / HZ_VON) ** a;

export function hzRaster(ctx, t, b, h) {
  ctx.textBaseline = 'alphabetic'; ctx.textAlign = 'left';
  for (const f of [50, 100, 200, 500, 1000, 2000, 5000, 10_000]) senkrecht(ctx, hzAnteil(f) * b, 0, h - 14, String(f)[0] === '1' ? t.gitter : t.fein);
  ctx.fillStyle = t.zahl;
  for (const [f, name] of [[100, '100'], [1000, '1k'], [10_000, '10k']]) wort(ctx, name, hzAnteil(f) * b + 3, h - 4);
}
/** Ein Streifen am Fuß eines Bildes, wo Platz dafür ist: `hoch` Bildpunkte, darüber eine Fuge. In einem niedrigen Bild fehlt er. */
export const fuss = (h, hoch) => (h >= 118 ? {oben: h - hoch - 3, ab: h - hoch, hoch} : {oben: h, ab: h, hoch: 0});
/** Die Linie einer Verstärkung über der Frequenz im Streifen: oben `auf` Dezibel mehr, unten vierundzwanzig weniger. */
export const hzLinie = (ctx, b, {ab, hoch}, stark, auf = 6) => linie(ctx, Math.round(b / 2), a => a * b, a => ab + Math.max(0.75, Math.min(1, (auf - 20 * Math.log10(Math.max(1e-6, stark(anteilHz(a))))) / (auf + 24)) * (hoch - 12)));
/** Der Streifen mit der Frequenzachse: welche Lagen durchkommen. `kurven` sind `[Verstärkung(hz), Farbe, Deckkraft der Linie, der Fläche]`. */
export function hzStreifen(ctx, t, b, streifen, kurven, auf) {
  const {oben, ab, hoch} = streifen, fuss0 = ab + hoch - 12;
  if (!hoch) return;
  ctx.fillStyle = t.gitter; ctx.fillRect(0, oben + 1, b, 1);
  ctx.save(); ctx.translate(0, ab); hzRaster(ctx, t, b, hoch + 2); ctx.restore();
  for (const [stark, farbe, alpha, flaeche] of kurven) {
    if (flaeche) { hzLinie(ctx, b, streifen, stark, auf); koerper(ctx, 0, b, fuss0, farbe, flaeche); }
    hzLinie(ctx, b, streifen, stark, auf); strich(ctx, farbe, 1, alpha);
  }
}
/** Ein Pfad aus `n` Stücken; `x` und `y` bekommen den Anteil 0 bis 1. */
export function linie(ctx, n, x, y) { ctx.beginPath(); for (let i = 0; i <= n; i++) ctx[i ? 'lineTo' : 'moveTo'](x(i / n), y(i / n)); }
/**
 * Eine Kurve über der Frequenz, `bei(anteil)` ist ihre Höhe: darunter der Klang, der durchkommt, satt über `null0`, was sie dazugibt.
 * `leise`: Der gemessene Klang liegt darauf.
 */
export function gangform(ctx, t, b, n, bei, null0, boden, leise = false) {
  const p = Float32Array.from({length: n + 1}, (_, i) => bei(i / n)), x = a => a * b, y = a => p[Math.round(a * n)];
  linie(ctx, n, x, y); koerper(ctx, 0, b, boden, t.linie, leise ? LEISE : KOERPER);
  if (!leise) zwischen(ctx, n, x, a => Math.min(y(a), null0), () => null0, t.linie);
  linie(ctx, 1, x, () => Math.round(null0) + 0.5); strich(ctx, t.mess, 1, 0.5, [3, 3]);
  linie(ctx, n, x, y); strich(ctx, t.linie);
}
export function strich(ctx, farbe, breite = 1.5, alpha = 1, muster = []) {
  ctx.globalAlpha = alpha; ctx.strokeStyle = farbe; ctx.lineWidth = breite; ctx.lineJoin = 'round'; ctx.setLineDash(muster); ctx.stroke(); ctx.setLineDash([]); ctx.globalAlpha = 1;
}
