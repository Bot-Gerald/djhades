// Das Menü am Regler: Ein Rechtsklick auf einen Regler (oder die Menütaste) legt neben ihn, was man außer dem Drehen an ihm tun will:
// eine Zahl tippen, zurück auf die Vorgabe, seine Fahrt im Muster. Die Zahl ist schon markiert: Rechtsklick, tippen, Eingabe.
import { knopfGriff } from './drehregler.js';
import { formatiere } from './geraet-katalog.js';
import { baueBewegen } from './regler-bewegen-feld.js';
import { farbWerte } from './rolle-zeichner.js';
import { symbol } from './symbole.js';
import { beimWeggehen } from './zahlfeld.js';

/** Ab so vielen Bildpunkten zeigt ein Druck mit der rechten Taste die Bewegung, und erst ab so vielen schreibt er sie. */
export const ZUG_AB = 5;
const ZUG_GILT = 8;
/** So viel bleibt unter der Karte frei: Dort wächst eine Zeile, wenn „In alle Muster“ etwas ersetzt. */
const ZEILE = 19;

const el = (tag, klasse, text = '') => Object.assign(document.createElement(tag), { className: klasse, textContent: text });

/** Der Regler unter dem Zeiger: eine Fläche mit Griff und ihre Zahl, oder der Drehknopf mit Ring, Name und Zahl; sonst null.
 * In einem Textfeld gehört die Taste dem Feld. */
export function reglerUnter(ziel, griff = knopfGriff) {
  if (ziel?.matches?.('input[type="text"]')) return null;
  const flaeche = ziel?.closest?.('[role="slider"], output');
  if (flaeche && griff(flaeche)) return flaeche;
  for (let e = ziel, n = 0; e?.querySelector && n < 4; e = e.parentElement, n++) {
    const huelle = e.matches('.dreh-geraet') ? e : e.querySelector(':scope > .dreh-geraet');
    const regler = huelle?.querySelector('input[type="range"]');
    if (regler) return griff(regler) ? regler : null;
  }
  return null;
}

/** Die Farben des Glases: die Linie in der Farbe seines Geräts oder der Effekte, unter der Hand heller. */
function glasFarben(stil) {
  const lies = (...namen) => farbWerte(namen.map((n) => stil.getPropertyValue(n).trim()).find(Boolean) ?? '');
  const licht = lies('--gi-licht', '--mx-linie', '--geraet-farbe-display', '--display-signal') ?? [216, 210, 195];
  return { licht, hell: licht.map((w) => Math.round(w + (255 - w) * 0.62)), glas: lies('--display') ?? [20, 20, 18] };
}

/**
 * @param {{ fahrt?: { stand: (ziel: string) => string|null, schalte: Function, oeffne: Function }|null, bewegen?: ((ziel: string, stimmen?: string[]) => object|null)|null,
 *   weiter?: ((e: KeyboardEvent) => boolean)|null }} o `fahrt` wie `fahrtRegler` (seq-fahrtbahn.js), mit dem Weg in den Reiter; `bewegen` aus
 *   `fahrt-aufnahme.js`; ohne sie bleiben Zahl und Vorgabe. `weiter` gibt eine Taste ans Studio und sagt, ob es sie nahm.
 * @returns {{ zu: () => void }}
 */
export function ruesteReglerMenue({ fahrt = null, bewegen = null, weiter = null } = {}) {
  let offen = null;
  const zielVon = (regler) => regler.closest('[data-fahrt-ziel]')?.dataset.fahrtZiel ?? null;
  /** Der Griff an der Bewegung dieses Reglers; `null`: Er kann nicht fahren. */
  const griffVon = (regler) => { const d = regler.closest('[data-fahrt-ziel]')?.dataset; return d ? bewegen?.(d.fahrtZiel, d.fahrtStimmen?.split('|')) ?? null : null; };

  function zu(fokus = false) {
    if (!offen) return;
    const o = offen;
    offen = null;
    o.ac.abort();
    o.bewegt?.weg();
    o.karte.remove();
    if (fokus && o.regler.isConnected) o.regler.focus({ preventScroll: true });
  }

  function tat(karte, bild, wort, tun, wert = '') {
    const k = el('button', 'rm-tat');
    k.type = 'button';
    k.append(symbol(bild, 14), el('span', '', wort));
    if (wert) k.append(el('span', 'rm-wert', wert));
    k.addEventListener('click', tun);
    karte.append(k);
    return k;
  }

  /** `amKnopf`: Die Karte kommt neben den Knopf, das Glas auf seine Höhe, und die Hand ist schon am Ziehen. */
  function zeige(regler, x, y, amKnopf = false) {
    zu();
    const g = knopfGriff(regler), p = g.parameter, karte = el('div', 'regler-menue'), ac = new AbortController(), s = { signal: ac.signal };
    offen = { regler, karte, ac, bewegt: null, zurZahl() { feld.focus({ preventScroll: true }); feld.select(); } };
    karte.setAttribute('role', 'dialog');
    karte.setAttribute('aria-label', regler.getAttribute('aria-label') ?? p.name);
    karte.popover = 'manual';
    const stil = getComputedStyle(regler), farbe = ['--fuell', '--zug-farbe', '--seq-step-farbe'].map((n) => stil.getPropertyValue(n).trim()).find(Boolean);
    if (farbe) karte.style.setProperty('--rm-farbe', farbe);

    // Fährt er gerade, zeigt der Knopf die Fahrt. Die Zahl hier ist der gespeicherte Wert: Um ihn schwingt er, und auf ihm steht er danach.
    const griff = griffVon(regler), ruhe = griff && regler.closest('.dreh[data-fahrt-zeigt="true"]') ? griff.stand().ruhe : null;
    const zahl = el('label', 'rm-zahl'), feld = el('input', ''), satz = el('p', 'rm-satz');
    Object.assign(feld, { type: 'text', inputMode: 'decimal', autocomplete: 'off', spellcheck: false, value: ruhe === null ? g.zahl() : formatiere(p, ruhe) });
    satz.setAttribute('role', 'alert');
    satz.hidden = true;
    zahl.append(el('span', '', p.name), feld);
    karte.append(zahl, satz);
    feld.addEventListener('input', () => { feld.removeAttribute('aria-invalid'); satz.hidden = true; }, s);

    const vorgabe = g.vorgabe(), steht = (ruhe ?? g.wert()) === vorgabe;
    const zurueck = tat(karte, 'zurueck', 'Auf Vorgabe', () => { if (steht) return; zu(true); g.zurVorgabe(); }, g.text(vorgabe));
    zurueck.disabled = steht;

    const ziel = zielVon(regler), reihe = el('div', 'rm-reihe');
    let steht0 = null;
    // Eine Bewegung im Takt macht aus „Fahrt anlegen“ eine Fahrt, während die Karte offen ist.
    const fahrtReihe = () => {
      const faehrt = ziel && !regler.closest('[data-knopf^="gruppe/"]') ? fahrt?.stand(ziel) ?? null : null;
      if (faehrt === steht0) return;
      steht0 = faehrt;
      reihe.replaceChildren();
      tat(reihe, 'kurve', faehrt === 'keine' ? 'Fahrt anlegen' : 'Zur Fahrt', () => { zu(); fahrt.oeffne(ziel, { parameter: p, wert: g.wert() }); });
      if (faehrt === 'keine') return;
      const lampe = el('button', 'rm-lampe'), an = faehrt === 'an';
      lampe.type = 'button';
      lampe.setAttribute('aria-pressed', String(an));
      lampe.title = an ? 'Fahrt ausschalten' : 'Fahrt einschalten';
      lampe.setAttribute('aria-label', lampe.title);
      lampe.addEventListener('click', () => { zu(true); void fahrt.schalte(ziel, p.name); });
      reihe.append(lampe);
    };
    fahrtReihe();
    if (steht0) karte.append(reihe);
    if (griff) {
      karte.dataset.bewegen = 'true';
      offen.bewegt = baueBewegen(karte, griff, { farben: glasFarben(stil), dreh: regler.closest('.dreh'), geaendert: () => { if (steht0) fahrtReihe(); } });
    }
    const { bewegt } = offen;

    karte.addEventListener('keydown', (e) => {
      // Solange die Karte offen ist, gehört ihr jede Taste: „B“ täte im Studio etwas anderes. Musik an und aus am Glas und Zurück gehen durch.
      e.stopPropagation();
      if (e.key === 'Escape') { e.preventDefault(); if (!bewegt?.verwirf()) zu(true); return; }
      if (weiter && e.target !== feld && (e.key === ' ' ? e.target === bewegt?.glas : e.ctrlKey && /^[zy]$/i.test(e.key))) { if (weiter(e)) e.preventDefault(); return; }
      if (e.key === 'Enter' && e.target === feld) {
        e.preventDefault();
        const r = g.tippe(feld.value);
        if (r.ok) { zu(true); return; }
        feld.setAttribute('aria-invalid', 'true');
        satz.textContent = r.satz;
        satz.hidden = false;
        return;
      }
      if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
      e.preventDefault();
      const halte = [feld, ...karte.querySelectorAll('button:not(:disabled)')], i = Math.max(0, halte.indexOf(document.activeElement));
      halte[(i + (e.key === 'ArrowDown' ? 1 : -1) + halte.length) % halte.length].focus();
    }, s);
    karte.addEventListener('contextmenu', (e) => { if (e.target !== feld) e.preventDefault(); }, s);
    // Daneben meldet sich nichts, solange sie offen ist: Der Hinweis zum Knopf, über dem die Hand losließ, stünde halb unter ihr.
    document.addEventListener('pointerover', (e) => { if (!karte.contains(e.target)) e.stopPropagation(); }, { capture: true, signal: ac.signal });
    // Daneben geklickt oder weitergerollt: Eine getippte Zahl gilt wie im Feld am Knopf (`zahlfeld.js`).
    const stand = feld.value;
    const daneben = (e) => {
      if (karte.contains(e.target) || bewegt?.zieht()) return;
      const getippt = feld.value, r = regler.isConnected ? beimWeggehen(getippt, stand, g) : null;
      zu();
      if (r?.ok) g.tippe(getippt); else if (r) g.sage(r.satz);
    };
    document.addEventListener('pointerdown', daneben, { capture: true, signal: ac.signal });
    document.addEventListener('wheel', (e) => { if (!bewegt?.rad(e)) daneben(e); }, { capture: true, passive: false, signal: ac.signal });
    for (const n of ['blur', 'resize', 'pagehide']) window.addEventListener(n, () => zu(), s);

    // Neben den Zeiger, ganz im Fenster; als Popover über jedem Gerätefenster.
    document.body.append(karte);
    karte.showPopover?.();
    const b = karte.getBoundingClientRect();
    const tief = innerHeight - 4 - b.height - (bewegt ? ZEILE : 0);
    let links = Math.min(x + 4, innerWidth - b.width - 4), oben = y + 4 > tief ? Math.min(tief, y - 4 - b.height) : y + 4;
    if (amKnopf) {
      const k = (regler.closest('.dreh') ?? regler).getBoundingClientRect(), q = bewegt.glas.getBoundingClientRect();
      links = k.right + 14 + b.width <= innerWidth - 4 ? k.right + 14 : k.left - 14 - b.width;
      oben = Math.min(tief, k.top + k.height / 2 - (q.top - b.top + q.height / 2));
    }
    karte.style.left = `${Math.round(Math.max(4, links))}px`;
    karte.style.top = `${Math.round(Math.max(4, oben))}px`;
    bewegt?.zeigen();
    if (amKnopf) bewegt.glas.focus({ preventScroll: true }); else offen.zurZahl();
  }

  const darf = (regler) => !!regler && !regler.disabled && !regler.parentElement.dataset.handelt && !regler.dataset.zieht;
  document.addEventListener('contextmenu', (e) => {
    const regler = reglerUnter(e.target);
    if (!regler || regler.disabled || e.defaultPrevented) return;
    e.preventDefault();
    if (darf(regler)) zeige(regler, e.clientX, e.clientY);
  });

  // Rechts gezogen. Windows schickt sein `contextmenu` erst nach dem Loslassen; nach einem Zug gehört es niemandem mehr.
  let hand = null, schluckt = 0;
  document.addEventListener('pointerdown', (e) => {
    if (e.button !== 2 || hand || e.defaultPrevented) return;
    const regler = reglerUnter(e.target);
    if (darf(regler) && zielVon(regler)) hand = { id: e.pointerId, regler, y: e.clientY, ab: e.clientY, weit: 0, feld: null };
  });
  document.addEventListener('pointermove', (e) => {
    if (!hand || e.pointerId !== hand.id) return;
    if (!(e.buttons & 2)) { lasse(); return; }
    hand.weit = Math.max(hand.weit, Math.abs(e.clientY - hand.ab));
    if (!hand.feld) {
      if (hand.weit < ZUG_AB) return;
      if (!darf(hand.regler) || !griffVon(hand.regler)) { hand = null; return; }
      zeige(hand.regler, e.clientX, e.clientY, true);
      hand.feld = offen.bewegt;
      hand.regler.setPointerCapture?.(e.pointerId);
      hand.feld.greife();
    }
    hand.feld.ziehe(hand.y - e.clientY, e.shiftKey);
    hand.y = e.clientY;
  });
  function lasse(verworfen = false) {
    const h = hand;
    hand = null;
    if (!h?.feld) return;
    schluckt = performance.now() + 500;
    if (verworfen) h.feld.verwirf(); else if (!h.feld.lasse(h.weit < ZUG_GILT)) offen?.zurZahl();
  }
  document.addEventListener('pointerup', (e) => { if (hand && e.pointerId === hand.id) lasse(); });
  document.addEventListener('pointercancel', (e) => { if (hand && e.pointerId === hand.id) lasse(true); });
  window.addEventListener('contextmenu', (e) => {
    if (performance.now() > schluckt) return;
    schluckt = 0;
    e.preventDefault(); e.stopImmediatePropagation();
  }, true);
  return { zu: () => zu() };
}
