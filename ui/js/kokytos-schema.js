// Die Kachel eines Kokytos-Presets. Kokytos spielt die eigene Aufnahme, und die kennt die Klangliste nicht.
import { zellen } from './geraet-bild-kokytos.js';
import { klemme } from './geraet-klangbild.js';

/** Wo die Schnipsel des Schemas beginnen, 0..1: ungleich lang wie gesprochene Silben. */
const KLEIN = [0, 0.27, 0.46, 0.74], GROSS = [0, 0.16, 0.27, 0.45, 0.55, 0.74, 0.86];

/** Die Blöcke eines Presets: Anfang, Ende (0..1), Mitte (0 oben, 1 unten) und halbe Höhe; dazu die Stellen der Fähnchen. */
export function schnipselPlan(w, gross = false) {
  const stufe = (id) => Math.round(w(id) ?? 0), art = stufe('slice.mode'), anfaenge = gross ? GROSS : KLEIN;
  const ton = w('pitch.transposeSemitones') ?? 0, kehle = w('formant.transposeSemitones') ?? 0, tor = w('slice.gate') ?? 1, stottert = stufe('slice.stutter') > 0;
  const mitte = 0.5 - ton / 36, halb = klemme(0.4 * 2 ** (-kehle / 9), 0.14, 0.5);
  if (art === 1 && !stottert) {
    // Klingt der Ton nach, reicht er unter den nächsten.
    const n = gross ? 6 : 4, lang = 0.88 + 0.5 * klemme(w('amp.releaseSeconds') ?? 0, 0, 1), je = 1 / (n - 1 + lang);
    return { art, marken: [], bloecke: Array.from({ length: n }, (_, i) => ({ von: i * je, bis: (i + lang) * je, mitte: 0.78 - 0.56 * i / (n - 1), halb: 0.22 })) };
  }
  const paare = stottert || art === 2 ? zellen({ stottern: stufe('slice.stutter'), tor, spielart: 2, grenzen: anfaenge.map((a) => a * 1000), frames: 1000, takte: 1 })
    : anfaenge.map((a, i) => [a, (anfaenge[i + 1] ?? 1) - 0.035]);
  return { art, marken: stottert ? [0] : anfaenge, bloecke: paare.map(([von, bis]) => ({ von, bis, mitte: klemme(mitte, halb, 1 - halb), halb })) };
}

/** Zeichnet das Schema in `b` × `h`. */
export function maleSchnipsel(g, b, h, farbe, w, gross) {
  const { art, marken, bloecke } = schnipselPlan(w, gross), oben = gross ? 8 : 4, hoch = h - oben - 1, rand = art === 2 ? (gross ? 14 : 9) : 1, weit = b - rand - 1;
  const rueck = w('slice.reverse') >= 0.5, an = klemme((w('amp.attackSeconds') ?? 0) / 0.4, 0, 0.5), aus = klemme((w('amp.releaseSeconds') ?? 0) / 3, 0, 0.45);
  const koernt = w('slice.crush') > 0.02, saenger = Math.max(1, Math.round(w('slice.singers') ?? 1)), wiedergabe = Math.round(w('slice.stretch') ?? 1);
  /** Wie hoch der Block an der Stelle `u` (0..1) ist: vorn der Anschlag, dahinter verklingt der Schnipsel. */
  const form = (u) => { const v = rueck ? 1 - u : u; return (0.4 + 0.6 * Math.exp(-2.4 * v)) * (u < an ? u / an : 1) * (u > 1 - aus ? (1 - u) / aus : 1); };
  const rast = koernt ? (gross ? 7 : 4) : 1, stufe = koernt ? 3 : 0;
  // Die übrigen Sänger stehen versetzt dahinter, `quer` nach rechts und `auf` nach oben; zusammen bleiben sie in der Höhe des Blocks.
  const andere = Math.min(gross ? 7 : 4, saenger - 1), quer = gross ? 4 : 2, auf = gross ? 2 : 1;
  g.fillStyle = farbe;
  g.strokeStyle = farbe;
  g.lineJoin = koernt ? 'miter' : 'round';
  const umriss = (x0, x1, y, r) => {
    const lang = Math.max(1, x1 - x0), n = Math.max(2, Math.ceil(lang / rast)), p = [];
    for (let i = 0; i <= n; i += 1) {
      const u = Math.min(1, i / n), f = Math.max(0.05, stufe ? Math.ceil(form(u) * stufe) / stufe : form(u));
      if (stufe && i) p.push([x0 + lang * u, p.at(-1)[1]]);
      p.push([x0 + lang * u, r * f]);
    }
    g.beginPath();
    for (const [x, f] of p) g.lineTo(x, y - f);
    for (const [x, f] of p.reverse()) g.lineTo(x, y + f);
    g.closePath();
  };
  for (const { von, bis, mitte, halb } of bloecke) {
    const x0 = 1 + von * weit, x1 = Math.min(b - rand, 1 + bis * weit), y = oben + mitte * hoch + andere * auf / 2, r = halb * hoch - andere * auf / 2, breit = x1 - x0;
    // Der vorderste verdeckt, wer hinter ihm steht.
    const stanze = () => { g.globalCompositeOperation = 'destination-out'; g.globalAlpha = 1; g.fill(); g.globalCompositeOperation = 'source-over'; };
    g.lineWidth = 1;
    for (let k = andere; k > 0; k -= 1) {
      umriss(x0 + quer * k, Math.min(b - 1, x1 + quer * k), y - auf * k, r);
      stanze();
      g.globalAlpha = 0.5;
      g.stroke();
    }
    umriss(x0, x1, y, r);
    stanze();
    g.globalAlpha = 0.17;
    g.fill();
    g.globalAlpha = 1;
    g.lineWidth = gross ? 1.5 : 1.2;
    g.stroke();
    g.globalAlpha = 0.5;
    const jeStrich = gross ? 8 : 5;
    if (breit > 3 * jeStrich && wiedergabe === 1) for (let x = x0 + jeStrich; x < x1 - 2; x += jeStrich) { const f = r * form((x - x0) / breit) - 2; if (f > 1) g.fillRect(x, y - f, 0.75, 2 * f); }
    if (breit > 10 && wiedergabe === 2) for (const v of [-0.45, 0, 0.45]) g.fillRect(x0 + 2, y + v * r - 0.375, breit * (1 - Math.abs(v)) - 3, 0.75);
    g.globalAlpha = 1;
  }
  for (const a of marken) {
    const x = Math.round(1 + a * weit), f = gross ? 7 : 4;
    g.globalAlpha = 0.6;
    g.fillRect(x - 0.5, 0, 1, h);
    g.globalAlpha = 1;
    g.beginPath();
    g.moveTo(x - 0.5, 0); g.lineTo(x + f, f / 2); g.lineTo(x - 0.5, f);
    g.closePath();
    g.fill();
  }
  if (art !== 2) return;
  const x = b - (gross ? 4 : 3), p = gross ? 3 : 2;
  g.fillRect(x, 0, gross ? 3 : 2, h);
  for (const v of [0.36, 0.64]) g.fillRect(x - p - 3, v * h - p / 2, p, p);
}
