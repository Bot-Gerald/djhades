// Die Gliederung der Deckkarte folgt der Breite ihrer Kachel.
//
// Die Karte hat zwei Gliederungen (`data-zug` an `.deck`): „reihe“ — das Tempo am Transport, die
// Bänder in einer Reihe, der Kanalfader daneben über ihre ganze Höhe — und „eng“, das
// Kompaktprofil für sechzehn Decks.

/** Ab so vielen Decks gibt es die enge Gliederung überhaupt. */
export const ENG_AB_DECKS = 7;
/** Ab dieser Kachelbreite (in `rlh`) steht „reihe“. */
export const REIHE_AB_RLH = 330;
/** Unter dieser Kachelbreite (in `rlh`) steht „eng“. */
export const ENG_UNTER_RLH = 320;

/**
 * Welche Gliederung gilt — eine reine Funktion, ohne Dokument.
 *
 * @param {number} decks Zahl der Decks im Pult.
 * @param {number | null} breiteRlh Breite der Kachel in `rlh`; `null` oder 0, solange sie nicht
 *   gemessen ist (ausgeblendetes Panel).
 * @param {string} [bisher] Was die Karte gerade ist.
 * @returns {'reihe' | 'eng'}
 */
export function gliederungFuer(decks, breiteRlh, bisher = '') {
  if (decks < ENG_AB_DECKS) return 'reihe';
  const alt = bisher === 'reihe' ? 'reihe' : 'eng';
  if (!(breiteRlh > 0)) return alt;
  if (breiteRlh >= REIHE_AB_RLH) return 'reihe';
  if (breiteRlh < ENG_UNTER_RLH) return 'eng';
  return alt;
}

let beobachter = null;
let mass = null;

/** Die Zeilenhöhe der Wurzel in Pixeln — das Mass der Schwellen (`rlh`). */
function rlhPx() {
  const wert = Number.parseFloat(getComputedStyle(document.documentElement).lineHeight);
  return wert > 0 ? wert : 1;
}

/**
 * Beobachtet die Kacheln der Decks und gliedert jede Karte nach ihrer Breite — einmal sofort,
 * danach bei jeder Grössenänderung.
 *
 * @param {number} decks Zahl der Decks im Pult.
 * @param {(karte: HTMLElement, eng: boolean) => void} schalte Hängt die Karte um
 * (`Deckbedienung.gliedere`); sie tut nichts, wenn die Karte schon so steht.
 */
export function beobachteGliederung(decks, schalte) {
  beobachter?.disconnect();
  beobachter = null;
  mass?.disconnect();
  mass = null;
  const karten = [...document.querySelectorAll('.pult > * > .deck')];
  // Bis sechs Decks gibt es nichts zu beobachten: immer „reihe“.
  if (decks < ENG_AB_DECKS) {
    for (const karte of karten) schalte(karte, false);
    return;
  }
  const pruefe = (kachel, breitePx, massPx) => {
    const karte = kachel.querySelector(':scope > .deck');
    if (!karte) return;
    const soll = gliederungFuer(decks, breitePx / massPx, karte.dataset.zug);
    schalte(karte, soll === 'eng');
  };
  beobachter = new ResizeObserver((eintraege) => {
    // Das Umhängen schreibt ins DOM. Das gemeinsame Mass daher einmal davor lesen,
    // statt nach jeder geänderten Karte erneut eine Stilrunde anzufordern.
    const massPx = rlhPx();
    for (const eintrag of eintraege) {
      // Die Innenbreite: An ihr misst auch `@container kachel`.
      const breite = eintrag.contentBoxSize?.[0]?.inlineSize ?? eintrag.contentRect.width;
      pruefe(eintrag.target, breite, massPx);
    }
  });
  // Dieselbe Innenbreite, die der Beobachter meldet (ohne Polster der Kachel).
  const innen = (kachel) => {
    const stil = getComputedStyle(kachel);
    return kachel.clientWidth - (Number.parseFloat(stil.paddingLeft) || 0) - (Number.parseFloat(stil.paddingRight) || 0);
  };
  const pruefeKarten = (karten) => {
    const massPx = rlhPx();
    const masse = karten.map((karte) => ({ kachel: karte.parentElement, breite: innen(karte.parentElement) }));
    for (const { kachel, breite } of masse) pruefe(kachel, breite, massPx);
  };
  const pruefeAlle = () => pruefeKarten([...document.querySelectorAll('.pult > * > .deck')]);
  // Sofort, vor dem ersten Bild: Die Kacheln stehen schon im Raster (`panels.setzeDecks`).
  pruefeKarten(karten);
  for (const karte of karten) {
    beobachter.observe(karte.parentElement);
  }
  // Auch das Mass kann sich ändern, ohne dass die Kachel es tut. `rlh` ist die Zeilenhöhe der
  // Wurzel, und die setzt `pult-lupe.css` nur, solange `pult-lupe.js` einen Zoom unter 100 % an die
  // Wurzel geschrieben hat und das Pult im Raster steht.
  mass = new MutationObserver(pruefeAlle);
  mass.observe(document.documentElement, { attributes: true, attributeFilter: ['style', 'data-lupe', 'data-lupe-art'] });
  mass.observe(document.body, {
    attributes: true,
    attributeFilter: ['data-layoutmodus', 'data-tafelmodus', 'data-vollansicht', 'data-einzelfenster'],
  });
}
