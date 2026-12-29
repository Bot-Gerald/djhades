/**
 * Der Zeichner der Piano Roll: malt die Bildliste aus `rolle-kern.js` auf eine Leinwand. Er rechnet keine Lage nach; was er
 * malt, hat der Kern mit derselben Geometrie gerechnet wie den Treffertest.
 */
import { notenName } from './piano-roll.js';
import { schlagWort } from './schlag-name.js';
import { SYMBOL_DATEN } from './symbole.js';
import { strichLaenge } from './noten-wurf.js';
import { STIMMFARBEN, notenFarbe } from './seq-geraete-rack.js';
import { LINIE } from './seq-rackbild.js';

/**
 * Werte je Note in der Bildliste.
 */
export const BILD_SCHRITT = 14;
const K_GERAET = 1, K_AKZENT = 2, K_GLEITEN = 4;
/** Arten einer Note in der Bildliste, zugleich ihre Zeichenreihenfolge. */
export const ART_GEIST = 0, ART_EIGEN = 1, ART_GEWAEHLT = 2;

/**
 * Die Tokens, die der Zeichner braucht, aus dem berechneten Stil eines Elements. `spur` ist die Farbe der
 * bearbeiteten Spur, die der Wirt beim Spurwechsel setzt (Gerätefarbe oder Stimmfarbe, dieselbe Quelle wie die
 * Rackzeile): Eigene Noten stehen in ihr, gewählte in `signal`, die Schrift darauf in `aufGeraet` bzw. `aufSignal`.
 */
export const FARB_TOKENS = Object.freeze({
  grund: '--grund', erhoben: '--erhoben', rand: '--rand', randStark: '--rand-stark', schrift: '--schrift',
  gedaempft: '--gedaempft', signal: '--signal', aufSignal: '--auf-signal', spur: '--rolle-spurfarbe', aufGeraet: '--auf-geraet',
  tasteWeiss: '--seq-taste-weiss', tasteSchwarz: '--seq-taste-schwarz', zahl: '--zahl', live: '--display-live',
});
/**
 * Farben der Noten anderer Spuren nach ihrer Farbnummer: die acht Plätze des Racks, dann die Gerätefamilien; im Ton des
 * Rasters.
 */
export const GEIST_TOKENS = Object.freeze([...STIMMFARBEN, 'familie-trommeln', 'familie-acid', 'familie-bass', 'familie-synth', 'familie-stimme',
  'familie-instrument', 'familie-uebergang'].map(f => `--${notenFarbe(f)}`));

let messpunkt = null;
/** Eine CSS-Farbe als `[r, g, b]`: über einen Bildpunkt gemessen, damit auch `color-mix()` und `oklch()` gehen. */
export function farbWerte(farbe) {
  try {
    messpunkt ??= Object.assign(document.createElement('canvas'), {width: 1, height: 1}).getContext('2d', {willReadFrequently: true});
    messpunkt.clearRect(0, 0, 1, 1); messpunkt.fillStyle = '#808080'; messpunkt.fillStyle = farbe; messpunkt.fillRect(0, 0, 1, 1);
    return [...messpunkt.getImageData(0, 0, 1, 1).data].slice(0, 3);
  } catch { return null; }
}
/** Mischt `[r, g, b]` mit `anteil` der zweiten Farbe zu einer CSS-Farbe. */
export function mische(a, b, anteil) {
  return `rgb(${a.map((w, i) => Math.round(w + (b[i] - w) * anteil)).join(' ')})`;
}
const WEISS = Object.freeze([255, 255, 255]);
function kontrast(a, b) {
  const [x, y] = [a, b].map(c => c.reduce((s, w, i) => s + [0.2126, 0.7152, 0.0722][i] * (w <= 10 ? w / 3294.6 : ((w / 255 + 0.055) / 1.055) ** 2.4), 0.05));
  return Math.max(x / y, y / x);
}

/** Auf ganze Gerätepixel: Nur dort steht eine Kante scharf, auch bei 125 %. `einsVon` ist die dünnste scharfe Linie. */
export const rastVon = dpr => v => Math.round(v * dpr) / dpr;
export const einsVon = dpr => Math.max(1, Math.round(dpr)) / dpr;

export function leseFarben(element) {
  const stil = getComputedStyle(element);
  const farben = {};
  for (const [name, token] of Object.entries(FARB_TOKENS)) farben[name] = stil.getPropertyValue(token).trim();
  farben.zahl ||= 'monospace';
  farben.spur ||= farben.signal;
  farben.aufGeraet ||= farben.aufSignal;
  farben.geister = GEIST_TOKENS.map(t => stil.getPropertyValue(t).trim());
  // Namen (Instrumente der Trommelansicht) in der Schrift der Oberfläche, nicht in der Zahlenschrift.
  farben.text = stil.fontFamily || 'sans-serif';
  const grund = farbWerte(farben.grund), spur = farbWerte(farben.spur), signal = farbWerte(farben.signal), taste = farbWerte(farben.tasteWeiss);
  if (grund && spur && signal && taste) {
    farben.hell = (grund[0] + grund[1] + grund[2]) / 3 > 128;
    const kern = farben.hell ? [0, 0, 0] : WEISS;
    farben.spurKante = mische(spur, kern, farben.hell ? 0.35 : 0.62);
    farben.spurGlut = mische(spur, WEISS, 0.55);
    // Der Name auf einer Note steht je Anschlagstufe in dem Ton, der sich auf ihr besser abhebt.
    const satt = farben.hell ? WEISS : farbWerte(farben.aufGeraet), tinte = farbWerte(farben.schrift);
    farben.namen = Array.from({length: STUFEN}, (_, st) => {
      const note = grund.map((g, i) => g + (spur[i] - g) * stufenLicht(st));
      return mische(kontrast(note, satt) >= kontrast(note, tinte) ? satt : tinte, WEISS, 0);
    });
    farben.signalKante = mische(signal, kern, farben.hell ? 0.4 : 0.6);
    // Tastenweiß in voller Helligkeit wäre im dunklen Bild die hellste Fläche des Studios, obwohl nichts klingt.
    farben.tasteRuhe = farben.hell ? farben.tasteWeiss : mische(taste, grund, 0.46);
  }
  return farben;
}

/**
 * Ein Symbol aus `symbole.js` auf die Leinwand (16er-Raster, Strich 1,5 wie im Dokument), oben links bei `x`, `y`.
 * Ohne `Path2D` (Node) malt es nichts und sagt `false`.
 */
export function maleSymbol(ctx, name, x, y, groesse, farbe) {
  const teile = SYMBOL_DATEN[name];
  if (!teile || typeof Path2D !== 'function') return false;
  ctx.save();
  ctx.translate(x, y); ctx.scale(groesse / 16, groesse / 16);
  ctx.strokeStyle = farbe; ctx.fillStyle = farbe; ctx.lineWidth = 1.5; ctx.lineCap = 'round'; ctx.lineJoin = 'round';
  for (const [tag, a] of teile) {
    let p = null;
    if (tag === 'path') p = new Path2D(a.d);
    else if (tag === 'circle') { p = new Path2D(); p.arc(Number(a.cx), Number(a.cy), Number(a.r), 0, 2 * Math.PI); }
    else if (tag === 'rect') { p = new Path2D(); p.rect(Number(a.x), Number(a.y), Number(a.width), Number(a.height)); }
    if (!p) continue;
    if (a.fill === 'currentColor') ctx.fill(p); else ctx.stroke(p);
  }
  ctx.restore();
  return true;
}

/** Stufen der Helligkeit für den Anschlag: je Stufe eine Füllung statt eine je Note. */
const STUFEN = 8;
/** Wie weit eine Anschlagstufe über dem Papier steht, wie im Raster: Der Anschlag verblasst keine Note. */
export const stufenLicht = st => 0.72 + 0.28 * st / (STUFEN - 1);
/** Ab dieser Breite trägt eine Note ihren Namen. */
const NAME_AB_PX = 30;

/** Wie weit die Stäbe zu sehen sind (0 = nur Relief, 1 = nur Stäbe), aus der Breite eines Sechzehntels. */
export const stabAnteil = taktPx => Math.max(0, Math.min(1, (taktPx / 16 - 1.5) / 2.5));

const RELIEF_PX = 4;
/**
 * Das Relief einer weit hinausgezoomten Rolle: je Zeile und Farbe ein spiegelgleicher Hügelzug, dessen Dicke aus Dichte
 * und Anschlag der Noten folgt, zweimal geglättet. Eine Füllung je Schicht, unabhängig von der Zahl der Noten.
 */
function zeichneRelief(ctx, bild, art, farbe, kante, licht) {
  const {anzahl, daten} = bild.noten, {sicht} = bild;
  const n = Math.ceil(sicht.breite / RELIEF_PX) + 2;
  const zeilen = new Map();
  for (let k = 0; k < anzahl; k++) {
    const o = k * BILD_SCHRITT;
    if (daten[o + 6] !== art) continue;
    let z = zeilen.get(daten[o + 5]);
    if (!z) zeilen.set(daten[o + 5], z = {y: daten[o + 1], h: daten[o + 3], w: new Float32Array(n)});
    const x0 = Math.max(0, daten[o] / RELIEF_PX), x1 = Math.min(n - 1, (daten[o] + daten[o + 2]) / RELIEF_PX), v = 0.35 + 0.65 * daten[o + 4] / 127;
    for (let i = Math.floor(x0); i <= x1; i++) z.w[i] += v * Math.max(0, Math.min(x1, i + 1) - Math.max(x0, i));
  }
  if (!zeilen.size) return;
  for (const [innen, f, deck] of [[1, farbe, 0.8], [0.45, kante, 0.8]]) {
    ctx.beginPath();
    for (const z of zeilen.values()) {
      const {w} = z, mitte = z.y + z.h / 2, halb = z.h / 2 * innen;
      const hoehe = i => {
        const s = (w[i - 2] ?? 0) + 3 * (w[i - 1] ?? 0) + 4 * w[i] + 3 * (w[i + 1] ?? 0) + (w[i + 2] ?? 0);
        return s < 0.02 ? 0 : Math.max(0.6, halb * Math.min(1, Math.sqrt(s / 7)));
      };
      let von = -1;
      for (let i = 0; i <= n; i++) {
        const da = i < n && hoehe(i) > 0;
        if (da && von < 0) von = i;
        if (!da && von >= 0) {
          ctx.moveTo((von - 0.5) * RELIEF_PX, mitte);
          for (let j = von; j < i; j++) ctx.lineTo((j + 0.5) * RELIEF_PX, mitte - hoehe(j));
          ctx.lineTo((i + 0.5) * RELIEF_PX, mitte);
          for (let j = i - 1; j >= von; j--) ctx.lineTo((j + 0.5) * RELIEF_PX, mitte + hoehe(j));
          ctx.closePath();
          von = -1;
        }
      }
    }
    ctx.globalAlpha = deck * licht; ctx.fillStyle = f; ctx.fill();
  }
  ctx.globalAlpha = 1;
}

/**
 * Die Noten in Schichten statt einzeln: fremde als leise Fäden, eigene je Anschlagstufe als eine Füllung, gewählte darüber
 * mit Rand, zuletzt die Namen. 10 000 Noten kosten so wenige Füllungen statt 30 000 Zustandswechsel. Innerhalb einer Schicht
 * bleibt die Reihenfolge der Bildliste; alle eigenen Noten tragen dieselbe Farbe, darum ändert die Schichtung nichts am
 * Treffertest.
 */
function zeichneNoten(ctx, bild, farben, dpr) {
  const {anzahl, daten} = bild.noten;
  if (!anzahl) return;
  const {sicht} = bild, rast = rastVon(dpr), eins = einsVon(dpr), kasten = o => ctx.rect(daten[o], daten[o + 1], daten[o + 2], daten[o + 3]);
  // Gerätenoten kennen zwei Stufen statt des Anschlags (wie die Zellen im Rack): Akzent voll, sonst mittleres Licht.
  const stufe = o => (daten[o + 8] & K_GERAET ? (daten[o + 8] & K_AKZENT ? STUFEN - 1 : 4)
    : Math.round((daten[o + 4] / 127) * (STUFEN - 1)));
  ctx.globalAlpha = 1;
  const spurFarbe = farben.spur || farben.signal, aufGeraet = farben.aufGeraet || farben.aufSignal;
  const spurKante = farben.spurKante || spurFarbe, signalKante = farben.signalKante || farben.schrift;
  const staebe = stabAnteil(sicht.taktPx);
  const offen = o => daten[o + 11] < 100 || daten[o + 12] > 0;
  const strich = o => strichLaenge(daten[o + 11], daten[o + 12] & 15);
  let zufall = false;
  for (let k = 0; k < anzahl && !zufall; k++) zufall = offen(k * BILD_SCHRITT);
  const lagen = zufall ? [false, true] : [false];

  // Noten anderer Spuren: ein leiser Faden in der Farbe ihrer Spur auf halber Zeilenhöhe; je Farbe eine Füllung.
  const geistFarben = new Set();
  for (let k = 0; k < anzahl; k++) { const o = k * BILD_SCHRITT; if (daten[o + 6] === ART_GEIST) geistFarben.add(daten[o + 9]); }
  for (const nr of geistFarben) {
    ctx.beginPath();
    for (let k = 0; k < anzahl; k++) {
      const o = k * BILD_SCHRITT;
      if (daten[o + 6] !== ART_GEIST || daten[o + 9] !== nr) continue;
      const h = Math.max(2, rast(daten[o + 3] * 0.42));
      ctx.rect(daten[o], daten[o + 1] + rast((daten[o + 3] - h) / 2), daten[o + 2], h);
    }
    ctx.globalAlpha = farben.hell ? 0.3 : 0.26; ctx.fillStyle = farben.geister?.[nr] || farben.gedaempft; ctx.fill(); ctx.globalAlpha = 1;
  }

  if (staebe < 1) {
    zeichneRelief(ctx, bild, ART_EIGEN, spurFarbe, spurKante, 1 - staebe);
    zeichneRelief(ctx, bild, ART_GEWAEHLT, farben.signal, signalKante, 1 - staebe);
  }
  if (staebe <= 0) return;

  const jede = (art, tat) => {
    ctx.beginPath();
    let n = 0;
    for (let k = 0; k < anzahl; k++) { const o = k * BILD_SCHRITT; if (daten[o + 6] === art && tat(o) !== false) n++; }
    return n;
  };
  // Eigene Noten in der Farbe der Spur: Anschlag als Helligkeit in acht Stufen, dazu am Kopf eine feine Kante. Eine sichere Note
  // ist deckend: Unter ihr liegt Papier, damit kein Gitter durchscheint und zwei übereinander nicht dunkler werden.
  for (const lose of lagen) for (let st = 0; st < STUFEN; st++) {
    if (!jede(ART_EIGEN, o => (stufe(o) === st && offen(o) === lose ? kasten(o) : false))) continue;
    if (!lose) { ctx.globalAlpha = staebe; ctx.fillStyle = farben.grund; ctx.fill(); }
    ctx.globalAlpha = stufenLicht(st) * staebe * (lose ? 0.34 : 1); ctx.fillStyle = spurFarbe; ctx.fill();
    if (!lose && jede(ART_EIGEN, o => {
      const b = daten[o + 2], h = daten[o + 3];
      if (stufe(o) !== st || offen(o) || b < 5 || h < 5) return false;
      ctx.rect(daten[o], daten[o + 1], Math.max(eins, Math.min(rast(2), rast(b / 6))), h);
      return true;
    })) { ctx.globalAlpha = (0.6 + 0.4 * st / (STUFEN - 1)) * staebe; ctx.fillStyle = spurKante; ctx.fill(); }
  }
  ctx.globalAlpha = 1;
  // Gewählte Noten voll in Signal, mit heller Kante.
  for (const lose of lagen) if (jede(ART_GEWAEHLT, o => (offen(o) === lose ? kasten(o) : false))) {
    ctx.globalAlpha = lose ? 0.4 : 1; ctx.fillStyle = farben.signal; ctx.fill(); ctx.globalAlpha = 1;
    if (lose) continue;
    jede(ART_GEWAEHLT, o => (offen(o) ? false : ctx.rect(daten[o] + 0.75, daten[o + 1] + 0.75, Math.max(1, daten[o + 2] - 1.5), Math.max(1, daten[o + 3] - 1.5))));
    ctx.strokeStyle = farben.schrift; ctx.lineWidth = 1.5; ctx.stroke();
  }
  // Strich und Lücke sind zusammen 6 px, je Strichlänge ein Zug.
  if (zufall) {
    ctx.globalAlpha = staebe;
    for (const [art, farbe, rand, breit] of [[ART_EIGEN, spurFarbe, spurKante, 1], [ART_GEWAEHLT, farben.signal, farben.schrift, 1.5]]) {
      if (jede(art, o => {
        const s = strich(o), h = daten[o + 3];
        if (!offen(o) || daten[o + 2] >= 8) return false;
        for (let y = 0; y < h; y += 6) ctx.rect(daten[o], daten[o + 1] + y, daten[o + 2], Math.min(s, h - y));
        return true;
      })) { ctx.fillStyle = farbe; ctx.fill(); }
      for (let s = 1; s <= 5; s++) {
        if (!jede(art, o => (offen(o) && daten[o + 2] >= 8 && strich(o) === s ? ctx.rect(daten[o] + breit / 2, daten[o + 1] + breit / 2, daten[o + 2] - breit, Math.max(1, daten[o + 3] - breit)) : false))) continue;
        ctx.strokeStyle = rand; ctx.lineWidth = breit; ctx.setLineDash([s, 6 - s]); ctx.stroke();
      }
    }
    ctx.setLineDash([]); ctx.globalAlpha = 1;
  }
  // Längengriff: eine kurze dunkle Kerbe vor der rechten Kante, ab 18 px Notenbreite.
  ctx.beginPath();
  let griffe = 0;
  for (let k = 0; k < anzahl; k++) {
    const o = k * BILD_SCHRITT, b = daten[o + 2], h = daten[o + 3];
    if (daten[o + 6] !== ART_GEIST && b >= 18 && h >= 8) { ctx.rect(daten[o] + b - rast(5), daten[o + 1] + rast(h * 0.28), rast(1.5), rast(h * 0.44)); griffe++; }
  }
  if (griffe) { ctx.globalAlpha = 0.38 * staebe; ctx.fillStyle = '#000'; ctx.fill(); ctx.globalAlpha = 1; }
  // Akzent: ein kleines Dreieck am Notenkopf in der Schrift auf der Note: je Notenart eine Füllung.
  for (const lose of lagen) for (const [art, farbe] of [[ART_EIGEN, lose ? farben.schrift : aufGeraet], [ART_GEWAEHLT, lose ? farben.schrift : farben.aufSignal]]) {
    if (jede(art, o => {
      if (!(daten[o + 8] & K_AKZENT) || offen(o) !== lose) return false;
      const s = Math.min(8, daten[o + 3] - 2, daten[o + 2] * 0.6);
      if (s < 3) return false;
      const x = Math.round(daten[o]) + 1, y = Math.round(daten[o + 1]) + 1;
      ctx.moveTo(x, y); ctx.lineTo(x + s, y); ctx.lineTo(x, y + s); ctx.closePath();
      return true;
    })) { ctx.fillStyle = farbe; ctx.fill(); }
  }
  // Gleiten: eine schräge Linie über die Überlappung, von der Mitte der Note zur Mitte der Folgenote (mindestens 8 px),
  // in der Farbe der Spur auf einer Kontur im Grund: über der Note und auf freier Fläche gleich gut zu sehen.
  ctx.beginPath();
  let gleiten = 0;
  for (let k = 0; k < anzahl; k++) {
    const o = k * BILD_SCHRITT;
    if (daten[o + 6] === ART_GEIST || !(daten[o + 8] & K_GLEITEN)) continue;
    const ende = daten[o] + daten[o + 2], x0 = Math.min(daten[o + 9], ende - 8);
    ctx.moveTo(x0, daten[o + 1] + daten[o + 3] / 2); ctx.lineTo(Math.max(ende, x0 + 8), daten[o + 10]);
    gleiten++;
  }
  if (gleiten) {
    ctx.lineCap = 'round';
    ctx.strokeStyle = farben.grund; ctx.lineWidth = 4; ctx.stroke();
    ctx.strokeStyle = spurFarbe; ctx.lineWidth = 2; ctx.stroke();
    ctx.lineCap = 'butt';
  }
  // Namen nur, wo sie ganz vor den Längengriff passen; kein Ausschnitt je Note. Die Trommelzeile nennt ihr Instrument.
  if (sicht.zeilePx < 13 || bild.trommel) return;
  // Eine gesungene Zeile spannt oft mehr als eine Oktave: Ihre Nummern bleiben auch in flachen Zeilen lesbar.
  let gesungen = false;
  for (let k = 0; k < anzahl && !gesungen; k++) gesungen = daten[k * BILD_SCHRITT + 13] !== 0;
  const groesse = Math.max(gesungen ? 11 : 0, Math.min(12, Math.floor(sicht.zeilePx * 0.6)));
  ctx.font = `600 ${groesse}px ${farben.zahl}`;
  ctx.textBaseline = 'middle'; ctx.textAlign = 'left';
  for (let k = 0; k < anzahl; k++) {
    const o = k * BILD_SCHRITT, b = daten[o + 2], silbe = daten[o + 13];
    if (daten[o + 6] === ART_GEIST || b < (silbe ? 18 : NAME_AB_PX)) continue;
    let name = notenName(daten[o + 5]);
    // Hinter dem Akzentdreieck, damit es nicht unter dem Namen verschwindet.
    const vor = daten[o + 8] & K_AKZENT ? 7 : 0, passt = wort => wort.length * groesse * 0.62 + 8 + vor <= b - Math.min(8, b / 3);
    // Eine gesungene Note nennt ihre Silbe: hinter dem Ton, blass, wenn sie geerbt ist; ist es eng, allein, denn den Ton sagt die Zeile.
    const nr = silbe ? String(Math.abs(silbe)) : '', beides = nr && passt(`${name}  ${nr}`);
    if (nr && !beides) { if (nr.length * groesse * 0.5 + 9 + vor > b) continue; name = ''; } else if (!passt(name)) continue;
    // Wo Platz ist, steht hinter dem Ton, wie oft er klingt: „2:4“, „35 %“.
    if (offen(o)) {
      const nr = daten[o + 12], ganz = `${name}${nr ? `  ${nr >> 4}:${nr & 15}` : ''}${daten[o + 11] < 100 ? `  ${daten[o + 11]} %` : ''}`;
      if (passt(ganz)) name = ganz;
    }
    ctx.fillStyle = offen(o) ? farben.schrift : daten[o + 6] === ART_GEWAEHLT ? farben.aufSignal : farben.namen?.[stufe(o)] ?? aufGeraet;
    const x = daten[o] + 7 + vor, y = daten[o + 1] + daten[o + 3] / 2 + 0.5;
    if (name) ctx.fillText(name, x, y);
    if (!nr) continue;
    ctx.globalAlpha = silbe > 0 ? 0.85 : 0.42;
    ctx.fillText(nr, beides ? x + ctx.measureText(name).width + groesse * 0.7 : x - 2, y);
    ctx.globalAlpha = 1;
  }
}

/** Das Hat-Paar der Trommelansicht: „Hat zu“ und „Hat offen“ wie am Gerät, dazu das Zeichen. */
export function trommelName(name) {
  const text = schlagWort(name);
  if (!/^hat\b/i.test(text)) return {text, symbol: null};
  return {text, symbol: /offen|open/i.test(text) ? 'hatoffen' : /geschl|zu\b|closed/i.test(text) ? 'hatzu' : null};
}

/**
 * Die Instrumentnamen der Trommelansicht an Stelle der Klaviatur: auf der erhabenen Fläche statt auf Tastenweiß (dort
 * sind keine Tasten), links bündig in 12 px, einzeilig; ein Name, der so nicht passt, steht in 11 px. Die bearbeitete
 * Stimme trägt den Streifen ihrer Gerätefarbe und kräftige Schrift: Zu ihr gehören Kopf, Spektrum und Gerät. Bernstein
 * bleibt für das, was gerade klingt (`zeichneGlut`).
 */
function zeichneInstrumente(ctx, bild, farben, taste) {
  const {sicht} = bild, x0 = 8;
  ctx.textAlign = 'left'; ctx.textBaseline = 'middle';
  for (const z of bild.zeilen) {
    if (z.schwarz && !z.gewaehlt) { ctx.fillStyle = farben.schrift; ctx.globalAlpha = 0.035; ctx.fillRect(0, z.y, taste, z.h); ctx.globalAlpha = 1; }
    if (z.gewaehlt) {
      ctx.fillStyle = farben.spur || farben.signal;
      ctx.globalAlpha = farben.hell ? 0.2 : 0.24; ctx.fillRect(0, z.y, taste, z.h);
      ctx.globalAlpha = 1; ctx.fillRect(0, z.y, 4, z.h);
    }
    if (sicht.zeilePx < 11) continue;
    ctx.fillStyle = z.gewaehlt ? farben.schrift : farben.gedaempft || farben.schrift;
    const mitte = z.y + sicht.zeilePx / 2, dick = z.gewaehlt ? 700 : 500;
    const {text, symbol} = trommelName(z.name), zeichen = symbol ? 15 : 0;
    ctx.font = `${dick} 12px ${farben.text}`;
    if (x0 + ctx.measureText(text).width + zeichen > taste - 1) ctx.font = `${dick} 11px ${farben.text}`;
    ctx.fillText(text, x0, mitte);
    if (symbol) maleSymbol(ctx, symbol, x0 + ctx.measureText(text).width + 3, mitte - 6, 12, ctx.fillStyle);
  }
}

/** Anteil der Klaviaturbreite, den eine schwarze Taste einnimmt. */
export const SCHWARZ_BREIT = 0.6;
/** Die Klaviatur in echter Tastenform: weiße Tasten teilen sich in der Mitte der schwarzen, E/F und H/C auf der Zeile. */
function zeichneKlaviatur(ctx, bild, farben, taste, dpr) {
  const {sicht} = bild, zp = sicht.zeilePx, rast = rastVon(dpr), eins = einsVon(dpr), sb = rast(taste * SCHWARZ_BREIT);
  ctx.fillStyle = farben.tasteRuhe || farben.tasteWeiss; ctx.fillRect(0, 0, taste, sicht.hoehe);
  ctx.fillStyle = farben.tasteSchwarz;
  for (const z of bild.zeilen) {
    const ton = ((z.pitch % 12) + 12) % 12;
    ctx.globalAlpha = 0.55;
    if (z.schwarz) ctx.fillRect(sb, z.y + rast(z.h / 2), taste - sb, eins);
    else if (ton === 0 || ton === 5) ctx.fillRect(0, z.y + z.h - eins, taste, eins);
  }
  ctx.globalAlpha = 1;
  for (const z of bild.zeilen) {
    if (!z.schwarz) continue;
    ctx.fillStyle = farben.tasteSchwarz; ctx.fillRect(0, z.y + eins, sb, z.h - 2 * eins);
  }
  ctx.textAlign = 'right'; ctx.textBaseline = 'middle';
  for (const z of bild.zeilen) {
    // Der Grundton trägt einen Punkt in der Farbe der Spur; Namen nur an C: die Oktave als Orientierung.
    if (z.grundton && zp >= 10) {
      ctx.fillStyle = farben.spur || farben.signal; ctx.beginPath();
      if (ctx.arc) { ctx.arc(z.schwarz ? sb - 12 : taste - (z.c ? 34 : 13), z.y + zp / 2, 3, 0, 2 * Math.PI); ctx.fill(); }
    }
    if (z.c) {
      ctx.fillStyle = farben.tasteSchwarz;
      ctx.font = `${zp >= 14 ? 12 : 11}px ${farben.zahl}`;
      ctx.fillText(z.name, taste - 7, z.y + zp / 2);
    }
  }
}

/** Wie viele Takte zwischen zwei Taktlinien liegen: so viele, dass sie mindestens 48 px auseinander stehen. */
export function feldTakte(taktPx) {
  let g = 1;
  while (g * taktPx < 48 && g < 256) g *= 2;
  return g;
}

/**
 * Die Zeit als Linien von einem Gerätepixel, so stark und ab denselben Weiten wie im Raster: Takt, Schlag ab 20 px, Rasterschritt
 * ab 14. `linien` sind die des Bilds (`baueBild`), auch für die Bahnen darunter.
 */
export function zeichneZeitraster(ctx, {sicht, ppq, linien}, farben, oben, hoehe, dpr = 1) {
  const g = feldTakte(sicht.taktPx), eins = einsVon(dpr), kraft = farben.hell ? 1 : 0.6;
  let vorher = -Infinity, eng = Infinity;
  for (const l of linien) if (l.art === 0) { eng = Math.min(eng, l.x - vorher); vorher = l.x; }
  for (const [art, deck, zeigt] of [[0, LINIE.schritt, eng >= 14], [1, LINIE.schlag, sicht.taktPx >= 80], [2, LINIE.takt, true]]) {
    if (!zeigt) continue;
    ctx.beginPath();
    for (const l of linien) if (l.art === art && (art < 2 || Math.round(l.tick / (4 * ppq)) % g === 0)) ctx.rect(l.x, oben, eins, hoehe);
    ctx.globalAlpha = deck * kraft; ctx.fillStyle = farben.schrift; ctx.fill();
  }
  ctx.globalAlpha = 1;
}

/**
 * Malt ein ganzes Bild. `bild` aus `baueBild`, `farben` aus `leseFarben`, `dpr` der Gerätefaktor.
 * Reihenfolge: Fläche (Zeilen, Zeitlinien, Musterende, Noten), dann Klaviatur, dann Lineal und Ecke.
 */
export function zeichneRolle(ctx, bild, farben, dpr = 1) {
  const {sicht, taste, lineal} = bild;
  const B = taste + sicht.breite, H = lineal + sicht.hoehe, eins = einsVon(dpr), rast = rastVon(dpr);
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.globalAlpha = 1;
  ctx.fillStyle = farben.grund;
  ctx.fillRect(0, 0, B, H);

  // ── Fläche ──
  ctx.save();
  ctx.beginPath(); ctx.rect(taste, lineal, sicht.breite, sicht.hoehe); ctx.clip();
  ctx.translate(taste, lineal);
  // Tonzeilen: mit erkannter Tonart liegen die leitereigenen heller, sonst die der weißen Tasten.
  const zeilen = (wahl, deck, farbe) => {
    ctx.beginPath();
    let da = false;
    for (const z of bild.zeilen) if (wahl(z)) { ctx.rect(0, z.y, sicht.breite, z.h); da = true; }
    if (da) { ctx.globalAlpha = deck; ctx.fillStyle = farbe; ctx.fill(); }
  };
  const tonart = bild.zeilen.some(z => z.leiter);
  if (bild.trommel) {
    zeilen(z => z.schwarz && !z.gewaehlt, 0.035, farben.schrift);
    zeilen(z => z.gewaehlt, farben.hell ? 0.1 : 0.075, farben.spur || farben.schrift);
  }
  else {
    // Hell ist, was passt: Auf dunklem Glas bekommen die spielbaren Zeilen Licht, auf hellem Papier die übrigen einen Ton.
    zeilen(z => (tonart ? z.leiter : !z.schwarz) !== farben.hell, farben.hell ? 0.065 : 0.05, farben.schrift);
    zeilen(z => z.grundton, farben.hell ? 0.1 : 0.075, farben.spur || farben.schrift);
  }
  // Unter jeder Zeile eine Haarlinie, auf dem Papier in Tinte, auf dem Glas in seinem Ton; die Oktave kräftiger.
  if (sicht.zeilePx >= 12) {
    ctx.beginPath(); for (const z of bild.zeilen) if (!z.c) ctx.rect(0, z.y + z.h - eins, sicht.breite, eins);
    ctx.globalAlpha = farben.hell ? 0.05 : 0.6; ctx.fillStyle = farben.hell ? farben.schrift : farben.grund; ctx.fill();
  }
  ctx.beginPath(); for (const z of bild.zeilen) if (z.c) ctx.rect(0, z.y + z.h - eins, sicht.breite, eins);
  ctx.globalAlpha = 0.9; ctx.fillStyle = farben.rand; ctx.fill(); ctx.globalAlpha = 1;
  zeichneZeitraster(ctx, bild, farben, 0, sicht.hoehe, dpr);
  if (bild.endeX !== null) {
    // Hinter dem Musterende nimmt die Fläche keine Note an: dunkler, mit einer Kante.
    ctx.globalAlpha = 0.72; ctx.fillStyle = farben.grund;
    ctx.fillRect(bild.endeX, 0, sicht.breite - bild.endeX, sicht.hoehe);
    ctx.globalAlpha = 0.5; ctx.fillStyle = farben.randStark; ctx.fillRect(bild.endeX, 0, eins, sicht.hoehe);
    ctx.globalAlpha = 1;
  }
  zeichneNoten(ctx, bild, farben, dpr);
  ctx.restore();

  // ── Klaviatur ──
  ctx.save();
  ctx.beginPath(); ctx.rect(0, lineal, taste, sicht.hoehe); ctx.clip();
  ctx.translate(0, lineal);
  ctx.globalAlpha = 1;
  if (bild.trommel) {
    ctx.fillStyle = farben.erhoben; ctx.fillRect(0, 0, taste, sicht.hoehe);
    zeichneInstrumente(ctx, bild, farben, taste);
  } else zeichneKlaviatur(ctx, bild, farben, taste, dpr);
  ctx.restore();
  // Zwischen Tasten und Fläche liegt eine Fuge.
  ctx.fillStyle = farben.grund; ctx.fillRect(taste - eins, lineal, eins, sicht.hoehe);

  // ── Lineal ──
  ctx.fillStyle = farben.erhoben; ctx.fillRect(0, 0, B, lineal);
  ctx.save();
  ctx.beginPath(); ctx.rect(taste, 0, sicht.breite, lineal); ctx.clip();
  ctx.translate(taste, 0);
  ctx.textAlign = 'left'; ctx.textBaseline = 'middle';
  for (const m of bild.marken) {
    ctx.fillStyle = m.takt ? farben.schrift : farben.gedaempft;
    ctx.globalAlpha = m.takt ? 0.55 : 0.4;
    ctx.fillRect(m.x, lineal - rast(m.takt ? 9 : 5), eins, rast(m.takt ? 9 : 5));
    ctx.globalAlpha = 1;
    ctx.font = m.takt ? `600 12px ${farben.zahl}` : `11px ${farben.zahl}`;
    ctx.fillText(m.text, m.x + 5, lineal / 2 + 0.5);
  }
  ctx.restore();
  return bild.noten.anzahl;
}

/**
 * Was gerade klingt, auf der eigenen Ebene über dem Bild: je Note `{x, y, b, h, licht, kopf, tasteY}` in der Fläche. Gemalt wird
 * nur mit Füllungen (kein `shadowBlur`), damit ein Bild auch auf der iGPU kaum etwas kostet.
 *
 * Auf dem Glas wird die Note heller.
 */
export function zeichneGlut(ctx, liste, {sicht, taste, lineal, trommel}, farben, dpr = 1) {
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, taste + sicht.breite, lineal + sicht.hoehe);
  if (!liste.length) return;
  ctx.save();
  ctx.beginPath(); ctx.rect(taste, lineal, sicht.breite, sicht.hoehe); ctx.clip();
  ctx.translate(taste, lineal);
  if (farben.hell) {
    const rast = rastVon(dpr), kopf = rast(2), deck = n => Math.min(1, 2.2 * n.licht);
    ctx.fillStyle = '#fff';
    for (const n of liste) { const s = rast(1.5 + 2 * Math.max(0, 2 * n.licht - 1)); ctx.globalAlpha = deck(n); ctx.fillRect(n.x - s, n.y - s, n.b + 2 * s, n.h + 2 * s); }
    // Erst alle Ränder, dann die Töne: In einem Akkord deckt keiner den anderen an.
    for (const n of liste) {
      ctx.clearRect(n.x, n.y, n.b, n.h); ctx.globalAlpha = deck(n);
      if (n.b < NAME_AB_PX) { ctx.fillStyle = farben.spur; ctx.fillRect(n.x, n.y, n.b, n.h); }
      if (n.b >= 3 * kopf) { ctx.fillStyle = farben.live; ctx.fillRect(n.x, n.y, kopf, n.h); }
    }
  } else {
    ctx.fillStyle = farben.spurGlut || farben.spur;
    for (const n of liste) { ctx.globalAlpha = n.licht; ctx.fillRect(n.x, n.y, n.b, n.h); }
  }
  ctx.restore();
  // Die Taste (oder die Instrumentzeile) steht in Bernstein: jetzt.
  ctx.save();
  ctx.beginPath(); ctx.rect(0, lineal, taste, sicht.hoehe); ctx.clip();
  ctx.translate(0, lineal);
  const eins = einsVon(dpr);
  for (const n of liste) {
    ctx.fillStyle = farben.live || farben.spur;
    if (trommel) { ctx.globalAlpha = 0.22 * n.licht; ctx.fillRect(0, n.y - eins, taste, sicht.zeilePx); ctx.globalAlpha = 0.95 * n.licht; ctx.fillRect(0, n.y - eins, 3, sicht.zeilePx); continue; }
    const b = n.schwarz ? Math.round(taste * SCHWARZ_BREIT) : taste;
    ctx.globalAlpha = 0.92 * n.licht; ctx.fillRect(0, n.y, b, n.h + 1);
  }
  ctx.restore();
  ctx.globalAlpha = 1;
}

/**
 * Die Übersicht des ganzen Musters als Höhenbild: eigene Noten als Linien nach Tonhöhe, die übrigen Spuren als leiser
 * Grund. Gezeichnet wird in Gerätepunkten, damit jede Linie scharf steht. `spuren` sind Einträge des Index, `eigen` die
 * Menge der bearbeiteten.
 */
export function malHoehenbild(leinwand, {index, eigen, laengeTicks, breite, hoehe}, farben) {
  const dpr = Math.min(2, globalThis.devicePixelRatio || 1), w = Math.max(16, Math.round(breite * dpr)), h = Math.max(8, Math.round(hoehe * dpr));
  leinwand.width = w; leinwand.height = h;
  const ctx = leinwand.getContext('2d');
  ctx.clearRect(0, 0, w, h);
  if (!(laengeTicks > 0)) return leinwand;
  const px = w / laengeTicks;
  // Grund: wie viel in jeder Spalte überhaupt spielt, als Gebirge von unten.
  const dichte = new Float32Array(w + 1);
  let tief = 127, hoch = 0;
  for (const [id, s] of index.spuren) for (let i = 0; i < s.anzahl; i++) {
    const a = s.start[i] * px, b = Math.max(a + 0.4, s.ende[i] * px);
    for (let x = Math.floor(a); x <= b && x < w; x++) if (x >= 0) dichte[x] += Math.min(1, Math.min(b, x + 1) - Math.max(a, x)) * s.velocity[i] / 127;
    if (eigen.has(id)) { tief = Math.min(tief, s.pitch[i]); hoch = Math.max(hoch, s.pitch[i]); }
  }
  let max = 0;
  const glatt = dichte.map((_, x) => { const v = ((dichte[x - 2] ?? 0) + 2 * (dichte[x - 1] ?? 0) + 3 * dichte[x] + 2 * (dichte[x + 1] ?? 0) + (dichte[x + 2] ?? 0)) / 9; max = Math.max(max, v); return v; });
  if (max > 0) {
    ctx.beginPath(); ctx.moveTo(0, h);
    for (let x = 0; x < w; x++) ctx.lineTo(x + 0.5, h - Math.sqrt(glatt[x] / max) * h * 0.92);
    ctx.lineTo(w, h); ctx.closePath();
    ctx.globalAlpha = farben.hell ? 0.16 : 0.14; ctx.fillStyle = farben.gedaempft; ctx.fill();
  }
  if (hoch >= tief) {
    // Mindestens sieben Zeilen, damit eine Linie aus wenigen Tönen mittig steht. Zwölf Trommelzeilen decken einander nicht an.
    const mitte = (tief + hoch) / 2, zeile = h / Math.max(7, hoch - tief + 1), dicke = Math.max(Math.round(1.6 * dpr), Math.min(Math.round(2 * dpr), Math.floor(zeile)));
    ctx.fillStyle = farben.spur;
    for (const id of eigen) {
      const s = index.spuren.get(id);
      if (!s) continue;
      for (let i = 0; i < s.anzahl; i++) {
        const x = Math.round(s.start[i] * px), y = Math.round(h / 2 - (s.pitch[i] - mitte) * zeile - dicke / 2);
        ctx.globalAlpha = 0.65 + 0.35 * s.velocity[i] / 127;
        ctx.fillRect(x, y, Math.max(1, Math.round(s.ende[i] * px) - x), dicke);
      }
    }
  }
  ctx.globalAlpha = 1;
  return leinwand;
}
