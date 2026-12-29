/** Bereichsweises Zurücksetzen mit geprüftem Rückweg. Kein DOM, keine Engine. */
export const RESET_ABLAGE = 'hades-einstellungen-rueckweg';
const speicherSitzungen = new WeakMap();
export const RESET_BEREICHE = Object.freeze({
  // Der Satz sagt, was bleibt.
  ansicht: { titel: 'Ansicht', umfang: 'Benannte Layouts bleiben erhalten.',
    schluessel: ['hades-layout', 'hades-blatt', 'hades-thema', 'hades-zonen', 'hades-pad-reiter', 'hades-pult', 'hades-reiter', 'hades-deckfarbe', 'hades-deckansicht'],
    // `hades-zoom-`: der Schalter „Beim Zoomen anpassen“ des Pults.
    praefixe: ['hades-vergleich-', 'hades-zoom-', 'hades-wellen-'] },
  aufnahme: { titel: 'Aufnahme', umfang: 'Laufende Aufnahmen bleiben unverändert.',
    schluessel: ['hades-aufnahme-auto'], praefixe: [] },
  klang: { titel: 'Klangvorgaben', umfang: 'Laufende Decks und Geräte bleiben unverändert.',
    schluessel: ['hades-vorgabe-pult'], praefixe: ['hades-vorgabe-'] },
  schnitt: { titel: 'Schnitt', umfang: 'Projekt und andere Wahlen bleiben erhalten.',
    schluessel: ['hades-schnitt-rasten', 'hades-schnitt-nahansicht', 'hades-schnitt-vorlauf', 'hades-schnitt-mitlaufen',
      'hades-schnitt-kollision', 'hades-schnitt-zoom', 'hades-schnitt-saeule', 'hades-schnitt-inspektor',
      'hades-schnitt-decks', 'hades-schnitt-spektrum', 'hades-piano-roll', 'hades-schnitt-zeitformat',
      'hades-schnitt-slices', 'hades-piano-roll-sicht', 'hades-schnitt-pegelgitter'], praefixe: [] },
});

function sitzungenVerwerfen(speicher, bereich, werte, auswahl = null, sitzung = null) {
  const alle = new Set(speicherSitzungen.get(speicher) ?? []);
  if (sitzung) alle.add(sitzung);
  for (const s of alle) s.verwerfen(bereich, werte, auswahl);
}

function passt(name, bereich) {
  const b = RESET_BEREICHE[bereich];
  return !!b && (b.schluessel.includes(name) || b.praefixe.some((p) => name.startsWith(p)));
}

function schluesselLesen(speicher, bereich, sitzung = null) {
  const b = RESET_BEREICHE[bereich];
  if (!b) throw new Error('Unbekannter Einstellungsbereich');
  const namen = new Set([...b.schluessel, ...(sitzung?.schluessel() ?? []).filter(k => passt(k, bereich))]);
  for (let i = 0; i < speicher.length; i++) {
    const k = speicher.key(i);
    if (typeof k === 'string' && passt(k, bereich)) namen.add(k);
  }
  return [...namen].sort();
}

function setzen(speicher, name, wert) {
  if (wert === null) speicher.removeItem(name);
  else speicher.setItem(name, wert);
  if (speicher.getItem(name) !== wert) throw new Error('Speicher hat die Änderung nicht übernommen');
}

function rueckrollen(speicher, werte) {
  let ganz = true;
  for (const [k, v] of werte) {
    try { setzen(speicher, k, v); } catch { ganz = false; }
  }
  return ganz;
}

/** Der Rückweg enthält auch fehlende Schlüssel. Das ist mehr als eine Liste gelöschter Werte. */
export function resetSchnappschuss(speicher) {
  const roh = speicher.getItem(RESET_ABLAGE);
  if (roh === null) return null;
  const s = JSON.parse(roh);
  const gezielt = s?.auswahl !== undefined;
  if (s?.v !== 1 || !Object.hasOwn(RESET_BEREICHE, s.bereich) || !Array.isArray(s.werte)
      || !s.werte.every((e) => Array.isArray(e) && e.length === 2 && typeof e[0] === 'string'
        && passt(e[0], s.bereich) && (e[1] === null || typeof e[1] === 'string'))
      || new Set(s.werte.map(([k]) => k)).size !== s.werte.length
      || (gezielt ? s.bereich !== 'schnitt' || !Array.isArray(s.auswahl) || s.auswahl.length === 0
        || new Set(s.auswahl).size !== s.auswahl.length || s.auswahl.length !== s.werte.length
        || !s.auswahl.every(k => typeof k === 'string' && s.werte.some(([name]) => k === name))
        : !RESET_BEREICHE[s.bereich].schluessel.every((k) => s.werte.some(([name]) => k === name)))) {
    throw new Error('Der gespeicherte Rückweg ist beschädigt');
  }
  return s;
}

export function einstellungenZuruecksetzen(speicher, bereich, sitzung = null) {
  let werte, gespeichert;
  try {
    gespeichert = schluesselLesen(speicher, bereich, sitzung).map((k) => [k, speicher.getItem(k)]);
    werte = gespeichert.map(([k, v]) => [k, sitzung ? sitzung.getItem(k) : v]);
    const s = { v: 1, bereich, zeit: new Date().toISOString(), werte };
    // Ohne gesicherten Rückweg wird kein einziger Wert entfernt.
    setzen(speicher, RESET_ABLAGE, JSON.stringify(s));
  } catch (e) {
    return { ok: false, geaendert: false, grund: 'Rückweg konnte nicht gespeichert werden: ' + e.message };
  }
  try {
    // Auch ein ungesichertes Entfernen (effektiv null) muss den alten Diskwert löschen.
    for (const [k] of werte) setzen(speicher, k, null);
    sitzungenVerwerfen(speicher, bereich, werte.map(([k]) => [k, null]), null, sitzung);
    return { ok: true, bereich, anzahl: werte.filter(([, v]) => v !== null).length };
  } catch (e) {
    const ganz = rueckrollen(speicher, gespeichert);
    return { ok: false, geaendert: !ganz, grund: ganz
      ? 'Zurücksetzen fehlgeschlagen; der vorherige Stand ist wiederhergestellt.'
      : 'Speicherfehler: Der Bereich ist nur teilweise geändert. Der vollständige Rückweg bleibt erhalten.' };
  }
}

/** Ein Zeilenreset nutzt denselben dauerhaften Rückweg, berührt aber nur seine Schlüssel. */
export function einstellungenVorgabeSetzen(speicher, bereich, name, wert, sitzung = null) {
  let vorher;
  try {
    if (bereich !== 'schnitt' || !passt(name, bereich) || (wert !== null && typeof wert !== 'string')) throw new Error('Ungültige Vorgabe');
    vorher = speicher.getItem(name);
    const werte = [[name, sitzung ? sitzung.getItem(name) : vorher]];
    setzen(speicher, RESET_ABLAGE, JSON.stringify({ v: 1, bereich, zeit: new Date().toISOString(), werte, auswahl: [name] }));
  } catch (e) {
    return { ok: false, geaendert: false, grund: 'Rückweg konnte nicht gespeichert werden: ' + e.message };
  }
  try {
    setzen(speicher, name, wert);
    sitzungenVerwerfen(speicher, bereich, [[name, wert]], [name], sitzung);
    return { ok: true, bereich, anzahl: 1 };
  } catch (e) {
    const ganz = rueckrollen(speicher, [[name, vorher]]);
    return { ok: false, geaendert: !ganz, grund: ganz
      ? 'Zurücksetzen fehlgeschlagen; der vorherige Stand ist wiederhergestellt.'
      : 'Speicherfehler: Die Wahl ist nur teilweise geändert. Der vollständige Rückweg bleibt erhalten.' };
  }
}

export function einstellungenWiederherstellen(speicher, sitzung = null) {
  let s, vorher, journal;
  try {
    journal = speicher.getItem(RESET_ABLAGE);
    s = resetSchnappschuss(speicher);
    if (!s) return { ok: false, geaendert: false, grund: 'Kein Zurücksetzen zum Wiederherstellen.' };
    const namen = new Set(s.auswahl ?? [...schluesselLesen(speicher, s.bereich), ...s.werte.map(([k]) => k)]);
    vorher = [...namen].map((k) => [k, speicher.getItem(k)]);
  } catch (e) { return { ok: false, geaendert: false, grund: e.message }; }
  try {
    const ziel = new Map(s.werte);
    for (const [k] of vorher) setzen(speicher, k, ziel.get(k) ?? null);
    setzen(speicher, RESET_ABLAGE, null);
    sitzungenVerwerfen(speicher, s.bereich, vorher.map(([k]) => [k, ziel.get(k) ?? null]), s.auswahl ?? null, sitzung);
    return { ok: true, bereich: s.bereich, anzahl: s.werte.filter(([, v]) => v !== null).length };
  } catch (e) {
    const ganz = rueckrollen(speicher, [...vorher, [RESET_ABLAGE, journal]]);
    return { ok: false, geaendert: !ganz, grund: ganz
      ? 'Wiederherstellen fehlgeschlagen; der letzte Stand bleibt erhalten.'
      : 'Speicherfehler beim Wiederherstellen. Der Rückweg muss erneut angewendet werden.' };
  }
}

/** Speicherfehler und ausdrücklich lokale Fensterwahlen überlagern den gespeicherten Stand. */
export function erstelleEinstellungsSitzung(speicher, melde = () => {}) {
  const ungesichert = new Map(), gelesen = new Map();
  let sitzung;
  const zugriff = () => {
    const s = typeof speicher === 'function' ? speicher() : speicher;
    if (s && typeof s === 'object') {
      let alle = speicherSitzungen.get(s);
      if (!alle) { alle = new Set(); speicherSitzungen.set(s, alle); }
      alle.add(sitzung);
    }
    return s;
  };
  function getItem(name) {
    if (ungesichert.has(name)) return ungesichert.get(name);
    try {
      const wert = zugriff().getItem(name);
      gelesen.set(name, wert);
      return wert;
    } catch { return gelesen.get(name) ?? null; }
  }
  function aendere(name, wert) {
    let ergebnis;
    try {
      setzen(zugriff(), name, wert);
      ungesichert.delete(name); gelesen.set(name, wert);
      ergebnis = { ok: true, name };
    } catch (e) {
      ungesichert.set(name, wert); gelesen.set(name, wert);
      ergebnis = { ok: false, name, grund: 'Nur in dieser Sitzung: Einstellung konnte nicht gespeichert werden. ' + e.message };
    }
    melde(ergebnis);
    return ergebnis;
  }
  sitzung = { getItem,
    // Kein Speicherzugriff und keine Fehlermeldung: Ein gezielter UI-Auftrag soll nur
    // dieses Fenster stellen. Reset/Rueckweg lesen den effektiven Stand weiterhin
    // ueber dieselbe Sitzung.
    setzeNurSitzung(name, wert) {
      const lokal = wert === null ? null : String(wert);
      ungesichert.set(name, lokal); gelesen.set(name, lokal);
    },
    setItem(name, wert) { return aendere(name, String(wert)); },
    removeItem(name) { return aendere(name, null); },
    nurSitzung(name) { return ungesichert.has(name); },
    schluessel() { return [...ungesichert.keys()]; },
    verwerfen(bereich, bestaetigteWerte = [], auswahl = null) {
      // Ein erfolgreicher Reset/Rückweg ersetzt auch den Lesefallback. Sonst würde ein
      // später gesperrter Getter den gerade verworfenen Stand erneut anzeigen.
      for (const name of new Set([...ungesichert.keys(), ...gelesen.keys()])) {
        if (passt(name, bereich) && (!auswahl || auswahl.includes(name))) { ungesichert.delete(name); gelesen.delete(name); }
      }
      for (const [name, wert] of bestaetigteWerte) if (passt(name, bereich)) gelesen.set(name, wert);
    },
  };
  return sitzung;
}
