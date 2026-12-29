// Auf welcher Höhe ein neuer Rasterschritt klingt. Ein neuer Schritt folgt der Spur; Trommeln, Einzelschläge und
// Aufnahmen bleiben auf ihrem Grundton.
import { familieVonPreset, klangphrase } from './klang-liste.js';
import { istSchlagspur } from './tonart.js';

/** Setzt diese Spur Töne, deren Höhe man wählt? Aufnahmen und Einzelschläge nicht. */
export function istTonspur(spur) {
  const klang = spur?.content?.instrument;
  return !!klang && klang.noteMode !== 'oneShot' && !spur.sampleName && !klang.sampleSourceId && !istSchlagspur(spur);
}

/** Der nächste Ton mit dieser Tonklasse, höchstens einen Tritonus entfernt. */
const zumGrundton = (ton, grundton) => { const auf = (((grundton - ton) % 12) + 12) % 12; return ton + (auf > 6 ? auf - 12 : auf); };

/** Der erste Ton, mit dem sich der Klang der Spur in der Klangwahl vorstellt; `null`, wo Tasten keine Tonhöhen sind. */
function vorstellTon(spur, geraet, katalog, tonart) {
  const art = geraet ? katalog?.geraetearten?.find(a => a.art === geraet.art) : null;
  // Kokytos legt Schnipsel auf seine Tasten; Übergänge und Trommeln spielen ihren Grundton.
  if (geraet && (!art || art.art === 'slicer' || (art.rollen?.length ?? 1) > 1)) return null;
  const preset = art?.presets?.find(p => p.kennung === geraet.preset?.kennung) ?? null, name = preset?.name ?? geraet?.preset?.name ?? '';
  const klang = art ? {quelle: 'werk', art: art.art, familie: familieVonPreset(katalog, art, preset ?? {name}), name, preset}
    : {quelle: 'einfach', klang: spur.content.instrument.name, name: spur.name ?? ''};
  const {noten} = klangphrase(klang, katalog);
  if (!noten.length) return null;
  const beginn = Math.min(...noten.map(n => n.tick)), erster = Math.min(...noten.filter(n => n.tick === beginn).map(n => n.ton));
  if (!tonart) return erster;
  const ton = zumGrundton(erster, tonart.grundton), {tonVon = 0, tonBis = 127} = art?.rollen?.[0] ?? {};
  return ton < tonVon ? ton + 12 : ton > tonBis ? ton - 12 : ton;
}

/**
 * Die Höhe des nächsten Rastertons: die der letzten Note der Spur in diesem Muster (bei einem Akkord sein tiefster Ton),
 * sonst der Ton, mit dem sich ihr Klang vorstellt, auf dem Grundton der gewählten Tonart. `null` heißt: der Grundton der Spur.
 * @param {object} spur
 * @param {{schritt: number, pitch: number}[]} noten die Noten dieser Spur, nach Schritt und Höhe sortiert
 */
export function rasterLage(spur, noten, {geraet = null, katalog = null, tonart = null} = {}) {
  if (!istTonspur(spur) || geraet?.art === 'slicer') return null;
  const letzte = noten.at(-1);
  return letzte ? noten.find(n => n.schritt === letzte.schritt).pitch : vorstellTon(spur, geraet, katalog, tonart);
}
