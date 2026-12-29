import { seqRowWindow, zeilenHoehen, zeilenLage } from './seq-spurfenster.js';
import { setzen, entfernen, notenName, velocitySetzen } from './piano-roll.js';
import { schritteZeit } from './piano-roll-quelle.js';
import { zeitBeats } from './schnitt-ebenen-modell.js';
import { klingt, zufallSatz } from './noten-wurf.js';
import { ziehe } from './ziehen.js';
import { laeufer } from './leichte-anzeige.js';
import { seqSchrittName } from './klang-name.js';
import { seqSperrHinweis } from './seq-sperrhinweis.js';
import { seqStartpunktText } from './seq-startpunkt.js';
import { STIMMFARBEN, rackReihen, geraetFront, istAkzent, akzentUmgeschaltet, acidZelle, seqAcidSetzen, seqAcidTon,
  geraetBild, geraetFarbeVon, geraetKatalogFront, notenFarbe } from './seq-geraete-rack.js';
import { symbol } from './symbole.js';
import { trommelBild } from './trommel-symbole.js';
import { erstelleRackbild, notenJeSpur, neueLage, lichtKraft, LICHT_AUS, LEISE_BIS } from './seq-rackbild.js';
import { beiFahrtWahl, naechste, rackFahrten } from './rack-fahrt.js';
import { erstelleMusterkarte } from './seq-musterkarte.js';
import { erstelleTaktwahl } from './seq-taktwahl.js';
import { erstelleKreisklammer } from './seq-kreis.js';
import { FEIN, erstelleRadweg, stelltMitRad } from './rad-regel.js';
import { istTonspur, rasterLage } from './seq-rasterlage.js';
import { pegelAnteil, pegelAusAnteil, pegelGriff, pegelText, PEGEL_MIN, PEGEL_MAX } from './seq-spurpegel.js';
import { meldeGriff } from './drehregler.js';

export { seqSchrittName };
const SEITENBREITE = 64, SCHRITT_PX = 32, SCHRITT_MAX_PX = 72;
/** Zoom des Racks: so viele Takte kann es zeigen. Ohne Wahl sind es so viele, wie bequem hineinpassen. */
export const AUSSCHNITTE = Object.freeze([1, 2, 4, 8, 16, 32]);
const AUSSCHNITT_SCHLUESSEL = 'hades-seq-ausschnitt', NUR_SCHLUESSEL = 'hades-rack-nur-spielende';
/** Die Stufe zu einer Wunschbreite in Schritten, auf der Leiter der Verdopplungen gerundet; nie mehr, als das Muster braucht. */
export function ausschnittStufe(schritte, laenge) {
  const hoechste = AUSSCHNITTE.find(t => t * 16 >= laenge) ?? AUSSCHNITTE.at(-1), takte = Math.max(1, schritte / 16);
  const weit = t => Math.abs(Math.log2(t / takte));
  return Math.min(hoechste, AUSSCHNITTE.reduce((a, t) => weit(t) < weit(a) ? t : a));
}
const KOPF_PX = 224, KOPF_SCHMAL_PX = 168, KOPF_MAX_PX = 360;
/** Lineal, Zeile unter den Spuren, Pegelbalken und sein Abstand zum rechten Rand des Kopfes: dieselben Zahlen stehen im CSS.
 * Im breiten Studio ist der Balken länger (`--seq-pegel`), damit man ein Dezibel trifft. */
const LINEAL_PX = 24, FUSS_PX = 30, PEGEL_PX = 42, PEGEL_RECHTS_PX = 44;
/** So weit vor dem Pegelbalken beginnt das Zeichen der Fahrt: es selbst, M und S mit ihren Abständen. */
const FAHRT_VOR_PEGEL_PX = 64;
/** Das Schild am Zeiger: seine Höhe samt Abstand und die Hälfte seiner größten Breite („A#4 · 127“). */
const SCHILD_PX = 19, SCHILD_HALB_PX = 34;
const zeitGleich = (a, b) => a.tick === b.tick && a.subTick === b.subTick;
/** Klänge ohne Tonhöhe (Einzelschläge): Ihre Rackzeile nennt keinen Ton. */
export const OHNE_TON = new Set(['kick', 'snare', 'hihat']);

/**
 * Owner-Reihenfolge bleibt auch bei deaktivierten Stimmen die Live-Adresse. An einer Tonspur (`tonspur`) gilt jede einzelne
 * Note auf dem Schritt als Rasternote, gleich welcher Höhe.
 */
export function seqSchrittStimmen(q) {
  return (q?.spuren ?? []).map((spur, index) => {
    const instrument = spur.content?.instrument ?? {};
    const pitch = Number.isInteger(instrument.rootNote) && instrument.rootNote >= 0 && instrument.rootNote <= 127 ? instrument.rootNote : 36;
    return {id:spur.id, index, name:seqSchrittName(spur), pitch,
      noteMode:instrument.noteMode === 'oneShot' ? 'oneShot' : 'gate', tonspur:istTonspur(spur), spur};
  }).filter(s => s.spur.enabled !== false);
}

function istRasterNote(rolle, stimme, note, schritt) {
  const dauer = Math.min(1, rolle.schritte - schritt);
  if (note.trackId !== stimme.id || note.schritt !== schritt || (!stimme.tonspur && note.pitch !== stimme.pitch) || note.dauer !== dauer) return false;
  // Ein winziger Original-Subtick darf durch die Bildschirmzahl nicht
  // versehentlich zu einem geraden Rasterton werden.
  const o = note.original;
  if (o && note.schritt === zeitBeats(o.start, rolle.ppq) * 4 && !zeitGleich(o.start, schritteZeit(schritt, rolle.ppq))) return false;
  if (o && note.dauer === zeitBeats(o.duration, rolle.ppq) * 4 && !zeitGleich(o.duration, schritteZeit(dauer, rolle.ppq))) return false;
  return true;
}

const belegungen = new WeakMap();
/** Ein Durchlauf je unveränderlichem Rollenstand und Seite, nie je Zelle.
 * Lange Noten werden nur innerhalb der angefragten Seite aufgefächert. */
export function seqSchrittIndex(rolle, start = 0, end = Math.min(Math.ceil(rolle.schritte),start+SEITENBREITE)) {
  const alt = belegungen.get(rolle);
  if (alt?.start === start && alt.end === end) return alt;
  const tracks = new Map();
  for (const note of rolle.noten) {
    const first = Math.max(start, Math.floor(note.schritt));
    const last = Math.min(end, Math.ceil(note.schritt + note.dauer));
    if (last <= first) continue;
    let cells = tracks.get(note.trackId);
    if (!cells) { cells = new Map(); tracks.set(note.trackId,cells); }
    for (let step = first; step < last; step++) {
      let notes = cells.get(step);
      if (!notes) { notes = []; cells.set(step,notes); }
      notes.push(note);
    }
  }
  const index = {start,end,tracks}; belegungen.set(rolle,index); return index;
}

/** Lange, freie und polyphone Noten bleiben sichtbar und gezielt editierbar. */
export function seqSchrittZelle(rolle, stimme, schritt) {
  const start = Math.floor(schritt/SEITENBREITE)*SEITENBREITE;
  const index = seqSchrittIndex(rolle,start,Math.min(Math.ceil(rolle.schritte),start+SEITENBREITE));
  const noten = index.tracks.get(stimme.id)?.get(schritt) ?? [];
  const passend = noten.filter(n => istRasterNote(rolle, stimme, n, schritt));
  const raster = passend.length === 1 && noten.length === 1 ? passend[0] : null;
  return {noten, raster, belegt:noten.length > 0, frei:noten.length > 0 && !raster};
}

/** Schaltet ausschließlich einen eindeutigen Rasterton; alle anderen IDs bleiben. */
export function seqSchrittSetzen(rolle, stimme, schritt, an = null) {
  if (!stimme || !Number.isInteger(schritt) || schritt < 0 || schritt >= rolle.schritte) return rolle;
  const zelle = seqSchrittZelle(rolle, stimme, schritt);
  if (zelle.frei) return rolle;
  an ??= !zelle.raster;
  if (!an) return zelle.raster ? entfernen(rolle, [zelle.raster.id]) : rolle;
  if (zelle.raster) return rolle;
  const neu = setzen({...rolle, trackId:stimme.id}, schritt, stimme.lage ?? stimme.pitch, 1, 100);
  const n = neu.noten.at(-1);
  // Die gemeinsame Serialisierung erhält auch beim neuen Schritt den
  // Instrumentmodus. Originalquelle/CAS-Metadaten der Rolle bleiben gleich.
  n.original = {id:n.id, trackId:n.trackId, start:schritteZeit(n.schritt, rolle.ppq),
    duration:schritteZeit(n.dauer, rolle.ppq), pitch:n.pitch, velocity:n.velocity,
    releaseVelocity:0, mode:stimme.noteMode, ratchet:1, originalStart:null};
  return {...neu, trackId:rolle.trackId};
}

export function seqSchrittFuellen(rolle, stimme, abstand) {
  if (![1, 2, 4].includes(abstand)) return rolle;
  let neu = rolle;
  for (let s = 0; s < rolle.schritte; s += abstand) neu = seqSchrittSetzen(neu, stimme, s, true);
  return neu;
}

/** Nimmt alle Töne der Stimme aus dem Muster, auch die neben dem Raster: Weg ist, was die Zeile zeigt. */
export function seqSchrittLeeren(rolle, stimme) {
  const ids = stimme ? rolle.noten.filter(n => n.trackId === stimme.id).map(n => n.id) : [];
  return ids.length ? entfernen(rolle, ids) : rolle;
}
/** Was der Papierkorb getan hat, in einem Satz. */
export function seqLeerenText(name, anzahl) {
  return anzahl ? `${name}: ${anzahl === 1 ? 'ein Ton' : `${anzahl} Töne`} entfernt` : `${name} hat in diesem Muster keine Töne`;
}

/** Kick, Snare und HiHat für den Grundbeat: die eines Trommelgeräts, sonst nur eindeutig benannte Stimmen. */
export function seqGrundbeatStimmen(q, geraete = []) {
  const stimmen = seqSchrittStimmen(q);
  for (const g of geraete) {
    const von = (...rollen) => rollen.map(r => g.rollen?.find(x => x.rolle === r)?.spur).map(id => id && stimmen.find(s => s.id === id)).find(Boolean);
    const beat = {kick: von('kick'), snare: von('snare', 'clap'), hat: von('hatClosed', 'hatOpen')};
    if (beat.kick && beat.snare && beat.hat) return beat;
  }
  const muster = {
    kick: /\b(?:kick|bassdrum|bass drum)\b/i,
    snare: /\b(?:snare|clap)\b/i,
    hat: /\b(?:hi[ -]?hat|hat|hh)\b/i,
  };
  const treffer = Object.fromEntries(Object.entries(muster).map(([art, re]) => [art,
    stimmen.filter(s => re.test(`${s.name} ${s.spur.content?.instrument?.name ?? ''}`))]));
  if (Object.values(treffer).some(t => t.length !== 1)) return null;
  const beat = Object.fromEntries(Object.entries(treffer).map(([art, t]) => [art, t[0]]));
  return new Set(Object.values(beat).map(s => s.id)).size === 3 ? beat : null;
}

export function seqGrundbeat(rolle, stimmen) {
  if (!stimmen) return rolle;
  let neu = rolle;
  for (let s = 0; s < rolle.schritte; s++) {
    if (s % 4 === 0) neu = seqSchrittSetzen(neu, stimmen.kick, s, true);
    if (s % 16 === 4 || s % 16 === 12) neu = seqSchrittSetzen(neu, stimmen.snare, s, true);
    if (s % 2 === 0) neu = seqSchrittSetzen(neu, stimmen.hat, s, true);
  }
  return neu;
}

/**
 * Eine Reihe auf eine andere legen: Die Noten der Zielspur weichen, die der Quelle kommen mit Lage, Dauer und Anschlag;
 * ihr Abstand zum Grundton bleibt.
 */
export function seqReiheKopieren(rolle, quelle, ziel) {
  if (!quelle || !ziel || quelle.id === ziel.id) return rolle;
  const alte = rolle.noten.filter(n => n.trackId === ziel.id).map(n => n.id);
  const kommen = rolle.noten.filter(n => n.trackId === quelle.id);
  if (!alte.length && !kommen.length) return rolle;
  let neu = alte.length ? entfernen(rolle, alte) : rolle;
  for (const n of kommen) {
    const pitch = Math.max(0, Math.min(127, ziel.pitch + n.pitch - quelle.pitch));
    const naechste = setzen({...neu, trackId: ziel.id}, n.schritt, pitch, 1, n.velocity);
    if (naechste.noten.length === neu.noten.length) continue;
    const roh = naechste.noten.at(-1), o = n.original ?? {};
    const note = {...roh, dauer: n.dauer, original: {ratchet: 1, releaseVelocity: 0, originalStart: null, ...o, id: roh.id, trackId: ziel.id,
      start: o.start ?? schritteZeit(n.schritt, rolle.ppq), duration: o.duration ?? schritteZeit(n.dauer, rolle.ppq), pitch, velocity: roh.velocity,
      mode: ziel.noteMode}};
    neu = {...naechste, noten: [...naechste.noten.slice(0, -1), note]};
  }
  return {...neu, trackId: rolle.trackId};
}

/** Löscht, was in dieser Zelle klingt (Rechtsziehen, Entf): die hier beginnenden Noten, sonst die eine, die hier hält. */
export function seqZelleLoeschen(rolle, stimme, schritt) {
  const {noten} = seqSchrittZelle(rolle, stimme, schritt);
  if (!noten.length) return rolle;
  const hier = noten.filter(n => n.schritt >= schritt);
  return entfernen(rolle, (hier.length ? hier : noten).map(n => n.id));
}

/** Welches Trommelbild (`trommel-symbole.js`) eine Zeile trägt: Man erkennt die Spur, bevor man sie liest. */
const TROMMEL_ART = [[/\b(?:rumble|grollen|sub)\b/i, 'grollen'], [/kick|bassdrum|\bbd\b/i, 'kick'], [/clap|klatsch/i, 'clap'],
  [/snare|\bsd\b/i, 'snare'], [/tom\b/i, 'tom'], [/conga|bongo|darbuka/i, 'hand'],
  [/crash|ride|becken|cymbal/i, 'becken'], [/shaker/i, 'shaker'], [/schellen/i, 'schellen'], [/gong/i, 'gong'], [/cowbell|glocke/i, 'glocke'],
  [/metall/i, 'amboss'], [/holz/i, 'holz'], [/rim|stick|clav|perc/i, 'rim']];
const TON_ART = [[/ton-?riser/i, 'fxtonriser'], [/riser/i, 'fxriser'], [/downlift/i, 'fxdown'], [/sweep/i, 'fxsweep'], [/impact/i, 'fximpact'],
  [/drop/i, 'fxdrop'], [/übergang|styx/i, 'geraetfx'], [/bass|acid|charon/i, 'geraetbass'], [/crash/i, 'beckencrash'], [/\bride\b/i, 'beckenride'],
  [/hat.*(?:offen|open)|(?:offen|open).*hat|\boh\b/i, 'hatoffen'], [/hat|\bhh\b|\bch\b/i, 'hatzu']];
/** Welches Bild eine Spur trägt: `{trommel}` aus der Tafel hier oder `{symbol}` aus `symbole.js`. */
export function seqSpurBild(name, instrument, melodisch) {
  const text = `${name} ${melodisch ? '' : instrument ?? ''}`;
  for (const [re, symbolName] of TON_ART) if (re.test(text)) return {symbol: symbolName};
  if (!melodisch) for (const [re, trommel] of TROMMEL_ART) if (re.test(text)) return {trommel};
  return {symbol: melodisch ? 'geraetsynth' : 'pads'};
}
/** Dasselbe Zeichen für Mixer, Effektkette, Fahrten und Ablauf: Eine Spur ohne Gerät sieht überall aus wie in ihrer Zeile. */
export function spurBild(spur) {
  const klang = spur?.content?.instrument?.name;
  return seqSpurBild(seqSchrittName(spur), klang, !!spur?.sampleName || !OHNE_TON.has(klang));
}
/** Fertig gezeichnet. */
export function spurSymbol(spur, groesse = 16) {
  const {symbol: name, trommel} = spurBild(spur);
  return name ? symbol(name, groesse) : trommelBild(trommel, groesse);
}

const KUERZER = 'Muster einen Takt kürzer', LAENGER = 'Muster einen Takt länger';
let rackNummer = 0;
/**
 * Das Spurenraster auf denselben kanonischen Noten wie die freie Piano-Roll.
 *
 * Zeilenköpfe sind Elemente, die Schritte aller Spuren sind ein Bild auf einer Leinwand (`seq-rackbild.js`): ein Rasterfeld mit einer aktiven
 * Zelle (`role="grid"`, `aria-activedescendant`) statt tausender Knöpfe. `mitlaufen` fragt den Schalter „Mitlaufen“ des Studios; ohne ihn gilt
 * die Vorgabe: an.
 */
export function ruesteSeqSchrittraster(host, {
  aendern, verlauf, vorhoeren = () => {}, waehleStimme = () => {}, oeffnePianoRoll = () => {}, schreibstatus, auftragsphase, kreis = null,
  mitlaufen = () => true, startpunktSetzen = () => {}, geraete = () => null, klangHinweise = () => [], pegel = null,
  melde = null, neueSpur = null, vorlage = () => null, laengeSetzen = null, fahrten = null,
}) {
  const el = (tag, klasse, text = '') => Object.assign(document.createElement(tag), {className:klasse, textContent:text});
  /** Ein Symbol aus `symbole.js`; ohne SVG-Dokument (Modellproben in Node) ein leerer Platzhalter. */
  const bild = (name, groesse = 16) => {
    if (typeof document.createElementNS !== 'function') return el('span', 'sym');
    return symbol(name, groesse);
  };
  const spurBild = ({trommel, symbol: name}) => {
    if (name || typeof document.createElementNS !== 'function') return bild(name ?? 'pads');
    const svg = trommelBild(trommel, 16);
    svg.classList.add('seq-trommelbild');
    return svg;
  };
  /** Ein Knopf, der nur ein Symbol zeigt: Bedeutung für Vorleser (`aria-label`) und Maus (`title`). */
  const symbolKnopf = (klasse, name, label) => {
    const k = el('button', klasse); k.type = 'button'; k.append(typeof name === 'string' ? bild(name) : name);
    k.setAttribute('aria-label', label); k.title = label; return k;
  };
  const wurzel = el('div', 'seq-schrittraster'), band = el('div', 'seq-step-band');
  const knopf = (text, tat, label = text, ziel = band) => {
    const k = el('button', 'knopf knopf-still knopf-schmal', text); k.type = 'button';
    k.setAttribute('aria-label', label); k.addEventListener('click', tat); ziel.append(k); return k;
  };
  // Zurück und Vor stehen als ein Paar in der Werkleiste des Studios; das Rack hat keine eigenen Pfeile. Das Band
  // spricht keine Wörter: Füllen ist das Symbol `fuellen` vor drei gleich breiten Teilern, Leeren das Symbol `weg`,
  // Grundbeat das Symbol `vorlage`; der Name steht in `aria-label` und `title`.
  const fuellGruppe = el('div', 'seq-step-fuellen');
  fuellGruppe.setAttribute('role', 'group'); fuellGruppe.setAttribute('aria-label', 'Füllen'); fuellGruppe.title = 'Füllen';
  const fuellBild = el('span', 'seq-step-werkzeugbild'); fuellBild.setAttribute('aria-hidden', 'true'); fuellBild.append(bild('fuellen'));
  fuellGruppe.append(fuellBild); band.append(fuellGruppe);
  const fuellen = [4, 2, 1].map((abstand, i) => knopf(['1/4', '1/8', '1/16'][i], () => {
    // An einer Tonspur klingt jeder gefüllte Schritt wie ein einzeln gesetzter, nicht auf ihrem Grundton.
    const s = gewaehlt();
    if (rolle) void schreibe(seqSchrittFuellen(rolle, s?.tonspur ? {...s, lage: neuerTon(s)} : s, abstand));
  }, `Füllen: gewählte Stimme mit ${['Vierteln', 'Achteln', 'Sechzehnteln'][i]} ergänzen`, fuellGruppe));
  const LEEREN = 'Leeren: alle Töne der gewählten Spur in diesem Muster entfernen';
  const leeren = symbolKnopf('knopf knopf-still seq-step-symbol', 'weg', LEEREN);
  leeren.addEventListener('click', () => {
    const s = gewaehlt(); if (!rolle || !s) return;
    const neu = seqSchrittLeeren(rolle, s), text = seqLeerenText(s.name, rolle.noten.length - neu.noten.length);
    if (neu === rolle) { melde?.(text); return; }
    void Promise.resolve(schreibe(neu)).then(() => { if (!fehler) melde?.(text); });
  });
  const grundbeat = symbolKnopf('knopf knopf-still seq-step-symbol', 'vorlage', 'Grundbeat: vorhandene Kick, Snare und HiHat ergänzen');
  const beatStimmen = () => seqGrundbeatStimmen(quelle, geraetStand?.liste);
  const grundbeatSetzen = () => { if (rolle) void schreibe(seqGrundbeat(rolle, beatStimmen())); };
  grundbeat.addEventListener('click', grundbeatSetzen);
  /** Der Sperrhinweis nimmt beim Freigeben das `title` weg; ein Symbolknopf braucht seinen Namen danach wieder. */
  let leerenTitel = LEEREN;
  const leerenTitelZeigen = () => {
    const soll = leeren.dataset.seqSperrhinweis ? null : LEEREN;
    if (soll === leerenTitel) return;
    leerenTitel = soll; if (soll) leeren.setAttribute('title', soll);
  };
  const seitenBand = el('div', 'seq-step-seiten');
  const davor = knopf('‹', () => seite(-1), 'Vorherige Takte');
  const seitenName = el('span', 'seq-step-seitenname');
  const danach = knopf('›', () => seite(1), 'Nächste Takte');
  // Links neben der Musterkarte steht, was zu sehen ist und wie lang das Muster ist; Pfeile und Lupe nur, wo sie etwas tun.
  const karte = erstelleMusterkarte({springe: start => seiteZu(start), zoome: (...wahl) => zoome(...wahl)});
  const zoomBand = el('div', 'seq-karte-zoom');
  const weiter = symbolKnopf('knopf', 'minus', 'Mehr Takte im Bild (Strg + Rad)'), naeher = symbolKnopf('knopf', 'plus', 'Weniger Takte im Bild (Strg + Rad)');
  weiter.addEventListener('click', () => zoome(seitenBreite * 2)); naeher.addEventListener('click', () => zoome(seitenBreite / 2));
  const lupe = bild('lupe', 13); lupe.setAttribute?.('aria-hidden', 'true');
  zoomBand.append(lupe, weiter, naeher);
  // Die Länge des Musters: immer an derselben Stelle, auch bei einem Takt.
  const kuerzer = symbolKnopf('knopf', 'minus', KUERZER), laenger = symbolKnopf('knopf', 'plus', LAENGER);
  const takteSetzen = delta => { if (rolle && !geste && !pending) laengeSetzen?.(Math.ceil(rolle.schritte / 16) + delta); };
  kuerzer.addEventListener('click', () => takteSetzen(-1)); laenger.addEventListener('click', () => takteSetzen(1));
  // Die Zahl zwischen Minus und Plus sagt, was sie ändern: das Muster. Der Blick bleibt bei der Lupe.
  const laengeBand = el('div', 'seq-step-laenge'), laengeName = el('span', 'seq-step-laengenname');
  laengeBand.append(...(laengeSetzen ? [kuerzer, laengeName, laenger] : [laengeName]));
  seitenBand.append(davor, seitenName, danach, laengeBand); karte.kopf.append(zoomBand, seitenBand);

  const viewport = el('div', 'seq-step-viewport'); viewport.tabIndex = -1;
  const tabelle = el('div', 'seq-step-tabelle'), lineal = el('div', 'seq-step-lineal');
  const koerper = el('div', 'seq-step-koerper'), lauf = el('div', 'seq-step-lauf'), laufKopf = laeufer(lauf), perlen = el('canvas', 'seq-step-perlen');
  lauf.hidden = true; lauf.setAttribute('aria-hidden', 'true'); lauf.append(perlen);
  // Die Bühne: zwei Leinwände über dem gebauten Zeilenband. Sie rollen mit dem Inhalt, darum hinkt kein Bild dem Rad nach.
  const buehne = el('div', 'seq-step-buehne'), leinwand = el('canvas', 'seq-step-bild'), glutwand = el('canvas', 'seq-step-glut');
  buehne.setAttribute('aria-hidden', 'true'); buehne.append(leinwand, glutwand);
  const maler = erstelleRackbild({bild: leinwand, glut: glutwand, perlen, stil: () => globalThis.getComputedStyle?.(wurzel)});
  // Das Rasterfeld nimmt alle Gesten; die eine Zelle darin ist zugleich Fokusring und Vorlesetext.
  const feld = el('div', 'seq-step-feld'), zellReihe = el('div', 'seq-step-zellreihe'), zelle = el('div', 'seq-step-zelle');
  const schatten = el('div', 'seq-step-schatten'), schild = el('span', 'seq-step-schild'); schatten.hidden = schild.hidden = true; schatten.setAttribute('aria-hidden', 'true'); schatten.append(schild);
  feld.tabIndex = 0; feld.setAttribute('role', 'grid');
  feld.setAttribute('aria-label', 'Beat-Raster: Spuren als Zeilen, Sechzehntel als Spalten. Pfeile wandern, Enter setzt, X Akzent, L leise, Entf löscht');
  zellReihe.setAttribute('role', 'row'); zelle.setAttribute('role', 'gridcell'); zelle.id = `seq-step-zelle-${++rackNummer}`;
  feld.setAttribute('aria-activedescendant', zelle.id); zellReihe.append(zelle); feld.append(zellReihe, schatten);
  tabelle.append(lineal, buehne, koerper, feld, lauf); viewport.append(tabelle);
  /** Der Wert an der Hand: groß neben dem Zeiger, solange eine Geste läuft. */
  const hand = el('div', 'seq-step-hand'); hand.hidden = true; hand.setAttribute('aria-hidden', 'true');
  // Die Zelle links neben den Zahlen des Lineals: Füllen und Leeren stehen über den Spuren, auf die sie wirken, dahinter
  // „Anfang“ und, vom Studio, das Menü des Musters. Der Startpunkt ist ein Fünfeck oben im Lineal und eine gestrichelte
  // Linie über die Zeilen.
  const ecke = el('div', 'seq-step-ecke');
  const anfang = el('button', 'seq-start-anfang', 'Anfang'); anfang.type = 'button'; anfang.hidden = true;
  anfang.setAttribute('aria-keyshortcuts', 'Home');
  // „Nur, was spielt“: ein Zeichen und die Zahl der Spuren mit Noten in diesem Muster.
  const nurKnopf = el('button', 'seq-step-nur'), nurZahl = el('span', 'seq-step-nurzahl'); nurKnopf.type = 'button';
  nurKnopf.append(bild('filter'), nurZahl); nurKnopf.addEventListener('click', () => nurSchalten());
  ecke.append(band, nurKnopf, anfang);
  const startKopf = el('span', 'seq-step-startmarke'), startLinie = el('div', 'seq-step-startlinie');
  for (const e of [startKopf, startLinie]) { e.hidden = true; e.setAttribute('aria-hidden', 'true'); }
  // Das Lineal wird einmal gebaut und nie geleert: Seine Tasten behalten so Fokus und Zustand, wenn die Zeilen neu entstehen.
  const zeiten = el('div', 'seq-step-zeiten');
  lineal.append(ecke, startKopf, zeiten);
  tabelle.append(startLinie);
  // Die Taktwahl: Ziehen auf den Taktzahlen wählt Zeit über alle Spuren, ihre Griffe hängen im Lineal daneben.
  const takte = erstelleTaktwahl({knopfBauen: symbolKnopf, trommel: spurBild({trommel: 'kick'}), zeiten,
    lage: () => ({rolle, start: seitenStart, spalten: sichtSpalten, breite: schrittPx, kopf: kopfPx, startpunkt: startSchritt}),
    spuren: () => ({stimmen, gewaehlt: gewaehlt(), geraete: geraetStand?.liste ?? []}),
    bedienbar: () => bedienbar(), schreibe: neu => schreibe(neu), melde, hand: (e, text) => handZeigen(e, text), handWeg: () => handWeg(),
    fokus: () => viewport.focus({preventScroll: true}), springe: schritt => seiteZu(seiteVon(schritt)), kreis,
    aufbau: bereich => wurzel.dispatchEvent(new CustomEvent('seq-aufbau', {bubbles: true, detail: bereich}))});
  band.append(leeren, takte.knopf, grundbeat); lineal.append(takte.marke, takte.griffe); tabelle.append(takte.band);
  const klammer = kreis && erstelleKreisklammer({lineal, flaeche: tabelle, setzen: kreis.setze, aus: kreis.aus, hand: (...x) => handZeigen(...x), handWeg: () => handWeg(),
    lage: () => (rolle ? {x: s => kopfPx + (s - seitenStart) * schrittPx, links: kopfPx, rechts: kopfPx + sichtSpalten * schrittPx, rast: schrittPx * 4 >= 14 ? 4 : 16,
      ende: Math.ceil(rolle.schritte), schritt: x => { const k = zeiten.getBoundingClientRect(); return seitenStart + (x - k.left) * sichtSpalten / k.width; }} : null)});
  // Unter der letzten Spur: in der Kopfspalte die nächste Spur, daneben der Anfang eines leeren Musters. Es sind Griffe,
  // kein Satz.
  const fuss = el('div', 'seq-step-fuss'), fussKopf = el('div', 'seq-step-fusskopf'), leer = el('div', 'seq-step-leer');
  const fussTaste = (ziel, klasse, zeichen, wort, satz, tat) => {
    const k = el('button', klasse); k.type = 'button'; k.append(bild(zeichen)); if (wort) k.append(el('span', '', wort));
    k.setAttribute('aria-label', satz); k.title = satz; k.addEventListener('click', tat); ziel.append(k); return k;
  };
  // Die Familien stehen einzeln da, bis das Projekt sein erstes Gerät hat; danach reicht „+ Spur“ und merkt sich die letzte.
  const arten = el('span', 'seq-step-arten');
  if (neueSpur) {
    fussTaste(fussKopf, 'seq-step-dazu', 'plus', 'Spur', 'Neue Spur: Klang wählen', () => neueSpur.tat(null));
    arten.setAttribute('role', 'group'); arten.setAttribute('aria-label', 'Neue Spur aus einer Familie');
    for (const a of neueSpur.arten) {
      const k = fussTaste(arten, 'seq-step-art', a.zeichen, '', `Neue Spur: ${a.name}`, () => neueSpur.tat(a.id));
      if (a.farbe) k.style.setProperty('--seq-step-farbe', `var(--${notenFarbe(a.farbe)})`);
    }
    fussKopf.append(arten);
  }
  let vorlageJetzt = null;
  const vorlageTaste = fussTaste(leer, 'seq-step-vorlage', 'kopie', 'Muster', 'Muster hierher kopieren', () => vorlageJetzt?.tat());
  const beatTaste = fussTaste(leer, 'seq-step-anfangsbeat', 'vorlage', 'Grundbeat', 'Grundbeat: Kick, Snare und HiHat setzen', grundbeatSetzen);
  for (const e of [arten, vorlageTaste, beatTaste, leer]) e.hidden = true;
  // Was ein Griff brächte, steht als Umriss im Raster: im ersten leeren Muster von selbst der Grundbeat, sonst beim Zeigen.
  let gezeigterGriff = null, geistMerk = null;
  for (const [k, art] of [[vorlageTaste, 'vorlage'], [beatTaste, 'beat']]) {
    const zeigt = an => () => { gezeigterGriff = an ? art : null; if (!leer.hidden) male(); };
    for (const t of ['pointerenter', 'focus']) k.addEventListener(t, zeigt(true));
    for (const t of ['pointerleave', 'blur']) k.addEventListener(t, zeigt(false));
  }
  function geistRolle() {
    if (leer.hidden) return null;
    const art = gezeigterGriff ?? (vorlageJetzt || beatTaste.hidden ? null : 'beat'); if (!art) return null;
    if (geistMerk?.fuer !== rolle || geistMerk.art !== art) {
      geistMerk = {fuer: rolle, art, rolle: art === 'beat' ? seqGrundbeat(rolle, beatStimmen()) : vorlageJetzt?.rolle?.() ?? null};
    }
    return geistMerk.rolle;
  }
  leer.setAttribute('role', 'group'); leer.setAttribute('aria-label', 'Leeres Muster füllen');
  fuss.hidden = true; fuss.append(fussKopf, leer); tabelle.append(fuss);
  // Der Stand steht unter dem Raster und nur da, wenn etwas nicht geht. Was von selbst vorbeigeht (Speichern, der Wert an
  // der Hand), hören Vorleser; zu sehen ist es am Projektnamen und an der Hand.
  const stand = el('p', 'seq-step-stand', 'Sequenzerprojekt laden …'); stand.setAttribute('role', 'status');
  wurzel.append(karte.element, viewport, stand, hand); host.replaceChildren(wurzel);

  let quelle = null, rolle = null, stimmen = [], gewaehltId = null, vorschau = null;
  let gesperrt = true, pending = false, geste = false, fehler = null, druck = null, wartet = null;
  let seitenStart = 0, kopfSchritt = null, signatur = null, adresse = '';
  let schrittPx = SCHRITT_PX, kopfPx = KOPF_PX, massMarke = '', sichtSpalten = 16, seitenBreite = SEITENBREITE;
  // Der gewählte Ausschnitt in Takten, `null` heißt von selbst; `selbstBreite` ist die Seite, die von selbst gälte.
  let ausschnitt = null, selbstBreite = SEITENBREITE, linealTeil = 4;
  try { const a = Number(globalThis.localStorage?.getItem(AUSSCHNITT_SCHLUESSEL)); if (AUSSCHNITTE.includes(a)) ausschnitt = a; } catch { /* von selbst */ }
  let tastenton = null;
  /** Die aktive Zelle des Rasterfelds: Spur und Schritt. */
  let aktiv = {spur: null, schritt: 0};
  /**
   * Die Reihen des Racks: Spuren und, vor der ersten Spur eines Geräts, sein Gruppenkopf. Das Zeilenfenster zählt
   * Reihen, nicht Spuren; eine zugeklappte Gruppe ist eine Reihe. `geraetStand` ist die letzte Antwort von
   * `geraete()`, `letzterTon` der zuletzt gesetzte Ton je Tonspur.
   */
  let reihen = [], geraetStand = null;
  const letzterTon = new Map(), zeilen = new Map();
  /**
   * „Nur, was spielt“: Das Rack zeigt die Spuren mit Noten in diesem Muster. Eine eben eingesetzte Spur (`neue`) bleibt auch
   * im nächsten Muster zu sehen, bis der Schalter fällt oder ein anderes Stück kommt.
   */
  let nurSpielende = false, bekannt = null, stueck = '';
  const gehalten = new Set(), neue = new Set();
  try { nurSpielende = globalThis.localStorage?.getItem(NUR_SCHLUESSEL) === '1'; } catch { /* alle Spuren */ }
  function halte(q, frisch) {
    const hier = `${q.projekt}:${q.adresse}`;
    if (hier !== stueck) { stueck = hier; bekannt = null; neue.clear(); }
    if (bekannt) for (const s of q.spuren) if (!bekannt.has(s.id)) neue.add(s.id);
    bekannt = new Set(q.spuren.map(s => s.id));
    if (!nurSpielende) return;
    if (frisch) gehalten.clear();
    // Ein leeres Muster zeigt alle Spuren, und sie bleiben: Sonst verschwänden mit der ersten Note alle anderen Zeilen.
    const leeresMuster = frisch && !q.spuren.some(s => notenJeSpur(q.rolle.noten, s.id).length);
    for (const s of q.spuren) if (leeresMuster || s.id === q.trackId || notenJeSpur(q.rolle.noten, s.id).length) gehalten.add(s.id);
  }
  function reihenBauen(gs) {
    const alle = rackReihen(stimmen, gs?.liste ?? [], g => !!gs?.istZu?.(g)), da = s => gehalten.has(s.id) || neue.has(s.id);
    const zahl = stimmen.filter(s => notenJeSpur(rolle.noten, s.id).length).length;
    const satz = nurSpielende ? `Alle ${stimmen.length} Spuren zeigen` : `Nur zeigen, was in diesem Muster spielt (${zahl} von ${stimmen.length} Spuren)`;
    nurZahl.textContent = String(zahl); nurKnopf.title = satz;
    nurKnopf.setAttribute('aria-label', satz); nurKnopf.setAttribute('aria-pressed', String(nurSpielende));
    return nurSpielende ? alle.filter(r => r.art === 'gruppe' ? r.spuren.some(da) : da(r.stimme)) : alle;
  }
  function nurSchalten() {
    if (!quelle || geste || pending || tastenton) return;
    nurSpielende = !nurSpielende; neue.clear(); halte(quelle, true);
    try { globalThis.localStorage?.setItem(NUR_SCHLUESSEL, nurSpielende ? '1' : '0'); } catch {  }
    reihen = reihenBauen(geraetStand); if (signatur) signatur = [...signatur.slice(0, 4), strukturVon(quelle, geraetStand)];
    hoehenRechnen(); viewport.scrollTop = 0; if (mass) mass.oben = 0;
    aufbauen();
    // Die gewählte Spur bleibt im Bild, gleich wie viele Zeilen dazukommen oder gehen.
    gewaehlteZeigen();
  }
  const weggeklickt = new Map();
  let rowWindow = null, scrollFrame = null, lage = zeilenLage([]);
  /** Die gewählte Zeile ist noch ins Bild zu holen: Wie hoch das Rollfenster ist, steht erst nach dem ersten Aufbau fest. */
  let herholen = false;
  // Abgelegte Maße: Ein Beobachter legt Breite und Höhe ab und das Rollereignis die Lage; gefragt wird nur vor seiner
  // ersten Meldung. Ohne Beobachter (die Modellproben) bleibt es beim direkten Lesen.
  const beobachtet = typeof ResizeObserver === 'function';
  let mass = null;
  /**
   * Die Höhe, die sich die Zeilen teilen. `clientHeight` taugt dafür nicht: Es rundet auf (277,6 wird 278) und schrumpft um einen
   * Rollbalken, den die Zeilen selbst herbeirufen.
   */
  const zeilenPlatz = hoehe => {
    const rand = 2 * (viewport.clientTop || 0), innen = Math.floor((viewport.getBoundingClientRect?.().height ?? 0) - rand);
    if (!(innen > 0)) return hoehe;
    return viewport.scrollWidth > viewport.offsetWidth - 2 * (viewport.clientLeft || 0) ? innen - (viewport.offsetHeight - rand - hoehe) : innen;
  };
  const messe = () => {
    const hoehe = viewport.clientHeight || 0;
    mass = {breite:viewport.clientWidth || wurzel.clientWidth || host.clientWidth || 0,
      hoehe, platz:zeilenPlatz(hoehe), oben:viewport.scrollTop || 0};
    rollbalkenMelden();
    return mass;
  };
  /**
   * Das Studio erfährt, wie breit der senkrechte Rollbalken des Racks ist (`--seq-rack-rollbalken`): Die Rolle
   * darunter endet dann dort, wo die Schritte enden. Nur bei Änderung, nur im Studio.
   */
  let balkenMarke = null;
  function rollbalkenMelden() {
    const studio = wurzel.closest?.('.seq-arbeitsplatz');
    if (!studio || !(viewport.offsetWidth > 0)) return;
    const balken = `${Math.max(0, viewport.offsetWidth - viewport.clientWidth - 2 * (viewport.clientLeft || 0))}px`;
    if (balken !== balkenMarke) { balkenMarke = balken; studio.style.setProperty('--seq-rack-rollbalken', balken); }
  }
  const farbeVon = (s, g) => g ? geraetFarbe(g) : STIMMFARBEN[s.index % 8];
  const masse = () => (!beobachtet || !mass) ? messe() : mass;
  /**
   * Wie hoch jede Reihe steht: Was im Stück spielt oder eben dazukam, teilt sich den Platz des Rollfensters. Gerechnet wird bei
   * einem anderen Muster, anderen Reihen und einem anderen Fenster, nie unter einem Griff: Der erste Ton einer Spur verschiebt
   * keine Zeile. Sagt, ob sich etwas geändert hat.
   */
  function hoehenRechnen() {
    const spielt = id => quelle.imStueck.has(id) || neue.has(id), hoehen = zeilenHoehen(reihen.map(r => reiheIds(r).some(spielt)), masse().platz, LINEAL_PX + FUSS_PX);
    if (hoehen.length === lage.anzahl && hoehen.every((h, i) => h === lage.hoch(i))) return false;
    lage = zeilenLage(hoehen); return true;
  }
  /** Im leeren Muster klebt der Anfang unten am Rollfenster: Was darunter liegt, sieht man nicht. */
  const verdeckt = () => leer.hidden ? 0 : FUSS_PX;
  if (beobachtet) new ResizeObserver(() => {
    const vorher = mass?.platz; messe(); passeBreiteAn();
    if (mass.platz !== vorher && mass.hoehe > 0 && rolle && !geste && !pending && !tastenton && hoehenRechnen()) aufbauen();
    if (herholen && mass.hoehe > 0 && !geste && !pending) gewaehlteZeigen();
  }).observe(viewport);
  viewport.addEventListener('scroll', () => {
    if (mass) mass.oben = viewport.scrollTop;
    if (scrollFrame !== null) return;
    scrollFrame = requestAnimationFrame(() => {
      scrollFrame = null;
      if (!rolle || geste || pending || tastenton) return;
      const m = masse();
      // Gebaut wird erst, wenn das Sichtbare das gebaute Band verlässt.
      if (seqRowWindow(lage, m.oben, m.hoehe || 400, rowWindow) !== rowWindow) zeilenFolgen();
    });
  }, {passive:true});
  const gewaehlt = () => stimmen.find(s => s.id === gewaehltId);
  const status = (text, beilaeufig = false) => { stand.textContent = text; stand.dataset.beilaeufig = String(beilaeufig); };
  const speichert = () => schreibstatus ? schreibstatus() : pending;
  const feedback = () => speichert() ? 'saving' : fehler
    ?? (auftragsphase?.() === 'activating' ? 'activating' : geste || vorschau ? 'draft' : 'idle');
  let feedbackMarke = null;
  function zeichneFeedback() {
    const wert=feedback(), busy=speichert(), phase=auftragsphase?.();
    const marke=`${wert}:${geste}:${busy}:${pending}:${phase}`;
    if (marke===feedbackMarke) return;
    feedbackMarke=marke;
    host.dataset.seqStatus = wert; host.dataset.seqGesture = String(geste);
    host.setAttribute('aria-busy', String(busy));
    if (pending) status(busy?'Wird gespeichert …':phase==='activating'
      ?'Noten gesichert · Wiedergabe wird vorbereitet …':'Auftrag wird vorbereitet …', true);
  }
  const bedienbar = () => !!rolle && !gesperrt && !geste;
  const stimmeWaehlen = s => { if (waehleStimme(s.index, s.id) === false) return false; if (gewaehltId !== s.id) { gewaehltId = s.id; zeichneInhalt(); } return true; };
  const piano = s => { if (stimmeWaehlen(s)) oeffnePianoRoll(s.index, s.id); };
  const stimmeVon = id => stimmen.find(s => s.id === id);
  const reiheVon = id => reihen.find(r => r.art === 'spur' && r.stimme.id === id);
  /** Die Gerätefarbe ist ein vorhandenes Stimmtoken; ohne Katalog nach der Art. */
  function geraetFarbe(g) { return geraetFarbeVon(g.art, geraetStand?.katalog); }
  const frontVon = r => r?.geraet ? geraetFront(r.geraet, geraetStand?.katalog) : null;
  const istAcid = s => frontVon(reiheVon(s.id)) === 'acid';
  // Der Ton steht nur an Spuren mit Tonhöhe: nie an Gerätetrommeln und Einzelschlägen, wohl an Clips.
  const tonJa = r => r.geraet ? frontVon(r) === 'acid'
    : !!r.stimme.spur?.sampleName || !OHNE_TON.has(r.stimme.spur?.content?.instrument?.name);
  /**
   * Der Ton, den der nächste Schritt dieser Spur bekommt: Gerechnet wird beim Griff, mit dem Katalog und der Tonart,
   * die dann gelten.
   */
  function neuerTon(s, r = vorschau ?? rolle, step = null) {
    if (istAcid(s)) return letzterTon.get(s.id) ?? s.pitch;
    if (!s.tonspur) return s.pitch;
    const gs = geraete() ?? null;
    return weggeklickt.get(`${s.id}:${step}`) ?? rasterLage(s.spur, notenJeSpur(r?.noten ?? [], s.id),
      {geraet: reiheVon(s.id)?.geraet ?? null, katalog: gs?.katalog ?? null, tonart: gs?.tonart ?? null}) ?? s.pitch;
  }
  /** Zeigt die Zeile ihr Notenbild? Tonspuren ja; ein Clip steht wie eine Trommel, bis er verschiedene Töne spielt. */
  const nameVon = r => r.allein ? r.geraet.name : r.stimme.name;
  const istMelodisch = (r, noten) => tonJa(r) && (!r.stimme.spur?.sampleName || noten.some(n => n.pitch !== r.stimme.pitch));

  /** Das Spurbild nennt den Ton, den es vorhört; er hängt an den Noten und wechselt darum mit dem Muster. */
  const hoerSatz = r => `${nameVon(r)}${tonJa(r) ? ` auf ${notenName(neuerTon(r.stimme))}` : ''} vorhören (gedrückt halten)`;
  /** Eine Rackzeile: nur ihr Kopf. Die Schritte daneben malt die Leinwand. */
  function baueZeile(r) {
    const s = r.stimme, zeile = el('div', 'seq-step-zeile'); zeile.dataset.spur = s.id; zeile.dataset.farbe = String(s.index % 8);
    const kopf = el('div', 'seq-step-kanal'), ton = tonJa(r), titel = nameVon(r), satz = hoerSatz(r);
    const front = r.allein ? geraetKatalogFront(r.geraet, geraetStand?.katalog) : null;
    const hoeren = symbolKnopf('seq-step-hoeren', front ? geraetBild(front, r.geraet.art) : spurBild(seqSpurBild(s.name, s.spur?.content?.instrument?.name, ton)), satz);
    hoeren.dataset.spur = s.id;
    const name = el('button', r.allein ? 'seq-step-name seq-gruppe-titel' : 'seq-step-name'); name.type = 'button'; name.dataset.spur = s.id; name.dataset.ton = String(ton);
    name.setAttribute('aria-label', `${s.index + 1}. ${titel} wählen`); name.title = ganzerName(titel, s.name);
    name.append(el('span', 'seq-step-instrument', titel));
    // Der Klanghinweis sitzt an der Ecke des Spurbilds und verschiebt nichts.
    const hinweis = el('span', 'seq-step-hinweis'); hinweis.setAttribute('aria-hidden', 'true'); hoeren.append(hinweis);
    kopf.append(hoeren, name);
    const mix = pegelGriffe(kopf, titel, 'spur', s.id, [s.id]), g = r.allein ? geraetKnoepfe(r.geraet) : null;
    // Die Tür der Zeile: beim Gerät seine Front, sonst die Noten; daneben ihr Menü. Zu den Noten eines Geräts führt der
    // Doppelklick auf den Namen (und der Reiter im Dock); ein drittes Zeichen nähme dem Namen seinen Platz.
    const roll = g ? null : symbolKnopf('seq-step-piano', 'noten', `${titel} in der Piano-Roll bearbeiten`);
    const menue = g ? g.menue : spurMenueKnopf(r, titel);
    if (g) { zeile.className += ' seq-step-gruppe'; zeile.dataset.geraetGruppe = r.geraet.id; } else roll.dataset.spur = s.id;
    kopf.append(tueren(...[g ? g.fenster : roll, menue].filter(Boolean)));
    zeile.append(kopf);
    if (r.geraet) { zeile.dataset.geraet = r.geraet.id; zeile.dataset.geraetFront = frontVon(r); zeile.dataset.allein = String(!!r.allein); }
    zeile.style.setProperty('--seq-step-farbe', `var(--${notenFarbe(farbeVon(s, r.geraet))})`);
    return {zeile, kopf, name, hoeren, hoerSatz: satz, ...mix, ids: [s.id], titel, reihe: r, hinweis, hinweisMarke: '', pegelMarke: '', menue,
      label: `${s.index + 1}. ${titel} wählen`, griffe: [hoeren, name, mix.stumm, mix.solo, mix.regler, roll, g?.fenster, menue].filter(Boolean)};
  }
  /** Der ganze Name für `title`: Er steht dort auch dann, wenn die Zeile ihn kürzt oder der Engine-Name anders lautet. */
  const ganzerName = (titel, spur) => `${titel === spur ? titel : `${titel} · ${spur}`}\nDoppelklick: Noten`;
  /** Das Menü einer Spur. Eine Spur in einer Gruppe geht mit ihrem Gerät; ihres trägt nur, was ihre Töne betrifft. */
  function spurMenueKnopf(r, titel) {
    if (!geraetStand?.spurMenue) return null;
    const imGeraet = !!r.geraet, s = r.stimme, menue = symbolKnopf('seq-spur-menue', 'mehr', `Menü von ${titel}: ${imGeraet ? 'Noten, Töne an andere Muster' : 'Umbenennen, Töne an andere Muster, Entfernen'}`);
    menue.setAttribute('aria-haspopup', 'menu'); menue.setAttribute('aria-expanded', 'false');
    menue.addEventListener('click', () => { if (bedienbar()) geraetStand?.spurMenue?.({id: s.id, name: titel, imGeraet, noten: () => piano(s)}, menue); });
    return menue;
  }
  /** Zwei feste Plätze am Ende jeder Zeile. Ihre Zeichen erscheinen unter der Maus, der Platz ist immer da. */
  function tueren(...knoepfe) { const e = el('div', 'seq-step-tueren'); e.append(...knoepfe); return e; }
  /** Stumm, Solo und Pegel im Kopf; `art` sagt, ob sie einer Spur oder einem ganzen Gerät gehören. */
  function pegelGriffe(kopf, titel, art, id, ids) {
    if (!pegel) return {stumm: null, solo: null, regler: null};
    const stumm = symbolKnopf('seq-step-stumm', 'stumm', `${titel} stumm`), solo = symbolKnopf('seq-step-solo', 'kopfhoerer', `${titel} allein hören`);
    const regler = el('div', 'seq-step-pegel'); regler.setAttribute('role', 'slider'); regler.setAttribute('aria-label', `Pegel ${titel}`);
    regler.setAttribute('aria-valuemin', String(PEGEL_MIN)); regler.setAttribute('aria-valuemax', String(PEGEL_MAX));
    // Der Name für Vorleser bleibt kurz; die Blase nennt auch, was man nicht sieht.
    stumm.title = `${titel} stumm\nZiehen schaltet mehrere, M die gewählte Spur`;
    solo.title = `${titel} allein hören\nZiehen schaltet mehrere, S die gewählte Spur, Strg + Klick nur diese`;
    for (const k of [stumm, solo, regler]) k.dataset[art] = id;
    meldeGriff(regler, pegelGriff(pegel, ids, titel, {bedienbar, sage: satz => status(`${titel}, Pegel: ${satz}`)}));
    kopf.append(stumm, solo, regler);
    return {stumm, solo, regler};
  }
  // ── Was an der Spur fährt
  const fahrtStand = fahrten && rackFahrten();
  /** Die Fahrt, die in dieser Zeile steht: die Hauptfahrt der Spur, an einem zugeklappten Gerät die eine aus allen seinen. */
  const fahrtVon = r => (fahrtStand && (r.art !== 'gruppe' || r.zu) ? fahrtStand.von(reiheIds(r)) : null);
  /** Liest die Fahrten des Musters neu. */
  const fahrtenLesen = () => !!fahrtStand && fahrtStand.lies(fahrten.projekt(), quelle.muster.id, geraetStand?.katalog ?? null);
  /** Nur die Linien sind neu, auch in jedem Bild eines Zugs: Die Zeilen des letzten Bilds bekommen ihre, alles andere bleibt stehen. */
  function fahrtenZeigen() {
    for (const z of zeilen.values()) zeichneFahrt(z);
    if (!malMass) return;
    for (const z of malZeilen) z.fahrt = fahrtVon(z.reihe);
    maler.zeichne(malZeilen, malMass);
  }
  if (fahrtStand) beiFahrtWahl(() => { if (quelle && fahrtenLesen()) fahrtenZeigen(); });
  /** Der Knopf links neben M, dort, wo die Leinwand die Fahrt in klein malt. Er entsteht erst an einer Spur, an der etwas fährt. */
  function zeichneFahrt(z) {
    // Ein zugeklapptes Gerät zeigt eine Fahrt aus allen seinen Spuren: Erst mit der Stimme davor weiß man, wessen Pegel fährt.
    const f = fahrtVon(z.reihe), mehr = f ? f.alle.length - 1 : 0, wer = (f && z.gruppe && stimmeVon(f.spur)?.name) || '', marke = f ? `${wer}|${f.name}|${f.an}|${mehr}` : '';
    if ((z.fahrtMarke ?? '') === marke) return;
    z.fahrtMarke = marke; if (f) z.fahrt ??= fahrtKnopf(z);
    zeige(z.fahrt, !!f); if (!f) return;
    z.fahrt.title = `${wer && `${wer}: `}${f.an ? `${f.name} fährt` : `Fahrt ${f.name} ist aus`}${mehr ? `, dazu ${mehr} weitere` : ''}\nKlick öffnet die Fahrt${mehr ? ', noch einer die nächste' : ''}`;
    z.fahrt.setAttribute('aria-label', `Fahrt ${f.name} von ${wer && `${wer} in `}${z.titel} öffnen`);
  }
  function fahrtKnopf(z) {
    const k = el('button', 'seq-step-fahrt'), vor = z.stumm ?? z.kopf.children[z.kopf.children.length - 1]; k.type = 'button'; k.hidden = true; k.dataset[z.gruppe ? 'gruppe' : 'spur'] = z.gruppe ? z.reihe.geraet.id : z.ids[0];
    // Wie an den Reitern öffnet schon der Druck der Maus; der Klick danach ist verbraucht, und der Fokus gehört der offenen Fahrt.
    let gedrueckt = false;
    // Erst die Spur, dann der Reiter.
    const oeffne = () => {
      const f = bedienbar() ? fahrtVon(z.reihe) : null, ziel = f && naechste(f, fahrten.gezeigt()), s = ziel && stimmeVon(ziel.spur);
      return !!s && stimmeWaehlen(s) && fahrten.zeige(ziel.id) !== false;
    };
    k.addEventListener('pointerdown', e => { gedrueckt = e.button === 0 && e.pointerType === 'mouse' && oeffne(); });
    k.addEventListener('mousedown', e => e.preventDefault());
    k.addEventListener('click', e => { const war = gedrueckt && e.detail > 0; gedrueckt = false; if (!war) oeffne(); });
    z.kopf.insertBefore(k, vor); z.griffe.splice(z.griffe.indexOf(z.stumm ?? z.griffe.find(x => vor.contains?.(x))), 0, k);
    k.tabIndex = z.griffe.find(x => x !== k)?.tabIndex ?? -1;
    return k;
  }
  /** Das Gerät, wie es jetzt ist: Die Zeile bleibt stehen, der Projektstand darunter wird mit jeder Tat ein neuer. */
  const geraetJetzt = g => geraetStand?.liste?.find(x => x.id === g.id) ?? g;
  /** „Fenster“ und Menü eines Geräts. */
  function geraetKnoepfe(g) {
    const fenster = symbolKnopf('seq-gruppe-fenster', 'geraet', `Fenster von ${g.name} öffnen`);
    const menue = symbolKnopf('seq-gruppe-menue', 'mehr', `Menü von ${g.name}: Umbenennen, Preset, Auflösen, Entfernen`);
    menue.setAttribute('aria-haspopup', 'menu'); menue.setAttribute('aria-expanded', 'false');
    fenster.addEventListener('click', () => geraetStand?.fenster?.(geraetJetzt(g), fenster));
    menue.addEventListener('click', () => geraetStand?.menue?.(geraetJetzt(g), menue));
    return {fenster, menue};
  }
  /**
   * Der Kopf einer Gerätegruppe: Klappe, Farbe, Name mit Spurzahl, „Fenster“ und Menü. Rechts daneben malt die
   * Leinwand den Fingerabdruck des Geräts: jede Spur eine feine Bahn.
   */
  function baueGruppe(r) {
    const g = r.geraet;
    const zeile = el('div', 'seq-step-zeile seq-step-gruppe'); zeile.dataset.geraetGruppe = g.id;
    zeile.dataset.zu = String(r.zu);
    zeile.style.setProperty('--seq-step-farbe', `var(--${notenFarbe(geraetFarbe(g))})`);
    const kopf = el('div', 'seq-step-kanal');
    // Der Name steht neben dem Knopf, nicht darin: Umbenennen ersetzt ihn durch ein Eingabefeld, und ein Feld in einem
    // Knopf ist kein gültiges HTML.
    const spurenText = `${r.spuren.length} ${r.spuren.length === 1 ? 'Spur' : 'Spuren'}`;
    const klappe = el('button', 'seq-gruppe-klappe'); klappe.type = 'button';
    klappe.setAttribute('aria-expanded', String(!r.zu));
    klappe.setAttribute('aria-label', `${g.name}, ${spurenText}: ${r.zu ? 'Spuren zeigen' : 'Spuren einklappen'}`);
    klappe.title = r.zu ? 'Spuren zeigen' : 'Spuren einklappen';
    const pfeil = el('span', 'seq-gruppe-pfeil'); pfeil.append(bild(r.zu ? 'rechts' : 'ab', 12));
    const plakette = el('span', 'seq-gruppe-plakette'); plakette.append(bild(geraetBild(geraetKatalogFront(g, geraetStand?.katalog), g.art), 14));
    klappe.append(pfeil, plakette);
    const name = el('span', 'seq-gruppe-name'); name.title = `${g.name} · ${spurenText}`;
    const zahl = el('span', 'seq-gruppe-zahl', String(r.spuren.length)); zahl.title = spurenText;
    name.append(el('span', 'seq-gruppe-titel', g.name), zahl);
    klappe.addEventListener('click', () => { geraetStand?.umschalten?.(geraetJetzt(g)); gruppeGeschaltet(g.id); });
    kopf.append(klappe, name);
    const mix = pegelGriffe(kopf, g.name, 'gruppe', g.id, r.spuren.map(s => s.id)), {fenster, menue} = geraetKnoepfe(g);
    kopf.append(tueren(fenster, menue)); zeile.append(kopf);
    return {zeile, kopf, klappe, fenster, menue, ...mix, ids: r.spuren.map(s => s.id), titel: g.name, reihe: r, gruppe: r, pegelMarke: '',
      griffe: [klappe, mix.stumm, mix.solo, mix.regler, fenster, menue].filter(Boolean)};
  }
  const reiheSchluessel = r => r.art === 'gruppe' ? `gruppe:${r.geraet.id}` : r.stimme.id;
  const reiheIds = r => r.art === 'gruppe' ? r.spuren.map(s => s.id) : [r.stimme.id], reiheTitel = r => r.art === 'gruppe' ? r.geraet.name : nameVon(r);
  /** Die Stelle einer gebauten Zeile. Nach ihrer Kennung, denn `reihen` entsteht mit jedem Stand neu, die Zeile bleibt stehen. */
  const nummerVon = z => { const k = reiheSchluessel(z.reihe); return reihen.findIndex(r => reiheSchluessel(r) === k); };
  /** Ein zugeklapptes Gerät steht für seine Spuren: Steckt die gewählte darin, ist sein Kopf die gewählte Zeile. */
  const stecktIn = r => r.art === 'gruppe' && r.zu && reiheIds(r).includes(gewaehltId);
  const baueReihe = r => r.art === 'gruppe' ? baueGruppe(r) : baueZeile(r);
  /** Woran eine gebaute Zeile hängt: alles, was `baueZeile` und `baueGruppe` fest hineinschreiben. Solange es gleich ist,
   * bleibt die Zeile stehen, auch über einen Musterwechsel; was sich sonst ändert, schreiben `zeichneInhalt` und `hoerSatz`. */
  function bauform(r) {
    const g = r.geraet, geraet = g ? [g.id, g.name, g.art, geraetKatalogFront(g, geraetStand?.katalog), frontVon(r)] : null;
    if (r.art === 'gruppe') return JSON.stringify([geraet, geraetFarbe(g), r.zu, reiheIds(r)]);
    const s = r.stimme;
    return JSON.stringify([s.id, s.index, s.name, s.spur?.content?.instrument?.name, tonJa(r), !!r.allein, geraet, farbeVon(s, g)]);
  }
  /** Legt die Reihen des Bands `w` untereinander und baut nur, was fehlt oder anders aussieht. */
  function zeilenLegen(w) {
    const soll = reihen.slice(w.start, w.end);
    // Beim Rollen sind es dieselben Reihen; gerechnet wird nur nach einem neuen Stand.
    const formen = new Map(soll.map(r => { const key = reiheSchluessel(r), z = zeilen.get(key); return [key, z?.reihe === r ? z.form : bauform(r)]; }));
    for (const [key, z] of [...zeilen]) if (formen.get(key) !== z.form) { z.zeile.remove(); zeilen.delete(key); }
    let davorZeile = null;
    for (const [i, r] of soll.entries()) {
      const key = reiheSchluessel(r), hoehe = lage.hoch(w.start + i);
      let z = zeilen.get(key);
      if (!z) { z = {...baueReihe(r), form: formen.get(key)}; zeilen.set(key, z); }
      else if (z.reihe !== r) {
        z.reihe = r; if (z.gruppe) z.gruppe = r;
        const satz = z.hoeren ? hoerSatz(r) : null;
        if (satz && satz !== z.hoerSatz) { z.hoerSatz = satz; z.hoeren.title = satz; z.hoeren.setAttribute('aria-label', satz); }
      }
      if (z.hoehe !== hoehe) { z.hoehe = hoehe; z.zeile.style.height = `${hoehe}px`; }
      const ort = davorZeile ? davorZeile.nextSibling : koerper.firstChild;
      if (z.zeile !== ort) koerper.insertBefore(z.zeile, ort);
      davorZeile = z.zeile;
    }
  }
  const merkmal = (e, name, wert) => { if (e.dataset[name] !== wert) e.dataset[name] = wert; };
  const attribut = (e, name, wert) => { if (e.getAttribute?.(name) !== wert) e.setAttribute(name, wert); };
  const zeige = (e, ja) => { if (e.hidden === ja) e.hidden = !ja; };

  /** Seitenleiste, Breite, Inhalt und Kopf nach einem Bau oder Seitenwechsel. */
  function seiteFertig(ende) {
    const erster = Math.floor(seitenStart / 16) + 1, letzter = Math.ceil(ende / 16), takteAlle = Math.ceil(rolle.schritte / 16);
    seitenName.textContent = `Takt ${erster === letzter ? erster : `${erster}–${letzter}`}`;
    laengeName.textContent = takteAlle === 1 ? '1 Takt' : `${takteAlle} Takte`; seitenName.hidden = takteAlle === 1;
    davor.disabled = seitenStart === 0; danach.disabled = ende >= rolle.schritte;
    davor.hidden = danach.hidden = davor.disabled && danach.disabled;
    weiter.disabled = seitenBreite >= Math.min(rolle.schritte, AUSSCHNITTE.at(-1) * 16); naeher.disabled = seitenBreite <= 16;
    zoomBand.hidden = takteAlle <= 1;
    seqSperrHinweis(davor,davor.disabled?'Erste Takte erreicht – mit Nächste Takte vorwärts blättern.':'');
    seqSperrHinweis(danach,danach.disabled?'Letzte Takte erreicht – mit Vorherige Takte zurückblättern.':'');
    passeBreiteAn(true); zeichneInhalt(); zeichneKopf();
  }
  /**
   * Das Lineal beschriftet wie die Rolle: „1“ am Takt, „1.2“ bis „1.4“ an den Schlägen; ein Element je Schlag.
   * Sind mehr als vier Takte im Bild, stehen nur noch die Takte da.
   */
  function linealSetzen(ende) {
    const teil = ende - seitenStart > 64 ? 16 : 4, soll = Math.ceil((ende - seitenStart) / teil);
    if (teil !== linealTeil) { linealTeil = teil; zeiten.style.setProperty('--seq-lineal-teil', String(teil)); }
    if (zeiten.children.length !== soll) zeiten.replaceChildren(...Array.from({length: soll}, () => el('span', 'seq-step-zeit')));
    [...zeiten.children].forEach((k, i) => {
      const step = seitenStart + i * teil, takt = Math.floor(step / 16) + 1, text = step % 16 === 0 ? String(takt) : `${takt}.${step % 16 / 4 + 1}`;
      if (k.textContent !== text) k.textContent = text;
      merkmal(k, 'takt', String(step % 16 === 0));
    });
  }
  function bandSetzen() {
    koerper.style.paddingTop = `${rowWindow.before}px`; koerper.style.paddingBottom = `${rowWindow.after}px`;
    buehne.style.top = perlen.style.top = `${LINEAL_PX + rowWindow.before}px`;
  }
  function aufbauen() {
    const active = document.activeElement, spur = koerper.contains?.(active) ? active?.dataset?.spur : null;
    const griff = spur ? zeilen.get(spur)?.griffe.indexOf(active) ?? -1 : -1;
    const ende = Math.min(Math.ceil(rolle.schritte), seitenStart + seitenBreite);
    sichtSpalten = ende - seitenStart;
    wurzel.style.setProperty('--seq-step-spalten', String(sichtSpalten));
    feld.style.height = `${lage.ende}px`;
    attribut(feld, 'aria-rowcount', String(reihen.length)); attribut(feld, 'aria-colcount', String(Math.ceil(rolle.schritte)));
    linealSetzen(ende);
    const m = masse();
    rowWindow = seqRowWindow(lage, m.oben, m.hoehe || 400);
    wurzel.dataset.virtual = String(reihen.length > 24);
    bandSetzen();
    zeilenLegen(rowWindow);
    seiteFertig(ende);
    if (spur) (zeilen.get(spur)?.griffe[griff] ?? feld).focus({preventScroll:true});
  }
  /**
   * Das Band folgt dem Rollen: Zeilen, die im neuen Fenster bleiben, bleiben stehen; nur die neu sichtbaren
   * werden gebaut, die herausgerollten entfernt. Liegt der Fokus in einer Zeile, die hinausrollt, baut
   * `aufbauen`, damit er seinen Platz behält.
   */
  function zeilenFolgen() {
    if (!zeilen.size) { aufbauen(); return; }
    const m = masse(), neu = seqRowWindow(lage, m.oben, m.hoehe || 400);
    const soll = reihen.slice(neu.start, neu.end), bleibt = new Set(soll.map(reiheSchluessel));
    const active = document.activeElement;
    for (const [id, z] of zeilen) if (!bleibt.has(id) && z.zeile.contains?.(active)) { aufbauen(); return; }
    zeilenLegen(neu);
    rowWindow = neu; bandSetzen(); zeichneInhalt(); zeichneKopf();
  }
  /** Eine andere Seite oder ein anderer Ausschnitt (Blättern, Mitlaufen, Zoom): Die Zeilen bleiben stehen, nur Lineal und
   * Leinwand zeigen andere Schritte. */
  function seiteWechseln() {
    const ende = Math.min(Math.ceil(rolle.schritte), seitenStart + seitenBreite);
    if (!zeilen.size) { aufbauen(); return; }
    if (ende - seitenStart !== sichtSpalten) {
      sichtSpalten = ende - seitenStart; wurzel.style.setProperty('--seq-step-spalten', String(sichtSpalten));
    }
    linealSetzen(ende);
    if (aktiv.schritt < seitenStart || aktiv.schritt >= ende) aktiv.schritt = seitenStart + (aktiv.schritt % sichtSpalten);
    seiteFertig(ende);
  }
  /** Der öffentliche Frame-Hook prüft nur feste Maße. Keine Notenfilter, Serialisierung oder ARIA-Schreibarbeit ohne
   * tatsächliche Änderung. */
  function passeBreiteAn(erzwungen = false) {
    if (!rolle || geste) return;
    const m = masse();
    if (!erzwungen && !pending && !tastenton && rowWindow
        && seqRowWindow(lage, m.oben, m.hoehe || 400, rowWindow) !== rowWindow) { zeilenFolgen(); return; }
    // Die Innenbreite des Rollfensters, nicht die der Wurzel: Die Breite des Rollbalkens gehört nicht den Schritten.
    const breite = m.breite;
    // Ein verborgenes Studio meldet 0 × 0: Dann bleibt die Spaltenzahl, wie sie ist.
    if (beobachtet && !(breite > 0)) return;
    // Im Studio ist die Kopfspalte fest. Ohne den Wert (Modellproben, fremder Wirt) gilt das Maß ohne
    // feste Spalte.
    const fest = kopfspalte(breite);
    const kopfBasis = fest ?? (breite > 0 && breite < 560 ? KOPF_SCHMAL_PX : KOPF_PX);
    // Ein breiter Bildschirm zeigt weitere echte Takte statt übergroßer Schritte. Ein eintaktiges Muster bleibt ein Takt.
    selbstBreite = breite > 0 ? Math.max(16, Math.min(SEITENBREITE, Math.floor((breite - kopfBasis) / (16 * SCHRITT_PX)) * 16)) : SEITENBREITE;
    const passend = ausschnitt ? ausschnitt * 16 : selbstBreite;
    if (passend !== seitenBreite) {
      seitenBreite = passend; seitenStart = Math.min(letzterStart(), Math.floor(seitenStart / seitenBreite) * seitenBreite);
      seiteWechseln(); return;
    }
    const key = `${breite}:${sichtSpalten}:${seitenBreite}`;
    if (!erzwungen && key === massMarke) { if (themaNeu()) male(); return; }
    massMarke = key;
    // Die Schritte füllen die Breite (höchstens SCHRITT_MAX_PX je Schritt); was dann noch bleibt, bekommt der Kopf.
    const spalten = Math.max(1, sichtSpalten);
    const roh = Math.floor((breite - kopfBasis) / spalten * 100) / 100;
    schrittPx = breite > 0 ? Math.max(ausschnitt ? 2 : SCHRITT_PX, fest ? roh : Math.min(SCHRITT_MAX_PX, roh)) : SCHRITT_PX;
    // Abgerundet auf Hundertstel: Die Summe darf die Innenbreite nie überschreiten, sonst rollt das Fenster waagerecht.
    kopfPx = fest ?? (breite > 0 ? Math.max(kopfBasis, Math.min(KOPF_MAX_PX, Math.floor((breite - spalten * schrittPx) * 100) / 100)) : kopfBasis);
    wurzel.style.setProperty('--seq-step-breite', `${schrittPx}px`);
    wurzel.style.setProperty('--seq-step-kopf', `${kopfPx}px`);
    wurzel.dataset.quer = String(breite > 0 && kopfPx + spalten * schrittPx > breite + 1);
    zeichneKopf(); male(); zelleZeigen(); takte.zeichne(); klammer?.zeichne();
  }
  /** Die feste Kopfspalte des Studios in Pixeln oder `null`; gelesen nur, wenn sich die Breite ändert. */
  let kopfMarke = null, kopfWert = null, pegelPx = PEGEL_PX;
  function kopfspalte(breite) {
    if (kopfMarke === breite) return kopfWert;
    kopfMarke = breite;
    const stil = globalThis.getComputedStyle?.(wurzel), lies = name => { const px = parseFloat(stil?.getPropertyValue?.(name) ?? ''); return px > 0 ? px : null; };
    kopfWert = lies('--seq-kopfspalte'); pegelPx = lies('--seq-pegel') ?? PEGEL_PX;
    return kopfWert;
  }
  /**
   * Die Art eines Klanghinweises als Zeichenfarbe: Eine Spur, die still bleibt (`unbekannterKlang`, `quelle`), ist ein
   * Fehler; was die Engine korrigiert oder nicht auswertet, ist ein Hinweis; `stumm` (Mute wirkt als -60 dB, gewollt)
   * traegt kein Zeichen.
   */
  const HINWEIS_FEHLER = new Set(['unbekannterKlang', 'quelle']);
  function hinweisArt(liste) {
    const echte = liste.filter(h => h && h.art !== 'stumm');
    if (!echte.length) return {art: '', saetze: []};
    return {art: echte.some(h => HINWEIS_FEHLER.has(h.art)) ? 'fehler' : 'hinweis', saetze: echte.map(h => h.satz).filter(Boolean)};
  }
  /** Zeichen, Farbe und Satz des Klanghinweises einer Zeile - geschrieben nur, wenn sich etwas aendert. */
  function zeichneHinweis(zeile, s) {
    let liste = [];
    try { liste = klangHinweise(s.id) ?? []; } catch { liste = []; }
    const {art, saetze} = hinweisArt(Array.isArray(liste) ? liste : []);
    const marke = `${art}|${saetze.join('|')}`;
    if (zeile.hinweisMarke === marke) return;
    zeile.hinweisMarke = marke;
    zeile.hinweis.dataset.art = art;
    zeile.hinweis.replaceChildren(...(art ? [bild('warnung', 12)] : []));
    zeile.name.setAttribute('aria-label', art ? `${zeile.label} · ${saetze.join(' · ')}` : zeile.label);
    zeile.name.title = [ganzerName(zeile.titel, s.name), ...(art ? saetze : [])].join('\n');
  }
  function zeichnePegel(z) {
    if (!pegel) return;
    const db = pegel.wert(z.ids), stumm = pegel.stumm(z.ids), solo = pegel.solo(z.ids), hoerbar = z.ids.some(pegel.hoerbar), marke = `${db}|${stumm}|${solo}|${hoerbar}`;
    if (z.pegelMarke === marke) return;
    z.pegelMarke = marke;
    z.stumm.setAttribute('aria-pressed', String(stumm)); z.solo.setAttribute('aria-pressed', String(solo));
    z.zeile.dataset.hoerbar = String(hoerbar);
    z.regler.setAttribute('aria-valuenow', String(db)); z.regler.setAttribute('aria-valuetext', pegelText(db)); z.regler.title = `Pegel ${pegelText(db)}: ziehen oder Rad, Doppelklick stellt 0 dB`;
  }

  /** Was eine Zelle zeigt, für Bild, Vorlesen und Proben: aus den Noten gerechnet, nie aus dem Dokument gelesen. */
  function zellBild(id, step, r = vorschau ?? rolle) {
    const s = stimmeVon(id); if (!s || !r || step < 0 || step >= Math.ceil(r.schritte)) return null;
    const wo = `${s.name}, Takt ${Math.floor(step / 16) + 1}, Schritt ${step % 16 + 1}`, reihe = reiheVon(id);
    if (istAcid(s)) {
      const c = acidZelle(r, s, step), neu = notenName(neuerTon(s));
      return {an: c.art === 'note', frei: false, halt: c.art === 'halten', akzent: !!c.akzent, gleiten: !!c.gleiten, acid: c.art, ton: c.art === 'note' ? c.ton : '',
        velocity: c.note?.velocity ?? null, noten: c.noten,
        text: c.art === 'note' ? `${wo}: ${c.ton}, Anschlag ${c.note.velocity}${c.akzent ? ', Akzent' : ''}${c.gleiten ? ', gleitet' : ''}${zufallSatz(c.note.original)}`
          : c.art === 'halten' ? `${wo}: ${notenName(c.note.pitch)} klingt weiter, Enter wählt ihn` : `${wo}: Pause, setzt ${neu}`};
    }
    const c = seqSchrittZelle(r, s, step), velocity = c.raster?.velocity ?? null, akzent = istAkzent(velocity);
    // Ohne Tonhöhe (Gerätetrommel, Einzelschlag) nennt auch der Vorlesetext keinen Ton.
    const nennt = s.tonspur || (reihe && tonJa(reihe)), ton = nennt ? notenName(c.raster?.pitch ?? s.pitch) : '';
    const setzt = s.tonspur && !c.belegt ? notenName(neuerTon(s, r, step)) : '', eine = c.frei ? trommelNote(r, s, step) : null;
    return {an: !!c.raster, setzt, frei: c.frei, halt: c.frei && !c.noten.some(n => n.schritt >= step), akzent, gleiten: false, acid: null, ton, velocity, noten: c.noten,
      text: eine ? `${wo}: Anschlag ${eine.velocity}, neben dem Raster${zufallSatz(eine.original)}, Enter schaltet aus`
        : c.frei ? `${wo}: ${c.noten.length} freie Noten, Enter öffnet die Piano Roll`
        : c.raster ? `${wo}: ${ton ? `${ton}, ` : ''}Anschlag ${velocity}${akzent ? ', Akzent' : velocity <= LEISE_BIS ? ', leise' : ''}${zufallSatz(c.raster.original)}` : `${wo}: leer${setzt ? `, setzt ${setzt}` : ''}`};
  }
  /** Der gewählte Ton: Er gilt, solange die Zelle auf seinem Anfang steht. Ein Klick auf seinen Balken wählt ihn (`balkenGriff`). */
  let tonWahl = null, tonUhr = 0;
  const tonGewaehlt = () => (tonWahl && tonWahl.spur === aktiv.spur && tonWahl.schritt === aktiv.schritt ? rolle?.noten.find(n => n.id === tonWahl.id) ?? null : null);
  /** Was mit diesem Ton zusammen beginnt: In einer Reihe ist ein Akkord ein Balken, er wird als Ganzes gewählt. */
  const klangVon = n => rolle.noten.filter(m => m.trackId === n.trackId && Math.abs(m.schritt - n.schritt) < 1e-9);
  /** Die eine Zelle des Rasterfelds an ihren Ort: Lage über `transform`, Text nur bei Änderung. Am gewählten Ton ist sie so
   * lang wie er und hat einen Rahmen. */
  let zellMarke = '';
  function zelleZeigen() {
    if (!rolle) return;
    let nr = reihen.findIndex(r => r.art === 'spur' && r.stimme.id === aktiv.spur);
    if (nr < 0) { nr = reihen.findIndex(r => r.art === 'spur'); aktiv.spur = reihen[nr]?.stimme.id ?? null; }
    if (nr < 0) { zelle.hidden = true; return; }
    const b = zellBild(aktiv.spur, aktiv.schritt); if (!b) return;
    const ton = tonGewaehlt(), breite = ton ? Math.max(1, Math.min(seitenStart + seitenBreite, ton.schritt + ton.dauer) - aktiv.schritt) * schrittPx : 0;
    const marke = `${lage.oben[nr]}|${lage.hoch(nr)}|${aktiv.schritt}|${seitenStart}|${schrittPx}|${b.text}|${b.an}|${gesperrt}|${breite}`;
    if (marke === zellMarke) return;
    zellMarke = marke; zelle.hidden = false; zelle.dataset.gewaehlt = String(!!ton); zelle.style.width = ton ? `${breite}px` : '';
    zelle.dataset.spur = aktiv.spur; zelle.dataset.schritt = String(aktiv.schritt); zelle.dataset.an = String(b.an); zelle.dataset.frei = String(b.frei);
    zelle.style.transform = `translate(${(aktiv.schritt - seitenStart) * schrittPx}px,${lage.oben[nr]}px)`; zelle.style.height = `${lage.hoch(nr)}px`;
    attribut(zellReihe, 'aria-rowindex', String(nr + 1)); attribut(zelle, 'aria-colindex', String(aktiv.schritt + 1));
    attribut(zelle, 'aria-selected', String(b.an || b.frei)); attribut(zelle, 'aria-label', b.text);
    attribut(feld, 'aria-disabled', String(gesperrt));
  }

  /** Kürzer geht es nur, wenn im letzten Takt nichts beginnt: Töne nimmt dieser Griff nie weg. */
  function laengeZeigen() {
    const letzter = (Math.ceil(rolle.schritte / 16) - 1) * 16, grund = letzter <= 0 ? 'Ein Takt ist das kürzeste Muster'
      : rolle.noten.some(n => n.schritt >= letzter) ? `In Takt ${letzter / 16 + 1} stehen noch Töne` : '';
    if (kuerzer.disabled !== !!grund) kuerzer.disabled = !!grund;
    const satz = grund || KUERZER; if (kuerzer.title !== satz) { kuerzer.title = satz; kuerzer.setAttribute('aria-label', satz); }
  }

  function zeichneInhalt() {
    zeichneFeedback(); if (laengeSetzen && rolle) laengeZeigen();
    const r = vorschau ?? rolle;
    // Gesperrt sind die Tasten der Zelle nur, wenn es nichts zu tun gibt. Während einer Geste oder eines Speicherns nimmt
    // `schreibe` ihren Klick nicht an: Ein `disabled` dafür nähme ihnen den Fokus und ließe sie bei jedem Zug aufblitzen.
    const ruht = String(!!rolle && !bedienbar());
    for (const k of [...fuellen, leeren]) {
      k.disabled = !rolle || !gewaehlt(); attribut(k, 'aria-disabled', ruht);
      seqSperrHinweis(k, k.disabled && rolle ? 'Keine aktive Stimme gewählt – aktiven Kanal im Rack wählen oder anderes Projekt öffnen.' : '');
    }
    takte.knopf.disabled = !rolle; attribut(takte.knopf, 'aria-disabled', ruht); takte.zeichne(); klammer?.zeichne();
    // Mit einem Gerät steht der Griff nur im Band, solange keines eine Kick spielt: Über einen fertigen Beat gehört er nicht.
    const satz = beatStimmen(), geraete = geraetStand?.liste ?? [];
    const kicks = geraete.length ? [satz?.kick.id, ...geraete.flatMap(g => (g.rollen ?? []).filter(x => x.rolle === 'kick').map(x => x.spur))] : [];
    grundbeat.hidden = !satz || (!!r && kicks.some(id => notenJeSpur(r.noten, id).length > 0));
    grundbeat.disabled = !rolle; attribut(grundbeat, 'aria-disabled', ruht);
    leerenTitelZeigen();
    if (!r) return;
    const kopfAus = gesperrt || geste, spielt = r.noten.length > 0;
    for (const z of zeilen.values()) {
      // Wer in diesem Muster keine Note hat, tritt zurück: Man sieht, was spielt. Im leeren Muster tritt keine zurück;
      // sonst sähe ein neues Stück aus wie gesperrt.
      merkmal(z.zeile, 'leer', String(spielt && !z.ids.some(id => notenJeSpur(r.noten, id).length)));
      zeichneFahrt(z);
      if (z.gruppe) { merkmal(z.zeile, 'gewaehlt', String(stecktIn(z.reihe))); zeichnePegel(z); continue; }
      const s = z.reihe.stimme, gewaehltJa = String(s.id === gewaehltId);
      merkmal(z.zeile, 'gewaehlt', gewaehltJa); attribut(z.name, 'aria-pressed', gewaehltJa);
      // Ein Tabstopp je Zeile wären hundert: Nur die gewählte Zeile ist mit Tab erreichbar, die anderen mit den Pfeilen.
      const tab = s.id === gewaehltId ? 0 : -1;
      for (const k of z.griffe) { if (k.tabIndex !== tab) k.tabIndex = tab; if (k !== z.regler && k.disabled !== kopfAus) k.disabled = kopfAus; }
      zeichneHinweis(z, s); zeichnePegel(z);
    }
    wurzel.dataset.noten = String(r.noten.length);
    wurzel.dataset.frei = String(freieZaehlen(r));
    // Der Stand leert sich, sobald Speichern oder Fehler vorbei sind.
    if (!gesperrt && !geste && !pending && !fehler && stand.textContent) status('');
    zeichneFuss(r);
    male(); zelleZeigen();
  }
  function zeichneFuss(r) {
    zeige(fuss, true); zeige(arten, !(geraetStand?.liste?.length > 0));
    const leerJa = !gesperrt && r.noten.length === 0;
    if (leerJa) {
      vorlageJetzt = vorlage() ?? null;
      const satz = vorlageJetzt ? `Muster ${vorlageJetzt.nr} hierher kopieren` : '', wort = vorlageTaste.children[1];
      if (vorlageJetzt && wort.textContent !== satz) { wort.textContent = satz; vorlageTaste.title = satz; vorlageTaste.setAttribute('aria-label', satz); }
      zeige(vorlageTaste, !!vorlageJetzt); zeige(beatTaste, !!beatStimmen());
    }
    zeige(leer, leerJa && (!vorlageTaste.hidden || !beatTaste.hidden));
  }
  let freiFuer = null, freiZahl = 0;
  function freieZaehlen(r) {
    if (freiFuer === r) return freiZahl;
    freiFuer = r; freiZahl = 0;
    for (const s of stimmen) if (!istAcid(s)) for (const n of notenJeSpur(r.noten, s.id)) if (!Number.isInteger(n.schritt) || n.dauer !== 1 || (!s.tonspur && n.pitch !== s.pitch)) freiZahl++;
    return freiZahl;
  }

  // ── Das Bild ──
  let malZeilen = [], malMass = null, themaHell = null;
  function themaNeu() {
    const hell = document.documentElement?.dataset?.thema === 'hell';
    if (hell === themaHell) return false;
    themaHell = hell; maler.thema(hell); return true;
  }
  /** Die Lage des Pegelbalkens im Zeilenkopf; dieselben Maße stehen im CSS (`.seq-step-pegel`). */
  const pegelLage = () => ({x: kopfPx - PEGEL_RECHTS_PX - pegelPx, b: pegelPx});
  function male() {
    if (!rolle || !rowWindow) return;
    themaNeu();
    const r = vorschau ?? rolle, sicht = reihen.slice(rowWindow.start, rowWindow.end), geist = geistRolle(), spielt = r.noten.length > 0;
    maler.groesse(Math.round((kopfPx + sichtSpalten * schrittPx) * 100) / 100, Math.max(1, lage.oben[rowWindow.end] - lage.oben[rowWindow.start]));
    malZeilen = sicht.map((reihe, i) => {
      const h = lage.hoch(rowWindow.start + i);
      if (reihe.art === 'gruppe') {
        const spurIds = reihe.spuren.map(s => s.id), noten = spurIds.flatMap(id => notenJeSpur(r.noten, id));
        const umriss = geist && reihe.zu ? spurIds.flatMap(id => notenJeSpur(geist.noten, id)) : null;
        return {schluessel: `gruppe:${reihe.geraet.id}`, reihe, h, gruppe: true, zu: reihe.zu, farbe: geraetFarbe(reihe.geraet), spurIds, alle: r.noten,
          noten, geist: umriss, leer: spielt && !noten.length, gewaehlt: stecktIn(reihe), fahrt: fahrtVon(reihe), melodisch: false, pegel: pegel ? pegelAnteil(pegel.wert(spurIds)) : 0,
          aus: !!pegel && spurIds.every(id => !pegel.hoerbar(id)), klammer: reihe.zu ? 'allein' : 'anfang'};
      }
      const id = reihe.stimme.id, noten = notenJeSpur(r.noten, id), umriss = geist ? notenJeSpur(geist.noten, id) : null;
      return {schluessel: id, reihe, h, gruppe: false, zu: false, spurIds: [id], farbe: farbeVon(reihe.stimme, reihe.geraet), noten, geist: umriss, leer: spielt && !noten.length, gewaehlt: id === gewaehltId, fahrt: fahrtVon(reihe),
        melodisch: istMelodisch(reihe, umriss ?? noten), pegel: pegel ? pegelAnteil(pegel.wert([id])) : 0, aus: !!pegel && !pegel.hoerbar(id),
        klammer: !reihe.geraet ? null : reihe.allein ? 'allein' : sicht[i + 1]?.geraet === reihe.geraet && sicht[i + 1].art === 'spur' ? 'mitte'
          : reihen[rowWindow.start + i + 1]?.geraet === reihe.geraet ? 'mitte' : 'ende'};
    });
    malMass = {kopf: kopfPx, breite: schrittPx, spalten: sichtSpalten, start: seitenStart, pegel: pegel ? pegelLage() : {x: -99, b: 1}, zeichen: pegel ? pegelLage().x - FAHRT_VOR_PEGEL_PX : -99};
    maler.zeichne(malZeilen, malMass);
    karteZeigen();
  }
  /** Die Karte bekommt den Stand bei jedem Bild des Racks und malt nur, was neu ist; stumme Spuren fehlen darin. */
  function karteZeigen() {
    const farben = new Map();
    for (const r of reihen) for (const s of r.art === 'gruppe' ? r.spuren : [r.stimme]) {
      if (!pegel || pegel.hoerbar(s.id)) farben.set(s.id, r.art === 'gruppe' ? geraetFarbe(r.geraet) : farbeVon(s, r.geraet));
    }
    karte.zeige({muster: quelle?.muster, farben, schritte: rolle.schritte, seitenStart, seitenBreite, selbst: selbstBreite, breite: Math.floor(sichtSpalten * schrittPx), hell: themaHell});
    karte.startpunkt(startSchritt);
  }

  // ── Was gerade klingt: die Aufhellung der Noten und der gemessene Pegel je Zeile ──
  const lichter = new Map();
  let glutBild = null, glutKopf = null, wachBis = 0, letztesGlut = 0, kopfRunde = null;
  const uhr = () => globalThis.performance?.now?.() ?? Date.now();
  const imBlick = () => !beobachtet || !mass || mass.hoehe > 0;
  /** Hält die Bilder am Laufen: im Lauf jedes Bild, beim Vorhören, und wenn die Messung etwas hört. Danach ruhen sie. */
  function wecke(jetzt = uhr()) {
    wachBis = jetzt + 900;
    if (glutBild === null && imBlick()) glutBild = requestAnimationFrame(glutTakt);
  }
  pegel?.beiTon?.(() => wecke());
  function zuende(spurId, note, haelt, jetzt = uhr()) {
    if (pegel && !pegel.hoerbar(spurId)) return;
    lichter.set(note.id, {spur: spurId, note, t0: jetzt, los: haelt ? Infinity : jetzt + 40, haelt, staerke: 0.45 + 0.55 * (note.velocity ?? 100) / 127});
    wecke(jetzt);
  }
  function glutTakt() {
    glutBild = null;
    if (!malMass || !imBlick()) return;
    const jetzt = uhr(), liste = [], ort = new Map(), dt = Math.min(0.12, Math.max(0, jetzt - letztesGlut) / 1000);
    letztesGlut = jetzt;
    malZeilen.forEach((z, nr) => { if (z.gruppe) { if (z.zu) for (const id of z.spurIds) ort.set(id, nr); } else ort.set(z.schluessel, nr); });
    for (const [key, l] of lichter) {
      const kraft = lichtKraft(l, jetzt);
      if (kraft < LICHT_AUS) { lichter.delete(key); continue; }
      const nr = ort.get(l.spur); if (nr === undefined) continue;
      liste.push({...l, nr, z: malZeilen[nr], kraft});
    }
    maler.gluehe(liste, malMass);
    if (pegel?.messe?.(jetzt) && maler.pegelt(malZeilen, z => pegel.gemessen(z.spurIds), dt, malMass)) wachBis = jetzt + 900;
    if (lichter.size || jetzt < wachBis) glutBild = requestAnimationFrame(glutTakt);
  }
  /** Klingt die Note in der laufenden Runde? Was ausfällt, leuchtet nicht. */
  const istDran = n => kopfRunde === null || klingt(n.original ?? n, quelle?.muster.groove?.seed ?? 0, kopfRunde);
  function glutFolgen() {
    const k = Number.isFinite(kopfSchritt) ? kopfSchritt : null, alt = glutKopf;
    glutKopf = k;
    const jetzt = uhr();
    if (k === null || !rolle) { for (const l of lichter.values()) if (l.haelt) { l.haelt = false; l.los = jetzt; } return; }
    wecke(jetzt);
    const von = alt === null ? k - 0.02 : k < alt || k - alt > 4 ? k - 0.5 : alt;
    for (const l of lichter.values()) {
      if (l.haelt && (k >= l.note.schritt + l.note.dauer - 0.02 || k < l.note.schritt - 0.01)) { l.haelt = false; l.los = jetzt; }
    }
    if (k === alt) return;
    for (const z of malZeilen) {
      if (z.gruppe && !z.zu) continue;
      for (const n of z.noten) {
        if (n.schritt > k) { if (!z.gruppe) break; continue; }
        if ((n.schritt > von || (alt === null && n.schritt + n.dauer > k && n.schritt > k - 1)) && istDran(n)) zuende(n.trackId, n, n.dauer > 1.01 || z.melodisch, jetzt);
      }
    }
  }

  /** Der Strich des Abspielkopfs, im Lauf in jedem Bild: Er wandert von selbst und wird nur nachgestellt. */
  let kopfSchrittGanz = null;
  function zeichneKopf() {
    const sichtbar = !!rolle && Number.isFinite(kopfSchritt) && kopfSchritt >= seitenStart && kopfSchritt < Math.min(rolle.schritte, seitenStart + seitenBreite);
    zeige(lauf, sichtbar);
    if (sichtbar) { laufKopf.setze((kopfSchritt - seitenStart) * schrittPx); maler.perlt(kopfSchritt); } else laufKopf.halte();
    const schritt = Number.isFinite(kopfSchritt) ? Math.floor(kopfSchritt) : -1;
    if (schritt !== kopfSchrittGanz) { kopfSchrittGanz = schritt; wurzel.dataset.kopf = String(schritt); }
    karte.lauf(kopfSchritt);
  }
  /**
   * Mitlaufen: Steht der Kopf auf einer anderen Seite als der gezeigten, blättert das Rack auf seine Seite; nie
   * während einer Geste, eines offenen Entwurfs, einer Speicherung oder eines gehaltenen Vorhörtons — die Seite unter
   * der Hand bleibt stehen. Der Schalter wird erst gefragt, wenn der Kopf die Seite verlässt. Wer im Lauf selbst
   * blättert, bleibt dort, bis der Kopf die gezeigte Seite erreicht, der Lauf endet oder der Schalter fällt.
   */
  let vonHand = false;
  /** Der Anfang der letzten Seite: Sie ist immer voll, damit die Schritte beim Blättern nicht breiter werden. */
  const letzterStart = () => Math.max(0, Math.ceil(rolle.schritte / 16) * 16 - seitenBreite);
  const seiteVon = s => Math.max(0, Math.min(letzterStart(), Math.floor(s / seitenBreite) * seitenBreite));
  const imBild = s => Number.isFinite(s) && s >= seitenStart && s < seitenStart + seitenBreite;
  function folgeKopf() {
    if (!Number.isFinite(kopfSchritt)) vonHand = false;
    if (!rolle || !Number.isFinite(kopfSchritt) || kopfSchritt < 0 || kopfSchritt >= rolle.schritte) return;
    if (imBild(kopfSchritt)) { vonHand = false; return; }
    // Eine Taktwahl im Bild hält den Ausschnitt fest: Sie soll im Lauf nicht unter der Hand wegblättern.
    if (geste || pending || vorschau || tastenton || takte.haelt()) return;
    if (!mitlaufen()) { vonHand = false; return; }
    if (vonHand) return;
    seitenStart = seiteVon(kopfSchritt); seiteWechseln();
  }
  /** Zoom: `schritte` im Bild, auf die nächste Stufe gerundet; `null` heißt wieder von selbst. Der Schritt `halt` bleibt im
   * Bild, ohne ihn der Kopf, sonst der Anfang der Seite. `lage` legt ihn fest: 0 an den linken Rand, 1 an den rechten;
   * ohne sie rastet die Seite auf ihr eigenes Vielfaches (acht Takte beginnen bei 1, 9, 17 …). */
  function zoome(schritte, halt = null, lage = null) {
    if (!rolle || geste || pending || tastenton) return;
    const laenge = Math.ceil(rolle.schritte), takte = schritte === null ? null : ausschnittStufe(schritte, laenge);
    const neu = takte === null || takte * 16 === selbstBreite ? null : takte;
    if (neu === ausschnitt) return;
    ausschnitt = neu;
    try { if (neu) globalThis.localStorage?.setItem(AUSSCHNITT_SCHLUESSEL, String(neu)); else globalThis.localStorage?.removeItem(AUSSCHNITT_SCHLUESSEL); } catch {  }
    const fest = halt ?? (imBild(kopfSchritt) ? kopfSchritt : seitenStart), von = seitenStart, bis = Math.min(laenge, seitenStart + seitenBreite);
    seitenBreite = neu ? neu * 16 : selbstBreite;
    let start = lage === null ? seiteVon(fest) : fest - lage * seitenBreite;
    if (lage === null && seitenBreite >= bis - von) start = Math.max(bis - seitenBreite, Math.min(von, start));
    seitenStart = Math.max(0, Math.min(letzterStart(), Math.round(start / 16) * 16));
    seiteWechseln();
    vonHand = Number.isFinite(kopfSchritt) && !imBild(kopfSchritt);
  }
  // Strg + Rad zoomt um den Schritt unter dem Zeiger, wie in Rolle und Schnitt.
  let zoomRad = 0;
  viewport.addEventListener('wheel', e => {
    if (!(e.ctrlKey || e.metaKey) || !rolle) return;
    e.preventDefault();
    zoomRad += e.deltaY * (e.deltaMode === 1 ? 33 : 1);
    if (Math.abs(zoomRad) < 50) return;
    const hinaus = zoomRad > 0; zoomRad = 0;
    zoome(seitenBreite * (hinaus ? 2 : 0.5), trefferVon(e).schritt);
  }, {passive: false});
  const seite = delta => seiteZu(seitenStart + delta * seitenBreite);
  function seiteZu(start) {
    if (!rolle || geste || pending) return;
    const ziel = Math.max(0, Math.min(letzterStart(), start));
    vonHand = Number.isFinite(kopfSchritt);
    if (ziel === seitenStart) return;
    seitenStart = ziel; seiteWechseln();
  }
  /**
   * Der Griff steht sofort im Rack und sperrt nichts: `aendern` reiht die Teiländerung in den Schreibweg ein und
   * gibt dessen Sicht zurück. Scheitert später das Sichern, bindet der Editor den bestätigten Stand neu. Ein
   * unveränderter Griff liefert dieselbe Rolle zurück und schreibt nichts.
   */
  async function schreibe(neu) {
    if (!bedienbar() || !neu || neu === rolle) return;
    const basis = quelle;
    fehler = null; rolle = neu; vorschau = null; zeichneInhalt();
    try {
      const gelesen = await aendern(neu, basis);
      wartet = null; quelleSetzen(gelesen);
    } catch (e) {
      quelleSetzen(basis, true);
      fehler = e.status === 409 ? 'conflict' : 'error'; zeichneFeedback(); status(`${e.message} · Griff nicht übernommen.`);
    }
  }
  async function fahreVerlauf(tat) {
    if (!bedienbar() || !verlauf) return;
    gesperrt = true; pending = true; fehler = null; zeichneInhalt();
    try { const q = await verlauf(tat); pending = false; wartet = null; quelleSetzen(q, true); }
    catch (e) { pending = false; gesperrt = false; fehler = e.status === 409 ? 'conflict' : 'error'; zeichneInhalt(); status(e.message); }
  }
  function wartendeQuelle() {
    if (wartet && !gesperrt && !geste) { const q = wartet; wartet = null; quelleSetzen(q); }
  }
  function tonAn(s, pitch = s.pitch) { vorhoeren(pitch, true, s.index, s.id); wecke(); }
  function tonAus(z) {
    if (!z?.hoert) return;
    z.hoert = false; vorhoeren(z.ton ?? z.stimme.pitch, false, z.stimme.index, z.stimme.id);
  }

  // ── Gesten im Rasterfeld ──
  /** Reihe und Schritt unter dem Zeiger; `versatz` ist der Weg in die Zelle hinein. */
  function trefferVon(e) {
    const k = feld.getBoundingClientRect?.() ?? {left: 0, top: 0}, mass = k.width > 0 ? k.width / (sichtSpalten * schrittPx) : 1;
    const x = (e.clientX - k.left) / mass, y = (e.clientY - k.top) / mass;
    const nr = Math.max(0, Math.min(reihen.length - 1, lage.bei(y)));
    const spalte = Math.max(0, Math.min(sichtSpalten - 1, Math.floor(x / schrittPx)));
    return {nr, reihe: reihen[nr], schritt: seitenStart + spalte, versatz: x - spalte * schrittPx, mass};
  }
  function handZeigen(e, gross, klein = '') {
    if (hand.hidden) hand.hidden = false;
    if (hand.textContent !== `${gross}${klein}`) hand.replaceChildren(el('b', '', gross), ...(klein ? [el('span', '', klein)] : []));
    // Am rechten Rand steht das Schild links vom Zeiger; wie breit es wird, sagt die Zahl der Zeichen, ohne zu messen.
    if (e) { const links = e.clientX + 48 + 13 * gross.length > (globalThis.innerWidth || 4000); hand.style.transform = `translate(${e.clientX + (links ? -18 : 18)}px,${Math.max(4, e.clientY - 46)}px)${links ? ' translateX(-100%)' : ''}`; }
  }
  const handWeg = () => zeige(hand, false);
  /** Setzt oder löscht in einer Reihe: Tonspuren mit dem zuletzt benutzten Ton, Trommeln mit ihrem eigenen. */
  const zelleSetzen = (r, s, step, an) => {
    if (!istAcid(s)) {
      if (!s.tonspur) { const eine = an ? null : trommelNote(r, s, step); return eine ? entfernen(r, [eine.id]) : seqSchrittSetzen(r, s, step, an); }
      const da = seqSchrittZelle(r, s, step).raster;
      if (da && !an) weggeklickt.set(`${s.id}:${step}`, da.pitch);
      return seqSchrittSetzen(r, an ? {...s, lage: neuerTon(s, r, step)} : s, step, an);
    }
    // Gemalt wird nur auf freier Stelle: Wo ein Ton hineinklingt, legt kein Zug einen zweiten darüber.
    const {art} = acidZelle(r, s, step);
    return (art === 'note') === an || (an && art === 'halten') ? r : seqAcidSetzen(r, s, step, neuerTon(s));
  };
  /** Der Ton, der in diese Zelle hineinklingt, ohne in ihr zu beginnen: der Balken unter dem Zeiger. An Trommelzeilen gibt es
   * keinen, dort steht ein Schlag nur auf seinem Schritt. */
  const balkenNote = (r, s, step) => {
    if (istAcid(s)) { const c = acidZelle(r, s, step); return c.art === 'halten' ? c.note : null; }
    if (!s.tonspur) return null;
    const {raster, noten} = seqSchrittZelle(r, s, step);
    return raster || noten.some(n => n.schritt >= step) ? null : noten.at(-1) ?? null;
  };
  /**
   * Was ein Druck auf einen Balken trifft: Der erste wählt den Ton, seine Zelle ist dann sein Anfang; der zweite tut dort,
   * was ein Klick auf den Anfang tut. Liefert den Schritt des Griffs, oder `null`, wenn er nur gewählt hat.
   */
  function balkenGriff(s, step, e = null) {
    // An der Taste steht der gewählte Ton im Rahmen, auch wenn in seiner ersten gezeigten Zelle ein anderer beginnt.
    const gewaehlt = tonGewaehlt(), n = (e ? null : gewaehlt) ?? balkenNote(rolle, s, step), nochmal = !!n && n === gewaehlt;
    tonWahl = null;
    if (!n) return step;
    const anfang = Math.floor(n.schritt + 1e-9);
    if (nochmal) return anfang;
    if (!stimmeWaehlen(s)) return null;
    aktiv = {spur: s.id, schritt: Math.max(seitenStart, anfang)}; tonWahl = {id: n.id, ...aktiv}; zelleZeigen();
    const zahl = klangVon(n).length, text = `${zahl > 1 ? `${zahl} Töne` : notenName(n.pitch)} ab Takt ${seqStartpunktText(anfang)}`;
    status(`${s.name} · ${text} gewählt`, true);
    if (e) {
      viewport.focus({preventScroll: true}); handZeigen(e, text, istAcid(s) ? 'noch ein Klick löscht' : 'noch ein Klick öffnet die Noten');
      clearTimeout(tonUhr); tonUhr = setTimeout(() => { if (!geste) handWeg(); }, 1400); tonUhr?.unref?.();
    }
    return null;
  }
  /** Der eine Schlag, der in dieser Zelle einer Trommelzeile beginnt, auch wenn er länger ist als sie oder neben dem Raster
   * liegt: Enter und Klick schalten ihn aus, statt die Piano Roll zu öffnen. Mehrere in einer Zelle bleiben dort. */
  const trommelNote = (r, s, step) => {
    if (s.tonspur || istAcid(s)) return null;
    const {raster, noten} = seqSchrittZelle(r, s, step), hier = noten.filter(n => n.schritt >= step);
    return raster ?? (hier.length === 1 ? hier[0] : null);
  };
  /** Die Note, deren Anschlag diese Zelle zeigt. */
  const zellNote = (r, s, step) => {
    if (istAcid(s)) { const c = acidZelle(r, s, step); return c.art === 'note' ? c.note : null; }
    const c = seqSchrittZelle(r, s, step); return c.raster ?? c.noten.find(n => n.schritt >= step) ?? null;
  };
  feld.addEventListener('pointerdown', e => {
    if (!bedienbar()) return;
    if (e.button === 2) { wischen(e); return; }
    if (e.button !== 0) return;
    e.preventDefault(); getSelection()?.removeAllRanges(); zeige(schatten, false); druck = e;
  });
  ziehe(feld, {
    aktiv:bedienbar, einheit:1, schwelle:4,
    lies() {
      const e = druck; druck = null; if (!e) return null;
      const t = trefferVon(e), stimme = t.reihe?.stimme;
      if (!stimme) { if (t.reihe) return {art: 'gruppe', gruppe: t.reihe}; return null; }
      const schritt = e.altKey || e.shiftKey ? t.schritt : balkenGriff(stimme, t.schritt, e); if (schritt === null) return null;
      const note = zellNote(rolle, stimme, schritt), zelleHier = istAcid(stimme) ? null : seqSchrittZelle(rolle, stimme, schritt);
      if (e.altKey && !note) return null;
      if (!e.altKey && !e.shiftKey && zelleHier?.frei && !trommelNote(rolle, stimme, schritt)) { piano(stimme); return null; }
      // Die Auswahl ist Teil desselben erlaubten Starts. Der Editor prüft seine Wechselwache, bevor die eigene Geste
      // diese Wache sperrt.
      if (waehleStimme(stimme.index, stimme.id) === false) return null;
      geste = true; fehler = null; gewaehltId = stimme.id; aktiv = {spur: stimme.id, schritt};
      const art = e.altKey ? 'velocity' : e.shiftKey ? 'kopie' : 'malen', an = !note;
      const z = {rolle, neu: rolle, stimme, art, note, an, schritt, versatz: t.versatz + (t.schritt - schritt) * schrittPx, schrittPx, mass: t.mass, zuletzt: schritt, besucht: new Map(),
        hoert: art === 'malen' && an, ton: neuerTon(stimme, rolle, schritt), nr: t.nr, e};
      if (art === 'velocity') { z.besucht.set(schritt, note); handZeigen(e, String(note.velocity), 'Anschlag'); }
      if (art === 'kopie') handZeigen(e, stimme.name, 'auf eine andere Reihe ziehen');
      if (z.hoert) tonAn(stimme, z.ton);
      if (art === 'malen') {
        z.besucht.set(schritt, null); z.neu = zelleSetzen(rolle, stimme, schritt, an); vorschau = z.neu;
        if (!an && istAcid(stimme)) letzterTon.set(stimme.id, note.pitch);
      }
      zeichneInhalt(); return z;
    },
    bewege(z, dx, dy, e) {
      if (z.art === 'gruppe') return z;
      if (z.art === 'kopie') {
        const ziel = e ? trefferVon(e).reihe?.stimme ?? null : null;
        if (ziel?.id !== z.ziel?.id) { z.ziel = ziel; z.neu = ziel ? seqReiheKopieren(z.rolle, z.stimme, ziel) : z.rolle; }
        handZeigen(e, ziel && ziel.id !== z.stimme.id ? `auf ${ziel.name}` : z.stimme.name, ziel && ziel.id !== z.stimme.id ? `Reihe ${z.stimme.name}` : 'auf eine andere Reihe ziehen');
        return z;
      }
      const letzter = Math.min(Math.ceil(z.rolle.schritte), seitenStart + sichtSpalten) - 1;
      const schritt = Math.max(seitenStart, Math.min(letzter, z.schritt + Math.floor((z.versatz + dx / z.mass) / z.schrittPx)));
      const von = Math.min(z.zuletzt, schritt), bis = Math.max(z.zuletzt, schritt);
      if (z.art === 'velocity') {
        // Senkrecht der Wert; wer dabei weiterzieht, zeichnet den Verlauf über die Noten der Reihe.
        const v = Math.max(1, Math.min(127, z.note.velocity - dy));
        for (let s = von; s <= bis; s++) {
          const n = zellNote(z.rolle, z.stimme, s); if (!n || Math.floor(n.schritt) !== s) continue;
          if (s === schritt || !z.besucht.has(s)) { z.besucht.set(s, n); z.neu = velocitySetzen(z.neu, n.id, v); }
        }
        z.zuletzt = schritt; handZeigen(e, String(v), v >= 120 ? 'Akzent' : v <= LEISE_BIS ? 'leise' : 'Anschlag'); return z;
      }
      for (let s = von; s <= bis; s++) if (!z.besucht.has(s)) { z.besucht.set(s, null); z.neu = zelleSetzen(z.neu, z.stimme, s, z.an); }
      z.zuletzt = schritt; return z;
    },
    vorschau(z, laeuft, info) {
      if (z.art === 'gruppe') return;
      if (info.abgebrochen) { tonAus(z); vorschau = null; geste = false; handWeg(); zeichneInhalt(); wartendeQuelle(); return; }
      vorschau = z.neu === z.rolle ? null : z.neu;
      zeichneInhalt();
      if (z.art === 'velocity') status(`${z.stimme.name} · Anschlag ${z.neu.noten.find(n => n.id === z.note.id).velocity}`, true);
    },
    ablegen(z) {
      if (z.art === 'gruppe') { geraetStand?.umschalten?.(z.gruppe.geraet); gruppeGeschaltet(z.gruppe.geraet.id); return; }
      tonAus(z); geste = false; vorschau = null; handWeg();
      viewport.focus({preventScroll:true});
      void schreibe(z.neu);
      zeichneInhalt(); wartendeQuelle();
    },
  });
  /** Rechtsziehen löscht, was unter dem Zeiger liegt, über alle Reihen hinweg; ein Griff, ein Schritt im Verlauf. */
  function wischen(e) {
    e.preventDefault();
    const start = trefferVon(e), basis = rolle; if (!start.reihe?.stimme) return;
    const zeiger = e.pointerId, ende = new AbortController(), option = {signal: ende.signal};
    let neu = basis, zuletzt = start;
    geste = true; fehler = null; zeige(schatten, false); wurzel.dataset.wischt = 'true';
    const loesche = t => {
      const von = Math.min(zuletzt.schritt, t.schritt), bis = Math.max(zuletzt.schritt, t.schritt);
      if (t.reihe?.stimme) for (let s = von; s <= bis; s++) neu = seqZelleLoeschen(neu, t.reihe.stimme, s);
      zuletzt = t; vorschau = neu === basis ? null : neu; zeichneInhalt();
    };
    loesche(start);
    try { feld.setPointerCapture?.(zeiger); } catch { /* Der Zeiger ist schon weg. */ }
    const schluss = uebernehmen => {
      ende.abort(); geste = false; vorschau = null; delete wurzel.dataset.wischt;
      try { feld.releasePointerCapture?.(zeiger); } catch { /* schon frei */ }
      if (uebernehmen) void schreibe(neu);
      zeichneInhalt(); wartendeQuelle();
    };
    document.addEventListener('pointermove', ev => { if (ev.pointerId === zeiger) loesche(trefferVon(ev)); }, option);
    document.addEventListener('pointerup', ev => { if (ev.pointerId === zeiger) schluss(true); }, option);
    document.addEventListener('pointercancel', () => schluss(false), option);
    document.addEventListener('keydown', ev => { if (ev.key === 'Escape') { ev.preventDefault(); schluss(false); } }, {capture: true, signal: ende.signal});
    window.addEventListener('blur', () => schluss(false), option);
  }
  feld.addEventListener('contextmenu', e => e.preventDefault());
  // Rechtsklick auf den Zeilenkopf öffnet das Menü der Zeile, dasselbe wie das Zeichen an ihrem Ende.
  koerper.addEventListener('contextmenu', e => { [...zeilen.values()].find(z => z.zeile.contains?.(e.target))?.menue?.click(); });
  /** Das Schild am Zeiger: über der Zeile, unter dem Lineal darunter, und nie über den Rand des Rasters hinaus. */
  function schildZeigen(wert, nr, spalte) {
    if (schild.textContent !== wert) schild.textContent = wert;
    zeige(schild, !!wert); if (!wert) return;
    const x = (spalte + 0.5) * schrittPx, rechts = sichtSpalten * schrittPx - x;
    merkmal(schild, 'seite', lage.oben[nr] - masse().oben < SCHILD_PX ? 'unten' : 'oben'); merkmal(schild, 'rand', x < SCHILD_HALB_PX ? 'links' : rechts < SCHILD_HALB_PX ? 'rechts' : '');
  }
  // Unter dem Zeiger: die Note, die ein Klick setzen würde, an genau ihrer Stelle; über einer Note ihr Wert.
  let schattenMarke = '';
  feld.addEventListener('pointermove', e => {
    if (!rolle || geste || gesperrt || e.buttons) return;
    const t = trefferVon(e), marke = t.reihe?.stimme ? `${t.nr}|${t.schritt}|${schrittPx}` : '';
    if (marke === schattenMarke && !schatten.hidden) return;
    schattenMarke = marke; zeige(schatten, !!marke); if (!marke) { feld.title = ''; return; }
    schatten.style.transform = `translate(${(t.schritt - seitenStart) * schrittPx}px,${lage.oben[t.nr]}px)`; schatten.style.height = `${lage.hoch(t.nr)}px`;
    schatten.style.setProperty('--seq-step-farbe', `var(--${notenFarbe(farbeVon(t.reihe.stimme, t.reihe.geraet))})`);
    const s = t.reihe.stimme, b = zellBild(s.id, t.schritt), belegt = !!b && (b.an || b.frei || b.halt), pitch = belegt ? null : neuerTon(s, rolle, t.schritt);
    schatten.dataset.belegt = String(belegt);
    if (!belegt) {
      const noten = notenJeSpur(rolle.noten, s.id), l = neueLage(noten, {schritt: t.schritt, dauer: istAcid(s) ? 0.5 : 1, pitch, velocity: 100},
        {start: seitenStart, spalten: sichtSpalten, breite: schrittPx, h: lage.hoch(t.nr), melodisch: istMelodisch(t.reihe, noten)});
      for (const [name, wert] of [['--l-x', l.x - (t.schritt - seitenStart) * schrittPx], ['--l-y', l.y], ['--l-b', l.b], ['--l-h', l.h]]) schatten.style.setProperty(name, `${wert.toFixed(1)}px`);
    }
    schildZeigen(b?.velocity ? [b.ton, b.velocity].filter(Boolean).join(' · ') : b?.noten.length ? `${notenName(b.noten[0].pitch)} · ${b.noten[0].velocity}`
      : tonJa(t.reihe) ? notenName(pitch) : '', t.nr, t.schritt - seitenStart);
  });
  feld.addEventListener('pointerleave', () => { schattenMarke = ''; zeige(schatten, false); });

  // ── Gesten im Zeilenkopf ──
  /** Die Zeile (Spur oder Gerät), zu der ein Kopfelement gehört. */
  const zeileVon = e => { const d = e?.dataset ?? {}; return zeilen.get(d.gruppe ? `gruppe:${d.gruppe}` : d.spur) ?? null; };
  koerper.addEventListener('pointerdown', e => {
    if (e.button !== 0 || !bedienbar() || !e.target.closest('.seq-step-hoeren,.seq-step-pegel')) return;
    e.preventDefault(); getSelection()?.removeAllRanges(); druck = e;
  });
  ziehe(koerper, {
    aktiv:bedienbar, einheit:1, schwelle:2,
    lies() {
      const e = druck; druck = null; if (!e) return null;
      const ziel = e.target.closest('.seq-step-hoeren,.seq-step-pegel'), zeile = zeileVon(ziel); if (!zeile) return null;
      if (ziel.className.split(' ').includes('seq-step-pegel')) {
        geste = true; const db = pegel.wert(zeile.ids); handZeigen(e, pegelText(db), zeile.titel);
        return {art: 'pegel', zeile, db, anteil: pegelAnteil(db), dx: 0, bewegt: false};
      }
      const stimme = stimmeVon(ziel.dataset.spur); if (!stimme) return null;
      if (waehleStimme(stimme.index, stimme.id) === false) return null;
      geste = true; fehler = null; gewaehltId = stimme.id;
      const ton = neuerTon(stimme); tonAn(stimme, ton); zeichneInhalt();
      return {art: 'hoeren', stimme, ton, hoert: true};
    },
    bewege(z, dx, dy, e) {
      if (z.art !== 'pegel') return z;
      z.bewegt = true; z.db = pegelAusAnteil(Math.max(0, Math.min(1, z.anteil += (dx - z.dx) / (pegelPx * (e?.shiftKey ? 20 : 2))))); z.dx = dx;
      if (!e?.shiftKey && Math.abs(z.db) < 0.4) z.db = 0;
      pegel.setzen(z.zeile.ids, z.zeile.titel, z.db, false); handZeigen(e, pegelText(z.db), z.zeile.titel); return z;
    },
    vorschau(z, laeuft, info) {
      if (!info.abgebrochen) return;
      tonAus(z); geste = false; handWeg();
      if (z.art === 'pegel' && z.bewegt) pegel.abbrechen(z.zeile.ids);
      zeichneInhalt(); wartendeQuelle();
    },
    ablegen(z) {
      tonAus(z); geste = false; handWeg();
      if (z.art === 'pegel' && z.bewegt) pegel.setzen(z.zeile.ids, z.zeile.titel, z.db, true);
      zeichneInhalt(); wartendeQuelle();
    },
  });
  // ── Wischen über M und S
  /** Auf M oder S drücken und über die Zeilen ziehen: Alles zwischen der ersten Zeile und dem Zeiger bekommt, was die erste
   * bekommt; zurückziehen nimmt es wieder. Solange der Zeiger die erste Zeile nicht verlässt, bleibt es der gewohnte Klick. */
  let wisch = null, klickSchlucken = false;
  const WISCH_WORT = {stumm: ['wieder zu hören', 'stumm'], solo: ['nicht mehr allein', 'allein zu hören']};
  /** Die Zeile unter dem Zeiger, nie eine, die unter dem Rand des Rollfensters liegt. */
  function wischReihe(e) {
    const m = masse(), {nr} = trefferVon(e); if (!(m.hoehe > 0)) return nr;
    const erste = lage.bei(m.oben), letzte = lage.bei(m.oben + m.hoehe - LINEAL_PX - verdeckt() - 1);
    return Math.max(0, Math.min(reihen.length - 1, Math.max(erste, Math.min(letzte, nr))));
  }
  function wischBis(nr, e) {
    const w = wisch; if (nr === w.nr) return;
    w.nr = nr; w.gewischt = geste = true;
    const teil = reihen.slice(Math.min(w.start, nr), Math.max(w.start, nr) + 1);
    w.ids = [...new Set(teil.flatMap(reiheIds))]; w.name = teil.length > 1 ? `${w.ids.length} Spuren` : reiheTitel(teil[0]);
    pegel.wischen(w.art, w.ids, w.an); handZeigen(e, w.name, WISCH_WORT[w.art][Number(w.an)]);
  }
  /** Loslassen schreibt, auch wenn der Browser den Zeiger wegnimmt: Zu hören ist es ja schon. Nur Escape verwirft. */
  function wischEnde(gilt) {
    const w = wisch; if (!w) return;
    wisch = null; w.hoerer.abort(); if (!w.gewischt) return;
    // Der Klick, den der Browser gleich noch schickt, schaltete die letzte Zeile zurück.
    klickSchlucken = true; setTimeout(() => { klickSchlucken = false; }, 0);
    geste = false; handWeg(); pegel.wischen(w.art, gilt ? w.ids : [], w.an, w.name, true);
    zeichneInhalt(); wartendeQuelle();
  }
  koerper.addEventListener('pointerdown', e => {
    if (e.button !== 0 || e.ctrlKey || e.altKey || wisch || !bedienbar()) return;
    const k = e.target.closest('.seq-step-stumm,.seq-step-solo'), z = zeileVon(k); if (!z) return;
    const art = k.className.split(' ').includes('seq-step-solo') ? 'solo' : 'stumm', start = nummerVon(z), hoerer = new AbortController();
    wisch = {art, an: !pegel[art](z.ids), start, nr: start, ids: [], name: '', gewischt: false, hoerer};
    const am = {signal: hoerer.signal, capture: true}, meiner = x => x.pointerId === e.pointerId;
    document.addEventListener('pointermove', x => { if (!meiner(x)) return; if (x.buttons === 0) wischEnde(true); else wischBis(wischReihe(x), x); }, am);
    for (const ende of ['pointerup', 'pointercancel']) document.addEventListener(ende, x => { if (meiner(x)) wischEnde(true); }, am);
    document.addEventListener('keydown', x => { if (x.key === 'Escape' && wisch?.gewischt) { x.preventDefault(); x.stopPropagation(); wischEnde(false); } }, am);
    for (const fort of ['blur', 'pagehide']) window.addEventListener(fort, () => wischEnde(true), {signal: hoerer.signal});
  });
  // Das Rad über dem Zeilenkopf stellt den Pegel; gesichert wird, wenn das Rad steht.
  let radRest = null;
  const pegelStufe = (z, delta, e) => {
    if (radRest && radRest.zeile.titel !== z.titel) radRest.jetzt();
    const jetzigen = pegel.wert(z.ids), db = Math.max(PEGEL_MIN, Math.min(PEGEL_MAX, Math.round((Math.max(jetzigen, delta > 0 ? -48 : PEGEL_MIN) + delta) * 10) / 10));
    pegel.setzen(z.ids, z.titel, db <= -48 && delta < 0 ? PEGEL_MIN : db, false); handZeigen(e, pegelText(pegel.wert(z.ids)), z.titel);
    clearTimeout(radRest?.uhr);
    const jetzt = () => { clearTimeout(radRest?.uhr); radRest = null; pegel.setzen(z.ids, z.titel, pegel.wert(z.ids), true); handWeg(); };
    radRest = {zeile: z, jetzt, uhr: setTimeout(jetzt, 420)};
  };
  const pegelweg = erstelleRadweg();
  koerper.addEventListener('wheel', e => {
    const z = [...zeilen.values()].find(x => x.zeile.contains?.(e.target));
    if (!pegel || !z || !rolle || gesperrt || !stelltMitRad(e) || !e.target.closest('.seq-step-pegel')) return;
    // Sonst zoomte dasselbe Rad auch noch das Raster dahinter.
    e.preventDefault(); e.stopPropagation();
    const schritte = pegelweg(e, z); if (schritte) pegelStufe(z, schritte * (e.shiftKey ? FEIN : 1), e);
  }, {passive: false});
  /** Die Maus wählt eine Spur mit dem Drücken auf ihren Namen. Der Klick, der danach noch kommt, tut nichts mehr. */
  let gedrueckt = null;
  koerper.addEventListener('pointerdown', e => {
    gedrueckt = null;
    if (e.button !== 0 || e.pointerType !== 'mouse' || e.ctrlKey || e.altKey || e.shiftKey || !bedienbar()) return;
    const s = stimmeVon(e.target.closest?.('.seq-step-name')?.dataset.spur);
    if (s && s.id !== gewaehltId && stimmeWaehlen(s)) gedrueckt = s.id;
  });
  koerper.addEventListener('click', e => {
    if (klickSchlucken) { klickSchlucken = false; return; }
    if (!bedienbar()) return;
    const ziel = e.target.closest('.seq-step-name,.seq-step-piano,.seq-step-stumm,.seq-step-solo'), z = zeileVon(ziel); if (!z) return;
    const klassen = ziel.className.split(' ');
    if (klassen.includes('seq-step-stumm')) { pegel.stummSchalten(z.ids, z.titel); return; }
    if (klassen.includes('seq-step-solo')) { pegel.soloSchalten(z.ids, z.titel, e.ctrlKey || e.altKey); return; }
    const s = stimmeVon(ziel.dataset.spur), schon = e.detail > 0 && s?.id === gedrueckt; gedrueckt = null; if (!s) return;
    if (klassen.includes('seq-step-piano')) piano(s); else if (!schon) stimmeWaehlen(s);
  });
  koerper.addEventListener('dblclick', e => {
    const p = zeileVon(e.target.closest('.seq-step-pegel')); if (p && bedienbar()) { pegel.setzen(p.ids, p.titel, 0, true); return; }
    const s = stimmeVon(e.target.closest('.seq-step-name')?.dataset.spur); if (s && bedienbar()) piano(s);
  });

  /** Rollt die Reihe `nr` ins Bild, nur so weit wie nötig. */
  function rolleZu(nr) {
    const m = masse(), hoehe = m.hoehe || 400, oben = lage.oben[nr], unten = lage.oben[nr + 1] + LINEAL_PX + verdeckt();
    const rollZiel = oben < m.oben ? oben : unten > m.oben + hoehe ? unten - hoehe : null;
    if (rollZiel === null) return;
    // Erst wächst das Feld, dann wird gerollt: Sonst hielte der Browser am alten Ende an, und eine neue letzte Spur bliebe darunter.
    feld.style.height = `${lage.ende}px`;
    viewport.scrollTop = rollZiel; if (mass) mass.oben = viewport.scrollTop;
  }
  /** Die Reihe `nr` ins Bild rollen und bauen. */
  function reiheZeigen(nr) {
    rolleZu(nr);
    if (!rowWindow || nr < rowWindow.start || nr >= rowWindow.end
        || seqRowWindow(lage, masse().oben, masse().hoehe || 400, rowWindow) !== rowWindow) zeilenFolgen();
  }
  /** Die Reihe der gewählten Spur; ist ihr Gerät zugeklappt, dessen Kopf. */
  const gewaehlteReihe = () => reihen.findIndex(r => r.art === 'spur' ? r.stimme.id === gewaehltId : stecktIn(r));
  function gewaehlteZeigen() { herholen = false; const nr = gewaehlteReihe(); if (nr >= 0) reiheZeigen(nr); }
  /** Tasten im Zeilenkopf: ↑ ↓ dieselbe Taste der Nachbarzeile, ← → durch den Kopf, am Pegel der Wert. */
  function kopfTaste(e, z) {
    const griffe = z.griffe.filter(k => !k.hidden), griff = griffe.findIndex(k => k === e.target || k.contains?.(e.target)); if (griff < 0) return false;
    if (z.regler && e.target === z.regler && ['ArrowLeft', 'ArrowRight', '+', '-'].includes(e.key)) {
      pegelStufe(z, (['ArrowRight', '+'].includes(e.key) ? 1 : -1) * (e.shiftKey ? FEIN : 1), null); return true;
    }
    if (e.key === 'ArrowRight' && griff === griffe.length - 1 && !z.gruppe) { aktiv = {spur: z.reihe.stimme.id, schritt: seitenStart}; zelleZeigen(); feld.focus({preventScroll: true}); return true; }
    if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') { griffe[Math.max(0, Math.min(griffe.length - 1, griff + (e.key === 'ArrowRight' ? 1 : -1)))].focus({preventScroll: true}); return true; }
    if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') return false;
    const nr = nummerVon(z) + (e.key === 'ArrowDown' ? 1 : -1); if (!reihen[nr]) return true;
    reiheZeigen(nr);
    // Dasselbe Zeichen wie hier, wo es das gibt; sonst das an derselben Stelle.
    const dort = zeilen.get(reiheSchluessel(reihen[nr]))?.griffe.filter(k => !k.hidden) ?? [];
    (dort.find(k => k.className === griffe[griff].className) ?? dort[Math.min(griff, dort.length - 1)])?.focus({preventScroll: true});
    return true;
  }
  viewport.addEventListener('keydown', e => {
    if (e.target.closest('input,select,textarea,[contenteditable]')) return;
    if (!bedienbar()) return;
    const verbraucht = () => { e.preventDefault(); e.stopImmediatePropagation(); };
    if ((e.ctrlKey || e.metaKey) && ['z', 'y'].includes(e.key.toLowerCase())) {
      verbraucht(); void fahreVerlauf(e.key.toLowerCase() === 'y' || e.shiftKey ? 'wiederholen' : 'rueckgaengig'); return;
    }
    if (takte.strgTaste(e)) { verbraucht(); return; }
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    if (takte.taste(e, !!e.target.closest('.seq-step-feld'))) { verbraucht(); return; }
    const hoeren = e.target.closest('.seq-step-hoeren');
    if (hoeren && [' ', 'Enter'].includes(e.key)) {
      e.preventDefault(); if (e.repeat || tastenton) return;
      const s = stimmeVon(hoeren.dataset.spur); if (!s) return;
      const controller = new AbortController(); tastenton = {stimme:s, ton:neuerTon(s), hoert:true};
      tonAn(s, tastenton.ton);
      const ende = event => {
        if (event.type === 'keyup' && event.key !== e.key) return;
        if (event.type === 'keydown' && event.key !== 'Escape') return;
        if (event.type === 'keydown') event.preventDefault();
        tonAus(tastenton); tastenton = null; controller.abort();
      };
      document.addEventListener('keyup', ende, {signal:controller.signal});
      document.addEventListener('keydown', ende, {capture:true, signal:controller.signal});
      for (const art of ['blur', 'pagehide']) window.addEventListener(art, ende, {signal:controller.signal});
      return;
    }
    const kopfZeile = [...zeilen.values()].find(z => z.kopf.contains?.(e.target));
    if (kopfZeile) { if (kopfTaste(e, kopfZeile)) verbraucht(); return; }
    const imFeld = !!e.target.closest('.seq-step-feld'), s = stimmeVon(aktiv.spur); if (!s) return;
    const pfeil = ['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'].includes(e.key);
    // Nach einem Mausgriff liegt der Fokus am Rollfenster (die Leertaste startet dort weiter das Studio): Ein Pfeil führt
    // von da in das Rasterfeld, auf die zuletzt berührte Zelle.
    if (!imFeld && !pfeil && !(tonGewaehlt() && ['Enter', 'Delete', 'Backspace'].includes(e.key))) return;
    const step = aktiv.schritt;
    // Nur Enter: Die Leertaste startet und hält an, auch von hier aus.
    if (e.key === 'Enter') {
      verbraucht(); if (e.repeat) return;
      // Der gewählte Ton kann auf einer früheren Seite beginnen: Gegriffen wird an seinem Anfang.
      const hier = balkenGriff(s, step); if (hier === null) return;
      const eine = trommelNote(rolle, s, hier);
      if (!eine && !istAcid(s) && seqSchrittZelle(rolle, s, hier).frei) { piano(s); return; }
      if (!stimmeWaehlen(s)) return;
      const da = istAcid(s) ? acidZelle(rolle, s, hier).art === 'note' : !!(eine ?? seqSchrittZelle(rolle, s, hier).raster);
      void schreibe(zelleSetzen(rolle, s, hier, !da)); return;
    }
    if (e.key === 'Delete' || e.key === 'Backspace') {
      // Steht ein Ton im Rahmen, geht genau er, nie ein anderer, der nur in derselben Zelle beginnt.
      const ton = tonGewaehlt(); verbraucht(); void schreibe(ton ? entfernen(rolle, klangVon(ton).map(n => n.id)) : seqZelleLoeschen(rolle, s, step)); return;
    }
    if (e.key.toLowerCase() === 'x' || e.key.toLowerCase() === 'l') {
      // X schaltet den Akzent (gesetzt 127, gelöst 100), L die leise Stufe (60).
      verbraucht();
      const n = zellNote(rolle, s, step);
      if (n) void schreibe(velocitySetzen(rolle, n.id, e.key.toLowerCase() === 'x' ? akzentUmgeschaltet(n.velocity) : n.velocity <= LEISE_BIS ? 100 : 60));
      return;
    }
    if (e.key === '+' || e.key === '-') { verbraucht(); zoome(seitenBreite * (e.key === '-' ? 2 : 0.5), step); return; }
    if (!pfeil) return;
    verbraucht();
    if (!imFeld) { zelleZeigen(); feld.focus({preventScroll: true}); return; }
    if (e.shiftKey && ['ArrowUp', 'ArrowDown'].includes(e.key)) {
      const n = zellNote(rolle, s, step);
      if (n) void schreibe(velocitySetzen(rolle, n.id, n.velocity + (e.key === 'ArrowUp' ? 1 : -1)));
      return;
    }
    if (e.key === 'ArrowLeft' && step === seitenStart) {
      if (seitenStart > 0) { aktiv.schritt = step - 1; seite(-1); aktiv.schritt = Math.min(step - 1, seitenStart + sichtSpalten - 1); zelleZeigen(); }
      else { reiheZeigen(reihen.indexOf(reiheVon(s.id))); zeilen.get(s.id)?.griffe.at(-1).focus({preventScroll: true}); }
      return;
    }
    if (e.key === 'ArrowRight' && step === seitenStart + sichtSpalten - 1 && step + 1 < rolle.schritte) { seite(1); aktiv.schritt = Math.max(seitenStart, Math.min(step + 1, seitenStart + sichtSpalten - 1)); zelleZeigen(); return; }
    // Gewandert wird über die gezeigten Spuren; Gruppenköpfe und eingeklappte Spuren zählen nicht.
    const sicht = reihen.filter(x => x.art === 'spur'), hier = sicht.findIndex(x => x.stimme.id === s.id);
    const ziel = sicht[Math.max(0, Math.min(sicht.length - 1, hier + (e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0)))]; if (!ziel) return;
    aktiv = {spur: ziel.stimme.id, schritt: Math.max(seitenStart, Math.min(Math.ceil(rolle.schritte) - 1, seitenStart + sichtSpalten - 1,
      step + (e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0)))};
    reiheZeigen(reihen.indexOf(ziel)); zelleZeigen();
  }, true);
  viewport.addEventListener('dragstart', e => e.preventDefault());
  // Alt + Rad ändert den Ton einer Tonspur; ohne Alt rollt das Rack. Kleine Touchpad-Wege sammeln sich nach derselben
  // Regel wie an den Drehknöpfen (`rad-regel.js`): Erst eine volle Raste rückt einen Halbton.
  const tonweg = erstelleRadweg();
  feld.addEventListener('wheel', e => {
    if (!e.altKey || !bedienbar()) return;
    const t = trefferVon(e), s = t.reihe?.stimme;
    if (!s || !istAcid(s)) return;
    e.preventDefault();
    const schritte = tonweg(e, `${s.id}|${t.schritt}`); if (!schritte) return;
    const neu = seqAcidTon(rolle, s, t.schritt, schritte);
    if (neu === rolle) return;
    const note = acidZelle(neu, s, t.schritt).note;
    if (note) { letzterTon.set(s.id, note.pitch); schildZeigen(`${notenName(note.pitch)} · ${note.velocity}`, t.nr, t.schritt - seitenStart); }
    void schreibe(neu);
  }, {passive: false});
  // Der Startpunkt: Ein Klick ins Lineal setzt ihn auf diesen Schritt; im Lauf springt dadurch nichts. Der
  // Doppelklick nimmt ihn zurück an den Anfang.
  lineal.addEventListener('click', e => {
    if (!rolle || e.button !== 0 || takte.gezogen() || !e.target.closest('.seq-step-zeiten')) return;
    const k = zeiten.getBoundingClientRect?.() ?? {left: 0}, breite = k.width > 0 ? k.width / sichtSpalten : schrittPx;
    const hier = seitenStart + Math.max(0, Math.min(sichtSpalten - 1, Math.floor((e.clientX - k.left) / breite)));
    takte.startGesetzt(hier); startpunktSetzen(hier);
  });
  lineal.addEventListener('dblclick', e => { if (rolle && !takte.gezogen() && e.target.closest('.seq-step-zeiten')) { takte.startGesetzt(null); startpunktSetzen(null); } });
  anfang.addEventListener('click', () => {
    // Der Knopf verschwindet mit dem Startpunkt; der Fokus geht an das Rack statt an <body>.
    const fokus = document.activeElement === anfang;
    startpunktSetzen(null);
    if (fokus) viewport.focus({preventScroll:true});
  });
  let startSchritt = null, startStand = '';
  /** Zeichnet nur bei Änderung: Der Editor reicht den Startpunkt in jedem Bild, darum folgt die Marke auch dem
   * Blättern ohne eigenen Aufruf. Die Breite einer Spalte rechnet das CSS (`--seq-step-breite`). */
  function zeichneStart() {
    const ende = rolle ? Math.min(rolle.schritte, seitenStart + seitenBreite) : 0;
    const sichtbar = startSchritt !== null && startSchritt >= seitenStart && startSchritt < ende;
    const neu = `${startSchritt}:${sichtbar ? startSchritt - seitenStart : '-'}`;
    if (neu === startStand) return;
    startStand = neu; karte.startpunkt(startSchritt);
    startKopf.hidden = startLinie.hidden = !sichtbar;
    if (sichtbar) for (const e of [startKopf, startLinie]) e.style.setProperty('--seq-step-start', String(startSchritt - seitenStart));
    anfang.hidden = startSchritt === null;
    anfang.setAttribute('aria-label', startSchritt === null ? 'Startpunkt am Anfang'
      : `Startpunkt Takt ${seqStartpunktText(startSchritt)} – zurück an den Anfang`);
  }

  function quelleSetzen(q, erzwingen = false) {
    if (!q) return;
    if (geste || pending || (vorschau && !erzwingen)) { wartet = q; return; }
    // Dieselbe Quelle noch einmal (Rückgabe des Griffs, dann die Bindung im nächsten Bild): nichts zu vergleichen.
    if (!erzwingen && q === quelle) return;
    const key = `${q.projekt}:${q.adresse}:${q.muster.id}`;
    // Die Signatur vergleicht Kennungen und die Listen des Stands selbst: Ein Stand wird nie verändert, nur ersetzt,
    // dieselbe Notenliste ist also derselbe Inhalt. Die Rolle wird geteilt: Jeder Griff baut eine neue
    // (`piano-roll.js` verändert keine).
    const gs = geraete() ?? null;
    halte(q, key !== adresse);
    const struktur = strukturVon(q, gs);
    const sig = [q.revision, q.trackId, q.muster.notes, q.muster.length, struktur];
    if (!erzwingen && key === adresse && signatur && sig.every((x, i) => i === 0 || x === signatur[i])) {
      // Nur gesichert oder am Klang gedreht: dieselben Noten, dieselbe Spur. Der nächste Griff schreibt gegen den neuen Stand, zu
      // malen ist nichts.
      if (sig[0] === signatur[0] || (!gesperrt && !fehler && !vorschau)) {
        quelle = q; rolle = q.rolle; signatur = sig; geraetStand = gs;
        for (const z of zeilen.values()) if (!z.gruppe) zeichneHinweis(z, z.reihe.stimme);
        if (fahrtenLesen()) fahrtenZeigen();
        return;
      }
    }
    const altStruktur = quelle && signatur ? signatur[4] : null;
    const changedSelection = gewaehltId !== q.trackId;
    const anderesStueck = !!quelle && (quelle.projekt !== q.projekt || quelle.adresse !== q.adresse) && struktur !== altStruktur;
    quelle = q; rolle = q.rolle; stimmen = seqSchrittStimmen(q); gewaehltId = q.trackId;
    geraetStand = gs; reihen = reihenBauen(gs); fahrtenLesen();
    if (key !== adresse || struktur !== altStruktur || reihen.length !== lage.anzahl) hoehenRechnen();
    // Eine andere Stimme allein baut das Rack nicht neu. Nur eine Zeile außerhalb wird gebaut.
    let ausserhalb = false;
    // Ein anderes Stück öffnet von oben, mit dem Kopf seines ersten Geräts.
    if (anderesStueck) { viewport.scrollTop = 0; if (mass) mass.oben = 0; }
    if (changedSelection || anderesStueck) {
      const row = gewaehlteReihe();
      ausserhalb = row >= 0 && (!rowWindow || row < rowWindow.start || row >= rowWindow.end);
      // Ihre Zeile steht danach ganz im Bild. Vor dem ersten Aufbau und im verborgenen Studio holt sie der Beobachter.
      if (row >= 0) { if (beobachtet && (!zeilen.size || !(masse().hoehe > 0))) herholen = true; else rolleZu(row); }
      if (aktiv.spur !== gewaehltId) aktiv = {spur: gewaehltId, schritt: aktiv.schritt};
    }
    if (erzwingen) { maler.vergiss(); zellMarke = ''; }
    gesperrt = false; fehler = null; vorschau = null; signatur = sig;
    if (key !== adresse) { takte.vergiss(); seitenStart = 0; kopfSchritt = null; lichter.clear(); glutKopf = null; weggeklickt.clear(); }
    seitenStart = Math.min(seitenStart, letzterStart());
    aktiv.schritt = Math.min(aktiv.schritt, Math.ceil(rolle.schritte) - 1);
    if (aktiv.schritt < seitenStart || aktiv.schritt >= seitenStart + seitenBreite) aktiv.schritt = seitenStart;
    if (ausserhalb || key !== adresse || struktur !== altStruktur || !zeilen.size) aufbauen(); else zeichneInhalt();
    adresse = key; zeichneKopf();
  }
  /** Geräte, Namen, Spuren und Klappzustand: Ändert sich davon etwas, baut das Rack seine Reihen neu. */
  function geraeteSignatur(gs) {
    return (gs?.liste ?? []).map(g => [g.id, g.name, g.art, (g.rollen ?? []).map(r => `${r.rolle}=${r.spur}`).join(','), !!gs.istZu?.(g)]);
  }
  const strukturVon = (q, gs) => JSON.stringify([q.rolle.schritte, q.spuren.map(s => [s.id, seqSchrittName(s), s.enabled,
    s.content?.instrument?.name, s.content?.instrument?.rootNote, s.content?.instrument?.noteMode]), geraeteSignatur(gs),
    nurSpielende && q.spuren.filter(s => gehalten.has(s.id) || neue.has(s.id)).map(s => s.id)]);
  /** Nach dem Auf- oder Zuklappen einer Gruppe: Reihen neu, Fokus zurück auf ihre Klappe. */
  function gruppeGeschaltet(id) {
    if (!quelle) return;
    const gs = geraete() ?? null;
    geraetStand = gs; reihen = reihenBauen(gs); hoehenRechnen();
    if (signatur) signatur = [...signatur.slice(0, 4), strukturVon(quelle, gs)];
    aufbauen();
    zeilen.get(`gruppe:${id}`)?.klappe.focus({preventScroll: true});
  }
  pegel?.abonniere?.(() => { if (rolle && rowWindow) { for (const z of zeilen.values()) zeichnePegel(z); male(); } });
  zeichneInhalt();
  return {quelle:quelleSetzen, zeichneStatus:zeichneFeedback, sperren(text) {gesperrt = true; zeichneInhalt(); status(text);}, zeichne:passeBreiteAn,
    /** `runde`: die wievielte Runde dieses Musters läuft (ab 0), `null` = unbekannt. */
    abspielkopf(schritt, runde = null) {kopfSchritt = schritt; kopfRunde = runde; folgeKopf(); zeichneKopf(); glutFolgen();},
    /** Der Startpunkt des gezeigten Musters in Sechzehnteln, `null` = am Anfang. */
    startpunkt(schritt) { startSchritt = Number.isFinite(schritt) && schritt >= 0 ? schritt : null; zeichneStart(); },
    /** Was in diesem Muster kreist: `{von, bis, klingt}` in Sechzehnteln, sonst `null`. Dazu die Wahl, die kreisen könnte. */
    kreis(stand) { if (klammer) { klammer.zeige(stand); karte.kreis(stand); takte.zeichne(); } },
    takteWahl:() => takte.wahl(),
    zustand:() => ({geste, pending, entwurf:!!vorschau,status:feedback()}),
    /** Strg + C, X, V und D für die gewählten Takte, wenn der Fokus anderswo im Studio liegt (auf der Musterkachel). */
    takteTaste:e => viewport.getClientRects?.().length !== 0 && takte.strgTaste(e),
    takteAblageVergessen:() => takte.vergissAblage(),
    /** Entf von außerhalb des Rasters, nach einem Knopfdreh: nimmt die gewählten Takte, sonst den gewählten Ton. */
    auswahlEntfernen() {
      if (!rolle || viewport.getClientRects?.().length === 0) return false;
      if (takte.entferne()) return true;
      const ton = tonGewaehlt(); if (!ton) return false;
      if (bedienbar()) void schreibe(entfernen(rolle, klangVon(ton).map(n => n.id)));
      return true;
    },
    /** Der erste gezeigte Schritt: Die Positionszeile folgt außerhalb des Laufs der Ansicht. */
    seitenStart:() => seitenStart,
    /** Was eine Zelle gerade zeigt (`an`, `frei`, `akzent`, `velocity`, `text` …), für Proben und Vorleser. */
    zelle:(spur, schritt) => zellBild(spur, schritt),
    /** Stellt die aktive Zelle des Rasterfelds (Tastatur, Vorlesen). */
    zeige(spur, schritt) { aktiv = {spur, schritt}; zelleZeigen(); },
    /** Die Lage einer Zelle im Fenster, damit eine Probe sie mit der echten Maus trifft. */
    zellort(spur, schritt) {
      const nr = reihen.findIndex(r => r.art === 'spur' && r.stimme.id === spur), k = feld.getBoundingClientRect?.() ?? {left: 0, top: 0};
      return nr < 0 ? null : {x: k.left + (schritt - seitenStart + 0.5) * schrittPx, y: k.top + (lage.oben[nr] + lage.oben[nr + 1]) / 2, nr};
    },
    leuchtet:() => [...lichter.values()].map(l => l.note.id),
    /** Holt die gewählte Zeile ins Bild, gleich wohin man gerollt hat. */
    zeigeGewaehlte() { if (quelle && !geste && !pending) gewaehlteZeigen(); },
    /** M und S der Tastatur: schaltet die gewählte Zeile und zeigt sie. Ist ihr Gerät zugeklappt, gilt es dem Gerät. */
    schalteGewaehlte(art) {
      if (!pegel || !bedienbar()) return false;
      const nr = gewaehlteReihe(), r = reihen[nr]; if (!r) return false;
      reiheZeigen(nr); pegel[art === 'solo' ? 'soloSchalten' : 'stummSchalten'](reiheIds(r), reiheTitel(r)); return true;
    },
  };
}
