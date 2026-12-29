// „Datei öffnen …“: das Dateifenster von Windows.
//
// Ein Browser verrät der Seite nie, wo eine Datei liegt.
import { Ereignis, libScan, neueId } from './protocol.js';
import { beobachteEreignisse, sendeBefehl, token } from './websocket.js';

/** In diesem Takt fragt die Seite nach der Wahl: Das Fenster darf minutenlang offen stehen, keine Anfrage hängt daran. */
const TAKT_MS = 100;
const WAEHLEN = 'Im Dateifenster wählen …';
const GING_NICHT = 'Das Dateifenster ging nicht auf.';
const SCHON_OFFEN = 'Es ist schon ein Dateifenster offen.';
const GETRENNT = 'Keine Verbindung zur Engine.';
const NICHT_GELESEN = 'Die Datei ließ sich nicht einlesen.';

/** Was die Wege von der Seite brauchen; die Proben stellen es nach. */
const UMGEBUNG = {
  hole: (...a) => fetch(...a), warte: (ms) => new Promise((r) => { setTimeout(r, ms); }),
  sende: sendeBefehl, beobachte: beobachteEreignisse, token,
};
export const dateiUmgebung = (eigene = {}) => ({ ...UMGEBUNG, ...eigene });

/** Wie eine Datei in der Oberfläche heißt: ohne Ordner und ohne Endung. */
export const dateiName = (pfad) => String(pfad).split(/[\\/]/).pop().replace(/\.[^.]+$/, '') || String(pfad);

/** Fragt die Engine; ein Netzfehler wird zu einem Satz, den man lesen kann. */
async function frage(u, weg, optionen) {
  try {
    return await u.hole(`${weg}?token=${encodeURIComponent(u.token())}`, { cache: 'no-store', ...optionen });
  } catch {
    throw new Error(GETRENNT);
  }
}

const schicke = (u, weg, rumpf) => frage(u, weg, {
  method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(rumpf),
});

/** Öffnet das Fenster und wartet auf die Wahl. `name` steht darin schon. */
export async function waehleDatei(u, art, name) {
  const bitte = await schicke(u, '/dateidialog', { art, name });
  if (bitte.status === 409) throw new Error(SCHON_OFFEN);
  if (!bitte.ok) throw new Error(GING_NICHT);
  const { nr } = await bitte.json();
  for (;;) {
    await u.warte(TAKT_MS);
    const antwort = await frage(u, `/dateidialog/${nr}`);
    if (antwort.status === 204) continue;
    // Den Satz der Engine zeigen: Unter Linux sagt er, wie es ohne Dateifenster geht.
    if (!antwort.ok) throw new Error((antwort.status === 500 && await antwort.text?.()) || GING_NICHT);
    return antwort.json();
  }
}

/** Sagt zu jedem Pfad dasselbe wie eine Wahl (ob die Engine die Datei schon öffnen darf), dazu `fluechtig`: Sie liegt nur
 * vorübergehend da. */
export async function pruefeOrte(u, pfade) {
  const antwort = await schicke(u, '/dateidialog/erlaubt', { pfade });
  if (!antwort.ok) throw new Error(NICHT_GELESEN);
  return antwort.json();
}

/** Nimmt Dateien und Ordner in die Bibliothek auf und liefert ihre Antwort. Was außerhalb der erlaubten Orte liegt, öffnet die
 * Engine erst danach. */
export function liesEin(u, pfade) {
  return new Promise((gut, schlecht) => {
    const id = neueId();
    const ab = u.beobachte((e) => {
      if (e?.type === Ereignis.HALLO) { ab(); schlecht(new Error(GETRENNT)); return false; }
      if (e?.id !== id) return false;
      ab();
      if (e.type === Ereignis.FEHLER) schlecht(new Error(e.message || NICHT_GELESEN));
      else gut(e);
      // Die Bibliothek der Pultseite zeigt den neuen Titel aus derselben Antwort.
      return false;
    });
    if (u.sende(libScan(id, pfade[0], pfade.slice(1))) === false) { ab(); schlecht(new Error(GETRENNT)); }
  });
}

/** Macht aus einer Wahl (`{ pfad, erlaubt }`) eine Datei, die jeder Befehl nimmt. Wer sie selbst heraussucht, meint sie ganz, wie
 * eine eigene Aufnahme (`fensterAus` in `geraet-bild-schnipsel.js`). */
export async function macheLadbar(u, { pfad, erlaubt }) {
  if (!erlaubt) await liesEin(u, [pfad]);
  return { pfad, name: dateiName(pfad), eigene: true };
}

/**
 * Macht aus einem Knopf einen, der das Dateifenster öffnet. Solange es offen steht, antwortet nur er nicht; den Fokus
 * behält er, denn `disabled` nähme ihn.
 *
 * @param {HTMLElement} knopf
 * @param {{
 *   art?: 'audio' | 'ordner',
 *   sagt: (satz: string) => void,
 *   nimm: (wahl: { pfad: string, name: string, eigene: boolean }) => void,
 *   ziel?: () => unknown,
 * }} w `sagt('')` heißt: nichts mehr zu sagen. `ziel` nennt, wofür gewählt wird; hat es sich bis zur Wahl geändert, geschieht
 *   nichts mehr.
 */
export function ruesteDateiKnopf(knopf, { art = 'audio', sagt, nimm, ziel = () => null }, umgebung = {}) {
  const u = dateiUmgebung(umgebung);
  let offen = false;
  knopf.addEventListener('click', async () => {
    if (offen) return;
    offen = true;
    knopf.setAttribute('aria-disabled', 'true');
    const her = ziel();
    const gilt = () => ziel() === her;
    sagt(WAEHLEN);
    let satz = '';
    let datei = null;
    try {
      const wahl = await waehleDatei(u, art);
      // Ein Ordner wird ohnehin eingelesen.
      if (wahl && gilt()) datei = await macheLadbar(u, art === 'audio' ? wahl : { ...wahl, erlaubt: true });
    } catch (e) {
      satz = e.message;
    }
    offen = false;
    knopf.removeAttribute('aria-disabled');
    if (!gilt()) return;
    sagt(satz);
    if (datei) nimm(datei);
  });
}
