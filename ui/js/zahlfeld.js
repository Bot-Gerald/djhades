// Eine Zahl an Ort und Stelle tippen: Das Feld liegt dort, wo die Zahl steht, am Drehknopf wie unter dem Fader. Eingabe
// übernimmt, Escape verwirft.

/**
 * Was beim Weggehen aus einer getippten Zahl wird: `{ ok: true, wert }` gilt, `{ ok: false, satz }` verfällt mit Grund, `null`.
 *
 * @param {string} getippt
 * @param {string} stand was im Feld stand, als es aufging
 * @param {{ lies: (text: string) => { ok: boolean, wert?: number, satz: string|null }, text: (wert: number) => string }} regler
 */
export function beimWeggehen(getippt, stand, { lies, text }) {
  if (getippt.trim() === '' || getippt.trim() === stand.trim()) return null;
  const r = lies(getippt);
  return r.ok && r.satz ? { ok: false, satz: `nicht übernommen, die Grenze ist ${text(r.wert)}` } : r;
}

/**
 * @param {HTMLElement} anzeige die Zahl; sie weicht, solange getippt wird
 * @param {{ klasse: string, name: string, stand: string, lies: Function, text: Function, nimm: (wert: number, satz: string|null) => void,
 *   sage: (satz: string) => void, zu?: (fokusZurueck: boolean) => void }} o
 * @returns {{ schliesse: () => void }} schließt, ohne etwas zu übernehmen
 */
export function oeffneZahlfeld(anzeige, o) {
  const doc = anzeige.ownerDocument, feld = doc.createElement('input'), ac = new AbortController(), s = { signal: ac.signal };
  let offen = true;
  Object.assign(feld, { type: 'text', inputMode: 'decimal', className: o.klasse, autocomplete: 'off', spellcheck: false, value: o.stand });
  feld.setAttribute('aria-label', o.name);
  anzeige.hidden = true;
  anzeige.after(feld);

  const schliesse = (fokusZurueck = false) => {
    if (!offen) return;
    offen = false;
    ac.abort();
    feld.remove();
    anzeige.hidden = false;
    o.zu?.(fokusZurueck);
  };
  const weggehen = () => {
    const r = feld.isConnected ? beimWeggehen(feld.value, o.stand, o) : null;
    schliesse();
    if (r?.ok) o.nimm(r.wert, null);
    else if (r) o.sage(r.satz);
  };

  feld.addEventListener('keydown', (e) => {
    // Was im Feld getippt wird, gehört dem Feld: auch die Leertaste in „12 000“.
    e.stopPropagation();
    if (e.key === 'Tab') { weggehen(); return; }
    if (e.key === 'Escape') { e.preventDefault(); schliesse(true); return; }
    if (e.key !== 'Enter') return;
    e.preventDefault();
    const r = o.lies(feld.value);
    if (!r.ok) {
      feld.setAttribute('aria-invalid', 'true');
      o.sage(r.satz);
      return;
    }
    schliesse(true);
    o.nimm(r.wert, r.satz);
  }, s);
  feld.addEventListener('input', () => feld.removeAttribute('aria-invalid'), s);
  doc.addEventListener('pointerdown', (e) => { if (e.target !== feld) weggehen(); }, { capture: true, signal: ac.signal });
  // Verliert nur das Fenster den Fokus, bleibt das Feld offen. Nimmt ihn etwas anderes als die Hand, gilt nichts.
  feld.addEventListener('blur', () => { if (doc.activeElement !== feld) schliesse(); }, s);
  feld.focus({ preventScroll: true });
  feld.select();
  return { schliesse: () => schliesse() };
}
