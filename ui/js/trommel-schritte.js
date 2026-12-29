// Das Schrittfeld der Trommelfront: zwei Takte im Blick, der Anschlag als Höhe des Lichts.
//
// Über der Spur der gewählten Stimme liegt eine kleine Partitur aller Stimmen und darüber das Taktband des ganzen
// Musters.

import { schieber } from './leichte-anzeige.js';
import { zufallSatz } from './noten-wurf.js';

/** Schritte je Takt. */
const JE_TAKT = 16;
/** So viele Takte stehen höchstens nebeneinander. */
export const TAKTE_IM_BLICK = 2;
const VOLL = 127;

/** Der erste Takt der gezeigten Seite: Takte stehen in Paaren (1–2, 3–4 …). */
export const seitenTakt = (takt) => Math.floor((Math.max(1, takt) - 1) / TAKTE_IM_BLICK) * TAKTE_IM_BLICK + 1;

/** Der Anschlag nach einem senkrechten Weg: 1,6 Stufen je Bildpunkt, mit Umschalt ein Viertel davon. */
export const anschlagNach = (start, wegHoch, fein = false) => Math.min(VOLL, Math.max(1, Math.round(start + wegHoch * (fein ? 0.4 : 1.6))));

/** Was eine Zelle ist, in Worten (Vorleser). */
export function zellenSatz(name, takt, schritt, z) {
  const ort = `${name}, Takt ${takt}, Schritt ${schritt}`;
  if (!z) return `${ort}: hinter dem Muster`;
  if (z.frei) return `${ort}: freie Noten`;
  if (!z.noteId) return `${ort}: leer`;
  return `${ort}: ${z.akzent ? 'Akzent' : 'Schlag'} ${z.velocity}${z.ratchet > 1 ? `, Wirbel mal ${z.ratchet}` : ''}${z.klapp ? ', Klappen' : ''}${zufallSatz(z.zufall)}`;
}

/**
 * @param {HTMLElement} eltern
 * @param {{ name: string, matrix: boolean, zeilen: { spur: string, name: string, rolle: string, symbol?: () => Element }[],
 *   alle: { spur: string, name: string, rolle: string, farbe: string }[], gewaehlt: string,
 *   werkzeug: () => string, beiHandlung: (h: object) => void, auffrischen: () => void }} o
 */
export function erstelleSchritte(eltern, o) {
  const ac = new AbortController();
  const s = { signal: ac.signal };
  const feld = document.createElement('div');
  feld.className = 'tz-feld';
  feld.dataset.ansicht = o.matrix ? 'alle' : 'eins';
  const gitter = document.createElement('div');
  gitter.className = 'tz-gitter';
  gitter.setAttribute('role', 'grid');
  gitter.setAttribute('aria-label', `Schritte ${o.name}`);
  feld.append(gitter);
  const anschlagZahl = document.createElement('span');
  anschlagZahl.className = 'tz-zahl';
  anschlagZahl.setAttribute('aria-hidden', 'true');
  anschlagZahl.hidden = true;
  feld.append(anschlagZahl);
  eltern.append(feld);

  let spalten = JE_TAKT;
  let vonTakt = 1;
  let gebaut = 0;
  /** Zeile → { spur, zellen: [{ el, licht, stand }] } */
  let zeilen = [];
  let akzente = [];
  let stand = { zeilen: {}, akzent: [], takte: 1 };
  let fokus = { zeile: 0, spalte: 0 };
  let lagen = [];
  let lagenAkzent = false;
  let laufSpalte = null;
  let zug = null;

  function baue(n) {
    gebaut = n;
    gitter.replaceChildren();
    feld.dataset.takte = n > JE_TAKT ? 'zwei' : 'eins';
    gitter.style.setProperty('--tz-spalten', String(n));
    const reihe = (klasse, name) => {
      const r = document.createElement('div');
      r.className = `tz-zeile ${klasse}`;
      r.setAttribute('role', 'row');
      r.setAttribute('aria-label', name);
      if (o.matrix) {
        const kopf = document.createElement('span');
        kopf.className = 'tz-kopf';
        r.append(kopf);
      }
      gitter.append(r);
      return r;
    };
    const zelle = (r, i, klasse) => {
      const el = document.createElement('button');
      el.type = 'button';
      el.className = `tz-zelle ${klasse}`;
      el.setAttribute('role', 'gridcell');
      el.tabIndex = -1;
      el.dataset.schritt = String(i % JE_TAKT + 1);
      el.dataset.spalte = String(i);
      if (i % 4 === 0) el.dataset.schlag = i % JE_TAKT === 0 ? 'eins' : 'ja';
      if (i % 4 === 0 && klasse === 'tz-akzent') el.dataset.nr = String(i % JE_TAKT + 1);
      const licht = document.createElement('i');
      licht.className = 'tz-licht';
      el.append(licht);
      r.append(el);
      return { el, licht, stand: '' };
    };
    const ra = reihe('tz-akzentzeile', 'Akzente');
    akzente = Array.from({ length: n }, (_, i) => zelle(ra, i, 'tz-akzent'));
    zeilen = o.zeilen.map((z, iz) => {
      const r = reihe('tz-spur', z.name);
      r.dataset.spur = z.spur;
      if (o.matrix) {
        const kopf = r.firstElementChild;
        const b = document.createElement('button');
        b.type = 'button';
        b.className = 'tz-name';
        b.tabIndex = -1;
        b.title = `${z.name} wählen und anspielen`;
        b.setAttribute('aria-pressed', String(z.spur === o.gewaehlt));
        if (z.symbol) b.append(z.symbol());
        const wort = document.createElement('span');
        wort.textContent = z.name;
        b.append(wort);
        b.addEventListener('click', () => { o.beiHandlung({ art: 'zeile', spur: z.spur }); o.beiHandlung({ art: 'anspielen', spur: z.spur, staerke: 100 }); }, s);
        kopf.append(b);
      }
      return { spur: z.spur, name: z.name, reihe: r, zellen: Array.from({ length: n }, (_, i) => {
        const x = zelle(r, i, 'tz-schritt');
        x.el.dataset.spur = z.spur;
        x.el.dataset.zeile = String(iz);
        return x;
      }) };
    });
    fokus = { zeile: Math.min(fokus.zeile, zeilen.length - 1), spalte: Math.min(fokus.spalte, n - 1) };
    zeilen[fokus.zeile].zellen[fokus.spalte].el.tabIndex = 0;
    // Gemessen wird, sobald das Layout steht, noch vor dem Malen: Neu beobachtet meldet sich die Größe im selben Bild.
    lagen = [];
    groesse.unobserve(feld);
    groesse.observe(feld);
  }

  function messen() {
    if (!zeilen.length || !feld.isConnected) return;
    const f = feld.getBoundingClientRect();
    if (!f.width) return;
    const mass = feld.offsetWidth / f.width;
    lagen = zeilen[0].zellen.map(({ el }) => { const r = el.getBoundingClientRect(); return { x: (r.left - f.left) * mass, b: Math.round(r.width * mass * 10) / 10 }; });
    baueSaeulen();
    setzeLauf();
  }
  const groesse = new ResizeObserver(messen);
  groesse.observe(feld);

  /** Eine Zelle zeichnen; schreibt nur Geändertes. */
  function setze(x, z, name, i, vorschau = false) {
    const takt = vonTakt + Math.floor(i / JE_TAKT);
    const art = !z ? 'aus' : z.frei ? 'frei' : z.noteId ? (z.akzent ? 'akzent' : 'an') : 'leer';
    const v = z?.noteId ? Math.max(0.12, (z.velocity || 100) / VOLL) : 0;
    const marke = `${art}|${v}|${z?.ratchet ?? 1}|${z?.klapp ? 1 : 0}|${takt}|${zufallSatz(z?.zufall)}`;
    if (x.stand === marke) return;
    x.stand = marke;
    x.el.dataset.stand = art;
    x.licht.style.transform = `scaleY(${v.toFixed(3)})`;
    if ((z?.ratchet ?? 1) > 1) x.el.dataset.wirbel = String(z.ratchet); else delete x.el.dataset.wirbel;
    if (z?.klapp) x.el.dataset.klapp = 'ja'; else delete x.el.dataset.klapp;
    if (z?.zufall) x.el.dataset.zufall = 'ja'; else delete x.el.dataset.zufall;
    x.el.disabled = !z;
    if (vorschau) return;
    x.el.setAttribute('aria-label', zellenSatz(name, takt, i % JE_TAKT + 1, z));
    x.el.setAttribute('aria-selected', String(Boolean(z?.noteId)));
  }

  function zeichne() {
    if (gebaut !== spalten) baue(spalten);
    zeilen.forEach((r) => { const z = stand.zeilen[r.spur] ?? []; r.zellen.forEach((x, i) => setze(x, z[i], r.name, i)); });
    akzente.forEach((x, i) => {
      const a = stand.akzent[i]?.stand ?? 'aus';
      if (x.stand === `${a}|${vonTakt}`) return;
      x.stand = `${a}|${vonTakt}`;
      x.el.dataset.stand = a;
      x.el.disabled = a === 'aus';
      x.el.setAttribute('aria-label', `Akzent, Takt ${vonTakt + Math.floor(i / JE_TAKT)}, Schritt ${i % JE_TAKT + 1}: ${a}`);
    });
  }

  // ── Laufsäule ──────────────────────────────────────────────────────────────────────────────────
  // Zellen am Schlag sind schmaler, darum gibt es je Breite eine Säule: Eine steht über dem Schritt, die anderen liegen weit neben dem Bild.
  // Eine Säule, die ihre Breite wechselt, teilte an jedem Schlag zweimal die ganze Seite neu in Ebenen auf.
  const WEIT = -(1 << 14), saeulen = new Map();
  let gezeigt = null;
  function baueSaeulen() {
    for (const s of saeulen.values()) s.el.remove();
    saeulen.clear(); gezeigt = null;
    for (const b of new Set(lagen.map((l) => l.b))) {
      const el = document.createElement('span');
      el.className = 'tz-lauf'; el.setAttribute('aria-hidden', 'true'); el.style.width = `${b}px`;
      feld.append(el);
      const lege = schieber(el);
      lege(WEIT); saeulen.set(b, { el, lege });
    }
  }
  function setzeLauf() {
    const l = laufSpalte === null ? null : lagen[laufSpalte], s = l ? saeulen.get(l.b) : null;
    if (gezeigt !== s) { gezeigt?.lege(WEIT); gezeigt = s; }
    s?.lege(l.x);
  }

  // ── Zeiger ─────────────────────────────────────────────────────────────────────────────────────
  const zelleVon = (e) => e.target.closest?.('.tz-zelle');
  const merkeAenderung = (iz, i, was) => { zug.aenderungen.set(`${iz}|${i}`, { spur: zeilen[iz].spur, spalte: i, ...was }); };
  const standAt = (iz, i) => stand.zeilen[zeilen[iz].spur]?.[i];
  function zeigeVorschau(iz, i, velocity) {
    const alt = standAt(iz, i);
    const z = velocity ? { ...alt, noteId: 'vorschau', frei: false, velocity, akzent: velocity >= 120 } : { ...alt, noteId: null, frei: false, velocity: 0 };
    setze(zeilen[iz].zellen[i], z, zeilen[iz].name, i, true);
  }
  function zeigeZahl(iz, i, velocity, y) {
    anschlagZahl.hidden = false;
    anschlagZahl.textContent = String(velocity);
    const l = lagen[i];
    if (l) anschlagZahl.style.transform = `translate(${Math.round(l.x + l.b / 2)}px, ${Math.round(y)}px)`;
  }

  gitter.addEventListener('pointerdown', (e) => {
    const el = zelleVon(e);
    if (!el || e.button !== 0 || zug) return;
    e.preventDefault();
    if (el.disabled) return;
    el.focus({ preventScroll: true });
    const i = Number(el.dataset.spalte);
    if (el.classList.contains('tz-akzent')) { o.beiHandlung({ art: 'akzentZeile', spalte: i }); return; }
    const iz = Number(el.dataset.zeile);
    setzeFokus(iz, i, false);
    const z = standAt(iz, i);
    const w = o.werkzeug();
    if (e.shiftKey && w === 'stift') { o.beiHandlung({ art: 'werkzeug', werkzeug: 'akzent', spur: zeilen[iz].spur, spalte: i }); return; }
    if (w !== 'stift' && w !== 'radierer') { o.beiHandlung({ art: 'werkzeug', werkzeug: w, spur: zeilen[iz].spur, spalte: i }); return; }
    if (z?.frei && w === 'stift') { o.beiHandlung({ art: 'gesperrt' }); return; }
    const da = Boolean(z?.noteId);
    const f = feld.getBoundingClientRect();
    const mass = feld.offsetWidth / f.width;
    zug = { id: e.pointerId, iz, i, x: e.clientX, y: e.clientY, da, art: w === 'radierer' ? 'loeschen' : da ? 'offen' : 'malen',
      velocity: da ? z.velocity : 100, start: da ? z.velocity : 100, aenderungen: new Map(), mass, links: f.left, oben: f.top,
      zeilenLagen: zeilen.map((r) => { const q = r.reihe.getBoundingClientRect(); return [q.top, q.bottom]; }) };
    gitter.setPointerCapture(e.pointerId);
    feld.dataset.zieht = zug.art;
    if (zug.art === 'malen') {
      merkeAenderung(iz, i, { velocity: 100 });
      zeigeVorschau(iz, i, 100);
      o.beiHandlung({ art: 'anspielen', spur: zeilen[iz].spur, staerke: 100 });
    } else if (zug.art === 'loeschen' && da) { merkeAenderung(iz, i, { weg: true }); zeigeVorschau(iz, i, 0); }
  }, s);

  gitter.addEventListener('pointermove', (e) => {
    if (!zug || e.pointerId !== zug.id) return;
    if (e.buttons === 0 && e.pointerType === 'mouse') { ende(true); return; }
    if (!lagen.length) return;
    const x = (e.clientX - zug.links) * zug.mass;
    let i = lagen.findIndex((l) => x >= l.x && x < l.x + l.b + 4);
    if (i < 0) i = x < lagen[0].x ? 0 : zug.i;
    if (!standAt(zug.iz, i)) i = zug.i;
    let iz = zug.iz;
    if (o.matrix) {
      const q = zug.zeilenLagen.findIndex(([a, b]) => e.clientY >= a && e.clientY < b);
      if (q >= 0) iz = q;
    }
    const hoch = (zug.y - e.clientY) * zug.mass;
    if (zug.art === 'offen') {
      if (!o.matrix && Math.abs(hoch) >= 4 && i === zug.i) zug.art = 'anschlag';
      else if (i !== zug.i || iz !== zug.iz) { zug.art = 'loeschen'; merkeAenderung(zug.iz, zug.i, { weg: true }); zeigeVorschau(zug.iz, zug.i, 0); }
      else return;
      feld.dataset.zieht = zug.art;
    }
    if (!o.matrix && zug.art !== 'loeschen' && (zug.art === 'anschlag' || Math.abs(hoch) >= 4)) {
      zug.velocity = anschlagNach(zug.start, hoch - Math.sign(hoch) * 4, e.shiftKey);
      zeigeZahl(iz, i, zug.velocity, (e.clientY - zug.oben) * zug.mass);
    }
    // Schnelle Züge überspringen Zellen: alle dazwischen mitnehmen.
    const von = zug.letzte ?? zug.i;
    const schritt = Math.sign(i - von) || 1;
    for (let q = von; ; q += schritt) {
      const z = standAt(iz, q);
      if (z && !(z.frei && zug.art !== 'loeschen')) {
        if (zug.art === 'loeschen') { if (z.noteId) { merkeAenderung(iz, q, { weg: true }); zeigeVorschau(iz, q, 0); } }
        else if (zug.art === 'malen' || z.noteId) { merkeAenderung(iz, q, { velocity: zug.velocity }); zeigeVorschau(iz, q, zug.velocity); }
      }
      if (q === i) break;
    }
    zug.letzte = i;
    if (o.matrix) zug.iz = iz;
  }, s);

  function ende(uebernehmen) {
    if (!zug) return;
    const z = zug;
    zug = null;
    delete feld.dataset.zieht;
    anschlagZahl.hidden = true;
    if (gitter.hasPointerCapture(z.id)) gitter.releasePointerCapture(z.id);
    if (uebernehmen && z.art === 'offen') z.aenderungen.set('x', { spur: zeilen[z.iz].spur, spalte: z.i, weg: true });
    if (uebernehmen && z.aenderungen.size) o.beiHandlung({ art: 'zug', aenderungen: [...z.aenderungen.values()] });
    // Vorschau weg: Es gilt, was die Noten sagen (schon mit der Vorwegnahme des Schreibwegs).
    for (const marke of z.aenderungen.keys()) {
      const [iz, i] = marke.split('|').map(Number);
      const x = zeilen[iz]?.zellen[i];
      if (x) x.stand = '';
    }
    o.auffrischen();
  }
  gitter.addEventListener('pointerup', (e) => { if (zug?.id === e.pointerId) ende(true); }, s);
  gitter.addEventListener('pointercancel', () => ende(false), s);
  gitter.addEventListener('lostpointercapture', (e) => { if (zug?.id === e.pointerId) ende(false); }, s);
  globalThis.addEventListener?.('blur', () => ende(false), s);
  gitter.addEventListener('contextmenu', (e) => {
    const el = zelleVon(e);
    if (!el?.dataset.spur || el.disabled) return;
    e.preventDefault();
    setzeFokus(Number(el.dataset.zeile), Number(el.dataset.spalte), true);
    o.beiHandlung({ art: 'menue', spur: el.dataset.spur, spalte: Number(el.dataset.spalte), x: e.clientX, y: e.clientY, zelle: el });
  }, s);

  // ── Tasten ─────────────────────────────────────────────────────────────────────────────────────
  function setzeFokus(iz, i, wirklich) {
    const alt = zeilen[fokus.zeile]?.zellen[fokus.spalte];
    if (alt) alt.el.tabIndex = -1;
    fokus = { zeile: Math.max(0, Math.min(zeilen.length - 1, iz)), spalte: Math.max(0, Math.min(spalten - 1, i)) };
    const neu = zeilen[fokus.zeile].zellen[fokus.spalte].el;
    neu.tabIndex = 0;
    if (wirklich) neu.focus({ preventScroll: true });
  }
  gitter.addEventListener('keydown', (e) => {
    const el = zelleVon(e);
    if (!el) return;
    if (e.key === 'Escape' && zug) { e.preventDefault(); e.stopPropagation(); ende(false); return; }
    if (e.altKey || e.metaKey) return;
    const akz = el.classList.contains('tz-akzent');
    const i = Number(el.dataset.spalte);
    const iz = akz ? 0 : Number(el.dataset.zeile);
    const spur = zeilen[iz].spur;
    let ja = true;
    if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') {
      const r = e.key === 'ArrowRight' ? 1 : -1;
      if (e.ctrlKey) o.beiHandlung({ art: 'takt', richtung: r });
      else setzeFokus(iz, i + r, true);
    } else if (e.key === 'Home') setzeFokus(iz, 0, true);
    else if (e.key === 'End') setzeFokus(iz, spalten - 1, true);
    else if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      const r = e.key === 'ArrowDown' ? 1 : -1;
      const z = standAt(iz, i);
      if (e.shiftKey && z?.noteId && !z.frei) o.beiHandlung({ art: 'zug', aenderungen: [{ spur, spalte: i, velocity: Math.min(VOLL, Math.max(1, z.velocity - r * 8)) }] });
      else if (o.matrix) setzeFokus(iz + r, i, true);
      else o.beiHandlung({ art: 'zeile', richtung: r });
    } else if (e.key === 'Enter') {
      if (!e.repeat) o.beiHandlung(akz ? { art: 'akzentZeile', spalte: i } : { art: 'werkzeug', werkzeug: o.werkzeug(), spur, spalte: i });
    } else if (e.key === 'Delete' || e.key === 'Backspace') o.beiHandlung({ art: 'werkzeug', werkzeug: 'radierer', spur, spalte: i });
    else if ((e.key === 'x' || e.key === 'X') && !e.ctrlKey) o.beiHandlung({ art: 'werkzeug', werkzeug: 'akzent', spur, spalte: i });
    else if (e.key === 'ContextMenu' || (e.key === 'F10' && e.shiftKey)) {
      const r = el.getBoundingClientRect();
      o.beiHandlung({ art: 'menue', spur, spalte: i, x: r.left + r.width / 2, y: r.bottom, zelle: el });
    } else ja = false;
    if (ja) { e.preventDefault(); e.stopPropagation(); }
  }, s);

  return {
    element: feld,
    /** Neue Zellen: `zeilen[spur]` und `akzent` mit einer Zelle je Spalte (`null` hinter dem Musterende). */
    zeige(neu) {
      stand = neu;
      spalten = neu.spalten;
      vonTakt = neu.vonTakt;
      if (zug) return;
      zeichne();
    },
    /** `klingt(note)`: ob eine Note mit Chance oder Runde jetzt dran ist. */
    laufpunkt(spalte, klingt = () => true) {
      if (spalte === laufSpalte) return;
      laufSpalte = spalte;
      setzeLauf();
      if (spalte === null || globalThis.matchMedia?.('(prefers-reduced-motion: reduce)').matches) return;
      // Der getroffene Schlag leuchtet auf und kühlt bis zu der Deckkraft ab, die im Stilblatt steht: im Dunkeln und bei einer
      // Note mit Chance die Farbe selbst. Auf hellen Tasten und an einem Akzent steht sie schon voll, dort ist es der weiße Rand.
      const kuehlt = { duration: 260, easing: 'ease-out' }, hell = document.documentElement.dataset.thema === 'hell';
      for (const r of zeilen) {
        const x = r.zellen[spalte], lose = stand.zeilen[r.spur]?.[spalte]?.zufall;
        if (x && (x.el.dataset.stand === 'an' || x.el.dataset.stand === 'akzent') && (!lose || klingt(lose))) {
          const voll = hell || x.el.dataset.stand === 'akzent';
          if (lose || !voll) x.licht.animate([{ opacity: 1, offset: 0 }], kuehlt);
          if (voll) x.licht.animate([{ opacity: 1, offset: 0 }], { ...kuehlt, pseudoElement: '::after' });
        }
      }
    },
    fokusSpalte: () => fokus.spalte,
    fokusAuf(i, wirklich = false) { if (zeilen.length) setzeFokus(fokus.zeile, i, wirklich); },
    fokus() { zeilen[fokus.zeile]?.zellen[fokus.spalte]?.el.focus({ preventScroll: true }); },
    zerstoere() { ac.abort(); groesse.disconnect(); feld.remove(); },
  };
}

/**
 * Schläge als Blöcke auf ganzen Gerätepixeln: so hoch wie ihr Anschlag, so breit wie zwei Schritte, aber nie bis an den nächsten heran.
 * So steht eine Kick satt da, und eine dichte Hi-Hat bleibt ein Kamm.
 * @param {number} b
 * @param {number} h der Platz für alle Schritte
 * @returns {[number, number, number, number][]} je Schlag x, y, Breite und Höhe
 */
export function schlagBloecke(anschlaege, b, h) {
  const n = anschlaege.length, je = b / Math.max(1, n), bloecke = [];
  for (let i = n - 1, naechster = n; i >= 0; i -= 1) {
    if (!anschlaege[i]) continue;
    const x = Math.round(i * je), hoch = Math.max(2, Math.round(h * Math.min(VOLL, anschlaege[i]) / VOLL));
    bloecke.push([x, h - hoch, Math.max(1, Math.round(Math.min(i + 2, naechster) * je) - x - 1), hoch]);
    naechster = i;
  }
  return bloecke;
}
/**
 * Malt das Taktband auf `b` mal `h` Gerätepixel: ein Strich je Takt, jeder vierte kräftiger, darauf die Blöcke. Über ihnen bleibt Platz
 * für den Kopf.
 * @param {{ schlaege: ArrayLike<number>, takte: number, farbe: string, grau: string }} o
 */
export function maleTaktband(k, b, h, { schlaege, takte, farbe, grau }) {
  const oben = Math.round(0.2 * h);
  k.fillStyle = grau;
  for (let t = 1; t < takte; t += 1) { k.globalAlpha = t % 4 ? 0.22 : 0.5; k.fillRect(Math.round(t * b / takte), 0, 1, h); }
  k.globalAlpha = 1;
  k.fillStyle = farbe;
  for (const [x, y, w, hoch] of schlagBloecke(schlaege, b, h - oben)) k.fillRect(x, oben + y, w, hoch);
}

/**
 * Das Taktband: die gewählte Trommel über das ganze Muster, je Schlag ein Block in der Farbe des Geräts. Klick oder Zug springt.
 * @param {{ beiWahl: (takt: number) => void }} o
 */
export function erstelleTaktband(eltern, o) {
  const band = document.createElement('div');
  band.className = 'tz-band';
  band.setAttribute('role', 'slider');
  band.setAttribute('aria-label', 'Takt im Muster');
  band.tabIndex = 0;
  const leinwand = document.createElement('canvas');
  const fenster = document.createElement('span');
  fenster.className = 'tz-band-fenster';
  const kopf = document.createElement('span');
  kopf.className = 'tz-band-kopf';
  kopf.hidden = true;
  band.append(leinwand, fenster, kopf);
  eltern.append(band);
  const ac = new AbortController();
  const s = { signal: ac.signal };
  let schlaege = [];
  let takte = 1;
  let von = 1;
  let imBlick = 1;
  let farbe = '';
  let breite = 0;
  let h = 0;
  let laufTakt = null;
  let laufSchritt = 1;
  let bild = 0;
  const schiebeKopf = schieber(kopf);
  const male = () => {
    bild = 0;
    if (!breite || !h) return;
    const d = devicePixelRatio || 1;
    leinwand.width = Math.round(breite * d);
    leinwand.height = Math.round(h * d);
    maleTaktband(leinwand.getContext('2d'), leinwand.width, leinwand.height, { schlaege, takte, farbe, grau: getComputedStyle(band).color });
  };
  const lageSetzen = () => {
    const tb = breite / takte;
    fenster.style.transform = `translateX(${((von - 1) * tb).toFixed(1)}px)`;
    fenster.style.width = `${Math.max(6, imBlick * tb).toFixed(1)}px`;
    kopfSetzen();
  };
  function kopfSetzen() {
    if (kopf.hidden !== (laufTakt === null)) kopf.hidden = laufTakt === null;
    if (laufTakt !== null) schiebeKopf((laufTakt - 1 + (laufSchritt - 1) / JE_TAKT) * breite / takte);
  }
  // Gemalt wird gleich hier: Das Layout steht, und das Bild ist noch dasselbe.
  const groesse = new ResizeObserver(([e]) => { ({ width: breite, height: h } = e.contentRect); if (bild) cancelAnimationFrame(bild); male(); lageSetzen(); });
  groesse.observe(band);
  const taktBei = (e) => { const r = band.getBoundingClientRect(); return Math.min(takte, Math.max(1, Math.floor((e.clientX - r.left) / Math.max(1, r.width) * takte) + 1)); };
  band.addEventListener('pointerdown', (e) => { if (e.button === 0) { band.setPointerCapture(e.pointerId); o.beiWahl(taktBei(e)); } }, s);
  band.addEventListener('pointermove', (e) => { if (band.hasPointerCapture(e.pointerId)) o.beiWahl(taktBei(e)); }, s);
  band.addEventListener('keydown', (e) => {
    const r = { ArrowRight: imBlick, ArrowLeft: -imBlick, PageDown: 8, PageUp: -8, Home: -takte, End: takte }[e.key];
    if (!r) return;
    e.preventDefault(); e.stopPropagation();
    o.beiWahl(Math.min(takte, Math.max(1, von + r)));
  }, s);
  return {
    element: band,
    zeige(neu) {
      const gleich = schlaege === neu.schlaege && takte === neu.takte && farbe === neu.farbe;
      ({ schlaege, takte, von, imBlick, farbe } = neu);
      band.setAttribute('aria-valuemin', '1');
      band.setAttribute('aria-valuemax', String(takte));
      band.setAttribute('aria-valuenow', String(von));
      band.setAttribute('aria-valuetext', `Takt ${von} von ${takte}`);
      if (!gleich && !bild) bild = requestAnimationFrame(male);
      lageSetzen();
    },
    /** Der Kopf geht mit jedem Schritt weiter; `t` ist `null`, wenn das Stück steht. */
    lauf(t, schritt) { if (t !== laufTakt || schritt !== laufSchritt) { laufTakt = t; laufSchritt = schritt; kopfSetzen(); } },
    zerstoere() { ac.abort(); groesse.disconnect(); if (bild) cancelAnimationFrame(bild); band.remove(); },
  };
}
