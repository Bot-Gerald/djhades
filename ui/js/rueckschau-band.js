// Rechts ist jetzt. Neue Takte schieben das Bild auf jeder Eins um einen Platz weiter; liegt der Zeiger darauf, steht es still,
// damit niemand auf ein laufendes Ziel klickt.
import { TAKTE_MAX, ZELLEN, begleite } from './studio-gedaechtnis.js';
import { handTaten } from './hand-werte.js';
import { musterNummer } from './geraet-musterklang.js';
import { masse, stift } from './geraet-zeilen.js';
import { legeWort } from './leinwand-wort.js';
import { begleiteMitschnitt } from './seq-mitschnitt.js';
import { symbol } from './symbole.js';
import { imDialog, tipptHier } from './tastenrecht.js';

const BAND_TAKTE = 16;
/** Die offene Platte füllt sich von rechts; mit wenigen Takten sind sie breit, aber nie breiter als hier. */
const PLATTE_AB = 24;
/** Leiser als so wird die Welle nicht aufgezogen (linear). */
const LEISE = 0.06;
const SCHRIFT = '600 11px Bahnschrift, "Segoe UI", sans-serif';
const LEERSATZ = 'So war es: Hier laufen die letzten Takte mit. Ein Klick auf einen holt Regler, Noten und Mischung von dort zurück';
/** So lange steht nach einem Sprung da, was geschah (ms). */
const NACHRICHT_MS = 4000;

const baue = (tag, klasse, text = '') => Object.assign(document.createElement(tag), { className: klasse, textContent: text });
const setzeText = (el, text) => { if (el.textContent !== text) el.textContent = text; };
/** „0:24“ */
export const zeitText = (ms) => { const s = Math.max(0, Math.round(ms / 1000)); return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`; };

/** Was ein Klick auf diesen Moment täte, in einem Satz. `null`: Es ist noch der Stand von jetzt. */
export function wasGeschieht(g, moment, klingtJetzt = null) {
  const { ohne, wieder } = g.weg(moment), m = ohne.length, n = wieder.length;
  if (m + n > 2) return !n ? `nimmt ${m} Schritte zurück` : !m ? `holt ${n} Schritte wieder` : `nimmt ${m} ${m > 1 ? 'Schritte' : 'Schritt'} zurück, holt ${n} wieder`;
  if (m + n) return [...ohne.map((s) => ['ohne', s]), ...wieder.map((s) => ['wieder', s])].map(([w, s]) => `${w} ${s || 'die letzte Änderung'}`).join(' · ');
  if (g.handBei(moment).length) return 'Regler wie an dieser Stelle';
  const damals = g.klangBei(moment);
  return damals && klingtJetzt && damals.muster !== klingtJetzt ? 'das Muster von damals' : null;
}

/** Die ersten `da` Zellen eines Takts als Säulen von einem Bildpunkt, `x` bis `x + b` in Gerätepunkten. */
function maleWelle(c, { tal, spitze, summe, zahl }, da, spitzen, { x, b, d, mitte, hoch }) {
  for (let s = 0; s < b; s += 1) {
    const von = Math.floor(s / b * ZELLEN), bis = Math.min(da, Math.max(von + 1, Math.ceil((s + 1) / b * ZELLEN)));
    if (von >= bis) return;
    let oben = 0, unten = 0;
    for (let k = von; k < bis; k += 1) {
      if (spitzen) { oben = Math.max(oben, spitze[k]); unten = Math.min(unten, tal[k]); } else if (zahl[k]) { oben = Math.max(oben, Math.sqrt(summe[k] / zahl[k])); unten = -oben; }
    }
    c.fillRect((x + s) / d, mitte - oben * hoch, 1 / d, Math.max(1 / d, (oben - unten) * hoch));
  }
}

/** Der Rumpf der Tat zu einem Moment. */
export function wunschZu(g, moment, projekt, jetzt) {
  const klang = g.klangBei(moment), werte = handTaten(projekt, g.handBei(moment), klang?.muster ?? null);
  return { nummer: g.nummerBei(moment), vorMs: Math.max(0, Math.round(jetzt - moment)), ...(werte.length ? { werte } : {}),
    ...(klang ? { muster: klang.muster, kette: klang.kette } : {}) };
}

/**
 * @param {object} o `karte`: das Studio, `platz`: wo Knopf und Band stehen, `studio`: das Objekt der Dockreiter
 */
export function ruesteRueckschau({ karte, platz, studio }) {
  const gedaechtnis = begleite(studio), mitschnitt = begleiteMitschnitt(studio), uhr = () => performance.now();
  /** Der Takt, dessen Stand gerade gilt, nach einem Sprung und bis zur nächsten Änderung: `{ g, nr, nummer }`. */
  let geholt = null;
  let springt = null, danach = null, nachrichtUhr = 0, farben = null, platte = null;

  const farbe = (name) => {
    farben ??= new Map();
    if (!farben.has(name)) farben.set(name, getComputedStyle(document.documentElement).getPropertyValue(name).trim());
    return farben.get(name);
  };
  const klingtJetzt = () => { const o = studio.ort?.aktuell?.(); return o?.spielt ? o.klingt ?? null : null; };

  // ── Das Wort über dem Takt ──
  const wort = baue('div', 'rb-wort'), wann = baue('strong', ''), was = baue('span', '');
  wort.append(wann, was); wort.hidden = true; wort.setAttribute('role', 'status');
  /** Band und Platte teilen es sich: Nur wer es zeigt, nimmt es wieder fort. */
  let sprecher = null;
  function wortZeigen(feld, ort, kopf, satz, art = '') {
    sprecher = feld;
    setzeText(wann, kopf); setzeText(was, satz);
    if (wort.dataset.art !== art) wort.dataset.art = art;
    if (!wort.isConnected) document.body.append(wort);
    wort.hidden = false;
    // Mittig über dem Takt; vom Rand hält es das Stylesheet fern. Ohne Ort bleibt es, wo es steht.
    if (ort) { wort.style.setProperty('--x', `${Math.round(ort[0])}px`); wort.style.setProperty('--y', `${Math.round(ort[1])}px`); }
  }
  const nachrichtWeg = () => { clearTimeout(nachrichtUhr); nachrichtUhr = 0; };
  const wortWeg = () => { nachrichtWeg(); wort.hidden = true; };

  // ── Der Sprung ──
  /** Ein Klick während eines Sprungs gilt danach; nur der letzte zählt, und nur, solange dasselbe Stück offen ist. */
  async function hole(feld, takt, moment) {
    const g = gedaechtnis.jetzt(), projekt = studio.schreibweg?.projekt?.();
    if (!g || !projekt || !studio.editor?.standHolen) return;
    const auftrag = { feld, g, nr: takt.nr, wunsch: wunschZu(g, moment, projekt, uhr()) };
    if (springt) { danach = auftrag; return; }
    for (let a = auftrag; a && a.g === gedaechtnis.jetzt(); a = danach) {
      danach = null; springt = a;
      feldMalen();
      let kopf = `So wie vor ${zeitText(a.wunsch.vorMs)}`, satz = 'Strg+Z führt ins Jetzt', art = '';
      gedaechtnis.springe(a.wunsch.nummer);
      try {
        if (await studio.editor.standHolen(a.wunsch)) geholt = { g: a.g, nr: a.nr, nummer: null };
        else [kopf, satz] = [`Vor ${zeitText(a.wunsch.vorMs)}`, 'Das ist der Stand von jetzt'];
      } catch (fehler) { [kopf, satz, art] = ['Nicht zurückgeholt', fehler?.message ?? String(fehler), 'fehler']; }
      springt = null; gedaechtnis.springe(null);
      // Die Nummer des geholten Stands.
      if (geholt) geholt.nummer ??= studio.schreibweg?.projekt?.()?.editRevision ?? null;
      if (!danach) a.feld.sage(a.nr, kopf, satz, art);
    }
    feldMalen();
  }

  /**
   * Eine Fläche mit Takten: das Band oder die offene Platte.
   * @param {HTMLElement} el
   * @param {{ plaetze: (da: number, breit: number) => number, kopf: number }} o wie viele Takte Platz haben
   * und wie viel Höhe über der Welle für die Nummern der Muster bleibt
   */
  function baueFeld(el, { plaetze, kopf }) {
    const leinwand = document.createElement('canvas');
    leinwand.className = 'rb-bild'; leinwand.setAttribute('aria-hidden', 'true');
    el.append(leinwand);
    /** Der Takt unter dem Zeiger: `{ nr, moment }`. Solange einer gewählt ist, steht das Bild: `steht` ist sein letzter Takt. */
    let gewaehlt = null, steht = null;
    const mass = masse(leinwand, () => male());
    function sicht() {
      const alle = gedaechtnis.jetzt()?.takte ?? [], bis = steht === null ? alle.length : alle.findLastIndex((t) => t.nr <= steht) + 1;
      const n = plaetze(bis, mass.b), takte = alle.slice(Math.max(0, bis - n), bis);
      return { takte, je: mass.b / n, links: mass.b - takte.length * mass.b / n };
    }

    function male() {
      const s = stift(leinwand); if (!s) return;
      const { g: c, b, h } = s, g = gedaechtnis.jetzt(), { takte, je, links } = sicht();
      const d = c.getTransform().a, px = (x) => Math.round(x * d) / d, unten = h - 5, mitte = (kopf + unten) / 2;
      const ton = farbe('--display-signal'), hell = gewaehlt ?? (springt?.g === g ? springt : null);
      // Vor dem ersten Ton liegt nur die Linie da, auf der die Welle wachsen wird.
      const satz = takte.length ? '' : LEERSATZ;
      if (el.title !== satz) el.title = satz;
      if (!takte.length) { c.fillStyle = ton; c.globalAlpha = 0.3; c.fillRect(0, px(mitte), b, 1 / d); return; }
      let laut = LEISE;
      for (const t of takte) for (let k = 0; k < ZELLEN; k += 1) laut = Math.max(laut, t.spitze[k], -t.tal[k]);
      const hoch = (unten - kopf) / 2 / laut, spielt = !!klingtJetzt(), letzter = takte.at(-1);
      c.fillStyle = ton;
      const gewaehlter = hell ? takte.findIndex((t) => t.nr === hell.nr) : -1;
      if (gewaehlter >= 0) { c.globalAlpha = 0.14; c.fillRect(px(links + gewaehlter * je), 0, px(links + (gewaehlter + 1) * je) - px(links + gewaehlter * je), h); }
      // Unter dem Zeiger ist nur sein Takt hell.
      for (const spitzen of [true, false]) takte.forEach((t, i) => {
        const x = Math.round((links + i * je) * d), da = t === letzter && spielt ? Math.ceil((t.bis - t.eins) * t.ticks / 3840 * ZELLEN) : ZELLEN;
        c.globalAlpha = i === gewaehlter ? (spitzen ? 0.42 : 1) : hell ? (spitzen ? 0.16 : 0.42) : spitzen ? 0.3 : 0.92;
        maleWelle(c, t, Math.min(ZELLEN, da), spitzen, { x, b: Math.max(1, Math.round((links + (i + 1) * je) * d) - x), d, mitte, hoch });
      });
      takte.forEach((t, i) => {
        const x = links + i * je;
        if (!i) return;
        // Die Eins; nach Stille oder einem Sprung eine Lücke.
        if (t.fuge) c.clearRect(px(x) - 1, 0, 2, h);
        else { c.globalAlpha = 0.2; c.fillRect(px(x), kopf ? kopf - 4 : 0, 1 / d, h); }
      });
      c.globalAlpha = 1;
      if (kopf) maleMuster(c, g, takte, links, je, px, h);
      // Wo sich das Stück änderte.
      const von = takte[0].ab;
      for (const [i, s2] of g.staende.entries()) {
        if (!i || s2.zeit < von) continue;
        const t = takte.findLast((x) => x.ab <= s2.zeit); if (!t) continue;
        const x = links + (takte.indexOf(t) + Math.min(1, Math.max(0, (s2.zeit - t.eins) * t.ticks / 3840))) * je;
        if (steht === null || x < b) c.fillRect(px(Math.min(b - 2, x - 1)), h - 3, 2, 3);
      }
      const da = geholt?.g === g ? takte.findIndex((t) => t.nr === geholt.nr) : -1;
      c.fillStyle = c.strokeStyle = farbe('--display-live');
      if (da >= 0) { c.lineWidth = 1; c.strokeRect(px(links + da * je) + 0.5, 0.5, je - 1, h - 1); }
      if (spielt && steht === null) c.fillRect(Math.min(b - 1.5, links + (takte.length - 1 + Math.min(1, (letzter.bis - letzter.eins) * letzter.ticks / 3840)) * je - 0.75), 0, 1.5, h);
    }
    function maleMuster(c, g, takte, links, je, px, h) {
      const p = studio.schreibweg?.projekt?.();
      let vor = null, frei = -Infinity;
      takte.forEach((t, i) => {
        const muster = g.klangBei(t.bis)?.muster ?? null; if (muster === vor) return;
        vor = muster;
        const x = links + i * je, nr = musterNummer(p, muster); if (!nr) return;
        if (i) { c.globalAlpha = 0.45; c.fillRect(px(x), 0, 1, h); c.globalAlpha = 1; }
        if (x < frei) return;
        legeWort(c, SCHRIFT, String(nr), x + 4, 11, '#a29d91', 'left', 'alphabetic');
        frei = x + 14;
      });
    }

    /** `{ takt, moment }` an dieser Stelle, oder `null`, wo keiner liegt. */
    function bei(x) {
      const { takte, je, links } = sicht(), i = Math.floor((x - links) / je), takt = takte[i]; if (!takt) return null;
      return { takt, moment: gedaechtnis.jetzt().moment(takt, (x - links) / je - i) };
    }
    function zeige(z) {
      if (z?.takt.nr === gewaehlt?.nr && z?.moment === gewaehlt?.moment) return;
      const neu = z?.takt.nr !== gewaehlt?.nr;
      gewaehlt = z ? { nr: z.takt.nr, moment: z.moment } : null;
      steht = z ? steht ?? (sicht().takte.at(-1)?.nr ?? null) : null;
      if (neu) male();
      beschrifte(true);
    }
    const mitteVon = (nr) => { const { takte, je, links } = sicht(), i = takte.findIndex((t) => t.nr === nr), r = el.getBoundingClientRect(); return [r.left + (i < 0 ? r.width : links + (i + 0.5) * je), r.top]; };
    /** Nur wer den Zeiger bewegt, misst neu: Im Lauf ändern sich Zeit und Satz, der gewählte Takt steht still. */
    function beschrifte(bewegt = false) {
      const g = gedaechtnis.jetzt();
      if (nachrichtUhr) return;
      if (!gewaehlt || !g) { if (sprecher === feld) wortWeg(); return; }
      const satz = wasGeschieht(g, gewaehlt.moment, klingtJetzt());
      wortZeigen(feld, bewegt || wort.hidden || sprecher !== feld ? mitteVon(gewaehlt.nr) : null, `vor ${zeitText(uhr() - gewaehlt.moment)}`, satz ?? 'wie jetzt');
      el.dataset.leer = String(!satz);
    }
    const x = (e) => e.clientX - el.getBoundingClientRect().left;
    el.addEventListener('pointermove', (e) => { if (e.pointerType !== 'touch') zeige(bei(x(e))); });
    el.addEventListener('pointerleave', () => zeige(null));
    el.addEventListener('pointerdown', (e) => { if (e.button === 0) { nachrichtWeg(); zeige(bei(x(e))); } });
    el.addEventListener('click', (e) => { const z = bei(x(e)); if (z) void hole(feld, z.takt, z.moment); });
    el.addEventListener('blur', () => zeige(null));
    el.addEventListener('keydown', (e) => {
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      const { takte } = sicht(), i = takte.findIndex((t) => t.nr === gewaehlt?.nr), waehle = (n) => { const t = takte[n]; if (t) { nachrichtWeg(); zeige({ takt: t, moment: t.bis }); } };
      const tun = { ArrowLeft: () => waehle(i < 0 ? takte.length - 1 : Math.max(0, i - 1)), ArrowRight: () => waehle(i < 0 ? takte.length - 1 : Math.min(takte.length - 1, i + 1)),
        Home: () => waehle(0), End: () => waehle(takte.length - 1), Enter: () => { if (i >= 0) void hole(feld, takte[i], gewaehlt.moment); } }[e.key];
      if (!tun) return;
      e.preventDefault(); e.stopPropagation(); tun();
    });
    const feld = {
      male, beschrifte,
      /** Sagt über einem Takt, was der Sprung ergab. */
      sage(nr, kopfwort, satz, art) {
        wortZeigen(feld, mitteVon(nr), kopfwort, satz, art);
        clearTimeout(nachrichtUhr);
        nachrichtUhr = setTimeout(() => { nachrichtUhr = 0; if (gewaehlt) beschrifte(true); else wortWeg(); }, NACHRICHT_MS);
      },
    };
    return feld;
  }
  const feldMalen = () => { band.male(); platte?.feld.male(); };

  // ── Band und Knopf in der Naht ──
  const knopf = baue('button', 'seq-symbolknopf rb-knopf');
  knopf.type = 'button';
  knopf.title = 'So war es: alle Takte seit dem Start (Umschalt+B)';
  knopf.setAttribute('aria-label', knopf.title); knopf.setAttribute('aria-expanded', 'false');
  knopf.append(symbol('verlauf', 16));
  const bandEl = baue('div', 'rb-band');
  bandEl.tabIndex = 0;
  bandEl.setAttribute('role', 'group');
  bandEl.setAttribute('aria-label', 'Die letzten 16 Takte. Pfeile wählen einen, Eingabe holt den Stand von damals zurück');
  platz.append(knopf, bandEl);
  // Auf schmaler Naht stehen weniger Takte da, nie schmalere.
  const band = baueFeld(bandEl, { plaetze: (_, breit) => Math.max(4, Math.min(BAND_TAKTE, Math.round(breit / 13.75) || BAND_TAKTE)), kopf: 0 });

  // ── Die offene Platte ──
  function oeffne() {
    if (platte) return;
    const el = baue('div', 'rb-platte'), feldEl = baue('div', 'rb-glas'), vorherFokus = document.activeElement, ac = new AbortController();
    el.setAttribute('role', 'dialog'); el.setAttribute('aria-label', 'So war es: die letzten Takte');
    feldEl.tabIndex = 0; feldEl.setAttribute('role', 'group');
    feldEl.setAttribute('aria-label', 'Alle Takte seit dem Start. Pfeile wählen einen, Eingabe holt den Stand von damals zurück');
    el.append(feldEl); karte.append(el);
    // Über der Naht, rechts am Band; füllt das Dock die ganze Höhe, darunter (wie „Behalten“).
    const setzeOrt = () => {
      const feld = karte.getBoundingClientRect(), r = bandEl.getBoundingClientRect(), naht = (platz.closest('.seq-naht') ?? platz).getBoundingClientRect();
      const b = Math.min(812, feld.width - 24), h = 108, xx = Math.min(feld.right - 12 - b, Math.max(feld.left + 12, r.right - b + 6));
      Object.assign(el.style, { left: `${Math.round(xx)}px`, top: `${Math.round(naht.top - h - 6 >= feld.top + 44 ? naht.top - h - 6 : naht.bottom + 6)}px`, width: `${Math.round(b)}px`, height: `${h}px` });
    };
    setzeOrt();
    platte = { el, feld: baueFeld(feldEl, { plaetze: (da) => Math.min(TAKTE_MAX, Math.max(PLATTE_AB, da)), kopf: 18 }),
      schliesse(fokus = true) {
        if (platte?.el !== el) return;
        platte = null; ac.abort(); el.remove(); wortWeg();
        knopf.setAttribute('aria-expanded', 'false');
        if (fokus && vorherFokus?.isConnected) vorherFokus.focus({ preventScroll: true });
      } };
    knopf.setAttribute('aria-expanded', 'true');
    addEventListener('resize', setzeOrt, { signal: ac.signal });
    addEventListener('pointerdown', (e) => { if (!el.contains(e.target) && !platz.contains(e.target)) platte?.schliesse(false); }, { signal: ac.signal, capture: true });
    addEventListener('keydown', (e) => {
      if (imDialog(e.target)) return;
      if (e.key === 'Escape') { e.preventDefault(); e.stopImmediatePropagation(); platte?.schliesse(); }
      // „Behalten“ (B) steht an derselben Stelle.
      else if (e.key === 'b' && !e.ctrlKey && !e.altKey && !e.metaKey && !tipptHier(e.target)) platte?.schliesse(false);
    }, { signal: ac.signal, capture: true });
    feldEl.focus({ preventScroll: true });
  }
  const umschalten = () => { if (platte) platte.schliesse(); else oeffne(); };
  knopf.addEventListener('click', umschalten);
  addEventListener('keydown', (e) => {
    const taste = e.shiftKey && e.key.toLowerCase() === 'b' && !e.ctrlKey && !e.altKey && !e.metaKey;
    if (!taste || e.repeat || tipptHier(e.target) || imDialog(e.target) || !karte.isConnected || !karte.getClientRects().length) return;
    e.preventDefault(); e.stopImmediatePropagation(); umschalten();
  }, true);

  gedaechtnis.hoere((grund) => {
    if (grund === 'stand') {
      const g = gedaechtnis.jetzt();
      if (geholt && !springt && (geholt.g !== g || (geholt.nummer !== null && g.staende.at(-1)?.nummer !== geholt.nummer))) geholt = null;
    }
    feldMalen();
    band.beschrifte(); platte?.feld.beschrifte();
  });
  new MutationObserver(() => { farben = null; feldMalen(); }).observe(document.documentElement, { attributes: true, attributeFilter: ['data-thema'] });

  return {
    /** Jeder Befehl der Oberfläche: Was die Hand gerade stellt, gehört zum Moment und in den Mitschnitt. */
    gesendet(b) { gedaechtnis.gesendet(b); mitschnitt.gesendet(b); },
    /** Für Proben. */
    stand: () => ({ takte: gedaechtnis.jetzt()?.takte.length ?? 0, offen: !!platte, geholt: geholt?.nr ?? null }),
  };
}
