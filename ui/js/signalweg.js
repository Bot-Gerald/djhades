import {signalwegBild, signalAuftraege, signalZielText, VERFOLGBARE_REGLER} from './signalweg-modell.js';
import {regelquellen, REGELQUELL_ZEILEN, REGELQUELL_BLINDE_FLECKEN} from './regelquelle-modell.js';

const STUFEN = [
  ['quelle','Quelle'],['eq','Trim · EQ · Filter'],['insert','Kanal-FX'],['fader','Kanalfader'],['crossfader','Crossfader'],
  ['send','Kanal-Send'],['fx','Master-FX'],['masterEq','Master-EQ · Filter'],['summe','Summe'],['ausgang','Ausgang'],
];
const text = (el,s) => {if(el && el.textContent!==s)el.textContent=s;};
/** So lange nach dem Loslassen wird geprüft, ob die Hand fertig ist, bevor der letzte Wert verfolgt nachgeht. */
const NACHREICHEN_MS = 350;
/** Ein Bild je Bild: im Browser über `requestAnimationFrame`, ohne Browser sofort (Prüfungen ohne DOM). */
const bildPlanen = typeof requestAnimationFrame === 'function' ? (fn) => requestAnimationFrame(fn) : (fn) => fn();

/**
 * Ein Lesebild der vorhandenen Regler. Es besitzt keine zweite Verbindung und sendet beim Öffnen nichts.
 *
 * Die Tafel zeichnet nur, wenn sie offen ist, und höchstens einmal je Bild; zugeklappt zieht sie nur ihre Wartemarke
 * nach.
 */
export function ruesteSignalweg(wurzel,{fokus=()=>{},name=()=>'',handAmRegler=()=>false,nachreichen=null}={}) {
  if(!wurzel)return {sende(){},vorbereiten(b){return b;},verbindung(){},steuerAntwort(){return null;},letztesZiel(){return true;},empfange(){return [];},mischung(){},getrennt(){}};
  const feld=wurzel.querySelector('[data-signalweg=inhalt]'),wahl=wurzel.querySelector('[data-signalweg=deck]');
  const knoepfe=new Map(),zahlen=new Map();
  const knopf=(id)=>{const b=document.createElement('button');b.type='button';b.className='signalweg-stufe';b.dataset.stufe=id;
    const titel=document.createElement('strong');titel.textContent=STUFEN.find(s=>s[0]===id)[1];
    const wert=document.createElement('span');wert.className='signalweg-wert';b.append(titel,wert);knoepfe.set(id,b);zahlen.set(id,wert);
    b.addEventListener('click',()=>{const ziel=fokus(wahl.value,id);if(ziel){rueckweg.hidden=false;rueckweg.dataset.stufe=id;}});return b;};
  const zeile=(titel,ids)=>{const r=document.createElement('div');r.className='signalweg-zeile';const t=document.createElement('span');t.className='signalweg-wegname';t.textContent=titel;r.append(t);
    ids.forEach((id,i)=>{if(i){const p=document.createElement('span');p.className='signalweg-pfeil';p.setAttribute('aria-hidden','true');p.textContent='→';r.append(p);}r.append(knopf(id));});return r;};
  feld.append(zeile('Kanal',['quelle','eq','insert','fader','crossfader']));
  const pegel=document.createElement('div');pegel.className='signalweg-messung';
  for(const [id,titel] of [['vor','Vor Fader · nach Kanal-FX'],['nach','Nach Fader · vor Crossfader'],['masterVor','Vor Ausgang'],['masterNach','Nach Ausgang'],['reduktion','Schutzabsenkung']]){
    const box=document.createElement('span'),label=document.createElement('span'),wert=document.createElement('output');box.className='signalweg-messpunkt';label.textContent=titel;wert.dataset.messpunkt=id;box.append(label,wert);zahlen.set(id,wert);pegel.append(box);
  }
  feld.append(pegel);
  const zweige=document.createElement('div');zweige.className='signalweg-zweige';
  zweige.append(zeile('Hauptweg',['masterEq']));
  zweige.append(zeile('Abzweig nach Crossfader',['send','fx']));
  const rueck=document.createElement('div');rueck.className='signalweg-rueckweg';rueck.textContent='↳ FX-Rückweg hinter Master-EQ / Filter addiert';zweige.append(rueck);
  // An den Kanälen vorbei: Schnittfläche, Sequenzer auf der Summe, Mikrofon, Testton - Lesetext, kein Regler.
  const direkt=document.createElement('div');direkt.className='signalweg-zeile signalweg-direkt';const direktName=document.createElement('span');direktName.className='signalweg-wegname';direktName.textContent='Direkt in die Summe';
  const direktWert=document.createElement('output');direktWert.dataset.signalweg='direkt';direkt.append(direktName,direktWert);zweige.append(direkt);feld.append(zweige);
  feld.append(zeile('Hauptweg + FX-Rückweg',['summe','ausgang']));
  const info=document.createElement('p');info.className='signalweg-info';info.dataset.signalweg='info';feld.append(info);
  // Nur sichtbar, wenn der Kanal etwas anderes anlegt als der Regler zeigt.
  const grund=document.createElement('p');grund.className='signalweg-grund';grund.dataset.signalweg='grund';grund.hidden=true;feld.append(grund);
  // Was eine Rohzahl bedeutet, steht offen, aber nur, wenn sie es gerade misst (die Zahlen selbst in der Klappe unten).
  const folge=document.createElement('p');folge.className='signalweg-folge';folge.dataset.signalweg='folge';folge.hidden=true;feld.append(folge);
  const meldung=document.createElement('p');meldung.className='signalweg-meldung';meldung.setAttribute('role','status');meldung.dataset.signalweg='meldung';feld.append(meldung);
  // Regelquelle: wer stellt gerade? Nur aus dem gemeldeten Stand, nie aus einer Quittung — die Meldung darüber bleibt
  // der einzige Ort, an dem „angewendet“ steht.
  const quellen=document.createElement('section');quellen.className='signalweg-quellen';quellen.dataset.signalweg='quellen';quellen.setAttribute('aria-label','Regelquelle');
  const quellenTitel=document.createElement('p');quellenTitel.className='signalweg-quellen-titel';quellenTitel.textContent='Regelquelle';
  const quellenBeleg=document.createElement('p');quellenBeleg.className='signalweg-quellen-beleg';quellenBeleg.textContent='Stand der Engine · nicht einzeln im Audioblock bestätigt';
  const quellenListe=document.createElement('ul');quellenListe.className='signalweg-quellenliste';
  const quellenZeilen=new Map();
  for(const id of REGELQUELL_ZEILEN){
    const li=document.createElement('li'),name=document.createElement('span'),kern=document.createElement('span'),wort=document.createElement('strong'),text=document.createElement('span'),grund=document.createElement('span');
    li.className='signalweg-quelle';li.dataset.regler=id;name.className='signalweg-quelle-name';kern.className='signalweg-quelle-kern';wort.className='signalweg-quelle-wort';text.className='signalweg-quelle-text';grund.className='signalweg-quelle-grund';
    kern.append(wort,text);li.append(name,kern,grund);quellenListe.append(li);quellenZeilen.set(id,{li,name,wort,text,grund});
  }
  const blind=document.createElement('details');blind.className='signalweg-blind';
  const blindKopf=document.createElement('summary');blindKopf.textContent='Was diese Anzeige nicht weiß';
  const blindListe=document.createElement('ul');
  for(const satz of REGELQUELL_BLINDE_FLECKEN){const li=document.createElement('li');li.textContent=satz;blindListe.append(li);}
  blind.append(blindKopf,blindListe);quellen.append(quellenTitel,quellenBeleg,quellenListe,blind);feld.append(quellen);
  // Rohdiagnosen hinter einer eigenen Klappe, zugeklappt per Vorgabe. Nur gemeldete Felder; fehlt eins, steht „—“ statt einer
  // erfundenen Null.
  const roh=document.createElement('details');roh.className='signalweg-roh';roh.dataset.signalweg='roh';
  const rohKopf=document.createElement('summary');rohKopf.textContent='Rohdiagnose';
  const rohListe=document.createElement('dl');const rohWerte=new Map();
  for(const [id,titel] of [['auftraege','Eigene Regleraufträge'],['transport','Transport angefordert / angewendet'],['strom','Audiostrom Generation · Herzschlag'],['quelle','Quelle: PCM-Vorrat · Unterläufe · Fehlframes · Lücken · Abbrüche'],['ausgabe','Ausgabe: Unterläufe (xruns) · Gerätefehler']]){
    const dt=document.createElement('dt'),dd=document.createElement('dd');dt.textContent=titel;dd.dataset.roh=id;dd.textContent='—';rohListe.append(dt,dd);rohWerte.set(id,dd);
  }
  roh.append(rohKopf,rohListe);feld.append(roh);
  const zahlOder=(x)=>Number.isSafeInteger(x)?String(x):'—';
  const daten=(el,k,v)=>{if(el.dataset[k]!==v)el.dataset[k]=v;};
  const rueckweg=document.createElement('button');rueckweg.type='button';rueckweg.className='knopf knopf-still knopf-schmal signalweg-zurueck';rueckweg.hidden=true;rueckweg.textContent='Zurück zum Signalweg';
  // Der Rückweg bleibt am Fensterrand erreichbar, auch wenn der Kanal auf eine andere Karte führt.
  document.body.append(rueckweg);rueckweg.addEventListener('click',()=>{wurzel.open=true;wurzel.scrollIntoView({block:'center'});knoepfe.get(rueckweg.dataset.stufe)?.focus({preventScroll:true});rueckweg.hidden=true;});
  let bildBestellt=false;
  const zugeklappt=()=>wurzel.open===false;
  const planeZeichnen=()=>{if(bildBestellt)return;bildBestellt=true;bildPlanen(()=>{bildBestellt=false;if(zugeklappt())wartemarke();else zeichnen();});};
  const auftraege=signalAuftraege({beiStand:planeZeichnen});
  function wartemarke(){wurzel.dataset.wartet=String(auftraege.bild(wahl.value).offen.length>0);}
  function zeichnen(){
    const alle=auftraege.bild(wahl.value),stand=alle.stand,decks=stand.decks??[];
    const liste=decks.map(d=>d.deck).join(',');
    if(Array.isArray(stand.decks)&&wahl.dataset.liste!==liste){const bisher=wahl.value;wahl.replaceChildren(...decks.map(d=>{const o=document.createElement('option');o.value=d.deck;o.textContent='Deck '+d.deck.toUpperCase();return o;}));if(decks.some(d=>d.deck===bisher))wahl.value=bisher;wahl.dataset.liste=liste;}
    const d=decks.find(x=>x.deck===wahl.value),bild=signalwegBild({...stand,deck:d});
    const werte={...bild,eq:bild.trim+' · '+bild.eq,quelle:bild.quelle+(name(wahl.value)?' · '+name(wahl.value):'')+(bild.sequenzer?' · '+bild.sequenzer:'')};
    knoepfe.get('quelle').title=bild.sequenzer?'Gemeldeter Sequenzerstatus. Das laufende und das bearbeitete Muster können verschieden sein.':'';
    for(const [id,wert] of zahlen)text(wert,werte[id]??'—');
    for(const [id,b] of knoepfe){b.dataset.aktiv=String(id==='eq'?bild.eqAktiv:id==='insert'?bild.insertAktiv:id==='fx'?bild.fxAktiv:id==='masterEq'?bild.masterEqAktiv:id==='ausgang'?(bild.reduziert||bild.vorschau):false);b.dataset.wartet=String(auftraege.bild(wahl.value).offen.some(x=>x.stufe===id));
      // Angelegt statt gewünscht: weicht der Faktor vom Regler ab oder ist der Kanal dort stumm, steht es am Schritt.
      daten(b,'abweichung',String(id==='fader'?bild.faderWeicht===true:id==='send'?bild.sendWeicht===true:false));
      daten(b,'stumm',String(id==='fader'?bild.faderStumm===true:id==='crossfader'?bild.xfadeStumm===true:false));}
    text(direktWert,bild.direkt??'—');daten(direktWert,'aktiv',String(bild.direktAktiv===true));
    text(grund,bild.wirksamGrund??'');if(grund.hidden!==!bild.wirksamGrund)grund.hidden=!bild.wirksamGrund;
    const aktualisiert=auftraege.bild(wahl.value);
    // Die Rohzahlen und ihre Bedeutung. „Audioquelle liefert zu langsam“ nur, wenn das Deck gerade wartet
    // (`wartetAufQuelle`) oder die Pumpe einen Block aufgegeben hat (`streamAufgegeben`, der Satz der Engine).
    const au=stand.audio,mitQuelle=Number.isSafeInteger(d?.ladeGeneration),z0=(x)=>mitQuelle?String(Number.isSafeInteger(x)?x:0):'—';
    text(rohWerte.get('auftraege'),aktualisiert.offen.length+' offen · '+aktualisiert.offen.filter(x=>x.angenommen).length+' angenommen · '+aktualisiert.fehler.length+' ohne Bestätigung');
    text(rohWerte.get('transport'),zahlOder(d?.transportAngefordert)+' / '+zahlOder(d?.transportAngewendet));
    text(rohWerte.get('strom'),zahlOder(au?.streamGeneration)+' · '+zahlOder(au?.herzschlag));
    text(rohWerte.get('quelle'),(mitQuelle?zahlOder(d?.pcmVorratFrames)+' Frames':'—')+' · '+z0(d?.streamUnterlaeufe)+' · '+z0(d?.streamFehlframesGesamt)+' · '+z0(d?.streamLueckenAnzahl)+' · '+z0(d?.streamAbbrueche));
    text(rohWerte.get('ausgabe'),zahlOder(au?.xruns)+' · '+zahlOder(au?.fehlerZaehler));
    const folgeText=typeof d?.streamAufgegeben==='string'&&d.streamAufgegeben?d.streamAufgegeben
      :d?.laeuft===true&&d?.wartetAufQuelle===true?'Audioquelle liefert zu langsam: Das Deck wartet auf lesbares Material.':'';
    text(folge,folgeText);if(folge.hidden!==!folgeText)folge.hidden=!folgeText;
    const offen=aktualisiert.offen.map(x=>{const t=x.titel??STUFEN.find(s=>s[0]===x.stufe)?.[1]??x.stufe;const wert=signalZielText(x);return t+': Ziel '+wert+' · '+(x.angenommen?'angenommen, Abgleich läuft':'wartet');});
    const fehler=aktualisiert.fehler.map(x=>(x.titel??STUFEN.find(s=>s[0]===x.stufe)?.[1]??x.stufe)+': '+x.text);
    text(info,bild.tempo+' · '+bild.pfl);
    text(meldung,[...offen,...fehler].join(' · ')||(aktualisiert.angewendet.length?(aktualisiert.angewendet.length===1?'Eigener Auftrag im fertigen Audioblock angewendet':aktualisiert.angewendet.length+' eigene Regleraufträge in fertigen Audioblöcken angewendet')+(aktualisiert.abgeglichen.length?' · Weitere Reglerwerte abgeglichen; Audioanwendung dafür nicht einzeln bestätigt':''):aktualisiert.abgeglichen.length?'Reglerwerte abgeglichen · Audioanwendung nicht einzeln bestätigt':d?'Einstellungen gemeldet · Pegel an den beschrifteten Messpunkten':'Warte auf Audiostatus'));
    meldung.dataset.fehler=String(fehler.length>0);wurzel.dataset.wartet=String(offen.length>0);wurzel.dataset.deck=wahl.value;
    // Die Regelquelle liest denselben Stand wie das Bild darüber und rechnet nur dort neu, wo sich ein Wert ändert (kein Timer, kein Poll).
    for(const z of regelquellen({deck:d,decks:stand.decks,mischung:stand.mischung,sequenzer:stand.sequenzer,schnitt:stand.schnitt})){
      const r=quellenZeilen.get(z.id);if(!r)continue;
      daten(r.li,'quelle',z.quelle);daten(r.li,'beleg',z.beleg);daten(r.li,'hinweis',String(z.grund!==''));
      text(r.name,z.titel);text(r.wort,z.wort);text(r.text,z.text);text(r.grund,z.grund);
    }
  }
  // Die offene Tafel ist breiter als die Masterkarte und darf darum nicht in der Pultkachel liegen, die ihren Inhalt
  // abschneidet: Sie geht in die oberste Ebene (Popover), Lage und Breite rechnet das CSS am Griff (Anker). Kein Timer,
  // keine Messung im Skript.
  const tafel=wurzel.querySelector('.klappe-tafel');
  const ebene=!!tafel&&typeof tafel.showPopover==='function';
  if(ebene)tafel.popover='manual';
  const oben=()=>{if(!ebene)return;const offen=tafel.matches(':popover-open');if(wurzel.open&&!offen)tafel.showPopover();else if(!wurzel.open&&offen)tafel.hidePopover();};
  wahl.addEventListener('change',zeichnen);wurzel.addEventListener('toggle',()=>{oben();zeichnen();});zeichnen();
  // Live-Werte eines Zuges: unverfolgt hinaus, der letzte je Ziel wird nachgereicht, wenn die Hand fertig ist.
  const liveIds=new Set(),letzte=new Map();let nachTimer=null;
  const zielSchluessel=(b)=>[b.type,b.deck??'',b.band??''].join('|');
  const pruefeNachreichen=()=>{nachTimer=null;if(handAmRegler()){nachTimer=setTimeout(pruefeNachreichen,NACHREICHEN_MS);return;}
    const liste=[...letzte.values()];letzte.clear();for(const b of liste)nachreichen?.(b);};
  return {...auftraege,
    vorbereiten(b){
      if(nachreichen&&b&&VERFOLGBARE_REGLER.has(b.type)&&handAmRegler()){
        liveIds.add(b.id);if(liveIds.size>256)liveIds.delete(liveIds.values().next().value);
        letzte.set(zielSchluessel(b),b);if(!nachTimer)nachTimer=setTimeout(pruefeNachreichen,NACHREICHEN_MS);return b;
      }
      // Ein Befehl ohne Hand auf dasselbe Ziel ist neuer als der gemerkte Zugwert: Der darf ihn nicht überschreiben
      // (etwa die Kill-Taste über `setEq` kurz nach einem Bandzug).
      if(b)letzte.delete(zielSchluessel(b));
      return auftraege.vorbereiten(b);
    },
    sende(b,gesendet=true){if(liveIds.delete(b?.id)&&gesendet)return;auftraege.sende(b,gesendet);},
  };
}
