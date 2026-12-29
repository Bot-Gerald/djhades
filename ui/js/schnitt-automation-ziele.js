import { rootAudioTrackIds, effekteVonSpur, effektName, effektParameter, spurMehrfachGenutzt } from './schnitt-fx-modell.js';
import { SPUREFFEKTE } from './spureffekte.js';

/** Echo und Hall tragen ihre Werte neben den Parametern. */
const fahrbar = (art) => (['echo', 'hall'].includes(art) ? ['mix', 'damping'].map((feld) => effektParameter(art).find((p) => p.feld === feld))
  : (effektParameter(art) ?? []).filter((p) => !p.versteckt && !p.fest && p.typ !== 'auswahl'));

export const AUTOMATIONS_PARAMETER = Object.freeze({
  spurPegel: { name: 'Spurpegel', min: 0, max: 1, schritt: 0.01, einheit: 'Faktor' },
  filter: { name: 'Spurfilter', min: -1, max: 1, schritt: 0.01, einheit: 'Filterposition' },
  mix: { name: 'Mischung', min: 0, max: 1, schritt: 0.01, einheit: 'Faktor' },
  damping: { name: 'Dämpfung', min: 0, max: 1, schritt: 0.01, einheit: 'Faktor' },
  // Ein Name hat überall denselben Bereich; das Wort dazu nennt der Effekt selbst (`automationZielOptionen`).
  ...Object.fromEntries([...Object.keys(SPUREFFEKTE), 'filter', 'saturation', 'compressor', 'distortionChain', 'movement', 'gate'].flatMap((art) => fahrbar(art)
    .filter((p) => p.objekt === 'parameters')
    .map((p) => [p.feld, { name: p.wort, min: p.min, max: p.max, schritt: p.schritt, einheit: p.einheit }]))),
});

export function automationBereich(parameter) {
  return AUTOMATIONS_PARAMETER[parameter] ?? null;
}

/** Frequenzen und Zeiten stehen logarithmisch in der Bahn. */
export function automationLogarithmisch(bereich) {
  return Boolean(bereich) && (bereich.einheit === 'Hz' || bereich.einheit === 'ms')
    && bereich.min > 0 && bereich.max > bereich.min;
}

/** Wo ein Wert in der Bahn steht: 0 unten, 1 oben. */
export function automationAnteil(bereich, wert) {
  const anteil = automationLogarithmisch(bereich)
    ? Math.log(Math.max(bereich.min, wert) / bereich.min) / Math.log(bereich.max / bereich.min)
    : (wert - bereich.min) / (bereich.max - bereich.min);
  return Math.min(1, Math.max(0, anteil));
}

/** Welcher Wert an einer Stelle der Bahn steht (die Umkehrung). */
export function automationWertAus(bereich, anteil) {
  const a = Math.min(1, Math.max(0, anteil));
  return automationLogarithmisch(bereich)
    ? bereich.min * (bereich.max / bereich.min) ** a
    : bereich.min + a * (bereich.max - bereich.min);
}

/** Ein Pfeilschritt an einem Punkt: 5 % der Bahnhöhe, mit Umschalt 1 % — wie
 * beim Takt ist Umschalt der feine Schritt. Bei Hz und ms in der Lage der Bahn,
 * also gleich weit für 50 Hz wie für 5 kHz. */
export function automationPfeilWert(bereich, wert, richtung, fein = false) {
  return automationWertAus(bereich, automationAnteil(bereich, wert) + richtung * (fein ? 0.01 : 0.05));
}

export function automationLaneSchluessel(ziel) {
  if (!ziel || typeof ziel.spurId !== 'string' || !automationBereich(ziel.parameter)) return null;
  if (ziel.parameter === 'spurPegel' || ziel.parameter === 'filter') {
    if (ziel.effektId != null) return null;
    return JSON.stringify([ziel.spurId, null, ziel.parameter]);
  }
  if (typeof ziel.effektId !== 'string' || !ziel.effektId) return null;
  return JSON.stringify([ziel.spurId, ziel.effektId, ziel.parameter]);
}

/**
 * Die Kennung einer neuen Bahn zu einem festen Ziel — gültig nach der Regel der Engine (`ObjectId::valid`, `projekt/mod.rs`: 1 bis
 * 200 Zeichen aus Buchstaben, Ziffern und `-_:./`). Gefunden wird eine Bahn ohnehin über ihr Ziel (`automationLaneSuchen`), nie
 * über die Kennung. Die Pegelbahn behält ihre bisherige Form.
 */
export function automationLaneKennung(ziel) {
  if (!automationLaneSchluessel(ziel)) return null;
  const kennung = ziel.parameter === 'spurPegel'
    ? `${ziel.spurId}:auto:spurPegel`
    : `${ziel.spurId}:auto:${ziel.effektId ? `${ziel.effektId}:` : ''}${ziel.parameter}`;
  return /^[A-Za-z0-9_:./-]{1,200}$/.test(kennung) ? kennung : null;
}

export function automationLaneZiel(lane) {
  if (!lane || typeof lane.targetId !== 'string' || !automationBereich(lane.parameter)) return null;
  const ziel = { spurId: lane.targetId, parameter: lane.parameter };
  if (lane.parameter !== 'spurPegel' && lane.parameter !== 'filter') {
    if (typeof lane.effectId !== 'string' || !lane.effectId) return null;
    ziel.effektId = lane.effectId;
  } else if (lane.effectId != null) return null;
  return ziel;
}

export function automationZielOptionen(doc, spurId) {
  if (!rootAudioTrackIds(doc).includes(spurId)) return [];
  const spur = Array.isArray(doc?.tracks) ? doc.tracks.find((t) => t?.id === spurId) : null;
  const spurName = typeof spur?.name === 'string' && spur.name.trim() ? spur.name.trim() : spurId;
  const ziele = [
    { spurId, parameter: 'spurPegel', name: `Spurpegel · ${spurName}` },
    { spurId, parameter: 'filter', name: `Spurfilter · ${spurName}` },
  ];
  const geteilt = spurMehrfachGenutzt(doc, spurId);
  for (const [platz, effekt] of effekteVonSpur(doc, spurId).entries()) {
    // Ohne eigenen Namen der Platz in der Kette (wie „Kompressor einstellen · 2“ im Editor).
    const wer = effekt.name || `Platz ${platz + 1}`;
    for (const { feld: parameter, wort } of fahrbar(effekt.kind)) {
      ziele.push({
        spurId,
        effektId: effekt.id,
        parameter,
        gesperrt: geteilt,
        name: `${effektName(effekt.kind)} · ${wer} · ${wort}`,
      });
    }
  }
  return ziele;
}

export function automationLaneSuchen(doc, ziel) {
  const schluessel = automationLaneSchluessel(ziel);
  if (!schluessel) return { lane: null, mehrdeutig: false };
  const treffer = (Array.isArray(doc?.automation) ? doc.automation : [])
    .filter((lane) => automationLaneSchluessel(automationLaneZiel(lane)) === schluessel);
  return { lane: treffer.length === 1 ? treffer[0] : null, mehrdeutig: treffer.length > 1 };
}
