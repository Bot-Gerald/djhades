// Eine Klaviatur auf dem Glas der Geräte: Kokytos legt seine Schnipsel darauf und spielt mit der Maus, Hekate zeigt,
// welcher Chor welche Lage spielt. Die Untertasten sind gleich breit, die Obertasten liegen über ihren Fugen.

/** Wie viele Untertasten einer Oktave links von jedem Halbton liegen. */
const UNTERTASTEN = Object.freeze([0, 1, 1, 2, 2, 3, 4, 4, 5, 5, 6, 6]);
const halbton = (note) => ((note % 12) + 12) % 12;
const nummer = (note) => 7 * Math.floor(note / 12) + UNTERTASTEN[halbton(note)];
export const istObertaste = (note) => [1, 3, 6, 8, 10].includes(halbton(note));
/** So hoch reicht eine Obertaste, als Anteil der Klaviatur. */
const OBEN = 0.6;

/** Die Lage einer Klaviatur von `von` bis `bis` (MIDI, beide Untertasten) auf der Breite `b`. */
export function tastenlage(von, bis, b) {
  const ab = nummer(von), je = b / (nummer(bis) - ab + 1);
  return { von, bis, b, je,
    /** Linker Rand und Breite einer Taste. */
    taste(note) { const x = (nummer(note) - ab) * je; return istObertaste(note) ? [x - 0.3 * je, 0.6 * je] : [x, je]; } };
}
/** Ganze Oktaven ab `von`, so viele wie Platz haben (Untertasten nie schmaler als `eng`), höchstens bis `hoechst`. */
export function tastenlageFuer(b, { von = 24, hoechst = 108, eng = 15 } = {}) {
  const oktaven = Math.max(1, Math.min(Math.floor((hoechst - von) / 12), Math.floor((b / eng - 1) / 7)));
  return tastenlage(von, von + 12 * oktaven, b);
}
/** Die Taste unter einem Punkt; `y` zählt ab dem oberen Rand der Klaviatur. */
export function tasteBei(lage, x, y, hoch) {
  if (x < 0 || x >= lage.b || y < 0 || y > hoch) return null;
  let unten = null;
  for (let n = lage.von; n <= lage.bis; n += 1) {
    const [links, breit] = lage.taste(n);
    if (x < links || x >= links + breit) continue;
    if (!istObertaste(n)) unten = n;
    else if (y < OBEN * hoch) return n;
  }
  return unten;
}

/**
 * Zeichnet die Tasten ab `y`, jede auf ganzen Bildpunkten: Sonst wären die Fugen schmaler Tasten mal hell, mal dunkel.
 * `farbe(note)` gibt einer Taste ihre Füllung, `null` lässt sie, wie sie ist.
 * @param {CanvasRenderingContext2D} g
 * @param {{ weiss: string, schwarz: string, grund: string }|null} f Untertaste, Obertaste und der Grund dahinter; `null` malt
 *   nur die Tasten, denen `farbe` eine Füllung gibt (eine Lage über einer Klaviatur)
 */
export function maleTasten(g, lage, y, hoch, f, farbe = () => null) {
  const d = g.getTransform?.()?.a || 1, auf = (v) => Math.round(v * d) / d, fuge = Math.max(1, Math.round(d)) / d, kurz = auf(OBEN * hoch);
  for (const oben of [false, true]) for (let n = lage.von; n <= lage.bis; n += 1) {
    if (istObertaste(n) !== oben) continue;
    const eigen = farbe(n);
    if (!f && !eigen) continue;
    const [x, breit] = lage.taste(n), links = auf(x), weit = auf(x + breit) - links;
    if (oben) {
      // Ein dunkler Saum trennt die Obertaste von den hellen daneben.
      if (f) { g.fillStyle = f.grund; g.fillRect(links - fuge, y, weit + 2 * fuge, kurz + fuge); }
      g.fillStyle = eigen ?? f.schwarz;
      g.fillRect(links, y, weit, kurz);
      continue;
    }
    g.fillStyle = eigen ?? f.weiss;
    g.fillRect(links, y, weit - fuge, hoch);
    // Ohne Grund liegt die Taste über einer fertigen Klaviatur: Die Obertasten daneben bleiben frei.
    if (!f) for (const m of [n - 1, n + 1]) {
      if (m < lage.von || m > lage.bis || !istObertaste(m)) continue;
      const [ox, ob] = lage.taste(m), von = Math.max(links, auf(ox) - fuge), ende = Math.min(links + weit, auf(ox + ob) + fuge);
      if (ende > von) g.clearRect(von, y, ende - von, kurz + fuge);
    }
  }
}
