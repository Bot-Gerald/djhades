// Anzeigen, die im Lauf oft wechseln, ohne die Seite neu zu setzen.
import { legeZahl, zahlBreite } from './leinwand-wort.js';

/**
 * Ein Wort aus einer kleinen Menge: Je vorgekommenem Wort liegt eine Karte am selben Platz, sichtbar ist genau eine.
 * Der Wechsel ändert nur `visibility`; eine Karte entsteht beim ersten Gebrauch ihres Worts. Der Platz hat eine feste
 * Breite im Stylesheet, sonst wandert die Zeile.
 *
 * @param {HTMLElement} platz Element mit der Klasse `wortstapel`
 * @param {string} wort Anfangswort
 */
export function wortstapel(platz, wort = '') {
  const text = document.createElement('span'), karten = new Map();
  text.hidden = true;
  platz.append(text);
  let gezeigt = null, stand = null;
  const zeige = neu => {
    if (neu === stand) return;
    stand = neu;
    const knoten = text.firstChild;
    if (knoten && knoten.nodeType === 3 && neu) knoten.data = neu; else text.textContent = neu;
    let karte = karten.get(neu);
    if (!karte) {
      karte = document.createElement('span');
      karte.dataset.wort = neu;
      karten.set(neu, karte);
      platz.append(karte);
    }
    if (gezeigt) gezeigt.style.visibility = 'hidden';
    karte.style.visibility = 'visible';
    gezeigt = karte;
  };
  zeige(wort);
  return { zeige };
}

let zahlbilder = 0;
/**
 * Ein Text mit zu vielen Werten für einen Wortstapel (Hertz, Dezibel, die Stelle im Stück): als Bild auf einer Leinwand in der
 * Größe seines Platzes. Der Platz trägt die Klasse `zahlbild` und hat seine Maße aus dem Stylesheet; daneben steht der Text ohne
 * Kasten, damit `textContent` stimmt. Vorgelesen wird die Leinwand: Sie heißt nach diesem Text, ohne dass sich im Lauf ein
 * Merkmal ändert.
 *
 * @param {HTMLElement} platz
 * @param {{ rechts?: boolean }} [wie]
 * @returns {(satz: string, farbe: string, stand?: unknown) => void} `stand` wechselt mit dem Thema: Dann liest er die Schrift neu
 */
export function zahlBild(platz, { rechts = false } = {}) {
  const text = document.createElement('span'), leinwand = document.createElement('canvas');
  text.hidden = true;
  text.id = `zahlbild-${zahlbilder += 1}`;
  leinwand.setAttribute('role', 'img');
  leinwand.setAttribute('aria-labelledby', text.id);
  platz.append(text, leinwand);
  let g = null, b = 0, h = 0, breit = 0, hoch = 0, font = '', schriftStand = null, satz = '', farbe = '', gemalt = '';
  function male() {
    if (!b || !h || !farbe) return;
    if (!font) { const s = getComputedStyle(platz); font = `${s.fontWeight} ${s.fontSize} ${s.fontFamily}`; }
    const dpr = globalThis.devicePixelRatio || 1, marke = `${breit}|${hoch}|${font}|${farbe}|${satz}`;
    if (marke === gemalt) return;
    gemalt = marke;
    if (leinwand.width !== breit || leinwand.height !== hoch) { leinwand.width = breit; leinwand.height = hoch; }
    g ??= leinwand.getContext('2d');
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, b, h);
    legeZahl(g, font, satz, b, h, farbe, rechts);
    const braucht = rechts ? 0 : zahlBreite(font, satz);
    if (braucht > b) platz.style.minWidth = `${Math.ceil(braucht / 8) * 8}px`;
  }
  // Die Leinwand hat genau die Bildpunkte, auf denen sie liegt: Eine Zeile zu viel, und der Browser rechnet sie weich.
  const messer = new ResizeObserver(([e]) => {
    const dpr = globalThis.devicePixelRatio || 1, punkte = e.devicePixelContentBoxSize?.[0];
    b = e.contentRect.width; h = e.contentRect.height; font = '';
    breit = Math.max(1, punkte?.inlineSize ?? Math.round(b * dpr)); hoch = Math.max(1, punkte?.blockSize ?? Math.round(h * dpr));
    male();
  });
  try { messer.observe(leinwand, { box: 'device-pixel-content-box' }); } catch { messer.observe(leinwand); }
  return (neu, neueFarbe, stand = null) => {
    if (neu !== satz) { satz = neu; text.textContent = neu; }
    if (stand !== schriftStand) { schriftStand = stand; font = ''; }
    farbe = neueFarbe;
    male();
  };
}

/**
 * Stellt eine Auswahl (`<select>`) auf den Wert eines Berichts, nur wenn er neu ist. Auch auf den alten Wert gesetzt, lässt sie
 * den Browser in den fünf Sekunden nach jedem Klick alle Felder der Seite für sein Ausfüllen prüfen: 6 bis 13 ms je Mal.
 */
export const stelleWahl = (auswahl, wert) => { if (auswahl && auswahl.value !== wert) auswahl.value = wert; };

// ── Bewegen ohne neue Ebenenaufteilung
//
// `el.style.transform` je Bild teilt die ganze Seite je Bild neu in Ebenen auf, auch mit `will-change`: Der Browser prüft
// danach neu, was sich überdeckt. Gehört zum Element eine Web-Animation, nimmt er die Überdeckung einmal an und schreibt
// jede neue Lage gleich in die Ebene.

/** So weit reicht die Bahn eines Schiebers nach beiden Seiten der Null, in Pixeln. */
const WEG = 1 << 14;
const bahn = (achse, composite) => [[{ transform: `translate${achse}(${-WEG}px)` }, { transform: `translate${achse}(${WEG}px)` }], { duration: 2 * WEG, composite }];

// Eine angehaltene Web-Animation hält ihr Element fest, auch wenn es längst aus dem Dokument ist und niemand es mehr kennt: Bei
// jedem Wechsel des Stücks oder Musters blieben sonst Knoten liegen. Wer abgehängt ist, gibt seine Animationen darum her.
/** So lange nach dem Anlegen wird einmal nachgesehen, wer abgehängt ist. */
const RAEUM_MS = 4000;
const gehalten = new Set();
let raeumUhr = null;
function raeumeAuf() {
  raeumUhr = null;
  for (const h of gehalten) if (h.el.isConnected === false) h.loese();
}

/**
 * Angehaltene Web-Animationen an einem Element, eine je `[bilder, wie]`. `da()` gibt sie, wenn nötig neu angelegt, oder `null`, wo es keine
 * gibt (Modellproben ohne Browser); `steht()` sagt, ob sie gerade daliegen. `lage()` ist die Stelle des Elements als `transform`; ohne sie
 * gilt danach das Stylesheet.
 */
function bahnen(el, wege, lage = null) {
  const h = { el, a: null, loese() { gehalten.delete(h); for (const a of h.a) a.cancel(); h.a = null; if (lage) el.style.transform = lage(); } };
  const lege = () => {
    const neu = wege.map(([bilder, wie]) => el.animate?.(bilder, { fill: 'both', ...wie }));
    if (typeof neu[0]?.pause !== 'function') return null;
    for (const a of neu) a.pause();
    gehalten.add(h);
    if (raeumUhr === null) { raeumUhr = setTimeout(raeumeAuf, RAEUM_MS); raeumUhr?.unref?.(); }
    return (h.a = neu);
  };
  lege();
  return { da: () => h.a ?? lege(), steht: () => h.a !== null };
}

/**
 * Legt ein Element je Bild an eine neue Stelle. Gibt `setze(x, y)` in Pixeln zurück; `y` gilt nur mit `hoch`. Dahinter liegt
 * je Achse eine angehaltene Animation, deren Zeit der Weg ist.
 *
 * @param {HTMLElement} el Element mit eigener Ebene (`will-change: transform`)
 */
export function schieber(el, { hoch = false } = {}) {
  let altX = NaN, altY = NaN;
  const px = (v) => `${Number.isNaN(v) ? -WEG : v}px`, stil = () => hoch ? `translate(${px(altX)}, ${px(altY)})` : `translateX(${px(altX)})`;
  const b = bahnen(el, hoch ? [bahn('X', 'replace'), bahn('Y', 'add')] : [bahn('X', 'replace')], stil);
  return (x, y = 0) => {
    if (x === altX && y === altY) return;
    const neu = !b.steht(), a = b.da();
    if (a && (neu || x !== altX)) a[0].currentTime = WEG + x;
    if (a && hoch && (neu || y !== altY)) a[1].currentTime = WEG + y;
    altX = x; altY = y;
    if (!a) el.style.transform = stil();
  };
}

/** Im Schild: der Rand links und rechts, die Luft zwischen seinen zwei Teilen und wie rund seine Ecken sind. */
const SCHILD_RAND = 7, SCHILD_LUFT = 8, SCHILD_RUND = 2;
/**
 * Ein Schild am Zeiger, das in jedem Bild anders heißt und woanders steht: vorn der Wert, dahinter der Ort. Kasten und Text sind ein Bild
 * fester Größe, bewegt über `schieber`. Ein Kasten mit Text und `style.transform` wäre neben dem laufenden Stück viel teurer.
 *
 * @param {HTMLCanvasElement} leinwand mit eigener Ebene, im Stylesheet `b` mal `h` Pixel groß: Platz für das längste Schild
 * @returns {(x: number, y: number, vorn: string, hinten: string, stil: { font: string, grund: string, farbe: string, leise: string,
 * stand: unknown }, links?: boolean) => void} `x`: der linke Rand des Kastens, mit `links` der rechte; `stand` wechselt mit dem Thema
 */
export function zeigerschild(leinwand, b, h) {
  const g = leinwand.getContext('2d'), lege = schieber(leinwand, { hoch: true });
  let gemalt = '';
  return (x, y, vorn, hinten, stil, links = false) => {
    lege(links ? x - b : x, y);
    const d = globalThis.devicePixelRatio || 1, marke = `${d}|${stil.stand}|${links}|${vorn}|${hinten}`;
    if (marke === gemalt) return;
    gemalt = marke;
    if (leinwand.width !== Math.round(b * d) || leinwand.height !== Math.round(h * d)) { leinwand.width = Math.round(b * d); leinwand.height = Math.round(h * d); }
    const eins = zahlBreite(stil.font, vorn), zwei = zahlBreite(stil.font, hinten), luft = vorn && hinten ? SCHILD_LUFT : 0;
    const weit = Math.min(b, Math.ceil(2 * SCHILD_RAND + eins + luft + zwei)), ab = links ? b - weit : 0;
    g.setTransform(d, 0, 0, d, 0, 0); g.clearRect(0, 0, b, h);
    g.fillStyle = stil.grund; g.beginPath(); g.roundRect(ab, 0, weit, h, SCHILD_RUND); g.fill();
    g.setTransform(d, 0, 0, d, (ab + SCHILD_RAND) * d, 0); legeZahl(g, stil.font, vorn, eins, h, stil.farbe);
    g.setTransform(d, 0, 0, d, (ab + SCHILD_RAND + eins + luft) * d, 0); legeZahl(g, stil.font, hinten, zwei, h, stil.leise);
  };
}

/** Dasselbe für eine Länge: `setze(anteil)` von 0 bis 1 als `scaleX`. Nur an echten Elementen: An einem `::after` verliert der
 * Browser die Animation, solange es nicht im Dokument steht. */
export function strecker(el) {
  let alt = NaN;
  const stil = () => `scaleX(${(alt || 0).toFixed(4)})`, b = bahnen(el, [[[{ transform: 'scaleX(0)' }, { transform: 'scaleX(1)' }], { duration: 1000 }]], stil);
  return anteil => {
    if (anteil === alt) return;
    alt = anteil;
    const a = b.da();
    if (a) a[0].currentTime = anteil * 1000; else el.style.transform = stil();
  };
}

/**
 * Bewegt ein Element auf demselben Weg, aber nur, solange eine Hand es zieht: `setze(anteil)` legt es zwischen `von` und `bis`
 * (`transform`), `lass()` gibt die Animation her, und es gilt wieder das Stylesheet. Für Fader, von denen Dutzende nebeneinander
 * stehen: Jede stehende Animation wäre eine Ebene mehr. Nur für Verschiebungen: Eine Drehung teilt die Seite auch so in jedem Bild neu
 * auf (`drehstrich`).
 *
 * @param {HTMLElement} el
 */
export function handlage(el) {
  let a = null;
  return {
    setze(anteil, von, bis) {
      if (!a) {
        const neu = el.animate?.([{ transform: von }, { transform: bis }], { fill: 'both', duration: 1000 });
        if (typeof neu?.pause !== 'function') return;
        neu.pause();
        a = neu;
      }
      a.currentTime = Math.max(0, Math.min(1, anteil)) * 1000;
    },
    lass() { a?.cancel(); a = null; },
  };
}

/**
 * Der Strich eines Drehknopfs, solange ihn eine Hand oder eine Fahrt dreht: `setze(anteil)` malt ihn in ein kleines Bild auf der Kappe,
 * `lass()` nimmt es weg, und es gilt wieder das Stylesheet. Gedreht über `transform`, auch als Web-Animation, teilte er die ganze Seite in
 * jedem Bild neu in Ebenen auf, 5 bis 7 ms je Mal. Maße und Farbe kommen aus dem Stylesheet, einmal je Griff und neu, wenn der Knopf seine
 * Größe oder die Seite ihr Thema wechselt.
 *
 * @param {HTMLElement} strich das Element, dessen `::before` der Strich ist; mit `data-gemalt` hält das Stylesheet still
 */
export function drehstrich(strich) {
  let bild = null, g = null, mass = null, gemalt = NaN, messer = null;
  const thema = () => globalThis.document?.documentElement?.dataset?.thema;
  function lass() {
    if (!bild) return;
    messer?.disconnect(); messer = null;
    bild.remove(); bild = g = null;
    delete strich.dataset.gemalt;
  }
  return {
    setze(anteil) {
      if (bild && mass.thema !== thema()) lass();
      if (!bild) {
        const s = globalThis.getComputedStyle?.(strich, '::before'), d = strich.clientWidth;
        if (!(d > 0) || !s) return;
        bild = document.createElement('canvas'); g = bild.getContext?.('2d') ?? null;
        if (!g) { bild = null; return; }
        const dpr = globalThis.devicePixelRatio || 1;
        mass = { d, dpr, farbe: s.backgroundColor, b: parseFloat(s.width) || 2, h: parseFloat(s.height) || d * 0.36, oben: parseFloat(s.top) || 0, rund: parseFloat(s.borderTopLeftRadius) || 0, thema: thema() };
        bild.width = bild.height = Math.round(d * dpr);
        bild.setAttribute('aria-hidden', 'true');
        strich.dataset.gemalt = '';
        strich.append(bild);
        gemalt = NaN;
        if (typeof ResizeObserver === 'function') {
          messer = new ResizeObserver(([x]) => { if (Math.abs(x.contentRect.width - d) >= 1) lass(); });
          messer.observe(strich);
        }
      }
      if (anteil === gemalt) return;
      gemalt = anteil;
      const { d, dpr, farbe, b, h, oben, rund } = mass, m = d / 2 * dpr;
      g.setTransform(1, 0, 0, 1, 0, 0);
      g.clearRect(0, 0, bild.width, bild.height);
      g.translate(m, m); g.rotate((anteil * 270 - 135) * Math.PI / 180); g.scale(dpr, dpr);
      g.fillStyle = farbe;
      g.beginPath(); g.roundRect(-b / 2, oben - d / 2, b, h, rund); g.fill();
    },
    lass,
  };
}

/** So klingt ein Licht aus: Zeit in Anteilen seiner Dauer, Helligkeit. Dazwischen gerade. */
const AUSKLANG = [[0, 1], [0.12, 0.76], [0.3, 0.47], [0.55, 0.19], [0.8, 0.04], [1, 0]];
/** So lange läuft ein Licht dunkel weiter, und so lange nach dem letzten Blitz hält es an. */
const DUNKEL_MS = 3_600_000, LICHT_RUHT_MS = 2000;

/**
 * Ein Licht, das aufblitzt und in `dauer` ms ausklingt, so oft man will: `blitz(hoehe)` von 0 bis 1. Anfang und Ende einer Web-Animation
 * teilen die ganze Seite neu in Ebenen auf, 5 bis 7 ms je Mal. Darum läuft hier eine einzige, nach dem Ausklingen dunkel weiter, und ein
 * Blitz stellt nur ihre Zeit. Schlägt nichts mehr, hält sie an.
 */
export function leuchte(el, dauer) {
  const b = bahnen(el, [[[...AUSKLANG.map(([zeit, hell]) => ({ opacity: hell, offset: zeit * dauer / DUNKEL_MS })), { opacity: 0, offset: 1 }], { duration: DUNKEL_MS }]]);
  let zuletzt = 0, uhr = null;
  const ruhe = () => {
    const seit = performance.now() - zuletzt;
    if (seit < LICHT_RUHT_MS) { uhr = setTimeout(ruhe, LICHT_RUHT_MS - seit + 20); uhr?.unref?.(); return; }
    uhr = null;
    if (b.steht()) b.da()[0].pause();
  };
  // Angelegt liegt es am hellen Anfang.
  if (b.steht()) b.da()[0].currentTime = dauer;
  return {
    blitz(hoehe) {
      const h = Math.max(0, Math.min(1, hoehe)), i = AUSKLANG.findIndex(([, hell]) => hell <= h), [z1, h1] = AUSKLANG[i], [z0, h0] = AUSKLANG[Math.max(0, i - 1)];
      const a = b.da()?.[0];
      if (!a) return;
      // Ein leiser Schlag beginnt dort, wo der Verlauf so hell ist wie er.
      a.currentTime = dauer * (h0 === h1 ? z1 : z0 + (z1 - z0) * (h0 - h) / (h0 - h1));
      a.play();
      zuletzt = performance.now();
      if (uhr === null) { uhr = setTimeout(ruhe, LICHT_RUHT_MS); uhr?.unref?.(); }
    },
  };
}

/** Ein Läufer wird erst neu gestellt, wenn er so weit neben seinem Soll liegt. */
const SPIEL_PX = 1;
/** Sein Tempo gilt nach so vielen Millisekunden gleichmäßigen Laufs; schneller als `HOECHSTENS` Pixel je ms ist ein Sprung. */
const MESSEN_MS = 180, HOECHSTENS = 6;

/**
 * Ein Zeiger, der gleichmäßig wandert (Abspielkopf). Er läuft zwischen den Bildern von selbst weiter, auf dem Faden, der die
 * Ebenen zusammensetzt: Tauscht der Hauptfaden gerade ein Muster oder sichert er ein Projekt, bleibt der Kopf trotzdem nicht
 * stehen. `setze(x)` nennt je Bild sein Soll, `halte()` hält ihn an (verborgen oder im Stand).
 */
export function laeufer(el) {
  let frei = false, tempo = 0, ankerX = NaN, ankerZeit = 0, soll = -WEG;
  const b = bahnen(el, [bahn('X', 'replace')], () => `translateX(${soll}px)`);
  if (!b.steht()) return { setze: schieber(el), halte() {} };
  function halte() { if (frei && b.steht()) b.da()[0].pause(); frei = false; ankerX = NaN; }
  return {
    halte,
    setze(x) {
      if (!b.steht()) halte();
      const a = b.da()[0], stelle = (stand) => { a.currentTime = WEG + stand; };
      soll = x;
      const jetzt = performance.now(), seit = jetzt - ankerZeit, weg = x - ankerX;
      // Das Soll gilt für diesen Augenblick, die Animation rechnet vom Anfang des Bilds.
      const spaet = Math.max(0, Math.min(50, jetzt - (globalThis.document?.timeline?.currentTime ?? jetzt)));
      if (!(weg >= 0 && weg <= seit * HOECHSTENS + SPIEL_PX && seit < 1000)) { ankerX = x; ankerZeit = jetzt; }
      else if (seit >= MESSEN_MS) {
        const neu = weg / seit;
        ankerX = x; ankerZeit = jetzt;
        if (!(neu > 0)) { if (frei) { frei = false; a.pause(); } }
        else if (!frei || Math.abs(neu / tempo - 1) > 0.01) {
          tempo = neu; a.playbackRate = tempo; stelle(x - tempo * spaet);
          if (!frei) { frei = true; a.play(); }
          return;
        }
      }
      if (!frei) stelle(x);
      else if (Math.abs(a.currentTime - WEG - (x - tempo * spaet)) > SPIEL_PX) stelle(x - tempo * spaet);
    },
  };
}
