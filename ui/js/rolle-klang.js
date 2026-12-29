// Das Live-Spektrum neben der Klaviatur der Notenrolle.
//
// Gemessen wird die bearbeitete Spur (`abgriff.js`), gezeichnet auf den Tonzeilen: Die Grundschwingung einer Note liegt genau
// neben ihrer Taste, die Obertöne darüber auf ihren eigenen Tönen.
import { BAENDER, abonniere } from './abgriff.js';
import { abgriffVonSpur } from './geraet-regler.js';
import { legeWort } from './leinwand-wort.js';
import { zoneVon } from './pegel.js';
import { sichtVon } from './sicht-melder.js';

const SCHRIFT = '11px Bahnschrift, "Segoe UI", sans-serif', ZAHL = '13px Bahnschrift, "Segoe UI", sans-serif';
/** Unter dieser Schwelle ist die Fläche leer; oben steht 0 dBFS. */
const TIEF_DB = -84;
/** Ein Band fällt um 48 dB je Sekunde zurück, damit das Bild ruhig steht. */
const FALL_DB = 48;
const LINEAL = 24;
/** Abstand der Stützstellen der Kurve in px. */
const SCHRITT = 1.5;

/** Lage einer Frequenz unter den 160 Bändern; außerhalb 20 Hz bis 20 kHz `-1`. */
export function bandLage(hz) {
  const i = Math.log10(hz / 20) / 3 * BAENDER - 0.5;
  return i < -0.5 || i > BAENDER - 0.5 ? -1 : Math.max(0, Math.min(BAENDER - 1, i));
}

/**
 * @param {HTMLElement} platz die Spalte links der Rolle
 * @param {{ rolle: any, flaeche: HTMLElement, bahnen: HTMLElement[], projekt: () => any, spur: () => string | null }} h `bahnen`
 *   stehen unter der Rolle, eine davon ist zu sehen: Neben ihr steht der Pegel
 */
export function erstelleRollenklang(platz, { rolle, flaeche, bahnen, projekt, spur }) {
  const [unten, oben] = [0, 1].map(() => { const e = document.createElement('canvas'); e.className = 'seq-rolle-klang'; e.setAttribute('aria-hidden', 'true'); return e; });
  platz.append(unten, oben);
  const g = unten.getContext('2d'), c = oben.getContext('2d'), band = new Float32Array(BAENDER).fill(-96);
  let ab = null, adresse = '', b = 0, h = 0, d = 1, lage = null, zuletzt = 0, spitze = -96, halt = -96, haltBis = 0, farben = null, ruht = true;
  /** Ausschnitt des Grundbilds und zu jeder Stützstelle der Kurve ihre Lage unter den Bändern. */
  let grundStand = '', lagen = new Float32Array(0), massStand = '';
  /** Der Ton, der gerade klingt, als Tonnummer mit Nachkommastellen, und wie laut er steht. NaN: keiner. */
  let tonLage = NaN, tonStaerke = 0;

  function messe() {
    const r = platz.getBoundingClientRect(), f = flaeche.getBoundingClientRect(), alle = bahnen.map((e) => e.getBoundingClientRect()), v = alle.find((e) => e.height) ?? alle[0];
    const neu = { oben: f.top - r.top, hoehe: f.height, bahnOben: v.height ? v.top - r.top : 0, bahnHoehe: v.height };
    // Drei Beobachtete melden sich, oft mit demselben Stand: Nur ein neuer legt die Leinwände neu an.
    const stand = [window.devicePixelRatio, Math.round(r.width), Math.round(r.height), ...Object.values(neu)].join();
    if (stand === massStand) return;
    massStand = stand; lage = neu;
    d = Math.min(2, window.devicePixelRatio || 1); b = Math.round(r.width); h = Math.round(r.height);
    for (const e of [unten, oben]) { e.width = Math.max(1, b * d); e.height = Math.max(1, h * d); e.style.width = `${b}px`; e.style.height = `${h}px`; }
    grundStand = ''; zeichne();
  }
  function lese() {
    const st = getComputedStyle(platz), f = (name, sonst) => st.getPropertyValue(name).trim() || sonst;
    farben = { tinte: '222, 216, 200', wort: '#8f8b81', glas: f('--display', '#0c0c0b'), jetzt: f('--display-live', '#e6a23c'), rot: f('--display-schlecht', '#dc5a4e') };
  }
  const t = (a) => `rgba(${farben.tinte}, ${a})`;
  const masse = () => ({ y0: lage.oben + LINEAL, ende: lage.oben + lage.hoehe, rand: b - 1, voll: b - 14 });

  /** Skala, Tonraster und die Zuordnung der Bänder, nur für einen neuen Ausschnitt. */
  function grund() {
    const s = rolle.sicht(), trommel = rolle.ansicht() === 'trommel', stand = s ? `${trommel} ${s.oben} ${s.hoehe} ${s.zeilePx}` : 'leer';
    if (stand === grundStand) return;
    grundStand = stand;
    const { y0, ende, rand, voll } = masse();
    g.setTransform(d, 0, 0, d, 0, 0); g.clearRect(0, 0, b, h);
    // Glas wie an den Geräten, vom Lineal bis unter die Anschläge.
    const tief = lage.bahnHoehe > 20 ? lage.bahnOben + lage.bahnHoehe : ende;
    g.fillStyle = farben.glas; g.beginPath(); g.roundRect(4, lage.oben, b - 5, tief - lage.oben, 2); g.fill();
    // Die Skala, aufgedruckt: 0 dB liegt links, die Stille an den Tasten.
    g.textBaseline = 'middle'; g.textAlign = 'center';
    for (const db of [-72, -48, -24, 0]) {
      const x = Math.round(rand - (db - TIEF_DB) / -TIEF_DB * voll);
      g.fillStyle = t(0.07); g.fillRect(x, y0, 1, ende - y0);
      g.fillStyle = farben.wort; legeWort(g, SCHRIFT, db ? String(db).replace('-', '−') : '0 dB', Math.max(22, x), lage.oben + LINEAL / 2 + 1);
    }
    if (!s) { lagen = new Float32Array(0); return; }
    if (trommel) {
      g.textAlign = 'left';
      for (const [f, wort] of [[100, '100'], [1000, '1k'], [10000, '10k']]) {
        const y = Math.round(ende - Math.log10(f / 20) / 3 * (ende - y0));
        g.fillStyle = t(0.07); g.fillRect(0, y, rand, 1); g.fillStyle = farben.wort; legeWort(g, SCHRIFT, wort, 9, y - 7);
      }
    } else for (let p = Math.ceil((s.oben - s.hoehe / s.zeilePx) / 12) * 12; p <= s.oben; p += 12) { g.fillStyle = t(0.09); g.fillRect(0, Math.round(y0 + (s.oben - p) * s.zeilePx), rand, 1); }
    const hz = trommel ? (y) => 20 * 10 ** (3 * (1 - y / Math.max(1, ende - y0))) : (y) => 440 * 2 ** ((s.oben - 0.5 - y / s.zeilePx - 69) / 12);
    lagen = Float32Array.from({ length: Math.max(0, Math.floor((ende - y0) / SCHRITT) + 1) }, (_, i) => bandLage(hz(i * SCHRITT)));
    if (lage.bahnHoehe > 20) { g.fillStyle = t(0.12); g.fillRect(52, lage.bahnOben + lage.bahnHoehe / 2 - 2, b - 64, 4); }
  }
  function zeichne() {
    if (!b || !lage) return;
    if (!farben) lese();
    grund();
    const { y0, ende, rand, voll } = masse();
    c.setTransform(d, 0, 0, d, 0, 0); c.clearRect(0, 0, b, h);
    if (!ruht && lagen.length) {
      const p = new Path2D(); p.moveTo(rand, y0);
      for (let k = 0; k < lagen.length; k += 1) {
        const i = lagen[k];
        let db = -96;
        if (i >= 0) { const a = Math.floor(i), z = Math.min(BAENDER - 1, a + 1); db = band[a] + (band[z] - band[a]) * (i - a); }
        p.lineTo(rand - Math.max(0, Math.min(1, (db - TIEF_DB) / -TIEF_DB)) * voll, y0 + k * SCHRITT);
      }
      p.lineTo(rand, ende);
      c.fillStyle = t(0.13); c.fill(p); c.strokeStyle = t(0.86); c.lineWidth = 1; c.lineJoin = 'round'; c.stroke(p);
    }
    if (!ruht && tonLage === tonLage && rolle.ansicht() !== 'trommel') {
      const s = rolle.sicht(), y = s ? y0 + (s.oben - 0.5 - tonLage) * s.zeilePx : NaN;
      if (y >= y0 && y <= ende) {
        c.globalAlpha = 0.4 + 0.6 * tonStaerke; c.fillStyle = farben.jetzt; c.fillRect(6, y - 0.75, rand - 12, 1.5);
        c.beginPath(); c.moveTo(rand, y); c.lineTo(rand - 7, y - 4); c.lineTo(rand - 7, y + 4); c.fill(); c.globalAlpha = 1;
      }
    }
    // Der Pegel der Spur neben den Anschlägen: Zahl und Balken, die Spitze steht kurz.
    if (lage.bahnHoehe > 20) {
      const my = lage.bahnOben + lage.bahnHoehe / 2, weite = b - 64, anteil = (db) => Math.max(0, Math.min(1, (db + 60) / 60));
      legeWort(c, ZAHL, halt > -90 ? halt.toFixed(1).replace('-', '−').replace('.', ',') : '−∞', 9, my + 0.5, t(ruht ? 0.42 : 0.95), 'left', 'middle');
      c.fillStyle = t(0.8); c.fillRect(52, my - 2, weite * anteil(spitze), 4);
      if (halt > -60) { c.fillStyle = { gut: t(1), warn: farben.jetzt, rot: farben.rot }[zoneVon(halt)]; c.fillRect(52 + weite * anteil(halt) - 1, my - 4, 2, 8); }
    }
  }
  function nimm(bild) {
    const jetzt = performance.now(), dt = Math.min(0.2, (jetzt - zuletzt) / 1000); zuletzt = jetzt;
    let laut = -96;
    for (let i = 0; i < BAENDER; i++) { const v = bild.da ? bild.spektrum[i] / 255 * 96 - 96 : -96; band[i] = Math.max(v, band[i] - FALL_DB * dt); laut = Math.max(laut, band[i]); }
    const s = bild.da ? Math.max(bild.spitzeL, bild.spitzeR) : -120;
    spitze = Math.max(s, spitze - FALL_DB * dt);
    if (s >= halt || jetzt > haltBis) { halt = Math.max(s, jetzt > haltBis ? spitze : halt); haltBis = jetzt + 1200; }
    const innen = bild.da ? bild.innen : null, klingt = innen?.tonHz > 0 && innen.huelle > 0.02;
    tonLage = klingt ? 69 + 12 * Math.log2(innen.tonHz / 440) : NaN; tonStaerke = klingt ? Math.min(1, innen.huelle) : 0;
    const still = laut <= TIEF_DB && spitze <= -90;
    if (still && ruht) return;
    ruht = still; zeichne();
  }
  function binde() {
    const q = zuSehen && b && h ? abgriffVonSpur(projekt(), spur()) : null, neu = q ? JSON.stringify(q) : '';
    if (neu === adresse) return;
    adresse = neu; ab?.(); ab = null; band.fill(-96); spitze = halt = -96; ruht = true; tonLage = NaN;
    if (q) ab = abonniere(q, nimm, { bilder: 60, ausklang: true });
    zeichne();
  }
  /** Verborgen hört die Spalte nichts, auch wenn sie in der Vorarbeit schon ihr Maß hat. */
  const imBlick = sichtVon(oben, platz, (ja) => { if (ja !== zuSehen) { zuSehen = ja; binde(); } });
  let zuSehen = !imBlick.schlaeft;
  const groesse = new ResizeObserver(() => { messe(); binde(); });
  for (const x of [platz, flaeche, ...bahnen]) groesse.observe(x);
  const thema = new MutationObserver(() => { farben = null; grundStand = ''; zeichne(); });
  thema.observe(document.documentElement, { attributes: true, attributeFilter: ['data-thema'] });
  return { binde, /** Die Rolle hat sich bewegt: Das Bild folgt ihr sofort. */ bewegt: zeichne, weg() { ab?.(); ab = null; imBlick.weg(); groesse.disconnect(); thema.disconnect(); } };
}
