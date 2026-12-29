// Das Griffbrett: Live-Effekte, die wirken, solange man sie hält, immer im Takt.
//
// Eine Fläche, zwei Orte: im Studio als Reiter des Docks (die Summe des Sequenzers), im Pult als Leiste am unteren Rand (die
// Summe aller Decks), zu als Vorgabe.
import { clubfilterFeld } from './clubfilter-feld.js';
import { dropAn, dropFlaeche } from './drop-flaeche.js';
import { dockReiterAnmelden } from './seq-dock-register.js';
import { GRIFFE, TORE, feldUnter, griffUmriss, staerkeBei, torPfad } from './griffbrett-bild.js';
import { begleite, laufband } from './laufband.js';
import { griffHalten, griffLoesen, neueId } from './protocol.js';
import { symbol } from './symbole.js';
import { beobachteEreignisse, sendeBefehl } from './websocket.js';

const SCHLUESSEL = 'hades-griffbrett';
const SVG = 'http://www.w3.org/2000/svg';
const BILD_B = 120;
const BILD_H = 48;
const EINSAETZE = [
  { start: 'sofort', name: 'Sofort', hinweis: 'Einsatz: mit dem Finger' },
  { start: 'schlag', name: 'Schlag\u2060', hinweis: 'Einsatz: auf dem nächsten Schlag' },
  { start: 'takt', name: 'Eins', hinweis: 'Einsatz: auf der nächsten Eins' },
];
/** So lange zählt nach dem Loslassen die Hand und nicht der Bericht, der noch unterwegs ist. */
const NACHLAUF_MS = 260;
/** Ab so viel Weg ist es ein Zug und kein Druck. */
const TOT_PX = 4;

const merk = (() => {
  const leer = { muster: 0, start: 'sofort', offen: false, staerke: {} };
  try { return { ...leer, ...JSON.parse(localStorage.getItem(SCHLUESSEL) || '{}') }; } catch { return leer; }
})();
if (!TORE[merk.muster]) merk.muster = 0;
if (!EINSAETZE.some((e) => e.start === merk.start)) merk.start = 'sofort';
const merken = () => { try { localStorage.setItem(SCHLUESSEL, JSON.stringify(merk)); } catch { /* privater Modus */ } };

const el = (tag, klasse, text) => {
  const e = document.createElement(tag);
  if (klasse) e.className = klasse;
  if (text !== undefined) e.textContent = text;
  return e;
};
function bildVon(pfad, breite, hoch, klasse) {
  const svg = document.createElementNS(SVG, 'svg');
  svg.setAttribute('viewBox', `0 0 ${breite} ${hoch}`);
  svg.setAttribute('preserveAspectRatio', 'none');
  svg.setAttribute('aria-hidden', 'true');
  svg.setAttribute('class', klasse);
  const p = document.createElementNS(SVG, 'path');
  p.setAttribute('d', pfad);
  svg.append(p);
  return svg;
}
const tastenwort = (code) => code.replace('Digit', '').replace('Key', '');

const bretter = new Set();
beobachteEreignisse((ereignis) => {
  if (ereignis?.type === 'status') for (const b of bretter) b.zeige(ereignis.griffe);
  return false;
});

/**
 * 1 bis 8 schlagen im Brett Griffe an (`data-eigene-ziffern`, tastenrecht.js). Nur während die Hand den Drop hält, wählen sie auch hier
 * das Muster, das mit ihm einschlägt. Gibt die Abmeldung zurück.
 */
export function ziffernRegeln(wurzel, drop) {
  const regle = () => {
    const eigene = !drop.haelt();
    if (eigene === ('eigeneZiffern' in wurzel.dataset)) return;
    if (eigene) wurzel.dataset.eigeneZiffern = ''; else delete wurzel.dataset.eigeneZiffern;
  };
  regle();
  return drop.beiStand(regle);
}

/**
 * Baut ein Brett.
 * @param {HTMLElement} ziel
 * @param {'studio'|'pult'} ort
 * @param {(befehl: object) => unknown} sende
 * @param {object} [studio] das Objekt aus `seq-dock.js`; mit ihm steht das Band der Summe über der Fläche
 */
export function griffbrettBauen(ziel, ort, sende = sendeBefehl, studio = null) {
  const wurzel = el('section', 'griffbrett'), platte = el('div', 'griff-platte');
  wurzel.dataset.ort = ort;
  wurzel.dataset.eigeneZiffern = ''; // 1 bis 8 schlagen hier Griffe an, statt das Muster zu wechseln (tastenrecht.js)
  wurzel.setAttribute('aria-label', ort === 'studio' ? 'Griffe auf den Beat' : 'Griffe auf die Summe des Pults');
  // Ganz links fährt der Clubfilter über alles außer der Kick: mit der Maus im Bild, die Griffe unter der anderen Hand.
  const feld = ort === 'studio' && studio ? clubfilterFeld(wurzel, studio) : null;
  wurzel.append(platte);

  /** @type {Map<string, any>} In der Reihenfolge der Fläche. */
  const griffe = new Map();
  const drop = dropAn(ort);
  const ziffernWeg = ort === 'studio' ? ziffernRegeln(wurzel, drop) : null; // am Pult gibt es keine Muster
  let rasten = false;

  const druck = (g) => griffHalten(neueId(), ort, g.def.griff, g.staerke, {
    start: merk.start, muster: g.def.griff === 'takttor' ? merk.muster + 1 : undefined, // am Draht gezählt 1 bis 8
  });
  const zeigeStaerke = (g) => {
    g.pegel.style.transform = `translateY(${((1 - g.staerke) * 100).toFixed(1)}%)`;
    const prozent = Math.round(g.staerke * 100);
    g.zahl.textContent = `${prozent} %`; g.zahl.dataset.voll = String(prozent === 100);
  };
  function zeigeAn(g, an) {
    if (g.an === an) return;
    g.an = an;
    g.knopf.dataset.an = String(an);
    g.knopf.setAttribute('aria-pressed', String(an));
  }
  function halte(g) {
    if (sende(druck(g)) === false) return;
    g.hand = true;
    zeigeAn(g, true);
  }
  function loese(g) {
    g.hand = false;
    g.losUm = performance.now();
    sende(griffLoesen(neueId(), ort, g.def.griff));
    zeigeAn(g, false);
  }
  const haeltEtwas = () => drop.haelt() || drop.lage() !== 'ruht' || [...griffe.values()].some((g) => g.an);
  function allesLos() {
    drop.abbrechen();
    for (const g of griffe.values()) { g.hand = false; g.losUm = performance.now(); zeigeAn(g, false); }
    sende(griffLoesen(neueId(), ort));
  }
  const wechsle = (g) => (g.an ? loese(g) : halte(g));

  let bild = 0;
  function staerke(g, wert) {
    if (wert === g.staerke) return;
    g.staerke = wert;
    merk.staerke[g.def.griff] = Math.round(wert * 100) / 100;
    zeigeStaerke(g);
    nachsenden(g);
  }
  // Höchstens ein Befehl je Bild und Griff, immer mit dem letzten Wert.
  function nachsenden(g) {
    g.offen = true;
    if (!bild) bild = requestAnimationFrame(() => {
      bild = 0;
      for (const h of griffe.values()) { if (h.offen && h.an) sende(druck(h)); h.offen = false; }
    });
  }

  function taste(def) {
    const knopf = el('button', 'griff-taste');
    knopf.type = 'button';
    knopf.dataset.griff = def.griff;
    knopf.dataset.an = 'false';
    knopf.setAttribute('aria-pressed', 'false');
    knopf.setAttribute('aria-label', `${def.lang}, halten`);
    knopf.title = `${def.lang} (Taste ${tastenwort(def.taste)})`;
    const zeile = el('span', 'griff-zeile'), zahl = el('span', 'griff-zahl'), schau = el('span', 'griff-bild');
    const bahn = el('span', 'griff-bahn'), pegel = el('i', 'griff-pegel');
    zeile.append(el('span', 'griff-name', def.name));
    if (def.griff === 'takttor') {
      TORE.forEach((t, i) => { const f = el('span', 'griff-torfeld'); f.append(bildVon(torPfad(i, 32, 24), 32, 24, 'griff-torbild')); schau.append(f); });
    } else schau.append(bildVon(griffUmriss(def, BILD_B, BILD_H), BILD_B, BILD_H, 'griff-welle'));
    bahn.append(pegel, zahl);
    knopf.append(zeile, schau, el('kbd', 'griff-tastenwort', tastenwort(def.taste)), bahn);
    const gemerkt = Number(merk.staerke[def.griff]);
    const g = { def, knopf, schau, bahn, pegel, zahl, staerke: gemerkt >= 0.05 && gemerkt <= 1 ? gemerkt : 1, an: false, hand: false, offen: false, losUm: 0 };
    griffe.set(def.griff, g);
    zeigeStaerke(g);
    // Ein Klick ohne Zeiger (Sprachausgabe) schaltet um.
    knopf.addEventListener('click', (e) => { if (e.detail === 0 && !e.pointerType) wechsle(g); });
    return g;
  }

  // ── Die Fläche ──────────────────────────────────────────────────────────────────────────────────────────────────
  const flaeche = el('div', 'griff-flaeche');
  for (const name of ['stottern', 'band', 'tor', 'form']) {
    const reihe = el('div', `griff-gruppe griff-${name}`);
    if (name === 'stottern') reihe.append(el('span', 'griff-gruppenname', 'Stottern'));
    reihe.append(...GRIFFE.filter((d) => d.gruppe === name).map((d) => taste(d).knopf));
    flaeche.append(reihe);
  }
  const tor = griffe.get('takttor');
  const zeigeTor = () => {
    [...tor.schau.children].forEach((f, i) => { f.dataset.an = String(i === merk.muster); });
    tor.bahn.style.setProperty('--tor', String(merk.muster));
    tor.knopf.title = `Takttor: ${TORE[merk.muster].name} (Taste ${tastenwort(tor.def.taste)})`;
  };

  /** Die Maße aller Spalten, einmal je Druck gelesen. */
  const spalten = () => [...griffe.values()].map((g) => {
    const r = g.knopf.getBoundingClientRect(), b = g.bahn.getBoundingClientRect();
    return { g, links: r.left, rechts: r.right, oben: b.top, hoch: b.height };
  });
  const spalteUnter = (liste, x) => liste.find((s) => x < s.rechts) ?? liste.at(-1);
  /** Die Stelle im Takttor wählt das Muster. */
  function musterUnter(s, x) {
    if (s.g !== tor) return;
    const i = feldUnter(x, s.links, s.rechts - s.links, TORE.length);
    if (i === merk.muster) return;
    merk.muster = i;
    for (const b of bretter) b.wahl();
    if (tor.an) nachsenden(tor);
  }
  const zuege = new Map();
  flaeche.addEventListener('pointerdown', (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    try { flaeche.setPointerCapture(e.pointerId); } catch { /* Zeiger schon weg */ }
    const liste = spalten(), s = spalteUnter(liste, e.clientX), g = s.g;
    zuege.set(e.pointerId, { liste, g, x: e.clientX, y: e.clientY, war: g.an, zieht: false, gemerkt: g.staerke });
    flaeche.dataset.zeiger = 'true';
    musterUnter(s, e.clientX);
    // Auf der Bahn gilt die Höhe des Fingers, auf dem Bild die gemerkte Stärke.
    if (!g.an) { if (e.clientY >= s.oben) staerke(g, staerkeBei(e.clientY, s.oben, s.hoch)); halte(g); }
    g.knopf.focus({ preventScroll: true });
  });
  flaeche.addEventListener('pointermove', (e) => {
    const z = zuege.get(e.pointerId);
    if (!z || (!z.zieht && Math.hypot(e.clientX - z.x, e.clientY - z.y) < TOT_PX)) return;
    // Eingerastet bleibt der Zug bei seinem Griff, sonst wechselt er mit dem Finger.
    const unter = spalteUnter(z.liste, e.clientX), s = rasten ? z.liste.find((k) => k.g === z.g) : unter;
    const aufBahn = e.clientY >= s.oben || z.aufBahn;
    z.zieht = true;
    if (e.clientY >= s.oben) z.aufBahn = true;
    if (s.g !== z.g) {
      loese(z.g);
      // Was der Finger nur durchfährt, behält seine gemerkte Stärke.
      staerke(z.g, z.gemerkt);
      z.g = s.g; z.war = false; z.gemerkt = s.g.staerke;
      musterUnter(s, e.clientX);
      if (aufBahn) staerke(s.g, staerkeBei(e.clientY, s.oben, s.hoch));
      halte(s.g);
      return;
    }
    musterUnter(s, e.clientX);
    if (aufBahn) staerke(z.g, staerkeBei(e.clientY, s.oben, s.hoch));
  });
  const ende = (e) => {
    const z = zuege.get(e.pointerId);
    if (!z) return;
    zuege.delete(e.pointerId);
    merken();
    // Eingerastet: Der erste Druck hält, der zweite löst; ein Zug stellt nur die Stärke.
    if (rasten && (!z.war || z.zieht)) return;
    loese(z.g);
  };
  for (const art of ['pointerup', 'pointercancel', 'lostpointercapture']) flaeche.addEventListener(art, ende);
  flaeche.addEventListener('contextmenu', (e) => e.preventDefault());

  // ── Rechts: wann es beginnt, und das Schloss ────────────────────────────────────────────────────────────────────
  const seite = el('div', 'griff-seite'), einsatz = el('div', 'griff-einsatz');
  einsatz.setAttribute('role', 'radiogroup'); einsatz.setAttribute('aria-label', 'Einsatz');
  const wahlen = EINSAETZE.map((e) => {
    const k = el('button', 'griff-wahl', e.name);
    k.type = 'button'; k.title = e.hinweis;
    k.setAttribute('role', 'radio'); k.setAttribute('aria-label', e.hinweis);
    k.addEventListener('click', () => { merk.start = e.start; merken(); for (const b of bretter) b.wahl(); });
    einsatz.append(k);
    return k;
  });
  const zeigeEinsatz = () => wahlen.forEach((k, i) => k.setAttribute('aria-checked', String(EINSAETZE[i].start === merk.start)));
  const halten = el('button', 'griff-wahl griff-schloss');
  halten.type = 'button';
  halten.append(symbol('schloss', 14));
  halten.title = 'Einrasten: ein Druck hält, der nächste löst (Escape löst alles)';
  halten.setAttribute('aria-label', 'Einrasten');
  halten.setAttribute('aria-pressed', 'false');
  halten.addEventListener('click', () => {
    rasten = !rasten;
    halten.setAttribute('aria-pressed', String(rasten));
    drop.raste(rasten);
    if (!rasten) allesLos();
  });
  seite.append(einsatz, halten);

  let band = null;
  if (studio) {
    const wirt = el('div', 'griff-laufband');
    platte.append(wirt);
    band = laufband(wirt, studio, haeltEtwas);
  }
  const spannung = dropFlaeche(ort);
  platte.append(spannung.wurzel, flaeche, seite);

  // ── Tastatur: gilt nur, solange das Brett den Fokus hat (die Buchstaben spielen sonst die Klaviatur) ────────────
  const gehalten = new Map();
  wurzel.addEventListener('keydown', (e) => {
    delete flaeche.dataset.zeiger;
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    if (e.code === 'Escape' && haeltEtwas()) { e.preventDefault(); e.stopPropagation(); allesLos(); return; }
    const unter = griffe.get(e.target.closest?.('.griff-taste')?.dataset.griff);
    if (unter && (e.code === 'ArrowUp' || e.code === 'ArrowDown')) {
      e.preventDefault(); e.stopPropagation();
      staerke(unter, Math.min(1, Math.max(0.05, Math.round((unter.staerke + (e.code === 'ArrowUp' ? 0.05 : -0.05)) * 100) / 100)));
      merken();
      return;
    }
    let g = [...griffe.values()].find((x) => x.def.taste === e.code);
    if (!g && (e.code === 'Space' || e.code === 'Enter')) g = unter;
    if (!g) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.repeat || gehalten.has(e.code)) return;
    gehalten.set(e.code, g);
    if (rasten) wechsle(g); else halte(g);
  });
  const hoch = (e) => {
    const g = gehalten.get(e.code);
    if (!g) return;
    gehalten.delete(e.code);
    e.preventDefault();
    if (!rasten) loese(g);
  };
  const weg = () => {
    gehalten.clear();
    if (!rasten && [...griffe.values()].some((g) => g.hand)) allesLos();
  };
  addEventListener('keyup', hoch);
  addEventListener('blur', weg);

  const brett = {
    wahl() { zeigeEinsatz(); zeigeTor(); },
    zeige(g) {
      const an = g?.[ort] ?? [];
      const jetzt = performance.now();
      for (const h of griffe.values()) {
        if ((h.hand && !rasten) || jetzt - h.losUm < NACHLAUF_MS) continue;
        zeigeAn(h, an.includes(h.def.griff));
      }
    },
  };
  brett.wahl();
  bretter.add(brett);
  ziel.append(wurzel);
  return {
    wurzel,
    sichtbar(ja) { band?.sichtbar(ja); feld?.sichtbar(ja); if (!ja) weg(); },
    weg() {
      weg();
      band?.weg();
      feld?.weg();
      spannung.weg();
      ziffernWeg?.();
      bretter.delete(brett);
      removeEventListener('keyup', hoch);
      removeEventListener('blur', weg);
      wurzel.remove();
    },
  };
}

// ── Studio: ein Reiter des Docks ──────────────────────────────────────────────────────────────────────────────────
dockReiterAnmelden({
  id: 'griffe', name: 'Griffe', symbol: 'hand', reihe: 50, begleite,
  bauen: (ziel, studio) => griffbrettBauen(ziel, 'studio', studio?.sende ?? sendeBefehl, studio),
});

// ── Pult: eine Leiste am unteren Rand, geöffnet über die Hand in der Kopfleiste ───────────────────────────────────
function pultLeiste() {
  const vor = document.getElementById('einst-knopf');
  if (!vor || document.getElementById('griffe-knopf')) return;
  const knopf = el('button', 'einst-knopf griffe-knopf');
  knopf.type = 'button';
  knopf.id = 'griffe-knopf';
  knopf.title = 'Griffe: Live-Effekte auf die Summe, solange man hält';
  knopf.setAttribute('aria-label', 'Griffe');
  knopf.setAttribute('aria-expanded', 'false');
  knopf.append(symbol('hand', 16));
  vor.before(knopf);
  let leiste = null;
  let brett = null;
  const stelle = (auf, fokus) => {
    if (auf && !leiste) {
      leiste = el('div', 'griff-leiste');
      leiste.id = 'griff-leiste';
      document.body.append(leiste);
      brett = griffbrettBauen(leiste, 'pult');
      knopf.setAttribute('aria-controls', leiste.id);
    }
    if (leiste) leiste.hidden = !auf;
    if (!auf) brett?.sichtbar(false);
    knopf.setAttribute('aria-expanded', String(auf));
    merk.offen = auf;
    if (auf && fokus) leiste.querySelector('.griff-taste')?.focus({ preventScroll: true });
  };
  knopf.addEventListener('click', () => { stelle(!merk.offen, true); merken(); });
  if (merk.offen) stelle(true, false);
}
if (typeof document !== 'undefined') pultLeiste();
