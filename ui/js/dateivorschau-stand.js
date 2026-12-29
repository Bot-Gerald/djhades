// Ein Auftrag über die vorhandene Verbindung: Rechenergebnis und Callback sind getrennte Belege.
export function dateivorschauSteuerung({neueId,sende,stopBefehl,geaendert=()=>{},spaeter=setTimeout,loescheTimer=clearTimeout,aktuellerProjektStand=()=>null}) {
  let anfrage=null,stopId=null,wartung=null,telemetrie=null;
  // Ein Stopp zieht den offenen Auftrag zurück; die Engine beantwortet ihn trotzdem („durch neuere Absicht ersetzt“).
  let zurueckgezogen=null;
  let z={phase:'bereit',text:'Bereit zum Vorhören.',auftragId:null,name:'',masterAuftragId:null,position:null,frames:null,abtastrate:null};
  let projektKlang=null,vergleich=null;
  const standMarke=k=>k?.projekt&&k?.sicht?JSON.stringify([k.projekt,k.sicht]):null;
  function standBild() {
    if(!projektKlang)return {};
    let aktuell=null;
    try {
      const k=aktuellerProjektStand();
      const version=Number.isSafeInteger(k?.nr)?JSON.stringify([k.projekt,k.nr,k.revision]):null;
      if(version!==null&&vergleich?.version===version)aktuell=vergleich.marke;
      else {
        const text=typeof k?.sicht==='function'?k.sicht():k?.sicht;
        aktuell=standMarke({projekt:k?.projekt,sicht:typeof text==='string'?JSON.parse(text):text});
        vergleich={version,marke:aktuell};
      }
    }catch{vergleich=null;}
    return {projektStand:{projekt:projektKlang.projekt,editRevision:projektKlang.editRevision,revision:projektKlang.revision,tempoBpm:projektKlang.tempoBpm},standVeraltet:aktuell===null?null:aktuell!==projektKlang.marke};
  }
  const melde=()=>geaendert({...z,...standBild()});
  const timerAus=()=>{if(wartung!==null)loescheTimer(wartung);wartung=null;};
  function nimmStand() {
    if(!z.auftragId||telemetrie?.auftragId!==z.auftragId)return;
    const t=telemetrie;
    if(t.angewendet!==true)return;
    z={...z,position:t.position,frames:t.frames,abtastrate:t.abtastrate,
      phase:t.ausgabeAktiv!==true?'gestoppt':t.fertig===true?'fertig':'spielt',
      text:t.ausgabeAktiv!==true?'Vorhören gestoppt · Liveweg freigegeben.':t.fertig===true?'Vorschau zu Ende · Stopp gibt den Liveweg frei.':'Vorschau läuft.'};
    if(z.phase==='gestoppt')stopId=null;
  }
  return {
    bild:()=>({...z,...standBild(),beschäftigt:anfrage!==null,stopOffen:stopId!==null}),
    starten(baue,name) {
      if(anfrage!==null||stopId!==null)return {grund:'Der vorige Vorhörauftrag ist noch offen.'};
      const id=neueId();let b;
      try{b=baue(id);}catch(e){return {grund:e.message};}
      if(!b)return {grund:'Vorhören ist noch nicht verfügbar.'};
      // Die sichtbare Fassung stammt aus demselben tatsächlich gesendeten Auftrag.
      const k=b.kanonisch,marke=standMarke(k);
      const neuerKlang=marke?{marke,projekt:k.projekt,editRevision:k.editRevision,revision:k.revision,tempoBpm:k.sicht.tempo??b.tempo}:null;
      if(sende(b)===false)return {grund:'Keine Verbindung · nichts zum Vorhören gesendet.'};
      projektKlang=neuerKlang;vergleich=null;timerAus();anfrage=id;z={phase:'rechnet',text:'Vorschau wird vorbereitet …',auftragId:null,name,masterAuftragId:null,position:null,frames:null,abtastrate:null};
      wartung=spaeter(()=>{wartung=null;if(anfrage===id){z={...z,text:'Die Antwort steht noch aus · warten oder mit Stopp abbrechen.'};melde();}},60000);
      melde();return {id};
    },
    stoppen() {
      if(stopId!==null)return {grund:'Stopp ist bereits angefordert.'};
      const id=neueId();
      if(sende(stopBefehl(id))===false)return {grund:'Stopp nicht gesendet · Verbindung fehlt.'};
      stopId=id;zurueckgezogen=anfrage??zurueckgezogen;anfrage=null;timerAus();z={...z,phase:'stoppt',text:'Stopp angefordert · Bestätigung wird abgewartet.'};melde();return {id};
    },
    empfange(e) {
      if(e?.type==='status') {
        telemetrie=e.audio?.dateivorschau??null;
        if(z.auftragId&&telemetrie&&telemetrie.auftragId!==z.auftragId&&telemetrie.ausgabeAktiv===true&&telemetrie.angewendet===true) {
          z={...z,phase:'ersetzt',text:'Eine andere Dateivorschau verwendet den Ausgang.'};
        } else if(z.auftragId&&telemetrie===null&&['spielt','fertig','stoppt'].includes(z.phase)) {
          z={...z,phase:'unklar',text:'Vorschauzustand nicht mehr gemeldet · Gerätewechsel oder Verbindungswechsel.'};
        } else if(z.phase==='stoppt'){
          if(telemetrie?.ausgabeAktiv===false&&telemetrie.angewendet===true&&stopId===null){z={...z,phase:'gestoppt',text:'Vorhören gestoppt · Liveweg freigegeben.'};}
        } else nimmStand();
        melde();return false;
      }
      if(stopId!==null&&e?.id===stopId&&e?.type==='ok') {
        stopId=null;z={...z,phase:'stoppt',text:'Stopp angenommen · Audio-Callback wird abgewartet.'};
        // Erst tatsächliche Telemetrie gibt den Liveweg als frei aus.
        if(telemetrie?.ausgabeAktiv===false&&telemetrie.angewendet===true){
          z={...z,phase:'gestoppt',text:'Vorhören gestoppt · Liveweg freigegeben.'};
        }
        melde();return true;
      }
      if(stopId!==null&&e?.id===stopId&&e?.type==='error') {
        stopId=null;z={...z,phase:'unklar',text:'Stopp fehlgeschlagen: '+(e.message||'Keine Bestätigung.')};melde();return true;
      }
      if(zurueckgezogen!==null&&e?.id===zurueckgezogen&&e.type==='error'){zurueckgezogen=null;return true;}
      if(anfrage===null||e?.id!==anfrage)return false;
      if(e.type==='error') {
        anfrage=null;timerAus();z={...z,phase:'fehler',text:e.message||'Die Vorschau konnte nicht vorbereitet werden.'};melde();return true;
      }
      if(e.type!=='dateivorschauBereit')return false;
      if(typeof e.auftragId!=='string'||!Number.isSafeInteger(e.frames)||e.frames<=0||!Number.isFinite(e.abtastrate)||e.abtastrate<=0)return false;
      anfrage=null;timerAus();z={...z,phase:'angenommen',text:'Vorschau vorbereitet · Audio-Callback wird abgewartet.',
        auftragId:e.auftragId,name:e.name,frames:e.frames,abtastrate:e.abtastrate,masterAuftragId:e.masterAuftrag?.id??null};
      nimmStand();melde();return true;
    },
    getrennt(){anfrage=null;stopId=null;zurueckgezogen=null;timerAus();telemetrie=null;z={...z,phase:'unklar',text:'Verbindung getrennt · Vorhörzustand unbekannt.'};melde();},
  };
}

// Eine vorige PCM-Fassung bleibt erkennbar, auch wenn die Exportkarte geschlossen ist.
export function dateivorschauStandText(b) {
  const k=b?.projektStand;
  if(!k||!Number.isFinite(k.tempoBpm))return '';
  return k.tempoBpm.toLocaleString('de-DE')+' BPM · '+(b.standVeraltet===true?'vorheriger Projektstand':b.standVeraltet===false?'aktueller Projektstand':'Standvergleich ausstehend');
}
