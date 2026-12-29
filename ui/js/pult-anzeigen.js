// Die Live-Anzeigen des Pults: Beatphase im Mixer, Verlauf der Summe im Master, Bandpegel im Kanalzug.
//
// Jede zeigt Zahlen, die es gibt: die Phase liest Wellen, Beatgrids und die hörbare Stelle beider Decks, der Verlauf die
// Spitze und den Effektivwert aus dem Statusbericht, die Bandpegel die Analyse des Titels an der hörbaren Stelle.

import { zeichneWelle } from './pult-welle.js';

/** Eine Leinwand, die ihre Größe vom Beobachter bekommt und ihre Farben einmal je Erscheinungsbild liest. */
class Schirm {
  constructor(canvas) {
    this.canvas = canvas;
    this.g = canvas?.getContext('2d') ?? null;
    this.breite = this.hoehe = 0;
    this.neu = true;
    if (!canvas) return;
    new ResizeObserver((e) => { const k = e.at(-1).contentRect; this.breite = k.width; this.hoehe = k.height; this.neu = true; }).observe(canvas);
  }

  /** Richtet die Bildpunkte ein. `false`, solange die Leinwand keine Fläche hat. */
  bereit() {
    if (!this.g || this.breite < 8 || this.hoehe < 8) return false;
    const dpr = window.devicePixelRatio || 1, b = Math.round(this.breite * dpr), h = Math.round(this.hoehe * dpr);
    if (this.canvas.width !== b || this.canvas.height !== h) { this.canvas.width = b; this.canvas.height = h; this.neu = true; }
    this.dpr = dpr; this.b = b; this.h = h;
    const thema = document.documentElement.dataset.thema ?? '';
    if (this.thema !== thema || !this.farben) {
      const stil = getComputedStyle(document.documentElement), hol = (name, sonst) => stil.getPropertyValue(name).trim() || sonst;
      this.thema = thema; this.neu = true;
      this.farben = { grund: hol('--display', '#0c0c0b'), signal: hol('--display-signal', '#d8d2c3'), jetzt: hol('--display-live', '#e6a23c'), schlecht: hol('--display-schlecht', '#dc5a4e'), gut: hol('--display-gut', '#6fb27b'), druck: hol('--druck', '#8a8578') };
    }
    return true;
  }

  schrift(px, rechts = false) { this.g.font = `500 ${px * this.dpr}px Bahnschrift, "Segoe UI", sans-serif`; this.g.textAlign = rechts ? 'right' : 'left'; this.g.textBaseline = 'middle'; }
}

/** So viele Sekunden Echtzeit liegen in der Beatphase: enger als in den Decks, damit ein kleiner Versatz auffällt. */
const PHASE_S = 2.6;

/**
 * Die Beatphase: oben die Welle von Deck A, darunter gespiegelt die von Deck B, eine Linie für „jetzt“.
 *
 * Beide Hälften laufen in derselben Echtzeit, der Pitch steckt in der Schrittweite. Liegen die Schläge übereinander, liegt
 * der Mix; läuft ein Deck schneller, wandert seine Hälfte gegen die andere.
 */
export class Beatphase extends Schirm {
  /** @param {({welle: import('./wellenform.js').Ausschnitt, s: number, rate: number}|null)[]} decks Welle, hörbare Stelle und Tempofaktor von A und B */
  zeichne(decks) {
    if (!this.bereit()) return;
    const { g, b, h, dpr, farben } = this, halb = Math.floor((h - dpr) / 2);
    g.globalCompositeOperation = 'source-over';
    g.fillStyle = farben.grund; g.fillRect(0, 0, b, h);
    decks.forEach((d, i) => {
      const w = d?.welle;
      if (!w?.daten || !w.bandZahlen) return;
      zeichneWelle(g, {
        b, h: halb, zielY: i ? h - halb : 0, daten: w.daten, sek: w.sekundenJeBucket, art: 0, kopf: b / 2, positionS: d.s, rate: (PHASE_S * d.rate) / b,
        mitte: i ? 0 : halb, hoch: halb - 7 * dpr, dpr, farben: w.bandZahlen, palette: w.palette, kanal: w.kanalStand, schleife: w.schleife,
        raster: w.anker !== null && w.intervall ? [w.anker, w.intervall, w.beatsProTakt, w.downbeatIndex] : null,
      });
    });
    if (!decks[0]?.welle?.daten && !decks[1]?.welle?.daten) { g.fillStyle = farben.jetzt; g.globalAlpha = 0.6; g.fillRect(Math.round(b / 2 - dpr * 0.75), 0, Math.max(1, Math.round(1.5 * dpr)), h); g.globalAlpha = 1; }
    const ms = versatzMs(decks[0], decks[1]);
    if (ms === null) return;
    const text = `${ms > 0 ? '+' : ms < 0 ? '\u2212' : ''}${Math.abs(ms)} ms`;
    this.schrift(10.5, true);
    const breit = g.measureText(text).width + 8 * dpr, y = Math.round((h - 15 * dpr) / 2);
    g.fillStyle = farben.grund; g.fillRect(b - breit, y, breit, 15 * dpr);
    g.fillStyle = Math.abs(ms) <= 10 ? farben.signal : farben.jetzt;
    g.fillText(text, b - 4 * dpr, y + 8 * dpr);
  }
}

/**
 * Um wie viele Schläge A im Takt vor B liegt, −0,5 bis +0,5, gezählt am kürzeren der beiden Schläge. `s`, `anker` und `intervall`
 * stehen alle in der Zeit der Datei: Wer die Stelle der Datei durch den gehörten Schlagabstand teilt, macht mit jedem Schlag
 * einen größeren Fehler, sobald das Deck nicht auf 0 % steht.
 * @param {{s:number, anker:number, intervall:number, schlag:number}} a
 * @param {{s:number, anker:number, intervall:number, schlag:number}} b
 */
export function schlagVersatz(a, b) {
  const falte = (x) => x - Math.floor(x + 0.5), kurz = Math.min(a.schlag, b.schlag);
  const seit = (d) => falte((d.s - d.anker) / d.intervall) * (d.schlag / kurz);
  return falte(seit(a) - seit(b));
}

/**
 * Versatz der nächstliegenden Schläge in Millisekunden Echtzeit, plus heißt: B schlägt später. `null` ohne zwei Beatgrids
 * oder wenn die Tempi mehr als 1 % auseinanderliegen; dann wandert der Versatz, und eine Zahl wäre keine Aussage.
 */
export function versatzMs(a, b) {
  const teil = (d) => {
    const w = d?.welle;
    if (!w?.daten || w.anker === null || !(w.intervall > 0) || !(d.rate > 0)) return null;
    return { s: d.s, anker: w.anker, intervall: w.intervall, schlag: w.intervall / d.rate };
  };
  const x = teil(a), y = teil(b);
  if (!x || !y || Math.abs(x.schlag / y.schlag - 1) > 0.01) return null;
  return Math.round(schlagVersatz(x, y) * Math.min(x.schlag, y.schlag) * 1000);
}

/** Die Skala des Verlaufs in dB. */
const TIEF_DB = -42, OBEN_DB = 3;
/** So weit reicht der Verlauf zurück; die Engine berichtet zehnmal je Sekunde, dazu etwas Luft. */
const VERLAUF_MS = 30000, WERTE = 330;
/** Blieben die Berichte so lange aus, reißt die Linie ab. */
const LUECKE_MS = 1000;
/** Hier liegt die Spitze der Summe gut: laut, mit Luft bis zur Decke. */
const ZIEL_DB = [-12, -3];

/**
 * Der Verlauf der Summe über die letzten dreißig Sekunden: Effektivwert als Fläche, Spitze als Linie darüber, der jüngste
 * Wert als Punkt. Ein helles Band ist der Zielbereich der Spitze; was über 0 dBFS geht, ist rot.
 *
 * `nimm` schreibt mit, auch während eine andere Seite offen ist, `zeichne` malt.
 */
export class Pegelverlauf extends Schirm {
  constructor(canvas) {
    super(canvas);
    this.zeit = new Float64Array(WERTE); this.rms = new Float32Array(WERTE); this.spitze = new Float32Array(WERTE);
    this.lage = 0; this.anzahl = 0; this.gemeldet = 0;
  }

  /** @param {{spitze: number, rms: number}|null} summe linear
     @param {number} um Zeit des Berichts in ms: je Bericht ein Wert */
  nimm(summe, um) {
    if (!(um > this.gemeldet)) return;
    const db = (v) => (v > 0 ? Math.max(TIEF_DB, Math.min(OBEN_DB, 20 * Math.log10(v))) : TIEF_DB);
    this.gemeldet = this.zeit[this.lage] = um; this.neu = true;
    this.rms[this.lage] = db(summe?.rms ?? 0); this.spitze[this.lage] = db(summe?.spitze ?? 0);
    this.lage = (this.lage + 1) % WERTE; this.anzahl = Math.min(WERTE, this.anzahl + 1);
  }

  zeichne() {
    if (!this.neu || !this.bereit()) return;
    this.neu = false;
    const { g, b, h, dpr, farben, anzahl } = this, eins = Math.max(1, Math.round(dpr)), punkt = 2.5 * dpr;
    // Die Zahlen der Skala brauchen eine eigene Spalte; auf einem kleinen Schirm genügen die Linien.
    const gross = this.hoehe >= 76 && this.breite >= 220, links = gross ? 26 * dpr : 0, rechts = b - punkt - eins;
    const hoehe = (db) => ((OBEN_DB - db) / (OBEN_DB - TIEF_DB)) * h;
    const platz = (i) => (this.lage - anzahl + i + WERTE) % WERTE, stelle = (i) => rechts - ((this.gemeldet - this.zeit[platz(i)]) / VERLAUF_MS) * (rechts - links);
    g.fillStyle = farben.grund; g.fillRect(0, 0, b, h);
    g.fillStyle = farben.signal;
    g.globalAlpha = 0.09; g.fillRect(links, hoehe(ZIEL_DB[1]), b - links, hoehe(ZIEL_DB[0]) - hoehe(ZIEL_DB[1]));
    g.globalAlpha = 0.16;
    for (const db of gross ? [-12, -24, -36] : [-12, -24]) g.fillRect(links, Math.round(hoehe(db)), b - links, eins);
    if (gross) for (const teil of [1 / 3, 2 / 3]) g.fillRect(Math.round(links + (rechts - links) * teil), 0, eins, h);
    g.globalAlpha = 0.55; g.fillStyle = farben.schlecht; g.fillRect(links, Math.round(hoehe(0)), b - links, eins);
    g.globalAlpha = 1;
    if (gross) {
      this.schrift(9.5, true); g.globalAlpha = 0.6; g.fillStyle = farben.signal;
      for (const db of [0, -12, -24, -36]) g.fillText(db ? `\u2212${-db}` : '0', links - 5 * dpr, Math.max(6 * dpr, hoehe(db) + eins));
      g.globalAlpha = 1;
    }
    let von = 0;
    while (von < anzahl && stelle(von) < links) von++;
    while (von < anzahl) {
      let bis = von;
      while (bis + 1 < anzahl && this.zeit[platz(bis + 1)] - this.zeit[platz(bis)] < LUECKE_MS) bis++;
      this.stueck(von, bis, platz, stelle, hoehe);
      von = bis + 1;
    }
    if (!anzahl) return;
    const y = Math.max(punkt + eins, Math.min(h - punkt - eins, hoehe(this.spitze[platz(anzahl - 1)])));
    g.beginPath(); g.arc(rechts, y, punkt + eins, 0, Math.PI * 2); g.fillStyle = farben.grund; g.fill();
    g.beginPath(); g.arc(rechts, y, punkt, 0, Math.PI * 2); g.fillStyle = farben.jetzt; g.fill();
  }

  /** Die Fläche geht an beiden Enden senkrecht zur Grundlinie. */
  stueck(von, bis, platz, stelle, hoehe) {
    const { g, b, h, dpr, farben } = this;
    g.beginPath(); g.moveTo(stelle(von), h);
    for (let i = von; i <= bis; i++) g.lineTo(stelle(i), hoehe(this.rms[platz(i)]));
    g.lineTo(stelle(bis), h); g.closePath();
    g.globalAlpha = 0.24; g.fillStyle = farben.signal; g.fill(); g.globalAlpha = 1;
    const linie = (farbe) => {
      g.beginPath();
      for (let i = von; i <= bis; i++) g[i === von ? 'moveTo' : 'lineTo'](stelle(i), hoehe(this.spitze[platz(i)]));
      g.strokeStyle = farbe; g.lineWidth = 1.3 * dpr; g.lineJoin = 'round'; g.stroke();
    };
    linie(farben.signal);
    // Was über 0 dBFS geht, noch einmal in Rot: dieselbe Linie, beschnitten auf den Streifen darüber.
    g.save(); g.beginPath(); g.rect(0, 0, b, hoehe(0)); g.clip(); linie(farben.schlecht); g.restore();
  }
}

/** Unterer Rand der Bandpegel in dB, ihr Rückfall in dB je Sekunde und wie lange die Spitze steht. */
const BAND_TIEF = -36, BAND_FALL = 60, BAND_HALT_MS = 700;
/** So viel Titelzeit fasst ein Wert zusammen; kürzer flimmert, länger verwischt den Anschlag. */
const BAND_FENSTER_S = 0.03;
/** Die Spalte jedes Bandes in der Reihe Trim, Höhen, Mitten, Bass, Filter, Send. */
const BAND_SPALTE = [3, 2, 1];

/**
 * Die Bandpegel unter Höhen, Mitten und Bass: grün, was der Kanalzug durchlässt, darunter grau, was der Titel dort hat.
 *
 * Beim Basswechsel steht damit an beiden Decks, wer den Bass gerade trägt und was hinter einem gedrückten Kill wartet. Die
 * Werte kommen aus der Analyse des Titels und den Reglerstellungen, nicht aus dem Ton; den misst der Kanalpegel daneben.
 */
export class Bandpegel extends Schirm {
  constructor(canvas) {
    super(canvas);
    this.titel = new Float32Array(3).fill(BAND_TIEF); this.durch = new Float32Array(3).fill(BAND_TIEF);
    this.spitze = new Float32Array(3).fill(BAND_TIEF); this.seit = new Float64Array(3); this.zuletzt = 0;
  }

  /** @param {import('./wellenform.js').Ausschnitt|null} welle
     @param {number} s hörbare Stelle in Sekunden
     @param {boolean} laeuft
     @param {number} jetzt ms */
  zeichne(welle, s, laeuft, jetzt) {
    if (!this.bereit()) return;
    const fall = Math.min(1, (jetzt - this.zuletzt) / 1000) * BAND_FALL, d = welle?.daten, je = welle?.sekundenJeBucket;
    this.zuletzt = jetzt;
    const da = laeuft && d?.baender !== false && d?.werte && je > 0;
    const bis = da ? Math.min(d.buckets - 1, Math.floor(s / je)) : -1, von = da ? Math.max(0, Math.floor((s - BAND_FENSTER_S) / je)) : 0;
    for (let k = 0; k < 3; k++) {
      let v = 0;
      for (let i = von; i <= bis; i++) v = Math.max(v, d.werte[i * 4 + 1 + k]);
      // Ein Byte ist Dezibel über 48 dB; der Kanalzug kommt als Faktor dazu.
      const roh = v > 0 ? (v / 255 - 1) * 48 : BAND_TIEF, zug = welle?.kanal?.[k] ?? 1;
      const titel = Math.max(BAND_TIEF, this.titel[k] - fall, roh), durch = Math.max(BAND_TIEF, this.durch[k] - fall, zug > 0.001 ? roh + 20 * Math.log10(zug) : BAND_TIEF);
      if (durch >= this.spitze[k]) { this.spitze[k] = durch; this.seit[k] = jetzt; }
      else if (jetzt - this.seit[k] > BAND_HALT_MS) { this.spitze[k] = Math.max(durch, this.spitze[k] - fall * 0.5); this.neu = true; }
      if (titel !== this.titel[k] || durch !== this.durch[k]) { this.titel[k] = titel; this.durch[k] = durch; this.neu = true; }
    }
    if (!this.neu) return;
    this.neu = false;
    const { g, b, h, dpr, farben } = this, spalte = b / 6, breit = Math.round(Math.min(spalte - 10 * dpr, 46 * dpr)), hoch = Math.round(4 * dpr), y = Math.round(dpr);
    const anteil = (db) => Math.round((Math.min(0, db) / -BAND_TIEF + 1) * breit), eins = Math.max(1, Math.round(dpr));
    g.clearRect(0, 0, b, h);
    for (let k = 0; k < 3; k++) {
      const x = Math.round(BAND_SPALTE[k] * spalte + (spalte - breit) / 2);
      g.fillStyle = farben.grund; g.fillRect(x, y, breit, hoch);
      g.fillStyle = farben.signal; g.globalAlpha = 0.34; g.fillRect(x, y, anteil(this.titel[k]), hoch); g.globalAlpha = 1;
      g.fillStyle = farben.gut; g.fillRect(x, y, anteil(this.durch[k]), hoch);
      if (this.spitze[k] > BAND_TIEF) { g.fillStyle = farben.signal; g.fillRect(x + anteil(this.spitze[k]) - eins, y, eins, hoch); }
      g.fillStyle = farben.druck;
      for (let i = 0; i < 4; i++) g.fillRect(x + Math.round((i / 3) * (breit - eins)), y + hoch + 2 * eins, eins, 2 * eins);
    }
  }
}
