// Der Schnitt als Ort: was diese Seite anders macht, wenn sie als dritter Reiter im Hauptfenster liegt, und der Weg in ein eigenes
// Fenster und zurück. Gegenstück: `orte.js`; dort steht, wie beide Seiten miteinander sprechen.
import { istArbeitsbereichTaste } from './arbeitsbereich.js';
import { ortRuhe } from './ort-ruhe.js';
import { ortDerTaste, SCHNITT_FENSTER, SCHNITT_SCHLOSS, zifferFrei } from './ort-regeln.js';
import { symbol } from './symbole.js';

const nimm = (fn) => { try { return fn() ?? null; } catch { return null; } };
/** Das Element des Rahmens im Hauptfenster; `null`, wenn der Schnitt ein eigenes Fenster hat. */
const rahmen = typeof window === 'undefined' ? null : nimm(() => window.frameElement);
/** Das Hauptfenster eines Schnitts im eigenen Fenster. */
const hauptfenster = () => nimm(() => (window.opener && !window.opener.closed && window.opener.location.origin === location.origin ? window.opener : null));

/** Bittet das Hauptfenster um etwas. `false`: Es gibt keines. */
export function bitteHauptfenster(wunsch) {
  if (rahmen) { rahmen.dispatchEvent(new CustomEvent('hadesort', { detail: wunsch })); return true; }
  const haupt = hauptfenster();
  if (!haupt) return false;
  haupt.postMessage({ type: 'hadesort', ...wunsch }, location.origin);
  haupt.focus();
  return true;
}

/** @param {{einstellung: (wahl: {ziel: string, suche: string}) => void}} haken was ein Auftrag aus dem Hauptfenster auslöst */
export function ruesteSchnittOrt({ einstellung }) {
  if (rahmen) {
    const stelle = () => {
      ortRuhe?.setze(rahmen.hasAttribute('data-ruht'));
      if (rahmen.dataset.breite) document.documentElement.style.setProperty('--ort-breite', `${rahmen.dataset.breite}px`);
    };
    new MutationObserver(stelle).observe(rahmen, { attributes: true, attributeFilter: ['data-ruht', 'data-breite'] });
    stelle();
  } else if (window.name === SCHNITT_FENSTER) {
    // Solange dieses Fenster offen ist, hält es sein Schloss: Daran sieht das Hauptfenster, wo der Schnitt steht.
    void navigator.locks?.request(SCHNITT_SCHLOSS, () => new Promise(() => {}))?.catch(() => {});
  }

  window.addEventListener('hadesschnitt', (e) => {
    const auftrag = e.detail ?? {};
    if (auftrag.schliesse) window.close();
    if (auftrag.einstellung) einstellung(auftrag.einstellung);
    if (auftrag.einstieg) {
      const tafel = document.getElementById('schnitt-einstieg');
      if (tafel) { tafel.open = true; tafel.querySelector('summary')?.focus(); }
    }
  });

  // ── Die Tasten der Orte ──
  // Im Reiter gelten sie auch von hier. In der Fangphase am Fenster: Sonst nähme die Fläche die Ziffer als Werkzeug.
  if (rahmen) {
    const ziffer = zifferFrei(window);
    window.addEventListener('keydown', (e) => {
      const ort = (ziffer ? ortDerTaste(e) : null) ?? (istArbeitsbereichTaste(e) ? 'studio' : null);
      if (!ort || document.querySelector('dialog:modal')) return;
      e.preventDefault(); e.stopImmediatePropagation();
      if (ort !== 'schnitt') bitteHauptfenster({ ort });
    }, true);
  }

  // ── Heraus und wieder hinein ──
  const knopf = document.getElementById('schnitt-fenster-knopf');
  if (knopf && (rahmen || hauptfenster())) {
    const satz = rahmen ? 'In eigenem Fenster' : 'Zurück in den Reiter';
    knopf.dataset.sym = rahmen ? 'herausloesen' : 'dockleiste';
    knopf.replaceChildren(symbol(knopf.dataset.sym, 16));
    knopf.title = satz;
    knopf.setAttribute('aria-label', rahmen ? 'Schnitt in eigenem Fenster zeigen' : 'Schnitt zurück in den Reiter des Hauptfensters');
    knopf.hidden = false;
    knopf.addEventListener('click', () => { bitteHauptfenster(rahmen ? { loesen: true } : { andocken: true }); });
  }

  // Erst jetzt nimmt die Seite Aufträge an.
  if (rahmen) rahmen.dispatchEvent(new CustomEvent('hadesort', { detail: { bereit: true } }));
}
