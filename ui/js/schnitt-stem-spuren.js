/**
 * Abgeleitete Stems als neue Spuren — harmonisch/perkussiv und vier Instrumente.
 *
 * ## Eine Tat, ein Rückgängig-Schritt
 *
 * Die Engine schreibt die Stems als Fenster-WAVs, die bei 0 beginnen. Hier
 * entstehen daraus N neue Spuren mit je einem Clip an derselben Stelle und in
 * derselben Länge wie das Original; der bestätigte Originalversatz wird vom
 * Quellanfang abgezogen (`analyseMaterialClip`).
 */
import {
  spurHinzu, spurSetzen, clipSetzen, SPUREN_MAX, clipAnzeigeName, clipQuelleSpanneS, clipDehnung,
} from './schnitt-modell.js';
import { analyseMaterialClip } from './analyse-material.js';

/**
 * @param {object} modell die Fläche
 * @param {string} id der Clip, aus dem getrennt wurde
 * @param {object} d die Antwort der Engine (mit `material`, `abtastrate`, `frames`)
 * @param {{pfad:string, wort:string, kurz:string}[]} teile je neue Spur
 * @param {string} stamm Präfix der neuen Clipkennungen
 * @returns {{klage:string, modell?:object}} eine Klage oder das neue Modell
 */
export function stemSpuren(modell, id, d, teile, stamm) {
  const c = modell.clips.find((k) => k.id === id);
  if (!c) return { klage: 'der Clip ist nicht mehr da' };
  if (!teile.length || teile.some((t) => typeof t.pfad !== 'string' || !t.pfad)) {
    return { klage: 'die Engine nennt nicht alle Dateien' };
  }
  let materialclip;
  try {
    materialclip = analyseMaterialClip(c, d, clipQuelleSpanneS(c, modell), modell, clipDehnung(c, modell));
  } catch (e) {
    return { klage: e.message };
  }
  let neu = modell;
  for (let i = 0; i < teile.length && neu; i++) neu = spurHinzu(neu);
  if (!neu) return { klage: `mehr als ${SPUREN_MAX} Spuren gehen nicht` };
  const erste = neu.spuren.length - teile.length;
  for (const [nummer, teil] of teile.entries()) {
    const spur = erste + nummer;
    neu = spurSetzen(neu, spur, { name: teil.kurz });
    if (!neu) return { klage: 'die neue Spur ließ sich nicht benennen' };
    neu = clipSetzen(neu, {
      ...materialclip,
      id: `${stamm}${nummer}`,
      pfad: teil.pfad,
      name: `${clipAnzeigeName(c)} — ${teil.wort}`,
      spur,
      startTakt: c.startTakt,
      laengeTakte: c.laengeTakte,
      quelleStartS: materialclip.quelleStartS,
    });
    if (!neu) return { klage: 'der neue Clip passt nicht auf die Fläche' };
  }
  return { klage: '', modell: neu };
}

/** Die vier Instrumente der Engine (Reihenfolge wie dort) und ihre Spurnamen. */
export const INSTRUMENT_NAMEN = Object.freeze({
  vocals: 'Gesang', drums: 'Schlagzeug', bass: 'Bass', other: 'Rest',
});

/** Ob eine Antwort genau die vier Instrumente in dieser Reihenfolge nennt. */
export function vierInstrumente(d) {
  const namen = (d?.stems || []).map((s) => s.instrument);
  return namen.join(',') === Object.keys(INSTRUMENT_NAMEN).join(',');
}

/** Die vier Stems einer UMX-HQ-Antwort als Teile für [`stemSpuren`]. */
export function instrumentTeile(d) {
  return (d?.stems || []).map((s) => {
    const name = INSTRUMENT_NAMEN[s.instrument] || String(s.instrument);
    return { pfad: s.pfad, kurz: name, wort: name };
  });
}
