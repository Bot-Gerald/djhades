/** Schmale Transfergrenze. Der Drahtvertrag liegt ausschließlich hier. */

/**
 * Was einer gerechneten Übergabe fehlt: Sie greift vor den Bussen des Sequenzers ab, also auch vor dessen Grundpegel
 * (`SEQ_GRUNDPEGEL` 0,8 sind 1,9 dB). Mit allen Bussen rechnet nur der Export „Ausgeben“. Verglichen wird mit dem
 * Stück, wie es gebaut ist: Wie leise man das Studio hört, trägt keine Übergabe.
 */
export const SEQ_TRANSFER_TROCKEN = 'ohne Raum, Delay, Pumpen und Summenkette, 1,9 dB lauter als gebaut';
/** Auch „Live“ kommt am Deck in voller Stärke an: Wer das Studio leise hört, soll es vor dem Klick lesen. */
const LAUT = 'Am Deck gilt sein Fader, nicht die Lautstärke des Studios.';
const WIE_GEBAUT = `${SEQ_TRANSFER_TROCKEN}. Wie gebaut rechnet „Ausgeben“. ${LAUT}`;
export const SEQ_TRANSFER_MODI = Object.freeze([
  {wert:'live-verbinden', name:'Live', wirkung:`Spielt mit dem Studio mit, ohne Raum und Delay. ${LAUT}`},
  {wert:'momentaufnahme', name:'Momentaufnahme', wirkung:`Nur jetzt: ein Loop vom Stand dieses Augenblicks, ${WIE_GEBAUT}`},
  {wert:'fest-rendern', name:'Fest', wirkung:`Bleibt: eine Audiodatei, ${WIE_GEBAUT}`},
  {wert:'projekt-binden', name:'Projekt', wirkung:`Bleibt: Das Deck merkt sich das Projekt, ${WIE_GEBAUT}`},
]);

export function seqTransferWunsch(objekt, {modus, deck} = {}) {
  if (!objekt?.quelle?.revision) throw Error('Die bestätigte Quellenrevision fehlt.');
  if (!SEQ_TRANSFER_MODI.some(m => m.wert === modus)) throw Error('Einen Transfermodus wählen.');
  if (!/^[a-p]$/.test(deck ?? '')) throw Error('Zuerst ein Zieldeck wählen.');
  const b = objekt.bereich;
  const live=modus==='live-verbinden';
  if(live&&['bereich','auswahl'].includes(objekt.art))throw Error('Live verbindet ganze Stimmen oder die laufende Folge. Für Notenauswahl und Bereich Momentaufnahme wählen.');
  if(!live&&b&&(b.start.subTick!==0||b.end.subTick!==0))throw Error('Der Transferkern übernimmt ganze Ticks. Für diese Subtick-Auswahl zuerst einen Tickbereich wählen.');
  return {quelle:{projekt:live?null:objekt.quelle.projekt,projektId:objekt.quelle.projektId,
    revision:objekt.quelle.revision,musterId:objekt.art==='projekt'?null:objekt.quelle.musterId,
    seqDeck:objekt.quelle.seqDeck==='global'?null:objekt.quelle.seqDeck},
    auswahl:{...structuredClone(objekt.auswahl),trackIds:['stimme','auswahl'].includes(objekt.art)?[...objekt.auswahl.trackIds]:[]},
    bereich:live||!b?null:{vonTick:b.start.tick,bisTick:b.end.tick},
    modus, abgriff:live?'nach-spurkanal-vor-sendfx':'nach-spurkanal-vor-master',
    ziel:{deck}, konfliktregel:'nur-wenn-leer'};
}

/**
 * Kein Retry einer unbestätigten Mutation, auch nach Wiederverbindung nicht. HTTP
 * und Ereignisse bleiben als Grenze injizierbar.
 */
export function erstelleSeqTransfer({token, fetch:hole = globalThis.fetch, fristMs = 120000,
  pause = ms => new Promise(resolve=>setTimeout(resolve,ms))} = {}) {
  let generation=0,pending=false,offen=null,zuletzt=null,unklar=false,putVersucht=false;
  const url=werte=>`/seq-transfer?${new URLSearchParams({token:token(),...werte})}`;
  async function request(werte,optionen,signal){
    if(optionen?.method==='PUT')putVersucht=true;
    const r=await hole(url(werte),{...optionen,signal});
    if([404,405,501].includes(r.status)){
      if(optionen?.method==='PUT')putVersucht=false;
      throw Error('Die Übergabe geht gerade nicht: Ziel oder Auftrag fehlt.');
    }
    const text=await r.text();let e;
    try{e=JSON.parse(text);}catch{throw Error(text||'Keine lesbare Transferantwort.');}
    if(!r.ok){if(optionen?.method==='PUT')putVersucht=false;throw Error(e.grund??e.message??`Transfer abgewiesen (${r.status}).`);}
    return e;
  }
  async function poll(signal,folge){
    while(true){
      const e=await request({operationId:offen.id},null,signal);
      if(generation!==folge)throw Error('Verbindung erneuert · Auftrag lesend prüfen.');
      if(e.operationId!==offen.id)throw Error('Die Engine hat einen anderen Transferauftrag gemeldet.');
      if(['gescheitert','abgelehnt','abgebrochen'].includes(e.status)){
        offen=null;unklar=false;putVersucht=false;throw Error(e.ergebnis?.grund??e.grund??`Transfer ${e.status}.`);
      }
      if(e.status==='angewendet'){
        const q=e.ergebnis,w=offen.wunsch;
        if(q?.deck!==w.ziel.deck||q.modus!==w.modus||q.quelle?.revision!==w.quelle.revision)throw Error('Bestätigte Deckquelle passt nicht zum Auftrag. Ziel prüfen.');
        const deck=await request({deck:w.ziel.deck},null,signal);
        if(generation!==folge||deck.quelle?.operationId!==e.operationId||deck.generation!==q.generation
            ||deck.quelle.deck!==q.deck||deck.quelle.modus!==q.modus||deck.quelle.quelle?.revision!==q.quelle.revision){
          zuletzt=offen;offen=null;unklar=false;putVersucht=false;
          throw Error('Transfer abgeschlossen; eine neuere Quelle liegt auf dem Zieldeck. Aktuelles Ziel prüfen.');
        }
        zuletzt=offen;offen=null;unklar=false;return {...e,deck:q.deck,deckquelle:deck.quelle};
      }
      await pause(250);
      if(signal.aborted)throw new DOMException('Zeit abgelaufen','AbortError');
    }
  }
  async function lauf(tat){
    if(pending)throw Error('Ein Transferauftrag läuft noch.');pending=true;putVersucht=false;
    const controller=new AbortController(),timer=setTimeout(()=>controller.abort(),fristMs),folge=generation;
    try{return await tat(controller.signal,folge);}
    catch(e){
      if(offen||putVersucht||unklar){unklar=true;throw Error(`Transfer ${offen?.id??'ohne bestätigte Auftragsnummer'}: Ergebnis unbekannt. Ziel prüfen; Auftrag lesend prüfen, keinen neuen senden. ${e.message}`);}
      throw e;
    }finally{clearTimeout(timer);pending=false;}
  }
  return {
    verbindungReset(){generation++;},
    zustand:()=>({pending,unklar,operationId:offen?.id??zuletzt?.id??null}),
    /**
     * Bricht den laufenden Auftrag ab. Die Engine prüft vor dem Ring-Push erneut. Die
     * Rückmeldung kommt über den laufenden Statusweg (`gescheitert`).
     */
    async abbrechen(){
      const id=offen?.id;
      if(!id)throw Error('Noch keine bestätigte Auftragsnummer — der Abbruch geht erst, wenn die Engine den Auftrag angenommen hat.');
      const r=await hole(`/seq-transfer/abbrechen?${new URLSearchParams({token:token(),operationId:id})}`,{method:'POST'});
      const text=await r.text();let e=null;
      try{e=JSON.parse(text);}catch{e=null;}
      if(!r.ok)throw Error(e?.grund??e?.message??`Abbruch abgewiesen (${r.status}).`);
      return e;
    },
    pruefen(){if(pending)return Promise.reject(Error('Ein Transferauftrag läuft noch.'));if(!offen)offen=zuletzt;if(!offen)return Promise.reject(Error('Keine bestätigte Auftragsnummer vorhanden. Zieldeck prüfen.'));return lauf(poll);},
    starten(wunsch){
      if(offen||unklar)return Promise.reject(Error('Zuerst den unbestätigten Transfer lesend prüfen. Kein neuer Auftrag wurde gesendet.'));
      return lauf(async(signal,folge)=>{
        // Die Live-Revision gehört dem tatsächlich gespielten Snapshot. Gespeicherte
        // Quellen behalten dagegen exakt die beim Objektklick gewählte Revision.
        const parameter=wunsch.quelle.projekt?{projekt:wunsch.quelle.projekt}:{};
        if(wunsch.quelle.seqDeck)parameter.seqDeck=wunsch.quelle.seqDeck;
        const gelesen=await request(parameter,null,signal),q=gelesen.quelle;
        if(generation!==folge)throw Error('Verbindung erneuert. Quelle erneut öffnen.');
        if(q?.projektId!==wunsch.quelle.projektId||wunsch.quelle.projekt&&q.revision!==wunsch.quelle.revision)throw Error('Die gewählte Quellfassung hat gewechselt. Quelle neu öffnen.');
        if(wunsch.modus==='live-verbinden'&&wunsch.quelle.musterId&&(q.musterId!==wunsch.quelle.musterId||gelesen.kette))throw Error('Bearbeitetes Muster und gespielte Folge weichen ab. Für dieses Muster Momentaufnahme wählen.');
        const w=structuredClone(wunsch);w.quelle.revision=q.revision;
        const e=await request({}, {method:'PUT',headers:{'Content-Type':'application/json'},body:JSON.stringify(w)},signal);
        if(typeof e.operationId!=='string'||!e.operationId){unklar=true;throw Error('Keine Auftragsnummer bestätigt. Ziel prüfen.');}
        offen={id:e.operationId,wunsch:w};
        if(generation!==folge)throw Error('Verbindung erneuert · Auftrag lesend prüfen.');
        return poll(signal,folge);
      });
    },
  };
}
