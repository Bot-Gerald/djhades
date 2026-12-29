// „Bewegen“ im Menü am Regler: Hier zieht man auf, wie ein Regler im Takt schwingt.
//
// Oben vier Formen, darunter ein Glas über den ganzen Weg des Reglers, unten acht Längen.
import { anteilZuWert, runde, stufenVon, wertZuAnteil } from './geraet-katalog.js';
import { schieber } from './leichte-anzeige.js';
import { legeWort } from './leinwand-wort.js';
import { fahrtRaum, rest, wertBei } from './fahrt-rechnung.js';
import { FEIN, erstelleRadweg, stelltMitRad } from './rad-regel.js';
import { FORMEN, LAENGEN, WEG_AB, bewegungWert, laengePasst, laengeSperre, zielStelle } from './regler-bewegung.js';
import { text as wertText } from './seq-fahrt-modell.js';
import { symbol } from './symbole.js';
import { inMustern } from './toene-an-muster.js';

const TAKT = 3840;
/** Rand über und unter der Kurve; so weit ragt der Griff an den Enden des Reglers heraus. */
const RAND = 8;
/** Ohne eigenen Zug geht eine Bewegung so weit (Anteil des Reglerwegs), nach unten, wenn oben kein Platz ist. */
const VORSCHLAG = 0.25;
/** Senkrechter Weg am Regler für den ganzen Bereich, wie an jedem Drehknopf (`WEG` in `drehregler.js`). */
const WEG_PX = 180;
/** So lange ruht die Hand nach einem Klick oder einer Taste, bevor geschrieben wird. */
const RUHE_KLICK = 700, RUHE_TASTE = 400;
/** So nah am Griff fasst ihn der Zeiger, ohne dass er springt, und so nah an der Ruhe fasst er sie. */
const GRIFF_PX = 12, LINIE_PX = 7;
const SCHRIFT = '11px "Bahnschrift", "Segoe UI Variable Text", "Segoe UI", sans-serif';
/** Spielt gerade ein anderes Muster, ist die Bewegung geschrieben, aber noch nicht zu hören. */
const ERST_DANN = 'Zu hören, sobald dieses Muster klingt';
/** Womit das Feld das nächste Mal aufgeht. */
const zuletzt = { form: 'feder', weite: 960 };

const klemme = (w, a, b) => Math.min(b, Math.max(a, w));
const rgba = (f, a) => `rgba(${f[0]},${f[1]},${f[2]},${a})`;
const el = (tag, klasse, text = '') => Object.assign(document.createElement(tag), { className: klasse, textContent: text });

/**
 * @param {HTMLElement} karte Hierher kommt das Feld.
 * @param {object} griff `bewegen(ziel)` aus `fahrt-aufnahme.js`
 * @param {{ farben: { licht: number[], hell: number[], glas: number[] }, dreh?: HTMLElement|null, geaendert?: () => void }} o
 *   `farben` als `[r, g, b]`; `dreh`: die Hülle des Knopfs, deren feiner Bogen beim Ziehen mitwächst; `geaendert`: etwas daran ist
 *   jetzt anders, auch durch Zurück.
 */
export function baueBewegen(karte, griff, { farben, dreh = null, geaendert = () => {} }) {
  const p = griff.param, anteil = (w) => wertZuAnteil(p, w), wertAus = (a) => runde(p, anteilZuWert(p, klemme(a, 0, 1)));
  let form = zuletzt.form, weite = zuletzt.weite, b = p.vorgabe, z = b, an = false;
  /** Eine von Hand gedrehte Schleife, die keine der vier Formen ist: Sie steht so im Glas, wie sie fährt. */
  let frei = null, zug = null, zu = false, woanders = false;
  /** Was unter dem Zeiger liegt: `ziel`, `ruhe` oder nichts. */
  let nah = '';

  const wurzel = el('section', 'bw'), formen = el('div', 'bw-formen'), glas = el('div', 'bw-glas'), bild = el('canvas', ''), punkt = el('i', 'bw-jetzt');
  const laengen = el('div', 'bw-laengen'), satz = el('p', 'rm-satz');
  wurzel.setAttribute('role', 'group'); wurzel.setAttribute('aria-label', 'Im Takt bewegen');
  formen.setAttribute('role', 'group'); formen.setAttribute('aria-label', 'Form');
  const knopf = (klasse, name, tun) => { const k = el('button', klasse); k.type = 'button'; k.title = name; k.setAttribute('aria-label', name); k.addEventListener('click', tun); return k; };
  const formKnoepfe = FORMEN.map((f) => { const k = knopf('bw-form', f.name, () => waehleForm(f.id)); k.append(symbol(f.symbol, 18)); formen.append(k); return [f.id, k]; });
  const aus = knopf('bw-aus', 'Bewegung beenden', () => { void beende(); glas.focus({ preventScroll: true }); });
  aus.append(symbol('halt', 12)); formen.append(aus);
  glas.tabIndex = 0;
  glas.setAttribute('role', 'slider'); glas.setAttribute('aria-orientation', 'vertical'); glas.setAttribute('aria-valuemin', '0'); glas.setAttribute('aria-valuemax', '100');
  glas.setAttribute('aria-label', `${p.name}: wie weit er schwingt`);
  punkt.hidden = true;
  glas.append(bild, punkt);
  laengen.setAttribute('role', 'group'); laengen.setAttribute('aria-label', 'Länge eines Umlaufs');
  const laengenKnoepfe = LAENGEN.map((l) => { const k = knopf('bw-laenge', l.name, () => waehleLaenge(l.ticks)); k.textContent = l.wort; laengen.append(k); return [l, k]; });
  laengen.append(el('span', 'bw-einheit', 'Takte'));
  satz.setAttribute('role', 'alert'); satz.hidden = true;
  const alle = el('button', 'rm-tat bw-alle'), alleWort = el('span', '', 'In alle Muster');
  alle.type = 'button';
  alle.append(symbol('kopie', 14), alleWort);
  alle.addEventListener('click', () => { void inAlle(); });
  const ersetzt = el('p', 'rm-satz');
  ersetzt.dataset.art = 'hinweis'; ersetzt.hidden = true;
  wurzel.append(formen, glas, laengen, satz, alle, ersetzt);
  karte.append(wurzel);
  let setzePunkt = null;

  // ── Stand ─────────────────────────────────────────────────────────────────────────────────────────────
  const jetzt = () => ({ form, weite, b, z });
  /** Wohin es ohne eigenen Zug ginge. */
  function vorschlag() {
    const n = stufenVon(p)?.length ?? 0, weit = Math.max(VORSCHLAG, n > 1 ? 1 / (n - 1) : 0), a = anteil(b);
    return wertAus(a + weit <= 1 ? a + weit : a - weit);
  }
  /** Ein Satz unter den Längen; `hinweis`: Es ist nichts schiefgegangen. Ohne Text bleibt nur stehen, was weiter gilt. */
  function sage(text, hinweis = !text) {
    const steht = text || (woanders ? ERST_DANN : '');
    satz.textContent = steht; satz.hidden = !steht; satz.dataset.art = hinweis ? 'hinweis' : '';
  }

  /** Liest, was am Regler gilt. */
  function lies() {
    if (zug || zu) return;
    const s = griff.stand(), neu = s.bewegung, weg = Math.abs(anteil(z) - anteil(b)), nah = (x, y) => Math.abs(anteil(x) - anteil(y)) <= 0.04 * weg + 1e-6;
    frei = !neu && s.periode ? { periode: s.periode, weite: s.weite } : null;
    if (!(an && neu && neu.form === form && neu.weite === weite && nah(neu.b, b) && nah(neu.z, z))) {
      if (neu) {
        ({ form, weite, b, z } = neu);
        // Die Ruhe ist der gespeicherte Wert, nicht ihr gerundetes Bild in der Fahrt; sonst wanderte sie mit jedem Zug.
        if (Math.abs(anteil(b) - anteil(s.ruhe)) <= 0.04 * Math.abs(anteil(z) - anteil(b))) b = s.ruhe;
      } else { b = s.ruhe; z = vorschlag(); if (!frei) weite = laengePasst(form, zuletzt.weite, griff.laenge(), { param: p, b, z }) ?? weite; }
    }
    an = !!neu;
    woanders = s.woanders;
    if (s.fehler) sage(s.fehler); else if (s.stueck) sage('Hier fährt gerade das ganze Stück', true); else if (woanders || satz.textContent === ERST_DANN) sage('');
    zeige();
    geaendert();
  }

  function zeige() {
    for (const [id, k] of formKnoepfe) k.setAttribute('aria-pressed', String(an && id === form));
    const laenge = griff.laenge();
    for (const [l, k] of laengenKnoepfe) {
      const warum = laengeSperre(form, l.ticks, laenge, { param: p, b, z });
      k.setAttribute('aria-pressed', String((an || !frei) && l.ticks === weite));
      k.setAttribute('aria-disabled', String(!!warum));
      k.title = warum || l.name;
    }
    aus.disabled = !an && !frei;
    const ziele = (an ? griff.andere(jetzt()) : []).filter((m) => !m.sperre), passt = ziele.length, gemalt = ziele.filter((m) => m.fahrt).map((m) => m.nr);
    alle.disabled = !passt;
    alle.title = passt ? `Dieselbe Bewegung in ${passt === 1 ? 'einem weiteren Muster' : `${passt} weiteren Mustern`}, ein Schritt` : an ? 'Es gibt kein anderes Muster, in das sie passt' : 'Zuerst eine Form wählen';
    ersetzt.textContent = gemalt.length ? `Ersetzt deine Fahrt in ${inMustern(gemalt)}` : '';
    ersetzt.hidden = !gemalt.length;
    glas.title = an || frei ? '' : 'Ziehen: wie weit. Dabei am Rad drehen: wie schnell. Ohne Menü: rechts am Regler ziehen';
    zeigeZiel();
  }
  /** Was sich unter der Hand ändert: das Bild und sein Wort. Welche Längen passen, rechnet erst das Loslassen. */
  function zeigeZiel() {
    glas.setAttribute('aria-valuenow', String(Math.round(100 * anteil(z))));
    glas.setAttribute('aria-valuetext', an ? `${FORMEN.find((f) => f.id === form).name}, bis ${wertText(p, z)}, ${LAENGEN.find((l) => l.ticks === weite)?.name ?? ''}` : `steht, ${wertText(p, b)}`);
    male();
  }

  // ── Bild ──────────────────────────────────────────────────────────────────────────────────────────────
  /** `ab`: die Stelle im Muster, an der das Glas beginnt; im Lauf rückt es mit dem Takt weiter. */
  let mass = { b: 0, h: 0, d: 1 }, uhr = 0, ab = 0;
  const y = (a) => RAND + (1 - a) * (mass.h - 2 * RAND), x = (t) => mass.b * t / fenster();
  /** So viel Zeit steht im Glas: ein Takt, bei längeren Umläufen der ganze Umlauf, nie mehr als das Muster. */
  const fenster = () => Math.max(frei?.weite ?? weite, Math.min(TAKT, griff.laenge() || TAKT));
  const stufig = !!stufenVon(p), raum = fahrtRaum(p);
  const wertAn = (t) => (frei ? wertBei(frei.periode, rest(t, frei.weite), raum, stufig) : bewegungWert(p, jetzt(), t)), auf = (w) => anteil(stufig ? anteilZuWert(p, anteil(w)) : w);

  function male() {
    const g = bild.getContext('2d'), { b: breit, h, d } = mass;
    if (!g || !breit) return;
    g.setTransform(d, 0, 0, d, 0, 0);
    g.clearRect(0, 0, breit, h);
    const auf1 = (v) => (Math.round(v * d - 0.5) + 0.5) / d, haar = (x0, y0, x1, y1, farbe) => { g.strokeStyle = farbe; g.lineWidth = 1 / d; g.beginPath(); g.moveTo(x0, y0); g.lineTo(x1, y1); g.stroke(); };
    // Schläge, bei mehreren Takten die Takte.
    const t = fenster(), schritt = t > TAKT ? TAKT : TAKT / 4;
    for (let k = schritt; k < t; k += schritt) haar(auf1(x(k)), 0, auf1(x(k)), h, 'rgba(222,216,200,0.13)');
    if (t <= 2 * TAKT) {
      g.fillStyle = 'rgba(222,216,200,0.5)';
      for (const n of griff.anschlaege()) if (n >= ab && n < ab + t) g.fillRect(Math.round(x(n - ab) * d) / d, h - 5, Math.max(1, Math.round(1.5 * d)) / d, 4);
    }
    const klingt = an || frei, hell = zug ? farben.hell : farben.licht, ruhe = y(anteil(b)), linie = new Path2D(), n = Math.ceil(breit * 2);
    // Unter dem Zeiger und in der Hand steht sie heller: Dort lässt sie sich fassen.
    if (!frei) haar(0, auf1(ruhe), breit, auf1(ruhe), nah === 'ruhe' || zug?.art === 'ruhe' ? rgba(farben.hell, 1) : 'rgba(222,216,200,0.42)');
    for (let i = 0; i <= n; i++) linie[i ? 'lineTo' : 'moveTo'](breit * i / n, y(auf(wertAn(Math.min(t * i / n, t - 1e-3)))));
    if (klingt) {
      const koerper = new Path2D(linie), boden = frei ? h : ruhe;
      koerper.lineTo(breit, boden); koerper.lineTo(0, boden); koerper.closePath();
      g.fillStyle = rgba(farben.licht, 0.26); g.fill(koerper);
    }
    g.strokeStyle = rgba(hell, klingt ? 1 : 0.55); g.lineWidth = zug ? 2 : 1.5; g.lineJoin = 'round'; g.stroke(linie);
    if (frei) return;
    // Der Griff: das Ziel mit seinem Wert daneben, auf der Seite, auf der Platz ist.
    const gx = klemme(x(zielStelle(form, weite)), 6, breit - 6), gy = y(auf(z)), links = gx > breit - 70, wort = wertText(p, z);
    g.beginPath(); g.arc(gx, gy, nah === 'ziel' ? 5.5 : 4.5, 0, 2 * Math.PI);
    g.fillStyle = rgba(farben.glas, 1); g.fill();
    g.strokeStyle = rgba(hell, 1); g.lineWidth = 1.75; g.stroke();
    legeWort(g, SCHRIFT, wort, gx + (links ? -9 : 9), klemme(gy + 4, 11, h - 4), rgba(zug ? farben.hell : [236, 231, 218], 1), links ? 'right' : 'left', 'alphabetic', { farbe: rgba(farben.glas, 0.85), breit: 2 });
  }
  /** Der Punkt auf der Kurve, je Bild; im Stand wird nur nachgesehen, ob es losgeht. */
  function laufe() {
    if (zu) return;
    const bewegt = an || frei, t = bewegt || woanders ? griff.stelle() : null;
    // Das Muster ist dran: Ab jetzt hört man es.
    if (t !== null && woanders) { woanders = false; if (satz.textContent === ERST_DANN) sage(''); }
    if (t === null || !bewegt) { if (!punkt.hidden) punkt.hidden = true; uhr = setTimeout(laufe, 200); return; }
    const hier = rest(t, fenster());
    if (t - hier !== ab) { ab = t - hier; male(); }
    setzePunkt(Math.round(x(hier) * 10) / 10, Math.round(y(auf(wertAn(hier))) * 10) / 10);
    if (punkt.hidden) punkt.hidden = false;
    uhr = 0; requestAnimationFrame(laufe);
  }
  /** Der feine Bogen außen am Knopf wächst mit der Hand; steht die Fahrt im Projekt, zeichnet ihn der Knopf selbst. */
  let bogenVor = null;
  function bogen(zeigen) {
    if (!dreh) return;
    if (!zeigen) {
      if (!bogenVor) return;
      const [da, von, bis] = bogenVor; bogenVor = null;
      if (da) { dreh.dataset.wander = da; dreh.style.setProperty('--wander-von', von); dreh.style.setProperty('--wander-bis', bis); } else delete dreh.dataset.wander;
      return;
    }
    bogenVor ??= [dreh.dataset.wander, dreh.style.getPropertyValue('--wander-von'), dreh.style.getPropertyValue('--wander-bis')];
    if (!dreh.querySelector('.gi-wander')) { const s = el('span', 'gi-wander'); s.setAttribute('aria-hidden', 'true'); dreh.append(s); }
    // Die Feder schwingt über die Ruhe hinaus.
    const tief = Array.from({ length: 65 }, (_, i) => anteil(bewegungWert(p, jetzt(), weite * i / 64)));
    const von = Math.min(...tief), bis = Math.max(von + 0.02, ...tief);
    dreh.style.setProperty('--wander-von', von.toFixed(3)); dreh.style.setProperty('--wander-bis', bis.toFixed(3));
    dreh.dataset.wander = 'ja';
  }

  // ── Griffe ────────────────────────────────────────────────────────────────────────────────────────────
  /** Lässt ihn so schwingen, wie es hier steht, und schreibt nach `ms`. */
  function gilt(ms) {
    an = true; frei = null;
    Object.assign(zuletzt, { form, weite });
    griff.setze(jetzt());
    bogen(true); bogenVor = null;
    alleWort.textContent = 'In alle Muster';
    zeige();
    griff.fertig(ms);
  }
  function waehleForm(id) {
    if (an && id === form) { void beende(); return; }
    form = id;
    if (!an) { if (frei) { b = griff.stand().ruhe; z = vorschlag(); } if (Math.abs(anteil(z) - anteil(b)) < WEG_AB) z = vorschlag(); }
    const passt = laengePasst(form, frei?.weite ?? weite, griff.laenge(), { param: p, b, z });
    if (passt === null) { sage('In dieses Muster passt keine Länge'); return; }
    weite = passt;
    sage('');
    gilt(RUHE_KLICK);
    glas.focus({ preventScroll: true });
  }
  function waehleLaenge(ticks) {
    const warum = laengeSperre(form, ticks, griff.laenge(), { param: p, b, z });
    if (warum) { sage(warum); return; }
    sage('');
    weite = ticks;
    if (an) gilt(RUHE_KLICK); else { zuletzt.weite = ticks; zeige(); }
    glas.focus({ preventScroll: true });
  }
  /** Eine Länge weiter, an denen vorbei, die nicht passen. Im Zug klingt sie gleich, geschrieben wird mit dem Loslassen. */
  function laengeWeiter(r) {
    const da = LAENGEN.filter((l) => !laengeSperre(form, l.ticks, griff.laenge(), { param: p, b, z })), i = da.findIndex((l) => l.ticks === weite), neu = da[klemme(i + r, 0, da.length - 1)];
    if (!neu || neu.ticks === weite) return;
    weite = neu.ticks;
    if (zug) { zug.gedreht = true; if (an) { zug.bewegt = true; griff.setze(jetzt()); bogen(true); } zeige(); } else if (an) gilt(RUHE_TASTE); else { zuletzt.weite = weite; zeige(); }
  }
  const radweg = erstelleRadweg();
  /** Das Rad mitten im Zug, über dem Feld auch mit Strg: aufwärts schwingt er schneller. Gehörte es der Bewegung? */
  function rad(e) {
    if (!stelltMitRad(e) || !(zug || wurzel.contains(e.target))) return false;
    e.preventDefault(); e.stopPropagation();
    const n = radweg(e);
    if (n) laengeWeiter(-Math.sign(n));
    return true;
  }
  async function beende() {
    an = false; frei = null; z = vorschlag();
    zeige();
    try { await griff.aus(); } catch (fehler) { sage(String(fehler?.message ?? fehler)); }
    lies();
  }
  async function inAlle() {
    if (alle.disabled) return;
    alle.disabled = true;
    try {
      const nicht = (await griff.inAlle()).filter((m) => m.sperre);
      alleWort.textContent = nicht.length ? 'Steht, wo sie passt' : 'Steht in allen Mustern';
      sage(nicht.length ? `Nicht in Muster ${nicht.map((m) => m.nr).join(', ')}: ${nicht[0].sperre}` : '', true);
    } catch (fehler) { sage(`Nicht geschrieben: ${fehler?.message ?? fehler}`); }
  }

  /** Die Hand fasst zu, im Glas oder am Regler selbst; `art`: das Ziel oder die Ruhe mit der ganzen Bewegung. */
  function greife(art = 'ziel') {
    if (zug) return;
    zug = { an, art, davor: { form, weite, b, z }, a: an && art === 'ziel' ? anteil(z) : anteil(b), frei };
    if (!an) { if (frei) { b = griff.stand().ruhe; zug.a = anteil(b); } weite = laengePasst(form, frei?.weite ?? weite, griff.laenge(), { param: p, b, z: wertAus(zug.a > 0.5 ? 0 : 1) }) ?? weite; }
    sage(''); alleWort.textContent = 'In alle Muster';
    wurzel.dataset.zieht = 'true';
  }
  function stelle(a) {
    if (!zug) return;
    zug.a = klemme(a, 0, 1);
    zug.bewegt = true;
    if (zug.art === 'ruhe') {
      const von = anteil(zug.davor.b), bis = anteil(zug.davor.z), um = klemme(zug.a - von, -Math.min(von, bis), 1 - Math.max(von, bis));
      b = wertAus(von + um); z = wertAus(bis + um);
    } else z = wertAus(zug.a);
    an = Math.abs(anteil(z) - anteil(b)) >= WEG_AB; frei = null;
    // Auf der Ruhe hält ihn die Hand still; ein Stück weiter schwingt er wieder.
    griff.setze({ ...jetzt(), z: an ? z : b });
    bogen(an);
    for (const [id, k] of formKnoepfe) k.setAttribute('aria-pressed', String(an && id === form));
    zeigeZiel();
  }
  function lasse(gerutscht = false) {
    if (!zug) return true;
    if (gerutscht && !zug.gedreht) { verwirf(); return false; }
    const vorher = zug;
    zug = null; delete wurzel.dataset.zieht;
    if (an && vorher.bewegt) { gilt(0); return true; }
    bogen(false);
    // Bis auf die Ruhe zurückgezogen heißt aus; wer gar nichts bewegt hat, hat nichts beendet.
    if (vorher.bewegt && (vorher.an || vorher.frei)) void beende(); else { if (vorher.bewegt) griff.verwirf(); lies(); }
    return true;
  }
  function verwirf() {
    if (!zug) return false;
    const vorher = zug;
    zug = null; delete wurzel.dataset.zieht;
    griff.verwirf(); bogen(false);
    ({ form, weite, b, z } = vorher.davor); an = false;
    lies();
    if (vorher.an && !an) { ({ form, weite, b, z } = vorher.davor); gilt(0); }
    return true;
  }

  let zeiger = null;
  glas.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || zug) return;
    e.preventDefault();
    glas.focus({ preventScroll: true });
    const { bei, h, art } = unter(e);
    greife(art === 'ruhe' ? 'ruhe' : 'ziel');
    // Am Griff oder an der Ruhe gefasst springt nichts; sonst kommt das Ziel unter den Zeiger.
    const a = art === 'ruhe' ? anteil(b) : art === 'ziel' ? anteil(z) : bei(e);
    zeiger = { id: e.pointerId, bei, um: a - bei(e), fein: e.shiftKey, y: e.clientY, a, h };
    glas.setPointerCapture?.(e.pointerId);
    if (!art) stelle(a);
  });
  /** Was der Zeiger im Glas träfe, und die Umrechnung von Bildpunkten in den Weg des Reglers. */
  function unter(e) {
    const r = glas.getBoundingClientRect(), h = r.height - 2 * RAND, bei = (ev) => 1 - (ev.clientY - r.top - RAND) / h, fern = (w) => Math.abs(anteil(w) - bei(e)) * h;
    return { bei, h, art: !an ? '' : fern(z) < GRIFF_PX && fern(z) <= fern(b) ? 'ziel' : fern(b) < LINIE_PX ? 'ruhe' : fern(z) < GRIFF_PX ? 'ziel' : '' };
  }
  const zeigeNah = (neu) => { if (neu !== nah) { nah = neu; male(); } };
  glas.addEventListener('pointerleave', () => zeigeNah(''));
  glas.addEventListener('pointermove', (e) => {
    if (!zeiger && !zug) zeigeNah(unter(e).art);
    if (!zeiger || e.pointerId !== zeiger.id) return;
    if (e.shiftKey !== zeiger.fein) Object.assign(zeiger, { fein: e.shiftKey, y: e.clientY, a: zug?.a ?? zeiger.a, um: (zug?.a ?? zeiger.a) - zeiger.bei(e) });
    stelle(zeiger.fein ? zeiger.a + (zeiger.y - e.clientY) / zeiger.h * FEIN : zeiger.bei(e) + zeiger.um);
  });
  for (const art of ['pointerup', 'pointercancel', 'lostpointercapture']) glas.addEventListener(art, (e) => {
    if (!zeiger || e.pointerId !== zeiger.id) return;
    zeiger = null;
    if (art === 'pointercancel') verwirf(); else lasse();
  });

  glas.addEventListener('keydown', (e) => {
    if (e.ctrlKey || e.metaKey || zug) return;
    const hoch = { ArrowUp: 1, ArrowDown: -1 }[e.key], quer = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
    if (hoch) {
      e.preventDefault(); e.stopPropagation();
      if (frei) return;
      const n = stufenVon(p)?.length ?? 0, um = hoch * (n > 1 ? 1 / (n - 1) : e.shiftKey ? 0.005 : 0.02);
      if (an && e.altKey) {
        // Mit Alt geht die ganze Bewegung, bis eines ihrer Enden anstößt.
        const enden = [b, z].map((w) => anteil(w) + um);
        if (enden.some((a) => a < -1e-9 || a > 1 + 1e-9)) return;
        [b, z] = enden.map(wertAus); gilt(RUHE_TASTE);
        return;
      }
      z = wertAus(anteil(an ? z : b) + um);
      if (Math.abs(anteil(z) - anteil(b)) < WEG_AB / 2) void beende(); else gilt(RUHE_TASTE);
    } else if (quer) {
      e.preventDefault(); e.stopPropagation();
      laengeWeiter(quer);
    } else if (e.key === 'Enter') { e.preventDefault(); griff.fertig(0); }
    else if (e.key === 'Delete' && !aus.disabled) { e.preventDefault(); void beende(); }
  });

  const abmelden = griff.abonniere(() => lies());
  lies();
  return {
    greife, lasse, verwirf, rad,
    /** Die Karte steht im Fenster: Jetzt hat das Glas ein Maß. */
    zeigen() {
      mass = { b: glas.clientWidth, h: glas.clientHeight, d: Math.min(3, globalThis.devicePixelRatio || 1) };
      bild.width = Math.round(mass.b * mass.d); bild.height = Math.round(mass.h * mass.d);
      setzePunkt = schieber(punkt, { hoch: true });
      male();
      laufe();
    },
    ziehe(px, fein) { if (zug) stelle(zug.a + px / WEG_PX * (fein ? FEIN : 1)); },
    zieht: () => zug !== null,
    glas,
    /** Das Menü schließt: Was noch nicht geschrieben ist, geht jetzt hinaus. */
    weg() {
      if (zu) return;
      if (zug) lasse();
      zu = true;
      clearTimeout(uhr);
      griff.fertig(0);
      abmelden();
    },
  };
}
