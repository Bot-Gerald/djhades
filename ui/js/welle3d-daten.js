// Die Daten der 3D-Ansicht eines Decks: Spalten, Stufen, Stückplan, HSG1, Speicher, Reihenfolge.
//
// Reine Rechnung ohne DOM, ohne `fetch`, ohne Zeitgeber.

export const SPALTE_FRAMES = 2048;
/** Spalten eines vollen Stücks (eine Anfrage an `/spektrogramm`). */
export const STUECK_SPALTEN = 512;
/** Frequenzzeilen je Spalte. */
export const ZEILEN = 128;
/** Stufen der Max-Pyramide. */
export const STUFEN = 4;
/** Spalten je Ebene des Texturatlas (die WebGL2-Mindestgarantie für eine Texturkante). */
export const EBENE_SPALTEN = 2048;
/** Höchstens so viele Ebenen bekommt der Atlas. */
export const EBENEN_MAX = 256;

/** Kopf des HSG1-Blocks (`engine/src/ressourcen/spektrogramm.rs`). */
const HSG1_KOPF = 44;
const HSG1_MAGIC = [0x48, 0x53, 0x47, 0x31];
/** Das Fenster der Engine: 2048 Frames, 1025 Bins. */
const FFT_FENSTER = 2048;
const BINS = FFT_FENSTER / 2 + 1;
/** Byte von −90 dB: Darunter ist eine Stelle still. */
const STILL_BYTE = 16;

/** Spaltenzahl jeder Stufe: `[C, ⌈C/2⌉, ⌈C/4⌉, ⌈C/8⌉]`. */
export function spaltenJeStufe(C) {
  const aus = [];
  for (let k = 0; k < STUFEN; k++) aus.push(Math.ceil(C / 2 ** k));
  return aus;
}

/**
 * Der mittlere Frame einer Spalte der Stufe k: das Mittel der Rahmenmitten aller Kinder, `2^k · 2048 ·
 * spalte + 2^k · 1024 − 256`. Daraus kommt jede Zeit einer Spalte, nie aus der Anfrage.
 *
 * @param {number} spalte
 * @param {number} stufe
 * @returns {number}
 */
export function mitteFrame(spalte, stufe) {
  const faktor = 2 ** stufe;
  return faktor * SPALTE_FRAMES * spalte + faktor * 1024 - 256;
}

function klemme(x, unten, oben) { return Math.min(oben, Math.max(unten, x)); }

/**
 * Welche Stufe die Fläche zeichnet. Gewählt wird die kleinste Stufe k ≤ 3 mit `n0 / 2^k ≤ nMax`; `morph`
 * blendet in der letzten halben Oktave vor der Grenze in Richtung Stufe k + 1, sodass die Fläche bei `morph =
 * 1` mit der von k + 1 bei `morph = 0` übereinstimmt — beim Wechsel ploppt nichts.
 *
 * @param {number} sichtSpalten0
 * @param {number} nMax höchste Zahl Gitterpunkte über die Spanne
 * @returns {{stufe: number, morph: number, punkteJeSpanne: number}}
 */
export function stufeFuer(sichtSpalten0, nMax) {
  let stufe = 0;
  while (stufe < STUFEN - 1 && sichtSpalten0 / 2 ** stufe > nMax) stufe += 1;
  const punkteJeSpanne = sichtSpalten0 / 2 ** stufe;
  const morph = stufe < STUFEN - 1
    ? klemme((Math.log2(punkteJeSpanne) - Math.log2(nMax) + 0.5) / 0.5, 0, 1)
    : 0;
  return { stufe, morph, punkteJeSpanne };
}

/**
 * Einen HSG1-Block lesen (Bytevertrag in `spektrogramm.rs`, little-endian): Magic, Version u16, Flags u16,
 * Spalten, Zeilen, Rate, hzMax (je u32), erster und letzter Frame (u64, letzter ausschließlich), hzMin (u32),
 * danach `spalten · zeilen` Bytes spaltenweise. Passt die Länge nicht, kommt der Kopf trotzdem mit
 * (`fehler: 'laenge'`) — so erkennt `pruefeAntwort` auch eine leere Antwort hinter dem Dateiende.
 *
 * @param {ArrayBuffer|Uint8Array} puffer
 * @returns {{version: number, flags: number, spalten: number, zeilen: number, rate: number, hzMax: number,
 *   ersterFrame: number, letzterFrame: number, hzMin: number, zellen: Uint8Array}
 *   | {fehler: 'kurz'|'magic'|'version'|'laenge'}}
 */
export function liesHsg1(puffer) {
  const bytes = ArrayBuffer.isView(puffer)
    ? new Uint8Array(puffer.buffer, puffer.byteOffset, puffer.byteLength)
    : puffer instanceof ArrayBuffer ? new Uint8Array(puffer) : null;
  if (!bytes || bytes.byteLength < HSG1_KOPF) return { fehler: 'kurz' };
  for (let i = 0; i < 4; i++) if (bytes[i] !== HSG1_MAGIC[i]) return { fehler: 'magic' };
  const v = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const version = v.getUint16(4, true);
  if (version !== 1) return { fehler: 'version' };
  const kopf = {
    version,
    flags: v.getUint16(6, true),
    spalten: v.getUint32(8, true),
    zeilen: v.getUint32(12, true),
    rate: v.getUint32(16, true),
    hzMax: v.getUint32(20, true),
    ersterFrame: Number(v.getBigUint64(24, true)),
    letzterFrame: Number(v.getBigUint64(32, true)),
    hzMin: v.getUint32(40, true),
  };
  const zellen = kopf.spalten * kopf.zeilen;
  if (bytes.byteLength !== HSG1_KOPF + zellen) return { fehler: 'laenge', ...kopf };
  return { ...kopf, zellen: bytes.subarray(HSG1_KOPF, HSG1_KOPF + zellen) };
}

/**
 * Der Stückplan eines Tracks in Frames: `C = ⌊frames / 2048⌋` Spalten (die letzte Teilspalte wird nicht
 * angefragt), volle Stücke zu 512 Spalten, der Rest in absteigenden Zweierpotenzen. Jedes Stück beginnt auf einem
 * Vielfachen seiner Größe — nur bei 2^p Spalten ordnet die Engine jeden Rahmen der richtigen Spalte zu, und kein
 * Stück überschreitet eine Ebene des Atlas.
 *
 * @param {number} frames
 * @param {number} rate
 * @returns {{spalten: number, eintraege: {nr: number, spalteVon: number, spalten: number, vonFrame: number,
 * bisFrame: number, vonS: number, bisS: number}[]}}
 */
export function stueckPlan(frames, rate) {
  const C = Math.max(0, Math.floor(frames / SPALTE_FRAMES));
  const eintraege = [];
  const neu = (spalteVon, spalten) => {
    const vonFrame = SPALTE_FRAMES * spalteVon;
    const bisFrame = SPALTE_FRAMES * (spalteVon + spalten);
    eintraege.push({ nr: eintraege.length, spalteVon, spalten, vonFrame, bisFrame, vonS: vonFrame / rate, bisS: bisFrame / rate });
  };
  let spalte = 0;
  while (spalte + STUECK_SPALTEN <= C) {
    neu(spalte, STUECK_SPALTEN);
    spalte += STUECK_SPALTEN;
  }
  for (let teil = STUECK_SPALTEN / 2; teil >= 1; teil /= 2) {
    if (spalte + teil <= C) {
      neu(spalte, teil);
      spalte += teil;
    }
  }
  return { spalten: C, eintraege };
}

/** Die Anfrage eines Eintrags an `/spektrogramm`. `String(vonS)` ist verlustfrei: Die Engine trifft den Frame. */
export function anfrageUrl(eintrag, { pfad, token, zeilen = ZEILEN }) {
  const suche = new URLSearchParams({
    pfad: String(pfad),
    token: String(typeof token === 'function' ? token() : token),
    von_s: String(eintrag.vonS),
    bis_s: String(eintrag.bisS),
    spalten: String(eintrag.spalten),
    zeilen: String(zeilen),
  });
  return '/spektrogramm?' + suche.toString();
}

/** Die Spalte, in die die Engine einen Rahmen legt — `spektrum.rs` in Doppelgenauigkeit, Schritt für Schritt gleich. */
export function engineSpalte(rahmenAbstand, spanneFrames, spalten) {
  return Math.min(Math.trunc((rahmenAbstand / spanneFrames) * spalten), spalten - 1);
}

/**
 * Passt eine Antwort zu ihrem Eintrag? `bild` ist das Ergebnis von `liesHsg1`. Endet die Datei vor dem Stück
 * (`ersterFrame` stimmt, `letzterFrame` kleiner), heißt es `kuerzer` — die Seite plant dann neu.
 *
 * @returns {null | {grund: 'magic'|'version'|'spalten'|'zeilen'|'rate'|'erster'|'laenge'}
 */
export function pruefeAntwort(bild, eintrag, rate) {
  if (!bild || bild.fehler === 'kurz') return { grund: 'laenge' };
  if (bild.fehler === 'magic' || bild.fehler === 'version') return { grund: bild.fehler };
  if (bild.spalten !== eintrag.spalten) return { grund: 'spalten' };
  if (bild.zeilen !== ZEILEN) return { grund: 'zeilen' };
  if (bild.rate !== rate) return { grund: 'rate' };
  if (bild.ersterFrame !== eintrag.vonFrame) return { grund: 'erster' };
  if (bild.letzterFrame < eintrag.bisFrame) return { grund: 'kuerzer', letzterFrame: bild.letzterFrame };
  if (bild.letzterFrame !== eintrag.bisFrame || bild.fehler) return { grund: 'laenge' };
  return null;
}

/**
 * Die Ebenen des Texturatlas: je Stufe `⌈C_k / 2048⌉` (mindestens eine), fortlaufend. Mehr als `ebenenMax` —
 * dann ist der Track für die Ansicht zu lang (`null`).
 *
 * @returns {{offsets: number[], ebenen: number}|null}
 */
export function ebenenPlan(C, ebenenMax = EBENEN_MAX) {
  const offsets = [];
  let ebenen = 0;
  for (const ck of spaltenJeStufe(C)) {
    offsets.push(ebenen);
    ebenen += Math.max(1, Math.ceil(ck / EBENE_SPALTEN));
  }
  return ebenen > ebenenMax ? null : { offsets, ebenen };
}

/**
 * Welche FFT-Bins eine Zeile trägt — wie `spektrum.rs`: `von = ⌊zhz(z) / hzJeBin⌋`,
 * `bis = max(⌈zhz(z + 1) / hzJeBin⌉, von + 1)`, mit `zhz(z) = hzMin · (hzMax / hzMin)^(z / zeilen)` und
 * `hzMax = ⌊rate / 2⌋`.
 *
 * @returns {{von: number, bis: number}[]}
 */
export function zeilenBins(rate, zeilen = ZEILEN, hzMin = 20) {
  const hzMax = Math.floor(rate / 2);
  const hzJeBin = rate / FFT_FENSTER;
  const unten = Math.max(hzMin, 1);
  const oben = Math.max(hzMax, hzMin + 1);
  const zhz = (z) => unten * (oben / unten) ** (z / Math.max(zeilen, 1));
  const aus = [];
  for (let z = 0; z < zeilen; z++) {
    const von = Math.min(Math.floor(zhz(z) / hzJeBin), BINS - 1);
    const bis = Math.min(Math.max(Math.ceil(zhz(z + 1) / hzJeBin), von + 1), BINS);
    aus.push({ von, bis });
  }
  return aus;
}

/**
 * Die Stützstellen der Bass-Glättung. Unten teilen sich mehrere Zeilen einen Bin und tragen dieselben Bytes
 * (Terrassen). Je Gruppe gleicher Bins gilt ihre Mitte als Stützstelle mit dem Wert ihrer ersten Zeile; dazwischen
 * wird linear verbunden (`a`, `b` Zeilen der Quelle, `w` Gewicht von `b`).
 *
 * @returns {{a: Int16Array, b: Int16Array, w: Float32Array}}
 */
export function bassStuetzen(rate, zeilen = ZEILEN) {
  const bins = zeilenBins(rate, zeilen);
  const gruppen = [];
  for (let z = 0; z < zeilen; z++) {
    const g = gruppen[gruppen.length - 1];
    if (g && bins[z].von === bins[g.erste].von && bins[z].bis === bins[g.erste].bis) g.letzte = z;
    else gruppen.push({ erste: z, letzte: z });
  }
  const mitte = (g) => (g.erste + g.letzte) / 2;
  const a = new Int16Array(zeilen);
  const b = new Int16Array(zeilen);
  const w = new Float32Array(zeilen);
  let g = 0;
  for (let z = 0; z < zeilen; z++) {
    while (g + 1 < gruppen.length && mitte(gruppen[g + 1]) <= z) g += 1;
    const sg = mitte(gruppen[g]);
    if (z < sg || g + 1 >= gruppen.length) {
      a[z] = gruppen[z < sg ? 0 : g].erste;
      b[z] = a[z];
      w[z] = 0;
    } else {
      a[z] = gruppen[g].erste;
      b[z] = gruppen[g + 1].erste;
      w[z] = (z - sg) / (mitte(gruppen[g + 1]) - sg);
    }
  }
  return { a, b, w };
}

/**
 * Eine Spalte glätten: `ziel[z] = round((1 − w) · quelle[a] + w · quelle[b])`. Quelle und Ziel müssen getrennt
 * sein.
 */
export function glaetteSpalte(quelle, ziel, stuetzen) {
  if (quelle.buffer === ziel.buffer && quelle.byteOffset < ziel.byteOffset + ziel.byteLength
      && ziel.byteOffset < quelle.byteOffset + quelle.byteLength) {
    throw new Error('glaetteSpalte braucht getrennte Quelle und Ziel.');
  }
  const { a, b, w } = stuetzen;
  for (let z = 0; z < ziel.length; z++) ziel[z] = Math.round((1 - w[z]) * quelle[a[z]] + w[z] * quelle[b[z]]);
}

/**
 * Der Wert an Gitterspalte `c` der Stufe `k` mit Geomorphing — der JS-Zwilling von `wertMorph` im Shader,
 * Zeile für Zeile gleich, für den Test und die Diagnose. `stufen` sind die vier Bytefelder des
 * Spaltenspeichers, `C_k` folgt aus ihrer Länge. Shader zum Vergleich:
 *
 * @param {Uint8Array[]} stufen
 * @returns {number} Byte 0 … 255 (gebrochen beim Morphen)
 */
export function morphWert(stufen, k, c, z, morph) {
  const roh = (stufe, spalte, zeile) => {
    const ck = stufen[stufe].length / ZEILEN;
    if (spalte < 0 || spalte >= ck) return 0;
    return stufen[stufe][spalte * ZEILEN + klemme(zeile, 0, ZEILEN - 1)];
  };
  const mische = (x, y, t) => x * (1 - t) + y * t;
  const fein = roh(k, c, z);
  if (morph <= 0 || fein < 0.5) return fein;
  const k1 = Math.min(k + 1, STUFEN - 1);
  const m = c >> 1;
  const gerade = (c & 1) === 0;
  const ea = gerade ? m - 1 : m;
  const eb = gerade ? m : m + 1;
  const w = gerade ? 0.75 : 0.25;
  const letzte = stufen[k1].length / ZEILEN - 1;
  const ga = roh(k1, klemme(ea, 0, letzte), z);
  const gb = roh(k1, klemme(eb, 0, letzte), z);
  if (ga < 0.5 || gb < 0.5) return fein;
  return mische(fein, mische(ga, gb, w), morph);
}

/**
 * Die CPU-Kopie des ganzen Tracks: je Stufe ein Bytefeld `C_k · 128`, spaltenweise wie der Atlas, alles 0 =
 * fehlt. Beim Eintragen werden die Bytes auf mindestens 1 gehoben (echte Stille ist nicht „fehlt“), je Spalte
 * geglättet (Bass) und in die Pyramide gepoolt: Eine Elternspalte ist das Maximum ihrer Kinder — fehlt eines,
 * bleibt sie 0.
 */
export class Spaltenspeicher {
  #stufen;
  #stuetzen;
  #hilf = new Uint8Array(ZEILEN);

  constructor(C, rate) {
    this.C = C;
    this.rate = rate;
    this.spalten = spaltenJeStufe(C);
    this.#stufen = this.spalten.map((ck) => new Uint8Array(ck * ZEILEN));
    this.#stuetzen = bassStuetzen(rate);
  }

  /**
   * Ein Stück eintragen. `zellen` sind die HSG1-Zellen des Eintrags (spaltenweise, `spalten · 128`).
   * @returns {{stufe: number, spalteVon: number, anzahl: number}[]} was sich je Stufe geändert hat (für den Upload)
   */
  setzeEintrag(eintrag, zellen) {
    const { spalteVon, spalten } = eintrag;
    if (!zellen || zellen.length !== spalten * ZEILEN) throw new Error('Die Zellen passen nicht zum Eintrag.');
    if (spalteVon < 0 || spalteVon + spalten > this.C) throw new Error('Der Eintrag liegt außerhalb des Tracks.');
    const s0 = this.#stufen[0];
    for (let i = 0; i < spalten; i++) {
      for (let z = 0; z < ZEILEN; z++) {
        const b = zellen[i * ZEILEN + z];
        this.#hilf[z] = b > 0 ? b : 1;
      }
      const ziel = (spalteVon + i) * ZEILEN;
      glaetteSpalte(this.#hilf, s0.subarray(ziel, ziel + ZEILEN), this.#stuetzen);
    }
    const bereiche = [{ stufe: 0, spalteVon, anzahl: spalten }];
    let von = spalteVon;
    let bis = spalteVon + spalten;
    for (let k = 1; k < STUFEN; k++) {
      von = Math.floor(von / 2);
      bis = Math.min(Math.ceil(bis / 2), this.spalten[k]);
      this.#poole(k, von, bis);
      bereiche.push({ stufe: k, spalteVon: von, anzahl: bis - von });
    }
    return bereiche;
  }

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

  /** Das Bytefeld der Stufe k. */
  stufe(k) { return this.#stufen[k]; }

  geladen(spalte0) {
    return spalte0 >= 0 && spalte0 < this.C && this.#stufen[0][spalte0 * ZEILEN] > 0;
  }

  luecken() {
    const s0 = this.#stufen[0];
    let n = 0;
    for (let c = 0; c < this.C; c++) if (s0[c * ZEILEN] === 0) n += 1;
    return n;
  }

  /**
   * Die lauteste Frequenz in einem Zeitbereich (Diagnose): je Zeile der Median über die geladenen Spalten, deren
   * Mitte im Bereich liegt; die Zeile mit dem größten Median (ein Lauf gleich lauter Zeilen: seine Mitte) als Hz
   * ihrer Zeilenmitte. `'still'`, wenn der größte Median höchstens dem Byte von −90 dB entspricht; `null` ohne Daten.
   *
   * @returns {number|'still'|null}
   */
  spitzeHz(vonS, bisS, hzMax) {
    const s0 = this.#stufen[0];
    const von = Math.max(0, Math.ceil((vonS * this.rate - mitteFrame(0, 0)) / SPALTE_FRAMES));
    const bis = Math.min(this.C - 1, Math.floor((bisS * this.rate - mitteFrame(0, 0)) / SPALTE_FRAMES));
    const spalten = [];
    for (let c = von; c <= bis; c++) if (s0[c * ZEILEN] > 0) spalten.push(c);
    if (spalten.length === 0) return null;
    const werte = new Uint8Array(spalten.length);
    const median = new Float64Array(ZEILEN);
    for (let z = 0; z < ZEILEN; z++) {
      for (let i = 0; i < spalten.length; i++) werte[i] = s0[spalten[i] * ZEILEN + z];
      werte.sort();
      const h = werte.length >> 1;
      median[z] = werte.length % 2 ? werte[h] : (werte[h - 1] + werte[h]) / 2;
    }
    let groesster = -1;
    let lauf = [0, 0];
    for (let z = 0; z < ZEILEN; z++) {
      if (median[z] > groesster) {
        groesster = median[z];
        lauf = [z, z];
      } else if (median[z] === groesster && lauf[1] === z - 1) {
        lauf[1] = z;
      }
    }
    if (groesster <= STILL_BYTE) return 'still';
    const zeile = (lauf[0] + lauf[1]) / 2 + 0.5;
    return 20 * (hzMax / 20) ** (zeile / ZEILEN);
  }
}

/** Die Sekunden der Hotcues und des Cues — aus einer Liste oder aus `{hotcues, cueS}`. */
function markenSekunden(marken) {
  const liste = Array.isArray(marken)
    ? marken
    : marken && typeof marken === 'object' ? [...(Array.isArray(marken.hotcues) ? marken.hotcues : []), marken.cueS] : [];
  return liste.filter((s) => Number.isFinite(s));
}

/**
 * Welches Stück als nächstes, vor jedem Stück neu bewertet: (1) fehlende Stücke in der Sicht nach Abstand ihrer
 * Mitte zum Kopf (liegt er außerhalb: zur Sichtmitte), Vergangenheit zählt × 1,5 — Vordergrund; (2) das Stück
 * am Ziel — Vordergrund; (3) Stücke an Hotcues und Cue nach Abstand zum Kopf; (4) der Horizont [Kopf − 180 s,
 * Kopf + 540 s], Vergangenheit × 1,5. `stand` je Eintrag: 0 fehlt, 1 lädt, 2 da, 3 nicht lesbar. `marken` sind
 * die Sekunden der Hotcues und des Cues (eine Liste; `{hotcues, cueS}` geht auch).
 *
 * @returns {{nr: number, vordergrund: boolean}|null}
 */
export function naechstesStueck({ plan, stand, kopfS, sicht, zielS, marken, rate }) {
  const eintraege = plan?.eintraege ?? [];
  if (eintraege.length === 0) return null;
  const fehlt = (i) => (stand?.[i] ?? 0) === 0;
  const von = (e) => (rate > 0 ? e.vonFrame / rate : e.vonS);
  const bis = (e) => (rate > 0 ? e.bisFrame / rate : e.bisS);
  const kopf = Number.isFinite(kopfS) ? kopfS : 0;
  const gewicht = (mitte, bezug) => (mitte < bezug ? (bezug - mitte) * 1.5 : mitte - bezug);
  const naechstes = (unten, oben, bezug) => {
    let beste = -1;
    let besterAbstand = Infinity;
    for (let i = 0; i < eintraege.length; i++) {
      const e = eintraege[i];
      if (!fehlt(i) || bis(e) <= unten || von(e) >= oben) continue;
      const d = gewicht((von(e) + bis(e)) / 2, bezug);
      if (d < besterAbstand) { beste = i; besterAbstand = d; }
    }
    return beste;
  };
  const bei = (s) => eintraege.findIndex((e) => s >= von(e) && s < bis(e));

  if (sicht && sicht.spanneS > 0) {
    const ende = sicht.anfangS + sicht.spanneS;
    const bezug = kopf >= sicht.anfangS && kopf <= ende ? kopf : sicht.anfangS + sicht.spanneS / 2;
    const i = naechstes(sicht.anfangS, ende, bezug);
    if (i >= 0) return { nr: eintraege[i].nr, vordergrund: true };
  }
  if (Number.isFinite(zielS)) {
    const i = bei(zielS);
    if (i >= 0 && fehlt(i)) return { nr: eintraege[i].nr, vordergrund: true };
  }
  let beste = -1;
  let besterAbstand = Infinity;
  for (const s of markenSekunden(marken)) {
    const i = bei(s);
    if (i >= 0 && fehlt(i) && Math.abs(s - kopf) < besterAbstand) { beste = i; besterAbstand = Math.abs(s - kopf); }
  }
  if (beste >= 0) return { nr: eintraege[beste].nr, vordergrund: false };
  const i = naechstes(kopf - 180, kopf + 540, kopf);
  return i >= 0 ? { nr: eintraege[i].nr, vordergrund: false } : null;
}

/**
 * Was eine Antwort von `/spektrogramm` bedeutet: `ok`, `geaendert` (eine andere Quellenfassung oder
 * `QuelleGeaendert`), `voll` (eine Warteschlange der Engine ist voll), `belegt` (423), `unlesbar` (404), `kaputt`
 * (500), `anders` (jedes andere Nein), `netz` (keine Antwort, Status 0).
 *
 * @returns {'ok'|'geaendert'|'voll'|'belegt'|'unlesbar'|'kaputt'|'anders'|'netz'}
 */
export function fehlerArt(status, text, fassungAlt, fassungNeu) {
  const satz = String(text ?? '');
  if (status === 200) return fassungAlt && fassungNeu && fassungAlt !== fassungNeu ? 'geaendert' : 'ok';
  if (status === 422) {
    if (/Abgewiesen\(/.test(satz)) return 'voll';
    if (/QuelleGeaendert/.test(satz)) return 'geaendert';
    return 'anders';
  }
  if (status === 423) return 'belegt';
  if (status === 404) return 'unlesbar';
  if (status === 500) return 'kaputt';
  if (status === 0) return 'netz';
  return 'anders';
}
