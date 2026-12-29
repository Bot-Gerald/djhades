// Der Rückweg einer Zeile der Einstellungsseite.

/** Zwei Stände sind gleich, wenn ihre JSON-Fassung gleich ist (Zahlen, Texte, Listen, Objekte). */
function gleich(a, b) {
  return JSON.stringify(a ?? null) === JSON.stringify(b ?? null);
}

/**
 * @param {object} weg
 * @param {() => boolean} weg.ist      steht die Zeile auf ihrer Vorgabe?
 * @param {() => void} weg.setze       stellt die Vorgabe
 * @param {() => unknown} weg.merke    der jetzige Stand, JSON-fähig
 * @param {(stand: unknown) => void} weg.stelle stellt einen gemerkten Stand zurück
 */
export function erstelleZeilenRueckweg(weg) {
  /** `null` heisst: kein Rückweg. Sonst `{ vorher, nachher }`. */
  let gemerkt = null;
  function lage() {
    if (gemerkt) {
      let jetzt;
      try { jetzt = weg.merke(); } catch { jetzt = undefined; }
      if (!gleich(jetzt, gemerkt.nachher)) gemerkt = null;
    }
    if (gemerkt) return 'rueckweg';
    let steht = false;
    try { steht = Boolean(weg.ist()); } catch { steht = false; }
    return steht ? 'steht' : 'vorgabe';
  }
  return {
    /** `vorgabe` (Knopf bedienbar), `steht` (gesperrt, nichts zu tun) oder `rueckweg`. */
    lage,
    /**
     * Ein Druck auf den Knopf.
     * @returns {'gesetzt'|'zurueck'|'nichts'|'fehlgeschlagen'}
     */
    druecke() {
      const jetzt = lage();
      if (jetzt === 'rueckweg') {
        const { vorher } = gemerkt;
        gemerkt = null;
        weg.stelle(vorher);
        return 'zurueck';
      }
      if (jetzt !== 'vorgabe') return 'nichts';
      const vorher = weg.merke();
      weg.setze();
      const nachher = weg.merke();
      // Nur ein Rückweg, wenn die Vorgabe wirklich steht und sich etwas geändert hat.
      gemerkt = !gleich(vorher, nachher) ? { vorher, nachher } : null;
      return gemerkt ? 'gesetzt' : 'fehlgeschlagen';
    },
    /** Für Proben und Tests: ob gerade ein Rückweg gemerkt ist. */
    hatRueckweg: () => lage() === 'rueckweg',
  };
}

/**
 * Beschriftung und Ansage des Knopfs je Lage.
 */
export function rueckwegKnopfText(lage, name) {
  if (lage === 'rueckweg') return { text: 'Zurücksetzen rückgängig', ansage: name + ': Zurücksetzen rückgängig', gesperrt: false };
  return { text: '', ansage: name + ' auf Vorgabe', gesperrt: lage === 'steht' };
}

/**
 *  - `vorgabe`    Knopf „Vorgabe“ mit „Zurücksetzen rückgängig“ (erstelleZeilenRueckweg)
 *  - `geraet` „Zurück zu …“ nach „Übernehmen“.
 *  - `ablage`     benannte Anordnungen: „vorige Anordnung zurück“ nach dem Laden, „… zurückholen“
 *    nach dem Löschen (panels.js, `layoutRueckwegAnwenden`)
 */
export const RUECKWEG_ART = Object.freeze({
  ausgabe: 'geraet', cue: 'geraet', booth: 'geraet', mikrofon: 'geraet',
  puffer: 'anzeige', latenz: 'anzeige',
  'aufnahme-quelle': 'vorgabe', 'aufnahme-auto': 'vorgabe', 'aufnahme-name': 'vorgabe',
  thema: 'vorgabe', zonen: 'vorgabe', deckansicht: 'vorgabe', layout: 'vorgabe', zoom: 'vorgabe', deckfarbe: 'vorgabe',
  wellenpalette: 'wahl', 'fader-start': 'wahl', 'seq-mitlaufen': 'wahl', sprache: 'wahl',
  'layout-datei': 'ablage', 'bib-dock': 'umkehrbar',
  eq: 'vorgabe', 'eq-anschlag': 'vorgabe', filter: 'vorgabe', fader: 'vorgabe', ausgangsklang: 'vorgabe',
  kanaele: 'wahl', ruecksetzen: 'eigener', speicherplatz: 'endgueltig',
});

export const RUECKWEG_OFFEN = Object.freeze({});
