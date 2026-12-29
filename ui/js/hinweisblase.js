// Die Oberfläche zeigt Symbole; was eines tut, steht als `title` daran. Der Zettel des Systems kommt spät, klein und an
// der falschen Stelle.

import { tasten as wieHier } from './tasten-system.js';

const WARTE_MS = 420;
/** So lange nach einem Hinweis gilt der nächste als Weitergehen und kommt sofort. */
const WARM_MS = 500;
const ABSTAND = 8;
const RAND = 8;

const TASTENWORT = /^(?:Strg|Umschalt|Alt|Entf|Esc|Escape|Eingabe|Enter|Leertaste|Tab|Pos1|Ende|Bild|Pfeil\S*|Rad|F\d{1,2}|[A-Z0-9?+\-.,←→↑↓⌘⌫⌥⇧]|Klick|Doppelklick|Rechtsklick|Ziehen)$/;

/**
 * Zerlegt einen `title` in Überschrift, Satz und Tasten: „Einstellungen (Strg + Komma)“ → Kopf und zwei Tastenkappen;
 * „Key-Lock: Tempo ändern, Tonhöhe halten“ → Kopf und Satz. Rein, ohne DOM.
 *
 * @param {string} text
 * @returns {{ kopf: string, satz: string, tasten: string[] }}
 */
export function zerlegeHinweis(text) {
  let rest = String(text || '').replace(/[ \t]+/g, ' ').trim();
  let tasten = [];
  rest = rest.replace(/\s*\(([^()]{1,40})\)/g, (ganz, innen) => {
    if (tasten.length) return ganz;
    const teile = innen.replace(/^Tasten?\s+/i, '').split(/\s*\+\s*/).map((t) => t.trim()).filter(Boolean);
    const passt = teile.length && teile.every((t) => TASTENWORT.test(t) || t === 'Komma' || t === 'Punkt');
    if (!passt) return ganz;
    tasten = teile.map((t) => (t === 'Komma' ? ',' : t === 'Punkt' ? '.' : t));
    return '';
  }).trim();
  const m = /^([^\n]{2,44}?)(?:: | — | – |\n|\. )(.+)$/s.exec(rest);
  if (!m) return { kopf: rest, satz: '', tasten };
  return { kopf: m[1].trim(), satz: m[2].trim(), tasten };
}

/** Wiederholt der Hinweis nur das Wort, das schon auf dem Element steht (kein Satz, keine Taste), bleibt er weg. Rein, ohne DOM. */
export function sagtNichtsNeues(text, sichtbar) {
  const h = zerlegeHinweis(text), wort = (s) => String(s ?? '').replace(/\s+/g, ' ').trim().toLocaleLowerCase('de');
  return !h.satz && !h.tasten.length && wort(h.kopf) === wort(sichtbar);
}

/** Lage: unter dem Element, mittig; passt es dort nicht, darüber. Immer im Fenster. Rein, ohne DOM. */
export function hinweisLage(ziel, blase, fenster) {
  const klemme = (v, min, max) => Math.min(Math.max(v, min), Math.max(min, max));
  const x = klemme((ziel.links + ziel.rechts) / 2 - blase.breite / 2, RAND, fenster.breite - RAND - blase.breite);
  let y = ziel.unten + ABSTAND, seite = 'unten';
  if (y + blase.hoehe > fenster.hoehe - RAND) {
    const oben = ziel.oben - ABSTAND - blase.hoehe;
    if (oben >= RAND) { y = oben; seite = 'oben'; } else y = Math.max(RAND, fenster.hoehe - RAND - blase.hoehe);
  }
  return { x: Math.round(x), y: Math.round(y), seite };
}

/** Rüstet ein Dokument aus. Mehrfach gerufen geschieht nichts. */
export function ruesteHinweise(doc = document) {
  if (doc.documentElement.dataset.hinweisblase) return;
  doc.documentElement.dataset.hinweisblase = 'ja';
  const win = doc.defaultView;
  let blase = null, ziel = null, geborgt = null, uhr = 0, zuletzt = 0, wache = null;

  const baue = () => {
    blase = doc.createElement('div');
    blase.className = 'hinweisblase';
    blase.setAttribute('aria-hidden', 'true');
    doc.body.append(blase);
  };
  const fuelle = (text) => {
    const h = zerlegeHinweis(wieHier(text));
    blase.replaceChildren();
    const kopf = doc.createElement('div');
    kopf.className = 'hinweisblase-kopf';
    const wort = doc.createElement('span');
    wort.textContent = h.kopf;
    kopf.append(wort);
    if (h.tasten.length) {
      const reihe = doc.createElement('span');
      reihe.className = 'hinweisblase-tasten';
      for (const t of h.tasten) {
        const k = doc.createElement('kbd');
        k.textContent = t;
        reihe.append(k);
      }
      kopf.append(reihe);
    }
    blase.append(kopf);
    if (h.satz) {
      const satz = doc.createElement('div');
      satz.className = 'hinweisblase-satz';
      satz.textContent = h.satz;
      blase.append(satz);
    }
  };
  /** Ein Wort nur für Vorleser liegt in einem Kasten von einem Pixel und zählt nicht. */
  const sichtbaresWort = () => {
    const gang = doc.createTreeWalker(ziel, 4), worte = [];
    while (gang.nextNode()) if (gang.currentNode.parentElement.offsetWidth > 4) worte.push(gang.currentNode.data);
    return worte.join(' ');
  };
  const lege = () => {
    const r = ziel.getBoundingClientRect();
    const b = blase.getBoundingClientRect();
    const l = hinweisLage({ links: r.left, rechts: r.right, oben: r.top, unten: r.bottom },
      { breite: b.width, hoehe: b.height }, { breite: win.innerWidth, hoehe: win.innerHeight });
    blase.style.transform = `translate3d(${l.x}px, ${l.y}px, 0)`;
    blase.dataset.seite = l.seite;
  };
  /** Nimmt den `title` und merkt ihn. */
  const borge = () => {
    const titel = ziel.getAttribute('title');
    if (!titel) return false;
    if (!geborgt) geborgt = { el: ziel, titel, name: false };
    geborgt.titel = titel;
    ziel.removeAttribute('title');
    if (!geborgt.name && !ziel.hasAttribute('aria-label') && !ziel.hasAttribute('aria-labelledby') && !ziel.textContent.trim()) {
      ziel.setAttribute('aria-label', titel);
      geborgt.name = true;
    }
    return true;
  };
  const gibZurueck = () => {
    if (!geborgt) return;
    const g = geborgt;
    geborgt = null;
    if (!g.el.hasAttribute('title')) g.el.setAttribute('title', g.titel);
    if (g.name && g.el.getAttribute('aria-label') === g.titel) g.el.removeAttribute('aria-label');
  };
  const zu = () => {
    win.clearTimeout(uhr);
    uhr = 0;
    wache?.disconnect();
    wache = null;
    if (blase?.dataset.an) { delete blase.dataset.an; zuletzt = win.performance.now(); }
    gibZurueck();
    ziel = null;
  };
  const auf = () => {
    uhr = 0;
    if (!ziel?.isConnected || !borge() || sagtNichtsNeues(geborgt.titel, sichtbaresWort())) return;
    if (!blase) baue();
    // Was über allem liegt (eine Karte als `popover`, ein Dialog, der ganze Schirm), verdeckte die Hinweise zu seinen eigenen Tasten: Dann
    // hängen sie darin.
    const wirt = ziel.closest(':popover-open, :fullscreen, dialog:modal') ?? doc.body;
    if (blase.parentNode !== wirt) wirt.append(blase);
    fuelle(geborgt.titel);
    lege();
    blase.dataset.an = 'ja';
    // Ändert das Programm den Text, während er steht (Zustand gewechselt), zieht der Hinweis nach.
    wache = new win.MutationObserver(() => {
      if (!ziel?.isConnected) { zu(); return; }
      const alt = geborgt?.titel;
      if (!borge() || geborgt.titel === alt) return;
      // Ist der neue Text das Wort, das schon auf dem Knopf steht (der Export ist fertig), geht der Hinweis weg.
      if (sagtNichtsNeues(geborgt.titel, sichtbaresWort())) { delete blase.dataset.an; return; }
      fuelle(geborgt.titel); lege(); blase.dataset.an = 'ja';
    });
    wache.observe(ziel, { attributes: true, attributeFilter: ['title'] });
  };
  const nimm = (el, warte) => {
    if (el === ziel) return;
    zu();
    if (!el) return;
    ziel = el;
    const warm = win.performance.now() - zuletzt < WARM_MS;
    uhr = win.setTimeout(auf, warm ? 40 : warte);
  };

  doc.addEventListener('pointerover', (e) => {
    if (e.pointerType === 'touch' || e.buttons) return;
    const el = e.target instanceof win.Element ? e.target.closest('[title]') : null;
    // Innerhalb des gezeigten Elements ist sein `title` gerade geborgt: Dann bleibt es dabei.
    if (ziel && e.target instanceof win.Node && ziel.contains(e.target) && (!el || el === ziel || el.contains(ziel))) return;
    nimm(el && el.getAttribute('title') ? el : null, WARTE_MS);
  }, { passive: true });
  doc.addEventListener('pointerout', (e) => { if (!e.relatedTarget) zu(); }, { passive: true });
  let gedrueckt = -Infinity;
  doc.addEventListener('pointerdown', () => { gedrueckt = performance.now(); zu(); }, { capture: true, passive: true });
  doc.addEventListener('keydown', zu, true);
  doc.addEventListener('wheel', zu, { capture: true, passive: true });
  win.addEventListener('blur', zu);
  // Mit der Tastatur: Wer mit Tab auf ein Symbol kommt, liest nach einem Augenblick dasselbe. Ein Fokus, den ein Druck
  // mit dem Zeiger setzt, zählt nicht: Der Browser hält ihn nach dem letzten Tastendruck für einen der Tastatur.
  doc.addEventListener('focusin', (e) => {
    if (performance.now() - gedrueckt < 400) return;
    const el = e.target instanceof win.Element && e.target.matches(':focus-visible') ? e.target.closest('[title]') : null;
    if (el && el === e.target && !el.matches('input, select, textarea')) nimm(el, 700);
  });
  doc.addEventListener('focusout', (e) => { if (e.target === ziel) zu(); });
}

if (typeof document !== 'undefined') ruesteHinweise();
