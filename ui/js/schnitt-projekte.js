import { projektRevisionen,editRevisionZahl } from './projekt-klangstand.js';
import { browserFensterSpeicher } from './schnitt-fensterspeicher.js';
const projektFensterSpeicher = browserFensterSpeicher();
import { ruesteSchnittEinstieg } from './uebung-einstieg.js';
import { ruesteProjektPaket } from './projekt-paket-ui.js';
import { erstelleUebung, uebungsStandGleich } from './uebung-kopie.js';
import { fxStandVorNeuladenGilt, fxStandNachNeuladenGilt } from './schnitt-fx-revision.js';
/**
 * Die Schnittprojekte — Ablage bei der Engine statt im Browserprofil.
 *
 * Was hier steht: Laden, Sichern, Liste, Löschen über vier HTTP-Routen,
 * die Autosicherung, die Wiederherstellung ungesicherter Arbeit und die
 * Karte, in der man das alles sieht.
 *
 * Was hier nicht steht: das Modell der Fläche.
 */

import { token } from './websocket.js';
import {
  neuerZustand, ungesichert as istUngesichert, geaendert, beginneAbsicht,
  absichtGilt, uebernimm, nenne, vergiss, beginneSicherung, sicherungFertig,
  sicherungKonflikt, konfliktWeg, REVISION_UNBEKANNT,
  beginneEngineTat, engineTatGilt, engineTatUeberholt, uebernimmEngineStand, quittiereEngineTat,
  flaechenStand,
  reiheFuer, verlaufErlaubt, deuteVerlaufAntwort, verlaufAus, verlaufText,
  beobachteVerlauf, meldeVerlauf, setzeReihenAbgleich,
  sitzungsTeil, beobachteSitzung, deuteVorab, beginneVerlaufFrage,
  unterschiedSatz,
} from './projekt-zustand.js';

/**
 * Nur für Proben; die Seite benutzt es nicht.
 */
export const fuerPruefung = {
  reiheAbgleich: (name, info) => reiheAbgleich(name, info),
  /** Die echte Frage nach dem Stapel: Sie hält beim Absenden fest, wem ihre Antwort gehört. */
  holeVerlaufStand: (name, signal) => holeVerlaufStand(name, signal),
  /** Die echte Sicherung (`legeAb`): ihre Antwort bringt die Tiefe des Stapels mit. */
  legeAb: (name, inhalt, erwartet, signal) => legeAb(name, inhalt, erwartet, signal),
  holeProjekt: (name,format) => holeProjekt(name,format),
  meldeReihenAbgleichAn: () => meldeReihenAbgleichAn(),
  setzeHaken: (h) => { haken = h; },
  /** Öffnet ein Projekt im Zustand der Seite, gesichert, auf dieser Revision. */
  oeffne: (name, revision) => {
    uebernimm(z, beginneAbsicht(z, name), name, revision);
  },
  /** Meldet eine Änderung an der Fläche (ungesicherte Arbeit), ohne Autosicherung. */
  aendere: () => { geaendert(z); },
  zustand: () => z,
  merkeZeit: (an, teilen) => merkeZeit(an, teilen),
  speicher: () => projektFensterSpeicher,
  wiederherstellen: r => stelleFensterarbeitHer(r),
};

/** Wo der Name des offenen Projekts steht — nur der Name, nie der Inhalt. */
const NAME_SCHLUESSEL = 'hades-schnitt-projekt';

/**
 * Nur gesetzt, solange etwas aussteht. Ist die Zahl da und grösser als
 * die Änderungszeit der Datei bei der Engine, gewinnt beim nächsten Laden
 * der `localStorage` — genau der Fall „Strom weg beim Schneiden".
 *
 * Der Wert trägt den Projektnamen mit.
 */
const ZEIT_SCHLUESSEL = 'hades-schnitt-projekt-zeit';

/**
 * Zu welchem Projekt der Inhalt im `localStorage` gehört.
 *
 * Der Schlüssel, der die anderen zusammenhält. `hades-schnitt` ist ein Inhalt
 * ohne Absender; wer ihn über ein `storage`-Ereignis annimmt, weiss nicht, aus
 * welchem Projekt er stammt.
 */
const QUELLE_SCHLUESSEL = 'hades-schnitt-quelle';

/**
 * Der Stand eines Projekts, der bei der Engine liegt — für die anderen Fenster desselben Profils. Wert: `Name|Text`,
 * wie die Rettungsmarke ihren Namen vorn trägt.
 *
 * `hades-schnitt` ist der Arbeitsstand: Jedes Fenster schreibt ihn bei jeder Änderung, auch wenn seine Sicherung danach
 * scheitert.
 */
export const GESICHERT_SCHLUESSEL = 'hades-schnitt-gesichert';

const AUTO_MS = 2000;

const LOESCH_FENSTER_MS = 5000;
/** Und ab wann: Der zweite Schlag eines Doppelklicks ist keine Antwort. */
const LOESCH_RUHE_MS = 400;

/**
 * Wie lange der zweite Klick gilt, der eine Warnung übergeht.
 *
 * Länger als beim Löschen: Hier steht ein ganzer Satz zu lesen, bevor man
 * entscheidet — „B gibt es schon" oder „A liess sich nicht sichern".
 */
const NOCHMAL_FENSTER_MS = 10000;

/** Erlaubt sind dieselben Zeichen wie in `projekte.rs`. */
const NAME_MUSTER = /^[A-Za-z0-9 _-]{1,64}$/;

/** Der Kopf, in dem die Engine die Revision nennt. */
const REVISION_KOPF = 'x-hades-revision';

const el = {};
let haken = null;

/** Der ganze Projektzustand — eine Stelle, nicht fünf Variablen. */
const z = neuerZustand();
const klangRevisionen = projektRevisionen();

let liste = [];

/**
 * Warum die Liste nicht frisch ist — oder `null`, wenn sie es ist.
 *
 * Eine eigene Variable, weil `zeichneListe()` den Hinweis überschreibt.
 */
let listenFehler = null;

let autoZeitgeber = 0;
let loeschKandidat = null;
let loeschSeit = 0;
let loeschZeitgeber = 0;
/** Gezeigt werden drei, mit `geloeschteAlle` der Rest. */
let geloeschte = [];
let geloeschteAlle = false;
let nochmalKandidat = null;
let nochmalZeitgeber = 0;

/** Die gerade laufende Sicherung — `null`, solange keine unterwegs ist. */
let laufendeSicherung = null;

/**
 * Die Revision, die „Sichern als…" beim ersten Versuch als fremden Stand
 * zurückbekommen hat — der zweite Klick schreibt auf sie.
 *
 * Ändert sich der fremde Stand zwischen den beiden Klicks noch einmal, gibt es
 * wieder eine 409.
 */
let alsFremdeRevision = null;
let herkunft = null;

/**
 * Ob gerade diese Datei die Fläche setzt.
 *
 * Ohne das wäre jedes Laden sofort wieder „ungesichert". `setzeText` und
 * `leere` gehen durch `schreibeSpeicher()`, und dort hängt die Autosicherung.
 */
let laedt = false;

/** Ruft `f` auf, ohne dass die Autosicherung anspringt. */
function ohneMarke(f) {
  laedt = true;
  try {
    return f();
  } finally {
    laedt = false;
  }
}

/**
 * Pfade, die die Engine nicht lesen kann.
 *
 * Gefüllt aus den Anfragen, die ohnehin laufen. `holeWelle` und
 * `holeAusschnitt` fragen für jeden Clip nach seiner Welle; eine 404 von dort
 * heisst „die Datei ist nicht lesbar".
 */
const fehlend = new Set();

// ── Der Weg zur Engine ───────────────────────────────────────────────────
//
// Das Sitzungstoken muss mit, wie bei `/wellenform-datei` und
// `/wellen-ausschnitt`: Die Routen nehmen einen Namen entgegen, den der
// Client sich aussucht.

function mitToken(pfad, name, erwartet) {
  const t = `token=${encodeURIComponent(token())}`;
  if (name === undefined) return `${pfad}?${t}`;
  const r = erwartet ? `&erwartet=${encodeURIComponent(erwartet)}` : '';
  return `${pfad}?name=${encodeURIComponent(name)}&${t}${r}`;
}

async function holeListe() {
  const antwort = await fetch(mitToken('/projekte'));
  if (!antwort.ok) throw new Error(`Liste: HTTP ${antwort.status}`);
  const d = await antwort.json();
  return Array.isArray(d.projekte) ? d.projekte : [];
}

async function holeProjekt(name, format = null) {
  const antwort = await fetch(mitToken('/projekt', name) + (format ? '&format=' + encodeURIComponent(format) : ''));
  if (!antwort.ok) throw new Error(`Laden: HTTP ${antwort.status}`);
  const inhalt=await antwort.text(),revision=antwort.headers.get(REVISION_KOPF);
  const editRevision=editRevisionZahl(antwort.headers.get('x-hades-edit-revision'));
  klangRevisionen.merke(name,revision,editRevision);
  return {inhalt,revision,editRevision};
}

/**
 * Ein Konflikt ist kein Fehler der Leitung — er bringt den fremden Stand
 * mit, und den braucht die Oberfläche, um zu sagen, was los ist.
 */
class Konflikt extends Error {
  constructor(fremd) {
    super('ein anderer Stand liegt bei der Engine');
    this.name = 'Konflikt';
    this.fremd = fremd;
  }
}

/**
 * Der Trockenlauf (`PUT …&trocken=1`) rechnet dasselbe wie das Schreiben und schreibt nichts. Gefragt wird
 * nur, wo es etwas zu verlieren gibt (ein Verlauf mit Schritten): Ohne den wäre jede Antwort ein Satz über
 * nichts, und jede Sicherung kostete eine Anfrage mehr. Und die Frage hält das Sichern nie auf: Antwortet
 * die Engine nicht oder anders als erwartet, geht das Schreiben trotzdem hinaus.
 */
async function sagVorab(name, inhalt, signal) {
  if (verlaufStand.rueckgaengig + verlaufStand.wiederholen <= 0) return;
  try {
    // Dieselbe Ablage wie das Schreiben danach — sonst sagte die Ansage etwas über einen anderen Weg.
    const antwort = await fetch(`${mitToken('/projekt', name)}&trocken=1&ablage=kanonisch${sitzungsTeil()}`, {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: inhalt,
      ...(signal ? { signal } : {}),
    });
    if (!antwort.ok) return;
    const urteil = deuteVorab(await antwort.json());
    if (urteil && !signal?.aborted) meldeStand(urteil.satz);
  } catch { /* die Frage darf das Sichern nie aufhalten */ }
}

async function legeAb(name, inhalt, erwartet, signal = undefined, format = null) {
  // Erst die Ansage, dann das Schreiben.
  if (!format) await sagVorab(name, inhalt, signal);
  // Jedes Schreiben ist ein Schritt dieses Fensters: Die Sitzung steht am PUT, damit er auf dem Stapel
  // dieses Fensters landet und nicht auf dem, den sich alle Fenster ohne Sitzung teilen. Und die Antwort
  // gehört dieser Sitzung: Die Frage hält sie beim Absenden fest.
  const frage = beginneVerlaufFrage(name, 'schreiben');
  // Sichern kanonisch: Der Text der Fläche bleibt das Altformat, aber die Datei wird beim ersten Sichern kanonisch abgelegt
  // — damit hält das Dokument die Formate der Quellen, und der Verlauf der Engine beginnt mit diesem Sichern statt mit dem
  // ersten Schreiben von Rolle, Bahn oder Abschnitt. Keine geliehene Revision: geschrieben wird auf die eigene.
  let ablage = format ? '&format=' + encodeURIComponent(format) : '&ablage=kanonisch';
  // Konfliktkopie kanonisch: Die Kopie aus „Beide behalten“ nimmt das Dokument des Originals als Grundlage (Noten,
  // Automation, Quellen) und führt die Fläche hinein — sonst trüge sie nur die Clips. Nur für genau diese eine neue
  // Datei; die Engine liest das Original nur.
  const alsKopie = !format && kopieVorlage && kopieVorlage.kopie === name && erwartet === REVISION_UNBEKANNT;
  if (alsKopie) ablage += '&vorlage=' + encodeURIComponent(kopieVorlage.vorlage);
  const antwort = await fetch(mitToken('/projekt', name, erwartet) + frage.teil + ablage, {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: inhalt,
    // Ein widerrufener Auftrag bricht seine Anfrage ab.
    ...(signal ? { signal } : {}),
  });
  if (antwort.status === 409) {
    let fremd = { revision: null, inhalt: null };
    try { fremd = await antwort.json(); } catch { /* dann eben ohne */ }
    throw new Konflikt(fremd);
  }
  if (!antwort.ok) {
    const text = await antwort.text();
    let daten; try { daten = JSON.parse(text); } catch { /* eine Textabsage ist erlaubt */ }
    const grund = (typeof daten?.message === 'string' && daten.message) || text;
    throw new Error('Sichern: ' + (grund || 'HTTP ' + antwort.status));
  }
  const revision = antwort.headers.get(REVISION_KOPF);
  if (!revision) throw new Error('Sichern: die Engine hat keine Dateirevision bestätigt.');
  // Die Antwort bringt die Tiefe des Verlaufs mit: Jedes Schreiben der Fläche ist ein Schritt
  // der Engine-Historie, und Rolle, Bahn und Karte sollen ihn sehen, ohne nachzufragen. Eine
  // Engine, die sie nicht mitbringt, ändert nichts.
  let daten = null;
  try { daten = JSON.parse(await antwort.text()); } catch { /* kein JSON, kein Verlauf */ }
  if (alsKopie) kopieVorlage.ergebnis = typeof daten?.vorlage === 'string' ? daten.vorlage : null;
  // Ein widerrufener Auftrag meldet nichts mehr an die Seite. Die Revision gehört keiner Sitzung und geht in
  // jedem Fall zurück; die Tiefe nur, wenn die Antwort noch ihrer Sitzung gehört.
  if (daten && !signal?.aborted) meldeVerlauf(daten, name, frage);
  if(!signal?.aborted)klangRevisionen.merke(name,revision,antwort.headers.get('x-hades-edit-revision')??daten?.editRevision);
  return revision;
}

/** Legt ein Projekt in den Papierkorb und nennt die Kennung, unter der es dort liegt. */
async function nimmWeg(name) {
  const antwort = await fetch(mitToken('/projekt', name), { method: 'DELETE' });
  if (!antwort.ok) throw new Error(`Loeschen: HTTP ${antwort.status}`);
  return (await antwort.json().catch(() => null))?.geloescht ?? null;
}

/** Fragt den Papierkorb, einmal je Öffnen der Karte: Nach einem Neuladen wäre der Weg zurück sonst fort, obwohl das Stück
 * noch dreißig Tage liegt. Antwortet die Engine nicht, sagt das schon die Liste darüber. */
async function frischeGeloeschte() {
  const vorher = geloeschte;
  geloeschteAlle = false;
  try {
    const antwort = await fetch(mitToken('/projekte-geloescht'));
    const d = antwort.ok ? await antwort.json() : null;
    // Jede Änderung legt ein neues Feld an.
    if (!Array.isArray(d?.geloescht) || geloeschte !== vorher) return;
    geloeschte = d.geloescht.map((g) => ({ name: g.name, kennung: g.kennung, zeit: g.zeit_ms }));
  } catch { return; }
  zeigeGeloeschte();
}

/** Holt es zurück und nennt den Namen, unter dem es wieder liegt: Ein vergebener wird nie überschrieben. */
async function bringZurueck(kennung) {
  const antwort = await fetch(mitToken('/projekt-zurueckholen', kennung), { method: 'POST' });
  if (antwort.status === 404) throw new Error('es liegt nicht mehr im Papierkorb');
  if (!antwort.ok) throw new Error(`HTTP ${antwort.status}`);
  return (await antwort.json()).name;
}

// ── Der Zustand im Kopf ──────────────────────────────────────────────────

function uhrzeit(msSeitEpoche) {
  const d = msSeitEpoche ? new Date(msSeitEpoche) : new Date();
  const zwei = (n) => String(n).padStart(2, '0');
  return `${zwei(d.getHours())}:${zwei(d.getMinutes())}`;
}

/** Datum und Uhrzeit: Bei mehreren Ständen desselben Tages sagt die Uhrzeit alles, bei einem von letzter Woche nichts. */
function tagUndUhr(ms) {
  return `${new Date(ms).toLocaleDateString('de-DE')} ${uhrzeit(ms)}`;
}

function merkeNamen() {
  try {
    if (z.name) projektFensterSpeicher.setItem(NAME_SCHLUESSEL, z.name);
    else projektFensterSpeicher.removeItem(NAME_SCHLUESSEL);
  } catch { /* privater Modus */ }
}

/**
 * Setzt oder löscht die Rettungsmarke — immer mit dem Projektnamen davor.
 *
 * Gelöscht wird nur die eigene Kopie; der Adapter schützt die geteilte Marke
 * zusätzlich durch ihre Besitzerkennung (auch bei demselben Projektnamen).
 */
function merkeZeit(an, teilen = true) {
  try {
    if (an) {
      // Ohne offenes Projekt gibt es nichts zu retten — und erst recht
      // nichts wegzunehmen, was einem anderen Fenster gehört.
      if (z.name) {
        const zeit = Date.now();
        if (teilen) projektFensterSpeicher.setItem(ZEIT_SCHLUESSEL, `${z.name}|${zeit}`);
        else projektFensterSpeicher.uebernehmen(ZEIT_SCHLUESSEL, `${z.name}|${zeit}`);
        if (!projektFensterSpeicher.retten(z.name, haken?.holeText?.(), zeit)) {
          meldeStand('Die Fensterarbeit konnte nicht dauerhaft gerettet werden. Vor dem Schließen als Projekt sichern.');
        }
      }
      return;
    }
    projektFensterSpeicher.removeItem(ZEIT_SCHLUESSEL);
    projektFensterSpeicher.rettungQuittieren();
  } catch { /* privater Modus */ }
}

/** Die Rettungsmarke dieses Projekts in Millisekunden — `0`, wenn keine da ist. */
function leseZeit(name) {
  try {
    const roh = projektFensterSpeicher.getItem(ZEIT_SCHLUESSEL);
    if (roh === null) return 0;
    const strich = roh.indexOf('|');
    if (strich < 0) return Number(roh) > 0 ? Number(roh) : 0;
    if (roh.slice(0, strich) !== name) return 0;
    const ms = Number(roh.slice(strich + 1));
    return Number.isFinite(ms) && ms > 0 ? ms : 0;
  } catch {
    return 0;
  }
}

/**
 * Schreibt Name und Sicherungsstand in die Kopfleiste.
 *
 * Der Knopf trägt den Namen. Ein zweites Textfeld daneben wäre in einer
 * Leiste, die bei 1600 px schon 1536 px belegt, das Element, das den Statustext
 * auf zwei Buchstaben schrumpfen lässt.
 */
function zeigeKopf(standText) {
  if (el.knopf) {
    el.knopf.hadesName = z.name ? 'text' : false; el.knopf.textContent = z.name || 'Projekte…';
    el.knopf.setAttribute('aria-label', z.name
      ? `Projekt „${z.name}" — Liste, Neu, Umbenennen, Export (Klick)`
      : 'Kein Projekt offen — Liste, Neu, Import (Klick)');
  }
  if (el.stand) {
    let text = standText ?? el.stand.textContent;
    // Eine offene Wahl bleibt im Kopf stehen, solange sie offen ist: Jede Änderung dazwischen setzt „ungesichert“ neu — und der Kopf
    // verschwiege, dass in der Projektkarte noch etwas zu entscheiden ist.
    if (z.wiederherstellung && text === 'ungesichert') text = 'ungesichert · Wahl offen';
    el.stand.textContent = text;
    el.stand.dataset.ungesichert = String(istUngesichert(z));
  }
  zeigeOffenes();
  // Der Stand „gesichert“ oder „ausstehend“ steht auch am Rückgängig-Knopf der Fläche: Wo die Kopfleiste ihn zeigt, sagt es
  // das Band mit.
  haken?.verlaufGeaendert?.();
}

/**
 * Ob in der Piano-Roll Noten stehen, die noch nicht im offenen Projekt liegen. Ohne offenes Projekt `false`: Dann
 * hat der Kopf keinen Stand, an den sich der Zusatz hängen könnte, und die Rolle sagt es selbst.
 */
function notenOffen() {
  return !!z.name && haken?.rolleUngesichert?.() === true;
}

/**
 * Schreibt neben den Sicherungsstand der Fläche, was sonst noch offen ist.
 *
 * Die Bahn schreibt jeden Punkt sofort als gesicherten Schritt; die Rolle dagegen hält ihre Noten, bis jemand „In das
 * Projekt sichern“ drückt.
 */
function zeigeOffenes() {
  const offen = notenOffen();
  if (el.offen) el.offen.textContent = offen ? 'Noten nicht gesichert' : '';
  if (el.stand) el.stand.dataset.notenOffen = String(offen);
}

/**
 * Die Piano-Roll hat Noten bekommen oder gesichert: Der Kopf sagt es neu. Eine reine Anzeige — sie ändert weder den
 * Zustand der Fläche noch stößt sie eine Sicherung an.
 */
export function projektKopfAuffrischen() {
  zeigeOffenes();
}

function meldeStand(text) {
  haken?.melde?.(text);
}

/**
 * Merkt sich, dass der nächste gleiche Klick eine Warnung übergehen darf.
 *
 * Zweiter Klick statt `confirm()` — dieselbe Entscheidung wie beim Löschen:
 * Ein `confirm` blockiert den Ereignis-Thread und sieht im WebView2 anders aus als
 * im Browser.
 */
function armiereNochmal(schluessel) {
  nochmalKandidat = schluessel;
  window.clearTimeout(nochmalZeitgeber);
  nochmalZeitgeber = window.setTimeout(() => { nochmalKandidat = null; }, NOCHMAL_FENSTER_MS);
}

function nochmalGeklickt(schluessel) {
  if (nochmalKandidat !== schluessel) return false;
  window.clearTimeout(nochmalZeitgeber);
  nochmalKandidat = null;
  return true;
}

// ── Sichern ──────────────────────────────────────────────────────────────

/**
 * Sichert jetzt, ohne zu warten. Gibt zurück, ob es geklappt hat.
 *
 * Der Auftrag wird vor dem `PUT` festgehalten — Identität, Änderungsnummer und
 * erwartete Revision — und die Antwort dagegen gehalten.
 */
async function sichereJetzt() {
  // Nie zwei eigene Sicherungen zugleich auf dasselbe Projekt.
  //
  // Wer schon schreibt, wird abgewartet; ist danach noch etwas offen, geht genau
  // eine weitere hinaus — mit dem Stand von jetzt und der Revision von eben.
  if (laufendeSicherung) {
    // `catch` und nicht bloss `await`: `sichereEinmal` faengt zwar alles selbst
    // ab, aber ein Wartender darf hier nie mit einer fremden Ausnahme
    // herausfliegen - sonst haenge der Wechsel an einem Fehler, der nicht
    // seiner ist.
    await laufendeSicherung.catch(() => {});
    if (!istUngesichert(z)) return true;
  }
  const lauf = sichereEinmal();
  laufendeSicherung = lauf;
  try {
    return await lauf;
  } finally {
    if (laufendeSicherung === lauf) laufendeSicherung = null;
  }
}

/**
 * Der eine Durchgang — in der Reihe dieses Projekts: Wer an dieselbe Datei schreibt (Rolle,
 * Bahn, Rückgängig), stellt sich hier an, und der Auftrag der Fläche liest seinen Stand erst, wenn
 * er an der Reihe ist.
 */
async function sichereEinmal() {
  if (z.name === null) return false;
  try {
    return await reiheFuer(z.name).lauf((ausweis) => sichereImAuftrag(ausweis));
  } catch (e) {
    // Die Reihe hat ihre Frist gerissen (die Engine antwortet nicht): ungesichert bleibt stehen,
    // und der Grund steht da — dieselbe Regel wie für jeden anderen Fehlschlag.
    zeigeKopf('ungesichert');
    meldeStand(`Projekt „${z.name}" nicht gesichert: ${e.message}`);
    return false;
  }
}

/**
 * Auftrag festhalten, `PUT`, Antwort dagegen halten.
 *
 * @param {object} [ausweis] der Ausweis aus der Reihe: widerrufbar, mit Signal
 */
async function sichereImAuftrag(ausweis) {
  const auftrag = beginneSicherung(z);
  if (!auftrag) return false;
  window.clearTimeout(autoZeitgeber);
  autoZeitgeber = 0;
  try {
    // Der Angelpunkt des Abgleichs: Auf diese Revision beginnt dieser Auftrag zu schreiben.
    if (ausweis) ausweis.erwartet = auftrag.erwartet;
    // Der Text wird festgehalten: Genau er liegt nach der Antwort bei der Engine.
    const text = haken.holeText();
    const revision = await legeAb(auftrag.name, text, auftrag.erwartet, ausweis?.signal);
    if (ausweis && !ausweis.gilt()) return false;
    // Gehört die Antwort noch zum offenen Projekt? Wenn nicht, darf sie
    // nichts anfassen — sonst trüge sie die Revision von A in den Zustand
    // von B.
    if (!sicherungFertig(z, auftrag, revision)) return true;
    // Erst jetzt erfahren es die anderen Fenster: Dieser Stand liegt bei der Engine.
    merkeGesichertenStand(text);
    merkeZeit(istUngesichert(z));
    zeigeKopf(istUngesichert(z) ? 'ungesichert' : `gesichert ${uhrzeit()}`);
    zeigeKonflikt();
    await frischeListe();
    return true;
  } catch (e) {
    // Widerrufen: Die Reihe hat es gesagt (der Kopf zeigt weiter „ungesichert") und gleicht ab.
    if (ausweis && !ausweis.gilt()) return false;
    if (e instanceof Konflikt) {
      sicherungKonflikt(z, auftrag, e.fremd);
      zeigeKopf('Konflikt');
      zeigeKonflikt();
      meldeStand(
        `„${auftrag.name}": bei der Engine liegt ein anderer Stand. Deine Arbeit ist `
        + 'NICHT überschrieben — die Projektkarte fragt, was gelten soll.',
      );
      return false;
    }
    // Ein Fehlschlag bleibt sichtbar. „ungesichert" bleibt stehen, und der Grund
    // steht in der Standzeile.
    zeigeKopf('ungesichert');
    meldeStand(`Projekt „${auftrag.name}" nicht gesichert: ${e.message}`);
    return false;
  }
}

/**
 * Meldet eine Änderung an der Fläche. Wird aus `schreibeSpeicher()` gerufen.
 *
 * Das ist eine Meldung und keine Frage.
 */
export function meldeAenderung() {
  if (laedt) return;
  geaendert(z);
  if (!z.name) return;
  merkeZeit(true);
  zeigeKopf('ungesichert');
  planeSicherung();
}

/**
 * Ob Arbeit aussteht, die noch nicht bei der Engine liegt — eine reine Frage:
 * Sie ändert weder die Änderungsnummer noch den Zähler der Autosicherung noch die
 * Kopfleiste, und sie darf beliebig oft gestellt werden.
 *
 * Gemeint ist der Stand der Fläche gegen die Datei. Ohne offenes Projekt gibt es
 * nichts zu sichern, also `false`.
 */
export function projektUngesichert() {
  return istUngesichert(z);
}

/**
 * Was die Engine zuletzt über die Historie des offenen Projekts gesagt hat — für die eine Rückgängig-Aktion der
 * Fläche: ob ein Projekt offen ist, wie viele Schritte sich zurücknehmen und wiederholen lassen, und wie der neueste
 * Schritt und der nächste zum Wiederholen heissen (die Wörter der Engine, `marke.rs`). Eine reine Frage wie
 * [`projektUngesichert`]; sie fragt die Engine nicht, sie gibt wieder, was die letzte Antwort mitbrachte.
 *
 * @returns {{offen: boolean, rueckgaengig: number, wiederholen: number, marke: string, markeVor: string}}
 */
export function verlaufSpitze() {
  const s = verlaufStand;
  return {
    offen: z.name !== null,
    rueckgaengig: Number(s.rueckgaengig) || 0,
    wiederholen: Number(s.wiederholen) || 0,
    marke: typeof s.marke === 'string' ? s.marke : '',
    markeVor: typeof s.markeVor === 'string' ? s.markeVor : '',
  };
}

/**
 * Fragt die Engine jetzt nach ihrer Historie und gibt dann [`verlaufSpitze`] wieder. Für den Augenblick, in dem die
 * Rückgängig-Aktion nichts weiss, die Engine aber etwas wissen kann: ein Weg, der eine Tat schreibt, ohne die Tiefe zu melden.
 */
export async function frischeVerlaufSpitze() {
  if (z.name !== null) await holeVerlaufStand(z.name);
  return verlaufSpitze();
}

/**
 * Für eine Tat der Engine, die selbst schreibt (Abschnitt, Pegel — `abschnittTat` in `schnitt.js`): Die Frage wird beim
 * Absenden festgehalten, und die Antwort bringt die Tiefe des Verlaufs mit.
 */
export function beginneTatFrage(name) {
  return beginneVerlaufFrage(name, 'schreiben');
}

/** Das Gegenstück: die Antwort der Tat (ein JSON-Text oder schon gelesen) — was nicht lesbar ist, ändert nichts. */
export function meldeTatAntwort(antwort, name, frage) {
  let daten = antwort;
  if (typeof antwort === 'string') {
    try { daten = JSON.parse(antwort); } catch { return; }
  }
  if (daten && typeof daten === 'object') meldeVerlauf(daten, name, frage);
}

/**
 * Eine reine Frage, wie [`projektUngesichert`]; sie sagt der Standzeile, warum
 * eine Tat wartet.
 */
export function projektKonflikt() {
  return z.konflikt !== null;
}

/**
 * Auf welchem Stand die Fläche sitzt. Wer eine Arbeit beginnt, die Sekunden dauert
 * (Einfrieren), hält diesen Stand beim Beginn fest und fragt bei der Ankunft noch
 * einmal: „gesichert“ sagt dafür nichts, denn die Autosicherung macht aus jeder Änderung
 * wieder eine gesicherte Fläche — die Änderungsnummer verwischt sie nie.
 *
 * @returns {{name: string|null, revision: string|null, nr: number}}
 */
/** Bestätigt einen gesicherten Stand, ohne fremde oder offene Noten zu überschreiben. */
export async function sichereProjektStand() {
  const vor=projektStand();
  if(!vor.name)throw Error('Die Fläche zuerst unter einem Projektnamen sichern.');
  if(projektKonflikt())throw Error('Zuerst den Projektkonflikt klären.');
  if(haken?.rolleUngesichert?.())throw Error('Die offenen Noten zuerst sichern.');
  if(projektUngesichert() && !await sichereJetzt())throw Error('Der Projektstand konnte nicht gesichert werden.');
  const nach=projektStand();
  if(nach.name!==vor.name||nach.nr!==vor.nr||projektUngesichert()||projektKonflikt()||!nach.revision)throw Error('Das Projekt wurde während der Vorbereitung geändert. Bitte erneut übernehmen.');
  return nach;
}

export function projektStand() {
  return {...flaechenStand(z),editRevision:klangRevisionen.hole(z.name,z.revision)};
}

/**
 * Liest die kanonische FX-Sicht nur auf genau der Revision, die dieses Fenster selbst bestätigt hat.
 * Ein GET auf einen neueren Stand leiht der Schnittfläche keine fremde Revision.
 */
export async function leseSchnittEffektStand() {
  const basis = await sichereProjektStand();
  const gelesen = await holeProjekt(basis.name, 'kanonisch');
  const aktuell = projektStand();
  if (gelesen.revision !== basis.revision || aktuell.name !== basis.name
    || aktuell.revision !== basis.revision || aktuell.nr !== basis.nr
    || projektUngesichert() || projektKonflikt()) {
    throw Error('Die kanonische FX-Sicht gehört nicht mehr zum bestätigten Schnittstand. Effekte neu öffnen.');
  }
  let dokument;
  try { dokument = JSON.parse(gelesen.inhalt); } catch { throw Error('Das kanonische Projekt ist nicht lesbar.'); }
  if (!dokument || typeof dokument !== 'object') throw Error('Das kanonische Projekt ist nicht lesbar.');
  return { ...basis, editRevision: gelesen.editRevision, dokument };
}

/**
 * Schreibt eine einzelne kanonische Effekt-Tat über dieselbe Projektreihe wie Autosicherung und Verlauf.
 * Die Tat bleibt an die vom Editor bestätigte Revision gebunden und lädt danach Fläche und Klangstand neu.
 */
export async function sendeSchnittEffektTat(basis, inhalt) {
  if (!basis?.name || !basis.revision || !inhalt || typeof inhalt !== 'object') {
    throw Error('Der bestätigte Effektstand fehlt. Effekte neu öffnen.');
  }
  const vor = await sichereProjektStand();
  if (vor.name !== basis.name || vor.revision !== basis.revision || vor.nr !== basis.nr) {
    throw Error('Das Projekt wurde inzwischen geändert. Effekte schliessen und neu öffnen.');
  }
  return reiheFuer(basis.name).lauf(async (lauf) => {
    const aktuell = projektStand();
    if (!lauf.gilt() || aktuell.name !== basis.name || aktuell.revision !== basis.revision
      || aktuell.nr !== basis.nr || projektUngesichert() || projektKonflikt()
      || haken?.rolleUngesichert?.()) {
      throw Error('Der bestätigte Effektstand ist veraltet oder ungesicherte Arbeit steht an. Effekte neu öffnen.');
    }
    const ausweis = beginneTat(basis.name);
    if (!ausweis) throw Error('Erst sichern — die Fläche hat ungesicherte Änderungen.');
    const gelesen = await holeProjekt(basis.name, 'kanonisch');
    if (!lauf.gilt()) throw Error('Der Schreibauftrag wurde widerrufen.');
    const nachLesen = projektStand();
    if (haken?.rolleUngesichert?.()) {
      throw Error('Im Piano-Roll sind inzwischen ungesicherte Noten. Diese zuerst sichern; Effekte neu öffnen.');
    }
    if (gelesen.revision !== basis.revision || nachLesen.name !== basis.name
      || nachLesen.revision !== basis.revision || nachLesen.nr !== basis.nr
      || projektUngesichert() || projektKonflikt()) {
      throw Error('Das Projekt hat inzwischen eine andere Revision. Effekte schliessen und neu öffnen.');
    }
    lauf.erwartet = basis.revision;
    ausweis.erwartet = basis.revision;
    const frage = beginneTatFrage(basis.name);
    const antwort = await fetch(bearbeitungAdresse(basis.name, basis.revision, frage), {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json', [REVISION_KOPF]: basis.revision },
      body: JSON.stringify(inhalt),
      ...(lauf ? { signal: lauf.signal } : {}),
    });
    const roh = await antwort.text();
    let daten = null;
    try { daten = JSON.parse(roh); } catch { /* eine Textabsage ist erlaubt */ }
    if (!lauf.gilt()) throw Error('Der Schreibauftrag wurde widerrufen.');
    if (!antwort.ok) {
      const grund = typeof daten?.message === 'string' ? daten.message : roh;
      throw Error(antwort.status === 409
        ? 'Bei der Engine liegt ein anderer Projektstand. Effekte schliessen und neu öffnen.'
        : `Effektänderung: ${grund || `HTTP ${antwort.status}`}`);
    }
    const revision = antwort.headers.get(REVISION_KOPF) ?? daten?.revision ?? null;
    const editRevision = antwort.headers.get('x-hades-edit-revision') ?? daten?.editRevision ?? null;
    if (!revision || (daten?.revision && daten.revision !== revision)) {
      throw Error('Die Engine hat keinen eindeutigen Effektstand bestätigt. Effekte neu öffnen.');
    }
    meldeTatAntwort(daten, basis.name, frage);
    if (!lauf.gilt()) throw Error('Der Schreibauftrag wurde widerrufen.');
    const frisch = await holeProjekt(basis.name, 'kanonisch');
    if (!lauf.gilt()) throw Error('Der Schreibauftrag wurde widerrufen.');
    const vorLaden = projektStand();
    if (!fxStandVorNeuladenGilt(basis, vorLaden, revision, frisch.revision, projektUngesichert(), projektKonflikt())) {
      throw Error('Der bestätigte Projektstand ist vor dem Neuladen bereits weitergewandert. Effekte schließen und neu öffnen.');
    }
    let clipAliase = [];
    const schnittSicht = await holeProjekt(basis.name);
    if (!lauf.gilt() || schnittSicht.revision !== revision) {
      throw Error('Die Schnittsicht der bestätigten Revision ist nicht mehr verfügbar.');
    }
    try {
      const schnittDokument = JSON.parse(schnittSicht.inhalt);
      if (Array.isArray(schnittDokument?.clipAliase)) clipAliase = schnittDokument.clipAliase;
    } catch { throw Error('Die bestätigte Schnittsicht ist nicht lesbar.'); }
    const uebernommen = await haken?.flaecheNeuLaden?.(basis.name, 'Effekte', ausweis,
      { meldeErfolg: false, behalteBahnen: true, behalteAuswahl: true, erwarteteRevision: revision,
        clipAliase });
    if (!lauf.gilt()) throw Error('Der Schreibauftrag wurde widerrufen.');
    if (uebernommen !== true) throw Error('Effekte wurden geschrieben, aber die Fläche konnte den bestätigten Stand nicht übernehmen.');
    await haken?.nachVerlauf?.();
    if (!lauf.gilt()) throw Error('Der Schreibauftrag wurde widerrufen.');
    const nach = projektStand();
    if (frisch.revision !== revision
      || !fxStandNachNeuladenGilt(basis, nach, revision, projektUngesichert(), projektKonflikt())) {
      throw Error('Der Projektstand hat sich während der Aktualisierung geändert. Effekte schliessen und neu öffnen.');
    }
    let dokument;
    try { dokument = JSON.parse(frisch.inhalt); } catch { throw Error('Das bestätigte Projekt ist nicht lesbar.'); }
    return {
      ...nach,
      editRevision: editRevisionZahl(editRevision ?? frisch.editRevision),
      dokument,
      effektId: daten?.effektId ?? null,
    };
  });
}

// ── Taten der Engine am offenen Projekt
//
// Abschnitt, Freeze und Automation ändern die Datei bei der Engine. Zwei
// Zusagen gelten dafür, und beide stehen in `projekt-zustand.js` (dort ohne DOM
// durchgespielt): Sie ersetzen ungesicherte Arbeit nie, und die frisch geladene
// Sicht zählt nicht als Bearbeitung der Fläche.

/**
 * Beginnt eine Tat der Engine und gibt ihren Ausweis zurück — oder `null`,
 * wenn gerade etwas aussteht und die Tat deshalb nicht beginnen darf.
 *
 * Der Ausweis ändert den Zustand nicht und entwertet keine laufende Absicht
 * (ein gleichzeitiges „Öffnen" bleibt gültig).
 *
 * @returns {{absicht: number, nr: number, name: string}|null}
 */
export function beginneTat(name) {
  return beginneEngineTat(z, name);
}

/**
 * Legt den Stand, den eine Tat der Engine hinterlassen hat, auf die Fläche —
 * samt der Revision derselben Antwort, die den Inhalt geliefert hat.
 *
 * Gilt der Ausweis nicht mehr, bleibt die Fläche, wie sie ist. Die Datei hat sich trotzdem
 * geändert; die nächste Sicherung läuft in den Konflikt, und der Konflikt ist die richtige
 * Antwort.
 *
 * @param {{absicht: number, nr: number, name: string}} tat der Ausweis aus [`beginneTat`]
 * @param {string|null} revision die Revision der Antwort, aus der `setze` seinen Inhalt hat
 * @param {() => boolean} setze setzt die Fläche; `false`, wenn der Inhalt keine Schnittfläche war
 * @returns {'ok'|'verworfen'|'ueberholt'|'ungueltig'} `ueberholt`: Eine NEUERE Tat hat ihren
 * Stand schon auf die Fläche gelegt — diese Antwort ist von vorhin und ersetzt nichts.
 * `verworfen`: Es wurde gearbeitet oder gewechselt.
 */
export function uebernimmTatStand(tat, revision, setze, editRevision = null) {
  if (!engineTatGilt(z, tat)) return engineTatUeberholt(z, tat) ? 'ueberholt' : 'verworfen';
  if (!ohneMarke(setze)) return 'ungueltig';
  uebernimmEngineStand(z, tat, revision);
  klangRevisionen.merke(z.name,revision,editRevision);
  merkeZeit(false);
  merkeInhaltsQuelle();
  merkeGesichertenStand(haken?.holeText?.());
  zeigeKopf(`gesichert ${uhrzeit()}`);
  zeigeKonflikt();
  zeichneListe();
  return 'ok';
}

/**
 * Zieht die Revision nach einer Tat nach, die die Datei geändert und die
 * Fläche nicht berührt hat. Nur auf der Basis, die die Fläche kennt —
 * sonst bleibt der Konflikt, wie er ist (siehe `quittiereEngineTat`).
 *
 * @returns {boolean} ob die Revision nachgezogen wurde
 */
export function quittiereTat(tat, basis, revision, editRevision = null) {
  if(!quittiereEngineTat(z,tat,basis,revision))return false;
  klangRevisionen.merke(z.name,revision,editRevision);
  return true;
}

// ── Ein Schritt der Engine-Historie
//
// Der eine Weg für Rolle, Bahn und Karte. Hier steht, was für alle gilt: Es wird nur
// gefahren, wenn nichts Ungesichertes im Weg ist; der Auftrag steht in der Reihe des Projekts.

function bearbeitungAdresse(name, erwartet, frage = null) {
  const t = `token=${encodeURIComponent(token())}`;
  const r = erwartet ? `&erwartet=${encodeURIComponent(erwartet)}` : '';
  // Lesen und Fahren betreffen den Stapel dieses Fensters. Mit einer Frage steht die Sitzung aus demselben
  // Augenblick wie ihre Karte.
  return `/projekt?name=${encodeURIComponent(name)}&${t}&format=bearbeitung${r}${frage ? frage.teil : sitzungsTeil()}`;
}

/**
 * Fragt die Engine nach ihrer Historie; gibt die Revision der Datei zurück oder `null`.
 *
 * Mit `signal` (ein Auftrag aus der Reihe).
 */
async function holeVerlaufStand(name, signal = undefined) {
  // Wem die Antwort gehört, wird beim Absenden festgehalten: Projekt, Sitzung und die Nummer dieser Frage.
  const frage = beginneVerlaufFrage(name, 'lesen');
  try {
    const antwort = await fetch(bearbeitungAdresse(name, null, frage), signal ? { signal } : undefined);
    if (!antwort.ok) return null;
    const daten = await antwort.json();
    if (signal?.aborted) return null;
    // Gemeldet wird nur, was noch zu dieser Sitzung gehört und nicht hinter einer jüngeren Antwort liegt. Die
    // Revision der Datei gehört keiner Sitzung: Wer sie braucht (Abgleich, Rückgängig), bekommt sie in jedem Fall.
    meldeVerlauf(daten, name, frage);
    return typeof daten.revision === 'string' ? daten.revision : null;
  } catch {
    return null;
  }
}

/**
 * Klärt, was ein abgelaufener Schreibauftrag hinterlassen hat — bevor die Reihe den nächsten
 * freigibt.
 *
 * Ein Auftrag, der sich innerhalb der Frist nicht zurückgemeldet hat, ist widerrufen. Ob er geschrieben
 * hat, ist damit nicht gesagt: Der Server schreibt zu Ende, auch wenn der Client die Verbindung kappt.
 */
async function reiheAbgleich(name, info) {
  if (z.name !== name) return true;
  if (!info?.erwartet) return true;               // der Auftrag hat nie zu schreiben begonnen
  const jetzt = await holeVerlaufStand(name);
  if (jetzt === null) return false;
  if (jetzt === info.erwartet) return true;
  const ausweis = beginneEngineTat(z, name);
  if (!ausweis) return true;                      // Ungesichertes steht im Weg: Die nächste Sicherung läuft in den Konflikt
  const r = await haken?.flaecheNeuLaden?.(name, 'Abgleich', ausweis,
    { meldeErfolg: false, behalteBahnen: true, ausfuehrlich: true });
  const grund = r && typeof r === 'object' ? r.grund : (r === false ? 'fehler' : 'ok');
  // Ein gescheitertes Neuladen bleibt ein Fehler: kein `true`, keine Erfolgsmeldung. Die Reihe bleibt
  // ungeklärt, bis ein Abgleich gelingt.
  if (grund === 'fehler') return false;
  try { await haken?.nachVerlauf?.(); } catch { /* ein Bild, das sich nicht holen lässt, ändert die Datei nicht */ }
  if (grund === 'ok') meldeStand('Ein Schreibauftrag war abgelaufen — der Stand bei der Engine ist neu geladen');
  return true;
}

/** Meldet den Abgleich bei der Reihe an — eine Stelle, damit die Seite und ihre Probe denselben Weg gehen. */
function meldeReihenAbgleichAn() {
  setzeReihenAbgleich(reiheAbgleich);
}

/** Die Lage, nach der `verlaufErlaubt` entscheidet — eine Stelle für das Fahren und für die Frage davor. */
function verlaufLage(name, wort, optionen = {}) {
  return {
    offen: z.name !== null && z.name === name,
    // Ungesicherte Noten der Rolle stehen im Weg, gleich wer den Schritt fährt: Er ersetzt ihr Bild.
    entwurf: optionen.entwurf?.() === true || haken?.rolleUngesichert?.() === true,
    flaeche: istUngesichert(z),
    konflikt: z.konflikt !== null,
    wort,
  };
}

/**
 * Ob [`verlaufFahren`] jetzt anfinge — eine reine Frage mit derselben Entscheidung: Sie sagt, ob die Rückgängig-Aktion der
 * Fläche den Schritt der Engine nehmen kann, statt eine Absage zu ernten. Das Band nennt den Schritt damit nur, wenn Strg+Z ihn
 * auch wirklich fährt.
 *
 * @param {'rueckgaengig'|'wiederholen'} tat
 * @returns {{ok: true}|{ok: false, grund: string, satz: string}}
 */
export function verlaufFahrbar(tat) {
  return verlaufErlaubt(verlaufLage(z.name, tat === 'wiederholen' ? 'Wiederholen' : 'Rückgängig'));
}

/**
 * Nimmt einen Schritt der Engine-Historie zurück oder fährt ihn wieder vor.
 *
 * |{ok: false, grund: string, satz: string}>} `flaeche`: ob die Fläche durch den Stand der Engine
 * ersetzt wurde.
 *
 * @param {'rueckgaengig'|'wiederholen'} tat
 * @param {{entwurf?: () => boolean}} [optionen] `entwurf` fragt den Aufrufer, ob er ungesicherte
 * Arbeit hält, die der Schritt verdrängen würde (die Noten der Rolle) — und wird gefragt, wenn der
 * Auftrag an der Reihe ist, nicht nur beim Einreihen.
 * @returns {Promise<{ok: true, schritt: string, daten: object, flaeche: boolean}
 */
export async function verlaufFahren(tat, optionen = {}) {
  const wort = tat === 'wiederholen' ? 'Wiederholen' : 'Rückgängig';
  const name = z.name;
  const lage = () => verlaufLage(name, wort, optionen);
  const vorab = verlaufErlaubt(lage());
  if (!vorab.ok) return vorab;
  try {
    return await reiheFuer(name).lauf((lauf) => verlaufImAuftrag(name, tat, wort, lage, lauf));
  } catch (e) {
    return { ok: false, grund: 'fehler', satz: `${wort} ging nicht: ${e.message}` };
  }
}

async function verlaufImAuftrag(name, tat, wort, lage, lauf) {
  // Der Auftrag fragt sich nach jedem `await`, ob er noch gilt: Ein widerrufener tut nichts mehr —
  // gesagt hat es die Reihe, und sie gleicht den Stand ab, bevor der nächste läuft.
  const widerrufen = { ok: false, grund: 'frist', satz: `${wort} ging nicht: Der Schreibauftrag ist abgelaufen und widerrufen` };
  // Frisch, wenn der Auftrag an der Reihe ist: Ein Vorgänger kann etwas geändert haben.
  const jetzt = verlaufErlaubt(lage());
  if (!jetzt.ok) return jetzt;
  const ausweis = beginneEngineTat(z, name);
  if (!ausweis) {
    return { ok: false, grund: 'flaeche', satz: `${wort} wartet: Die Fläche hat ungesicherte Änderungen.` };
  }
  const revision = await holeVerlaufStand(name, lauf?.signal);
  if (lauf && !lauf.gilt()) return widerrufen;
  if (!revision) {
    return { ok: false, grund: 'unlesbar', satz: `Projekt „${name}" nicht lesbar — erst sichern.` };
  }
  // Der Angelpunkt des Abgleichs: Auf diese Revision beginnt dieser Auftrag zu schreiben.
  if (lauf) lauf.erwartet = revision;
  let antwort;
  let rumpf;
  // Auch die Antwort des Schrittes bringt die Tiefe dieser Sitzung mit.
  const frage = beginneVerlaufFrage(name, 'schreiben');
  try {
    antwort = await fetch(bearbeitungAdresse(name, revision, frage), {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ tat }),
      ...(lauf ? { signal: lauf.signal } : {}),
    });
    rumpf = await antwort.text();
  } catch (e) {
    if (lauf && !lauf.gilt()) return widerrufen;
    return { ok: false, grund: 'fehler', satz: `${wort} ging nicht: ${e.message}` };
  }
  // Die Engine kann geschrieben haben, auch wenn die Antwort zu spät kommt.
  if (lauf && !lauf.gilt()) return widerrufen;
  const urteil = deuteVerlaufAntwort(antwort.status, rumpf);
  if (!urteil.ok) {
    // Auch eine Absage kann die Tiefe ändern (ein veralteter Schritt wird verworfen): nachsehen.
    await holeVerlaufStand(name);
    return urteil;
  }
  meldeVerlauf(urteil.daten, name, frage);
  // Die Fläche zeigt den Stand der Datei, nicht den von vorhin — mit Ausweis, damit eine neuere
  // Tat oder neue Arbeit sie nicht überrollt, und ohne den Satz „N Abschnitte auf der Fläche“.
  // Rückgängig und Wiederholen sind keine Auswahlbefehle: `behalteAuswahl`.
  const uebernommen = await haken?.flaecheNeuLaden?.(name, wort, ausweis,
    { meldeErfolg: false, behalteBahnen: true, behalteAuswahl: true });
  // Und erst jetzt lesen Rolle und Bahn ihr Bild neu: Sie sehen die Datei, die die Fläche schon sieht.
  try { await haken?.nachVerlauf?.(); } catch { /* ein Bild, das sich nicht holen lässt, ändert die Datei nicht */ }
  return {
    ok: true,
    schritt: typeof urteil.daten?.schritt === 'string' ? urteil.daten.schritt : '',
    daten: urteil.daten,
    flaeche: uebernommen !== false,
  };
}

/**
 * Stellt die Autosicherung neu.
 *
 * Eigene Funktion, weil es zwei Anlässe gibt. Der eine ist eine Änderung, der
 * andere ein verweigerter Wechsel.
 */
function planeSicherung() {
  window.clearTimeout(autoZeitgeber);
  // Auch eine wartende Wiederherstellung hält sie an: Die erste Sicherung ersetzte sonst die Fassung der Engine, ehe jemand
  // gewählt hat.
  if (!z.name || z.konflikt || z.wiederherstellung) return;
  autoZeitgeber = window.setTimeout(() => { void sichereJetzt(); }, AUTO_MS);
}

/** Wie das offene Projekt heisst — `null`, solange keines offen ist. */
export function projektName() {
  return z.name;
}

/**
 * Schreibt den Absender des Inhalts in den `localStorage`.
 *
 * Wird aus `schreibeSpeicher()` gerufen, bevor der Inhalt selbst
 * geschrieben wird.
 */
export function merkeInhaltsQuelle() {
  try {
    localStorage.setItem(QUELLE_SCHLUESSEL, z.name ?? '');
  } catch { /* privater Modus */ }
}

/**
 * Ob der Inhalt im `localStorage` gerade von einem anderen Projekt stammt.
 *
 * `schnitt.js` fragt das, bevor es ein `storage`-Ereignis annimmt: Ein
 * fremder Inhalt wird nicht übernommen, sonst stünde am Ende Inhalt B unter
 * Identität A.
 */
export function fremderInhalt() {
  try {
    const quelle = localStorage.getItem(QUELLE_SCHLUESSEL);
    if (quelle === null) return false;
    return quelle !== (z.name ?? '');
  } catch {
    return false;
  }
}

/**
 * Sagt den anderen Fenstern, dass dieser Text des offenen Projekts bei der Engine liegt (siehe [`GESICHERT_SCHLUESSEL`]).
 *
 * Gerufen nur dort, wo dieses Fenster es weiß: nach der bestätigten eigenen Sicherung und nach dem Laden aus der
 * Datei. Falsch gesichert heißt dadurch nie etwas.
 */
function merkeGesichertenStand(text) {
  if (!z.name || typeof text !== 'string') return;
  try {
    localStorage.setItem(GESICHERT_SCHLUESSEL, `${z.name}|${text}`);
  } catch { /* privater Modus oder voller Speicher */ }
}

/**
 * Der Stand des hier offenen Projekts, den ein Fenster dieses Profils als gesichert ausgewiesen hat — oder `null`
 * (kein Projekt offen, nichts ausgewiesen, oder die Auskunft gehört einem anderen Projekt). Eine reine Frage.
 */
export function gesicherterStand() {
  if (z.name === null) return null;
  try {
    const roh = localStorage.getItem(GESICHERT_SCHLUESSEL);
    if (roh === null) return null;
    // Namen kennen kein `|` (`NAME_MUSTER`): Der erste Strich trennt.
    const strich = roh.indexOf('|');
    if (strich < 0 || roh.slice(0, strich) !== z.name) return null;
    return roh.slice(strich + 1);
  } catch {
    return null;
  }
}

// ── Fehlende Quelldateien ────────────────────────────────────────────────

/**
 * Gerufen aus `holeWelle` und `holeAusschnitt` in `schnitt.js` — den beiden
 * Anfragen, die beim Zeichnen ohnehin für jeden Clip laufen.
 */
export function merkeQuelle(pfad, lesbar) {
  if (!pfad) return;
  const vorher = fehlend.has(pfad);
  if (lesbar) fehlend.delete(pfad);
  else fehlend.add(pfad);
  // Nur neu zeichnen, wenn sich etwas geändert hat. Sonst löste jede
  // fehlgeschlagene Anfrage ein Zeichnen aus, das dieselbe Anfrage erneut
  // stellt — eine Schleife aus zwei Zeilen.
  if (vorher !== fehlend.has(pfad)) {
    haken?.neuZeichnen?.(pfad);
    zeigeFehlende();
  }
}

/** Ob dieser Pfad als nicht lesbar bekannt ist. */
export function quelleFehlt(pfad) {
  return fehlend.has(pfad);
}

function zaehleFehlende() {
  const pfade = new Set(haken?.clipPfade?.() ?? []);
  let n = 0;
  for (const p of pfade) if (fehlend.has(p)) n += 1;
  return n;
}

function zeigeFehlende() {
  if (!el.fehlen) return;
  const n = zaehleFehlende();
  // Und der Weg zurück: Einen schraffierten Clip wählen, dann steht in der Bibliothek „Quelle zuordnen“.
  el.fehlen.textContent = n === 0
    ? ''
    : `${n} ${n === 1 ? 'Datei fehlt' : 'Dateien fehlen'} — die Kacheln sind schraffiert; `
      + 'einen davon wählen, dann steht in der Bibliothek „Quelle zuordnen“';
}

// ── Die Karte ────────────────────────────────────────────────────────────

function karteOffen() {
  return !!el.schirm && el.schirm.getBoundingClientRect().height > 0;
}

function schalteKarte(an) {
  const schirm = el.schirm;
  if (!schirm) return;
  const soll = an === undefined ? !karteOffen() : !!an;
  for (const geschwister of document.body.children) {
    if (geschwister !== schirm) geschwister.inert = soll;
  }
  if (soll) {
    herkunft = document.activeElement;
    schirm.hidden = false;
    void frischeListe();
    void frischeGeloeschte();
    void frischeVerlauf();
    zeigeFehlende();
    zeigeKonflikt();
    el.schliessen?.focus();
  } else {
    schirm.hidden = true;
    loeschKandidat = null;
    if (herkunft?.isConnected) herkunft.focus();
    herkunft = null;
  }
}

async function frischeListe() {
  try {
    liste = await holeListe();
    listenFehler = null;
  } catch (e) {
    // Die Liste wird nicht geleert.
    listenFehler = `Die Engine antwortet nicht (${e.message}).`;
  }
  zeichneListe();
}

function zeichneListe() {
  if (!el.liste) return;
  el.liste.replaceChildren(...liste.map((p) => {
    const zeile = document.createElement('li');
    zeile.className = 'schnitt-projekt-zeile';
    if (p.name === z.name) zeile.dataset.offen = 'true';

    const name = document.createElement('span');
    name.className = 'schnitt-projekt-name';
    name.hadesName = true; name.textContent = p.name;
    const zeit = document.createElement('span');
    zeit.className = 'schnitt-projekt-zeit';
    zeit.textContent = p.zeit_ms ? tagUndUhr(p.zeit_ms) : '';

    const oeffnen = document.createElement('button');
    oeffnen.type = 'button';
    oeffnen.className = 'knopf knopf-still knopf-schmal';
    oeffnen.textContent = p.name === z.name ? 'offen' : 'Öffnen';
    oeffnen.disabled = p.name === z.name;
    oeffnen.addEventListener('click', () => { void oeffneProjekt(p.name); });

    const weg = document.createElement('button');
    weg.type = 'button';
    weg.className = 'knopf knopf-still knopf-schmal schnitt-projekt-weg';
    weg.textContent = 'Löschen';
    // Zweiter Klick statt `confirm()`. Ein `confirm` blockiert den
    // Ereignis-Thread, sieht in jedem Fenster anders aus und ist im WebView2 nicht
    // dasselbe Ding wie im Browser.
    weg.addEventListener('click', (ereignis) => {
      if (loeschKandidat !== p.name) {
        loeschKandidat = p.name;
        loeschSeit = ereignis.timeStamp;
        weg.textContent = 'Wirklich?';
        weg.dataset.warnt = 'true';
        window.clearTimeout(loeschZeitgeber);
        loeschZeitgeber = window.setTimeout(() => {
          loeschKandidat = null;
          weg.textContent = 'Löschen';
          delete weg.dataset.warnt;
        }, LOESCH_FENSTER_MS);
        return;
      }
      // Jeder zu frühe Druck beginnt die Ruhe neu: Eine gehaltene Eingabetaste ist kein Ja.
      if (ereignis.timeStamp - loeschSeit < LOESCH_RUHE_MS) { loeschSeit = ereignis.timeStamp; return; }
      window.clearTimeout(loeschZeitgeber);
      loeschKandidat = null;
      void loescheProjekt(p.name);
    });

    zeile.append(name, zeit, oeffnen, weg);
    return zeile;
  }));
  if (el.hinweis) {
    const wo = z.name ? `Offen: „${z.name}"` : 'Kein Projekt offen';
    // Derselbe Status wie im Kopf: der Stand der Fläche, und getrennt davon die Noten, die noch in der Rolle stehen.
    const wie = z.name
      ? (istUngesichert(z) ? ' — ungesichert' : ' — gesichert') + (notenOffen() ? ', Noten der Piano-Roll nicht gesichert' : '')
      : '';
    const zahl = liste.length
      ? `${liste.length} ${liste.length === 1 ? 'Projekt' : 'Projekte'} bei der Engine.`
      : 'Noch kein Projekt bei der Engine — „Neues Projekt" legt eines an.';
    // Der Fehler zuerst und er bleibt stehen.
    el.hinweis.textContent = listenFehler
      ? `${listenFehler} Die Liste ist der Stand von vorhin. ${wo}${wie}.`
      : `${wo}${wie}. ${zahl}`;
    el.hinweis.dataset.fehler = String(!!listenFehler);
  }
  zeigeFehlende();
  zeigeFensterRettungen();
}

/** Dauerhafte Kopien bleiben nach dem Schließen erreichbar; übernommen wird nur nach einem Klick. */
function zeigeFensterRettungen() {
  if (!el.liste) return;
  if (!el.rettungen) {
    el.rettungen = document.createElement('section');
    el.rettungen.id = 'schnitt-projekt-rettungen';
    el.rettungen.className = 'schnitt-projekt-konflikt';
    el.rettungen.style.maxHeight = '10rem';
    el.rettungen.style.overflowY = 'auto';
    el.rettungen.tabIndex = 0;
    el.rettungen.setAttribute('aria-label', 'Ungesicherte Fensterarbeit wiederherstellen');
    el.liste.insertAdjacentElement('beforebegin', el.rettungen);
  }
  const rettungen = projektFensterSpeicher.rettungen();
  el.rettungen.hidden = rettungen.length === 0;
  el.rettungen.replaceChildren();
  for (const r of rettungen) {
    const zeile = document.createElement('p');
    const text = document.createElement('span');
    const v = haken?.vorschau?.(r.inhalt);
    text.textContent = `Ungesicherte Fensterarbeit: „${r.name}“ · ${new Date(r.zeit).toLocaleString('de-DE')}`
      + (v ? ` · ${v.clips} Clips, ${v.takte} Takte. ` : '. ');
    const knopf = document.createElement('button');
    knopf.type = 'button'; knopf.className = 'knopf knopf-still';
    knopf.textContent = 'Wiederherstellen';
    knopf.dataset.rettung = r.key;
    knopf.addEventListener('click', () => { void stelleFensterarbeitHer(r); });
    zeile.append(text, knopf); el.rettungen.append(zeile);
  }
}

async function stelleFensterarbeitHer(r) {
  // Keine fremde Rettung und kein alter GET ersetzen die offene Arbeit.
  if (istUngesichert(z) || notenOffen() || z.konflikt || z.wiederherstellung) {
    meldeStand('Die offene Arbeit zuerst sichern oder als Kopie behalten, dann die Fensterarbeit wiederherstellen.');
    return;
  }
  if (!projektFensterSpeicher.rettungen().some(a => a.key === r.key && a.text === r.text)) {
    zeigeFensterRettungen();
    meldeStand('Diese Fensterarbeit hat sich inzwischen geändert. Bitte erneut wählen.');
    return;
  }
  if (!ohneMarke(() => haken.setzeText(r.inhalt))) {
    meldeStand('Die Rettung ist keine lesbare Schnittdatei. Die bisherige Fläche bleibt erhalten.');
    return;
  }
  const id = beginneAbsicht(z, r.name);
  if (!nenne(z, id, r.name)) return;
  konfliktWeg(z); z.wiederherstellung = null;
  z.gesichertNr = z.aenderungsNr - 1;
  projektFensterSpeicher.rettungWaehlen(r);
  merkeNamen(); merkeInhaltsQuelle(); merkeZeit(true);
  await starte();
  zeigeKonflikt();
  zeichneListe();
}

/**
 * Ein Name für die Kopie: „<Name> Kopie“, „<Name> Kopie 2“ … — einer, den die Engine noch nicht kennt.
 *
 * Die Namen der Karte kennen weder Klammern noch Punkte (`NAME_MUSTER`), darum steht das Wort hinten und die Zahl dahinter. Verglichen
 * wird ohne Rücksicht auf Gross und Klein: Die Dateien liegen auf einem Laufwerk, das „Kopie“ und „kopie“ für dieselbe Datei hält.
 */
function kopienName(basis) {
  const da = new Set(liste.map((p) => String(p.name).toLowerCase()));
  const mach = (hinten) => `${String(basis).slice(0, 64 - hinten.length).trimEnd()}${hinten}`;
  let name = mach(' Kopie');
  for (let n = 2; da.has(name.toLowerCase()) && n < 1000; n += 1) name = mach(` Kopie ${n}`);
  return name;
}

/**
 * Beide Fassungen behalten: Der eigene Stand geht unter einem neuen Namen zur Engine, der Stand des anderen Fensters bleibt unter dem
 * alten, wie es ihn hinterliess. Das ist „Sichern als…“ mit einem Namen, den niemand tippen muss — und mit der Gewissheit, dass er frei ist.
 */
async function sichereKonfliktAlsKopie() {
  if (!z.name || !(z.konflikt || z.wiederherstellung)) return;
  const alt = z.name;
  // Wer da gewartet hat, bestimmt den Satz: Ein fremdes Fenster hinterliess den Stand.
  const blieb = z.wiederherstellung
    ? 'blieb, wie sie bei der Engine lag'
    : 'blieb, wie das andere Fenster es hinterliess';
  try {
    liste = await holeListe();
    listenFehler = null;
  } catch {
    // Die Liste ist der Stand von vorhin. Ein Name, den es doch gibt, endet im bekannten Satz von „Sichern als…“ — nie in einem Überschreiben.
  }
  const name = kopienName(alt);
  // Die Kopie ist kanonisch und trägt Noten und Automation: Grundlage ist das Dokument von „alt“, die Fläche wird
  // hineingeführt.
  kopieVorlage = { kopie: name, vorlage: alt, ergebnis: null };
  try {
    await sichernAls(name, () => {
      const mit = kopieVorlage?.ergebnis === 'uebernommen'
        ? ` (mit Noten und Automation aus „${alt}")`
        : kopieVorlage?.ergebnis === 'nichtLesbar' ? ` (nur die Fläche — „${alt}" liess sich nicht lesen)` : '';
      return `Dein Stand liegt jetzt als „${name}" bei der Engine${mit}. „${alt}" ${blieb} — beides ist gerettet.`;
    });
  } finally {
    kopieVorlage = null;
  }
}

/** Die Kopie aus „Beide behalten“ der Fläche, solange sie unterwegs ist: `{ kopie, vorlage, ergebnis }`. */
let kopieVorlage = null;

/**
 * Der Kasten der Karte bietet dafür „Beide behalten“ an.
 */
let fassungsKopie = null;

/**
 * „Beide behalten“ für Piano-Rolle und Automationsbahn. Die Karte bietet an, sie als Kopie zu sichern — derselbe
 * Kasten und derselbe Name („<Name> Kopie“) wie der Konflikt der Fläche. Wer nichts wählt, verliert nichts: Rolle und
 * Bahn haben nichts geschrieben.
 *
 * @param {{ alt: string, doc: object, was: string, mehrzahl?: boolean, satz: string, nachher?: function }} angebot
 * `was` klein geschrieben („deine Noten“, „deine Bahn“), `mehrzahl` für das Verb
 */
export function bieteFassungAlsKopieAn(angebot) {
  if (!angebot || angebot.alt !== z.name || !angebot.doc) return;
  fassungsKopie = angebot;
  zeigeKonflikt();
}

/**
 * Schreibt die gemeldete Fassung als neues Projekt — kanonisch, mit „das darf es noch nicht geben“ (überschrieben wird
 * nie) — und öffnet es. Das Original bleibt, wie das andere Fenster es hinterliess.
 */
async function sichereFassungAlsKopie() {
  const angebot = fassungsKopie;
  if (!angebot) return;
  if (angebot.alt !== z.name) {
    fassungsKopie = null;
    zeigeKonflikt();
    meldeStand(`„${angebot.alt}" ist nicht mehr offen — keine Kopie geschrieben.`);
    return;
  }
  if (istUngesichert(z) || z.konflikt || z.wiederherstellung) {
    meldeStand('Erst die Fläche sichern oder ihren Konflikt klären — dann „Beide behalten“.');
    return;
  }
  try {
    liste = await holeListe();
    listenFehler = null;
  } catch { /* der Stand von vorhin; ein Name, den es doch gibt, endet in 409 — nie in einem Überschreiben */ }
  const name = kopienName(angebot.alt);
  let antwort;
  try {
    antwort = await fetch(mitToken('/projekt', name, REVISION_UNBEKANNT) + sitzungsTeil() + '&format=kanonisch', {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(angebot.doc),
    });
  } catch (e) {
    meldeStand(`Die Kopie liess sich nicht schreiben: ${e.message}`);
    return;
  }
  if (antwort.status === 409) {
    meldeStand(`„${name}" gibt es inzwischen bei der Engine — die Kopie wurde nicht geschrieben und nichts überschrieben.`);
    return;
  }
  if (!antwort.ok) {
    meldeStand(`Die Kopie liess sich nicht schreiben (HTTP ${antwort.status}): ${await antwort.text()}`);
    return;
  }
  const revision = antwort.headers.get(REVISION_KOPF);
  fassungsKopie = null;
  await frischeListe();
  const offen = await oeffneProjekt(name, true);
  try { angebot.nachher?.({ name, revision, offen: offen === true }); } catch { /* die Kopie liegt, egal was der Melder tut */ }
  const w = fassungsWorte(angebot);
  meldeStand(`${w.Was} ${w.liegt} jetzt als „${name}" bei der Engine${offen === true ? ' und ist offen' : ''}. `
    + `„${angebot.alt}" blieb, wie das andere Fenster es hinterliess — beides ist gerettet.`);
}

/** Die Wörter eines Angebots: „deine Noten“ (Mehrzahl) oder „deine Bahn“ — Satzanfang und Verb passen dazu. */
function fassungsWorte(a) {
  const was = String(a.was ?? 'deine Fassung');
  const mehr = a.mehrzahl === true;
  return {
    was,
    Was: was.charAt(0).toUpperCase() + was.slice(1),
    liegt: mehr ? 'liegen' : 'liegt',
    steht: mehr ? 'stehen' : 'steht',
    ist: mehr ? 'sind' : 'ist',
    wird: mehr ? 'werden' : 'wird',
    wurde: mehr ? 'wurden' : 'wurde',
  };
}

/** Der Kasten für eine Fassung von Rolle oder Bahn: ihr Satz, „Beide behalten“ und „Nicht behalten“. */
function zeigeFassungsKasten() {
  const a = fassungsKopie;
  const w = fassungsWorte(a);
  el.konflikt.hidden = false;
  el.konflikt.dataset.art = 'fassung';
  const text = document.createElement('span');
  text.dataset.rolle = 'fassung-text';
  text.textContent = `${a.satz} ${w.Was} ${w.steht} noch hier und ${w.ist} nicht geschrieben.`;
  const kopie = document.createElement('button');
  kopie.type = 'button';
  kopie.id = 'schnitt-fassung-kopie';
  kopie.className = 'knopf knopf-still knopf-schmal';
  kopie.textContent = `Beide behalten: ${w.was} als Kopie sichern`;
  kopie.setAttribute('aria-label',
    `Sichert ${w.was} als neues Projekt „${kopienName(a.alt)}" und öffnet es. „${a.alt}" bleibt, wie das andere Fenster es geschrieben hat — nichts geht verloren`);
  kopie.addEventListener('click', () => { void sichereFassungAlsKopie(); });
  const weg = document.createElement('button');
  weg.type = 'button';
  weg.id = 'schnitt-fassung-verwerfen';
  weg.className = 'knopf knopf-still knopf-schmal';
  weg.textContent = 'Nicht behalten';
  weg.setAttribute('aria-label', `Verwirft das Angebot — ${w.was} ${w.wird} nicht als Kopie gesichert`);
  weg.addEventListener('click', () => {
    fassungsKopie = null;
    zeigeKonflikt();
    meldeStand(`${w.Was} ${w.wurde} nicht als Kopie gesichert.`);
  });
  el.konflikt.replaceChildren(text, kopie, weg);
}

/**
 * Die Wiederherstellung wird zur Wahl.
 *
 * Die Fläche trägt die Arbeit weiter (der Start wartet auf keine Entscheidung); nur die Autosicherung ruht, bis gewählt ist.
 *
 * Ist die Arbeit dieselbe wie bei der Engine (Zeichen für Zeichen), gibt es nichts zu entscheiden.
 */
function zeigeWiederherstellung(engineInhalt, lokalZeit, engineZeit) {
  const lokalText = haken?.holeText?.() ?? null;
  if (lokalText === null || lokalText === engineInhalt) return;
  const lokal = haken?.vorschau?.(lokalText) ?? null;
  const engine = haken?.vorschau?.(engineInhalt) ?? null;
  z.wiederherstellung = {
    lokal: { zeit: lokalZeit, clips: lokal ? lokal.clips : null, takte: lokal ? lokal.takte : null },
    engine: { zeit: engineZeit, clips: engine ? engine.clips : null, takte: engine ? engine.takte : null },
    // Welche Clips sich unterscheiden: Zeit und Zahlen allein liessen zwei Fassungen gleich aussehen.
    unterschied: haken?.unterschied?.(lokalText, engineInhalt) ?? null,
  };
  window.clearTimeout(autoZeitgeber);
  // Der Kopf bleibt „ungesichert“ und sagt, dass eine Wahl offen ist (`zeigeKopf` hängt es an, solange `z.wiederherstellung` steht).
  zeigeKopf('ungesichert');
  meldeStand(`„${z.name}": ungesicherte Arbeit von ${uhrzeit(lokalZeit)} wiederhergestellt — bei der Engine liegt die Fassung von `
    + `${uhrzeit(engineZeit)}. In „Projekte…“ steht die Wahl; die Autosicherung ruht, bis du entschieden hast.`);
  zeigeKonflikt();
}

/** Wie ein Stand in der Vorschau heisst: „6 Clips, 12 Takte“ — oder, dass er sich nicht lesen liess. */
function standZahlen(v) {
  if (v.clips === null) return 'Inhalt nicht lesbar';
  return `${v.clips} Clip${v.clips === 1 ? '' : 's'}, ${v.takte} Takte`;
}

/** Der Kasten der Wiederherstellung: Zeitpunkt und Vorschau beider Fassungen, drei Wege. Er teilt sich den Platz mit dem Konfliktkasten. */
function zeigeWiederherstellungsKasten() {
  const w = z.wiederherstellung;
  el.konflikt.hidden = false;
  el.konflikt.dataset.art = 'wiederherstellung';
  const text = document.createElement('span');
  text.dataset.rolle = 'wiederherstellung-text';
  const unterschied = unterschiedSatz(w.unterschied);
  text.textContent = `„${z.name}": ungesicherte Arbeit von ${uhrzeit(w.lokal.zeit)} wiederhergestellt (${standZahlen(w.lokal)}). `
    + `Bei der Engine liegt die Fassung von ${uhrzeit(w.engine.zeit)} (${standZahlen(w.engine)}). `
    + (unterschied ? `${unterschied} ` : '')
    + 'Die Autosicherung ruht, bis du entschieden hast.';
  const behalten = document.createElement('button');
  behalten.type = 'button';
  behalten.id = 'schnitt-wiederherstellung-behalten';
  behalten.className = 'knopf knopf-still knopf-schmal';
  behalten.textContent = 'Meine Arbeit behalten';
  behalten.setAttribute('aria-label', 'Behält die wiederhergestellte Arbeit — die nächste Sicherung ersetzt die Fassung der Engine');
  behalten.addEventListener('click', () => {
    z.wiederherstellung = null;
    zeigeKopf('ungesichert');
    zeigeKonflikt();
    planeSicherung();
    meldeStand('Deine Arbeit bleibt — die nächste Sicherung ersetzt die Fassung der Engine');
  });
  const laden = document.createElement('button');
  laden.type = 'button';
  laden.id = 'schnitt-wiederherstellung-laden';
  laden.className = 'knopf knopf-still knopf-schmal';
  laden.textContent = 'Gesicherte Fassung laden';
  laden.setAttribute('aria-label', 'Lädt die Fassung der Engine — die wiederhergestellte, ungesicherte Arbeit geht dabei verloren');
  laden.addEventListener('click', () => { void oeffneProjekt(z.name, true); });
  const kopie = document.createElement('button');
  kopie.type = 'button';
  kopie.id = 'schnitt-wiederherstellung-kopie';
  kopie.className = 'knopf knopf-still knopf-schmal';
  kopie.textContent = 'Beide behalten: meine Arbeit als Kopie sichern';
  kopie.setAttribute('aria-label',
    `Sichert die wiederhergestellte Arbeit als neues Projekt „${kopienName(z.name)}". „${z.name}" bleibt, wie es bei der Engine liegt — nichts geht verloren`);
  kopie.addEventListener('click', () => { void sichereKonfliktAlsKopie(); });
  el.konflikt.replaceChildren(text, behalten, laden, kopie);
}

/**
 * Zeigt einen Konflikt und bietet die Auswege an.
 *
 * Drei Knöpfe und drei Sätze. Ein Vergleichsfenster für zwei Schnittflächen wäre ein
 * eigenes Werkzeug; hier steht, was geschehen ist, dass nichts verloren ist, und wie man
 * sich entscheidet.
 */
function zeigeKonflikt() {
  if (!el.konflikt) return;
  // Eine wartende Wiederherstellung zeigt ihren eigenen Kasten; ein Konflikt ist ernster und geht vor.
  if (!z.konflikt && z.wiederherstellung) {
    zeigeWiederherstellungsKasten();
    return;
  }
  // Die Fassung von Rolle oder Bahn.
  if (!z.konflikt && fassungsKopie && fassungsKopie.alt !== z.name) fassungsKopie = null;
  if (!z.konflikt && fassungsKopie) {
    zeigeFassungsKasten();
    return;
  }
  if (!z.konflikt) {
    el.konflikt.hidden = true;
    el.konflikt.replaceChildren();
    delete el.konflikt.dataset.art;
    return;
  }
  delete el.konflikt.dataset.art;
  el.konflikt.hidden = false;
  const text = document.createElement('span');
  text.textContent = `„${z.name}" wurde bei der Engine von anderer Seite geändert. `
    + 'Deine Arbeit steht noch hier und wurde nicht überschrieben. '
    + 'Die Autosicherung ruht, bis du entschieden hast.';
  const durchsetzen = document.createElement('button');
  durchsetzen.type = 'button';
  durchsetzen.className = 'knopf knopf-still knopf-schmal';
  durchsetzen.textContent = 'Meinen Stand durchsetzen';
  durchsetzen.addEventListener('click', () => {
    // Die Revision des fremden Standes übernehmen heisst: „Ich habe ihn zur
    // Kenntnis genommen und schreibe darüber."
    z.revision = z.konflikt?.revision ?? REVISION_UNBEKANNT;
    konfliktWeg(z);
    void sichereJetzt();
  });
  const holen = document.createElement('button');
  holen.type = 'button';
  holen.className = 'knopf knopf-still knopf-schmal';
  holen.textContent = 'Fremden Stand laden';
  holen.setAttribute('aria-label', 'Lädt den Stand der Engine — die eigene ungesicherte Arbeit geht dabei verloren');
  holen.addEventListener('click', () => { void oeffneProjekt(z.name, true); });
  // Beide Fassungen behalten: der einzige Weg, der keine wegwirft.
  const kopie = document.createElement('button');
  kopie.type = 'button';
  kopie.id = 'schnitt-konflikt-kopie';
  kopie.className = 'knopf knopf-still knopf-schmal';
  kopie.textContent = 'Beide behalten: meinen Stand als Kopie sichern';
  kopie.setAttribute('aria-label',
    `Sichert deinen Stand als neues Projekt „${kopienName(z.name)}". „${z.name}" bleibt, wie das andere Fenster es geschrieben hat — nichts geht verloren`);
  kopie.addEventListener('click', () => { void sichereKonfliktAlsKopie(); });
  el.konflikt.replaceChildren(text, durchsetzen, holen, kopie);
}

// ── Der sichtbare Verlauf in der Karte
//
// Eine Liste, chronologisch, ohne zweite Buchführung. Die Engine führt die Historie; hier steht,
// was sie meldet: jeder Schritt mit Nummer, Art und Marke, die gültigen zuerst und dahinter die
// zurückgenommenen — so, wie man sie wieder vorfahren würde.

/** Wie viele Schritte die Karte einzeln nennt — der Rest steht als Zahl da. */
const VERLAUF_ZEILEN = 10;

/** Was die Engine zuletzt über die Historie des offenen Projekts gesagt hat. */
let verlaufStand = verlaufAus(null);

function verlaufKnopf(id, text, beschriftung) {
  const knopf = document.createElement('button');
  knopf.type = 'button';
  knopf.id = id;
  knopf.className = 'knopf knopf-still knopf-schmal';
  knopf.textContent = text;
  knopf.setAttribute('aria-label', beschriftung);
  return knopf;
}

/**
 * Baut den Kasten unter die Projektliste. Er entsteht hier und nicht in `schnitt.html`, wie
 * der Konfliktkasten: Ein Element, das nur diese Datei füllt und liest, darf auch hier entstehen.
 */
function bauVerlaufKasten() {
  if (!el.liste || el.verlauf) return;
  const kasten = document.createElement('section');
  kasten.id = 'schnitt-projekt-verlauf';
  kasten.className = 'schnitt-projekt-verlauf';
  kasten.setAttribute('aria-label', 'Verlauf des offenen Projekts');

  const titel = document.createElement('span');
  titel.className = 'eq-name';
  titel.textContent = 'Verlauf des Projekts';

  const liste = document.createElement('ul');
  liste.id = 'schnitt-projekt-verlauf-liste';
  liste.className = 'schnitt-projekt-liste';

  const knoepfe = document.createElement('div');
  knoepfe.className = 'schnitt-projekt-neu';
  el.verlaufZurueck = verlaufKnopf('schnitt-projekt-zurueck', '↶ Zurücknehmen',
    'Den letzten Schritt des Projekts zurücknehmen — in der Engine, für Fläche, Noten und Automation');
  el.verlaufVor = verlaufKnopf('schnitt-projekt-vor', '↷ Wiederholen',
    'Den zuletzt zurückgenommenen Schritt wieder vorfahren');
  el.verlaufZurueck.addEventListener('click', () => { void verlaufKnopfGeklickt('rueckgaengig'); });
  el.verlaufVor.addEventListener('click', () => { void verlaufKnopfGeklickt('wiederholen'); });
  knoepfe.append(el.verlaufZurueck, el.verlaufVor);

  const hinweis = document.createElement('p');
  hinweis.id = 'schnitt-projekt-verlauf-hinweis';
  hinweis.className = 'karte-hinweis';
  hinweis.setAttribute('role', 'status');

  const konflikt = document.createElement('p');
  konflikt.id = 'schnitt-projekt-verlauf-konflikt';
  konflikt.className = 'schnitt-projekt-konflikt';
  konflikt.setAttribute('role', 'alert');
  konflikt.hidden = true;

  kasten.append(titel, liste, knoepfe, hinweis, konflikt);
  el.liste.insertAdjacentElement('afterend', kasten);
  el.verlauf = kasten;
  el.verlaufListe = liste;
  el.verlaufHinweis = hinweis;
  el.verlaufKonflikt = konflikt;
}

function verlaufZeile(text, zustand, nr) {
  const zeile = document.createElement('li');
  zeile.className = 'schnitt-projekt-zeile';
  zeile.dataset.nr = String(nr ?? '');
  zeile.dataset.zustand = zustand;
  const was = document.createElement('span');
  was.className = 'schnitt-projekt-name';
  was.textContent = text;
  was.title = text;
  const wie = document.createElement('span');
  wie.className = 'schnitt-projekt-zeit';
  wie.textContent = zustand === 'zurueckgenommen' ? 'zurückgenommen' : (zustand === 'gilt' ? 'gilt' : '');
  const leer1 = document.createElement('span');
  const leer2 = document.createElement('span');
  leer1.setAttribute('aria-hidden', 'true');
  leer2.setAttribute('aria-hidden', 'true');
  zeile.append(was, wie, leer1, leer2);
  return zeile;
}

function zeichneVerlauf() {
  if (!el.verlaufListe) return;
  const s = verlaufStand;
  const zeilen = [];
  if (z.name === null) {
    zeilen.push(verlaufZeile('Kein Projekt offen — es gibt noch keinen Verlauf.', '', ''));
  } else if (s.schritte === null) {
    // Eine Engine, die die Liste nicht kennt (oder noch nicht gefragt): die Tiefe allein — und der
    // Grund, wenn der Verlauf nicht beginnen kann (er steht darunter, wo der Satz umbrechen darf).
    zeilen.push(verlaufZeile(s.grund
      ? 'Kein Verlauf möglich — der Grund steht darunter'
      : `${s.rueckgaengig} Schritt${s.rueckgaengig === 1 ? '' : 'e'} zum Zurücknehmen, `
        + `${s.wiederholen} zum Wiederholen`, '', ''));
  } else if (s.schritte.length === 0) {
    // Ein Verlauf, der nicht beginnen kann, sagt warum — „noch kein Schritt" wäre dort eine Lüge.
    zeilen.push(verlaufZeile(s.grund
      ? 'Kein Verlauf möglich — der Grund steht darunter'
      : 'Noch kein Schritt gemerkt — jede gesicherte Änderung erscheint hier.', '', ''));
  } else {
    const sichtbar = s.schritte.slice(-VERLAUF_ZEILEN);
    const aelter = s.rueckgaengig + s.wiederholen - sichtbar.length;
    if (aelter > 0) zeilen.push(verlaufZeile(`… ${aelter} ältere Schritte`, '', ''));
    for (const schritt of sichtbar) zeilen.push(verlaufZeile(verlaufText(schritt), schritt.zustand, schritt.nr));
  }
  el.verlaufListe.replaceChildren(...zeilen);
  el.verlaufListe.dataset.rueckgaengig = String(s.rueckgaengig);
  el.verlaufListe.dataset.wiederholen = String(s.wiederholen);
  el.verlaufListe.dataset.schritte = String(s.schritte ? s.schritte.length : -1);
  const offen = z.name !== null;
  if (el.verlaufZurueck) {
    el.verlaufZurueck.disabled = !offen || s.rueckgaengig <= 0;
    el.verlaufZurueck.setAttribute('aria-label', s.rueckgaengig > 0
      ? `Den letzten Schritt zurücknehmen: ${s.marke}`
      : 'Nichts zurückzunehmen — jede gesicherte Änderung wird ein Schritt');
  }
  if (el.verlaufVor) {
    el.verlaufVor.disabled = !offen || s.wiederholen <= 0;
    el.verlaufVor.setAttribute('aria-label', s.wiederholen > 0
      ? `Wieder vorfahren: ${s.markeVor}`
      : 'Nichts zu wiederholen — es wurde nichts zurückgenommen');
  }
  // Kann der Verlauf nicht beginnen, steht der Grund darunter — im Hinweis, der umbrechen darf (eine
  // Zeile der Liste kürzt). Ein offener Konflikt behält seinen Platz.
  if (offen && s.grund && s.rueckgaengig === 0 && s.wiederholen === 0
    && el.verlaufKonflikt?.hidden !== false) {
    zeigeVerlaufHinweis(`Zurücknehmen geht hier nicht: ${s.grund}`);
  }
}

/** Sagt etwas unter der Liste — als Hinweis oder, bei einem Konflikt, im Warnkasten. */
function zeigeVerlaufHinweis(text, konflikt = false) {
  if (!el.verlaufHinweis || !el.verlaufKonflikt) return;
  el.verlaufHinweis.textContent = konflikt ? '' : text;
  el.verlaufKonflikt.hidden = !konflikt;
  el.verlaufKonflikt.textContent = konflikt ? text : '';
}

/** Holt die Historie des offenen Projekts und zeichnet die Liste neu. */
async function frischeVerlauf() {
  if (z.name !== null) await holeVerlaufStand(z.name);
  zeichneVerlauf();
}

async function verlaufKnopfGeklickt(tat) {
  if (el.verlaufZurueck) el.verlaufZurueck.disabled = true;
  if (el.verlaufVor) el.verlaufVor.disabled = true;
  const r = await verlaufFahren(tat, { entwurf: () => haken?.rolleUngesichert?.() === true });
  zeichneVerlauf();
  const wort = tat === 'wiederholen' ? 'Wiederholt' : 'Zurückgenommen';
  if (r.ok) {
    const flaeche = r.flaeche ? '' : ' — die Fläche wurde nicht ersetzt (siehe Standzeile)';
    zeigeVerlaufHinweis(`${wort}: ${r.schritt}${flaeche}`);
    meldeStand(`${wort}: ${r.schritt}${flaeche}`);
    return;
  }
  // Ein Objekt dieses Schrittes hat jemand anders verändert, oder die Datei steht woanders.
  // Alles andere (Ungesichertes im Weg, nichts da) ist ein Hinweis.
  zeigeVerlaufHinweis(r.satz, r.grund === 'fremd' || r.grund === 'stand');
  meldeStand(r.satz);
}

// ── Die Handlungen ───────────────────────────────────────────────────────

function nameAusFeld() {
  const roh = (el.name?.value ?? '').trim();
  if (!roh) {
    meldeStand('Bitte einen Namen eingeben');
    el.name?.focus();
    return null;
  }
  if (!NAME_MUSTER.test(roh)) {
    meldeStand('Erlaubt sind Buchstaben, Ziffern, Leerzeichen, - und _ (bis 64 Zeichen)');
    el.name?.focus();
    return null;
  }
  return roh;
}

function namensVorschlag() {
  const d = new Date();
  const zwei = (n) => String(n).padStart(2, '0');
  return `Projekt ${d.getFullYear()}-${zwei(d.getMonth() + 1)}-${zwei(d.getDate())} `
    + `${zwei(d.getHours())}-${zwei(d.getMinutes())}`;
}

/**
 * Sichert das Alte, bevor gewechselt wird — und verweigert den Wechsel, wenn das
 * nicht klappt.
 *
 * @returns {boolean} ob weitergegangen werden darf.
 */
async function altesGesichert(schluessel, was) {
  if (!istUngesichert(z)) return true;
  const alt = z.name;
  await sichereJetzt();
  // Der Zustand entscheidet, nicht der Rückgabewert.
  //
  // Wer während des laufenden `PUT` weiterarbeitet, hat danach eine erfolgreiche
  // Antwort und trotzdem ungesicherte Arbeit.
  if (!istUngesichert(z)) return true;
  if (nochmalGeklickt(schluessel)) {
    meldeStand(`„${alt}" bleibt ungesichert — ${was} trotzdem.`);
    return true;
  }
  armiereNochmal(schluessel);
  // Und die Arbeit von eben wird jetzt gesichert. `sichereJetzt` hat den
  // Zeitgeber abgeräumt; ohne dieses Neustellen bliebe sie liegen, und die
  // Verweigerung wäre eine Sackgasse statt einer Bitte um einen Moment.
  planeSicherung();
  meldeStand(z.konflikt
    ? `„${alt}": bei der Engine liegt ein anderer Stand — erst in der Projektkarte `
      + `entscheiden. Noch einmal klicken wechselt trotzdem und verwirft die eigene Arbeit.`
    : `„${alt}" ist noch nicht ganz gesichert — während des Sicherns kam neue Arbeit `
      + `dazu (oder die Engine hat abgelehnt). Sie wird gerade abgelegt; gleich nochmal auf `
      + `${was === 'ein neues Projekt anzulegen' ? '„Neues Projekt"' : '„Öffnen"'} klicken. `
      + `Sofort noch einmal klicken wechselt trotzdem.`);
  return false;
}

/**
 * Öffnet ein Projekt.
 *
 * Jede Antwort wird gegen die Absicht gehalten: Öffnen B, dann C, und die
 * Antworten kommen als C-dann-B. Es gilt die letzte Absicht, nicht die letzte
 * Antwort.
 */
async function oeffneProjekt(name, verwerfen = false, uebungsBasis = null) {
  if (!name) return false;
  if (uebungsBasis && !uebungsStandGleich(uebungsBasis, uebungsProjektStand())) return false;
  if (!uebungsBasis && !verwerfen && !(await altesGesichert(`oeffnen:${name}`, `„${name}" zu öffnen`))) return;
  const id = beginneAbsicht(z, name);
  try {
    const { inhalt, revision } = await holeProjekt(name);
    if (!absichtGilt(z, id)) return false;
    // Die Übung darf während des GET entstandene Arbeit nicht durch ihre Kopie ersetzen.
    if (uebungsBasis && !uebungsStandGleich({ ...uebungsBasis, absicht: id }, uebungsProjektStand())) return false;
    if (!ohneMarke(() => haken.setzeText(inhalt))) {
      meldeStand(`„${name}" ist keine Schnittdatei`);
      return;
    }
    if (uebernimm(z, id, name, revision) !== 'ok') return;
    merkeZeit(false);
    merkeNamen();
    merkeInhaltsQuelle();
    merkeGesichertenStand(haken.holeText());
    fehlend.clear();
    const eintrag = liste.find((p) => p.name === name);
    // Die bestätigte Dokumentöffnung bleibt im Projektkopf; Live-PCM meldet seinen eigenen Stand.
    zeigeKopf(`geöffnet · gesichert ${uhrzeit(eintrag?.zeit_ms)}`);
    meldeStand(`Projekt „${name}" geöffnet`);
    zeigeKonflikt();
    zeichneListe();
    // Der Verlauf gehört zu einem Projekt: Das vorige gilt hier nicht, das neue steht bei der Engine.
    verlaufStand = verlaufAus(null);
    zeigeVerlaufHinweis('');
    void frischeVerlauf();
    return true;
  } catch (e) {
    if (!absichtGilt(z, id)) return;
    meldeStand(`„${name}" liess sich nicht öffnen: ${e.message}`);
  }
}

/**
 * Was gelöscht ist, mit dem Weg zurück. Es steht unter der Liste: Darüber schöbe es die Zeilen nach unten, und der
 * nächste Klick träfe ein anderes Projekt.
 */
function zeigeGeloeschte() {
  if (!el.liste) return;
  if (!el.geloescht) {
    el.geloescht = document.createElement('div');
    el.geloescht.className = 'schnitt-projekt-geloescht';
    el.geloescht.setAttribute('role', 'status');
    el.liste.insertAdjacentElement('afterend', el.geloescht);
  }
  const gezeigt = geloeschteAlle ? geloeschte : geloeschte.slice(0, 3);
  el.geloescht.dataset.alle = geloeschteAlle;
  el.geloescht.replaceChildren(...gezeigt.map((g) => {
    const zeile = document.createElement('p');
    const text = document.createElement('span');
    text.textContent = g.satz ?? `„${g.name}“ gelöscht${g.zeit ? `, ${tagUndUhr(g.zeit)}` : ''}`;
    zeile.append(text);
    if (g.kennung) {
      const knopf = document.createElement('button');
      knopf.type = 'button';
      knopf.className = 'knopf knopf-still knopf-schmal';
      knopf.textContent = 'Zurückholen';
      knopf.addEventListener('click', () => { knopf.disabled = true; void holeZurueck(g); });
      zeile.append(knopf);
    }
    return zeile;
  }));
  const rest = geloeschte.length - gezeigt.length;
  if (!rest) return;
  const alle = document.createElement('button');
  alle.type = 'button';
  alle.className = 'knopf knopf-still knopf-schmal';
  alle.textContent = `${rest} weitere gelöschte`;
  alle.addEventListener('click', () => {
    geloeschteAlle = true;
    zeigeGeloeschte();
    // Der Knopf ist damit fort; weiter geht es an der ersten Zeile, die er gebracht hat.
    el.geloescht.children?.[3]?.lastElementChild?.focus();
  });
  el.geloescht.append(alle);
}

async function holeZurueck(g) {
  try {
    const name = await bringZurueck(g.kennung);
    if (name === g.name) geloeschte = geloeschte.filter((x) => x !== g);
    else Object.assign(g, { kennung: null, satz: `„${g.name}“ heißt jetzt „${name}“, der Name war vergeben` });
    meldeStand(`Projekt „${name}“ zurückgeholt`);
  } catch (e) {
    g.satz = `„${g.name}“ kam nicht zurück: ${e.message}`;
  }
  zeigeGeloeschte();
  await frischeListe();
}

async function loescheProjekt(name) {
  let kennung;
  try {
    kennung = await nimmWeg(name);
  } catch (e) {
    meldeStand(`„${name}" liess sich nicht löschen: ${e.message}`);
    return;
  }
  if (z.name === name) {
    // Die Fläche bleibt stehen — gelöscht ist die Ablage, nicht die Arbeit.
    merkeZeit(false);
    vergiss(z);
    merkeNamen();
    merkeInhaltsQuelle();
    zeigeKopf('');
    zeigeKonflikt();
    // Was gelöscht ist, hat keinen Verlauf mehr (die Engine vergisst ihn mit der Datei).
    verlaufStand = verlaufAus(null);
    zeigeVerlaufHinweis('');
    zeichneVerlauf();
  }
  geloeschte = [{ name, kennung }, ...geloeschte];
  zeigeGeloeschte();
  meldeStand(`Projekt „${name}" gelöscht`);
  await frischeListe();
}

/** Die Übung hält die vollständige Projektfassung fest, einschließlich nicht sichtbarer Inhalte. */
function uebungsProjektStand() {
  return { ...projektStand(), absicht: z.absicht, ungesichert: istUngesichert(z), rolleUngesichert: !!haken?.rolleUngesichert?.() };
}
let uebungKopiert = false;
export async function erstelleProjektUebung(art) {
  if (uebungKopiert) return { ok: false, grund: 'Die Übungskopie wird bereits vorbereitet.' };
  uebungKopiert = true;
  try {
    const ergebnis = await erstelleUebung(art, {
      stand: uebungsProjektStand,
      sichern: sichereJetzt,
      lesen: name => holeProjekt(name, 'kanonisch'),
      namen: async () => (await holeListe()).map(p => p.name),
      schreiben: (name, inhalt, erwartet) => reiheFuer(name).lauf(ausweis => {
        ausweis.erwartet = erwartet;
        return legeAb(name, inhalt, erwartet, ausweis.signal, 'kanonisch');
      }),
      oeffnen: (name, basis) => oeffneProjekt(name, false, basis),
    });
    meldeStand(ergebnis.ok ? 'Übungskopie „' + ergebnis.kopie + '“ geöffnet. Das Ausgangsprojekt bleibt erhalten.' : ergebnis.grund);
    if (ergebnis.kopie) void frischeListe();
    return ergebnis;
  } finally { uebungKopiert = false; }
}

/** Vor Medienoperationen muss die tatsächlich offene Arbeit bestätigt gesichert sein. */
async function paketSichererStand(benannt) {
  const vor = uebungsProjektStand();
  if (z.konflikt || z.wiederherstellung) throw Error('Zuerst den offenen Projektkonflikt oder die Wiederherstellung entscheiden.');
  if (vor.rolleUngesichert) throw Error('Die offenen Noten zuerst im Projekt sichern.');
  if (!vor.name) {
    let leer = false;
    try { const d = JSON.parse(haken.holeText()); leer = Array.isArray(d.clips) && d.clips.length === 0; } catch {}
    if (benannt || vor.ungesichert || vor.nr > 0 || !leer) throw Error('Die offene Fläche zuerst unter einem Projektnamen sichern.');
    return vor;
  }
  if (vor.ungesichert) await sichereJetzt();
  const basis = uebungsProjektStand();
  if (basis.name !== vor.name || basis.absicht !== vor.absicht || basis.ungesichert || basis.rolleUngesichert || !basis.revision || basis.revision === REVISION_UNBEKANNT) {
    throw Error('Das offene Projekt ist noch nicht bestätigt gesichert oder wurde gewechselt. Bitte erneut versuchen.');
  }
  return basis;
}
async function paketFrage(aktion, werte) {
  const routen = {
    vorbereiten: ['GET', '/projekt-paket/vorbereiten'], kopieren: ['POST', '/projekt-paket'],
    status: ['GET', '/projekt-paket/status'], abbrechen: ['POST', '/projekt-paket/abbrechen'],
    oeffnen: ['POST', '/projekt-paket/oeffnen'],
  };
  const route = routen[aktion];
  if (!route) throw Error('Unbekannte Paketaktion.');
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 30000);
  try {
    const q = new URLSearchParams({ token: token(), ...werte });
    const r = await fetch(route[1] + '?' + q, { method: route[0], signal: controller.signal });
    const roh = await r.text();
    let daten = null; try { daten = JSON.parse(roh); } catch {}
    if (!r.ok) { const e = Error(daten?.message || daten?.fehler || roh || 'Paket: HTTP ' + r.status); e.abgelehnt = true; throw e; }
    if (aktion === 'oeffnen' && r.status === 201) void frischeListe();
    return { code: r.status, daten };
  } catch (e) {
    if (e.name === 'AbortError') throw Error('Die Engine hat nicht rechtzeitig geantwortet. Der Abschluss ist unbekannt.');
    throw e;
  } finally { clearTimeout(timer); }
}

/** „Neues Projekt": das Alte sichern, die Fläche leeren, benennen. */
async function neuesProjekt() {
  const name = nameAusFeld();
  if (!name) return;
  if (liste.some((p) => p.name === name)) {
    meldeStand(`„${name}" gibt es schon — anderen Namen wählen oder öffnen`);
    return;
  }
  if (!(await altesGesichert(`neu:${name}`, 'ein neues Projekt anzulegen'))) return;
  // Erst den alten Namen loslassen, dann leeren. Andersherum bekäme das
  // alte Projekt eine Änderungsmarke auf die leere Fläche und würde zwei
  // Sekunden später als leer zurückgeschrieben — die Arbeit wäre weg, und
  // zwar durch die Funktion, die sie retten soll.
  merkeZeit(false);
  // `vergiss` zuerst, dann die Absicht. Andersherum verwürfe `vergiss` die
  // eigene Absicht.
  vergiss(z);
  ohneMarke(() => haken.leere());
  fehlend.clear();
  const id = beginneAbsicht(z, name);
  if (!nenne(z, id, name)) return;
  // Die Datei darf es noch nicht geben — legt ein anderes Fenster sie
  // in der Zwischenzeit an, sagt die Engine 409 statt still zu überschreiben.
  z.revision = REVISION_UNBEKANNT;
  merkeNamen();
  merkeInhaltsQuelle();
  verlaufStand = verlaufAus(null);
  zeigeVerlaufHinweis('');
  zeichneVerlauf();
  if (await sichereJetzt()) {
    meldeStand(`Neues Projekt „${name}" — leere Fläche, gesichert`);
    if (el.name) el.name.value = namensVorschlag();
    zeichneListe();
  }
}

/**
 * „Sichern als…": die Fläche, wie sie ist, unter einem neuen Namen.
 *
 * Der erste Versuch geht mit „das darf es noch nicht geben" hinaus; liegt dort etwas, sagt die Engine 409, und erst der
 * zweite Klick auf denselben Namen schreibt darüber.
 *
 * @param {string|null} [satz] was die Standzeile nach dem Erfolg sagt, statt des gewohnten Satzes
 */
async function sichernAls(vorgabe = null, satz = null) {
  const name = vorgabe ?? nameAusFeld();
  if (!name) return;
  const ueberschreiben = vorgabe === null && nochmalGeklickt(`als:${name}`);
  const id = beginneAbsicht(z, name);
  if (!nenne(z, id, name)) return;
  z.revision = ueberschreiben && alsFremdeRevision
    ? alsFremdeRevision
    : REVISION_UNBEKANNT;
  alsFremdeRevision = null;
  merkeNamen();
  merkeInhaltsQuelle();
  // Unter einem neuen Namen beginnt ein neuer Verlauf (die Historie hängt am Namen).
  verlaufStand = verlaufAus(null);
  zeigeVerlaufHinweis('');
  if (await sichereJetzt()) {
    // Ein Satz kann eine Funktion sein: Er kennt dann schon die Antwort der Engine (die Vorlage der Kopie).
    meldeStand((typeof satz === 'function' ? satz() : satz) ?? `Gesichert als „${name}" bei der Engine`);
    if (el.name) el.name.value = namensVorschlag();
    zeichneListe();
    return;
  }
  if (z.konflikt) {
    alsFremdeRevision = z.konflikt.revision ?? null;
    konfliktWeg(z);
    zeigeKonflikt();
    zeigeKopf('ungesichert');
    // Ein fertiger Name wird nie überschrieben: kein zweiter Klick, der es erlaubt.
    if (vorgabe === null) armiereNochmal(`als:${name}`);
    meldeStand(vorgabe === null
      ? `„${name}" gibt es schon bei der Engine. Noch einmal auf „Sichern als…" klicken `
        + 'schreibt darüber; ein anderer Name lässt beide stehen.'
      : `„${name}" gibt es inzwischen bei der Engine — die Kopie wurde nicht geschrieben und nichts überschrieben. `
        + 'Dein Stand steht hier und ist nicht gesichert: „Sichern als…" mit einem anderen Namen rettet ihn.');
  }
}

// ── Der Start ────────────────────────────────────────────────────────────

/**
 * 1. Steht kein Name im `localStorage`, ist kein Projekt offen.
 * 2. Kennt die Engine den Namen und ist die ungesicherte Arbeit neuer als die Datei, gewinnt die
 *    ungesicherte Arbeit. Ohne Dialog: Wer beim Schneiden den Strom verliert, soll seine Arbeit
 *    vorfinden, keine Frage.
 */
async function starte() {
  let name = null;
  try { name = projektFensterSpeicher.getItem(NAME_SCHLUESSEL); } catch { name = null; }
  if (!name) {
    zeigeKopf('');
    merkeInhaltsQuelle();
    return;
  }
  const id = beginneAbsicht(z, name, true);
  try {
    liste = await holeListe();
    listenFehler = null;
  } catch (e) {
    if (!absichtGilt(z, id)) return;
    z.name = name;
    // Ohne Liste ist kein Stand bekannt — also nichts überschreiben.
    z.revision = REVISION_UNBEKANNT;
    z.gesichertNr = z.aenderungsNr - (leseZeit(name) > 0 ? 1 : 0);
    listenFehler = `Die Engine antwortet nicht (${e.message}).`;
    zeigeKopf(istUngesichert(z) ? 'ungesichert · Engine nicht erreichbar' : 'Engine nicht erreichbar');
    return;
  }
  if (!absichtGilt(z, id)) return;
  const eintrag = liste.find((p) => p.name === name);
  const lokal = leseZeit(name);
  if (!eintrag) {
    z.name = name;
    z.revision = REVISION_UNBEKANNT;
    z.gesichertNr = z.aenderungsNr - 1;
    merkeInhaltsQuelle();
    zeigeKopf('ungesichert');
    meldeStand(`„${name}" liegt nicht bei der Engine — die Fläche ist noch da, „Sichern als…" legt sie ab`);
    return;
  }
  // Eigene ungesicherte Arbeit bleibt auch dann erhalten, wenn ein Nachbar spaeter
  // gesichert hat. Die bestehende Wiederherstellungswahl zeigt beide Fassungen.
  if (lokal > 0) {
    z.name = name;
    z.gesichertNr = z.aenderungsNr - 1;
    merkeInhaltsQuelle();
    zeigeKopf('ungesichert');
    meldeStand(`„${name}": ungesicherte Arbeit von ${uhrzeit(lokal)} wiederhergestellt`);
    // Die Revision trotzdem holen. Die gerettete Arbeit soll den Stand bei der
    // Engine überschreiben — aber wissentlich.
    try {
      const { inhalt, revision } = await holeProjekt(name);
      if (absichtGilt(z, id) && z.name === name) {
        z.revision = revision ?? REVISION_UNBEKANNT;
        // Die Wahl statt des stillen Gewinnens: Die Fassung der Engine ist jetzt bekannt — mit ihr geht der Zeitpunkt und eine
        // Vorschau beider Fassungen an die Projektkarte.
        zeigeWiederherstellung(inhalt, lokal, eintrag.zeit_ms || 0);
      }
    } catch {
      // Auch hier gilt: nicht wissen heisst nicht überschreiben. Die erste
      // Sicherung fragt dann, statt einen fremden Stand wegzuschreiben.
      if (absichtGilt(z, id) && z.name === name) z.revision = REVISION_UNBEKANNT;
    }
    // Das Projekt ist bekannt: Die Rolle (wenn ihre Klappe offen ist) holt ihre Noten (siehe unten).
    if (absichtGilt(z, id) && z.name === name) void haken?.projektBereit?.();
    return;
  }
  try {
    const { inhalt, revision } = await holeProjekt(name);
    if (!absichtGilt(z, id)) return;
    if (z.aenderungsNr !== z.absichtNr) {
      // Der Stand der Engine wird nicht angewandt.
      z.name = name;
      // Die Revision wird trotzdem behalten. Verworfen wird der Inhalt, nicht das
      // Wissen, worauf er sass.
      z.revision = revision ?? REVISION_UNBEKANNT;
      z.gesichertNr = z.aenderungsNr - 1;
      merkeInhaltsQuelle();
      zeigeKopf('ungesichert');
      meldeStand(`„${name}": die Fläche wurde inzwischen bearbeitet — der Stand von der Engine wurde NICHT geladen`);
      return;
    }
    const gelesen = ohneMarke(() => haken.setzeText(inhalt));
    if (uebernimm(z, id, name, revision) !== 'ok') return;
    if (gelesen) {
      merkeZeit(false);
      merkeInhaltsQuelle();
      merkeGesichertenStand(haken.holeText());
      // Erfolgreicher GET und angenommene Fläche bestätigen das Öffnen, unabhängig vom Audiostand.
      zeigeKopf(`geöffnet · gesichert ${uhrzeit(eintrag.zeit_ms)}`);
      meldeStand(`Projekt „${name}" geöffnet — ${liste.length} bei der Engine`);
      // Die Engine führt ihre Historie über das Neuladen der Seite hinweg weiter: Rolle und Bahn
      // sollen ihre Knöpfe gleich auf den richtigen Stand stellen.
      void holeVerlaufStand(name);
      // Und die Rolle holt ihre Noten, wenn ihre Klappe schon offen ist: Ihr Aufklappen holt, aber eine
      // Klappe, die der letzte Besuch offen liess, klappt beim Laden nicht auf.
      void haken?.projektBereit?.();
    } else {
      z.gesichertNr = z.aenderungsNr - 1;
      zeigeKopf('ungesichert');
      meldeStand(`„${name}" ist keine Schnittdatei — die Fläche bleibt, wie sie war`);
    }
  } catch (e) {
    if (!absichtGilt(z, id)) return;
    z.name = name;
    // Das Laden ist gescheitert — welcher Stand dort liegt, weiss niemand.
    z.revision = REVISION_UNBEKANNT;
    z.gesichertNr = z.aenderungsNr - 1;
    zeigeKopf('ungesichert');
    meldeStand(`„${name}" liess sich nicht laden: ${e.message}`);
  }
}

/**
 * Hängt die Karte, den Knopf und die Autosicherung ein.
 *
 * @param {{holeText: () => string, setzeText: (roh: string) => boolean, leere: () => void, neuZeichnen: (pfad: string) => void, clipPfade: ()
 *   => string[], melde: (text: string) => void, flaecheNeuLaden?: (name: string, wort: string, ausweis: object, optionen?: {meldeErfolg?:
 *   boolean, behalteBahnen?: boolean, behalteAuswahl?: boolean}) => Promise<boolean>, nachVerlauf?: () => Promise<void>, rolleUngesichert?:
 *   () => boolean, projektBereit?: () => Promise<void>, vorschau?: (roh: string) => ({clips: number, takte: string}|null)}} h
 *   `flaecheNeuLaden`, `nachVerlauf`, `rolleUngesichert` und `projektBereit` gehören zum Verlauf der Engine: die Fläche nach einem Schritt
 *   mit Ausweis neu laden, Rolle und Bahn ihr Bild neu lesen lassen, fragen, ob die Rolle ungesicherte Noten hält, und der Rolle sagen, dass
 *   das Projekt beim Laden der Seite bekannt geworden ist. Ohne sie läuft der Verlauf ohne den Teil. `vorschau` zählt, was ein Text an Fläche
 *   trägt (Clips, Takte als Text), oder `null` — für die Wahl der Wiederherstellung.
 */
export function ruesteProjekte(h) {
  haken = h;
  // Wie eine Reihe nach einem abgelaufenen Auftrag den Stand klärt, bevor der nächste läuft.
  meldeReihenAbgleichAn();
  el.knopf = document.getElementById('schnitt-projekt-knopf');
  el.stand = document.getElementById('schnitt-projekt-stand');
  el.offen = document.getElementById('schnitt-projekt-offen');
  el.schirm = document.getElementById('schnitt-projekt-schirm');
  el.schliessen = document.getElementById('schnitt-projekt-schliessen');
  el.liste = document.getElementById('schnitt-projekt-liste');
  el.hinweis = document.getElementById('schnitt-projekt-hinweis');
  el.fehlen = document.getElementById('schnitt-projekt-fehlen');
  el.name = document.getElementById('schnitt-projekt-name');
  el.neu = document.getElementById('schnitt-projekt-neu');
  el.alsSichern = document.getElementById('schnitt-projekt-als');

  // Der Konfliktkasten entsteht hier und nicht in `schnitt.html`. Er ist fast
  // immer leer, und die Karte baut ihre Zeilen ohnehin im Code.
  if (el.hinweis && !el.konflikt) {
    const kasten = document.createElement('p');
    kasten.id = 'schnitt-projekt-konflikt';
    kasten.className = 'schnitt-projekt-konflikt';
    kasten.hidden = true;
    kasten.setAttribute('role', 'status');
    el.hinweis.insertAdjacentElement('afterend', kasten);
    el.konflikt = kasten;
  }
  // Der Verlauf des Projekts: ein Kasten unter der Liste, gespeist von den Antworten der Engine.
  bauVerlaufKasten();
  ruesteProjektPaket({
    karte: el.schirm?.querySelector('.kuerzel-karte'), frage: paketFrage, sichern: paketSichererStand,
    stand: uebungsProjektStand, oeffnen: (name, basis) => oeffneProjekt(name, false, basis),
  });
  beobachteVerlauf((stand, name) => {
    // Die Antwort eines anderen Projekts gehört nicht hierher (sie kann spät eintreffen).
    if (name !== null && name !== z.name) return;
    const grund = stand.bearbeitung === 'unbekannt'
      ? stand.grund
      : (stand.bearbeitung !== '' ? '' : verlaufStand.grund);
    verlaufStand = { ...stand, grund };
    // Die Rückgängig-Aktion der Fläche zeigt den Schritt, den sie zurücknähme: Jede Antwort der Engine, die die Tiefe ändert —
    // eine Sicherung, ein Schritt, ein Neuladen —, frischt Knopf und Name im Band, auch bei geschlossener Karte. Und weil die
    // Quittung einer Sicherung kommt, wenn die Fläche gesichert ist, wechselt „ausstehend“ hier zu „gesichert“.
    haken?.verlaufGeaendert?.();
    if (!karteOffen()) return;
    // Die Quittung eines Schreibens bringt die Tiefe mit, nicht die Liste (bei einer Bahn, die mit jedem
    // Punkt schreibt, wären es hundert Einträge je Antwort): Ist die Karte offen, holt sie die Liste.
    // Nur nach einer Quittung (sie trägt `bearbeitung`): Die Antwort auf das Holen selbst hat keine,
    // und eine Engine ohne Liste ließe die Karte sonst endlos nachfragen.
    if (stand.schritte === null && stand.bearbeitung !== '') void frischeVerlauf();
    else zeichneVerlauf();
  });
  // Ein Reconnect ist eine neue Sitzung.
  beobachteSitzung(({ erneuert, uebernommen }) => {
    if (!erneuert || !z.name) return;
    if (!uebernommen) meldeStand('Die Verbindung zur Engine wurde erneuert — der Verlauf dieses Fensters beginnt neu '
      + '(die bisherigen Schritte bleiben in der Datei)');
    void holeVerlaufStand(z.name);
  });
  zeichneVerlauf();

  if (el.name) el.name.value = namensVorschlag();
  el.knopf?.addEventListener('click', () => schalteKarte(true));
  el.schliessen?.addEventListener('click', () => schalteKarte(false));
  el.neu?.addEventListener('click', () => { void neuesProjekt(); });
  el.alsSichern?.addEventListener('click', () => { void sichernAls(); });
  el.name?.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') { e.preventDefault(); void sichernAls(); }
  });
  // Esc schliesst — dieselbe Taste wie bei der Kürzelkarte.
  //
  // In der Capture-Phase.
  document.addEventListener('keydown', (e) => {
    if (!karteOffen()) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      schalteKarte(false);
      return;
    }
    // Felder und Knöpfe behalten ihre Tasten — dieselbe Grenze wie drüben.
    const ziel = e.target;
    if (ziel instanceof HTMLInputElement || ziel instanceof HTMLButtonElement) return;
    if (e.key === ' ' || e.code === 'Space' || e.key === '?') e.preventDefault();
  }, true);
  // Wer die Seite schliesst, während etwas aussteht, hinterlässt eine Marke. Ein
  // `fetch` im `pagehide` wird abgebrochen, und `sendBeacon` kann nur POST — die
  // Route nimmt PUT.
  window.addEventListener('pagehide', () => {
    if (istUngesichert(z)) merkeZeit(true, false);
  });

  ruesteSchnittEinstieg({ kopie: erstelleProjektUebung, projektName, projektkarte: () => schalteKarte(true) });
  zeigeKopf('');
  void starte();
}
