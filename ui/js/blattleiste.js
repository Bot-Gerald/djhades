/**
 * Das Lineal über dem Blatt.
 *
 * Hier wird nicht gerechnet.
 *
 * Die Leiste zeichnet, was `panels.js` ihr über `bahnen()` sagt, und meldet Gesten
 * zurück.
 */

import { ziehe } from './ziehen.js';
import * as panels from './panels.js';

/** 17 px, sichtbar 3 (WCAG 2.5.8 mit der Höhe). */
const KNAUF_BREITE = 17;

/** Eine Raste (1/60) ist 1,67 %. */
const TASTE_SCHRITT = 1.67;

/**
 * Die Leisten, eine je Achse.
 *
 * `x` liegt waagerecht über dem Blatt, `y` senkrecht links davon.
 *
 * @type {{ x: HTMLElement | null, y: HTMLElement | null }}
 */
const leisten = { x: null, y: null };

/** Ob der Anordnen-Modus gerade an ist. Wird nie abgelegt. */
let anordnen = false;

/**
 * Ob gerade ein Knauf gezogen wird.
 *
 * `index.js` haengt an `panels.starte()` einen Melder, der bei jeder
 * Blattaenderung `auffrischen()` ruft - ein Neubau der Leiste naehme den gezogenen
 * Knauf aus dem DOM.
 */
let zugLaeuft = false;

/** Meldet Sätze an die Statuszeile. Von `starte` gesetzt. */
let melden = null;

/**
 * Baut das Spaltenlineal neu.
 *
 * Neu bauen statt nachpflegen: Die Leiste ist eine Liste aus dem Zustand,
 * und eine Liste aus dem Zustand baut man neu. Nachpflegen hiesse, jede
 * Änderung zweimal zu beschreiben.
 */
/**
 * Setzt Lage und Höhe des senkrechten Lineals aus dem gemessenen Blatt.
 *
 * Das CSS kann das nicht: Wie hoch das Blatt gerade ist, hängt von
 * seinem Inhalt ab, und wo es anfängt, von der Kopfleiste plus dem
 * waagerechten Lineal. Beides steht erst nach dem Layout fest.
 */
function lageSetzen() {
  const y = leisten.y;
  const haupt = document.querySelector('main');
  if (!(y instanceof HTMLElement) || !(haupt instanceof HTMLElement)) return;
  const r = haupt.getBoundingClientRect();
  y.style.setProperty('--blatt-oben', `${Math.round(r.top + window.scrollY)}px`);
  y.style.setProperty('--blatt-hoehe', `${Math.round(r.height)}px`);
}

/**
 * Zeichnet eine Leiste — ein Feld je Abschnitt, nicht je Bahn.
 *
 * Ein Feld je Bahn wäre schmaler als seine Beschriftung. Ein Abschnitt reicht von
 * einer Kachelkante zur nächsten.
 */
/**
 * Was in einem Abschnittsfeld steht — Anteil, Pixel, oder beides.
 *
 * Eigene Funktion, weil zwei Stellen sie brauchen: `zeichne` beim
 * Neubau und `werteAuffrischen` waehrend eines Zugs. Zwei Kopien
 * derselben Formatierung waeren zwei Stellen, an denen sich das Komma
 * verschieben kann.
 */
function abschnittText(eigene, summe) {
  const gewicht = eigene.reduce((a, b) => a + (b.art === 'teilt' ? b.wert : 0), 0);
  const pixel = eigene.reduce((a, b) => a + (b.art === 'fest' ? b.wert : 0), 0);
  const stuecke = [];
  if (gewicht > 0) stuecke.push(`${(gewicht / summe * 100).toFixed(1).replace('.', ',')} %`);
  if (pixel > 0) stuecke.push(`${Math.round(pixel)} px`);
  return { text: stuecke.join(' + ') || '0', gewicht, pixel };
}

/**
 * Frischt Groessen und Zahlen auf, ohne ein Element zu ersetzen.
 *
 * ## Warum das sein muss
 *
 * `zeichne()` baut die Leiste mit `replaceChildren` neu. Waehrend eines Zugs ist
 * das toedlich: Der Knauf, an dem der Zeiger haengt, wird aus dem DOM genommen,
 * und mit ihm sterben `setPointerCapture` und die Ereignisse.
 */
function werteAuffrischen(achse) {
  const leiste = leisten[achse];
  if (!leiste) return;
  const spalten = panels.bahnen(achse);
  const summe = spalten.reduce((s, b) => s + (b.art === 'teilt' ? b.wert : 0), 0) || 1;

  for (const feld of leiste.querySelectorAll('.blattleiste-bahn')) {
    const von = Number(feld.dataset.bahn);
    const bis = Number(feld.dataset.bis);
    if (!Number.isFinite(von) || !Number.isFinite(bis)) continue;
    const { text, gewicht, pixel } = abschnittText(spalten.slice(von, bis), summe);
    feld.style.flexGrow = String(gewicht);
    if (pixel > 0) feld.style.flexBasis = `${pixel}px`;
    const wert = feld.querySelector('.blattleiste-wert');
    if (wert && wert.textContent !== text) wert.textContent = text;
  }

  for (const knauf of leiste.querySelectorAll('.blattleiste-knauf')) {
    const von = Number(knauf.dataset.von);
    const linie = Number(knauf.dataset.linie);
    if (!Number.isFinite(von) || !Number.isFinite(linie)) continue;
    if (!knauf.hasAttribute('aria-valuenow')) continue;
    const { gewicht } = abschnittText(spalten.slice(von, linie + 1), summe);
    knauf.setAttribute('aria-valuenow', (gewicht / summe * 100).toFixed(1));
  }
}

function zeichne(achse) {
  const leiste = leisten[achse];
  if (!leiste) return;
  if (achse === 'y') lageSetzen();
  const spalten = panels.bahnen(achse);
  if (!spalten.length) {
    leiste.replaceChildren();
    return;
  }

  const summe = spalten.reduce((s, b) => s + (b.art === 'teilt' ? b.wert : 0), 0) || 1;
  const marken = panels.kanten(achse);
  const wort = achse === 'x' ? 'Bahn' : 'Zeile';
  const teile = [];

  for (let s = 0; s < marken.length - 1; s++) {
    const von = marken[s];
    const bis = marken[s + 1];
    const eigene = spalten.slice(von, bis);
    const teilt = eigene.filter((b) => b.art === 'teilt');
    const fest = eigene.filter((b) => b.art === 'fest');
    const gewicht = teilt.reduce((a, b) => a + b.wert, 0);
    const pixel = fest.reduce((a, b) => a + b.wert, 0);

    // Das Feld eines Abschnitts: so breit wie der Abschnitt selbst, damit
    // Lineal und Raster übereinanderliegen. Ein Lineal, das danebenliegt,
    // ist schlimmer als keines.
    const feld = document.createElement('div');
    feld.className = 'blattleiste-bahn';
    feld.style.flexGrow = String(gewicht);
    if (pixel > 0) feld.style.flexBasis = `${pixel}px`;
    feld.dataset.achse = achse;
    feld.dataset.bahn = String(von);
    feld.dataset.bis = String(bis);
    feld.title = bis - von > 1
      ? `${wort} ${von + 1} bis ${bis} — ${bis - von} Bahnen`
      : `${wort} ${von + 1}`;

    // Prozent mit einer Nachkommastelle, nicht Zwölftel. Zwölftel sind
    // keine Sprache, in der jemand ein Pult aufbaut.
    const wert = document.createElement('span');
    wert.className = 'blattleiste-wert';
    wert.textContent = abschnittText(eigene, summe).text;
    feld.append(wert);

    // Das Artschild — in Worten, nicht als Zeichen. Ein Pfeil oder ein
    // Schloss müsste erklärt werden; „wächst mit" nicht.
    const art = document.createElement('button');
    art.type = 'button';
    art.className = 'blattleiste-art';
    const einheitlich = teilt.length === 0 || fest.length === 0;
    if (!einheitlich) {
      // Ein Abschnitt aus zweierlei Bahnen hat keine Art, die man
      // umschalten könnte. Er sagt das, statt einen Knopf anzubieten,
      // der nichts tut — derselbe Grund wie beim stummen Knauf.
      art.textContent = 'gemischt';
      art.classList.add('blattleiste-art-stumm');
      art.setAttribute('aria-disabled', 'true');
      art.tabIndex = -1;
      art.title = `${wort} ${von + 1} bis ${bis} sind teils fest, teils wachsend. `
        + 'Stelle die einzelnen Bahnen gleich, dann lässt sich der Abschnitt umschalten.';
    } else {
      const istTeilt = fest.length === 0;
      const viele = bis - von > 1 ? ` (${bis - von} Bahnen)` : '';
      art.textContent = istTeilt ? 'wächst mit' : 'bleibt so';
      art.title = (istTeilt
        ? 'Dieser Abschnitt nimmt Anteil am freien Platz — klicken, um ihn festzuhalten'
        : 'Dieser Abschnitt bleibt, wie er ist — klicken, damit er wieder mitwächst') + viele;
      art.addEventListener('click', () => {
        // Der Rückweg einer Zeile heisst `inhalt`, nicht `teilt`.
        const zurueck = achse === 'y' ? 'inhalt' : 'teilt';
        panels.bahnArtSetzen(achse, von, istTeilt ? 'fest' : zurueck, bis);
        const name = bis - von > 1 ? `${wort} ${von + 1} bis ${bis}` : `${wort} ${von + 1}`;
        melden?.(istTeilt ? `${name} bleibt jetzt stehen` : `${name} wächst wieder mit`);
        zeichne(achse);
      });
    }
    feld.append(art);
    teile.push(feld);

    // Zwischen zwei Abschnitten ein Knauf. Nach dem letzten keiner — dort
    // ist kein Nachbar, mit dem sich etwas teilen liesse.
    if (s < marken.length - 2) {
      teile.push(knaufBauen(achse, von, bis, marken[s + 2], summe));
    }
  }

  leiste.replaceChildren(...teile);
}

/**
 * Ein Knauf zwischen Bahn `k` und `k+1`.
 *
 * `role="separator"` mit `tabindex` ist nach den ARIA-Praxisrichtlinien ein
 * Fokus-Separator: Er trägt `aria-valuenow` und muss mit den Pfeiltasten bedienbar
 * sein.
 */
function knaufBauen(achse, von, bis, bisRechts, summe) {
  // Die Linie liegt zwischen der letzten Bahn des linken Abschnitts und
  // der ersten des rechten.
  const k = bis - 1;
  const leiste = leisten[achse];
  const wort = achse === 'x' ? 'Bahn' : 'Zeile';
  const knauf = document.createElement('div');
  knauf.className = 'blattleiste-knauf';
  knauf.dataset.linie = String(k);
  knauf.dataset.von = String(von);
  knauf.dataset.bis = String(bisRechts);
  knauf.dataset.achse = achse;
  knauf.setAttribute('role', 'separator');
  // Die ORIENTIERUNG ist die des Trenners, nicht die der Leiste: Ein
  // Knauf im waagerechten Lineal trennt links von rechts und steht
  // senkrecht; einer im senkrechten Lineal trennt oben von unten und
  // liegt waagerecht.
  knauf.setAttribute('aria-orientation', achse === 'x' ? 'vertical' : 'horizontal');
  knauf.tabIndex = 0;

  const spalten = panels.bahnen(achse);
  // Die beiden Abschnitte, nicht die beiden Bahnen: Was hier gezogen wird,
  // ist eine Kachelkante. Der Grund steht bei `kanteSchieben` in blatt.js.
  const linksBahnen = spalten.slice(von, bis);
  const rechtsBahnen = spalten.slice(bis, bisRechts);
  const links = linksBahnen[0];
  const rechts = rechtsBahnen[0];
  const gewichtLinks = linksBahnen.reduce((s, b) => s + (b.art === 'teilt' ? b.wert : 0), 0);
  const anteil = gewichtLinks / summe * 100;
  knauf.setAttribute('aria-label', `Kante zwischen ${wort} ${von + 1}–${bis} und ${bis + 1}–${bisRechts}`);

  // ── Eine Fuge zwischen verschiedenen Arten lässt sich nicht ziehen ──
  //
  // `linieSchieben` lehnt sie ab: Es gibt keine gemeinsame Summe zu verteilen.
  const pixelArt = (b) => b.art === 'fest' || b.art === 'inhalt';
  const gleicheArt = Boolean(links) && Boolean(rechts)
    && (achse === 'y'
      ? [...linksBahnen, ...rechtsBahnen].every(pixelArt)
      : linksBahnen.every((b) => b.art === links.art)
        && rechtsBahnen.every((b) => b.art === links.art));
  if (!gleicheArt) {
    knauf.classList.add('blattleiste-knauf-stumm');
    knauf.setAttribute('aria-disabled', 'true');
    knauf.tabIndex = -1;
    knauf.title = `${wort} ${k + 1} ${links.art === 'fest' ? 'bleibt so' : 'wächst mit'}, `
      + `${wort} ${k + 2} ${rechts?.art === 'fest' ? 'bleibt so' : 'wächst mit'} — `
      + 'zwischen beiden gibt es nichts zu verteilen. '
      + 'Stelle eine der beiden um, dann lässt sich die Linie ziehen.';
    return knauf;
  }
  knauf.setAttribute('aria-valuenow', anteil.toFixed(1));
  knauf.setAttribute('aria-valuemin', '0');
  knauf.setAttribute('aria-valuemax', '100');

  // Wie viel Gewicht ein Pixel wert ist, hängt davon ab, wie breit das
  // Blatt gerade ist. Einmal beim Zugbeginn gefragt — würde die Einheit
  // mitwachsen, zöge man gegen die eigene Wirkung an.
  const proPixel = () => {
    // Zeilen sind Pixel. Eine Einheit ist darum ein Pixel des Rasters, wie am
    // Kachelgriff.
    if (achse === 'y') return panels.zeilenSkala();
    const r = leiste?.getBoundingClientRect();
    // Die Laenge der Leiste in ihrer eigenen Richtung: waagerecht die
    // Breite, senkrecht die Hoehe. Mit der falschen Zahl zieht man
    // gegen ein anderes Mass, als man sieht.
    const laenge = r ? (achse === 'x' ? r.width : r.height) : 1;
    return Math.max(1, laenge / Math.max(1, summe));
  };

  /**
   * Ohne diesen Merkposten schiebt jeder Bewegungsschritt vom INZWISCHEN geaenderten
   * Stand.
   */
  let anfangLinks = null;

  /** Die Summe eines Abschnitts, jetzt gefragt. */
  const summeVon = (a, b) => panels.bahnen(achse).slice(a, b)
    .reduce((s, x) => s + x.wert, 0);

  /** Schiebt die Kante auf das Ziel, das der Zug meint — nicht weiter. */
  const zumZiel = (z) => {
    if (anfangLinks === null) anfangLinks = summeVon(von, bis);
    const ist = summeVon(von, bis);
    panels.kanteZiehen(achse, von, k, bisRechts, anfangLinks + z.delta - ist, !z.alt);
  };

  ziehe(knauf, {
    einheit: proPixel,
    lies: () => ({ k }),
    // Ein Schritt ist ein Gewichtspunkt. `ziehe` rechnet Pixel darin um.
    bewege: (z, dx, dy, e) => ({
      ...z,
      // Waagerecht zieht man nach rechts, senkrecht nach unten.
      delta: achse === 'x' ? dx : dy,
      alt: e?.altKey === true,
    }),
    vorschau: (z, laeuft) => {
      // Vor dem Anwenden setzen: `zumZiel` loest den Aenderungsmelder
      // aus, und der fragt diesen Schalter.
      zugLaeuft = Boolean(laeuft);
      knauf.classList.toggle('blattleiste-zieht', Boolean(laeuft));
      if (!laeuft) { anfangLinks = null; return; }
      if (z.delta === undefined) return;
      // Während des Zuges schon anwenden: Diese Geste ist verlustfrei,
      // also gibt es nichts zu verlieren — und ein Lineal, das erst beim
      // Loslassen springt, lässt einen blind ziehen.
      zumZiel(z);
      // `werteAuffrischen` und nicht `zeichne`: Der Neubau naehme den Knauf aus dem DOM,
      // an dem dieser Zug gerade haengt.
      werteAuffrischen(achse);
    },
    ablegen: (z) => {
      zugLaeuft = false;
      knauf.classList.remove('blattleiste-zieht');
      if (z.delta !== undefined) zumZiel(z);
      anfangLinks = null;
      zeichne(achse);
      // Gemeldet werden die Abschnitte, nicht die zwei Randbahnen.
      const jetzt = panels.bahnen(achse);
      const s = jetzt.reduce((a, b) => a + (b.art === 'teilt' ? b.wert : 0), 0) || 1;
      const teilSumme = (a, b) => jetzt.slice(a, b)
        .reduce((x, y) => x + (y.art === 'teilt' ? y.wert : 0), 0) / s * 100;
      melden?.(`${teilSumme(von, bis).toFixed(1).replace('.', ',')} % / `
        + `${teilSumme(bis, bisRechts).toFixed(1).replace('.', ',')} %`);
    },
    // Der Schritt hängt von der Art ab, nicht von der Achse.
    //
    // `TASTE_SCHRITT` ist 1,67 — eine Raste von 1/60 in Prozent.
    schritt: achse === 'y' || links.art === 'fest' ? 8 : TASTE_SCHRITT,
    fein: achse === 'y' || links.art === 'fest' ? 2 : TASTE_SCHRITT / 4,
  });

  // Teilen und Verschmelzen liegen auf den Tasten, die überall dasselbe
  // heissen: Einfg fügt hinzu, Entf nimmt weg.
  knauf.addEventListener('keydown', (e) => {
    if (e.key === 'Insert') {
      e.preventDefault();
      panels.linieTeilen(achse, k);
      zeichne(achse);
    } else if (e.key === 'Delete') {
      e.preventDefault();
      if (panels.bahnen(achse).length <= 1) {
        melden?.('Die letzte Bahn bleibt');
        return;
      }
      panels.linieEntfernenAn(achse, k);
      zeichne(achse);
    }
  });

  return knauf;
}

/** Schaltet den Anordnen-Modus. Er wird nie abgelegt (wie die Vollansicht). */
export function anordnenUmschalten() {
  anordnen = !anordnen;
  document.body.dataset.anordnen = String(anordnen);
  if (anordnen) { zeichne('x'); zeichne('y'); }
  melden?.(anordnen
    ? 'Anordnen an — Linien ziehen, Einfg teilt, Entf verschmilzt'
    : 'Anordnen aus');
  return anordnen;
}

/** Ob gerade angeordnet wird. */
export function anordnenAn() {
  return anordnen;
}

/**
 * Hängt die Leiste über das Blatt.
 *
 * @param {(satz: string) => void} [melder] Wohin Sätze für den Menschen gehen.
 */
export function starte(melder) {
  if (typeof melder === 'function') melden = melder;
  if (leisten.x) return;

  const haupt = document.querySelector('main');
  if (!(haupt instanceof HTMLElement)) return;

  // Waagerecht über dem Blatt, senkrecht links davon. Beide vor `main`
  // im DOM; wohin sie gezeichnet werden, entscheidet das CSS-Raster —
  // hier steht nur, dass es sie gibt.
  for (const achse of ['x', 'y']) {
    const l = document.createElement('div');
    l.className = `blattleiste blattleiste-${achse}`;
    l.dataset.achse = achse;
    l.setAttribute('role', 'group');
    l.setAttribute('aria-label', achse === 'x'
      ? 'Bahnen des Blattes — Breiten'
      : 'Zeilen des Blattes — Höhen');
    haupt.before(l);
    leisten[achse] = l;
  }

  document.body.dataset.anordnen = 'false';
  zeichne('x');
  zeichne('y');
}

/** Zeichnet neu — von aussen, wenn sich das Blatt geändert hat. */
export function auffrischen() {
  if (!anordnen) return;
  // Waehrend eines Zugs nur die Zahlen: Ein Neubau nimmt dem Zeiger den Knauf weg.
  // Der Grund steht bei `zugLaeuft`.
  if (zugLaeuft) { werteAuffrischen('x'); werteAuffrischen('y'); return; }
  zeichne('x');
  zeichne('y');
}
