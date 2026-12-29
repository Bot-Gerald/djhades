// Die Schnittseite und die Einstellungsseite lesen dieselben Browser-Wahlen. Keine
// Projekt- oder Klangdaten.
import { sichtVorgabe, TAKT_PX_MIN, TAKT_PX_MAX, PITCH_ANZAHL, PITCH_MAX, notenName } from './piano-roll.js';
import { symbol } from './symbole.js';
import { schnittKontextLesen } from './einstellungen-schnitt-kontext.js';
import { erstelleEinstellungsSitzung, einstellungenVorgabeSetzen, einstellungenWiederherstellen,
  resetSchnappschuss, RESET_BEREICHE } from './einstellungen-speicher.js';
const dokumentSitzungen = new WeakMap();
const wahl = (name, werte) => ({ name, werte });
const zahl = (name, min, max, step = 1) => ({ name, min, max, step });
const schalter = name => ({ name, schalter: true });
export const SCHNITT_FELDER = Object.freeze([
  { id: 'schnitt-raster', name: 'Raster und Magnete', symbol: 'raster', key: 'hades-schnitt-rasten', basis: { stufe: 'auto', kante: false, marke: false, region: false }, felder: {
    stufe: wahl('Raster', [['auto', 'Auto'], [1, 'Takt'], [2, '1/2'], [4, '1/4'], [8, '1/8'], [16, '1/16'], [32, '1/32'], [0, 'Aus']]),
    kante: schalter('Clipkante'), marke: schalter('Marke'), region: schalter('Region'),
  } },
  { id: 'schnitt-nahansicht', name: 'Nahansicht', symbol: 'welle', key: 'hades-schnitt-nahansicht', basis: 'aus', felder: { wert: wahl('Nahansicht', [['aus', 'Aus'], ['an', 'An']]) } },
  { id: 'schnitt-vorlauf', name: 'Vorlauf\u2060', symbol: 'uhr', key: 'hades-schnitt-vorlauf', basis: '2', felder: { wert: zahl('Takte', 0, 16) } },
  { id: 'schnitt-mitlaufen', name: 'Kopf mitführen', symbol: 'ansicht', key: 'hades-schnitt-mitlaufen', basis: 'an', felder: { wert: wahl('Kopf im Bild', [['aus', 'Aus'], ['an', 'An']]) } },
  { id: 'schnitt-kollision', name: 'Überlappung', symbol: 'klinge', key: 'hades-schnitt-kollision', basis: 'ruecken', felder: { wert: wahl('Beim Ablegen', [['ruecken', 'An die Kante rücken'], ['absagen', 'Absagen']]) } },
  { id: 'schnitt-taktweite', name: 'Taktweite', symbol: 'lupe', key: 'hades-schnitt-zoom', basis: '120', felder: { wert: zahl('Pixel je Takt', 1, 384000) } },
  { id: 'schnitt-saeule', name: 'Bibliothekssäule', symbol: 'ordner', key: 'hades-schnitt-saeule', basis: 'auf', felder: { wert: wahl('Bibliothek', [['zu', 'Zugeklappt'], ['auf', 'Aufgeklappt']]) } },
  { id: 'schnitt-inspektor', name: 'Inspektor', symbol: 'ansicht', key: 'hades-schnitt-inspektor', basis: 'auf', felder: { wert: wahl('Inspektor', [['zu', 'Zugeklappt'], ['auf', 'Aufgeklappt']]) } },
  { id: 'schnitt-decks', name: 'Deckband', symbol: 'decks', key: 'hades-schnitt-decks', basis: 'zu', felder: { wert: wahl('Deckband', [['zu', 'Zugeklappt'], ['auf', 'Aufgeklappt']]) } },
  { id: 'schnitt-spektrum', name: 'Spektrum', symbol: 'welle', key: 'hades-schnitt-spektrum', basis: 'aus', felder: { wert: wahl('Spektrum', [['aus', 'Aus'], ['an', 'An']]) } },
  { id: 'schnitt-pegelgitter', name: 'dB-Gitter', symbol: 'welle', key: 'hades-schnitt-pegelgitter', basis: 'aus', felder: { wert: wahl('dB-Gitter in den Clips', [['aus', 'Aus'], ['an', 'An']]) } },
  { id: 'notenklappe', name: 'Piano-Roll', symbol: 'noten', key: 'hades-piano-roll', basis: 'zu', felder: { wert: wahl('Piano-Roll', [['zu', 'Zugeklappt'], ['auf', 'Aufgeklappt']]) } },
  { id: 'schnitt-zeitformat', name: 'Zeitformat', symbol: 'uhr', key: 'hades-schnitt-zeitformat', basis: 'takte', felder: { wert: wahl('Lineal', [['takte', 'Takte'], ['zeit', 'Zeit']]) } },
  { id: 'schnitt-slices', name: 'Slice-Vorschläge', symbol: 'klinge', key: 'hades-schnitt-slices', basis: { empfindlichkeit: 0.5, abstandMs: 30, nullrasten: false }, felder: {
    empfindlichkeit: zahl('Empfindlichkeit', 0, 1, 0.01), abstandMs: zahl('Abstand in ms', 1, 10000), nullrasten: schalter('Nulldurchgang'),
  } },
  { id: 'notenansicht', name: 'Notenansicht', symbol: 'noten', key: 'hades-piano-roll-sicht', basis: { ...sichtVorgabe(), skalaTon: -1, skalaArt: 'dur', ghost: '' }, felder: {
    skalaTon: wahl('Skala', [[-1, 'Aus'], ...['C', 'C♯', 'D', 'D♯', 'E', 'F', 'F♯', 'G', 'G♯', 'A', 'A♯', globalThis.hadesSprache?.sprache === 'en' ? 'B' : 'H'].map((n, i) => [i, n])]),
    skalaArt: wahl('Art', [['dur', 'Dur'], ['moll', 'Moll']]),
    taktPx: zahl('Pixel je Takt', TAKT_PX_MIN, TAKT_PX_MAX),
    schritt: zahl('Linkes Sechzehntel', 0, Number.MAX_SAFE_INTEGER, 0.01),
    pitchOben: wahl('Obere Note', Array.from({ length: PITCH_MAX - PITCH_ANZAHL + 2 }, (_, i) => [i + PITCH_ANZAHL - 1, notenName(i + PITCH_ANZAHL - 1)])),
    ghost: { ...wahl('Vergleichsmuster', [['', 'Aus']]), kontext: true },
  } },
]);

export function leseSchnittWahl(definition, speicher) {
  let roh = null;
  try { roh = speicher?.getItem(definition.key); } catch { /* ohne Speicher gilt die Vorgabe */ }
  if (!roh) return { ...(typeof definition.basis === 'object' ? definition.basis : { wert: definition.basis }) };
  if (typeof definition.basis !== 'object') return { wert: roh };
  try {
    const wert = JSON.parse(roh);
    const neu = { ...definition.basis, ...(wert && typeof wert === 'object' ? wert : {}) };
    if (definition.id === 'schnitt-raster' && wert && !Object.hasOwn(wert, 'stufe')) {
      neu.stufe = wert.fein === true ? 16 : wert.schlag === true ? 4 : wert.takt === true ? 1 : 0;
    }
    return neu;
  }
  catch { return { ...definition.basis }; }
}

export function schreibeSchnittWahl(definition, feld, wert, speicher, kontextWerte = []) {
  const regel = definition.felder[feld];
  if (!regel) return false;
  if (regel.werte) {
    const option = [...regel.werte, ...kontextWerte.map(v => [v, v])].find(([v]) => String(v) === String(wert));
    if (!option) return false;
    wert = option[0];
  } else if (regel.schalter) wert = wert === true;
  else {
    wert = Number(wert);
    if (!Number.isFinite(wert)) return false;
    wert = Math.max(regel.min, Math.min(regel.max, wert));
    if (regel.step === 1) wert = Math.round(wert);
  }
  const alt = leseSchnittWahl(definition, speicher);
  const neu = { ...alt, [feld]: wert };
  speicher.setItem(definition.key, typeof definition.basis === 'object' ? JSON.stringify(neu) : String(wert));
  return true;
}

/** Der vollständige Gruppenwert bleibt im Snapshot, die Rücknahme betrifft nur diese Zeile. */
export function setzeSchnittVorgabe(definition, speicher, sitzung = null) {
  const neu = typeof definition.basis === 'object'
    ? { ...leseSchnittWahl(definition, sitzung ?? speicher), ...definition.basis } : definition.basis;
  return einstellungenVorgabeSetzen(speicher, 'schnitt', definition.key,
    typeof neu === 'object' ? JSON.stringify(neu) : String(neu), sitzung);
}

export function baueSchnittEinstellungsZeile(dokument, definition, katalog, rahmen, melde, schnittOeffnen = null) {
  // „Sofort“ ist der Regelfall und sagt nichts; der Untertitel nennt nur, wann eine Wahl nicht sofort wirkt.
  const wirksam = /^sofort$/i.test(String(katalog.meta.wirksam).trim()) ? '' : katalog.meta.wirksam;
  const z = { ...katalog, bereich: 'schnitt', typ: 'regler', name: definition.name, symbol: definition.symbol,
    untertitel: wirksam, rang: SCHNITT_FELDER.indexOf(definition),
    suchBereich: katalog.bereich,
    suchworte: katalog.suchworte + ' schnitt ' + Object.values(definition.felder).map(f => f.name).join(' ') };
  const { wurzel, bedienung } = rahmen(z);
  bedienung.classList.add('einst-schnitt-felder');
  const zugriff = () => dokument.defaultView.localStorage;
  let sitzung = dokumentSitzungen.get(dokument);
  if (!sitzung) {
    sitzung = { speicher: erstelleEinstellungsSitzung(zugriff, r => { if (!r.ok) melde(r.grund); }), resetAnzeigen: new Set() };
    dokumentSitzungen.set(dokument, sitzung);
  }
  const speicher = sitzung.speicher;
  const felder = [];
  let muster = [];
  // Eine Zeile mit genau einer Auswahl nennt sie nicht noch einmal: Der Name der Zeile sagt es („Inspektor“ — „Inspektor“).
  // Das Label bleibt für die Sprachausgabe da, nur sein Text steht nicht im Bild.
  const einzelneAuswahl = Object.keys(definition.felder).length === 1 && Boolean(Object.values(definition.felder)[0].werte);
  for (const [key, regel] of Object.entries(definition.felder)) {
    const label = dokument.createElement('label');
    if (einzelneAuswahl) {
      const versteckt = dokument.createElement('span');
      versteckt.className = 'visuell-versteckt';
      versteckt.textContent = regel.name;
      label.append(versteckt);
    } else label.append(dokument.createTextNode(regel.name));
    const feld = dokument.createElement(regel.werte ? 'select' : 'input');
    feld.dataset.schnittEinstellung = key;
    if (regel.werte) for (const [wert, name] of regel.werte) {
      const option = dokument.createElement('option'); option.value = String(wert); option.textContent = name; feld.append(option);
    } else if (regel.schalter) feld.type = 'checkbox';
    else { feld.type = 'number'; feld.min = regel.min; feld.max = regel.max; feld.step = regel.step; }
    feld.addEventListener('change', () => {
      try {
        const gueltig = schreibeSchnittWahl(definition, key, regel.schalter ? feld.checked : feld.value, speicher, regel.kontext ? muster.map(m => m.id) : []);
        if (!gueltig) melde('Diese Wahl ist nicht verfügbar.');
        else if (!speicher.nurSitzung(definition.key)) melde('Gespeichert · offene Schnittfenster übernehmen die Wahl.');
      } catch { melde('Die Wahl konnte nicht übernommen werden.'); }
    });
    label.append(feld); bedienung.append(label); felder.push({ key, regel, feld });
  }
  if (definition.id === 'notenansicht') {
    const fensterWahl = dokument.createElement('select'); fensterWahl.setAttribute('aria-label', 'Schnittfenster für das Vergleichsmuster');
    const label = dokument.createElement('label'); label.append(dokument.createTextNode('Schnittfenster'), fensterWahl);
    bedienung.append(label);
    const fenster = new Map();
    const ghost = felder.find(f => f.key === 'ghost').feld;
    const zeigeKontext = () => {
      muster = (fenster.get(fensterWahl.value)?.muster ?? []).filter(m => typeof m.id === 'string' && typeof m.name === 'string');
      ghost.replaceChildren(...[['', 'Aus'], ...muster.map(m => [m.id, m.name])].map(([id, name]) => {
        const option = dokument.createElement('option'); option.value = id; option.textContent = name; return option;
      }));
      ghost.disabled = muster.length === 0;
      ghost.value = leseSchnittWahl(definition, speicher).ghost;
    };
    const client = schnittKontextLesen(dokument.defaultView, stand => {
      const vorher = fensterWahl.value;
      fenster.set(stand.id, stand);
      fensterWahl.replaceChildren(...[...fenster.values()].map((f, i) => {
        const option = dokument.createElement('option'); option.value = f.id; option.textContent = `${f.projekt ?? 'Schnitt'} · Fenster ${i + 1}`; return option;
      }));
      if (fenster.has(vorher)) fensterWahl.value = vorher;
      zeigeKontext();
    });
    fensterWahl.addEventListener('change', zeigeKontext);
    wurzel.addEventListener('focusin', () => client.frage());
    dokument.addEventListener('hades-einstellungen-oeffnen', () => client.frage());
    const leer = dokument.createElement('option'); leer.textContent = 'Schnittfenster öffnen'; leer.value = ''; fensterWahl.append(leer);
    ghost.disabled = true;
    if (schnittOeffnen) {
      const oeffnen = dokument.createElement('button'); oeffnen.type = 'button'; oeffnen.className = 'einst-vorgabe'; oeffnen.textContent = 'Schnitt öffnen';
      oeffnen.addEventListener('click', () => schnittOeffnen('notenansicht', '')); bedienung.append(oeffnen);
    }
  }
  // Wie bei den Pultzeilen: ein Symbol, das Wort steht nur im Rückwegzustand. Ohne SVG-fähiges Dokument
  // (Modellproben) bleibt es beim Wort allein.
  const reset = dokument.createElement('button'); reset.type = 'button'; reset.className = 'einst-vorgabe';
  const resetWort = dokument.createElement('span');
  if (typeof dokument.createElementNS === 'function') reset.append(symbol('neu', 14, dokument));
  reset.append(resetWort);
  function rueckweg() {
    try {
      const s = resetSchnappschuss(speicher);
      return s?.bereich === 'schnitt' && s.auswahl?.length === 1 && s.auswahl[0] === definition.key;
    } catch { return false; }
  }
  function resetZeigen() {
    let s = null;
    try { s = resetSchnappschuss(speicher); } catch { /* Ohne gültigen Snapshot kein Rückwegangebot. */ }
    const rueck = s?.bereich === 'schnitt' && s.auswahl?.length === 1 && s.auswahl[0] === definition.key;
    const text = rueck ? 'Zurücksetzen rückgängig' : '';
    const label = rueck ? definition.name + ': Zurücksetzen rückgängig' : definition.name + ' auf Vorgabe';
    if (resetWort.textContent !== text) resetWort.textContent = text;
    if (reset.getAttribute('aria-label') !== label) reset.setAttribute('aria-label', label);
    const lage = rueck ? 'ja' : 'nein';
    if (reset.dataset.rueckweg !== lage) reset.dataset.rueckweg = lage;
    // Der vorhandene globale Rückweg benutzt dasselbe Journal. Auch er bleibt nach einem Zeilenreset erreichbar.
    const global = dokument.getElementById('einst-wiederherstellen');
    if (global) {
      if (global.disabled !== !s) global.disabled = !s;
      const globalText = s ? `Zurücksetzen rückgängig: ${RESET_BEREICHE[s.bereich].titel}` : 'Zurücksetzen rückgängig';
      if (global.textContent !== globalText) global.textContent = globalText;
    }
  }
  sitzung.resetAnzeigen.add(resetZeigen);
  resetZeigen();
  reset.addEventListener('click', () => {
    try {
      const rueck = rueckweg();
      const r = rueck ? einstellungenWiederherstellen(zugriff(), speicher) : setzeSchnittVorgabe(definition, zugriff(), speicher);
      melde(r.ok ? (rueck ? 'Vorherige Wahl wiederhergestellt.' : 'Vorgabe gespeichert · Zurücksetzen kann rückgängig gemacht werden.') : r.grund);
    } catch { melde('Speicher ist nicht verfügbar. Die Wahl bleibt unverändert.'); }
    for (const zeige of sitzung.resetAnzeigen) zeige();
    zeichneZeile();
  });
  bedienung.append(reset);
  function zeichneZeile() {
    resetZeigen();
    const werte = leseSchnittWahl(definition, speicher);
    for (const { key, regel, feld } of felder) {
      if (dokument.activeElement === feld) continue;
      if (regel.schalter) feld.checked = werte[key] === true;
      else feld.value = String(werte[key]);
    }
  }
  return { id: z.id, bereich: z.bereich, z, wurzel, bedienung, zeichne: zeichneZeile };
}
