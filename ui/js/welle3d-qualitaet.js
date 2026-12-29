// Die selbstregelnde Qualität der 3D-Ansicht eines Decks.
//
// Reine Rechnung ohne DOM und ohne Zeitgeber: Die Seite reicht die jüngsten Bildabstände (rAF-Zeitstempel zweier
// gezeichneter Bilder) und `performance.now()` herein und bekommt zurück, ob eine Stufe wechselt.

/** Die Stufen: Anteil des Ausschnitts am festen Puffer, Gitterpunkte je Bild, Saum der Bänder. MSAA in jeder Stufe. */
export const Q_STUFEN = Object.freeze([
  Object.freeze({ skala: 1.0, nMax: 1024, saum: 1 }),
  Object.freeze({ skala: 0.85, nMax: 1024, saum: 1 }),
  Object.freeze({ skala: 0.72, nMax: 768, saum: 1 }),
  Object.freeze({ skala: 0.6, nMax: 640, saum: 1 }),
  Object.freeze({ skala: 0.5, nMax: 512, saum: 0 }),
  Object.freeze({ skala: 0.42, nMax: 512, saum: 0 }),
]);

/** So viele Abstände braucht ein Urteil (und so viele sind die „jüngsten“ für die Überlast). */
export const MESS_MIN = 30;
/** Nach einem Wechsel so lange kein Urteil: Die Abstände sammeln sich neu. */
export const SPERRE_MS = 2000;
/** So lange muss die Überlast (über die jüngsten `MESS_MIN` Bilder) anhalten, bevor eine Stufe fällt. */
export const UEBERLAST_MS = 3000;
export const RUHE_MIN_MS = 4000, RUHE_MAX_MS = 60000;
/** So viele Stufen tief sucht ein Abstieg, bevor er als wirkungslos gilt. */
export const PROBE_SCHRITTE = 3;
/** Nach einem wirkungslosen Abstieg so lange kein neuer; nach jedem weiteren doppelt so lange, höchstens. */
export const FREMD_SPERRE_MS = 30000, FREMD_MAX_MS = 300000;
/** Um so viel muss p90 nach einem Abstieg fallen, damit er als wirksam gilt. */
const WIRKUNG = 0.85;

/** Software-WebGL (Warp, SwiftShader, llvmpipe). */
export function istSoftware(renderer) {
  return /swiftshader|basic render|\bwarp\b|llvmpipe|software/i.test(String(renderer ?? ''));
}

/** Das p-Perzentil (0 … 1) einer Liste; `NaN` ohne Werte. */
export function perzentil(werte, p) {
  if (!werte?.length) return Number.NaN;
  const sortiert = [...werte].sort((a, b) => a - b);
  return sortiert[Math.min(sortiert.length - 1, Math.max(0, Math.ceil(p * sortiert.length) - 1))];
}

/** Der Bildtakt aus den Abständen: ihr 10. Perzentil, geklemmt auf 6 … 20 ms. */
export function bildtakt(abstaende) {
  const p10 = perzentil(abstaende, 0.1);
  return Number.isFinite(p10) ? Math.min(20, Math.max(6, p10)) : Number.NaN;
}

/** Ein Regler am Anfang: Stufe `stufe`, nichts gemessen. */
export function neuerRegler(stufe = 0) {
  return {
    stufe, sperreBis: 0, ueberSeit: 0, gutSeit: 0, ruheMs: RUHE_MIN_MS, pruefung: null, abstiegFreiAb: 0,
    fremdMs: FREMD_SPERRE_MS, letzter: '', grund: '',
  };
}

/**
 * Ein Schritt des Reglers, gerufen nach jedem gezeichneten Bild.
 *
 * @param {ReturnType<typeof neuerRegler>} regler
 * @param {{jetzt: number, abstaende: number[], verborgen: boolean, ruhe: boolean, teiler?: number, vsyncMs?: number}} lage
 * `teiler` (Vorgabe 1): jedes wievielte Vsync das Fenster absichtlich zeichnet; `vsyncMs`: der Vsync, gilt nur beim Teiler
 * über 1.
 * @returns {{regler: ReturnType<typeof neuerRegler>, wechsel: null | {von: number, nach: number,
 * grund: 'ueberlast'|'fremd'|'ruhig'}}}
 */
export function regle(regler, { jetzt, abstaende, verborgen, ruhe, teiler: teilerWunsch = 1, vsyncMs }) {
  const r = { ...regler };
  const unveraendert = { regler: r, wechsel: null };
  if (verborgen) { r.ueberSeit = 0; r.gutSeit = 0; return unveraendert; }
  if (ruhe || jetzt < r.sperreBis || !(abstaende?.length >= MESS_MIN)) return unveraendert;
  // Ein Teiler, der keiner ist (fehlt, 1, kleiner, keine Zahl), ist 1.
  const teiler = Number.isFinite(teilerWunsch) && teilerWunsch > 1 ? teilerWunsch : 1;
  const takt = teiler > 1 && Number.isFinite(vsyncMs) ? vsyncMs : bildtakt(abstaende);
  const grenze = Math.max(20, (teiler + 0.5) * takt);
  // Das ganze Fenster (bis 120 Bilder) für Ruhe und Wirkung, die jüngsten 30 für das Anhalten der Überlast.
  const p90 = perzentil(abstaende, 0.9);
  const ueberlast = p90 > grenze;
  const jetztUeber = perzentil(abstaende.slice(-MESS_MIN), 0.9) > grenze;
  const ruhig = p90 < (teiler + 0.15) * takt;
  const wechsle = (nach, grund) => {
    const von = r.stufe;
    r.stufe = nach;
    r.sperreBis = jetzt + SPERRE_MS;
    r.ueberSeit = 0;
    r.gutSeit = 0;
    r.grund = grund;
    r.letzter = grund;
    return { regler: r, wechsel: { von, nach, grund } };
  };

  // Hat der Abstieg gewirkt? Geurteilt wird an den Abständen nach der Sperre.
  if (r.pruefung) {
    const { von, p90Vorher, schritte } = r.pruefung;
    if (!ueberlast || p90 < WIRKUNG * p90Vorher) {
      r.pruefung = null;
      r.ruheMs = Math.min(RUHE_MAX_MS, r.ruheMs * 2);
      r.fremdMs = FREMD_SPERRE_MS;
      return unveraendert;
    }
    if (schritte < PROBE_SCHRITTE && r.stufe < Q_STUFEN.length - 1) {
      r.pruefung = { von, p90Vorher, schritte: schritte + 1 };
      return wechsle(r.stufe + 1, 'ueberlast');
    }
    r.pruefung = null;
    r.abstiegFreiAb = jetzt + r.fremdMs;
    r.fremdMs = Math.min(FREMD_MAX_MS, r.fremdMs * 2);
    return wechsle(von, 'fremd');
  }

  if (jetztUeber) {
    r.gutSeit = 0;
    if (!r.ueberSeit) r.ueberSeit = jetzt;
    if (jetzt - r.ueberSeit >= UEBERLAST_MS && r.stufe < Q_STUFEN.length - 1 && jetzt >= r.abstiegFreiAb) {
      r.pruefung = { von: r.stufe, p90Vorher: p90, schritte: 1 };
      return wechsle(r.stufe + 1, 'ueberlast');
    }
    return unveraendert;
  }
  r.ueberSeit = 0;
  if (!ruhig) { r.gutSeit = 0; return unveraendert; }
  if (!r.gutSeit) { r.gutSeit = jetzt; return unveraendert; }
  if (jetzt - r.gutSeit >= r.ruheMs && r.stufe > 0) {
    // Zwei Aufstiege ohne Abstieg dazwischen.
    if (r.letzter === 'ruhig') r.ruheMs = Math.max(RUHE_MIN_MS, r.ruheMs / 2);
    return wechsle(r.stufe - 1, 'ruhig');
  }
  return unveraendert;
}
