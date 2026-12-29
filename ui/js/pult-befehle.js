/**
 * Globale Musiktasten: Matcher, Hilfe und Aktionsname aus einer Quelle. Fokus- und Modalsperren
 * bleiben bei den ausführenden Seiten.
 *
 * Die Tasten `1 … 8`, `C`, `O`, `Y`, Komma, Punkt und `/` gelten für das Ziel-Deck
 * (`pult-ziel.js`). 8`, `C`, `O`, `Y`, Komma, Punkt und `/` gelten für das Ziel-Deck
 * (`pult-ziel.js`).
 */
import { ARBEITSBEREICH_TASTE, istArbeitsbereichTaste } from './arbeitsbereich.js';
const ohneZusatz = e => !e.ctrlKey && !e.altKey && !e.metaKey;
const buchstabe = key => e => ohneZusatz(e) && e.key.toLowerCase() === key;
export const PULT_BEFEHLSREGISTER = Object.freeze([
  { id: 'deckA', taste: 'Q', was: 'Deck A abspielen oder pausieren (macht A zum Ziel-Deck)', trifft: buchstabe('q'), deck: 'a', kachel: 'deck-a' },
  { id: 'deckB', taste: 'P', was: 'Deck B abspielen oder pausieren (macht B zum Ziel-Deck)', trifft: buchstabe('p'), deck: 'b', kachel: 'deck-b' },
  { id: 'sequenzer', taste: 'Leertaste', was: 'Sequenzer starten oder stoppen', trifft: e => ohneZusatz(e) && e.key === ' ' },
  // Der Wechsel ins Studio und zurück: Mit Strg erreicht er den Pulthörer nie (`tasteGehtAnUns`);
  // ausgeführt wird er vom eigenen Hörer bei `ruesteArbeitsbereich` in index.js.
  { id: 'arbeitsbereich', taste: ARBEITSBEREICH_TASTE, was: 'Studio öffnen — noch einmal: zurück zum Pult; aus dem Schnitt ins Studio', trifft: istArbeitsbereichTaste },
  { id: 'crossfader', taste: '← →', was: 'Crossfader in Schritten von 5 % (bei freiem Fokus)', trifft: e => ohneZusatz(e) && ['ArrowLeft', 'ArrowRight'].includes(e.key), kachel: 'mixer' },
  { id: 'mitte', taste: 'M', was: 'Crossfader auf Mitte', trifft: buchstabe('m'), kachel: 'mixer' },
  { id: 'sprungA', taste: 'A / S', was: 'Deck A vier Beats zurück / vor', trifft: e => ohneZusatz(e) && ['a', 's'].includes(e.key.toLowerCase()), deck: 'a', zurueck: 'a', kachel: 'deck-a' },
  { id: 'sprungB', taste: 'K / L', was: 'Deck B vier Beats zurück / vor', trifft: e => ohneZusatz(e) && ['k', 'l'].includes(e.key.toLowerCase()), deck: 'b', zurueck: 'k', kachel: 'deck-b' },
  // Die Tasten am Ziel-Deck. Jede führt denselben Weg wie das Bedienelement im Deck.
  { id: 'hotcue', taste: '1 … 8', was: 'Hotcue 1–8 am Ziel-Deck: leer = setzen, gesetzt = anspringen', trifft: e => ohneZusatz(e) && /^[1-8]$/.test(e.key), nurPult: true, ohneWiederholung: true, kachel: 'ziel' },
  { id: 'cue', taste: 'C', was: 'Cue am Ziel-Deck: im Lauf zurück zum Cue-Punkt und halt, im Stand den Punkt setzen, auf dem Punkt gehalten spielen (ohne Punkt: der Anfang)', trifft: buchstabe('c'), nurPult: true, ohneWiederholung: true, halten: true, kachel: 'ziel' },
  { id: 'loop', taste: 'O', was: 'Beatloop am Ziel-Deck ein oder aus (zuletzt gewählte Länge, sonst 4 Beats)', trifft: buchstabe('o'), nurPult: true, ohneWiederholung: true, kachel: 'ziel' },
  { id: 'sync', taste: 'Y', was: 'Ziel-Deck an den Tempogeber angleichen (Tempo und Phase)', trifft: buchstabe('y'), nurPult: true, ohneWiederholung: true, kachel: 'ziel' },
  { id: 'bendLangsam', taste: ',', was: 'Pitch-Bend am Ziel-Deck: gehalten langsamer (4 %), beim Loslassen zurück', trifft: e => ohneZusatz(e) && e.key === ',', nurPult: true, ohneWiederholung: true, bend: -1, kachel: 'ziel' },
  { id: 'bendSchnell', taste: '.', was: 'Pitch-Bend am Ziel-Deck: gehalten schneller (4 %), beim Loslassen zurück', trifft: e => ohneZusatz(e) && e.key === '.', nurPult: true, ohneWiederholung: true, bend: 1, kachel: 'ziel' },
  { id: 'suche', taste: '/', was: 'Bibliothekssuche: ins Suchfeld springen', trifft: e => ohneZusatz(e) && e.key === '/', nurPult: true, ohneWiederholung: true },
  { id: 'hilfe', taste: '?', was: 'Diese Kürzelkarte zeigen oder verbergen', trifft: e => ohneZusatz(e) && e.key === '?' },
].map(Object.freeze));

export function pultTasteFinden(e) {
  return PULT_BEFEHLSREGISTER.find(befehl => befehl.trifft(e)) ?? null;
}

/** Ob `e` (keyup) eine gehaltene Taste beendet: die Bend-Tasten und Cue, unabhängig von Umschalt und Zusatztasten. */
export function pultTasteLosgelassen(e) {
  const taste = typeof e.key === 'string' ? e.key.toLowerCase() : '';
  return PULT_BEFEHLSREGISTER.find(befehl => (befehl.bend && befehl.taste === e.key)
    || (befehl.halten && befehl.taste.toLowerCase() === taste)) ?? null;
}

/** Elementgebundene Bedienung; die Handler bleiben beim jeweiligen Element. */
export const PULT_KONTEXTHILFE = Object.freeze([
  ['Strg + Komma', 'Einstellungen öffnen (auch in Eingabefeldern; am Mac mit Cmd)'],
  ['Strg + 1 · 2 · 3', 'Pult · Studio · Schnitt nach vorn holen, im Fenster der App (im Browser wechselt die Taste die Registerkarte)'],
  ['Klick oder Tab in ein Deck', 'Dieses Deck wird Ziel der Tasten 1 … 8, C, O, Y, Komma und Punkt; es trägt die Marke „Tasten“ (Q, A, S wählen A, P, K, L wählen B)'],
  ['Strg + Z / Strg + Umschalt + Z', 'Anordnung rückgängig / wiederherstellen; in Textfeldern den Text bearbeiten (auch mit Cmd)'],
  ['Strg+Alt+V', 'Anordnung zusammenschieben, eigene Aufteilung behalten'],
  ['Strg+Alt+G', 'Tafeln gleichmäßig neu verteilen, eigene Aufteilung verwerfen'],
  ['Strg+Alt+0', 'Notausgang: die ganze Anordnung auf Vorgabe zurück'],
  ['Esc', 'Offene Karte, Menü oder Vollansicht verlassen; einen laufenden Zug abbrechen'],
  ['Tab / Umschalt + Tab', 'Zum nächsten / vorigen Bedienelement; Enter oder Leertaste drückt einen Knopf'],
  ['← → / Pos1 / Ende', 'Auf Reitern: auswählen; in Auswahllisten und Schiebern gilt die Bedienung des Feldes'],
  ['Pfeile / Umschalt + Pfeile', 'Am Ziehgriff: bewegen / fein bewegen; Doppelklick setzt viele Regler zurück'],
  ['Strg + Enter', 'Am Kachelkopf: die Kachel herauslösen (schwebt über dem Pult) oder wieder einfügen'],
  ['← → / Umschalt + ← → / Pos1', 'Am Pult-Splitter: Breite um 1 / 5 % ändern / zurücksetzen'],
  ['Entf / Rücktaste', 'Auf einem gesetzten Hotcue: löschen (auch Rechtsklick)'],
  ['Entf', 'Auf einer Pinnwandkarte: die Karte abnehmen'],
  ['Entf', 'Auf einem Glied der Karte „Arrangement“: das Glied entfernen'],
  ['0', 'Drop, im Pult und im Studio: halten spannt, loslassen schlägt auf der nächsten Eins ein; Esc bricht ab'],
  ['1 … 8', 'Im Studio: das Muster wechseln; bei gehaltener 0 das Muster wählen, das mit dem Drop einschlägt'],
  ['Pfeile', 'Im Rack: die Zelle wählen'],
  ['Umschalt + ↑ ↓', 'Auf einer Rack-Zelle: den Anschlag um 1 ändern'],
  ['← → / ↑ ↓', 'Am Griff der Rampe (Studio, Menü des Musters): Schritt / Wert ändern'],
  ['Rechtsklick', 'Auf einer Rack-Zelle: Schritt löschen'],
  ['Alt + Ziehen', 'Auf einer Rack-Zelle: Anschlag ändern'],
  ['Enter / Esc', 'In der Sample-Wahl: sofort suchen / schließen'],
  ['A W S E D F T G Z H U J K O L', 'Nur mit Fokus in der Klaviatur: Töne spielen (Lage einer deutschen Tastatur)'],
  ['X', 'Auf einer Rack-Zelle: Akzent setzen oder lösen (Anschlag 127 / 100)'],
  ['Alt + Rad', 'Auf einer Charon-Zelle im Rack: den Ton ändern'],
  ['← → / Esc', 'In der Klaviatur: Oktave wechseln / alle gehaltenen Töne loslassen'],
  ['Strg + A / Entf / Pfeile', 'In den Noten des Studios: alle wählen / Auswahl löschen / Auswahl bewegen'],
  ['Umschalt + ← →', 'In den Noten des Studios: die Länge um einen Rasterschritt ändern'],
  ['Strg + C / Strg + V / Strg + D', 'In den Noten des Studios: Auswahl kopieren / einfügen / duplizieren'],
  ['↑ ↓ / Bild ↑ ↓ / Pos1 / Ende', 'In der Anschlagbahn unter den Noten: Stärke um 1 / 10 ändern / auf 1 / 127 setzen'],
  ['M / S', 'Im Studio: die gewählte Spur stumm / allein hören; über M oder S im Rack ziehen schaltet mehrere Spuren auf einmal'],
  ['K', 'Im Studio: einen Klang suchen; Enter hört an, Umschalt + Enter legt ihn auf eine neue Spur'],
  ['Leertaste / Enter', 'Am Zeichen einer Spur im Rack: Ton halten; Loslassen oder Esc beendet ihn'],
  ['Strg + Z / Strg + Y / Strg + Umschalt + Z', 'Im Studio: einen Schritt zurück / vor, auch Gerät einsetzen, Regler und Presets (auch mit Cmd; ↶ ↷ oben rechts)'],
  ['Klick / Doppelklick ins Lineal · Pos1', 'Im Studio (Rack und Noten): Startpunkt für „Start“ setzen / zurück an den Anfang'],
  ['Ziehen auf den Taktzahlen · Entf · Esc', 'Im Rack: Takte über alle Spuren wählen (die Griffe daneben nehmen Kick oder Bass heraus und wiederholen) / leeren / Wahl aufheben'],
].map(([taste, was]) => Object.freeze({ taste, was })));

export function pultTastenHilfe() {
  return [...PULT_BEFEHLSREGISTER, ...PULT_KONTEXTHILFE].map(({ taste, was }) => ({ taste, was }));
}
