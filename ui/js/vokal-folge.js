/**
 * Die sechzehn Vokale von „Sprechen“ als Felder am Fuß des Glases, im Dock des Studios und im Effektfenster von Deck und
 * Schnitt derselbe Baustein. Ein Klick nimmt den nächsten Vokal, mit Umschalt den vorigen; wer weiterzieht, malt ihn. Auf
 * den Tasten schreiben a, e, i, o und u und rücken vor, die Pfeile wandern und wechseln.
 */
import { VOKALE } from './spureffekt-rechnen.js';
import { wuerfleFolge } from './spureffekte.js';

const FOLGE = 16, klemme = (w, a, b) => Math.max(a, Math.min(b, w));
/** Das Feld zu einer Stelle in der Folge (2,5: mitten im dritten Schritt). */
export const folgeFeld = stelle => ((Math.floor(stelle) % FOLGE) + FOLGE) % FOLGE;

/**
 * @param {{wort: string, zeige: (folge: string) => void, behalte: (folge: string, danach: (steht?: string) => void) => void, schwebe: (feld: number|null) => void}} o
 *   `zeige` stellt das Bild darüber, bei jeder Änderung. `behalte` schreibt ins Projekt: einmal je Zug oder Wurf und einmal
 *   nach dem letzten Anschlag; danach ruft es `danach` mit der Folge, die dort steht. `schwebe` nennt das Feld unter dem Zeiger.
 */
export function baueVokalFolge({wort, zeige, behalte, schwebe}) {
  const el = document.createElement('div'), felder = Array.from({length: FOLGE}, () => Object.assign(document.createElement('button'), {type: 'button', tabIndex: -1}));
  el.className = 'vokal-folge'; el.setAttribute('role', 'group'); el.setAttribute('aria-label', `${wort}, einer je Schritt`);
  el.title = 'Klick nimmt den nächsten Vokal, Umschalt den vorigen; ziehen malt. Tasten: a e i o u, Pfeile'; el.append(...felder); felder[0].tabIndex = 0;
  // `neu` gilt, bis es im Projekt steht.
  let aussen = '', neu = null, z = null, uhrzeit = 0, schwebt = null, brennt = -1;
  const stand = () => neu ?? aussen, vokal = (v, d) => VOKALE[(VOKALE.indexOf(v) + d + VOKALE.length) % VOKALE.length];
  const male = () => { const folge = stand(); felder.forEach((f, i) => { const v = (folge[i] ?? '').toUpperCase(); if (f.textContent !== v) { f.textContent = v; f.setAttribute('aria-label', `Schritt ${i + 1}: ${v}`); } }); };
  const nimm = folge => { neu = folge; male(); zeige(folge); };
  const setze = (a, b, v) => nimm([...stand()].map((alt, i) => (i >= Math.min(a, b) && i <= Math.max(a, b) ? v : alt)).join(''));
  const schreibe = () => { clearTimeout(uhrzeit); uhrzeit = 0; const folge = neu; if (folge !== null) behalte(folge, (steht = aussen) => { if (neu === folge && !z && !uhrzeit) neu = null; aussen = steht; male(); }); };
  const geh = i => { const n = (i + FOLGE) % FOLGE; felder.forEach((f, k) => { f.tabIndex = k === n ? 0 : -1; }); felder[n].focus({preventScroll: true}); };
  const feldBei = e => { const r = el.getBoundingClientRect(); return klemme(Math.floor((e.clientX - r.left) / r.width * FOLGE), 0, FOLGE - 1); };
  const schweb = i => { if (schwebt !== i) { schwebt = i; schwebe(i); } };
  const schluss = gut => { if (!z) return; const {vor} = z; z = null; if (gut) schreibe(); else { neu = null; aussen = vor; male(); zeige(vor); } };

  el.addEventListener('pointerdown', e => {
    if (e.button !== 0) return; e.preventDefault(); e.stopPropagation(); el.setPointerCapture(e.pointerId);
    // Das Getippte ist eine eigene Tat: Es steht im Projekt, ehe der Zug beginnt, und dessen Abbruch nimmt nur den Zug zurück.
    if (uhrzeit) schreibe();
    const i = feldBei(e), vor = stand(); z = {i, vor, v: vokal(vor[i], e.shiftKey ? -1 : 1)}; geh(i); setze(i, i, z.v);
  });
  el.addEventListener('pointermove', e => { const i = feldBei(e); schweb(i); if (z && i !== z.i) { setze(z.i, i, z.v); z.i = i; } });
  el.addEventListener('pointerup', () => schluss(true)); el.addEventListener('pointercancel', () => schluss(false));
  el.addEventListener('pointerleave', () => schweb(null));
  // Leertaste, Eingabe und Vorleser schicken einen Klick ohne Zeiger.
  el.addEventListener('click', e => { const i = felder.indexOf(e.target); if (e.detail === 0 && i >= 0) { setze(i, i, vokal(stand()[i], e.shiftKey ? -1 : 1)); schreibe(); } });
  el.addEventListener('keydown', e => {
    const i = felder.indexOf(e.target), v = e.key.toLowerCase(), weiter = {ArrowLeft: i - 1, ArrowRight: i + 1, Home: 0, End: FOLGE - 1}[e.key], wechsel = {ArrowUp: 1, ArrowDown: -1}[e.key];
    if (i < 0 || e.ctrlKey || e.metaKey || e.altKey) return;
    if (e.key === 'Escape' && z) schluss(false);
    else if (v.length === 1 && VOKALE.includes(v)) { setze(i, i, v); geh(i + 1); }
    else if (weiter !== undefined) geh(weiter);
    else if (wechsel) setze(i, i, vokal(stand()[i], wechsel));
    else return;
    e.preventDefault(); e.stopPropagation(); if (neu !== null && !z) { clearTimeout(uhrzeit); uhrzeit = setTimeout(schreibe, 500); }
  });
  el.addEventListener('focusin', e => schweb(felder.indexOf(e.target)));
  el.addEventListener('focusout', e => { if (el.contains(e.relatedTarget)) return; schweb(null); if (uhrzeit) schreibe(); });

  return {
    el,
    /** Gibt die Folge zurück, die gilt: Eine eigene, die noch unterwegs ist, bleibt. */
    setze(folge) { aussen = folge; male(); return stand(); },
    wuerfle() { nimm(wuerfleFolge(stand())); schreibe(); },
    /** Das klingende Feld in Bernstein, `null` im Stand. */
    brenne(stelle) { const i = stelle === null ? -1 : folgeFeld(stelle); if (i === brennt) return; felder[brennt]?.removeAttribute('data-jetzt'); felder[i]?.setAttribute('data-jetzt', ''); brennt = i; },
  };
}
