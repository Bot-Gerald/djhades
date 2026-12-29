import { zeitEinheiten, zeitBeats } from './schnitt-ebenen-modell.js';
const SUB=4294967296n;
const kopie=x=>JSON.parse(JSON.stringify(x));
export function schritteZeit(s,ppq){
  const ticks=s*ppq/4;if(!Number.isFinite(ticks)||Math.abs(ticks)>Number.MAX_SAFE_INTEGER)throw Error('Die Notenzeit ist nicht darstellbar.');
  let tick=Math.floor(ticks),subTick=Math.round((ticks-tick)*Number(SUB));if(subTick===Number(SUB)){tick++;subTick=0;}return {tick,subTick};
}
function versatzZeit(alt,delta,ppq){const v=zeitEinheiten(alt)+zeitEinheiten(schritteZeit(delta,ppq));const tick=v>=0n?v/SUB:(v-SUB+1n)/SUB;return {tick:Number(tick),subTick:Number(v-tick*SUB)};}
/**
 * Die Originalobjekte bleiben neben ihren Bildschirmkoordinaten. Unberührte Felder werden nie neu quantisiert.
 * `verweis`: `original` zeigt auf die Note der Quelle statt auf eine JSON-Kopie.
 */
export function rolleAusMuster(muster,ppq,trackId=null,idBasis='ui-note',{verweis=false,fertig=null}={}){
  if(!muster?.id||!Array.isArray(muster.notes))throw Error('Die echte Musterquelle fehlt.');
  const schritte=zeitBeats(muster.length,ppq)*4;if(!(schritte>0))throw Error('Die Musterlänge ist ungültig.');
  const noten=fertig??muster.notes.map(n=>({id:n.id,schritt:zeitBeats(n.start,ppq)*4,dauer:zeitBeats(n.duration,ppq)*4,pitch:n.pitch,velocity:n.velocity,trackId:n.trackId,original:verweis?n:kopie(n)}));
  return {noten,zaehler:0,schritte,ppq,trackId:trackId||noten[0]?.trackId||null,idBasis};
}
/**
 * Der Ursprungseinsatz wandert um denselben Versatz wie der Start: Die Quantisierung
 * rechnet von ihm aus und zöge die Note sonst an ihre alte Stelle zurück. Fiele er vor
 * den Anfang, liegt er am Anfang — wie `notenVerschieben` in der Engine.
 */
function ursprungMit(o,start){
  const v=zeitEinheiten(o.originalStart)+zeitEinheiten(start)-zeitEinheiten(o.start);
  if(v===zeitEinheiten(o.originalStart))return kopie(o.originalStart);
  if(v<=0n)return {tick:0,subTick:0};
  const tick=v/SUB;return {tick:Number(tick),subTick:Number(v-tick*SUB)};
}
export function notenAusRolle(rolle){
  if(!Number.isInteger(rolle.ppq)||rolle.ppq<=0)throw Error('Der Originalzeitmaßstab fehlt.');
  return rolle.noten.map(n=>{
    const o=n.original,trackId=o?.trackId||n.trackId||rolle.trackId;if(!trackId)throw Error('Zuerst eine Instrumentenspur für neue Noten wählen.');
    const start=o?(n.schritt===zeitBeats(o.start,rolle.ppq)*4?kopie(o.start):versatzZeit(o.start,n.schritt-zeitBeats(o.start,rolle.ppq)*4,rolle.ppq)):schritteZeit(n.schritt,rolle.ppq);
    const duration=o?(n.dauer===zeitBeats(o.duration,rolle.ppq)*4?kopie(o.duration):versatzZeit(o.duration,n.dauer-zeitBeats(o.duration,rolle.ppq)*4,rolle.ppq)):schritteZeit(n.dauer,rolle.ppq);
    if(zeitEinheiten(start)<0n||zeitEinheiten(duration)<=0n||!Number.isInteger(n.pitch)||n.pitch<0||n.pitch>127||!Number.isInteger(n.velocity)||n.velocity<1||n.velocity>127)throw Error('Eine Note liegt außerhalb der gültigen Werte.');
    return {...(o?kopie(o):{releaseVelocity:0,mode:'gate',ratchet:1,originalStart:null}),id:n.id,trackId,start,duration,pitch:n.pitch,velocity:n.velocity,
      ...(o?.originalStart?{originalStart:ursprungMit(o,start)}:{})};
  });
}
/** Änderungen an einer anderen Projektstelle sind zusammenführbar; eine fremd geänderte Notenquelle nicht. */
export function pruefeNotenQuelle(projekt,bindung){
  const muster=projekt?.patterns?.find(m=>m.id===bindung.ziel.muster);
  if(!muster)throw Error('Diese Musterquelle existiert nicht mehr. Den Abschnitt neu öffnen.');
  if(projekt.ppq!==bindung.ppq||JSON.stringify(muster.length)!==JSON.stringify(bindung.muster.length)||muster.ownerId!==bindung.muster.ownerId||JSON.stringify(muster.notes)!==JSON.stringify(bindung.muster.notes))throw Error('Die Notenquelle wurde inzwischen anders gespeichert. Erst aus dem Projekt holen; die eigenen Noten bleiben erhalten.');
  return muster;
}
export function notenWunsch(bindung,rolle){return {tat:'notenSetzen',ziel:kopie(bindung.ziel),geltung:'quelle',noten:notenAusRolle(rolle)};}

export function patternVorhoerFenster(b,art='quelle') {
  if(art==='instanz') {
    if(!b.ziel?.instanz||!b.globalesFenster)throw Error('Das globale Fenster dieser Instanz fehlt. Den Abschnitt neu öffnen.');
    return {start:kopie(b.globalesFenster.start),end:kopie(b.globalesFenster.ende)};
  }
  return {start:{tick:0,subTick:0},end:kopie(b.muster.length)};
}
export function patternVorhoerWunsch(b,projekt,art,bereich) {
  pruefeNotenQuelle(projekt,b);
  if(!Number.isSafeInteger(projekt.editRevision)||projekt.editRevision<0)throw Error('Die numerische Projektrevision fehlt.');
  if(!bereich||zeitEinheiten(bereich.start)<0n||zeitEinheiten(bereich.end)<=zeitEinheiten(bereich.start))throw Error('Einen gültigen Vorhörbereich wählen.');
  const grenze=patternVorhoerFenster(b,art);
  if(zeitEinheiten(bereich.start)<zeitEinheiten(grenze.start)||zeitEinheiten(bereich.end)>zeitEinheiten(grenze.end))throw Error('Der Vorhörbereich liegt außerhalb der gewählten Quelle oder Instanz.');
  const ziel=art==='instanz'?kopie(b.ziel):{muster:b.ziel.muster};
  return {projekt:b.projekt,ziel,editRevision:projekt.editRevision,bereich:kopie(bereich)};
}
