// Die Filterfahrt über das ganze Stück: eine Zeile im Ablauf, zwischen Lineal und Bahnen, auf deren Zeitachse.
//
// Ziehen legt eine gerade Linie vom Druck bis zur Hand, auf ganze Takte und über jede Naht hinweg.
import { clubKennung, clubWert } from './clubfilter-fahrt.js';
import { fahrtKlang } from './fahrt-klang.js';
import { fahrtBahn, fahrtWertBei, streckenWert } from './geraet-fahrtwert.js';
import { abgriffVonSpur, liveSetzen, liveWert } from './geraet-regler.js';
import { masse, stift } from './geraet-zeilen.js';
import { stueckMalt } from './kettenfahrt.js';
import { schieber, zahlBild } from './leichte-anzeige.js';
import { legeWort, zahlBreite } from './leinwand-wort.js';
import { FEIN } from './rad-regel.js';
import { FILTER, bewegungSetzen, erstelleFolger, erstelleSpur, formWechseln, istFahrt, mitLinie, punktDazu, punktWeg, punktZiehen, strichSetzen, zugBei, zugSchreiben, zugWert, zuegeLesen } from './seq-ablauf-fahrt-modell.js';
import { TAKT } from './seq-ablauf-modell.js';
import { KURVEN_NAMEN, griffe, naechsteKurve } from './seq-fahrt-modell.js';
import { reglerBefehl } from './seq-mixer-modell.js';
import { clubfilterHz } from './spureffekt-rechnen.js';
import { griffText } from './spureffekte.js';
import { symbol } from './symbole.js';

const SCHRIFT = '500 11px Bahnschrift, "Segoe UI", sans-serif';
const SAUM = Object.freeze({ farbe: 'rgba(12, 12, 11, 0.78)', breit: 1.75 });
/** Luft über und unter der Linie: Auch ein Punkt ganz oben steht ganz da. */
const RAND = 8;
/** Ab so viel Weg ist ein Druck ein Zug; so nah trifft man einen Punkt und einen Knoten; so lang ist eine Strecke mit Knoten (px). */
const ZUG_AB = 4, PUNKT_NAH = 11, KNOTEN_NAH = 9, KNOTEN_AB = 44;
/** So nah an der Linie schließt ein Zug an sie an, so nah an der Mitte ist das Filter aus (px). */
const ANSCHLUSS = 6, MITTE_NAH = 4;
/** So nah fasst man die Perle, und erst ab so viel Weg oder Zeit kann es eine Fahrt sein: Ein bloßer Klick auf sie ändert nichts. */
const PERLE_NAH = 16, FAHRT_AB = 2, HALTEN_AB_MS = 250;
/** Die Mitte ist für die Perle eine Raste: So weit fährt die Hand nach beiden Seiten, ohne dass sich das Filter rührt (px). Und so
 * nah an ihrem Weg liegt die geschriebene Linie: Näher trifft ihn auch die Hand nicht, es würden nur doppelt so viele Punkte. */
const RASTE = 3, TREUE = 0.8;
/** So lange wartet der Griff nach dem Schreiben höchstens darauf, dass die Engine die neue Fahrt spielt, und so lange hält er dann noch. */
const UEBERGABE_MS = 4000, NACHLAUF_MS = 60;

const klemme = (v, von, bis) => Math.min(bis, Math.max(von, v));
const baue = (tag, klasse) => Object.assign(document.createElement(tag), { className: klasse });

/**
 * @param {object} o
 * @param {object} o.studio das Objekt aus `seq-dock.js`
 * @param {HTMLElement} o.strich der Kopf des Ablaufs; die Perle sitzt auf ihm
 * @param {(glieder: object[], gezogen?: boolean) => Promise<void>} o.schreibe schreibt die Glieder als eine Tat; `gezogen`: von Hand
 * @param {(satz: string) => void} o.sage was unter der Hand liegt, in der Zeile über dem Stück
 * @param {() => void} [o.lies] holt nach, was von außen kam, während die Hand griff
 */
export function ruesteStueckfahrt({ studio, strich, schreibe, sage, lies = () => {} }) {
  const kopf = baue('div', 'ablauf-fahrtkopf'), feld = baue('div', 'ablauf-fahrt');
  kopf.title = 'Filterfahrt über das Stück: ziehen legt eine Linie, ein Klick setzt einen Punkt, Rechtsklick nimmt ihn weg. Im Lauf die Perle fassen und mitfahren. Über der Mitte Hochpass, darunter Tiefpass';
  const raus = baue('button', 'ablauf-taste'), wert = baue('output', 'ablauf-fahrtwert zahlbild'), zeigeZahl = zahlBild(wert);
  raus.type = 'button'; raus.title = 'Filterfahrt aus dem Stück nehmen'; raus.setAttribute('aria-label', raus.title);
  raus.append(symbol('x', 13));
  kopf.append(symbol('clubfilter', 15), Object.assign(baue('span', ''), { textContent: 'Filterfahrt' }), raus, symbol('hochpass', 13), wert, symbol('tiefpass', 13));
  const klangbild = baue('canvas', 'ablauf-fahrtklang'), bild = baue('canvas', ''), perle = baue('i', 'ablauf-perle'), perleLage = schieber(perle, { hoch: true });
  feld.append(klangbild, bild); feld.tabIndex = 0;
  feld.setAttribute('role', 'application');
  feld.setAttribute('aria-label', 'Filterfahrt über das Stück: Pfeile links und rechts wählen einen Punkt, auf und ab ändern ihn, Eingabe setzt einen, Entfernen nimmt ihn weg');
  strich.append(perle);

  // ── Stand ──
  let stand = { projekt: null, adresse: 'global', glieder: [], lage: [], takte: 0, spielt: false, fest: true };
  /** Anfang jedes Teils in Ticks, am Schluss das Ende des Stücks; die Linien darin; die Fahrten der Muster für Teile ohne Linie. */
  let raender = [0], zuege = [], musterFahrten = new Map();
  /** Was die Hand gerade zieht: `{ glieder, zuege, nr, von, bis, hand }`, bis das Projekt es trägt; `nr` ist die Linie unter ihr,
   *  `hand` der Wert. */
  let neu = null, griff = null, wahl = null, ueber = null, schatten = null, neuSeit = -1e9;
  /** Wo der Zeiger im Feld ruht, und ob die Perle gerade in seiner Reichweite ist: Sie läuft ihm auch ohne ihn davon. */
  let zeiger = null, nah = false;
  let sicht = false, farben = null, farbStand = 0;
  /** Der Kopf: Teil und Stelle im Stück, Stelle im klingenden Muster; `null`, wenn das Stück nicht spielt. `allein`: Statt seiner
   *  läuft ein einzelnes Muster. */
  let lauf = null, allein = false, zahlZeit = 0;

  const mass = masse(bild, () => male());
  const ende = () => raender.at(-1), musik = () => clubKennung(stand.projekt, stand.adresse);
  const grund = () => clubWert(stand.projekt, musik(), FILTER) ?? 0;
  const X = (t) => klemme(t / ende() * mass.b, 3.5, mass.b - 3.5), Y = (w) => RAND + (1 - w) / 2 * (mass.h - 2 * RAND);
  /** Der Wert auf der Höhe `y`, und die Frequenz, die das Filter dort abschneidet: unter der Mitte von oben, darüber von unten. */
  const wertBei = (y) => 1 - 2 * (y - RAND) / (mass.h - 2 * RAND);
  const hzBei = (y) => { const { hz } = clubfilterHz(wertBei(y)); return hz >= 20 && hz <= 20_000 ? hz : null; };
  const gliedBei = (t) => klemme(raender.findLastIndex((ab) => ab <= t), 0, stand.glieder.length - 1);
  const linien = () => neu?.zuege ?? zuege;
  function musterFahrt(id) {
    if (!musterFahrten.has(id)) musterFahrten.set(id, fahrtBahn(stand.projekt, musik(), FILTER, id));
    return musterFahrten.get(id);
  }

  function zeige(was) {
    stand = was;
    raender = was.glieder.reduce((r, g) => (r.push(r.at(-1) + g.takte * g.mal * TAKT), r), [0]);
    zuege = zuegeLesen(was.glieder, raender);
    musterFahrten = new Map(); neu = ueber = null;
    if (was.fest) schatten = null;
    if (!zuege.some((z) => z.punkte.some((q) => q.t === wahl))) wahl = null;
    raus.disabled = was.fest || !zuege.length;
    male();
  }

  // ── Bild ──
  function male() {
    const s = sicht && stand.takte ? stift(bild) : null;
    if (!s) return;
    const { g, b, h } = s, je = b / stand.takte, an = stand.spielt;
    if (!farben) {
      const stil = getComputedStyle(document.documentElement), f = (n, sonst) => stil.getPropertyValue(n).trim() || sonst;
      farben = { linie: f('--familie-effekt-display', '#6aa6ff'), jetzt: f('--display-live', '#e6a23c'), leise: '#8b887f', wort: '#d8d2c3' };
    }
    const f = farben;
    klang.stelle({ name: `${stand.adresse}|${stand.glieder.map((x) => `${x.muster}×${x.mal}`)}`, breite: b, hoch: h, dpr: devicePixelRatio || 1, tick: 0, px: b / ende(),
      hz: hzBei, rgb: [216, 210, 195] });
    // Dieselben Takte und Nähte wie in den Bahnen darunter; auf der Mittellinie ist das Filter aus.
    g.fillStyle = 'rgba(222, 216, 200, 0.055)';
    const schritt = 8 * je >= 26 ? (je >= 26 ? 1 : 8) : 16;
    stand.glieder.forEach((x, i) => { for (let t = schritt; t < x.takte * x.mal; t += schritt) g.fillRect(Math.round(stand.lage[i][0] * b + t * je), 0, 1, h); });
    g.fillStyle = 'rgba(222, 216, 200, 0.16)'; g.fillRect(0, Math.round(Y(0)), b, 1);
    g.fillStyle = 'rgba(222, 216, 200, 0.34)';
    for (const [x] of stand.lage) if (x) g.fillRect(Math.round(x * b), 0, 1, h);
    maleRuhe(g, b);
    if (griff?.spur) { maleSpur(g, b, h, an, f); return; }
    linien().forEach((z, nr) => maleLinie(g, z, nr, an, f));
    malePunkte(g, b, an, f);
  }
  /** Was die Hand an der Perle fährt, in Bernstein, und am Kopf der Wert, den sie gerade hält. Die Linie, die sie überfährt, ruht dort
   *  schon; die Runde davor tritt zurück. */
  function maleSpur(g, b, h, an, f) {
    const px = b / ende(), runden = griff.spur.runden, hier = runden.at(-1), strecken = [];
    for (const [von, bis] of runden.map((r) => [r[0].t, r.at(-1).t]).sort((x, y) => x[0] - y[0])) { const s = strecken.at(-1); if (s && von <= s[1]) s[1] = Math.max(s[1], bis); else strecken.push([von, bis]); }
    for (const drin of [false, true]) {
      g.save(); g.beginPath(); if (!drin) g.rect(0, 0, b, h);
      for (const [von, bis] of strecken) g.rect(von * px, 0, (bis - von) * px, h);
      g.clip('evenodd'); linien().forEach((z, nr) => maleLinie(g, z, nr, an && !drin, f)); g.restore();
    }
    g.strokeStyle = g.fillStyle = f.jetzt; g.lineJoin = 'round';
    for (const r of runden) {
      const p = new Path2D(); let alt = r[0].t * px;
      p.moveTo(alt, Y(r[0].w));
      // Feiner als ein halber Bildpunkt sieht niemand; bei einem langen Stück lägen sonst hundert Punkte auf einem.
      r.forEach((q, i) => { const x = q.t * px; if (x - alt >= 0.5 || i === r.length - 1) { p.lineTo(x, Y(q.w)); alt = x; } });
      g.globalAlpha = r === hier ? 1 : 0.4; g.lineWidth = 2; g.stroke(p);
      p.lineTo(alt, Y(0)); p.lineTo(r[0].t * px, Y(0)); p.closePath();
      g.globalAlpha = r === hier ? 0.2 : 0.08; g.fill(p);
    }
    g.globalAlpha = 1;
    if (!lauf) return;
    const satz = griffText(griff.wert), weit = zahlBreite(SCHRIFT, satz), x = X(lauf.t), links = x + 14 + weit > b - 3 ? x - 14 - weit : x + 14;
    legeWort(g, SCHRIFT, satz, links, klemme(Y(griff.wert) + 4, 12, mass.h - 4), f.jetzt, 'left', 'alphabetic', SAUM);
  }
  /** Teile ohne Linie: was ihr Muster fährt, sonst der Wert des Reglers, wenn er nicht in der Mitte steht. */
  function maleRuhe(g, b) {
    const px = b / ende(), fest = grund();
    g.save();
    g.strokeStyle = farben.leise; g.globalAlpha = 0.6; g.lineWidth = 1; g.setLineDash([3, 3]);
    stand.glieder.forEach((x, i) => {
      if (zugBei(linien(), i)) return;
      const bahn = musterFahrt(x.muster), von = raender[i] * px, bis = raender[i + 1] * px;
      if (!bahn && !fest) return;
      g.beginPath(); g.moveTo(von, Y(bahn ? fahrtWertBei(bahn, null, 0) : fest));
      if (!bahn) g.lineTo(bis, Y(fest));
      else for (let q = von + 2; q < bis; q += 2) g.lineTo(q, Y(fahrtWertBei(bahn, null, (q - von) / px % (x.takte * TAKT))));
      g.stroke();
    });
    g.restore();
  }
  function maleLinie(g, z, nr, an, f) {
    const px = mass.b / ende(), links = z.ab * px, rechts = z.ende * px, p = new Path2D(), erster = z.punkte[0].w;
    p.moveTo(links, Y(erster));
    z.punkte.forEach((q, i) => {
      const n = z.punkte[i + 1], x = q.t * px;
      p.lineTo(x, Y(q.w));
      if (!n) p.lineTo(rechts, Y(q.w));
      else if (q.kurve === 'gehalten') p.lineTo(n.t * px, Y(q.w));
      else if (q.kurve !== 'linear') for (let k = x + 2; k < n.t * px; k += 2) p.lineTo(k, Y(streckenWert(q.kurve, q.w, n.w, (k / px - q.t) / (n.t - q.t))));
    });
    const flaeche = new Path2D(p);
    flaeche.lineTo(rechts, Y(0)); flaeche.lineTo(links, Y(0)); flaeche.closePath();
    if (an) { g.globalAlpha = 0.14; g.fillStyle = f.linie; g.fill(flaeche); }
    g.globalAlpha = an ? 1 : 0.6;
    g.strokeStyle = an ? f.linie : f.leise; g.lineWidth = 1.5; g.stroke(p);
    // Der Sprung an einer Naht zwischen zwei Linien gehört zum Bild wie zum Klang.
    const davor = linien()[nr - 1];
    if (davor?.ende === z.ab) { g.globalAlpha *= 0.5; g.beginPath(); g.moveTo(links, Y(davor.punkte.at(-1).w)); g.lineTo(links, Y(erster)); g.stroke(); }
    g.globalAlpha = 1;
    // Unter der Hand steht der Teil in Bernstein, den sie gerade ändert.
    if (griff && neu?.nr === nr) {
      g.save(); g.beginPath(); g.rect(neu.von * px - 1, 0, (neu.bis - neu.von) * px + 2, mass.h); g.clip();
      g.strokeStyle = f.jetzt; g.stroke(p); g.restore();
    }
  }
  function malePunkte(g, b, an, f) {
    const alle = griffeHier(), farbe = an ? f.linie : f.leise, tick = (q) => linien()[q.nr].punkte[q.i].t, gewaehlt = (q) => !griff && wahl !== null && tick(q) === wahl;
    const heiss = (q) => (!griff ? ueber?.nr === q.nr && ueber.i === q.i : neu ? neu.nr === q.nr && (tick(q) === neu.von || tick(q) === neu.bis) : griff.nr === q.nr && tick(q) === wahl);
    const punkt = (x, y, r, wie) => { g.beginPath(); g.arc(x, y, r + 1.5, 0, 2 * Math.PI); g.fillStyle = SAUM.farbe; g.fill(); g.beginPath(); g.arc(x, y, r, 0, 2 * Math.PI); g.fillStyle = wie; g.fill(); };
    if (!griff) for (const k of knoten()) { const hier = ueber?.nr === k.nr && ueber.mitte === k.mitte; punkt(k.x, k.y, hier ? 3.5 : 1.75, hier ? f.jetzt : farbe); }
    for (const q of alle) punkt(q.x, q.y, heiss(q) || gewaehlt(q) ? 4 : q.raum < 14 ? 2 : 3, heiss(q) ? f.jetzt : gewaehlt(q) ? f.wort : farbe);
    // Werte stehen, wo Platz ist: zuerst unter der Hand, dann die Wahl, dann von links nach rechts.
    const belegt = [];
    const lege = (x, y, w, wie, seite = 0, tief = false) => {
      const satz = griffText(w), weit = zahlBreite(SCHRIFT, satz), links = klemme(x + seite * 7 - weit * (1 - seite) / 2, 3, b - weit - 3);
      if (belegt.some(([a, e]) => links < e && links + weit > a)) return;
      belegt.push([links - 8, links + weit + 8]);
      legeWort(g, SCHRIFT, satz, links, y - 8 < 11 || (tief && y + 17 < mass.h - 2) ? y + 17 : y - 8, wie, 'left', 'alphabetic', SAUM);
    };
    /** Springt die Linie an einer Naht, steht jeder Wert auf seiner Seite; steigt sie dort aus dem Punkt heraus, steht er darunter. */
    const legeGriff = (q) => {
      const z = linien()[q.nr], t = tick(q), w = z.punkte[q.i].w, vor = z.punkte[q.i - 1], nach = z.punkte[q.i + 1];
      // Eine gefahrene Bewegung hat viele Punkte: Dort sagen nur Anfang, Ende und Umkehr etwas.
      if (q.raum < 26 && vor && nach && Math.sign(w - vor.w) === Math.sign(nach.w - w) && !heiss(q) && !gewaehlt(q)) return;
      const seite = t === z.ende && linien()[q.nr + 1]?.ab === t ? -1 : t === z.ab && linien()[q.nr - 1]?.ende === t ? 1 : 0;
      lege(q.x, q.y, w, heiss(q) ? f.jetzt : f.wort, seite, seite !== 0 && Y(zugWert(z, t + seite * 24 / b * ende())) < q.y - 5);
    };
    if (schatten && !griff) { g.beginPath(); g.arc(X(schatten.t), Y(schatten.w), 3.5, 0, 2 * Math.PI); g.strokeStyle = f.jetzt; g.lineWidth = 1.25; g.stroke(); lege(X(schatten.t), Y(schatten.w), schatten.w, f.jetzt); }
    alle.toSorted((x, y) => heiss(y) - heiss(x) || gewaehlt(y) - gewaehlt(x)).forEach(legeGriff);
  }

  // ── Griffe ──
  /** Alle fassbaren Punkte der Linien: `{ nr, i, mit, x, y, raum }`; `mit` nennt, wer auf demselben Griff liegt. */
  const griffeHier = () => linien().flatMap((z, nr) => griffe(z.punkte, X, Y, { wahl: z.punkte.findIndex((q) => q.t === wahl) }).map((q) => ({ ...q, nr })));
  /** Die Knoten in der Mitte der langen Strecken: `{ nr, mitte, x, y }`. Wo sich nichts bewegt, hat die Form nichts zu sagen. */
  const knoten = () => zuege.flatMap((z, nr) => z.punkte.slice(0, -1).flatMap((q, i) => {
    const n = z.punkte[i + 1], x0 = X(q.t), x1 = X(n.t);
    return x1 - x0 < KNOTEN_AB || q.w === n.w ? [] : [{ nr, mitte: i, x: (x0 + x1) / 2, y: Y(zugWert(z, (q.t + n.t) / 2)) }];
  }));
  function treffer(x, y) {
    let best = null, d = PUNKT_NAH;
    for (const q of griffeHier()) { const a = Math.hypot(x - q.x, y - q.y); if (a < d) { d = a; best = q; } }
    return best ?? knoten().find((k) => Math.hypot(x - k.x, y - k.y) < KNOTEN_NAH) ?? null;
  }
  /** Ganze Takte, bei viel Platz Schläge. */
  const raster = () => (mass.b / stand.takte >= 120 ? TAKT / 4 : TAKT);
  const rasten = (x, frei) => { const r = frei ? 1 : raster(); return klemme(Math.round(x / mass.b * ende() / r) * r, 0, ende()); };
  const mitteRast = (w) => (Math.abs(Y(w) - Y(0)) <= MITTE_NAH ? 0 : Math.round(klemme(w, -1, 1) * 1000) / 1000);
  /** Der Wert unter der Hand; nah an der Linie der ihre, damit ein Zug ohne Kante an sie anschließt. */
  function handWert(t, y) {
    const z = zugBei(zuege, gliedBei(t)), da = z && zugWert(z, t);
    return z && Math.abs(Y(da) - y) <= ANSCHLUSS ? da : mitteRast(wertBei(y));
  }
  const taktText = (t) => { const v = t / TAKT; return `Takt ${Math.floor(v) + 1}${v % 1 ? `.${Math.floor(v % 1 * 4) + 1}` : ''}`; };
  const wertText = (w) => griffText(w, null, true);
  const ort = (e) => { const r = bild.getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top]; };

  /** Was die Hand gerade zieht, von `von` bis `bis` in der Linie des Teils `i`: zu sehen und zu hören, noch nicht geschrieben. */
  function vorweg(glieder, i, von, bis, hand) {
    const gelesen = zuegeLesen(glieder, raender);
    neu = { glieder, zuege: gelesen, nr: gelesen.indexOf(zugBei(gelesen, i)), von, bis, hand };
    hoertHand = true;
    male(); vorhoeren();
  }
  async function behalte(glieder, gezogen) {
    if (glieder.every((g, i) => g === stand.glieder[i])) { neu = null; if (!uebergabe) loslassen(); male(); return; }
    neuSeit = performance.now();
    await schreibe(glieder, gezogen);
    clearTimeout(uebergabe); spieltSeit = null;
    uebergabe = setTimeout(() => { uebergabe = 0; if (!griff) loslassen(); }, UEBERGABE_MS);
  }
  /** Nimmt weg, was auf einem Griff liegt; der letzte Punkt nimmt seine Linie mit. */
  function nimm({ nr, mit }) {
    const z = zuege[nr];
    wahl = z.punkte[Math.min(...mit) - 1]?.t ?? null; ueber = null;
    void behalte(zugSchreiben(stand.glieder, raender, mit.toSorted((a, b) => b - a).reduce(punktWeg, z)));
  }
  raus.addEventListener('click', () => void behalte(stand.glieder.map((g) => mitLinie(g, []))));

  /** `abriss` ist, was gilt, wenn das Fenster ihn verliert. */
  function halte(e, bewegt, fertig, abriss = false) {
    try { feld.setPointerCapture(e.pointerId); } catch { /* Zeiger schon fort */ }
    const c = new AbortController(), wie = { signal: c.signal }, schluss = (gilt) => { c.abort(); delete feld.dataset.zieht; fertig(gilt); };
    for (const [art, tun] of [['pointermove', bewegt], ['pointerup', () => schluss(true)], ['pointercancel', () => schluss(false)], ['lostpointercapture', () => schluss(abriss)]]) {
      feld.addEventListener(art, (m) => { if (m.pointerId === e.pointerId) tun(m); }, wie);
    }
    for (const art of ['blur', 'pagehide']) addEventListener(art, () => schluss(abriss), wie);
    addEventListener('keydown', (k) => { if (k.key === 'Escape') { k.preventDefault(); k.stopPropagation(); wahl = null; schluss(false); } }, { ...wie, capture: true });
  }

  // ── Die Perle ──
  /** Wie weit der Kopf mit seiner Perle von hier ist; ohne Lauf unendlich weit. */
  const perleWeit = (x, y) => (lauf && !stand.fest ? Math.hypot(x - X(lauf.t), y - Y(klingt())) : Infinity);
  /** Fasst ein Druck hier die Perle? Nicht, wenn ein Punkt der Linie (`tr`) klar näher liegt. */
  const anPerle = (x, y, tr) => { const d = perleWeit(x, y); return d < PERLE_NAH && !(tr && Math.hypot(x - tr.x, y - tr.y) < d - 4); };
  /** Ein Weg von `w` aus, mit der Mitte als Raste dazwischen: Davor und dahinter geht es stetig weiter. */
  const fahreAb = (w, weg, raste) => {
    const a = klemme(w + Math.sign(w) * raste + weg, -1 - raste, 1 + raste);
    return Math.abs(a) <= raste ? 0 : Math.round((a - Math.sign(a) * raste) * 1000) / 1000;
  };
  /** Ab dem Druck gilt die Hand: Die Perle bleibt, wo sie ist, bis sie sie bewegt. Mit Umschalt fährt sie fein, ohne Sprung beim Wechsel. */
  function fasse(e, y) {
    const w = klingt(), folger = erstelleFolger(w), seit = performance.now();
    griff = { spur: erstelleSpur(), folger, wert: w, bild: seit };
    let y0 = y, w0 = w, fein = e.shiftKey, hier = y, weg = 0;
    const jePunkt = () => 2 / (mass.h - 2 * RAND) * (fein ? FEIN : 1);
    let feinster = jePunkt();
    feld.dataset.zieht = 'perle'; perle.dataset.greift = 'ja'; ueber = schatten = wahl = null;
    griff.spur.nimm(lauf.t, w);
    sage(`Filter von Hand ab ${taktText(lauf.t)} · Loslassen behält, Umschalt fein, Esc verwirft`);
    vorhoeren(); male();
    halte(e, (m) => {
      const my = ort(m)[1];
      if (m.shiftKey !== fein) { w0 = folger.ziel(); y0 = my; fein = m.shiftKey; }
      const je = jePunkt();
      weg = Math.max(weg, Math.abs(my - y)); feinster = Math.min(feinster, je);
      folger.hand(fahreAb(w0, (y0 - my) * je, RASTE * je), hier - my, performance.now()); hier = my;
    }, (gilt) => {
      const { spur } = griff;
      if (lauf) spur.nimm(lauf.t, Math.round(folger.los() * 1000) / 1000);
      griff = null; delete perle.dataset.greift; lies();
      let { glieder } = stand;
      const wie = { grund: grund(), muster: (g) => musterFahrt(g.muster) };
      if (gilt && (weg >= FAHRT_AB || performance.now() - seit >= HALTEN_AB_MS) && istFahrt(glieder, raender, spur.runden, { ...wie, um: feinster / 2 })) {
        glieder = bewegungSetzen(glieder, raender, spur.runden, { ...wie, genau: Math.max(0.003, feinster * TREUE) });
        neu = { glieder, zuege: zuegeLesen(glieder, raender) };
        hoertHand = true;
      }
      sage(''); void behalte(glieder, true);
    }, true); // Nimmt ein anderes Fenster den Fokus, ist die gespielte Fahrt nicht verloren: Strg+Z nimmt sie zurück.
  }

  feld.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || griff || stand.fest || !mass.b || !ende()) return;
    e.preventDefault(); feld.dataset.maus = 'ja'; feld.focus({ preventScroll: true });
    const [x, y] = ort(e), tr = treffer(x, y), vorher = stand.glieder;
    if (anPerle(x, y, tr)) { fasse(e, y); return; }
    schatten = null;
    if (tr?.mitte !== undefined) { const z = zuege[tr.nr]; void behalte(zugSchreiben(vorher, raender, formWechseln(z, tr.mitte, naechsteKurve(z.punkte[tr.mitte].kurve)))); return; }
    if (tr && e.detail === 2 && performance.now() - neuSeit > 600) { nimm(tr); return; }
    const zug = tr ? zuege[tr.nr] : null, q = zug?.punkte[tr.i];
    griff = { bewegt: false, nr: tr?.nr }; feld.dataset.zieht = tr ? 'punkt' : 'strich';
    const t0 = tr ? q.t : rasten(x, e.altKey), w0 = tr ? q.w : handWert(t0, y);
    /** Ein Punkt an der Stelle des Drucks, solange die Hand in ihrem Takt bleibt; darüber hinaus die Strecke bis zu ihr. */
    const ziehe = (mx, my, frei) => {
      const t1 = rasten(klemme(mx, 0, mass.b), frei), w1 = griff.bewegt ? handWert(t1, my) : w0;
      if (t1 === t0) { const t = Math.min(t0, ende() - raster()); wahl = t; vorweg(punktDazu(vorher, raender, gliedBei(t), t, w1, grund()), gliedBei(t), t, t, w1); sage(`Filter · ${taktText(t)} · ${wertText(w1)}`); return; }
      const [a, w, z, v] = t1 > t0 ? [t0, w0, t1, w1] : [t1, w1, t0, w0];
      wahl = null;
      vorweg(strichSetzen(vorher, raender, { t0, w0, t1, w1, grund: grund() }), gliedBei(a), a, z, w1);
      sage(`Filter · ${taktText(a)} bis ${Math.ceil(z / TAKT)} · ${wertText(w)} bis ${wertText(v)}`);
    };
    const schiebe = (mx, my, fein, frei) => {
      const w = mitteRast(q.w + (y - my) * (fein ? FEIN : 1) * 2 / (mass.h - 2 * RAND)), t = Math.abs(mx - x) < 3 ? q.t : rasten(X(q.t) + mx - x, frei);
      const neuer = punktZiehen(zug, tr.i, t, Math.abs(my - y) < 3 ? q.w : w, Math.abs(my - y) < 3 ? [] : tr.mit), p = neuer.punkte[tr.i];
      wahl = p.t;
      vorweg(zugSchreiben(vorher, raender, neuer), zug.von, p.t, p.t, p.w); sage(`Filter · ${taktText(p.t)} · ${wertText(p.w)}`);
    };
    if (tr) { wahl = q.t; male(); } else ziehe(x, y, e.altKey);
    halte(e, (m) => {
      const [mx, my] = ort(m);
      if (!griff.bewegt && Math.hypot(mx - x, my - y) < ZUG_AB) return;
      griff.bewegt = true;
      if (tr) schiebe(mx, my, m.shiftKey, m.altKey); else ziehe(mx, my, m.altKey);
    }, (gilt) => {
      griff = null;
      if (!lauf) loslassen();
      if (gilt && neu) { void behalte(neu.glieder, true); return; }
      neu = null; if (!uebergabe) loslassen(); sage(''); male();
    });
  });
  /** Was unter dem ruhenden Zeiger liegt: die Perle, ein Punkt, ein Knoten oder die freie Bahn. */
  function schaue({ x, y, frei }) {
    const tr = treffer(x, y), t = Math.min(rasten(x, frei), ende() - raster());
    nah = anPerle(x, y, tr);
    if (nah) perle.dataset.nah = 'ja'; else delete perle.dataset.nah;
    feld.dataset.zeiger = nah ? 'perle' : !tr ? 'frei' : tr.mitte !== undefined ? 'mitte' : 'punkt';
    ueber = nah ? null : tr; schatten = tr || nah ? null : { t, w: handWert(t, y) };
    const q = tr && zuege[tr.nr].punkte[tr.i ?? tr.mitte];
    sage(nah ? 'Perle fassen und das Filter mitfahren' : !tr ? `Filter · ${taktText(t)} · ${wertText(schatten.w)}` : tr.mitte !== undefined ? `Strecke ${KURVEN_NAMEN[q.kurve]}, Klick wechselt die Form` : `Filter · ${taktText(q.t)} · ${wertText(q.w)}`);
    male();
  }
  feld.addEventListener('pointermove', (e) => {
    if (stand.fest || !mass.b || !ende()) return;
    const [x, y] = ort(e);
    zeiger = { x, y, frei: e.altKey };
    if (!griff && !e.buttons) schaue(zeiger);
  });
  feld.addEventListener('pointerleave', () => { zeiger = null; if (griff) return; ueber = schatten = null; nah = false; delete perle.dataset.nah; sage(''); male(); });
  // Der Ring gehört der Tastatur: Nach einem Griff mit der Maus steht er erst wieder, wenn eine Taste die Linie bedient.
  feld.addEventListener('blur', () => { delete feld.dataset.maus; });
  feld.addEventListener('contextmenu', (e) => {
    e.preventDefault(); e.stopPropagation();
    if (griff || stand.fest) return;
    const tr = treffer(...ort(e));
    if (tr?.mit) nimm(tr);
  });
  feld.addEventListener('keydown', (e) => {
    if (griff || stand.fest || e.ctrlKey || e.metaKey || !ende()) return;
    const alle = zuege.flatMap((z, nr) => z.punkte.map((q, i) => ({ nr, i, mit: [i], t: q.t, w: q.w }))), k = alle.findIndex((q) => q.t === wahl), q = alle[k];
    const quer = { ArrowLeft: -1, ArrowRight: 1 }[e.key] ?? 0, hoch = { ArrowUp: 1, ArrowDown: -1 }[e.key] ?? 0;
    if (quer && !e.altKey) wahl = alle[klemme(k < 0 && quer < 0 ? alle.length - 1 : k + quer, 0, alle.length - 1)]?.t ?? null;
    else if ((quer || hoch) && q) {
      const z = punktZiehen(zuege[q.nr], q.i, q.t + quer * raster(), mitteRast(q.w + hoch * (e.shiftKey ? 0.005 : 0.05)));
      wahl = z.punkte[q.i].t; void behalte(zugSchreiben(stand.glieder, raender, z));
    } else if ((e.key === 'Delete' || e.key === 'Backspace') && q) nimm(q);
    else if (e.key === 'Enter') {
      const n = alle[k + 1], r = raster(), t = klemme(Math.round((q && n ? (q.t + n.t) / 2 : q ? q.t + 4 * TAKT : lauf?.t ?? 0) / r) * r, 0, ende() - r), i = gliedBei(t), z = zugBei(zuege, i);
      wahl = t; void behalte(punktDazu(stand.glieder, raender, i, t, z ? zugWert(z, t) : grund(), grund()));
    } else return;
    e.preventDefault(); e.stopPropagation(); delete feld.dataset.maus;
    const p = alle.find((s) => s.t === wahl);
    if (p) { sage(`Filter · ${taktText(p.t)} · ${wertText(p.w)}`); feld.setAttribute('aria-description', `${taktText(p.t)}, ${wertText(p.w)}`); }
    male();
  });

  // ── Hören, was die Hand zieht ──
  /** Von der ersten Änderung, bis die Engine die neue Fahrt selbst spielt. */
  let hoertHand = false, uebergabe = 0, spieltSeit = null, gesandt = null;
  function vorhoeren() {
    const z = hoertHand && lauf ? zugBei(linien(), lauf.i) : null, ziel = musik();
    const w = griff?.spur ? (lauf ? griff.wert : undefined) : z ? zugWert(z, lauf.t) : hoertHand && allein && griff ? neu?.hand : undefined;
    if (w === undefined || !ziel) { zurueckgeben(); return; }
    if (gesandt !== null && Math.abs(w - gesandt) < 5e-4) return;
    gesandt = w;
    stueckMalt(ziel, true);
    studio.sende({ ...reglerBefehl(stand.adresse, FILTER, w), griff: true });
    liveSetzen(ziel, FILTER, w, 'zug');
  }
  /** Der Griff geht mit dem gespeicherten Wert zurück: Führt keine Fahrt, steht das Filter wieder dort. */
  function zurueckgeben() {
    if (gesandt === null) return;
    const ziel = musik(), w = grund();
    gesandt = null;
    studio.sende({ ...reglerBefehl(stand.adresse, FILTER, w), griff: false });
    stueckMalt(ziel, false);
    if (ziel) liveSetzen(ziel, FILTER, w, 'fahrt');
  }
  function loslassen() { clearTimeout(uebergabe); uebergabe = 0; hoertHand = false; zurueckgeben(); }
  /** Nach dem Schreiben, je Bild: Spielt die Engine die neue Fahrt, bekommt sie das Filter zurück. */
  function uebergeben(jetzt) {
    if (!uebergabe || griff) return;
    spieltSeit = studio.editor?.spieltFassung?.() === false ? null : spieltSeit ?? jetzt;
    if (spieltSeit !== null && jetzt - spieltSeit >= NACHLAUF_MS) loslassen();
  }

  // ── Lauf ──
  /** Der Klang steht auf der Seite, auf der das Filter gerade arbeitet. */
  const seite = () => { const w = lauf ? klingt() : 0; return clubfilterHz(w).art === 'aus' ? [0, 0] : w < 0 ? [Y(0), mass.h] : [0, Y(0)]; };
  const klang = fahrtKlang(klangbild, (alterMs, daten) => (lauf ? lauf.t - alterMs / 60000 * (daten.bpm || 0) * TAKT / 4 : null), { bereich: seite });
  /** Was am Kopf klingt: die Hand, die Linie, die Fahrt des Musters oder der Regler. */
  function klingt() {
    if (griff?.spur) return griff.wert;
    const hand = liveWert(musik(), FILTER), fest = grund();
    if (hand !== undefined && Math.abs(hand - fest) > 1e-4) return hand;
    const z = stand.spielt ? zugBei(linien(), lauf.i) : null;
    return z ? zugWert(z, lauf.t) : fahrtWertBei(musterFahrt(lauf.klingt), null, lauf.tick) ?? fest;
  }
  /** Je Bild: `stelle` im Stück von 0 bis 1 (`null` im Stand), der klingende Teil `i` und das Laufbild `b` des Studios. */
  function laufe(stelle, i, b) {
    lauf = stelle === null || !ende() ? null : { i, t: stelle * ende(), klingt: b.klingt, tick: b.klingtTick };
    allein = !lauf && !!b.spielt;
    const jetzt = performance.now();
    if (griff?.spur) {
      griff.wert = Math.round(griff.folger.folge(jetzt - griff.bild) * 1000) / 1000; griff.bild = jetzt;
      if (lauf) griff.spur.nimm(lauf.t, griff.wert);
    }
    vorhoeren(); uebergeben(jetzt);
    klang.hoere(lauf && sicht ? abgriffVonSpur(stand.projekt, musik()) : null);
    const w = lauf ? klingt() : null;
    if (lauf) perleLage(0, Y(w));
    if (griff?.spur) male();
    else if (zeiger && !griff && (nah || perleWeit(zeiger.x, zeiger.y) < PERLE_NAH) && anPerle(zeiger.x, zeiger.y, treffer(zeiger.x, zeiger.y)) !== nah) schaue(zeiger);
    if (jetzt - zahlZeit < 80 && lauf) return;
    zahlZeit = jetzt;
    zeigeZahl(lauf ? griffText(w) : '', farben?.jetzt ?? '#e6a23c', farbStand);
  }

  return {
    kopf, feld, zeige, laufe,
    /** Hält die Hand gerade etwas? Dann wartet, was von außen kommt. */
    greift: () => griff !== null,
    thema() { farben = null; farbStand += 1; },
    sichtbar(ja) { sicht = ja; if (!ja) { klang.hoere(null); loslassen(); } },
    weg() { loslassen(); klang.weg(); },
  };
}
