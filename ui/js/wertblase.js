// Ein Element für die ganze Seite. Es liest die Zahl, die ohnehin dasteht (`output` des Reglers), und bewegt sich nur mit
// `transform`; angemeldet wird nichts je Regler, ein Zuhörer am Dokument reicht.

const ABSTAND = 18;
const RAND = 8;

/**
 * Das Feld mit dem lesbaren Wert zu einem Regler: `output[for]`, sonst `<rolle>-wert` in derselben Baugruppe, sonst das
 * erste `output` im nächsten gemeinsamen Kasten.
 *
 * @param {HTMLInputElement} regler
 * @returns {Element | null}
 */
export function wertFeld(regler) {
  const doc = regler.ownerDocument;
  if (regler.id) {
    const zu = doc.querySelector(`output[for~="${CSS.escape(regler.id)}"]`) || doc.getElementById(`${regler.id}-wert`);
    if (zu) return zu;
  }
  const rolle = regler.dataset.rolle;
  if (rolle) {
    const bau = regler.closest('[data-deck], [data-panel], .karte, [role="dialog"]') || doc.body;
    const zu = bau.querySelector(`[data-rolle="${CSS.escape(rolle)}-wert"]`);
    if (zu) return zu;
  }
  for (let k = regler.parentElement, tiefe = 0; k && tiefe < 3; k = k.parentElement, tiefe++) {
    if (k.querySelectorAll('input[type="range"]').length > 1) return null;
    const zu = k.querySelector('output');
    if (zu) return zu;
  }
  return null;
}

/**
 * Wo die Blase steht: über der Hand, bei senkrechten Fadern neben ihr, immer im Fenster. Rein, ohne DOM.
 *
 * @param {{ x: number, y: number }} hand
 * @param {{ links: number, oben: number, rechts: number, unten: number }} regler
 * @param {{ breite: number, hoehe: number }} blase
 * @param {{ breite: number, hoehe: number }} fenster
 * @param {'dreh' | 'quer' | 'hoch'} art
 */
export function blasenLage(hand, regler, blase, fenster, art) {
  const klemme = (v, min, max) => Math.min(Math.max(v, min), Math.max(min, max));
  let x, y;
  if (art === 'hoch') {
    x = regler.links - ABSTAND + 6 - blase.breite;
    if (x < RAND) x = regler.rechts + ABSTAND - 6;
    y = hand.y - blase.hoehe / 2;
  } else {
    x = (art === 'dreh' ? (regler.links + regler.rechts) / 2 : hand.x) - blase.breite / 2;
    y = regler.oben - ABSTAND + 8 - blase.hoehe;
    if (y < RAND) y = regler.unten + ABSTAND - 8;
  }
  return {
    x: Math.round(klemme(x, RAND, fenster.breite - RAND - blase.breite)),
    y: Math.round(klemme(y, RAND, fenster.hoehe - RAND - blase.hoehe)),
  };
}

/** Rüstet ein Dokument aus. Mehrfach gerufen geschieht nichts. */
export function ruesteWertblase(doc = document) {
  if (doc.documentElement.dataset.wertblase) return;
  doc.documentElement.dataset.wertblase = 'ja';
  const win = doc.defaultView;
  /** @type {HTMLElement | null} */
  let blase = null;
  /** @type {HTMLElement | null} */
  let vorher = null;
  /** @type {HTMLElement | null} */
  let jetzt = null;
  let zug = null;

  const zeichne = () => {
    if (!zug) return;
    zug.bild = win.requestAnimationFrame(zeichne);
    const text = zug.feld.textContent.trim();
    if (text !== zug.text) {
      if (zug.text === null) zug.anfang = text;
      zug.text = text;
      jetzt.textContent = text;
      const alt = text === zug.anfang ? '' : zug.anfang;
      if (vorher.textContent !== alt) vorher.textContent = alt;
      zug.breite = 0;
    }
    if (!zug.breite) {
      const r = blase.getBoundingClientRect();
      zug.breite = Math.max(r.width, zug.groesste);
      zug.groesste = zug.breite;
      zug.hoehe = r.height;
      blase.style.minWidth = `${Math.ceil(zug.breite)}px`;
      zug.lage = '';
    }
    const l = blasenLage(zug.hand, zug.kasten, { breite: zug.breite, hoehe: zug.hoehe },
      { breite: win.innerWidth, hoehe: win.innerHeight }, zug.art);
    const lage = `translate3d(${l.x}px, ${l.y}px, 0)`;
    if (lage !== zug.lage) {
      zug.lage = lage;
      blase.style.transform = lage;
    }
    if (!zug.sichtbar) {
      zug.sichtbar = true;
      blase.dataset.an = 'ja';
    }
  };

  const ende = (e) => {
    if (!zug || (e && e.pointerId !== undefined && e.pointerId !== zug.zeiger)) return;
    win.cancelAnimationFrame(zug.bild);
    delete zug.regler.dataset.imGriff;
    zug = null;
    delete blase.dataset.an;
  };

  doc.addEventListener('pointerdown', (e) => {
    const regler = e.target;
    if (!(regler instanceof win.HTMLInputElement) || regler.type !== 'range' || regler.disabled || e.button !== 0) return;
    if (regler.closest('.dreh-geraet')) return;
    const feld = wertFeld(regler);
    if (!feld) return;
    if (zug) ende();
    if (!blase) {
      blase = doc.createElement('div');
      blase.className = 'wertblase';
      blase.setAttribute('aria-hidden', 'true');
      vorher = doc.createElement('span');
      vorher.className = 'wertblase-vorher';
      jetzt = doc.createElement('span');
      blase.append(vorher, jetzt);
      doc.body.append(blase);
    }
    blase.style.minWidth = '';
    const r = regler.getBoundingClientRect();
    const art = regler.closest('.dreh') ? 'dreh' : r.height > r.width ? 'hoch' : 'quer';
    // Die Farbe des Reglers gehört auch seiner Blase; einmal beim Anfassen gelesen, nicht je Bild.
    const farbe = win.getComputedStyle(regler).getPropertyValue('--fuell').trim();
    if (farbe) blase.style.setProperty('--fuell', farbe); else blase.style.removeProperty('--fuell');
    regler.dataset.imGriff = 'ja';
    zug = {
      regler, feld, art, zeiger: e.pointerId, hand: { x: e.clientX, y: e.clientY },
      kasten: { links: r.left, oben: r.top, rechts: r.right, unten: r.bottom },
      text: null, anfang: '', breite: 0, groesste: 0, hoehe: 0, lage: '', sichtbar: false, bild: 0,
    };
    zug.bild = win.requestAnimationFrame(zeichne);
  }, { capture: true, passive: true });
  win.addEventListener('pointermove', (e) => {
    if (!zug || e.pointerId !== zug.zeiger) return;
    if (e.buttons === 0 && e.pointerType === 'mouse') { ende(); return; }
    zug.hand.x = e.clientX;
    zug.hand.y = e.clientY;
  }, { capture: true, passive: true });
  win.addEventListener('pointerup', ende, true);
  win.addEventListener('pointercancel', ende, true);
  win.addEventListener('blur', () => ende());
}

if (typeof document !== 'undefined') ruesteWertblase();
