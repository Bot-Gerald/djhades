// Die Verbindung zur Engine.
//
// Kapselt alles Netzwerkhafte.

import { fensterKennung } from './fenster-kennung.js';
import { istEreignis, kontextLesen } from './protocol.js';
import { kontextEreignisse } from './wiederverbindung.js';

const ereignisBeobachter = new Set();
/** Zusätzliche Fachkarten lesen Quittungen derselben Verbindung. `true` übernimmt
 * eine ausschließlich der Fachkarte gehörende Antwort vor dem Haupthörer. */
export function beobachteEreignisse(hoerer) {
  ereignisBeobachter.add(hoerer);
  return () => ereignisBeobachter.delete(hoerer);
}

/** Der Sendeweg der einen Verbindung dieser Seite, für Module, die sich selbst anmelden (`anmeldungen.js`). */
let sendeweg = null;
/** @param {object} befehl
   @returns {boolean} false: nicht hinausgegangen */
export function sendeBefehl(befehl) { return sendeweg ? sendeweg(befehl) : false; }

/** Verbindungszustände, die die Oberfläche anzeigen kann. */
export const Zustand = Object.freeze({
  VERBINDE: 'verbinde',
  VERBUNDEN: 'verbunden',
  GETRENNT: 'getrennt',
});

/** Erste Wartezeit vor einem neuen Versuch, in Millisekunden. */
const WARTE_START = 250;
/** Obergrenze der Wartezeit. Danach wird nicht weiter verlängert. */
const WARTE_MAX = 5000;

/**
 * Nach so vielen erfolglosen Versuchen wird das Engine-Token erneuert.
 *
 * Fuenf Versuche: Ein Engine-Neustart dauert Sekunden, und in der Zeit
 * scheitern ein paar Versuche voellig zu Recht. Wer beim ersten Fehlschlag
 * das Token abfragt, erzeugt bei jedem Engine-Neustart unnötige HTTP-Lesevorgänge.
 */
const VERSUCHE_BIS_TOKEN = 5;

/**
 * Holt das Sitzungstoken, das die Engine in die Seite eingesetzt hat.
 *
 * @returns {string}
 */
export function token() {
  const knoten = document.getElementById('hades-token');
  if (!knoten || !knoten.textContent) return '';
  try {
    const wert = JSON.parse(knoten.textContent);
    return typeof wert === 'string' ? wert : '';
  } catch {
    return '';
  }
}

/**
 * Baut die WebSocket-Adresse aus der Adresse der geladenen Seite.
 * Dadurch passt sie automatisch, egal auf welchem Port die Engine läuft.
 * @param {string|null} fenster die Kennung dieses Fensters (`fenster-kennung.js`)
 * @returns {string}
 */
function adresse(fenster) {
  const schema = location.protocol === 'https:' ? 'wss:' : 'ws:';
  return `${schema}//${location.host}/ws?token=${encodeURIComponent(token())}`
    + (fenster ? `&fenster=${encodeURIComponent(fenster)}` : '');
}

/**
 * Öffnet die Verbindung und hält sie offen.
 *
 * @param {{
 *   beiEreignis: (ereignis: object) => void,
 *   beiZustand: (zustand: string, hinweis?: string) => void,
 * }} rueckrufe
 * @returns {{ sende: (befehl: object) => boolean, schliesse: () => void }}
 */
export function verbinde({ beiEreignis, beiZustand }) {
  /** @type {WebSocket | null} */
  let socket = null;
  // Jede tatsächliche Socketanlage besitzt ihre lokale Epoche.
  let epoche = 0;
  let warte = WARTE_START;
  let aufgeben = false;
  /** Erfolglose Verbindungsversuche in Folge. `open` setzt ihn zurück. */
  let versuche = 0;

  /** @type {number | undefined} */
  let zeitgeber;
  /** Ob gerade eine Erreichbarkeitsprüfung läuft. Höchstens eine zugleich. */
  let pruefungLaeuft = false;
  /** Die Kennung dieses Fensters; jede Verbindung nennt sie, auch die nach einem Abriss. */
  let fenster = null;

  /** Nur das Token erneuern; die Seite mit ihren Entwürfen bleibt erhalten. */
  async function erneuereToken(vonEpoche) {
    if (pruefungLaeuft) return;
    pruefungLaeuft = true;
    try {
      const antwort = await fetch(location.pathname, { cache: 'no-store' });
      if (!antwort.ok) return;
      const html = await antwort.text();
      if (aufgeben || vonEpoche !== epoche || socket?.readyState === WebSocket.OPEN) return;
      const seite = new DOMParser().parseFromString(html, 'text/html');
      const quelle = seite.getElementById('hades-token');
      const ziel = document.getElementById('hades-token');
      const neu = JSON.parse(quelle?.textContent ?? 'null');
      if (!ziel || typeof neu !== 'string' || !neu || neu === token()) return;
      ziel.textContent = JSON.stringify(neu);
      beiZustand(Zustand.VERBINDE, 'Engine wieder erreichbar · Kontext bleibt erhalten', vonEpoche);
    } catch {
      // Nicht erreichbar oder kein Token: weiterverbinden, nichts verwerfen.
    } finally {
      pruefungLaeuft = false;
    }
  }

  function oeffne() {
    if (aufgeben) return;
    const eigeneEpoche = ++epoche;
    beiZustand(Zustand.VERBINDE, '', eigeneEpoche);

    const eigenerSocket = new WebSocket(adresse(fenster));
    socket = eigenerSocket;
    const aktuell = () => !aufgeben && socket === eigenerSocket && epoche === eigeneEpoche;
    // Nur Metadaten dieser Socketepoche; alte Antworten bestätigen nichts Neues.
    const metadaten = new Map();
    let kontextBestellt = false;

    eigenerSocket.addEventListener('open', () => {
      if (!aktuell()) return;
      warte = WARTE_START; // nach Erfolg wieder von vorn
      versuche = 0;
      beiZustand(Zustand.VERBUNDEN, '', eigeneEpoche);
    });

    eigenerSocket.addEventListener('message', (ev) => {
      if (!aktuell()) return;
      let nachricht;
      try {
        nachricht = JSON.parse(ev.data);
      } catch {
        beiEreignis({ type: 'error', code: 'badRequest', message: 'Antwort war kein JSON' }, eigeneEpoche);
        return;
      }
      if (!istEreignis(nachricht)) {
        beiEreignis({ type: 'error', code: 'badRequest', message: 'Unbekannte Nachrichtenform' }, eigeneEpoche);
        return;
      }
      const ereignisse = kontextEreignisse(nachricht, metadaten);
      // Eine ausdrücklich nummerierte Leseanfrage behält ihre äußere Antwort.
      // Der automatische Abgleich mit id 0 braucht keine eigene Quittung.
      if (nachricht.type === 'kontext' && nachricht.id !== 0) {
        ereignisse.push(nachricht);
      }
      for (const ereignis of ereignisse) {
        let behandelt = false;
        for (const hoerer of ereignisBeobachter) behandelt = hoerer(ereignis, eigeneEpoche) === true || behandelt;
        if (!behandelt) beiEreignis(ereignis, eigeneEpoche);
      }
      // Erst nach hello: Die Shell hat dann alte Aufträge verworfen und ihre
      // Sitzung gesetzt. Der Befehl liest nur, Entwürfe und Auswahl bleiben lokal.
      if (nachricht.type === 'hello' && !kontextBestellt && aktuell()) {
        kontextBestellt = true;
        try { eigenerSocket.send(JSON.stringify(kontextLesen(0))); } catch {
          // Ein gleichzeitiger Abriss gehört zum normalen Wiederverbindungsweg.
        }
      }
    });

    eigenerSocket.addEventListener('close', (ev) => {
      if (!aktuell()) return;
      socket = null;
      // 1008 = Policy Violation.
      //
      // `pruefe_herkunft` läuft in `ws.rs` vor `on_upgrade`.
      if (ev.code === 1008) {
        aufgeben = true;
        beiZustand(Zustand.GETRENNT, 'von der Engine abgelehnt (Origin oder Token)', eigeneEpoche);
        return;
      }
      // Nach einem Engine-Neustart steht hier noch das alte Token. Es wird
      // aus einer frisch ausgelieferten Seite gelesen, ohne sie auszuführen.
      versuche += 1;
      if (versuche >= VERSUCHE_BIS_TOKEN) void erneuereToken(eigeneEpoche);

      // 1013 = Try Again Later: Die Engine hat angenommen und gleich wieder geschlossen, weil schon zu viele
      // Fenster und Agenten verbunden sind. Den Grund schickt sie im Close-Frame mit; er steht vor dem
      // Wiederversuch, statt dass nur „getrennt“ dasteht.
      const grund = ev.code === 1013 && ev.reason ? `${ev.reason} · ` : '';
      beiZustand(Zustand.GETRENNT, `${grund}neuer Versuch in ${Math.round(warte / 100) / 10} s`, eigeneEpoche,
        ev.code === 1013 ? ev.reason : '');
      zeitgeber = setTimeout(oeffne, warte);
      warte = Math.min(warte * 2, WARTE_MAX);
    });

    // 'error' liefert keine brauchbaren Angaben; das Aufräumen macht 'close'.
    eigenerSocket.addEventListener('error', () => {});
  }

  // Erst die Kennung, dann die Leitung: Schon das `hello` sagt, ob der Verlauf von vor dem Neuladen noch da ist.
  const kennung = fensterKennung();
  if (kennung) void kennung.then((k) => { fenster = k; oeffne(); });
  else oeffne();

  const verbindung = {
    /**
     * Schickt einen Befehl. Gibt zurück, ob er die Leitung erreicht hat.
     * @param {object} befehl
     * @returns {boolean}
     */
    sende(befehl) {
      if (!socket || socket.readyState !== WebSocket.OPEN) return false;
      try { socket.send(JSON.stringify(befehl)); return true; } catch { return false; }
    },

    get epoche() { return epoche; },

    schliesse() {
      aufgeben = true;
      clearTimeout(zeitgeber);
      socket?.close();
    },
  };
  sendeweg = (befehl) => verbindung.sende(befehl);
  return verbindung;
}
