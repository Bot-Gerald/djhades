// Ein Wort auf eine Leinwand legen, ohne die Seite zu fragen.
//
// `g.font = …` und `g.fillText` auf einer Leinwand im Dokument bringen zuerst die Stile der ganzen Seite auf Stand.

/** So viele Wörter liegen bereit; danach beginnt der Vorrat neu. Ein Wort belegt rund zwei Kilobyte. */
const HOECHSTENS = 900;
const vorrat = new Map();
let stift = null;

function setze(font, farbe, wo, linie, d, text, umriss) {
  stift ??= new OffscreenCanvas(8, 8).getContext('2d', { willReadFrequently: true });
  const richte = () => { stift.font = font; stift.textAlign = wo; stift.textBaseline = linie; };
  richte();
  const m = stift.measureText(text), rand = (v) => Math.ceil((v + 1 + (umriss?.breit ?? 0)) * d);
  const links = rand(m.actualBoundingBoxLeft), oben = rand(m.actualBoundingBoxAscent), c = stift.canvas;
  // Eine neue Größe leert die Leinwand und nimmt ihr alle Einstellungen.
  c.width = Math.max(1, links + rand(m.actualBoundingBoxRight));
  c.height = Math.max(1, oben + rand(m.actualBoundingBoxDescent));
  richte();
  stift.setTransform(d, 0, 0, d, links, oben);
  if (umriss) umrande(stift, umriss, text, 0, 0);
  stift.fillStyle = farbe;
  stift.fillText(text, 0, 0);
  return { bild: c.transferToImageBitmap(), links, oben };
}

/** Der Grund rund um die Buchstaben, `breit` weit nach jeder Seite. */
function umrande(g, { farbe, breit }, text, x, y) {
  g.lineJoin = 'round';
  g.lineWidth = 2 * breit;
  g.strokeStyle = farbe;
  g.strokeText(text, x, y);
}

/**
 * Wie `g.fillText(text, x, y)` in der Schrift `font`; Farbe, Ausrichtung und Grundlinie kommen von `g`, wenn sie fehlen.
 * @param {CanvasRenderingContext2D} g
 * @param {{ farbe: string, breit: number }} [umriss] so bleibt ein Wort über einer Welle lesbar, ohne sie abzuschneiden
 */
export function legeWort(g, font, text, x, y, farbe = g.fillStyle, wo = g.textAlign, linie = g.textBaseline, umriss = null) {
  if (typeof OffscreenCanvas !== 'function') {
    g.font = font; g.textAlign = wo; g.textBaseline = linie;
    if (umriss) umrande(g, umriss, text, x, y);
    g.fillStyle = farbe;
    g.fillText(text, x, y);
    return;
  }
  const lage = g.getTransform(), d = Math.round(lage.a * 100) / 100, marke = `${d}|${font}|${farbe}|${wo}|${linie}|${umriss ? `${umriss.farbe} ${umriss.breit}` : ''}|${text}`;
  let w = vorrat.get(marke);
  if (!w) {
    if (vorrat.size >= HOECHSTENS) { for (const v of vorrat.values()) v.bild.close(); vorrat.clear(); }
    vorrat.set(marke, w = setze(font, farbe, wo, linie, d, text, umriss));
  }
  g.setTransform(1, 0, 0, 1, 0, 0);
  g.drawImage(w.bild, Math.round(lage.a * x + lage.e) - w.links, Math.round(lage.d * y + lage.f) - w.oben);
  g.setTransform(lage);
}

const masze = new Map(), linien = new Map();
/** Breite eines Stücks in dieser Schrift, einmal gemessen. Alle Ziffern stehen auf dem Platz der breitesten. */
function mass(font, stueck) {
  const marke = `${font}|${stueck}`;
  let m = masze.get(marke);
  if (m) return m;
  if (typeof OffscreenCanvas !== 'function') return { breit: 7 * stueck.length, platz: 7 * stueck.length };
  stift ??= new OffscreenCanvas(8, 8).getContext('2d', { willReadFrequently: true });
  stift.font = font;
  const misst = (s) => stift.measureText(s).width, breit = misst(stueck);
  m = { breit, platz: /^\d$/.test(stueck) ? Math.max(...Array.from('0123456789', misst)) : breit };
  masze.set(marke, m);
  return m;
}
/** Die Grundlinie einer Zeile in einem Kasten der Höhe `h`, in Bildpunkten der Dichte `d` gerundet wie beim Setzen von Text: Ober- und
 * Unterlänge ganz, darüber die kleinere Hälfte der freien Höhe. So deckt sie sich mit dem Wort daneben, wo immer der Kasten steht. */
function grundlinie(font, h, d) {
  const marke = `${font}|${d}`;
  let m = linien.get(marke);
  if (!m) {
    if (typeof OffscreenCanvas !== 'function') return h - 4;
    stift ??= new OffscreenCanvas(8, 8).getContext('2d', { willReadFrequently: true });
    // Ober- und Unterlänge zählen ab der eingestellten Linie; den Stift hat vielleicht gerade ein mittig gesetztes Wort benutzt.
    stift.textBaseline = 'alphabetic';
    stift.font = font.replace(/[\d.]+(?=px)/, (px) => String(px * d));
    const r = stift.measureText('0');
    linien.set(marke, m = { oben: Math.round(r.fontBoundingBoxAscent), unten: Math.round(r.fontBoundingBoxDescent) });
  }
  return (Math.floor((h * d - m.oben - m.unten) / 2) + m.oben) / d;
}
const stuecke = (text) => text.match(/\d|\D+/g) ?? [];
export const zahlBreite = (font, text) => stuecke(text).reduce((b, s) => b + mass(font, s).platz, 0);

/**
 * Eine laufende Zahl samt Einheit in einen Kasten der Höhe `h` legen, auf die Grundlinie, auf der sie als Text stünde. Ziffer für
 * Ziffer: So wandert nichts, wenn sie wechselt, und der Vorrat füllt sich nicht mit jedem Wert einmal.
 * @param {number} b Breite des Kastens
 * @param {boolean} [rechts] rechtsbündig; was nicht passt, beginnt am linken Rand
 */
export function legeZahl(g, font, text, b, h, farbe, rechts = false) {
  const y = grundlinie(font, h, g.getTransform().d);
  let x = rechts ? Math.max(0, b - zahlBreite(font, text)) : 0;
  for (const s of stuecke(text)) {
    const m = mass(font, s);
    legeWort(g, font, s, x + (m.platz - m.breit) / 2, y, farbe, 'left', 'alphabetic');
    x += m.platz;
  }
}
