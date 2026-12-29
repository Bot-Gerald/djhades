const SUB = 4294967296n;
function pruefeZeit(zeit) {
  if (!Number.isSafeInteger(zeit?.tick) || !Number.isSafeInteger(zeit?.subTick ?? 0) || (zeit.subTick ?? 0) < 0 || (zeit.subTick ?? 0) >= Number(SUB)) throw Error('Die Projektzeit ist nicht exakt lesbar.');
}
export function zeitEinheiten(zeit) {
  pruefeZeit(zeit);
  return BigInt(zeit.tick)*SUB+BigInt(zeit.subTick??0);
}
/** In Zahlen statt in `BigInt`: Der Tick mal 2^32 ist exakt, und die eine Summe rundet wie die Wandlung. Gerufen je Note zweimal. */
export function zeitBeats(zeit,ppq) { if(!Number.isInteger(ppq)||ppq<=0)throw Error('Der Projektzeitmaßstab fehlt.');pruefeZeit(zeit);return (zeit.tick*4294967296+(zeit.subTick??0))/4294967296/ppq; }
export function ebeneKindPfad(pfad,clip,wiederholung=0) {
  if(clip?.quellart!=='arrangement'||!Number.isInteger(wiederholung)||wiederholung<0||wiederholung>=clip.content.repeats)throw Error('Diese Abschnittswiederholung existiert nicht.');
  return [...pfad.map(p=>({...p})),{clip:clip.id,wiederholung}];
}
export function ebeneNotenZiel(pfad,clip) {
  if(clip?.quellart!=='pattern'||!clip.quelle)throw Error('Dieser Clip enthält kein Notenmuster.');
  return {muster:clip.quelle,instanz:{pfad:pfad.map(p=>({...p})),clip:clip.id}};
}
/**
 * Was der Abschnitt in der gewählten Instanz von einem Clip übrig lässt: `null`, wenn er ihn ganz zeigt, sonst das
 * Fenster in Projektzeit — oder `ausserhalb`, wenn Offset oder Länge des Verweises ihn ganz wegschneiden.
 */
export function ebeneBeschnitt(clip) {
  const f=clip?.globalesFenster;
  if(!f)return {ausserhalb:true};
  if(zeitEinheiten(f.start)===zeitEinheiten(clip.globalStart)&&zeitEinheiten(f.ende)===zeitEinheiten(clip.globalEnde))return null;
  return {ausserhalb:false,start:f.start,ende:f.ende};
}
/** Die Brotkrume nennt ab der zweiten Wiederholung, in welcher man steht — die erste ist der Normalfall. */
export function ebeneKrumenText(marke) {
  const w=marke?.pfad?.at(-1)?.wiederholung??0;
  return (marke?.name||'Projekt')+(w>0?' · '+(w+1)+'. Wiederholung':'');
}
/** Navigation hat nur Leseanfragen. Antworten aus überholten Ansichten bleiben wirkungslos. */
export function ebenenNavigation({lesen,stand,beiStand=()=>{}}) {
  let sicht=null,pfad=[],revision=null,beschaeftigt=false,fehler='',nummer=0,projekt=null;
  const bild=()=>({sicht,pfad,revision,beschaeftigt,fehler,projekt});
  return {
    bild,
    async oeffnen(ziel=[]) {
      const s=stand(),nr=++nummer;if(!s.name){fehler='Zuerst ein gesichertes Projekt öffnen.';beiStand(bild());return false;}
      beschaeftigt=true;fehler='';beiStand(bild());
      try {
        const r=await lesen(s.name,ziel);
        if(nr!==nummer||stand().name!==s.name||stand().revision!==s.revision||stand().nr!==s.nr)return false;
        if(!r.revision||!Array.isArray(r.daten?.pfad)||!Array.isArray(r.daten?.clips)||!Array.isArray(r.daten?.brotkrumen))throw Error('Die Engine hat keine vollständige Ebenensicht bestätigt.');
        if(JSON.stringify(r.daten.pfad)!==JSON.stringify(ziel))throw Error('Die Antwort gehört zu einem anderen Abschnittspfad.');
        sicht=r.daten;pfad=r.daten.pfad;revision=r.revision;projekt=s.name;return true;
      }catch(e){if(nr===nummer)fehler=e.message;return false;}finally{if(nr===nummer){beschaeftigt=false;beiStand(bild());}}
    },
    verwerfen(){nummer++;sicht=null;pfad=[];revision=null;projekt=null;beschaeftigt=false;fehler='';beiStand(bild());},
  };
}

export function ebeneTatPruefen(sichtStand,aktuell){
  if(!sichtStand.name||aktuell.name!==sichtStand.name||!sichtStand.revision||aktuell.revision!==sichtStand.revision||aktuell.nr!==sichtStand.nr)throw Error('Die Ebene gehört zu einem älteren Projektstand. Zuerst den gesicherten Stand neu lesen.');
  if(aktuell.ungesichert||aktuell.rolleUngesichert||aktuell.konflikt)throw Error('Die Fläche und ihre Noten zuerst sichern und einen Konflikt klären.');
}
export function zeitAusBeats(beats,ppq){
  const ticks=Number(beats)*ppq;if(!Number.isFinite(ticks)||ticks<0||ticks>Number.MAX_SAFE_INTEGER)throw Error('Die lokale Zeit muss eine gültige positive Zahl sein.');
  let tick=Math.floor(ticks),subTick=Math.round((ticks-tick)*Number(SUB));if(subTick===Number(SUB)){tick++;subTick=0;}return {tick,subTick};
}

export function patternAblegenWunsch(sicht,pfad,w) {
  const angebot=(sicht.musterAngebot||[]).find(a=>a.muster?.id===w.muster);
  const muster=angebot?.muster;
  if(!muster)throw Error('Das gewählte Muster gehört nicht zu diesem bestätigten Angebot.');
  const spur=sicht.spuren?.find(s=>s.id===w.spur&&s.content?.kind==='instrument');
  if(!spur||!angebot.spuren.includes(spur.id))throw Error('Eine zum Muster gehörende Instrumentenspur wählen.');
  if(zeitEinheiten(w.start)<0n||zeitEinheiten(w.duration)<=0n)throw Error('Start und Dauer des Musterclips sind ungültig.');
  return {tat:'patternAblegen',pfad:pfad.map(p=>({...p})),spur:spur.id,muster:muster.id,start:{...w.start},duration:{...w.duration},schleife:w.schleife!==false,unabhaengig:w.unabhaengig===true};
}
export function patternTeilenWunsch(pfad,clip,at) {
  if(clip?.quellart!=='pattern')throw Error('Zum Teilen einen Musterclip wählen.');
  const an=zeitEinheiten(clip.start),bis=an+zeitEinheiten(clip.duration),stelle=zeitEinheiten(at);
  if(stelle<=an||stelle>=bis)throw Error('Die Teilstelle muss innerhalb des Musterclips liegen.');
  return {tat:'patternTeilen',pfad:pfad.map(p=>({...p})),clip:clip.id,at:{...at}};
}
