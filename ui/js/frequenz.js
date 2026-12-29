// Eine Frequenz, überall gleich geschrieben: „82 Hz“, „346 Hz“, „1,25 kHz“, „4 kHz“, „12,5 kHz“ — am Gerät, im Mixer, an den
// Effekten und im Pult. Unter 1 kHz ganze Hertz, unter 100 Hz trägt die Kick auf Wunsch ihre Zehntel.

/**
 * @param {number} hz auch negativ (der Frequenzschieber geht nach unten)
 * @param {number} [stellen] Nachkommastellen unter 100 Hz
 * @returns {string}
 */
export function hzText(hz, stellen = 0) {
  if (!Number.isFinite(hz)) return '\u2013';
  const betrag = Math.abs(hz), ganz = Math.round(betrag), klein = betrag.toFixed(stellen);
  const zahl = ganz >= 1000 ? String(Number((betrag / 1000).toFixed(betrag < 9995 ? 2 : 1))) : Number(klein) < 100 ? klein : String(ganz);
  return `${hz < 0 && Number(zahl) !== 0 ? '\u2212' : ''}${zahl.replace('.', ',')}\u00a0${ganz >= 1000 ? 'kHz' : 'Hz'}`;
}
