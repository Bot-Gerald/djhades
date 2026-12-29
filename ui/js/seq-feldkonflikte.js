import { seqSchrittName } from './klang-name.js';

/**
 * Drei Stände, stabile Objektkennungen und ein abschließendes Datei-CAS. Listen ohne
 * Objektkennungen bleiben ein Feld; ihre Reihenfolge ist fachlich. Fehlend und null
 * sind verschieden.
 */
const copy = value => value === undefined ? undefined : structuredClone(value);
const equal = (a,b) => {
  if (a===b) return true;
  if (!a || !b || typeof a!=='object' || typeof b!=='object' || Array.isArray(a)!==Array.isArray(b)) return false;
  const keys=Object.keys(a);
  return keys.length===Object.keys(b).length && keys.every(k=>Object.hasOwn(b,k)&&equal(a[k],b[k]));
};
const object = v => v!==null && typeof v==='object' && !Array.isArray(v);
const escape = key => key.replaceAll('~','~0').replaceAll('/','~1');
const keyed = list => Array.isArray(list) && list.every(v=>object(v)&&typeof v.id==='string')
  && new Set(list.map(v=>v.id)).size===list.length;
/** Die Objektlisten des Projekts, deren Reihenfolge nichts bedeutet — nur auf oberster Ebene. */
export const SEQ_UNGEORDNETE_LISTEN = Object.freeze(['/tracks','/clips','/sources','/patterns','/automation','/arrangements']);
/**
 * Felder, die nur als Ganzes gelten: das Instrument einer Spur. Klangart, Sample, Regler und Spielweise gehören
 * zusammen; feldweise vereinigt bekäme die Spur die Klangart der einen und die Regler der anderen Seite (eine Tafel,
 * die es nicht gibt, oder ein Ausschnitt eines anderen Samples). Ändern beide Seiten es, ist das ein Konflikt auf
 * `…/content/instrument`; ändert es nur eine, gilt diese Seite ganz.
 */
const GANZES_FELD = /\/content\/instrument$/;

/** Wörter für die Schlüssel, die in einem Konflikt vorkommen. Was hier fehlt,
 * bleibt als Bezeichner stehen — lieber ein englisches Wort als ein falsches. */
const FELDWORT = {patterns:'Muster', notes:'Noten', tracks:'Spuren', globalSequencer:'Globaler Sequenzer', decks:'Decks',
  sequencer:'Sequenzer', state:'Zustand', extensions:'Zusatzangaben', automation:'Automation', points:'Punkte',
  velocity:'Anschlag', releaseVelocity:'Loslassen', pitch:'Tonhöhe', start:'Beginn', duration:'Länge', length:'Länge',
  groove:'Groove', swing:'Swing', tempoBpm:'Tempo', name:'Name', channel:'Kanal', effects:'Effekte',
  parameters:'Parameter', chain:'Kette', chainEnabled:'Kette an', selectedPatternId:'gewähltes Muster',
  playingPatternId:'gespieltes Muster', routes:'Wege', content:'Inhalt', instrument:'Instrument', enabled:'eingeschaltet',
  mode:'Spielart', ratchet:'Ratsche', variantRatings:'Bewertungen', variantFamily:'Variantenfamilie',
  favoriteProtection:'Schutz', patternSounds:'Klangbindung', seqRoles:'Rollen\u2060', trackIds:'Spurliste', value:'Wert',
  at:'Stelle', gain:'Pegel', pan:'Panorama', mute:'stumm', solo:'solo', sends:'Sends'};

/**
 * Ein Konfliktfeld in Worten statt JSON-Pfad und Rohwert. `projekt` ist die
 * gemeinsame Basis; aus ihr kommen die Namen von Mustern und Spuren hinter den
 * Kennungen. Der technische Pfad bleibt als `pfad` erhalten.
 */
export function seqKonfliktText(feld, projekt = null) {
  const namen = new Map();
  for (const p of projekt?.patterns ?? []) namen.set(p.id, `„${p.name ?? p.id}“`);
  for (const t of projekt?.tracks ?? []) namen.set(t.id, `„${seqSchrittName(t)}“`);
  const teile = String(feld.pfad).split('/').filter(Boolean)
    .map(s => s.replaceAll('~1','/').replaceAll('~0','~'))
    .map(s => s.startsWith('@') ? (namen.get(s.slice(1)) ?? `Eintrag ${s.slice(1)}`) : (FELDWORT[s] ?? s));
  const wert = (w, fehlt) => {
    if (fehlt || w === undefined) return 'fehlt';
    if (w === null) return 'leer';
    if (typeof w === 'boolean') return w ? 'an' : 'aus';
    if (typeof w === 'number') return String(+w.toFixed(3)).replace('.', ',');
    if (typeof w === 'string') return w.length > 40 ? `„${w.slice(0, 37)}…“` : `„${w}“`;
    if (Array.isArray(w)) return `${w.length} ${w.length === 1 ? 'Eintrag' : 'Einträge'}`;
    if (typeof w.tick === 'number' && Object.keys(w).every(k => k === 'tick' || k === 'subTick')) {
      return `Tick ${w.tick}${w.subTick ? ` + ${w.subTick}/2³²` : ''}`;
    }
    if (typeof w.name === 'string') return `„${w.name}“`;
    const n = Object.keys(w).length;
    return `${n} ${n === 1 ? 'Angabe' : 'Angaben'}`;
  };
  return {ort: teile.join(' › ') || 'ganzes Projekt', basis: wert(feld.basis, feld.basisFehlt),
    eigen: wert(feld.eigen, feld.eigenFehlt), extern: wert(feld.extern, feld.externFehlt), pfad: feld.pfad};
}

export function seqFelderZusammenfuehren(base,local,remote,choices={}) {
  const conflicts=[];
  function merge(b,l,r,path) {
    if (path==='/editRevision') return copy(r);
    if (equal(l,b)) return copy(r);
    if (equal(r,b)||equal(l,r)) return copy(l);
    const ganz=GANZES_FELD.test(path);
    if (!ganz&&object(b)&&object(l)&&object(r)) {
      const out={};
      for (const key of new Set([...Object.keys(b),...Object.keys(l),...Object.keys(r)])) {
        const value=merge(b[key],l[key],r[key],`${path}/${escape(key)}`);
        if(value!==undefined) Object.defineProperty(out,key,{value,enumerable:true,writable:true,configurable:true});
      }
      return out;
    }
    if (keyed(b)&&keyed(l)&&keyed(r)) {
      const ids=new Set(b.map(v=>v.id));
      const localIds=new Set(l.map(v=>v.id)),remoteIds=new Set(r.map(v=>v.id));
      const order=list=>list.filter(v=>ids.has(v.id)&&localIds.has(v.id)&&remoteIds.has(v.id)).map(v=>v.id);
      const ungeordnet=SEQ_UNGEORDNETE_LISTEN.includes(path);
      const eigeneFolge=!equal(order(b),order(l)), fremdeFolge=!equal(order(b),order(r));
      if (ungeordnet || (!eigeneFolge&&!fremdeFolge)) {
        // Wer umgeordnet hat, gibt die Folge vor (bei beiden: extern); Neues der
        // anderen Seite hängt hinten an. Gelöschte fallen über `merge` heraus.
        const vorn=eigeneFolge&&!fremdeFolge?[l,r]:[r,l];
        const maps=[b,l,r].map(list=>new Map(list.map(v=>[v.id,v]))),out=[];
        for (const id of new Set([...vorn[0].map(v=>v.id),...vorn[1].map(v=>v.id),...b.map(v=>v.id)])) {
          const value=merge(...maps.map(m=>m.get(id)),`${path}/@${escape(id)}`);
          if(value!==undefined)out.push(value);
        }
        return out;
      }
    }
    conflicts.push({pfad:path,basis:copy(b)??null,eigen:copy(l)??null,extern:copy(r)??null,
      basisFehlt:b===undefined,eigenFehlt:l===undefined,externFehlt:r===undefined});
    return copy(choices[path]==='eigen'?l:r);
  }
  const projekt=merge(base,local,remote,'');
  return {projekt,konflikte:conflicts,offen:conflicts.filter(c=>!['eigen','extern'].includes(choices[c.pfad]))};
}
