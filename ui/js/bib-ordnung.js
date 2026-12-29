/**
 * Die Ordnung der Bibliothek — im Fenster, nicht in der Engine.
 *
 * ## Warum das hier steht und nicht in Rust
 *
 * Die Engine hält eine Sortierung für alle Verbindungen zugleich
 * (`state.setze_bib_sortierung`, `ws.rs:2451`), und jedes `libList` setzt
 * sie neu — auch eines ohne Sortierfeld, denn serde setzt dann die Vorgabe
 * `Name` ein. Zwei Fenster können damit nicht beide recht haben.
 */

/**
 * Die vier Spalten, die einen Kopf bekommen.
 *
 * Vier und nicht sieben. Die Engine kann auch nach Interpret und
 * Bewertung ordnen; beides zeigt die Säule des Schnitts gar nicht an, und
 * ein Kopf über einer Spalte, die es nicht gibt, ist ein Versprechen ohne
 * Deckung.
 */
export const ORDNUNGEN = [
  { schluessel: 'titel', wort: 'Titel' },
  { schluessel: 'bpm', wort: 'BPM' },
  { schluessel: 'tonart', wort: 'Tonart' },
  { schluessel: 'dauer', wort: 'Dauer' },
];

/**
 * Alle Schlüssel, nach denen geordnet werden kann.
 *
 * Mehr als die vier Köpfe der Säule, weil das Hauptfenster dasselbe
 * Modul benutzt und dort auch `name` (seine Vorgabe) und `bewertung` (die
 * Sternspalte) vorkommen. Ein Fenster, das für zwei seiner fünf Spalten
 * auf die Engine zurückfiele, hätte genau die zweite Wahrheit wieder, die
 * dieses Modul beseitigt.
 */
export const SORTIERBAR = ['name', 'titel', 'interpret', 'album', 'bpm', 'tonart', 'dauer', 'bewertung', 'tags', 'analyse', 'datei'];

/**
 * Für die übrigen Spalten fragt das Fenster mit `name` und ordnet selbst — die
 * Antwort trägt alle Treffer (bis 20 000), es geht also nichts verloren, was die
 * Engine vor dem Abschneiden hätte ordnen müssen. Ein unbekannter Wert hiesse für
 * serde `badRequest`, und die Liste käme gar nicht.
 */
export const ENGINE_ORDNUNGEN = Object.freeze(['name', 'titel', 'interpret', 'bpm', 'tonart', 'dauer', 'bewertung']);

/** Die Ordnung, die an die Engine geht. */
export function engineOrdnung(nach) {
  return ENGINE_ORDNUNGEN.includes(nach) ? nach : 'name';
}

/**
 * Wie weit ein Track gemessen ist — für die Spalte „Analyse“.
 *
 * Aus den Feldern, die jeder Eintrag schon trägt (`bpm`, `camelot`, `ankerS`,
 * `intervallS`, `vonHand`), keine neue Frage an die Engine. Der Rang ordnet
 * aufsteigend „was noch fehlt“ nach vorn: Wer nach Analyse sortiert, will die
 * offenen sehen.
 */
export function analyseStand(eintrag) {
  const e = eintrag && typeof eintrag === 'object' ? eintrag : {};
  if (e.vonHand === true) return { stand: 'hand', wort: 'von Hand', rang: 4 };
  const bpm = Number(e.bpm);
  const hatTempo = Number.isFinite(bpm) && bpm > 0;
  const hatTonart = typeof e.camelot === 'string' && e.camelot.trim() !== '';
  const anker = e.ankerS === null || e.ankerS === undefined ? NaN : Number(e.ankerS);
  const abstand = e.intervallS === null || e.intervallS === undefined ? NaN : Number(e.intervallS);
  if (hatTempo && Number.isFinite(anker) && Number.isFinite(abstand) && abstand > 0) {
    return { stand: 'raster', wort: 'Raster', rang: 3 };
  }
  if (hatTempo) return { stand: 'tempo', wort: 'Tempo', rang: 2 };
  if (hatTonart) return { stand: 'tonart', wort: 'Tonart', rang: 1 };
  return { stand: 'offen', wort: 'offen', rang: 0 };
}

/** Fehlt Tempo oder Tonart? Genau die nimmt `libAnalyse` mit `pfade: null`. */
export function brauchtAnalyse(eintrag) {
  const e = eintrag && typeof eintrag === 'object' ? eintrag : {};
  const bpm = Number(e.bpm);
  const hatTempo = Number.isFinite(bpm) && bpm > 0;
  const hatTonart = typeof e.camelot === 'string' && e.camelot.trim() !== '';
  return !hatTempo || !hatTonart;
}

/** Der Ordner eines Pfades (ohne Dateinamen), wie er dasteht. */
export function ordnerVon(pfad) {
  const s = String(pfad ?? '');
  const i = Math.max(s.lastIndexOf('/'), s.lastIndexOf('\\'));
  return i >= 0 ? s.slice(0, i === 0 ? 1 : i) : '';
}

/** Genau dieser Ordner, auch mit Leerzeichen; Anfuehrungszeichen sind in Windows-Pfaden ungueltig. */
export function ordnerAbfrage(pfad) {
  return `ordner:"${String(pfad ?? '')}"`;
}

/** Chips duerfen Leerzeichen in einem zitierten Ordnerpfad nicht zusammenziehen. */
export function suchwoerter(text) {
  return String(text ?? '').match(/(?:ordner|folder):"[^"]*"|[^\s]+/gi) ?? [];
}

/**
 * Woher ein Track kommt: der Name seines Ordners und das Format der Datei — für
 * die Spalte „Datei“. „aufnahmen · WAV“ sagt, dass es ein Mitschnitt ist, „beats ·
 * WAV“, dass der Sequenzer ihn gerechnet hat.
 */
export function dateiAngabe(pfad) {
  const teile = String(pfad ?? '').split(/[\\/]/).filter(Boolean);
  const datei = teile.pop() ?? '';
  const ordner = teile.pop() ?? '';
  const punkt = datei.lastIndexOf('.');
  const format = punkt > 0 ? datei.slice(punkt + 1).toUpperCase() : '';
  return { ordner, format, datei };
}

/**
 * Was die Seitenleiste über die ganze Sammlung wissen will: die Ordner mit ihrer
 * Zahl, die gerechneten Beats (`<daten>/beats`, `muster.rs::beat_ordner`), wie
 * viele Tracks noch Tempo oder Tonart brauchen und wie viele unbewertet sind,
 * dazu, ob irgendein Track einen Interpret oder ein Album trägt (sonst bliebe die
 * Spalte in jeder Zeile leer).
 *
 * Nur aus einer Antwort ohne Suche und ohne Playlist zu rechnen — sonst wären
 * es die Zahlen einer Teilmenge.
 */
export function sammlungsBild(eintraege) {
  const liste = Array.isArray(eintraege) ? eintraege : [];
  const ordner = new Map();
  const beats = [];
  let ohneAnalyse = 0;
  let unbewertet = 0;
  let mitInterpret = false;
  let mitAlbum = false;
  const pfade = new Set();
  for (const e of liste) {
    if (!e || typeof e.pfad !== 'string') continue;
    pfade.add(e.pfad);
    const o = ordnerVon(e.pfad);
    ordner.set(o, (ordner.get(o) ?? 0) + 1);
    if (dateiAngabe(e.pfad).ordner.toLowerCase() === 'beats') {
      beats.push({ pfad: e.pfad, name: e.titel || e.name || dateiAngabe(e.pfad).datei, dauerS: e.dauerS });
    }
    if (brauchtAnalyse(e)) ohneAnalyse += 1;
    if (!(Number(e.bewertung) > 0)) unbewertet += 1;
    if (typeof e.interpret === 'string' && e.interpret.trim()) mitInterpret = true;
    if (typeof e.album === 'string' && e.album.trim()) mitAlbum = true;
  }
  // Der Name ist der letzte Teil des Pfades. Heissen zwei Ordner gleich, steht der vorletzte davor.
  const roh = [...ordner.entries()].map(([pfad, anzahl]) => {
    const teile = pfad.split(/[\\/]/).filter(Boolean);
    return { pfad, anzahl, teile };
  });
  const zaehle = new Map();
  for (const o of roh) {
    const n = (o.teile[o.teile.length - 1] ?? o.pfad).toLowerCase();
    zaehle.set(n, (zaehle.get(n) ?? 0) + 1);
  }
  const ordnerListe = roh.map((o) => {
    const letzter = o.teile[o.teile.length - 1] ?? o.pfad;
    const doppelt = (zaehle.get(letzter.toLowerCase()) ?? 0) > 1 && o.teile.length > 1;
    return { pfad: o.pfad, anzahl: o.anzahl, name: doppelt ? `${o.teile[o.teile.length - 2]}/${letzter}` : letzter };
  }).sort((a, b) => a.name.localeCompare(b.name, 'de', { numeric: true, sensitivity: 'base' }));
  beats.sort((a, b) => String(a.name).localeCompare(String(b.name), 'de', { numeric: true, sensitivity: 'base' }));
  return { ordner: ordnerListe, beats, ohneAnalyse, unbewertet, mitInterpret, mitAlbum, pfade, anzahl: pfade.size };
}

/** Kennt diese Ordnung jemand? Alles andere fällt auf `titel` zurück. */
export function istOrdnung(nach) {
  return SORTIERBAR.includes(nach);
}

/**
 * Ein halber Schritt für die Dur-Seite hält die beiden Tonarten desselben
 * Zeigers beieinander — 8A und 8B sind Parallelen, sie gehören
 * nebeneinander und nicht in zwei Blöcke.
 *
 * @returns {number|null} `null`, wenn es keine Camelot-Angabe ist.
 */
export function camelotZahl(wert) {
  if (typeof wert !== 'string') return null;
  const t = /^\s*(\d{1,2})\s*([ABab])\s*$/.exec(wert);
  if (!t) return null;
  const zahl = Number(t[1]);
  if (!Number.isFinite(zahl) || zahl < 1 || zahl > 12) return null;
  return zahl + (t[2].toUpperCase() === 'B' ? 0.5 : 0);
}

/**
 * Der Wert, nach dem geordnet wird — oder `null`, wenn er fehlt.
 *
 * `null` und nicht `0`. Ein Track ohne Tempo hat kein Tempo; ihn mit
 * einer Null zwischen die langsamen zu stellen wäre eine erfundene Auskunft.
 */
export function ordnungswert(eintrag, nach) {
  if (!eintrag || typeof eintrag !== 'object') return null;
  if (nach === 'bpm') {
    const z = Number(eintrag.bpm);
    return Number.isFinite(z) && z > 0 ? z : null;
  }
  if (nach === 'dauer') {
    const z = Number(eintrag.dauerS);
    return Number.isFinite(z) && z > 0 ? z : null;
  }
  if (nach === 'tonart') return camelotZahl(eintrag.camelot);
  if (nach === 'bewertung') {
    // 0 heisst unbewertet und ist kein kleiner Wert — dieselbe Regel
    // wie in `bibliothek.rs:1096`. Sonst füllten alle unbewerteten Titel
    // den Anfang, und „meine besten" wäre nicht zu finden.
    const z = Number(eintrag.bewertung);
    return Number.isFinite(z) && z > 0 ? z : null;
  }
  if (nach === 'name') {
    const n = eintrag.name || eintrag.pfad || '';
    return typeof n === 'string' && n.trim() ? n.trim() : null;
  }
  // Die Spalten. Ein leerer Interpret ist unbekannt, nicht „A“.
  if (nach === 'interpret' || nach === 'album') {
    const t = eintrag[nach];
    return typeof t === 'string' && t.trim() ? t.trim() : null;
  }
  if (nach === 'tags') {
    return Array.isArray(eintrag.tags) && eintrag.tags.length > 0 ? eintrag.tags.join(', ') : null;
  }
  // 0 ist hier ein Wert („offen“) und gehört nach vorn — wer nach Analyse
  // ordnet, sucht, was noch fehlt.
  if (nach === 'analyse') return analyseStand(eintrag).rang;
  if (nach === 'datei') {
    const d = dateiAngabe(eintrag.pfad);
    return d.ordner || d.format ? `${d.ordner} ${d.format}` : null;
  }
  // Titel: der Text, den die Zeile auch zeigt. Wer nach dem sortiert, was
  // dasteht, findet die Zeile wieder.
  const text = eintrag.titel || eintrag.name || eintrag.pfad || '';
  return typeof text === 'string' && text.trim() ? text.trim() : null;
}

/**
 * Ordnet eine Bibliotheksliste. Gibt eine neue Liste zurück.
 *
 * @param {Array<object>} eintraege
 * @param {string} nach `titel` · `bpm` · `tonart` · `dauer`
 * @param {boolean} absteigend
 */
export function sortiereBibliothek(eintraege, nach, absteigend = false) {
  const liste = Array.isArray(eintraege) ? eintraege.slice() : [];
  const schluessel = istOrdnung(nach) ? nach : 'titel';
  const richtung = absteigend ? -1 : 1;
  // `map` vor `sort`: Der Wert wird einmal je Eintrag gelesen, nicht
  // n·log(n)-mal. Bei 179 Einträgen ist das egal und bei 20.000 nicht.
  const mitWert = liste.map((e, i) => ({
    e,
    i,
    w: ordnungswert(e, schluessel),
    n: String((e && (e.name || e.pfad)) || '').toLowerCase(),
  }));
  mitWert.sort((a, b) => {
    // Fehlt einer, geht er nach hinten — unabhängig von der Richtung.
    if (a.w === null && b.w === null) {
      return a.n.localeCompare(b.n, 'de', { numeric: true, sensitivity: 'base' });
    }
    if (a.w === null) return 1;
    if (b.w === null) return -1;
    let d;
    if (typeof a.w === 'string' || typeof b.w === 'string') {
      // `localeCompare` mit `numeric`: „Track 2" vor „Track 10", und
      // Umlaute stehen bei ihren Grundbuchstaben statt hinter dem Z.
      d = String(a.w).localeCompare(String(b.w), 'de', {
        numeric: true, sensitivity: 'base',
      });
    } else {
      d = a.w - b.w;
    }
    // Gleichstand entscheidet der Dateiname, aufsteigend — und nicht die
    // Eingangsfolge. Genau so macht es die Engine (`bibliothek.rs:1106`: „Gleichstand
    // nach dem Namen — sonst wechselte die Reihenfolge zweier 128-bpm-Tracks bei jeder
    // Abfrage, und die Liste flackerte").
    if (d === 0) return a.n.localeCompare(b.n, 'de', { numeric: true, sensitivity: 'base' });
    return d * richtung;
  });
  return mitWert.map((x) => x.e);
}

/**
 * Sekunden als „3:12".
 *
 * Aus der Antwort, nicht aus einer zweiten Rechnung. `dauerS` kommt als
 * Zahl; wer sie im Fenster noch einmal aus Samples und Rate herleitete,
 * hätte zwei Wahrheiten über dieselbe Dauer.
 */
export function dauerText(dauerS) {
  const z = Number(dauerS);
  if (!Number.isFinite(z) || z < 0) return '';
  const ganz = Math.round(z);
  const min = Math.floor(ganz / 60);
  const sek = ganz % 60;
  return `${min}:${String(sek).padStart(2, '0')}`;
}

/**
 * BPM mit einer Nachkommastelle, deutsches Komma. Leer, wenn keines da ist.
 *
 * `Math.round(z * 10) / 10` und nicht `toFixed(1)`.
 */
export function bpmText(bpm) {
  const z = Number(bpm);
  if (!Number.isFinite(z) || z <= 0) return '';
  return (Math.round(z * 10) / 10).toFixed(1).replace('.', ',');
}
