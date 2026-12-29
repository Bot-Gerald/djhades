// Der Stil „Welle“ der 3D-Ansicht eines Decks: Welt, Blicke, Glättung, Beschriftung.
//
// Reine Rechnung ohne DOM.
import { kamera, wende, mat4Einheit, mat4Mal, projiziere } from './welle3d-mathe.js';
import { SPALTE_FRAMES, STUFEN, ZEILEN, spaltenJeStufe } from './welle3d-daten.js';
import { zeileFuerHz, duenneAus, bandNamen, taktSchritt, PHRASE_TAKTE } from './welle3d-szene.js';

/** Die Welt des Stils in Welteinheiten: quer (Frequenz), hoch (Welle), tief (Zeit). */
export const WELT = Object.freeze({ breite: 3.4, hoehe: 0.34, tiefe: 4.0 });
/**
 * Senkrechter Öffnungswinkel: weiter als im Kasten, damit die Zukunft zum Horizont hin zusammenrückt.
 */
export const FOV_WELLE_RAD = 40 * Math.PI / 180;
/**
 * Die drei Blicke im Stil „Welle“ (dieselben Knöpfe wie im Kasten): Schräg leicht von der Seite, Flach knapp über dem
 * Wasser, Anflug frontal von oben — der Blick in Fahrtrichtung. `vorlauf` ist der Anteil der Spanne vor dem Kopf: Er
 * liegt vor der eingepassten Kante und fällt unten aus dem Bild. `seite` (nur Flach) lässt das Meer seitlich über den
 * Bildrand reichen.
 */
export const BLICKE_WELLE = Object.freeze({
  schraeg: Object.freeze({ azimutGrad: 16, neigungGrad: 28, vorlauf: 0.04 }),
  flach: Object.freeze({ azimutGrad: 0, neigungGrad: 16, vorlauf: 0.04, seite: 1.3 }),
  anflug: Object.freeze({ azimutGrad: 0, neigungGrad: 32, vorlauf: 0.04 }),
});
/**
 * Wo das eingepasste Wasser im Bild liegt (NDC): Die vordere Kante — beim Mitlaufen die Gegenwart — steht unten bei
 * `unten`, darunter bleibt eine Zeile für die Frequenzen; nach oben höchstens bis `oben`, zur Seite höchstens `seite`.
 */
export const RAHMEN_WELLE = Object.freeze({ unten: -0.9, oben: 0.84, seite: 0.97 });
/**
 * Die Gestalt der Wellen im Shader: `kontrast` hebt die Kämme vom Grund ab (Potenz der Höhe), `brandung` hebt eine Welle in
 * den letzten `brandungS` Sekunden vor dem Kopf an (sie steilt sich auf wie im flachen Wasser), hinter dem Kopf fällt sie
 * mit `brechenS` auf `rest` ihrer Höhe zusammen. `farbWeich` ist die halbe Breite der Farbübergänge in Oktaven. Zum Horizont
 * hin läuft die Dünung aus: ab `ferneAb` der Spanne sinkt die Höhe bis auf `ferne` am Horizont, und `dunstFerne` legt dort
 * Dunst darüber.
 */
export const GESTALT = Object.freeze({
  kontrast: 1.3, brandung: 0.35, brandungS: 0.8, rest: 0.12, brechenS: 0.18, farbWeich: 0.5,
  ferne: 0.75, ferneAb: 0.6, dunstFerne: 0.2,
});

/** Füllicht von vorn oben links (über dem Betrachter) und das Licht über dem Horizont, das nur den Glanz gibt. */
export const LICHT_WELLE = normiert([-0.35, 0.8, 0.55]);
export const GLANZ_LICHT = normiert([0.12, 0.3, -0.95]);
/** Der Dunst am Horizont: so viel Randfarbe auf der Displayfarbe. */
export const DUNST_ANTEIL = 0.85;

/**
 * Hüllkurve: so viele dB je Sekunde klingt sie nach einem Anstieg ab — über 300 ms rund 27 dB. Mit 50 dB/s füllte sie
 * die Täler zwischen den Kicks auf.
 */
export const ABKLINGEN_DB_S = 90;
/** Talhalter: so viele dB je Sekunde steigt er nach einem Abfall wieder — ein Drop wird erst nach Sekunden zum Grund. */
export const TAL_STEIGT_DB_S = 12;
/** Die Wellenhöhe aus beiden Haltern: so viel vom Tal (in Bytes ab −96 dBFS) und so viel vom Ausschlag darüber. */
export const GRUND = 0.55;
export const AUSSCHLAG = 1.8;
/** Die Halter rechnen in Sechzehnteln eines Bytes: Der Talhalter steigt je Spalte um gut ein Byte, ganzzahlig stünde er. */
const FEIN = 16;
/**
 * Neigung um 1 kHz in dB je Oktave, wie die Neigung eines Spektrumanalysators: Musik fällt zu den Höhen hin ab, ohne
 * Neigung wogte nur der Bass. Gestaltung, keine Messung.
 */
export const NEIGUNG_DB_OKTAVE = 2.5;
const NEIGUNG_DREHPUNKT_HZ = 1000;
/**
 * Frequenzglättung: dreimal ein Kastenfilter mit diesem Radius in Zeilen — ein Gauß mit σ = √(3 · ((2r + 1)² − 1) / 12),
 * bei r = 5 rund 5,5 Zeilen (knapp eine halbe Oktave).
 */
export const FREQUENZ_RADIUS = 5;

function klemme(x, unten, oben) { return Math.min(oben, Math.max(unten, x)); }

function normiert(v) {
  const l = Math.hypot(v[0], v[1], v[2]);
  return Object.freeze([v[0] / l, v[1] / l, v[2] / l]);
}

/** Zwei Farben `[r, g, b]` (0 … 1) mischen: `a · (1 − t) + b · t`. */
export function mische(a, b, t) {
  return [0, 1, 2].map((i) => a[i] * (1 - t) + b[i] * t);
}

/**
 * Um so viele Bytes bewegt sich ein Halter je Spalte: für die Hüllkurve
 * (`ABKLINGEN_DB_S`) wie für den Talhalter (`TAL_STEIGT_DB_S`).
 */
export function abklingBytes(rate, dbJeS = ABKLINGEN_DB_S) {
  if (!(rate > 0) || !(dbJeS > 0)) return 0;
  return dbJeS * (SPALTE_FRAMES / rate) * (255 / 96);
}

/** Die Wellenhöhe als Byte aus Hülle und Tal (beide in Bytes): `GRUND · Tal + AUSSCHLAG · (Hülle − Tal)`, 1 … 255. */
export function wellenByte(huelle, tal) {
  const w = GRUND * tal + AUSSCHLAG * (huelle - tal);
  return w < 1 ? 1 : w > 255 ? 255 : Math.round(w);
}

/**
 * Die Neigung je Zeile in Bytes: `dbJeOktave · log2(f / 1 kHz) · 255 / 96`, f die Mitte der Zeile wie in der Engine
 * (`20 · (hzMax / 20)^((z + 0,5) / 128)`, hzMax = ⌊rate / 2⌋).
 */
export function neigungBytes(rate, dbJeOktave = NEIGUNG_DB_OKTAVE) {
  const aus = new Float32Array(ZEILEN);
  const hzMax = Math.floor(rate / 2);
  if (!(hzMax > 20)) return aus;
  for (let z = 0; z < ZEILEN; z++) {
    const f = 20 * (hzMax / 20) ** ((z + 0.5) / ZEILEN);
    aus[z] = dbJeOktave * Math.log2(f / NEIGUNG_DREHPUNKT_HZ) * (255 / 96);
  }
  return aus;
}

/**
 * Ein Kastenfilter über eine Spalte mit gleitender Summe: `ziel[z]` ist das Mittel von `quelle[z − r … z + r]`, jenseits
 * der Ränder gilt die Randzeile. `quelle` und `ziel` müssen getrennt sein.
 */
function kastenfilter(quelle, ziel, r) {
  const letzte = ziel.length - 1;
  let s = 0;
  for (let k = -r; k <= r; k++) s += quelle[k < 0 ? 0 : k > letzte ? letzte : k];
  const kehr = 1 / (2 * r + 1);
  for (let z = 0; z <= letzte; z++) {
    ziel[z] = s * kehr;
    const rein = z + r + 1;
    const raus = z - r;
    s += quelle[rein > letzte ? letzte : rein] - quelle[raus < 0 ? 0 : raus];
  }
}

/**
 * Eine Spalte über die Frequenz glätten: dreimal `kastenfilter` mit Radius `r` (eine Gauß-Näherung). `quelle` ist eine
 * Spalte (128 Bytes), `ziel` ein Float32Array derselben Länge; `hilf` zwei Float32Arrays derselben Länge.
 */
export function glaetteFrequenz(quelle, ziel, r = FREQUENZ_RADIUS, hilf = [new Float32Array(ziel.length), new Float32Array(ziel.length)]) {
  if (!(r >= 1)) {
    for (let z = 0; z < ziel.length; z++) ziel[z] = quelle[z];
    return;
  }
  kastenfilter(quelle, hilf[0], r);
  kastenfilter(hilf[0], hilf[1], r);
  kastenfilter(hilf[1], ziel, r);
}

/**
 * Die Wellenhöhen des ganzen Tracks als Bytes, je Stufe wie der Spaltenspeicher (spaltenweise, `C_k · 128`, 0 = fehlt).
 */
export class Wellenspeicher {
  #stufen;
  #huelle;
  #tal;
  #glatt = new Float32Array(ZEILEN);
  #hilf = [new Float32Array(ZEILEN), new Float32Array(ZEILEN)];
  #neigung;
  #abklingen;
  #steigen;

  constructor(C, rate) {
    this.C = C;
    this.rate = rate;
    this.spalten = spaltenJeStufe(C);
    this.#stufen = this.spalten.map((ck) => new Uint8Array(ck * ZEILEN));
    this.#huelle = new Uint16Array(C * ZEILEN);
    this.#tal = new Uint16Array(C * ZEILEN);
    this.#neigung = neigungBytes(rate);
    this.#abklingen = abklingBytes(rate) * FEIN;
    this.#steigen = abklingBytes(rate, TAL_STEIGT_DB_S) * FEIN;
  }

  /** Das Bytefeld der Stufe k. */
  stufe(k) { return this.#stufen[k]; }

  /**
   * Die Seite rechnet stückweise in Häppchen (`setzeTeil`).
   * @returns {{stufe: number, spalteVon: number, anzahl: number}[]} je Stufe der ganze Bereich
   */
  ausSpeicher(stufe0) {
    const ziel = this.#stufen[0];
    ziel.fill(0);
    for (let c = 0; c < this.C; c++) {
      if (stufe0[c * ZEILEN] === 0) continue;
      this.#rechne(stufe0, c, c > 0 && ziel[(c - 1) * ZEILEN] > 0);
    }
    const bereiche = [{ stufe: 0, spalteVon: 0, anzahl: this.C }];
    for (let k = 1; k < STUFEN; k++) {
      this.#poole(k, 0, this.spalten[k]);
      bereiche.push({ stufe: k, spalteVon: 0, anzahl: this.spalten[k] });
    }
    return bereiche;
  }

  /**
   * @returns {{stufe: number, spalteVon: number, anzahl: number}[]} was sich je Stufe geändert hat (für den Upload)
   */
  setze(stufe0, spalteVon, anzahl) {
    return this.setzeTeil(stufe0, spalteVon, anzahl, Infinity).bereiche;
  }

  /**
   * Wie `setze()`, aber höchstens `grenze` Spalten je Ruf — die Seite rechnet so in Häppchen auf eigenen Aufgaben, nie
   * im Bild. `weiterAb` ist die Spalte, mit der der nächste Ruf weitermacht (`setzeTeil(stufe0, weiterAb, ende −
   * weiterAb, grenze)` mit demselben Ende `ende = spalteVon + anzahl`), oder −1, wenn nichts mehr zu tun ist. Liegt
   * `weiterAb` hinter dem Stück, ist die Anzahl dort 0 oder kleiner: Dann läuft der Ruf nur weiter, solange sich etwas
   * ändert — in jeder Aufteilung dasselbe Ergebnis wie `setze()` am Stück.
   *
   * @returns {{bereiche: {stufe: number, spalteVon: number, anzahl: number}[], weiterAb: number}}
   */
  setzeTeil(stufe0, spalteVon, anzahl, grenze) {
    const ziel = this.#stufen[0];
    const von = klemme(Math.floor(spalteVon), 0, this.C);
    const bis = klemme(Math.floor(spalteVon + anzahl), von, this.C);
    let c = von;
    let weiterAb = -1;
    while (c < this.C && stufe0[c * ZEILEN] !== 0) {
      if (c - von >= grenze) { weiterAb = c; break; }
      const geaendert = this.#rechne(stufe0, c, c > 0 && ziel[(c - 1) * ZEILEN] > 0);
      c += 1;
      if (c > bis && !geaendert) break;
    }
    if (c <= von) return { bereiche: [], weiterAb };
    const bereiche = [{ stufe: 0, spalteVon: von, anzahl: c - von }];
    let a = von;
    let b = c;
    for (let k = 1; k < STUFEN; k++) {
      a = Math.floor(a / 2);
      b = Math.min(Math.ceil(b / 2), this.spalten[k]);
      this.#poole(k, a, b);
      bereiche.push({ stufe: k, spalteVon: a, anzahl: b - a });
    }
    return { bereiche, weiterAb };
  }

  /**
   * Spalte c neu: Frequenz glätten, neigen, beide Halter gegen die Vorgängerin, daraus die Wellenhöhe. Gibt zurück, ob
   * sich ein Halter geändert hat — nur dann kann sich auch eine spätere Spalte ändern.
   */
  #rechne(stufe0, c, mitVorgeschichte) {
    const q = c * ZEILEN;
    glaetteFrequenz(stufe0.subarray(q, q + ZEILEN), this.#glatt, FREQUENZ_RADIUS, this.#hilf);
    const ziel = this.#stufen[0];
    const huelle = this.#huelle;
    const tal = this.#tal;
    const vor = q - ZEILEN;
    const oben = 255 * FEIN;
    let geaendert = false;
    for (let z = 0; z < ZEILEN; z++) {
      let y = (this.#glatt[z] + this.#neigung[z]) * FEIN;
      y = y < FEIN ? FEIN : y > oben ? oben : y;
      let e = y;
      let t = y;
      if (mitVorgeschichte) {
        const ab = huelle[vor + z] - this.#abklingen;
        if (ab > e) e = ab;
        const auf = tal[vor + z] + this.#steigen;
        if (auf < t) t = auf;
      }
      const e16 = Math.round(e);
      const t16 = Math.round(t);
      if (huelle[q + z] !== e16 || tal[q + z] !== t16) {
        huelle[q + z] = e16;
        tal[q + z] = t16;
        geaendert = true;
      }
      ziel[q + z] = wellenByte(e16 / FEIN, t16 / FEIN);
    }
    return geaendert;
  }

  /** Elternspalten `[von, bis)` der Stufe k als Maximum ihrer Kinder; fehlt ein Kind, fehlt die Elternspalte. */
  #poole(k, von, bis) {
    const kind = this.#stufen[k - 1];
    const eltern = this.#stufen[k];
    const kinder = this.spalten[k - 1];
    for (let m = von; m < bis; m++) {
      const a = 2 * m * ZEILEN;
      const hatB = 2 * m + 1 < kinder;
      const b = a + ZEILEN;
      const ziel = m * ZEILEN;
      if (kind[a] === 0 || (hatB && kind[b] === 0)) {
        eltern.fill(0, ziel, ziel + ZEILEN);
        continue;
      }
      for (let z = 0; z < ZEILEN; z++) {
        const x = kind[a + z];
        const y = hatB ? kind[b + z] : 0;
        eltern[ziel + z] = x > y ? x : y;
      }
    }
  }
}

/**
 * Der Teil der Welt, den die Kamera einpasst. Was vor dem Kopf liegt, die Vergangenheit, liegt näher an der Kamera als
 * die eingepasste Kante und fällt unten aus dem Bild.
 */
export function einpassKasten(vorlauf, welt = WELT) {
  return { laenge: welt.breite, hoehe: welt.hoehe / 3, tiefe: welt.tiefe * (1 - klemme(vorlauf, 0, 0.5)) };
}

/**
 * Die Kamera des Stils: `kamera()` der Mathematik mit dem Einpasskasten und dem weiten Öffnungswinkel, danach wie eine
 * verschobene Linse neu gerahmt (Auge, Perspektive, Nah- und Fernebene bleiben): Die Box der acht projizierten Ecken
 * wird so vergrößert, dass sie waagerecht bis `seite` oder senkrecht von `unten` bis `oben` reicht, je nachdem, wo sie
 * zuerst anstößt, und mit ihrer Unterkante auf `unten` gelegt. `seite` ersetzt die seitliche Grenze des Rahmens (der
 * Blick Flach reicht über den Bildrand). Gibt dasselbe Objekt wie `kamera()` zurück, mit neuer `mvp` und `projektion`.
 */
export function wellenKamera({ azimutGrad, neigungGrad, breitePx, hoehePx, vorlauf, seite, welt = WELT }) {
  const rahmen = { ...RAHMEN_WELLE, seite: seite > 0 ? seite : RAHMEN_WELLE.seite };
  const kasten = einpassKasten(vorlauf, welt);
  const k = kamera({ azimutGrad, neigungGrad, fovYRad: FOV_WELLE_RAD, breitePx, hoehePx, kasten });
  let x0 = Infinity, x1 = -Infinity, y0 = Infinity, y1 = -Infinity;
  for (const x of [0, kasten.laenge]) {
    for (const y of [0, kasten.hoehe]) {
      for (const z of [0, kasten.tiefe]) {
        const c = wende(k.mvp, x, y, z);
        if (!(c[3] > 1e-6)) return k;
        x0 = Math.min(x0, c[0] / c[3]); x1 = Math.max(x1, c[0] / c[3]);
        y0 = Math.min(y0, c[1] / c[3]); y1 = Math.max(y1, c[1] / c[3]);
      }
    }
  }
  if (!(x1 - x0 > 1e-9) || !(y1 - y0 > 1e-9)) return k;
  const s = Math.min((2 * rahmen.seite) / (x1 - x0), (rahmen.oben - rahmen.unten) / (y1 - y0));
  const r = mat4Einheit();
  r[0] = s;
  r[5] = s;
  r[12] = -s * (x0 + x1) / 2;
  r[13] = rahmen.unten - s * y0;
  const projektion = mat4Mal(r, k.projektion);
  return { ...k, projektion, mvp: mat4Mal(projektion, k.ansicht) };
}

/** Die Tiefe einer Zeit relativ zum Sichtanfang: vorn (Tiefe) beim Sichtanfang, 0 am Sichtende. */
export function zWelt(relS, spanneS, welt = WELT) {
  return welt.tiefe * (1 - relS / spanneS);
}

/** Die Querlage einer Zeilenkoordinate (0 = 20 Hz, 128 = hzMax). */
export function xWelt(zeile, welt = WELT) {
  return (zeile / ZEILEN) * welt.breite;
}

/** Wo der Horizont (die Mitte der hinteren Kante) im Bild liegt, als NDC-y; `null`, wenn er hinter der Kamera liegt. */
export function horizontNdcY(mvp, welt = WELT) {
  const x = welt.breite / 2;
  const cw = mvp[3] * x + mvp[15];
  const cy = mvp[1] * x + mvp[13];
  return cw > 1e-6 ? cy / cw : null;
}

/** Die halbe Breite der Farbübergänge in Zeilen: `oktaven` Oktaven bei `hzMax`. */
export function farbWeichZeilen(hzMax, oktaven = GESTALT.farbWeich) {
  return (ZEILEN / Math.log2(hzMax / 20)) * oktaven;
}

/** Der Weltpunkt einer Marke an der linken Kante (Bass): dort stehen im Stil „Welle“ die Fähnchen. */
export function fahnenPunkt(relS, spanneS, welt = WELT) {
  return [0, 0, zWelt(relS, spanneS, welt)];
}

/** m:ss einer Sekunde. */
function minutenText(s) {
  const ganz = Math.max(0, Math.round(s));
  return `${Math.floor(ganz / 60)}:${String(ganz % 60).padStart(2, '0')}`;
}

const ZEIT_SCHRITTE = [1, 2, 5, 10, 15, 30, 60, 120, 300];
const ABSTAND = 8;
const UNTER_KANTE = 14;
/** So weit vom linken Bildrand steht eine Taktzahl, deren Kante außerhalb des Bildes liegt. */
const RAND_PX = 12;

/**
 * Die Beschriftung im Stil „Welle“, mit derselben Matrix wie das Bild: die drei Bänder „Bass“, „Mitten“, „Höhen“ an der
 * eingepassten vorderen Kante (beim Mitlaufen ist das der Kopf), je in der Mitte ihrer Bahn und mit `band` für die Farbe;
 * die Takte (ohne Raster m:ss) an der linken Kante in die Tiefe — auf der Seite des Basses, wo auch die Fähnchen stehen
 * —, jeder `taktSchritt`-te, Phrasenanfänge fett und zusätzlich rechts. Keine Achsentitel, kein Pegel: Die Höhe ist
 * gestaltet, nicht gemessen. Format wie `beschriftung()` der Szene.
 *
 * @returns {{x: number, y: number, text: string, art: string, ausrichtung: string, staerke: number, band?: number,
 * fett?: boolean}[]}
 */
export function wellenBeschriftung({ sicht, raster, mvp, breitePx, hoehePx, hzMax, vorlauf, welt = WELT, abstandPx = 8 }) {
  const aus = [];
  if (!sicht || !(sicht.spanneS > 0) || !mvp || !(breitePx > 0) || !(hoehePx > 0)) return aus;
  const p = (x, y, z) => projiziere(mvp, x, y, z, breitePx, hoehePx);
  const neu = (q, dx, dy, text, art, ausrichtung, staerke, extra) => {
    if (q.sichtbar && q.y < hoehePx - 6) aus.push({ x: q.x + dx, y: q.y + dy, text, art, ausrichtung, staerke, ...extra });
  };
  const kante = welt.tiefe * (1 - klemme(vorlauf, 0, 0.5));
  for (const b of bandNamen(hzMax).namen) {
    const q = p(xWelt(zeileFuerHz(b.hz, hzMax), welt), 0, kante);
    neu(q, 0, UNTER_KANTE, b.text, 'band', 'mitte', 1, { band: b.band });
  }
  const z = (s) => zWelt(s - sicht.anfangS, sicht.spanneS, welt);
  const ende = sicht.anfangS + sicht.spanneS;
  const zeit = (s, text, staerke, fett) => {
    const zs = z(s);
    if (zs > kante + 1e-9) return;
    const links = p(0, 0, zs);
    if (links.sichtbar && links.x >= RAND_PX + 6.2 * text.length + ABSTAND) {
      neu(links, -ABSTAND, 0, text, 'zeit', 'rechts', staerke, { fett });
    } else {
      // Die linke Kante liegt außerhalb (Blick Flach: das Meer reicht über den Bildrand): Die Zahl steht am linken
      // Bildrand, wo ihre Taktlinie ihn schneidet — die Projektion einer Geraden ist eine Gerade.
      const rechts = p(welt.breite, 0, zs);
      const dx = rechts.x - links.x;
      if (Number.isFinite(dx) && Math.abs(dx) > 1e-6 && rechts.sichtbar) {
        const t = (RAND_PX - links.x) / dx;
        const y = links.y + t * (rechts.y - links.y);
        if (t > 0 && t < 1) neu({ x: RAND_PX, y, sichtbar: true }, 0, 0, text, 'zeit', 'links', staerke, { fett });
      }
    }
    if (fett) neu(p(welt.breite, 0, zs), ABSTAND, 0, text, 'zeit', 'links', staerke, { fett });
  };
  if (raster && raster.intervalS > 0 && raster.beatsPerBar >= 1) {
    const taktS = raster.beatsPerBar * raster.intervalS;
    const takte = sicht.spanneS / taktS;
    // Die Perspektive staucht die Takte zum Horizont: gemessen wird der Abstand zweier Takte in der Mitte des Wassers.
    const mitteA = p(welt.breite / 2, 0, kante / 2);
    const mitteB = p(welt.breite / 2, 0, kante / 2 - (welt.tiefe * taktS) / sicht.spanneS);
    const pxJeTakt = mitteA.sichtbar && mitteB.sichtbar ? Math.hypot(mitteB.x - mitteA.x, mitteB.y - mitteA.y) : 0;
    const schritt = taktSchritt(takte, pxJeTakt);
    const erster = Math.max(0, Math.ceil((sicht.anfangS - raster.ersterTaktS) / taktS - 1e-9));
    const letzter = Math.floor((ende - raster.ersterTaktS) / taktS + 1e-9);
    for (let n = Math.ceil(erster / schritt) * schritt; n <= letzter; n += schritt) {
      const phrase = n % PHRASE_TAKTE === 0;
      zeit(raster.ersterTaktS + n * taktS, `T ${n + 1}`, phrase ? 0.95 : 0.75, phrase);
    }
  } else {
    const schritt = ZEIT_SCHRITTE.find((s) => s >= sicht.spanneS / 6) ?? ZEIT_SCHRITTE[ZEIT_SCHRITTE.length - 1];
    for (let s = Math.ceil(sicht.anfangS / schritt) * schritt; s <= ende + 1e-9; s += schritt) {
      zeit(s, minutenText(s), s % 60 === 0 ? 0.95 : 0.75, s % 60 === 0);
    }
  }
  return duenneAus(aus, abstandPx);
}
