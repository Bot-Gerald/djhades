// Die Fassung kommt aus der Antwort ihrer gehaltenen Quelle; Nummern sind nur UI-Besitz.
import { pfadSchluessel } from './projekt-zustand.js';
const staende = new Map();
const hoerer = new Set();
let nummer = 0;
const MAX_QUELLEN = 300; // Nur inaktive Besitzer; aktuelle Clips/Karten halten ihren eigenen Besitz.
const sichten = new Map([['schnitt', new Set()], ['pinnwand', new Set()]]);
const inaktive = new Map();
function inSicht(p) { for (const s of sichten.values()) if (s.has(p)) return true; return false; }
function begrenzen() {
  while (inaktive.size > MAX_QUELLEN) {
    const [p,s] = inaktive.entries().next().value;
    inaktive.delete(p);
    if (staende.get(p) === s) staende.delete(p);
  }
}
export function quellenSichtBinden(sicht, pfade) {
  if (!sichten.has(sicht)) throw Error('Unbekannte Quellenansicht.');
  const neu = new Set(pfade.filter(Boolean).map(pfadSchluessel));
  const alt = sichten.get(sicht);
  if (neu.size === alt.size && [...neu].every(p => alt.has(p))) return;
  sichten.set(sicht, neu);
  for (const [p,s] of staende) {
    if (inSicht(p)) inaktive.delete(p);
    else if (!inaktive.has(p)) {
      // Letzte aktuelle Sicht gibt ihren Besitzer zurück.
      const frei = { ...s, nummer:++nummer };
      staende.set(p,frei); inaktive.set(p,frei);
    }
  }
  begrenzen();
}
export function quellenFassung(wert) {
  if (typeof wert !== 'string' || wert.length > 1024 || !/^[\x21-\x7e]+$/.test(wert)) return null;
  const m = /^([^:]+):([0-9]+):(.+)$/.exec(wert);
  if (!m || !Number.isSafeInteger(Number(m[2]))) return null;
  return wert;
}
function dezimal(wert, max = Number.MAX_SAFE_INTEGER) {
  if (typeof wert !== 'string' || !/^[0-9]+$/.test(wert)) return null;
  const n = Number(wert);
  return Number.isSafeInteger(n) && n > 0 && n <= max ? n : null;
}
export function deckWellenBeleg(antwort, url, generation = null) {
  const adresse = new URL(url, 'http://hades.invalid');
  if (!/^\/wellenform\/[a-z]+$/.test(adresse.pathname)) return null;
  const stand = dezimal(antwort.headers.get('x-hades-wellen-stand'), 0xffffffff);
  const trackGeneration = dezimal(antwort.headers.get('x-hades-track-generation'));
  const fassung = quellenFassung(antwort.headers.get('x-hades-quellen-fassung'));
  const v = adresse.searchParams.get('v');
  if (['x-hades-wellen-stand','x-hades-track-generation','x-hades-quellen-fassung'].every(k => antwort.headers.get(k) === null)) return null;
  if (stand === null || trackGeneration === null || fassung === null
      || (v !== null && dezimal(v, 0xffffffff) !== stand)
      || (generation !== null && generation !== trackGeneration)) {
    throw Error('Die Wellenform gehört nicht zum erwarteten geladenen Track.');
  }
  return { stand, trackGeneration, fassung };
}
function neu(pfad) {
  const p = pfadSchluessel(pfad);
  const stand = { pfad:p, nummer:++nummer, wechsel:0, fassung:null, mini:'' };
  staende.delete(p); staende.set(p, stand);
  inaktive.delete(p);
  if (!inSicht(p)) inaktive.set(p,stand);
  begrenzen();
  return stand;
}
export function quelleStand(pfad) {
  const p = pfadSchluessel(pfad);
  const stand = staende.get(p);
  if (!stand) return neu(p);
  if (inaktive.has(p)) { inaktive.delete(p); inaktive.set(p,stand); }
  return stand;
}
export function quelleNeuBeobachten(pfad) {
  const stand = neu(pfad);
  for (const fn of hoerer) fn(stand.pfad);
  return stand;
}
export function beiQuellenwechsel(fn) { hoerer.add(fn); return () => hoerer.delete(fn); }
export function quellenCacheSchluessel(pfad) {
  const s = quelleStand(pfad);
  return JSON.stringify(s.fassung === null ? [s.pfad, null, s.nummer] : [s.pfad, s.fassung]);
}
export function quellenAbruf(pfad) {
  const stand = quelleStand(pfad);
  return { stand, wechsel:stand.wechsel };
}
export function quelleAntwort(auftrag, antwort) {
  const s = auftrag.stand;
  if (staende.get(s.pfad) !== s) return false;
  const roh = antwort.headers.get('x-hades-quellen-fassung');
  const fassung = quellenFassung(roh);
  if (roh !== null && fassung === null) throw Error('Die Engine nennt eine ungültige Quellenfassung.');
  if (s.wechsel !== auftrag.wechsel && fassung !== s.fassung) return false;
  if (s.fassung !== fassung) {
    s.fassung = fassung; s.wechsel++; s.mini = '';
    for (const fn of hoerer) fn(s.pfad);
  }
  return true;
}
export function quelleBesitzGilt(auftrag) { return staende.get(auftrag.stand.pfad) === auftrag.stand; }
export function quellenwechselImModell(vorher, nachher, neuLesen = false) {
  const alt = new Map((vorher?.clips ?? []).map(c => [c.id, c.pfad]));
  const neu = new Map((nachher?.clips ?? []).map(c => [c.id, c.pfad]));
  const pfade = new Set();
  for (const [id,p] of neu) if (p && (neuLesen || !alt.has(id) || pfadSchluessel(alt.get(id)) !== pfadSchluessel(p))) {
    pfade.add(p); if (alt.get(id)) pfade.add(alt.get(id));
  }
  for (const [id,p] of alt) if (p && !neu.has(id)) pfade.add(p);
  for (const p of pfade) quelleNeuBeobachten(p);
  return pfade.size;
}
