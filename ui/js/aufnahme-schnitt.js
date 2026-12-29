// Fertige Aufnahme in den Schnitt, im Reiter oder in seinem eigenen Fenster: eigener Auftrag, gleicher Ursprung, kein Neuladen offener Arbeit.
// `schnitt()` zeigt ihn und gibt sein Fenster zurück (`orte.js`); er meldet sich, sobald er bereit ist.
export function aufnahmeSchnittSender({fenster=window,schnitt,melde=()=>{},warte=setTimeout,loesche=clearTimeout}={}) {
  let offen=null,nummer=0;
  const sende=(typ,p=offen)=>{try{p?.ziel?.postMessage({type:typ,id:p.id,pfad:p.pfad},fenster.location.origin);}catch{return false;}return true;};
  function ende(text,abbruch=false){const p=offen;if(!p)return;if(abbruch)sende('hadesAufnahmeSchnittAbbruch',p);loesche(p.timer);offen=null;melde(text);}
  fenster.addEventListener('message',e=>{
    const p=offen;if(!p||e.origin!==fenster.location.origin||e.source!==p.ziel)return;
    if(e.data?.type==='hadesAufnahmeSchnittBereit'&&!p.gesendet){p.gesendet=true;sende('hadesAufnahmeSchnittOeffnen');}
    else if(e.data?.type==='hadesAufnahmeSchnittErgebnis'&&e.data.id===p.id)ende(e.data.ok?'Im Schnitt geöffnet: '+p.name:e.data.text||'Aufnahme konnte nicht geöffnet werden.');
  });
  return {
    oeffnen(datei){
      if(offen){melde('Die Aufnahme wird bereits im Schnitt geöffnet.');return false;}
      if(!datei?.pfad||!Number.isFinite(datei.dauerS)||datei.dauerS<=0){melde('Keine fertige Aufnahme mit bestätigter Länge gewählt.');return false;}
      const ziel=schnitt();
      if(!ziel){melde('Der Schnitt ist gerade nicht zu öffnen. Noch einmal versuchen.');return false;}
      offen={ziel,pfad:datei.pfad,name:datei.name,id:'aufnahme-'+Date.now()+'-'+(++nummer),gesendet:false,timer:null};
      offen.timer=warte(()=>ende('Öffnen im Schnitt nicht bestätigt · erneut versuchen.',true),10000);
      try{
        // Steht er schon da, antwortet er auf die Frage; lädt er noch, meldet er sich selbst. Seine Seite und ungesicherte Arbeit bleiben bestehen.
        sende('hadesAufnahmeSchnittFrage');melde(datei.name+' wird im Schnitt geöffnet …');return true;
      }catch{ende('Der Schnitt ist nicht erreichbar. Erneut im Pult öffnen.',true);return false;}
    },
    abbrechen(){ende('Verbindung weg · Öffnen im Schnitt nicht bestätigt.',true);},
  };
}

export function ruesteAufnahmeEmpfang({fenster=window,importiere}={}) {
  let offen=null;const fertig=new Map();
  // Im Reiter ist das Hauptfenster die Seite um den Rahmen, im eigenen Fenster die, die es geöffnet hat.
  const haupt=()=>fenster.parent&&fenster.parent!==fenster?fenster.parent:fenster.opener;
  const antwort=(quelle,inhalt)=>quelle?.postMessage(inhalt,fenster.location.origin);
  fenster.addEventListener('message',async e=>{
    if(e.origin!==fenster.location.origin||!e.source||e.source!==haupt())return;
    const d=e.data;
    if(d?.type==='hadesAufnahmeSchnittFrage'){antwort(e.source,{type:'hadesAufnahmeSchnittBereit'});return;}
    if(d?.type==='hadesAufnahmeSchnittAbbruch'){if(offen?.id===d.id)offen.abgebrochen=true;return;}
    if(d?.type!=='hadesAufnahmeSchnittOeffnen'||typeof d.id!=='string'||typeof d.pfad!=='string'||!d.pfad)return;
    if(fertig.has(d.id)){antwort(e.source,fertig.get(d.id));return;}
    if(offen){if(offen.id!==d.id)antwort(e.source,{type:'hadesAufnahmeSchnittErgebnis',id:d.id,ok:false,text:'Im Schnitt wird bereits eine Aufnahme geöffnet.'});return;}
    const p={id:d.id,abgebrochen:false};offen=p;let result;
    try{await importiere(d.pfad,()=>!p.abgebrochen,d.id);result={type:'hadesAufnahmeSchnittErgebnis',id:d.id,ok:!p.abgebrochen,text:'Öffnen abgebrochen.'};}
    catch(fehler){result={type:'hadesAufnahmeSchnittErgebnis',id:d.id,ok:false,text:fehler.message||'Aufnahme nicht geöffnet.'};}
    finally{if(offen===p)offen=null;}
    fertig.set(d.id,result);if(fertig.size>32)fertig.delete(fertig.keys().next().value);antwort(e.source,result);
  });
  if(haupt())antwort(haupt(),{type:'hadesAufnahmeSchnittBereit'});
}
