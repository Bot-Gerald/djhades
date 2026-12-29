/**
 * Der Zustand eines offenen Schnittprojekts — an einer Stelle.
 *
 * Eine späte Antwort darf keine neuere Absicht überschreiben: Öffnen B, dann C,
 * Antworten in der Reihenfolge C-dann-B — am Ende steht C.
 */

/**
 * Was `erwartet` trägt, solange kein Stand der Engine bekannt ist — derselbe
 * Wert wie „die Datei darf es noch nicht geben".
 *
 * „Ich kenne keinen Stand" und „es darf dort nichts liegen" sind dieselbe
 * Forderung an die Engine: nichts überschreiben, was diese Seite nie gesehen hat.
 */
export const REVISION_UNBEKANNT = 'neu';

/** Ein frischer Zustand: kein Projekt offen, nichts geändert. */
export function neuerZustand() {
  return {
    /** Wie das offene Projekt heisst — `null`, solange keines offen ist. */
    name: null,
    /** Die Revision, auf der diese Fläche sitzt — `null`, wenn unbekannt. */
    revision: null,
    /** Steigt bei jeder Änderung an der Fläche. */
    aenderungsNr: 0,
    /** Bis hierher liegt die Arbeit bei der Engine. */
    gesichertNr: 0,
    /** Laufende Nummer der aktuellen Absicht (Öffnen, Neu, Sichern als). */
    absicht: 0,
    /** Wie die laufende Absicht heisst — nur zur Anzeige. */
    absichtName: null,
    /** `aenderungsNr` beim Start der Absicht, wenn sie Arbeit schützen soll. */
    absichtNr: null,
    konflikt: null,
    /**
     * Solange sie steht, ruht die Autosicherung (wie beim Konflikt): Die erste Sicherung ersetzte sonst die Fassung der Engine,
     * ehe jemand entschieden hat. `{ lokal: { zeit, clips, takte }, engine: { zeit, clips, takte } }`.
     */
    wiederherstellung: null,
    /**
     * Die höchste Vorgangsnummer einer Tat der Engine, die diese Fläche verbucht hat:
     * Jede ältere Tat ist damit überholt.
     */
    tatUebernommen: 0,
  };
}

export function ungesichert(z) {
  return z.name !== null && z.aenderungsNr !== z.gesichertNr;
}

/**
 * Meldet eine Änderung an der Fläche.
 *
 * Zählt immer, auch ohne offenes Projekt. Sonst bliebe eine Bearbeitung, die
 * vor dem ersten Öffnen geschieht, für die Schutzprüfung unsichtbar.
 */
export function geaendert(z) {
  z.aenderungsNr += 1;
  return z.aenderungsNr;
}

/**
 * Beginnt eine Absicht (Öffnen, Neu, Sichern als, Start) und gibt ihre
 * Nummer zurück. Jede neue Absicht macht alle älteren ungültig.
 *
 * `schuetzeAenderung` merkt sich die Änderungsnummer: Wird bis zur Antwort etwas
 * an der Fläche geändert, wird die Antwort verworfen statt die Arbeit zu
 * überschreiben.
 */
export function beginneAbsicht(z, name, schuetzeAenderung = false) {
  z.absicht += 1;
  z.absichtName = name;
  z.absichtNr = schuetzeAenderung ? z.aenderungsNr : null;
  return z.absicht;
}

/** Ob diese Absicht noch die aktuelle ist. */
export function absichtGilt(z, id) {
  return z.absicht === id;
}

/**
 * Übernimmt ein geladenes Projekt — oder sagt, warum nicht.
 *
 * @returns {'ok'|'veraltet'|'geaendert'} `veraltet`: eine neuere Absicht hat
 *   sie überholt (Öffnen B, dann C). `geaendert`: die Fläche wurde
 *   inzwischen bearbeitet und die Absicht sollte sie schützen.
 */
export function uebernimm(z, id, name, revision) {
  if (!absichtGilt(z, id)) return 'veraltet';
  if (z.absichtNr !== null && z.aenderungsNr !== z.absichtNr) return 'geaendert';
  z.name = name;
  // Nie `null`. Eine fehlende Revision ist keine Erlaubnis, sondern eine
  // Forderung: Wer nicht weiss, worauf er sitzt, darf nichts überschreiben.
  z.revision = revision ?? REVISION_UNBEKANNT;
  z.gesichertNr = z.aenderungsNr;
  z.konflikt = null;
  z.wiederherstellung = null;
  return 'ok';
}

/**
 * Setzt Identität und Sicherungsstand ohne Ladevorgang — „Neues Projekt"
 * und „Sichern als…", wo der Inhalt schon dasteht und nur der Name neu ist.
 *
 * `gesichertNr` wird nicht mitgesetzt: Die Fläche liegt noch nicht bei
 * der Engine, sie ist also ungesichert. Das ist der Unterschied zu
 * `uebernimm`.
 */
export function nenne(z, id, name) {
  if (!absichtGilt(z, id)) return false;
  z.name = name;
  // Unter einem neuen Namen ist noch nichts bekannt.
  z.revision = REVISION_UNBEKANNT;
  z.gesichertNr = z.aenderungsNr - 1;
  z.konflikt = null;
  z.wiederherstellung = null;
  return true;
}

/** Vergisst das offene Projekt (Löschen des offenen Projekts). */
export function vergiss(z) {
  z.name = null;
  z.revision = null;
  z.gesichertNr = z.aenderungsNr;
  z.konflikt = null;
  z.wiederherstellung = null;
  beginneAbsicht(z, null);
}

/**
 * Was eine Sicherung mitnimmt: Identität, Stand und erwartete Revision.
 * `null`, wenn nichts offen ist.
 *
 * Die Änderungsnummer wird hier festgehalten, nicht bei der Antwort.
 */
export function beginneSicherung(z) {
  if (z.name === null) return null;
  // `?? REVISION_UNBEKANNT` ist der Riegel: Von hier geht nie ein Auftrag
  // ohne Erwartung hinaus, auch nicht aus einem Zustand, den ein Fehlerpfad
  // halb gefüllt hat.
  return { name: z.name, nr: z.aenderungsNr, erwartet: z.revision ?? REVISION_UNBEKANNT };
}

/**
 * Verbucht eine erfolgreiche Sicherung.
 *
 * @returns {boolean} ob sie noch zum aktuellen Projekt gehörte. `false`
 *   heisst: Sie kam zu spät, das Projekt hat gewechselt — dann darf sie
 *   nichts anfassen, sonst trägt sie die Revision von A in den Zustand von B.
 */
export function sicherungFertig(z, auftrag, revision) {
  if (!auftrag || z.name !== auftrag.name) return false;
  z.revision = revision ?? REVISION_UNBEKANNT;
  // `max`, nicht Zuweisung. Zwei Sicherungen können sich überholen; die
  // ältere darf den Stand der jüngeren nicht zurückdrehen.
  if (auftrag.nr > z.gesichertNr) z.gesichertNr = auftrag.nr;
  z.konflikt = null;
  z.wiederherstellung = null;
  return true;
}

/**
 * Verbucht einen Konflikt: Die Engine hat einen neueren Stand als den, auf
 * dem diese Fläche sitzt. Die eigene Arbeit bleibt ungesichert stehen.
 */
export function sicherungKonflikt(z, auftrag, fremd) {
  if (!auftrag || z.name !== auftrag.name) return false;
  z.konflikt = fremd ?? { revision: null };
  return true;
}

/** Räumt einen gemeldeten Konflikt weg, ohne sonst etwas zu ändern. */
export function konfliktWeg(z) {
  z.konflikt = null;
}

// ── Taten der Engine am offenen Projekt
//
// Abschnitt, Freeze und Automation ändern die Datei bei der Engine, nicht die
// Fläche im Fenster.

/**
 * Beginnt eine Tat der Engine und gibt ihren Ausweis zurück — oder `null`.
 *
 * `null` heisst: Ohne Projekt, bei einem anderen Projekt und vor allem bei
 * ungesicherter Arbeit wird nicht begonnen. Die Frage ist `ungesichert()`,
 * eine reine Abfrage: Sie ändert weder die Nummer noch sonst etwas.
 *
 * @returns {{absicht: number, nr: number, name: string, vorgang: number}|null}
 */
export function beginneEngineTat(z, name) {
  if (z.name === null || z.name !== name) return null;
  if (ungesichert(z)) return null;
  letzterVorgang += 1;
  return { absicht: z.absicht, nr: z.aenderungsNr, name, vorgang: letzterVorgang };
}

/**
 * Die zuletzt vergebene Vorgangsnummer. Prozessweit und nur steigend, nie zurückgesetzt:
 * Zwei Zustände (ein zweites Fenster-Objekt in einer Probe) vergeben so nie dieselbe Nummer.
 */
let letzterVorgang = 0;

/** Ob die Tat von der Absicht und der Arbeit her noch gilt — ohne die Frage nach ihrem Alter. */
function engineTatPasst(z, tat) {
  return !!tat
    && z.name === tat.name
    && z.absicht === tat.absicht
    && z.aenderungsNr === tat.nr;
}

/**
 * Ob die Tat ihre Antwort noch auf die Fläche legen darf: dasselbe Projekt, keine neuere
 * Absicht, keine neue Arbeit und keine neuere Tat seit ihrem Beginn, die schon
 * verbucht ist.
 *
 * Vor dem Ersetzen der Fläche zu fragen, nicht danach.
 *
 * `>=` und nicht `>`: Eine Tat darf ihren eigenen Stand mehrmals verbuchen (Übernahme,
 * danach Quittung); überholt wird nur, wer älter ist als die zuletzt verbuchte.
 */
export function engineTatGilt(z, tat) {
  return engineTatPasst(z, tat) && tat.vorgang >= z.tatUebernommen;
}

/**
 * Die Oberfläche sagt beides verschieden.
 */
export function engineTatUeberholt(z, tat) {
  return engineTatPasst(z, tat) && tat.vorgang < z.tatUebernommen;
}

/** Merkt, dass diese Tat verbucht ist — und damit jede ältere überholt. */
function verbucheTat(z, tat) {
  if (tat.vorgang > z.tatUebernommen) z.tatUebernommen = tat.vorgang;
}

/**
 * Verbucht den Stand, den eine Tat der Engine hinterlassen hat und den die Fläche
 * jetzt trägt: die Revision derselben Antwort, gesichert, kein Konflikt.
 *
 * @returns {boolean} `false`, wenn die Tat nicht (mehr) gilt — dann ist nichts
 * verbucht
 */
export function uebernimmEngineStand(z, tat, revision) {
  if (!engineTatGilt(z, tat)) return false;
  // Nie `null` (siehe `uebernimm`): Eine fehlende Revision ist keine
  // Erlaubnis, sondern eine Forderung.
  z.revision = revision ?? REVISION_UNBEKANNT;
  z.gesichertNr = z.aenderungsNr;
  z.konflikt = null;
  z.wiederherstellung = null;
  verbucheTat(z, tat);
  return true;
}

// Einfrieren rendert Sekunden lang. Die Autosicherung setzt die Änderungsnummer nie
// zurück, sie holt nur `gesichertNr` ein; die Nummer beim Klick ist darum der Beleg, den
// kein Durchlauf verwischt.

/**
 * Auf welchem Stand die Fläche sitzt — eine reine Frage.
 */
export function flaechenStand(z) {
  return { name: z.name, revision: z.revision, nr: z.aenderungsNr };
}

/**
 * Jede Abweichung verwirft den Auftrag — und jeder Grund hat seinen Satz, damit die Oberfläche sagt, was
 * geschehen ist. Verworfen und nicht neu gerendert: Der Stem, den man bekommt, gehört zu dem Stand, den
 * man gemeint hat.
 *
 * Die Fläche darf hinter der Datei liegen — das ist der Normalfall, kein Grund.
 *
 * @param {{name: string, revision: string|null, nr: number, spurId: string, dateiRevision: string}|null} start
 * `dateiRevision` ist die Revision der Datei beim Klick — nicht die der Fläche
 * @param {{name: string|null, revision: string|null, nr: number}} jetzt  `flaechenStand`
 * @param {{revision: string|null, spurId: string|null}} datei  was die Datei jetzt zeigt:
 * ihre Revision und die Kennung der Spur an dem Index, den der Auftrag meinte
 * @returns {{ok: true}|{ok: false, grund: string, satz: string}}
 */
export function frostBasisGilt(start, jetzt, datei) {
  const nein = (grund, satz) => ({ ok: false, grund, satz: `Einfrieren abgebrochen: ${satz}` });
  // Ohne die Revision der Datei beim Klick gibt es nichts, wogegen die Ankunft zu halten wäre:
  // Ein Auftrag, der sie nicht kennt, gilt nicht (nicht „gleich, weil beide leer sind“).
  if (!start || typeof start !== 'object' || typeof start.dateiRevision !== 'string') {
    return nein('ungebunden', 'Der Auftrag kennt seinen Stand nicht — noch einmal einfrieren');
  }
  if (!jetzt || jetzt.name !== start.name) {
    return nein('projekt', 'Es ist ein anderes Projekt offen');
  }
  if (jetzt.nr !== start.nr) {
    return nein('bearbeitet', 'Die Fläche wurde bearbeitet, während der Stem rendert — er gehört zum '
      + 'Stand von vorher. Noch einmal einfrieren');
  }
  if (jetzt.revision !== start.revision) {
    return nein('stand', 'Die Datei hat sich während des Renderns geändert (zum Beispiel durch einen '
      + 'Automationspunkt) — der Stem passt nicht mehr dazu. Noch einmal einfrieren');
  }
  if (!datei || datei.revision !== start.dateiRevision) {
    // Kurz gehalten: Die Standzeile zeigt den Satz in einer Zeile, und bei 1366 px sind es 1334.
    return nein('datei', 'Bei der Engine liegt ein anderer Stand als beim Klick (ein anderes Fenster, '
      + 'Piano-Roll oder Rückgängig) — der Stem passt nicht dazu. Noch einmal einfrieren');
  }
  if (!start.spurId || datei.spurId !== start.spurId) {
    return nein('spur', 'Die Spur steht im Projekt nicht mehr an derselben Stelle — der Stem gehört '
      + 'nicht dorthin');
  }
  // Kennung und Revision sagen, welche Spur es ist und dass die Datei sich nicht bewegt hat.
  if (Array.isArray(start.spurInhalt)) {
    if (!Array.isArray(datei.spurInhalt) || !spurInhaltGleich(start.spurInhalt, datei.spurInhalt)) {
      return nein('spurinhalt', 'Die Spur in der Datei sieht anders aus als beim Klick (ein anderes Fenster '
        + 'hat sie verändert oder umsortiert) — der Stem passt nicht dazu. Noch einmal einfrieren');
    }
  }
  return { ok: true };
}

/**
 * Der Schlüssel eines Pfades — der volle Pfad, nicht sein Dateiname. Zwei Pfade meinen dieselbe Quelle, wenn sie
 * nach denselben Regeln gleich werden, nach denen die Engine ihre Quellen führt (`source()` in `migration.rs`:
 * Schrägstriche vereinheitlicht) und die Platte sie liest: ohne das Präfix `\\?\` und, weil NTFS Groß- und
 * Kleinschreibung nicht unterscheidet, ohne sie. `C:/bass/take.wav` und `D:/lead/take.wav` sind damit zwei Quellen,
 * und `d:/MUSIK/Bass.WAV` und `D:\musik\bass.wav` eine.
 */
export function pfadSchluessel(pfad) {
  let p = String(pfad ?? '').replace(/\\/g, '/');
  if (p.startsWith('//?/')) p = p.slice(4);
  return p.toLowerCase();
}

/** Felder, deren Zahlen Takte sind: Für sie gilt die Toleranz des Aufrufers (Ticks gegen sechs Stellen). */
const TAKT_FELDER = new Set(['startTakt', 'laengeTakte']);

/** Zwei Werte eines Clipeintrags gleich? Zahlen mit Toleranz, alles andere genau. */
function feldGleich(feld, p, q, toleranz) {
  if (typeof p === 'number' && typeof q === 'number') {
    return Math.abs(p - q) <= (TAKT_FELDER.has(feld) ? toleranz : 1e-6);
  }
  if (p !== null && q !== null && typeof p === 'object' && typeof q === 'object') {
    return JSON.stringify(p) === JSON.stringify(q);
  }
  return p === q;
}

/** Ein Eintrag in der Form, in der er verglichen wird: voller Pfad als Schlüssel, Takte als Zahlen. */
function inhaltEintrag(c) {
  return { ...c, pfad: pfadSchluessel(c?.pfad), startTakt: Number(c?.startTakt) || 0, laengeTakte: Number(c?.laengeTakte) || 0 };
}

/** Das erste Feld, in dem zwei gleich einsortierte Einträge verschieden sind — `null`, wenn sie gleich sind. */
function ersterUnterschied(p, q, toleranz) {
  for (const feld of new Set([...Object.keys(p), ...Object.keys(q)])) {
    if (!feldGleich(feld, p[feld], q[feld], toleranz)) return feld;
  }
  return null;
}

/** Die Einträge in einer Reihenfolge, die von der der Liste nicht abhängt. */
function inhaltGeordnet(liste) {
  return (Array.isArray(liste) ? liste : []).map(inhaltEintrag)
    .sort((x, y) => (x.pfad < y.pfad ? -1 : x.pfad > y.pfad ? 1 : 0) || x.startTakt - y.startTakt
      || x.laengeTakte - y.laengeTakte || (Number(x.quelleStartS) || 0) - (Number(y.quelleStartS) || 0));
}

/**
 * Ob zwei Spurinhalte dieselben Clips nennen: dieselben Quellen (voller Pfad, `pfadSchluessel`) an gleichen
 * Stellen mit gleichen Längen (in Takten, mit der Toleranz des Aufrufers — die Fläche hält sechs Stellen, das Dokument
 * ganze Ticks) — und jedes weitere Feld, das beide Seiten tragen, genau: der Quelloffset, der Pegel und alles, was
 * `spurSchnappschuss` liefert. Ein Feld, das nur eine Seite trägt, ist ein Unterschied. Die Reihenfolge der Liste
 * zählt nicht.
 *
 * @param {Array<{pfad: string, startTakt: number, laengeTakte: number}>} a
 * @param {Array<{pfad: string, startTakt: number, laengeTakte: number}>} b
 * @param {number} [toleranz]
 */
export function spurInhaltGleich(a, b, toleranz = 1e-3) {
  const x = inhaltGeordnet(a);
  const y = inhaltGeordnet(b);
  if (x.length !== y.length) return false;
  return x.every((c, i) => ersterUnterschied(c, y[i], toleranz) === null);
}

const UNTERSCHIED_WORT = {
  pfad: 'Quelldatei', quelleStartS: 'Quellstelle', startTakt: 'Lage', laengeTakte: 'Länge', db: 'Pegel',
  polaritaet: 'Polarität', versatzMs: 'Zeitlage', tonhoeheHalbtoene: 'Tonhöhe', tonhoeheModus: 'Tonhöhe',
  einblendTakte: 'Blende', ausblendTakte: 'Blende', einblendKurve: 'Blende', ausblendKurve: 'Blende',
  warp: 'Tempoangleich', dehnung: 'Tempoangleich', warpMarker: 'Warpmarker', warpKontext: 'Warpkontext',
};

/**
 * Worin sich zwei Schnappschüsse (`spurSchnappschuss`) unterscheiden — als ein Wort für den Satz —, oder `null`,
 * wenn die Spur in beiden dasselbe klingen lässt: dieselben Clips mit denselben Quellen, Stellen und Einstellungen,
 * dieselbe Verarbeitung der Spur, dasselbe Tempo.
 *
 * @returns {string|null}
 */
export function schnappschussUnterschied(a, b) {
  if (!a || !b || typeof a !== 'object' || typeof b !== 'object') return 'Inhalt';
  if (a.tempo !== b.tempo) return 'Tempo';
  const uhr = (s) => {
    const karte = Array.isArray(s.tempoKarte) ? s.tempoKarte : [{at:{tick:0,subTick:0},bpm:s.tempo}];
    return JSON.stringify(karte.filter((p,i) => i === 0 || p.bpm !== karte[i-1].bpm)
      .map(p => ({tick:p.at?.tick,subTick:p.at?.subTick === undefined ? 0 : p.at.subTick,bpm:p.bpm})));
  };
  if (uhr(a) !== uhr(b)) return 'Tempokarte';
  if (JSON.stringify(a.spur ?? null) !== JSON.stringify(b.spur ?? null)) return 'Verarbeitung der Spur';
  const x = inhaltGeordnet(a.clips);
  const y = inhaltGeordnet(b.clips);
  if (x.length !== y.length) return 'Zahl der Clips';
  for (let i = 0; i < x.length; i += 1) {
    const feld = ersterUnterschied(x[i], y[i], 1e-6);
    if (feld !== null) return UNTERSCHIED_WORT[feld] ?? 'Inhalt';
  }
  return null;
}

/**
 * Zieht die Revision nach einer Tat nach, die die Datei geändert hat und die
 * Fläche unberührt lässt (Automationspunkte, Modus, Rückgängig der
 * Engine).
 *
 * Das ist die Quittung für den eigenen Auftrag, nie ein Leihen der
 * Revision eines fremden Schreibers:
 * Sie gilt nur, wenn die Tat auf genau dem Stand aufgesetzt hat, den die
 * Fläche kennt (`basis === z.revision`). Hat dazwischen jemand anders
 * geschrieben, passt die Basis nicht, und der Konflikt beim nächsten
 * Sichern bleibt, wie er ist — er ist dann die richtige Antwort.
 *
 * @param {string|null} basis die Revision, auf der die Tat gelesen hat
 * @param {string|null} revision die Revision, die ihre Antwort nennt
 * @returns {boolean} ob die Revision nachgezogen wurde
 */
export function quittiereEngineTat(z, tat, basis, revision) {
  if (!engineTatGilt(z, tat)) return false;
  if (z.revision !== basis) return false;
  z.revision = revision ?? REVISION_UNBEKANNT;
  // Auch eine Quittung überholt die älteren Taten.
  verbucheTat(z, tat);
  return true;
}

// ── Der Schreibweg einer Ansicht
//
// Drei Schreiber teilen sich eine Datei und eine Seite: die Autosicherung der Projektkarte
// (Altformat), die Piano-Roll und die Automationsbahn (beide kanonisch). Jeder hat sein
// eigenes „gesichert“, und jeder liest die Revision selbst.

/**
 * Eine Engine, die auf demselben Rechner läuft, antwortet in Millisekunden; wer nach einer
 * halben Minute nichts gesagt hat, hält die Reihe auf, und dahinter käme nie wieder etwas
 * durch.
 */
export const REIHE_FRIST_MS = 30000;

/**
 * - `frist`: Der Auftrag hat sich innerhalb der Frist nicht zurückgemeldet. Er ist widerrufen.
 * - `abgleich`: Ein früherer Auftrag ist abgelaufen, und der Stand bei der Engine ließ sich nicht
 *   klären — dieser Auftrag hat deshalb nichts geschrieben.
 */
export class AuftragsFehler extends Error {
  constructor(art, satz) {
    super(satz);
    this.name = 'AuftragsFehler';
    this.art = art;
  }
}

/**
 * Der Ausweis eines Auftrags in der Reihe — er kann widerrufen werden.
 *
 * - `signal` bricht jede Anfrage des Auftrags ab, die noch unterwegs ist;
 * - `gilt()`/`pruefe()` sagt jeder Fortsetzung, ob sie noch etwas tun darf — vor jeder neuen
 *   Anfrage und vor jeder Übernahme eines Ergebnisses;
 *
 * @returns {{signal: AbortSignal, erwartet: string|null, gilt: () => boolean, pruefe: () => void,
 * widerrufe: () => void}}
 */
export function neuerAuftrag() {
  const kontrolle = new AbortController();
  const a = {
    signal: kontrolle.signal,
    /** Die Revision, auf die dieser Auftrag zu schreiben begonnen hat — `null`, solange er nicht schreibt. */
    erwartet: null,
    widerrufen: false,
    gilt: () => !a.widerrufen,
    pruefe: () => {
      if (a.widerrufen) throw new AuftragsFehler('widerrufen', 'Der Schreibauftrag ist widerrufen');
    },
    widerrufe: () => {
      if (a.widerrufen) return;
      a.widerrufen = true;
      kontrolle.abort();
    },
  };
  return a;
}

/**
 * Läuft `aufgabe(auftrag)` und gibt ihr Ergebnis zurück — spätestens nach `fristMs` mit einem Fehler
 * der Art `frist`, und dann ist der Auftrag widerrufen. Der Zeitgeber wird in jedem Fall
 * abgeräumt: Ein offener hielte einen Node-Prozess am Leben.
 */
function mitFrist(aufgabe, fristMs, auftrag) {
  return new Promise((ok, fehl) => {
    let fertig = false;
    const wache = setTimeout(() => {
      if (fertig) return;
      fertig = true;
      auftrag.widerrufe();
      fehl(new AuftragsFehler('frist',
        'Der Schreibauftrag kam nicht zurück — er ist widerrufen, der Stand bei der Engine wird geklärt'));
    }, fristMs);
    Promise.resolve().then(() => aufgabe(auftrag)).then(
      (wert) => { clearTimeout(wache); if (!fertig) { fertig = true; ok(wert); } },
      (grund) => { clearTimeout(wache); if (!fertig) { fertig = true; fehl(grund); } },
    );
  });
}

/**
 * Eine Reihe: Aufträge laufen nacheinander, in der Reihenfolge ihres Eintreffens. Ein
 * Auftrag, der scheitert, hält den nächsten nicht auf — er bekommt seinen Fehler, die Reihe
 * läuft weiter.
 *
 * Jeder Auftrag liest seine Revision, wenn er an der Reihe ist, nicht beim Einreihen: Der
 * Vorgänger hat die Datei vielleicht gerade bewegt.
 *
 * @param {number} fristMs
 * @param {((info: {erwartet: string|null}) => Promise<boolean>)|null} abgleichen klärt, was ein
 * abgelaufener Auftrag hinterlassen hat; `true`, wenn der Stand geklärt ist
 */
export function neueReihe(fristMs = REIHE_FRIST_MS, abgleichen = null) {
  let ende = Promise.resolve();
  let offen = 0;
  let frist = fristMs;
  /** Was ein abgelaufener Auftrag hinterlassen haben kann — `null`, wenn alles geklärt ist. */
  let ungeklaert = null;

  async function klaere() {
    if (ungeklaert === null) return;
    if (typeof abgleichen !== 'function') {
      ungeklaert = null;
      return;
    }
    let geklaert = false;
    try {
      // Der Abgleich hat dieselbe Frist wie ein Auftrag: Ein Abgleich, der nie antwortet, hielte sonst
      // die ganze Reihe fest.
      geklaert = await mitFrist(() => abgleichen({ erwartet: ungeklaert.erwartet }), frist, neuerAuftrag()) === true;
    } catch {
      geklaert = false;
    }
    if (!geklaert) {
      throw new AuftragsFehler('abgleich',
        'Ein früherer Schreibauftrag ist abgelaufen, und der Stand bei der Engine ließ sich nicht klären — '
        + 'es wurde nichts geschrieben');
    }
    ungeklaert = null;
  }

  return {
    lauf(aufgabe) {
      offen += 1;
      const meine = ende.then(async () => {
        await klaere();
        // Ein Schreiben beginnt nicht vor dem `hello`. Gewartet wird nur, solange eine
        // Verbindung im Aufbau ist (`erwarteSitzung`) und höchstens `SITZUNG_WARTE_MS`; danach wird
        // sitzungslos geschrieben.
        await sitzungAbwarten();
        const auftrag = neuerAuftrag();
        try {
          return await mitFrist(aufgabe, frist, auftrag);
        } catch (grund) {
          if (grund instanceof AuftragsFehler && grund.art === 'frist') ungeklaert = { erwartet: auftrag.erwartet };
          throw grund;
        }
      });
      ende = meine.then(() => { offen -= 1; }, () => { offen -= 1; });
      return meine;
    },
    offen: () => offen,
    /** Ob ein abgelaufener Auftrag noch nicht abgeglichen ist. */
    ungeklaert: () => ungeklaert !== null,
    /** Stellt die Frist um (für Proben, die nicht eine halbe Minute warten wollen). */
    setzeFrist(ms) { frist = ms; },
  };
}

const reihen = new Map();

/** Der Abgleich, den jede neue Reihe bekommt — gesetzt von der Hülle, die weiss, wie die Seite sich abgleicht. */
let reihenAbgleich = null;

/** Die Frist, die jede neue Reihe bekommt. */
let reihenFrist = REIHE_FRIST_MS;

/**
 * Meldet an, wie eine Reihe nach einer abgelaufenen Frist den Stand klärt. Die Hülle der Seite
 * (`schnitt-projekte.js`) ruft es einmal; `abgleich(name, info)` gibt `true` zurück, wenn der Stand
 * geklärt ist.
 */
export function setzeReihenAbgleich(abgleich) {
  reihenAbgleich = typeof abgleich === 'function' ? abgleich : null;
}

/** Stellt die Frist aller Reihen um — auch der schon angelegten. Nur für Proben. */
export function setzeReihenFrist(ms) {
  reihenFrist = Number.isFinite(ms) && ms > 0 ? ms : REIHE_FRIST_MS;
  for (const r of reihen.values()) r.setzeFrist(reihenFrist);
}

/**
 * Die Reihe dieses Projekts in dieser Seite: Wer an dasselbe Projekt schreibt — Fläche,
 * Rolle, Bahn, Rückgängig —, stellt sich hier an. Ein anderes Projekt hat seine eigene Reihe
 * und wartet auf nichts.
 */
export function reiheFuer(name) {
  const schluessel = String(name ?? '');
  if (!reihen.has(schluessel)) {
    reihen.set(schluessel, neueReihe(reihenFrist, (info) => (reihenAbgleich ? reihenAbgleich(schluessel, info) : true)));
  }
  return reihen.get(schluessel);
}

/**
 * Ob die Rolle beim Holen aus dem Projekt ihre Noten ersetzen darf.
 *
 * Von Hand ja — von selbst nie über ungesicherte Noten.
 */
export function holenErlaubt(z, vonHand) {
  return vonHand === true || !ungesichert(z);
}

/**
 * Darf ein Schritt der Historie der Engine jetzt gefahren werden? Eine Entscheidung für alle
 * Wege (Rolle, Bahn, Karte): Wer zurücknimmt, ersetzt danach die Rolle und die Fläche durch den
 * Stand der Engine — also darf nichts Ungesichertes dastehen, das dabei verschwände.
 *
 * Die Reihenfolge der Gründe ist die der Nähe: das Projekt, die eigenen Noten, der Konflikt, die
 * Fläche.
 *
 * @param {{offen: boolean, entwurf: boolean, flaeche: boolean, konflikt: boolean, wort?: string}} lage
 * @returns {{ok: true}|{ok: false, grund: string, satz: string}}
 */
export function verlaufErlaubt(lage) {
  const wort = lage?.wort === 'Wiederholen' ? 'Wiederholen' : 'Rückgängig';
  const nein = (grund, satz) => ({ ok: false, grund, satz });
  if (!lage || !lage.offen) {
    return nein('kein-projekt', 'Kein Projekt offen — erst in der Projektkarte eines anlegen oder öffnen.');
  }
  if (lage.entwurf) {
    return nein('entwurf', `${wort} wartet: Die Rolle hat ungesicherte Noten. „In das Projekt sichern“ legt `
      + 'sie ab — erst dann lässt sich der letzte gesicherte Schritt bewegen, ohne sie zu verlieren.');
  }
  if (lage.konflikt) {
    return nein('konflikt', `${wort} wartet: Bei der Engine liegt ein anderer Stand — erst in der `
      + 'Projektkarte entscheiden.');
  }
  if (lage.flaeche) {
    return nein('flaeche', `${wort} wartet: Die Fläche hat ungesicherte Änderungen. Die Autosicherung `
      + 'legt sie gleich ab, dann noch einmal.');
  }
  return { ok: true };
}

/**
 * Was die Engine auf `PUT …&format=bearbeitung` geantwortet hat — als Urteil mit einem Satz,
 * den die Oberfläche zeigen kann, ohne Text zu deuten (`code` steht im Rumpf).
 *
 * `fremd` heißt: Jemand hat ein Objekt dieses Schrittes verändert, und die
 * Engine hat nichts geschrieben.
 *
 * @param {number} status
 * @param {string} text der Rumpf der Antwort
 */
export function deuteVerlaufAntwort(status, text) {
  let d = null;
  try { d = JSON.parse(text); } catch { d = null; }
  if (status >= 200 && status < 300) return { ok: true, daten: d };
  const satz = d && typeof d.message === 'string' ? d.message : '';
  if (status === 409 && d && d.code === 'objectChanged') {
    return { ok: false, grund: 'fremd', satz: satz || 'Jemand hat Objekte dieses Schrittes verändert.' };
  }
  if (status === 409) {
    return { ok: false, grund: 'stand', satz: 'Bei der Engine liegt ein anderer Stand — erst holen.' };
  }
  if (status === 422 && d && d.code === 'historyEmpty') {
    return { ok: false, grund: 'leer', satz: satz || 'Es ist nichts zum Zurücknehmen da.' };
  }
  const roh = typeof text === 'string' && text.length > 0 && text.length < 200 ? text : `HTTP ${status}`;
  return { ok: false, grund: 'abgelehnt', satz: satz || roh };
}

/** Die Wörter für die Art eines Schrittes — so, wie die Engine sie nennt (`art`). */
const ART_WORT = {
  noten: 'Noten',
  automation: 'Automation',
  schnitt: 'Schnitt',
  projekt: 'Projekt',
  gemischt: 'Mehreres',
};

/**
 * Bringt die Antwort der Engine über ihre Historie in eine feste Form — jedes Feld, auch wenn die
 * Antwort es nicht mitbrachte (eine ältere Engine kennt `verlauf` nicht, dann ist `schritte` `null`).
 *
 * @returns {{rueckgaengig: number, wiederholen: number, marke: string, markeVor: string,
 *   bearbeitung: string, grund: string,
 *   schritte: null|Array<{nr: number, marke: string, art: string, zustand: string}>}}
 */
export function verlaufAus(daten) {
  const d = daten && typeof daten === 'object' ? daten : {};
  const zahl = (x) => (Number.isFinite(x) && x >= 0 ? x : 0);
  return {
    rueckgaengig: zahl(d.rueckgaengig),
    wiederholen: zahl(d.wiederholen),
    marke: typeof d.marke === 'string' ? d.marke : '',
    markeVor: typeof d.markeVor === 'string' ? d.markeVor : '',
    bearbeitung: typeof d.bearbeitung === 'string' ? d.bearbeitung : '',
    grund: typeof d.bearbeitungGrund === 'string' ? d.bearbeitungGrund : '',
    schritte: Array.isArray(d.verlauf)
      ? d.verlauf.map((s, i) => ({
        nr: Number.isFinite(s?.nr) ? s.nr : i + 1,
        marke: typeof s?.marke === 'string' ? s.marke : '',
        art: typeof s?.art === 'string' ? s.art : '',
        zustand: s?.zustand === 'zurueckgenommen' ? 'zurueckgenommen' : 'gilt',
      }))
      : null,
  };
}

/**
 * Angekündigt wird nur, was etwas kostet: ein Stand, den der Verlauf nicht ausdrücken kann (`unbekannt`) oder
 * der allein nicht in sein Budget passt (`zuGross`). Ein Projekt im Altformat oder ein leerer Verlauf hat
 * nichts zu verlieren; ein Satz darüber wäre Rauschen. Die Antwort `gemerkt`/`nichts` sagt nichts.
 *
 * @param {object|null} daten die Antwort des Trockenlaufs
 * @returns {{wort: string, verloren: number, satz: string}|null}
 */
export function deuteVorab(daten) {
  if (!daten || typeof daten !== 'object' || daten.trocken !== true) return null;
  const wort = daten.bearbeitung;
  if (wort !== 'unbekannt' && wort !== 'zuGross') return null;
  const verloren = Number.isFinite(daten.verloren) ? Math.max(0, Math.trunc(daten.verloren)) : 0;
  if (verloren === 0) return null;
  const schritte = `${verloren} Schritt${verloren === 1 ? '' : 'e'}`;
  const gehen = verloren === 1 ? 'geht' : 'gehen';
  const grund = typeof daten.bearbeitungGrund === 'string' ? daten.bearbeitungGrund.trim() : '';
  const satz = wort === 'zuGross'
    ? `Dieser Stand ist für den Verlauf zu groß: Er lässt sich nicht zurücknehmen, und ${schritte} ${gehen} verloren.`
    : `Dieser Stand lässt sich nicht zurücknehmen — ${schritte} ${gehen} verloren${grund ? `: ${grund}` : ''}`;
  return { wort, verloren, satz };
}

/** Eine Zeile des sichtbaren Verlaufs. */
export function verlaufText(schritt) {
  const art = ART_WORT[schritt?.art] ?? 'Schritt';
  return `${schritt?.nr ?? '?'} · ${art} · ${schritt?.marke ?? ''}`;
}

// ── Ein anderes Fenster hat geschrieben
//
// Der Speicher ist zwischen Fenstern desselben Profils geteilt: Ohne Prüfung ersetzte ein
// `storage`-Ereignis die Fläche dieses Fensters, sobald der Inhalt aus demselben Projekt stammt.

/**
 * Darf der Inhalt, den ein anderes Fenster in den gemeinsamen Speicher gelegt hat, die Fläche
 * dieses Fensters ersetzen? Nie über eigene Arbeit — gleich wie sie heißt:
 *
 * - `projekt`: Der Inhalt stammt aus einem anderen Projekt.
 *
 * @param {{fremdesProjekt: boolean, geste?: boolean, ungesichert: boolean, entwurf: boolean,
 * projektOffen?: boolean, standGesichert?: boolean}} lage
 * @returns {{ok: true}|{ok: false, grund: 'projekt'|'geste'|'ungesichert'|'entwurf'|'fremdUngesichert', satz: string}}
 */
export function speicherUebernahme(lage) {
  const nein = (grund, satz) => ({ ok: false, grund, satz });
  if (!lage || lage.fremdesProjekt) return nein('projekt', '');
  if (lage.geste) {
    return nein('geste', 'Ein anderes Fenster hat dasselbe Projekt geändert, während hier ein Zug läuft — '
      + 'der Zug wird zu Ende geführt und gilt; der fremde Stand wird nicht übernommen.');
  }
  if (lage.ungesichert) {
    return nein('ungesichert', 'Ein anderes Fenster hat dasselbe Projekt geändert — deine ungesicherten '
      + 'Änderungen bleiben stehen und werden nicht überschrieben. Wer zuerst sichert, gilt; beim anderen '
      + 'fragt die Projektkarte.');
  }
  if (lage.entwurf) {
    return nein('entwurf', 'Ein anderes Fenster hat dasselbe Projekt geändert — deine laufende Änderung '
      + 'bleibt stehen und wird nicht überschrieben.');
  }
  // Zuletzt, damit eigene Arbeit ihren eigenen Satz behält: Sie bleibt in jedem Fall stehen.
  if (lage.projektOffen && lage.standGesichert !== true) {
    return nein('fremdUngesichert', 'In einem anderen Fenster wurde dieses Projekt geändert und ist dort noch nicht '
      + 'gesichert — hier steht weiter der gesicherte Stand. Der andere erscheint, sobald er bei der Engine liegt.');
  }
  return { ok: true };
}

/** Felder eines Clips, die nur beschreiben, woraus er besteht — die Engine trägt sie beim Sichern nach. */
const CLIP_BESCHREIBUNG = new Set(['id', 'abtastrate', 'kanaele', 'frames', 'dauerS']);
/** Wo ein Clip liegt: Spur, Anfang, Länge, Ausschnitt der Datei und die Datei selbst. */
const CLIP_LAGE = ['spur', 'startTakt', 'laengeTakte', 'quelleStartS', 'pfad'];

function clipRest(c) {
  const rest = {};
  for (const k of Object.keys(c ?? {}).sort()) if (!CLIP_BESCHREIBUNG.has(k) && !CLIP_LAGE.includes(k)) rest[k] = c[k];
  return JSON.stringify(rest);
}

/**
 * Was zwei Fassungen derselben Fläche unterscheidet — für die Wahl der Wiederherstellung.
 *
 * Die Wahl nennt je Fassung Zeitpunkt und Zahlen (Clips, Takte).
 *
 * Verglichen wird je Kennung: anders gelegt (`verschoben`: Spur, Anfang, Länge, Ausschnitt, Datei), sonst anders
 * (`anders`: Pegel, Blenden, Name …), nur auf einer Seite (`nurHier`, `nurEngine`).
 *
 * @param {{clips?: Array<object>}} lokal die gelesene eigene Fassung
 * @param {{clips?: Array<object>}} engine die gelesene Fassung der Engine
 * @param {(c: object) => string} [name] wie ein Clip heisst
 * @returns {{verschoben: string[], anders: string[], nurHier: string[], nurEngine: string[]}|null}
 */
export function fassungsUnterschied(lokal, engine, name = (c) => String(c?.name || c?.id || '')) {
  const hier = new Map((lokal?.clips ?? []).map((c) => [c?.id, c]));
  const dort = new Map((engine?.clips ?? []).map((c) => [c?.id, c]));
  const u = { verschoben: [], anders: [], nurHier: [], nurEngine: [] };
  let gemeinsam = 0;
  for (const [id, c] of hier) {
    const d = id === undefined ? undefined : dort.get(id);
    if (!d) { u.nurHier.push(name(c)); continue; }
    gemeinsam += 1;
    if (CLIP_LAGE.some((k) => JSON.stringify(c[k]) !== JSON.stringify(d[k]))) u.verschoben.push(name(c));
    else if (clipRest(c) !== clipRest(d)) u.anders.push(name(c));
  }
  for (const [id, d] of dort) if (id === undefined || !hier.has(id)) u.nurEngine.push(name(d));
  if (gemeinsam === 0 && hier.size > 0 && dort.size > 0) return null;
  return u;
}

/**
 * Der Satz zu [`fassungsUnterschied`] — höchstens vier Namen je Gruppe. Ohne Unterschied an den Clips sagt er, dass
 * es die Einstellungen der Fläche sind; ohne Zuordnung (`null`) ist er leer.
 */
export function unterschiedSatz(u) {
  if (!u) return '';
  const liste = (namen) => {
    const n = namen.map((x) => `„${x}“`);
    return n.length <= 4 ? n.join(', ') : `${n.slice(0, 4).join(', ')} und ${n.length - 4} weitere`;
  };
  const teile = [];
  if (u.verschoben.length) teile.push(`${liste(u.verschoben)} an anderer Stelle`);
  if (u.anders.length) teile.push(`${liste(u.anders)} sonst geändert`);
  if (u.nurHier.length) teile.push(`nur in deiner Arbeit: ${liste(u.nurHier)}`);
  if (u.nurEngine.length) teile.push(`nur bei der Engine: ${liste(u.nurEngine)}`);
  return teile.length
    ? `Unterschied: ${teile.join('; ')}.`
    : 'Die Clips liegen gleich; verschieden sind Einstellungen der Fläche (Tempo, Spuren, Master).';
}

const verlaufHoerer = new Set();

/**
 * Wer wissen will, wie tief der Verlauf der Engine gerade ist — Rolle, Bahn und Karte hängen sich
 * hier ein. Jedes Schreiben, dessen Antwort die Zahlen mitbringt, ruft `meldeVerlauf`; so hinkt
 * kein Knopf dem Stand hinterher, den ein anderer Schreiber der Seite gerade erzeugt hat.
 *
 * @returns {() => void} meldet wieder ab
 */
export function beobachteVerlauf(hoerer) {
  verlaufHoerer.add(hoerer);
  return () => verlaufHoerer.delete(hoerer);
}

/**
 * Gibt die Zahlen einer Antwort an alle weiter — mit dem Projekt, zu dem sie gehören: Die
 * Antwort eines Schreibens kann eintreffen, wenn schon ein anderes Projekt offen ist, und ihre
 * Tiefe wäre dort falsch. Wer zuhört, vergleicht `name` mit dem, was er zeigt. Ein Hörer, der wirft,
 * nimmt den nächsten nicht mit.
 *
 * @param {object} daten
 * @param {string|null} [name]
 * @param {{name: string|null, sitzung: number|null, nr: number, art: string, teil: string}|null} [frage]
 * @returns {object|null} der Stand, oder `null`, wenn die Antwort verworfen wurde
 */
export function meldeVerlauf(daten, name = null, frage = null) {
  // Mit einer Frage: nur, was noch ihr gehört. Ohne sie gilt die Antwort immer — alle Schreiber und
  // Leser der Seite reichen ihre Frage mit (`beginneVerlaufFrage`).
  if (frage !== null && frage !== undefined) {
    if (!verlaufAntwortGilt(frage)) return null;
    const schluessel = frageSchluessel(frage);
    if (frage.nr > (verlaufGemeldet.get(schluessel) ?? 0)) verlaufGemeldet.set(schluessel, frage.nr);
  }
  const stand = verlaufAus(daten);
  for (const hoerer of verlaufHoerer) {
    try { hoerer(stand, name); } catch { /* ein Hörer darf die anderen nicht mitnehmen */ }
  }
  return stand;
}

// ── Die Sitzung dieses Fensters
//
// Ohne sie teilten sich zwei Schnittseiten desselben Projekts einen Stapel.

/** Die größte Kennung, die die Engine annimmt (`Option<u32>`). */
const SITZUNG_MAX = 4294967295;

let fensterSitzung = null;
const sitzungsHoerer = new Set();

/**
 * Setzt die Sitzung dieses Fensters — gerufen, wenn das `hello` der Verbindung kommt.
 *
 * Eine Kennung, die keine ganze Zahl im Bereich der Engine ist (eine ältere Engine ohne das Feld), heißt „keine
 * Sitzung".
 *
 * @param {unknown} id
 * @param {boolean} [uebernommen] `hello.verlaufUebernommen`: Der Stapel von vorher liegt unter der neuen Sitzung
 * @returns {{geaendert: boolean, erneuert: boolean}} `erneuert`: Das Fenster HATTE schon eine Sitzung
 * und hat jetzt eine andere — die Verbindung ist abgerissen und wiedergekommen.
 */
export function setzeSitzung(id, uebernommen = false) {
  const neu = Number.isInteger(id) && id >= 0 && id <= SITZUNG_MAX ? id : null;
  const alt = fensterSitzung;
  if (neu === alt) return { geaendert: false, erneuert: false };
  fensterSitzung = neu;
  const erneuert = alt !== null && neu !== null;
  for (const hoerer of [...sitzungsHoerer]) {
    try { hoerer({ neu, alt, erneuert, uebernommen }); } catch { /* ein Hörer darf die anderen nicht mitnehmen */ }
  }
  return { geaendert: true, erneuert };
}

export function sitzung() {
  return fensterSitzung;
}

/**
 * Das Stück Adresse, das die Sitzung nennt: `&sitzung=7` — oder nichts. Nur dort anhängen, wo sie
 * etwas bedeutet: an jedem `PUT /projekt` (jedes Schreiben ist ein Schritt dieses Fensters) und an
 * `GET …&format=bearbeitung` (er liest den Stapel dieses Fensters). Das Lesen des Dokuments ist
 * sitzungsunabhängig.
 */
export function sitzungsTeil() {
  return fensterSitzung === null ? '' : `&sitzung=${fensterSitzung}`;
}

/**
 * Wer wissen will, dass dieses Fenster eine neue Sitzung bekommen hat. `{neu, alt, erneuert, uebernommen}`.
 *
 * @returns {() => void} meldet wieder ab
 */
export function beobachteSitzung(hoerer) {
  sitzungsHoerer.add(hoerer);
  return () => sitzungsHoerer.delete(hoerer);
}

// ── Wem eine Antwort über den Verlauf gehört
//
// Sitzung 5 fragt, die Verbindung reißt, Sitzung 6 kommt und meldet „nichts zurückzunehmen“ — danach trifft die späte
// Antwort von 5 ein: „7 Schritte“. Ungeprüft böte das Fenster einen Schritt an, den es unter seiner Sitzung nicht
// gibt.

let verlaufFrageNr = 0;

const verlaufGemeldet = new Map();

function frageSchluessel(frage) {
  return `${frage.sitzung === null ? '-' : frage.sitzung}|${frage.name ?? ''}`;
}

/**
 * Hält beim Absenden fest, wem die Antwort gehört. `teil` ist das Stück Adresse, das dieselbe Sitzung nennt —
 * Karte und Adresse stammen aus einem Augenblick und können nicht auseinanderlaufen.
 *
 * @param {string|null} name das Projekt, an das die Frage geht
 * @param {'lesen'|'schreiben'} [art] ein Lesen des Stapels oder ein Schreiben, das ihn bewegt
 * @returns {{name: string|null, sitzung: number|null, nr: number, art: 'lesen'|'schreiben', teil: string}}
 */
export function beginneVerlaufFrage(name, art = 'lesen') {
  verlaufFrageNr += 1;
  return {
    name: name ?? null,
    sitzung: fensterSitzung,
    nr: verlaufFrageNr,
    art: art === 'schreiben' ? 'schreiben' : 'lesen',
    teil: sitzungsTeil(),
  };
}

/**
 * Ob die Antwort auf diese Frage noch jemandem gehört — eine reine Frage, sie ändert nichts.
 *
 * @param {{name: string|null, sitzung: number|null, nr: number, art: string}|null|undefined} frage
 * @returns {boolean} `true` auch ohne Frage (ein Aufrufer, der keine reicht, gilt immer)
 */
export function verlaufAntwortGilt(frage) {
  if (!frage || typeof frage !== 'object') return true;
  if (frage.sitzung !== fensterSitzung) return false;
  if (frage.art === 'lesen' && frage.nr < (verlaufGemeldet.get(frageSchluessel(frage)) ?? 0)) return false;
  return true;
}

// ── Ein Schreiben vor dem `hello`
//
// Vor dem ersten `hello` hat das Fenster keine Sitzung.

/** Wie lange ein schreibender Auftrag höchstens auf das `hello` wartet. */
export const SITZUNG_WARTE_MS = 1500;

let sitzungErwartet = false;
let sitzungWarteMs = SITZUNG_WARTE_MS;

/** Die Seite baut eine Verbindung auf, deren `hello` die Sitzung bringt — schreibende Aufträge warten darauf. */
export function erwarteSitzung(an = true) {
  sitzungErwartet = an === true;
}

/** Stellt die Wartezeit um — nur für Proben, die nicht anderthalb Sekunden warten wollen. */
export function setzeSitzungWarte(ms) {
  sitzungWarteMs = Number.isFinite(ms) && ms >= 0 ? ms : SITZUNG_WARTE_MS;
}

/**
 * Wartet auf die Sitzung dieses Fensters — wenn eine erwartet wird, höchstens `SITZUNG_WARTE_MS`.
 *
 * @returns {Promise<boolean>} ob das Fenster eine Sitzung hat (`false`: erwartet wird keine, oder sie ist nicht
 *   gekommen — dann schreibt der Aufrufer sitzungslos)
 */
export function sitzungAbwarten() {
  if (fensterSitzung !== null) return Promise.resolve(true);
  if (!sitzungErwartet) return Promise.resolve(false);
  return new Promise((fertig) => {
    let abmelden = () => {};
    const wache = setTimeout(() => {
      abmelden();
      // Einmal gewartet, nicht bei jedem Schreiben von neuem.
      sitzungErwartet = false;
      fertig(false);
    }, sitzungWarteMs);
    abmelden = beobachteSitzung(({ neu }) => {
      if (neu === null) return;
      clearTimeout(wache);
      abmelden();
      fertig(true);
    });
  });
}
