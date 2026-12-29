// Das kleine Wellenbild in jeder Zeile der Bibliothek: Man sieht einem Titel an, wo er dicht ist und wo er Luft holt, bevor man
// ihn lädt.
//
// Je Titel 96 Spalten mit drei Bändern, einmal aus der ganzen Welle gerechnet und im Browser gemerkt.

import { hole } from './wellenform.js';
import { token } from './websocket.js';

const SCHLUESSEL = 'hades-zeilenwellen';
export const SPALTEN = 96;
const HOECHSTENS = 800;
const PAUSE_MS = 250;

/** @type {Map<string, string>|null} */
let gemerkt = null;
const gescheitert = new Set();
/** @type {Map<string, HTMLCanvasElement>} */
const wartend = new Map();
let holt = false, sichern = 0, spielt = () => false, farben = null, farbenFuer = '';

function lies() {
  if (gemerkt) return gemerkt;
  gemerkt = new Map();
  try { for (const [p, w] of Object.entries(JSON.parse(localStorage.getItem(SCHLUESSEL) || '{}'))) if (typeof w === 'string') gemerkt.set(p, w); } catch { /* ohne Speicher gilt das Bild für diese Sitzung */ }
  return gemerkt;
}

/** Sagt dem Modul, woran es erkennt, dass gespielt wird. */
export function zeilenwellenRuhen(fn) { spielt = fn; }

/**
 * Drei Bänder in `SPALTEN` Spalten, als Text. Mittel und Spitze je zur Hälfte: Reine Spitzen machen aus jedem Titel einen Balken.
 * @param {{werte: Uint8Array, buckets: number}} daten
 */
export function zeilenwelle(daten) {
  if (!daten?.buckets) return '';
  const roh = new Float32Array(SPALTEN * 3);
  for (let x = 0; x < SPALTEN; x++) {
    const a = Math.floor((x * daten.buckets) / SPALTEN), b = Math.max(a + 1, Math.floor(((x + 1) * daten.buckets) / SPALTEN));
    for (let k = 0; k < 3; k++) {
      let summe = 0, spitze = 0;
      for (let i = a; i < b; i++) { const v = Math.exp((daten.werte[i * 4 + 1 + k] / 255 - 1) * 3.3); summe += v; if (v > spitze) spitze = v; }
      roh[x * 3 + k] = (summe / (b - a) + spitze) / 2;
    }
  }
  const gross = Math.max(0.05, ...roh.map((v, i) => v * [1, 0.8, 0.52][i % 3]));
  let text = '';
  for (const v of roh) text += String.fromCharCode(48 + Math.round(Math.min(1, v / gross) * 63));
  return text;
}

function zeichne(leinwand, welle) {
  const g = leinwand.getContext('2d');
  if (!g) return;
  const { width: b, height: h } = leinwand, thema = document.documentElement.dataset.thema ?? '';
  if (!farben || farbenFuer !== thema) {
    const stil = getComputedStyle(document.documentElement), wert = (n, ersatz) => stil.getPropertyValue(n).trim() || ersatz;
    farben = [wert('--zeilenwelle-tief', '#3d6fe0'), wert('--zeilenwelle-mitte', '#e8893a'), wert('--zeilenwelle-hoch', '#efe6d6')];
    farbenFuer = thema;
  }
  g.clearRect(0, 0, b, h);
  const breite = b / SPALTEN;
  for (let k = 0; k < 3; k++) {
    g.fillStyle = farben[k];
    g.globalAlpha = [0.85, 0.9, 1][k];
    g.beginPath(); g.moveTo(0, h);
    for (let x = 0; x < SPALTEN; x++) g.lineTo((x + 0.5) * breite, h - Math.max(0.5, ((welle.charCodeAt(x * 3 + k) - 48) / 63) * [1, 0.8, 0.52][k] * (h - 1)));
    g.lineTo(b, h); g.closePath(); g.fill();
  }
  g.globalAlpha = 1;
  leinwand.dataset.da = 'true';
}

function weiter() {
  if (holt || !wartend.size) return;
  holt = true;
  setTimeout(async () => {
    try {
      if (spielt() || document.hidden) return;
      let pfad = null;
      for (const [p, l] of wartend) { if (l.isConnected && l.clientWidth > 0) { pfad = p; break; } wartend.delete(p); }
      if (!pfad) return;
      const leinwand = wartend.get(pfad); wartend.delete(pfad);
      try {
        const welle = zeilenwelle(await hole('/wellenform-datei?pfad=' + encodeURIComponent(pfad) + '&token=' + encodeURIComponent(token())));
        if (!welle) return;
        lies().set(pfad, welle);
        if (gemerkt.size > HOECHSTENS) gemerkt.delete(gemerkt.keys().next().value);
        if (leinwand?.isConnected) zeichne(leinwand, welle);
        clearTimeout(sichern);
        sichern = setTimeout(() => { try { localStorage.setItem(SCHLUESSEL, JSON.stringify(Object.fromEntries(gemerkt))); } catch { /* voll oder gesperrt */ } }, 1500);
      } catch { gescheitert.add(pfad); }
    } finally {
      holt = false;
      if (wartend.size) setTimeout(weiter, spielt() || document.hidden ? 4000 : 0);
    }
  }, PAUSE_MS);
}

/** Die Leinwand für eine Zeile; gezeichnet, sobald die Welle da ist. `hoehe` ist ihre Höhe im Stil. */
export function baueZeilenwelle(pfad, hoehe = 20) {
  const leinwand = document.createElement('canvas'), dichte = Math.min(2, window.devicePixelRatio || 1);
  leinwand.className = 'bib-welle';
  leinwand.setAttribute('aria-hidden', 'true');
  leinwand.width = Math.round(SPALTEN * dichte); leinwand.height = Math.round(hoehe * dichte);
  const welle = pfad ? lies().get(pfad) : '';
  if (welle) zeichne(leinwand, welle);
  else if (pfad && !gescheitert.has(pfad)) { wartend.set(pfad, leinwand); weiter(); }
  return leinwand;
}
