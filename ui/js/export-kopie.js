import { fensterKopie } from './export-fenster.js';

/**
 * Überträgt die Datei hinter `adresse` (`GET /exporte/datei`). Erst wählen, dann übertragen: Die Datei-API braucht den Klick
 * als Anlass, und eine lange Übertragung davor ließe ihn verfallen. Im eigenen Fenster fragt Windows nach dem Ort, im Browser
 * die Datei-API; ohne sie gehen die Bytes an den Download des Browsers.
 *
 * @param {string} name Dateiname samt Endung, als Vorschlag
 * @returns {Promise<{weg: 'datei'|'browser', bytes: number}>} `datei`: geschrieben, `bytes` neu gemessen; `browser`: übergeben.
 *   Wer die Wahl abbricht, bekommt einen `AbortError`; jeder andere Fehler trägt seinen Satz.
 */
export async function uebertrageKopie(name, adresse) {
  const fenster = fensterKopie(adresse);
  if (fenster) return fenster;
  const hole = async () => {
    const antwort = await fetch(adresse, { cache: 'no-store' });
    if (!antwort.ok) throw Error(`die Engine gibt die Datei nicht heraus (${antwort.status}: ${await antwort.text()})`);
    return antwort;
  };
  const waehle = typeof globalThis.showSaveFilePicker === 'function' ? globalThis.showSaveFilePicker : null;
  if (waehle) {
    const endung = name.toLowerCase().endsWith('.flac') ? '.flac' : '.wav';
    const griff = await waehle.call(globalThis, {
      suggestedName: name,
      types: [{ description: 'Audio', accept: { [endung === '.flac' ? 'audio/flac' : 'audio/wav']: [endung] } }],
    });
    const antwort = await hole(), schreiber = await griff.createWritable();
    if (antwort.body && typeof antwort.body.pipeTo === 'function') await antwort.body.pipeTo(schreiber);
    else { await schreiber.write(await antwort.blob()); await schreiber.close(); }
    return { weg: 'datei', bytes: (await griff.getFile()).size };
  }
  const blob = await (await hole()).blob(), url = URL.createObjectURL(blob), anker = document.createElement('a');
  anker.href = url;
  anker.download = name;
  anker.hidden = true;
  document.body.append(anker);
  anker.click();
  anker.remove();
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
  return { weg: 'browser', bytes: blob.size };
}
