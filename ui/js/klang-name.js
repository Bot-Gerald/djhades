// Wie ein einfacher Klang heißt, und wann der Name einer Spur mit ihm wechselt. Rein, ohne DOM.
import { hiessFrueher } from './geraet-katalog.js';
import { getEnginePalette, SOUND_PRESETS } from './klangpalette.js';
import { KLANGARTEN } from './protocol.js';

const presets = () => [...getEnginePalette(), ...SOUND_PRESETS];
const artName = (art) => KLANGARTEN.find((k) => k.wert === art)?.name;

/** Der Name des Klangs: sein Preset, sonst seine Klangart. */
export function klangName(instrument) {
  const id = instrument?.parameters?.presetId;
  // Eine frühere Kennung findet den umbenannten Eintrag der Engine-Palette.
  const preset = presets().find((p) => p.id === id) ?? getEnginePalette().find((p) => hiessFrueher(p, id));
  return preset?.name || artName(instrument?.name) || instrument?.name || 'Instrument';
}

/** Importbezeichnungen sind keine Klangnamen; eigene Spurnamen bleiben. Ein Sample steht mit seiner Datei da, solange die
 * Spur nur heißt wie ihr Klang; wer sie umbenennt, sieht seinen Namen. */
export function seqSchrittName(spur) {
  const name = spur.name?.trim(), klang = klangName(spur.content?.instrument);
  const eigen = !!name && !/^(?:global[\s_-]*\d+|deck:\d+\s+\d+|deck\s+[a-p][\s_-]*\d+)$/i.test(name);
  if (spur.sampleName && (!eigen || name === klang)) return `Sample · ${spur.sampleName}`;
  return eigen ? name : klang;
}

/** Die Datei eines Samples, so wie das Rack sie nennt: ohne ihren Ordner; `null` ohne Sample. */
export const sampleNameVon = (projekt, spur) => projekt?.sources?.find((s) => s.id === spur?.content?.instrument?.sampleSourceId)?.location?.split(/[\\/]/).at(-1) ?? null;

/** Zum Vergleich: ohne Groß und Klein und ohne die Zahl, die zwei gleiche Spuren unterscheidet. */
const schlicht = (t) => String(t ?? '').trim().toLocaleLowerCase('de').replace(/[\s_-]*\d+$/, '');
const heisstWie = (name, namen) => !!schlicht(name) && namen.some((n) => n && schlicht(n) === schlicht(name));

/**
 * Der Name, den eine Spur nach einem Klangwechsel trägt, oder null, wenn sie ihren behält.
 */
export function nameNachKlang(name, vorher, nachher) {
  const id = nachher?.parameters?.presetId ?? null;
  const neu = vorher?.name !== nachher?.name || (id !== null && id !== (vorher?.parameters?.presetId ?? null));
  if (!neu || nachher.name === 'stumm' || heisstWie(name, [nachher.name, artName(nachher.name)])) return null;
  const alte = presets().filter((p) => (p.klang ?? p.kind) === vorher?.name).map((p) => p.name);
  if (!heisstWie(name, [vorher?.name, artName(vorher?.name), ...alte])) return null;
  const wort = klangName(nachher);
  return wort === name ? null : wort;
}
