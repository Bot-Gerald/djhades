/**
 * Benannte Momentaufnahmen außerhalb der acht Performanceplätze. Speichert Noten, Länge, Groove, Musterautomation samt
 * Schleifenvermerk und den eigenen Klang des Musters; ein gemeinsamer Klang bleibt projektweit. Dieselben Felder schreibt und
 * liest der MCP-Adapter (`sequenzer_bank.rs`).
 */
import { seqBesitzer } from './seq-projekt.js';
import { eigenerKlang, musterKlangSetzen } from './geraet-musterklang.js';
import { seqSchleifenNachziehen } from './seq-varianten-modell.js';

const copy = x => JSON.parse(JSON.stringify(x));
const entries = p => p.extensions?.seqPatternBank ?? p.extensions?.seqArbeitsplatz?.musterbank ?? [];

// Alte Dateien bleiben lesbar. Erst ein erfolgreicher Bankgriff zieht die Bank
// um; ein abgewiesener Griff verändert auch den alten Speicherort nicht.
function store(project, bank) {
  project.extensions ??= {};
  const legacy = project.extensions.seqArbeitsplatz;
  if (!Object.hasOwn(project.extensions, 'seqPatternBank') && Array.isArray(legacy?.musterbank)) {
    delete legacy.musterbank;
  }
  project.extensions.seqPatternBank = bank;
}

function references(value, ids = new Set()) {
  if (!value || typeof value !== 'object') return ids;
  for (const [key, child] of Object.entries(value)) {
    if (key.endsWith('Id') && typeof child === 'string') ids.add(child);
    if (key.endsWith('Ids') && Array.isArray(child)) child.filter(x=>typeof x==='string').forEach(x=>ids.add(x));
    references(child, ids);
  }
  return ids;
}

function allocator(project, prefix) {
  const ids = new Set();
  function collect(x) {
    if (!x || typeof x !== 'object') return;
    if (typeof x.id === 'string') ids.add(x.id);
    Object.values(x).forEach(collect);
  }
  collect(project);
  let n = 0;
  return () => { let id; do { id = `${prefix}:${++n}`; } while (ids.has(id)); ids.add(id); return id; };
}

export function seqBankListe(project, address, search = '', favorites = false) {
  const owner = seqBesitzer(project, address), query = search.trim().toLowerCase();
  return entries(project).filter(e => e.ownerId === owner.id && (!favorites || e.favorite)
    && e.name.toLowerCase().includes(query)).map(e => ({id:e.id, name:e.name,
    favorite:e.favorite, notes:e.pattern.notes.length, length:copy(e.pattern.length)}));
}

export function seqBankSichern(project, address, slot, name) {
  const owner = seqBesitzer(project, address), pattern = owner.muster[slot];
  if (!pattern || !Number.isInteger(slot) || slot < 0 || slot >= 8) throw Error('Einen Performanceplatz von 1 bis 8 wählen.');
  if (typeof name !== 'string' || !name.trim() || [...name.trim()].length > 120) throw Error('Einen Namen mit 1 bis 120 Zeichen wählen.');
  const bank = entries(project);
  if (!Array.isArray(bank) || bank.length >= 512) throw Error('Die Musterbank fasst höchstens 512 Varianten je Projekt.');
  const automation = (pattern.automationIds ?? []).map(id => {
    const lane = project.automation?.find(a => a.id === id);
    if (!lane) throw Error('Eine Musterautomation fehlt; nichts gesichert.');
    return copy(lane);
  });
  const id = allocator(project, 'bank')(), klang = eigenerKlang(project, pattern.id);
  const schleifen = Object.fromEntries(automation.map(a => [a.id, project.extensions?.fahrtschleifen?.[a.id]]).filter(([, ticks]) => ticks));
  store(project, [...bank, {id, name:name.trim(), ownerId:owner.id,
    favorite:false, pattern:copy(pattern), automation,
    // Ausdrücklich `null`, wenn das Muster den gemeinsamen Klang spielt: Eine Fassung ohne dieses Feld stammt aus der
    // Zeit davor und lässt dem Zielplatz beim Laden seinen Klang.
    musterKlang: klang ? copy(klang) : null,
    ...(Object.keys(schleifen).length ? {fahrtschleifen:schleifen} : {})}]);
  return project;
}

export function seqBankFavorit(project, address, id, favorite) {
  const owner = seqBesitzer(project, address), entry = entries(project).find(e => e.id === id && e.ownerId === owner.id);
  if (!entry || typeof favorite !== 'boolean') throw Error('Einen vorhandenen Bankeintrag und Favoritenstatus wählen.');
  entry.favorite = favorite;
  store(project, entries(project));
  return project;
}

export function seqBankLaden(project, address, id, slot) {
  const owner = seqBesitzer(project, address), target = owner.muster[slot];
  const entry = entries(project).find(e => e.id === id && e.ownerId === owner.id);
  if (!entry || !target || !Number.isInteger(slot) || slot < 0 || slot >= 8) throw Error('Bankeintrag und Performanceplatz von 1 bis 8 wählen.');
  const protection = project.extensions?.favoriteProtection;
  if (protection?.project || protection?.patternIds?.includes(target.id)) throw Error('Der Performanceplatz ist geschützt. Einen freien Platz wählen oder ausdrücklich freigeben.');
  if (entry.pattern.notes.some(n => !owner.spuren.some(t => t.id === n.trackId))) throw Error('Eine gespeicherte Stimme fehlt. Die Bank bleibt erhalten.');
  const fresh = allocator(project, 'bank-load'), pattern = copy(entry.pattern);
  const remap = new Map([[pattern.id, target.id]]);
  pattern.notes.forEach(n => { const id = fresh(); remap.set(n.id, id); n.id = id; });
  const lanes = copy(entry.automation);
  for (const lane of lanes) {
    const id = fresh(); remap.set(lane.id, id); lane.id = id;
    for (const point of lane.points ?? []) { const id = fresh(); remap.set(point.id, id); point.id = id; }
  }
  for (const lane of lanes) lane.targetId = remap.get(lane.targetId) ?? lane.targetId;
  const old = new Set(target.automationIds ?? []);
  Object.assign(pattern, {id:target.id, ownerId:owner.id, name:entry.name, automationIds:lanes.map(l => l.id)});
  const index = project.patterns.findIndex(p => p.id === target.id);
  // Erst nach vollständiger Vorbereitung ändern; Referenzen außerhalb des
  // Zielmusters behalten ihre Bahnen. Archivfelder zählen nicht als Live-Referenz.
  project.patterns[index] = pattern;
  const {extensions, automation, ...live} = project;
  const used = references({...live, automation:(automation ?? []).filter(a => !old.has(a.id))});
  project.automation = (automation ?? []).filter(a => !old.has(a.id) || used.has(a.id));
  project.automation.push(...lanes);
  if (Object.hasOwn(entry, 'musterKlang')) musterKlangSetzen(project, target.id, entry.musterKlang);
  seqSchleifenNachziehen(project, Object.fromEntries(Object.entries(entry.fahrtschleifen ?? {})
    .filter(([lane]) => remap.has(lane)).map(([lane, ticks]) => [remap.get(lane), ticks])));
  store(project, entries(project));
  return project;
}
