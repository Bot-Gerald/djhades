// Das kleine Display einer Kachel der Besetzung: zwei Takte ihres Musters in ganzen Bildpunkten, so groß, dass man eine Kick, einen
// Basslauf und einen Akkord auseinanderhält.
//
// Trommeln stehen als Balken, je Spur eine Reihe; eine allein füllt die Höhe und zeigt ihre Stärke.
import { TAKT, tickVon } from './seq-ablauf-modell.js';

const SCHRITT = TAKT / 16;
/** So viel zeigt eine Kachel auf einmal; ein kürzeres Muster steht ganz da. */
const FENSTER = 2 * TAKT;
/** Über eine längere Pause führt kein Weg. */
const PAUSE = TAKT / 2;

/** Das Stück eines Musters, in dem dieser Tick liegt: `[ab, breit]`. */
export function fensterVon(laenge, tick) {
  const breit = Math.min(FENSTER, laenge);
  return [Math.floor(Math.max(0, Math.min(tick, laenge - 1)) / breit) * breit, breit];
}

/**
 * Die Noten einer Aufgabe im Fenster als Rechtecke, dazu der Weg einer einstimmigen Linie.
 * @param {object[]} noten alle Noten der Aufgabe in diesem Muster
 * @param {string[]} spuren ihre Spuren, von oben nach unten
 * @param {{ trommel: boolean, fenster: number[], w: number, h: number, punkt: number }} o `w` und `h` in Bildpunkten der Leinwand; `punkt`
 * ist, wie viele davon ein feiner Strich hat
 * @returns {{ noten: { spur: string, x: number, y: number, b: number, h: number, von: number, bis: number }[], weg: object[] }} `von` bis
 * `bis` klingt die Note
 */
export function kachelBild(noten, spuren, { trommel, fenster: [ab, breit], w, h, punkt }) {
  const x = (tick) => Math.round(((tick - ab) / breit) * w), aus = [], weg = [], mehrstimmig = new Set(noten.map((n) => tickVon(n.start))).size < noten.length;
  const reihe = Math.floor((h - (spuren.length - 1) * punkt) / Math.max(1, spuren.length)), balken = Math.max(2 * punkt, x(ab + SCHRITT) - 2 * punkt);
  const toene = noten.map((n) => n.pitch), tief = Math.min(...toene), umfang = Math.max(...toene) - tief, spanne = Math.max(5, umfang), linie = (mehrstimmig ? 2 : 3) * punkt;
  for (const n of [...noten].sort((p, q) => tickVon(p.start) - tickVon(q.start))) {
    const von = tickVon(n.start), bis = trommel ? von + SCHRITT : von + tickVon(n.duration);
    if (von >= ab + breit || bis <= ab) continue;
    const links = x(Math.max(von, ab)), i = spuren.indexOf(n.trackId);
    if (trommel) {
      const hoch = spuren.length > 1 ? reihe : Math.max(2 * punkt, Math.round((h * (0.3 + 0.7 * n.velocity / 127))));
      aus.push({ spur: n.trackId, x: links, y: i * (reihe + punkt) + reihe - hoch, b: Math.min(balken, w - links), h: hoch, von, bis });
      continue;
    }
    // Wer kaum steigt und fällt, liegt in der Mitte.
    const y = Math.round((h - linie) * (1 - (n.pitch - tief + (spanne - umfang) / 2) / spanne)), vor = aus.at(-1);
    if (vor && !mehrstimmig && von - vor.bis < PAUSE) {
      const rechts = vor.x + vor.b, m = Math.floor(linie / 2);
      if (links > rechts) weg.push({ spur: n.trackId, x: rechts, y: vor.y + m, b: links - rechts, h: punkt });
      if (y !== vor.y) weg.push({ spur: n.trackId, x: links, y: Math.min(y, vor.y) + m, b: punkt, h: Math.abs(y - vor.y) });
    }
    aus.push({ spur: n.trackId, x: links, y, b: Math.max(2 * punkt, x(Math.min(bis, ab + breit)) - links - punkt), h: linie, von, bis });
  }
  return { noten: aus, weg };
}

/** Der Schritt, in dem dieser Tick liegt, wenn darin etwas klingt; sonst `null`. */
export function klingenderSchritt(noten, tick) {
  const s = Math.floor(tick / SCHRITT) * SCHRITT;
  return noten.some((r) => r.von < s + SCHRITT && r.bis > s) ? s : null;
}

/** Dieselbe Farbe, hell: was gerade klingt. */
export function hell(farbe) {
  const [r, g, b] = (/^#([0-9a-f]{6})$/i.exec(farbe)?.[1].match(/../g) ?? ['ff', 'ff', 'ff']).map((x) => Math.round(parseInt(x, 16) * 0.38 + 255 * 0.62));
  return `rgb(${r},${g},${b})`;
}

/**
 * Malt eine Kachel. Auf Glas liegen feine Linien je Schlag, die Noten leuchten in `farbe(spur)`, und hell ist, was im Schritt `jetzt` von
 * ihnen klingt: Unter einem langen Ton wandert das Licht mit. Auf Metall steht alles grau.
 * @param {HTMLCanvasElement} leinwand
 * @param {{ noten: object[], weg: object[] }} bild aus `kachelBild`
 * @param {{ glas: boolean, fenster: number[], punkt: number, linie: string, grau: string, farbe: (spur: string) => string, jetzt: number|null }} o
 */
export function maleKachel(leinwand, { noten, weg }, { glas, fenster: [ab, breit], punkt, linie, grau, farbe, jetzt }) {
  const c = leinwand.getContext('2d'), { width: w, height: h } = leinwand, schlaege = Math.max(1, Math.round(breit / (TAKT / 4)));
  const fuelle = (r, f, deckung) => { c.fillStyle = f; c.globalAlpha = deckung; c.fillRect(r.x, r.y, r.b, r.h); };
  c.clearRect(0, 0, w, h);
  for (let i = 0; i < schlaege; i++) {
    const x = Math.round((i / schlaege) * w);
    if (glas) fuelle({ x, y: 0, b: punkt, h }, linie, i % 4 ? 0.09 : 0.22);
    else if (!noten.length) fuelle({ x, y: h - 3 * punkt, b: 2 * punkt, h: 2 * punkt }, grau, 0.5);
  }
  for (const r of weg) fuelle(r, glas ? farbe(r.spur) : grau, glas ? 0.42 : 0.25);
  for (const r of noten) fuelle(r, glas ? farbe(r.spur) : grau, glas ? 1 : 0.5);
  if (jetzt !== null) {
    const x = (tick) => Math.round(((tick - ab) / breit) * w), links = x(jetzt), rechts = x(jetzt + SCHRITT);
    for (const r of noten) if (r.von < jetzt + SCHRITT && r.bis > jetzt) { const von = Math.max(r.x, links), bis = Math.min(r.x + r.b, rechts); if (bis > von) fuelle({ x: von, y: r.y, b: bis - von, h: r.h }, hell(farbe(r.spur)), 1); }
  }
  c.globalAlpha = 1;
}
