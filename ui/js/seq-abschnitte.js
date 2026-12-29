import { ABSCHNITTSNAMEN, ABSCHNITTSMODI, seqAbschnitte, seqAbschnittWunsch,
  seqAbschnittMuster, seqAbschnittQuelle, seqAbschnittNotenWunsch } from './seq-abschnitte-modell.js';
import { seqBesitzer } from './seq-projekt.js';
import { ruesteSeqNotenraster } from './seq-notenraster.js';
import { zeitBeats } from './schnitt-ebenen-modell.js';

/** Arrangement und Noten verwenden den vorhandenen Projektclient und Noteneditor. */
export function ruesteSeqAbschnitte(host,{stand,platz,bearbeiten,verlauf,bedienbar}) {
  const el=(tag,klasse,text='')=>Object.assign(document.createElement(tag),{className:klasse,textContent:text});
  const band=el('div','seq-abschnitt-band'), list=el('div','seq-abschnitt-liste'), jumps=el('nav','seq-abschnitt-ziele');
  jumps.setAttribute('aria-label','Direkt zu Intro, Hauptteilen und Rückkehr');
  const editorHost=el('div','seq-abschnitt-noten'), info=el('p','seq-abschnitt-info');info.hidden=true;
  const preview=el('p','seq-abschnitt-vorschau');preview.setAttribute('role','status');
  const name=el('input',''), start=el('input',''), duration=el('input',''), mode=el('select',''), window=el('select','');
  name.value='Intro';name.maxLength=120;name.setAttribute('list','seq-abschnitt-namen');
  const suggestions=el('datalist','');suggestions.id='seq-abschnitt-namen';
  for (const text of ABSCHNITTSNAMEN) {const o=el('option','');o.value=text;suggestions.append(o);}
  start.type=duration.type='number';start.min='1';duration.min='0.25';start.step=duration.step='0.25';start.value='1';duration.value='4';
  const label=(text,input)=>{const l=el('label','',text);l.append(input);band.append(l);};
  label('Name',name);label('Einsetzen bei Takt',start);label('Neue Länge in Takten',duration);
  for (const [value,text] of [['wiederholen','Wiederholen'],['leerVerlaengern','Leer verlängern'],['entwickeln','Entwickeln']]) {
    const o=el('option','',text);o.value=value;mode.append(o);
  }
  label('Vorgang',mode);
  for (const [value,text] of [['0','Gesamtzoom'],['2','2 Takte'],['4','4 Takte'],['8','8 Takte'],['16','16 Takte']]) {
    const o=el('option','',text);o.value=value;window.append(o);
  }
  label('Ansichtsfenster',window);
  /** Füllt eine Auswahl und stellt sie; was schon so steht, bleibt unberührt. */
  const fuelle=(auswahl,eintraege,sonst,wert)=>{
    const marke=JSON.stringify(eintraege.map(e=>[e.id,e.name]));
    if(auswahl.dataset.marke!==marke){
      auswahl.dataset.marke=marke;
      auswahl.replaceChildren(...eintraege.map(e=>{const o=el('option','',e.name||sonst);o.value=e.id;return o;}));
    }
    if(auswahl.value!==wert)auswahl.value=wert;
  };
  const buttons=[];
  const button=(text,fn)=>{const k=el('button','knopf knopf-schmal',text);k.type='button';k.addEventListener('click',fn);band.append(k);buttons.push(k);return k;};
  let selected=null, pattern=null, track=null, key=null, binding=null, locked=true, viewStart=0, data=[], history=null, hasStand=false, projectKey=null, blocked=false, songLength=1;
  const run=async(wish)=>{
    const old=new Set(data.map(c=>c.id));
    await bearbeiten(wish);
    const added=seqAbschnitte(stand().projekt).filter(c=>!old.has(c.id)).at(-1);
    if(added){selected=added.id;pattern=track=null;name.value=added.name;
      start.value=String(added.start+added.duration+1);duration.value=String(added.duration);}
    binden(true);
  };
  const wish=action=>{
    const s=stand();if(!s)throw Error('Zuerst ein Projekt öffnen.');
    return seqAbschnittWunsch(action,{clip:selected,name:name.value,start:Number(start.value)-1,
      duration:duration.value,muster:seqBesitzer(s.projekt,s.adresse).muster[platz()]?.id},s.projekt.ppq);
  };
  // Fehler werden am Ort erklärt; ein bereits bestätigtes PUT wird nicht wiederholt.
  const invoke=fn=>{void Promise.resolve().then(fn).catch(e=>{preview.textContent=e.message;});};
  const add=button('Aus gewähltem Muster',()=>invoke(()=>run(wish('anlegen'))));
  const rename=button('Namen übernehmen',()=>invoke(()=>run(wish('umbenennen'))));
  const apply=button('Vorgang ausführen',()=>invoke(()=>run(wish(mode.value))));
  const undo=button('Rückgängig',()=>invoke(async()=>{await verlauf('rueckgaengig');binden(true);}));
  const redo=button('Wiederherstellen',()=>invoke(async()=>{await verlauf('wiederholen');binden(true);}));
  const patterns=el('select',''), tracks=el('select','');
  label('Muster im Abschnitt',patterns);label('Stimme im Abschnitt',tracks);
  // Zugeklappt hinter „Hinweis“ statt fest im Layout: der Satz bleibt, nur steht er nicht im Weg.
  const hint=el('details','seq-abschnitt-hilfe seq-hinweis');
  hint.append(el('summary','','Hinweis'),el('p','','Abschnitte liegen im gemeinsamen Arrangement des Projekts. Studio-Start spielt weiterhin das gewählte Muster; das Arrangement wird im Schnitt wiedergegeben.'));
  list.setAttribute('aria-label','Benannte musikalische Abschnitte');
  host.classList.add('seq-abschnitte');host.append(band,suggestions,preview,jumps,hint,list,info,editorHost);
  const raster=ruesteSeqNotenraster(editorHost,{
    aendern:async rolle=>{await bearbeiten(seqAbschnittNotenWunsch(stand(),binding,rolle));binden(true);return binding;},
    verlauf:async tat=>{await verlauf(tat);binden(true);return binding;},
    schreibstatus:()=>locked,
    auftragsphase:()=>locked?'working':null,
    projekt:()=>stand()?.projekt??null,
  });
  function vorschau() {
    const source=data.find(c=>c.id===selected);
    preview.textContent=source ? `${source.name} · ${source.duration} Takte → ab Takt ${start.value}. ${ABSCHNITTSMODI[mode.value]}`
      : 'Name und Länge wählen; „Aus gewähltem Muster“ legt einen benannten Abschnitt an. Die Musterquelle bleibt gemeinsam.';
  }
  for (const input of [name,start,duration,mode]) input.addEventListener('input',vorschau);
  window.addEventListener('change',()=>{viewStart=data.find(c=>c.id===selected)?.start??0;zeichneListe();});
  patterns.addEventListener('change',()=>{if(offen())return;pattern=patterns.value;track=null;key=null;binden();});
  tracks.addEventListener('change',()=>{if(offen())return;track=tracks.value;key=null;binden();});
  const offen=()=>{const z=raster.zustand();return z.geste||z.pending||z.entwurf;};
  function waehlen(c) {
    if(offen()||locked)return;
    selected=c.id;pattern=track=null;key=null;
    name.value=c.name;start.value=String(c.start+c.duration+1);duration.value=String(c.duration);viewStart=c.start;binden();
    [...jumps.children].find(k=>k.dataset.abschnitt===c.id)?.focus?.({preventScroll:true});
  }
  function zeichneListe() {
    list.replaceChildren();jumps.replaceChildren();
    const limit=Number(window.value),total=Math.max(songLength,1,...data.map(c=>c.start+c.duration));
    for (const c of data) {
      const k=el('button','seq-abschnitt-sprung');k.type='button';k.dataset.abschnitt=c.id;
      k.setAttribute('aria-pressed',String(c.id===selected));
      k.append(el('strong','',c.name),el('span','',`Takt ${c.start+1}–${c.start+c.duration+1} · ${c.verknuepft?'verknüpft':'eigenständig'}`));
      const lane=el('span','seq-abschnitt-lage'),bar=el('span','seq-abschnitt-balken');
      const from=limit?viewStart:0,to=from+(limit||total),left=Math.max(from,c.start),right=Math.min(to,c.start+c.duration);
      if(right>left) {bar.style.marginLeft=`${(left-from)/(to-from)*100}%`;bar.style.width=`${(right-left)/(to-from)*100}%`;lane.append(bar);}
      k.append(lane);k.disabled=locked||offen();
      k.addEventListener('click',()=>waehlen(c));
      list.append(k);
      const jump=el('button','knopf knopf-schmal',`${c.name} · ${c.start+1}`);jump.type='button';jump.disabled=locked||offen();
      jump.dataset.abschnitt=c.id;
      jump.setAttribute('aria-pressed',String(c.id===selected));jump.addEventListener('click',()=>waehlen(c));jumps.append(jump);
    }
    if(!data.length)list.append(el('p','','Noch keine Abschnitte. Intro oder Hauptteil aus einem Muster anlegen.'));
  }
  function binden(force=false) {
    const s=stand();if(!s)return;
    hasStand=true;history=s.verlauf;
    const documentKey=`${s.name}:${s.adresse}`;
    if(projectKey!==documentKey){selected=pattern=track=null;projectKey=documentKey;viewStart=0;}
    const sig=`${s.name}:${s.adresse}:${s.revision}:${selected}:${pattern}:${track}`;
    if(sig===key&&!force)return;
    if(offen()&&!force)return;
    data=seqAbschnitte(s.projekt);
    songLength=zeitBeats(s.projekt.arrangements.find(a=>a.id===s.projekt.rootArrangementId).length,s.projekt.ppq)/4;
    if(!data.some(c=>c.id===selected)) {
      selected=data[0]?.id??null;
      const c=data[0];
      if(c){name.value=c.name;start.value=String(c.start+c.duration+1);duration.value=String(c.duration);}
    }
    const ms=seqAbschnittMuster(s.projekt,selected);
    if(!ms.some(m=>m.id===pattern))pattern=ms[0]?.id??null;
    fuelle(patterns,ms,'Muster',pattern??'');
    binding=null;
    if(pattern){binding=seqAbschnittQuelle(s,selected,pattern,track);track=binding.trackId;
      fuelle(tracks,binding.spuren,'Instrument',track);
      raster.quelle(binding,force);
    } else fuelle(tracks,[],'','');
    editorHost.hidden=!binding;
    info.textContent=!selected?''
      :binding?'Noten der Abschnittsquelle bearbeiten. Verknüpfte Abschnitte teilen diese Noten; „Entwickeln“ löst die Kopie einschließlich Groove und Automation.'
      :'Dieser Abschnitt ist leer oder verschachtelt. Verschachtelte Inhalte im Schnitt öffnen.';
    info.hidden=!info.textContent;
    key=`${s.name}:${s.adresse}:${s.revision}:${selected}:${pattern}:${track}`;
    zeichneListe();vorschau();
  }
  function zeichne() {
    const next=!bedienbar();
    const nextBlocked=next||!!offen();
    if(next!==locked||nextBlocked!==blocked){locked=next;blocked=nextBlocked;zeichneListe();}
    // Jeder Knopf bekommt seinen Stand genau einmal: Erst frei, dann gesperrt hieße, die Seite in jedem Bericht neu zu setzen.
    const zusaetzlich=new Map([[rename,!selected],[apply,!selected],[undo,!(history?.rueckgaengig>0)],[redo,!(history?.wiederholen>0)],[add,!hasStand]]);
    for(const k of [...buttons,name,start,duration,mode,window,patterns,tracks]){
      const zu=nextBlocked||Boolean(zusaetzlich.get(k));
      if(k.disabled!==zu)k.disabled=zu;
    }
    if(editorHost.inert!==locked)editorHost.inert=locked;
    if(!editorHost.hidden)raster.zeichne();
  }
  return {binden,zeichne,zustand:()=>raster.zustand()};
}
