/** Musikalische Auswahl im gespeicherten Muster, ohne Zeitrundung.
 * Rolle ist die explizite Spurrolle unter extensions.seqRoles[trackId]. */
import { seqBesitzer } from './seq-projekt.js';
import { SEQ_MAX_STIMMEN } from './protocol.js';
import { zeitEinheiten } from './schnitt-ebenen-modell.js';

export function seqNotenFiltern(projekt,adresse,musterId,filter={}) {
  const owner=seqBesitzer(projekt,adresse),pattern=owner.muster.find(p=>p.id===musterId);
  if(!pattern)throw Error('Das gewählte Muster gehört nicht zum Sequenzer.');
  const allowed=['spur','rolle','tonVon','tonBis','laengeVon','laengeBis','anschlagVon','anschlagBis','von','bis'];
  if(!filter||typeof filter!=='object'||Array.isArray(filter)||Object.keys(filter).some(k=>!allowed.includes(k)))throw Error('Unbekanntes Auswahlfeld.');
  for(const [a,b,min,max] of [['tonVon','tonBis',0,127],['anschlagVon','anschlagBis',1,127]]) {
    for(const key of [a,b])if(filter[key]!==undefined&&(!Number.isInteger(filter[key])||filter[key]<min||filter[key]>max))throw Error('Tonlage oder Anschlag außerhalb des Bereichs.');
    if((filter[a]??min)>(filter[b]??max))throw Error('Die untere Auswahlgrenze liegt hinter der oberen.');
  }
  for(const key of ['laengeVon','laengeBis','von','bis'])if(filter[key]!==undefined&&zeitEinheiten(filter[key])<0n)throw Error('Auswahlzeiten dürfen nicht negativ sein.');
  if(filter.laengeVon&&filter.laengeBis&&zeitEinheiten(filter.laengeVon)>zeitEinheiten(filter.laengeBis))throw Error('Ungültiger Längenbereich.');
  if(filter.von&&filter.bis&&zeitEinheiten(filter.von)>=zeitEinheiten(filter.bis))throw Error('Ungültiger Zeitbereich.');
  if(filter.spur!==undefined&&!owner.spuren.some(t=>t.id===filter.spur))throw Error('Die Auswahlspur fehlt.');
  if(filter.rolle!==undefined&&(typeof filter.rolle!=='string'||!filter.rolle.trim()))throw Error('Eine benannte Rolle wählen.');
  const tracks=new Set(owner.spuren.filter(t=>(filter.spur===undefined||t.id===filter.spur)
    &&(filter.rolle===undefined||projekt.extensions?.seqRoles?.[t.id]===filter.rolle)).map(t=>t.id));
  return pattern.notes.filter(n=>tracks.has(n.trackId)
    &&n.pitch>=(filter.tonVon??0)&&n.pitch<=(filter.tonBis??127)
    &&n.velocity>=(filter.anschlagVon??1)&&n.velocity<=(filter.anschlagBis??127)
    &&(!filter.laengeVon||zeitEinheiten(n.duration)>=zeitEinheiten(filter.laengeVon))
    &&(!filter.laengeBis||zeitEinheiten(n.duration)<=zeitEinheiten(filter.laengeBis))
    &&(!filter.von||zeitEinheiten(n.start)>=zeitEinheiten(filter.von))
    &&(!filter.bis||zeitEinheiten(n.start)<zeitEinheiten(filter.bis))).map(n=>n.id);
}

/** Eine neue Spur je Quellklang. Originale Noten-IDs bleiben beim Verschieben
 * erhalten; Samplequellen und Effektparameter werden unverändert referenziert
 * bzw. mit frischen Effekt-IDs kopiert. Automation bleibt auf der Quellspur. */
export function seqAuswahlVerschieben(projekt,adresse,musterId,filter,name='Auswahl') {
  const p=structuredClone(projekt),owner=seqBesitzer(p,adresse),pattern=owner.muster.find(m=>m.id===musterId);
  const selected=new Set(seqNotenFiltern(p,adresse,musterId,filter));
  if(!selected.size)throw Error('Keine Noten entsprechen der Auswahl.');
  const sources=owner.spuren.filter(t=>pattern.notes.some(n=>selected.has(n.id)&&n.trackId===t.id));
  if(owner.spuren.length+sources.length>SEQ_MAX_STIMMEN)throw Error(`Für die Klangkopie fehlen freie Stimmen (Grenze ${SEQ_MAX_STIMMEN}).`);
  const ids=new Set();
  function collect(v){if(!v||typeof v!=='object')return;if(typeof v.id==='string')ids.add(v.id);Object.values(v).forEach(collect);}
  collect(p);
  let counter=0;
  const next=()=>{let id;do{id=`seq-auswahl:${++counter}`;}while(ids.has(id));ids.add(id);return id;};
  const keeper=adresse==='global'||!adresse?p.globalSequencer:p.decks.find(d=>d.id===owner.id);
  const created=[];
  for(const source of sources) {
    const track=structuredClone(source);track.id=next();track.name=`${name.trim()||'Auswahl'} · ${source.name||source.id}`;
    // Inserts sind eingebettete Objekte mit eigener Identität.
    for(const effect of track.channel?.effects??[])effect.id=next();
    p.tracks.push(track);keeper.trackIds.push(track.id);created.push(track.id);
    for(const arrangement of p.arrangements??[])if(arrangement.trackIds.includes(source.id))arrangement.trackIds.push(track.id);
    const routes=(p.routes??[]).filter(r=>r.from?.kind==='track'&&r.from.id===source.id);
    for(const route of routes){const clone=structuredClone(route);clone.id=next();clone.from.id=track.id;p.routes.push(clone);}
    if(p.extensions?.seqRoles?.[source.id])p.extensions.seqRoles[track.id]=p.extensions.seqRoles[source.id];
    for(const note of pattern.notes)if(selected.has(note.id)&&note.trackId===source.id)note.trackId=track.id;
  }
  return {projekt:p,noten:[...selected],spuren:created};
}
