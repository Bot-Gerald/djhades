/** Vorhandene Projekt-, Vorhör- und Exportwege; keine Änderung der Quellfassung. */
import { seqObjektSchnittDokument } from './seq-objekt-modell.js';
import { projektRumpf } from './seq-projekt.js';

export function erstelleSeqObjektAblage({token,sitzung,fetch:hole=globalThis.fetch,uuid=()=>crypto.randomUUID()}={}) {
  const url=(name,parameter={})=>`/projekt?${new URLSearchParams({token:token(),name,...parameter})}`;
  async function antwort(name,parameter={},optionen){
    const r=await hole(url(name,parameter),optionen),text=await r.text();
    if(!r.ok)throw Error(text||`Projektanschluss antwortet mit ${r.status}.`);
    let daten;try{daten=JSON.parse(text);}catch{daten=null;}
    return {daten,revision:r.headers.get('x-hades-revision'),text};
  }
  return {
    async starten(tat,stand,objekt,{befehl,neueId}){
      if(!['vorhoeren','schnitt','export'].includes(tat))throw Error('Unbekannter Objektweg.');
      const suffix=uuid(),name=`${tat==='schnitt'?'Schnittobjekt':'Objektprobe'} ${suffix.slice(0,12)}`;
      const {projekt,clipId}=seqObjektSchnittDokument(stand,objekt,name,suffix);
      let geschrieben=false;
      try{
        const r=await antwort(name,{format:'kanonisch',erwartet:'neu',sitzung:String(sitzung())},
          {method:'PUT',headers:{'Content-Type':'application/json'},body:projektRumpf(projekt)});
        if(!r.revision)throw Error(`Schreibstand für „${name}“ nicht bestätigt. Projektliste prüfen.`);
        geschrieben=true;
        // Numerische Revision und sichtbarer Schnitt kommen aus demselben gespeicherten Stand.
        const kanonisch=await antwort(name,{format:'kanonisch'});
        if(kanonisch.revision!==r.revision)throw Error('Das abgeleitete Objektdokument wurde inzwischen geändert.');
        const editRevision=kanonisch.daten?.editRevision;
        if(!Number.isSafeInteger(editRevision))throw Error('Die numerische Objektrevision fehlt.');
        if(tat==='schnitt')return {name,revision:r.revision,projekt:kanonisch.daten};
        let ergebnis;
        if(tat==='vorhoeren'){
          ergebnis=await befehl({type:'musterVorhoeren',id:neueId(),projekt:name,editRevision,studio:true,
            ziel:{muster:objekt.quelle.musterId,instanz:{pfad:[],clip:clipId}}},'dateivorschauBereit');
        }else{
          const sicht=await antwort(name,{format:'legacy'});
          if(sicht.revision!==r.revision)throw Error('Die Exportsicht gehört zu einer anderen Objektrevision.');
          ergebnis=await befehl({type:'schnittRendern',id:neueId(),name:`Objektexport ${suffix.slice(0,12)}`,
            tempo:projekt.tempo[0].bpm,tempoKarte:projekt.tempo,clips:[],
            kanonisch:{projekt:name,editRevision,revision:r.revision,sicht:sicht.daten},
            ziel:'schnittmix',ueberschreiben:false},'schnittFertig');
        }
        // Erst nach der fertigen PCM-/Dateiquittung ist die private Quelle entbehrlich.
        let aufraeumhinweis='';
        try{
          const aktuell=await antwort(name,{format:'kanonisch'});
          if(aktuell.revision!==r.revision)aufraeumhinweis=`Temporäres Projekt „${name}“ wurde geändert und bleibt erhalten.`;
          else{
            const cleanup=await hole(url(name),{method:'DELETE'});
            if(!cleanup.ok)aufraeumhinweis=`Temporäres Projekt „${name}“ konnte nicht entfernt werden.`;
          }
        }catch{aufraeumhinweis=`Temporäres Projekt „${name}“ konnte nicht geprüft und entfernt werden.`;}
        return {...ergebnis,aufraeumhinweis};
      }catch(e){
        if(geschrieben)e.message+=` · Eigenes Objektdokument „${name}“ bleibt zur Prüfung erhalten.`;
        throw e;
      }
    },
  };
}
