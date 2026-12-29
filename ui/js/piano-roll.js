import { rolleAusMuster, notenWunsch, pruefeNotenQuelle, patternVorhoerFenster, patternVorhoerWunsch } from './piano-roll-quelle.js';
import {zeitBeats,zeitAusBeats} from './schnitt-ebenen-modell.js';
import { tonartName, tonhoeheName } from './tonart.js';
/**
 * Was hier steht: ein Notenmodell ohne DOM, ein Canvas, der es zeichnet,
 * die Gesten darauf, und der Weg vom gezeichneten Ton bis in die
 * Ereignisleitung der Engine.
 *
 * Wofür es diese Datei gibt: Hier können an derselben Stelle zwei verschiedene
 * Töne liegen; das Sequenzer-Raster hat nur eine Tonhöhe je Zelle.
 */

import {
  leeren as auswahlLeer, klick as auswahlKlick, marquee as auswahlMarquee,
  beschneiden as auswahlBeschneiden,
} from './schnitt-auswahl.js';
import { ziehe } from './ziehen.js';
import {
  DECK_KUERZEL, deckName, seqNoteAn, seqNoteAus, NOTE_MIN, NOTE_MAX,
} from './protocol.js';
// Der Stand dieser Rolle und ihr Schreibweg: dieselbe reine Rechnung wie für die Fläche — kein DOM,
// in Node durchgespielt. `geaendert` und `ungesichert` tragen hier andere Namen, weil die Rolle
// eigene Funktionen gleichen Namens hat.
import {
  neuerZustand, geaendert as zustandGeaendert, ungesichert as zustandUngesichert,
  beginneAbsicht, uebernimm, beginneSicherung, sicherungFertig, holenErlaubt,
  reiheFuer, beobachteVerlauf, meldeVerlauf, verlaufAus, sitzungsTeil, beginneVerlaufFrage,
} from './projekt-zustand.js';

// ── Das Raster ────────────────────────────────────────────────────────
//
// Die Zahlen sind keine Wahl, sondern die des Modells: Ein Sechzehntel ist
// bei 960 PPQ genau 240 Ticks, ein Takt 3840 — dieselben Zahlen, mit denen
// `projekt/migration.rs` jedes migrierte 16-Schritt-Muster schreibt.

/** So viele Sechzehntel zeigt die Rolle — ein Takt. */
export const SCHRITTE = 16;

/** Ticks je Sechzehntel bei 960 PPQ. */
export const TICKS_JE_SCHRITT = 240;

/** Die Länge des Musters in Ticks. */
export const TAKT_TICKS = SCHRITTE * TICKS_JE_SCHRITT;

/** Die unterste Tonhöhe des Vorgabe-Ausschnitts: C3 (60 ist das C4). */
export const PITCH_UNTEN = 48;

/** Wie viele Halbtöne der Ausschnitt zeigt — zwei Oktaven. */
export const PITCH_ANZAHL = 24;

/**
 * Der ganze Umfang, in dem eine Note liegen darf.
 *
 * Die Zahlen sind die der Engine: `validation.rs`, `fn note` weist `pitch > 127`
 * ab und kennt keine untere Schranke ausser 0.
 */
export const PITCH_MIN = 0;
export const PITCH_MAX = 127;

/** Womit eine frisch gesetzte Note anschlägt. */
export const VELOCITY_VORGABE = 100;

// ── Die Geometrie ─────────────────────────────────────────────────────
//
// Sie steht hier oben und nicht unten im Browserteil, weil der Ausschnitt mit ihr
// rechnet und `node --test` das ohne Browser durchspielen soll.

/** Die Breite der Klaviatur links, in CSS-Pixeln. */
export const KLAVIATUR_PX = 56;

/** Die Höhe einer Notenzeile. Sie zoomt nicht — 24 Zeilen sind 24 Zeilen. */
export const ZEILE_PX = 12;

/** Die Höhe der Taktleiste über dem Raster. */
export const LINEAL_PX = 18;

/** Wie breit das Raster ist — das Bild ohne die Klaviatur. */
export const RASTER_PX = 544;

/** Die Masse des Bildes. Sie ändern sich beim Zoomen nicht. */
export const BREITE = KLAVIATUR_PX + RASTER_PX;
export const HOEHE = LINEAL_PX + PITCH_ANZAHL * ZEILE_PX;

/**
 * Der Massstab — in derselben Einheit und unter demselben Namen wie die
 * Fläche: `--takt`, Pixel je Takt.
 *
 * `schnitt.js` setzt `--takt` am `body`; die Rolle setzt dieselbe Variable
 * an ihrer eigenen Klappe und überschattet sie damit für ihren Teilbaum.
 * Zwei Vorteile, und beide sind der Grund für den Namen: Ein Wert von hier
 * ist ohne Umrechnung einer von dort — Rolle und Zeitachse können
 * denselben Massstab zeigen —, und der Vorgabewert steht im CSS und nicht
 * im Code (`schnitt.css`, `.piano-roll { --takt: 544px }`).
 */
export const TAKT_PX_VORGABE = 544;

/** 8 px je Sechzehntel — darunter ist ein Sechzehntel ein Strich. */
export const TAKT_PX_MIN = 128;

/** 120 px je Sechzehntel — darüber passt kein halber Takt mehr ins Bild. */
export const TAKT_PX_MAX = 1920;

/** Ein Rad-Tick mit Strg. Grösser als die 1,15 der Fläche: hier sind es
 *  nur 544 px Raster, und drei Ticks sollen sichtbar etwas tun. */
export const ZOOM_SCHRITT = 1.25;

/** Der Name des Instruments, das die Spur der Rolle bekommt. */
const KLANG = 'bass';

function klemme(wert, min, max) {
  const z = Number(wert);
  if (!Number.isFinite(z)) return min;
  return Math.min(max, Math.max(min, z));
}

/**
 * Wie eine Note heisst: C3, Cis3, D3 … in der Schreibweise des offenen Stücks (As
 * in f-Moll, Gis in E-Dur). Die Namen stehen in `tonart.js`, hier gibt es keine
 * zweite Liste.
 */
export { tonhoeheName as notenName };
/** Im Schnitt gilt die eigene Skalenhilfe, nicht die Tonart des Studios. */
function notenText(pitch) {
  return tonhoeheName(pitch, skalaTon < 0 ? null : { grundton: skalaTon, leiter: skalaArt });
}

/** Ob eine Tonhöhe eine schwarze Taste ist. */
export function schwarzeTaste(pitch) {
  return [1, 3, 6, 8, 10].includes(((Math.round(pitch) % 12) + 12) % 12);
}

/**
 * Ob eine Stelle im Muster liegt.
 */
function imBereich(schritt, pitch, schritte = SCHRITTE, frei = false) {
  return (frei ? Number.isFinite(schritt) : Number.isInteger(schritt)) && schritt >= 0 && schritt < schritte
    && Number.isInteger(pitch) && pitch >= PITCH_MIN && pitch <= PITCH_MAX;
}

// ── Das Modell ────────────────────────────────────────────────────────
//
// Eine Rolle ist `{ noten, zaehler }`. Jede Funktion gibt eine neue Rolle
// zurück und verändert die alte nicht — so hat ein abgebrochener Zug seinen
// Rückweg, ohne dass irgendwo eine Kopie von Hand entsteht.

/** Eine leere Rolle. */
export function neueRolle() {
  return { noten: [], zaehler: 0 };
}

/**
 * Die Note, die an dieser Stelle liegt — oder `null`.
 *
 * Wer auf einen Stapel klickt, meint die, die er sieht.
 */
export function noteBei(rolle, schritt, pitch) {
  for (let i = rolle.noten.length - 1; i >= 0; i -= 1) {
    const n = rolle.noten[i];
    if (n.pitch === pitch && schritt >= n.schritt && schritt < n.schritt + n.dauer) return n;
  }
  return null;
}

/**
 * Wie lang eine Note an dieser Stelle höchstens werden kann.
 */
export function rollenSchritte(r) { return Number.isFinite(r?.schritte) && r.schritte > 0 ? r.schritte : SCHRITTE; }
function hoechsteDauer(schritt, r) {
  return rollenSchritte(r) - schritt;
}

/**
 * Setzt eine Note — auch dann, wenn an der Stelle schon eine liegt.
 *
 * Das Entfernen läuft über [`entfernen`] und nicht über ein Umschalten an
 * derselben Stelle: Eine Note ist ein Gegenstand mit Dauer, und ihr linkes
 * Sechzehntel ist nicht dasselbe wie sie.
 */
export function setzen(rolle, schritt, pitch, dauer = 1, velocity = VELOCITY_VORGABE) {
  if (!imBereich(schritt, pitch, rollenSchritte(rolle), !!rolle.ppq) || (rolle.ppq && !rolle.trackId)) return rolle;
  const zaehler = rolle.zaehler + 1;
  const note = {
    id: rolle.idBasis ? `${rolle.idBasis}:${zaehler}` : `n${zaehler}`,
    ...(rolle.trackId ? {trackId:rolle.trackId} : {}),
    schritt,
    pitch,
    dauer: klemme(Math.round(dauer), 1, hoechsteDauer(schritt, rolle)),
    velocity: klemme(Math.round(velocity), 1, 127),
  };
  return { ...rolle, noten: [...rolle.noten, note], zaehler };
}

/**
 * Nimmt Noten weg — eine Menge, nicht eine einzelne.
 *
 * Eine zweite Funktion für den Einzelfall wäre dieselbe Sache zweimal; wer eine
 * Note meint, reicht ein Feld mit einer.
 */
export function entfernen(rolle, ids) {
  const menge = new Set(Array.isArray(ids) ? ids : [ids]);
  const noten = rolle.noten.filter((n) => !menge.has(n.id));
  if (noten.length === rolle.noten.length) return rolle;
  return { ...rolle, noten, zaehler: rolle.zaehler };
}

/**
 * Ändert die Dauer von Noten um denselben Betrag.
 *
 * Der Zug an der rechten Kante zieht damit die ganze Auswahl gleich lang
 * länger, statt alle auf dieselbe Dauer zu bringen: Ein Akkord aus einer
 * Viertel und einer Achtel bleibt beim Ziehen ein Akkord aus einer Viertel
 * und einer Achtel.
 */
export function laengeUm(rolle, ids, delta) {
  const menge = new Set(ids || []);
  const d = Math.round(Number(delta) || 0);
  if (!menge.size || d === 0) return rolle;
  let anders = false;
  const noten = rolle.noten.map((n) => {
    if (!menge.has(n.id)) return n;
    const neu = klemme(n.dauer + d, rolle.ppq ? 4 / rolle.ppq : 1, hoechsteDauer(n.schritt, rolle));
    if (neu === n.dauer) return n;
    anders = true;
    return { ...n, dauer: neu };
  });
  return anders ? { ...rolle, noten, zaehler: rolle.zaehler } : rolle;
}

/**
 * Verschiebt Noten gemeinsam — waagerecht in Sechzehnteln, senkrecht in
 * Halbtönen.
 *
 * Der Versatz wird für die ganze Menge geklemmt, nicht je Note. Sonst liefe
 * ein Akkord am Rand auseinander: Die eine Note bliebe stehen, die andere ginge
 * weiter, und was einmal auseinandergelaufen ist, findet nicht von selbst zurück.
 */
export function verschieben(rolle, ids, dSchritt, dPitch) {
  const menge = new Set(ids || []);
  const betroffen = rolle.noten.filter((n) => menge.has(n.id));
  if (!betroffen.length) return rolle;
  const platzLinks = Math.min(...betroffen.map((n) => n.schritt));
  const platzRechts = Math.min(...betroffen.map((n) => rollenSchritte(rolle) - n.schritt - n.dauer));
  const tiefste = Math.min(...betroffen.map((n) => n.pitch));
  const hoechste = Math.max(...betroffen.map((n) => n.pitch));
  const ds = klemme(Math.round(Number(dSchritt) || 0), -platzLinks, platzRechts);
  const dp = klemme(
    Math.round(Number(dPitch) || 0),
    PITCH_MIN - tiefste,
    PITCH_MAX - hoechste,
  );
  if (ds === 0 && dp === 0) return rolle;
  return {
    ...rolle,
    noten: rolle.noten.map((n) => (menge.has(n.id)
      ? { ...n, schritt: n.schritt + ds, pitch: n.pitch + dp }
      : n)),
    zaehler: rolle.zaehler,
  };
}

/**
 * Die Noten, die ein Rahmen berührt.
 *
 * Berühren genügt, Einschliessen wäre zu streng — dieselbe Regel, die
 * der Auswahlrahmen der Fläche hat (`schnitt-auswahl.js`, `bereich`). Eine
 * lange Note, die aus dem Rahmen hinausragt, ist genau die, die man meint.
 */
export function imRahmen(rolle, rechteck) {
  const sVon = Math.min(rechteck.schrittVon, rechteck.schrittBis);
  const sBis = Math.max(rechteck.schrittVon, rechteck.schrittBis);
  const pVon = Math.min(rechteck.pitchVon, rechteck.pitchBis);
  const pBis = Math.max(rechteck.pitchVon, rechteck.pitchBis);
  return rolle.noten
    .filter((n) => n.pitch >= pVon && n.pitch <= pBis
      && n.schritt <= sBis && n.schritt + n.dauer > sVon)
    .map((n) => n.id);
}

/**
 * Die Noten in der Gestalt, die `schnitt-auswahl.js` versteht.
 *
 * Die Tonhöhe tritt an die Stelle der Spur, das Sechzehntel an die des
 * Taktes — dann ist der Umschalt-Bereich der Rolle genau das Rechteck, das
 * er in der Fläche auch ist, und es bleibt eine Zustandsmaschine.
 *
 * Die Tonhöhe geht negativ hinein, weil die hohe Tonhöhe oben liegt:
 * Sonst zählte der Bereich von unten nach oben und die Ordnung stünde auf
 * dem Kopf.
 */
export function alsClips(rolle) {
  return rolle.noten.map((n) => ({
    id: n.id, spur: -n.pitch, startTakt: n.schritt, laengeTakte: n.dauer,
  }));
}

/**
 * Bringt eine Auswahl in die Lesefolge der Rolle: erst die Zeit, dann die
 * Tonhöhe.
 *
 * `schnitt-auswahl.js` ordnet nach Spur und dann nach Zeit — in einer
 * Zeitachse mit acht Spuren ist das die Lesefolge. Hier ist es die andere:
 * Ein Akkord steht senkrecht übereinander und ist ein Griff, kein Stapel
 * aus vier Stimmen.
 */
export function ordne(zustand, rolle) {
  // Drei Schlüssel statt einer gerechneten Zahl: Bei zwei Noten auf derselben Stelle
  // entscheidet die Reihenfolge in der Liste — eine Summe aus Schritt und Tonhöhe
  // hätte dafür keinen Platz.
  const rang = new Map(rolle.noten.map((n, i) => [n.id, [n.schritt, n.pitch, i]]));
  const leer = [Number.MAX_SAFE_INTEGER, 0, 0];
  const ids = [...(zustand.ids || [])].sort((a, b) => {
    const x = rang.get(a) ?? leer;
    const y = rang.get(b) ?? leer;
    return (x[0] - y[0]) || (x[1] - y[1]) || (x[2] - y[2]);
  });
  return { ids, anker: zustand.anker };
}

/**
 * Dasselbe wie `zaehlText` in `schnitt-auswahl.js`, in den Wörtern dieser
 * Fläche: Dort sind es Clips auf Spuren, hier Noten auf Tonhöhen. Die
 * zweite Zahl beantwortet die Frage, die man bei einem Rahmen wirklich hat
 * — habe ich nur diese Zeile erwischt oder schon die darüber?
 */
export function gewaehltText(zustand, rolle) {
  const jetzt = auswahlBeschneiden(zustand, alsClips(rolle));
  const n = jetzt.ids.length;
  if (!n) return 'Nichts gewählt';
  const drin = new Set(jetzt.ids);
  const hoehen = new Set(rolle.noten.filter((x) => drin.has(x.id)).map((x) => x.pitch));
  const kern = `${n} Note${n === 1 ? '' : 'n'} gewählt`;
  return hoehen.size > 1 ? `${kern} · ${hoehen.size} Tonhöhen` : kern;
}

/**
 * Setzt Start, Dauer und Anschlagstärke einer Note als Zahlen.
 *
 * Genannt wird nur, was sich ändern soll — `{ velocity: 40 }` lässt Start und
 * Dauer stehen.
 *
 * Geklemmt statt abgewiesen, und zwar in derselben Reihenfolge, in der die
 * Rolle rechnet: Erst steht der Start fest, dann begrenzt er die Dauer.
 */
export function notenWerte(rolle, id, werte) {
  const alt = rolle.noten.find((n) => n.id === id);
  if (!alt) return rolle;
  const w = werte || {};
  const schritt = Number.isFinite(w.schritt)
    ? klemme(rolle.ppq ? w.schritt : Math.round(w.schritt), 0, rollenSchritte(rolle) - (rolle.ppq ? 4 / rolle.ppq : 1)) : alt.schritt;
  const dauer = klemme(
    Number.isFinite(w.dauer) ? (rolle.ppq ? w.dauer : Math.round(w.dauer)) : alt.dauer,
    Math.min(alt.dauer, rolle.ppq ? 4 / rolle.ppq : 1),
    hoechsteDauer(schritt, rolle),
  );
  const velocity = klemme(
    Math.round(Number.isFinite(w.velocity) ? w.velocity : alt.velocity),
    1,
    127,
  );
  if (schritt === alt.schritt && dauer === alt.dauer && velocity === alt.velocity) return rolle;
  return {
    ...rolle,
    noten: rolle.noten.map((n) => (n.id === id ? {
      ...n, schritt, dauer, velocity,
    } : n)),
    zaehler: rolle.zaehler,
  };
}

/** Setzt die Anschlagstärke einer Note (1 bis 127 — 0 hiesse „keine Note"). */
export function velocitySetzen(rolle, id, velocity) {
  const alt = rolle.noten.find((n) => n.id === id);
  if (!alt) return rolle;
  const neu = klemme(Math.round(velocity), 1, 127);
  if (neu === alt.velocity) return rolle;
  return {
    ...rolle,
    noten: rolle.noten.map((n) => (n.id === id ? { ...n, velocity: neu } : n)),
    zaehler: rolle.zaehler,
  };
}

/** Leert die Rolle. Der Zähler läuft weiter — zwei Noten heissen nie gleich. */
export function leeren(rolle) {
  return { ...rolle, noten: [], zaehler: rolle.zaehler };
}

// ── Der Ausschnitt: Zoom und Rollen
//
// Das Bild bleibt 600 x 306 px, der Ausschnitt wandert darin. Die nahe
// liegende Alternative wäre ein Canvas, das beim Zoomen breiter wird und den
// Kasten daneben rollen lässt — dann rollte aber die Klaviatur mit hinaus, und
// genau sie soll stehen bleiben.

/** Der Ausschnitt, mit dem die Rolle aufgeht: ein Takt, C3 bis H4. */
export function sichtVorgabe() {
  return {
    taktPx: TAKT_PX_VORGABE,
    schritt: 0,
    pitchOben: PITCH_UNTEN + PITCH_ANZAHL - 1,
  };
}

/** Pixel je Sechzehntel — die Zahl, die eine Zoomstufe messbar macht. */
export function pxJeSchritt(taktPx) {
  return klemme(taktPx, TAKT_PX_MIN, TAKT_PX_MAX) / SCHRITTE;
}

export function schritteImBild(taktPx) {
  return RASTER_PX / pxJeSchritt(taktPx);
}

/**
 * Holt einen Ausschnitt in den erlaubten Bereich.
 *
 * Nach rechts ist bei `SCHRITTE` Schluss, nicht am Bildrand. Wer hinauszoomt,
 * bis mehr als ein Takt ins Bild passt, sieht rechts neben dem Muster leere Fläche
 * — sie wird gedämpft gezeichnet und nimmt keine Note an.
 */
export function klemmeSicht(sicht) {
  const taktPx = klemme(sicht?.taktPx ?? TAKT_PX_VORGABE, TAKT_PX_MIN, TAKT_PX_MAX);
  const schritte = rollenSchritte(sicht);
  const platz = Math.max(0, schritte - schritteImBild(taktPx));
  return {
    ...(sicht?.schritte ? {schritte} : {}),
    taktPx,
    schritt: klemme(sicht?.schritt ?? 0, 0, platz),
    pitchOben: Math.round(klemme(
      sicht?.pitchOben ?? (PITCH_UNTEN + PITCH_ANZAHL - 1),
      PITCH_MIN + PITCH_ANZAHL - 1,
      PITCH_MAX,
    )),
  };
}

/** Rollt den Ausschnitt: Sechzehntel waagerecht, Halbtöne senkrecht. */
export function rolleSicht(sicht, dSchritt, dPitch) {
  const s = klemmeSicht(sicht);
  return klemmeSicht({
    ...s,
    taktPx: s.taktPx,
    schritt: s.schritt + (Number(dSchritt) || 0),
    pitchOben: s.pitchOben + (Number(dPitch) || 0),
  });
}

/**
 * Zoomt und hält das Sechzehntel unter dem Zeiger fest.
 *
 * Dieselbe Regel wie in der Fläche (`schnitt.js`, `zoome`): Wer eine Stelle
 * sucht, fährt mit dem Rad hinein, ohne sie zu verlieren. `xImRaster` zählt
 * ab der rechten Kante der Klaviatur, nicht ab dem Bildrand.
 */
export function zoomeSicht(sicht, faktor, xImRaster = 0) {
  const alt = klemmeSicht(sicht);
  const neuTakt = klemme(alt.taktPx * (Number(faktor) || 1), TAKT_PX_MIN, TAKT_PX_MAX);
  if (neuTakt === alt.taktPx) return alt;
  const x = klemme(xImRaster, 0, RASTER_PX);
  const unterZeiger = alt.schritt + x / pxJeSchritt(alt.taktPx);
  return klemmeSicht({
    ...alt,
    taktPx: neuTakt,
    schritt: unterZeiger - x / pxJeSchritt(neuTakt),
    pitchOben: alt.pitchOben,
  });
}

/** Die unterste Tonhöhe, die dieser Ausschnitt zeigt. */
export function pitchUnten(sicht) {
  return klemmeSicht(sicht).pitchOben - PITCH_ANZAHL + 1;
}

/** Ob eine Note im Ausschnitt liegt — also gezeichnet wird. */
export function imAusschnitt(note, sicht) {
  const s = klemmeSicht(sicht);
  return note.pitch >= pitchUnten(s) && note.pitch <= s.pitchOben
    && note.schritt + note.dauer > s.schritt
    && note.schritt < s.schritt + schritteImBild(s.taktPx);
}

/**
 * Ohne Ausschnitt gerechnet wird gegen den Vorgabe-Ausschnitt.
 */
export function ausserhalb(rolle, sicht = sichtVorgabe()) {
  return rolle.noten.filter((n) => !imAusschnitt(n, sicht)).length;
}

// ── Die Skalenhilfe
//
// Sie verbietet nichts. Sie hinterlegt nur Zeilen.

/** Die Stufen der Dur-Tonleiter, in Halbtönen über dem Grundton. */
const DUR_STUFEN = [0, 2, 4, 5, 7, 9, 11];

/** Die der natürlichen Moll-Tonleiter (Äolisch). */
const MOLL_STUFEN = [0, 2, 3, 5, 7, 8, 10];

/**
 * Die sieben Tonklassen einer Leiter — oder eine leere Menge („aus").
 *
 * Tonklassen und nicht Tonhöhen.
 */
export function leiterKlassen(grundton, art) {
  // `Number(null)` ist 0 und damit C-Dur — die Prüfung steht deshalb vor
  // der Umrechnung, sonst hiesse „nichts gewählt" heimlich „C".
  if (grundton === null || grundton === undefined || grundton === '') return new Set();
  const g = Math.round(Number(grundton));
  if (!Number.isInteger(g) || g < 0 || g > 11) return new Set();
  const stufen = art === 'moll' ? MOLL_STUFEN : DUR_STUFEN;
  return new Set(stufen.map((s) => (g + s) % 12));
}

/** Ob eine Tonhöhe leitereigen ist. Eine leere Menge heisst „aus". */
export function inLeiter(klassen, pitch) {
  if (!klassen || klassen.size === 0) return false;
  return klassen.has(((Math.round(pitch) % 12) + 12) % 12);
}

// ── Die Adresse: wessen Muster die Rolle zeigt
//
// Die Rolle zeigt immer genau ein Muster, und die Adresse sagt, welches. Zwei
// Arten gibt es: den globalen Sequenzer und den eines Decks.

export const PLAETZE = 8;

/** Der Index eines Deck-Kürzels, oder −1. `DECK_KUERZEL` aus `protocol.js`. */
export function deckIndex(kuerzel) {
  return DECK_KUERZEL.indexOf(String(kuerzel ?? '').toLowerCase());
}

export function adresseVorgabe() {
  return { art: 'global', deck: '', platz: 1 };
}

/**
 * Bringt eine Adresse in Form — und fällt bei jedem Zweifel auf Global
 * zurück.
 *
 * Die Adresse entscheidet, wohin gesichert wird. Ein unbekanntes Kürzel still als
 * Deck durchzulassen hiesse, Noten an eine Stelle zu schreiben, die niemand
 * gemeint hat.
 */
export function adresseKlemmen(adresse) {
  if (!adresse || adresse.art !== 'deck') return adresseVorgabe();
  const kuerzel = String(adresse.deck ?? '').toLowerCase();
  if (deckIndex(kuerzel) < 0) return adresseVorgabe();
  return { art: 'deck', deck: kuerzel, platz: klemme(Math.round(adresse.platz ?? 1), 1, PLAETZE) };
}

/** Wie die Adresse heisst — in der Standzeile und in der Probe. */
export function adresseText(adresse) {
  const a = adresseKlemmen(adresse);
  return a.art === 'deck' ? `Deck ${deckName(a.deck)} · Muster ${a.platz}` : 'Global';
}

// ── Der Weg ins kanonische Projekt

/**
 * Die Kennungen, die diese Rolle an dieser Adresse im Projekt belegt.
 *
 * Alle aus der Projektkennung abgeleitet und damit über Neustarts stabil —
 * dieselbe Regel, nach der `projekt/migration.rs` seine Kennungen baut.
 * Erlaubt sind dort Buchstaben, Ziffern und `-_:./` (`ObjectId::valid`);
 * `:pianoroll:` hält sich daran.
 */
export function kennungen(projektId, adresse = adresseVorgabe()) {
  const p = String(projektId ?? '');
  const a = adresseKlemmen(adresse);
  if (a.art === 'deck') {
    const raum = `${p}:pianoroll:deck${deckIndex(a.deck)}:m${a.platz}`;
    return {
      sequenzer: null,
      spur: `${p}:pianoroll:deck${deckIndex(a.deck)}:spur`,
      muster: `${raum}:muster`,
      note: (id) => `${raum}:note:${id}`,
    };
  }
  return {
    sequenzer: `${p}:pianoroll:sequenzer`,
    spur: `${p}:pianoroll:spur`,
    muster: `${p}:pianoroll:muster`,
    note: (id) => `${p}:pianoroll:note:${id}`,
  };
}

/** Die Kanalvorgabe einer Spur, Feld für Feld wie `ChannelSettings::default`. */
function kanalVorgabe() {
  return {
    gainDb: 0,
    trimDb: 0,
    pan: 0,
    mute: false,
    solo: false,
    eq: [0.5, 0.5, 0.5],
    isolator: true,
    filter: {
      position: 0,
      resonance: 0.707,
      kind: 'sweep',
      crossoverHz: [250, 2500],
      boostDb: 6,
      cutDb: -26,
    },
    effectSend: 0,
    pfl: false,
    crossfaderAssignment: 'durch',
    effects: [],
    legacyParameters: {},
  };
}

function grooveVorgabe() {
  return { swing: 0.5, humanizeMs: 0, humanizeVelocity: 0, seed: 0 };
}

/** Das Tempo des Projekts, geklemmt auf das, was der Sequenzer annimmt. */
function projektTempo(projekt) {
  const erster = Array.isArray(projekt?.tempo) ? projekt.tempo[0] : null;
  return klemme(erster?.bpm ?? 120, 40, 220);
}

/** Die Instrumentenspur der Rolle — je Adresse eine, Feld für Feld gleich. */
function instrumentSpur(id, name, deckId) {
  return {
    id,
    name,
    enabled: true,
    deckId,
    color: 4,
    height: 110,
    content: {
      kind: 'instrument',
      instrument: {
        name: KLANG,
        sampleSourceId: null,
        rootNote: 36,
        voiceMode: 'poly',
        noteMode: 'gate',
        voiceLimit: 8,
        glideMs: 0,
        chokeGroup: 0,
        parameters: {},
      },
    },
    channel: kanalVorgabe(),
  };
}

/** Das Muster der Rolle: ein Takt, die Noten, der genannte Besitzer. */
function musterAus(k, rolle, ownerId, name) {
  return {
    id: k.muster,
    name,
    ownerId,
    length: { tick: TAKT_TICKS },
    notes: rolle.noten.map((n) => ({
      id: k.note(n.id),
      trackId: k.spur,
      start: { tick: Math.round(n.schritt * TICKS_JE_SCHRITT) },
      duration: { tick: Math.round(n.dauer * TICKS_JE_SCHRITT) },
      pitch: n.pitch,
      velocity: n.velocity,
      releaseVelocity: 0,
      // `gate` und nicht `oneShot`.
      mode: 'gate',
      ratchet: 1,
      originalStart: null,
    })),
    groove: grooveVorgabe(),
    automationIds: [],
  };
}

/**
 * Das ganze Dokument, nicht eine Sicht darauf. Zurückgegeben wird eine Kopie
 * des übergebenen Projekts, in der genau die Objekte einer Adresse neu stehen.
 * Alles andere — Schnittclips, die anderen Decks, Quellen, Mixer, die Muster der
 * anderen Plätze — bleibt Byte für Byte stehen.
 */
export function alsProjekt(projekt, rolle, adresse = adresseVorgabe()) {
  const a = adresseKlemmen(adresse);
  return a.art === 'deck' ? alsDeckProjekt(projekt, rolle, a) : alsGlobalProjekt(projekt, rolle);
}

/**
 * Die Spur kommt an den Anfang der Liste. `seqZeitlinieAktivieren` legt
 * Spur *i* auf Stimme *i* (`server/ws.rs`, `routen`); an Position 0 bekommt
 * die Rolle damit Stimme 0, unabhängig davon, wie viele Audiospuren die
 * Fläche gerade führt.
 *
 * Wirft, wenn das Projekt schon einen fremden globalen Sequenzer hat.
 */
function alsGlobalProjekt(projekt, rolle) {
  const doc = JSON.parse(JSON.stringify(projekt));
  const k = kennungen(doc.id);
  if (doc.globalSequencer && doc.globalSequencer.id !== k.sequenzer) {
    throw new Error('Dieses Projekt hat schon einen eigenen globalen Sequenzer — '
      + 'die Piano-Roll wuerde ihn ueberschreiben und weigert sich.');
  }

  doc.tracks = [
    instrumentSpur(k.spur, 'Piano-Roll', null),
    ...(doc.tracks ?? []).filter((t) => t.id !== k.spur),
  ];
  doc.patterns = [
    ...(doc.patterns ?? []).filter((p) => p.id !== k.muster),
    musterAus(k, rolle, k.sequenzer, 'Piano-Roll'),
  ];

  doc.globalSequencer = {
    id: k.sequenzer,
    trackIds: [k.spur],
    state: {
      patternIds: [k.muster],
      selectedPatternId: k.muster,
      playingPatternId: k.muster,
      chain: [],
      chainEnabled: false,
      tempoBpm: projektTempo(doc),
      playing: false,
      gainDb: -6,
      groove: grooveVorgabe(),
    },
  };

  const route = {
    id: `${doc.id}:pianoroll:route`,
    from: { kind: 'globalSequencer', id: k.sequenzer },
    to: { kind: 'master', id: doc.master.id },
    gainDb: 0,
    enabled: true,
    preFader: false,
  };
  doc.routes = [...(doc.routes ?? []).filter((r) => r.id !== route.id), route];
  return doc;
}

/**
 * Danach stehen im Dokument: 1. eine Instrumentenspur je Deck (nicht je Platz) mit
 * `deckId` — ein Deck hat acht Muster und eine Stimmenreihe, nicht acht davon;
 *
 * `decks[i].trackIds` enthält sie, denn die Validierung will beide Richtungen
 * (`validation.rs`: „Deck und Deckspur brauchen dieselbe Zuordnung", „Spur … ist
 * ihrem Deck nicht beidseitig zugeordnet");
 */
function alsDeckProjekt(projekt, rolle, a) {
  const doc = JSON.parse(JSON.stringify(projekt));
  const k = kennungen(doc.id, a);
  const adr = deckIndex(a.deck);
  const deck = (doc.decks ?? []).find((d) => Number(d.address) === adr);
  if (!deck) {
    throw new Error(`Dieses Projekt kennt kein Deck ${deckName(a.deck)} — `
      + 'die Rolle schreibt nichts an eine Adresse, die es nicht gibt.');
  }

  doc.tracks = [
    instrumentSpur(k.spur, `Piano-Roll ${deckName(a.deck)}`, deck.id),
    ...(doc.tracks ?? []).filter((t) => t.id !== k.spur),
  ];
  deck.trackIds = [k.spur, ...(deck.trackIds ?? []).filter((id) => id !== k.spur)];
  deck.sourceMode = 'sequencer';
  deck.transport = { ...(deck.transport ?? {}), owner: 'live' };

  doc.patterns = [
    ...(doc.patterns ?? []).filter((p) => p.id !== k.muster),
    musterAus(k, rolle, deck.id, `Piano-Roll ${deckName(a.deck)} ${a.platz}`),
  ];

  // Die Liste wird aus dem Dokument gelesen, nicht fortgeschrieben. Ein Muster
  // mit `ownerId` dieses Decks, das nicht in `patternIds` stünde, liesse die
  // Validierung fallen („Pattern … ist seinem Sequenzer nicht beidseitig
  // zugeordnet") — und umgekehrt genauso.
  const alt = deck.sequencer ?? null;
  const musterIds = doc.patterns.filter((p) => p.ownerId === deck.id).map((p) => p.id);
  const kette = (alt?.chain ?? [])
    .filter((teil) => musterIds.includes(teil.patternId) && Number(teil.repeats) > 0);
  deck.sequencer = {
    patternIds: musterIds,
    selectedPatternId: k.muster,
    playingPatternId: k.muster,
    chain: kette,
    chainEnabled: Boolean(alt?.chainEnabled) && kette.length > 0,
    // 40 bis 220 sind die Grenzen aus `validation.rs`, `fn sequencer`.
    tempoBpm: klemme(alt?.tempoBpm ?? projektTempo(doc), 40, 220),
    playing: false,
    gainDb: Number.isFinite(alt?.gainDb) ? alt.gainDb : -6,
    groove: alt?.groove ?? grooveVorgabe(),
  };
  return doc;
}

function ticks(zeit) {
  const t = Number(zeit?.tick);
  return Number.isFinite(t) ? t : 0;
}

/**
 * Liest die Rolle aus einem kanonischen Projekt zurück.
 *
 * Noten ausserhalb des gezeigten Ausschnitts bleiben erhalten. Sie werden
 * nicht gezeichnet, aber sie werden auch nicht weggeworfen — sonst löschte ein
 * Öffnen und Sichern etwas, das niemand angefasst hat.
 */
export function ausProjekt(projekt, adresse = adresseVorgabe()) {
  const k = kennungen(projekt?.id ?? '', adresse);
  const muster = (projekt?.patterns ?? []).find((p) => p.id === k.muster);
  if (!muster) return neueRolle();
  let zaehler = 0;
  const noten = (muster.notes ?? [])
    .filter((n) => n.trackId === k.spur)
    .map((n) => {
      zaehler += 1;
      return {
        id: `n${zaehler}`,
        schritt: Math.round(ticks(n.start) / TICKS_JE_SCHRITT),
        pitch: Math.round(Number(n.pitch) || 0),
        dauer: Math.max(1, Math.round(ticks(n.duration) / TICKS_JE_SCHRITT)),
        velocity: klemme(Math.round(Number(n.velocity) || VELOCITY_VORGABE), 1, 127),
      };
    });
  return { noten, zaehler };
}

// ── Ghost Notes: ein zweites Muster derselben Adresse
//
// Eine eigene, beschriftete Ebene — nie eine zweite Deutung derselben Fläche.
// Dasselbe Muster wie die dritte Vergleichsspur im Deck: Dort liegt das fremde
// Beatgrid als eigene Spur mit Namen darunter, nicht als zweite Bedeutung der
// eigenen Welle.

/**
 * Die Noten eines fremden Musters, in den Koordinaten der Rolle.
 *
 * Sie rasten nicht. Gezeichnet wird, was dasteht — gerundet würde die Ebene
 * etwas behaupten, das nicht im Dokument steht.
 */
export function musterNoten(muster) {
  return (muster?.notes ?? []).map((n, i) => ({
    id: `g${i + 1}`,
    schritt: ticks(n.start) / TICKS_JE_SCHRITT,
    pitch: Math.round(Number(n.pitch) || 0),
    dauer: Math.max(0.25, ticks(n.duration) / TICKS_JE_SCHRITT),
    velocity: klemme(Math.round(Number(n.velocity) || VELOCITY_VORGABE), 1, 127),
  }));
}

/**
 * Die Muster des Projekts, die nicht das gerade gezeigte sind.
 *
 * Sie sind die Auswahl für die Ghost-Ebene. Gibt es keines, bekommt die
 * Klappe auch kein Bedienelement: Ein Menü mit dem einzigen Eintrag „aus"
 * wäre ein Griff, der nichts tut.
 */
export function andereMuster(projekt, adresse = adresseVorgabe()) {
  const k = kennungen(projekt?.id ?? '', adresse);
  return (projekt?.patterns ?? [])
    .filter((p) => p && p.id && p.id !== k.muster)
    .map((p) => ({
      id: String(p.id),
      name: String(p.name || p.id),
      noten: musterNoten(p),
    }));
}

// ── Das Tonbuch: Vorhören ohne hängende Note
//
// Jedes `seqNoteAn` hat sein `seqNoteAus`, und beide tragen dieselbe
// `instanz`. Genau dieses Paar ist der Schlüssel, mit dem die Engine einen
// Anschlag wieder beendet; wer eine Nummer verliert, lässt einen Ton stehen, bis
// die Verbindung fällt.

/** Die Nummer eines Tastendrucks ist 16 Bit — sie läuft über. */
export const INSTANZ_MODULO = 0x10000;

/** Ein leeres Tonbuch. */
export function tonbuchNeu() {
  return { naechste: 0, offen: [] };
}

/**
 * Ob eine Tonhöhe überhaupt vorgehört werden kann.
 *
 * Freie Projektnoten und Vorhören verwenden MIDI 0…127. Außerhalb geht kein
 * Anschlag hinaus; die Legacy-Schrittnoten behalten ihren eigenen begrenzten
 * Umfang.
 */
export function vorhoerbar(pitch) {
  if (pitch === null || pitch === undefined || pitch === '' || typeof pitch === 'boolean') return false;
  const n = Math.round(Number(pitch));
  return Number.isInteger(n) && n >= NOTE_MIN && n <= NOTE_MAX;
}

/**
 * Gibt die Töne eines Schlüssels frei.
 *
 * @returns {{buch: object, aus: {note: number, instanz: number}[]}}
 */
export function tonbuchAus(buch, schluessel) {
  const aus = buch.offen.filter((t) => t.schluessel === schluessel);
  if (!aus.length) return { buch, aus: [] };
  return {
    buch: {
      naechste: buch.naechste,
      offen: buch.offen.filter((t) => t.schluessel !== schluessel),
    },
    aus: aus.map((t) => ({ note: t.note, instanz: t.instanz })),
  };
}

/** Gibt alles frei, was offen ist — der Weg für Escape und Fensterverlust. */
export function tonbuchAlle(buch) {
  return {
    buch: { naechste: buch.naechste, offen: [] },
    aus: buch.offen.map((t) => ({ note: t.note, instanz: t.instanz })),
  };
}

/**
 * Drückt einen Ton unter einem Schlüssel.
 *
 * Zurück kommen beide Seiten in der Reihenfolge, in der sie hinausgehen: erst
 * `aus` (der vorige Ton desselben Schlüssels), dann `an`. Liegt die Tonhöhe
 * ausserhalb des Umfangs, ist `an` gleich `null`.
 */
export function tonbuchAn(buch, schluessel, note, velocity = VELOCITY_VORGABE) {
  const frei = tonbuchAus(buch, schluessel);
  const n = Math.round(Number(note));
  if (!vorhoerbar(n)) return { buch: frei.buch, aus: frei.aus, an: null };
  const instanz = frei.buch.naechste % INSTANZ_MODULO;
  return {
    buch: {
      naechste: (instanz + 1) % INSTANZ_MODULO,
      offen: [...frei.buch.offen, { schluessel, note: n, instanz }],
    },
    aus: frei.aus,
    an: { note: n, velocity: klemme(Math.round(velocity), 1, 127), instanz },
  };
}

/** Welcher Ton unter einem Schlüssel offen ist, oder `null`. */
export function tonbuchOffen(buch, schluessel) {
  const t = buch.offen.find((x) => x.schluessel === schluessel);
  return t ? { note: t.note, instanz: t.instanz } : null;
}

// ── Von hier an braucht es einen Browser ──────────────────────────────

const KANTE_PX = 7;
const VELOCITY_PX = 2;
const RAD_ZEILEN = 3;
/** Wie viele Sechzehntel ein Rad-Tick mit Umschalt waagerecht rollt. */
const RAD_SCHRITTE = 2;

/**
 * Ab wie vielen Pixeln ein Druck ein Zug ist und kein Klick.
 *
 * Dieselbe Schwelle wie der Auswahlrahmen der Fläche (`RAHMEN_SCHWELLE` in
 * `schnitt.js`).
 */
const SCHWELLE_PX = 4;

/**
 * Wie lange eine frisch gesetzte Note nachklingt, ehe die Rolle loslässt.
 *
 * Sie entsteht beim Loslassen des Zeigers — ein `pointerup`, das sie gleich
 * wieder beendete, wäre kein Ton. Darum ein kurzer Anschlag mit eigenem Ende.
 */
const ANSPIEL_MS = 320;

/** Der Schlüssel des gehaltenen Tons — ein Zeigerdruck hält genau einen. */
const TON_ZUG = 'zug';

/** Der Schlüssel des angespielten Tons einer frisch gesetzten Note. */
const TON_ANSPIEL = 'anspiel';

/** Wo der Zustand der Klappe liegt — die Rolle selbst liegt im Projekt. */
const KLAPPE_SCHLUESSEL = 'hades-piano-roll';

/** Und wo der Ausschnitt liegt: Zoom, Rollstand, Ghost-Wahl, Skala. */
const SICHT_SCHLUESSEL = 'hades-piano-roll-sicht';

const el = {};
let haken = null;
let rolle = neueRolle();
/** Die Auswahl — ein Zustand von `schnitt-auswahl.js`. */
let auswahl = auswahlLeer();
/** Was `aufDruck` für den nächsten Zug vorbereitet hat; `ziehe()` holt es ab. */
let absicht = null;
/** Der aufgezogene Auswahlrahmen in Bildkoordinaten, oder `null`. */
let rahmen = null;
let zeichnenGeplant = false;
/**
 * Der Stand dieser Rolle.
 *
 * Ein Zähler und ein Auftrag, der seine Nummer vor dem Senden festhält (`beginneSicherung`): Eine
 * späte Antwort verbucht nur die Arbeit, die sie mitgenommen hat. `gesichert` ist daraus
 * abgeleitet.
 */
const zRolle = neuerZustand();
uebernimm(zRolle, beginneAbsicht(zRolle, ''), '', null);
let wartetAuf = null;
/** Der Ausschnitt: Massstab, linkes Sechzehntel, oberste Tonhöhe. */
let sicht = sichtVorgabe();
/**
 * Wessen Muster die Rolle zeigt — Vorgabe: der globale Sequenzer.
 *
 * Sie wird bewusst nicht gemerkt, anders als Zoom und Rollstand. Der
 * Ausschnitt ist eine Aussage über den Blick; die Adresse sagt, wohin gesichert
 * wird.
 */
let ziel = adresseVorgabe();
let quellenBindung = null;
/** Die Decks, die der Statusbericht meldet — `pianoRollDecks` füllt sie. */
let deckListe = [];
/** Die Muster des Projekts, die nicht der Rolle gehören — die Ghost-Wahl. */
let ghostListe = [];
/** Welches davon blass im Hintergrund liegt; `''` heisst: keines. */
let ghostWahl = '';
/** Der Grundton der Skalenhilfe (0 = C) oder −1 für „aus". */
let skalaTon = -1;
/** `dur` oder `moll`. */
let skalaArt = 'dur';
let grundtext = 'Noch keine Note.';
let hinweis = '';
let hinweisZeitgeber = 0;

/**
 * Der Stapel liegt in der Engine, nicht hier.
 */
let verlauf = { rueckgaengig: 0, wiederholen: 0, marke: '', markeVor: '' };

/** Was die Engine zum letzten Schreiben gesagt hat: gemerkt oder unbekannt. */
let bearbeitungWort = '';

/** Ob alles, was im Bild steht, bei der Engine liegt. */
function istGesichert() {
  return !zustandUngesichert(zRolle);
}

/** Was `grund()` dem Projektkopf zuletzt über `istGesichert()` gesagt hat — nur der Wechsel wird gemeldet. */
let gesichertGemeldet = true;

/**
 * Die Noten, auf denen die Rolle sitzt.
 *
 * Verglichen werden nur die Noten des eigenen Musters und der eigenen Spur: Was die Fläche, die Bahn oder ein anderes
 * Muster schreiben, ist kein Konflikt (kein Scheinkonflikt).
 */
let rollenBasis = null;

/** Der fremde Stand, über den der nächste Klick auf „In das Projekt sichern“ schreiben darf (bewusst durchsetzen). */
let durchsetzenUeber = null;

/** Der Abdruck der Noten des gezeigten Musters in einem Dokument: Start, Ton, Dauer, Anschlag — ohne Kennungen. */
function notenAbdruck(projekt) {
  const k = kennungen(projekt?.id ?? '', ziel);
  const muster = (projekt?.patterns ?? []).find((p) => p.id === k.muster);
  if (!muster) return '';
  return (muster.notes ?? [])
    .filter((n) => n.trackId === k.spur)
    .map((n) => `${ticks(n.start)}/${Math.round(Number(n.pitch) || 0)}/${ticks(n.duration)}/${Math.round(Number(n.velocity) || 0)}`)
    .sort()
    .join(',');
}

/**
 * Nach „Beide behalten“: Die Karte hat die eigenen Noten als Kopie geschrieben und geöffnet. Was der Auftrag mitnahm,
 * liegt jetzt dort; die Rolle gehört zur Kopie und holt sie.
 */
function rolleNachKopie(ergebnis, auftrag) {
  if (!ergebnis?.offen || !auftrag) return;
  const schluessel = rollenSchluessel(ergebnis.name);
  zRolle.name = schluessel;
  sicherungFertig(zRolle, { ...auftrag, name: schluessel }, ergebnis.revision ?? null);
  rollenBasis = null;
  durchsetzenUeber = null;
  grund();
  void hole(false);
}

/** Zu welchem Muster die Rolle gehört: das Projekt und die Adresse. */
function rollenSchluessel(name) {
  const adresseKurz = quellenBindung ? 'quelle:'+JSON.stringify(quellenBindung.ziel) : ziel.art === 'deck' ? `${ziel.deck}${ziel.platz}` : 'global';
  return `${name ?? ''}#${adresseKurz}`;
}

/** Bindet die Rolle frisch an das offene Projekt und die Adresse — ohne etwas zu laden. */
function rolleNeuBinden() {
  const schluessel = rollenSchluessel(haken?.projektName?.() ?? null);
  uebernimm(zRolle, beginneAbsicht(zRolle, schluessel), schluessel, null);
}

/**
 * Ob die Rolle ungesicherte Noten hält — die Frage der Seite, bevor ein Schritt der Historie gefahren
 * wird: Er ersetzte sonst das Bild, und die Noten wären weg.
 */
export function pianoRollUngesichert() {
  return !istGesichert();
}

// ── Vorschläge aus Audio

/**
 * Die Notenvorschläge als eigene Ebene — in den Koordinaten der Rolle.
 *
 * Sie liegen neben `rolle.noten` und nicht darin: Ein Vorschlag ist noch keine
 * Note. Er wird gezeichnet, er lässt sich ansehen, und erst „Übernehmen" macht
 * Noten daraus — über denselben kanonischen Weg wie jede andere Änderung, also mit
 * Rückgängig.
 */
let vorschlaege = [];

/** Was die Engine zum letzten Vorschlag gesagt hat, oder `null`. */
let vorschlagStand = null;

/** Die Einsatzliste in Ticks, wenn jemand sie als Groove genommen hat. */
let grooveTicks = null;

/** Die Auftragsnummer — sie zählt hoch, und der Abbruch nennt sie. */
let auftragNr = 0;

/** Ob gerade eine Anfrage unterwegs ist. */
let audioLaeuft = false;

// ── Vorhören

/**
 * Ob das Vorhören an ist. Vorgabe aus, und es wird nicht gemerkt.
 *
 * Zoom, Rollstand, Ghost und Skala liegen im `localStorage` — sie sind Aussagen
 * über den Blick und machen keinen Ton.
 */
let vorhoeren = false;

/** Welche Töne gerade offen sind (siehe `tonbuchNeu`). */
let tonbuch = tonbuchNeu();

/** Die Leitung zur Engine, von der Seite nachgereicht (`pianoRollSendeweg`). */
let sendeweg = null;

/** Der Zeitgeber, der den angespielten Ton wieder loslässt. */
let anspielZeitgeber = 0;

/**
 * Welche Tonhöhe der laufende Zug zuletzt versucht hat.
 *
 * Nicht dasselbe wie „welcher Ton offen ist": Zieht man über die Kante des
 * Umfangs hinaus, ist nichts offen — kommt man zurück, soll es wieder
 * klingen. Ein Vergleich gegen das Tonbuch allein bliebe danach stumm.
 */
let zugTon = -1;

let tonAnZahl = 0;
let tonAusZahl = 0;

let tonWeitZahl = 0;

/**
 * Nimmt die Leitung entgegen, über die das Vorhören spricht.
 *
 * Warum nicht als Haken in `ruestePianoRoll`. Aus demselben Grund, aus dem
 * `pianoRollDecks` von aussen hereinreicht: Der Sendeweg wird beim Aufbau nicht
 * gebraucht, und die Rolle arbeitet ohne ihn vollständig weiter — sie sagt dann
 * nur, dass sie still bleibt.
 *
 * @param {(befehl: object) => void} sende
 */
export function pianoRollSendeweg(sende) {
  sendeweg = typeof sende === 'function' ? sende : null;
}

/** Ob überhaupt jemand zuhört — ohne Leitung und ohne Haken kein Ton. */
function tonWeg() {
  return !!sendeweg && !!haken && typeof haken.neueId === 'function';
}

/** Der Satz für den Fall, dass die Seite die Töne nicht weiterreicht. */
const KEIN_TONWEG = 'Diese Seite reicht die Töne noch nicht an die Engine weiter — '
  + 'der Schalter steht, gehört wird nichts.';

/**
 * Lässt los — einen Schlüssel, oder mit `null` alles Offene.
 */
function tonLos(schluessel) {
  const e = schluessel === null ? tonbuchAlle(tonbuch) : tonbuchAus(tonbuch, schluessel);
  tonbuch = e.buch;
  if (!e.aus.length) return;
  if (schluessel === null || schluessel === TON_ANSPIEL) {
    window.clearTimeout(anspielZeitgeber);
  }
  for (const t of e.aus) {
    tonAusZahl += 1;
    if (tonWeg()) sendeweg(seqNoteAus(haken.neueId(), KLANG, t.note, t.instanz, seqDeck()));
  }
  grund();
}

function tonZugLos() {
  zugTon = -1;
  tonLos(TON_ZUG);
}

function tonDruecke(schluessel, pitch, velocity) {
  if (quellenBindung || !vorhoeren || !tonWeg()) return true;
  const e = tonbuchAn(tonbuch, schluessel, pitch, velocity);
  tonbuch = e.buch;
  for (const t of e.aus) {
    tonAusZahl += 1;
    sendeweg(seqNoteAus(haken.neueId(), KLANG, t.note, t.instanz, seqDeck()));
  }
  if (e.an) {
    tonAnZahl += 1;
    // Mit der Adresse der Rolle: auf einem Deck trifft das Vorhoeren dessen Sequenzer,
    // sonst den globalen.
    sendeweg(seqNoteAn(haken.neueId(), KLANG, e.an.note, e.an.velocity, e.an.instanz, seqDeck()));
  } else {
    tonWeitZahl += 1;
  }
  grund();
  return !!e.an;
}

/** Der Satz, wenn eine Tonhöhe ausserhalb des Umfangs der Engine liegt. */
function meldeZuWeit(pitch) {
  melde(`${notenText(pitch)} liegt ausserhalb des Vorhör-Umfangs `
    + `${notenText(NOTE_MIN)} bis ${notenText(NOTE_MAX)} — `
    + 'die Note steht, gehört wird sie nicht.');
}

/**
 * Spielt eine frisch gesetzte Note kurz an.
 */
function tonAnspielen(pitch, velocity) {
  if (!vorhoeren || !tonWeg()) return true;
  window.clearTimeout(anspielZeitgeber);
  const ging = tonDruecke(TON_ANSPIEL, pitch, velocity);
  if (ging) {
    anspielZeitgeber = window.setTimeout(() => tonLos(TON_ANSPIEL), ANSPIEL_MS);
  }
  return ging;
}

/** So lange hat ein Bedienhinweis Vorrang vor dem Grundtext (ms). */
const HINWEIS_MS = 4000;

function zeigeStand() {
  if (!el.stand) return;
  el.stand.textContent = hinweis || grundtext;
}

function melde(text) {
  hinweis = text;
  window.clearTimeout(hinweisZeitgeber);
  hinweisZeitgeber = window.setTimeout(() => {
    hinweis = '';
    zeigeStand();
  }, HINWEIS_MS);
  zeigeStand();
}

// ── Wo im Bild eine Note liegt

/** Pixel je Sechzehntel im gerade eingestellten Massstab. */
function px16() {
  return pxJeSchritt(sicht.taktPx);
}

function xVon(schritt) {
  return KLAVIATUR_PX + (schritt - sicht.schritt) * px16();
}

function yVon(pitch) {
  return LINEAL_PX + (sicht.pitchOben - pitch) * ZEILE_PX;
}

function schrittVonX(x) {
  return sicht.schritt + (x - KLAVIATUR_PX) / px16();
}

function pitchVonY(y) {
  return sicht.pitchOben - Math.floor((y - LINEAL_PX) / ZEILE_PX);
}

/** Wie die Skalenhilfe heisst — auch für die Standzeile und die Probe. */
function skalaText() {
  if (skalaTon < 0) return 'aus';
  return tonartName({ grundton: skalaTon, leiter: skalaArt });
}

function merkeSicht() {
  try {
    localStorage.setItem(SICHT_SCHLUESSEL, JSON.stringify({
      taktPx: sicht.taktPx,
      schritt: sicht.schritt,
      pitchOben: sicht.pitchOben,
      ghost: ghostWahl,
      skalaTon,
      skalaArt,
    }));
  } catch { /* privater Modus */ }
}

/**
 * Übernimmt einen Ausschnitt — und schreibt ihn an die Klappe.
 *
 * Die CSS-Variable ist die veröffentlichte Wahrheit, nicht eine Kopie:
 * Sie heisst `--takt` und trägt Pixel je Takt, wie in der Fläche. Wer
 * beide je koppeln will, hat dann nichts umzurechnen.
 */
function setzeSicht(neu, merken = true) {
  const s = klemmeSicht(quellenBindung ? {...neu,schritte:rollenSchritte(rolle)} : neu);
  const gleich = s.taktPx === sicht.taktPx && s.schritt === sicht.schritt
    && s.pitchOben === sicht.pitchOben;
  sicht = s;
  if (el.klappe) {
    el.klappe.style.setProperty('--takt', `${Math.round(s.taktPx * 100) / 100}px`);
  }
  if (merken) merkeSicht();
  grund();
  zeichneBald();
  return !gleich;
}

function grund() {
  // Nach jedem Löschen und nach jedem Holen aus dem Projekt hätte die Menge sonst
  // Kennungen, zu denen keine Note gehört — und `gewaehlt.size` wäre eine andere
  // Zahl als die der markierten Noten.
  auswahl = auswahlBeschneiden(auswahl, alsClips(rolle));
  const n = rolle.noten.length;
  const draussen = ausserhalb(rolle, sicht);
  const teile = [`${n} Note${n === 1 ? '' : 'n'}`];
  // Nur die gewählte Adresse steht in der Zeile, nicht „Global".
  if (quellenBindung) teile.unshift('Quelle: '+quellenBindung.muster.name);
  else if (ziel.art === 'deck') teile.unshift(adresseText(ziel));
  if (auswahl.ids.length > 0) teile.push(gewaehltText(auswahl, rolle));
  if (draussen > 0) teile.push(`${draussen} ausserhalb des Ausschnitts`);
  teile.push(istGesichert() ? 'gesichert' : 'nicht gesichert');
  grundtext = teile.join(' · ');
  // Der Zählstand steht auch als Attribut, wie `data-ungesichert` an der
  // Standzeile der Projektkarte. Der Text darüber trägt bis zu vier
  // Sekunden lang einen Bedienhinweis („E4 gesetzt"); wer den Zustand
  // wissen will, soll nicht auf das Ende einer Meldung warten müssen — und
  // eine Probe, die den Hinweis liest, misst die Meldung statt der Sache.
  if (el.stand) {
    el.stand.dataset.noten = String(n);
    el.stand.dataset.gewaehlt = String(auswahl.ids.length);
    el.stand.dataset.gesichert = String(istGesichert());
    // Der Ausschnitt als Zahlen: Eine Zoomstufe, die man nur sieht, lässt sich nicht
    // nachmessen.
    el.stand.dataset.px16 = String(Math.round(px16() * 10) / 10);
    el.stand.dataset.pitchOben = String(sicht.pitchOben);
    el.stand.dataset.schritt = String(Math.round(sicht.schritt * 100) / 100);
    el.stand.dataset.ghost = ghostWahl;
    el.stand.dataset.skala = skalaText();
    // Die Adresse als zwei Zahlen: „wohin gesichert wird" muss nachmessbar sein, ohne
    // einen Satz zu lesen.
    el.stand.dataset.ziel = quellenBindung ? 'quelle' : ziel.art === 'deck' ? ziel.deck : 'global';
    el.stand.dataset.muster = quellenBindung?.ziel.muster || '';
    el.stand.dataset.schritte = String(rollenSchritte(rolle));
    el.stand.dataset.platz = ziel.art === 'deck' ? String(ziel.platz) : '';
    // Das Vorhören als Zahlen.
    el.stand.dataset.vorhoeren = vorhoeren ? 'an' : 'aus';
    el.stand.dataset.tonAn = String(tonAnZahl);
    el.stand.dataset.tonAus = String(tonAusZahl);
    el.stand.dataset.tonOffen = String(tonbuch.offen.length);
    el.stand.dataset.tonWeit = String(tonWeitZahl);
    // Der Verlauf als Zahlen: Wie tief der Stapel in der Engine ist, und was sie zum
    // letzten Schreiben gesagt hat.
    el.stand.dataset.rueckgaengig = String(verlauf.rueckgaengig);
    el.stand.dataset.wiederholen = String(verlauf.wiederholen);
    el.stand.dataset.bearbeitung = bearbeitungWort;
    // Die Vorschlagsebene als Zahlen. Gemessenes und Gedeutetes getrennt:
    // `vorschlagSicher` ist die kleinste gemessene Sicherheit der Ebene,
    // `vorschlagMonophon` die Grenze des Verfahrens.
    el.stand.dataset.vorschlaege = String(vorschlaege.length);
    el.stand.dataset.vorschlagSicher = vorschlaege.length
      ? String(Math.round(Math.min(...vorschlaege.map((v) => v.sicherheit)) * 100) / 100)
      : '';
    el.stand.dataset.vorschlagMonophon = vorschlagStand
      ? String(vorschlagStand.monophon)
      : '';
    el.stand.dataset.groove = grooveTicks ? String(grooveTicks.length) : '0';
  }
  zeigeVerlauf();
  zeigeWerte();
  zeigeStand();
  // Gemeldet wird nur der Wechsel — `grund()` läuft nach jeder Geste, meist ohne dass sich am Sicherungsstand etwas
  // ändert.
  const gesichertJetzt = istGesichert();
  if (gesichertJetzt !== gesichertGemeldet) {
    gesichertGemeldet = gesichertJetzt;
    haken?.standGeaendert?.();
  }
}

/**
 * Die zwei Knöpfe — gesperrt, solange nichts da ist.
 *
 * Wer nie etwas gesichert hat, sieht zwei graue Knöpfe und keine Aufforderung.
 */
function zeigeVerlauf() {
  if (el.rueckgaengig) {
    el.rueckgaengig.disabled = verlauf.rueckgaengig <= 0;
    // Kein `title`: Die Sprechblase bleibt nach dem Klick stehen. Der Satz haengt am
    // Namen, damit ein Vorleser ihn hat.
    el.rueckgaengig.setAttribute('aria-label', verlauf.rueckgaengig > 0
      ? `Rückgängig, Strg+Z — zurück: ${verlauf.marke}`
      : 'Rückgängig, Strg+Z — noch nichts gesichert, das sich zurücknehmen liesse');
  }
  if (el.wiederholen) {
    el.wiederholen.disabled = verlauf.wiederholen <= 0;
    el.wiederholen.setAttribute('aria-label', verlauf.wiederholen > 0
      ? `Wiederholen, Strg+Y — wieder vor: ${verlauf.markeVor}`
      : 'Wiederholen, Strg+Y — nichts zurückgenommen, also nichts zu wiederholen');
  }
}

/**
 * Die drei Zahlenfelder — gesperrt ohne genau eine gewählte Note.
 *
 * Bei zwei gewählten Noten stünde in „Start" eine von beiden Zahlen, und
 * wer sie änderte, schöbe beide auf dieselbe Stelle. Das ist eine Geste,
 * die niemand gemeint hat; die Mehrfachauswahl bleibt dem Zug vorbehalten.
 */
function zeigeWerte() {
  const eine = auswahl.ids.length === 1
    ? rolle.noten.find((n) => n.id === auswahl.ids[0])
    : null;
  for (const [feld, wert] of [
    [el.wertStart, eine ? eine.schritt + 1 : ''],
    [el.wertDauer, eine ? eine.dauer : ''],
    [el.wertVelocity, eine ? eine.velocity : ''],
  ]) {
    if (!feld) continue;
    feld.disabled = !eine;
    // Nur schreiben, wenn sich etwas ändert.
    const neu = String(wert);
    if (feld.value !== neu) feld.value = neu;
  }
}

/** Was die Zahlenfelder gerade sagen — als Zahl oder `null` bei leer. */
function feldZahl(feld) {
  if (!feld) return null;
  const zahl = Number.parseFloat(feld.value);
  return Number.isFinite(zahl) ? zahl : null;
}

/**
 * Übernimmt die drei Zahlen auf die eine gewählte Note.
 *
 * Start steht in der Oberfläche ab 1, im Modell ab 0. Das Lineal über
 * dem Raster zählt die Sechzehntel ab 1, und ein Feld, das dieselbe Stelle
 * „0" nennt, wäre eine zweite Zählweise für dieselbe Sache.
 */
function uebernimmWerte(ereignis) {
  if (auswahl.ids.length !== 1) return;
  const id = auswahl.ids[0];
  const start = feldZahl(el.wertStart);
  const vorher = rolle.noten.find((n) => n.id === id);
  if (!vorher) return;
  const neu = notenWerte(rolle, id, {
    schritt: (!ereignis || ereignis.target === el.wertStart) && start !== null ? start - 1 : undefined,
    dauer: !ereignis || ereignis.target === el.wertDauer ? feldZahl(el.wertDauer) ?? undefined : undefined,
    velocity: !ereignis || ereignis.target === el.wertVelocity ? feldZahl(el.wertVelocity) ?? undefined : undefined,
  });
  if (neu === rolle) {
    zeigeWerte();
    return;
  }
  rolle = neu;
  const jetzt = rolle.noten.find((n) => n.id === id);
  geaendert();
  melde(`Note auf Sechzehntel ${jetzt.schritt + 1}, Dauer ${jetzt.dauer}, `
    + `Anschlag ${jetzt.velocity} — gesichert wird erst auf Knopfdruck.`);
}

/** Der Satz über die Auswahl — er meldet jede Änderung. */
function meldeAuswahl() {
  melde(gewaehltText(auswahl, rolle));
}

function geaendert() {
  zustandGeaendert(zRolle);
  grund();
  zeichneBald();
}

// ── Zeichnen ──────────────────────────────────────────────────────────
//
// Ein Canvas und kein Element je Zelle: 16 x 24 sind 384 Felder, und gezeichnet
// wird nur, wenn sich etwas geändert hat.

/**
 * Die Farben der Rolle — aus eigenen Merkmalen am Bild, nicht aus den
 * allgemeinen Tokens.
 *
 * Die `--pr-*`-Merkmale stehen in `schnitt.css`, je Thema einmal — dieselbe
 * Trennung, mit der die Wellenform ihren `--wf-*`-Namensraum führt.
 */
function farben() {
  const s = getComputedStyle(el.bild);
  const nimm = (name, ersatz) => (s.getPropertyValue(name) || '').trim() || ersatz;
  return {
    grund: nimm('--pr-grund', '#0c0c0b'),
    zeileWeiss: nimm('--pr-zeile-weiss', '#1d1d1b'),
    zeileSchwarz: nimm('--pr-zeile-schwarz', '#121211'),
    linie: nimm('--pr-linie', '#2f2e2b'),
    linieStark: nimm('--pr-linie-stark', '#6b6860'),
    lineal: nimm('--pr-lineal', '#1c1c1a'),
    linealSchrift: nimm('--pr-lineal-schrift', '#98958c'),
    tasteWeiss: nimm('--pr-taste-weiss', '#cfcabd'),
    tasteSchwarz: nimm('--pr-taste-schwarz', '#121211'),
    tasteSchrift: nimm('--pr-taste-schrift', '#141413'),
    note: nimm('--pr-note', '#d8d2c3'),
    noteGriff: nimm('--pr-note-griff', '#141413'),
    noteGewaehlt: nimm('--pr-note-gewaehlt', '#e6a23c'),
    noteRand: nimm('--pr-note-rand', '#f3dcae'),
    rahmen: nimm('--pr-rahmen', '#e6a23c'),
    skalaWeiss: nimm('--pr-skala-weiss', '#2b2a26'),
    skalaSchwarz: nimm('--pr-skala-schwarz', '#201f1c'),
    ghost: nimm('--pr-ghost', '#7c786e'),
    ghostSchrift: nimm('--pr-ghost-schrift', '#b3aea1'),
    aussen: nimm('--pr-aussen', '#0c0c0b'),
    // Die Ebene aus Audio. Eigener Farbton wie die Ghost-Ebene — sie ist eine andere
    // Sache und kein blasserer Fall der Note.
    vorschlag: nimm('--pr-vorschlag', '#6fb27b'),
    vorschlagSchrift: nimm('--pr-vorschlag-schrift', '#a9d2b1'),
  };
}

function zeichneBald() {
  if (zeichnenGeplant) return;
  zeichnenGeplant = true;
  window.requestAnimationFrame(() => {
    zeichnenGeplant = false;
    zeichne();
  });
}

function zeichne() {
  const c = el.bild;
  if (!c || !el.klappe || !el.klappe.open) return;
  const dpr = window.devicePixelRatio || 1;
  const wunsch = Math.round(BREITE * dpr);
  const hoch = Math.round(HOEHE * dpr);
  if (c.width !== wunsch || c.height !== hoch) {
    c.width = wunsch;
    c.height = hoch;
  }
  const ctx = c.getContext('2d');
  if (!ctx) return;
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  const f = farben();

  const px = px16();
  const klassen = leiterKlassen(skalaTon, skalaArt);
  const ghost = ghostListe.find((m) => m.id === ghostWahl) ?? null;

  ctx.fillStyle = f.grund;
  ctx.fillRect(0, 0, BREITE, HOEHE);

  // Alles Gerollte liegt in einem Beschnitt.
  ctx.save();
  ctx.beginPath();
  ctx.rect(KLAVIATUR_PX, LINEAL_PX, RASTER_PX, HOEHE - LINEAL_PX);
  ctx.clip();

  // Zeilen: schwarze Tasten dunkler, damit man die Oktave ohne Zählen
  // sieht — und leitereigene Zeilen schwach hinterlegt (Skalenhilfe).
  for (let i = 0; i < PITCH_ANZAHL; i += 1) {
    const pitch = sicht.pitchOben - i;
    const y = LINEAL_PX + i * ZEILE_PX;
    const schwarz = schwarzeTaste(pitch);
    if (inLeiter(klassen, pitch)) ctx.fillStyle = schwarz ? f.skalaSchwarz : f.skalaWeiss;
    else ctx.fillStyle = schwarz ? f.zeileSchwarz : f.zeileWeiss;
    ctx.fillRect(KLAVIATUR_PX, y, RASTER_PX, ZEILE_PX);
    ctx.fillStyle = f.linie;
    ctx.fillRect(KLAVIATUR_PX, y + ZEILE_PX - 1, RASTER_PX, 1);
  }

  // Senkrechte: jede Zählzeit kräftiger als das Sechzehntel. Die feinen fallen unter 6 px
  // weg — dieselbe Schwelle wie in der Fläche: vier Linien auf 24 px sind kein Raster mehr,
  // sondern eine graue Fläche.
  const ersterS = Math.floor(sicht.schritt);
  const letzterS = Math.ceil(sicht.schritt + schritteImBild(sicht.taktPx));
  for (let s = ersterS; s <= letzterS; s += 1) {
    const schlag = s % 4 === 0;
    if (!schlag && px < 6) continue;
    const x = Math.round(xVon(s));
    if (x < KLAVIATUR_PX) continue;
    ctx.fillStyle = schlag ? f.linieStark : f.linie;
    ctx.fillRect(x, LINEAL_PX, 1, HOEHE - LINEAL_PX);
  }

  // Hinter dem Muster wird es dunkel. Ein Muster hat 3840 Ticks; wer so weit
  // hinauszoomt, dass mehr als ein Takt ins Bild passt, sieht rechts Fläche, die
  // keine Note annimmt.
  const endeX = Math.max(KLAVIATUR_PX, xVon(rollenSchritte(rolle)));
  if (endeX < KLAVIATUR_PX + RASTER_PX) {
    ctx.globalAlpha = 0.55;
    ctx.fillStyle = f.aussen;
    ctx.fillRect(endeX, LINEAL_PX, KLAVIATUR_PX + RASTER_PX - endeX, HOEHE - LINEAL_PX);
    ctx.globalAlpha = 1;
  }

  // Die Ghost-Ebene: das zweite Muster, blass und in eigener Farbe.
  if (ghost) {
    for (const g of ghost.noten) {
      if (!imAusschnitt(g, sicht)) continue;
      const x = xVon(g.schritt);
      const y = yVon(g.pitch);
      const b = Math.max(2, xVon(g.schritt + g.dauer) - x - 1);
      ctx.globalAlpha = 0.32;
      ctx.fillStyle = f.ghost;
      ctx.fillRect(x + 1, y + 2, b - 1, ZEILE_PX - 5);
      ctx.globalAlpha = 0.7;
      ctx.strokeStyle = f.ghost;
      ctx.lineWidth = 1;
      ctx.strokeRect(x + 1.5, y + 2.5, Math.max(1, b - 2), ZEILE_PX - 6);
      ctx.globalAlpha = 1;
    }
  }

  // Die Vorschlagsebene aus Audio.
  //
  // Die Deckkraft ist die gemessene Sicherheit — `1 − Aperiodizität`, und nichts
  // sonst: Ein sicher erkannter Ton steht kräftig da, ein zweifelhafter verblasst.
  for (const v of vorschlaege) {
    if (!imAusschnitt(v, sicht)) continue;
    const x = xVon(v.schritt);
    const y = yVon(v.pitch);
    const b = Math.max(2, xVon(v.schritt + v.dauer) - x - 1);
    ctx.globalAlpha = 0.2 + 0.7 * v.sicherheit;
    ctx.fillStyle = f.vorschlag;
    ctx.fillRect(x + 1, y + 2, b - 1, ZEILE_PX - 5);
    ctx.globalAlpha = 1;
    ctx.strokeStyle = f.vorschlag;
    ctx.lineWidth = 1;
    ctx.setLineDash([3, 2]);
    ctx.strokeRect(x + 1.5, y + 2.5, Math.max(1, b - 2), ZEILE_PX - 6);
    ctx.setLineDash([]);
  }

  // Die Noten.
  //
  // Die Anschlagstärke steht in Höhe und Deckkraft.
  const voll = ZEILE_PX - 3;
  const gewaehlt = new Set(auswahl.ids);
  for (const n of rolle.noten) {
    if (!imAusschnitt(n, sicht)) continue;
    const drin = gewaehlt.has(n.id);
    const x = xVon(n.schritt);
    const y = yVon(n.pitch);
    const b = xVon(n.schritt + Math.min(n.dauer, rollenSchritte(rolle) - n.schritt)) - x - 1;
    const hoch = Math.max(3, Math.round(voll * (0.35 + 0.65 * (n.velocity / 127))));
    const rand = Math.round((voll - hoch) / 2);
    ctx.globalAlpha = 0.35 + 0.65 * (n.velocity / 127);
    ctx.fillStyle = drin ? f.noteGewaehlt : f.note;
    ctx.fillRect(x + 1, y + 1 + rand, b - 1, hoch);
    ctx.globalAlpha = 1;
    // Gewählt steht in der Farbe und in einem Rahmen um die ganze Zeile. Die Farbe
    // allein trägt nicht: Eine leise Note ist drei Pixel hoch und halb durchsichtig —
    // dort ist ein Farbwechsel kaum zu sehen.
    if (drin) {
      ctx.strokeStyle = f.noteRand;
      ctx.lineWidth = 1;
      ctx.strokeRect(x + 1.5, y + 1.5, b - 2, voll - 1);
    }
    // Der Anfassgriff für die Dauer. Er sitzt am rechten Rand, und das
    // Trefferfeld dahinter ist mit `KANTE_PX` bewusst grösser als der
    // Strich — ein Griff von zwei Pixeln wäre keiner.
    ctx.fillStyle = f.noteGriff;
    ctx.fillRect(x + b - 3, y + 1, 2, voll);
  }

  // Der Auswahlrahmen, solange er aufgezogen wird.
  if (rahmen) {
    const x = Math.min(rahmen.x0, rahmen.x1);
    const y = Math.min(rahmen.y0, rahmen.y1);
    const b = Math.abs(rahmen.x1 - rahmen.x0);
    const h = Math.abs(rahmen.y1 - rahmen.y0);
    ctx.globalAlpha = 0.15;
    ctx.fillStyle = f.rahmen;
    ctx.fillRect(x, y, b, h);
    ctx.globalAlpha = 1;
    ctx.strokeStyle = f.rahmen;
    ctx.lineWidth = 1;
    ctx.strokeRect(x + 0.5, y + 0.5, Math.max(1, b - 1), Math.max(1, h - 1));
  }

  // Die Ghost-Ebene trägt ihren Namen im Bild: Eine blasse Note ohne
  // Beschriftung wäre eine zweite Deutung derselben Fläche — sieht man den Namen,
  // ist es eine eigene Ebene. Zuletzt gezeichnet, damit keine Note darüber liegt,
  // und in der linken unteren Ecke, wo im Vorgabe-Ausschnitt die tiefsten Töne
  // stehen.
  if (ghost) {
    ctx.font = '10px system-ui, sans-serif';
    ctx.textBaseline = 'middle';
    const text = `Ghost: ${ghost.name}`;
    const breit = Math.ceil(ctx.measureText(text).width) + 10;
    const oben = HOEHE - 15;
    // Der Grund des Bildes und nicht der der Taktleiste. `--pr-lineal` liegt im
    // dunklen Thema sechs Stufen je Kanal neben der Zeilenfarbe — ein Schild, das man
    // nicht sieht, beschriftet nichts.
    ctx.globalAlpha = 0.92;
    ctx.fillStyle = f.grund;
    ctx.fillRect(KLAVIATUR_PX + 4, oben, breit, 13);
    ctx.globalAlpha = 1;
    ctx.strokeStyle = f.ghost;
    ctx.lineWidth = 1;
    ctx.strokeRect(KLAVIATUR_PX + 4.5, oben + 0.5, breit - 1, 12);
    ctx.fillStyle = f.ghostSchrift;
    ctx.fillText(text, KLAVIATUR_PX + 9, oben + 7);
  }

  // Auch die Vorschlagsebene trägt ihren Namen im Bild — und in ihm
  // steht, was gemessen und was gedeutet ist: „monophon" ist die Grenze des
  // Verfahrens, die Deckkraft ist die gemessene Sicherheit. Beides gehört
  // an die Ebene und nicht nur in eine Meldung, die nach vier Sekunden
  // verschwindet.
  if (vorschlaege.length) {
    ctx.font = '10px system-ui, sans-serif';
    ctx.textBaseline = 'middle';
    const text = `Aus Audio: ${vorschlaege.length} · monophon · Deckkraft = Sicherheit`;
    const breit = Math.ceil(ctx.measureText(text).width) + 10;
    const oben = HOEHE - 15 - (ghost ? 15 : 0);
    ctx.globalAlpha = 0.92;
    ctx.fillStyle = f.grund;
    ctx.fillRect(KLAVIATUR_PX + 4, oben, breit, 13);
    ctx.globalAlpha = 1;
    ctx.strokeStyle = f.vorschlag;
    ctx.lineWidth = 1;
    ctx.strokeRect(KLAVIATUR_PX + 4.5, oben + 0.5, breit - 1, 12);
    ctx.fillStyle = f.vorschlagSchrift;
    ctx.fillText(text, KLAVIATUR_PX + 9, oben + 7);
  }

  ctx.restore();

  // Die Taktleiste — 1 bis 4, die Zählzeiten des Takts. Sie hat einen
  // eigenen Beschnitt: Beim Rollen steht die erste sichtbare Zahl sonst
  // über der Klaviatur.
  ctx.fillStyle = f.lineal;
  ctx.fillRect(0, 0, BREITE, LINEAL_PX);
  ctx.save();
  ctx.beginPath();
  ctx.rect(KLAVIATUR_PX, 0, RASTER_PX, LINEAL_PX);
  ctx.clip();
  ctx.fillStyle = f.linealSchrift;
  ctx.font = '10px system-ui, sans-serif';
  ctx.textBaseline = 'middle';
  for (let s = Math.floor(ersterS / 4) * 4; s <= letzterS; s += 4) {
    if (s < 0 || s >= rollenSchritte(rolle)) continue;
    ctx.fillText(String(s / 4 + 1), xVon(s) + 4, LINEAL_PX / 2);
  }
  ctx.restore();

  // Die Klaviatur. Beschriftet wird jedes C — mehr Text passt bei 12 px
  // Zeilenhöhe nicht, und mehr braucht es zum Zählen auch nicht.
  for (let i = 0; i < PITCH_ANZAHL; i += 1) {
    const pitch = sicht.pitchOben - i;
    const y = LINEAL_PX + i * ZEILE_PX;
    const schwarz = schwarzeTaste(pitch);
    ctx.fillStyle = schwarz ? f.tasteSchwarz : f.tasteWeiss;
    ctx.fillRect(0, y, KLAVIATUR_PX - 1, ZEILE_PX - 1);
    if (pitch % 12 === 0) {
      ctx.fillStyle = f.tasteSchrift;
      ctx.fillText(notenText(pitch), 4, y + ZEILE_PX / 2);
    }
  }
  ctx.fillStyle = f.linieStark;
  ctx.fillRect(KLAVIATUR_PX - 1, 0, 1, HOEHE);
}

// ── Die Geste ─────────────────────────────────────────────────────────
//
// `aufDruck` sieht nur nach, was unter dem Zeiger liegt, und hinterlegt die
// Absicht. Den Zug führt `ziehe()`.

/** Die Tonhöhe an einer Bildhöhe, geklemmt auf den Ausschnitt. */
function pitchBei(y) {
  return klemme(pitchVonY(y), pitchUnten(sicht), sicht.pitchOben);
}

function stelle(e) {
  const c = el.bild;
  const r = c.getBoundingClientRect();
  const skalaX = r.width > 0 ? BREITE / r.width : 1;
  const skalaY = r.height > 0 ? HOEHE / r.height : 1;
  const x = (e.clientX - r.left) * skalaX;
  const y = (e.clientY - r.top) * skalaY;
  return {
    x,
    y,
    aufKlaviatur: x < KLAVIATUR_PX,
    imLineal: y < LINEAL_PX,
    schritt: Math.floor(schrittVonX(x)),
    rohSchritt: schrittVonX(x),
    pitch: pitchVonY(y),
  };
}

/** Die Tastenlage, wie `schnitt-auswahl.js` sie erwartet. */
function tasten(e) {
  return { strg: !!(e.ctrlKey || e.metaKey), umschalt: !!e.shiftKey };
}

/** Übernimmt eine neue Auswahl: beschnitten, geordnet, gezeichnet, gesagt. */
function waehle(neu, sagen = true) {
  auswahl = ordne(auswahlBeschneiden(neu, alsClips(rolle)), rolle);
  grund();
  zeichneBald();
  if (sagen) meldeAuswahl();
}

function aufDruck(e) {
  // Nur die primäre Taste des ersten Zeigers beginnt etwas — und genau die
  // beginnt auch bei `ziehe()` einen Zug. Bliebe die Absicht hier stehen,
  // verschluckte der nächste Pfeildruck sie (`lies()` gibt für `'nichts'` `null`),
  // und ein zweiter Finger überschriebe die des ersten.
  if (e.button !== 0 || !e.isPrimary) return;
  absicht = { art: 'nichts' };
  e.preventDefault();
  try { window.getSelection()?.removeAllRanges(); } catch { /* nicht überall da */ }
  // `preventDefault` nimmt dem Bild den Fokus, den ein Klick ihm sonst gäbe
  // — und ohne Fokus käme weder `Entf` noch `Escape` noch eine Pfeiltaste an.
  try { el.bild.focus({ preventScroll: true }); } catch { /* ohne Fokus eben ohne */ }
  const p = stelle(e);
  if (p.aufKlaviatur || p.imLineal) return;
  if (!imBereich(p.schritt, p.pitch, rollenSchritte(rolle))) return;
  const taste = tasten(e);
  const note = noteBei(rolle, p.rohSchritt, p.pitch);
  if (!note) {
    absicht = { art: 'rahmen', p0: p, taste };
    return;
  }
  // Ein Zug auf einer nicht gewählten Note wählt sie zuerst — aber nur ohne
  // Taste: Strg schaltet erst beim Loslassen um, und Umschalt spannt dann vom Anker.
  // Wer eine gewählte anfasst, behält die ganze Menge.
  if (!auswahl.ids.includes(note.id) && !taste.strg && !taste.umschalt) {
    waehle(auswahlKlick(auswahl, note.id, {}, alsClips(rolle)), false);
  }
  const rechts = xVon(note.schritt + note.dauer);
  // Die Anfasskante wächst nicht mit dem Zoom mit, aber sie schrumpft. Sieben
  // Pixel sind bei 34 px je Sechzehntel ein Fünftel der kürzesten Note; bei 8 px
  // wären sie fast die ganze.
  const kante = Math.min(KANTE_PX, px16() * 0.4);
  let art = 'verschieben';
  if (taste.umschalt) art = 'velocity';
  else if (p.x >= rechts - kante) art = 'laenge';
  absicht = { art, id: note.id, taste };

  // Vorhören: Der Druck auf eine Note lässt sie klingen, bis der Zeiger loslässt
  // — mit ihrer Anschlagstärke, nicht mit einer Vorgabe. Der Rahmen im Leeren kommt
  // hier nie an.
  zugTon = note.pitch;
  if (!tonDruecke(TON_ZUG, note.pitch, note.velocity)) meldeZuWeit(note.pitch);
}

/**
 * Der Zustand beim Zugbeginn.
 */
function zugAnfang(a) {
  const z = { ...a, rolle, rolle0: rolle, auswahl, auswahlJetzt: auswahl, weit: false };
  if (a.art === 'verschieben' || a.art === 'laenge') {
    z.ids = auswahl.ids.includes(a.id) ? [...auswahl.ids] : [a.id];
  }
  if (a.art === 'velocity') {
    const n = rolle.noten.find((x) => x.id === a.id);
    z.wert0 = n ? n.velocity : VELOCITY_VORGABE;
  }
  if (a.art === 'rahmen') {
    z.rechteck = { x0: a.p0.x, y0: a.p0.y, x1: a.p0.x, y1: a.p0.y };
  }
  return z;
}

function lies() {
  if (!el.klappe || !el.klappe.open) return null;
  if (absicht) {
    const a = absicht;
    absicht = null;
    return a.art === 'nichts' ? null : zugAnfang(a);
  }
  // Ohne vorangegangenen Druck kommt der Aufruf von der Tastatur: `ziehe()` legt die
  // Pfeiltasten auf denselben `bewege`-Weg. Verschoben wird dann die Auswahl.
  if (!auswahl.ids.length) return null;
  return zugAnfang({ art: 'verschieben', id: auswahl.anker, taste: {} });
}

function bewege(z, dx, dy, e) {
  // `einheit` bleibt 1, gerechnet wird hier — die eine Abweichung von der Regel
  // in `ziehen.js` („der Aufrufer rechnet nie selbst um"), und sie hat einen Grund:
  // Die Rolle hat zwei Raster, 34 px waagerecht und 12 px senkrecht. `ziehe()` kennt
  // nur eine Einheit; eine davon wäre falsch.
  const vonTaste = !!e && e.type === 'keydown';
  const weit = z.weit || vonTaste
    || Math.abs(dx) >= SCHWELLE_PX || Math.abs(dy) >= SCHWELLE_PX;

  if (z.art === 'velocity') {
    const stufen = Math.round(-dy / VELOCITY_PX);
    return { ...z, weit, rolle: velocitySetzen(z.rolle0, z.id, z.wert0 + stufen) };
  }
  if (z.art === 'laenge') {
    const dd = vonTaste ? dx : Math.round(dx / px16());
    return { ...z, weit, rolle: laengeUm(z.rolle0, z.ids, dd) };
  }
  if (z.art === 'rahmen') {
    if (!e || !Number.isFinite(e.clientX)) return z;
    const p = stelle(e);
    const rechteck = { x0: z.p0.x, y0: z.p0.y, x1: p.x, y1: p.y };
    const getroffen = imRahmen(z.rolle0, {
      schrittVon: schrittVonX(Math.min(rechteck.x0, rechteck.x1)),
      schrittBis: schrittVonX(Math.max(rechteck.x0, rechteck.x1)),
      pitchVon: pitchBei(Math.max(rechteck.y0, rechteck.y1)),
      pitchBis: pitchBei(Math.min(rechteck.y0, rechteck.y1)),
    });
    return {
      ...z,
      weit,
      rechteck,
      auswahlJetzt: ordne(auswahlMarquee(z.auswahl, getroffen, z.taste), z.rolle0),
    };
  }
  const ds = vonTaste ? dx : Math.round(dx / px16());
  const dp = vonTaste ? -dy : -Math.round(dy / ZEILE_PX);
  return { ...z, weit, rolle: verschieben(z.rolle0, z.ids, ds, dp) };
}

function vorschau(z, laeuft) {
  rolle = z.rolle;
  auswahl = z.auswahlJetzt ?? z.auswahl;
  rahmen = (laeuft && z.art === 'rahmen') ? z.rechteck : null;
  // Ein Rahmen ändert keine Note — er darf das Projekt also auch nicht als
  // ungesichert dastehen lassen.
  if (z.rolle !== z.rolle0) zustandGeaendert(zRolle);
  // Vorhören: hier hängt der einzige Ausgang eines abgebrochenen Zuges.
  // `ziehe()` ruft bei Escape und `pointercancel` nicht `ablegen`, sondern
  // genau diese Zeile mit `laeuft === false` — ohne sie bliebe nach jedem
  // Escape ein Ton stehen, bis die Verbindung fällt.
  if (!laeuft) tonZugLos();
  else if (z.art !== 'rahmen') tonZiehtMit(z);
  grund();
  zeichneBald();
}

/**
 * Zieht den gehaltenen Ton auf die Tonhöhe nach, die die Note gerade hat.
 *
 * Die neue Tonhöhe klingt, nicht nur der Startton. Ein stummer Zug über sechs
 * Halbtöne beantwortet die Frage nicht, die man beim Ziehen hat („ist es dieser
 * Ton?").
 */
function tonZiehtMit(z) {
  if (!vorhoeren || !tonWeg() || z.art !== 'verschieben') return;
  const note = (z.rolle?.noten ?? []).find((n) => n.id === z.id);
  if (!note || note.pitch === zugTon) return;
  zugTon = note.pitch;
  tonDruecke(TON_ZUG, note.pitch, note.velocity);
}

function ablegen(z) {
  rahmen = null;
  // Jeder Zeigerweg endet hier oder in `vorschau(…, false)` — und beide
  // lassen den gehaltenen Ton los. Ganz oben, vor jedem Ausstieg unten.
  tonZugLos();
  if (z.art === 'rahmen') {
    if (z.weit) { waehle(z.auswahlJetzt ?? auswahl); return; }
    const gesetzt = setzen(rolle, z.p0.schritt, z.p0.pitch);
    if (gesetzt === rolle) { melde('Zuerst eine passende Instrumentenspur für neue Noten wählen.'); return; }
    rolle = gesetzt;
    const neu = rolle.noten[rolle.noten.length - 1];
    auswahl = { ids: [neu.id], anker: neu.id };
    geaendert();
    melde(`${notenText(z.p0.pitch)} auf Sechzehntel ${z.p0.schritt + 1} gesetzt.`);
    // Vorhören: Eine frisch gesetzte Note wird kurz angespielt — sie entsteht beim
    // Loslassen, es gibt also keinen Zeiger mehr, der sie halten könnte. Die Meldung
    // darüber kommt nach der gewöhnlichen: Dass eine Note ausserhalb des Umfangs
    // liegt, ist die überraschendere Auskunft und soll die Zeile bekommen.
    if (!tonAnspielen(neu.pitch, neu.velocity)) meldeZuWeit(neu.pitch);
    return;
  }
  if (!z.weit) {
    // Auch hier: kein Zug, also ein Klick. Strg schaltet um, Umschalt spannt
    // vom Anker, ohne Taste bleibt genau diese Note übrig.
    waehle(auswahlKlick(z.auswahl, z.id, z.taste, alsClips(rolle)));
    return;
  }
  grund();
  zeichneBald();
  const note = rolle.noten.find((n) => n.id === z.id);
  if (!note) return;
  const viele = (z.ids ?? []).length > 1 ? `${z.ids.length} Noten · ` : '';
  if (z.art === 'velocity') {
    melde(`${notenText(note.pitch)} auf Anschlag ${note.velocity}.`);
    return;
  }
  if (z.art === 'laenge') {
    melde(`${viele}${notenText(note.pitch)} ueber ${note.dauer} Sechzehntel.`);
    return;
  }
  melde(`${viele}${notenText(note.pitch)} auf Sechzehntel ${note.schritt + 1} verschoben.`);
}

/**
 * Escape leert, Entf löscht die Menge.
 *
 * Gelöscht wird, was sichtbar markiert ist.
 *
 * Während eines Zuges kommt `Escape` hier nie an: `ziehe()` fängt es am
 * Dokument ab (`beiEsc`, mit `stopPropagation`) und bricht den Zug ab.
 */
function aufTaste(e) {
  // Strg+Z und Strg+Y gelten nur im Bild. Dieser Hörer hängt am Canvas; wer in
  // der Fläche darüber arbeitet, bekommt ihren eigenen Verlauf.
  if ((e.ctrlKey || e.metaKey) && !e.altKey) {
    const taste = e.key.toLowerCase();
    if (taste === 'z' || taste === 'y') {
      e.preventDefault();
      const tat = taste === 'z' ? 'rueckgaengig' : 'wiederholen';
      if (verlauf[tat] <= 0) {
        melde(tat === 'rueckgaengig'
          ? 'Nichts zum Zurücknehmen — erst sichern.'
          : 'Nichts zum Wiederholen.');
        return;
      }
      void fahre(tat);
      return;
    }
  }
  if (e.key === 'Escape') {
    // Erst loslassen, dann prüfen. Ohne Auswahl kehrt diese Funktion
    // gleich um; ein angespielter Ton soll trotzdem enden, wenn jemand
    // Escape drückt — das ist überall sonst die Notbremse.
    tonLos(null);
    if (!auswahl.ids.length) return;
    e.preventDefault();
    waehle(auswahlLeer(), false);
    melde('Auswahl geleert.');
    return;
  }
  if (e.key !== 'Delete' && e.key !== 'Backspace') return;
  e.preventDefault();
  // Entf hört nichts vor — was weg ist, klingt nicht. Ein noch offener Ton wird
  // dabei freigegeben, nicht verlängert.
  tonLos(null);
  if (!auswahl.ids.length) {
    melde('Nichts gewählt — erst eine Note anklicken oder einen Rahmen aufziehen.');
    return;
  }
  const wieviele = auswahl.ids.length;
  rolle = entfernen(rolle, auswahl.ids);
  auswahl = auswahlLeer();
  geaendert();
  melde(`${wieviele} Note${wieviele === 1 ? '' : 'n'} gelöscht.`);
}

/**
 * Das Rad: mit Strg zoomen, ohne Strg rollen.
 *
 * Fremd ist hier alles, was nicht das Bild einer offenen Klappe ist — ein Rad über
 * der zugeklappten Zeile rollt die Seite, wie es soll.
 *
 * Das Rad stellt keinen Wert: Es bewegt den Blick.
 */
function aufRad(e) {
  if (!el.klappe || !el.klappe.open) return;
  if (e.target !== el.bild) return;
  e.preventDefault();
  const dy = Number(e.deltaY) || 0;
  const dx = Number(e.deltaX) || 0;
  if (e.ctrlKey || e.metaKey) {
    const r = el.bild.getBoundingClientRect();
    const skalaX = r.width > 0 ? BREITE / r.width : 1;
    const x = (e.clientX - r.left) * skalaX - KLAVIATUR_PX;
    if (!setzeSicht(zoomeSicht(sicht, dy < 0 ? ZOOM_SCHRITT : 1 / ZOOM_SCHRITT, x))) return;
    melde(`Zoom ${Math.round(px16() * 10) / 10} px je Sechzehntel.`);
    return;
  }
  // Umschalt ist die übliche Umdeutung des Rades auf die Waagerechte; ein
  // Touchpad schickt sie von sich aus als `deltaX`.
  if (e.shiftKey || Math.abs(dx) > Math.abs(dy)) {
    const richtung = Math.sign(dx || dy) || 1;
    if (!setzeSicht(rolleSicht(sicht, richtung * RAD_SCHRITTE, 0))) return;
    melde(`Ausschnitt ab Sechzehntel ${Math.round(sicht.schritt) + 1}.`);
    return;
  }
  if (!dy) return;
  if (!setzeSicht(rolleSicht(sicht, 0, dy < 0 ? RAD_ZEILEN : -RAD_ZEILEN))) return;
  melde(`${notenText(pitchUnten(sicht))} bis ${notenText(sicht.pitchOben)}.`);
}

// ── Die Ebenen der Klappe: Ghost und Skala

/**
 * Füllt die Ghost-Wahl — und blendet sie ganz aus, wenn es nichts zu
 * wählen gibt.
 *
 * Ein Menü mit dem einzigen Eintrag „aus" wäre ein Bedienelement, das nichts tut.
 */
function zeigeGhostWahl() {
  if (!el.ghost || !el.ghostFeld) return;
  if (!ghostListe.some((m) => m.id === ghostWahl)) ghostWahl = '';
  el.ghostFeld.hidden = ghostListe.length === 0;
  const alt = el.ghost.value;
  el.ghost.textContent = '';
  const aus = document.createElement('option');
  aus.value = '';
  aus.textContent = 'aus';
  el.ghost.append(aus);
  for (const m of ghostListe) {
    const o = document.createElement('option');
    o.value = m.id;
    o.textContent = m.name;
    el.ghost.append(o);
  }
  el.ghost.value = ghostWahl;
  if (alt !== el.ghost.value) zeichneBald();
}

/** Kontext und Uebernahme fuer dieselben Ansichtsregler auf der Einstellungsseite. */
export function pianoRollEinstellungsStand() {
  return { projekt: haken?.projektName?.() ?? 'Ungesichert', muster: ghostListe.map(m => ({ id: m.id, name: m.name })) };
}
export function pianoRollEinstellungen(wert) {
  if (!el.klappe || !wert || typeof wert !== 'object') return;
  const neu = { ...sicht };
  for (const key of ['taktPx', 'schritt', 'pitchOben']) if (Number.isFinite(wert[key])) neu[key] = wert[key];
  if (Number.isFinite(wert.skalaTon)) skalaTon = klemme(wert.skalaTon, -1, 11);
  if (['dur', 'moll'].includes(wert.skalaArt)) skalaArt = wert.skalaArt;
  if (wert.ghost === '' || ghostListe.some(m => m.id === wert.ghost)) ghostWahl = wert.ghost;
  // Ein empfangender Blick schreibt nicht zurueck: Zwei verschiedene Ausschnitte
  // duerfen sonst endlos dieselbe geteilte Preference gegeneinander stellen.
  setzeSicht(neu, false);
  zeigeSkalaWahl(); if (el.skalaArt) el.skalaArt.value = skalaArt;
  zeigeGhostWahl(); grund(); zeichneBald();
}

// ── Die Adresswahl in der Klappe

/**
 * Füllt das Ziel-Menü: „Global" und so viele Decks, wie die Engine meldet.
 *
 * Die Länge von `status.decks[]` ist die Kanalzahl — dieselbe Quelle, aus der
 * das Deckband der Schnittseite seine Zeilen baut. Ein Menü mit sechzehn
 * Einträgen, von denen zwei existieren, wäre ein Griff ins Leere.
 */
function zeigeZielWahl() {
  zeigeQuellenBindung();
  if (el.ziel) {
    const soll = ['global', ...deckListe];
    const ist = [...el.ziel.options].map((o) => o.value);
    if (soll.length !== ist.length || soll.some((v, i) => v !== ist[i])) {
      el.ziel.textContent = '';
      for (const wert of soll) {
        const o = document.createElement('option');
        o.value = wert;
        o.textContent = wert === 'global' ? 'Global' : `Deck ${deckName(wert)}`;
        el.ziel.append(o);
      }
    }
    el.ziel.value = ziel.art === 'deck' ? ziel.deck : 'global';
  }
  if (el.platz) {
    el.platz.value = String(ziel.platz);
    // Gesperrt statt versteckt. Der Platz gehört zu einem Deck; ohne Deck gibt es
    // ihn nicht.
    el.platz.disabled = !!quellenBindung || ziel.art !== 'deck';
  }
}

/**
 * Wechselt die Adresse — und holt dabei das Muster der neuen.
 *
 * Ungesichert wird nicht gewechselt. Sonst wäre der Wechsel ein
 * stilles Löschen dessen, was gerade im Bild steht.
 */
function wechsleAdresse(neu) {
  const a = adresseKlemmen(neu);
  if (!quellenBindung && a.art === ziel.art && a.deck === ziel.deck && a.platz === ziel.platz) return;
  if (!istGesichert()) {
    zeigeZielWahl();
    melde('Erst sichern — beim Umschalten holt die Rolle das Muster der neuen Adresse, '
      + 'und was hier steht, waere weg.');
    return;
  }
  tonLos(null);
  quellenBindung = null;
  ziel = a;
  rolle = neueRolle();
  sicht = klemmeSicht({taktPx:sicht.taktPx,schritt:0,pitchOben:sicht.pitchOben});
  auswahl = auswahlLeer();
  ghostWahl = '';
  ghostListe = [];
  // Die Vorschläge fallen mit.
  vorschlaege = [];
  vorschlagStand = null;
  zeigeAudio();
  rolleNeuBinden();
  zeigeZielWahl();
  zeigeGhostWahl();
  grund();
  zeichneBald();
  melde(`Ziel: ${adresseText(ziel)}.`);
  void hole(false);
}

/**
 * Nimmt die Deckliste aus dem Statusbericht entgegen (`schnitt-decks.js`).
 *
 * Zehnmal je Sekunde gerufen.
 *
 * @param {string[]} decks Kürzel `a` … `p` in der Reihenfolge des Berichts
 */
export function pianoRollDecks(decks) {
  const liste = (Array.isArray(decks) ? decks : [])
    .map((d) => String(d ?? '').toLowerCase())
    .filter((d) => deckIndex(d) >= 0);
  if (liste.length === deckListe.length && liste.every((d, i) => d === deckListe[i])) return;
  deckListe = liste;
  // Wer die Kanalzahl herunterstellt, während die Rolle auf Deck G steht, säehe
  // sonst ein Ziel, an das kein Sichern mehr geht.
  if (!quellenBindung && ziel.art === 'deck' && !deckListe.includes(ziel.deck)) {
    ziel = adresseVorgabe();
    rolle = leeren(rolle);
    auswahl = auswahlLeer();
    rolleNeuBinden();
    melde('Dieses Deck meldet die Engine nicht mehr — die Rolle steht wieder auf Global.');
    grund();
    zeichneBald();
    // Der Bericht kann vor `ruestePianoRoll` eintreffen; ohne Haken gibt es
    // keinen Projektnamen und damit nichts zu holen.
    if (haken) void hole(false);
  }
  zeigeZielWahl();
}

// ── Der Weg zur Engine ────────────────────────────────────────────────

const REVISION_KOPF = 'x-hades-revision';

function adresse(name, erwartet, format = 'kanonisch', frage = null) {
  const t = `token=${encodeURIComponent(haken.token())}`;
  const r = erwartet ? `&erwartet=${encodeURIComponent(erwartet)}` : '';
  // Mit einer Frage kommt die Sitzung aus demselben Augenblick wie ihre Karte.
  const s = erwartet || format === 'bearbeitung' ? (frage ? frage.teil : sitzungsTeil()) : '';
  return `/projekt?name=${encodeURIComponent(name)}&${t}&format=${format}${r}${s}`;
}

/**
 * Nimmt die Zahlen des Bearbeitungsdienstes aus einer Antwort.
 *
 * Jede Antwort der Engine, die etwas geschrieben hat, trägt sie mit — die
 * Rolle muss also nicht nach jedem Schritt noch einmal fragen.
 */
function verlaufUebernehmen(stand) {
  verlauf.rueckgaengig = stand.rueckgaengig;
  verlauf.wiederholen = stand.wiederholen;
  verlauf.marke = stand.marke;
  verlauf.markeVor = stand.markeVor;
}

/**
 * Nimmt die Zahlen einer Antwort — und gibt sie an alle anderen Schreiber der Seite weiter (Karte, Bahn): Wer
 * den Stapel bewegt, bewegt ihn für alle, und kein Knopf soll dem Stand hinterherhinken, den ein anderer erzeugt
 * hat.
 *
 * Die Antwort gehört ihrer Sitzung. Eine Antwort aus einer alten Sitzung oder hinter einer jüngeren wird
 * verworfen — hier wie bei allen anderen, die die Zahlen hören.
 *
 * @param {object} daten die Antwort der Engine
 * @param {string|null} name das Projekt, zu dem sie gehört — `null` nur dort, wo es keines gibt
 * @param {object|null} [frage] aus `beginneVerlaufFrage`, beim Absenden festgehalten
 */
function nimmVerlauf(daten, name = null, frage = null) {
  if (!daten || typeof daten !== 'object') return;
  if (meldeVerlauf(daten, name, frage) === null) return;
  if (name !== null && name !== (haken?.projektName?.() ?? null)) return;
  verlaufUebernehmen(verlaufAus(daten));
  if (typeof daten.bearbeitung === 'string') bearbeitungWort = daten.bearbeitung;
}

/** Fragt die Engine, wie tief ihr Stapel für dieses Projekt ist. */
async function verlaufHolen() {
  const name = offenesProjekt(false);
  if (!name) return null;
  const frage = beginneVerlaufFrage(name, 'lesen');
  try {
    const gelesen = await fetch(adresse(name, null, 'bearbeitung', frage));
    if (!gelesen.ok) return null;
    const daten = await gelesen.json();
    nimmVerlauf(daten, name, frage);
    grund();
    return typeof daten.revision === 'string' ? daten.revision : null;
  } catch {
    return null;
  }
}

/**
 * Nimmt einen Schritt zurück oder wieder vor — in der Engine, über den Weg der Seite.
 *
 * Ungesicherte Noten stehen im Weg und bleiben stehen.
 */
async function fahre(tat) {
  const name = offenesProjekt();
  if (!name) return;
  if (typeof haken?.verlaufFahren !== 'function') {
    melde('Diese Seite reicht den Verlauf noch nicht an die Engine weiter — Rückgängig geht hier nicht.');
    return;
  }
  const knopf = tat === 'rueckgaengig' ? el.rueckgaengig : el.wiederholen;
  if (knopf) knopf.disabled = true;
  try {
    const r = await haken.verlaufFahren(tat, { entwurf: () => !istGesichert() });
    if (!r.ok) {
      // Die Absage der Engine hat die Tiefe schon nachgesehen (`holeVerlaufStand`) und an alle
      // gemeldet; hier steht nur der Satz.
      melde(r.satz);
      return;
    }
    grund();
    melde(`${tat === 'rueckgaengig' ? 'Zurückgenommen' : 'Wiederholt'}: ${r.schritt}`
      + `${r.flaeche ? '' : ' — die Fläche wurde nicht ersetzt, die Standzeile sagt warum'}`);
  } catch (fehler) {
    melde(`Verlauf nicht gefahren: ${fehler.message}`);
  } finally {
    zeigeVerlauf();
  }
}

/**
 * Liest die Noten neu, wenn ein anderer Weg die Datei bewegt hat (Karte, Bahn) — und nur, wenn hier
 * nichts Ungesichertes steht. Die Seite ruft es nach jedem Schritt der Historie.
 */
export async function pianoRollNeuLesen() {
  if (!haken) return;
  await hole(false);
}

/**
 * Das Projekt ist beim Laden der Seite bekannt geworden: Steht die Klappe der Rolle offen, holt sie jetzt
 * ihre Noten.
 *
 * Das Aufklappen holt, aber eine Klappe, die der letzte Besuch offen liess, klappt beim Laden nicht auf —
 * und zu dem Zeitpunkt, an dem die Rolle gebaut wird, kennt die Seite ihr Projekt noch nicht. Von selbst
 * holt die Rolle nie über ungesicherte Noten (`holenErlaubt`).
 */
export async function pianoRollProjektBereit() {
  if (!haken || !el.klappe?.open) return;
  await hole(false);
}

function offenesProjekt(sagen = true) {
  const name = haken.projektName?.();
  if (name) return name;
  if (sagen) melde('Kein Projekt offen — erst in der Projektkarte eines anlegen oder oeffnen.');
  return null;
}

// ── Quantisieren
//
// Die kleinste Oberfläche, die die Sache ganz bedienen kann. Ein Knopf und
// vier Zahlen.

/** Die Raster der Auswahl — Text und Wert, wie die Engine sie versteht. */
const Q_RASTER = [
  ['4', 'Viertel', { nenner: 4, triole: false }],
  ['8', 'Achtel', { nenner: 8, triole: false }],
  ['8t', 'Achtel-Triole', { nenner: 8, triole: true }],
  ['16', 'Sechzehntel', { nenner: 16, triole: false }],
  ['16t', 'Sechzehntel-Triole', { nenner: 16, triole: true }],
];

/**
 * Vorgabe: Sechzehntel, volle Stärke, gerader Swing, kein Humanize. Wer nur
 * auf den Knopf drückt, bekommt die gewöhnliche harte Quantisierung — und nichts,
 * wonach er nicht gefragt hat.
 *
 * Nicht gemerkt, aus demselben Grund wie die Adresse: Eine Einstellung, die
 * nach dem Neuladen still weiterwirkt, ist eine Geste, die niemand gemacht
 * hat.
 */
let quant = { raster: '16', staerke: 100, swing: 50, humanize: 0, seed: 0 };

function zahlFeld(id, beschriftung, min, max, wert) {
  const label = document.createElement('label');
  label.className = 'piano-roll-wahl piano-roll-zahl';
  const span = document.createElement('span');
  span.textContent = beschriftung;
  const feld = document.createElement('input');
  feld.type = 'number';
  feld.id = id;
  feld.min = String(min);
  feld.max = String(max);
  feld.step = '1';
  feld.value = String(wert);
  label.append(span, feld);
  return { label, feld };
}

/** Baut die Timing-Zeile und hängt sie über die Standzeile. */
function baueTimingzeile() {
  const koerper = el.klappe?.querySelector('.piano-roll-koerper');
  if (!koerper || !el.stand || document.getElementById('piano-roll-quantisieren')) return;

  const zeile = document.createElement('div');
  zeile.className = 'piano-roll-timing';
  zeile.setAttribute('role', 'group');
  zeile.setAttribute('aria-label', 'Timing der Piano-Roll');

  const knopf = document.createElement('button');
  knopf.type = 'button';
  knopf.className = 'knopf knopf-still knopf-schmal';
  knopf.id = 'piano-roll-quantisieren';
  // Die drei Punkte sagen, dass daneben noch etwas einzustellen ist — und
  // dass der Knopf danach wirklich etwas tut.
  knopf.textContent = 'Quantisieren…';

  const rasterLabel = document.createElement('label');
  rasterLabel.className = 'piano-roll-wahl';
  const rasterText = document.createElement('span');
  rasterText.textContent = 'Raster';
  const rasterWahl = document.createElement('select');
  rasterWahl.id = 'piano-roll-q-raster';
  for (const [wert, name] of Q_RASTER) {
    const option = document.createElement('option');
    option.value = wert;
    option.textContent = name;
    rasterWahl.append(option);
  }
  rasterWahl.value = quant.raster;
  rasterLabel.append(rasterText, rasterWahl);

  const staerke = zahlFeld('piano-roll-q-staerke', 'Stärke (%)', 0, 100, quant.staerke);
  const swing = zahlFeld('piano-roll-q-swing', 'Swing (%)', 0, 100, quant.swing);
  const humanize = zahlFeld('piano-roll-q-humanize', 'Humanize (Ticks)', 0, 960, quant.humanize);
  const seed = zahlFeld('piano-roll-q-seed', 'Seed', 0, 999999, quant.seed);

  zeile.append(knopf, rasterLabel, staerke.label, swing.label, humanize.label, seed.label);
  koerper.insertBefore(zeile, el.stand);

  el.quantisieren = knopf;
  el.qRaster = rasterWahl;
  el.qStaerke = staerke.feld;
  el.qSwing = swing.feld;
  el.qHumanize = humanize.feld;
  el.qSeed = seed.feld;

  knopf.addEventListener('click', () => { void quantisiere(); });
  // `change` und nicht `input` — dieselbe Begründung wie an den drei
  // Zahlenfeldern der Auswahl: Wer „40" tippt, tippt unterwegs „4".
  rasterWahl.addEventListener('change', liesTiming);
  for (const feld of [staerke.feld, swing.feld, humanize.feld, seed.feld]) {
    feld.addEventListener('change', liesTiming);
  }
}

/** Holt die vier Zahlen aus der Zeile und klemmt sie in ihren Bereich. */
function liesTiming() {
  const zahl = (feld, min, max, vorgabe) => {
    const wert = Math.round(Number(feld?.value));
    return Number.isFinite(wert) ? klemme(wert, min, max) : vorgabe;
  };
  quant = {
    raster: Q_RASTER.some(([wert]) => wert === el.qRaster?.value) ? el.qRaster.value : '16',
    staerke: zahl(el.qStaerke, 0, 100, 100),
    swing: zahl(el.qSwing, 0, 100, 50),
    humanize: zahl(el.qHumanize, 0, 960, 0),
    seed: zahl(el.qSeed, 0, 999999, 0),
  };
  // Zurückschreiben: Eine geklemmte Zahl, die im Feld anders steht als in der
  // Rechnung, wäre eine Anzeige, die lügt.
  if (el.qStaerke) el.qStaerke.value = String(quant.staerke);
  if (el.qSwing) el.qSwing.value = String(quant.swing);
  if (el.qHumanize) el.qHumanize.value = String(quant.humanize);
  if (el.qSeed) el.qSeed.value = String(quant.seed);
}

/**
 * Lässt die Engine das Muster dieser Adresse quantisieren.
 *
 * Quantisiert wird, was in der Datei steht — nicht, was hier im Bild liegt.
 * Deshalb die Absage bei ungesicherten Noten.
 */
async function quantisiere() {
  const name = offenesProjekt();
  if (!name) return;
  if (!istGesichert()) {
    melde('Erst „In das Projekt sichern" — quantisiert wird, was in der Datei steht.');
    return;
  }
  liesTiming();
  el.quantisieren.disabled = true;
  try {
    // In der Reihe dieses Projekts: Der Auftrag liest die Revision, wenn er an der Reihe ist — ein
    // Schreiben davor hat sie vielleicht gerade bewegt.
    await reiheFuer(name).lauf((lauf) => quantisiereImAuftrag(name, lauf));
  } catch (fehler) {
    melde(`Quantisieren fehlgeschlagen: ${fehler.message}`);
  } finally {
    el.quantisieren.disabled = false;
    zeigeVerlauf();
  }
}

async function quantisiereImAuftrag(name, lauf) {
  const quellenAuftrag = quellenBindung;
  const zielSchluessel = rollenSchluessel(name);
  // Noch einmal fragen, wenn der Auftrag dran ist: Wer in der Reihe wartete, hat vielleicht weiter
  // gearbeitet — und das anschliessende Holen nähme es mit.
  if (!istGesichert()) {
    melde('Erst „In das Projekt sichern" — quantisiert wird, was in der Datei steht.');
    return;
  }
  // Der Ausweis der Fläche: Gilt die Revision der Fläche noch als die der Datei, zieht die Quittung
  // sie nach (sonst läuft die nächste Sicherung der Fläche in einen Konflikt mit sich selbst).
  const ausweis = haken?.beginneTat?.(name) ?? null;
  // `lauf` ist der Ausweis aus der Reihe: Nach jedem `await` fragt der Auftrag, ob er noch gilt.
  const gelesen = await fetch(adresse(name), lauf ? { signal: lauf.signal } : undefined);
  if (lauf && !lauf.gilt()) return;
  if (!gelesen.ok) {
    melde(`Projekt „${name}" nicht lesbar (HTTP ${gelesen.status}).`);
    return;
  }
  const projekt = await gelesen.json();
  if (lauf && !lauf.gilt()) return;
  const revision = gelesen.headers.get(REVISION_KOPF) || 'neu';
  if (rollenSchluessel(name) !== zielSchluessel || !istGesichert()) return;
  if (quellenAuftrag) { if (!ausweis) throw Error('Die Schnittfläche zuerst sichern.'); pruefeNotenQuelle(projekt,quellenAuftrag); }
  const eintrag = Q_RASTER.find(([wert]) => wert === quant.raster);
  const raster = eintrag ? eintrag[2] : { nenner: 16, triole: false };
  const wunsch = {
    muster: quellenAuftrag?.ziel.muster || kennungen(projekt?.id ?? '', ziel).muster,
    start: raster,
    staerke: quant.staerke,
    swing: quant.swing,
    humanizeTicks: quant.humanize,
    seed: quant.seed,
  };
  // Die Groove-Vorlage aus Audio, wenn jemand sie gelegt hat. Sie geht mit
  // derselben Tat hinaus und wird damit auch mit demselben Rückgängig wieder weg —
  // eine zweite Route dafür wäre ein zweiter Weg an dieselben Noten.
  if (grooveTicks && grooveTicks.length) {
    wunsch.groove = {
      einsaetze: grooveTicks,
      raster,
      schritte: SCHRITTE,
      staerke: quant.staerke,
    };
  }
  // Der Angelpunkt des Abgleichs: Auf diese Revision beginnt dieser Auftrag zu schreiben.
  if (lauf) lauf.erwartet = revision;
  const frage = beginneVerlaufFrage(name, 'schreiben');
  const gelegt = await fetch(adresse(name, revision, 'timing', frage), {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(wunsch),
    ...(lauf ? { signal: lauf.signal } : {}),
  });
  // Die Engine kann geschrieben haben, auch wenn die Antwort zu spät kommt.
  if (lauf && !lauf.gilt()) return;
  if (gelegt.status === 409) {
    melde('Ein anderer Stand liegt bei der Engine — erst „Aus dem Projekt holen".');
    return;
  }
  if (!gelegt.ok) {
    melde(`Quantisieren ging nicht (HTTP ${gelegt.status}): ${await gelegt.text()}`);
    return;
  }
  const daten = await gelegt.json();
  if (lauf && !lauf.gilt()) return;
  nimmVerlauf(daten, name, frage);
  if (ausweis) {
    haken.quittiereTat?.(ausweis, revision, gelegt.headers.get(REVISION_KOPF) ?? daten.revision ?? null,gelegt.headers.get('x-hades-edit-revision')??daten.editRevision??null);
  }
  await hole(false);
  grund();
  const n = Number(daten.bewegt) || 0;
  melde(`${n} Note${n === 1 ? '' : 'n'} quantisiert `
    + `(${eintrag ? eintrag[1] : 'Sechzehntel'}, ${quant.staerke} %). `
    + 'Rückgängig nimmt es zurück.');
}

// ── Aus Audio: Noten und Groove vorschlagen
//
// Eine Klappe mit einem Feld und vier Knöpfen. Die Quelle ist eine Datei — der
// gewählte Clip der Fläche, wenn die Seite ihn weiterreicht, sonst ein Pfad, den
// jemand hineinschreibt.

/** Wie lang ein Vorschlagslauf höchstens misst — dieselbe Zahl wie die Engine. */
const AUDIO_FENSTER_S_MAX = 60;

/**
 * Zwei Wege, und der zweite geht immer. Reicht die Seite einen gewählten
 * Clip herein (`haken.quellePfad`), steht sein Pfad im Feld; sonst schreibt
 * man ihn hinein. Der Haken ist ausdrücklich freiwillig — die Rolle arbeitet
 * ohne ihn vollständig, sie fragt dann eben.
 */
function quelleVorschlag() {
  try {
    const pfad = haken?.quellePfad?.();
    return typeof pfad === 'string' ? pfad : '';
  } catch {
    return '';
  }
}

/** Baut die Audioklappe und hängt sie über die Standzeile. */
function baueAudiozeile() {
  const koerper = el.klappe?.querySelector('.piano-roll-koerper');
  if (!koerper || !el.stand || document.getElementById('piano-roll-audio')) return;

  const zeile = document.createElement('details');
  zeile.className = 'piano-roll-audio';
  zeile.id = 'piano-roll-audio-klappe';

  const griff = document.createElement('summary');
  griff.className = 'piano-roll-audio-griff';
  griff.textContent = 'Aus Audio…';

  const knopf = document.createElement('button');
  knopf.type = 'button';
  knopf.className = 'knopf knopf-still knopf-schmal';
  knopf.id = 'piano-roll-audio';
  knopf.textContent = 'Vorschlagen';

  const quelleLabel = document.createElement('label');
  quelleLabel.className = 'piano-roll-wahl piano-roll-quelle';
  const quelleText = document.createElement('span');
  quelleText.textContent = 'Quelle (Datei)';
  const quelle = document.createElement('input');
  quelle.type = 'text';
  quelle.id = 'piano-roll-audio-quelle';
  quelle.spellcheck = false;
  quelle.value = quelleVorschlag();
  quelleLabel.append(quelleText, quelle);

  const von = zahlFeld('piano-roll-audio-von', 'ab (s)', 0, 86400, 0);
  const bis = zahlFeld('piano-roll-audio-bis', 'bis (s)', 0, 86400, 8);
  const zahlen = document.createElement('div');
  zahlen.className = 'piano-roll-audio-zahlen';
  zahlen.append(von.label, bis.label);

  const uebernehmen = document.createElement('button');
  uebernehmen.type = 'button';
  uebernehmen.className = 'knopf knopf-still knopf-schmal';
  uebernehmen.id = 'piano-roll-audio-uebernehmen';
  uebernehmen.textContent = 'Übernehmen';

  const groove = document.createElement('button');
  groove.type = 'button';
  groove.className = 'knopf knopf-still knopf-schmal';
  groove.id = 'piano-roll-audio-groove';
  groove.textContent = 'Als Groove';

  const abbruch = document.createElement('button');
  abbruch.type = 'button';
  abbruch.className = 'knopf knopf-still knopf-schmal';
  abbruch.id = 'piano-roll-audio-abbruch';
  abbruch.textContent = 'Abbrechen';

  const taten = document.createElement('div');
  taten.className = 'piano-roll-audio-taten';
  taten.append(knopf, uebernehmen, groove, abbruch);

  const feld = document.createElement('div');
  feld.className = 'piano-roll-audio-feld';
  feld.append(quelleLabel, zahlen, taten);

  zeile.append(griff, feld);
  koerper.insertBefore(zeile, el.stand);

  el.audio = knopf;
  el.audioQuelle = quelle;
  el.audioVon = von.feld;
  el.audioBis = bis.feld;
  el.audioUebernehmen = uebernehmen;
  el.audioGroove = groove;
  el.audioAbbruch = abbruch;

  knopf.addEventListener('click', () => { void ausAudio(); });
  uebernehmen.addEventListener('click', () => { void uebernimmAudio(); });
  groove.addEventListener('click', alsGroove);
  abbruch.addEventListener('click', () => { void audioAbbrechen(); });
  zeigeAudio();
}

/**
 * Die vier Knöpfe — gesperrt, solange nichts da ist.
 *
 * Dieselbe Regel wie bei Rückgängig und Wiederholen: Wer nie einen Vorschlag
 * geholt hat, sieht graue Knöpfe und keine Aufforderung.
 */
function zeigeAudio() {
  if (el.audio) el.audio.disabled = audioLaeuft;
  if (el.audioAbbruch) el.audioAbbruch.disabled = !audioLaeuft;
  if (el.audioUebernehmen) el.audioUebernehmen.disabled = vorschlaege.length === 0;
  if (el.audioGroove) {
    const hat = !!(vorschlagStand && vorschlagStand.groove && vorschlagStand.groove.length);
    el.audioGroove.disabled = !hat && !grooveTicks;
    el.audioGroove.textContent = grooveTicks
      ? `Groove aus (${grooveTicks.length})`
      : 'Als Groove';
  }
}

/**
 * Rechnet die Antwort der Engine in die Koordinaten der Rolle um.
 *
 * Gerundet wird hier nichts. `schritt` und `dauer` bleiben gebrochen.
 */
function vorschlaegeAus(daten) {
  const liste = Array.isArray(daten?.noten) ? daten.noten : [];
  return liste.map((n, i) => ({
    id: `v${i + 1}`,
    schritt: Number(n.startTicks) / TICKS_JE_SCHRITT,
    dauer: Math.max(0.25, Number(n.dauerTicks) / TICKS_JE_SCHRITT),
    pitch: klemme(Math.round(Number(n.midi) || 0), PITCH_MIN, PITCH_MAX),
    velocity: klemme(Math.round(Number(n.velocity) || VELOCITY_VORGABE), 1, 127),
    // Gemessen: die Sicherheit ist das Gegenteil der Aperiodizität.
    sicherheit: klemme(1 - (Number(n.unsicherheit) || 0), 0, 1),
    cent: Number(n.cent) || 0,
    belegt: !!n.anschlagBelegt,
  })).filter((n) => Number.isFinite(n.schritt) && Number.isFinite(n.dauer));
}

/** Das Tempo des offenen Projekts — ohne Projekt die Vorgabe des Modells. */
async function tempoDesProjekts() {
  const name = offenesProjekt(false);
  if (!name) return 120;
  try {
    const gelesen = await fetch(adresse(name));
    if (!gelesen.ok) return 120;
    return projektTempo(await gelesen.json());
  } catch {
    return 120;
  }
}

/** Holt Vorschläge für den eingestellten Ausschnitt. */
async function ausAudio() {
  const pfad = (el.audioQuelle?.value || '').trim();
  if (!pfad) {
    melde('Erst eine Quelle nennen — ein Dateipfad im Feld daneben.');
    return;
  }
  const von = Math.max(0, feldZahl(el.audioVon) ?? 0);
  const bis = Math.max(von, feldZahl(el.audioBis) ?? (von + 8));
  const gekappt = bis - von > AUDIO_FENSTER_S_MAX;
  auftragNr += 1;
  audioLaeuft = true;
  zeigeAudio();
  melde(`Noten aus „${pfad}" werden gesucht — ${(bis - von).toFixed(1)} s, monophon.`);
  try {
    const tempo = await tempoDesProjekts();
    const frage = `/noten-vorschlag?pfad=${encodeURIComponent(pfad)}`
      + `&token=${encodeURIComponent(haken.token())}`
      + `&von_s=${von}&bis_s=${bis}&tempo=${tempo}&auftrag=${auftragNr}`;
    const antwort = await fetch(frage);
    if (!antwort.ok) {
      melde(`Kein Vorschlag (HTTP ${antwort.status}): ${await antwort.text()}`);
      return;
    }
    const daten = await antwort.json();
    vorschlaege = vorschlaegeAus(daten);
    vorschlagStand = {
      anzahl: vorschlaege.length,
      monophon: daten.monophon !== false,
      tempo: Number(daten.tempo) || tempo,
      rahmen: Number(daten.rahmen) || 0,
      stimmhaft: Number(daten.stimmhaft) || 0,
      arbeitBytes: Number(daten.arbeitBytes) || 0,
      groove: Array.isArray(daten.groove) ? daten.groove : [],
      vonS: Number(daten.vonS) || 0,
      bisS: Number(daten.bisS) || 0,
    };
    grund();
    zeichneBald();
    const n = vorschlaege.length;
    const nachsatz = gekappt
      ? ` Der Bereich ist auf ${AUDIO_FENSTER_S_MAX} s begrenzt.`
      : '';
    melde(`${n} ${n === 1 ? 'Vorschlag' : 'Vorschläge'} und ${vorschlagStand.groove.length} `
      + `Anschläge — monophon, ${Math.round(vorschlagStand.stimmhaft)} von `
      + `${vorschlagStand.rahmen} Rahmen stimmhaft.${nachsatz}`);
  } catch (fehler) {
    melde(`Vorschlag fehlgeschlagen: ${fehler.message}`);
  } finally {
    audioLaeuft = false;
    zeigeAudio();
  }
}

/** Sagt der Engine, dass auf diesen Lauf niemand mehr wartet. */
async function audioAbbrechen() {
  if (!auftragNr) return;
  try {
    const antwort = await fetch('/noten-vorschlag-abbruch'
      + `?token=${encodeURIComponent(haken.token())}&auftrag=${auftragNr}`,
    { method: 'POST' });
    const daten = antwort.ok ? await antwort.json() : null;
    melde(daten?.verworfen
      ? 'Lauf abgebrochen.'
      : `Nichts abzubrechen${daten?.grund ? ` (${daten.grund})` : ''}.`);
  } catch (fehler) {
    melde(`Abbruch ging nicht: ${fehler.message}`);
  }
}

/**
 * Macht aus den Vorschlägen Noten — und sichert sie in einem Schritt.
 *
 * Ein Vorschlag ist gebrochen, eine Note der Rolle liegt auf dem
 * Sechzehntel: Gerastet wird hier, und die Zahl derer, die dabei aus dem
 * Takt fallen, steht in der Meldung. Gesichert wird über `sichere()` — den
 * kanonischen Weg — und damit ist die Übernahme ein Rückgängig-Schritt.
 */
async function uebernimmAudio() {
  if (!vorschlaege.length) return;
  if (!offenesProjekt()) return;
  let neu = rolle;
  let gesetzt = 0;
  let draussen = 0;
  for (const v of vorschlaege) {
    const schritt = Math.round(v.schritt);
    if (schritt < 0 || schritt >= SCHRITTE) { draussen += 1; continue; }
    const vorher = neu;
    neu = setzen(neu, schritt, v.pitch, Math.max(1, Math.round(v.dauer)), v.velocity);
    if (neu !== vorher) gesetzt += 1; else draussen += 1;
  }
  if (!gesetzt) {
    melde('Kein Vorschlag liegt im Takt der Rolle — der Ausschnitt ist zu lang.');
    return;
  }
  rolle = neu;
  zustandGeaendert(zRolle);
  grund();
  zeichneBald();
  await sichere();
  melde(`${gesetzt} ${gesetzt === 1 ? 'Vorschlag' : 'Vorschläge'} auf das Sechzehntel gerastet `
    + `und gesichert${draussen ? `, ${draussen} ausserhalb des Takts verworfen` : ''}. `
    + 'Rückgängig nimmt es zurück.');
}

/**
 * Legt die Einsatzliste in die Timing-Zeile — oder nimmt sie wieder heraus.
 *
 * Sie wirkt nicht von selbst. Der Groove geht erst mit dem nächsten
 * „Quantisieren" an die Engine.
 */
function alsGroove() {
  if (grooveTicks) {
    grooveTicks = null;
    zeigeAudio();
    grund();
    melde('Groove wieder aus — „Quantisieren" rastet dann wie vorher.');
    return;
  }
  const liste = vorschlagStand?.groove ?? [];
  if (!liste.length) {
    melde('Kein Anschlag gefunden, aus dem eine Groove-Vorlage würde.');
    return;
  }
  grooveTicks = liste.map((t) => Math.round(Number(t) || 0));
  zeigeAudio();
  grund();
  melde(`${grooveTicks.length} Anschläge als Groove-Vorlage — sie wirkt beim `
    + 'nächsten „Quantisieren".');
}

/**
 * Sichert die Noten der Rolle ins offene Projekt — als ein Auftrag in der Reihe des Projekts.
 *
 * 1. Der Auftrag hält die Änderungsnummer fest, in dem Augenblick, in dem der Inhalt gebaut wird; eine
 *    Note, die danach entsteht, bleibt ungesichert, auch wenn die Antwort erst Sekunden später
 *    eintrifft.
 * 2. Die Rolle gehört zu einem Muster.
 */
async function sichere() {
  const name = offenesProjekt();
  if (!name) return;
  const schluessel = rollenSchluessel(name);
  if (zRolle.name === '') {
    // Noch nie an ein Projekt gebunden (Noten vor dem ersten Öffnen gesetzt): Sie gehören jetzt hierher.
    zRolle.name = schluessel;
  } else if (zRolle.name !== schluessel) {
    melde(`Die Rolle zeigt noch Noten aus „${zRolle.name.split('#')[0]}" — „Aus dem Projekt holen" `
      + `holt sie aus „${name}". Gesichert wird nichts, sonst landeten sie dort.`);
    return;
  }
  el.sichern.disabled = true;
  try {
    await reiheFuer(name).lauf((lauf) => sichereImAuftrag(name, schluessel, lauf));
  } catch (fehler) {
    melde(`Sichern fehlgeschlagen: ${fehler.message}`);
  } finally {
    el.sichern.disabled = false;
  }
}

async function sichereImAuftrag(name, schluessel, lauf) {
  if (quellenBindung) return sichereQuelle(name,schluessel,lauf);
  const ausweis = haken?.beginneTat?.(name) ?? null;
  // `lauf` ist der Ausweis aus der Reihe: Nach jedem `await` fragt der Auftrag, ob er noch gilt.
  const gelesen = await fetch(adresse(name), lauf ? { signal: lauf.signal } : undefined);
  if (lauf && !lauf.gilt()) return;
  if (!gelesen.ok) {
    melde(`Projekt „${name}" nicht lesbar (HTTP ${gelesen.status}) — erst die Flaeche sichern.`);
    return;
  }
  const projekt = await gelesen.json();
  if (lauf && !lauf.gilt()) return;
  const revision = gelesen.headers.get(REVISION_KOPF) || 'neu';
  if (zRolle.name !== schluessel) {
    melde('Die Rolle zeigt inzwischen ein anderes Muster — nichts gesichert.');
    return;
  }
  const auftrag = beginneSicherung(zRolle);
  const neu = alsProjekt(projekt, rolle, ziel);
  const mitgenommen = rolle.noten.length;
  // Echte Konkurrenz ist ein Konflikt: Hat jemand anderes die Noten dieses Musters geändert, seit die Rolle sie geholt
  // oder gesichert hat, wird nicht still darübergeschrieben. Die eigenen Noten bleiben stehen, die Karte bietet sie als Kopie
  // an („Beide behalten“), und ein zweiter Klick setzt sie bewusst durch — wie „Meinen Stand durchsetzen“ an der Fläche.
  const da = notenAbdruck(projekt);
  const ueber = `${schluessel}|${da}`;
  if (rollenBasis && rollenBasis.schluessel === schluessel && rollenBasis.abdruck !== da && durchsetzenUeber !== ueber) {
    durchsetzenUeber = ueber;
    haken?.fassungAlsKopie?.({
      alt: name,
      doc: neu,
      was: 'deine Noten',
      mehrzahl: true,
      satz: `Die Noten in „${name}" wurden inzwischen von anderer Seite geändert.`,
      nachher: (ergebnis) => rolleNachKopie(ergebnis, auftrag),
    });
    melde(`Die Noten in „${name}" wurden inzwischen von anderer Seite geändert — nichts gesichert, deine Noten stehen noch hier. `
      + 'Noch einmal „In das Projekt sichern" setzt sie durch, „Aus dem Projekt holen" lädt die anderen, '
      + 'und „Projekte…" bietet „Beide behalten“ an.');
    return;
  }
  // Der Angelpunkt des Abgleichs: Auf diese Revision beginnt dieser Auftrag zu schreiben.
  if (lauf) lauf.erwartet = revision;
  const frage = beginneVerlaufFrage(name, 'schreiben');
  const gelegt = await fetch(adresse(name, revision, 'kanonisch', frage), {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(neu),
    ...(lauf ? { signal: lauf.signal } : {}),
  });
  // Die Engine kann geschrieben haben, auch wenn die Antwort zu spät kommt.
  if (lauf && !lauf.gilt()) return;
  if (gelegt.status === 409) {
    // Die eigene Fassung geht als Angebot an die Karte: „Beide behalten“ rettet sie als Kopie.
    haken?.fassungAlsKopie?.({
      alt: name,
      doc: neu,
      was: 'deine Noten',
      mehrzahl: true,
      satz: 'Beim Sichern der Noten lag ein anderer Stand bei der Engine.',
      nachher: (ergebnis) => rolleNachKopie(ergebnis, auftrag),
    });
    melde('Ein anderer Stand liegt bei der Engine — die Flaeche hat inzwischen '
      + 'gesichert. Noch einmal auf „In das Projekt sichern".');
    return;
  }
  if (!gelegt.ok) {
    melde(`Sichern fehlgeschlagen (HTTP ${gelegt.status}): ${await gelegt.text()}`);
    return;
  }
  // Die Quittung trägt den Stand des Bearbeitungsdienstes mit.
  let daten = null;
  try { daten = await gelegt.json(); } catch { /* kein JSON, kein Verlauf */ }
  if (lauf && !lauf.gilt()) return;
  const neueRevision = gelegt.headers.get(REVISION_KOPF) ?? daten?.revision ?? null;
  // Verbucht wird, was dieser Auftrag mitgenommen hat — nicht „alles".
  sicherungFertig(zRolle, auftrag, neueRevision);
  // Die Noten, auf denen die Rolle jetzt sitzt, sind die eben geschriebenen.
  rollenBasis = { schluessel, abdruck: notenAbdruck(neu) };
  durchsetzenUeber = null;
  nimmVerlauf(daten, name, frage);
  if (ausweis) haken.quittiereTat?.(ausweis, revision, neueRevision,gelegt.headers.get('x-hades-edit-revision')??daten?.editRevision??null);
  grund();
  const wohin = ziel.art === 'deck' ? ` auf ${adresseText(ziel)}` : '';
  // Ein Schritt, den die Engine nicht kennt, fällt nicht still durch.
  // Er ist geschrieben — aber Rückgängig kommt nicht dahinter zurück, und
  // das gehört in denselben Satz wie das Sichern.
  const nachsatz = bearbeitungWort === 'unbekannt'
    ? ` Zurücknehmen geht hier nicht: ${verlaufAus(daten).grund || 'Der Schritt hat mehr geändert als Noten.'}`
    : '';
  // Und wer während des Sicherns weitergearbeitet hat, hört es: Das Neue ist nicht dabei.
  const spaeter = istGesichert()
    ? ''
    : ' Was seither dazukam, ist noch nicht gesichert.';
  // Die Zahl ist die des Auftrags, nicht die des Bildes von jetzt.
  melde(`${mitgenommen} Note${mitgenommen === 1 ? '' : 'n'}`
    + ` in „${name}"${wohin} gesichert.${nachsatz}${spaeter}`);
}

/**
 * Holt die Noten aus dem offenen Projekt.
 *
 * `vonHand = false` beim Aufklappen: Wer die Klappe öffnet, ohne ein Projekt offen
 * zu haben, bekommt keine Fehlermeldung — er sieht eine leere Rolle, und das ist
 * die richtige Auskunft.
 *
 * Von selbst holt die Rolle nie über ungesicherte Noten.
 */
async function hole(vonHand = true) {
  const name = offenesProjekt(vonHand);
  if (!name) return;
  if (!holenErlaubt(zRolle, vonHand)) return;
  const schluessel = rollenSchluessel(name);
  const absichtNr = beginneAbsicht(zRolle, schluessel, !vonHand);
  try {
    const gelesen = await fetch(adresse(name));
    if (!gelesen.ok) {
      if (vonHand) melde(`Projekt „${name}" nicht lesbar (HTTP ${gelesen.status}).`);
      return;
    }
    const projekt = await gelesen.json();
    const bindung = quellenBindung;
    if (bindung && bindung.projekt !== name) { melde('Die Rolle gehört noch zu einem anderen Projekt. Eine Quelle im aktuellen Abschnitt öffnen.'); return; }
    const echt = bindung ? projekt.patterns?.find(m=>m.id===bindung.ziel.muster) : null;
    if (bindung && !echt) { melde('Diese Musterquelle existiert in diesem Stand nicht mehr. Den Abschnitt neu öffnen.'); return; }
    const neueRolleQuelle = echt ? rolleAusMuster(echt,projekt.ppq,rolle.trackId,rolle.idBasis) : null;
    const urteil = uebernimm(zRolle, absichtNr, schluessel, gelesen.headers.get(REVISION_KOPF));
    if (urteil !== 'ok') {
      if (vonHand && urteil === 'geaendert') melde('Die Noten wurden inzwischen bearbeitet — nichts ersetzt.');
      return;
    }
    rolle = neueRolleQuelle || ausProjekt(projekt, ziel);
    // Die Noten, auf denen die Rolle jetzt sitzt: Ein späteres Sichern vergleicht gegen sie.
    rollenBasis = bindung ? null : { schluessel, abdruck: notenAbdruck(projekt) };
    durchsetzenUeber = null;
    if (bindung) { bindung.muster = JSON.parse(JSON.stringify(echt)); bindung.revision = gelesen.headers.get(REVISION_KOPF); setzeSicht(sicht); }
    // Die Ghost-Kandidaten kommen aus demselben Dokument: jedes Muster des Projekts,
    // das nicht das gezeigte ist.
    ghostListe = bindung ? [] : andereMuster(projekt, ziel);
    zeigeGhostWahl();
    // Die Auswahl fällt mit. `ausProjekt` vergibt die Kennungen neu (`n1`, `n2`,
    // …).
    auswahl = auswahlLeer();
    grund();
    zeichneBald();
    // Wer die Noten holt, holt auch den Stand der Knöpfe. Ein zweiter Weg an dieselbe
    // Zahl wäre eine zweite Wahrheit; hier ist es derselbe Dienst, nur die andere
    // Sicht auf dieselbe Datei.
    void verlaufHolen();
    if (vonHand) {
      melde(`${rolle.noten.length} Note${rolle.noten.length === 1 ? '' : 'n'} aus „${name}" geholt.`);
    }
  } catch (fehler) {
    if (vonHand) melde(`Holen fehlgeschlagen: ${fehler.message}`);
  }
}

/** Die Adresse, wie `seqZeitlinieAktivieren` sie trägt: Kürzel oder `null`. */
function seqDeck() {
  return ziel.art === 'deck' ? ziel.deck : null;
}

/**
 * Ob die Haken der Seite die Adresse überhaupt weiterreichen.
 *
 * Gemessen wird die Stelligkeit, und das ist Absicht: Ein Haken der
 * Form `(id, projekt) => sende(seqZeitlinieAktivieren(id, projekt))` wirft
 * ein drittes Argument stillschweigend weg — die Engine bekäme dann
 * `seqDeck: null` und spielte das globale Muster, während die Klappe
 * „Deck C" zeigt. Lieber eine Absage als ein falsches Muster.
 */
function deckWegOffen() {
  return typeof haken?.zeitlinieAn === 'function' && haken.zeitlinieAn.length >= 3
    && typeof haken?.zeitlinieAus === 'function' && haken.zeitlinieAus.length >= 2;
}

/** Der Satz für den Fall, dass die Seite die Adresse nicht weiterreicht. */
const KEIN_DECKWEG = 'Diese Seite reicht die Deckwahl noch nicht an die Engine weiter — '
  + 'die Noten sind gesichert, gespielt wird nur Global.';

function spiele() {
  if (quellenBindung) { void spieleQuelle(); return; }
  const name = offenesProjekt();
  if (!name) return;
  if (!istGesichert()) {
    melde('Erst sichern — die Engine spielt, was auf der Platte liegt, nicht was im Bild steht.');
    return;
  }
  if (seqDeck() && !deckWegOffen()) {
    melde(KEIN_DECKWEG);
    return;
  }
  wartetAuf = haken.neueId();
  melde(`Zeitlinie aus „${name}" (${adresseText(ziel)}) wird uebersetzt …`);
  haken.zeitlinieAn(wartetAuf, name, { seqDeck: seqDeck() });
}

function halte() {
  if (quellenBindung) { const r=haken?.vorhoerStopp?.();if(r?.grund)melde(r.grund);return; }
  if (seqDeck() && !deckWegOffen()) {
    melde(KEIN_DECKWEG);
    return;
  }
  wartetAuf = haken.neueId();
  haken.zeitlinieAus(wartetAuf, seqDeck());
}

/** Die Antwort auf `seqZeitlinieAktivieren` und `seqZeitlinieStopp`. */
export function pianoRollZeitlinie(ereignis) {
  if (wartetAuf === null || ereignis.id !== wartetAuf) return;
  wartetAuf = null;
  if (!ereignis.aktiv) {
    melde('Zeitlinie angehalten.');
    return;
  }
  melde(`Zeitlinie laeuft: Quelle ${ereignis.quelle}, ${ereignis.ereignisse} Ereignisse, `
    + `${ereignis.spuren} Spur${ereignis.spuren === 1 ? '' : 'en'}.`);
}

/**
 * Eine Absage auf genau diesen Befehl — fremde zählen hier nicht.
 *
 * Der Aufrufer bricht dann ab, statt dieselbe Absage ein zweites Mal zu deuten.
 */
export function pianoRollFehler(ereignis) {
  if (wartetAuf === null || ereignis.id !== wartetAuf) return false;
  wartetAuf = null;
  melde(`Zeitlinie abgelehnt: ${ereignis.message ?? ''}`);
  return true;
}

// ── Aufbau ────────────────────────────────────────────────────────────

function merkeKlappe() {
  try {
    localStorage.setItem(KLAPPE_SCHLUESSEL, el.klappe.open ? 'auf' : 'zu');
  } catch { /* privater Modus */ }
}

/**
 * Holt den Ausschnitt aus dem Speicher — und die CSS-Vorgabe, wenn dort
 * nichts liegt.
 *
 * Ohne Speicherstand gilt, was in `schnitt.css` an `.piano-roll` steht
 * (`--takt: 544px`). Damit ist der Vorgabe-Massstab eine Zahl im
 * Stylesheet und keine zweite im Code.
 */
function holeSicht() {
  const ausCss = parseFloat(getComputedStyle(el.bild).getPropertyValue('--takt'));
  let gemerkt = null;
  try { gemerkt = JSON.parse(localStorage.getItem(SICHT_SCHLUESSEL) || 'null'); } catch { /* egal */ }
  const grundlage = sichtVorgabe();
  if (Number.isFinite(ausCss) && ausCss > 0) grundlage.taktPx = ausCss;
  if (gemerkt && typeof gemerkt === 'object') {
    if (Number.isFinite(gemerkt.taktPx)) grundlage.taktPx = gemerkt.taktPx;
    if (Number.isFinite(gemerkt.schritt)) grundlage.schritt = gemerkt.schritt;
    if (Number.isFinite(gemerkt.pitchOben)) grundlage.pitchOben = gemerkt.pitchOben;
    if (typeof gemerkt.ghost === 'string') ghostWahl = gemerkt.ghost;
    if (Number.isFinite(gemerkt.skalaTon)) skalaTon = klemme(gemerkt.skalaTon, -1, 11);
    if (gemerkt.skalaArt === 'moll' || gemerkt.skalaArt === 'dur') skalaArt = gemerkt.skalaArt;
  }
  sicht = klemmeSicht(grundlage);
}

/** Bringt die beiden Skalen-Menüs auf den Stand des Zustands. */
function zeigeSkalaWahl() {
  if (el.skalaTon) el.skalaTon.value = skalaTon < 0 ? '' : String(skalaTon);
  if (el.skalaArt) el.skalaArt.disabled = skalaTon < 0;
}

/**
 * Hängt die Piano-Roll in die Schnittseite.
 *
 * `wahl` geht als drittes Argument in `seqZeitlinieAktivieren`, `seqDeck` als zweites in
 * `seqZeitlinieStopp`. Ein Haken ohne diese Argumente wird erkannt (`deckWegOffen`) und sagt ab, statt
 * das falsche Muster zu spielen.
 *
 * @param {{ projektName: () => (string|null), token: () => string, neueId: () => number, zeitlinieAn:
 *   (id: number, projekt: string, wahl: {seqDeck: string|null}) => void, zeitlinieAus: (id: number,
 *   seqDeck: string|null) => void, quellePfad?: () => (string|null), beginneTat?: (name: string) =>
 *   (object|null), quittiereTat?: (ausweis: object, basis: string|null, revision: string|null) =>
 *   boolean, verlaufFahren?: (tat: string, optionen: {entwurf?: () => boolean}) => Promise<object>,
 *   standGeaendert?: () => void, }} h `beginneTat` und `quittiereTat` sind der Ausweis der Fläche: Wer
 *   die Datei schreibt, ohne die Fläche zu ändern, quittiert seine Revision, statt die nächste
 *   Sicherung der Fläche in einen Konflikt mit sich selbst laufen zu lassen. `verlaufFahren` ist der
 *   gemeinsame Weg eines Schrittes der Engine-Historie. `standGeaendert` sagt der Seite, dass die Rolle
 *   Noten bekommen oder gesichert hat (U04.1: der Projektkopf nennt offene Noten). Alle vier sind
 *   freiwillig.
 */
export function ruestePianoRoll(h) {
  haken = h;
  // Die Zahlen der Engine über ihre Historie gelten für alle Schreiber der Seite: Erzeugt die Fläche
  // oder die Bahn einen Schritt, stellen sich die zwei Knöpfe hier von selbst um.
  beobachteVerlauf((stand, name) => {
    if (name !== null && name !== (haken?.projektName?.() ?? null)) return;
    verlaufUebernehmen(stand);
    grund();
  });
  el.klappe = document.getElementById('piano-roll');
  el.bild = document.getElementById('piano-roll-bild');
  el.stand = document.getElementById('piano-roll-stand');
  el.sichern = document.getElementById('piano-roll-sichern');
  el.holen = document.getElementById('piano-roll-holen');
  el.spielen = document.getElementById('piano-roll-spielen');
  el.stopp = document.getElementById('piano-roll-stopp');
  el.leeren = document.getElementById('piano-roll-leeren');
  el.rueckgaengig = document.getElementById('piano-roll-rueckgaengig');
  el.wiederholen = document.getElementById('piano-roll-wiederholen');
  el.wertStart = document.getElementById('piano-roll-start');
  el.wertDauer = document.getElementById('piano-roll-dauer');
  el.wertVelocity = document.getElementById('piano-roll-velocity');
  el.ghostFeld = document.getElementById('piano-roll-ghost-feld');
  el.ghost = document.getElementById('piano-roll-ghost');
  el.ziel = document.getElementById('piano-roll-ziel');
  el.platz = document.getElementById('piano-roll-platz');
  el.vorhoeren = document.getElementById('piano-roll-vorhoeren');
  el.skalaTon = document.getElementById('piano-roll-skala-ton');
  el.skalaArt = document.getElementById('piano-roll-skala-art');
  if (!el.klappe || !el.bild) return;
  // Die Timing-Zeile bringt die Rolle selbst mit, die Audiozeile ebenso. Beide
  // entstehen hier und nicht in `schnitt.html`: Eine Klappe, deren Markup und
  // Verhalten in zwei Dateien liegen, ist zweimal zu pflegen.
  baueQuellenZeile();
  baueTimingzeile();
  baueAudiozeile();

  // Zu per Vorgabe.
  let offen = false;
  try { offen = localStorage.getItem(KLAPPE_SCHLUESSEL) === 'auf'; } catch { /* egal */ }
  el.klappe.open = offen;
  el.klappe.addEventListener('toggle', () => {
    merkeKlappe();
    if (el.klappe.open) {
      zeichneBald();
      // Der gewählte Clip, wenn die Seite ihn hereinreicht — aber nur in ein leeres
      // Feld. Wer einen Pfad hineingeschrieben hat, soll ihn beim Auf- und Zuklappen
      // nicht verlieren.
      if (el.audioQuelle && !el.audioQuelle.value.trim()) {
        el.audioQuelle.value = quelleVorschlag();
      }
      void hole(false);
      return;
    }
    // Zugeklappt hört niemand vor.
    tonLos(null);
  });

  el.bild.style.width = `${BREITE}px`;
  el.bild.style.height = `${HOEHE}px`;
  el.bild.draggable = false;
  el.bild.tabIndex = 0;
  // Die Reihenfolge ist tragend: `aufDruck` muss vor dem `pointerdown` aus
  // `ziehe()` laufen, sonst fragt `ziehe()` eine Absicht ab, die noch niemand
  // hinterlegt hat.
  el.bild.addEventListener('pointerdown', aufDruck);
  el.bild.addEventListener('dragstart', (e) => e.preventDefault());
  el.bild.addEventListener('contextmenu', (e) => e.preventDefault());
  el.bild.addEventListener('keydown', aufTaste);
  // Die Notbremse des Vorhörens. `ziehe()` kennt `pointerup`, `pointercancel`
  // und Escape; verliert das Bild den Zeiger auf einem vierten Weg — Element
  // ersetzt, Geste vom Betriebssystem übernommen —, kommt keines davon an.
  el.bild.addEventListener('lostpointercapture', () => tonZugLos());
  window.addEventListener('blur', () => tonLos(null));
  window.addEventListener('pagehide', () => tonLos(null));
  el.bild.addEventListener('wheel', aufRad, { passive: false });
  ziehe(el.bild, {
    lies,
    bewege,
    vorschau,
    ablegen,
    aktiv: () => !!el.klappe && el.klappe.open,
    // Pixel herein (siehe `bewege`), und eine Pfeiltaste ist genau ein
    // Rasterschritt — nicht sechzehn wie bei einem frei liegenden Panel.
    einheit: 1,
    schritt: 1,
    fein: 1,
  });

  el.sichern?.addEventListener('click', () => { void sichere(); });
  el.holen?.addEventListener('click', () => { void hole(); });
  el.rueckgaengig?.addEventListener('click', () => { void fahre('rueckgaengig'); });
  el.wiederholen?.addEventListener('click', () => { void fahre('wiederholen'); });
  // `change` und nicht `input` — dieselbe Begründung wie an jedem
  // Zahlenfeld der Schnittseite: Wer „12" tippt, tippt unterwegs „1", und
  // eine Note, die dabei kurz auf Sechzehntel 1 springt, ist eine Geste,
  // die niemand gemacht hat.
  for (const feld of [el.wertStart, el.wertDauer, el.wertVelocity]) {
    feld?.addEventListener('change', uebernimmWerte);
  }
  el.spielen?.addEventListener('click', spiele);
  el.stopp?.addEventListener('click', halte);
  el.leeren?.addEventListener('click', () => {
    if (rolle.noten.length === 0) return;
    rolle = leeren(rolle);
    auswahl = auswahlLeer();
    melde('Alle Noten weg — gesichert wird erst auf Knopfdruck.');
    geaendert();
  });

  // Beide Ebenen sind aus per Vorgabe und bleiben es, bis jemand wählt.
  el.ghost?.addEventListener('change', () => {
    ghostWahl = el.ghost.value;
    const m = ghostListe.find((x) => x.id === ghostWahl);
    merkeSicht();
    grund();
    zeichneBald();
    melde(m
      ? `Ghost-Ebene: „${m.name}" mit ${m.noten.length} Note${m.noten.length === 1 ? '' : 'n'}.`
      : 'Ghost-Ebene aus.');
  });
  // Die Adresswahl — Vorgabe Global, und dort bleibt sie, bis jemand wählt.
  // Beide Menüs gehen durch dieselbe Tür: Es gibt eine Stelle, an der sich
  // entscheidet, wessen Muster die Rolle zeigt.
  el.ziel?.addEventListener('change', () => {
    wechsleAdresse(el.ziel.value === 'global'
      ? adresseVorgabe()
      : { art: 'deck', deck: el.ziel.value, platz: ziel.platz });
  });
  el.platz?.addEventListener('change', () => {
    wechsleAdresse({ art: 'deck', deck: ziel.deck, platz: parseInt(el.platz.value, 10) });
  });

  // Das Vorhören — aus per Vorgabe, und der Schalter ist die einzige Stelle, an der
  // es angeht.
  el.vorhoeren?.addEventListener('change', () => {
    vorhoeren = !!el.vorhoeren.checked;
    if (!vorhoeren) tonLos(null);
    grund();
    if (!vorhoeren) { melde('Vorhören aus.'); return; }
    melde(tonWeg()
      ? `Vorhören an — gedrückte und frisch gesetzte Noten klingen, ${notenText(NOTE_MIN)} `
        + `bis ${notenText(NOTE_MAX)}.`
      : KEIN_TONWEG);
  });

  el.skalaTon?.addEventListener('change', () => {
    const roh = el.skalaTon.value;
    skalaTon = roh === '' ? -1 : klemme(parseInt(roh, 10), 0, 11);
    zeigeSkalaWahl();
    merkeSicht();
    grund();
    zeichneBald();
    melde(skalaTon < 0 ? 'Skalenhilfe aus.'
      : `Skalenhilfe ${skalaText()} — sie hinterlegt nur, sie verbietet nichts.`);
  });
  el.skalaArt?.addEventListener('change', () => {
    skalaArt = el.skalaArt.value === 'moll' ? 'moll' : 'dur';
    merkeSicht();
    grund();
    zeichneBald();
    melde(`Skalenhilfe ${skalaText()}.`);
  });

  // Ein Bild fällt beim Themenwechsel nicht von selbst um (derselbe
  // Grund, aus dem `schnitt.js` nach `setzeThema` neu zeichnet). Der
  // Beobachter greift für beide Wege: den Knopf in dieser Seite und das
  // `storage`-Ereignis aus dem Pult.
  new MutationObserver(zeichneBald)
    .observe(document.documentElement, { attributes: true, attributeFilter: ['data-thema'] });

  holeSicht();
  // Der Haken wird ausdrücklich zurückgesetzt. Chrome stellt beim Neuladen den
  // Zustand von Formularfeldern wieder her; ein von selbst wieder gesetzter Haken
  // hiesse, dass die Rolle nach einem F5 Ton macht, ohne dass jemand etwas angefasst
  // hat.
  if (el.vorhoeren) el.vorhoeren.checked = false;
  zeigeSkalaWahl();
  zeigeZielWahl();
  zeigeGhostWahl();
  setzeSicht(sicht);
  grund();
  zeichneBald();
}

/** Öffnet genau den Patternclip aus der Ebenenantwort; kein ausgewähltes Deck wird umgeschaltet. */
export function pianoRollQuelleOeffnen(b){
  if(!el.klappe||haken?.projektName?.()!==b.projekt)throw Error('Das Projekt wurde gewechselt.');
  if(!istGesichert())throw Error('Die Noten der bisher offenen Rolle zuerst sichern oder ausdrücklich neu holen.');
  const spuren=(b.spuren||[]).filter(s=>s.content?.kind==='instrument');
  const spur=spuren.find(s=>s.id===b.trackId)||spuren.find(s=>s.id===b.muster.notes[0]?.trackId)||spuren[0];
  const neu=rolleAusMuster(b.muster,b.ppq,spur?.id,'ui-note:'+Date.now().toString(36)+':'+Math.random().toString(36).slice(2,10));
  tonLos(null);vorhoeren=false;if(el.vorhoeren)el.vorhoeren.checked=false;
  quellenBindung=JSON.parse(JSON.stringify({...b,spuren}));rolle=neu;auswahl=auswahlLeer();ghostListe=[];ghostWahl='';vorschlaege=[];vorschlagStand=null;grooveTicks=null;
  const key=rollenSchluessel(b.projekt);uebernimm(zRolle,beginneAbsicht(zRolle,key),key,b.revision);
  el.klappe.open=true;zeigeZielWahl();zeigeGhostWahl();zeigeAudio();setzeSicht({...sicht,schritt:0,schritte:rollenSchritte(rolle)});grund();zeichneBald();
  window.requestAnimationFrame(()=>{el.klappe.scrollIntoView({block:'nearest'});el.bild.focus({preventScroll:true});});
  return true;
}

let quellenVorhoerBild=null,quellenVorbereitung=false,vorhoerFensterBasis=null,quellenVorhoerFehler='';
export function pianoRollVorhoerStand(b) {
  quellenVorhoerBild=b;
  if(el.quellenVorschauStand)el.quellenVorschauStand.textContent=quellenVorhoerFehler||b.text;
  if(quellenBindung&&el.spielen)el.spielen.disabled=quellenVorbereitung||b.beschäftigt===true||b.stopOffen===true;
  if(quellenBindung&&el.stopp)el.stopp.disabled=b.stopOffen===true;
}
function zeigeQuellenFenster(erzwingen=false) {
  if(!quellenBindung||!el.quellenVorhoerArt)return;
  const art=el.quellenVorhoerArt.value;
  const key=JSON.stringify([quellenBindung.ziel,quellenBindung.muster.length,quellenBindung.globalesFenster,art]);
  if(!erzwingen&&vorhoerFensterBasis?.key===key)return;
  try{
    const f=patternVorhoerFenster(quellenBindung,art);
    const values=[f.start,f.end].map(t=>String(zeitBeats(t,quellenBindung.ppq)));
    vorhoerFensterBasis={key,f,values};
    el.quellenVorhoerVon.value=values[0];el.quellenVorhoerBis.value=values[1];
    el.quellenVorhoerKoordinaten.textContent=art==='instanz'?'Projektzeit in Beats · einschließlich Loopphase und Abschnittsbeschnitt':'Quellzeit in Beats · Originalmuster mit seinem Instrument';
  }catch(e){el.quellenVorschauStand.textContent=e.message;}
}
async function spieleQuelle(){
  const b=quellenBindung;if(!b||quellenVorbereitung)return;
  if(!istGesichert()){melde('Die Noten zuerst sichern.');return;}
  if(!haken?.musterVorhoeren){melde('Die Muster-Vorschau ist nicht verfügbar.');return;}
  quellenVorhoerFehler='';quellenVorbereitung=true;pianoRollVorhoerStand(quellenVorhoerBild||{text:'Vorschau wird geprüft.'});
  const vor=JSON.stringify(rolle);
  try {
    const r=await fetch(adresse(b.projekt));
    if(!r.ok)throw Error('Das gesicherte Projekt ist nicht lesbar.');
    const p=await r.json();
    if(b!==quellenBindung||b.projekt!==haken.projektName()||vor!==JSON.stringify(rolle)||!istGesichert())throw Error('Die Noten oder ihre Adresse wurden inzwischen geändert.');
    if(r.headers.get(REVISION_KOPF)!==b.revision)throw Error('Der Projektstand wurde geändert. Die Quelle und den Abschnitt neu öffnen.');
    const art=el.quellenVorhoerArt.value;
    if(art==='instanz'){
      const e=await fetch(adresse(b.projekt,null,'ebene')+'&pfad='+encodeURIComponent(JSON.stringify(b.ziel.instanz.pfad)));
      if(!e.ok||e.headers.get(REVISION_KOPF)!==b.revision)throw Error('Die Instanz wurde inzwischen geändert. Den Abschnitt neu öffnen.');
      const d=await e.json(),c=d.clips?.find(c=>c.id===b.ziel.instanz.clip);
      if(!c||c.quelle!==b.ziel.muster||JSON.stringify(c.globalesFenster)!==JSON.stringify(b.globalesFenster))throw Error('Das Fenster der Clipinstanz wurde geändert. Den Abschnitt neu öffnen.');
      if(b!==quellenBindung||vor!==JSON.stringify(rolle)||!istGesichert())throw Error('Die Noten wurden während der Vorbereitung geändert.');
    }
    const felder=[el.quellenVorhoerVon,el.quellenVorhoerBis];
    const zeiten=felder.map((f,i)=>f.value===vorhoerFensterBasis?.values[i]
      ?vorhoerFensterBasis.f[i===0?'start':'end']:zeitAusBeats(f.value,b.ppq));
    const w=patternVorhoerWunsch(b,p,art,{start:zeiten[0],end:zeiten[1]});
    const antwort=haken.musterVorhoeren(w,b.muster.name);
    if(antwort?.grund)throw Error(antwort.grund);
  } catch(e){quellenVorhoerFehler=e.message;melde(e.message);if(el.quellenVorschauStand)el.quellenVorschauStand.textContent=e.message;}
  finally{quellenVorbereitung=false;pianoRollVorhoerStand(quellenVorhoerBild||{text:el.quellenVorschauStand?.textContent||'Bereit.'});}
}

function baueQuellenZeile(){
  const k=el.klappe?.querySelector('.piano-roll-koerper');if(!k)return;
  const z=document.createElement('div');z.id='piano-roll-quellenbindung';z.className='piano-roll-quellenbindung';z.hidden=true;
  const text=document.createElement('p');text.id='piano-roll-quellentext';text.className='karte-hinweis';
  const label=document.createElement('label');label.textContent='Neue Noten auf ';const select=document.createElement('select');select.id='piano-roll-instrumentspur';label.append(select);
  select.addEventListener('change',()=>{if(quellenBindung?.spuren.some(s=>s.id===select.value))rolle={...rolle,trackId:select.value};});
  const zurueck=document.createElement('button');zurueck.id='piano-roll-quellenende';zurueck.className='knopf knopf-still knopf-schmal';zurueck.type='button';zurueck.textContent='Zur Global/Deck-Auswahl';zurueck.addEventListener('click',()=>wechsleAdresse(ziel));
  z.append(text,label,zurueck);k.prepend(z);el.quellenZeile=z;el.quellenText=text;el.instrumentSpur=select;

  const feld=document.createElement('div');feld.className='piano-roll-quellenvorschau';
  const artLabel=document.createElement('label');artLabel.textContent='Vorhörziel ';const art=document.createElement('select');art.id='piano-roll-vorhoer-art';
  art.append(new Option('Musterquelle','quelle'),new Option('Clipinstanz im Abschnitt','instanz'));artLabel.append(art);
  const zeitfeld=(id,t)=>{const l=document.createElement('label');l.textContent=t;const i=document.createElement('input');i.id=id;i.type='number';i.min='0';i.step='any';l.append(i);feld.append(l);return i;};
  feld.append(artLabel);el.quellenVorhoerArt=art;el.quellenVorhoerVon=zeitfeld('piano-roll-vorhoer-von','Von Beat ');el.quellenVorhoerBis=zeitfeld('piano-roll-vorhoer-bis','Bis Beat ');
  const koord=document.createElement('p');koord.className='karte-hinweis';el.quellenVorhoerKoordinaten=koord;
  const status=document.createElement('p');status.id='piano-roll-vorhoer-stand';status.className='karte-hinweis';status.setAttribute('role','status');status.textContent='Gewählten Bereich mit „Muster vorhören“ starten. Große Bereiche gegebenenfalls verkürzen (64 MiB).';el.quellenVorschauStand=status;
  art.addEventListener('change',()=>zeigeQuellenFenster(true));
  z.append(feld,koord,status);

}
function zeigeQuellenBindung(){
  const an=!!quellenBindung;if(el.ziel)el.ziel.disabled=an;
  if(el.vorhoeren)el.vorhoeren.disabled=an;
  if(an){if(el.spielen){el.spielen.textContent='Muster vorhören';el.spielen.disabled=quellenVorbereitung||!!quellenVorhoerBild?.beschäftigt||!!quellenVorhoerBild?.stopOffen;}if(el.stopp){el.stopp.textContent='Vorschau stoppen';el.stopp.disabled=!!quellenVorhoerBild?.stopOffen;}}else{if(el.spielen){el.spielen.textContent='Spielen';el.spielen.disabled=false;}if(el.stopp){el.stopp.textContent='Stopp';el.stopp.disabled=false;}}
  if(el.quellenZeile)el.quellenZeile.hidden=!an;
  if(el.wertStart){el.wertStart.max=String(rollenSchritte(rolle));el.wertStart.step=an?'any':'1';}
  if(el.wertDauer){el.wertDauer.max=String(rollenSchritte(rolle));el.wertDauer.step=an?'any':'1';el.wertDauer.min=String(an?4/rolle.ppq:1);}
  if(!an||!el.quellenText)return;
  el.quellenText.textContent='Gemeinsame Quelle „'+quellenBindung.muster.name+'“ · '+(rollenSchritte(rolle)/4).toLocaleString('de-DE')+' Beats. Änderungen gelten für alle Verweise. Vorhören rendert den gewählten Bereich mit dem echten Instrument; es schaltet keine Live-Zeitlinie um.';
  if(el.quellenVorhoerArt){const o=el.quellenVorhoerArt.querySelector('option[value=instanz]');if(o)o.disabled=!quellenBindung.ziel.instanz;if(!quellenBindung.ziel.instanz&&el.quellenVorhoerArt.value==='instanz')el.quellenVorhoerArt.value='quelle';}
  zeigeQuellenFenster();
  el.instrumentSpur.replaceChildren(...quellenBindung.spuren.map(s=>{const o=document.createElement('option');o.value=s.id;o.textContent=s.name||s.id;return o;}));el.instrumentSpur.value=rolle.trackId||'';el.instrumentSpur.disabled=!quellenBindung.spuren.length;
}
async function sichereQuelle(name,schluessel,lauf){
  const b=quellenBindung;if(!b||b.projekt!==name)throw Error('Die Quelle gehört zu einem anderen Projekt.');
  const ausweis=haken?.beginneTat?.(name);if(!ausweis)throw Error('Die Schnittfläche zuerst sichern und ihren Konflikt klären. Die Noten bleiben erhalten.');
  const gelesen=await fetch(adresse(name),{signal:lauf.signal});if(!lauf.gilt())return;if(!gelesen.ok)throw Error('Das Projekt ist nicht lesbar.');
  const p=await gelesen.json();if(!lauf.gilt()||quellenBindung!==b||rollenSchluessel(name)!==schluessel)return;
  pruefeNotenQuelle(p,b);const revision=gelesen.headers.get(REVISION_KOPF);if(!revision)throw Error('Die bestätigte Projektrevision fehlt.');
  const wunsch=notenWunsch(b,rolle),auftrag=beginneSicherung(zRolle);lauf.erwartet=revision;
  const frage=beginneVerlaufFrage(name,'schreiben');
  const antwort=await fetch(adresse(name,revision,'bearbeitung',frage),{method:'PUT',headers:{'content-type':'application/json'},body:JSON.stringify(wunsch),signal:lauf.signal});
  if(!lauf.gilt())return;const text=await antwort.text();if(!lauf.gilt())return;
  if(!antwort.ok){let grund=text;try{grund=JSON.parse(text).message||text;}catch{}throw Error(grund||'Noten nicht gesichert.');}
  const daten=JSON.parse(text),neu=antwort.headers.get(REVISION_KOPF)||daten.revision;if(!neu)throw Error('Die Speicherbestätigung enthält keine Revision; aus dem Projekt neu holen.');
  sicherungFertig(zRolle,auftrag,neu);nimmVerlauf(daten,name,frage);haken.quittiereTat?.(ausweis,revision,neu,antwort.headers.get('x-hades-edit-revision')??daten?.editRevision??null);
  if(quellenBindung===b){b.muster={...b.muster,notes:wunsch.noten};b.revision=neu;}
  grund();melde(wunsch.noten.length+' Noten in der gemeinsamen Quelle gesichert.'+(istGesichert()?'':' Neuere Notenänderungen sind noch offen.'));
}
