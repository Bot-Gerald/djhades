/**
 * Das Blatt — ein Raster, auf dem alles liegt.
 */

/** Höchstzahl Zeilen. Darüber wird ein Zug verworfen, nicht halb ausgeführt. */
export const ZEILEN_MAX = 32;

/**
 * Die Raste: 1/60 der Gesamtsumme, fest.
 *
 * 60 ist die kleinste Zahl, die durch 2, 3, 4, 5, 6, 10 und 12 teilbar ist. Halbe
 * (30), Drittel (20), Viertel (15), Zweidrittel (40), Dreiviertel (45), Zwölftel
 * (5) — und 40 % sind exakt 24 Schritte.
 */
export const RASTE = 60;

/** Kleinste Kachel in Bahnen. */
const MIN_SPANNE = 1;

/**
 * Das Gewicht einer gleichberechtigten Zeile.
 *
 * Eine Konstante, damit `blatt.js` und `panels.js` Zeilen mit demselben Gewicht
 * anlegen.
 */
export const ZEILE_GEWICHT = 1;

/**
 * Mindestbreite je Kachelart, in Pixeln.
 *
 * Erzwungen, nicht gewarnt.
 */
export const MINDESTBREITE = Object.freeze({
  deck: 280,
  // Der Cue-Hinweis braucht 238 px.
  mixer: 238,
  // Waagerecht kaeme sie mit 219 px aus - die Grenze ist die Hoehe: Unter 290 px
  // rutscht der Summenpegel unter den Effekt-Slot, und die Karte braucht 927 statt
  // 847 px bei 872 px Pultzeile. Die Mindestbreite ist deshalb 290 und nicht 219.
  master: 290,
  tafel: 320,
  vorgabe: 240,
});

/**
 * Rechnet die Pixelgrenze in Bahnen um — und rundet dabei auf: Eine
 * Kachel, die 1,2 Bahnen bräuchte, bekommt zwei. Abrunden hiesse, die
 * Grenze zu unterschreiten und sie damit nicht zu haben.
 *
 * @param {string} id Kachel-Kennung, z. B. `deck-a` oder `mixer`.
 * @param {number} blattBreite Breite des Blattes in Pixeln.
 * @param {number} bahnen Zahl der Bahnen.
 */
export function mindestBahnen(id, blattBreite, bahnen) {
  if (!Number.isFinite(blattBreite) || blattBreite <= 0 || bahnen < 1) return MIN_SPANNE;
  const px = mindestKachelbreite(id);
  const jeBahn = blattBreite / bahnen;
  return Math.max(MIN_SPANNE, Math.min(bahnen, Math.ceil(px / Math.max(1, jeBahn))));
}

/** Die gemessene Mindestbreite; eine gezogene Kante arbeitet in Pixeln, nicht in Bahnen. */
export function mindestKachelbreite(id) {
  const art = id.startsWith('deck-') ? 'deck'
    : id === 'mixer' ? 'mixer'
      : MINDESTBREITE[id] ? id : 'tafel';
  return MINDESTBREITE[art] ?? MINDESTBREITE.vorgabe;
}

/** Pixel je Spalte: feste Bahnen zuerst, die teilenden tragen den verbleibenden Platz. */
function spaltenPixel(blatt, breite) {
  const fest = blatt.spalten.reduce((s, b) => s + (b.art === 'fest' ? b.wert : 0), 0);
  const summe = summeTeilt(blatt.spalten);
  const jeGewicht = Math.max(0, breite - fest) / Math.max(1, summe);
  return blatt.spalten.map((b) => b.art === 'fest' ? b.wert : b.wert * jeGewicht);
}

/** Breite einer Kachel nach den tatsächlichen Gewichten, auch nach einem Kantenzug. */
export function kachelBreite(blatt, id, breite) {
  const p = blatt.plaetze[id];
  if (!p) return 0;
  return spaltenPixel(blatt, breite).slice(p.x, p.x + p.b).reduce((s, w) => s + w, 0);
}

/**
 * Klemmt einen Kantenschub am ersten erreichten Kachelminimum.
 *
 * Die Spalten gelten für alle Zeilen. Jede betroffene liegende Kachel setzt deshalb
 * eine Grenze, auch wenn sie nicht am angefassten Griff liegt.
 */
export function begrenzeKantenSchub(blatt, von, k, bis, delta, breite) {
  if (!Number.isFinite(delta) || !Number.isFinite(breite) || breite <= 0) return 0;
  const bahnen = blatt.spalten;
  const links = bahnen.slice(von, k + 1);
  const rechts = bahnen.slice(k + 1, bis);
  if (!links.length || !rechts.length) return 0;
  const art = links[0].art;
  if ([...links, ...rechts].some((b) => b.art !== art)) return 0;
  const summe = (gruppe) => gruppe.reduce((s, b) => s + b.wert, 0);
  const linksSumme = summe(links), rechtsSumme = summe(rechts);
  if (linksSumme <= 0 || rechtsSumme <= 0) return 0;
  const pixel = spaltenPixel(blatt, breite);
  const jeGewicht = art === 'fest' ? 1 : pixel[von] / bahnen[von].wert;
  if (!Number.isFinite(jeGewicht) || jeGewicht <= 0) return 0;
  let unten = -Infinity, oben = Infinity;
  const anteil = (p, a, e) => summe(bahnen.slice(Math.max(p.x, a), Math.min(p.x + p.b, e)));
  for (const [id, p] of Object.entries(blatt.plaetze)) {
    if (blatt.aus?.[id] || blatt.schwebt?.[id]) continue;
    const linksAnteil = p.x < k + 1 && p.x + p.b > von ? anteil(p, von, k + 1) : 0;
    const rechtsAnteil = p.x < bis && p.x + p.b > k + 1 ? anteil(p, k + 1, bis) : 0;
    const jeSchub = (linksAnteil / linksSumme - rechtsAnteil / rechtsSumme) * jeGewicht;
    if (Math.abs(jeSchub) < 1e-9) continue;
    const jetzt = pixel.slice(p.x, p.x + p.b).reduce((s, w) => s + w, 0);
    const minimum = Math.min(jetzt, mindestKachelbreite(id));
    const grenze = (minimum - jetzt) / jeSchub;
    if (jeSchub > 0) unten = Math.max(unten, grenze);
    else oben = Math.min(oben, grenze);
  }
  return Math.max(unten, Math.min(oben, delta));
}

/**
 * Die Nachbarn rechts von einer Kachel in ihrer Zeile, lückenlos aneinander: die Grenze, an der jeder endet.
 * Der erste Eintrag ist der direkte Nachbar (er beginnt an der rechten Kante der Kachel), der zweite beginnt
 * dort, wo der erste endet, und so fort. Was aus ist oder schwebt, liegt nicht in der Zeile.
 *
 * @returns {number[]} Endgrenzen in Bahnen, von links nach rechts — leer ohne direkten Nachbarn.
 */
export function nachbarKette(blatt, id) {
  const a = blatt?.plaetze?.[id];
  if (!a) return [];
  const liegend = Object.entries(blatt.plaetze)
    .filter(([fremd, p]) => fremd !== id && !blatt.aus?.[fremd] && !blatt.schwebt?.[fremd] && p.y === a.y);
  const kette = [];
  let grenze = a.x + a.b;
  for (let schritt = 0; schritt < liegend.length; schritt += 1) {
    const naechster = liegend.find(([, p]) => p.x === grenze);
    if (!naechster) break;
    grenze = naechster[1].x + naechster[1].b;
    kette.push(grenze);
  }
  return kette;
}

/**
 * Ein Kantenzug nach rechts, der am Minimum des Nachbarn nicht endet.
 *
 * `begrenzeKantenSchub` hält die Kante an, sobald der direkte Nachbar seine Mindestbreite erreicht. In der Vorgabe des Pults
 * steht genau dieser Nachbar dort schon: Rechts von Deck A liegt der Mixer, 240 px bei 1600 px Fensterbreite, Minimum 238.
 *
 * @param {number} von Erste Bahn der gezogenen Kachel.
 * @param {number} k Letzte Bahn der gezogenen Kachel.
 * @param {number[]} kette Endgrenzen der Nachbarn (`nachbarKette`).
 * @param {number} delta Gewünschter Schub in Gewichten (positiv: nach rechts).
 * @param {number} breite Breite des Blatts in Pixeln.
 * @returns {{blatt: object, geschoben: number}} Das neue Blatt und der Schub, der wirklich ankam.
 */
export function kanteSchiebenMitNachbarn(blatt, von, k, kette, delta, breite) {
  if (!Array.isArray(kette) || !kette.length) return { blatt: kopie(blatt), geschoben: 0 };
  const erster = begrenzeKantenSchub(blatt, von, k, kette[0], delta, breite);
  let aktuell = kanteSchieben(blatt, 'x', von, k, kette[0], erster, false);
  let geschoben = erster;
  if (!(delta > 0)) return { blatt: aktuell, geschoben };
  // Abschnitt i: 0 ist die gezogene Kachel, 1 der direkte Nachbar, 2 der nächste ...
  const anfang = (i) => (i === 0 ? von : i === 1 ? k + 1 : kette[i - 2]);
  const ende = (i) => (i === 0 ? k + 1 : kette[i - 1]);
  for (let j = 1; j < kette.length; j += 1) {
    const rest = delta - geschoben;
    if (rest <= 1e-9) break;
    // Die Abschnitte 1 bis j stehen am Minimum; der Rest kommt von Abschnitt j + 1.
    const e = begrenzeKantenSchub(aktuell, anfang(j), ende(j) - 1, ende(j + 1), rest, breite);
    if (!(e > 1e-9)) continue;
    let probe = kanteSchieben(aktuell, 'x', anfang(j), ende(j) - 1, ende(j + 1), e, false);
    for (let i = j - 1; i >= 0; i -= 1) {
      probe = kanteSchieben(probe, 'x', anfang(i), ende(i) - 1, ende(i + 1), e, false);
    }
    if (!minimaGehalten(aktuell, probe, breite)) break;
    aktuell = probe;
    geschoben += e;
  }
  return { blatt: aktuell, geschoben };
}

function minimaGehalten(vorher, nachher, breite) {
  for (const id of Object.keys(nachher.plaetze ?? {})) {
    if (nachher.aus?.[id] || nachher.schwebt?.[id]) continue;
    const alt = kachelBreite(vorher, id, breite);
    const neu = kachelBreite(nachher, id, breite);
    if (neu + 0.5 < Math.min(alt, mindestKachelbreite(id))) return false;
  }
  return true;
}

/**
 * `inhalt` gibt es nur für Zeilen. Senkrecht scrollt die Seite ohnehin, und eine
 * Zeile, die höher ist als ihr Inhalt, ist nichts als Leerfläche.
 *
 * `wert` einer `inhalt`-Zeile ist kein Gewicht, sondern eine Pixelhöhe: die
 * Höhe, auf die sie einrastet, sobald jemand ihre Kante zieht.
 *
 * @typedef {{ art: 'teilt' | 'fest' | 'inhalt', wert: number }} Bahn
 */
/** @typedef {{ x: number, y: number, b: number, h: number }} Platz */

/**
 * Rastet einen Anteil auf ein Vielfaches von `summe / RASTE`.
 *
 * Gerastet wird beim Ziehen, nicht beim Speichern: Gespeichert ist eine
 * freie Zahl mit zwei Nachkommastellen, damit ein von Hand gesetzter oder
 * gewanderter Wert nicht beim Laden verspringt.
 *
 * @param {number} wert
 * @param {number} summe Summe aller Bahnen derselben Achse.
 * @returns {number}
 */
export function raste(wert, summe) {
  if (!Number.isFinite(wert) || !Number.isFinite(summe) || summe <= 0) return wert;
  const schritt = summe / RASTE;
  return Number((Math.round(wert / schritt) * schritt).toFixed(2));
}

/** Summe der Gewichte einer Bahnenreihe. Feste Bahnen zählen nicht mit. */
function summeTeilt(bahnen) {
  return bahnen.reduce((s, b) => s + (b.art === 'teilt' ? b.wert : 0), 0);
}

/**
 * Bei gleichem Gewicht hat jede genau ein Sechzigstel. Läge die Untergrenze dort,
 * ließe sich keine Linie schieben.
 */
function kleinstesGewicht(bahnen) {
  const summe = summeTeilt(bahnen);
  const wachsende = bahnen.filter((b) => b.art === 'teilt').length || 1;
  return Math.min(summe / RASTE, summe / wachsende / 4);
}

/**
 * Eine geerbte, teilende Zeile wird inhaltshoch.
 *
 * Jede Operation des Modells geht durch `kopie`: Was hier hineinkommt, kommt
 * geradegerückt wieder heraus.
 */
function zeileGeraderuecken(bahn) {
  if (bahn.art === 'fest' || bahn.art === 'inhalt') return { ...bahn };
  return { art: 'inhalt', wert: ZEILE_HOEHE };
}

/**
 * Die Fassung des Blattformats.
 *
 * Warum es sie braucht: um Vorgabe von Geste zu unterscheiden. Ein
 * gespeichertes Blatt trägt nur Zahlen, keine Herkunft.
 */
export const BLATT_FASSUNG = 2;

/** Tiefe Kopie eines Blatts — jede Operation liefert ein neues. */
function kopie(blatt) {
  return {
    v: BLATT_FASSUNG,
    spalten: blatt.spalten.map((b) => ({ ...b })),
    zeilen: blatt.zeilen.map(zeileGeraderuecken),
    plaetze: Object.fromEntries(Object.entries(blatt.plaetze).map(([k, p]) => [k, { ...p }])),
    frei: Object.fromEntries(Object.entries(blatt.frei ?? {}).map(([k, p]) => [k, { ...p }])),
    schwebt: { ...(blatt.schwebt ?? {}) },
    aus: { ...(blatt.aus ?? {}) },
  };
}

/**
 * Die Höhe der Pultzeile in Pixeln.
 *
 * Einmal gemessen, dann eingefroren — bei 1600 × 1000, aufgerundet auf
 * ein Vielfaches von 8. Eine Messung als Startwert ist keine Rückkopplung;
 * eine Messung als laufende Eingabe wäre eine.
 */
export const PULT_HOEHE = 872;

/**
 * Die Höhe, auf die eine inhaltshohe Zeile beim ersten Zug einrastet.
 *
 * Warum es sie überhaupt braucht. Eine `inhalt`-Zeile hat im Modell keine Höhe
 * — sie ist so hoch wie ihre höchste Kachel, und das weiss nur der Browser.
 */
export const ZEILE_HOEHE = 720;

/**
 * Kleinstmass einer festen Zeile in Pixeln.
 */
const ZEILE_MIN = 8;

/**
 * Der Startzustand. Die fünf übrigen Tafeln liegen in der Ablage.
 *
 * @param {string[]} [tafeln] Alle Tafel-Ids, die in die Ablage gehören.
 * @param {string} [startTafel] Die eine, die liegen bleibt.
 */
export function vorgabeBlatt(tafeln = [], startTafel = 'bibliothek') {
  const aus = {};
  for (const id of tafeln) if (id !== startTafel) aus[id] = true;
  return {
    v: BLATT_FASSUNG,
    // Sechzig gleich breite Bahnen.
    spalten: Array.from({ length: 60 }, (unused, i) => ({
      art: 'teilt',
      // 24 · 1⅔ = 40, 6 · 1⅔ = 10 — die Summe bleibt exakt 100.
      wert: 100 / 60,
    })),
    // Das Pult fest, alles darunter inhaltshoch.
    zeilen: [
      { art: 'inhalt', wert: PULT_HOEHE },
      { art: 'inhalt', wert: ZEILE_HOEHE },
    ],
    plaetze: {
      // Vier Kacheln in der Pultzeile.
      'deck-a': { x: 0, y: 0, b: 20, h: 1 },
      mixer: { x: 20, y: 0, b: 9, h: 1 },
      master: { x: 29, y: 0, b: 11, h: 1 },
      'deck-b': { x: 40, y: 0, b: 20, h: 1 },
      [startTafel]: { x: 0, y: 1, b: 60, h: 1 },
    },
    frei: {},
    schwebt: {},
    aus,
  };
}

/**
 * Liest ein gespeichertes Blatt einer älteren Fassung.
 *
 * Die eine Frage, die sie beantwortet: Vorgabe oder Geste?
 *
 * Die Regel ist deshalb eng gefasst — nur `fest` mit exakt `PULT_HOEHE`.
 */
export function fassungWandern(blatt) {
  if (!blatt || typeof blatt !== 'object' || !Array.isArray(blatt.zeilen)) return blatt;
  if (Number(blatt.v) >= BLATT_FASSUNG) return blatt;
  return {
    ...blatt,
    v: BLATT_FASSUNG,
    zeilen: blatt.zeilen.map((z) => (z && z.art === 'fest' && z.wert === PULT_HOEHE
      ? { art: 'inhalt', wert: PULT_HOEHE }
      : z)),
  };
}

/** Die Bahnenreihe einer Achse. `'x'` sind Spalten, `'y'` Zeilen. */
function reihe(blatt, achse) {
  return achse === 'x' ? blatt.spalten : blatt.zeilen;
}

/**
 * Schiebt die Linie zwischen Bahn `k` und `k+1`.
 *
 * Die zwei Nachbarn tauschen Gewicht, ihre Summe bleibt. Deshalb hat
 * diese Geste keine Wirkung auf die Kacheln: Sie ändert Pixel, nie Zellen,
 * und ist damit immer verlustfrei.
 *
 * @param {object} blatt
 * @param {'x'|'y'} achse
 * @param {number} k Index der linken/oberen Bahn.
 * @param {number} delta Gewicht, das von `k+1` nach `k` wandert.
 * @param {boolean} [einrasten] Vorgabe true; mit Alt schaltet der Aufrufer sie ab.
 */
export function linieSchieben(blatt, achse, k, delta, einrasten = true) {
  const neu = kopie(blatt);
  const bahnen = reihe(neu, achse);
  const a = bahnen[k];
  const b = bahnen[k + 1];
  if (!a || !b) return neu;
  // Zwei feste Bahnen haben keine gemeinsame Summe zu verteilen.
  if (a.art !== b.art) return neu;

  const gesamt = a.wert + b.wert;
  const s = a.art === 'teilt' ? summeTeilt(bahnen) : gesamt;
  let links = a.wert + delta;
  if (einrasten) links = raste(links, s);
  // Keine Bahn verschwindet: Eine Linie schieben darf nie eine Linie
  // entfernen — dafür gibt es `linieEntfernen`, und nur dort wandern
  // Kacheln.
  const kleinst = a.art === 'teilt' ? kleinstesGewicht(bahnen) : 8;
  links = Math.max(kleinst, Math.min(gesamt - kleinst, links));
  a.wert = Number(links.toFixed(2));
  b.wert = Number((gesamt - links).toFixed(2));
  return neu;
}

/**
 * Schiebt die Kante zwischen zwei Abschnitten — mehreren Bahnen je Seite.
 *
 * ## Warum `linieSchieben` dafür nicht reicht
 *
 * Eine Bahn ist eine Auflösungsstufe, keine Struktur: Deck A spannt 24 Bahnen, der
 * Mixer 12.
 *
 * Nach 1,67 Prozentpunkten ist sie bei ihrem Kleinstmass, und die Kante steht.
 *
 * @param {number} von Erste Bahn des linken Abschnitts (einschliesslich).
 * @param {number} k   Letzte Bahn des linken Abschnitts (einschliesslich).
 * @param {number} bis Erste Bahn hinter dem rechten Abschnitt.
 */
export function kanteSchieben(blatt, achse, von, k, bis, delta, einrasten = true) {
  const neu = kopie(blatt);
  const bahnen = reihe(neu, achse);
  const links = bahnen.slice(von, k + 1);
  const rechts = bahnen.slice(k + 1, bis);
  if (!links.length || !rechts.length) return neu;

  // Dieselbe Bedingung wie bei `linieSchieben`, nur für Gruppen: Eine feste Bahn hat
  // Pixel, eine wachsende hat Anteile. Zwischen beiden gibt es nichts zu
  // verschieben.
  if (achse === 'y') {
    return zeileSchieben(neu, bahnen, links, rechts, delta, einrasten);
  }

  const art = links[0].art;
  if (links.some((b) => b.art !== art)) return neu;
  if (rechts.some((b) => b.art !== art)) return neu;

  const summeLinks = links.reduce((s, b) => s + b.wert, 0);
  const summeRechts = rechts.reduce((s, b) => s + b.wert, 0);
  const gesamt = summeLinks + summeRechts;
  const bezug = art === 'teilt' ? summeTeilt(bahnen) : gesamt;

  let ziel = summeLinks + delta;
  if (einrasten) ziel = raste(ziel, bezug);

  // Kein Abschnitt verschwindet, und keine Bahn darin: Das Kleinstmass
  // gilt je Bahn und wird darum mit ihrer Zahl multipliziert.
  const jeBahn = art === 'teilt' ? kleinstesGewicht(bahnen) : 8;
  ziel = Math.max(jeBahn * links.length,
    Math.min(gesamt - jeBahn * rechts.length, ziel));

  verteile(links, summeLinks, ziel);
  verteile(rechts, summeRechts, gesamt - ziel);
  return neu;
}

/**
 * Der Zug an einer Zeilenkante, in Pixeln gerechnet.
 *
 * ## Die Umrechnung steht beim Aufrufer
 *
 * `delta` kommt in Pixeln des Rasters an — vom Kachelgriff (`kanteLive`) wie vom Lineal
 * (`blattleiste.js`), beide ueber `zeilenSkala`.
 */
function zeileSchieben(neu, bahnen, links, rechts, delta, einrasten) {
  const ganz = bahnen.reduce((s, b) => s + (b.art === 'teilt' ? 0 : b.wert), 0);
  if (ganz <= 0) return neu;
  const deltaPx = delta;

  const summeLinks = links.reduce((s, b) => s + b.wert, 0);
  const summeRechts = rechts.reduce((s, b) => s + b.wert, 0);
  let ziel = summeLinks + deltaPx;
  // Gerastet wird auf das Grundmass des Rasters, 8 px — derselbe Schritt wie die
  // Pfeiltaste am Lineal.
  if (einrasten) ziel = Math.round(ziel / 8) * 8;
  ziel = Math.max(ZEILE_MIN * links.length, ziel);

  // Nur eine feste Nachbarschaft hat eine Summe zu wahren.
  const gibtAb = rechts.every((b) => b.art === 'fest');
  if (gibtAb) {
    const gesamt = summeLinks + summeRechts;
    ziel = Math.min(gesamt - ZEILE_MIN * rechts.length, ziel);
    verteile(links, summeLinks, ziel);
    verteile(rechts, summeRechts, gesamt - ziel);
  } else {
    verteile(links, summeLinks, ziel);
  }
  for (const b of links) b.art = 'fest';
  return neu;
}

/** Setzt eine Gruppe von Bahnen auf eine neue Summe, Anteile gewahrt. */
function verteile(gruppe, alt, neueSumme) {
  if (!gruppe.length) return;
  // Die letzte Bahn bekommt den Rest, statt gerundet zu werden.
  //
  // Ohne das erzeugt oder vernichtet jeder Zug Gewicht: `toFixed(2)` je Bahn, mal
  // sechzig Bahnen.
  const setze = (wert) => {
    let rest = neueSumme;
    for (let i = 0; i < gruppe.length - 1; i++) {
      const w = Number(wert(gruppe[i], i).toFixed(2));
      gruppe[i].wert = w;
      rest -= w;
    }
    // Den Rest nicht erneut runden: Abschnittssummen aus 60 gleichen Bahnen haben mehr
    // als zwei Nachkommastellen. Zweimaliges Runden erzeugte bei einer einzigen Kante
    // bereits 0,0067 Gewicht zusätzlich.
    gruppe[gruppe.length - 1].wert = rest;
  };
  // Der Sonderfall `alt <= 0` ist keiner Vorsicht geschuldet, sondern
  // einer Division: Ohne ihn waere der Faktor unendlich, und aus einer
  // Gruppe leerer Bahnen wuerde eine Gruppe von `NaN`.
  if (alt <= 0) {
    setze(() => neueSumme / gruppe.length);
    return;
  }
  const faktor = neueSumme / alt;
  setze((b) => b.wert * faktor);
}

/**
 * Fügt eine Linie mitten in Bahn `k` ein — sie zerfällt in zwei.
 *
 * Die Gewichte der beiden neuen ergeben zusammen das alte, deshalb
 * bleibt das Bild exakt gleich. Genau das ist der Punkt: Nur so darf man
 * angstfrei teilen.
 */
export function linieEinfuegen(blatt, achse, k) {
  const neu = kopie(blatt);
  const bahnen = reihe(neu, achse);
  const alt = bahnen[k];
  if (!alt) return neu;
  if (achse === 'y' && bahnen.length >= ZEILEN_MAX) return neu;

  const halb = Number((alt.wert / 2).toFixed(2));
  bahnen.splice(k, 1,
    { art: alt.art, wert: halb },
    { art: alt.art, wert: Number((alt.wert - halb).toFixed(2)) });

  for (const p of Object.values(neu.plaetze)) {
    const pos = achse === 'x' ? p.x : p.y;
    const spanne = achse === 'x' ? p.b : p.h;
    if (pos > k) {
      // Komplett dahinter: rückt eine Bahn weiter.
      if (achse === 'x') p.x += 1; else p.y += 1;
    } else if (pos <= k && k < pos + spanne) {
      // Überspannt die geteilte Bahn: wird eine Bahn breiter, bleibt
      // dadurch gleich gross.
      if (achse === 'x') p.b += 1; else p.h += 1;
    }
  }
  return neu;
}

/**
 * Entfernt die Linie zwischen `k` und `k+1` — die zwei Bahnen verschmelzen.
 *
 * Die Gewichte addieren sich, die Art der breiteren gewinnt: Eine feste
 * 300-px-Bahn neben einer 5-%-Bahn soll fest bleiben, nicht plötzlich
 * mitwachsen.
 *
 * Anders als das Einfügen ist das hier nicht verlustfrei.
 */
export function linieEntfernen(blatt, achse, k) {
  const bahnen0 = reihe(blatt, achse);
  if (bahnen0.length <= 1 || !bahnen0[k] || !bahnen0[k + 1]) return kopie(blatt);

  const neu = kopie(blatt);
  const bahnen = reihe(neu, achse);
  const a = bahnen[k];
  const b = bahnen[k + 1];
  const sieger = a.wert >= b.wert ? a.art : b.art;
  bahnen.splice(k, 2, { art: sieger, wert: Number((a.wert + b.wert).toFixed(2)) });

  for (const p of Object.values(neu.plaetze)) {
    const pos = achse === 'x' ? p.x : p.y;
    const spanne = achse === 'x' ? p.b : p.h;
    const ueberspanntBeide = pos <= k && k + 1 < pos + spanne;
    if (ueberspanntBeide) {
      if (achse === 'x') p.b = Math.max(MIN_SPANNE, p.b - 1);
      else p.h = Math.max(MIN_SPANNE, p.h - 1);
    } else if (pos >= k + 1) {
      if (achse === 'x') p.x -= 1; else p.y -= 1;
    }
  }
  return aufloesen(neu);
}

/**
 * Setzt die Art einer Bahn: `teilt` (nimmt Anteil), `fest` (px) oder —
 * nur bei Zeilen — `inhalt` (so hoch wie die höchste Kachel darin).
 *
 * Die Zusicherung „liest nie eine gemessene Grösse" bleibt: `inhalt` misst nichts,
 * es überlässt die Höhe dem Raster.
 */
export function bahnArt(blatt, achse, k, art) {
  if (art !== 'teilt' && art !== 'fest' && art !== 'inhalt') return kopie(blatt);
  // Jede Achse kennt genau zwei Arten, und es sind nicht dieselben:
  // waagerecht `teilt`/`fest`, senkrecht `inhalt`/`fest`. Eine teilende
  // Zeile würde `kopie` beim nächsten Zug ohnehin geraderücken — sie
  // hier gar nicht erst zuzulassen ist ehrlicher als sie stumm
  // zurückzunehmen.
  if (achse === 'y' ? art === 'teilt' : art === 'inhalt') return kopie(blatt);
  const neu = kopie(blatt);
  const bahn = reihe(neu, achse)[k];
  if (bahn) bahn.art = art;
  return neu;
}

/**
 * Hält einen Platz im Blatt und über den Kleinstmassen.
 *
 * `id` und `blattBreite` sind freiwillig: Wer sie mitgibt, bekommt die erzwungene
 * Mindestbreite dieser Kachelart statt nur „mindestens eine Bahn". Ohne sie gilt
 * nur die eine Bahn — damit die Aufrufer, die keine Breite kennen (der Modelltest
 * zum Beispiel), nicht raten müssen.
 */
export function klemmeKachel(blatt, platz, id = '', blattBreite = 0) {
  const sp = blatt.spalten.length;
  const ze = blatt.zeilen.length;
  const mindest = id && blattBreite
    ? mindestBahnen(id, blattBreite, sp)
    : MIN_SPANNE;
  const b = Math.max(mindest, Math.min(sp, Math.round(platz.b)));
  const h = Math.max(MIN_SPANNE, Math.min(ze, Math.round(platz.h)));
  return {
    x: Math.max(0, Math.min(sp - b, Math.round(platz.x))),
    y: Math.max(0, Math.min(ze - h, Math.round(platz.y))),
    b,
    h,
  };
}

/** Überlappen sich zwei Plätze? */
function stoesstAn(a, b) {
  return a.x < b.x + b.b && b.x < a.x + a.b && a.y < b.y + b.h && b.y < a.y + a.h;
}

/**
 * Schiebt überlappte Kacheln nach unten, bis niemand mehr auf niemandem
 * liegt.
 *
 * Warum das terminiert: Jeder Schub erhöht das `y` der geschobenen
 * Kachel echt — sie wird auf `y = anderer.y + anderer.h` gesetzt, und das
 * ist strikt grösser als ihr voriges `y`, weil sie sonst nicht überlappt
 * hätte. Da `y` nach oben durch `ZEILEN_MAX` begrenzt ist, endet die Kette.
 *
 * @returns {object | null}
 */
function aufloesenStreng(blatt, vorrang = null) {
  const neu = kopie(blatt);
  const liegend = Object.keys(neu.plaetze).filter((id) => !neu.schwebt[id] && !neu.aus[id]);

  // Ein grosszügiger Deckel: Jede Kachel kann höchstens einmal je Zeile
  // geschoben werden, bevor sie den Rand erreicht.
  const grenze = liegend.length * ZEILEN_MAX + 1;
  for (let runde = 0; runde < grenze; runde++) {
    let stiess = false;
    for (const a of liegend) {
      for (const b of liegend) {
        if (a === b) continue;
        const pa = neu.plaetze[a];
        const pb = neu.plaetze[b];
        if (!stoesstAn(pa, pb)) continue;
        // Wer weicht?
        //
        // Die gerade abgelegte Kachel bekommt ihre Zellen — das ist die Zusage der Geste,
        // und ohne sie hiesse „hierhin" nur „irgendwohin in der Nähe".
        const weicht = a === vorrang ? pb
          : b === vorrang ? pa
          : liegend.indexOf(a) > liegend.indexOf(b) ? pa : pb;
        const bleibt = weicht === pa ? pb : pa;

        // Erst zur Seite, dann nach unten: Rechts neben `bleibt` ist oft Platz.
        const freiBei = (x) => x >= 0
          && x + weicht.b <= neu.spalten.length
          && !liegend.some((k) => {
            const q = neu.plaetze[k];
            if (q === weicht || q === bleibt) return false;
            return stoesstAn({ ...weicht, x, y: bleibt.y }, q);
          });

        const rechtsVon = bleibt.x + bleibt.b;
        const linksVon = bleibt.x - weicht.b;

        // Rechts zuerst: Wer eine Kachel nach links schiebt, erwartet die
        // verdrängte rechts von sich — die Leserichtung ist auch die
        // Erwartungsrichtung.
        if (freiBei(rechtsVon)) {
          weicht.x = rechtsVon;
          weicht.y = bleibt.y;
        } else if (freiBei(linksVon)) {
          weicht.x = linksVon;
          weicht.y = bleibt.y;
        } else {
          // Eine Zeile tiefer — und dort einen freien Platz suchen.
          const naechstesY = bleibt.y + bleibt.h;
          const passtBei = (x) => x >= 0
            && x + weicht.b <= neu.spalten.length
            && !liegend.some((k) => {
              const q = neu.plaetze[k];
              if (q === weicht) return false;
              return stoesstAn({ ...weicht, x, y: naechstesY }, q);
            });

          weicht.y = naechstesY;
          // Die eigene Spalte zuerst: Wer eine Kachel nach unten
          // verdrängt, erwartet sie unter der alten Stelle, nicht am
          // Zeilenanfang. Erst wenn dort kein Platz ist, wird gesucht.
          if (!passtBei(weicht.x)) {
            for (let x = 0; x + weicht.b <= neu.spalten.length; x += 1) {
              if (passtBei(x)) { weicht.x = x; break; }
            }
          }
        }
        stiess = true;
      }
    }
    if (!stiess) break;
  }

  // Zeilen wachsen mit — bis zur Kappe.
  const noetig = liegend.reduce((m, id) => Math.max(m, neu.plaetze[id].y + neu.plaetze[id].h), 1);
  if (noetig > ZEILEN_MAX) return null;
  while (neu.zeilen.length < noetig) neu.zeilen.push({ art: 'inhalt', wert: ZEILE_HOEHE });

  // Nach dem Wachsen noch einmal prüfen: Bleibt eine Überlappung übrig, hat
  // der Auflöser versagt, und der Zug ist ungültig.
  for (const a of liegend) {
    for (const b of liegend) {
      if (a !== b && stoesstAn(neu.plaetze[a], neu.plaetze[b])) return null;
    }
  }
  return neu;
}

/** Wie `aufloesenStreng`, gibt aber im Fehlerfall das Blatt unverändert zurück. */
function aufloesen(blatt, vorrang = null) {
  return aufloesenStreng(blatt, vorrang) ?? kopie(blatt);
}

/**
 * Legt eine Kachel auf einen Platz.
 *
 * Die abgelegte bekommt ihre Zellen; jede überlappte rutscht nach unten,
 * Kettenreaktion inklusive.
 *
 * @returns {object | null} `null` heisst „geht nicht", nicht „ist passiert".
 */
export function kachelSetzen(blatt, id, platz, blattBreite = 0) {
  const neu = kopie(blatt);
  neu.plaetze[id] = klemmeKachel(neu, platz, id, blattBreite);
  delete neu.aus[id];
  delete neu.schwebt[id];
  return aufloesenStreng(neu, id);
}

/**
 * Schliesst Lücken: Jede Kachel wandert so weit nach oben, wie sie kann.
 *
 * Ein Knopf, kein Automatismus. Wer den Mixer unten rechts haben will,
 * weil dort seine Hand liegt, darf das — eine Oberfläche, die ungefragt
 * aufräumt, nimmt eine Entscheidung zurück, die jemand getroffen hat.
 */
/**
 * Sortiert eine Kachel an eine neue Stelle — alle anderen rücken auf.
 *
 * Beim Ziehen wird die Kachel genommen wie das Fenster einer App, und alles andere
 * passt sich sofort an, ohne Verzögerung oder Platzhalter. Hält man auf einen
 * Zwischenraum, fügt sie sich dort ein.
 *
 * @param {object} blatt
 * @param {string} id Die gezogene Kachel.
 * @param {number} zielZeile Zeile, in die sie soll.
 * @param {number} zielX Bahn, an der der Zeiger steht.
 * @returns {object} Ein neues Blatt. Das alte bleibt unangetastet.
 */
export function kachelEinsortieren(blatt, id, zielZeile, zielX) {
  const neu = kopie(blatt);
  const eigen = neu.plaetze[id];
  if (!eigen) return neu;

  const y = Math.max(0, Math.min(neu.zeilen.length - 1, Math.round(zielZeile)));

  // Alle Kacheln der Zielzeile, von links nach rechts — ohne die
  // gezogene, die wird gleich neu eingefügt.
  const reiheDa = Object.keys(neu.plaetze)
    .filter((k) => k !== id
      && !neu.aus[k] && !neu.schwebt[k]
      && neu.plaetze[k].y === y)
    .sort((a, b) => neu.plaetze[a].x - neu.plaetze[b].x);

  // An welche Stelle der Reihe? Nicht „auf welche Kachel", sondern in welchen
  // Zwischenraum.
  let stelle = reiheDa.length;
  for (let i = 0; i < reiheDa.length; i += 1) {
    const p = neu.plaetze[reiheDa[i]];
    if (zielX < p.x + p.b / 2) { stelle = i; break; }
  }

  const folge = [...reiheDa];
  folge.splice(stelle, 0, id);

  // Neu durchnummerieren: jede Kachel bekommt ihre Breite zurück, an
  // der Stelle, an der sie jetzt steht. Lückenlos von x = 0 an.
  let x = 0;
  for (const k of folge) {
    const p = neu.plaetze[k];
    p.x = x;
    p.y = y;
    x += p.b;
  }

  // ── keine neuen Bahnen. Was nicht passt, geht eine Zeile tiefer. ───
  //
  // Die Bahnen gelten für das ganze Blatt, nicht für eine Zeile: Eine Bahn mehr
  // macht jede Kachel schmaler.
  if (x > neu.spalten.length) {
    // Von hinten so lange eine Kachel eine Zeile tiefer schieben, bis
    // die Reihe passt. Die zuletzt eingefügte zuerst: Wer gerade gezogen
    // hat, soll seine Kachel dort finden, wo er sie hingezogen hat.
    let rest = [...folge];
    let breiteDaRest = x;
    const naechsteZeile = Math.min(neu.zeilen.length - 1, y + 1);
    while (breiteDaRest > neu.spalten.length && rest.length > 1) {
      const letzte = rest[rest.length - 1] === id && rest.length > 1
        ? rest[rest.length - 2]
        : rest[rest.length - 1];
      rest = rest.filter((k) => k !== letzte);
      breiteDaRest -= neu.plaetze[letzte].b;
      neu.plaetze[letzte] = { ...neu.plaetze[letzte], x: 0, y: naechsteZeile };
    }
    // Und die verbliebene Reihe lückenlos neu durchnummerieren.
    let nx = 0;
    for (const k of rest) {
      neu.plaetze[k] = { ...neu.plaetze[k], x: nx, y };
      nx += neu.plaetze[k].b;
    }
  }

  // ── Und dann aufräumen, was das Schieben angerichtet hat ───────────
  //
  // Die Schleife darüber setzt Kacheln auf `x: 0` der nächsten Zeile — ohne zu
  // prüfen, ob dort schon jemand liegt.
  return aufloesenStreng(neu, id);
}

/**
 * Legt eine Kachel auf eine Bahn — nicht zwischen zwei Nachbarn.
 *
 * `kachelEinsortieren` denkt in einer Reihenfolge: Man zieht eine Kachel heraus
 * und schiebt sie an anderer Stelle wieder hinein, alle rücken auf.
 *
 * @param {object} blatt
 * @param {string} id Die gezogene Kachel.
 * @param {number} zielZeile
 * @param {number} zielBahn Bahn unter dem Zeiger, darf gebrochen sein.
 * @returns {object} Ein neues Blatt. Das alte bleibt unangetastet.
 */
export function kachelHinlegen(blatt, id, zielZeile, zielBahn) {
  const neu = kopie(blatt);
  const eigen = neu.plaetze[id];
  if (!eigen) return neu;

  const y = Math.max(0, Math.min(neu.zeilen.length - 1, Math.round(zielZeile)));
  // Die Kachel behält ihre Breite und darf nicht rechts hinausragen.
  const x = Math.max(0, Math.min(neu.spalten.length - eigen.b, Math.round(zielBahn)));

  const herkunft = eigen.y;

  neu.plaetze[id] = { ...eigen, x, y };
  delete neu.aus[id];

  const gelegt = aufloesenStreng(neu, id);

  // Und den eigenen Rest wegräumen.
  const aufgeraeumt = herkunft === y ? gelegt : zeileBuendig(gelegt, herkunft);

  return leereZeilenWeg(aufgeraeumt);
}

/**
 * Entfernt Zeilen, in denen keine einzige Kachel liegt.
 *
 * Eine komplett leere Zeile entsteht, wenn die letzte Kachel daraus weggezogen
 * wird — sie ist der Rest einer Bewegung, nicht ihr Ziel.
 */
export function leereZeilenWeg(blatt) {
  const neu = kopie(blatt);
  const liegend = Object.keys(neu.plaetze)
    .filter((id) => !neu.schwebt[id] && !neu.aus[id]);

  const belegt = new Set();
  for (const id of liegend) {
    const p = neu.plaetze[id];
    for (let y = p.y; y < p.y + p.h; y += 1) belegt.add(y);
  }

  // Von unten nach oben, damit die Indizes darüber gültig bleiben.
  for (let y = neu.zeilen.length - 1; y >= 0; y -= 1) {
    if (belegt.has(y)) continue;
    if (neu.zeilen.length <= 2) break;
    neu.zeilen.splice(y, 1);
    // Alle Plaetze nachziehen, auch die ausgeschalteten.
    //
    // Ein ausgeschaltetes Panel behielte sonst sein altes `y`, waehrend die Zeilen
    // darunter hochruecken.
    for (const id of Object.keys(neu.plaetze)) {
      if (neu.plaetze[id].y > y) {
        neu.plaetze[id] = { ...neu.plaetze[id], y: neu.plaetze[id].y - 1 };
      } else if (neu.plaetze[id].y === y && neu.aus?.[id]) {
        // Fuer eine Tafel ueber die volle Breite faengt `sorgeFuerPlatz` das ab. Zwei
        // halbbreite Tafeln, die sich eine Zeile teilen und gemeinsam ausgeschaltet
        // werden, fallen durch — beim Wiedereinschalten stoert der Fremdinhalt, und die
        // Suche haengt sie ans Blattende.
        neu.plaetze[id] = { ...neu.plaetze[id], zeileWeg: true };
      }
    }
  }

  return neu;
}

/**
 * Schliesst die Randluecken einer Zeile.
 *
 * Kacheln kleben aneinander, nur nicht am Rand.
 *
 * @param {object} blatt
 * @param {number} y Die Zeile, die buendig werden soll.
 * @returns {object} Ein neues Blatt. Das alte bleibt unangetastet.
 */
export function zeileBuendig(blatt, y) {
  const neu = kopie(blatt);
  const breite = neu.spalten.length;

  const liegend = Object.keys(neu.plaetze)
    .filter((id) => !neu.schwebt[id] && !neu.aus[id]);
  const drin = liegend
    .filter((id) => {
      const p = neu.plaetze[id];
      return y >= p.y && y < p.y + p.h;
    })
    .sort((a, b) => neu.plaetze[a].x - neu.plaetze[b].x);

  // Eine leere Zeile ist kein Fall fuer diese Funktion, sondern fuer
  // `leereZeilenWeg`. Hier gibt es nichts zu dehnen.
  if (!drin.length) return neu;

  const stoerung = (id, kasten) => liegend.some((k) => {
    if (k === id) return false;
    return stoesstAn(kasten, neu.plaetze[k]);
  });

  // Rechts zuerst, links danach: Bei einer einzigen Kachel in der Zeile
  // ist es dieselbe, und sie soll am Ende beide Raender beruehren.
  const letzte = drin[drin.length - 1];
  const pr = neu.plaetze[letzte];
  const rechtsFrei = breite - (pr.x + pr.b);
  if (rechtsFrei > 0) {
    const gedehnt = { ...pr, b: pr.b + rechtsFrei };
    if (!stoerung(letzte, gedehnt)) neu.plaetze[letzte] = gedehnt;
  }

  const erste = drin[0];
  const pl = neu.plaetze[erste];
  if (pl.x > 0) {
    const gedehnt = { ...pl, x: 0, b: pl.b + pl.x };
    if (!stoerung(erste, gedehnt)) neu.plaetze[erste] = gedehnt;
  }

  return neu;
}

/**
 * Gibt allen Decks einer Zeile dieselbe Breite.
 *
 * Ohne das wären sie ungleich: `zeileBuendig` dehnt die erste und die letzte
 * Kachel einer Zeile bis an die Ränder, damit keine Lücke bleibt.
 *
 * @param {object} blatt
 * @returns {object} eine Kopie
 */
export function deckzeilenAngleichen(blatt) {
  const neu = kopie(blatt);
  const liegend = Object.keys(neu.plaetze)
    .filter((id) => !neu.schwebt[id] && !neu.aus[id]);

  const zeilen = new Set(liegend.map((id) => neu.plaetze[id].y));
  for (const y of zeilen) {
    const decks = liegend
      .filter((id) => id.startsWith('deck-') && neu.plaetze[id].y === y)
      .sort((a, b) => neu.plaetze[a].x - neu.plaetze[b].x);
    if (decks.length < 2) continue;

    // Nur eine lückenlose Gruppe. Steht der Mixer dazwischen, ist die
    // Zeile keine Deckzeile, und Umverteilen hiesse Verschieben.
    let luecke = false;
    for (let i = 1; i < decks.length; i++) {
      const vor = neu.plaetze[decks[i - 1]];
      if (neu.plaetze[decks[i]].x !== vor.x + vor.b) { luecke = true; break; }
    }
    if (luecke) continue;

    // Alle gleich hoch? Sonst ist es keine Reihe, sondern ein Stapel.
    const hoehe = neu.plaetze[decks[0]].h;
    if (decks.some((id) => neu.plaetze[id].h !== hoehe)) continue;

    const links = neu.plaetze[decks[0]].x;
    const summe = decks.reduce((a, id) => a + neu.plaetze[id].b, 0);
    const je = Math.floor(summe / decks.length);
    if (je < 1) continue;
    let rest = summe - je * decks.length;

    let x = links;
    for (const id of decks) {
      const b = je + (rest > 0 ? 1 : 0);
      if (rest > 0) rest -= 1;
      neu.plaetze[id] = { ...neu.plaetze[id], x, b };
      x += b;
    }
  }
  return neu;
}

export function verdichten(blatt) {
  const neu = kopie(blatt);
  const liegend = Object.keys(neu.plaetze)
    .filter((id) => !neu.schwebt[id] && !neu.aus[id])
    .sort((a, b) => neu.plaetze[a].y - neu.plaetze[b].y);

  const gesetzt = [];
  for (const id of liegend) {
    const p = neu.plaetze[id];
    let y = p.y;
    while (y > 0) {
      const probe = { ...p, y: y - 1 };
      if (gesetzt.some((q) => stoesstAn(probe, q))) break;
      y -= 1;
    }
    p.y = y;
    gesetzt.push(p);
  }

  // Leere Zeilen am Ende fallen weg, aber nie unter zwei (Pult + eine).
  const noetig = Math.max(2, gesetzt.reduce((m, p) => Math.max(m, p.y + p.h), 1));
  neu.zeilen = neu.zeilen.slice(0, Math.max(noetig, 2));
  while (neu.zeilen.length < noetig) neu.zeilen.push({ art: 'inhalt', wert: ZEILE_HOEHE });

  // Und dann jede Zeile bis an beide Ränder füllen.
  let fertig = neu;
  for (let y = 0; y < fertig.zeilen.length; y += 1) fertig = zeileBuendig(fertig, y);
  return fertig;
}

/**
 * Die beiden `grid-template`-Zeichenketten.
 *
 * `teilt` → `minmax(0, <wert>fr)`. Das `minmax(0, …)` ist nicht Zierrat: Ohne es
 * hat eine `fr`-Spur die Mindestgrösse `auto`, und ein breiter Inhalt (eine
 * Trefferliste, eine Wellenform) drückt die Spalte auf, statt zu scrollen.
 *
 * @returns {{ spalten: string, zeilen: string }}
 */
export function zuCss(blatt) {
  const einzeln = (b) => (b.art === 'fest'
    ? `${Number(b.wert.toFixed(2))}px`
    : `minmax(0, ${Number(b.wert.toFixed(2))}fr)`);

  /**
   *   Eine gespeicherte Höhe bindet, der Inhalt setzt die Obergrenze: Das Grid-Item
   *   füllt seine Zeile.
   */
  const pultZeilen = new Set(
    Object.entries(blatt.plaetze || {})
      .filter(([k]) => k === 'mixer' || k === 'master' || k.startsWith('deck-'))
      .map(([, pz]) => pz.y),
  );
  const zeile = (b, i) => {
    if (b.art !== 'fest') return 'auto';
    const px = `${Number(b.wert.toFixed(2))}px`;
    return pultZeilen.has(i) ? `minmax(${px}, auto)` : `fit-content(${px})`;
  };

  return {
    spalten: blatt.spalten.map(einzeln).join(' '),
    zeilen: blatt.zeilen.map(zeile).join(' '),
  };
}

/** Die CSS-Angabe einer einzelnen Kachel. */
export function kachelCss(platz) {
  return {
    gridColumn: `${platz.x + 1} / span ${platz.b}`,
    gridRow: `${platz.y + 1} / span ${platz.h}`,
  };
}

/**
 * Prüft die drei Invarianten und nennt jede Verletzung beim Namen.
 *
 * Eine Prüffunktion, die nur `true`/`false` sagt, ist im Fehlerfall wertlos
 * — man weiss dann, dass etwas kaputt ist, aber nicht was.
 *
 * @returns {string[]} leer heisst: alles in Ordnung.
 */
export function blattPruefen(blatt) {
  const klagen = [];
  if (!blatt.spalten?.length) klagen.push('keine Spalte');
  if (!blatt.zeilen?.length) klagen.push('keine Zeile');
  if (blatt.zeilen?.length > ZEILEN_MAX) {
    klagen.push(`${blatt.zeilen.length} Zeilen, erlaubt sind ${ZEILEN_MAX}`);
  }
  for (const [name, bahnen] of [['Spalte', blatt.spalten], ['Zeile', blatt.zeilen]]) {
    for (const [i, b] of (bahnen ?? []).entries()) {
      // Eine Spalte mit dieser Art käme durch `zuCss` als `minmax(0, 720fr)` heraus —
      // gültig aussehendes CSS mit einer Zahl, die Pixel meint. Lieber eine Klage als
      // ein stiller Unsinn.
      const gueltig = b.art === 'teilt' || b.art === 'fest'
        || (b.art === 'inhalt' && name === 'Zeile');
      if (!gueltig) klagen.push(`${name} ${i}: Art "${b.art}"`);
      if (!Number.isFinite(b.wert) || b.wert <= 0) klagen.push(`${name} ${i}: Wert ${b.wert}`);
    }
  }

  const liegend = Object.keys(blatt.plaetze ?? {})
    .filter((id) => !blatt.schwebt?.[id] && !blatt.aus?.[id]);

  // (1) Jede Kachel liegt vollständig im Blatt.
  for (const id of liegend) {
    const p = blatt.plaetze[id];
    if (p.x < 0 || p.y < 0 || p.b < 1 || p.h < 1) klagen.push(`${id}: ${JSON.stringify(p)}`);
    if (p.x + p.b > blatt.spalten.length) klagen.push(`${id} ragt rechts hinaus`);
    if (p.y + p.h > blatt.zeilen.length) klagen.push(`${id} ragt unten hinaus`);
  }

  // (2) Nie zwei Rasterkacheln auf derselben Zelle.
  for (let i = 0; i < liegend.length; i++) {
    for (let j = i + 1; j < liegend.length; j++) {
      if (stoesstAn(blatt.plaetze[liegend[i]], blatt.plaetze[liegend[j]])) {
        klagen.push(`${liegend[i]} und ${liegend[j]} liegen aufeinander`);
      }
    }
  }

  // (3) `zuCss` ergibt eine gültige grid-template-Zeichenkette.
  const css = zuCss(blatt);
  for (const [name, text] of Object.entries(css)) {
    if (!text || /NaN|undefined/.test(text)) klagen.push(`zuCss.${name}: "${text}"`);
  }
  return klagen;
}

/**
 * Die Wanderung vom alten Speicher auf das Blatt.
 *
 * Die alten Schlüssel bleiben stehen.
 *
 * Was sie ehrlich nicht leistet: Sie reproduziert die `grid-auto-flow:
 * dense`-Packung nicht.
 *
 * @param {object} alt
 * @param {object} [alt.layout] Inhalt von `hades-layout`.
 * @param {string} [alt.pult] Inhalt von `hades-pult`, z. B. "40.00 20.00 40.00".
 * @param {string} [alt.reiter] Inhalt von `hades-reiter`.
 * @param {{id: string, zone: string, spann?: number}[]} [alt.panels] Die Panel-Liste.
 */
export function wandereVonAlt(alt = {}) {
  const panels = alt.panels ?? [];
  const tafeln = panels.filter((p) => p.zone === 'tafel').map((p) => p.id);
  const blatt = vorgabeBlatt(tafeln, tafeln[0] ?? 'bibliothek');
  const layout = alt.layout;
  if (!layout || typeof layout !== 'object') return blatt;

  // 1 · Die Spaltenlinien kommen aus `hades-pult`, nicht aus einer Vorgabe.
  //     "40.00 20.00 40.00" ergibt die Kanten 0, 40, 60, 100 - und damit
  //     die vier Spalten 40/10/10/40, auf denen eine halbe Tafel exakt
  //     50 % ist.
  const teile = String(alt.pult ?? '').split(' ').map(Number);
  if (teile.length === 3 && teile.every(Number.isFinite)
      && Math.abs(teile[0] + teile[1] + teile[2] - 100) < 0.5) {
    const n = blatt.spalten.length;
    const [a, m] = teile;
    const bahnenA = Math.max(1, Math.round(a * n / 100));
    const bahnenM = Math.max(1, Math.round(m * n / 100));
    const bahnenB = Math.max(1, n - bahnenA - bahnenM);
    // Passt die Summe nicht auf, verliert die Mitte — sie ist die
    // schmalste der drei und verkraftet eine Bahn am ehesten.
    const mitte = Math.max(2, n - bahnenA - bahnenB);
    // Die Mitte trägt zwei Kacheln.
    //
    // Der alte Speicher beschreibt drei Kacheln (Deck, Mixer, Deck).
    const mixerB = Math.max(1, Math.round(mitte / 2));
    const masterB = Math.max(1, mitte - mixerB);
    blatt.plaetze['deck-a'] = { x: 0, y: 0, b: bahnenA, h: 1 };
    blatt.plaetze.mixer = { x: bahnenA, y: 0, b: mixerB, h: 1 };
    blatt.plaetze.master = { x: bahnenA + mixerB, y: 0, b: masterB, h: 1 };
    blatt.plaetze['deck-b'] = { x: bahnenA + mitte, y: 0, b: n - bahnenA - mitte, h: 1 };
  }

  // 2 · Unsichtbares wandert in die Ablage.
  //
  // Ein fehlender Eintrag ist nicht „sichtbar".
  blatt.aus = {};
  for (const p of panels) {
    const eintrag = layout.sichtbar?.[p.id];
    const sichtbar = eintrag === undefined
      ? (p.zone !== 'tafel' || p.id === (tafeln[0] ?? ''))
      : !!eintrag;
    if (!sichtbar) blatt.aus[p.id] = true;
  }

  // 3 · Im Reitermodus liegt nur die gemerkte Tafel.
  const imReiter = layout.tafelmodus === 'reiter';
  const gemerkt = String(alt.reiter ?? '').replace(/^tafel-/, '');
  if (imReiter) {
    for (const id of tafeln) {
      if (id === gemerkt) delete blatt.aus[id];
      else blatt.aus[id] = true;
    }
    if (!tafeln.includes(gemerkt) && tafeln.length) delete blatt.aus[tafeln[0]];
  }

  // 4 · Die sichtbaren Tafeln zeilenweise füllen, bis zwölf Zwölftel voll
  //     sind. `spann` ist der Anteil; die vier Spalten fassen zwölf
  //     Zwölftel, also belegt eine Halbe zwei Spalten.
  const sichtbareTafeln = tafeln.filter((id) => !blatt.aus[id]);
  const spannVon = (id) => {
    const ausSpeicher = layout.spann?.[id];
    if (Number.isFinite(ausSpeicher)) return Math.max(1, Math.min(12, ausSpeicher));
    return panels.find((p) => p.id === id)?.spann ?? 12;
  };

  let zeile = 1;
  let belegt = 0;
  for (const id of sichtbareTafeln) {
    const zwoelftel = spannVon(id);
    if (belegt > 0 && belegt + zwoelftel > 12) { zeile += 1; belegt = 0; }
    // Zwölftel auf die vier Spalten abbilden: 12 Zwölftel = 4 Spalten.
    const x = Math.round((belegt / 12) * blatt.spalten.length);
    const b = Math.max(1, Math.round((zwoelftel / 12) * blatt.spalten.length));
    blatt.plaetze[id] = {
      x: Math.min(x, blatt.spalten.length - 1),
      y: zeile,
      b: Math.min(b, blatt.spalten.length - Math.min(x, blatt.spalten.length - 1)),
      h: 1,
    };
    belegt += zwoelftel;
    if (belegt >= 12) { zeile += 1; belegt = 0; }
  }
  for (const id of tafeln) if (blatt.aus[id]) delete blatt.plaetze[id];

  // 5 · Genug Zeilen, damit niemand hinausragt.
  const noetig = Math.max(2, ...Object.values(blatt.plaetze).map((p) => p.y + p.h));
  while (blatt.zeilen.length < Math.min(noetig, ZEILEN_MAX)) {
    // Inhaltshoch, nicht teilend.
    blatt.zeilen.push({ art: 'inhalt', wert: ZEILE_HOEHE });
  }

  // 6 · Der freie Modus wird `schwebt` je Kachel — damit ist „wohin geht
  //     sie zurück" nie undefiniert, und aus einem Weltenschalter wird eine
  //     Eigenschaft.
  blatt.frei = {};
  for (const [id, k] of Object.entries(layout.frei ?? {})) {
    if (k && Number.isFinite(k.x)) blatt.frei[id] = { ...k };
  }
  if (layout.modus === 'frei') {
    for (const id of Object.keys(blatt.plaetze)) blatt.schwebt[id] = true;
  }

  return aufloesen(blatt);
}
