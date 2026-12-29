// Die Klaviatur unter dem Gerätefenster: mit Maus, Finger oder Rechnertastatur. Tonale Geräte bekommen Klaviertasten, Trommelgeräte eine
// Fläche je Trommel.
import { schlagWort } from '../programm/js/schlag-name.js';

const REIHE = ['KeyA', 'KeyW', 'KeyS', 'KeyE', 'KeyD', 'KeyF', 'KeyT', 'KeyG', 'KeyY', 'KeyH', 'KeyU', 'KeyJ', 'KeyK', 'KeyO', 'KeyL', 'KeyP', 'Semicolon'];
const FLAECHEN = ['KeyA', 'KeyS', 'KeyD', 'KeyF', 'KeyG', 'KeyH', 'KeyJ', 'KeyK', 'KeyL', 'KeyW', 'KeyE', 'KeyR'];
const SCHWARZ = [1, 3, 6, 8, 10];
const el = (name, klasse, text) => { const e = document.createElement(name); if (klasse) e.className = klasse; if (text) e.textContent = text; return e; };

const DEUTSCH = document.documentElement.lang !== 'en', TON = DEUTSCH ? ['C', 'Cis', 'D', 'Dis', 'E', 'F', 'Fis', 'G', 'Gis', 'A', 'Ais', 'H'] : ['C', 'C sharp', 'D', 'D sharp', 'E', 'F', 'F sharp', 'G', 'G sharp', 'A', 'A sharp', 'B'];

export function erstelleTasten(wirt, { an, ab }) {
  let art = null, spuren = [], hoehen = [], noten = [], platz = new Map(), hell = new Set();
  const gehalten = new Map();                  // „p3“ (Zeiger) oder „KeyA“ → { spur, ton, taste }
  const hoerer = new Set();

  /** Nicht jeder Browser sagt es; dann gilt auf der deutschen Seite die deutsche Tastatur. */
  const OHNE_KARTE = DEUTSCH ? { KeyY: 'Z', Semicolon: 'Ö' } : { Semicolon: ';' };
  const buchstabe = (code) => karte?.get(code)?.toUpperCase() ?? OHNE_KARTE[code] ?? (code.startsWith('Key') ? code.slice(3) : '');
  let karte = null;
  navigator.keyboard?.getLayoutMap?.().then((k) => { karte = k; if (art) baue(); }, () => {});

  function druecke(wer, taste, staerke = 100) {
    if (!taste) return;
    const spur = Number(taste.dataset.spur), ton = Number(taste.dataset.ton);
    const vorher = gehalten.get(wer);
    if (vorher?.taste === taste) return;
    loese(wer);
    gehalten.set(wer, { spur, ton, taste });
    taste.dataset.gedrueckt = 'true';
    an(spur, ton, staerke);
    for (const f of hoerer) f({ pitch: ton, umschalt: false });
  }
  function loese(wer) {
    const g = gehalten.get(wer);
    if (!g) return;
    gehalten.delete(wer);
    if (![...gehalten.values()].some((x) => x.taste === g.taste)) delete g.taste.dataset.gedrueckt;
    ab(g.spur, g.ton);
  }
  function alleLos() { for (const wer of [...gehalten.keys()]) loese(wer); }

  /** So viele Halbtöne zeigt sie: Eine Taste soll breiter sein als ein Finger. */
  const umfang = () => (wirt.clientWidth < 640 ? 12 : wirt.clientWidth < 1100 ? 24 : 36);
  /** Das C ganz links: Von dort aus sind die meisten Noten des Geräts zu sehen, dann möglichst wenige Tasten, die es nicht spielt, dann liegen sie mittig. */
  function links(r, weit) {
    const mitte = hoehen.length ? hoehen.reduce((s, h) => s + h, 0) / hoehen.length : r.spur.rootNote + 6;
    let bestes = 48, rang = -Infinity;
    for (let c = 12; c <= 96; c += 12) {
      if (c + weit < r.tonVon || c > r.tonBis) continue;
      const tot = Math.max(0, r.tonVon - c) + Math.max(0, c + weit - r.tonBis), wert = 1000 * hoehen.filter((h) => h >= c && h <= c + weit).length - 3 * tot - Math.abs(c + weit / 2 - mitte);
      if (wert > rang) { rang = wert; bestes = c; }
    }
    return bestes;
  }
  function baue() {
    alleLos();
    const trommel = art.rollen.length > 1;
    wirt.dataset.art = trommel ? 'flaechen' : 'klavier';
    wirt.dataset.eigene = String(trommel && art.familie === 'trommeln');   // hat im eigenen Fenster Tasten zum Draufhauen
    const teile = [];
    if (trommel) {
      art.rollen.forEach((r, i) => {
        const t = el('button', 'ta-flaeche'); t.type = 'button'; t.tabIndex = -1;
        t.append(el('b', '', schlagWort(r.anzeigename)), el('kbd', '', FLAECHEN[i] ? buchstabe(FLAECHEN[i]) : ''));
        Object.assign(t.dataset, { spur: spuren[i], ton: r.spur.noteMode === 'oneShot' ? 36 : r.spur.rootNote, code: FLAECHEN[i] ?? '' });
        teile.push(t);
      });
    } else {
      const r = art.rollen[0], weit = umfang(), ab = links(r, weit), weiss = [], bis = ab + weit;
      for (let ton = ab; ton <= bis; ton += 1) {
        const schwarz = SCHWARZ.includes(ton % 12), t = el('button', schwarz ? 'ta-schwarz' : 'ta-weiss'), code = REIHE[ton - ab];
        t.type = 'button'; t.tabIndex = -1;
        if (!schwarz) weiss.push(t);
        t.style.setProperty('--platz', schwarz ? weiss.length : weiss.length - 1);
        if (ton % 12 === 0) t.append(el('b', '', `C${ton / 12 - 1}`));
        if (code) t.append(el('kbd', '', buchstabe(code)));
        t.setAttribute('aria-label', `${TON[ton % 12]} ${Math.floor(ton / 12) - 1}`);
        Object.assign(t.dataset, { spur: spuren[0], ton, code: code ?? '' });
        t.disabled = ton < r.tonVon || ton > r.tonBis;
        teile.push(t);
      }
      wirt.style.setProperty('--weisse', weiss.length);
    }
    wirt.replaceChildren(...teile);
    platz = new Map(teile.map((t) => [`${t.dataset.spur}/${t.dataset.ton}`, t]));
    hell = new Set();
  }

  const unter = (e) => { const t = document.elementFromPoint(e.clientX, e.clientY)?.closest?.('[data-ton]'); return t && wirt.contains(t) && !t.disabled ? t : null; };
  const staerkeBei = (t, e) => { const r = t.getBoundingClientRect(); return Math.round(70 + 50 * Math.min(1, Math.max(0, (e.clientY - r.top) / r.height))); };
  wirt.addEventListener('pointerdown', (e) => {
    const t = unter(e);
    if (!t || (e.pointerType === 'mouse' && e.button !== 0)) return;
    e.preventDefault();
    wirt.setPointerCapture(e.pointerId);
    druecke(`p${e.pointerId}`, t, staerkeBei(t, e));
  });
  wirt.addEventListener('pointermove', (e) => {
    if (!wirt.hasPointerCapture(e.pointerId)) return;
    const t = unter(e);
    if (t) druecke(`p${e.pointerId}`, t, staerkeBei(t, e)); else loese(`p${e.pointerId}`);
  });
  for (const w of ['pointerup', 'pointercancel', 'lostpointercapture']) wirt.addEventListener(w, (e) => loese(`p${e.pointerId}`));

  // Ein Druck ohne Zeiger (Vorleseprogramm): kurz anspielen.
  wirt.addEventListener('click', (e) => { const t = e.detail === 0 && e.target.closest?.('[data-ton]'); if (t) { druecke('klick', t); setTimeout(() => loese('klick'), 350); } });

  const tippt = (e) => e.target.closest?.('textarea, select, input:not([type="range"]), [contenteditable]');
  document.addEventListener('keydown', (e) => {
    if (e.defaultPrevented || e.repeat || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey || tippt(e) || !art || !wirt.clientWidth) return;
    const t = e.code && wirt.querySelector(`[data-code="${e.code}"]:not(:disabled)`);
    if (t) { druecke(e.code, t); e.preventDefault(); }
  });
  document.addEventListener('keyup', (e) => loese(e.code));
  addEventListener('blur', alleLos);
  let gebaut = 0;
  new ResizeObserver(() => { const neu = umfang(); if (gebaut && neu !== gebaut && art && wirt.clientWidth) baue(); gebaut = neu; }).observe(wirt);

  return {
    /** Stellt die Tasten auf ein Gerät ein. `neueHoehen`: die Tonhöhen, die es im Stück spielt. */
    zeige(neu, neueSpuren, neueHoehen) {
      art = neu; spuren = neueSpuren; hoehen = neueHoehen; noten = [];
      wirt.dataset.familie = art.farbe.replace('familie-', '');
      baue();
    },
    /** Lässt alles los, was jemand hält. */
    los: alleLos,
    /** Die Noten des Musters auf den Spuren dieses Geräts (`ids`, in der Reihenfolge seiner Rollen). */
    muster(liste, ids) {
      const nr = new Map(ids.map((id, i) => [id, spuren[i]]));
      noten = liste.filter((n) => nr.has(n.trackId)).map((n) => ({ ab: n.start.tick, bis: n.start.tick + Math.max(110, n.mode === 'oneShot' ? 170 : n.duration.tick - 20), wo: `${nr.get(n.trackId)}/${n.pitch}` }));
    },
    /** Lässt leuchten, was an dieser Stelle klingt. */
    leuchte(tick, laeuft) {
      const jetzt = new Set();
      if (laeuft) for (const n of noten) if (n.ab <= tick && tick < n.bis) { const t = platz.get(n.wo); if (t) jetzt.add(t); }
      for (const t of hell) if (!jetzt.has(t)) delete t.dataset.spielt;
      for (const t of jetzt) if (!hell.has(t)) t.dataset.spielt = '';
      hell = jetzt;
    },
    abonniere(fn) { hoerer.add(fn); return () => hoerer.delete(fn); },
  };
}
