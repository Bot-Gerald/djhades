import { kanalfaderDb, KANALFADER_MIN_DB, KANALFADER_MAX_DB } from './faderkurve.js';

const SVG = 'http://www.w3.org/2000/svg';
const namen = { mixer: 'Mixer', master: 'Master', bibliothek: 'Bibliothek', technik: 'Audio', einstellungen: 'Einstellungen', sequenzer: 'Sequenzer', vergleich: 'Vergleich', arrangement: 'Arrangement', pinnwand: 'Pinnwand' };

/**
 * Nur lesen: diese Bilder konfigurieren weder Decks noch Anordnung.
 *
 * `anker` nennt die Elemente, an die die Bilder gehängt werden — die Zeilen der Einstellungsseite: die Bandgrenzen unter die Trennfrequenzen,
 * die Faderkurve unter ihre Auswahl, die Vorschau A/B neben die Farbfelder, das Schema der Anordnung unter Raster/Frei. Ohne `anker` gibt es
 * nichts zu zeichnen.
 *
 * @param {Document} dokument
 * @param {{liesLayout: Function, liesBlatt: Function, anker?: {eq?: Element|null, fader?: Element|null, farbe?: Element|null, layout?: Element|null}|null}} haken
 */
export function ruesteEinstellungsHilfen(dokument, { liesLayout, liesBlatt, anker = null }) {
  if (!anker) return null;
  const feld = rolle => dokument.querySelector('[data-vorgabe-fuer="' + rolle + '"]');
  function bild(parent, titel) {
    if (!parent) return null;
    const figur = dokument.createElement('figure'); figur.className = 'einst-minibild';
    const svg = dokument.createElementNS(SVG, 'svg'); svg.setAttribute('viewBox', '0 0 360 110'); svg.setAttribute('role', 'img');
    const text = dokument.createElement('figcaption'); text.textContent = titel;
    figur.append(svg, text); parent.append(figur); return { figur, svg, text };
  }
  function zeichne(svg, tag, attribute, text) {
    const e = dokument.createElementNS(SVG, tag);
    for (const [k, v] of Object.entries(attribute)) e.setAttribute(k, String(v));
    if (text !== undefined) e.textContent = text;
    svg.append(e); return e;
  }
  const eq = bild(anker.eq, 'Bandgrenzen · für neue Decks');
  const fader = bild(anker.fader, 'Faderstellung → Pegel · für neue Decks');
  const farbe = anker.farbe;
  if (farbe) {
    const beispiel = dokument.createElement('div'); beispiel.className = 'einst-farbbeispiel'; beispiel.setAttribute('aria-label', 'Beispiel für die Deckkennzeichnung');
    for (const kennung of ['a', 'b']) {
      const karte = dokument.createElement('div'); karte.className = 'einst-farbdeck'; karte.dataset.deck = kennung;
      const marke = dokument.createElement('span'); marke.className = 'deck-abzeichen'; marke.textContent = kennung.toUpperCase();
      const text = dokument.createElement('span'); text.textContent = 'Deck ' + kennung.toUpperCase(); karte.append(marke, text); beispiel.append(karte);
    }
    farbe.append(beispiel);
  }
  const layout = bild(anker.layout, 'Anordnung (schematisch)');
  if (!layout) return { aktualisieren, anordnungAktualisieren: () => {} };
  let letzterLayoutstand = '';
  function aktualisieren() {
    const tiefFeld = feld('trenn-tief'), hochFeld = feld('trenn-hoch');
    const tief = Number(tiefFeld?.value), hoch = Number(hochFeld?.value);
    const anfang = Number(tiefFeld?.min) / 2, ende = Number(hochFeld?.max) * 2;
    if (eq) { eq.svg.replaceChildren(); eq.svg.setAttribute('aria-label', 'Bandgrenzen nicht verfügbar'); }
    if (eq && Number.isFinite(tief) && Number.isFinite(hoch) && anfang > 0 && ende > hoch && tief > anfang && hoch > tief) {
      eq.svg.replaceChildren(); eq.svg.setAttribute('aria-label', 'Bass bis ' + tief + ' Hz, Mitten bis ' + hoch + ' Hz, darüber Höhen. Vorgabe für neue Decks.');
      const x = hz => 12 + 336 * Math.log(hz / anfang) / Math.log(ende / anfang);
      const grenzen = [12, x(tief), x(hoch), 348];
      for (const [i, name] of ['Bass', 'Mitten', 'Höhen'].entries()) {
        zeichne(eq.svg, 'rect', { x: grenzen[i], y: 18, width: grenzen[i + 1] - grenzen[i] - 1, height: 42, class: 'einst-mini-feld' });
        zeichne(eq.svg, 'text', { x: (grenzen[i] + grenzen[i + 1]) / 2, y: 44, 'text-anchor': 'middle' }, name);
      }
      zeichne(eq.svg, 'text', { x: x(tief), y: 82, 'text-anchor': 'middle' }, tief + ' Hz');
      zeichne(eq.svg, 'text', { x: x(hoch), y: 82, 'text-anchor': 'middle' }, hoch + ' Hz');
      zeichne(eq.svg, 'text', { x: 12, y: 104 }, anfang + ' Hz');
      zeichne(eq.svg, 'text', { x: 348, y: 104, 'text-anchor': 'end' }, ende + ' Hz');
    }
    const kurve = feld('fader-kurve');
    if (fader && kurve) {
      fader.svg.replaceChildren(); const text = kurve.selectedOptions?.[0]?.textContent ?? kurve.value;
      fader.svg.setAttribute('aria-label', 'Kanalfader: ' + text + '. Stellung von unten nach oben, Pegel von ' + KANALFADER_MIN_DB + ' bis ' + KANALFADER_MAX_DB + ' dB.');
      const punkte = Array.from({ length: 65 }, (_, i) => {
        const raw = KANALFADER_MIN_DB + (KANALFADER_MAX_DB - KANALFADER_MIN_DB) * i / 64;
        const db = kanalfaderDb(kurve.value, raw);
        return (42 + i * 300 / 64) + ',' + (82 - (db - KANALFADER_MIN_DB) * 64 / (KANALFADER_MAX_DB - KANALFADER_MIN_DB));
      });
      zeichne(fader.svg, 'path', { d: 'M42 18V82H342', class: 'einst-mini-achse' });
      zeichne(fader.svg, 'polyline', { points: punkte.join(' '), class: 'einst-mini-kurve' });
      zeichne(fader.svg, 'text', { x: 2, y: 25 }, KANALFADER_MAX_DB + ' dB');
      zeichne(fader.svg, 'text', { x: 2, y: 85 }, KANALFADER_MIN_DB);
      zeichne(fader.svg, 'text', { x: 42, y: 104 }, 'unten'); zeichne(fader.svg, 'text', { x: 342, y: 104, 'text-anchor': 'end' }, 'oben');
    }
  }
  function anordnungAktualisieren() {
    const stand = liesLayout(), blatt = liesBlatt();
    const signatur = JSON.stringify([stand, blatt]); if (signatur === letzterLayoutstand) return; letzterLayoutstand = signatur;
    layout.svg.replaceChildren();
    const frei = stand?.modus === 'frei';
    if (!stand?.sichtbar || (!frei && !blatt?.plaetze)) { layout.svg.setAttribute('aria-label', 'Anordnung noch nicht verfügbar'); layout.text.textContent = 'Anordnung noch nicht verfügbar'; return; }
    const sichtbar = Object.entries(frei ? stand.frei ?? {} : blatt.plaetze).filter(([id]) => stand.sichtbar[id] !== false && (frei || !blatt.aus?.[id]));
    if (!sichtbar.length) { layout.svg.setAttribute('aria-label', 'Keine sichtbaren Panels'); layout.text.textContent = 'Keine sichtbaren Panels'; return; }
    const plaetze = sichtbar.map(([id, p]) => [id, frei ? stand.frei?.[id] : p]).filter(([, p]) => p && [p.x, p.y, p.b, p.h].every(Number.isFinite) && p.b > 0 && p.h > 0);
    if (!plaetze.length) { layout.svg.setAttribute('aria-label', 'Anordnung noch nicht verfügbar'); layout.text.textContent = 'Anordnung noch nicht verfügbar'; return; }
    const breite = frei ? Math.max(...plaetze.map(([, p]) => p.x + p.b)) : blatt.spalten?.length;
    const hoehe = frei ? Math.max(...plaetze.map(([, p]) => p.y + p.h)) : blatt.zeilen?.length;
    if (!(breite > 0 && hoehe > 0)) return;
    for (const [id, p] of plaetze) {
      if (![p.x, p.y, p.b, p.h].every(Number.isFinite) || p.b <= 0 || p.h <= 0) continue;
      const x = 6 + p.x * 348 / breite, y = 4 + p.y * 100 / hoehe, b = p.b * 348 / breite, h = p.h * 100 / hoehe;
      const name = id.startsWith('deck-') ? 'Deck ' + id.slice(5).toUpperCase() : namen[id] ?? id;
      const rect = zeichne(layout.svg, 'rect', { x, y, width: Math.max(0, b - 2), height: Math.max(0, h - 2), class: 'einst-mini-feld' });
      const titel = dokument.createElementNS(SVG, 'title'); titel.textContent = name; rect.append(titel);
      if (b >= 52 && h >= 22) zeichne(layout.svg, 'text', { x: x + b / 2, y: y + h / 2 + 4, 'text-anchor': 'middle' }, name);
    }
    const beschreibung = (frei ? 'Frei' : 'Raster') + ' · ' + plaetze.map(([id]) => id.startsWith('deck-') ? 'Deck ' + id.slice(5).toUpperCase() : namen[id] ?? id).join(', ');
    layout.svg.setAttribute('aria-label', beschreibung); layout.text.textContent = (frei ? 'Freie Anordnung' : 'Rasteranordnung') + ' (schematisch)';
  }
  aktualisieren(); anordnungAktualisieren(); return { aktualisieren, anordnungAktualisieren };
}
