/** Adapter: derselbe Editor, ausdrücklich verschiedene Besitzer und Speicherwege. */
import { ruesteEffektEditor } from './effekt-editor.js';
import { effektTat } from './effektfolge-modell.js';
import { symbol } from './symbole.js';

/**
 * Der leichte Befehl eines Wertreglers: ein Parameter eines Effekts der laufenden Folge. Ohne Revision — die
 * Engine findet den Effekt an seiner Kennung, und während eine Übernahme die Revision zählt, gälte der nächste
 * Zug sonst als veraltet.
 */
export function effektParamBefehl(ziel,effektId,param,wert) {
  if(!effektId||typeof param!=='string'||!Number.isFinite(wert)) return null;
  return {type:'effektParam',ziel,effekt:effektId,param,wert};
}

/** `tempo()` nennt das klingende Tempo des Decks: Die Bilder rechnen damit, das Dokument eines Decks trägt keins. */
export function deckEffektAdapter(deck,token,holen=globalThis.fetch.bind(globalThis),sende=null,tempo=null) {
  const ziel={art:'deck',deck},spurId=`deck:${deck}`;
  let stand=null;
  let undo=[],redo=[];
  const zurSicht = (antwort,effektId=null) => ({name:spurId,revision:antwort.revision,nr:0,effektId,
    streamGeneration:antwort.streamGeneration,verlauf:{rueckgaengig:undo.length,wiederholen:redo.length},
    dokument:{tracks:[{id:spurId,channel:{effects:antwort.effekte}}]},
    weg:`Deck ${deck.toUpperCase()}: EQ und Filter → Effekt des Kanals → diese Reihe → Fader → Send. Gesichert im benannten Pult.`});
  async function anfrage(methode,body) {
    const q=new URLSearchParams({token:token()});
    if(methode==='GET') q.set('ziel',JSON.stringify(ziel));
    const r=await holen(`/kanal-effekte?${q}`,{method:methode,cache:'no-store',
      ...(body?{headers:{'Content-Type':'application/json'},body:JSON.stringify(body)}:{})});
    if(!r.ok) throw Error(await r.text()||'Effektfolge wurde nicht bestätigt.');
    return r.json();
  }
  return {
    tempo,
    // Hören im Zug: derselbe Sendeweg wie jeder Pultregler.
    ...(typeof sende==='function'?{
      live:({effekt,feld,wert})=>effektParamBefehl(ziel,effekt?.id,feld,wert),
      sendeLive:sende,
    }:{}),
    projektStand:()=>stand??{name:spurId,revision:null,nr:0},
    wahl:()=>({spur:0,wort:`Deck ${deck.toUpperCase()}`}),
    spurIds:()=>[spurId],
    mitVerlauf:true,
    async leseStand() {
      const a=await anfrage('GET');
      if(stand&&(stand.revision!==a.revision||stand.streamGeneration!==a.streamGeneration)) {undo=[];redo=[];}
      stand=zurSicht(a);return stand;
    },
    async sendeTat(basis,inhalt) {
      if(inhalt.spurId!==spurId||basis.name!==spurId) throw Error('Effektziel wurde gewechselt.');
      const vorher=basis.dokument.tracks[0].channel.effects;
      const istUndo=inhalt.tat==='rueckgaengig',istRedo=inhalt.tat==='wiederholen';
      if((istUndo&&!undo.length)||(istRedo&&!redo.length)) throw Error('Kein eigener Effektschritt verfügbar.');
      const absicht=istUndo||istRedo?{tat:'folgeErsetzen',effekte:(istUndo?undo:redo).at(-1)}:inhalt;
      const neu=effektTat(vorher,absicht);
      const e=neu.effekte.find(e=>e.id===neu.effektId);
      const tat=absicht.tat==='folgeErsetzen'?{tat:'folgeErsetzen',effekte:neu.effekte}:inhalt.tat==='effektAnlegen'||inhalt.tat==='effektSetzen'
        ? {tat:inhalt.tat,effekt:e}
        : {tat:inhalt.tat,effektId:inhalt.effektId,...(inhalt.tat==='effektVerschieben'?{platz:inhalt.platz}:{})};
      let antwort=await anfrage('PUT',{ziel,erwartet:basis.revision,streamGeneration:basis.streamGeneration,...tat});
      const angenommen=antwort;
      for(let i=0;!antwort.angewendet&&i<50;i++) {
        await new Promise(resolve=>setTimeout(resolve,20));
        antwort=await anfrage('GET');
        if(antwort.revision!==angenommen.revision||antwort.streamGeneration!==angenommen.streamGeneration) {
          throw Error('Effektfolge wurde während der Übernahme geändert; erneut öffnen.');
        }
      }
      if(!antwort.angewendet) throw Error('Änderung angenommen; Callbackbestätigung steht aus. Effekte erneut öffnen.');
      if(istUndo) {undo.pop();redo.push(structuredClone(vorher));}
      else if(istRedo) {redo.pop();undo.push(structuredClone(vorher));}
      else {undo.push(structuredClone(vorher));undo=undo.slice(-32);redo=[];}
      stand=zurSicht(antwort,neu.effektId);
      return stand;
    },
  };
}

const deckEditors=new Map();
export function ruesteDeckEffektfolge(host,deck,token,sende=null,tempo=null) {
  const button=document.createElement('button');button.type='button';button.className='knopf knopf-schmal effektfolge-knopf';
  button.append(symbol('kette'));button.title='Effekte';button.setAttribute('aria-label',`Effekte von Deck ${deck.toUpperCase()} öffnen`);
  const adapter=deckEffektAdapter(deck,token,undefined,sende,tempo);
  const editor=deckEditors.get(deck)??ruesteEffektEditor({...adapter,kennung:`deck-${deck}`,zustand:()=>null});
  deckEditors.set(deck,editor);
  button.addEventListener('click',()=>{void editor.oeffne('kanal',button);});host.append(button);
  return editor;
}

export function seqEffektAdapter(holeEditor,stimme) {
  let stand=null;
  return {
    mitVerlauf:true,
    // Jede Klangsicherung schreibt eine Revision; das Fenster bleibt offen.
    schliessenBeiRevision:false,
    // Welche Spuren ein Takttor öffnen können: die anderen Stimmen desselben Sequenzers.
    torquellen:(dok,spurId)=>{
      const ids=[dok?.globalSequencer?.trackIds,...(dok?.decks??[]).map(d=>d.trackIds)].find(l=>l?.includes(spurId))??[];
      return ids.filter(id=>id!==spurId).map(id=>dok.tracks.find(t=>t.id===id))
        .filter(t=>t?.content?.kind==='instrument').map(t=>({wert:t.id,wort:t.name||t.id}));
    },
    /** Die gehörte Stelle im klingenden Muster, oder null im Stand. */
    lage:dok=>{
      const o=holeEditor()?.ort?.aktuell?.();
      if(!o?.spielt||!o.klingt||!Number.isFinite(o.klingtTick)) return null;
      return {tick:o.klingtTick,ppq:o.ppq??dok?.ppq??960,muster:o.klingt,projekt:holeEditor()?.schreibweg?.projekt?.()??dok,laenge:dok?.patterns?.find(m=>m.id===o.klingt)?.length?.tick??o.laengeTicks};
    },
    projektStand:()=>holeEditor()?.effektProjektStand()??{name:null,revision:null,nr:0},
    wahl:()=>({spur:stimme(),wort:`Sequenzer · Stimme ${stimme()+1}${holeEditor()?.kanalName?.(stimme())?` · ${holeEditor().kanalName(stimme())}`:''}`}),
    spurIds:doc=>{
      // Der beim Lesen gebundene Track bleibt das Ziel, auch bei gleichen Namen.
      const ids=Array(stimme()+1).fill(null);ids[stimme()]=stand?.spurId;return ids;
    },
    async leseStand(){stand=await holeEditor().effektStand(stimme());return stand;},
    async sendeTat(basis,tat,option){stand=await holeEditor().effektTat(basis,tat,option);return stand;},
    // Hören im Zug: Die Engine stellt den Wert in die gebaute Folge der Stimme; das Studio behält beim Loslassen.
    live:({effekt,feld,wert})=>holeEditor()?.effektLiveBefehl?.(stimme(),effekt?.id,feld,wert)??null,
    sendeLive:(befehl)=>holeEditor()?.effektLiveSenden?.(befehl)??false,
  };
}
