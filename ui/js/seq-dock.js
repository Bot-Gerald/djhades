// Das Dock des Studios: die Naht unter dem Raster und die Fläche darunter mit Gerät, Noten und allem, was sich in `seq-dock-register.js`
// anmeldet.
import { dockBewegt } from './dock-zug.js';
import { imLeerlauf, leerlaufRuhe, nachDemBild } from './leerlauf.js';
import { dockReiter, dockReiterBeobachten } from './seq-dock-register.js';
import { flaecheSichtbar } from './sicht-melder.js';
import { symbol } from './symbole.js';

const SCHLUESSEL = 'hades-seq-dock';
export const DOCK_STUFEN = Object.freeze(['zu', 'klein', 'halb', 'ganz']);
export const DOCK_KLEIN_PX = 360;
/** So nah an einem Rastpunkt rastet der Griff ein. */
const RAST_PX = 26;
/** Darunter ist es keine Fläche mehr, sondern zu. */
const MIN_PX = 120;
const WORT = { zu: 'zu', klein: 'normal', halb: 'halb', ganz: 'ganz', frei: 'frei' };
/** Die Reihenfolge der Vorarbeit: Was im Klick am längsten dauerte, kommt zuerst; dann der Rest, wie die Reiter stehen. */
const VORAB = ['ideen', 'griffe', 'ablauf', 'mixer', 'noten', 'klaenge', 'geraet'];
/** Diese Reiter rechnen beim Vorbauen in einem Zug länger, als im laufenden Stück ein Bild Zeit hat: Sie warten, bis es steht. */
const GROB = new Set(['ideen']);
/**
 * So lange steht das Studio, bevor Vorarbeit beginnt. Kurz, denn wer ein Stück öffnet, drückt oft gleich auf Start, und im Lauf übersetzt
 * die Grafikkarte nichts vor.
 */
const STEHT_MS = 900;

/**
 * Die Höhe nach einem Zug: Rastpunkt oder freie Pixel. Rein gerechnet, für Rahmen und Proben.
 * @param {number} px gewünschte Höhe
 * @param {number} platz größte Höhe
 * @returns {{ stufe: string, px: number }}
 */
export function dockRasten(px, platz) {
  const p = Math.max(0, Math.min(Number.isFinite(px) ? px : DOCK_KLEIN_PX, platz));
  if (p < MIN_PX) return { stufe: 'zu', px: 0 };
  if (p > platz - 2 * RAST_PX) return { stufe: 'ganz', px: platz };
  if (Math.abs(p - DOCK_KLEIN_PX) <= RAST_PX) return { stufe: 'klein', px: DOCK_KLEIN_PX };
  if (Math.abs(p - platz / 2) <= RAST_PX) return { stufe: 'halb', px: Math.round(platz / 2) };
  return { stufe: 'frei', px: Math.round(p) };
}

function liesMerk() {
  try {
    const m = JSON.parse(globalThis.localStorage?.getItem(SCHLUESSEL) ?? 'null');
    return m && typeof m === 'object' ? m : {};
  } catch { return {}; }
}

/**
 * @param {{ karte: HTMLElement, wirt: HTMLElement, studio: object, vorgabe?: string, darf?: () => boolean,
 *   vorWechsel?: (grund?: 'hoehe'|'reiter', id?: string) => void, nachWechsel?: (grund: 'hoehe'|'reiter') => void }} o `wirt` ist die Spalte, in der oben das Raster steht.
 */
export function ruesteDock({ karte, wirt, studio, vorgabe = 'geraet', darf = () => true, vorWechsel = () => {}, nachWechsel = () => {} }) {
  const neu = (tag, klasse) => { const e = document.createElement(tag); e.className = klasse; return e; };
  const bildDa = typeof document.createElementNS === 'function';
  const naht = neu('div', 'seq-naht');
  const liste = neu('div', 'seq-dockreiter');
  liste.setAttribute('role', 'tablist'); liste.setAttribute('aria-label', 'Dock');
  const griff = neu('div', 'seq-dockgriff');
  griff.tabIndex = 0;
  griff.setAttribute('role', 'separator'); griff.setAttribute('aria-orientation', 'horizontal');
  griff.setAttribute('aria-label', 'Höhe des Docks: ziehen, Pfeil auf oder ab, Bild auf oder ab zum nächsten Rastpunkt, Enter klappt zu und auf');
  griff.setAttribute('aria-valuemin', '0'); griff.setAttribute('aria-valuemax', '100');
  const lauf = neu('span', 'seq-dockgriff-lauf'); lauf.setAttribute('aria-hidden', 'true');
  const marke = neu('span', 'seq-dockgriff-marke'); marke.setAttribute('aria-hidden', 'true');
  griff.append(lauf, marke);
  const rechts = neu('div', 'seq-naht-rechts');
  // „Groß“: das Dock über die ganze Höhe und zurück, ein Klick für die Arbeit an Noten oder einem Gerät.
  const gross = neu('button', 'seq-symbolknopf seq-dock-gross'); gross.type = 'button';
  naht.append(liste, griff, rechts, gross);
  const flaeche = neu('section', 'seq-dock');
  flaeche.setAttribute('aria-label', 'Dock');

  const merk = liesMerk();
  let stufe = DOCK_STUFEN.includes(merk.stufe) || (merk.stufe === 'frei' && merk.px >= MIN_PX) ? merk.stufe : 'klein';
  /** Die Stufe, die der nächste Start vorfindet. Was eine Ansicht nur für sich stellt (`merken: false`), steht nie hier. */
  let merkStufe = stufe;
  let px = merk.px >= MIN_PX ? merk.px : DOCK_KLEIN_PX;
  let offen = stufe === 'zu' ? 'klein' : stufe;
  let aktiv = typeof merk.reiter === 'string' ? merk.reiter : vorgabe;
  let gewaehlt = null;
  /** Erst mit `los()` werden fremde Reiter gebaut. */
  let frei = false;
  /** Ob vom Dock etwas zu sehen ist. Gefragt wird der Browser: Er kennt jeden Weg hinaus (Pult, Panel, Blick, eigenes Fenster). */
  let zuSehen = typeof IntersectionObserver !== 'function';
  /** id → { eintrag, knopf, seite, teil, stimme } */
  const teile = new Map();

  const merke = () => {
    try { globalThis.localStorage?.setItem(SCHLUESSEL, JSON.stringify({ stufe: merkStufe, px, reiter: aktiv })); } catch {  }
  };
  const istAuf = () => stufe !== 'zu';

  function teilVon(eintrag) {
    let t = teile.get(eintrag.id);
    if (t) { t.eintrag = eintrag; return t; }
    const knopf = neu('button', 'seq-dockreiter-knopf'); knopf.type = 'button';
    knopf.id = `seq-dockreiter-${eintrag.id}`; knopf.dataset.reiter = eintrag.id;
    knopf.setAttribute('role', 'tab'); knopf.setAttribute('aria-controls', `seq-dock-${eintrag.id}`);
    if (bildDa && eintrag.symbol) knopf.append(symbol(eintrag.symbol, 16));
    knopf.append(Object.assign(neu('span', 'seq-dockreiter-wort'), { textContent: eintrag.name }));
    // Die Maus wechselt den Reiter mit dem Drücken. Ein Klick auf den offenen Reiter klappt zu, der nächste wieder auf; der Druck, der
    // eben gewechselt hat, zählt dafür nicht.
    let gewechselt = false;
    const offenVorn = () => aktiv === eintrag.id && istAuf();
    knopf.addEventListener('pointerdown', (e) => { gewechselt = e.button === 0 && e.pointerType === 'mouse' && !offenVorn() && waehle(eintrag.id); });
    knopf.addEventListener('click', (e) => {
      const war = gewechselt && e.detail > 0; gewechselt = false;
      if (war) return;
      if (offenVorn()) setzeStufe('zu'); else waehle(eintrag.id);
    });
    const seite = neu('div', 'seq-dockflaeche'); seite.id = `seq-dock-${eintrag.id}`; seite.hidden = true;
    seite.setAttribute('role', 'tabpanel'); seite.setAttribute('aria-labelledby', knopf.id);
    flaeche.append(seite);
    t = { eintrag, knopf, seite, teil: null, gebaut: false, zeigt: false, stimme: undefined };
    teile.set(eintrag.id, t);
    if (eintrag.sofort) baue(t);
    return t;
  }
  function baue(t) {
    if (t.gebaut) return;
    t.gebaut = true;
    try { t.teil = t.eintrag.bauen(t.seite, studio) ?? null; } catch (f) {
      const satz = neu('p', 'seq-dock-fehler'); satz.setAttribute('role', 'alert');
      satz.textContent = `${t.eintrag.name} lässt sich nicht öffnen: ${f?.message ?? f}`;
      t.seite.replaceChildren(satz);
    }
  }
  function reihen() {
    const da = dockReiter();
    const ids = new Set(da.map((r) => r.id));
    for (const [id, t] of teile) if (!ids.has(id)) { t.teil?.weg?.(); t.knopf.remove(); t.seite.remove(); teile.delete(id); }
    liste.append(...da.map((r) => teilVon(r).knopf));
    zeige();
  }
  /** Der Reiter, der vorn liegt: der gewählte, solange es ihn gibt. */
  const vorne = () => (teile.has(aktiv) ? aktiv : teile.has(vorgabe) ? vorgabe : teile.keys().next().value);
  /**
   * Die Tabulatorfolge der Reiter, erst nach dem Bild und nur, was sich ändert: Am Knopf mit dem Fokus rechnet der Browser beim
   * Schreiben den Stil von allem nach, was in diesem Augenblick neu ist.
   */
  let folgeKommt = false;
  function tabfolge() {
    const soll = (k) => (k === vorne() ? 0 : -1), offen = () => [...teile].filter(([k, t]) => t.knopf.tabIndex !== soll(k));
    if (folgeKommt || !offen().length) return;
    folgeKommt = true;
    nachDemBild(() => { folgeKommt = false; for (const [k, t] of offen()) t.knopf.tabIndex = soll(k); });
  }
  /** Bringt Reiter, Flächen und Auswahl auf den Stand von `aktiv`, `stufe` und `gewaehlt`. */
  function zeige() {
    if (!teile.size) return;
    const id = vorne();
    for (const [k, t] of teile) {
      const vorn = k === id, auf = vorn && istAuf(), sieht = auf && zuSehen;
      t.knopf.setAttribute('aria-selected', String(vorn));
      t.knopf.dataset.offen = String(auf);
      if (t.seite.hidden !== !vorn) t.seite.hidden = !vorn;
      if (auf && frei) baue(t);
      if (!t.gebaut) continue;
      if (sieht !== t.zeigt) {
        t.zeigt = sieht; t.warm ||= sieht;
        const nahm = t.teil?.sichtbar?.(sieht, gewaehlt);
        if (sieht && gewaehlt !== null && nahm === gewaehlt) t.stimme = gewaehlt;
        flaecheSichtbar(t.seite, sieht);
      }
      if (sieht && gewaehlt !== null && t.stimme !== gewaehlt) { t.stimme = gewaehlt; t.teil?.auswahl?.(gewaehlt); }
    }
    tabfolge();
  }
  // ── Vorarbeit
  /** Seit wann das Studio mit einem Projekt dasteht (0: noch nicht), und für welches Projekt an welchem Sequenzer vorgebaut wird. */
  let steht = 0, vorabFuer = null;
  const woran = () => `${studio.projektName?.() ?? ''}|${studio.adresse?.() ?? ''}`;
  leerlaufRuhe(() => {
    if (!frei || !zuSehen || !studio.schreibweg?.projekt?.()) { steht = 0; return false; }
    steht ||= performance.now();
    if (performance.now() - steht < STEHT_MS || karte.dataset.dockZug === 'true') return false;
    return studio.ort?.aktuell?.()?.spielt ? 'lauf' : true;
  });
  /** Baut und füllt einen Reiter, den niemand sieht, und lässt ihn einmal unsichtbar setzen. Kommt der Klick dazwischen, gehört
   *  er dem Klick. */
  function* vorab(t) {
    if (!t || t.zeigt) return;
    t.seite.dataset.vorab = 'true';
    try {
      // Was hier entsteht, erfährt zuerst, dass es niemand sieht: Manche Seite hielte sich sonst für offen.
      baue(t); t.teil?.sichtbar?.(false); yield;
      const lauf = t.zeigt ? null : t.teil?.vorbauen?.(gewaehlt);
      while (!t.zeigt && lauf?.next?.().done === false) yield;
      // Ein Bild setzt und misst, im nächsten malen die Leinwände.
      yield; yield;
      // Im Stand sieht ihn danach einmal die Grafikkarte: Was sie noch nie gezeichnet hat, übersetzt sie jetzt.
      if (!t.zeigt && !t.warm && stehtStill()) { t.seite.dataset.vorab = 'glimmt'; t.warm = true; yield; yield; }
    } finally { delete t.seite.dataset.vorab; }
  }
  const stehtStill = () => !studio.ort?.aktuell?.()?.spielt;
  function vorbauen() {
    vorabFuer = woran();
    [...new Set([...VORAB, ...teile.keys()])].forEach((id, i) => { if (teile.has(id)) imLeerlauf(`reiter ${id}`, () => vorab(teile.get(id)), i, { imLauf: !GROB.has(id) }); });
  }
  function stelle() {
    if (karte.dataset.dock !== stufe) karte.dataset.dock = stufe;
    flaeche.style?.setProperty?.('--dock-hoehe', `${px}px`);
    griff.setAttribute('aria-valuetext', stufe === 'frei' ? `${px} Pixel` : WORT[stufe]);
    griff.setAttribute('aria-expanded', String(istAuf()));
    const satz = stufe === 'ganz' ? 'Dock auf normale Höhe' : 'Dock über die ganze Höhe';
    if (gross.title !== satz) {
      gross.title = satz; gross.setAttribute('aria-label', satz);
      if (bildDa) gross.replaceChildren(symbol(stufe === 'ganz' ? 'normal' : 'gross', 16));
    }
    flaeche.inert = !istAuf();
  }
  function setzeStufe(neueStufe, { merken = true, freiPx = null } = {}) {
    if (freiPx !== null) px = freiPx;
    if (neueStufe === stufe && freiPx === null) return;
    vorWechsel();
    stufe = neueStufe;
    if (istAuf()) offen = stufe;
    stelle(); zeige();
    if (merken) { merkStufe = stufe; merke(); }
    nachWechsel('hoehe');
  }
  /** Zeigt einen Reiter; ein zugeklapptes Dock geht dabei auf. */
  function waehle(id, { fokus = false, auf = true } = {}) {
    if (!teile.has(id) || !darf()) return false;
    const wechsel = id !== aktiv, oeffnet = auf && !istAuf();
    if (wechsel || oeffnet) vorWechsel(oeffnet ? 'hoehe' : 'reiter', id);
    aktiv = id;
    if (oeffnet) { stufe = merkStufe = offen; stelle(); }
    zeige(); merke();
    // Geht das Dock dabei auf, ändert sich die Höhe des Rasters; ein bloßer Reiterwechsel lässt es, wie es ist.
    if (wechsel || oeffnet) nachWechsel(oeffnet ? 'hoehe' : 'reiter');
    if (fokus) teile.get(id).knopf.focus();
    return true;
  }

  liste.addEventListener('keydown', (e) => {
    const ids = [...liste.children].map((k) => k.dataset.reiter), i = ids.indexOf(e.target?.dataset?.reiter);
    if (i < 0) return;
    const ziel = { ArrowRight: (i + 1) % ids.length, ArrowLeft: (i + ids.length - 1) % ids.length, Home: 0, End: ids.length - 1 }[e.key];
    if (ziel === undefined) return;
    e.preventDefault(); e.stopPropagation(); waehle(ids[ziel], { fokus: true, auf: false });
  });

  let vorGross = 'klein';
  gross.addEventListener('click', () => {
    if (!darf()) return;
    if (stufe !== 'ganz' && istAuf()) vorGross = stufe;
    setzeStufe(stufe === 'ganz' ? vorGross : 'ganz');
  });

  // ── Der Griff ──
  /** Platz und jetzige Höhe, nur beim Anfassen gemessen. */
  function masse() {
    const oben = wirt.getBoundingClientRect(), d = flaeche.getBoundingClientRect(), n = naht.getBoundingClientRect();
    return { platz: Math.max(0, oben.height - n.height - (oben.bottom - d.bottom)), jetzt: d.height };
  }
  let zug = null, bild = 0;
  const wirke = () => {
    bild = 0;
    if (!zug) return;
    const r = dockRasten(zug.start + zug.y - zug.zeigerY, zug.platz);
    // Zeigen, was beim Loslassen gilt: der Rastpunkt beim Namen, sonst die Höhe.
    const wort = r.stufe === 'frei' ? String(r.px) : WORT[r.stufe];
    if (marke.textContent !== wort) marke.textContent = wort;
    griff.dataset.rast = String(r.stufe !== 'frei');
    const h = r.stufe === 'frei' ? Math.round(Math.max(0, Math.min(zug.start + zug.y - zug.zeigerY, zug.platz))) : r.px;
    zug.ziel = r;
    // Die Höhe selbst, keine eigene Eigenschaft. Die Bilder darin strecken sich mit, statt sich neu anzulegen
    // (`dock-zug.js`).
    if (h !== zug.h) { zug.h = h; dockBewegt(true); flaeche.style.setProperty('height', `${h}px`, 'important'); }
  };
  const zugEnde = (gilt) => {
    if (!zug) return;
    if (bild) { cancelAnimationFrame(bild); if (gilt) wirke(); bild = 0; }
    const z = zug; zug = null;
    delete karte.dataset.dockZug; delete griff.dataset.rast; marke.textContent = '';
    flaeche.style.removeProperty('height');
    if (gilt && z.ziel && z.bewegt) setzeStufe(z.ziel.stufe, { freiPx: z.ziel.stufe === 'frei' ? z.ziel.px : null });
    dockBewegt(false);
    nachWechsel('hoehe');
  };
  griff.addEventListener('pointerdown', (e) => {
    if (e.button !== 0) return;
    e.preventDefault(); griff.focus({ preventScroll: true });
    const m = masse();
    zug = { zeiger: e.pointerId, y: e.clientY, zeigerY: e.clientY, start: m.jetzt, platz: m.platz, h: null, ziel: null, bewegt: false };
    griff.setPointerCapture?.(e.pointerId);
    vorWechsel();
  });
  griff.addEventListener('pointermove', (e) => {
    if (!zug || e.pointerId !== zug.zeiger) return;
    if (!zug.bewegt && Math.abs(e.clientY - zug.y) < 4) return;
    if (!zug.bewegt) { zug.bewegt = true; karte.dataset.dockZug = 'true'; }
    zug.zeigerY = e.clientY;
    if (!bild) bild = requestAnimationFrame(wirke);
  });
  griff.addEventListener('pointerup', () => zugEnde(true));
  griff.addEventListener('pointercancel', () => zugEnde(false));
  griff.addEventListener('lostpointercapture', () => zugEnde(true));
  griff.addEventListener('dblclick', (e) => { e.preventDefault(); setzeStufe(stufe === 'klein' ? 'halb' : 'klein'); });
  griff.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && zug) { e.preventDefault(); e.stopPropagation(); zugEnde(false); return; }
    let ziel = null;
    if (e.key === 'Enter') ziel = { stufe: istAuf() ? 'zu' : offen };
    else if (e.key === 'Home') ziel = { stufe: 'ganz' };
    else if (e.key === 'End') ziel = { stufe: 'zu' };
    else if (e.key === 'PageUp' || e.key === 'PageDown') {
      const i = DOCK_STUFEN.indexOf(stufe), von = i < 0 ? (px > DOCK_KLEIN_PX ? 1.5 : 0.5) : i;
      const n = e.key === 'PageUp' ? Math.min(3, Math.floor(von) + 1) : Math.max(0, Math.ceil(von) - 1);
      ziel = { stufe: DOCK_STUFEN[n] };
    } else if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      const m = masse(), h = m.jetzt + (e.key === 'ArrowUp' ? 1 : -1) * (e.shiftKey ? 8 : 32);
      ziel = h < MIN_PX ? { stufe: e.key === 'ArrowUp' ? offen : 'zu' } : h >= m.platz ? { stufe: 'ganz' } : { stufe: 'frei', freiPx: Math.round(h) };
    }
    if (!ziel) return;
    e.preventDefault(); e.stopPropagation(); setzeStufe(ziel.stufe, { freiPx: ziel.freiPx ?? null });
  });

  // In der Vorarbeit liegt ein Reiter für Augenblicke unsichtbar, aber erreichbar da: Die Tabulatortaste landet dort nicht.
  flaeche.addEventListener('focusin', (e) => { if (e.target.closest?.('.seq-dockflaeche[hidden]')) teile.get(aktiv)?.knopf.focus({ preventScroll: true }); });

  wirt.append(naht, flaeche);
  if (!zuSehen) {
    // Beide: Zugeklappt ist nur die Naht zu sehen, und als Kachel im Pult lässt sich die Fläche ohne ihre Naht ins Bild rollen.
    const sicht = new Map([[naht, false], [flaeche, false]]);
    const waechter = new IntersectionObserver((liste) => {
      for (const e of liste) sicht.set(e.target, e.isIntersecting);
      const ja = sicht.get(naht) || sicht.get(flaeche);
      if (ja !== zuSehen) { zuSehen = ja; zeige(); }
    });
    waechter.observe(naht); waechter.observe(flaeche);
  }
  stelle(); reihen();
  dockReiterBeobachten(() => reihen());

  return {
    naht, flaeche, rechts, griff, lauf,
    waehle, setzeStufe,
    aktiv: () => aktiv, stufe: () => stufe, istAuf,
    knopf: (id) => teile.get(id)?.knopf ?? null,
    los() { if (!frei) { frei = true; for (const r of dockReiter()) r.begleite?.(studio); zeige(); vorbauen(); } },
    /** Die gewählte Spur; `neu` erzwingt den Ruf auch bei derselben Nummer (Gerät eingesetzt, Projekt gewechselt). */
    auswahl(nr, { neu: erzwingen = false } = {}) {
      if (erzwingen) for (const t of teile.values()) t.stimme = undefined;
      // Ein anderes Projekt: Was für das vorige dasteht, wird in der nächsten Ruhe neu.
      if (frei && woran() !== vorabFuer) { steht = 0; vorbauen(); }
      if (nr === gewaehlt && !erzwingen) return;
      gewaehlt = nr; zeige();
    },
  };
}
