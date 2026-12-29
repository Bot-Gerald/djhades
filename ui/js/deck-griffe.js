// Griffe am Deck, rein gerechnet: kein DOM, kein Zeitgeber, die Zeiten kommen als `performance.now()` herein.

// ── Auf den Schlag ───────────────────────────────────────────────────
//
// `raster` ist `deckRaster(track)`: `anchorS` und `intervalS` in Dateisekunden, `null` ohne belegtes Tempo. Ohne Raster
// bleibt jede Stelle, wie sie ist.

/** So genau muss eine Länge in Schlägen aufgehen; dieselbe Grenze wie `schleife_in_schlaegen` in der Engine. */
const TAKT_LUFT_S = 0.002;

/** Der nächste Schlag zu `s`, nie vor dem Anfang und nie hinter dem Ende. */
export function aufSchlag(raster, s, dauerS = 0) {
  if (!raster || !(raster.intervalS > 0)) return s;
  const { anchorS, intervalS } = raster;
  let n = Math.round((s - anchorS) / intervalS);
  if (anchorS + n * intervalS < 0) n = Math.ceil(-anchorS / intervalS);
  if (dauerS > 0 && anchorS + n * intervalS > dauerS) n = Math.floor((dauerS - anchorS) / intervalS);
  const x = anchorS + n * intervalS;
  return x >= 0 ? x : s;
}

/** Zählt der Bereich ganze Schläge? Dann hält eine Schleife darüber das Deck im Takt. */
export function istImTakt(raster, von, bis) {
  if (!raster || !(raster.intervalS > 0)) return false;
  const n = (bis - von) / raster.intervalS;
  return Math.round(n) >= 1 && Math.abs(n - Math.round(n)) * raster.intervalS < TAKT_LUFT_S;
}

/**
 * Eine Schleife zwischen zwei Griffen, in beliebiger Reihenfolge: jedes Ende auf seinem Schlag, mindestens einen lang.
 *
 * @param {{s: number, frei?: boolean}} a
 * @param {{s: number, frei?: boolean}} b
 */
export function schleifeAufSchlag(raster, a, b, dauerS = 0) {
  const [vorn, hinten] = a.s <= b.s ? [a, b] : [b, a];
  if (!raster) return { von: vorn.s, bis: hinten.s, imTakt: false };
  let von = vorn.frei ? vorn.s : aufSchlag(raster, vorn.s, dauerS);
  let bis = hinten.frei ? hinten.s : aufSchlag(raster, hinten.s, dauerS);
  if (!vorn.frei && !hinten.frei && bis - von < raster.intervalS / 2) {
    if (dauerS > 0 && von + raster.intervalS > dauerS) von -= raster.intervalS;
    bis = von + raster.intervalS;
  }
  // Ein freies Ende kann hinter den Schlag des anderen geraten.
  if (bis <= von || von < 0) { von = vorn.s; bis = hinten.s; }
  return { von, bis, imTakt: istImTakt(raster, von, bis) };
}

// ── Gelöschte Hotcues ────────────────────────────────────────────────

/** So lange lässt sich ein gelöschter Hotcue zurückholen. */
export const CUE_ZURUECK_MS = 6000;
/** So lange gilt nach dem Zurückholen kein zweiter Druck. */
const CUE_ANKUNFT_MS = 1000;

/** Der Rückweg gelöschter Hotcues eines Decks, je Platz einer. */
export function erstelleCueRueckweg() {
  const wege = new Map();
  const weg = (i, jetzt) => {
    const w = wege.get(i);
    if (w && jetzt >= w.bis) wege.delete(i);
    return wege.get(i) ?? null;
  };
  return {
    geloescht(i, stelle, jetzt) { wege.set(i, { stelle, bis: jetzt + CUE_ZURUECK_MS, leer: false, geholt: false }); },
    /** War der Platz schon leer und ist wieder belegt, gilt der neue Cue. */
    bericht(i, gesetzt) {
      const w = wege.get(i);
      if (!w) return;
      if (!gesetzt) w.leer = true;
      else if (w.leer) wege.delete(i);
    },
    /** Die Stelle, die ein Druck jetzt zurückholt, sonst `null`. */
    stelle(i, jetzt) { const w = weg(i, jetzt); return w && !w.geholt ? w.stelle : null; },
    geholt(i, jetzt) { const w = weg(i, jetzt); if (w) { w.geholt = true; w.bis = jetzt + CUE_ANKUNFT_MS; } },
    /** Ist er zurückgeholt, aber noch nicht gemeldet? */
    kommt(i, jetzt) { return weg(i, jetzt)?.geholt === true; },
    leeren() { wege.clear(); },
  };
}
