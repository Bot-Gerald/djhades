/**
 * Die Legende der Galaxie (welle3d-galaxie.js): oben links vier Zeilen — Farbe, Name, wo die Ebene in der Galaxie
 * leuchtet, Pegel als Balken, Anteil am Klang und was kommt. Gezeichnet nach `zeichneOverlay` (welle3d-zeichnen2d.js) in
 * dieselbe Schriftleinwand, in CSS-Pixeln mal `dpr`; das Modul fragt das Layout nach nichts, merkt sich nichts und tut
 * beim Import nichts.
 */

const SCHRIFT_PX = 11;
const KLEIN_PX = 10;
const ZEILE_H = 19;
const RAND = 12;
const INNEN = 8;
const PUNKT_R = 4;
const NAME_B = 52;
const ORT_B = 42;
const BALKEN_B = 74;
const BALKEN_H = 4;
const ANTEIL_B = 38;

function textVon(wert) { return typeof wert === 'string' ? wert : ''; }

/**
 * @param {CanvasRenderingContext2D} ctx
 * @param {{zeilen: Array<{name: string, ort?: string, farbe: string, pegel: number, anteil: string, kommt: string,
 *   kick: number}>, satz: string}} legende
 * @param {{display?: string, schrift?: string, gedaempft?: string, rand?: string}} farben Displayfarben als Text
 * @param {string} schrift Schriftfamilie
 * @param {number} dpr Gerätepixel je CSS-Pixel der Leinwand
 */
export function zeichneLegende(ctx, legende, farben, schrift, dpr) {
  if (!ctx || !legende || !Array.isArray(legende.zeilen)) return;
  const s = Number.isFinite(dpr) && dpr > 0 ? dpr : 1;
  const familie = schrift || 'monospace';
  const grund = farben?.display || '#010409';
  const hell = farben?.schrift || '#c9d1d9';
  const leise = farben?.gedaempft || '#8b949e';
  const linie = farben?.rand || '#30363d';
  ctx.setTransform(s, 0, 0, s, 0, 0);
  ctx.globalCompositeOperation = 'source-over';
  ctx.textBaseline = 'middle';
  ctx.lineJoin = 'round';

  // Die Breite der rechten Spalte (was kommt) aus dem längsten Satz, damit die Tafel nicht springt, wenn er wechselt.
  ctx.font = KLEIN_PX + 'px ' + familie;
  let kommtB = 0;
  for (const z of legende.zeilen) if (z.kommt) kommtB = Math.max(kommtB, ctx.measureText(z.kommt).width);
  const zeilen = legende.zeilen.length;
  const satz = textVon(legende.satz);
  const breite = INNEN + 2 * PUNKT_R + 6 + NAME_B + ORT_B + BALKEN_B + 8 + ANTEIL_B + (kommtB > 0 ? 6 + kommtB : 0) + INNEN;
  const hoehe = INNEN + zeilen * ZEILE_H + (satz ? ZEILE_H - 2 : 0) + INNEN - 4;

  // Eine leise Tafel: Die Sterne laufen im Blick „Flach“ auch hinter der Legende durch.
  ctx.globalAlpha = 0.66;
  ctx.fillStyle = grund;
  ctx.beginPath();
  if (typeof ctx.roundRect === 'function') ctx.roundRect(RAND, RAND, breite, hoehe, 6);
  else ctx.rect(RAND, RAND, breite, hoehe);
  ctx.fill();
  ctx.globalAlpha = 1;

  let y = RAND + INNEN + ZEILE_H / 2 - 2;
  for (const z of legende.zeilen) {
    let x = RAND + INNEN;
    const kick = Number.isFinite(z.kick) ? Math.max(0, Math.min(1, z.kick)) : 0;
    // Der Punkt der Ebene; beim Bass leuchtet um ihn ein Ring, solange ein Kick nachklingt.
    if (kick > 0.02) {
      ctx.globalAlpha = 0.25 + 0.75 * kick;
      ctx.strokeStyle = z.farbe;
      ctx.lineWidth = 1.5;
      ctx.beginPath();
      ctx.arc(x + PUNKT_R, y, PUNKT_R + 2 + 3 * kick, 0, 2 * Math.PI);
      ctx.stroke();
      ctx.globalAlpha = 1;
    }
    ctx.fillStyle = z.farbe;
    ctx.beginPath();
    ctx.arc(x + PUNKT_R, y, PUNKT_R, 0, 2 * Math.PI);
    ctx.fill();
    x += 2 * PUNKT_R + 6;
    ctx.font = SCHRIFT_PX + 'px ' + familie;
    ctx.textAlign = 'left';
    ctx.fillStyle = hell;
    ctx.fillText(textVon(z.name), x, y + 0.5);
    x += NAME_B;
    // Wo die Ebene in der Galaxie leuchtet: Der Radius ist die Tonhöhe — innen der Bass, außen die Höhen.
    ctx.font = KLEIN_PX + 'px ' + familie;
    ctx.fillStyle = leise;
    ctx.fillText(textVon(z.ort), x, y + 0.5);
    x += ORT_B;
    // Der Balken: die Spur in der Randfarbe, darauf der Pegel der Ebene in ihrer Farbe.
    const pegel = Number.isFinite(z.pegel) ? Math.max(0, Math.min(1, z.pegel)) : 0;
    ctx.fillStyle = linie;
    ctx.beginPath();
    if (typeof ctx.roundRect === 'function') ctx.roundRect(x, y - BALKEN_H / 2, BALKEN_B, BALKEN_H, BALKEN_H / 2);
    else ctx.rect(x, y - BALKEN_H / 2, BALKEN_B, BALKEN_H);
    ctx.fill();
    if (pegel > 0.005) {
      ctx.fillStyle = z.farbe;
      ctx.beginPath();
      const b = Math.max(BALKEN_H, BALKEN_B * pegel);
      if (typeof ctx.roundRect === 'function') ctx.roundRect(x, y - BALKEN_H / 2, b, BALKEN_H, BALKEN_H / 2);
      else ctx.rect(x, y - BALKEN_H / 2, b, BALKEN_H);
      ctx.fill();
    }
    x += BALKEN_B + 8;
    ctx.font = KLEIN_PX + 'px ' + familie;
    ctx.textAlign = 'right';
    ctx.fillStyle = leise;
    if (z.anteil) ctx.fillText(z.anteil, x + ANTEIL_B - 4, y + 0.5);
    x += ANTEIL_B;
    if (z.kommt) {
      ctx.textAlign = 'left';
      ctx.fillStyle = z.farbe;
      ctx.fillText(z.kommt, x + 6, y + 0.5);
    }
    y += ZEILE_H;
  }
  if (satz) {
    ctx.font = KLEIN_PX + 'px ' + familie;
    ctx.textAlign = 'left';
    ctx.fillStyle = leise;
    ctx.fillText(satz, RAND + INNEN, y - 1);
  }
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.globalAlpha = 1;
}
