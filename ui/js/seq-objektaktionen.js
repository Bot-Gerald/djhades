/**
 * Ein Auftrag beginnt am musikalischen Objekt und bleibt an dessen Revision gebunden.
 *
 * Kopf = Objektplakette („Muster 1 · Bass“, ohne Dateiname und Revision), `x` schließt, Objekt, Zieldeck
 * und Modus als Segmente bzw. Deckplaketten, die Taten als Raster 2 × 4 mit Symbol und Kurzwort. Was ein
 * Objekt nicht kann, ist mit `sperre` gesperrt, und der Klick nennt den Grund (`tatMoeglich`).
 */
import { symbol } from './symbole.js';
import { seqBesitzer } from './seq-projekt.js';
import { seqObjektQuelle, seqObjektDuplizieren, seqObjektKlangkopie, seqObjektSchuetzen } from './seq-objekt-modell.js';
import { SEQ_TRANSFER_MODI, seqTransferWunsch, erstelleSeqTransfer } from './seq-transfer.js';
import { erstelleSeqObjektAblage } from './seq-objekt-ablage.js';
import { showCutWindow } from './einstellungen-schnitt-kontext.js';
import { orteDerSeite } from './orte.js';
import { sperre, benenne } from './geraet-werkzeuge.js';
import { spurNamen } from './seq-mixer-modell.js';

export const SEQ_OBJEKTE = Object.freeze([
  {wert:'stimme', wort:'Kanal', zeichen:'fader'},
  {wert:'muster', wort:'Muster', zeichen:'sequenzer'},
  {wert:'auswahl', wort:'Noten', zeichen:'noten'},
  {wert:'bereich', wort:'Bereich', zeichen:'region'},
  {wert:'projekt', wort:'Projekt', zeichen:null},
]);

/** Die Taten in ihrer Reihenfolge: Reihe 1 im Projekt, Reihe 2 hinaus. `satz` ist ihre `aria-description`. */
export const SEQ_TATEN = Object.freeze([
  {aktion:'duplizieren', wort:'Doppeln', zeichen:'doppeln', dauer:'dauerhaft', satz:'Doppeln wiederholt nur die gewählten Noten hinter ihrem Fenster.'},
  {aktion:'klangkopie', wort:'Klangkopie', zeichen:'kopie', dauer:'dauerhaft', satz:'Klangkopie übernimmt Instrument und Kanalparameter auf eine andere Stimme.'},
  {aktion:'variante', wort:'Variante', zeichen:'sichern', dauer:'dauerhaft', satz:'Varianten sichern das ganze Projekt samt Objektursprung.'},
  {aktion:'schutz', wort:'Schützen', zeichen:'schutz', dauer:'dauerhaft', satz:'Referenzschutz gilt dem enthaltenden Muster, bei „Projekt“ der ganzen Fassung.'},
  {aktion:'vorhoeren', wort:'Vorhören', zeichen:'kopfhoerer', dauer:'temporär', satz:'Isoliert vorhören, nur jetzt; andere laufende Quellen bleiben hörbar.'},
  {aktion:'deck', wort:'Aufs Deck', zeichen:'decks', dauer:'temporär', satz:'Belegte Decks werden abgewiesen.'},
  {aktion:'schnitt', wort:'Schnitt', zeichen:'klinge', dauer:'dauerhaft', satz:'Als eigenes Schnittprojekt in den Schnitt.'},
  {aktion:'export', wort:'Export', zeichen:'export', dauer:'dauerhaft', satz:'Als Datei in die Bibliothek.'},
]);

/**
 * Kann dieses Objekt diese Tat? `null` = ja, sonst der Grund als kurzer Satz (reine Funktion).
 * @param {string} tat `data-aktion` einer Tat ·
 * @param {string} art Objektart ·
 * @param {{noteIds?:string[]}} kontext
 */
export function tatMoeglich(tat, art, kontext = {}) {
  if (art === 'auswahl' && !(Array.isArray(kontext?.noteIds) && kontext.noteIds.length > 0)) return 'Zuerst Noten in der Piano Roll wählen';
  if (art === 'projekt' && ['duplizieren', 'klangkopie', 'vorhoeren', 'schnitt', 'export'].includes(tat)) return 'Nicht für das ganze Projekt';
  if ((art === 'muster' || art === 'bereich') && tat === 'klangkopie') return 'Klangkopie nur für einen Kanal oder Noten';
  return null;
}

/**
 * Was am bearbeiteten Muster selbst geschieht (Kopie, ×2, Schloss, Fassung), steht nur im „…“ neben den acht
 * Kacheln. Dieses Fenster hört ein Muster vor und gibt es hinaus.
 */
const NUR_AM_MUSTER = new Set(['duplizieren', 'klangkopie', 'variante', 'schutz']);
export const tatGezeigt = (tat, art) => art !== 'muster' || !NUR_AM_MUSTER.has(tat);

const MODUS_WORT = {'live-verbinden':'Live', momentaufnahme:'Moment', 'fest-rendern':'Fest', 'projekt-binden':'Projekt'};

export function ruesteSeqObjektaktionen(karte, {editor, decks, token, sitzung, exportFertig = () => {}}) {
  const el=(tag,klasse='',text='')=>Object.assign(document.createElement(tag),{className:klasse,textContent:text});
  const bild=(name,groesse=16)=>(typeof document.createElementNS==='function'?symbol(name,groesse):null);
  const dialog=el('dialog','seq-objektaktionen'); dialog.id='seq-objektaktionen';
  dialog.setAttribute('aria-labelledby','seq-objekt-titel');
  // Während eines Auftrags sind alle Felder gesperrt; den Fokus hält solange der
  // Dialog selbst statt <body>.
  dialog.tabIndex=-1;
  // Kopf: die Objektplakette und `x` oben rechts (wie die Gestenkarte).
  const kopf=el('header','seq-objekt-kopf');
  const titel=el('h2','seq-objekt-plakette'); titel.id='seq-objekt-titel';
  const titelBild=el('span','seq-objekt-plakettenbild');
  const quelle=el('span','seq-objekt-quelle');
  titel.append(titelBild,quelle);
  const schliessen=el('button','knopf seq-symbolknopf seq-objekt-zu');schliessen.type='button';
  { const b=bild('x'); if(b)schliessen.append(b); }
  benenne(schliessen,'Schließen');
  kopf.append(titel,schliessen);
  const felder=el('div','seq-objekt-felder'),aktionen=el('div','seq-objekt-knoepfe');
  aktionen.setAttribute('role','group');aktionen.setAttribute('aria-label','Taten');
  const status=el('p','seq-objekt-status'); status.setAttribute('role','status');
  const transfer=erstelleSeqTransfer({token,sitzung});
  const ablage=erstelleSeqObjektAblage({token,sitzung});
  let kontext=null, ausloeser=null, pending=false;
  let art='stimme', modus='momentaufnahme', zieldeck='';
  /** Eine Segmentreihe (`.segmentleiste`), genau ein Segment gedrückt. */
  const segmentreihe=(name,eintraege,beiWahl)=>{
    const g=el('div','segmentleiste seq-objekt-segmente');g.setAttribute('role','group');g.setAttribute('aria-label',name);
    const knoepfe=eintraege.map(([wert,wort,zeichen])=>{
      const b=el('button','');b.type='button';b.dataset.wert=wert;
      const s=zeichen?bild(zeichen):null; if(s)b.append(s);
      b.append(el('span','',wort));
      b.addEventListener('click',()=>{if(!b.disabled&&!pending)beiWahl(wert);});
      g.append(b);return b;
    });
    const zeige=(wert)=>{for(const b of knoepfe){const an=String(b.dataset.wert===wert);if(b.getAttribute('aria-pressed')!==an)b.setAttribute('aria-pressed',an);}};
    return {element:g,knoepfe,zeige};
  };
  const artReihe=segmentreihe('Objekt',SEQ_OBJEKTE.map(o=>[o.wert,o.wort,o.zeichen]),w=>{art=w;zeichneWahl();});
  artReihe.element.classList.add('seq-objekt-art');
  felder.append(artReihe.element);
  const zeitfeld=(text)=>{
    const label=el('label','seq-objekt-takt',text),input=el('input');input.type='number';input.min='1';input.step='1';
    label.append(input);return input;
  };
  const von=zeitfeld('Von Takt'),bis=zeitfeld('Bis Takt (exklusiv)');
  const taktZeile=el('div','seq-objekt-taktzeile');taktZeile.append(von.closest('label'),bis.closest('label'));
  felder.append(taktZeile);
  for(const f of [von,bis])f.addEventListener('input',()=>zeichneKopf());
  const deckZeile=el('div','seq-objekt-deckzeile');
  const deckMarke=el('span','seq-objekt-marke');{const b=bild('decks');if(b)deckMarke.append(b);}benenne(deckMarke,'Zieldeck');
  const deckGruppe=el('div','seq-objekt-decks');deckGruppe.setAttribute('role','group');deckGruppe.setAttribute('aria-label','Zieldeck');
  const modusReihe=segmentreihe('Modus',SEQ_TRANSFER_MODI.map(m=>[m.wert,MODUS_WORT[m.wert]??m.name,null]),w=>{modus=w;zeichneWahl();});
  modusReihe.element.classList.add('seq-objekt-modus');
  deckZeile.append(deckMarke,deckGruppe,modusReihe.element);
  felder.append(deckZeile);
  const wirkung=el('p','seq-objekt-wirkung');
  felder.append(wirkung);
  const klangzielfeld=el('label','seq-objekt-klangziel','Klangkopie auf'),klangziel=el('select');
  klangzielfeld.append(klangziel);felder.append(klangzielfeld);
  /** Die Taten: Symbol, Kurzwort, für Vorleser die Dauer, „nur jetzt“ als Uhr. */
  const taten=new Map();
  for(const t of SEQ_TATEN){
    const k=el('button','knopf seq-symbolknopf seq-objekt-tat');k.type='button';k.dataset.aktion=t.aktion;
    const s=bild(t.zeichen);if(s)k.append(s);
    const wort=el('span','seq-objekt-tatwort',t.wort),dauer=el('span','seq-unsichtbar',` · ${t.dauer}`);
    const uhr=el('span','seq-objekt-uhr');{const u=bild('uhr',12);if(u)uhr.append(u);}uhr.setAttribute('aria-hidden','true');
    k.append(wort,dauer,uhr);
    k.setAttribute('aria-description',t.satz);
    aktionen.append(k);taten.set(t.aktion,{knopf:k,dauer,uhr,tat:t});
  }
  const pruefen=el('button','knopf','Transfer lesend prüfen');pruefen.type='button';pruefen.hidden=true;
  // Ein laufender Transfer lässt sich hier abbrechen. Der Knopf steht nur da,
  // solange ein Deckauftrag läuft, und bleibt dann als einziger frei.
  const abbrechen=el('button','knopf','Transfer abbrechen');abbrechen.type='button';abbrechen.hidden=true;
  abbrechen.dataset.rolle='transfer-abbrechen';
  const vorschauStop=el('button','knopf','Vorschau anhalten');vorschauStop.type='button';vorschauStop.hidden=true;
  const schnittLink=el('button','knopf','Schnitt öffnen');schnittLink.type='button';schnittLink.hidden=true;
  const fuss=el('div','seq-objekt-fuss');fuss.append(abbrechen,pruefen,vorschauStop,schnittLink);
  schnittLink.addEventListener('click',async()=>{
    if(pending||schnittLink.disabled)return;
    // Der Schnitt ist der Reiter daneben.
    const orte=orteDerSeite();
    if(orte){dialog.close();orte.zeige('schnitt');return;}
    schnittLink.disabled=true;
    try {
      const wo=await showCutWindow();
      if(wo==='schnitt')status.textContent='Offenes Schnittfenster angesprochen – dort das gesicherte Schnittprojekt öffnen.';
    } catch(e) {status.textContent=e.message;}
    finally {schnittLink.disabled=false;}
  });
  dialog.append(kopf,felder,aktionen,status,fuss);karte.append(dialog);
  abbrechen.addEventListener('click',async()=>{
    if(abbrechen.disabled)return;
    abbrechen.disabled=true;
    try{await transfer.abbrechen();status.textContent='Abbruch angefordert · der Auftrag endet ohne Deckübernahme; eine fertige Übergabedatei wird entfernt.';}
    catch(e){status.textContent=e.message;abbrechen.disabled=false;}
  });
  const transferSatz=e=>{
    const q=e.deckquelle,b=q.loopBisFrame,v=q.loopVonFrame;
    return `Bestätigt · ${MODUS_WORT[q.modus]??q.modus} · Deck ${e.deck.toUpperCase()}`
      + `${Number.isSafeInteger(b)?` · Loop ${v}–${b} Frames bei ${q.abtastrate} Hz`:''}`
      + `${q.neuereFassungVorhanden?' · neuere Fassung vorhanden':''}`;
  };
  pruefen.addEventListener('click',async()=>{
    if(pending)return;pending=true;pruefen.disabled=true;
    try{status.textContent=transferSatz(await transfer.pruefen());}catch(e){status.textContent=e.message;}
    finally{pending=false;pruefen.disabled=false;pruefen.hidden=!transfer.zustand().operationId;}
  });
  // Ein Doppelklick schickt den Halt nur einmal; die Sperre gilt bis zur Quittung.
  let haelt=false;
  async function vorschauAnhalten(){
    if(haelt||vorschauStop.hidden)return;
    haelt=true;vorschauStop.disabled=true;
    try{await editor.vorschauStoppen();
      vorschauStop.hidden=true;status.textContent='Vorschau angehalten.';}catch(e){status.textContent=e.message;}
    finally{haelt=false;vorschauStop.disabled=false;}
  }
  vorschauStop.addEventListener('click',()=>{if(!pending)void vorschauAnhalten();});
  /** Die Objektplakette: Symbol der Art und „Muster 1 · Bass“ — ohne Projektdatei und Revision. */
  function zeichneKopf(){
    if(!kontext)return;
    const owner=seqBesitzer(kontext.stand.projekt,kontext.stand.adresse);
    const spur=owner.spuren.find(t=>t.id===kontext.trackId);
    const muster=`Muster ${kontext.platz+1}`,spurname=spur?spurNamen(kontext.stand.projekt,kontext.stand.adresse).get(spur.id)??spur.name:kontext.trackId??'';
    const n=kontext.noteIds?.length??0;
    const text=art==='projekt'?'Projekt':art==='muster'?muster:art==='bereich'?`${muster} · Takt ${von.value}–${bis.value}`
      :art==='auswahl'?`${muster} · ${spurname} · ${n} ${n===1?'Note':'Noten'}`:`${muster} · ${spurname}`;
    if(quelle.textContent!==text)quelle.textContent=text;
    const zeichen=SEQ_OBJEKTE.find(o=>o.wert===art)?.zeichen;
    titelBild.replaceChildren(...(zeichen&&bild(zeichen)?[bild(zeichen)]:[]));
  }
  function zeichneWahl(){
    const m=SEQ_TRANSFER_MODI.find(m=>m.wert===modus);
    wirkung.textContent=m?.wirkung??'';
    artReihe.zeige(art);modusReihe.zeige(modus);
    for(const p of deckGruppe.children){const an=String(p.dataset.deck===zieldeck);if(p.getAttribute('aria-pressed')!==an)p.setAttribute('aria-pressed',an);}
    taktZeile.hidden=art!=='bereich';
    klangzielfeld.hidden=!['stimme','auswahl'].includes(art);
    // „Nur jetzt“: Vorhören immer, Aufs Deck bei Live und Moment. Die Dauer bleibt für Vorleser im Knopf.
    const deckDauer=modus==='live-verbinden'?'live':modus==='momentaufnahme'?'temporär':'dauerhaft';
    const d=taten.get('deck');if(d.dauer.textContent!==` · ${deckDauer}`)d.dauer.textContent=` · ${deckDauer}`;
    for(const [aktion,{knopf,uhr,dauer,tat}] of taten){
      uhr.hidden=!(aktion==='vorhoeren'||(aktion==='deck'&&deckDauer!=='dauerhaft'));
      knopf.hidden=!tatGezeigt(aktion,art);
      // Der Name trägt die Dauer mit (Vorleser), sichtbar ist nur das Kurzwort.
      sperre(knopf,tatMoeglich(aktion,art,{noteIds:kontext?.noteIds}),`${tat.wort}${dauer.textContent}`);
    }
    zeichneKopf();
  }
  function objekt(){
    if(!kontext)throw Error('Zuerst ein Objekt öffnen.');
    const ppq=kontext.stand.projekt.ppq;
    return seqObjektQuelle(kontext.stand,kontext.platz,kontext.trackId,art,{
      noteIds:kontext.noteIds,vonTick:(Number(von.value)-1)*ppq*4,bisTick:(Number(bis.value)-1)*ppq*4});
  }
  function schliesse(){if(pending)return;dialog.close();ausloeser?.focus({preventScroll:true});}
  schliessen.addEventListener('click',schliesse);
  dialog.addEventListener('cancel',e=>{if(pending)e.preventDefault();});
  dialog.addEventListener('keydown',e=>e.stopPropagation());
  // Die isolierte Vorschau gehört zum Dialog: Wer ihn schließt, will sie nicht im
  // Hintergrund weiterhören. Escape und `x` gleich.
  dialog.addEventListener('close',()=>{void vorschauAnhalten();ausloeser?.focus({preventScroll:true});});
  deckGruppe.addEventListener('click',e=>{
    const p=e.target.closest('[data-deck]');if(!p||p.disabled||pending)return;
    zieldeck=zieldeck===p.dataset.deck?'':p.dataset.deck;zeichneWahl();
  });
  aktionen.addEventListener('click',async e=>{
    const k=e.target.closest('[data-aktion]');if(!k||k.disabled||pending)return;
    // Gesperrt mit Grund: Der Klick nennt ihn (statt still nichts zu tun).
    if(k.getAttribute('aria-disabled')==='true'){status.textContent=k.dataset.grund||'Für dieses Objekt nicht möglich';return;}
    try{
      const o=objekt(),tat=k.dataset.aktion;
      const wunsch=tat==='deck'?seqTransferWunsch(o,{deck:zieldeck,modus}):null;
      pending=true;status.textContent='Auftrag läuft …';dialog.setAttribute('aria-busy','true');
      dialog.focus({preventScroll:true});
      for(const feld of dialog.querySelectorAll('button,input,select'))feld.disabled=feld!==abbrechen;
      abbrechen.hidden=!wunsch;abbrechen.disabled=false;
      const ergebnis=await editor.objektAktion(o,async(haken)=>{
        const {aendern,variante,stand}=haken;
        if(tat==='duplizieren')return aendern(p=>seqObjektDuplizieren(p,o.quelle.seqDeck,o));
        if(tat==='klangkopie')return aendern(p=>seqObjektKlangkopie(p,o.quelle.seqDeck,o,klangziel.value));
        if(tat==='schutz')return aendern(p=>seqObjektSchuetzen(p,o.quelle.seqDeck,o));
        if(tat==='variante')return variante(`Variante ${crypto.randomUUID().slice(0,12)}`);
        if(['vorhoeren','schnitt','export'].includes(tat))return ablage.starten(tat,stand,o,haken);
        return transfer.starten(wunsch);
      },{geaendert:['duplizieren','klangkopie','schutz'].includes(tat),klangLaden:tat==='klangkopie'});
      if(wunsch){
        status.textContent=transferSatz(ergebnis);
      }else if(tat==='vorhoeren'){
        vorschauStop.hidden=false;
        status.textContent=`Isolierte Objektvorschau · ${ergebnis.frames} Frames bei ${ergebnis.abtastrate} Hz · ${ergebnis.aufraeumhinweis||'temporäre Projektkopie entfernt'}. Andere laufende Quellen bleiben hörbar; für einen Einzelvergleich vorher anhalten.`;
      }else if(tat==='schnitt'){
        schnittLink.hidden=false;status.textContent=`In Schnitt als „${ergebnis.name}“ gesichert · dort dieses Projekt öffnen. Quellrevision und Bereich sind erhalten.`;
      }else if(tat==='export'){
        const dateiname=ergebnis.pfad?.split(/[\\/]/).at(-1);
        exportFertig({...ergebnis,name:dateiname});
        status.textContent=`Export bestätigt · ${dateiname??'in der Bibliothek'} · ${ergebnis.aufraeumhinweis||'temporäre Projektkopie entfernt'}`;
      }else status.textContent=tat==='variante'?`Variante „${ergebnis.name}“ gesichert · ganzes Projekt mit Objektursprung.`
        :tat==='schutz'?'Referenzschutz gesichert · spätere Änderungen erzeugen eine Variante.'
          :tat==='klangkopie'?'Klangkopie gesichert · Zielnoten und Routing erhalten.'
            :'Noten gedoppelt · über den Projektverlauf rückgängig.';
      // Nach einem Schreibgriff gehört die alte Quelle nicht dem nächsten Klick.
      if(['duplizieren','klangkopie','schutz'].includes(tat)){
        kontext=editor.objektKontext();zeichneKopf();
      }
    }catch(fehler){status.textContent=fehler.message??String(fehler);}
    finally{
      pending=false;dialog.setAttribute('aria-busy','false');
      pruefen.hidden=!transfer.zustand().operationId;
      // Hatte der Abbruchknopf den Fokus, geht er zurück an die Aktion, nicht an body.
      abbrechen.hidden=true;
      for(const feld of dialog.querySelectorAll('button,input,select'))feld.disabled=false;
      k.focus({preventScroll:true});
    }
  });
  return {
    oeffnen(wahl,knopf){
      const q=editor.objektKontext();
      // Ohne Projekt an dieser Adresse gibt es kein Objekt.
      if(!q){editor.objektVersuch?.();return;}
      kontext=q;ausloeser=knopf;art=SEQ_OBJEKTE.some(o=>o.wert===wahl)?wahl:'stimme';
      const owner=seqBesitzer(q.stand.projekt,q.stand.adresse),muster=owner.muster[q.platz];
      von.value='1';bis.value=String(muster.length.tick/(q.stand.projekt.ppq*4)+1);
      // Die Plaketten der Decks: Buchstabe in der Deckfarbe, der Spielpunkt kommt aus `html[data-spielt]`.
      zieldeck='';
      deckGruppe.replaceChildren(...decks().map(d=>{
        const p=el('button','deck-plakette seq-objekt-deck',d.kurz.toUpperCase());p.type='button';p.dataset.deck=d.kurz;
        benenne(p,`Deck ${d.kurz.toUpperCase()}${d.laeuft?' spielt · wird abgewiesen':''}`);return p;
      }));
      klangziel.replaceChildren();
      const namen=spurNamen(q.stand.projekt,q.stand.adresse);
      for(const [value,text] of [['','Bitte wählen'],...owner.spuren.filter(t=>t.id!==q.trackId).map(t=>[t.id,namen.get(t.id)??t.name??t.id])]){
        const option=el('option','',text);option.value=value;klangziel.append(option);
      }
      klangziel.value='';
      status.textContent=q.gesperrt?(q.grund||'Das Projekt ist noch gesperrt.'):'';
      zeichneWahl();dialog.showModal();
      (artReihe.knoepfe.find(b=>b.dataset.wert===art)??schliessen).focus();
    },
    verbindungReset(){transfer.verbindungReset();if(dialog.open)status.textContent='Verbindung unterbrochen · Quelle erneut öffnen, unbestätigte Ziele prüfen.';},
  };
}
