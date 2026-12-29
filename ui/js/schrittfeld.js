// Das Schrittfeld der Gerätefenster: 16 Schritte eines Takts, als Trommelzeile, Matrix aller Instrumente oder die drei
// Reihen von Charon (Ton, Akzent, Gleiten).
//
// Kennt keine Noten.
import { schieber } from './leichte-anzeige.js';
import { zufallSatz } from './noten-wurf.js';
import { notenName } from './piano-roll.js';
import { symbol } from './symbole.js';
import { erstelleRadweg } from './rad-regel.js';

const SCHRITTE = 16;
const SVG_NS = 'http://www.w3.org/2000/svg';
/** Klemme der Tonhöhe beim Zug: der Tonbereich des Sequenzers (MIDI 24 bis 60). */
const TON_MIN = 24;
const TON_MAX = 60;
/** Ab diesem Weg ist ein Druck auf einen Balken ein Zug; so viele Pixel je Halbton. */
const ZUG_SCHWELLE_PX = 3;
const ZUG_PX_JE_HALBTON = 6;

/**
 * Höhe des Tonbalkens für `ton` im Bereich `min`..`max` bei der Zellhöhe `hoehe` (gleiche Einheit wie `hoehe`):
 * linear von einem Viertel (tiefster Ton) bis 93 % (höchster), außerhalb geklemmt. Bei 56 px: 14 bis 52 px.
 */
export function tonBalken(ton, min = TON_MIN, max = TON_MAX, hoehe = 56) {
  const lo = Math.min(min, max);
  const hi = Math.max(min, max);
  const t = Math.min(hi, Math.max(lo, Number(ton)));
  const anteil = hi > lo ? (t - lo) / (hi - lo) : 0.5;
  const wert = hoehe * (0.25 + 0.68 * (Number.isFinite(anteil) ? anteil : 0));
  return Math.round(wert * 100) / 100;
}

/**
 * Halbtöne eines senkrechten Zugs um `dy` Pixel (nach oben negativ = höher): unter 3 px kein Zug, sonst je volle
 * 6 px ein Halbton, mit Umschalt je 6 px eine Oktave.
 */
export function zugDelta(dy, umschalt = false) {
  const weg = Number(dy) || 0;
  if (Math.abs(weg) < ZUG_SCHWELLE_PX) return 0;
  const stufen = Math.trunc(-weg / ZUG_PX_JE_HALBTON);
  return (stufen * (umschalt ? 12 : 1)) || 0;
}

/** Setzt ein Attribut nur, wenn es sich ändert (Schreiber mit Wächter). */
function attr(el, name, wert) {
  const neu = wert === null || wert === undefined || wert === false ? null : String(wert);
  if (el.getAttribute(name) === neu) return;
  if (neu === null) el.removeAttribute(name); else el.setAttribute(name, neu);
}

/** Der Inhalt einer Zelle unter einem Schlüssel: neu gebaut nur bei Wechsel. */
function inhalt(el, schluessel, baue) {
  if (el.dataset.inhalt === schluessel) return;
  el.dataset.inhalt = schluessel;
  el.replaceChildren(...baue());
}

/** Wirbel als Marke oben rechts: Symbol `wirbel` und die Zahl der Schläge. */
function wirbelMarke(n) {
  const m = document.createElement('span');
  m.className = 'schritt-wirbel';
  m.append(symbol('wirbel', 10), String(n));
  return m;
}

/**
 * @param {HTMLElement} wurzel
 * @param {{ art: 'trommel'|'matrix'|'acid', zeilen: { trackId: string, name: string }[],
 *           beiAenderung: (handlung: object) => void, name?: string,
 *           tonBereich?: { min: number, max: number } | [number, number] }} optionen
 */
export function erstelleSchrittfeld(wurzel, { art, zeilen = [], beiAenderung = () => {}, name = '', tonBereich = null }) {
  const bereichMin = Number(Array.isArray(tonBereich) ? tonBereich[0] : tonBereich?.min) || TON_MIN;
  const bereichMax = Number(Array.isArray(tonBereich) ? tonBereich[1] : tonBereich?.max) || TON_MAX;
  /** Balkenhöhe in Prozent der Zelle (Prozent, damit die Zelle ihre Höhe aus dem CSS behält). */
  const balkenProzent = (ton) => tonBalken(ton, bereichMin, bereichMax, 100);
  const ac = new AbortController();
  const s = { signal: ac.signal };
  const feld = document.createElement('div');
  feld.className = 'schrittfeld';
  feld.dataset.art = art;
  feld.setAttribute('role', 'group');
  feld.setAttribute('aria-label', name ? `Schritte ${name}` : 'Schritte');

  /** Zeilen des Felds: { schluessel, kopf, zellen: HTMLButtonElement[] }. */
  const reihen = [];
  /** Die Zelle, die den Tabstopp trägt (eine je Feld, Pfeile wandern). */
  let fokusZelle = null;

  const kopfzeile = document.createElement('div');
  kopfzeile.className = 'schrittfeld-nummern';
  kopfzeile.setAttribute('aria-hidden', 'true');
  kopfzeile.append(Object.assign(document.createElement('span'), { className: 'schrittfeld-name' }));
  for (let i = 1; i <= SCHRITTE; i += 1) {
    const n = document.createElement('span');
    n.className = 'schrittfeld-nummer';
    // Nur über jedem Viertel eine Zahl: Die Gruppen zählen, nicht jeder Schritt. Die Spalte bleibt.
    n.textContent = (i - 1) % 4 === 0 ? String(i) : '';
    kopfzeile.append(n);
  }
  feld.append(kopfzeile);

  function neueReihe(schluessel, beschriftung, { trackId = null, wahl = false, art: reihenArt } = {}) {
    const zeile = document.createElement('div');
    zeile.className = 'schrittfeld-zeile';
    zeile.dataset.reihe = reihenArt;
    if (trackId) zeile.dataset.spur = trackId;
    let kopf;
    if (wahl) {
      kopf = document.createElement('button');
      kopf.type = 'button';
      kopf.className = 'schrittfeld-name schrittfeld-wahl';
      kopf.tabIndex = -1;
      kopf.addEventListener('click', () => beiAenderung({ art: 'instrument', trackId }), s);
    } else {
      kopf = document.createElement('span');
      kopf.className = 'schrittfeld-name';
    }
    kopf.textContent = beschriftung;
    zeile.append(kopf);
    const zellen = [];
    for (let i = 1; i <= SCHRITTE; i += 1) {
      const z = document.createElement('button');
      z.type = 'button';
      z.className = 'schritt';
      z.tabIndex = -1;
      z.dataset.schritt = String(i);
      z.dataset.reihe = reihenArt;
      if (trackId) z.dataset.spur = trackId;
      if ((i - 1) % 4 === 0) z.dataset.viertel = 'ja';
      zeile.append(z);
      zellen.push(z);
    }
    feld.append(zeile);
    const reihe = { schluessel, kopf, zellen, trackId, art: reihenArt, beschriftung };
    reihen.push(reihe);
    return reihe;
  }

  if (art === 'acid') {
    neueReihe('ton', 'Ton', { art: 'ton', trackId: zeilen[0]?.trackId });
    neueReihe('akzent', 'Akzent', { art: 'akzent', trackId: zeilen[0]?.trackId });
    neueReihe('gleiten', 'Gleiten', { art: 'gleiten', trackId: zeilen[0]?.trackId });
  } else {
    neueReihe('akzentZeile', 'Akzent', { art: 'akzentZeile' });
    for (const z of zeilen) neueReihe(z.trackId, z.name, { trackId: z.trackId, wahl: art === 'matrix', art: 'trommel' });
  }

  // Das Spaltenlicht: eine Säule über alle Zeilen, eine Zelle breit, die nur verschoben wird. Im Stand
  // `data-an="nein"` und unsichtbar.
  const laufbahn = document.createElement('div');
  laufbahn.className = 'schrittfeld-lauf';
  laufbahn.setAttribute('aria-hidden', 'true');
  laufbahn.append(Object.assign(document.createElement('span'), { className: 'schrittfeld-name' }));
  const spur = document.createElement('span');
  spur.className = 'schrittfeld-laufspur';
  const punkt = document.createElement('span');
  punkt.className = 'schrittfeld-punkt';
  punkt.dataset.an = 'nein';
  spur.append(punkt);
  laufbahn.append(spur);
  feld.append(laufbahn);

  // Tonstreifen: Gleitlinien als eine SVG-Ebene über dem Feld (ohne Zeigerereignisse) und der Zugwert über der Zelle.
  let gleitBild = null;
  let zugwert = null;
  if (art === 'acid') {
    gleitBild = document.createElementNS(SVG_NS, 'svg');
    gleitBild.setAttribute('class', 'schrittfeld-gleitbild');
    gleitBild.setAttribute('aria-hidden', 'true');
    gleitBild.setAttribute('focusable', 'false');
    zugwert = document.createElement('span');
    zugwert.className = 'schritt-zugwert';
    zugwert.setAttribute('aria-hidden', 'true');
    zugwert.hidden = true;
    feld.append(gleitBild, zugwert);
  }
  wurzel.append(feld);

  // ── Tabstopp: eine Zelle je Feld ──────────────────────────────────────────────────────────────────
  function fokussiere(z, { verschieben = true } = {}) {
    if (!z) return;
    if (fokusZelle && fokusZelle !== z) fokusZelle.tabIndex = -1;
    fokusZelle = z;
    z.tabIndex = 0;
    if (verschieben) z.focus({ preventScroll: true });
  }
  const ersteZelle = () => (art === 'acid' ? reihen[0] : reihen[1] ?? reihen[0])?.zellen[0];
  fokussiere(ersteZelle(), { verschieben: false });

  function lageVon(z) {
    const r = reihen.findIndex((x) => x.zellen.includes(z));
    return { r, i: r >= 0 ? reihen[r].zellen.indexOf(z) : -1 };
  }

  function handlungFuer(z, extra = {}) {
    const schritt = Number(z.dataset.schritt);
    const reihe = z.dataset.reihe;
    const trackId = z.dataset.spur || null;
    if (reihe === 'akzentZeile') return { art: 'akzentZeile', schritt };
    if (reihe === 'trommel') return { art: 'schalten', trackId, schritt, umschalt: Boolean(extra.umschalt) };
    if (reihe === 'ton') return { art: 'ton', trackId, schritt };
    if (reihe === 'akzent') return { art: 'akzent', trackId, schritt };
    if (reihe === 'gleiten') return { art: 'gleiten', trackId, schritt };
    return null;
  }

  // ── Zeiger: Klick, Malen über mehrere Schritte (der erste entscheidet) ─────────────────────────────
  let malen = null;
  feld.addEventListener('pointerdown', (e) => {
    const z = e.target.closest?.('button.schritt');
    if (!z || e.button !== 0) return;
    fokussiere(z, { verschieben: false });
    malen = null;
    if (z.dataset.reihe !== 'trommel' || e.shiftKey) return;
    // Der Finger hält sonst die Zelle fest (implizites Fangen bei Berührung); Malen braucht die Nachbarn.
    try { z.releasePointerCapture(e.pointerId); } catch { /* nicht gefangen */ }
    malen = { id: e.pointerId, trackId: z.dataset.spur, setzen: z.dataset.stand !== 'an' && z.dataset.stand !== 'akzent',
      erster: z, besucht: new Set([z]) };
  }, s);
  feld.addEventListener('pointerover', (e) => {
    if (!malen || malen.ende || e.pointerId !== malen.id || !(e.buttons & 1)) return;
    const z = e.target.closest?.('button.schritt');
    if (!z || z.dataset.spur !== malen.trackId || z.dataset.reihe !== 'trommel' || malen.besucht.has(z)) return;
    malen.besucht.add(z);
    // Erst ab dem zweiten Schritt ist es ein Malzug; dann gilt der erste mit (sein Klick fällt weg).
    if (!malen.gemalt) {
      malen.gemalt = true;
      beiAenderung({ art: 'malen', trackId: malen.trackId, schritt: Number(malen.erster.dataset.schritt), setzen: malen.setzen });
    }
    beiAenderung({ art: 'malen', trackId: z.dataset.spur, schritt: Number(z.dataset.schritt), setzen: malen.setzen });
  }, s);
  document.addEventListener('pointerup', (e) => { if (malen && e.pointerId === malen.id) malen.ende = true; }, s);
  document.addEventListener('pointercancel', () => { malen = null; }, s);

  // Der Druck fängt den Zeiger; erst ab 3 px ist es ein Zug. Während des Zugs folgen Balken und Name, darüber steht
  // der Zugwert; am Ende genau ein `tonSchritt` mit dem ganzen Weg, der folgende Klick wird verschluckt.
  let zug = null;
  let klickVerschlucken = false;
  function zugAnzeigen(ton) {
    const balken = zug.z.querySelector('.schritt-balken');
    if (balken) {
      balken.style.height = `${balkenProzent(ton)}%`;
      const name = balken.querySelector('.schritt-balken-name');
      if (name) name.textContent = notenName(ton);
    }
    if (!zugwert) return;
    zugwert.textContent = notenName(ton);
    zugwert.hidden = false;
    const f = feld.getBoundingClientRect();
    const r = zug.z.getBoundingClientRect();
    zugwert.style.setProperty('--zugwert-x', `${(r.left + r.width / 2 - f.left - feld.clientLeft).toFixed(1)}px`);
    zugwert.style.setProperty('--zugwert-y', `${(r.top - f.top - feld.clientTop).toFixed(1)}px`);
  }
  function zugBeenden({ melden }) {
    const war = zug;
    zug = null;
    if (!war) return;
    try { war.z.releasePointerCapture(war.id); } catch { /* nicht gefangen */ }
    if (zugwert) zugwert.hidden = true;
    if (!war.aktiv) return;
    klickVerschlucken = true;
    const delta = war.ton - war.startTon;
    if (melden && delta !== 0) {
      // Das Bild zeigt schon den neuen Ton; der nächste `zeige` baut die Zelle aus den Noten neu (auch bei Absage).
      delete war.z.dataset.inhalt;
      beiAenderung({ art: 'tonSchritt', trackId: war.z.dataset.spur || null, schritt: Number(war.z.dataset.schritt), delta });
      return;
    }
    const balken = war.z.querySelector('.schritt-balken');
    if (balken) {
      balken.style.height = `${balkenProzent(war.startTon)}%`;
      const name = balken.querySelector('.schritt-balken-name');
      if (name) name.textContent = notenName(war.startTon);
    }
  }
  feld.addEventListener('pointerdown', (e) => {
    klickVerschlucken = false;
    if (zug) zugBeenden({ melden: false });
    const z = e.target.closest?.('button.schritt');
    if (!z || e.button !== 0 || z.dataset.reihe !== 'ton' || z.dataset.stand !== 'note') return;
    const startTon = Number(z.dataset.ton);
    if (!Number.isFinite(startTon)) return;
    zug = { id: e.pointerId, z, startY: e.clientY, startTon, ton: startTon, aktiv: false };
    try { z.setPointerCapture(e.pointerId); } catch { /* ohne Fang geht der Zug nur über der Zelle */ }
  }, s);
  feld.addEventListener('pointermove', (e) => {
    if (!zug || e.pointerId !== zug.id) return;
    const dy = e.clientY - zug.startY;
    if (!zug.aktiv && Math.abs(dy) < ZUG_SCHWELLE_PX) return;
    zug.aktiv = true;
    e.preventDefault();
    const ton = Math.min(TON_MAX, Math.max(TON_MIN, zug.startTon + zugDelta(dy, e.shiftKey)));
    if (ton === zug.ton && !zugwert?.hidden) return;
    zug.ton = ton;
    zugAnzeigen(ton);
  }, s);
  // Loslassen auch ausserhalb des Felds (ohne Zeigerfang kommt das Ende nur am Dokument an).
  document.addEventListener('pointerup', (e) => { if (zug && e.pointerId === zug.id) zugBeenden({ melden: true }); }, s);
  document.addEventListener('pointercancel', (e) => { if (zug && e.pointerId === zug.id) zugBeenden({ melden: false }); }, s);
  document.addEventListener('keydown', (e) => {
    if (!zug || e.key !== 'Escape') return;
    e.preventDefault();
    e.stopPropagation();
    zugBeenden({ melden: false });
    // Der Knopf ist noch gedrückt: Der Klick beim Loslassen gehört zum verworfenen Zug.
    klickVerschlucken = true;
  }, { signal: ac.signal, capture: true });

  feld.addEventListener('click', (e) => {
    const z = e.target.closest?.('button.schritt');
    if (!z) return;
    if (klickVerschlucken) { klickVerschlucken = false; return; }
    if (z.getAttribute('aria-disabled') === 'true') return;
    const h = handlungFuer(z, { umschalt: e.shiftKey });
    if (!h) return;
    const war = malen;
    malen = null;
    if (war?.gemalt) return;
    if (h.art === 'schalten' && h.umschalt) { beiAenderung({ art: 'akzent', trackId: h.trackId, schritt: h.schritt }); return; }
    beiAenderung(h);
  }, s);

  // Rechtsklick auf einen Schritt: das Schrittmenü der Front (Akzent, Wirbel, In der Rolle zeigen, Löschen).
  feld.addEventListener('contextmenu', (e) => {
    const z = e.target.closest?.('button.schritt');
    if (!z) return;
    e.preventDefault();
    fokussiere(z, { verschieben: false });
    beiAenderung({ art: 'menue', trackId: z.dataset.spur || null, schritt: Number(z.dataset.schritt), reihe: z.dataset.reihe,
      x: e.clientX, y: e.clientY, zelle: z });
  }, s);

  // Alt + Rad: ein Halbton je Raste, mit Umschalt eine Oktave. Ein Touchpad schickt viele kleine Wege; sie sammeln sich
  // nach derselben Regel wie an den Drehknöpfen, sonst liefe der Ton mit einem Wisch durch zwei Oktaven.
  const tonweg = erstelleRadweg();
  feld.addEventListener('wheel', (e) => {
    const z = e.target.closest?.('button.schritt');
    if (!z || z.dataset.reihe !== 'ton' || !e.altKey) return;
    e.preventDefault();
    const schritte = tonweg(e, `${z.dataset.spur}|${z.dataset.schritt}`);
    if (schritte) beiAenderung({ art: 'tonSchritt', trackId: z.dataset.spur, schritt: Number(z.dataset.schritt), delta: schritte * (e.shiftKey ? 12 : 1) });
  }, { signal: ac.signal, passive: false });

  // ── Tastatur ───────────────────────────────────────────────────────────────────────────────
  feld.addEventListener('keydown', (e) => {
    const z = e.target.closest?.('button.schritt');
    if (!z) return;
    const { r, i } = lageVon(z);
    const schritt = i + 1;
    const trackId = z.dataset.spur || null;
    const halt = () => { e.preventDefault(); e.stopPropagation(); };
    if (e.key === ' ') {
      // Die Leertaste gehört dem Studio (Start/Stopp): kein Klick auf den Schritt, aber das Ereignis steigt weiter.
      e.preventDefault();
      return;
    }
    if ((e.key === 'ArrowLeft' || e.key === 'ArrowRight') && e.ctrlKey) {
      halt();
      beiAenderung({ art: 'takt', richtung: e.key === 'ArrowLeft' ? -1 : 1 });
      return;
    }
    if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
      halt();
      const j = Math.min(SCHRITTE - 1, Math.max(0, i + (e.key === 'ArrowLeft' ? -1 : 1)));
      fokussiere(reihen[r].zellen[j]);
      return;
    }
    if (e.key === 'Home' || e.key === 'End') {
      halt();
      fokussiere(reihen[r].zellen[e.key === 'Home' ? 0 : SCHRITTE - 1]);
      return;
    }
    if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      halt();
      const richtung = e.key === 'ArrowUp' ? -1 : 1;
      if (art === 'acid' && z.dataset.reihe === 'ton' && !e.altKey) {
        beiAenderung({ art: 'tonSchritt', trackId, schritt, delta: -richtung * (e.shiftKey ? 12 : 1) });
        return;
      }
      if (art === 'trommel') {
        beiAenderung({ art: 'instrument', richtung });
        return;
      }
      const ziel = reihen[Math.min(reihen.length - 1, Math.max(0, r + richtung))];
      fokussiere(ziel.zellen[i]);
      return;
    }
    if (e.key === 'Enter') {
      halt();
      if (z.getAttribute('aria-disabled') === 'true') return;
      const h = handlungFuer(z, { umschalt: e.shiftKey });
      if (h) beiAenderung(h);
      return;
    }
    if (e.key === 'ContextMenu' || (e.key === 'F10' && e.shiftKey)) {
      halt();
      const r = z.getBoundingClientRect();
      beiAenderung({ art: 'menue', trackId, schritt, reihe: z.dataset.reihe, x: r.left, y: r.bottom + 2, zelle: z });
      return;
    }
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    const taste = e.key.length === 1 ? e.key.toLowerCase() : e.key;
    if (taste === 'x') { halt(); beiAenderung(z.dataset.reihe === 'akzentZeile' ? { art: 'akzentZeile', schritt } : { art: 'akzent', trackId, schritt }); return; }
    if (art !== 'acid') return;
    if (taste === 'b') { halt(); beiAenderung({ art: 'gleiten', trackId, schritt }); return; }
    if (taste === '.') { halt(); beiAenderung({ art: 'halten', trackId, schritt }); return; }
    if (e.key === 'Delete') { halt(); beiAenderung({ art: 'pause', trackId, schritt }); return; }
    if (e.key === 'Backspace') { halt(); fokussiere(reihen[r].zellen[Math.max(0, i - 1)]); return; }
    if (e.key === 'PageUp' || e.key === 'PageDown') { halt(); beiAenderung({ art: 'oktave', richtung: e.key === 'PageUp' ? 1 : -1 }); }
  }, s);
  feld.addEventListener('keyup', (e) => {
    if (e.key === ' ' && e.target.closest?.('button.schritt')) e.preventDefault();
  }, s);

  // ── Zeichnen ──────────────────────────────────────────────────────────────────────────────────────
  const reiheVon = (schluessel) => reihen.find((x) => x.schluessel === schluessel);

  function zeigeTrommel(zellen) {
    const akz = reiheVon('akzentZeile');
    (zellen.akzent || []).forEach((a, i) => {
      const z = akz.zellen[i];
      attr(z, 'data-stand', a.stand);
      attr(z, 'aria-pressed', a.stand === 'voll' ? 'true' : a.stand === 'halb' ? 'mixed' : 'false');
      attr(z, 'aria-label', `Akzent, Schritt ${i + 1}${a.stand === 'voll' ? ', alle betont' : a.stand === 'halb' ? ', teils betont' : ''}`);
    });
    for (const reihe of reihen) {
      if (reihe.art !== 'trommel') continue;
      const liste = zellen.zeilen?.[reihe.trackId];
      if (!liste) continue;
      liste.forEach((c, i) => {
        const z = reihe.zellen[i];
        const stand = c.frei ? 'frei' : c.noteId ? (c.akzent ? 'akzent' : 'an') : 'aus';
        attr(z, 'data-stand', stand);
        attr(z, 'data-wirbel', c.ratchet > 1 ? c.ratchet : null);
        inhalt(z, `${c.frei ? 'frei' : ''}${c.ratchet > 1 ? `w${c.ratchet}` : ''}`, () => [
          ...(c.frei ? [symbol('nebenraster', 12)] : []),
          ...(c.ratchet > 1 ? [wirbelMarke(c.ratchet)] : []),
        ]);
        attr(z, 'aria-pressed', stand === 'aus' ? 'false' : 'true');
        const worte = { aus: '', an: ', Schlag', akzent: ', Schlag mit Akzent', frei: ', freie Note, in der Rolle bearbeiten' };
        attr(z, 'aria-label', `${reihe.beschriftung}, Schritt ${i + 1}${worte[stand]}${c.ratchet > 1 ? `, Wirbel ×${c.ratchet}` : ''}`);
        attr(z, 'title', c.frei ? 'Freie Note: hier nur löschbar, in der Rolle bearbeiten' : null);
      });
    }
  }

  function zeigeAcid(zellen) {
    const ton = reiheVon('ton');
    const akz = reiheVon('akzent');
    const gl = reiheVon('gleiten');
    zellen.forEach((c, i) => {
      const t = ton.zellen[i];
      if (zug?.z === t && zug.aktiv) return;
      attr(t, 'data-stand', c.art);
      const tonhoehe = Number(c.tonhoehe);
      attr(t, 'data-ton', (c.art === 'note' || c.art === 'halten') && Number.isFinite(tonhoehe) ? tonhoehe : null);
      attr(t, 'data-zufall', c.zufall ? 'ja' : null);
      attr(t, 'data-betont', c.art === 'note' && c.akzent ? 'ja' : null);
      // Tonstreifen: Note als Balken mit Namen, Halten gleich hoch und gedämpft, freie Note als Zeichen der
      // Familie, Pause leer.
      const name = c.art === 'note' ? notenName(c.tonhoehe) : '';
      if (c.art === 'note' || c.art === 'halten') {
        inhalt(t, `${c.art}:${tonhoehe}`, () => {
          const balken = document.createElement('span');
          balken.className = 'schritt-balken';
          balken.style.height = `${balkenProzent(tonhoehe)}%`;
          if (c.art === 'note') {
            const n = document.createElement('span');
            n.className = 'schritt-balken-name';
            n.textContent = name;
            balken.append(n);
          }
          return [balken];
        });
      } else if (c.art === 'frei') inhalt(t, 'frei', () => [symbol('nebenraster', 14)]);
      else inhalt(t, 'pause', () => []);
      const worte = { note: `Ton ${name}`, halten: `hält ${notenName(c.tonhoehe)}`, pause: 'Pause', frei: 'freie Note, in der Rolle bearbeiten' };
      attr(t, 'aria-label', `Schritt ${i + 1}, ${worte[c.art]}${c.art === 'note' ? zufallSatz(c.zufall) : ''}`);
      const a = akz.zellen[i];
      attr(a, 'data-stand', c.akzent ? 'an' : 'aus');
      attr(a, 'aria-pressed', c.art === 'note' ? String(c.akzent) : null);
      attr(a, 'aria-disabled', c.art === 'note' ? null : 'true');
      attr(a, 'aria-label', `Akzent, Schritt ${i + 1}${c.art === 'note' ? '' : ', kein Anschlag'}`);
      if (!a.firstChild) a.append(symbol('akzent', 12));
      const g = gl.zellen[i];
      attr(g, 'data-stand', c.gleiten ? 'an' : 'aus');
      const gesperrt = c.art !== 'note' || (!c.gleiten && c.gleitenGesperrt);
      attr(g, 'aria-pressed', c.art === 'note' ? String(c.gleiten) : null);
      attr(g, 'aria-disabled', gesperrt ? 'true' : null);
      attr(g, 'title', c.art === 'note' && !c.gleiten && c.gleitenGesperrt ? c.gleitenGesperrt : null);
      attr(g, 'aria-label', `Gleiten, Schritt ${i + 1}${c.art === 'note' && !c.gleiten && c.gleitenGesperrt ? `, gesperrt: ${c.gleitenGesperrt}` : ''}`);
      if (!g.firstChild) g.append(symbol('gleiten', 12));
    });
    // Gleitlinien nur neu, wenn sich Töne oder Gleitstände geändert haben.
    const schluessel = zellen.map((c) => `${c.art}:${c.tonhoehe}:${c.gleiten ? 1 : 0}`).join('|');
    if (schluessel !== gleitSchluessel) {
      gleitSchluessel = schluessel;
      gleitZellen = zellen.map((c) => ({ art: c.art, ton: Number(c.tonhoehe), gleiten: Boolean(c.gleiten) }));
      planeGleiten();
    }
  }

  // ── Gleitlinien: von der Oberkante des Balkens n zur Oberkante von n + 1, gezeichnet je Änderung oder Größe ──────
  let gleitSchluessel = null;
  let gleitZellen = [];
  /** Neu beobachtet meldet sich das Feld noch im selben Bild, nach dem Layout und vor dem Malen: Dort sind die Maße umsonst. */
  function planeGleiten() {
    if (!gleitBild) return;
    if (beobachter) { beobachter.unobserve(feld); beobachter.observe(feld); } else messeGleiten()();
  }
  /** Liest die Lagen und gibt zurück, was zu schreiben ist: Wer dazwischen schreibt, lässt den Browser zweimal setzen. */
  function messeGleiten() {
    const ton = reiheVon('ton');
    if (!gleitBild || !ton) return () => {};
    const f = feld.getBoundingClientRect();
    const x0 = f.left + feld.clientLeft;
    const y0 = f.top + feld.clientTop;
    const [breit, hoch] = [feld.clientWidth, feld.clientHeight].map((w) => String(Math.max(0, Math.round(w))));
    const oberkante = (z, tonhoehe) => {
      const r = z.getBoundingClientRect();
      const innen = r.height - 2;
      return { x: r.left + r.width / 2 - x0, y: r.bottom - 1 - (innen * balkenProzent(tonhoehe)) / 100 - y0, rechts: r.right - x0,
        versatz: r.width * 0.3 };
    };
    let d = '';
    gleitZellen.forEach((c, i) => {
      if (!c.gleiten || c.art !== 'note' || !Number.isFinite(c.ton)) return;
      const a = oberkante(ton.zellen[i], c.ton);
      if (!(a.x > 0)) return;
      const n = gleitZellen[i + 1];
      const ziel = n && (n.art === 'note' || n.art === 'halten') && Number.isFinite(n.ton) ? n.ton : null;
      // Am Taktende (oder vor einer Pause) läuft die Linie bis an den Rand der Zelle.
      const b = ziel !== null && ton.zellen[i + 1] ? oberkante(ton.zellen[i + 1], ziel) : { x: a.rechts + 3, y: a.y };
      // Neben dem Namen (er steht mittig oben im Balken) beginnen und enden: rechts in Balken n, links in n + 1.
      const ax = a.x + a.versatz;
      const bx = ziel !== null && ton.zellen[i + 1] ? b.x - a.versatz : b.x;
      d += `M${ax.toFixed(1)} ${a.y.toFixed(1)}L${bx.toFixed(1)} ${b.y.toFixed(1)}`;
    });
    const pfad = (klasse) => {
      const p = document.createElementNS(SVG_NS, 'path');
      p.setAttribute('class', klasse);
      p.setAttribute('d', d);
      return p;
    };
    return () => {
      gleitBild.setAttribute('width', breit);
      gleitBild.setAttribute('height', hoch);
      gleitBild.replaceChildren(...(d ? [pfad('schrittfeld-gleitgrund'), pfad('schrittfeld-gleitlinie')] : []));
    };
  }

  // Lage der 16 Spalten relativ zum Feld (das Licht steht absolut im Feld), einmal gemessen und erst nach einer
  // Größenänderung neu: Die Viertelabstände machen die Spalten ungleich, ein Prozentschritt läge daneben.
  let masse = null;
  const beobachter = typeof ResizeObserver === 'function'
    ? new ResizeObserver(() => { const linien = messeGleiten(); masse = messeSpalten(); linien(); setzePunkt(); })
    : null;
  beobachter?.observe(feld);
  function messeSpalten() {
    const f = feld.getBoundingClientRect();
    const x0 = f.left + feld.clientLeft;
    const y0 = f.top + feld.clientTop;
    const zellen = (reihen[art === 'acid' ? 0 : 1] ?? reihen[0]).zellen;
    const spalten = zellen.map((z) => { const r = z.getBoundingClientRect(); return { links: r.left - x0, breite: r.width }; });
    const breite = Math.max(...spalten.map((s) => s.breite));
    const oben = reihen[0].zellen[0].getBoundingClientRect().top;
    const unten = reihen[reihen.length - 1].zellen[0].getBoundingClientRect().bottom;
    // Die Säule reicht von der ersten Zeile (Akzent bzw. Ton) bis zur letzten Spur; eine Breite für alle Spalten.
    punkt.style.setProperty('--lauf-oben', `${(oben - y0).toFixed(1)}px`);
    punkt.style.setProperty('--lauf-hoehe', `${(unten - oben).toFixed(1)}px`);
    punkt.style.setProperty('--lauf-breite', `${breite.toFixed(1)}px`);
    return spalten.map((s) => s.links + (s.breite - breite) / 2);
  }

  let letzterPunkt;
  const schiebePunkt = schieber(punkt);
  function setzePunkt() {
    if (!letzterPunkt) return;
    if (!masse && !beobachter) masse = messeSpalten();
    if (masse) schiebePunkt(masse[letzterPunkt - 1]);
  }
  return {
    element: feld,
    /** Zeigt Zellen: Trommel/Matrix `{ akzent, zeilen: { [trackId]: trommelZellen } }`, Acid `acidZellen`. */
    zeige(zellen) {
      if (art === 'acid') zeigeAcid(zellen || []); else zeigeTrommel(zellen || {});
    },
    /** Schreibt nur bei Wechsel, bewegt nur per transform. */
    laufpunkt(schritt) {
      const neu = Number.isInteger(schritt) && schritt >= 1 && schritt <= SCHRITTE ? schritt : null;
      if (neu === letzterPunkt) return;
      letzterPunkt = neu;
      punkt.dataset.an = neu ? 'ja' : 'nein';
      setzePunkt();
      if (!neu || art !== 'acid' || globalThis.matchMedia?.('(prefers-reduced-motion: reduce)').matches) return;
      const z = reiheVon('ton').zellen[neu - 1];
      if (z.dataset.stand === 'note' && !z.dataset.zufall) z.firstChild.animate?.([{ opacity: 1, offset: 0 }], { duration: 260, easing: 'ease-out', pseudoElement: '::after' });
    },
    /** Ein Feld mit einer Spur bekommt eine andere: dieselben Zellen, ihre Kennung und ihr Name. */
    spur(trackId, neuerName) {
      name = neuerName;
      for (const r of reihen) {
        r.trackId = trackId;
        attr(r.kopf.parentElement, 'data-spur', trackId);
        for (const z of r.zellen) attr(z, 'data-spur', trackId);
      }
    },
    /** Takt n von m: nur die Beschriftung für Hilfstechnik. */
    takt(n, von) {
      attr(feld, 'aria-label', `${name ? `Schritte ${name}` : 'Schritte'}, Takt ${n} von ${von}`);
    },
    /** Setzt den Fokus auf die Zelle mit dem Tabstopp (Escape aus einem Menü, Tastaturweg). */
    fokus() { fokussiere(fokusZelle || ersteZelle()); },
    /** Schritt (1 bis 16) der Zelle mit dem Tabstopp: der Platz der Schrittaufnahme. */
    fokusSchritt() { return Number((fokusZelle || ersteZelle())?.dataset.schritt) || 1; },
    /** Tabstopp auf Schritt n (in der ersten Reihe oder der Reihe der Zelle mit dem Tabstopp); `fokus` bewegt den Fokus mit. */
    fokusAuf(schritt, { fokus = true } = {}) {
      const { r } = fokusZelle ? lageVon(fokusZelle) : { r: -1 };
      const reihe = reihen[r >= 0 ? r : (art === 'acid' ? 0 : 1)] ?? reihen[0];
      const z = reihe?.zellen[Math.min(SCHRITTE, Math.max(1, schritt)) - 1];
      fokussiere(z, { verschieben: fokus && feld.contains(document.activeElement) });
    },
    zerstoere() {
      ac.abort();
      beobachter?.disconnect();
      zug = null;
      feld.remove();
    },
  };
}
