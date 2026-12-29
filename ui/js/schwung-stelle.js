// Wo eine Note mit dem Schwung ihres Musters klingt. Nur die Rechnung, ohne Seite: Der Dock-Reiter „Schwung“
// (`seq-schwung.js`) und die Bilder der Geräte am Takt (`geraet-bild-lauf.js`) teilen sie.

const SECHZEHNTEL = 240;
export const RASTER_TICKS = Object.freeze({ sixteenth: SECHZEHNTEL, eighth: 2 * SECHZEHNTEL });
export const GERADE = Object.freeze({ on: false, amount: 0.5, grid: 'sixteenth', tracks: Object.freeze({}) });

export function schwungVon(muster) {
  return { ...GERADE, ...(muster?.groove?.shuffle ?? {}) };
}

/** Wo ein Tick des Musters klingt: dieselbe Rechnung wie `geschwungen` in `engine/src/projekt/planung/compiler.rs`. */
export function schwungStelle(tick, schwung, anteil = 1) {
  if (!schwung.on) return tick;
  const lage = 0.5 + (schwung.amount - 0.5) * anteil;
  const halb = RASTER_TICKS[schwung.grid] ?? SECHZEHNTEL, paar = 2 * halb;
  const anfang = Math.floor(tick / paar) * paar, innen = tick - anfang;
  return anfang + (innen < halb ? innen * 2 * lage : paar * lage + (innen - halb) * 2 * (1 - lage));
}
