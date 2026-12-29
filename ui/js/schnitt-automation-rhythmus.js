const TICKS_JE_VIERTEL = 960;
const SUBTICKS_JE_TICK = 4294967296;

export const AUTOMATIONS_RHYTHMUS_FORMEN = Object.freeze([
  { wert: 'sinus', name: 'Sinus' },
  { wert: 'dreieck', name: 'Dreieck' },
  { wert: 'saege', name: 'Aufsteigende Säge' },
  { wert: 'rechteck', name: 'Rechteck' },
]);

export const AUTOMATIONS_RHYTHMUS_BEREICH = Object.freeze({
  periodeMin: 0.25,
  periodeMax: 256,
  tiefeMin: 0,
  tiefeMax: 1,
  phaseMin: 0,
  phaseMax: 1,
});

/** Eine Periodik braucht mindestens einen Punkt als feste Basis der Modulation. */
export function automationRhythmusBasisGilt(punkte) {
  return Array.isArray(punkte) && punkte.length > 0;
}

function zeitAusBeats(beats) {
  const ticks = beats * TICKS_JE_VIERTEL;
  let tick = Math.floor(ticks);
  let subTick = Math.round((ticks - tick) * SUBTICKS_JE_TICK);
  if (subTick >= SUBTICKS_JE_TICK) {
    tick += 1;
    subTick = 0;
  }
  return { tick, subTick };
}

function beatsAusZeit(zeit) {
  if (!zeit || !Number.isSafeInteger(zeit.tick) || !Number.isSafeInteger(zeit.subTick)
      || zeit.tick < 0 || zeit.subTick < 0 || zeit.subTick >= SUBTICKS_JE_TICK) return null;
  return (zeit.tick + zeit.subTick / SUBTICKS_JE_TICK) / TICKS_JE_VIERTEL;
}

/** Liest die geschlossene, kanonische Rhythmusform; `false` bedeutet ungueltige Bestandsdaten. */
export function automationRhythmusLesen(rhythmus) {
  if (rhythmus == null) return null;
  const periode = beatsAusZeit(rhythmus.periode);
  const tiefe = Number(rhythmus.tiefe);
  let phase = Number(rhythmus.phase);
  const formen = AUTOMATIONS_RHYTHMUS_FORMEN.map((form) => form.wert);
  if (!Number.isFinite(periode) || periode < AUTOMATIONS_RHYTHMUS_BEREICH.periodeMin
      || periode > AUTOMATIONS_RHYTHMUS_BEREICH.periodeMax
      || !Number.isFinite(tiefe) || tiefe < 0 || tiefe > 1
      || !Number.isFinite(phase) || phase < 0 || phase > 1
      || !formen.includes(rhythmus.form)) return false;
  if (phase === 1) phase = 0;
  return {
    periode: { tick: rhythmus.periode.tick, subTick: rhythmus.periode.subTick },
    periodeBeats: periode,
    tiefe,
    phase,
    form: rhythmus.form,
  };
}

/** Baut einen typisierten Lane-Descriptor aus den sichtbaren Bedienelementen. */
export function automationRhythmusErstellen(periode, tiefe, phase, form) {
  const p = Number(periode);
  const t = Number(tiefe);
  let ph = Number(phase);
  const formen = AUTOMATIONS_RHYTHMUS_FORMEN.map((eintrag) => eintrag.wert);
  if (!Number.isFinite(p) || p < AUTOMATIONS_RHYTHMUS_BEREICH.periodeMin
      || p > AUTOMATIONS_RHYTHMUS_BEREICH.periodeMax
      || !Number.isFinite(t) || t < 0 || t > 1
      || !Number.isFinite(ph) || ph < 0 || ph > 1
      || !formen.includes(form)) return null;
  if (ph === 1) ph = 0;
  const descriptor = { periode: zeitAusBeats(p), tiefe: t, phase: ph, form };
  return automationRhythmusLesen(descriptor) ? descriptor : null;
}

/** Vergleichsschluessel fuer CAS: Feldnamen und Reihenfolge bleiben stabil. */
export function automationRhythmusSchluessel(rhythmus) {
  const sauber = automationRhythmusLesen(rhythmus);
  if (sauber === null) return 'null';
  if (sauber === false) return 'ungueltig:' + JSON.stringify(rhythmus);
  return JSON.stringify({ periode: sauber.periode, tiefe: sauber.tiefe, phase: sauber.phase, form: sauber.form });
}
