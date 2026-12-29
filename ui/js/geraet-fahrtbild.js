// Das Bild einer ganzen Fahrt: Klingt sie, läuft der Kopf hindurch, und dahinter schreibt sich der gemessene
// Klang der Spur auf dieselbe Skala (`fahrt-klang.js`).
//
// Die Länge rastet beim Ziehen auf ganze Stufen; mit Alt steht sie frei in Sekunden.
import { groessenWaechter } from './dock-zug.js';
import { fahrtKlang } from './fahrt-klang.js';
import * as B from './geraet-klangbild.js';
import { ruesteGriffe } from './geraet-griff.js';
import { anteilZuWert, formatiere } from './geraet-katalog.js';
import { istVerborgen, sichtVon } from './sicht-melder.js';
import { DAUER_STUFEN, naechsteStufe } from './spielhilfe-uebergang.js';

/** So nah muss der Zeiger einem Griff sein. */
const REICHWEITE = 90;

/** Wo der Kopf zur Zeit `jetzt` (ms) in der Fahrt steht, in Sekunden: `null` vor dem Anschlag, nach seinem Ende und ohne ihn. */
export function kopfBei(anschlag, jetzt) {
  const t = anschlag ? (jetzt - anschlag.zeit) / 1000 : -1;
  return t >= 0 && t < anschlag.lang ? t : null;
}

/**
 * @param {HTMLElement} eltern
 * @param {object} o
 * @param {string} o.klangart
 * @param {number} [o.links] Anteil der Breite, der dem Feld links gehört
 * @param {(id: string) => number} o.wert wie gespeichert oder gespielt
 * @param {(id: string) => number} o.klingt dasselbe im Takt
 * @param {(id: string) => object|null} o.param
 * @param {Map<string, object>} o.jeId
 * @param {(id: string) => number} o.preset
 * @param {() => number} o.taktS
 * @param {() => string|null} o.spurId
 * @param {() => object|null} o.quelle
 * @param {() => object} o.farben die Farben des Glases (`glasFarben`)
 * @param {(id: string) => string} o.name
 * @param {() => void} [o.beiBild] je Bild: das Feld links zeichnet sich mit
 */
export function baueFahrtbild(eltern, o) {
  const { klangart, wert, klingt, param, jeId, taktS } = o;
  const ac = new AbortController();
  const anzeige = document.createElement('div');
  anzeige.className = 'gi-anzeige';
  const [unten, flaeche] = [0, 1].map(() => { const c = document.createElement('canvas'); c.setAttribute('aria-hidden', 'true'); return c; });
  const wort = document.createElement('output');
  wort.className = 'gi-hand';
  wort.setAttribute('aria-live', 'off');
  wort.hidden = true;
  anzeige.append(unten, flaeche, wort);
  eltern.append(anzeige);

  let breite = 0, hoehe = 0, uhr = 0, schlaeft = istVerborgen(eltern), hand = null, anschlag = null, fest = null, wortUhr = 0;
  const speicher = {};
  const links = () => Math.round(breite * (o.links ?? 0));
  const lage = () => { const f = o.farben(); return { ...f, farbe: f.licht, licht: f.mess, gitter: { stark: f.gitter, fein: f.fein, schrift: f.schrift }, modell: 'styx', klangart, wert: klingt, speicher, hand,
    links: links(), taktS: taktS(), fenster: fest ?? B.taktFenster(klingt('styx.timeSeconds') / taktS()) }; };

  // ── Griffe ──────────────────────────────────────────────────────────────────────────────────────────────────
  const zielY = klangart === 'fxtone' ? 'tone.startSemitones' : klangart === 'fximpact' ? 'filter.startHz' : 'filter.endHz';
  const stufen = Boolean(param('styx.timeBars'));
  const lang = stufen ? ['styx.timeBars', 'styx.timeSeconds'] : ['styx.timeSeconds'];
  const gipfel = {
    kennung: 'gipfel', ids: [...lang, zielY],
    beginn(s) {
      const f = B.fahrtGriffe(lage(), breite, hoehe);
      s.jeS = f.jeS;
      s.dauer = klingt('styx.timeSeconds');
      // Beim Bogen steht der Gipfel in der Mitte: Die Länge wächst doppelt so schnell wie sein Weg.
      s.doppelt = klangart === 'fxsweep' && Math.round(wert('styx.shape')) === 1 ? 2 : 1;
      fest = lage().fenster;
    },
    rechne(s, dx, dy, e) {
      const t = Math.max(0.05, s.dauer + s.doppelt * dx / s.jeS), p = param(zielY), hoch = Math.max(80, hoehe - 40);
      const ziel = [zielY, anteilZuWert(p, B.klemme(s.a[lang.length] + (zielY === 'tone.startSemitones' ? 1 : -1) * dy / hoch, 0, 1))];
      if (e.altKey) return [...(stufen ? [['styx.timeBars', 0]] : []), ['styx.timeSeconds', t], ziel];
      if (stufen) { const n = naechsteStufe(t / taktS()); return [['styx.timeBars', n], ['styx.timeSeconds', DAUER_STUFEN[n] * taktS()], ziel]; }
      const schritt = taktS() / 4;
      return [['styx.timeSeconds', Math.max(schritt, Math.round(t / schritt) * schritt)], ziel];
    },
    wort: () => { const t = klingt('styx.timeSeconds') / taktS(); return `${t.toLocaleString('de-DE', { maximumFractionDigits: 2 })} ${t <= 1 ? 'Takt' : 'Takte'} · ${formatiere(param(zielY), wert(zielY))}`; },
  };
  const mitte = klangart === 'fximpact' ? null : {
    kennung: 'mitte', ids: ['styx.curve'],
    beginn(s) { const f = B.fahrtGriffe(lage(), breite, hoehe); s.richtung = f.gipfel.y <= f.feld.y + f.feld.h / 2 ? 1 : -1; },
    rechne: (s, dx, dy) => [['styx.curve', B.klemme(s.w[0] + s.richtung * dy / (Math.max(80, hoehe - 40) * 0.5), -1, 1)]],
    wort: () => `${o.name('styx.curve')} ${formatiere(param('styx.curve'), wert('styx.curve'))}`,
  };
  function finde(x, y) {
    if (x < links() || !breite) return null;
    const p = B.fahrtGriffe(lage(), breite, hoehe);
    const weitG = Math.hypot(p.gipfel.x - x, (p.gipfel.y - y) * 0.5), weitM = mitte ? Math.hypot(p.mitte.x - x, p.mitte.y - y) + 2 : Infinity;
    const [g, weit] = weitM < weitG ? [mitte, weitM] : [gipfel, weitG];
    return weit <= REICHWEITE && g.ids.every((id) => jeId.has(id)) ? g : null;
  }
  function zeigeWort(text, e) {
    const r = anzeige.getBoundingClientRect(), x = e.clientX - r.left, y = e.clientY - r.top;
    wort.textContent = text;
    wort.hidden = false;
    const w = wort.offsetWidth;
    wort.style.transform = `translate(${Math.round(Math.max(4, x + 16 + w > breite - 4 ? x - w - 16 : x + 16))}px, ${Math.round(B.klemme(y - 34, 4, hoehe - 28))}px)`;
    clearTimeout(wortUhr);
  }
  const griffe = ruesteGriffe(anzeige, {
    finde, knopf: (id) => jeId.get(id), darf: () => Boolean(o.spurId()), preset: o.preset, signal: ac.signal,
    beginn(g, s, e) { hand = g.kennung; anzeige.dataset.greift = 'ja'; zeigeWort(g.wort(), e); wache(); },
    bewegt(g, s, e) { if (g.wort) zeigeWort(g.wort(), e); wache(); },
    ende() { hand = null; fest = null; delete anzeige.dataset.greift; clearTimeout(wortUhr); wortUhr = setTimeout(() => { wort.hidden = true; }, 600); wache(); },
    nah: (g) => { anzeige.dataset.greifbar = g ? 'ja' : 'nein'; },
  });

  // ── Zeichnen ────────────────────────────────────────────────────────────────────────────────────────────────
  const klang = fahrtKlang(unten, (alterMs) => { const ms = anschlag ? performance.now() - anschlag.zeit - alterMs : -1; return ms < 0 ? null : ms; });
  function male(jetzt) {
    if (!breite || !hoehe) return;
    const d = Math.min(3, globalThis.devicePixelRatio || 1), w = Math.round(breite * d), h = Math.round(hoehe * d);
    if (flaeche.width !== w || flaeche.height !== h) { flaeche.width = w; flaeche.height = h; }
    const g = flaeche.getContext('2d');
    g.setTransform(w / breite, 0, 0, h / hoehe, 0, 0);
    g.clearRect(0, 0, breite, hoehe);
    const z = lage(), f = B.fahrtGriffe(z, breite, hoehe), px = f.jeS / 1000;
    klang.stelle({ name: `${o.spurId()}/${z.fenster}`, breite, hoch: hoehe, dpr: d, tick: -f.feld.x / px, px, rgb: o.farben().mess,
      hz: (y) => B.fahrtHz(klangart, (f.feld.y + f.feld.h - y) / f.feld.h, anschlag?.note ?? 67) });
    B.maleFahrt(g, breite, hoehe, { ...z, kopf: kopfBei(anschlag, jetzt) });
  }
  function schritt(jetzt) {
    uhr = 0;
    if (schlaeft || !breite) return;
    if (anschlag && jetzt - anschlag.zeit > anschlag.lang * 1000) anschlag = null;
    o.beiBild?.();
    male(jetzt);
    if (anschlag) wache();
  }
  function wache() {
    if (uhr || schlaeft || typeof requestAnimationFrame !== 'function') return;
    uhr = requestAnimationFrame(schritt);
  }
  function hoere() { klang.hoere(schlaeft ? null : o.quelle() ?? null); }
  const messer = typeof ResizeObserver === 'function' ? groessenWaechter((liste) => {
    const r = liste[liste.length - 1].contentRect;
    breite = r.width;
    hoehe = r.height;
    // Hier steht die Größe fest, und was jetzt gemalt wird, kommt noch in dieses Bild.
    if (uhr) cancelAnimationFrame(uhr);
    schritt(performance.now());
  }) : null;
  messer?.observe(anzeige);
  const sicht = sichtVon(anzeige, eltern, (ja) => {
    schlaeft = !ja;
    hoere();
    wache();
  });

  return {
    element: anzeige, wache, hoere,
    kopf: () => kopfBei(anschlag, performance.now()),
    /** Die Fahrt klingt: `lang` Sekunden im Ganzen, `seit` davon schon vorbei (negativ: man hört sie erst dann), auf `note`. */
    fahrtAb(lang2, note, seit = 0) { anschlag = { zeit: performance.now() - 1000 * seit, lang: lang2, note }; wache(); },
    weg() {
      griffe.weg();
      schlaeft = true;
      if (typeof cancelAnimationFrame === 'function') cancelAnimationFrame(uhr);
      clearTimeout(wortUhr);
      klang.weg();
      messer?.disconnect();
      sicht.weg();
      ac.abort();
      anzeige.remove();
    },
  };
}
