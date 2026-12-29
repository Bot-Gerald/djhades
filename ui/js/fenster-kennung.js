// Die Kennung dieses Fensters. Sie übersteht ein Neuladen: Die Engine legt den Verlauf je Verbindung ab, erkennt an der Kennung, dass
// dasselbe Fenster wiederkommt, und gibt ihm seine Rückgängig-Schritte zurück.
import { SCHNITT_FENSTER } from './ort-regeln.js';

const SCHLUESSEL = 'hades-fenster';
/** Der Schlüssel des Rahmens im gemeinsamen `sessionStorage`. */
export const SCHLUESSEL_RAHMEN = `${SCHLUESSEL}-im-rahmen`;
export const FRIST_MS = 300;
/** Nach einem Neuladen ist es bestimmt dasselbe Fenster, und die alte Seite geht nur noch: Da lohnt mehr Geduld. */
const FRIST_NEULADEN_MS = 2000;
const PAUSE_MS = 50, NOTBREMSE_MS = 3000;

/** Ein Versuch: Ist das Schloss frei, hält es diese Seite, bis sie geht. */
const einmal = (schloesser, kennung) => new Promise((fertig) => {
  let vorbei = false;
  // Antwortet der Browser gar nicht, geht es ohne Kennung weiter, denn die Leitung wartet auf sie.
  const uhr = setTimeout(() => setTimeout(() => { vorbei = true; fertig(false); }, 0), NOTBREMSE_MS);
  Promise.resolve(schloesser.request(`${SCHLUESSEL}-${kennung}`, { ifAvailable: true }, (schloss) => {
    clearTimeout(uhr);
    if (vorbei || !schloss) { fertig(false); return null; }
    fertig(true);
    return new Promise(() => {});
  })).catch(() => { clearTimeout(uhr); fertig(false); });
});

/**
 * Fordert das Schloss einer Kennung an und hält es, bis die Seite geht. `false`: Ein anderes Fenster hat es. Ohne `frist` fragt
 * sie einmal.
 */
async function halte(schloesser, kennung, frist = 0) {
  for (let rest = Math.ceil(frist / PAUSE_MS); ; rest -= 1) {
    if (await einmal(schloesser, kennung)) return true;
    if (rest <= 0) return false;
    await new Promise((weiter) => { setTimeout(weiter, PAUSE_MS); });
  }
}

const lies = (speicher, schluessel) => { try { return speicher.getItem(schluessel); } catch { return null; } };
const merke = (speicher, schluessel, kennung) => { try { speicher.setItem(schluessel, kennung); } catch {  } };

/**
 * @param {{speicher: Storage|null, schloesser: LockManager|null, neu: (() => string)|null, geerbt?: boolean, frist?: number,
 *   name?: string, dauer?: Storage|null, schluessel?: string}} umwelt
 *   `geerbt`: Dieses Fenster ging eben aus einem anderen auf. Was in seinem Speicher steht, gehört dem. `name`: der feste Name
 *   eines Zusatzfensters; `dauer`: der Speicher, der sein Schließen übersteht; `schluessel`: wo die Kennung im `speicher` steht
 * @returns {Promise<string|null>|null} `null`: Hier gibt es keine Kennung, und niemand muss warten
 */
export function bestimmeKennung({ speicher, schloesser, neu, geerbt = false, frist = FRIST_MS, name = '', dauer = null, schluessel = SCHLUESSEL }) {
  if (!speicher || !schloesser?.request || !neu) return null;
  const platz = name && dauer ? `${SCHLUESSEL}-${name}` : null;
  return (async () => {
    const alte = geerbt ? null : lies(speicher, schluessel);
    if (alte && await halte(schloesser, alte, frist)) return alte;
    // Zu und wieder auf: Trägt gerade niemand die Kennung dieses Namens, ist es dasselbe Fenster. Sonst behält sie das andere.
    const fruehere = platz ? lies(dauer, platz) : null;
    const wieder = !!fruehere && await halte(schloesser, fruehere);
    const kennung = wieder ? fruehere : neu();
    if (!wieder && !await halte(schloesser, kennung)) return null;
    merke(speicher, schluessel, kennung);
    if (platz && !fruehere) merke(dauer, platz, kennung);
    return kennung;
  })();
}

let dieses;
/** Die Kennung dieser Seite, einmal bestimmt. */
export function fensterKennung() {
  if (dieses === undefined) {
    let speicher = null, dauer = null;
    try { speicher = globalThis.sessionStorage ?? null; dauer = globalThis.localStorage ?? null; } catch { /* gesperrt */ }
    let rahmen = false;
    try { rahmen = !!globalThis.frameElement; } catch { /* fremder Rahmen */ }
    // Neu geladen wird das Hauptfenster; der Rahmen darin beginnt jedes Mal von vorn.
    const name = rahmen ? SCHNITT_FENSTER : String(globalThis.name ?? ''), art = (rahmen ? globalThis.parent : globalThis).performance?.getEntriesByType?.('navigation')[0]?.type;
    dieses = bestimmeKennung({
      speicher, dauer, name: name.startsWith('hades-') ? name : '', schluessel: rahmen ? SCHLUESSEL_RAHMEN : SCHLUESSEL,
      schloesser: globalThis.navigator?.locks ?? null,
      neu: globalThis.crypto?.randomUUID ? () => globalThis.crypto.randomUUID() : null,
      geerbt: !!globalThis.opener && art === 'navigate',
      frist: art === 'reload' ? FRIST_NEULADEN_MS : FRIST_MS,
    });
  }
  return dieses;
}
