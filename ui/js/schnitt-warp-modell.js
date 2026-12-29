import { schnittUhr, taktSpanneSekunden, sekundenSpanneTakte } from './schnitt-uhr.js';
const LUFT=1e-6;
const kopie=x=>JSON.parse(JSON.stringify(x));
export function warpKontextVon(c){
  if(c?.warpKontext)return c.warpKontext;
  return c?.warpMarker?.length?{phaseTakt:0,punkte:c.warpMarker.map(({quelleS,takt})=>({quelleS,takt}))}:null;
}
function struktur(ctx){
  const p=ctx.punkte;
  if(!Array.isArray(p)||p.length<2||p.length>258||p[0].takt!==0)throw Error('Warp braucht zwei bis 258 Anker und einen Beginn bei Takt 0.');
  for(let i=0;i<p.length;i++){
    if(!Number.isFinite(p[i].quelleS)||p[i].quelleS<0||!Number.isFinite(p[i].takt)||p[i].takt<0)throw Error('Warpanker brauchen endliche, nichtnegative Zeiten.');
    if(i&&(p[i].quelleS<=p[i-1].quelleS||p[i].takt<=p[i-1].takt))throw Error('Quell- und Projektzeit müssen streng steigen.');
  }
  if(ctx.phaseTakt!=null&&(!Number.isFinite(ctx.phaseTakt)||ctx.phaseTakt<0||ctx.phaseTakt>p.at(-1).takt))throw Error('Die gespeicherte Warpphase liegt außerhalb des Vollkontexts.');
}
function phaseVon(c,ctx,uhr){
  struktur(ctx);
  if(ctx.phaseTakt!=null)return ctx.phaseTakt;
  const p=ctx.punkte,q=c.quelleStartS||0,start=c.startTakt||0;
  if(q<p[0].quelleS||q>p.at(-1).quelleS)throw Error('Der Teilclip beginnt außerhalb seines vollständigen Warpkontexts.');
  if(q===p[0].quelleS)return 0;
  if(q===p.at(-1).quelleS)return p.at(-1).takt;
  let i=1;while(p[i].quelleS<q)i++;
  const l=p[i-1],r=p[i],anteil=(q-l.quelleS)/(r.quelleS-l.quelleS),ziel=uhr.sekundenAnTakt(start);
  let von=start-r.takt,bis=start-l.takt;
  for(let n=0;n<96;n++){
    const mitte=von*.5+bis*.5,wert=uhr.sekundenAnTakt(mitte+l.takt)*(1-anteil)+uhr.sekundenAnTakt(mitte+r.takt)*anteil;
    if(wert===ziel)return start-mitte;
    if(wert<ziel)von=mitte;else bis=mitte;
  }
  return start-(von*.5+bis*.5);
}
export function warpPhase(c,tempo,basis=1){const ctx=warpKontextVon(c);return ctx?phaseVon(c,ctx,schnittUhr(tempo)):0;}
export function warpAbbildung(c,tempo,basis=1,pruefeDehnung=true){
  const kontext=c?.warp===true?warpKontextVon(c):null;if(!kontext)return null;
  struktur(kontext);
  if(!Number.isFinite(basis)||Math.abs(basis-1)>.08+LUFT)throw Error('Die Grunddehnung liegt außerhalb ±8 %.');
  const p=kontext.punkte,uhr=schnittUhr(tempo),phase=phaseVon(c,kontext,uhr),ursprung=(c.startTakt||0)-phase,ab=uhr.sekundenAnTakt(ursprung);
  const ausgabeAnTakt=t=>p[0].quelleS*basis+uhr.sekundenAnTakt(ursprung+t)-ab;
  const taktAnAusgabe=s=>uhr.taktAnSekunde(ab+s-p[0].quelleS*basis)-ursprung;
  const paare=p.map(a=>[a.quelleS,ausgabeAnTakt(a.takt)]);
  const intervalle=p.slice(1).map((a,i)=>({vonTakt:p[i].takt,bisTakt:a.takt,faktor:(paare[i+1][1]-paare[i][1])/(a.quelleS-p[i].quelleS)}));
  if(pruefeDehnung&&intervalle.some(x=>Math.abs(x.faktor-1)>.08+LUFT))throw Error('Ein lokales Warpintervall überschreitet ±8 %.');
  const map=(x,rueck)=>{if(!Number.isFinite(x))throw Error('Die Warpzeit ist ungültig.');const a=rueck?1:0,b=1-a,faktor=rueck?1/basis:basis,first=paare[0],last=paare.at(-1);if(x<=first[a])return first[b]+(x-first[a])*faktor;if(x>=last[a])return last[b]+(x-last[a])*faktor;let i=1;while(paare[i][a]<x)i++;const l=paare[i-1],r=paare[i];return l[b]+(x-l[a])/(r[a]-l[a])*(r[b]-l[b]);};
  return {quelle:x=>map(x,true),ausgabe:x=>map(x,false),kontext,intervalle,phase,ursprung,ausgabeAnTakt,taktAnAusgabe};
}
export function warpQuelleBei(c,takt,tempo,basis=1){const m=warpAbbildung(c,tempo,basis),q=c.quelleStartS||0;return m?m.quelle(m.ausgabeAnTakt(m.phase+takt)):q+taktSpanneSekunden(c.startTakt||0,takt,tempo)/basis;}
export function warpAktiveFelder(c){if(c?.warp!==true)return {};const ctx=warpKontextVon(c);return ctx?{warpMarker:kopie(c.warpMarker||[]),warpKontext:kopie(ctx)}:{};}
/** Feste sichtbare Enden folgen demselben Vollkontext; gespeicherte Punkte werden nicht neu genullt. */
export function warpSicht(c,tempo,basis=1,neueIds=false){
  const m=warpAbbildung({...c,warp:true},tempo,basis,c.warp!==false);if(!m)return [];
  const q0=c.quelleStartS||0,q1=m.quelle(m.ausgabeAnTakt(m.phase+c.laengeTakte));
  const alt=c.warpMarker||[],punkt=(quelleS,takt,nr)=>({id:(!neueIds&&alt.find(p=>Math.abs(p.quelleS-quelleS)<1e-9)?.id)||c.id+':warp:'+nr,quelleS,takt});
  const innen=m.kontext.punkte.filter(p=>p.quelleS>q0+1e-9&&p.quelleS<q1-1e-9).map((p,i)=>punkt(p.quelleS,p.takt-m.phase,'i'+i));
  return [punkt(q0,0,'anfang'),...innen,punkt(q1,c.laengeTakte,'ende')];
}
export function warpAusschnitt(c,patch,tempo,basis=1,phaseDelta=0){
  const ctx=warpKontextVon(c),neu={...c,...patch};if(!ctx)return neu;
  // Ein Slip oder inaktiver Schnitt bindet Quellanfang und neue globale Clipposition an die echte Uhr.
  const neuBinden=patch.quelleStartS!=null&&patch.quelleStartS!==c.quelleStartS&&(c.warp===false||patch.startTakt==null);
  const phase=neuBinden?phaseVon(neu,{...ctx,phaseTakt:null},schnittUhr(tempo)):warpPhase(c,tempo,basis)+phaseDelta;
  neu.warpKontext={...kopie(ctx),phaseTakt:phase};neu.warpMarker=warpSicht(neu,tempo,basis,neu.id!==c.id);return neu;
}
export function warpInitialisieren(c,tempo,basis=1){
  if(warpKontextVon(c)){const neu={...c,warp:true};warpAbbildung(neu,tempo,basis);return {...neu,warpMarker:warpSicht(neu,tempo,basis)};}
  const q0=c.quelleStartS||0,q1=q0+taktSpanneSekunden(c.startTakt||0,c.laengeTakte,tempo)/basis;
  const neu={...c,warp:true,warpKontext:{phaseTakt:0,punkte:[{quelleS:q0,takt:0},{quelleS:q1,takt:c.laengeTakte}]}};warpAbbildung(neu,tempo,basis);neu.warpMarker=warpSicht(neu,tempo,basis);return neu;
}
export function warpMarkerSetzen(c,marker,tempo,basis=1){
  const alt=warpInitialisieren(c,tempo,basis),sicht=warpSicht(alt,tempo,basis),m=warpAbbildung(alt,tempo,basis),p=m.kontext.punkte;
  if(!Array.isArray(marker)||marker.length<2||marker.length>258)throw Error('Die festen Enden dürfen nicht entfernt werden.');
  const ids=new Set();for(const a of marker){if(typeof a.id!=='string'||!a.id||ids.has(a.id))throw Error('Jeder Warpmarker braucht eine eigene Kennung.');ids.add(a.id);}
  const a=marker[0],z=marker.at(-1);if(a.takt!==0||z.takt!==c.laengeTakte||Math.abs(a.quelleS-sicht[0].quelleS)>1e-9||Math.abs(z.quelleS-sicht.at(-1).quelleS)>1e-9)throw Error('Die beiden Quellgrenzen bleiben beim Markerbearbeiten fest.');
  const q0=sicht[0].quelleS,q1=sicht.at(-1).quelleS,versatz=m.phase;
  const punkte=[...p.filter(p=>p.quelleS<q0-1e-9),...marker.map(({quelleS,takt})=>({quelleS,takt:takt+versatz})),...p.filter(p=>p.quelleS>q1+1e-9)];
  const neu={...alt,warpMarker:kopie(marker),warpKontext:{punkte,phaseTakt:versatz}};warpAbbildung(neu,tempo,basis);
  if(c.dauerS>0&&punkte.at(-1).quelleS>c.dauerS+1e-9)throw Error('Ein Marker liegt hinter der Originalquelle.');
  return neu;
}
export function warpMarkerEinfuegen(c,takt,tempo,basis=1,id){const neu=warpInitialisieren(c,tempo,basis);if(!(takt>0&&takt<c.laengeTakte))throw Error('Neue Marker gehören zwischen die festen Enden.');const a=[...neu.warpMarker,{id,quelleS:warpQuelleBei(neu,takt,tempo,basis),takt}].sort((a,b)=>a.takt-b.takt);return warpMarkerSetzen(neu,a,tempo,basis);}
export function warpMarkerWeg(c,id,tempo,basis=1){const a=warpSicht(c,tempo,basis);if(a[0]?.id===id||a.at(-1)?.id===id)throw Error('Der Anfang und das Ende sind feste Anker.');if(!a.some(p=>p.id===id))throw Error('Der Marker existiert nicht mehr.');return warpMarkerSetzen(c,a.filter(p=>p.id!==id),tempo,basis);}
export function warpMarkerLeeren(c){return {...c,warpMarker:[],warpKontext:null};}
export function warpTaktBeiQuelle(c,quelleS,tempo,basis=1){const m=warpAbbildung(c,tempo,basis);return m?m.taktAnAusgabe(m.ausgabe(quelleS))-m.phase:sekundenSpanneTakte(c.startTakt||0,(quelleS-(c.quelleStartS||0))*basis,tempo);}
export function warpBildStuecke(c,tempo,basis,vonTakt,bisTakt,breite){
  const ctx=warpKontextVon(c),uhr=schnittUhr(tempo);if(c.warp!==true&&!uhr.punkte.slice(1).length)return [];
  const phase=ctx?warpPhase(c,tempo,basis):0;
  const innen=[...(ctx?.punkte||[]).map(p=>p.takt-phase),...uhr.punkte.map(p=>p.takt-(c.startTakt||0))].filter(t=>t>vonTakt&&t<bisTakt);
  const grenzen=[vonTakt,...new Set(innen.sort((a,b)=>a-b)),bisTakt];
  const q0=warpQuelleBei(c,vonTakt,tempo,basis),q1=warpQuelleBei(c,bisTakt,tempo,basis);
  return grenzen.slice(1).map((b,i)=>{const a=grenzen[i],qa=warpQuelleBei(c,a,tempo,basis),qb=warpQuelleBei(c,b,tempo,basis);return {quelleX:(qa-q0)/(q1-q0)*breite,quelleBreite:(qb-qa)/(q1-q0)*breite,zielX:(a-vonTakt)/(bisTakt-vonTakt)*breite,zielBreite:(b-a)/(bisTakt-vonTakt)*breite};});
}
