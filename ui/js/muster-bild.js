// Das kleine Bild eines Musters für seine Kachel: jede Note als Strich in der Farbe ihrer Spur. Unten die Spuren ohne
// Tonverlauf (Trommeln), je Spur eine Zeile; darüber alles Melodische nach Tonhöhe.
import { STIMMFARBEN, geraeteListe, geraetFarbeVon, notenFarbe } from './seq-geraete-rack.js';

const tickVon = (z) => (z?.tick ?? 0) + (z?.subTick ?? 0) / 4294967296;
const tonVon = (p) => (typeof p === 'number' ? p : Number(p?.note ?? p?.midi ?? p?.key ?? 60));

/** Spur → Farbtoken: die Gerätefarbe, sonst die Stimmfarbe ihrer Zeile im Raster. */
export function spurFarben(projekt, spuren, katalog = null) {
  const farben = new Map(spuren.map((s, i) => [s.id, STIMMFARBEN[i % 8]]));
  for (const g of geraeteListe(projekt)) {
    const farbe = geraetFarbeVon(g.art, katalog);
    for (const r of g.rollen ?? []) if (farbe && farben.has(r.spur)) farben.set(r.spur, farbe);
  }
  return farben;
}

/**
 * Die Rechnung ohne Leinwand: je Note ein Rechteck in 0..1 mit Spur, Farbtoken und Stärke. `ton` heißt: Die Höhe im Bild ist
 * eine Tonhöhe. Auf einer großen Fläche wird daraus eine Linie statt eines Blocks.
 * @returns {{ spur: string, x: number, y: number, b: number, h: number, farbe: string, staerke: number, ton: boolean }[]}
 */
export function musterStriche(muster, farben, ppq = 960) {
  const laenge = Math.max(1, muster?.length?.tick ?? ppq * 4);
  const je = new Map();
  for (const n of muster?.notes ?? []) {
    if (!je.has(n.trackId)) je.set(n.trackId, []);
    je.get(n.trackId).push(n);
  }
  const trommeln = [], melodie = [];
  for (const id of farben.keys()) {
    const noten = je.get(id); if (!noten) continue;
    const erste = tonVon(noten[0].pitch);
    (noten.every((n) => tonVon(n.pitch) === erste) ? trommeln : melodie).push([id, noten]);
  }
  const striche = [];
  const unten = trommeln.length ? (melodie.length ? 0.46 : 1) : 0, zeile = trommeln.length ? unten / Math.max(3, trommeln.length) : 0;
  const strich = (n, y, h, farbe, ton = false) => striche.push({ spur: n.trackId, ton, x: tickVon(n.start) / laenge, y, b: Math.max(tickVon(n.duration) / laenge, 0), h, farbe,
    staerke: 0.65 + 0.35 * Math.min(1, (typeof n.velocity === 'number' ? n.velocity : 100) / (n.velocity > 0 && n.velocity <= 1 ? 1 : 127)) });
  trommeln.forEach(([id, noten], i) => { for (const n of noten) strich(n, 1 - (i + 1) * zeile, zeile * 0.72, farben.get(id)); });
  if (melodie.length) {
    let tief = 127, hoch = 0;
    for (const [, noten] of melodie) for (const n of noten) { const t = tonVon(n.pitch); tief = Math.min(tief, t); hoch = Math.max(hoch, t); }
    const spanne = Math.max(12, hoch - tief), feld = 1 - unten - 0.06, h = Math.max(0.07, feld / (spanne + 1));
    for (const [id, noten] of melodie) for (const n of noten) strich(n, (feld - h) * (1 - (tonVon(n.pitch) - tief) / spanne), h, farben.get(id), true);
  }
  return striche;
}

/** Zeichnet die Striche in eine Leinwand von `breite` × `hoehe` CSS-Pixeln; `farbe(token)` gibt die Zeichenfarbe des Tons, in
 * dem die Spur auch im Raster steht. */
export function zeichneMusterBild(leinwand, striche, { breite, hoehe, dichte = 1, farbe }) {
  const w = Math.max(1, Math.round(breite * dichte)), h = Math.max(1, Math.round(hoehe * dichte));
  if (leinwand.width !== w) leinwand.width = w;
  if (leinwand.height !== h) leinwand.height = h;
  const c = leinwand.getContext?.('2d'); if (!c) return;
  c.clearRect(0, 0, w, h);
  for (const s of striche) {
    c.globalAlpha = s.staerke; c.fillStyle = farbe(notenFarbe(s.farbe));
    c.fillRect(Math.floor(s.x * w), Math.round(s.y * h), Math.max(dichte * 1.25, s.b * w - dichte * 0.5), Math.max(dichte, Math.round(s.h * h)));
  }
  c.globalAlpha = 1;
}

/**
 * Die Bilder aller Kacheln: Gemalt wird nur, wo Muster, Farben, Maß oder Erscheinungsbild neu sind. Ein Stand wird nie verändert, nur ersetzt,
 * dasselbe Muster ist also dasselbe Bild; wer nur ein anderes wählt, malt keine Kachel.
 * @returns {(leinwaende: HTMLCanvasElement[], muster: object[], farben: Map<string, string>, ppq: number, mass: object, thema: string) => number}
 * wie viele es waren
 */
export function kachelMaler() {
  const gemalt = [];
  return (leinwaende, muster, farben, ppq, mass, thema) => {
    const wie = [mass.breite, mass.hoehe, mass.dichte, thema, ppq, ...[...farben].flat()].join('|');
    let zahl = 0;
    leinwaende.forEach((c, i) => {
      const m = muster[i] ?? null, alt = gemalt[i];
      if (alt?.m === m && alt.wie === wie) return;
      gemalt[i] = { m, wie }; zahl += 1;
      zeichneMusterBild(c, m ? musterStriche(m, farben, ppq) : [], mass);
    });
    return zahl;
  };
}
