// Der Reiter „Gerät“ des Docks: links die Front des Geräts der gewählten Spur, rechts ihr Kanalzug. Eine Spur ohne Gerät
// hat eine Front gleicher Bauart; nur ohne sie steht der Kanalzug über die ganze Breite.
import { symbol } from './symbole.js';

const SCHLUESSEL = 'hades-seq-kanalzug';

/**
 * @param {{ kanal: HTMLElement, kanalkopf: HTMLElement, neueSpur?: () => void }} o `kanal` sind die vorhandenen Regler
 *   der Spur (mit Hörern und Engine-Adresse), `kanalkopf` ihre Kopfzeile, `schalter` der Knopf für den Kanalzug,
 *   `einfach(platz, studio, beiArt)` baut die Front der Spuren ohne Gerät (`ruesteEinfachFront`).
 */
export function geraetReiter({ kanal, kanalkopf, schalter = null, einfach = null }) {
  return {
    id: 'geraet', name: 'Gerät', symbol: 'geraet', reihe: 10, sofort: true,
    bauen(ziel, studio) {
      const neu = (tag, klasse) => { const e = document.createElement(tag); e.className = klasse; return e; };
      const reihe = neu('div', 'dock-geraet');
      const front = neu('div', 'dock-geraet-front');
      const frei = neu('div', 'dock-geraet-frei'); frei.hidden = true;
      const freiSatz = neu('p', 'dock-geraet-freisatz');
      const holen = neu('button', 'knopf dock-geraet-holen'); holen.type = 'button';
      if (typeof document.createElementNS === 'function') holen.append(symbol('dockleiste', 16));
      holen.append(Object.assign(document.createElement('span'), { textContent: 'Ins Dock holen' }));
      frei.append(freiSatz, holen);
      const zug = neu('aside', 'dock-kanalzug'); zug.setAttribute('aria-label', 'Kanalzug der gewählten Spur');
      zug.append(kanalkopf, kanal);
      reihe.append(front, frei, zug);
      ziel.append(reihe);
      const ohneGeraet = einfach?.(front, studio, () => zeige()) ?? null;
      let nr = null, sicht = false, freiId = null, zugAuf = false;
      try { zugAuf = globalThis.localStorage?.getItem(SCHLUESSEL) === 'auf'; } catch { /* Vorgabe: zu */ }
      function stelleZug() {
        ziel.dataset.kanalzug = zugAuf ? 'auf' : 'zu';
        if (!schalter) return;
        schalter.setAttribute('aria-pressed', String(zugAuf));
        schalter.hidden = !sicht || ziel.dataset.geraetspur !== 'true';
      }
      schalter?.addEventListener('click', () => {
        zugAuf = !zugAuf;
        try { globalThis.localStorage?.setItem(SCHLUESSEL, zugAuf ? 'auf' : 'zu'); } catch {  }
        stelleZug();
      });
      function zeige() {
        if (!sicht || nr === null) return;
        const g = studio.geraetDerSpur(nr), ebene = studio.ebene();
        const eigene = !g && (ohneGeraet?.zeige(nr) ?? false);
        if (g) ohneGeraet?.verberge();
        const art = g || eigene ? 'true' : 'false';
        if (ziel.dataset.geraetspur !== art) ziel.dataset.geraetspur = art;
        stelleZug();
        const lage = ebene?.dockZeige?.(g?.t.geraet.id ?? null, g?.t.rolle ?? null) ?? null;
        front.hidden = lage !== 'dock' && !eigene; frei.hidden = lage !== 'frei';
        freiId = lage === 'frei' ? g.t.geraet.id : null;
        if (freiId) freiSatz.textContent = `${g.name} steht als Fenster`;
      }
      holen.addEventListener('click', () => { if (freiId) studio.ebene()?.dockHole?.(freiId); });
      return {
        front,
        // Erst der richtige Rahmen, dann wacht er auf: So holt nur nach, was man auch sieht.
        sichtbar(ja, stimme) {
          sicht = ja; if (ja && Number.isInteger(stimme)) nr = stimme;
          ohneGeraet?.wach(ja); if (ja) zeige(); else stelleZug();
          studio.ebene?.()?.dockSichtbar?.(ja);
          return nr;
        },
        auswahl(neueNr) { nr = neueNr; zeige(); },
        weg() { ohneGeraet?.weg(); ziel.replaceChildren(); },
      };
    },
  };
}
