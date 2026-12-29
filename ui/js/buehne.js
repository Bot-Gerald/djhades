// Die Bühne: Ein Klick im Studio, und das laufende Stück dreht sich als Galaxie über den ganzen Schirm. Escape führt zurück.
import { abonniere, zeichneDanach, zeichneNichtMehr } from './abgriff.js';
import { erstelleBuehnenKlang, quellenVon, stueckVon } from './buehne-klang.js';
import { dropAn } from './drop-flaeche.js';
import { seqPatternName } from './seq-anzeigenamen.js';
import { besetzungsStand } from './seq-besetzung-modell.js';
import { nurMusterwahl, seqBesitzer, seqProjektAnzeige } from './seq-projekt.js';
import { symbol } from './symbole.js';
import { BLICKE_GALAXIE, ebenenFarben, galaxieBild, galaxieDiagnose, galaxieKamera, klemmeGalaxieKamera } from './welle3d-galaxie.js';
import { erzeugeGalaxie } from './welle3d-galaxie-gl.js';
import { Q_STUFEN, istSoftware, neuerRegler, perzentil, regle } from './welle3d-qualitaet.js';
import { WELLEN_PALETTEN, aktuelleWellenPalette } from './wellenpalette.js';
import { ziehe } from './ziehen.js';

/** Gerätepixel je CSS-Pixel höchstens, wie am Deck: Mehr sieht man den Sternen nicht an. */
const DPR_HOECHSTENS = 1.5;
/** Wie weit die Scheibe zum Rand reicht, waagerecht und senkrecht. */
const RAND_X = 0.94, RAND_Y = 0.9;
/** Nach so langer Ruhe des Zeigers gehen Tasten, Name und Zeiger, solange etwas spielt. */
const STILL_NACH_MS = 2500;
/** So lange nach dem Öffnen zählt ein Klick noch zum Doppelklick auf den Knopf. */
const DOPPELKLICK_MS = 500;
/** So schnell folgt der Blick der Hand. */
const BLICK_S = 0.07;
/** Nach einer neuen Größe sagt der Bildabstand so lange nichts über die Last. */
const EINSCHWINGEN_MS = 1000;
/** Bilder je Sekunde der Messquellen: Summe und Kick in jedem Bildschirmbild, die übrigen in jedem zweiten. */
const SCHNELL = 60, SONST = 30;
/** Verliert die Grafikkarte die Bühne so oft, gibt sie auf. */
const VERLUSTE_MAX = 3;

const rgb = (hex) => [1, 3, 5].map((i) => Number.parseInt(hex.slice(i, i + 2), 16) / 255);
const kreisrund = (grad) => ((((grad + 180) % 360) + 360) % 360) - 180;
const ohneZusatz = (e) => !e.ctrlKey && !e.altKey && !e.metaKey;
/** Was über der Bühne als Taste an das Studio geht: Start und Kreis, Drop, Zurück und Vor. */
export const fuersStudio = (e) => (ohneZusatz(e) ? e.code === 'Space' || /^(Digit|Numpad)0$/.test(e.code) : e.ctrlKey && !e.altKey && /^[zy]$/i.test(e.key));
/** Die Ziffer 1 bis 8, sonst 0. Mit Umschalt zählt die Taste und nicht ihr Zeichen. */
export const zifferVon = (e) => (!ohneZusatz(e) ? 0 : e.shiftKey ? Number(/^Digit([1-8])$/.exec(e.code)?.[1] ?? 0) : /^[1-8]$/.test(e.key) ? Number(e.key) : 0);

const TON_ENG = 0.55, TON_STUFEN = 2, TON_SCHRITT_MS = 2000, TON_LUFT = 0.4, TON_RUHE_MS = 20_000;

/** Gibt zu jedem Bericht der Engine die Stufe, die die Bühne mindestens nimmt. */
export function erstelleTonwacht() {
  let bericht = null, stufe = 0, mittel = NaN, luecken = NaN, um = 0, schrittUm = -Infinity, luftAb = null;
  return (status, jetzt) => {
    const a = status?.audio;
    if (status === bericht || !Number.isFinite(a?.last)) return stufe;
    const riss = a.takt?.luecken2 > luecken;
    // Beim Aufgehen hat der Rechner kurz viel zu tun: Das Mittel beginnt darum bei einem ruhigen Wert.
    mittel = Number.isFinite(mittel) ? mittel + (a.last - mittel) * (1 - Math.exp(-Math.min(1000, jetzt - um) / 2000)) : Math.min(a.last, TON_LUFT);
    bericht = status; um = jetzt; luecken = a.takt?.luecken2 ?? NaN;
    if (riss || mittel > TON_LUFT) luftAb = null; else luftAb ??= jetzt;
    if ((riss || mittel > TON_ENG) && stufe < TON_STUFEN && jetzt - schrittUm >= TON_SCHRITT_MS) { stufe += 1; schrittUm = jetzt; }
    else if (stufe && luftAb !== null && jetzt - luftAb >= TON_RUHE_MS) { stufe -= 1; luftAb = jetzt; }
    return stufe;
  };
}

/** So lange wartet eine vorgewärmte Grafik auf den Klick, und so oft geht ihr Bau einen Schritt weiter. */
const WARM_MS = 15_000, SCHRITT_MS = 25;

let offen = null, warm = null;
/** Für Proben: was die Bühne gerade tut, oder `null`. */
export const buehneStand = () => offen?.stand() ?? null;

/** Leinwand, Kontext und Zeichner; `galaxie` ist `null`, wo es keine Grafikkarte gibt. */
function neueGrafik() {
  const leinwand = Object.assign(document.createElement('canvas'), { className: 'buehne-bild' });
  let gl = null;
  try { gl = leinwand.getContext('webgl2', { alpha: false, antialias: false, depth: false, stencil: false }); } catch { gl = null; }
  const info = gl?.getExtension('WEBGL_debug_renderer_info');
  return { leinwand, gl, galaxie: gl && !istSoftware(gl.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : gl.RENDERER)) ? erzeugeGalaxie(leinwand) : null };
}
function verwirfGrafik({ gl, galaxie }) {
  const verlust = gl?.getExtension('WEBGL_lose_context');
  try { galaxie?.verwerfen(); } catch { /* der Kontext ist schon fort */ }
  verlust?.loseContext();
}
/** Steht der Zeiger auf dem Knopf, baut die Grafikkarte schon: Beim allerersten Mal braucht sie eine gute Sekunde, danach kennt der Browser
 * ihre Programme. Kommt kein Klick, ist nach einer Weile alles wieder fort; mit `behalten` false, sobald sie bekannt sind. */
export function waermeVor(behalten = true) {
  if (offen || warm) return;
  const g = warm = neueGrafik();
  let ende = performance.now() + WARM_MS;
  const weiter = () => {
    if (warm !== g) return;
    if (performance.now() > ende) { warm = null; verwirfGrafik(g); return; }
    const fertig = !g.galaxie || g.galaxie.vorbereiten();
    // Das erste Bild, das dabei entsteht, soll die Grafikkarte noch zu Ende zeichnen.
    if (fertig && !behalten) ende = Math.min(ende, performance.now() + 400);
    setTimeout(weiter, fertig ? 500 : SCHRITT_MS);
  };
  weiter();
}

/**
 * Öffnet die Bühne über dem Studio.
 * @param {object} studio wie beim Dock (`seq-dock.js`): `karte`, `editor`, `schreibweg`, `ort`, `adresse()`, `projektName()`
 * @param {HTMLElement|null} ausloeser bekommt den Fokus zurück
 */
export function oeffneBuehne(studio, ausloeser = null) {
  if (offen) return;
  const mitRing = ausloeser?.matches(':focus-visible') ?? false;
  const beginn = performance.now(), klang = erstelleBuehnenKlang(), ruhig = matchMedia('(prefers-reduced-motion: reduce)');
  const el = (tag, klasse, mehr = {}) => Object.assign(document.createElement(tag), { className: klasse, ...mehr });
  const dialog = el('dialog', 'buehne', { id: 'buehne' }), flaeche = el('div', 'buehne-flaeche', { tabIndex: 0 });
  const grafik = warm ?? neueGrafik(), { leinwand, gl, galaxie } = grafik; warm = null;
  const wo = el('p', 'buehne-wo'), name = el('span', ''), muster = el('span', 'buehne-muster'), satz = el('p', 'buehne-satz', { hidden: true }), taten = el('div', 'buehne-taten');
  dialog.setAttribute('aria-label', 'Dein Stück als Galaxie'); satz.setAttribute('role', 'status'); leinwand.setAttribute('aria-hidden', 'true');
  flaeche.setAttribute('role', 'group'); flaeche.setAttribute('aria-label', 'Das laufende Stück als Galaxie, Ziehen und Pfeile drehen sie');
  const beschrifte = (k, bild, wort, kuerzel) => { k.title = `${wort} (${kuerzel})`; k.setAttribute('aria-label', wort); k.replaceChildren(symbol(bild, 18)); };
  const taste = (bild, wort, kuerzel, tat) => {
    const k = el('button', 'buehne-taste', { type: 'button' });
    beschrifte(k, bild, wort, kuerzel); taten.append(k);
    k.addEventListener('click', (e) => {
      // Nach einem Klick gehört die Leertaste wieder dem Stück und nicht dieser Taste.
      if (e.detail > 0) flaeche.focus({ preventScroll: true });
      if (e.timeStamp - beginn > DOPPELKLICK_MS) tat();
    });
    return k;
  };
  const startTaste = taste('spiel', 'Start', 'Leertaste', () => studio.karte.querySelector('#seq-start')?.click());
  const vollTaste = taste('stueck', 'Ganzer Schirm', 'F', () => void fuelle(!voll()));
  taste('x', 'Zurück ins Studio', 'Esc', () => void schliesse());
  wo.append(name, muster); flaeche.append(leinwand, wo, taten, satz); dialog.append(flaeche); document.body.append(dialog);

  // ── Grafik ──
  let aufgegeben = false, bereit = false, farben = null, verluste = 0, bereitMs = null, bilder = 0;
  let mass = null, kam = null, faellig = true, regler = neuerRegler(), ruheBis = 0, letztesT = 0, tonStufe = 0;
  const tonwacht = erstelleTonwacht(), stufe = () => Math.max(regler.stufe, tonStufe);
  const blick = BLICKE_GALAXIE.schraeg, winkel = { a: blick.azimutGrad, n: blick.neigungGrad }, ziel = { ...winkel }, abstaende = [];
  const malbar = () => galaxie !== null && !aufgegeben && !gl.isContextLost();
  function sage(text) { satz.textContent = text; satz.hidden = !text; }
  function liesFarben() {
    const s = getComputedStyle(document.documentElement).getPropertyValue('--wf-grund').trim();
    farben = { ...ebenenFarben((WELLEN_PALETTEN[aktuelleWellenPalette()] ?? WELLEN_PALETTEN.original).map(rgb)), grund: rgb(/^#[0-9a-f]{6}$/i.test(s) ? s : '#0c0c0b'), hell: document.documentElement.dataset.thema === 'hell' };
    faellig = true; wecke();
  }
  leinwand.addEventListener('webglcontextlost', (e) => {
    if (zu) return;
    bereit = false; verluste += 1;
    if (verluste >= VERLUSTE_MAX) { aufgegeben = true; sage('Die Grafikkarte hat die Galaxie mehrmals verloren.'); } else e.preventDefault();
  });
  leinwand.addEventListener('webglcontextrestored', () => { faellig = true; wecke(); });
  /** Der Puffer in voller Größe; die Qualitätsstufe zeichnet nur einen Ausschnitt davon, den der Zeichner hochzieht. */
  const puffer = (skala) => { const s = Math.min(mass.gb / mass.b, DPR_HOECHSTENS) * skala; return { b: Math.max(1, Math.round(mass.b * s)), h: Math.max(1, Math.round(mass.h * s)), dpr: s }; };
  function groesse(e) {
    const p = e.devicePixelContentBoxSize?.[0], b = e.contentRect.width, h = e.contentRect.height, dpr = devicePixelRatio || 1;
    if (b < 2 || h < 2) return;
    mass = { b, h, gb: p?.inlineSize ?? Math.round(b * dpr) }; kam = null; faellig = true; ruheBis = performance.now() + EINSCHWINGEN_MS;
    const g = puffer(1);
    if (leinwand.width !== g.b || leinwand.height !== g.h) { leinwand.width = g.b; leinwand.height = g.h; }
    // Noch in diesem Bild: Eine neue Größe leert die Leinwand, sonst stünde sie einen Augenblick leer.
    if (bereit && malbar()) zeichne(0); else wecke();
  }
  /** Der Blick folgt der Hand weich; steht er, wird nichts gerechnet. */
  function blicke(dt) {
    const da = kreisrund(ziel.a - winkel.a), dn = ziel.n - winkel.n;
    if (Math.abs(da) > 0.01 || Math.abs(dn) > 0.01) {
      const zug = Math.abs(da) + Math.abs(dn) < 0.05 ? 1 : 1 - Math.exp(-dt / BLICK_S);
      winkel.a = kreisrund(winkel.a + da * zug); winkel.n += dn * zug; kam = null; faellig = true;
    }
    kam ??= galaxieKamera({ azimutGrad: winkel.a, neigungGrad: winkel.n, breitePx: mass.b, hoehePx: mass.h, fovGrad: blick.fovGrad, randX: RAND_X, randY: RAND_Y });
  }
  function zeichne(dt) {
    blicke(dt); faellig = false;
    const p = puffer(Q_STUFEN[stufe()].skala);
    const ok = galaxie.zeichne(galaxieBild(klang.z, { kam, pufferPx: [p.b, p.h], dprSkala: p.dpr, farben: farben.linear, grund: farben.grund, qStufe: stufe(), ruhig: ruhig.matches, raster: klang.raster, hell: farben.hell }));
    if (!ok) { if (!gl.isContextLost()) sage(galaxie.info().fehler || 'Die Galaxie lässt sich auf dieser Grafikkarte nicht zeichnen.'); return; }
    bilder += 1;
    if (bereitMs === null) { bereitMs = performance.now() - beginn; dialog.dataset.da = ''; }
  }

  /** Solange etwas spielt, geht der Bildschirm nicht aus. Wechselt er das Fenster, lässt der Browser von selbst los; kommt er wieder, gilt
   * es erneut. */
  let wach = null, sollWach = false;
  function halteWach(ja) {
    if (ja === sollWach) return;
    sollWach = ja;
    void wach?.release(); wach = null;
    if (ja) navigator.wakeLock?.request('screen').then((w) => {
      if (!sollWach || wach) { void w.release(); return; }
      wach = w; w.addEventListener('release', () => { if (wach === w) { wach = null; sollWach = false; } });
    }, () => { /* geht hier nicht */ });
  }

  // ── Je Bildschirmbild ──
  const ort = { transport: false, klingt: null, klingtTick: null, kreis: null, kette: null }, drop = dropAn('studio');
  let zu = false, geplant = false, zuletzt = 0, spielt = false;
  /** Steht das Stück, bleiben Name und Tasten da, und die erste heißt „Start“ wie im Studio. */
  function zeigeLauf(an) { if (an === spielt) return; spielt = an; beschrifte(startTaste, an ? 'halt' : 'spiel', an ? 'Stopp' : 'Start', 'Leertaste'); rege(); }
  function wecke() { if (!geplant && !zu) { geplant = true; zeichneDanach(bild); } }
  function bild(t) {
    geplant = false;
    if (zu) return;
    quellenStellen();
    const o = studio.ort?.aktuell(), dt = Math.min(0.1, (t - zuletzt) / 1000);
    zuletzt = t;
    ort.transport = o?.transport === true || o?.spielt === true; ort.klingt = o?.klingt ?? null; ort.klingtTick = o?.klingtTick ?? null; ort.kreis = o?.kreis ?? null;
    ort.kette = studio.editor?.kettenLage?.() ?? null;
    zeigeLauf(ort.transport); tonStufe = tonwacht(studio.status?.(), t);
    const bewegt = klang.plane({ jetztMs: t, ort, ruhig: ruhig.matches, drop: adresse === 'global' ? drop.stand() : null });
    halteWach(klang.z.laeuft && document.visibilityState === 'visible');
    const dreht = Math.abs(kreisrund(ziel.a - winkel.a)) + Math.abs(ziel.n - winkel.n) > 0.01;
    if (malbar()) {
      if (!bereit) { bereit = galaxie.vorbereiten(); faellig = true; } else if (mass && (bewegt || faellig || dreht)) {
        zeichne(dt);
        if (letztesT) { abstaende.push(t - letztesT); if (abstaende.length > 120) abstaende.shift(); }
        letztesT = t;
        const r = regle(regler, { jetzt: performance.now(), abstaende, verborgen: document.hidden, ruhe: performance.now() < ruheBis });
        regler = r.regler; if (r.wechsel) abstaende.length = 0;
      }
    }
    if (!klang.z.ruht || (malbar() && (!bereit || dreht))) wecke(); else letztesT = 0;
  }

  // ── Was gemessen wird ──
  const abos = new Map(); let stueck = null, projekt = null, adresse = '', gewaehlt = '', summeAb = null;
  function quellenStellen() {
    const p = studio.schreibweg?.projekt?.() ?? null, a = studio.adresse(), o = studio.ort?.aktuell(), m = o?.klingt ?? o?.musterId ?? '';
    if (p === projekt && a === adresse && m === gewaehlt) return;
    // Vor dem Hörpegel, damit leises Hören die Galaxie nicht dunkel macht; ein Deck klingt durch seinen Kanalzug.
    if (a !== adresse) { summeAb?.(); summeAb = abonniere(a === 'global' ? { quelle: 'studio' } : { quelle: 'deck', deck: a }, (b) => { if (b.absage) sage('Diese Fassung der Engine kann die Galaxie nicht speisen.'); klang.nimmSumme(b, performance.now()); wecke(); }, { bilder: SCHNELL, ausklang: true }); }
    if (!stueck || a !== adresse || !nurMusterwahl(projekt, p)) { try { stueck = p ? stueckVon(p, a) : null; } catch { stueck = null; } }
    const liste = stueck ? quellenVon(stueck, m) : [], soll = new Set(liste.map((s) => `${a}:${s.nr}:${s.id}`));
    for (const [k, ab] of abos) if (!soll.has(k)) { ab(); abos.delete(k); }
    if (stueck) klang.setzeStueck(stueck, liste);
    for (const s of liste) {
      const k = `${a}:${s.nr}:${s.id}`;
      if (!abos.has(k)) abos.set(k, abonniere({ quelle: 'spur', seqDeck: a, stimme: s.nr }, (b) => { klang.nimmSpur(s.id, b, performance.now()); wecke(); }, { bilder: s.art === 'kick' ? SCHNELL : SONST }));
    }
    projekt = p; adresse = a; gewaehlt = m;
    // Ein gebauter Vorschlag spielt auch Muster, die noch in keiner Datei stehen: Die haben hier keinen Namen.
    name.textContent = seqProjektAnzeige(studio.projektName()) || ''; muster.textContent = stueck?.muster.has(m) ? seqPatternName(m, [...stueck.muster.values()]) : '';
  }

  // ── Ganzer Schirm, Tasten, Hand ──
  let warVoll = false, stillUhr = 0;
  const voll = () => document.fullscreenElement === flaeche;
  /** Der ganze Schirm oder nur das Fenster. Gibt es das hier nicht, bleibt die Bühne im Fenster. */
  async function fuelle(an) {
    if (an === voll()) return;
    // Das Ereignis kommt erst nach dem Versprechen.
    warVoll = false;
    try { await (an ? flaeche.requestFullscreen({ navigationUI: 'hide' }) : document.exitFullscreen()); } catch { /* im Fenster */ }
    warVoll = voll();
  }
  function schirmGewechselt() { const ist = voll(); vollTaste.setAttribute('aria-pressed', String(ist)); if (warVoll && !ist) void schliesse(); warVoll = ist; }
  function rege() { delete dialog.dataset.still; clearTimeout(stillUhr); stillUhr = setTimeout(() => { if (spielt && !taten.matches(':has(:focus-visible)')) dialog.dataset.still = ''; }, STILL_NACH_MS); }
  function anStudio(e) {
    e.preventDefault();
    studio.karte.dispatchEvent(new KeyboardEvent(e.type, { key: e.key, code: e.code, shiftKey: e.shiftKey, ctrlKey: e.ctrlKey, repeat: e.repeat, bubbles: true, cancelable: true }));
  }
  /**
   * Unter der Bühne sieht niemand, was eine Kachel gerade meint. Eine Ziffer heißt darum wie am Pult „spiel das“, und ein leeres Muster
   * spielt sie nicht: Es nähme der Musik den Ton. Mit Umschalt schaltet sie die Besetzung des Musters, das im Studio offen ist: nur,
   * wenn genau das klingt, und nie eine leere Kachel, denn die legte dort ungesehen etwas Neues hinein.
   */
  function beiZiffer(e, nr) {
    e.preventDefault();
    const p = studio.schreibweg?.projekt?.(), a = studio.adresse(), o = studio.ort?.aktuell();
    if (e.type !== 'keydown' || e.repeat || !stueck || !p) return;
    if (!e.shiftKey) { if (seqBesitzer(p, a).muster[nr - 1]?.notes.length) studio.editor.spieleMuster(nr - 1); return; }
    if (a === 'global' && o?.klingt && o.klingt === o.musterId && besetzungsStand(p, a, o.klingt)[nr - 1].spuren.length) anStudio(e);
  }
  const beiTaste = (e) => {
    const eigene = (e.key === ' ' || e.key === 'Enter') && e.target.closest?.('button'), nr = zifferVon(e);
    if (e.type === 'keydown' && e.key === 'Tab') rege();
    if (e.key.toLowerCase() === 'f' && ohneZusatz(e)) { e.preventDefault(); if (e.type === 'keydown' && !e.repeat) void fuelle(!voll()); } else if (nr) beiZiffer(e, nr); else if (!eigene && fuersStudio(e)) anStudio(e);
    // Alles Übrige endet hier: Unter der Bühne soll sich nichts bewegen, was man nicht sieht. Escape schließt trotzdem (`cancel`).
    e.stopPropagation();
  };
  dialog.addEventListener('keydown', beiTaste); dialog.addEventListener('keyup', beiTaste);
  dialog.addEventListener('cancel', (e) => { e.preventDefault(); void schliesse(); });
  for (const n of ['pointermove', 'pointerdown']) dialog.addEventListener(n, rege);
  dialog.addEventListener('contextmenu', (e) => e.preventDefault());
  dialog.addEventListener('wheel', (e) => e.preventDefault(), { passive: false });
  const loese = ziehe(flaeche, { schwelle: 3, nicht: 'button', lies: () => { dialog.dataset.zieht = ''; return { ...ziel }; },
    bewege: (z, dx, dy, e) => { const fein = e?.pointerType !== undefined && e.shiftKey ? 0.25 : 1, k = klemmeGalaxieKamera({ azimutGrad: z.a - 0.3 * fein * dx, neigungGrad: z.n + 0.25 * fein * dy }); return { a: k.azimutGrad, n: k.neigungGrad }; },
    vorschau: (z, laeuft) => { Object.assign(ziel, z); if (!laeuft) delete dialog.dataset.zieht; wecke(); },
    ablegen: (z, { bewegt }) => { if (bewegt) Object.assign(ziel, z); delete dialog.dataset.zieht; wecke(); } });
  flaeche.addEventListener('dblclick', (e) => { if (e.target.closest('button')) return; ziel.a = blick.azimutGrad; ziel.n = blick.neigungGrad; wecke(); });

  // ── Auf und zu ──
  const messer = new ResizeObserver((l) => groesse(l.at(-1))), thema = new MutationObserver(liesFarben);
  // Steht das Stück, kommt kein Messbild: Ein anderes Muster nennt dann der Ort.
  const ortAb = studio.ort?.abonniere(wecke);
  async function schliesse() {
    if (zu) return;
    // Erst der Schirm, dann die Bühne: So sieht man das Studio nie in der Größe des ganzen Schirms.
    if (voll()) await fuelle(false);
    if (zu) return;
    zu = true; offen = null; halteWach(false);
    zeichneNichtMehr(bild); clearTimeout(stillUhr); messer.disconnect(); thema.disconnect(); loese();
    document.removeEventListener('fullscreenchange', schirmGewechselt); removeEventListener('hades-wellenpalette', liesFarben);
    ortAb?.(); summeAb?.(); for (const ab of abos.values()) ab();
    verwirfGrafik(grafik);
    delete document.body.dataset.buehne;
    dialog.close(); dialog.remove();
    // `close()` gibt den Fokus schon zurück, nach einer Taste aber mit Ring, und unter dem Knopf bliebe sein Hinweis stehen.
    document.activeElement?.blur(); ausloeser?.focus({ preventScroll: true, focusVisible: mitRing });
  }
  offen = { stand: () => ({ bereitMs, bilder, stufe: stufe(), tonStufe, p95: perzentil(abstaende, 0.95), quellen: [...abos.keys()], puffer: [leinwand.width, leinwand.height], sterne: klang.z.toene.filter((s) => klang.z.zeit - s.t0 < s.leben).length, satz: satz.textContent, ...galaxieDiagnose(klang.z) }) };
  dialog.showModal(); document.body.dataset.buehne = '';
  if (!galaxie) sage('Die Galaxie braucht die Grafikkarte, und die ist hier nicht zu erreichen.');
  liesFarben(); rege();
  try { messer.observe(flaeche, { box: 'device-pixel-content-box' }); } catch { messer.observe(flaeche); }
  thema.observe(document.documentElement, { attributes: true, attributeFilter: ['data-thema'] }); addEventListener('hades-wellenpalette', liesFarben);
  document.addEventListener('fullscreenchange', schirmGewechselt);
  void fuelle(true);
}
