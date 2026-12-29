/**
 * Eine fehlende Quelle zuordnen. Eine Datei, die ein Clip benutzt, ist weg
 *
 * (verschoben, umbenannt, ein anderer Rechner): Die Kachel ist schraffiert, die Projektkarte sagt „1 Datei fehlt“.
 */

import { token } from './websocket.js';
import { ruesteAbleitungen, ableitungAuffrischen } from './schnitt-ableitungen.js';
import { ruesteSeqHerkunft } from './schnitt-seq-herkunft.js';
import {
  quellePfadGleich, clipsDerQuelle, quelleVergleich, quelleErsetzen, clipAnzeigeName,
} from './schnitt-modell.js';

/** Die Haken zur Aussenwelt. `null`, solange nicht gerüstet. */
let haken = null;
let notenherkunft = null;

/** Die Elemente des Blocks. */
let el = null;

/**
 * Der Clip, dem eine Quelle fehlt (der erste gewählte mit nicht lesbarer Quelle) — oder `null`.
 *
 * @type {{id: string, pfad: string, name: string}|null}
 */
let ziel = null;

/** Was das Projekt über die alte Quelle hält (`sources[].format`), je Pfad einmal gelesen. */
let altFormat = { pfad: null, abtastrate: undefined, kanaele: undefined };

/**
 * Die gewählte Bibliothekszeile samt dem, was sich über die Datei erfahren liess.
 *
 * @type {{pfad: string, name: string, dauerS: number, abtastrate?: number, kanaele?: number}|null}
 */
let kandidat = null;

/** Die Nummer der jüngsten Anfrage: Eine ältere Antwort, die später ankommt, ändert nichts. */
let anfrageNr = 0;

/** Der Name einer Datei ohne Ordner. */
function dateiName(pfad) {
  return String(pfad ?? '').split(/[\\/]/).pop() || String(pfad ?? '');
}

/** Der erste gewählte Clip, dessen Quelle die Engine nicht lesen kann — oder `null`. */
function suche() {
  for (const c of haken.gewaehlteClips()) {
    if (haken.fehlt(c.pfad)) return { id: c.id, pfad: c.pfad, name: c.name };
  }
  return null;
}

function reichweite() {
  const gewaehlt = el.wurzel.querySelector('input[name="schnitt-quelle-reichweite"]:checked');
  return gewaehlt && gewaehlt.value === 'alle' ? 'alle' : 'eins';
}

/** Die Clips, die den Tausch bekämen: der eine oder alle mit derselben Quelle. */
function betroffeneIds() {
  if (!ziel) return [];
  const { sichtbar } = clipsDerQuelle(haken.modell(), ziel.pfad);
  return reichweite() === 'alle' ? sichtbar : [ziel.id];
}

/** Hebt die gewählte Zeile der Bibliothek hervor (die Liste wird neu gebaut, also bei jedem Auffrischen). */
function markiereZeile() {
  for (const zeile of document.querySelectorAll('.schnitt-bib-zeile[data-pfad]')) {
    if (kandidat && quellePfadGleich(zeile.dataset.pfad, kandidat.pfad)) zeile.dataset.kandidat = 'true';
    else delete zeile.dataset.kandidat;
  }
}

function zeigeText() {
  quelleVorhoerStand(haken.vorhoerBild());
  if (!ziel) return;
  const { sichtbar, verdeckt } = clipsDerQuelle(haken.modell(), ziel.pfad);
  el.frage.textContent = `Die Datei „${dateiName(ziel.pfad)}“ fehlt. Eine Zeile der Bibliothek wählen, die ihren Platz einnimmt.`;
  el.eins.textContent = 'nur diesen Clip';
  el.alle.textContent = sichtbar.length === 1
    ? 'alle Clips mit dieser Quelle (nur dieser eine)'
    : `alle ${sichtbar.length} Clips mit dieser Quelle`
      + (verdeckt > 0 ? ` (dazu ${verdeckt} verdeckte, die unverändert bleiben)` : '');
  el.alleWahl.disabled = sichtbar.length <= 1;
  if (el.alleWahl.disabled && el.alleWahl.checked) el.einsWahl.checked = true;

  if (!kandidat) {
    el.vergleich.textContent = '';
    el.betroffene.textContent = '';
    el.ersetzen.disabled = true;
    el.ersetzen.textContent = 'Quelle ersetzen';
    return;
  }
  const betroffene = betroffeneIds()
    .map((id) => haken.modell().clips.find((c) => c.id === id))
    .filter(Boolean);
  const alt = { dauerS: Number(betroffene[0]?.dauerS) || undefined, abtastrate: altFormat.abtastrate, kanaele: altFormat.kanaele };
  const v = quelleVergleich(alt, kandidat, betroffene, haken.modell().tempo);
  el.vergleich.textContent = `Gewählt: „${dateiName(kandidat.pfad)}“. ${v.satz}.`;
  // Der Name, den die Kachel trägt: Ein Clip ohne eigenen Namen hält seinen Pfad als Vorgabe.
  el.betroffene.textContent = 'Betroffene Clips: ' + betroffene.map(c => `„${clipAnzeigeName(c)}“ (Spur ${c.spur + 1}, Takt ${c.startTakt + 1})`).join('; ');
  el.ersetzen.disabled = false;
  // Die Vorschau und die konkreten Clips stehen vor dem Tausch; der Tausch bleibt eine ausdrückliche Entscheidung.
  el.ersetzen.textContent = v.urteil === 'abweichend' ? 'Trotzdem ersetzen' : 'Quelle ersetzen';
}

/**
 * Frischt den Block auf — gerufen, wenn sich Auswahl oder Fläche ändern (`zeichne()`, `zeigeAuswahl()`).
 * Ohne gewählten Clip mit fehlender Quelle ist der Block weg und vergisst die Wahl.
 */
export function quelleAuffrischen() {
  void notenherkunft?.auffrischen();
  void ableitungAuffrischen();
  if (!el?.wurzel || !haken) return;
  const z = suche();
  if (!z) {
    el.wurzel.hidden = true;
    ziel = null;
    kandidat = null;
    quelleVorhoerStand(haken.vorhoerBild());
    markiereZeile();
    return;
  }
  const anderes = !ziel || !quellePfadGleich(ziel.pfad, z.pfad);
  ziel = z;
  if (anderes) {
    kandidat = null;
    altFormat = { pfad: z.pfad, abtastrate: undefined, kanaele: undefined };
    void holeAltFormat(z.pfad);
  }
  el.wurzel.hidden = false;
  zeigeText();
  markiereZeile();
}

/** Was das Projekt über die alte Quelle festhält — das kanonische Dokument, einmal je Pfad. Still, wenn es nichts gibt. */
async function holeAltFormat(pfad) {
  const name = haken.projektName();
  if (!name) return;
  try {
    const a = await fetch(`/projekt?name=${encodeURIComponent(name)}&token=${encodeURIComponent(token())}&format=kanonisch`);
    if (!a.ok) return;
    const doc = await a.json();
    const q = (Array.isArray(doc?.sources) ? doc.sources : []).find((s) => quellePfadGleich(s?.location, pfad));
    if (!q || !q.format || !ziel || !quellePfadGleich(ziel.pfad, pfad)) return;
    altFormat = { pfad, abtastrate: Number(q.format.sampleRate) || undefined, kanaele: Number(q.format.channels) || undefined };
    zeigeText();
  } catch {
    // Das Projekt kennt die Datei nicht oder ist nicht lesbar: Dann steht „nicht festgehalten“ im Vergleich — ehrlich genug.
  }
}

/**
 * Ohne Clip mit fehlender Quelle tut der Klick nichts (die Zeile ist ein Ziehgriff).
 *
 * @param {{pfad: string, name?: string, titel?: string, dauerS?: number}} eintrag
 * @returns {boolean} ob die Wahl angenommen wurde — nur dann nimmt die Zeile der Taste (Leertaste rollt sonst die Liste) ihre Wirkung
 */
export function quelleGewaehlt(eintrag) {
  if (!el?.wurzel || !haken || !ziel || !eintrag?.pfad) return false;
  const nr = ++anfrageNr;
  kandidat = { pfad: eintrag.pfad, name: eintrag.titel || eintrag.name || dateiName(eintrag.pfad), dauerS: Number(eintrag.dauerS) || NaN };
  zeigeText();
  markiereZeile();
  insBild();
  void holeNeuesFormat(eintrag.pfad, nr);
  return true;
}

/**
 * Die Antwort auf die Wahl einer Zeile gehört ins Bild.
 *
 * Der Block steht in der Bibliothekssäule über der Liste. `nearest` rollt nur, wenn etwas fehlt: Ist der Block schon ganz zu
 * sehen, bleibt die Säule stehen.
 */
function insBild() {
  if (!el?.wurzel || el.wurzel.hidden) return;
  const wie = { block: 'nearest', inline: 'nearest', behavior: 'instant' };
  el.wurzel.scrollIntoView(wie);
  el.ersetzen.scrollIntoView(wie);
  if (el.vergleich.textContent) el.vergleich.scrollIntoView(wie);
}

/** Originalformat aus derselben gehaltenen Quelle; verspätete Antworten ändern keine neuere Wahl. */
async function holeNeuesFormat(pfad, nr) {
  try {
    const a = await fetch(`/wellenform-datei?kopf=true&pfad=${encodeURIComponent(pfad)}&token=${encodeURIComponent(token())}`,
      { cache: 'no-cache', signal: AbortSignal.timeout(10000) });
    if (!a.ok) return;
    const kopf = await a.json();
    if (nr !== anfrageNr || !kandidat || kandidat.pfad !== pfad) return;
    if (Number.isSafeInteger(kopf.abtastrate) && kopf.abtastrate > 0) kandidat.abtastrate = kopf.abtastrate;
    if (Number.isSafeInteger(kopf.kanaele) && kopf.kanaele > 0) kandidat.kanaele = kopf.kanaele;
    if (kandidat.abtastrate && Number.isSafeInteger(kopf.frames) && kopf.frames > 0) kandidat.dauerS = kopf.frames / kandidat.abtastrate;
    zeigeText();
    insBild();
  } catch {
    // Keine lesbare Metadatenantwort: Unbekannt wird nicht als gleich gewertet.
  }
}

/** Derselbe Dateivorschauzustand wie Export/Piano-Roll; Stopp bleibt auch nach dem Tausch erreichbar. */
export function quelleVorhoerStand() {
  if (!el) return;
  const b = haken.vorhoerBild();
  const laeuft = b?.name === 'Ersatzquelle' && !['bereit', 'gestoppt', 'ersetzt', 'fehler'].includes(b.phase);
  el.vorschau.hidden = !kandidat && !laeuft;
  el.vorhoeren.disabled = !kandidat || !Number.isFinite(kandidat.dauerS) || kandidat.dauerS <= 0 || b?.beschäftigt === true || b?.stopOffen === true;
  el.vorhoerStop.disabled = b?.stopOffen === true || (!laeuft && !b?.beschäftigt);
  el.vorhoerStand.textContent = b?.text ? (b.name ? b.name + ' · ' : '') + b.text : 'Bereit zum Vorhören.';
}

/** Der Klick auf „Quelle ersetzen“: ein Modellstand, ein Schritt. */
function ersetzen() {
  if (!ziel || !kandidat) return;
  const ids = betroffeneIds();
  const neu = quelleErsetzen(haken.modell(), ids, kandidat.pfad, kandidat.dauerS);
  if (!neu) {
    haken.melde('Quelle ersetzen ging nicht: Das Modell hat den Tausch abgewiesen — nichts geändert');
    return;
  }
  const alt = ziel.pfad;
  const wen = ids.length === 1 ? 'an diesem Clip' : `an ${ids.length} Clips`;
  haken.ersetze(neu, `Quelle ersetzt ${wen}: „${dateiName(alt)}“ → „${dateiName(kandidat.pfad)}“`);
  kandidat = null;
}

/**
 * Rüstet den Block. Ohne die Elemente in `schnitt.html` tut das Modul nichts.
 *
 * @param {{
 *   modell: () => object,
 *   gewaehlteClips: () => Array<{id: string, pfad: string, name: string}>,
 *   fehlt: (pfad: string) => boolean,
 *   projektName: () => string|null,
 *   ersetze: (neuesModell: object, satz: string) => void,
 *   melde: (satz: string) => void,
 *   vorhoeren: (quelle: object) => {id?: number, grund?: string},
 *   vorhoerStopp: () => {id?: number, grund?: string},
 *   vorhoerBild: () => object,
 * }} h
 */
export function ruesteQuelle(h) {
  haken = h;
  const wurzel = document.getElementById('schnitt-quelle');
  if (!wurzel) return;
  el = {
    wurzel,
    frage: document.getElementById('schnitt-quelle-frage'),
    vergleich: document.getElementById('schnitt-quelle-vergleich'),
    betroffene: document.getElementById('schnitt-quelle-betroffene'),
    vorschau: document.getElementById('schnitt-quelle-vorschau'),
    vorhoeren: document.getElementById('schnitt-quelle-vorhoeren'),
    vorhoerStop: document.getElementById('schnitt-quelle-vorhoer-stopp'),
    vorhoerStand: document.getElementById('schnitt-quelle-vorhoer-stand'),
    eins: document.getElementById('schnitt-quelle-eins'),
    alle: document.getElementById('schnitt-quelle-alle'),
    einsWahl: wurzel.querySelector('input[value="eins"]'),
    alleWahl: wurzel.querySelector('input[value="alle"]'),
    ersetzen: document.getElementById('schnitt-quelle-ersetzen'),
  };
  ruesteAbleitungen(h);
  notenherkunft = ruesteSeqHerkunft(h, wurzel);
  el.ersetzen.addEventListener('click', ersetzen);
  el.vorhoeren.addEventListener('click', () => {
    if (!kandidat || el.vorhoeren.disabled) return;
    const r = haken.vorhoeren(kandidat);
    if (r?.grund) el.vorhoerStand.textContent = r.grund;
  });
  el.vorhoerStop.addEventListener('click', () => {
    const r = haken.vorhoerStopp();
    if (r?.grund) el.vorhoerStand.textContent = r.grund;
  });
  quelleVorhoerStand(haken.vorhoerBild());
  // Die Wahl der Reichweite ändert, wer den Tausch bekommt — und damit den Vergleich (Reichweite, Zahl der Clips).
  for (const wahl of wurzel.querySelectorAll('input[name="schnitt-quelle-reichweite"]')) {
    wahl.addEventListener('change', () => zeigeText());
  }
}
