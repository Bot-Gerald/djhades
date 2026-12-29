// Der Inspektor der Schnittseite — die Spalte rechts, die zeigt und stellt, was gewählt ist.
//
// Dieselbe Arbeitsteilung wie bei Band, Decks und Piano-Roll: Das Modul zeichnet und liest Eingaben, es fasst das
// Modell nie an.

import { fuelleSymbole, symbol } from './symbole.js';
import { ruesteInspektorKlappen } from './schnitt-inspektor-klappen.js';
import { baueZeitbereichInspektor } from './schnitt-inspektor-zeitbereich.js';
import {
  ansichtArt, ansichtTitel, positionText, positionLesen, laengeText, laengeLesen, pfeilSchritt, uhrText,
  // Mehrere Clips: die Spanne der Auswahl und der gemeinsame Pegel — die Rechnung steht ohne DOM im Modell.
  auswahlSpanne, pegelGemeinsam,
  // Tempo und Tonart der Quelle: die Rechnung steht ohne DOM im Modell.
  quelleLesen, bpmText,
} from './schnitt-inspektor-modell.js';
import {
  clipAnzeigeName, clipDbGespielt, clipGitter, warpLage, dauerTakte, takteInSekunden, DB_MIN, DB_MAX, tempoSauber,
  // Eine eingefrorene Spur: Pegel und Panorama stecken im Stem — die Spur-Ansicht sperrt sie wie der Kopf.
  spurEingefroren, eingefrorenReglerSatz,
} from './schnitt-modell.js';
import { dbText } from './pegel.js';
import { ruesteSchnittFx } from './schnitt-fx-ui.js';

/** Die Haken aus `schnitt.js`: `zustand`, `rufe`, `melde` und `speicher`. */
let haken = null;
let schnittFx = null;

/** Die Elemente, einmal gesucht. */
const el = {};

/**
 * Ein vorübergehendes Aufklappen (eine Klappe des Bandes, die Suche) zählt nicht.
 */
let wahlen = 0;

/**
 * Hat eine Klappe des Bandes den zugeklappten Inspektor geholt? Dann steht hier der Stand von `wahlen` aus dem Augenblick — und
 * die letzte Klappe, die zugeht, klappt ihn wieder zu. `null`, solange er nicht nur geliehen ist.
 */
let geliehenBei = null;

/** Ab wie vielen Pixeln ein Druck auf den Regler „Alle um“ ein Zug ist — darunter ist er ein Klick und stellt nichts. */
const ZUG_SCHWELLE_PX = 3;

/**
 * Der Ausschnitt der Pegelskala, den die kleinen Pegelbilder zeigen (der Strich in der Spurliste, der Strich im Bild der
 * Auswahl). Über die ganze Skala (ab −60 dB) lägen −6 und 0 dB nur 9 % auseinander — bei 28 px Zeilenhöhe nicht zu sehen.
 * Was leiser ist als −36 dB, steht am Boden.
 */
const PEGEL_BILD_UNTEN = -36;
const PEGEL_BILD_OBEN = DB_MAX;

/** Sucht ein Element — fehlt es, bleibt der Teil des Inspektors still (eine Seite ohne dieses Feld ist kein Fehler). */
const hole = (id) => document.getElementById(id);

/** Der Wert, den ein Zahlenfeld zeigen soll, ohne ein Feld zu überschreiben, in das gerade getippt wird. */
function setzeFeld(feld, wert) {
  if (!feld || feld.dataset.schmutzig === 'ja') return;
  const text = String(wert);
  if (feld.value !== text) feld.value = text;
}

/** Setzt `disabled`, wenn es sich ändert — ein Schreibzugriff, den niemand braucht, weckt auch niemanden. */
function sperre(feld, gesperrt) {
  if (feld && feld.disabled !== gesperrt) feld.disabled = gesperrt;
}

/** Setzt `aria-pressed`, wenn es sich ändert. */
function druecke(knopf, an) {
  if (knopf && knopf.getAttribute('aria-pressed') !== String(an)) knopf.setAttribute('aria-pressed', String(an));
}

/** Eine Zahl mit deutschem Komma und einer Nachkommastelle, ohne Einheit. */
function einStelle(x) {
  return (Math.round(x * 10) / 10).toFixed(1).replace('.', ',');
}

// ── Auf und zu ────────────────────────────────────────────────────────────────────────────────────

/** Ist der Inspektor aufgeklappt? Die Seite sagt es (`data-inspektor`), nicht eine zweite Variable. */
export function inspektorOffen() {
  const seite = document.querySelector('.schnitt-seite') || document.body;
  return seite.dataset.inspektor !== 'zu';
}

/**
 * Klappt den Inspektor auf oder zu. Zu heisst weg (`display: none`, null Pixel): Die Fläche bekommt die 280 px zurück,
 * und `haken.nachGroesse()` lässt sie neu rechnen — die Übersicht und die Kacheln hängen an der Fensterbreite.
 *
 * @param {boolean} offen
 * @param {boolean} [merken] In den Speicher der Oberfläche schreiben (nein bei einem vorübergehenden Aufklappen).
 */
function setzeOffen(offen, merken = true) {
  const seite = document.querySelector('.schnitt-seite') || document.body;
  const vorher = seite.dataset.inspektor !== 'zu';
  seite.dataset.inspektor = offen ? 'auf' : 'zu';
  for (const knopf of [el.knopf]) {
    if (!knopf) continue;
    knopf.setAttribute('aria-expanded', String(offen));
    knopf.setAttribute('aria-label', offen ? 'Inspektor einklappen — Taste I' : 'Inspektor aufklappen — Taste I');
  }
  if (merken) {
    wahlen += 1;
    haken.speicher?.schreibe(offen);
    // Wer den Inspektor zuklappt, klappt auch die Abschnitte zu: Ein gedrückter Griff im Band, hinter dem nichts zu sehen ist, wäre
    // eine Lüge — und das Stilblatt holte den Inspektor für eine offene Klappe sofort zurück (`:has`).
    if (!offen) schliesseAbschnitte();
  }
  if (vorher !== offen) haken.nachGroesse?.();
  if (offen) zeige();
}

/** Klappt auf (falls zu) und zeigt die Ansicht. */
export function oeffneInspektor(merken = true) {
  if (!inspektorOffen()) setzeOffen(true, merken);
  else zeige();
}

/**
 * Klappt den Inspektor vorübergehend auf.
 *
 * @returns {() => void} die Rücknahme: Sie klappt ihn nur dann wieder zu, wenn der Mensch dazwischen nichts gewählt hat.
 */
export function oeffneVorlaeufig() {
  if (!haken || inspektorOffen()) return () => {};
  const zaehler = wahlen;
  setzeOffen(true, false);
  return () => {
    if (wahlen === zaehler && inspektorOffen() && !eineKlappeOffen()) setzeOffen(false, false);
  };
}

/** Klappt zu. */
export function schliesseInspektor() {
  if (inspektorOffen()) setzeOffen(false);
}

// ── Die Abschnitte: die fünf Klappen des Bandes

/** Die Abschnitte, die an einer Klappe des Bandes hängen. */
function abschnitte() {
  return el.wurzel ? [...el.wurzel.querySelectorAll('.insp-abschnitt[data-klappe]')] : [];
}

/** Ist irgendeine der Klappen offen, deren Inhalt hier als Abschnitt steht? */
function eineKlappeOffen() {
  return abschnitte().some((a) => hole(a.dataset.klappe)?.open === true);
}

/** Klappt alle Abschnitte zu — ihr Zustand ist das `open` der Klappe im Band. */
function schliesseAbschnitte() {
  for (const abschnitt of abschnitte()) {
    const klappe = hole(abschnitt.dataset.klappe);
    if (klappe?.open) klappe.open = false;
  }
}

/**
 * Rollt einen Abschnitt an den Anfang der Rolle — nur die Rolle, nie die Seite. `scrollIntoView` rollte jeden Vorfahren
 * mit, der rollen kann; bei einem niedrigen Fenster (die Piano-Roll unter der Fläche) spränge die ganze Seite.
 */
function rolleZu(abschnitt) {
  const rolle = el.rolle;
  if (!rolle || !abschnitt.getClientRects().length) return;
  rolle.scrollTop += abschnitt.getBoundingClientRect().top - rolle.getBoundingClientRect().top - 4;
}

/**
 * Verdrahtet die Abschnitte mit den Klappen im Band: der Zustand ist `open` an der Klappe, der Abschnitt zeigt ihn. Wer die
 * Klappe öffnet — ein Klick auf den Griff im Band, die Suche, ein Skript —, holt den Inspektor und rollt zum Abschnitt; der Kopf des
 * Abschnitts öffnet und schliesst dieselbe Klappe. Die Sichtbarkeit rechnet das Stilblatt (`:has`), damit ein Ziel, das eine Suche
 * öffnet, im selben Augenblick da ist; hier steht nur, was Browser und Stilblatt nicht können: aufklappen, rollen, das Wort für den
 * Leser.
 */
export function ruesteAbschnitte() {
  for (const abschnitt of abschnitte()) {
    if (abschnitt.dataset.verdrahtet === 'ja') continue;
    const klappe = hole(abschnitt.dataset.klappe);
    const kopf = abschnitt.querySelector('.insp-abschnitt-kopf');
    if (!klappe || !kopf) continue;
    abschnitt.dataset.verdrahtet = 'ja';
    const zeigeZustand = () => {
      if (kopf.getAttribute('aria-expanded') !== String(klappe.open)) kopf.setAttribute('aria-expanded', String(klappe.open));
    };
    // `MutationObserver` und nicht `toggle`: Der Browser feuert `toggle` erst in der nächsten Aufgabe, die Mikroaufgabe hier ist vor
    // der nächsten Messung da — ein Skript, das `open = true` setzt und danach misst, findet den Inspektor offen.
    new MutationObserver(() => {
      zeigeZustand();
      if (klappe.open) {
        if (!inspektorOffen()) {
          geliehenBei = wahlen;
          setzeOffen(true, false);
        }
        rolleZu(abschnitt);
        return;
      }
      if (geliehenBei === null || eineKlappeOffen()) return;
      const zaehler = geliehenBei;
      geliehenBei = null;
      if (wahlen === zaehler && inspektorOffen()) setzeOffen(false, false);
    }).observe(klappe, { attributes: true, attributeFilter: ['open'] });
    kopf.addEventListener('click', () => { klappe.open = !klappe.open; });
    zeigeZustand();
    // Eine Klappe, die schon offen ist, wenn der Inspektor sie findet, holt ihn ebenfalls.
    if (klappe.open) rolleZu(abschnitt);
  }
}

/** Der Griff im Band und die Taste I: auf, wenn zu — zu, wenn auf. */
export function schalteInspektor() {
  setzeOffen(!inspektorOffen());
}

/**
 * Stellt den Fokus in das Namensfeld — der Doppelklick auf einen Clip. Klappt auf, wenn nötig, und wählt den Namen zum
 * Überschreiben aus.
 *
 * @returns {boolean} ob es ein Namensfeld gab, das den Fokus nehmen konnte
 */
export function fokussiereName() {
  if (!el.name) return false;
  oeffneInspektor(false);
  zeige();
  if (el.name.disabled || el.name.getClientRects().length === 0) return false;
  el.name.focus({ preventScroll: true });
  el.name.select();
  return true;
}

// ── Die Ansicht ───────────────────────────────────────────────────────────────────────────────────

/**
 * Zeigt, was gewählt ist. Billig und idempotent: Wird bei jedem Zeichnen und jeder Änderung der Auswahl gerufen, setzt nur
 * geänderte Werte und rührt kein Feld an, in dem gerade getippt wird.
 */
export function zeige() {
  if (!haken || !el.wurzel || !inspektorOffen()) return;
  const z = haken.zustand();
  const m = z.modell;
  let art = ansichtArt({ clipIds: z.ids, spur: z.spur, bereich: z.bereich });
  // Ein Clip, den es nicht (mehr) gibt, ist nichts: dann gilt, was ohne ihn gewählt wäre — die Spur oder das Projekt.
  const clip = art === 'clip' ? m.clips.find((k) => k.id === z.ids[0]) : null;
  if (art === 'clip' && !clip) art = ansichtArt({ clipIds: [], spur: z.spur });
  if (art === 'spur' && !m.spuren[z.spur]) art = 'projekt';
  if (el.wurzel.dataset.ansicht !== art) el.wurzel.dataset.ansicht = art;
  for (const [name, feld] of Object.entries(el.ansichten)) {
    if (feld && feld.hidden !== (name !== art)) feld.hidden = name !== art;
  }
  const spurNr = art === 'clip' ? clip.spur : (art === 'spur' ? z.spur : null);
  const titel = ansichtTitel(art, { n: z.ids.length, spur: spurNr ?? 0 });
  if (el.titel && el.titel.textContent !== titel) el.titel.textContent = titel;
  // Das Farbquadrat trägt die Farbe der Spur — ohne Spur (Projekt, Mehrfachauswahl über mehrere Spuren) ist es still.
  const farbe = spurNr !== null && m.spuren[spurNr] ? String(clip?.farbe ?? m.spuren[spurNr].farbe) : null;
  if (el.farbe) {
    if (farbe === null) { if ('farbe' in el.farbe.dataset) delete el.farbe.dataset.farbe; }
    else if (el.farbe.dataset.farbe !== farbe) el.farbe.dataset.farbe = farbe;
  }
  if (art === 'projekt') zeigeProjekt(z);
  else if (art === 'clip') zeigeClip(z, clip);
  else if (art === 'clips') zeigeClips(z);
  else if (art === 'spur') zeigeSpur(z, z.spur);
  else if (art === 'zeitbereich') el.zeitbereich.zeige(z);
  schnittFx?.zeige(art, z);
}

/** Setzt den Text eines Elements, wenn er sich geändert hat. */
function setzeText(feld, text) {
  if (feld && feld.textContent !== text) feld.textContent = text;
}

/** Die gewählten Clips in der Reihenfolge des Modells. */
function gewaehlteClips(z) {
  const ids = new Set(z.ids);
  return z.modell.clips.filter((k) => ids.has(k.id));
}

/**
 * Mehrere Clips: was sie gemeinsam haben — die Spanne auf der Zeitachse, der Bereich ihrer Pegel und der Regler, der alle um
 * denselben Weg stellt. Der Regler ist ein Weg, kein Wert: Er steht in der Mitte, solange niemand zieht, und federt nach
 * dem Loslassen dorthin zurück; was er getan hat, steht in der Zeile darunter (der Bereich der Pegel) und an den Clips.
 */
function zeigeClips(z) {
  const m = z.modell;
  const clips = gewaehlteClips(z);
  const spanne = auswahlSpanne(clips);
  if (!spanne) return;
  setzeText(el.clipsVon, positionText(spanne.von));
  setzeText(el.clipsBis, positionText(spanne.bis));
  setzeText(el.clipsSpanne, laengeText(spanne.takte));
  setzeText(el.clipsUhr, uhrText(takteInSekunden(spanne.takte, m)));
  setzeText(el.clipsSpuren, spanne.spuren === 1 ? '1 Spur' : `${spanne.spuren} Spuren`);
  const dbs = clips.map((k) => k.db);
  const tief = Math.min(...dbs);
  const hoch = Math.max(...dbs);
  setzeText(el.clipsBereich, tief === hoch ? `alle bei ${dbText(tief)}` : `${dbText(tief)} bis ${dbText(hoch)}`);
  if (el.clipsPegel && el.clipsPegel.dataset.schmutzig !== 'ja') {
    setzeFeld(el.clipsPegel, '0');
    if (el.clipsPegel.getAttribute('aria-valuetext') !== 'kein Weg') el.clipsPegel.setAttribute('aria-valuetext', 'kein Weg');
    setzeFeld(el.clipsPegelZahl, '0.0');
  }
  zeigeClipsKarte(m, clips, spanne);
  // Verbinden geht nur, wenn die Clips aneinander liegen; der Grund steht am Knopf (und beim Klick in der Standzeile).
  const klage = z.verbindenKlage?.() ?? null;
  if (el.clipsVerbinden) {
    const an = klage ? 'true' : 'false';
    if (el.clipsVerbinden.getAttribute('aria-disabled') !== an) el.clipsVerbinden.setAttribute('aria-disabled', an);
    const name = klage ? `Verbinden geht nicht: ${klage}` : 'Die gewählten Clips zu einem verbinden, Taste Strg J';
    if (el.clipsVerbinden.getAttribute('aria-label') !== name) el.clipsVerbinden.setAttribute('aria-label', name);
  }
}

/** Nichts gewählt: das Projekt. */
function zeigeProjekt(z) {
  const m = z.modell;
  setzeFeld(el.tempo, String(m.tempo));
  const takte = dauerTakte(m);
  const ganz = Math.ceil(takte - 1e-9);
  const laenge = `${ganz} ${ganz === 1 ? 'Takt' : 'Takte'}`;
  if (el.projektLaenge && el.projektLaenge.textContent !== laenge) el.projektLaenge.textContent = laenge;
  const uhr = uhrText(takteInSekunden(takte, m));
  if (el.projektUhr && el.projektUhr.textContent !== uhr) el.projektUhr.textContent = uhr;
  const n = m.spuren.length;
  const c = m.clips.length;
  const zaehler = `${n} ${n === 1 ? 'Spur' : 'Spuren'} · ${c} ${c === 1 ? 'Clip' : 'Clips'}`;
  if (el.zaehler && el.zaehler.textContent !== zaehler) el.zaehler.textContent = zaehler;
  const raster = z.rasterText ?? '';
  if (el.raster && el.raster.textContent !== raster) el.raster.textContent = raster;
  zeigeSpurliste(m);
}

// ── Die Spurliste der Projekt-Ansicht und das Bild der Auswahl

/** Baut ein Element mit Klasse und Text. */
function baue(tag, klasse, text = '') {
  const e = document.createElement(tag);
  if (klasse) e.className = klasse;
  if (text) e.textContent = text;
  return e;
}

/** Ein Knopf einer Listenzeile; `tat` sagt dem einen Hörer an der Liste, was gemeint ist. */
function baueListenknopf(klasse, tat, text = '') {
  const knopf = baue('button', klasse, text);
  knopf.type = 'button';
  knopf.dataset.tat = tat;
  return knopf;
}

/**
 * Eine Zeile der Spurliste: die Wahl — Farbe, Nummer, Name, Pegel als Zahl und darunter als Strich über die ganze freie Breite.
 * Keine M- und S-Knöpfe: Stumm und Solo stehen im Spurkopf direkt daneben und im Kanalzug der gewählten Spur.
 */
function baueSpurzeile(i) {
  const zeile = baue('li', 'insp-liste-zeile');
  zeile.dataset.spur = String(i);
  const wahl = baueListenknopf('insp-liste-wahl', 'wahl');
  // Der Strich ist ein Bild der Zahl daneben, kein zweiter Wert für den Vorleser.
  const strich = baue('progress', 'insp-liste-strich');
  strich.max = PEGEL_BILD_OBEN - PEGEL_BILD_UNTEN;
  strich.setAttribute('aria-hidden', 'true');
  wahl.append(baue('i', 'insp-farbe'), baue('span', 'insp-liste-nr', String(i + 1)), baue('span', 'insp-liste-name'),
    baue('span', 'insp-liste-zahl'), strich);
  zeile.append(wahl);
  return zeile;
}

/**
 * Die Spuren des Projekts, eine je Zeile. Die Zeilen bleiben stehen: Gebaut wird nur, wenn eine Spur dazukommt oder geht;
 * sonst setzt die Funktion Werte an die vorhandenen Elemente — eine Zeile verschwindet nie unter dem Zeiger, und der Fokus auf
 * ihr überlebt den Klick. Stumm und Solo sind hier kein Knopf, ihr Zustand ist lesbar: `data-zustand` an der Zeile (der Strich
 * wird grau, der Name durchgestrichen) und ein Wort für den Vorleser.
 */
function zeigeSpurliste(m) {
  const liste = el.spurliste;
  if (!liste) return;
  while (liste.children.length > m.spuren.length) liste.lastElementChild.remove();
  while (liste.children.length < m.spuren.length) liste.append(baueSpurzeile(liste.children.length));
  m.spuren.forEach((s, i) => {
    const zeile = liste.children[i];
    const wahl = zeile.firstElementChild;
    const [farbe, , name, zahl, strich] = wahl.children;
    const ton = String(s.farbe);
    if (farbe.dataset.farbe !== ton) farbe.dataset.farbe = ton;
    // Der Strich trägt die Farbe der Spur (Zugehörigkeit), nicht `--signal` (das heisst „gewählt“).
    if (zeile.dataset.farbe !== ton) zeile.dataset.farbe = ton;
    const zustand = s.stumm === true ? 'stumm' : (s.solo === true ? 'solo' : '');
    if ((zeile.dataset.zustand ?? '') !== zustand) {
      if (zustand) zeile.dataset.zustand = zustand;
      else delete zeile.dataset.zustand;
    }
    setzeText(name, s.name);
    setzeText(zahl, dbText(s.db));
    const hoehe = Math.min(PEGEL_BILD_OBEN, Math.max(PEGEL_BILD_UNTEN, s.db)) - PEGEL_BILD_UNTEN;
    if (strich.value !== hoehe) strich.value = hoehe;
    const clips = m.clips.filter((k) => k.spur === i).length;
    const wort = `Spur ${i + 1} „${s.name}“ wählen — ${dbText(s.db)}, ${clips} ${clips === 1 ? 'Clip' : 'Clips'}`
      + (zustand ? `, ${zustand}` : '');
    if (wahl.getAttribute('aria-label') !== wort) wahl.setAttribute('aria-label', wort);
  });
}

/** Was das Bild der Auswahl gerade zeigt — ändert es sich nicht, wird nicht neu gezeichnet. */
let karteGezeigt = '';

/**
 * Die gewählten Clips als Bild: je Spur eine Bahn, je Clip ein Block in der Farbe seiner Spur an seiner Stelle in der Spanne,
 * darin ein Strich auf der Höhe seines Pegels. Gezeichnet in einem festen Raster (1000 × 100), das Stilblatt streckt es auf
 * die Höhe, die frei ist. Eine Anzeige: Sie nimmt keinen Zeiger und keinen Fokus, also darf sie bei jedem Wert neu entstehen.
 */
function zeigeClipsKarte(m, clips, spanne) {
  const bild = el.clipsKarte;
  if (!bild || !(spanne.takte > 0)) return;
  const schluessel = JSON.stringify([spanne.von, spanne.takte,
    clips.map((k) => [k.id, k.spur, k.startTakt, k.laengeTakte, k.db, k.farbe ?? m.spuren[k.spur]?.farbe ?? 0])]);
  if (schluessel === karteGezeigt) return;
  karteGezeigt = schluessel;
  const spuren = [...new Set(clips.map((k) => k.spur))].sort((a, b) => a - b);
  const bahn = 100 / spuren.length;
  // Der Namensraum kommt vom Bild selbst — hier steht keine Adresse.
  const form = (art, klasse, masse) => {
    const e = document.createElementNS(bild.namespaceURI, art);
    e.setAttribute('class', klasse);
    for (const [name, wert] of Object.entries(masse)) e.setAttribute(name, String(Math.round(wert * 100) / 100));
    return e;
  };
  const teile = [];
  // Jede Bahn ist ein eigener Streifen, und die Taktlinien laufen durch — das Bild liest sich als Ausschnitt der Zeitachse, nicht
  // als Kasten mit zwei Flecken. Höchstens sechzehn Linien: Bei einer langen Spanne steht nur jeder zweite, vierte … Takt.
  spuren.forEach((spur, n) => {
    teile.push(form('rect', 'insp-karte-bahn', { x: 0, y: n * bahn + bahn * 0.04, width: 1000, height: bahn * 0.92 }));
  });
  let schritt = 1;
  while (spanne.takte / schritt > 16) schritt *= 2;
  for (let t = Math.ceil(spanne.von / schritt) * schritt; t < spanne.bis; t += schritt) {
    if (t <= spanne.von) continue;
    const x = ((t - spanne.von) / spanne.takte) * 1000;
    teile.push(form('line', 'insp-karte-takt', { x1: x, y1: 0, x2: x, y2: 100 }));
  }
  for (const k of clips) {
    const n = spuren.indexOf(k.spur);
    const x = ((k.startTakt - spanne.von) / spanne.takte) * 1000;
    const breite = Math.max(6, (k.laengeTakte / spanne.takte) * 1000);
    const oben = n * bahn + bahn * 0.14;
    const hoch = bahn * 0.72;
    const block = form('rect', 'insp-karte-clip', { x, y: oben, width: breite, height: hoch });
    block.setAttribute('data-farbe', String(k.farbe ?? m.spuren[k.spur]?.farbe ?? 0));
    const db = Math.min(PEGEL_BILD_OBEN, Math.max(PEGEL_BILD_UNTEN, k.db));
    const y = oben + hoch * ((PEGEL_BILD_OBEN - db) / (PEGEL_BILD_OBEN - PEGEL_BILD_UNTEN));
    teile.push(block, form('line', 'insp-karte-pegel', { x1: x, y1: y, x2: x + breite, y2: y }));
  }
  bild.replaceChildren(...teile);
  const wort = `${clips.length} Clips auf ${spuren.length === 1 ? 'einer Spur' : `${spuren.length} Spuren`}, `
    + `${positionText(spanne.von)} bis ${positionText(spanne.bis)}`;
  if (bild.getAttribute('aria-label') !== wort) bild.setAttribute('aria-label', wort);
}

/** Ein Clip: Name, Lage, Pegel, Blenden, Schalter. */
function zeigeClip(z, c) {
  const m = z.modell;
  setzeFeld(el.name, clipAnzeigeName(c));
  setzeFeld(el.anfang, positionText(c.startTakt));
  setzeFeld(el.ende, positionText(c.startTakt + c.laengeTakte));
  setzeFeld(el.laenge, laengeText(c.laengeTakte));

  // Der Regler steht auf der Reglerstellung des Modells (höchstens +6), die Zahl zeigt, was gespielt wird — über der Skala
  // des Reglers also mehr als er: dieselbe Aussage wie an der Pegellinie im Clip.
  const gespielt = clipDbGespielt(c);
  if (el.pegel && el.pegel.dataset.schmutzig !== 'ja') {
    setzeFeld(el.pegel, String(c.db));
    const text = gespielt > DB_MAX ? `+${dbText(gespielt)}` : dbText(c.db);
    if (el.pegel.getAttribute('aria-valuetext') !== text) el.pegel.setAttribute('aria-valuetext', text);
  }
  setzeFeld(el.pegelZahl, (Math.round(gespielt * 10) / 10).toFixed(1));

  // Tempo-Angleich und Anker brauchen ein Beatgrid; ohne es sind sie gesperrt, und das Feld sagt, warum.
  const gitter = Boolean(clipGitter(c));
  const lage = warpLage(c, m);
  const warpAn = lage.an === true;
  sperre(el.warp, !gitter && !lage.lokal);
  if (el.warp && el.warp.checked !== warpAn) el.warp.checked = warpAn;
  if (el.warp) {
    const grund = !gitter && !lage.lokal ? 'Ohne Beatgrid lässt sich nichts angleichen' : 'Tempo des Clips auf das Projekt angleichen';
    if (el.warp.getAttribute('aria-label') !== grund) el.warp.setAttribute('aria-label', grund);
  }
  sperre(el.anker, !gitter);
  const ankerAn = c.ankerAn !== false;
  if (el.anker && el.anker.checked !== ankerAn) el.anker.checked = ankerAn;
  zeigeQuelle(z, c, lage);

  const farbe = c.farbe === null || c.farbe === undefined ? 'spur' : String(c.farbe);
  for (const feld of el.farbfelder) {
    const an = feld.dataset.farbe === farbe;
    if (feld.getAttribute('aria-pressed') !== String(an)) feld.setAttribute('aria-pressed', String(an));
  }
  druecke(el.farbeErben, farbe === 'spur');
  druecke(el.clipStumm, c.stumm === true);
}

// ── Tempo und Tonart der Quelle

let warnungenGezeigt = '';

/** Der Erklärsatz zu einem Stand (als Tooltip): was „von Hand“ und „aus dem Raster“ für die Zahl bedeuten. */
const STAND_ERKLAERUNG = {
  hand: 'Der Eintrag der Bibliothek ist Handarbeit: Die Analyse ändert ihn nicht. Die Bibliothek merkt nicht, ob Tempo oder Tonart von Hand kam.',
  raster: 'Die Bibliothek kennt kein Tempo für diese Datei; die Zahl kommt aus dem Beatgrid, das der Clip mitbringt.',
  gemessen: 'Die Analyse der Bibliothek hat es gemessen.',
  warpmarker: 'Der Clip hat eigene Warpmarker: Sein Tempo ist nicht eine Zahl, sondern ein Verlauf.',
  angeglichen: 'Der Tempo-Angleich dehnt den Clip, bis sein Raster auf das Projekttempo passt.',
};

/**
 * Tempo und Tonart der Quelle des gewählten Clips: drei Zahlen, jede mit ihrem Stand, und die Hinweise, wo sie nicht zusammenpassen.
 *
 * Die Zahlen kommen aus der Bibliothek, nicht aus dem Clip — der Clip trägt nur sein Raster (`intervallS`), eine Momentaufnahme
 * vom Ablegen. Was die Bibliothek heute weiss (neu analysiert, von Hand gesetzt), holt der Speicher der Seite (`z.quelle`); solange
 * seine Antwort aussteht, steht „wird gelesen“ da und nie ein Urteil.
 */
function zeigeQuelle(z, c, lage) {
  if (!el.qmTempo) return;
  const m = z.modell;
  const nachschlag = z.quelle?.(c.pfad) ?? { zustand: 'offen', eintrag: null };
  const g = clipGitter(c);
  const q = quelleLesen({
    bibliothek: nachschlag.zustand,
    eintrag: nachschlag.eintrag,
    gitterBpm: g ? 60 / g.intervallS : null,
    projektBpm: tempoSauber(m),
    warp: { an: lage.an === true, wirkt: lage.wirkt === true, grund: lage.grund, lokal: lage.lokal === true },
    tonhoeheHalbtoene: c.tonhoeheHalbtoene,
  });
  // Dreimal „unbekannt“ sagt weniger als der eine Hinweis darunter.
  const nichts = [q.tempo, q.tonart, q.spielt].every((w) => w.stand === 'unbekannt');
  if (el.qm && el.qm.hidden !== nichts) el.qm.hidden = nichts;
  const zahl = (bpm) => (bpm === null || bpm === undefined ? '–' : `${bpmText(bpm)} BPM`);
  const zeile = (wert, stand, text, standWort, standArt) => {
    setzeText(wert, text);
    setzeText(stand, standWort);
    if (stand.dataset.stand !== standArt) stand.dataset.stand = standArt;
    const erklaerung = STAND_ERKLAERUNG[standArt] ?? '';
    if (stand.title !== erklaerung) stand.title = erklaerung;
  };
  zeile(el.qmTempo, el.qmTempoStand, zahl(q.tempo.bpm), q.tempo.wort, q.tempo.stand);
  const n = Math.round(Number(c.tonhoeheHalbtoene) || 0);
  const klingt = q.tonart.klingt ? ` · klingt ${q.tonart.klingt} (${n > 0 ? '+' : '−'}${Math.abs(n)} ${Math.abs(n) === 1 ? 'Halbton' : 'Halbtöne'})` : '';
  zeile(el.qmTonart, el.qmTonartStand, q.tonart.camelot ?? '–', q.tonart.wort + klingt, q.tonart.stand);
  zeile(el.qmSpielt, el.qmSpieltStand, zahl(q.spielt.bpm), q.spielt.wort, q.spielt.stand);

  const schluessel = JSON.stringify(q.warnungen);
  if (schluessel !== warnungenGezeigt && el.qmWarnungen) {
    warnungenGezeigt = schluessel;
    el.qmWarnungen.replaceChildren(...q.warnungen.map((w) => {
      const punkt = baue('li', 'insp-qm-warnung', w.text);
      punkt.dataset.art = w.art;
      return punkt;
    }));
  }
}

/** Das Panorama in Kurzform („L 35“, „M“) neben dem Regler und ausgeschrieben für den Vorleser — dieselben Wörter wie im Kopf. */
function zeigePan(pan) {
  const kurz = haken.worte?.pan?.(pan) ?? String(pan);
  if (el.spurPanWert && el.spurPanWert.textContent !== kurz) el.spurPanWert.textContent = kurz;
  const lang = haken.worte?.panGesprochen?.(pan) ?? kurz;
  if (el.spurPan && el.spurPan.getAttribute('aria-valuetext') !== lang) el.spurPan.setAttribute('aria-valuetext', lang);
}

/** Welche Kette das Feld „Isolator und Filter“ gerade zeigt: Spur, Frost und Stand. Ändert sich einer, wird es neu geholt. */
let ketteGezeigt = '';

/**
 * Isolator und Filter der Spur — dieselben Elemente wie in der Klappe des Kopfes (`baueKette` in `schnitt.js`), geholt
 * über den Haken und hier eingehängt. Neu geholt wird nur, wenn sich Spur oder Stand geändert haben, und nie, solange der
 * Fokus in dem Feld liegt und die Spur dieselbe ist: Der Regler unter der Hand hat seinen Stand selbst gesetzt, und ein
 * Neubau zöge ihn weg.
 */
function zeigeKette(i, s, eis) {
  if (!el.spurKette) return;
  const vorn = `${i}|${eis}|`;
  const schluessel = vorn + JSON.stringify(s.kette);
  if (schluessel === ketteGezeigt) return;
  const haelt = el.spurKette.contains(document.activeElement) && ketteGezeigt.startsWith(vorn);
  ketteGezeigt = schluessel;
  if (haelt) return;
  const feld = haken.rufe.spurKetteFeld?.(i) ?? null;
  if (feld) el.spurKette.replaceChildren(feld);
  else el.spurKette.replaceChildren();
}

/**
 * Eine Spur: ihr Kanalzug. Dieselben Werte wie im Kopf der Spur — für eine kompakte Spur (eine Zeile) der einzige Ort,
 * an dem Pegel, Panorama, Isolator, Filter und der Modus der Automation stehen.
 */
function zeigeSpur(z, i) {
  const m = z.modell;
  const s = m.spuren[i];
  setzeFeld(el.spurName, s.name);
  druecke(el.spurStumm, s.stumm === true);
  druecke(el.spurSolo, s.solo === true);

  // Eine eingefrorene Spur: Pegel und Panorama stecken im Stem — gesperrt, mit demselben Satz wie am Kopf.
  const eis = spurEingefroren(m, i);
  const satz = eis ? eingefrorenReglerSatz(m, i) : '';
  if (el.spurSatz) {
    if (el.spurSatz.textContent !== satz) el.spurSatz.textContent = satz;
    if (el.spurSatz.hidden !== !eis) el.spurSatz.hidden = !eis;
  }
  for (const feld of [el.spurPegel, el.spurPegelZahl, el.spurPan]) sperre(feld, eis);

  if (el.spurPegel && el.spurPegel.dataset.schmutzig !== 'ja') {
    setzeFeld(el.spurPegel, String(s.db));
    const text = dbText(s.db);
    if (el.spurPegel.getAttribute('aria-valuetext') !== text) el.spurPegel.setAttribute('aria-valuetext', text);
  }
  setzeFeld(el.spurPegelZahl, (Math.round(s.db * 10) / 10).toFixed(1));
  if (el.spurPan && el.spurPan.dataset.schmutzig !== 'ja') {
    setzeFeld(el.spurPan, String(s.pan));
    zeigePan(s.pan);
  }

  for (const feld of el.spurFarben) druecke(feld, feld.dataset.farbe === String(s.farbe));
  // Die drei Stufen der Höhe kommen aus derselben Tabelle wie die Knöpfe im Band (`SPUR_HOEHEN`); eine Höhe dazwischen
  // (Griff, Alt + Rad) drückt keinen, und solange die Spuren die Fläche füllen, ist keine gewählt.
  for (const knopf of el.spurHoehen) {
    const stufe = z.hoehen?.find((h) => h.schluessel === knopf.dataset.hoehe);
    druecke(knopf, !z.fuellt && Boolean(stufe) && stufe.px === s.hoehe);
  }
  zeigeKette(i, s, eis);
  if (el.spurAuto && el.spurAuto.dataset.schmutzig !== 'ja') {
    const modus = z.autoModus?.(i) ?? '';
    if (el.spurAuto.value !== modus) el.spurAuto.value = modus;
  }
  zeigeFrost(z, i, eis);
}

/**
 * Einfrieren und Auftauen. Der Zustand kommt aus dem Modell (`spurEingefroren`: der Stem liegt auf der Spur). Nur „es rendert
 * gerade“ weiss allein jenes Modul (`z.frostLaeuft`).
 */
function zeigeFrost(z, i, eis) {
  if (!el.frost) return;
  const laeuft = z.frostLaeuft?.(i) === true;
  const zustand = laeuft ? 'rendert' : (eis ? 'eis' : 'frei');
  if (el.frostZeile && el.frostZeile.dataset.zustand !== zustand) el.frostZeile.dataset.zustand = zustand;
  druecke(el.frost, eis);
  sperre(el.frost, laeuft);
  setzeText(el.frostWort, laeuft ? 'rendert …' : (eis ? 'Auftauen' : 'Einfrieren'));
  setzeText(el.frostStand, laeuft ? 'der Stem entsteht' : (eis ? 'klingt aus dem Stem' : 'klingt aus ihren Clips'));
  const name = eis
    ? `Spur ${i + 1} auftauen — die ursprünglichen Clips kommen zurück`
    : `Spur ${i + 1} einfrieren — als Stem rendern und durch einen Clip ersetzen`;
  if (el.frost.getAttribute('aria-label') !== name) el.frost.setAttribute('aria-label', name);
}

// ── Verdrahtung ───────────────────────────────────────────────────────────────────────────────────

/**
 * Ein Feld für eine Stelle oder Länge: Enter und Verlassen übernehmen, die Pfeiltasten gehen einen Schritt (ein Druck ist
 * ein ganzer Zug und ein Schritt im Verlauf), Escape stellt den Wert wieder her.
 *
 * @param {HTMLInputElement|null} feld
 * @param {{wort: string, aktuell: () => number|null, lesen: (t: string) => number|null, setze: (wert: number) => void,
 *   beispiel: string}} d
 */
function ruesteStellenfeld(feld, d) {
  if (!feld) return;
  feld.addEventListener('input', () => { feld.dataset.schmutzig = 'ja'; });
  const uebernehmen = () => {
    delete feld.dataset.schmutzig;
    const wert = d.lesen(feld.value);
    if (wert === null) {
      haken.melde(`${d.wort}: „${feld.value.trim()}“ lässt sich nicht lesen — ${d.beispiel}`);
      zeige();
      return;
    }
    d.setze(wert);
    // Wurde nichts geändert (gleiche Zahl, oder das Modell hat abgesagt), steht danach wieder der Wert des Modells da.
    zeige();
  };
  feld.addEventListener('change', uebernehmen);
  feld.addEventListener('blur', () => { delete feld.dataset.schmutzig; zeige(); });
  feld.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') {
      e.preventDefault();
      uebernehmen();
      feld.select();
    } else if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      delete feld.dataset.schmutzig;
      zeige();
      haken.rufe.fokusZurueck?.();
    } else if ((e.key === 'ArrowUp' || e.key === 'ArrowDown') && !e.altKey && !e.metaKey) {
      e.preventDefault();
      const jetzt = d.aktuell();
      if (jetzt === null) return;
      delete feld.dataset.schmutzig;
      d.setze(jetzt + pfeilSchritt(e) * (e.key === 'ArrowUp' ? 1 : -1));
      zeige();
      feld.select();
    }
  });
}

/** Der gewählte Clip, oder `null`. */
function aktuellerClip() {
  const z = haken.zustand();
  const id = z.ids.length === 1 ? z.ids[0] : null;
  return id ? z.modell.clips.find((k) => k.id === id) ?? null : null;
}

/** Die gezeigte Spur als Nummer — oder `null`, wenn der Inspektor gerade keine Spur zeigt (ein Clip geht vor). */
function aktuelleSpur() {
  const z = haken.zustand();
  if (z.ids.length) return null;
  return Number.isInteger(z.spur) && z.modell.spuren[z.spur] ? z.spur : null;
}

/**
 * Die Spur-Ansicht. Jede Eingabe ruft einen Haken in `schnitt.js`, und der ruft dieselbe Modellfunktion wie der Griff im
 * Kopf der Spur (`spurSetzen`, `spurStumm`, `spurSolo`): `spurStelle` ist ein Schritt im Verlauf mit Neubau (wie der
 * Doppelklick am Fader), `spurVorschau` führt beim Ziehen nur das Modell und den Kopf nach (wie `input` am Fader),
 * `spurSichern` legt beim Loslassen den einen Schritt an (wie `change` am Fader).
 */
function verdrahteSpur() {
  const mitSpur = (ruf, ...rest) => {
    const i = aktuelleSpur();
    return i === null ? undefined : haken.rufe[ruf]?.(i, ...rest);
  };

  if (el.spurName) {
    el.spurName.addEventListener('input', () => { el.spurName.dataset.schmutzig = 'ja'; });
    el.spurName.addEventListener('change', () => {
      delete el.spurName.dataset.schmutzig;
      mitSpur('spurStelle', { name: el.spurName.value });
      zeige();
    });
    el.spurName.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') {
        e.preventDefault();
        el.spurName.blur();
        setTimeout(() => haken.rufe.fokusZurueck?.(), 0);
      } else if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        delete el.spurName.dataset.schmutzig;
        zeige();
        haken.rufe.fokusZurueck?.();
      }
    });
    el.spurName.addEventListener('blur', () => { delete el.spurName.dataset.schmutzig; zeige(); });
  }

  el.spurStumm?.addEventListener('click', () => { mitSpur('spurStummSchalten'); zeige(); });
  // Alt macht das Solo exklusiv — wie am S-Knopf im Kopf.
  el.spurSolo?.addEventListener('click', (e) => { mitSpur('spurSoloSchalten', e.altKey === true); zeige(); });

  if (el.spurPegel) {
    el.spurPegel.addEventListener('input', () => {
      el.spurPegel.dataset.schmutzig = 'ja';
      const s = mitSpur('spurVorschau', { db: Number(el.spurPegel.value) });
      if (!s) return;
      el.spurPegel.setAttribute('aria-valuetext', dbText(s.db));
      if (el.spurPegelZahl) el.spurPegelZahl.value = s.db.toFixed(1);
    });
    el.spurPegel.addEventListener('change', () => {
      delete el.spurPegel.dataset.schmutzig;
      haken.rufe.spurSichern?.();
      zeige();
    });
    // Doppelklick zurück auf 0,0 dB — der Hausgriff, den der Fader im Kopf auch trägt.
    el.spurPegel.addEventListener('dblclick', () => {
      delete el.spurPegel.dataset.schmutzig;
      mitSpur('spurStelle', { db: 0 });
      zeige();
    });
  }
  if (el.spurPegelZahl) {
    el.spurPegelZahl.addEventListener('input', () => { el.spurPegelZahl.dataset.schmutzig = 'ja'; });
    el.spurPegelZahl.addEventListener('change', () => {
      delete el.spurPegelZahl.dataset.schmutzig;
      const wert = Number(String(el.spurPegelZahl.value).replace(',', '.'));
      if (Number.isFinite(wert)) mitSpur('spurStelle', { db: Math.min(DB_MAX, Math.max(DB_MIN, wert)) });
      zeige();
    });
    el.spurPegelZahl.addEventListener('blur', () => { delete el.spurPegelZahl.dataset.schmutzig; zeige(); });
    el.spurPegelZahl.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') { e.preventDefault(); el.spurPegelZahl.blur(); setTimeout(() => haken.rufe.fokusZurueck?.(), 0); }
      if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); delete el.spurPegelZahl.dataset.schmutzig; zeige(); haken.rufe.fokusZurueck?.(); }
    });
  }

  if (el.spurPan) {
    el.spurPan.addEventListener('input', () => {
      el.spurPan.dataset.schmutzig = 'ja';
      const s = mitSpur('spurVorschau', { pan: Number(el.spurPan.value) });
      if (s) zeigePan(s.pan);
    });
    el.spurPan.addEventListener('change', () => {
      delete el.spurPan.dataset.schmutzig;
      haken.rufe.spurSichern?.();
      zeige();
    });
    // Doppelklick zurück in die Mitte — wie am Panoramaknopf im Kopf.
    el.spurPan.addEventListener('dblclick', () => {
      delete el.spurPan.dataset.schmutzig;
      mitSpur('spurStelle', { pan: 0 });
      zeige();
    });
  }

  for (const feld of el.spurFarben) {
    feld.addEventListener('click', () => { mitSpur('spurStelle', { farbe: Number(feld.dataset.farbe) }); zeige(); });
  }
  for (const knopf of el.spurHoehen) {
    knopf.addEventListener('click', () => { mitSpur('spurHoehe', knopf.dataset.hoehe); zeige(); });
  }

  // Einfrieren und Auftauen: derselbe Weg wie der Knopf in der Klappe „A“ des Kopfes (`schnitt-automation.js`) — er rendert den
  // Stem, schreibt in die Engine und sagt jede Absage in der Standzeile. Hier steht kein zweiter Weg.
  el.frost?.addEventListener('click', () => { mitSpur('spurFrostSchalten'); zeige(); });

  // Der Modus geht in die Engine (ein Schritt in ihrem Verlauf); bis die Antwort da ist, bleibt die Wahl stehen.
  el.spurAuto?.addEventListener('change', () => {
    el.spurAuto.dataset.schmutzig = 'ja';
    Promise.resolve(mitSpur('spurAutoModus', el.spurAuto.value)).finally(() => {
      delete el.spurAuto.dataset.schmutzig;
      zeige();
    });
  });
}

/**
 * Die Ansicht für mehrere Clips. Der Regler stellt alle um denselben Weg. Beim Loslassen ist es ein Schritt im Verlauf,
 * und der Regler federt in die Mitte zurück.
 */
function verdrahteClips() {
  let basis = null;
  const merke = () => {
    if (!basis) basis = gewaehlteClips(haken.zustand()).map((k) => ({ id: k.id, db: k.db }));
    return basis;
  };
  const stelle = (weg, sichern) => {
    const von = merke();
    if (von.length < 2) return 0;
    const ziel = pegelGemeinsam(von.map((k) => k.db), weg, DB_MIN, DB_MAX);
    const liste = von.map((k, n) => ({ id: k.id, db: ziel.dbs[n] }));
    if (sichern) haken.rufe.clipsPegelSetzen?.(liste, ziel.weg);
    else {
      haken.rufe.clipsPegelVorschau?.(liste);
      // Der Bereich und das Bild der Auswahl gehen mit — sie zeigen, was der Regler gerade tut.
      zeigeClips(haken.zustand());
    }
    return ziel.weg;
  };
  const wegText = (weg) => (weg === 0 ? 'kein Weg' : `${weg > 0 ? '+' : '−'}${einStelle(Math.abs(weg))} dB`);

  if (el.clipsPegel) {
    const regler = el.clipsPegel;
    /**
     * Der laufende Zug mit dem Zeiger: `{zeiger, x, zieht, weg}` — `null`, solange keiner läuft.
     *
     * Mit dem Zeiger ist der Regler ein Weg vom Druckpunkt aus, nicht eine Stelle auf der Schiene. Ein Schieberegler des
     * Browsers springt beim Druck neben den Daumen dorthin und feuert `input` und `change`: Ein einzelner Klick 40 px neben der
     * Mitte stellte alle gewählten Clips um 22 dB, ein Doppelklick zweimal — und weil der Regler danach in die Mitte federt,
     * addierte sich jeder weitere Klick.
     */
    let zug = null;
    const zeigeWeg = (weg) => {
      regler.value = String(weg);
      regler.setAttribute('aria-valuetext', wegText(weg));
      if (el.clipsPegelZahl) el.clipsPegelZahl.value = weg.toFixed(1);
    };
    const beende = (sichern) => {
      const lief = zug?.zieht === true;
      const weg = zug?.weg ?? 0;
      zug = null;
      if (lief) {
        if (sichern && weg !== 0) stelle(weg, true);
        else stelle(0, false);
      }
      basis = null;
      delete regler.dataset.schmutzig;
      zeige();
    };
    regler.addEventListener('pointerdown', (e) => {
      if (e.button !== 0 || regler.disabled) return;
      e.preventDefault();
      regler.focus({ preventScroll: true });
      regler.setPointerCapture(e.pointerId);
      zug = { zeiger: e.pointerId, x: e.clientX, zieht: false, weg: 0 };
    });
    regler.addEventListener('pointermove', (e) => {
      if (!zug || e.pointerId !== zug.zeiger) return;
      const dx = e.clientX - zug.x;
      if (!zug.zieht) {
        if (Math.abs(dx) < ZUG_SCHWELLE_PX) return;
        zug.zieht = true;
        regler.dataset.schmutzig = 'ja';
      }
      // Die ganze Breite der Schiene ist die ganze Skala; mit Umschalt ein Viertel davon (fein).
      const skala = Number(regler.max) - Number(regler.min);
      const roh = (dx / Math.max(1, regler.getBoundingClientRect().width)) * skala * (e.shiftKey ? 0.25 : 1);
      const gewollt = Math.round(Math.min(Number(regler.max), Math.max(Number(regler.min), roh)) * 10) / 10;
      // Der Daumen zeigt den Weg, der wirklich gegangen wird: Er bleibt stehen, wo der erste Clip anschlägt.
      zug.weg = stelle(gewollt, false);
      zeigeWeg(zug.weg);
    });
    regler.addEventListener('pointerup', (e) => { if (zug && e.pointerId === zug.zeiger) beende(true); });
    regler.addEventListener('pointercancel', (e) => { if (zug && e.pointerId === zug.zeiger) beende(false); });
    regler.addEventListener('lostpointercapture', () => { if (zug) beende(false); });
    regler.addEventListener('blur', () => { if (zug) beende(false); });
    regler.addEventListener('keydown', (e) => {
      if (e.key !== 'Escape' || !zug) return;
      e.preventDefault();
      e.stopPropagation();
      beende(false);
    });
    // Die Tastatur: `input` zeigt, `change` legt den Schritt an. Läuft ein Zug mit dem Zeiger, gilt dessen Weg.
    regler.addEventListener('input', () => {
      if (zug) { zeigeWeg(zug.weg); return; }
      regler.dataset.schmutzig = 'ja';
      const weg = stelle(Number(regler.value), false);
      regler.setAttribute('aria-valuetext', wegText(weg));
      if (el.clipsPegelZahl) el.clipsPegelZahl.value = weg.toFixed(1);
    });
    regler.addEventListener('change', () => {
      if (zug) return;
      const weg = Number(regler.value);
      if (basis || weg !== 0) stelle(weg, true);
      basis = null;
      delete regler.dataset.schmutzig;
      zeige();
    });
  }
  if (el.clipsPegelZahl) {
    el.clipsPegelZahl.addEventListener('input', () => { el.clipsPegelZahl.dataset.schmutzig = 'ja'; });
    el.clipsPegelZahl.addEventListener('change', () => {
      delete el.clipsPegelZahl.dataset.schmutzig;
      const weg = Number(String(el.clipsPegelZahl.value).replace(',', '.'));
      basis = null;
      if (Number.isFinite(weg) && weg !== 0) stelle(weg, true);
      basis = null;
      zeige();
    });
    el.clipsPegelZahl.addEventListener('blur', () => { delete el.clipsPegelZahl.dataset.schmutzig; zeige(); });
    el.clipsPegelZahl.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') { e.preventDefault(); el.clipsPegelZahl.blur(); setTimeout(() => haken.rufe.fokusZurueck?.(), 0); }
      if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); delete el.clipsPegelZahl.dataset.schmutzig; zeige(); haken.rufe.fokusZurueck?.(); }
    });
  }
  for (const [knopf, ruf] of [[el.clipsGruppieren, 'gruppieren'], [el.clipsVerbinden, 'verbinden'],
    [el.clipsDoppeln, 'doppeln'], [el.clipsLoeschen, 'loeschen']]) {
    knopf?.addEventListener('click', () => haken.rufe[ruf]?.());
  }
}

/** Hängt die Eingaben an die Elemente — einmal. */
function verdrahte() {
  verdrahteSpur();
  verdrahteClips();
  // Auf, zu, Band-Knopf.
  el.zu?.addEventListener('click', () => setzeOffen(false));
  el.knopf?.addEventListener('click', () => schalteInspektor());

  // Projekt: die Spurliste. Ein Hörer an der Liste (die Zeilen kommen und gehen mit den Spuren): Die Zeile wählt die Spur —
  // danach zeigt der Inspektor ihren Kanalzug (mit Stumm und Solo), und der Fokus geht an die Fläche, wo Esc die Wahl wieder
  // aufhebt.
  el.spurliste?.addEventListener('click', (e) => {
    const knopf = e.target instanceof Element ? e.target.closest('button[data-tat="wahl"]') : null;
    const zeile = knopf?.closest('[data-spur]');
    if (!zeile) return;
    const i = Number(zeile.dataset.spur);
    if (!Number.isInteger(i)) return;
    haken.rufe.spurWaehlen?.(i);
    setTimeout(() => haken.rufe.fokusZurueck?.(), 0);
  });

  // Projekt: das Tempo geht denselben Weg wie das Feld in der Kopfleiste.
  if (el.tempo) {
    el.tempo.addEventListener('input', () => { el.tempo.dataset.schmutzig = 'ja'; });
    el.tempo.addEventListener('change', () => {
      delete el.tempo.dataset.schmutzig;
      haken.rufe.tempo?.(el.tempo.value);
      zeige();
    });
    el.tempo.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') { e.preventDefault(); el.tempo.blur(); }
      if (e.key === 'Escape') { e.preventDefault(); delete el.tempo.dataset.schmutzig; zeige(); haken.rufe.fokusZurueck?.(); }
    });
  }

  // Clip: Name.
  if (el.name) {
    el.name.addEventListener('input', () => { el.name.dataset.schmutzig = 'ja'; });
    el.name.addEventListener('change', () => {
      delete el.name.dataset.schmutzig;
      const c = aktuellerClip();
      if (c) haken.rufe.clipName?.(c.id, el.name.value);
      zeige();
    });
    el.name.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') {
        e.preventDefault();
        el.name.blur();
        // Einen Zug später, weil `change` die Kacheln neu baut — wie beim Spurnamen: Der Fokus gehört danach auf die Fläche.
        setTimeout(() => haken.rufe.fokusZurueck?.(), 0);
      } else if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        delete el.name.dataset.schmutzig;
        zeige();
        haken.rufe.fokusZurueck?.();
      }
    });
    el.name.addEventListener('blur', () => { delete el.name.dataset.schmutzig; zeige(); });
  }

  // Clip: Anfang kürzt links (das Ende bleibt, der Ton bleibt liegen), Ende und Länge kürzen rechts.
  const beispiel = 'Takt.Schlag.Sechzehntel, zum Beispiel 5.1.1';
  ruesteStellenfeld(el.anfang, {
    wort: 'Anfang', beispiel,
    aktuell: () => aktuellerClip()?.startTakt ?? null,
    lesen: positionLesen,
    setze: (takt) => { const c = aktuellerClip(); if (c) haken.rufe.clipAnfang?.(c.id, takt); },
  });
  ruesteStellenfeld(el.ende, {
    wort: 'Ende', beispiel,
    aktuell: () => { const c = aktuellerClip(); return c ? c.startTakt + c.laengeTakte : null; },
    lesen: positionLesen,
    setze: (takt) => { const c = aktuellerClip(); if (c) haken.rufe.clipEnde?.(c.id, takt); },
  });
  ruesteStellenfeld(el.laenge, {
    wort: 'Länge', beispiel: 'Takte.Schläge.Sechzehntel, zum Beispiel 2.0.0',
    aktuell: () => aktuellerClip()?.laengeTakte ?? null,
    lesen: laengeLesen,
    setze: (takte) => { const c = aktuellerClip(); if (c) haken.rufe.clipLaenge?.(c.id, takte); },
  });

  // Clip: Pegel — der Regler zeigt beim Ziehen sofort (Vorschau am Clip), ein Schritt im Verlauf kommt beim Loslassen.
  if (el.pegel) {
    el.pegel.addEventListener('input', () => {
      const c = aktuellerClip();
      if (!c) return;
      el.pegel.dataset.schmutzig = 'ja';
      const db = haken.rufe.pegelVorschau?.(c.id, Number(el.pegel.value));
      if (Number.isFinite(db)) {
        el.pegel.setAttribute('aria-valuetext', dbText(db));
        if (el.pegelZahl) el.pegelZahl.value = db.toFixed(1);
      }
    });
    el.pegel.addEventListener('change', () => {
      delete el.pegel.dataset.schmutzig;
      const c = aktuellerClip();
      if (c) haken.rufe.pegelSetzen?.(c.id, Number(el.pegel.value));
      zeige();
    });
    // Doppelklick zurück auf 0,0 dB — der Hausgriff, den Spurfader, Pegellinie und Master schon tragen.
    el.pegel.addEventListener('dblclick', () => {
      delete el.pegel.dataset.schmutzig;
      const c = aktuellerClip();
      if (c) haken.rufe.pegelSetzen?.(c.id, 0);
      zeige();
    });
  }
  if (el.pegelZahl) {
    el.pegelZahl.addEventListener('input', () => { el.pegelZahl.dataset.schmutzig = 'ja'; });
    el.pegelZahl.addEventListener('change', () => {
      delete el.pegelZahl.dataset.schmutzig;
      const c = aktuellerClip();
      const wert = Number(String(el.pegelZahl.value).replace(',', '.'));
      if (c && Number.isFinite(wert)) haken.rufe.pegelSetzen?.(c.id, Math.min(DB_MAX, Math.max(DB_MIN, wert)));
      zeige();
    });
    el.pegelZahl.addEventListener('blur', () => { delete el.pegelZahl.dataset.schmutzig; zeige(); });
    el.pegelZahl.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') { e.preventDefault(); el.pegelZahl.blur(); setTimeout(() => haken.rufe.fokusZurueck?.(), 0); }
      if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); delete el.pegelZahl.dataset.schmutzig; zeige(); haken.rufe.fokusZurueck?.(); }
    });
  }

  // Clip: die zwei Schalter und die drei Taten rufen, was ihre Taste ruft.
  el.warp?.addEventListener('change', () => {
    const c = aktuellerClip();
    if (c) haken.rufe.warp?.(c.id);
    zeige();
  });
  el.anker?.addEventListener('change', () => {
    const c = aktuellerClip();
    if (c) haken.rufe.anker?.(c.id);
    zeige();
  });
  for (const [knopf, ruf] of [[el.doppeln, 'doppeln'], [el.teilen, 'teilen'], [el.loeschen, 'loeschen']]) {
    knopf?.addEventListener('click', () => haken.rufe[ruf]?.());
  }
}

/**
 * Rüstet den Inspektor: sucht die Elemente, füllt die Symbole, hängt die Eingaben an und stellt den gemerkten Zustand her.
 *
 * @param {{
 *   zustand: () => {modell: object, ids: string[], spur: number|null, rasterText: string},
 *   rufe: Record<string, Function>,
 *   melde: (satz: string) => void,
 *   speicher?: {lies: () => boolean|null, schreibe: (offen: boolean) => void},
 *   nachGroesse?: () => void
 * }} h
 * @returns {boolean} ob die Seite einen Inspektor hat
 */
export function ruesteInspektor(h) {
  haken = h;
  el.wurzel = hole('schnitt-inspektor');
  if (!el.wurzel) return false;
  el.knopf = hole('schnitt-inspektor-knopf');
  el.zu = hole('schnitt-inspektor-zu');
  el.titel = hole('insp-titel');
  el.farbe = hole('insp-farbe');
  el.ansichten = {
    projekt: hole('insp-projekt'), clip: hole('insp-clip'), clips: hole('insp-clips'), spur: hole('insp-spur'),
  };
  el.tempo = hole('insp-tempo');
  el.projektLaenge = hole('insp-laenge-projekt');
  el.projektUhr = hole('insp-laenge-uhr');
  el.raster = hole('insp-raster');
  el.zaehler = hole('insp-zaehler');
  el.spurliste = hole('insp-spurliste');
  el.clipsKarte = hole('insp-clips-karte');
  el.name = hole('insp-name');
  el.anfang = hole('insp-anfang');
  el.ende = hole('insp-ende');
  el.laenge = hole('insp-laenge');
  el.pegel = hole('insp-pegel');
  el.pegelZahl = hole('insp-pegel-zahl');
  el.warp = hole('insp-warp');
  el.anker = hole('insp-anker');
  el.qm = hole('insp-qm');
  el.qmTempo = hole('insp-qm-tempo');
  el.qmTempoStand = hole('insp-qm-tempo-stand');
  el.qmTonart = hole('insp-qm-tonart');
  el.qmTonartStand = hole('insp-qm-tonart-stand');
  el.qmSpielt = hole('insp-qm-spielt');
  el.qmSpieltStand = hole('insp-qm-spielt-stand');
  el.qmWarnungen = hole('insp-qm-warnungen');
  el.doppeln = hole('insp-doppeln');
  el.teilen = hole('insp-teilen');
  el.loeschen = hole('insp-loeschen');
  el.farbfelder = [...el.wurzel.querySelectorAll('#insp-farben-clip .insp-farbfeld')];
  for (const feld of el.farbfelder) {
    feld.removeAttribute('aria-disabled'); feld.removeAttribute('tabindex');
    feld.addEventListener('click', () => {
      const c = aktuellerClip();
      if (c) h.rufe.clipEigenschaften?.(c.id, { farbe: Number(feld.dataset.farbe) });
      zeige();
    });
  }
  const farben = hole('insp-farben-clip');
  farben?.setAttribute('aria-label', 'Eigene Farbe des Clips');
  const hinweis = farben?.nextElementSibling;
  if (hinweis?.classList.contains('insp-farben-hinweis')) hinweis.remove();
  el.farbeErben = baue('button', 'insp-farbe-erben'); el.farbeErben.type = 'button'; el.farbeErben.append(symbol('zurueck', 14));
  el.farbeErben.title = 'Farbe der Spur übernehmen'; el.farbeErben.setAttribute('aria-label', el.farbeErben.title);
  el.farbeErben.dataset.clipFarbeErben = 'ja';
  el.farbeErben.addEventListener('click', () => { const c = aktuellerClip(); if (c) h.rufe.clipEigenschaften?.(c.id, { farbe: null }); zeige(); });
  farben?.append(el.farbeErben);
  // Stumm des Clips: Symbol und Wort in Inhaltsbreite statt eines 255 px breiten Wortknopfs; der Zustand bleibt
  // `aria-pressed`, gedrückt in `--schlecht` wie M im Spurkopf (`.insp-ms-stumm[aria-pressed="true"]`).
  el.clipStumm = baue('button', 'insp-ms insp-ms-stumm insp-ms-clip'); el.clipStumm.type = 'button';
  el.clipStumm.append(symbol('stumm', 14), baue('span', 'insp-ms-wort', 'Stumm'));
  el.clipStumm.setAttribute('aria-label', 'Clip stumm schalten');
  el.clipStumm.title = 'Clip stumm schalten';
  el.clipStumm.addEventListener('click', () => { const c = aktuellerClip(); if (c) h.rufe.clipEigenschaften?.(c.id, { stumm: !c.stumm }); zeige(); });
  // Name und Stumm in einer Zeile — wie Name und M im Spurkopf; das Namensfeld behält seine Kennung und seine Hörer.
  if (el.name) {
    const reihe = baue('div', 'insp-name-reihe');
    el.name.before(reihe);
    reihe.append(el.name, el.clipStumm);
  }
  // Eine Spur.
  el.spurName = hole('insp-spur-name');
  el.spurStumm = hole('insp-spur-stumm');
  el.spurSolo = hole('insp-spur-solo');
  el.spurPegel = hole('insp-spur-pegel');
  el.spurPegelZahl = hole('insp-spur-pegel-zahl');
  el.spurPan = hole('insp-spur-pan');
  el.spurPanWert = hole('insp-spur-pan-wert');
  el.spurSatz = hole('insp-spur-satz');
  el.spurFarben = [...el.wurzel.querySelectorAll('#insp-farben-spur .insp-farbfeld')];
  el.spurHoehen = [...el.wurzel.querySelectorAll('#insp-spur-hoehe .insp-seg')];
  el.spurKette = hole('insp-spur-kette');
  el.spurAuto = hole('insp-spur-auto');
  // Die vier Modi der Automation kommen aus dem Modul, das sie schreibt — hier steht keine zweite Liste.
  if (el.spurAuto && !el.spurAuto.options.length) {
    for (const [wert, wort] of h.autoModi ?? []) el.spurAuto.append(new Option(wort, wert));
  }
  el.frost = hole('insp-spur-frost');
  el.frostZeile = hole('insp-spur-frost-zeile');
  el.frostWort = hole('insp-spur-frost-wort');
  el.frostStand = hole('insp-spur-frost-stand');
  // Mehrere Clips.
  el.clipsVon = hole('insp-clips-von');
  el.clipsBis = hole('insp-clips-bis');
  el.clipsSpanne = hole('insp-clips-spanne');
  el.clipsUhr = hole('insp-clips-uhr');
  el.clipsSpuren = hole('insp-clips-spuren');
  el.clipsPegel = hole('insp-clips-pegel');
  el.clipsPegelZahl = hole('insp-clips-pegel-zahl');
  el.clipsBereich = hole('insp-clips-bereich');
  el.clipsGruppieren = hole('insp-clips-gruppieren');
  el.clipsVerbinden = hole('insp-clips-verbinden');
  el.clipsDoppeln = hole('insp-clips-doppeln');
  el.clipsLoeschen = hole('insp-clips-loeschen');
  el.rolle = hole('insp-rolle');
  el.zeitbereich = baueZeitbereichInspektor(document, h);
  el.rolle?.prepend(el.zeitbereich.wurzel);
  el.ansichten.zeitbereich = el.zeitbereich.wurzel;
  schnittFx = ruesteSchnittFx({
    clipAnsicht: el.ansichten.clip,
    spurAnsicht: el.ansichten.spur,
    zustand: () => haken.zustand(),
    melde: (satz) => haken.melde?.(satz),
    sperrSatz: (i) => spurEingefroren(haken.zustand().modell, i)
      ? eingefrorenReglerSatz(haken.zustand().modell, i) : null,
  });
  ruesteInspektorKlappen(document);
  fuelleSymbole(el.wurzel);
  verdrahte();
  ruesteAbschnitte();
  let gemerkt = null;
  try { gemerkt = h.speicher?.lies?.() ?? null; } catch { gemerkt = null; }
  setzeOffen(gemerkt !== false, false);
  return true;
}
