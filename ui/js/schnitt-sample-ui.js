import { quelleNeuBeobachten, quellenCacheSchluessel, quelleStand, quelleBesitzGilt } from './quellen-fassung.js';
import { slicePadPlan, slicePadUebertragung } from './schnitt-sample-transfer.js';
import { hole } from './wellenform.js';
import { token } from './websocket.js';
import { SEQ_STIMMEN, DECK_KUERZEL } from './protocol.js';
import { sliceGemerkt, sliceMerken, sliceMerkerZurueck } from './seq-adresse.js';

export function ruesteSampleTransfer({ wurzel, zustand, sende, neueId, anordnen = () => {} }) {
  if (!wurzel) return null;
  const el=(tag,id,text,klasse)=>{const n=document.createElement(tag);if(id)n.id=id;if(text)n.textContent=text;if(klasse)n.className=klasse;return n;};
  const box=el('details','schnitt-pad-transfer','','schnitt-pad-transfer');
  const summary=el('summary',null,'Auswahl auf Sampler-Stimmen');
  const inhalt=el('div',null,'','schnitt-pad-inhalt');
  const hint=el('p',null,'1–32 gewählte Clips werden in Zeitreihenfolge als Originalausschnitte mit Blenden übertragen. Spur- und Mastereffekte bleiben im Schnitt. Deckziele erscheinen erst nach Aktivieren des Sequenzers im Pult.','karte-hinweis');
  const auswahl=el('p','schnitt-pad-auswahl','','karte-hinweis');
  const zielLabel=el('label',null,'Sampler');const ziel=el('select','schnitt-pad-ziel');ziel.append(new Option('Global',''));zielLabel.append(ziel);
  const startLabel=el('label',null,'Ab Stimme');const start=el('select','schnitt-pad-start');
  for(const s of SEQ_STIMMEN)start.append(new Option(s.name,s.wert));startLabel.append(start);
  const felder=el('div',null,'','schnitt-pad-felder');felder.append(zielLabel,startLabel);
  const vorbereiten=el('button','schnitt-pad-vorbereiten','Auswahl prüfen','knopf knopf-still knopf-schmal');vorbereiten.type='button';
  const liste=el('ol','schnitt-pad-liste','','schnitt-pad-liste');
  const senden=el('button','schnitt-pad-senden','Stimmen ersetzen','knopf knopf-schmal');senden.type='button';senden.disabled=true;
  const undo=el('button','schnitt-pad-rueckweg','Diese Übernahme zurücknehmen','knopf knopf-still knopf-schmal');undo.type='button';undo.hidden=true;undo.disabled=true;
  const stand=el('p','schnitt-pad-stand','','karte-hinweis');stand.setAttribute('role','status');
  const link=el('a','schnitt-pad-pult','Zum Sampler im Pult','knopf knopf-still knopf-schmal');link.href='./index.html?sampler=global';link.target='_top'; // im Reiter die Seite um den Rahmen
  // Gesichert wird im Projekt des Sequenzers.
  const BEHALTEN=' „Zum Sampler im Pult“ übernimmt sie ins Projekt des Sequenzers und sichert sie.';
  const ende=el('p',null,'„Stimmen ersetzen“ übernimmt die gezeigten Ausschnitte direkt. Es gibt keine zusätzliche Rückfrage.'+BEHALTEN,'karte-hinweis');
  inhalt.append(hint,auswahl,felder,vorbereiten,liste,senden,undo,stand,ende,link);box.append(summary,inhalt);wurzel.append(box);
  let plan=null,basis=null,prueft=false,verbunden=false,decksSchluessel='';
  const zielStaende=new Map();

  const auswahlStempel=()=>{const z=zustand();return JSON.stringify([z.projekt,z.ids,z.modell]);};
  const zielInfo=()=>zielStaende.get(ziel.value||'global')||null;
  const zielStempel=()=>{const z=zielInfo();return z?JSON.stringify([z.stimmen,z.clips,z.clipNamen,z.clipAusschnitte]):'unbestaetigt';};
  const stempel=()=>{const z=zustand();return JSON.stringify([auswahlStempel(),z.modell.clips.filter(c=>z.ids.includes(c.id)).map(c=>[quellenCacheSchluessel(c.pfad),quelleStand(c.pfad).nummer]),zielStempel()]);};
  // Die Slice-Merker entstehen erst nach dem einen Ok für den ganzen Stapel.
  const sliceWerte=zeilen=>zeilen.map(z=>({nr:SEQ_STIMMEN.findIndex(s=>s.wert===z.stimme),anfang:z.ausschnitt.anfang,laenge:z.ausschnitt.laenge,abtastrate:z.ausschnitt.abtastrate}));
  const merke=zeilen=>{
    if(!zeilen.length||zeilen.some(z=>z.stand!=='bestaetigt'))return false;
    const werte=sliceWerte(zeilen);
    return werte.every(z=>z.nr>=0)?sliceMerken(zeilen[0].seqDeck,werte):false;
  };
  let merkerRueckweg=null;
  const transfer=slicePadUebertragung({sende,neueId,beiStand:b=>{
    let meldung=b.meldung;
    if(b.letztesErgebnis==='stapelOk'&&b.rueckwegId){
      const deck=b.rueckwegDeck||null,nachher=sliceWerte(b.zeilen),vorher=sliceGemerkt(deck)||[];
      const gespeichert=merke(b.zeilen);
      merkerRueckweg={id:b.rueckwegId,deck,vorher,nachher,gespeichert};
    } else if(b.letztesErgebnis==='rueckwegOk'&&merkerRueckweg){
      if(!merkerRueckweg.gespeichert)meldung+=' Die lokale Slice-Anzeige war nicht gespeichert; es gab dort nichts zurückzusetzen.';
      else {
        const lokal=sliceMerkerZurueck(merkerRueckweg.deck,merkerRueckweg.vorher,merkerRueckweg.nachher);
        if(!lokal.gespeichert)meldung+=' Die lokale Slice-Anzeige konnte nicht gespeichert werden.';
        else if(lokal.konflikt.length)meldung+=' Neuere lokale Slice-Merker blieben unverändert; wiederhergestellt wurden nur unveränderte Werte.';
        else meldung+=' Die lokale Slice-Anzeige wurde ebenfalls zurückgesetzt.';
      }
      merkerRueckweg=null;
    } else if(['rueckwegVerworfen','unbekannt'].includes(b.letztesErgebnis)&&!b.rueckwegId){
      merkerRueckweg=null;
    }
    stand.textContent=meldung;zeichneZeilen(b.zeilen);zeichneGriffe();
  }});
  function vorhandeneStimme(zielstand, stimme) {
    if(!zielstand)return 'Zielstand wird noch von der Engine bestätigt.';
    const nr=SEQ_STIMMEN.findIndex(s=>s.wert===stimme),d=zielstand.clipAusschnitte?.[nr];
    if(nr<0||((Number(zielstand.clips)||0) & (1<<nr))===0)return 'bisher frei';
    const name=zielstand.clipNamen?.[nr]||'Sample ohne Dateinamen';
    const dauer=Number.isSafeInteger(d?.laenge)&&Number.isSafeInteger(d?.abtastrate)&&d.abtastrate>0
      ? ` · ${d.laenge} Frames, ${(d.laenge/d.abtastrate).toFixed(2)} s` : '';
    return `bisher: ${name}${dauer}`;
  }
  // Trägt der Clip keinen eigenen Namen, ist der Name schon der Dateiname und steht nicht zweimal da.
  const dateiVon=pfad=>String(pfad??'').split(/[\\/]/).pop()||'';
  const STAND_TEXT={bestaetigt:'bestätigt',unbestaetigt:'unbestätigt',zurueckgenommen:'zurückgenommen'};
  function zeichneZeilen(zeilen) {
    liste.replaceChildren(...zeilen.map((z,i)=>{
      const li=el('li',null,'','schnitt-pad');li.dataset.stand=z.stand||'bereit';li.dataset.clip=z.clipId;
      const nr=el('strong',null,String(i+1));const title=el('span',null,z.stimmname+' ← '+z.name);
      const datei=dateiVon(z.pfad),quelle=datei&&datei!==z.name?datei+' · ':'';
      const d=z.ausschnitt,standText=STAND_TEXT[z.stand]||z.stand||'bereit';const klein=el('small',null,quelle+'Original #'+d.anfang+' · '+d.laenge+' Frames · '+d.abtastrate+' Hz · '+standText);
      const vorher=el('small',null,z.vorher||'');
      li.append(nr,title,klein,vorher);return li;
    }));
    anordnen();
  }
  function zeichneGriffe() {
    const busy=prueft||transfer.bild().laeuft;
    link.href='./index.html?sampler='+encodeURIComponent(ziel.value||'global');
    ende.textContent=(ziel.value?'Die gewählten Stimmen des aktivierten Deck-Sequenzers werden ersetzt.':'Die gewählten Stimmen werden ersetzt.')+' „Stimmen ersetzen“ überträgt alles auf einmal; es gibt keine zusätzliche Rückfrage.'+BEHALTEN;
    const z=zustand();auswahl.textContent=z.ids.length+' Clip'+(z.ids.length===1?'':'s')+' ausgewählt · Reihenfolge nach Zeit, dann Spur';
    const zi=zielInfo();
    hint.textContent=zi
      ? `1–32 Clips in Zeitreihenfolge · ${zi.stimmen} aktive Sampler-Stimmen bestätigt. Bei mehr Ausschnitten bitte die Stimmenzahl im Pult erhöhen; sie wird hier nie automatisch geändert. Spur- und Mastereffekte bleiben im Schnitt.`
      : 'Warte auf einen bestätigten Engine-Status mit aktiver Stimmenzahl und Belegung des gewählten Samplerziels.';
    vorbereiten.disabled=busy||!verbunden||!zi;ziel.disabled=busy;start.disabled=busy||!zi;
    // Der Bericht kommt zehnmal je Sekunde, auch wenn niemand hinsieht: Geschrieben wird nur, was sich ändert.
    for(let i=0;i<start.options.length;i++){const aus=!zi||i>=zi.stimmen;if(start.options[i].disabled!==aus)start.options[i].disabled=aus;}
    senden.disabled=busy||!verbunden||!zi||!plan||ziel.selectedOptions[0]?.disabled===true;
    senden.textContent=plan?plan.length+' Stimme'+(plan.length===1?'':'n')+' ersetzen':'Stimmen ersetzen';
    const rueckweg=transfer.bild();
    undo.hidden=!rueckweg.rueckwegId;
    undo.disabled=busy||!verbunden||!rueckweg.rueckwegId;
    undo.textContent=rueckweg.rueckwegDeck
      ? 'Diese Übernahme zurücknehmen (Deck '+rueckweg.rueckwegDeck.toUpperCase()+')'
      : 'Diese Übernahme zurücknehmen';
  }
  function verwerfen() {plan=null;basis=null;if(!transfer.bild().laeuft)liste.replaceChildren();zeichneGriffe();}
  ziel.addEventListener('change',verwerfen);start.addEventListener('change',verwerfen);
  vorbereiten.addEventListener('click',async()=>{
    if(prueft||transfer.bild().laeuft)return;
    prueft=true;plan=null;const ausgang=JSON.stringify([auswahlStempel(),zielStempel()]);basis=null;zeichneGriffe();stand.textContent='Original-Abtastrate und Ausschnitte werden geprüft …';
    const z=zustand(),clips=z.modell.clips.filter(c=>z.ids.includes(c.id));
    try {
      const zielstand=zielInfo();
      if(!zielstand)throw Error('Die Engine hat für dieses Samplerziel noch keine aktive Stimmenzahl und Belegung bestätigt.');
      if(z.ids.length<1||z.ids.length>SEQ_STIMMEN.length)throw Error('Ein bis 32 Audioclips auswählen.');
      if(ziel.selectedOptions[0]?.disabled)throw Error('Der gewählte Sampler ist nicht mehr verfügbar.');
      const quellen=new Map();
      for(const pfad of new Set(clips.map(c=>c.pfad))) {
        const besitz={stand:quelleNeuBeobachten(pfad)};
        const w=await hole('/wellenform-datei?pfad='+encodeURIComponent(pfad)+'&token='+encodeURIComponent(token()));
        if(typeof w.quellenFassung!=='string'||!w.quellenFassung.trim())throw Error('Die Engine nennt keine bestätigte Quellenfassung. Erneut prüfen.');
        quellen.set(pfad,{pfad,abtastrate:w.abtastrate,frames:w.frames,quellenFassung:w.quellenFassung,besitz});
      }
      if(JSON.stringify([auswahlStempel(),zielStempel()])!==ausgang)throw Error('Auswahl oder bestätigte Zielbelegung wurde inzwischen geändert. Erneut prüfen.');
      if(!verbunden||ziel.selectedOptions[0]?.disabled||!zielInfo())throw Error('Das gewählte Samplerziel ist nicht mehr bestätigt verfügbar.');
      if([...quellen.values()].some(q=>!quelleBesitzGilt(q.besitz)||q.besitz.stand.fassung!==q.quellenFassung))throw Error('Eine Originalquelle wurde inzwischen neu geladen. Erneut prüfen.');
      basis=stempel();
      plan=slicePadPlan(z.modell,z.ids,quellen,start.value,ziel.value||null,zielstand.stimmen)
        .map(e=>({...e,vorher:vorhandeneStimme(zielstand,e.stimme)}));zeichneZeilen(plan);
      stand.textContent='Bereit für '+(ziel.value?'Deck '+ziel.value.toUpperCase():'den globalen Sampler')+'. Die oben genannten Stimmen werden ersetzt.';
    }catch(e){plan=null;stand.textContent=e.message;}finally{prueft=false;zeichneGriffe();}
  });
  senden.addEventListener('click',()=>{
    if(!plan)return;
    if(stempel()!==basis){verwerfen();stand.textContent='Seit der Prüfung wurde weitergearbeitet. Erneut prüfen.';return;}
    transfer.starte(plan);plan=null;zeichneGriffe();
  });
  undo.addEventListener('click',()=>transfer.rueckgaengig());
  function status(e) {
    if(e.type!=='status')return;
    const vorher=zielStempel();
    verbunden=true;
    zielStaende.clear();
    if(Number.isInteger(e.sequenzer?.stimmen)&&e.sequenzer.stimmen>=1&&e.sequenzer.stimmen<=SEQ_STIMMEN.length)
      zielStaende.set('global',e.sequenzer);
    const ds=(e.decks||[]).filter(d=>d.inhalt==='sequenzer'&&d.sequenzer).map(d=>d.deck).filter(d=>DECK_KUERZEL.includes(d));
    for(const d of e.decks||[])if(ds.includes(d.deck)&&Number.isInteger(d.sequenzer?.stimmen)&&d.sequenzer.stimmen>=1&&d.sequenzer.stimmen<=SEQ_STIMMEN.length)
      zielStaende.set(d.deck,d.sequenzer);
    const key=ds.join(',');
    if(key!==decksSchluessel){decksSchluessel=key;const vorher=ziel.value;ziel.replaceChildren(new Option('Global',''),...ds.map(d=>new Option('Deck '+d.toUpperCase(),d)));if(vorher&&!ds.includes(vorher)){const o=new Option('Deck '+vorher.toUpperCase()+' fehlt',vorher);o.disabled=true;ziel.append(o);}ziel.value=vorher;}
    if(plan&&vorher!==zielStempel()){verwerfen();stand.textContent='Stimmenzahl oder Samplebelegung des Ziels wurde geändert. Bitte erneut prüfen.';}
    zeichneGriffe();
  }
  zeichneGriffe();
  return {
    empfange(e){status(e);return transfer.empfange(e);},
    aktualisiere(){if(plan&&stempel()!==basis){verwerfen();stand.textContent='Auswahl geändert · erneut prüfen.';}else zeichneGriffe();},
    getrennt(){verbunden=false;plan=null;transfer.getrennt();zeichneGriffe();},
  };
}
