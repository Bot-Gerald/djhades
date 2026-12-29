// Die Seite: Musik, Geräte, Sprache, Hell und Dunkel. Sie speichert nichts, weder hier noch beim Besucher.
import { BAENDER, MISST, erstelleSpieler } from './spieler.js';

const WURZEL = document.documentElement, $ = (t) => document.querySelector(`[data-teil="${t}"]`), $$ = (w, in_ = document) => [...in_.querySelectorAll(w)];
const RUHIG = matchMedia('(prefers-reduced-motion: reduce)'), hier = (was) => new URL(was, import.meta.url).href, en = () => WURZEL.lang === 'en';
const { stuecke } = JSON.parse(document.getElementById('daten').textContent), stueck = new Map(stuecke.map((s) => [s.k, s]));
const uhr = (sek) => `${Math.floor(sek / 60)}:${String(Math.floor(sek % 60)).padStart(2, '0')}`, cover = (k) => hier(`../bild/tracks/${k}.webp`);

// ── Musik ────────────────────────────────────────────────────────────────────
const musik = $('musik'), feld = $('noten'), strich = feld.querySelector('i'), zeiger = $('zeiger'), pille = $('laeuft'), wahl = $$('[data-track]');
/** Der Track auf der Bühne. */
let dies = stuecke[0].k, gespielt = false, weit = 0, zieht = null, sichtbar = true, titel = document.title;
const spieler = erstelleSpieler({ adresse: (k) => hier(`../@ton@/${k}.m4a`), beiStand: zeigeStand, beiEnde: (k) => spiele(stuecke[(stuecke.findIndex((s) => s.k === k) + 1) % stuecke.length].k, 0) });

function zeige(k) {
  const s = stueck.get(k);
  dies = k;
  musik.style.setProperty('--f', s.farbe); musik.style.setProperty('--bild', `url("${cover(k)}")`);
  $('cover').src = cover(k); $('notenbild').src = hier(`../bild/tracks/${k}-noten.webp`);
  $('titel').textContent = s.titel; $('daten').textContent = ` · ${s.bpm} BPM`; $('gesamt').textContent = uhr(Math.round(s.dauer));
  for (const d of $$('[data-fuer]')) d.hidden = d.dataset.fuer !== k;
  for (const w of wahl) w.setAttribute('aria-pressed', String(w.dataset.track === k));
  feld.setAttribute('aria-valuemax', Math.round(s.dauer));
  zeigeStelle(spieler.dies === k ? spieler.zeit() : 0); faerbt = performance.now() + 900;
}
// Kam ein Bild nicht an, bleibt sein Platz leer, statt ein kaputtes Zeichen zu zeigen; der nächste Druck auf Abspielen holt es neu.
for (const b of [$('cover'), $('notenbild')]) { b.addEventListener('error', () => { b.style.visibility = 'hidden'; }); b.addEventListener('load', () => { b.style.visibility = ''; }); }
function spiele(k, ab) {
  studio?.schliesse(); gespielt = true;
  if (k !== dies || spieler.riss) zeige(k);
  if ('mediaSession' in navigator) {
    navigator.mediaSession.metadata = new MediaMetadata({ title: stueck.get(k).titel, artist: 'DjJohan', artwork: [{ src: cover(k), sizes: '560x560', type: 'image/webp' }] });
    navigator.mediaSession.setActionHandler('pause', () => spieler.halte()); navigator.mediaSession.setActionHandler('play', () => spieler.spiele(spieler.dies));
    navigator.mediaSession.setActionHandler('previoustrack', () => nachbar(-1)); navigator.mediaSession.setActionHandler('nexttrack', () => nachbar(1));
  }
  void spieler.spiele(k, ab);
}
const spielt = (k) => spieler.dies === k && spieler.will, schalte = (k) => { if (spielt(k)) spieler.halte(); else spiele(k); };
$('spiel').addEventListener('click', () => schalte(dies)); $('platte').addEventListener('click', () => schalte(dies)); pille.lastElementChild.addEventListener('click', () => { const k = spieler.dies ?? dies; if (spieler.will) spieler.halte(); else spiele(k); }); pille.firstElementChild.addEventListener('click', () => { if (spieler.dies && spieler.dies !== dies) zeige(spieler.dies); });
for (const w of wahl) w.addEventListener('click', () => schalte(w.dataset.track));
/** Der Nachbar auf der Bühne; spielt gerade etwas, spielt er weiter. */
const nachbar = (um) => { const k = stuecke[(stuecke.findIndex((s) => s.k === dies) + um + stuecke.length) % stuecke.length].k; if (spieler.will) spiele(k, 0); else zeige(k); };
for (const k of $$('[data-weiter]')) k.addEventListener('click', () => nachbar(Number(k.dataset.weiter)));

/** Was in der Leiste steht: der Strich und, für die Vorlesehilfe, die Zeit. */
function zeigeStelle(sek) {
  const { dauer, bis } = stueck.get(dies), px = `${(Math.min(1, sek / bis) * weit).toFixed(1)}px`;
  if (strich.px !== px) { strich.px = px; strich.style.transform = `translateX(${px})`; }
  if (feld.getAttribute('aria-valuenow') !== String(Math.floor(sek))) { feld.setAttribute('aria-valuenow', Math.floor(sek)); feld.setAttribute('aria-valuetext', `${uhr(sek)} / ${uhr(dauer)}`); $('zeit').textContent = uhr(sek); }
}
const springe = (sek) => { const ab = Math.min(stueck.get(dies).dauer - 1, Math.max(0, sek)); if (spielt(dies)) spieler.springe(ab); else spiele(dies, ab); };
const stelle = (ev) => { const r = feld.getBoundingClientRect(); return Math.min(1, Math.max(0, (ev.clientX - r.left) / r.width)) * stueck.get(dies).bis; };
feld.addEventListener('pointerdown', (ev) => { if (ev.button) return; feld.setPointerCapture(ev.pointerId); zieht = stelle(ev); zeigeStelle(zieht); });
feld.addEventListener('pointermove', (ev) => {
  if (zieht !== null) zeigeStelle(zieht = stelle(ev));
  if (ev.pointerType !== 'mouse') return;
  const x = Math.min(weit - 1, Math.max(0, ev.clientX - feld.getBoundingClientRect().left)); zeiger.hidden = false; zeiger.dataset.zeit = uhr(stelle(ev)); zeiger.style.setProperty('--z', `${x}px`); zeiger.toggleAttribute('data-links', x > weit - 76);
});
feld.addEventListener('pointerleave', () => { zeiger.hidden = true; });
feld.addEventListener('pointerup', () => { if (zieht !== null) springe(zieht); zieht = null; }); feld.addEventListener('pointercancel', () => { zieht = null; });
feld.addEventListener('keydown', (ev) => {
  const jetzt = spieler.dies === dies ? spieler.zeit() : 0, wohin = { ArrowRight: jetzt + 10, ArrowUp: jetzt + 10, ArrowLeft: jetzt - 10, ArrowDown: jetzt - 10, Home: 0, End: Infinity }[ev.key];
  if (ev.key === ' ' || ev.key === 'Enter') { ev.preventDefault(); schalte(dies); } else if (wohin !== undefined) { ev.preventDefault(); springe(wohin); }
});

function zeigeStand() {
  const an = spielt(dies), da = spieler.dies ?? dies;
  musik.dataset.an = String(an); musik.dataset.wartet = String(an && spieler.laedt);
  $('spiel').setAttribute('aria-label', en() ? (an ? 'Pause' : 'Play') : (an ? 'Anhalten' : 'Abspielen'));
  $('meldung').textContent = !spieler.riss ? '' : en() ? 'That did not load. Press play again.' : 'Kam nicht an. Noch mal drücken.';
  for (const w of wahl) w.dataset.spielt = String(spielt(w.dataset.track));
  // Der Reiter im Browser sagt, was spielt.
  document.title = spieler.will ? `${stueck.get(da).titel} · DjJohan · DJ HADES` : titel;
  pille.hidden = !gespielt || sichtbar; pille.dataset.an = String(spieler.will);
  if (!pille.hidden) { const s = stueck.get(da); if (pille.dataset.track !== da) { pille.dataset.track = da; pille.querySelector('img').src = cover(da); pille.querySelector('span').textContent = s.titel; } pille.firstElementChild.setAttribute('aria-label', `${s.titel}: ${en() ? 'go to the player' : 'zum Spieler'}`); pille.lastElementChild.setAttribute('aria-label', en() ? (spieler.will ? 'Pause' : 'Play') : (spieler.will ? 'Anhalten' : 'Weiterhören')); }
}
new IntersectionObserver(([e]) => { sichtbar = e.isIntersecting; zeigeStand(); }, { threshold: 0.12 }).observe(musik);

// Lautstärke: gilt, bis man die Seite schließt. Der Regler folgt dem Ohr, halbe Strecke ist etwa halb so laut.
const laut = $('laut'), stumm = $('stumm');
const stelleLaut = () => { const aus = stumm.getAttribute('aria-pressed') === 'true', v = aus ? 0 : laut.value / 100; laut.style.setProperty('--v', `${v * 100}%`); spieler.laut = v * v; };
laut.addEventListener('input', () => { stumm.setAttribute('aria-pressed', String(laut.value === '0')); stelleLaut(); });
stumm.addEventListener('click', () => { const an = stumm.getAttribute('aria-pressed') === 'true'; stumm.setAttribute('aria-pressed', String(!an)); if (an && laut.value === '0') laut.value = 60; stelleLaut(); });

// Das Spektrum: gemessen, in der Farbe des Tracks. In Ruhe eine Reihe Punkte.
const leinwand = $('spektrum'), stift = leinwand.getContext('2d'), hoehe = new Float32Array(BAENDER);
function zeichneSpektrum(sp) {
  const b = leinwand.width, h = leinwand.height, je = b / BAENDER, dick = Math.max(2, je * 0.56);
  stift.clearRect(0, 0, b, h); stift.fillStyle = getComputedStyle(leinwand).color; stift.beginPath();
  let rest = 0;
  for (let i = 0; i < BAENDER; i += 1) { const v = sp ? sp[i] : 0; hoehe[i] += (v - hoehe[i]) * (v > hoehe[i] ? 0.55 : 0.13); rest = Math.max(rest, hoehe[i]); const g = Math.max(dick, hoehe[i] * h); stift.roundRect(je * i, h - g, dick, g, Math.min(dick / 2, 5)); }
  stift.fill();
  return rest > 0.01;
}
/** Bis wann die Punkte auch in Ruhe neu gezeichnet werden: solange die Bühne die Farbe wechselt. */
let lebt = true, faerbt = 0;
if (!MISST) leinwand.hidden = true;
new ResizeObserver(() => { weit = feld.clientWidth; const x = Math.min(2, devicePixelRatio || 1); leinwand.width = Math.round(leinwand.clientWidth * x); leinwand.height = Math.round(leinwand.clientHeight * x); lebt = true; zeigeStelle(spieler.dies === dies ? spieler.zeit() : 0); }).observe(musik);
(function bild() {
  requestAnimationFrame(bild);
  const an = spieler.laeuft && spieler.dies === dies;
  if (!sichtbar || (!an && !lebt && performance.now() > faerbt)) return;
  if (an && zieht === null) zeigeStelle(spieler.zeit());
  lebt = zeichneSpektrum(an ? spieler.spektrum() : null) || an;
}());
// Ein Track hat seine eigene Adresse: djhades.de/#orion137
const gewuenscht = () => { const k = location.hash.slice(1); if (!stueck.has(k)) return false; if (!spieler.will) zeige(k); musik.scrollIntoView(); return true; };
zeige(dies); zeigeStand(); gewuenscht(); addEventListener('hashchange', gewuenscht);

// ── Geräte: Ein Druck, und das echte Gerät geht auf ──────────────────────────
let studio = null, kommt = null, ton = null;
const blatt = $('studio'), ladeStil = (name) => new Promise((gut, schlecht) => { const l = document.createElement('link'); Object.assign(l, { rel: 'stylesheet', href: hier(name), onload: gut, onerror: schlecht }); document.head.append(l); });
const ladeSkript = (name) => new Promise((gut, schlecht) => { const s = document.createElement('script'); Object.assign(s, { src: hier(name), onload: gut, onerror: schlecht }); document.head.append(s); });
async function ladeStudio() {
  await Promise.all([ladeStil('programm/geraete.css'), ladeStil('studio.css'), en() ? ladeSkript('programm/sprache.js') : null]);
  const { starteStudio } = await import('./studio/studio.js');
  return starteStudio(blatt, ton);
}
for (const k of $$('[data-geraet]')) k.addEventListener('click', async () => {
  spieler.halte();
  // Den Ton im selben Zug wie den Druck wecken: Safari erlaubt es nur dann, und das Studio kommt erst danach.
  if (!kommt && globalThis.AudioContext) { ton = new AudioContext({ latencyHint: 0.02 }); void ton.resume(); }
  k.dataset.laedt = 'true';
  try { studio = await (kommt ??= ladeStudio()); studio.oeffne(k.dataset.geraet); } catch (fehler) { console.error(fehler); void ton?.close().catch(() => {}); kommt = null; blatt.hidden = true; } finally { delete k.dataset.laedt; }
});

// ── Bilder aus dem Programm laufen, solange man hinsieht ─────────────────────
const laufe = (b, da) => {
  if (b.play) { if (da && !RUHIG.matches) b.play().catch(() => {}); else b.pause(); return; }
  b.dataset.steht ??= b.getAttribute('src'); b.dataset.da = String(da);
  if (!da || RUHIG.matches) { b.src = b.dataset.steht; return; }
  const l = new Image(), was = b.dataset.lebt; l.src = was; l.decode().then(() => { if (b.dataset.da === 'true' && b.dataset.lebt === was) b.src = l.src; }, () => {});
};
// Einen Film anzufangen kostet den Browser einen Augenblick, und beim Rollen sieht man den als Ruck. Darum fängt er erst an, wenn das Rollen ruht; anhalten darf er sofort.
let rollt = 0; const wartet = new Set();
addEventListener('scroll', () => { clearTimeout(rollt); rollt = setTimeout(() => { rollt = 0; for (const b of wartet) if (b === schein) void belebeSchein(); else laufe(b, true); wartet.clear(); }, 160); }, { passive: true });
const sieht = (rand) => new IntersectionObserver((liste) => { for (const { target, isIntersecting } of liste) { if (isIntersecting && rollt) wartet.add(target); else { wartet.delete(target); laufe(target, isIntersecting); } } }, rand);
// Von den Geräten läuft die Reihe in der Mitte des Fensters; achtzehn zugleich wären Unruhe und Last.
const gross = sieht({ threshold: 0.2 }), klein = sieht({ rootMargin: '-42% 0px -42% 0px' }), bewegte = $$('[data-lebt], [data-film]'), beobachte = (b) => (b.closest('[data-geraet]') ? klein : gross).observe(b);
bewegte.forEach(beobachte);
const agenten = document.getElementById('agenten');
new IntersectionObserver(([e]) => { agenten.dataset.da = String(e.isIntersecting); }, { threshold: 0.5 }).observe(agenten);

// ── Was es kostet: DjJohan sagt seinen Satz und hält den Schein hin ───────────
const gruss = $('gruss'), spruch = $('spruch'), schein = $('schein'); let papier = null, papierDa = false, redet = 0;
/** Er spricht Wort für Wort, jeder Satz auf seiner Zeile, dazwischen holt er Luft. So lange flackern die Augen. */
function sage() {
  const worte = spruch.dataset.wort.split(' '); let wann = 0.3;
  spruch.replaceChildren(...worte.flatMap((w, i) => { const s = document.createElement('span'), ende = w.endsWith('.') && i < worte.length - 1; s.textContent = w; s.style.animationDelay = `${wann.toFixed(2)}s`; wann += ende ? 0.42 : 0.1; return ende ? [s, ' ', document.createElement('br')] : [s, ' ']; }));
  if (RUHIG.matches) return;
  gruss.dataset.spricht = ''; clearTimeout(redet); redet = setTimeout(() => { delete gruss.dataset.spricht; }, wann * 1000);
}
if (!RUHIG.matches) gruss.dataset.da = 'false';
const erstesMal = new IntersectionObserver(([e]) => { if (!e.isIntersecting) return; erstesMal.disconnect(); if (gruss.dataset.da === 'false') { gruss.dataset.da = 'true'; sage(); } }, { threshold: 0.4 }); erstesMal.observe(gruss);
const scheinBilder = () => { const s = WURZEL.lang; return [hier(`../bild/schein-${s}.webp`), hier(`../bild/schein-hinten-${s}.webp`), hier(`../bild/schein-gross-${s}.webp`)]; };
// Beweglich wird er, kurz bevor er ins Bild kommt, und erst, wenn das Rollen ruht. Ohne WebGL oder mit abgeschalteter Bewegung bleibt das Bild, und ein Druck zeigt die Rückseite.
async function belebeSchein() { if (papier || RUHIG.matches) return; papier = 'kommt'; try { const { belebe } = await import('./schein.js'); const [, hinten, gross] = scheinBilder(); papier = await belebe(schein, gross, hinten); } catch { papier = null; } papier?.laufe?.(papierDa); }
new IntersectionObserver(([e]) => { papierDa = e.isIntersecting; gruss.toggleAttribute('data-weg', !papierDa); if (papierDa && !papier) { if (rollt) wartet.add(schein); else void belebeSchein(); } papier?.laufe?.(papierDa); }, { rootMargin: '240px 0px' }).observe(schein);
// Figur und Schein kommen und entpacken sich in einer ruhigen Minute nach dem Laden, nicht erst, wenn man daran vorbeirollt.
addEventListener('load', () => setTimeout(() => { for (const b of gruss.querySelectorAll('img')) { b.loading = 'eager'; b.decode().catch(() => {}); } }, 1200));
// Vorleseprogramme hören die Seite, die gerade oben liegt. Der Name steht am Knopf: Bewegt sich der Schein, ist das Bild darunter verborgen.
schein.addEventListener('click', () => { const oben = schein.dataset.rueck; schein.dataset.rueck = schein.getAttribute('aria-label'); schein.setAttribute('aria-label', oben); if (papier?.drehe) { papier.drehe(); return; } schein.toggleAttribute('data-hinten'); schein.querySelector('img').src = scheinBilder()[schein.hasAttribute('data-hinten') ? 1 : 0]; });

// ── Hell und Dunkel, Deutsch und Englisch ────────────────────────────────────
// Weil die Seite nichts speichert, reist „hell“ zu den Textseiten im Anhang der Adresse mit (`thema.js`).
const hell = () => WURZEL.dataset.thema === 'hell', nimmMit = () => { for (const a of $$('footer a[href$=".html"], footer a[href*=".html#"]')) a.hash = hell() ? 'hell' : ''; };
nimmMit();
$('thema').addEventListener('click', () => { if (hell()) delete WURZEL.dataset.thema; else WURZEL.dataset.thema = 'hell'; nimmMit(); document.querySelector('meta[name="theme-color"]')?.setAttribute('content', getComputedStyle(WURZEL).getPropertyValue('--s-grund').trim()); lebt = true; });

const EIGEN = new Set(['titel', 'daten', 'zeit', 'gesamt', 'laeuft', 'studio', 'meldung', 'zeiger', 'spruch', 'schein']), WORTE = ['href', 'src', 'poster', 'alt', 'title', 'aria-label', 'data-lebt', 'data-rueck', 'data-kopiere', 'data-fertig', 'data-wort'];
/** Übernimmt Worte und Wege aus der anderen Fassung. Beide kommen aus derselben Vorlage; passt etwas nicht, sagt sie es. */
function uebernimm(a, b) {
  if (a.nodeType !== b.nodeType || a.nodeName !== b.nodeName) return false;
  if (a.nodeType === Node.TEXT_NODE) { if (a.data !== b.data) a.data = b.data; return true; }
  if (a.nodeType !== Node.ELEMENT_NODE || a.nodeName === 'SCRIPT') return true;
  for (const n of WORTE) if (b.hasAttribute(n) && a.getAttribute(n) !== b.getAttribute(n)) a.setAttribute(n, b.getAttribute(n));
  if (EIGEN.has(a.dataset?.teil)) return true;
  return a.childNodes.length === b.childNodes.length && [...a.childNodes].every((k, i) => uebernimm(k, b.childNodes[i]));
}
/** Wechselt die Sprache an Ort und Stelle: Die Musik spielt weiter, und man bleibt, wo man ist. */
async function sprich(sprache) {
  if (WURZEL.lang === sprache) return;
  const adresse = hier(sprache === 'en' ? '../en/' : '../');
  // Nach einem geöffneten Gerät sind dessen Texte geladen: Dann lädt die Seite neu, bleibt aber hell oder dunkel und an derselben Stelle.
  if (kommt) { location.href = `${adresse}#${hell() ? 'hell' : ''}/${[...wege.entries()].find(([, a]) => a.hasAttribute('aria-current'))?.[0].id ?? ''}`; return; }
  try {
    const neu = new DOMParser().parseFromString(await (await fetch(adresse)).text(), 'text/html');
    if (neu.documentElement.lang !== sprache) throw new Error('andere Seite');
    for (const b of bewegte) { gross.unobserve(b); klein.unobserve(b); }
    for (const l of $$('link[rel="icon"]')) l.href = l.href;
    history.replaceState(null, '', adresse);
    WURZEL.lang = sprache; titel = neu.title;
    if (!uebernimm(document.body, neu.body)) throw new Error('andere Form');
    for (const b of bewegte) { delete b.dataset.steht; b.dataset.da = 'false'; beobachte(b); }
    zeigeSprache(); zeige(dies); zeigeStand(); nimmMit(); sage();
    schein.querySelector('canvas')?.remove(); papier = null; schein.removeAttribute('data-hinten'); schein.querySelector('img').src = scheinBilder()[0]; if (papierDa) void belebeSchein();
  } catch { location.href = adresse; }
}
const zeigeSprache = () => { for (const k of $$('[data-sprache]')) k.setAttribute('aria-pressed', String(k.dataset.sprache === WURZEL.lang)); };
for (const k of $$('[data-sprache]')) k.addEventListener('click', () => void sprich(k.dataset.sprache));
zeigeSprache();

// ── Die Kopfzeile zeigt, wo man gerade ist ───────────────────────────────────
const wege = new Map($$('.kopf nav a').map((a) => [document.querySelector(a.getAttribute('href')), a]));
const wo = new IntersectionObserver((liste) => { for (const { target, isIntersecting } of liste) { const a = wege.get(target); if (isIntersecting) { for (const x of wege.values()) x.removeAttribute('aria-current'); a.setAttribute('aria-current', 'true'); } else a.removeAttribute('aria-current'); } }, { rootMargin: '-45% 0px -50% 0px' });
for (const e of wege.keys()) wo.observe(e);
const kopf = document.querySelector('.kopf'), klappe = (auf) => { kopf.toggleAttribute('data-offen', auf); $('menue').setAttribute('aria-expanded', String(auf)); };
$('menue').addEventListener('click', () => klappe(!kopf.hasAttribute('data-offen')));
kopf.querySelector('nav').addEventListener('click', (ev) => { if (ev.target.closest('a')) klappe(false); });
addEventListener('keydown', (ev) => { if (ev.key === 'Escape' && kopf.hasAttribute('data-offen')) { klappe(false); $('menue').focus(); } });
document.addEventListener('pointerdown', (ev) => { if (!ev.target.closest('.kopf')) klappe(false); });

// ── Laden, Kopieren ──────────────────────────────────────────────────────────
const system = navigator.userAgentData?.platform ?? navigator.platform, meins = /android/i.test(navigator.userAgent) ? null : /win/i.test(system) ? 'windows' : /mac/i.test(system) && navigator.maxTouchPoints < 2 ? 'mac' : /linux/i.test(system) ? 'linux' : null;
for (const a of $$('[data-system]')) {
  if (a.dataset.system === meins) a.dataset.meins = '';
  a.addEventListener('click', () => { for (const w of $$('[data-warnt]')) w.hidden = w.dataset.warnt !== a.dataset.system; });
}
for (const k of $$('[data-kopiere]')) k.addEventListener('click', async () => {
  const wort = k.textContent;
  try { await navigator.clipboard.writeText(k.dataset.kopiere); } catch {
    // Der Browser gibt die Zwischenablage nicht her: Dann steht der Satz da, markiert zum Kopieren von Hand.
    const kasten = k.parentElement.querySelector('.satz') ?? k.parentElement.appendChild(Object.assign(document.createElement('p'), { className: 'satz' }));
    kasten.textContent = k.dataset.kopiere; getSelection().selectAllChildren(kasten); return;
  }
  if (wort === k.dataset.fertig) return;
  k.style.minWidth = `${k.offsetWidth}px`; k.textContent = k.dataset.fertig; setTimeout(() => { if (k.textContent === k.dataset.fertig) k.textContent = wort; k.style.minWidth = ''; }, 1800);
});
