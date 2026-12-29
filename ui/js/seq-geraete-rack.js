/**
 * Hades-Beatgeräte im Channel Rack: Gerätegruppen, ihr Menü und die Zellen der Gerätespuren.
 *
 * Ein Gerät ist eine Gruppe gewöhnlicher Studio-Spuren; seine Noten sind gewöhnliche Noten. Das Rack zeigt die
 * Gruppe als einklappbare Zeile vor ihrer ersten Spur.
 */
import { setzen, entfernen, notenName } from './piano-roll.js';
import { schritteZeit } from './piano-roll-quelle.js';
import { symbol, SYMBOL_DATEN } from './symbole.js';

/**
 * Das Bild je Gerät: jedes hat sein eigenes, damit man es in Raster, Dock und Fenster am Zeichen erkennt. Die
 * Trommelmaschinen teilen sich eine Front, darum entscheidet dort die Art. Ein Name, den `symbole.js` (noch) nicht
 * kennt, fällt auf das allgemeine Gerät.
 */
const BILD_JE_FRONT = {acid: 'geraetcharon', lethe: 'geraetlethe', styx: 'geraetstyx', elysion: 'geraetelysion', phlegethon: 'geraetphlegethon', thanatos: 'geraetthanatos', threnos: 'geraetthrenos', hekate: 'geraethekate', kokytos: 'geraetkokytos', tantalos: 'geraettantalos', empusa: 'geraetempusa'};
const BILD_JE_ART = {analogdrums: 'geraetkerberos', lightdrums: 'geraethypnos', strings: 'geraetklotho', brass: 'geraetmisenos',
  guitar: 'geraettisiphone', percussion: 'geraetasphodelos', keys: 'geraetelpenor'};
export const geraetBild = (front, art = null) => {
  const name = BILD_JE_ART[art] ?? BILD_JE_FRONT[front];
  return name && SYMBOL_DATEN[name] ? name : 'geraet';
};
/**
 * Die Front eines Geräts, wie der Katalog sie nennt: anders als `geraetFront` bleibt Lethe `lethe` — für das
 * Gerätebild in Menü und Rackgruppe. Ohne Katalog nach der Art.
 */
export function geraetKatalogFront(geraet, katalog = null) {
  const art = katalog?.geraetearten?.find(a => a.art === geraet?.art);
  return art?.front ?? ({acidbass: 'acid', monosynth: 'lethe', stringbass: 'tantalos', phasesynth: 'empusa'}[geraet?.art] ?? 'trommel');
}
/**
 * Die Farbe eines Geräts ist die seiner Familie, überall dieselbe: im Rack, im Dock, im Mixer, in den Kacheln der Muster.
 * Der Katalog zählt nur für eine Art, die hier fehlt.
 */
const FAMILIE_JE_ART = {analogdrums: 'familie-trommeln', lightdrums: 'familie-trommeln', clubdrums: 'familie-trommeln', acidbass: 'familie-acid',
  monosynth: 'familie-bass', stringbass: 'familie-bass', supersaw: 'familie-synth', wavetable: 'familie-synth', phasesynth: 'familie-synth', transitionfx: 'familie-uebergang', choir: 'familie-stimme',
  strings: 'familie-instrument', brass: 'familie-instrument', guitar: 'familie-instrument', percussion: 'familie-trommeln',
  keys: 'familie-instrument', tutti: 'familie-stimme', slicer: 'familie-stimme'};
/** Die Farbe einer Spur ohne Gerät, je Platz im Rack (`index % 8`): dieselben Familien wie die Geräte, der achte Platz ist grau. */
export const STIMMFARBEN = Object.freeze(['familie-trommeln', 'familie-bass', 'familie-uebergang', 'familie-acid', 'familie-synth', 'familie-stimme', 'familie-instrument', 'stimme-frei4']);
export const geraetFarbeVon = (art, katalog = null) => FAMILIE_JE_ART[art] ?? katalog?.geraetearten?.find(a => a.art === art)?.farbe ?? 'familie-synth';
/**
 * Der Ton, in dem eine Spur auf der Platte steht: der Bogen an den Knöpfen ihres Geräts. Raster, Übersicht, Kacheln,
 * Rolle, Mixer, Effekte und Ablauf fragen hier; darum hat eine Spur überall denselben.
 */
export const notenFarbe = farbe => farbe.startsWith('familie-') ? `${farbe}-bogen` : farbe;

/** Gemerkter Klappzustand je Projekt und Gerät, nur in diesem Browser. */
export const GRUPPEN_SCHLUESSEL = 'hades-seq-geraetegruppen';
const AKZENT_AB = 120, AKZENT = 127, GRUND = 100;

/** Die Geräte eines Besitzers aus `extensions.beatgeraete`. Unbekannte Felder bleiben, wie sie sind. */
export function geraeteListe(projekt, besitzer = 'global') {
  const liste = projekt?.extensions?.beatgeraete?.liste;
  return Array.isArray(liste) ? liste.filter(g => g && typeof g.id === 'string' && (g.besitzer ?? 'global') === besitzer) : [];
}

/** Spur → `{ geraet, rolle }` für alle Spuren, die zu einem Gerät gehören. */
export function spurGeraete(liste) {
  const karte = new Map();
  for (const geraet of liste) for (const r of geraet.rollen ?? []) if (r?.spur) karte.set(r.spur, {geraet, rolle: r.rolle});
  return karte;
}

/**
 * Trommel oder Ton (`acid`: Tonzellen, Gate, Gleiten) für das Rack: aus der Front im Katalog, sonst aus der
 * Art. Lethe ist im Rack ein Tongerät wie Charon.
 */
export function geraetFront(geraet, katalog = null) {
  const art = katalog?.geraetearten?.find(a => a.art === geraet?.art);
  const front = art?.front
    ?? (['acidbass', 'monosynth', 'supersaw', 'wavetable', 'stringbass', 'phasesynth'].includes(geraet?.art) ? 'acid' : 'trommel');
  // Lethe, Makaria, Styx, Threnos, Tantalos und die Instrumente sind im Rack Tongeräte wie Charon (Noten mit Tonhöhe und Gate),
  // Thanatos und das Schlagwerk Trommelgeräte.
  if (geraet?.art === 'percussion') return 'trommel';
  if (['lethe', 'elysion', 'phlegethon', 'styx', 'threnos', 'klangbank', 'hekate', 'kokytos', 'tantalos', 'empusa'].includes(front)) return 'acid';
  return front === 'thanatos' ? 'trommel' : front;
}

/** Trommelgruppen stehen nach dem Einsetzen zugeklappt, Charon offen. */
export function zuVorgabe(geraet, katalog = null) { return geraetFront(geraet, katalog) !== 'acid'; }

/**
 * Die Reihen des Racks: vor der ersten Spur eines Geräts sein Kopf, die Spuren einer zugeklappten Gruppe fehlen.
 * `istZu(geraet)` sagt den Klappzustand. Spuren ohne Gerät bleiben, wo sie sind.
 */
export function rackReihen(stimmen, liste, istZu = () => false) {
  const zuordnung = spurGeraete(liste), gesehen = new Map(), reihen = [], zahl = new Map();
  for (const s of stimmen) { const g = zuordnung.get(s.id)?.geraet.id; if (g) zahl.set(g, (zahl.get(g) ?? 0) + 1); }
  for (const stimme of stimmen) {
    const teil = zuordnung.get(stimme.id);
    if (!teil) { reihen.push({art: 'spur', stimme, geraet: null, rolle: null}); continue; }
    if (zahl.get(teil.geraet.id) === 1) { reihen.push({art: 'spur', stimme, geraet: teil.geraet, rolle: teil.rolle, allein: true}); continue; }
    let gruppe = gesehen.get(teil.geraet.id);
    if (!gruppe) {
      gruppe = {art: 'gruppe', geraet: teil.geraet, spuren: [], zu: !!istZu(teil.geraet)};
      gesehen.set(teil.geraet.id, gruppe); reihen.push(gruppe);
    }
    gruppe.spuren.push(stimme);
    if (!gruppe.zu) reihen.push({art: 'spur', stimme, geraet: teil.geraet, rolle: teil.rolle});
  }
  return reihen;
}

/**
 * Die Noten einer Spur nach Schritten, einmal je Notenliste gerechnet: `beginnt` (Schritt → Noten in Listenfolge),
 * `traegt` (Schritt → die erste Note der Liste, die über ihn hinwegläuft) und `folge` (nach Beginn sortiert). Eine
 * Notenliste wird nie verändert, jeder Griff liefert eine neue — der Speicher hängt an ihr.
 */
const notenIndex = new WeakMap();
function spurIndex(noten, trackId) {
  let index = notenIndex.get(noten);
  if (!index) {
    index = {spuren: new Map(), zellen: new Map()}; notenIndex.set(noten, index);
    for (const n of noten) { const l = index.spuren.get(n.trackId); if (l) l.push(n); else index.spuren.set(n.trackId, [n]); }
  }
  let zellen = index.zellen.get(trackId);
  if (!zellen) {
    const liste = index.spuren.get(trackId) ?? [], beginnt = new Map(), traegt = new Map();
    for (const n of liste) {
      const s = Math.floor(n.schritt + 1e-9), hier = beginnt.get(s);
      if (hier) hier.push(n); else beginnt.set(s, [n]);
      for (let t = Math.floor(n.schritt) + 1; n.schritt + n.dauer > t + 1e-9; t++) if (!traegt.has(t)) traegt.set(t, n);
    }
    zellen = {beginnt, traegt, folge: [...liste].sort((a, b) => a.schritt - b.schritt)};
    index.zellen.set(trackId, zellen);
  }
  return zellen;
}

/** Je Schritt der Seite die Zahl der Schläge der Gruppe. Zählt Noten, die dort beginnen. */
export function gruppenPunkte(rolle, spurIds, start, ende) {
  const zahl = new Array(Math.max(0, ende - start)).fill(0), noten = rolle?.noten ?? [];
  for (const id of new Set(spurIds)) {
    const {beginnt} = spurIndex(noten, id);
    for (let s = start; s < ende; s++) zahl[s - start] += beginnt.get(s)?.length ?? 0;
  }
  return zahl;
}

/** Akzent ist ein Anschlag ab 120. */
export const istAkzent = velocity => Number.isFinite(velocity) && velocity >= AKZENT_AB;
/** X schaltet den Akzent: gesetzt 127, gelöst 100. */
export const akzentUmgeschaltet = velocity => istAkzent(velocity) ? GRUND : AKZENT;

/**
 * Eine Charon-Zelle: eine Note beginnt hier (`note`, mit Ton und ob sie in die nächste gleitet), eine Note der Spur
 * läuft über diesen Schritt (`halten`), sonst `pause`.
 */
export function acidZelle(rolle, stimme, schritt) {
  const {beginnt, traegt, folge} = spurIndex(rolle?.noten ?? [], stimme.id), hier = beginnt.get(schritt);
  if (hier) {
    const note = hier[0];
    // Die nächste Note nach dieser, in der sortierten Folge halbierend gesucht.
    let von = 0, bis = folge.length;
    while (von < bis) { const m = (von + bis) >> 1; if (folge[m].schritt > note.schritt + 1e-9) bis = m; else von = m + 1; }
    const naechste = folge[von];
    return {art: 'note', note, noten: hier, ton: notenName(note.pitch), akzent: istAkzent(note.velocity),
      gleiten: !!naechste && note.schritt + note.dauer > naechste.schritt + 1e-9};
  }
  const haelt = traegt.get(schritt);
  return haelt ? {art: 'halten', note: haelt, noten: []} : {art: 'pause', note: null, noten: []};
}

/**
 * Klick auf eine Charon-Zelle: Beginnt hier eine Note, geht sie weg; sonst kommt der Ton `ton` mit der Länge eines
 * halben Schritts. Liefert eine neue Rolle; die alte bleibt unberührt.
 */
export function seqAcidSetzen(rolle, stimme, schritt, ton) {
  if (!stimme || !Number.isInteger(schritt) || schritt < 0 || schritt >= rolle.schritte) return rolle;
  const zelle = acidZelle(rolle, stimme, schritt);
  if (zelle.art === 'note') return entfernen(rolle, zelle.noten.map(n => n.id));
  const neu = setzen({...rolle, trackId: stimme.id}, schritt, ton, 1, GRUND);
  if (neu === rolle || neu.noten.length === rolle.noten.length) return rolle;
  const n = {...neu.noten.at(-1), dauer: 0.5};
  n.original = {id: n.id, trackId: stimme.id, start: schritteZeit(schritt, rolle.ppq), duration: schritteZeit(0.5, rolle.ppq),
    pitch: n.pitch, velocity: n.velocity, releaseVelocity: 0, mode: stimme.noteMode, ratchet: 1, originalStart: null};
  return {...neu, noten: [...neu.noten.slice(0, -1), n], trackId: rolle.trackId};
}

/** Ein anderer Ton für die Note einer Charon-Zelle; 24 bis 60 wie der Sequenzer. */
export function seqAcidTon(rolle, stimme, schritt, delta) {
  const zelle = acidZelle(rolle, stimme, schritt);
  if (zelle.art !== 'note') return rolle;
  const ziel = Math.max(24, Math.min(60, zelle.note.pitch + delta));
  if (ziel === zelle.note.pitch) return rolle;
  return {...rolle, noten: rolle.noten.map(n => n.id === zelle.note.id ? {...n, pitch: ziel} : n)};
}

/** Liest den gemerkten Klappzustand: `{ [geraetId]: true|false }` des Projekts. */
export function gruppenZuLesen(projektName, speicher = globalThis.localStorage) {
  try { return JSON.parse(speicher?.getItem(GRUPPEN_SCHLUESSEL) ?? '{}')?.[projektName] ?? {}; } catch { return {}; }
}
export function gruppenZuMerken(projektName, geraetId, zu, speicher = globalThis.localStorage) {
  try {
    const alles = JSON.parse(speicher?.getItem(GRUPPEN_SCHLUESSEL) ?? '{}') ?? {};
    alles[projektName] = {...(alles[projektName] ?? {}), [geraetId]: !!zu};
    speicher?.setItem(GRUPPEN_SCHLUESSEL, JSON.stringify(alles));
  } catch {  }
}

/**
 * `eintraege`: `[{ text, tat, gefahr?, baue? }]`; `baue(knopf)` füllt einen Eintrag selbst (Bild und Teile), sonst steht
 * `text`. Es liegt über dem Studio und schiebt nichts.
 */
export function zeigeMenue(ausloeser, eintraege, {name = 'Menü'} = {}) {
  document.querySelector('.seq-geraete-menue')?.dispatchEvent(new Event('schliessen'));
  const menue = Object.assign(document.createElement('div'), {className: 'seq-geraete-menue'});
  menue.setAttribute('role', 'menu'); menue.setAttribute('aria-label', name);
  // Einträge dürfen eine `gruppe` (Überschrift davor) und eine `spalte` nennen; ohne beides ist es eine Liste.
  const spalten = new Map(); let davor = null;
  const platz = e => {
    if (e.spalte === undefined) return menue;
    if (!spalten.has(e.spalte)) { const s = Object.assign(document.createElement('div'), {className: 'seq-geraete-menuespalte'}); s.setAttribute('role', 'presentation'); spalten.set(e.spalte, s); menue.append(s); menue.dataset.spalten = String(spalten.size); }
    return spalten.get(e.spalte);
  };
  const knoepfe = eintraege.map(e => {
    if (e.gruppe && (e.gruppe !== davor?.gruppe || e.spalte !== davor.spalte)) { const t = Object.assign(document.createElement('div'), {className: 'seq-geraete-menuetitel', textContent: e.gruppe}); t.setAttribute('role', 'presentation'); platz(e).append(t); }
    davor = e;
    const k = Object.assign(document.createElement('button'), {type: 'button', className: 'seq-geraete-menuepunkt'});
    if (e.baue) e.baue(k); else k.textContent = e.text;
    k.setAttribute('role', 'menuitem'); k.tabIndex = -1;
    if (e.gefahr) k.dataset.gefahr = 'true';
    k.addEventListener('click', () => { zu(false); e.tat(); });
    platz(e).append(k); return k;
  });
  const ac = new AbortController();
  function zu(fokus = true) {
    ac.abort(); menue.remove(); ausloeser.setAttribute('aria-expanded', 'false');
    if (fokus && ausloeser.isConnected) (ausloeser.control ?? ausloeser).focus({preventScroll: true}); // ein Label gibt ihn an sein Feld
  }
  menue.addEventListener('schliessen', () => zu(false), {signal: ac.signal});
  menue.addEventListener('keydown', e => {
    const i = knoepfe.indexOf(document.activeElement);
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); zu(); return; }
    if (e.key === 'Tab') { zu(false); return; }
    const ziel = {ArrowDown: (i + 1) % knoepfe.length, ArrowUp: (i - 1 + knoepfe.length) % knoepfe.length, Home: 0, End: knoepfe.length - 1}[e.key];
    if (ziel === undefined || !knoepfe.length) return;
    e.preventDefault(); e.stopPropagation(); knoepfe[ziel].focus();
  }, {signal: ac.signal});
  document.addEventListener('pointerdown', e => { if (!menue.contains(e.target) && e.target !== ausloeser) zu(false); }, {capture: true, signal: ac.signal});
  // Unter den Auslöser, in das Fenster geklemmt; `fixed` direkt im <body>, damit weder ein Rollkasten es abschneidet
  // noch ein Vorfahr mit eigenem Bezugsrahmen (Studiofläche) es verschiebt.
  const r = ausloeser.getBoundingClientRect();
  document.body.append(menue);
  const b = menue.getBoundingClientRect();
  const links = Math.max(4, Math.min(r.left, innerWidth - b.width - 4));
  const oben = r.bottom + 2 + b.height > innerHeight - 4 ? Math.max(4, r.top - 2 - b.height) : r.bottom + 2;
  menue.style.left = `${links}px`; menue.style.top = `${oben}px`;
  ausloeser.setAttribute('aria-expanded', 'true');
  (knoepfe[0] ?? menue).focus({preventScroll: true});
  return {zu};
}

/**
 * Vorlagen von `geraetAnlegen`: ein Gerät samt Kette und Sends in einer Tat. Die Kennung ist die der Engine
 * (`VORLAGE_SAEURESPUR` in `engine/src/projekt/geraete.rs`); den Inhalt kennt nur die Engine. `preset` ist das, mit
 * dem sie dort beginnt (`null`: das erste des Geräts) — die Klangliste zeichnet daraus das Bild.
 */
export const GERAETE_VORLAGEN = Object.freeze([
  Object.freeze({vorlage: 'saeurespur', art: 'acidbass', name: 'Säurespur', preset: null,
    satz: 'Charon ohne Drive, Verzerrer „Knurrend“, Sends in Taktdelay und Clubhall'}),
  Object.freeze({vorlage: 'breitespad', art: 'supersaw', name: 'Breites Pad', preset: 'elysion-breites-pad',
    satz: 'Makaria „Breites Pad“, Bewegung als breiter Chorus, Send in den Clubhall'}),
  Object.freeze({vorlage: 'gitarrenwand', art: 'guitar', name: 'Gitarrenwand', preset: 'tisiphone-wand',
    satz: 'Tisiphone „Wand“, dahinter der Verzerrer mit Tief- und Höhenschnitt'}),
]);
