import { quellenAbruf, quellenCacheSchluessel, quelleAntwort, quelleBesitzGilt } from './quellen-fassung.js';
import { liesAusschnitt, zeichneSpalten } from './schnitt-welle.js';
import { farbe as spektrumFarbe, lies as spektrumLesen } from './schnitt-spektrum.js';
import { clipDehnung } from './schnitt-modell.js';
import { warpQuelleBei } from './schnitt-warp-modell.js';
import {
  vergleichAntwortAktuell, vergleichPlan, vergleichSchluessel, vergleichXBeiTakt, vergleichZielStueck,
} from './schnitt-vergleich-modell.js';

const SPK_MAX = 512;
const SPEKTRUM_ZEILEN = 96;
const el = {};
let haken = null;
let generation = 0;
let schluessel = '';
let abbruch = null;
let modus = 'welle';
let kopfTakt = null;
const bilder = new Map();

function merker(key, wert) {
  bilder.delete(key);
  bilder.set(key, wert);
  while (bilder.size > 12) bilder.delete(bilder.keys().next().value);
}

function vorigerAuftragAbbrechen() {
  generation += 1;
  abbruch?.abort();
  abbruch = null;
}

function beschrifteAuswahl(clips) {
  const n = clips.length;
  el.auswahl.textContent = n === 1 ? '1 Clip gewählt' : `${n} Clips gewählt`;
}

export function ruesteVergleich(anschluss) {
  haken = anschluss;
  el.feld = document.getElementById('schnitt-vergleich');
  el.auswahl = document.getElementById('schnitt-vergleich-auswahl');
  el.stand = document.getElementById('schnitt-vergleich-stand');
  el.kopf = document.getElementById('schnitt-vergleich-kopf');
  el.achse = document.getElementById('schnitt-vergleich-achse');
  el.kopfBild = document.getElementById('schnitt-vergleich-kopf-bild');
  el.kopfMarke = document.getElementById('schnitt-vergleich-kopf-marke');
  el.zeilen = document.getElementById('schnitt-vergleich-zeilen');
  el.welle = document.getElementById('schnitt-vergleich-welle');
  el.spektrum = document.getElementById('schnitt-vergleich-spektrum');
  if (!el.feld || !el.zeilen) return;
  el.feld.addEventListener('toggle', auffrischen);
  el.welle?.addEventListener('click', () => setzeModus('welle'));
  el.spektrum?.addEventListener('click', () => setzeModus('spektrum'));
  window.addEventListener('resize', auffrischen);
  if (typeof ResizeObserver === 'function') new ResizeObserver(auffrischen).observe(el.feld);
  auffrischen();
}

function setzeModus(wert) {
  if (modus === wert) return;
  modus = wert;
  el.welle?.setAttribute('aria-pressed', String(modus === 'welle'));
  el.spektrum?.setAttribute('aria-pressed', String(modus === 'spektrum'));
  schluessel = '';
  auffrischen();
}

export function vergleichAuffrischen() {
  auffrischen();
}

export function vergleichVerwerfen() {
  if (!el.feld?.open) return;
  vorigerAuftragAbbrechen();
  schluessel = '';
  el.zeilen?.replaceChildren();
  const g = el.kopf?.querySelector('canvas')?.getContext('2d');
  if (g) { g.setTransform(1, 0, 0, 1, 0, 0); g.clearRect(0, 0, g.canvas.width, g.canvas.height); }
  const kopfG = el.kopfMarke?.getContext('2d');
  if (kopfG) { kopfG.setTransform(1, 0, 0, 1, 0, 0); kopfG.clearRect(0, 0, kopfG.canvas.width, kopfG.canvas.height); }
  if (el.stand) el.stand.textContent = 'Zeitfenster wird aktualisiert.';
}

export function vergleichKopfSetzen(takt) {
  kopfTakt = Number.isFinite(takt) ? takt : null;
  if (!el.feld?.open || !el.kopfMarke || el.kopf.hidden) return;
  zeichneKopfMarke(el.kopfMarke, kopfTakt, fensterAusPlan);
}

function auffrischen() {
  if (!el.feld || !haken) return;
  const stand = haken.zustand();
  kopfTakt = Number.isFinite(stand?.kopfTakt) ? stand.kopfTakt : null;
  const clips = Array.isArray(stand?.clips) ? stand.clips : [];
  beschrifteAuswahl(clips);
  if (!el.feld.open) {
    vorigerAuftragAbbrechen();
    schluessel = '';
    return;
  }
  const fenster = haken.fenster();
  const plan = vergleichPlan({ clips, tempo: stand.tempo, ...fenster });
  if (!plan.ok) {
    vorigerAuftragAbbrechen();
    schluessel = '';
    el.kopf.hidden = true;
    el.zeilen.replaceChildren();
    el.stand.textContent = plan.grund;
    return;
  }
  const key = vergleichSchluessel({ projekt: stand.projekt, modus, plan });
  if (key === schluessel) return;
  vorigerAuftragAbbrechen();
  schluessel = key;
  const auftrag = { generation, schluessel: key, controller: new AbortController() };
  abbruch = auftrag.controller;
  const aktuelle = () => vergleichAntwortAktuell(auftrag, { generation, schluessel });
  el.kopf.hidden = false;
  el.zeilen.replaceChildren();
  fensterAusPlan = plan.fenster;
  zeichneKopf(plan, el.kopfBild);
  zeichneKopfMarke(el.kopfMarke, kopfTakt, plan.fenster);
  const ansichten = plan.zeilen.map((zeile) => baueZeile(zeile, plan, aktuelle));
  el.zeilen.replaceChildren(...ansichten.map((a) => a.element));
  const sichtbare = plan.zeilen.filter((z) => !z.fehler && !z.ausserhalb);
  if (!sichtbare.length) {
    el.stand.textContent = plan.zeilen.some(z => z.fehler)
      ? 'Mindestens eine Zeile kann nicht abgebildet werden; der Grund steht an der Clipzeile.'
      : 'Keiner der ausgewaehlten Clips liegt im sichtbaren Taktbereich.';
    return;
  }
  el.stand.textContent = modus === 'welle' ? 'Wellenformen werden fuer denselben Projekttakt geladen.'
    : 'Spektren werden je Clip auf denselben Projekttakt abgebildet.';
  for (const ansicht of ansichten) if (ansicht.laden) ansicht.laden(auftrag, aktuelle);
}

function baueZeile(zeile, plan, aktuelle) {
  const element = document.createElement('div');
  element.className = 'schnitt-vergleich-zeile';
  const clip = zeile.clip;
  element.dataset.farbe = String(Math.max(0, Math.min(7, Number(clip?.farbe) || 0)));
  const titel = document.createElement('span');
  titel.className = 'schnitt-vergleich-titel';
  titel.textContent = `${clip?.name || 'Clip'} · ${clip?.spurName || 'Spur'}`;
  const bild = document.createElement('canvas');
  bild.className = 'schnitt-vergleich-bild';
  bild.setAttribute('aria-hidden', 'true');
  const status = document.createElement('span');
  status.className = 'schnitt-vergleich-zeilenstand';
  status.setAttribute('role', 'status');
  element.append(titel, bild, status);
  if (zeile.fehler) {
    status.textContent = zeile.fehler;
    return { element };
  }
  if (zeile.ausserhalb) {
    status.textContent = 'Ausserhalb des sichtbaren Taktbereichs';
    return { element };
  }
  if (!clip.pfad) {
    status.textContent = 'Keine lesbare Quelle';
    return { element };
  }
  status.textContent = 'Wird geladen';
  return { element, laden: (auftrag, aktuell) => ladeZeile(zeile, plan, bild, status, auftrag, aktuell) };
}

function bildSchluessel(zeile) {
  const cache = quellenCacheSchluessel(zeile.clip.pfad);
  return JSON.stringify([modus, cache, zeile.quelleVonS.toFixed(6), zeile.quelleBisS.toFixed(6), zeile.spalten]);
}

let fensterAusPlan = null;

async function ladeZeile(zeile, plan, canvas, status, auftrag, aktuell) {
  const cacheKey = bildSchluessel(zeile);
  const alt = bilder.get(cacheKey);
  if (alt) {
    if (aktuell()) requestAnimationFrame(() => {
      if (!aktuell()) return;
      zeichneZeile(canvas, zeile, plan, alt);
      status.textContent = '';
    });
    return;
  }
  const besitz = quellenAbruf(zeile.clip.pfad);
  const url = new URL(modus === 'welle' ? '/wellen-ausschnitt' : '/spektrogramm', location.href);
  url.searchParams.set('pfad', zeile.clip.pfad);
  url.searchParams.set('von_s', String(Math.max(0, zeile.quelleVonS)));
  url.searchParams.set('bis_s', String(Math.max(zeile.quelleVonS + 0.001, zeile.quelleBisS)));
  url.searchParams.set('spalten', String(modus === 'welle' ? zeile.spalten : Math.min(SPK_MAX, zeile.spalten)));
  url.searchParams.set('token', haken.token());
  if (modus === 'spektrum') url.searchParams.set('zeilen', String(SPEKTRUM_ZEILEN));
  try {
    const antwort = await fetch(url, { cache: 'no-cache', signal: auftrag.controller.signal });
    if (!antwort.ok) throw new Error(`${antwort.status} ${await antwort.text()}`);
    const puffer = await antwort.arrayBuffer();
    if (!quelleAntwort(besitz, antwort)) throw new Error('Die Quellenfassung hat sich waehrend des Ladens geaendert.');
    if (!aktuell() || !quelleBesitzGilt(besitz)) return;
    const gelesen = modus === 'welle' ? liesAusschnitt(puffer) : spektrumLesen(puffer);
    if (!gelesen) throw new Error('Die Engine lieferte ein unbekanntes Bildformat.');
    merker(cacheKey, gelesen);
    zeichneZeile(canvas, zeile, plan, gelesen);
    status.textContent = '';
  } catch (fehler) {
    if (auftrag.controller.signal.aborted || !aktuell()) return;
    status.textContent = `Nicht geladen: ${fehler.message || 'Lesefehler'}`;
  }
}

function stelleCanvas(canvas, breite, hoehe) {
  const dpr = Math.min(2, window.devicePixelRatio || 1);
  const w = Math.max(1, Math.round(breite * dpr));
  const h = Math.max(1, Math.round(hoehe * dpr));
  if (canvas.width !== w || canvas.height !== h) {
    canvas.width = w;
    canvas.height = h;
  }
  const g = canvas.getContext('2d');
  g.setTransform(dpr, 0, 0, dpr, 0, 0);
  return { g, dpr, w: canvas.clientWidth || breite, h: canvas.clientHeight || hoehe };
}

function zeichneKopf(plan, canvas) {
  if (!canvas) return;
  const { g, w, h } = stelleCanvas(canvas, canvas.clientWidth || plan.fenster.breite, 28);
  const grund = plan.fenster.von;
  g.clearRect(0, 0, w, h);
  g.font = '11px system-ui, sans-serif';
  g.textBaseline = 'middle';
  const ersterSchlag = Math.ceil(grund * 4);
  const letzterSchlag = Math.floor(plan.fenster.bis * 4);
  for (let s = ersterSchlag; s <= letzterSchlag; s += 1) {
    const takt = s / 4;
    const x = vergleichXBeiTakt(takt, plan.fenster, w);
    const haupt = s % 4 === 0;
    g.strokeStyle = haupt ? 'rgb(255 255 255 / .55)' : 'rgb(255 255 255 / .18)';
    g.beginPath(); g.moveTo(x + .5, 0); g.lineTo(x + .5, h); g.stroke();
    if (haupt) {
      g.fillStyle = 'rgb(255 255 255 / .82)';
      g.fillText(`Takt ${Math.floor(takt) + 1}`, x + 4, h / 2);
    }
  }
}

function zeichneKopfMarke(canvas, takt, fenster) {
  if (!canvas || !fenster) return;
  const { g, w, h } = stelleCanvas(canvas, canvas.clientWidth || fenster.breite, 28);
  g.clearRect(0, 0, w, h);
  if (!Number.isFinite(takt)) return;
  const x = vergleichXBeiTakt(takt, fenster, w);
  if (x === null || x < 0 || x > w) return;
  const ton = getComputedStyle(canvas).getPropertyValue('--display-live').trim();
  g.strokeStyle = ton;
  g.lineWidth = 1;
  g.beginPath(); g.moveTo(x, 0); g.lineTo(x, h); g.stroke();
  g.fillStyle = ton;
  g.beginPath(); g.moveTo(x - 4, 0); g.lineTo(x + 4, 0); g.lineTo(x, 5); g.closePath(); g.fill();
}

function zeichneZeile(canvas, zeile, plan, daten) {
  const { g, w, h } = stelleCanvas(canvas, zeile.fensterBreite, 54);
  g.clearRect(0, 0, w, h);
  g.fillStyle = 'rgb(255 255 255 / .035)';
  g.fillRect(0, 0, w, h);
  if (modus === 'welle') {
    const skala = w / zeile.fensterBreite;
    const farbton = getComputedStyle(canvas.parentElement).getPropertyValue('--vergleich-farbe').trim() || 'rgb(216 210 195)';
    g.save();
    g.beginPath();
    g.rect(zeile.zielX * skala, 0, zeile.zielBreite * skala, h);
    g.clip();
    for (const s of zeile.stuecke) {
      const qVon = zeile.quelleVonS + (s.quelleX / zeile.fensterBreite) * (zeile.quelleBisS - zeile.quelleVonS);
      const qBis = zeile.quelleVonS + ((s.quelleX + s.quelleBreite) / zeile.fensterBreite) * (zeile.quelleBisS - zeile.quelleVonS);
      const ziel = vergleichZielStueck(zeile, s, w);
      const x = ziel.x, breite = Math.max(1, ziel.breite);
      g.save(); g.beginPath(); g.rect(x, 0, breite, h); g.clip(); g.translate(x, 0);
      zeichneSpalten(g, daten, { breite, hoehe: h, vonS: qVon, bisS: qBis,
        huelle: farbton, kern: farbton });
      g.restore();
    }
    g.restore();
  } else {
    const image = g.createImageData(w, h);
    const max = Math.max(1, daten.spalten - 1);
    const minS = zeile.quelleVonS, spanS = Math.max(.001, zeile.quelleBisS - minS);
    const tempo = haken.zustand().tempo;
    const skala = w / zeile.fensterBreite;
    const zielVon = zeile.zielX * skala;
    const zielBis = (zeile.zielX + zeile.zielBreite) * skala;
    for (let x = 0; x < w; x += 1) {
      if (x < zielVon || x >= zielBis) continue;
      const takt = plan.fenster.von + (x / Math.max(1, w)) * (plan.fenster.bis - plan.fenster.von);
      const lokal = Math.max(zeile.lokalVon, Math.min(zeile.lokalBis, takt - zeile.clip.startTakt));
      const quelle = quelleBei(zeile.clip, lokal, tempo);
      const spalte = Math.max(0, Math.min(max, Math.floor((quelle - minS) / spanS * daten.spalten)));
      for (let y = 0; y < h; y += 1) {
        const spektrumZeile = Math.max(0, Math.min(daten.zeilen - 1,
          Math.floor((1 - y / Math.max(1, h)) * daten.zeilen)));
        const [r, gr, b] = spektrumFarbe(daten.zellen[spalte * daten.zeilen + spektrumZeile] || 0);
        const i = (y * w + x) * 4;
        image.data[i] = r; image.data[i + 1] = gr; image.data[i + 2] = b; image.data[i + 3] = 255;
      }
    }
    const raster = document.createElement('canvas');
    raster.width = w;
    raster.height = h;
    raster.getContext('2d').putImageData(image, 0, 0);
    g.drawImage(raster, 0, 0, w, h);
    const minHz = daten.hzMin, maxHz = daten.hzMax;
    g.save();
    g.beginPath(); g.rect(zielVon, 0, Math.max(0, zielBis - zielVon), h); g.clip();
    g.font = '9px system-ui, sans-serif';
    g.textBaseline = 'middle';
    for (const hz of [100, 1000, 10000]) {
      if (!(hz > minHz && hz < maxHz)) continue;
      const y = h - (Math.log(hz / minHz) / Math.log(maxHz / minHz)) * h;
      g.strokeStyle = 'rgb(255 255 255 / .3)';
      g.beginPath(); g.moveTo(0, Math.round(y) + .5); g.lineTo(w, Math.round(y) + .5); g.stroke();
      g.fillStyle = 'rgb(0 0 0 / .65)'; g.fillRect(2, y - 6, 24, 12);
      g.fillStyle = 'rgb(255 255 255 / .9)';
      g.fillText(hz >= 1000 ? `${hz / 1000}k` : String(hz), 4, y);
    }
    g.restore();
  }
}

function quelleBei(clip, taktLokal, tempo) {
  return warpQuelleBei(clip, taktLokal, tempo, clipDehnung(clip, tempo));
}
