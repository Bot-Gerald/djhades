/**
 * Die Signalwege der Technik-Tafel als Bild.
 *
 * Gerechnet wird ohne DOM, geschrieben nur dort, wo sich ein Wert ändert
 * (`zeichneWeg`): Der Bericht der Engine kommt zehnmal je Sekunde.
 */

/** Wie der Weg in der Ansage heisst — die Zeile selbst trägt das kurze Wort. */
const NAMEN = Object.freeze({
  ausgabe: 'Hauptausgabe',
  cue: 'Kopfhörer',
  booth: 'Booth',
  mikrofon: 'Mikrofon',
});

/** Über welchen Weg ein zweiter Ausgang läuft, in zwei Wörtern. */
const ROUTEN = Object.freeze({
  kanal34: 'Kanal 3/4',
  kanal56: 'Kanal 5/6',
  zweiterStream: 'eigener Stream',
});

/** Was als „kein Wert“ gilt: leer oder ein Strich jeder Länge. */
const KEIN_WERT = /^[—–-]*$/;

/**
 * Der Zustand eines Wegs als Bild.
 *
 * Fünf Zustände, in dieser Rangfolge: `unbekannt`, `fehler`, `warnung`, `an`, `aus`.
 *
 * @param {'ausgabe'|'cue'|'booth'|'mikrofon'} weg
 * @param {{verbunden?: boolean, laeuft?: boolean, geraet?: string|null, route?: string|null, fehler?: string|null, hinweis?: string|null}} [lage]
 * @returns {{zustand: string, text: string, ansage: string, zahlen: boolean, hinweis: string}|null}
 */
export function wegBild(weg, lage = {}) {
  const name = NAMEN[weg];
  if (!name) return null;
  const geraet = String(lage.geraet ?? '').trim();
  const route = ROUTEN[lage.route] ?? '';
  const fehler = String(lage.fehler ?? '').trim();
  const hinweis = String(lage.hinweis ?? '').trim();
  if (!lage.verbunden) {
    return { zustand: 'unbekannt', text: 'getrennt', ansage: `${name}: unbekannt, keine Verbindung zur Engine`, zahlen: false, hinweis: '' };
  }
  if (fehler) return { zustand: 'fehler', text: fehler, ansage: `${name}: ${fehler}`, zahlen: false, hinweis: '' };
  if (!lage.laeuft) return { zustand: 'aus', text: 'aus', ansage: `${name}: aus, kein Gerät gewählt`, zahlen: false, hinweis: '' };
  const worueber = [geraet, route].filter(Boolean).join(' · ') || 'läuft';
  if (hinweis) return { zustand: 'warnung', text: worueber, ansage: `${name}: ${hinweis}`, zahlen: true, hinweis };
  return { zustand: 'an', text: worueber, ansage: `${name} läuft über ${worueber}`, zahlen: true, hinweis: '' };
}

/**
 * Wohin der Grund einer abgesagten Mikrofonwahl gehört.
 *
 * Läuft noch ein Eingang, ist die Absage eine Warnung (der Weg läuft, aber
 * nicht so wie gewählt); läuft keiner, ist sie der Fehler des Wegs. Ein Grund
 * aus dem Bericht geht immer vor: Er gilt dem, was gerade (nicht) läuft.
 *
 * @param {boolean} laeuft  ob der Bericht einen laufenden Eingang meldet
 * @param {string|null|undefined} fehler  der Grund aus dem Bericht (`mic.fehler`)
 * @param {string|null|undefined} absage  der Satz der letzten abgesagten Wahl
 * @returns {{fehler: string, hinweis: string}}
 */
export function absageLage(laeuft, fehler, absage) {
  const grund = String(fehler ?? '').trim();
  const satz = String(absage ?? '').trim();
  if (grund) return { fehler: grund, hinweis: '' };
  return laeuft ? { fehler: '', hinweis: satz } : { fehler: satz, hinweis: '' };
}

/**
 * Wo der Verlauf steht, damit unter keiner Spalte ein Loch bleibt.
 *
 * Die Tafel hat zwei Spalten aus Karten fester Höhe und eine Karte, die beliebig
 * hoch sein kann: den Verlauf. Er steht unter der kürzeren Spalte und nimmt deren
 * Resthöhe.
 *
 * @param {number} links   Höhe der linken Spalte ohne den Verlauf
 * @param {number} rechts  Höhe der rechten Spalte ohne den Verlauf
 * @param {number} bedarf  Mindesthöhe des Verlaufs plus Kartenabstand
 * @returns {'links'|'rechts'|'unten'}
 */
export function verlaufPlatz(links, rechts, bedarf) {
  const unterschied = Math.abs(links - rechts);
  const kuerzere = links >= rechts ? 'rechts' : 'links';
  if (unterschied >= bedarf) return kuerzere;
  return unterschied <= bedarf - unterschied ? 'unten' : kuerzere;
}

/** Zwei Spalten brauchen je 18rem (288 px bei 16 px Schrift) und den Abstand dazwischen. */
const SPALTE_MIN_PX = 288;

/**
 * Hält `data-verlauf` am Raster der Technik-Tafel aktuell.
 *
 * Reicht die Breite für drei Spalten, hat jede Karte einen festen Platz (`breit`), und es gibt nichts auszugleichen.
 *
 * Gemessen werden die beiden Behälter: Sie stehen mit `align-self: start` im Raster und sind so hoch wie ihre Karten
 * — der Verlauf verändert sie nicht, die Wahl kann sich also nicht selbst umstossen.
 *
 * @param {Element|null} raster
 */
export function verlaufEinrichten(raster) {
  if (!raster || typeof ResizeObserver !== 'function') return;
  const [links, rechts] = raster.querySelectorAll(':scope > .technik-spalte');
  const verlauf = raster.querySelector(':scope > .technik-verlauf');
  if (!links || !rechts || !verlauf) return;
  const stellen = () => {
    // Eine verborgene Tafel hat keine Masse: nichts entscheiden, der Stand bleibt.
    if (!raster.clientWidth) return;
    const stil = getComputedStyle(raster);
    const luecke = parseFloat(stil.rowGap) || 0;
    const spaltLuecke = parseFloat(stil.columnGap) || 0;
    const platz = raster.clientWidth >= 3 * SPALTE_MIN_PX + 2 * spaltLuecke
      ? 'breit'
      : raster.clientWidth < 2 * SPALTE_MIN_PX + spaltLuecke
      ? 'schmal'
      : verlaufPlatz(links.offsetHeight, rechts.offsetHeight, (parseFloat(getComputedStyle(verlauf).minHeight) || 0) + luecke);
    if (raster.dataset.verlauf !== platz) raster.dataset.verlauf = platz;
  };
  const waechter = new ResizeObserver(stellen);
  for (const e of [raster, links, rechts]) waechter.observe(e);
  stellen();
}

/** Ob in einer Kachel ein Wert steht oder nur der Strich für „keiner“. */
export function hatWert(text) {
  return !KEIN_WERT.test(String(text ?? '').trim());
}

/**
 * Schreibt das Bild in die Zeile `.technik-weg`.
 *
 * Eine Kachel ohne Wert wird ausgeblendet statt mit einem Strich gezeigt
 * (`data-leer`): Ohne den Weg gibt es das Ding nicht, also auch keinen Platz
 * dafür. `hidden` genügte nicht — `.kennzahlen > div` setzt `display: flex`
 * und schlägt es.
 *
 * @param {Element|null} zeile
 * @param {ReturnType<typeof wegBild>} bild
 */
export function zeichneWeg(zeile, bild) {
  if (!zeile || !bild) return;
  if (zeile.dataset.zustand !== bild.zustand) zeile.dataset.zustand = bild.zustand;
  const feld = zeile.querySelector('.technik-weg-geraet');
  if (feld) {
    if (feld.textContent !== bild.text) feld.textContent = bild.text;
    if (feld.title !== bild.ansage) feld.title = bild.ansage;
  }
  // Der Warnsatz der Zeile. Nicht jede Zeile hat das Feld: Der Kopfhörer
  // trägt seinen Satz in `#cue-latenz-warnung`, den `index.js` schreibt.
  const satz = zeile.querySelector('.technik-weg-hinweis');
  if (satz) {
    const text = bild.hinweis ?? '';
    if (satz.textContent !== text) satz.textContent = text;
    if (satz.hidden !== !text) satz.hidden = !text;
  }
  for (const wert of zeile.querySelectorAll('.technik-weg-werte dd')) {
    const leer = String(!bild.zahlen || !hatWert(wert.textContent));
    const kachel = wert.parentElement;
    if (kachel && kachel.dataset.leer !== leer) kachel.dataset.leer = leer;
  }
}
