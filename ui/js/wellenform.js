import { quellenFassung, deckWellenBeleg, quelleStand, quellenAbruf, quelleAntwort } from './quellen-fassung.js';
import { grafikAntwort } from './grafik-laden.js';
import { wellenPaletteRevision } from './wellenpalette.js';
import { zeichneWelle, vergiss, MIN_BILDPUNKTE } from './pult-welle.js';
// Wellenform: die binäre .wfm-Datei holen und ins Canvas zeichnen.
//
// Die Spitzenwerte kommen als Binärdatei per HTTP, nicht durch den WebSocket.

/** Muss zu MAGIC in engine/src/analyze/waveform.rs passen. */
const MAGIC = 'HWF1';

/** Muss zu KOPF_BYTES passen. */
const KOPF_BYTES = 32;

/** Muss zu BYTES_PRO_BUCKET passen: [peak, low, mid, high]. */
const BYTES_PRO_BUCKET = 4;

/**
 * Holt eine .wfm-Datei und packt sie aus.
 * @param {string} url
 * @returns {Promise<{abtastrate: number, stride: number, buckets: number,
 *                    frames: number, baender: boolean, werte: Uint8Array}>}
 */
export async function hole(url, { trackGeneration = null, signal } = {}) {
  // Mit Zeitlimit: Ohne es hängt ein Abruf, der nie antwortet, für immer —
  // und weil er nie im catch landet, bleibt die URL blockiert.
  const adresse = new URL(url, 'http://hades.invalid');
  const pfad = adresse.searchParams.get('pfad');
  const auftrag = pfad ? quellenAbruf(pfad) : null;
  const antwort = await grafikAntwort(url, { signal });
  const puffer = await antwort.arrayBuffer();
  if (puffer.byteLength < KOPF_BYTES) throw new Error('Wellenform-Datei zu kurz');

  const sicht = new DataView(puffer);
  const kennung = String.fromCharCode(
    sicht.getUint8(0), sicht.getUint8(1), sicht.getUint8(2), sicht.getUint8(3),
  );
  if (kennung !== MAGIC) throw new Error(`Fremdes Dateiformat: "${kennung}"`);

  const version = sicht.getUint16(4, true);
  if (version !== 1) throw new Error(`Wellenform-Version ${version} unbekannt`);

  const flags = sicht.getUint16(6, true);
  const abtastrate = sicht.getUint32(8, true);
  const stride = sicht.getUint32(12, true);
  const buckets = sicht.getUint32(16, true);
  // Die Frame-Zahl ist u64. Für Tracklängen ist das weit innerhalb des
  // sicheren Zahlenbereichs von JavaScript, deshalb Number statt BigInt.
  const frames = Number(sicht.getBigUint64(20, true));

  const erwartet = KOPF_BYTES + buckets * BYTES_PRO_BUCKET;
  if (puffer.byteLength < erwartet) {
    throw new Error(`Wellenform unvollständig: ${puffer.byteLength} statt ${erwartet} Byte`);
  }

  const deckBeleg = deckWellenBeleg(antwort, url, trackGeneration);
  if (auftrag && !quelleAntwort(auftrag, antwort)) throw Error('Die Wellenantwort gehört zu einer früheren Quellenprüfung.');
  return {
    quellenFassung: quellenFassung(antwort.headers.get('x-hades-quellen-fassung')),
    deckBeleg,
    abtastrate,
    stride,
    buckets,
    frames,
    baender: (flags & 1) !== 0,
    werte: new Uint8Array(puffer, KOPF_BYTES, buckets * BYTES_PRO_BUCKET),
  };
}

/**
 * Die Übersicht über einen ganzen Track.
 *
 * Zwei übereinanderliegende Canvas: das untere gedämpft, das obere in der
 * Signalfarbe. Der Fortschritt beschneidet nur das obere per `clip-path` —
 * so kostet die Fortschrittsanzeige keinen einzigen Zeichenbefehl.
 */
export class Uebersicht {
  /**
   * @param {HTMLElement} wurzel Der Behälter mit den beiden Canvas und dem Zeiger
   */
  constructor(wurzel) {
    this.wurzel = wurzel;
    this.dumpf = wurzel.querySelector('[data-rolle="wf-dumpf"]');
    this.hell = wurzel.querySelector('[data-rolle="wf-hell"]');
    this.zeiger = wurzel.querySelector('[data-rolle="wf-zeiger"]');
    /** @type {{werte: Uint8Array, buckets: number}|null} */
    this.daten = null;
    // Hier STANDEN sechs Merker der fremden Welle und ihr eigenes Canvas `wf-fremd`.
    // Beides ist gefallen - der Vergleich ist keine zweite Welle mehr, sondern eine
    // dritte Spur unter der Nahansicht (`Ausschnitt.setzeFremd`).
    this.fortschritt = 0;
    this.marken = [];
    this.letzteCues = '';
    /** Die titelgebundenen Marken, getrennt von den Hotcues. */
    this.titelmarken = [];
    this.letzteTitelmarken = '';
    /** Merker, damit nicht bei jedem Bild dieselbe CSS-Zeichenkette gesetzt wird. */
    this.letzterFortschritt = -1;

    // Größe nur bei echter Änderung neu setzen. `canvas.width = …` verwirft den Inhalt
    // und fordert neuen Speicher an — das pro Bild zu tun, ist die klassische Ursache
    // für konstant hohe GPU-Last.
    this.beobachter = new ResizeObserver(() => this.planeNeuzeichnen());
    this.beobachter.observe(wurzel);

    // Ein einmaliger Listener reicht nicht, weil sich die Schwelle mit dem Wert selbst
    // ändert.
    this.beobachteDichte();
  }

  beobachteDichte() {
    const dpr = window.devicePixelRatio || 1;
    const abfrage = window.matchMedia(`(resolution: ${dpr}dppx)`);
    const neu = () => {
      if ((window.devicePixelRatio || 1) === dpr) return;
      abfrage.removeEventListener('change', neu);
      window.removeEventListener('resize', neu);
      this.planeNeuzeichnen();
      this.beobachteDichte();
    };
    abfrage.addEventListener('change', neu);
    // Den Zoom der Seite zählt WebKit nicht zur Auflösung; dort meldet ihn nur ihre neue Größe.
    window.addEventListener('resize', neu);
  }

  /** Sammelt schnelle Größenänderungen zu einem Neuzeichnen zusammen. */
  planeNeuzeichnen() {
    if (this.geplant) return;
    this.geplant = true;
    requestAnimationFrame(() => {
      this.geplant = false;
      this.zeichne();
    });
  }

  /**
   * Übernimmt neue Wellenformdaten und zeichnet sie.
   * @param {{werte: Uint8Array, buckets: number}|null} daten
   */
  setzeDaten(daten) {
    this.daten = daten;
    this.fortschritt = 0;
    this.letzterFortschritt = -1;
    this.zeichne();
  }

  /**
   * Eine fremde Welle über der eigenen stört beim Lesen: Zwei Wellen übereinander
   * sind zwei Formen, die man erst auseinanderhalten muss, bevor man etwas ablesen
   * kann — und abzulesen ist am Vergleich ohnehin nicht die Form, sondern der
   * Schlag.
   *
   * Der Vergleich ist jetzt eine dritte, beschriftete Spur unter der
   * Nahansicht: `Ausschnitt.setzeFremd`. Diese Methode und das Canvas sind
   * ersatzlos gefallen, mitsamt den sechs Merkern im Konstruktor.
   */

  /**
   * Setzt den Abspielfortschritt.
   *
   * Wird pro Bild aufgerufen, macht aber nur etwas, wenn sich der Wert um
   * mehr als ein Tausendstel geändert hat — darunter sieht man nichts, und
   * jede Zuweisung an `style` erzwingt sonst eine neue Layout-Runde.
   * @param {number} anteil 0…1
   */
  setzeFortschritt(anteil) {
    if (this.paletteRevision !== wellenPaletteRevision) this.planeNeuzeichnen();
    const a = Math.min(1, Math.max(0, anteil));
    if (Math.abs(a - this.letzterFortschritt) < 0.001) return;
    this.letzterFortschritt = a;
    this.fortschritt = a;
    if (this.hell) this.hell.style.clipPath = `inset(0 ${(1 - a) * 100}% 0 0)`;
    if (this.zeiger) this.zeiger.style.transform = `translateX(${a * 100}cqw)`;
  }

  /**
   * Setzt die Hotcue-Marken über die Wellenform.
   *
   * Schlichte Elemente statt Canvas: Die Wellenform wird nur bei
   * Trackwechsel und Grössenänderung gezeichnet, die Marken ändern sich
   * dazwischen. Sie in den Zeichenpfad zu nehmen hiesse, ihn für jeden
   * gesetzten Cue anzuwerfen.
   *
   * @param {Array<number|null>} cues Positionen in Sekunden, `null` wo keiner sitzt
   * @param {number} dauerS
   * @param {string[]} farben Eine Farbe je Cue, in derselben Reihenfolge
   * @param {string[]} [schriften] Die Schriftfarbe je Cue, ebenso geordnet
   */
  setzeHotcues(cues, dauerS, farben, schriften) {
    const gueltig = dauerS > 0;
    // Ein Schlüssel aus allem, was die Marken bestimmt: Ohne ihn baut jedes
    // Bild acht Elemente neu.
    const schluessel = gueltig ? `${dauerS}|${cues.join(',')}` : '';
    if (schluessel === this.letzteCues) return;
    this.letzteCues = schluessel;

    for (const alt of this.marken) alt.remove();
    this.marken = [];
    if (!gueltig) return;

    cues.forEach((t, i) => {
      if (t === null || t === undefined || !Number.isFinite(t)) return;
      const marke = document.createElement('div');
      marke.className = 'wf-cue';
      marke.setAttribute('aria-hidden', 'true');
      marke.style.transform = `translateX(${Math.min(1, Math.max(0, t / dauerS)) * 100}cqw)`;
      marke.style.setProperty('--cue-farbe', farben[i] ?? 'currentColor');
      if (schriften?.[i]) marke.style.setProperty('--cue-schrift', schriften[i]);
      marke.dataset.nummer = String(i + 1);
      this.wurzel.append(marke);
      this.marken.push(marke);
    });
  }

  /**
   * Setzt die titelgebundenen Marken über die Wellenform.
   *
   * Dieselbe Mechanik wie bei den Hotcues (Elemente, `cqw`), aber eine eigene
   * Gestalt: gestrichelter Strich, die Fahne mit dem Namen unten — oben stehen die
   * Ziffern der Hotcues, und eine Marke ist kein Hotcue. Ohne Marke entsteht kein
   * Element.
   *
   * @param {Array<{id: number, name: string, s: number}>} marken
   * @param {number} dauerS
   */
  setzeTitelmarken(marken, dauerS) {
    // Ein Neubau nähme einer fokussierten Marke den Fokus: Er kehrt auf dieselbe Kennung zurück, wenn es sie noch gibt.
    const gueltig = dauerS > 0 && Array.isArray(marken) && marken.length > 0;
    const schluessel = gueltig
      ? `${dauerS}|${marken.map((m) => `${m.id}:${m.s}:${m.name}`).join('|')}`
      : '';
    if (schluessel === this.letzteTitelmarken) return;
    this.letzteTitelmarken = schluessel;

    const hatteFokus = this.titelmarken.find((alt) => alt === document.activeElement)?.dataset.marke ?? null;
    for (const alt of this.titelmarken) alt.remove();
    this.titelmarken = [];
    if (!gueltig) return;

    for (const m of marken) {
      if (!Number.isFinite(m?.s)) continue;
      const marke = document.createElement('div');
      marke.className = 'wf-titelmarke';
      // Ein Fokusziel: Mit Tab erreichbar, Enter, Leertaste oder die Menütaste öffnen ihr Menü
      // (`index.js`). Die Maus geht weiter durch sie hindurch auf die Welle (`pointer-events: none`).
      marke.tabIndex = 0;
      marke.setAttribute('role', 'button');
      marke.setAttribute('aria-haspopup', 'dialog');
      marke.setAttribute('aria-label', `Titelmarke „${m.name}“ bei ${minSek(m.s)} — Enter öffnet das Menü`);
      marke.style.transform = `translateX(${Math.min(1, Math.max(0, m.s / dauerS)) * 100}cqw)`;
      marke.dataset.name = m.name;
      marke.dataset.marke = String(m.id);
      this.wurzel.append(marke);
      this.titelmarken.push(marke);
      if (hatteFokus !== null && marke.dataset.marke === hatteFokus) marke.focus({ preventScroll: true });
    }
  }

  /** Zeichnet beide Canvas neu. Nur bei Trackwechsel und echtem Resize. */
  zeichne() {
    this.paletteRevision = wellenPaletteRevision;
    const breiteCss = this.wurzel.clientWidth;
    const hoeheCss = this.wurzel.clientHeight;
    if (breiteCss < 1 || hoeheCss < 1) return;

    const dpr = window.devicePixelRatio || 1;
    const breite = Math.round(breiteCss * dpr);
    const hoehe = Math.round(hoeheCss * dpr);

    const stil = getComputedStyle(this.wurzel);
    const grund = stil.getPropertyValue('--wf-grund').trim() || '#0c0c0b';
    // Die Bandfarben nach dem Vorbild verbreiteter DJ-Software: Bass blau, Mitten orange, Höhen weiss.
    const bandfarben = [
      stil.getPropertyValue('--wf-tief').trim() || '#3565c4',
      stil.getPropertyValue('--wf-mitte').trim() || '#d58838',
      stil.getPropertyValue('--wf-hoch').trim() || '#e9e5da',
    ];
    const einfarbig = stil.getPropertyValue('--wf-hell').trim() || '#dc9b40';

    const spalten = this.spaltenwerte(breite);
    const hatBaender = this.daten?.baender ?? false;

    for (const [leinwand, deckung] of [
      // Das untere Canvas zeigt den ungespielten Rest gedämpft, das obere
      // dasselbe in voller Farbe. Beschnitten wird nur das obere.
      [this.dumpf, 0.32],
      [this.hell, 1.0],
    ]) {
      if (!leinwand) continue;
      if (leinwand.width !== breite || leinwand.height !== hoehe) {
        leinwand.width = breite;
        leinwand.height = hoehe;
        leinwand.style.width = `${breiteCss}px`;
        leinwand.style.height = `${hoeheCss}px`;
      }
      // `willReadFrequently` wird hier bewusst nicht gesetzt: es erzwingt
      // Software-Rendering und macht die ganze Mühe zunichte.
      const ctx = leinwand.getContext('2d', { alpha: false, desynchronized: true });
      if (!ctx) continue;
      // Aus dem gemeinsamen Zeichner. Unten liegt, was kommt, in voller Farbe; das obere Canvas, beschnitten auf den
      // gespielten Teil, zeigt dasselbe gedämpft.
      if (this.daten && zeichneWelle(ctx, {
        b: breite, h: hoehe, daten: this.daten, sek: 1, art: leinwand === this.hell ? 2 : 1, kopf: 0, positionS: 0,
        rate: this.daten.buckets / breite, mitte: hoehe / 2, hoch: hoehe / 2 - dpr, dpr, farben: bandfarben.map(farbZahl), palette: { grund: farbZahl(grund) }, raster: null,
      })) continue;
      ctx.fillStyle = grund;
      ctx.fillRect(0, 0, breite, hoehe);
      if (!spalten) {
        // Auch hier die Nulllinie - aus demselben Grund wie in
        // `Ausschnitt.zeichneRuhe`, nur an der zweiten Stelle.
        //
        //     canvas 608x54: 0,00 % anders als Grund canvas 608x54: 0,00 % anders als
        //     Grund wf-nah 608x34: 3,10 % anders als Grund
        const dick = Math.max(1, Math.round(dpr));
        ctx.fillStyle = stil.getPropertyValue('--wf-rand').trim() || '#33322f';
        ctx.fillRect(0, Math.round((hoehe - dick) / 2), breite, dick);
        continue;
      }

      const mitte = hoehe / 2;
      // Ein einziger Path2D je Band statt eines fillRect je Spalte: bei 1800 Spalten und
      // zwei Decks ist das der Unterschied zwischen 60 fps und 30 fps.
      const zeichneBand = (werte, farbe) => {
        const pfad = new Path2D();
        for (let x = 0; x < breite; x++) {
          const h = Math.max(1, (werte[x] / 255) * mitte);
          pfad.rect(x, mitte - h, 1, 2 * h);
        }
        ctx.fillStyle = farbe;
        ctx.fill(pfad);
      };

      if (hatBaender) {
        // Additiv übereinander: wo alle drei Bänder tragen, wird es hell.
        ctx.globalCompositeOperation = 'lighter';
        const spuren = [spalten.low, spalten.mid, spalten.high];
        for (let b = 0; b < 3; b++) {
          zeichneBand(spuren[b], mische(bandfarben[b], grund, deckung));
        }
        ctx.globalCompositeOperation = 'source-over';
      } else {
        zeichneBand(spalten.peak, mische(einfarbig, grund, deckung));
      }
    }

    // Nach einem Neuzeichnen muss der Beschnitt wieder gesetzt werden.
    const a = this.fortschritt;
    this.letzterFortschritt = -1;
    this.setzeFortschritt(a);
  }

  /**
   * Fasst die Buckets auf die Pixelbreite zusammen — je Spalte alle vier Werte.
   *
   * Bewusst keine Auflösungspyramide auf der Platte: die doppelte Datenmenge und die
   * Level-Auswahl-Logik bringen bei einem Zwei-Deck-Werkzeug nichts, das Zusammenfassen
   * kostet einmalig ein paar Millisekunden.
   * @param {number} breite in Gerätepixeln
   * @returns {{peak: Uint8Array, low: Uint8Array, mid: Uint8Array, high: Uint8Array}|null}
   */
  spaltenwerte(breite) {
    const d = this.daten;
    if (!d || d.buckets === 0) return null;
    const n = d.buckets;
    const aus = {
      peak: new Uint8Array(breite),
      low: new Uint8Array(breite),
      mid: new Uint8Array(breite),
      high: new Uint8Array(breite),
    };
    const spuren = [aus.peak, aus.low, aus.mid, aus.high];
    for (let x = 0; x < breite; x++) {
      const b0 = Math.floor((x * n) / breite);
      // Bei mehr Pixeln als Buckets fiele b1 sonst mit b0 zusammen und die
      // Spalte bliebe leer — ein Loch mitten in der Wellenform.
      const b1 = Math.max(b0 + 1, Math.floor(((x + 1) * n) / breite));
      let m0 = 0;
      let m1 = 0;
      let m2 = 0;
      let m3 = 0;
      for (let b = b0; b < b1 && b < n; b++) {
        const i = b * BYTES_PRO_BUCKET;
        if (d.werte[i] > m0) m0 = d.werte[i];
        if (d.werte[i + 1] > m1) m1 = d.werte[i + 1];
        if (d.werte[i + 2] > m2) m2 = d.werte[i + 2];
        if (d.werte[i + 3] > m3) m3 = d.werte[i + 3];
      }
      spuren[0][x] = m0;
      spuren[1][x] = m1;
      spuren[2][x] = m2;
      spuren[3][x] = m3;
    }
    return aus;
  }
}

/**
 * Die Arbeitswellenform: acht Sekunden um die Abspielposition. Hier wird
 * beatgematcht — in der Übersicht ist ein Beat bei sechs Minuten 0,4 px
 * breit, hier rund 23 px. Die Position steht fest in der Mitte, der Track
 * läuft darunter durch.
 */
export class Ausschnitt {
  /**
   * @param {HTMLCanvasElement} canvas
   */
  constructor(canvas) {
    this.canvas = canvas;
    /** @type {{werte: Uint8Array, buckets: number, abtastrate: number, stride: number}|null} */
    this.daten = null;
    /** Sekunden je Bucket — einmal gerechnet, nicht je Spalte. */
    this.sekundenJeBucket = 0;
    /** Beatgrid: erster Beat und Abstand, beide in Sekunden. */
    this.anker = null;
    this.intervall = null;
    this.beatsProTakt = 4;
    this.downbeatIndex = 0;
    /** Die Welle des verglichenen Decks, oder `null`. Siehe `setzeFremd`. */
    this.fremd = null;
    this.laufZeit = 0;
    /** Hotcues, die im Ausschnitt liegen: `{ s, farbe }`. */
    this.marken = [];
    this.markenAus = '';
    /** Die laufende Schleife in Dateisekunden; `an` sagt, ob es eine gibt. */
    this.schleife = { an: false, von: 0, bis: 0 };
    /** Was der Kanalzug durchlässt (`kanalBild`), und der Stand im Bild, der ihm weich folgt. */
    this.kanal = [1, 1, 1, 1];
    this.kanalStand = [1, 1, 1, 1];
    this.letzteBreite = 0;
    this.letzteHoehe = 0;

    // Die CSS-Groesse wird nicht im Zeichenpfad gelesen. `clientWidth` erzwingt eine
    // Layoutneuberechnung, und die mitten in der Schreibphase ist Layout-Thrashing —
    // genau das, was die UI-Regeln verbieten.
    this.cssBreite = 0;
    this.cssHoehe = 0;
    /**
     * Ob die Grösse schon einmal feststand — direkt gelesen oder vom
     * Beobachter gemeldet. Siehe `richteGroesseAus`.
     */
    this.gemessen = false;
    /**
     * Gerufen, wenn der Beobachter eine neue Grösse meldet. Wer zeichnet,
     * hängt hier ein, dass neu gezeichnet werden muss: Die Meldung kommt
     * nach dem Bild, in dem die Leinwand ihre Fläche bekam.
     * @type {(() => void)|null}
     */
    this.beiGroesse = null;
    this.beobachter = new ResizeObserver((eintraege) => {
      const e = eintraege[eintraege.length - 1];
      const kasten = e.contentBoxSize && e.contentBoxSize[0];
      this.cssBreite = kasten ? kasten.inlineSize : e.contentRect.width;
      this.cssHoehe = kasten ? kasten.blockSize : e.contentRect.height;
      this.gemessen = true;
      this.beiGroesse?.();
    });
    this.beobachter.observe(canvas);

    /** Farben aus dem Stylesheet — einmal geholt, nicht je Bild. */
    this.farben = null;
  }

  /**
   * Holt die Farben aus dem Stylesheet. `getComputedStyle` im Zeichenpfad
   * erzwingt eine Stilneuberechnung; je Bild fünf Werte zu lesen ist
   * dasselbe Muster wie das Layout-Lesen darüber.
   *
   * Gelesen wird ausschliesslich aus dem `--wf-*`-Namensraum.
   */
  holeFarben() {
    const stil = getComputedStyle(document.documentElement);
    const hol = (name, rueckfall) => stil.getPropertyValue(name).trim() || rueckfall;
    this.farben = {
      grund: hol('--wf-grund', '#0c0c0b'),
      welle: hol('--wf-hell', '#dc9b40'),
      rand: hol('--wf-rand', '#33322f'),
      gedaempft: hol('--wf-gedaempft', '#98958c'),
      schrift: hol('--wf-schrift', '#dedad0'),
      // „Jetzt“ ist überall Bernstein, auch am Abspielkopf.
      kopf: hol('--display-live', '#e6a23c'),
      // Die Welle des verglichenen Decks. Kuehl gegen das warme Orange der eigenen - die
      // Frage "welche Welle ist meine" darf sich nicht stellen.
      fremd: hol('--wf-fremd', '#7fb0b8'),
    };
    this.palette = { grund: farbZahl(this.farben.grund), linie: farbZahl(this.farben.schrift), kopf: farbZahl(this.farben.kopf) };
    return this.farben;
  }

  /**
   * Die Welle eines anderen Decks, halbdurchsichtig ueber die eigene.
   *
   * Die Abbildung steckt in zwei Zahlen statt in vier Feldern: `fremdZeit(t) =
   * basis + t * raten`, wobei `t` in eigenen Tracksekunden zaehlt. `raten` faengt
   * den Tempounterschied auf - laufen beide Decks gleich schnell, ist er 1.
   *
   * @param {{daten: {werte: Uint8Array, buckets: number, abtastrate: number,
   * stride: number}|null, basis: number, raten: number,
   * anker: number|null, intervall: number|null,
   * beatsProTakt?: number, downbeatIndex?: number}|null} fremd
   */
  setzeFremd(fremd) {
    this.fremd = fremd && fremd.raten > 0 ? fremd : null;
  }

  /** @param {{werte: Uint8Array, buckets: number, abtastrate: number, stride: number}|null} daten */
  setzeDaten(daten) {
    if (this.daten && this.daten !== daten) vergiss(this.daten);
    this.daten = daten;
    this.sekundenJeBucket =
      daten && daten.abtastrate > 0 ? daten.stride / daten.abtastrate : 0;
    // Trackwechsel ist der natürliche Anlass, die Farben neu zu holen.
    this.farben = null;
  }

  /**
   * Das Beatgrid für die Marken.
   * @param {number|null} anker Zeit des ersten Beats in Sekunden
   * @param {number|null} intervall Abstand zweier Beats in Sekunden
   * @param {number} beatsProTakt
   * @param {number} downbeatIndex Welcher Beat-Index die Eins ist
   */
  setzeGrid(anker, intervall, beatsProTakt = 4, downbeatIndex = 0) {
    this.anker = Number.isFinite(anker) ? anker : null;
    this.intervall = Number.isFinite(intervall) && intervall > 0 ? intervall : null;
    this.beatsProTakt = beatsProTakt >= 1 ? beatsProTakt : 4;
    // Die Engine schickt mit, welcher Beat die Eins ist.
    this.downbeatIndex = Number.isFinite(downbeatIndex) ? Math.trunc(downbeatIndex) : 0;
  }

  /**
   * Die Hotcues als Marken in der Welle. Gerechnet wird nur, wenn sich eine Stelle ändert.
   * @param {Array<number|null>} cues Sekunden, `null` wo keiner sitzt
   * @param {readonly string[]} farben
   */
  setzeMarken(cues, farben) {
    const aus = cues.join('|');
    if (aus === this.markenAus) return;
    this.markenAus = aus;
    this.marken = [];
    cues.forEach((s, i) => { if (Number.isFinite(s)) this.marken.push({ s, farbe: farbZahl(farben[i]) }); });
  }

  /** Die laufende Schleife aus dem Statusbericht (Sekunden der Datei). */
  setzeSchleife(an, von, bis) {
    this.schleife.an = an === true && Number.isFinite(von) && Number.isFinite(bis) && bis > von;
    if (this.schleife.an) { this.schleife.von = von; this.schleife.bis = bis; }
  }

  /** Passt die Auflösung an die Gerätepixel an. Nur bei echter Änderung. */
  richteGroesseAus() {
    // Aus der Beobachtung, nicht aus dem Layout. Vor dem ersten Bericht des
    // Beobachters einmal direkt lesen, sonst bliebe das Canvas leer.
    if (!this.gemessen) {
      this.gemessen = true;
      this.cssBreite = this.canvas.clientWidth;
      this.cssHoehe = this.canvas.clientHeight;
    }
    const dpr = window.devicePixelRatio || 1;
    const breite = Math.max(1, Math.round(this.cssBreite * dpr));
    const hoehe = Math.max(1, Math.round(this.cssHoehe * dpr));
    if (breite === this.letzteBreite && hoehe === this.letzteHoehe) return;
    // `canvas.width = …` verwirft den Inhalt und fordert Speicher an. Das je Bild zu
    // tun ist die klassische Ursache für konstante GPU-Last.
    this.canvas.width = breite;
    this.canvas.height = hoehe;
    this.letzteBreite = breite;
    this.letzteHoehe = hoehe;
  }

  /**
   * Der Ruhezustand: Nulllinie und Abspielstrich, sonst nichts.
   *
   * ## Warum eine leere Flaeche nicht leer bleiben darf
   *
   * Ohne Track fuellte `zeichne` nur den Grund und kehrte zurueck - ein
   * einfarbiges Rechteck. Im dunklen Erscheinungsbild faellt das nicht
   * auf; im hellen ist es ein 610 x 36 px grosses schwarzes Loch mitten
   * in einer hellen Flaeche.
   *
   * @param {CanvasRenderingContext2D} g
   * @param {number} b Breite in GERAETEpixeln
   * @param {number} h Hoehe in Geraetepixeln
   * @param {{rand: string}} f
   */
  zeichneRuhe(g, b, h, f) {
    // Die Linien sollen bei jeder Bildschirmdichte gleich duenn wirken.
    // `fillRect` und nicht `stroke`: Ein Strich auf ganzen Pixeln braucht
    // keine Halbpixel-Korrektur und wird nicht grau ausgefranst.
    const dpr = this.cssHoehe > 0 ? h / this.cssHoehe : 1;
    const dick = Math.max(1, Math.round(dpr));
    g.fillStyle = f.rand;
    // Die Nulllinie - waagerecht durch die Mitte.
    g.fillRect(0, Math.round((h - dick) / 2), b, dick);
    // Und die Abspielstelle - sie steht bei der Arbeitswellenform fest,
    // der Track laeuft darunter durch.
    g.fillRect(Math.round((b - dick) / 2), 0, dick, h);
  }

  /**
   * Zeichnet den Ausschnitt um `positionS`.
   * @param {number} positionS Abspielposition in Sekunden
   * @param {number} fensterS Breite des Ausschnitts in Sekunden
   */
  zeichne(positionS, fensterS = 8) {
    this.richteGroesseAus();
    const g = this.canvas.getContext('2d');
    if (!g) return;
    const b = this.canvas.width;
    const h = this.canvas.height;
    const f = this.farben || this.holeFarben();
    g.fillStyle = f.grund;
    g.fillRect(0, 0, b, h);

    const d = this.daten;
    if (!d || !this.sekundenJeBucket) {
      // Auch im Ruhezustand gehoert der Streifen unten der Vergleichsspur:
      // Die Nulllinie soll da liegen, wo spaeter die Welle liegt.
      const dprRuhe = this.cssHoehe > 0 ? h / this.cssHoehe : 1;
      this.zeichneRuhe(g, b, Math.max(8, h - Math.round(VERGLEICH_HOEHE * dprRuhe)), f);
      return;
    }

    const links = positionS - fensterS / 2;

    // Der Platz der dritten Spur ist immer abgezogen.
    //
    // `hw` ist die Hoehe, die der eigenen Darstellung bleibt - Welle, eigenes Gitter,
    // Abspielstrich.
    const dpr = this.cssHoehe > 0 ? h / this.cssHoehe : 1;
    const fr = this.fremd;
    const spurHoehe = Math.round(VERGLEICH_HOEHE * dpr);
    const hw = Math.max(8, h - spurHoehe);
    const mitte = hw / 2;
    const rate = fensterS / b;
    let gpu = false;
    if (b * h >= MIN_BILDPUNKTE) {
      const jetzt = performance.now(), schritt = Math.min(100, jetzt - this.laufZeit);
      this.laufZeit = jetzt;
      if (this.farbenRevision !== wellenPaletteRevision || !this.bandZahlen) {
        this.farbenRevision = wellenPaletteRevision;
        this.bandZahlen = holeBandBasis().map((c) => c.map((v) => v / 255));
      }
      let ruht = true;
      for (let i = 0; i < 4; i++) {
        const weg = this.kanal[i] - this.kanalStand[i];
        if (Math.abs(weg) < 0.004) this.kanalStand[i] = this.kanal[i];
        else { this.kanalStand[i] += weg * Math.min(1, schritt / 55); ruht = false; }
      }
      const unten = fr ? hw : h;
      gpu = zeichneWelle(g, {
        b, h, daten: d, sek: this.sekundenJeBucket, art: 0, kopf: b / 2, positionS, rate, mitte: unten / 2, hoch: unten / 2 - 3 * dpr, dpr,
        farben: this.bandZahlen, palette: this.palette, marken: this.marken, kanal: this.kanalStand, schleife: this.schleife,
        raster: this.anker !== null && this.intervall !== null ? [this.anker, this.intervall, this.beatsProTakt, this.downbeatIndex] : null,
      });
      // Bis Fader und Filter im Bild angekommen sind, auch im Stand weiterzeichnen.
      if (gpu && !ruht) this.beiGroesse?.();
      if (gpu && fr) { g.fillStyle = f.grund; g.fillRect(0, hw, b, h - hw); }
    }

    // ── Die Wellenform ────────────────────────────────────────────────
    // Farbig nur, wenn die Datei echte Bänder trägt (Flag Bit 0). Ohne sie
    // stehen in den drei Bytes Kopien von `peak` — dann gäbe `bandFarbe`
    // für jede Spalte dieselbe Farbe zurück, und das wäre keine Aussage.
    const farbig = d.baender === true;
    g.fillStyle = f.welle;
    for (let x = 0; !gpu && x < b; x++) {
      const zeit = links + ((x + 0.5) / b) * fensterS;
      if (zeit < 0) continue;
      const bucket = Math.floor(zeit / this.sekundenJeBucket);
      if (bucket < 0 || bucket >= d.buckets) continue;
      const i = bucket * 4;
      const wert = d.werte[i];
      if (wert === 0) continue;
      // Der Wert ist eine Dezibel-Skala in 0..255, also schon fürs Auge gerichtet — er
      // wird direkt zur Höhe.
      const halb = Math.max(1, ((wert / 255) * hw) / 2);
      if (farbig) g.fillStyle = bandFarbe(d.werte[i + 1], d.werte[i + 2], d.werte[i + 3]);
      g.fillRect(x, mitte - halb, 1, halb * 2);
    }

    // Eine fremde Welle über der eigenen stört beim Lesen. Der Vergleich steht jetzt
    // als dritte Spur unter dieser Fläche, siehe ganz unten in dieser Funktion.

    // Beatmarken über der Wellenform, halbdurchsichtig. Der Taktanfang bekommt die
    // volle Höhe.
    if (!gpu && this.anker !== null && this.intervall !== null) {
      const rand = f.rand;
      const gedaempft = f.gedaempft;
      const dauerS = d.buckets * this.sekundenJeBucket;
      jedeMarke(
        { anker: this.anker, intervall: this.intervall,
          beatsProTakt: this.beatsProTakt, downbeatIndex: this.downbeatIndex },
        links, links + fensterS, dauerS,
        (zeit, taktanfang) => {
          const x = Math.round(((zeit - links) / fensterS) * b);
          // Der Taktanfang wird kräftiger. Ohne diesen Unterschied zählt man
          // beim Einmischen die Vier nicht mit.
          if (taktanfang) {
            g.fillStyle = gedaempft;
            g.globalAlpha = 0.75;
            g.fillRect(x, 0, 2, hw);
          } else {
            g.fillStyle = rand;
            g.globalAlpha = 0.9;
            // Nur oben und unten ein Viertel der Höhe: Die Schläge zwischen
            // den Takten sollen sich zählen lassen, nicht das Bild teilen.
            const kurz = Math.round(hw / 4);
            g.fillRect(x, 0, 1, kurz);
            g.fillRect(x, hw - kurz, 1, kurz);
          }
          g.globalAlpha = 1;
        },
      );
    }

    if (!gpu && this.schleife.an) zeichneSchleife(g, this.schleife, links, b / fensterS, b, hw, dpr, f);

    // ── Die Abspielposition, fest in der Mitte ────────────────────────
    // Steht ganz am Ende dieser Funktion: zuletzt gemalt, liegt sie über Welle, Gitter und Vergleichsspur.

    // ── Die dritte Spur: das Beatgrid des verglichenen Decks ──────────
    //
    // Eine eigene Zeile, keine zweite Reihe im selben Bild.
    //
    // Sie liegt IN diesem Canvas und nicht in einem eigenen Element.
    if (fr) {
      const trenn = Math.max(1, Math.round(dpr));
      g.fillStyle = f.rand;
      g.fillRect(0, hw, b, trenn);
      const oben = hw + trenn;
      const bh = h - oben;

      if (fr.anker !== null && fr.anker !== undefined && fr.intervall) {
        // Das Fenster in fremden Tracksekunden — dieselbe Abbildung wie
        // bei der Welle, nur auf die beiden Ränder angewandt. Der Pitch
        // des anderen Decks steckt schon in `raten`; ihn hier noch einmal
        // hineinzurechnen hiesse, ihn zweimal anzuwenden.
        const vonF = fr.basis + links * fr.raten;
        const bisF = fr.basis + (links + fensterS) * fr.raten;
        g.fillStyle = f.fremd;
        jedeMarke(
          { anker: fr.anker, intervall: fr.intervall,
            beatsProTakt: fr.beatsProTakt ?? 4,
            downbeatIndex: fr.downbeatIndex ?? 0 },
          vonF, bisF, fr.dauerS ?? Number.POSITIVE_INFINITY,
          (zeit, taktanfang) => {
            const eigen = (zeit - fr.basis) / fr.raten;
            const x = Math.round(((eigen - links) / fensterS) * b);
            // Der Taktanfang bekommt die volle Höhe der Spur und die
            // doppelte Breite — dieselbe Sprache wie beim eigenen Gitter
            // darüber, damit man beide gleich liest.
            const breit = taktanfang ? Math.max(2, Math.round(2 * dpr)) : Math.max(1, Math.round(dpr));
            const hoch = taktanfang ? bh : Math.round(bh * 0.55);
            g.fillRect(x, h - hoch, breit, hoch);
          },
        );
      } else {
        // Kein Beatgrid heisst kein Beatgrid. Erfundene Marken wären
        // schlimmer als keine: Wer sie sähe, mischte danach ein.
        g.fillStyle = f.gedaempft;
        g.font = `${Math.round(9 * dpr)}px ui-monospace, Consolas, monospace`;
        g.textBaseline = 'middle';
        // Ist das verglichene Deck leer, sagt die Spur das („kein Track“), statt ein fehlendes Beatgrid zu
        // behaupten; ein geladener Track ohne belegtes Raster bleibt „kein Beatgrid“.
        g.fillText(fr.keinTrack ? 'kein Track' : 'kein Beatgrid', Math.round(38 * dpr), oben + bh / 2);
      }

      // Der Deckname zuletzt, mit eigenem Grund. Ohne den Namen wäre die Zeile eine
      // Reihe Striche ohne Absender.
      g.fillStyle = f.grund;
      g.fillRect(0, oben, Math.round(34 * dpr), bh);
      g.fillStyle = f.fremd;
      g.font = `600 ${Math.round(9 * dpr)}px ui-monospace, Consolas, monospace`;
      g.textBaseline = 'middle';
      g.fillText(fr.name ?? '?', Math.round(3 * dpr), oben + bh / 2);
    }

    // Der Abspielkopf zuletzt: über der eigenen Welle und, solange ein Vergleich läuft, dieselbe Linie durch dessen Spur.
    if (gpu && fr) { g.fillStyle = f.kopf; g.fillRect(Math.round(b / 2 - dpr * 0.75), hw, Math.max(1, Math.round(1.5 * dpr)), h - hw); }
    if (!gpu) zeichneKopf(g, b, dpr, hw, fr ? h : hw, f.kopf);
  }
}

/**
 * Die laufende Schleife ohne Grafikkarte: ein Rahmen in Knochen um die Takte, die wiederkommen; was außerhalb liegt,
 * wird nicht gespielt und steht dunkel. Mit Grafikkarte rollt `pult-welle.js` die Schleife ab, wie sie klingt.
 *
 * @param {CanvasRenderingContext2D} g
 * @param {{von: number, bis: number}} s Sekunden der Datei
 * @param {number} links Sekunde am linken Rand
 * @param {number} jeS Gerätepixel je Sekunde
 */
function zeichneSchleife(g, s, links, jeS, b, h, dpr, f) {
  const strich = Math.max(1, Math.round(1.5 * dpr)), balken = Math.max(2, Math.round(3 * dpr));
  const von = Math.round((s.von - links) * jeS), bis = Math.round((s.bis - links) * jeS);
  const a = Math.min(b, Math.max(0, von)), e = Math.min(b, Math.max(0, bis));
  g.globalAlpha = 0.6;
  g.fillStyle = f.grund;
  if (a > 0) g.fillRect(0, 0, a, h);
  if (e < b) g.fillRect(e, 0, b - e, h);
  g.globalAlpha = 1;
  if (e <= a) return;
  g.fillStyle = f.schrift;
  g.fillRect(a, 0, e - a, balken);
  g.fillRect(a, h - balken, e - a, balken);
  if (von >= 0) g.fillRect(von, 0, strich, h);
  if (bis <= b) g.fillRect(bis - strich, 0, strich, h);
}

/**
 * Der Abspielkopf der Nahansicht: Bernstein wie alles, was „jetzt“ heißt, mit dunklem Saum. Der Saum trennt die Linie
 * von jeder Wellenfarbe, auch von den orangen Mitten.
 */
const KOPF_SAUM = 'rgba(0, 0, 0, 0.7)';

/**
 * Malt den Abspielkopf: eine 2-px-Linie mit je 1 px dunklem Saum links und rechts, dazu ein Dreieck oben
 * (zeigt nach unten) und eines am unteren Rand der eigenen Welle (zeigt nach oben). Alle Maße in CSS-Pixeln mal `dpr`.
 *
 * @param {CanvasRenderingContext2D} g
 * @param {number} b Breite in Gerätepixeln
 * @param {number} dpr Gerätepixel je CSS-Pixel
 * @param {number} hw Unterkante der eigenen Welle (dort sitzt das untere Dreieck)
 * @param {number} unten Bis wohin die Linie reicht (mit Vergleich: bis unter dessen Spur)
 */
function zeichneKopf(g, b, dpr, hw, unten, farbe) {
  const linie = Math.max(2, Math.round(2 * dpr));
  const saum = Math.max(1, Math.round(dpr));
  const x = Math.round(b / 2) - Math.round(linie / 2);
  const mx = x + linie / 2;
  // Bei der engsten Nahansicht (vier Decks und mehr) dürfen die Dreiecke die Welle nicht zudecken.
  const dh = Math.max(2, Math.min(Math.round(6 * dpr), Math.floor(hw / 4)));
  const dw = Math.max(2, Math.round((dh * 5) / 6));
  g.fillStyle = KOPF_SAUM;
  g.fillRect(x - saum, 0, linie + 2 * saum, unten);
  g.beginPath();
  g.moveTo(mx - dw, 0); g.lineTo(mx + dw, 0); g.lineTo(mx, dh); g.closePath();
  g.moveTo(mx - dw, hw); g.lineTo(mx + dw, hw); g.lineTo(mx, hw - dh); g.closePath();
  // Erst der Saum als doppelt breiter Strich, dann die Fläche darüber: Außen bleibt genau ein Saum stehen.
  g.lineJoin = 'miter';
  g.lineWidth = 2 * saum;
  g.strokeStyle = KOPF_SAUM;
  g.stroke();
  g.fillStyle = farbe;
  g.fill();
  // Die Linie zuletzt: Sie läuft ohne Unterbrechung durch beide Spitzen.
  g.fillRect(x, 0, linie, unten);
}

/**
 * Wie hoch die Vergleichsspur unter der Nahansicht ist, in CSS-Pixeln.
 *
 * 14 px: Die Nahansicht ist in der Vorgabe 44 px hoch, in der engsten Kompaktstufe 24.
 * Weniger als 12 macht die Beschriftung unlesbar, mehr als 16 frisst die Welle, um
 * die es geht.
 */
const VERGLEICH_HOEHE = 14;

/**
 * Laeuft die Beats eines Gitters im sichtbaren Fenster ab.
 *
 * Eine Rechnung, zwei Anstriche. Die Positionen werden fuer beide gleich
 * gerechnet, gezeichnet werden sie verschieden.
 *
 * @param {{anker: number, intervall: number, beatsProTakt: number,
 * downbeatIndex: number}} gitter
 * @param {number} vonS Linke Fensterkante, in den Sekunden dieses Gitters
 * @param {number} bisS Rechte Fensterkante, ebenso
 * @param {number} dauerS Wie lang der Track ist, ebenso
 * @param {(zeitS: number, taktanfang: boolean) => void} male
 */
function jedeMarke(gitter, vonS, bisS, dauerS, male) {
  const ersterIndex = Math.ceil((vonS - gitter.anker) / gitter.intervall);
  const maxMarken = 200; // Reissleine gegen ein kaputtes Grid
  const takt = gitter.beatsProTakt >= 1 ? gitter.beatsProTakt : 4;
  for (let k = 0; k < maxMarken; k++) {
    const index = ersterIndex + k;
    const zeit = gitter.anker + index * gitter.intervall;
    if (zeit > bisS) break;
    if (zeit < 0 || zeit > dauerS) continue;
    male(zeit, (((index - gitter.downbeatIndex) % takt) + takt) % takt === 0);
  }
}

/**
 * Mischt eine Farbe anteilig in eine andere.
 *
 * Für die gedämpfte Fassung: das untere Canvas läuft mit `alpha: false`, also
 * lässt sich die Dämpfung nicht über Transparenz machen. Sie wird ausgerechnet.
 * @param {string} farbe `#rrggbb`
 * @param {string} grund `#rrggbb`
 * @param {number} anteil 0 = ganz Grund, 1 = ganz Farbe
 */
function mische(farbe, grund, anteil) {
  const zerlege = (s) => {
    const h = s.replace('#', '').trim();
    const v = h.length === 3 ? h.split('').map((c) => c + c).join('') : h;
    const z = Number.parseInt(v, 16);
    return Number.isNaN(z) ? [0, 0, 0] : [(z >> 16) & 255, (z >> 8) & 255, z & 255];
  };
  const a = zerlege(farbe);
  const b = zerlege(grund);
  const m = a.map((v, i) => Math.round(b[i] + (v - b[i]) * anteil));
  return `rgb(${m[0]},${m[1]},${m[2]})`;
}

/** `#rrggbb` als drei Zahlen von 0 bis 1, für den Zeichner auf der Grafikkarte. */
function farbZahl(farbe) {
  const z = Number.parseInt(String(farbe).replace('#', '').trim(), 16);
  return Number.isNaN(z) ? [1, 1, 1] : [((z >> 16) & 255) / 255, ((z >> 8) & 255) / 255, (z & 255) / 255];
}

// ── Die Miniatur ─────────────────────────────────────────────────────

/**
 * Achtundvierzig reichen für eine Pinnwandkarte: Dort sind sie 140 px breit, jeder
 * Strich knapp drei Pixel. Im Schnitt ist derselbe String über 1200 px gespannt,
 * und dann ist ein Strich fünfundzwanzig Pixel breit.
 *
 * 256 reichten nur für einen Zehn-Takt-Clip (9,4 px je Wert bei weitester
 * Taktweite, knapp unter der Schwelle von 10).
 */
const MINI_STRICHE = 1024;

/** Wo die Miniaturen liegen. */
const MINI_SCHLUESSEL = 'hades-wellen';

/**
 * Rechnet volle Peaks auf eine Handvoll Ziffern herunter.
 *
 * Wozu. Eine
 * Pinnwandkarte mit Titel und BPM ist ein Zettel; erst die Welle macht
 * den Track darauf erkennbar.
 *
 * @param {{werte: Uint8Array, buckets: number}} daten Aus `hole()`.
 * @returns {string} `MINI_STRICHE` Ziffern, oder '' wenn nichts zu holen ist.
 */
export function miniatur(daten) {
  if (!daten || !daten.werte || !daten.buckets) return '';
  const n = daten.buckets;
  let aus = '';
  for (let x = 0; x < MINI_STRICHE; x += 1) {
    const b0 = Math.floor((x * n) / MINI_STRICHE);
    // Mindestens ein Bucket je Strich, sonst bleiben bei kurzen Tracks
    // Striche leer - ein Loch mitten in der Welle, wie oben beim Zeichnen.
    const b1 = Math.max(b0 + 1, Math.floor(((x + 1) * n) / MINI_STRICHE));
    let m = 0;
    for (let b = b0; b < b1 && b < n; b += 1) {
      const v = daten.werte[b * BYTES_PRO_BUCKET];
      if (v > m) m = v;
    }
    // 0..255 auf eine Ziffer. Aufrunden, damit ein leiser Track nicht als
    // Nullreihe dasteht: Wer eine Welle sieht, soll sehen, dass da etwas ist.
    aus += String(Math.min(9, Math.ceil((m / 255) * 9)));
  }
  return aus;
}

/** Vollständiger normalisierter Pfad und Herkunftsbeleg der tatsächlich gelesenen Bytes. */
function schluessel(pfad, fassung) {
  return fassung ? JSON.stringify([quelleStand(pfad).pfad, fassung]) : null;
}

/** Nur volle Pfade: Decknamen sind keine Dateizuordnung. Fehlender Beleg bleibt sitzungslokal. */
export function merkeMiniatur(pfad, daten) {
  if (!pfad) return;
  const stand = quelleStand(pfad);
  const mini = miniatur(daten);
  if (!mini || stand.fassung !== quellenFassung(daten?.quellenFassung)) return;
  stand.mini = mini;
  const key = schluessel(pfad, stand.fassung);
  if (!key) return;
  try {
    const roh = localStorage.getItem(MINI_SCHLUESSEL);
    const alle = roh ? JSON.parse(roh) : {};
    if (alle[key] === mini) return;
    alle[key] = mini;
    const keys = Object.keys(alle);
    if (keys.length > 300) for (const k of keys.slice(0, keys.length - 300)) delete alle[k];
    localStorage.setItem(MINI_SCHLUESSEL, JSON.stringify(alle));
  } catch { /* Ein gesperrter Speicher verhindert die aktuelle echte Welle nicht. */ }
}

/**
 * Rechnet eine Miniatur auf weniger Striche herunter.
 *
 * Warum es das braucht. Der Speicher hält `MINI_STRICHE` Ziffern je Track —
 * heute 1024, fein genug für einen Clip über einen ganzen Track.
 *
 * @param {string} welle Ziffern 0–9, eine je Strich.
 * @param {number} ziel Wie viele Striche herauskommen sollen.
 */
export function verdichte(welle, ziel) {
  if (!welle || !Number.isFinite(ziel) || ziel < 1) return welle || '';
  if (welle.length <= ziel) return welle;
  let aus = '';
  for (let x = 0; x < ziel; x += 1) {
    const b0 = Math.floor((x * welle.length) / ziel);
    const b1 = Math.max(b0 + 1, Math.floor(((x + 1) * welle.length) / ziel));
    let m = 0;
    for (let b = b0; b < b1 && b < welle.length; b += 1) {
      const v = Number(welle[b]);
      if (v > m) m = v;
    }
    aus += String(m);
  }
  return aus;
}

/** Holt die gemerkte Miniatur, oder '' wenn es keine gibt. */
export function gemerkteMiniatur(pfad) {
  if (!pfad) return '';
  const stand = quelleStand(pfad);
  if (stand.mini) return stand.mini;
  const key = schluessel(pfad, stand.fassung);
  if (!key) return '';
  try {
    const alle = JSON.parse(localStorage.getItem(MINI_SCHLUESSEL) || '{}');
    return typeof alle[key] === 'string' ? alle[key] : '';
  } catch { return ''; }
}

// ── Die Farbe aus den drei Bändern

/**
 * Pink-Tilt. Musik hat ein Spektrum von etwa −3 dB je Oktave; ohne diese Gewichte
 * gewinnt das tiefe Band jede Mischung, und die ganze Welle wird einfarbig.
 */
const BAND_GEWICHT = [1, 2, 3];

/**
 * Rückfallfarben, falls das Stylesheet nichts sagt. Dieselben Werte wie in
 * `Uebersicht.zeichne` — beide lesen zuerst `--wf-tief`/`--wf-mitte`/
 * `--wf-hoch`, damit es eine Palette im Programm gibt und nicht zwei.
 */
const BAND_BASIS_FALLBACK = [[0x4a, 0x6f, 0xa5], [0xc9, 0x8a, 0x45], [0xec, 0xe8, 0xdd]];

/** @type {number[][]|null} Einmal aus dem Stylesheet gelesen. */
let bandBasis = null;
let bandRevision = -1;

/** @type {Map<number, string>} Gerasterte Farbe → `rgb(...)`, siehe unten. */
const bandCache = new Map();

/**
 * Die drei Basisfarben aus dem `--wf-*`-Namensraum.
 *
 * Einmal gelesen und behalten: `getComputedStyle` im Zeichenpfad erzwingt eine
 * Stilneuberechnung, und die Nahansicht zeichnet je Bild. Verworfen wird der Wert
 * beim Palettenwechsel; vom Hell-/Dunkelthema bleibt der `--wf-*`-Namensraum
 * entkoppelt.
 */
function holeBandBasis() {
  if (bandRevision !== wellenPaletteRevision) {
    bandBasis = null; bandCache.clear(); bandRevision = wellenPaletteRevision;
  }
  if (bandBasis) return bandBasis;
  let stil = null;
  try {
    stil = getComputedStyle(document.documentElement);
  } catch {
    stil = null;
  }
  const namen = ['--wf-tief', '--wf-mitte', '--wf-hoch'];
  bandBasis = namen.map((name, i) => {
    const roh = stil ? stil.getPropertyValue(name).trim() : '';
    const h = roh.replace('#', '');
    const v = h.length === 3 ? h.split('').map((c) => c + c).join('') : h;
    const z = v.length === 6 ? Number.parseInt(v, 16) : Number.NaN;
    return Number.isNaN(z)
      ? BAND_BASIS_FALLBACK[i]
      : [(z >> 16) & 255, (z >> 8) & 255, z & 255];
  });
  return bandBasis;
}

/**
 * Eine Farbe aus den drei Bandwerten eines Buckets.
 *
 * Der Kern des Looks verbreiteter DJ-Software: additiv mischen, dann durch die
 * grösste Komponente teilen. Ohne die Normierung wirkt jeder Track einfarbig und leise
 * Stellen fast schwarz — die Lautstärke steckt in der Höhe, die Farbe sagt nur,
 * welcher Frequenzbereich trägt.
 *
 * @param {number} tief 0–255
 * @param {number} mitte 0–255
 * @param {number} hoch 0–255
 * @returns {string} `rgb(r,g,b)` — Schwarz, wenn alle drei Bänder null sind.
 */
export function bandFarbe(tief, mitte, hoch) {
  const basis = holeBandBasis();
  const wt = BAND_GEWICHT[0] * tief;
  const wm = BAND_GEWICHT[1] * mitte;
  const wh = BAND_GEWICHT[2] * hoch;
  let r = wt * basis[0][0] + wm * basis[1][0] + wh * basis[2][0];
  let g = wt * basis[0][1] + wm * basis[1][1] + wh * basis[2][1];
  let b = wt * basis[0][2] + wm * basis[1][2] + wh * basis[2][2];
  const m = Math.max(r, g, b);
  if (m <= 0) return 'rgb(0,0,0)';
  r = (r * 255) / m;
  g = (g * 255) / m;
  b = (b * 255) / m;
  // 5 Bit je Kanal: 8er-Schritte sind auf einer Wellenform nicht zu sehen,
  // begrenzen den Zwischenspeicher aber auf eine handhabbare Zahl.
  const gerastert = ((r >> 3) << 10) | ((g >> 3) << 5) | (b >> 3);
  const da = bandCache.get(gerastert);
  if (da !== undefined) return da;
  const s = `rgb(${(gerastert >> 10) << 3},${((gerastert >> 5) & 31) << 3},${(gerastert & 31) << 3})`;
  bandCache.set(gerastert, s);
  return s;
}

/** m:ss für die Vorlesung einer Marke — dieselbe Schreibweise wie die Zeitangaben im Deck. */
function minSek(s) {
  const ganz = Math.max(0, Math.floor(Number(s) || 0));
  return `${Math.floor(ganz / 60)}:${String(ganz % 60).padStart(2, '0')}`;
}
