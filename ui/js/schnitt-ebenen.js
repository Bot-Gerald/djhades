import { ebenenNavigation, ebeneKindPfad, ebeneNotenZiel, ebeneBeschnitt, ebeneKrumenText, zeitBeats, zeitAusBeats, patternAblegenWunsch, patternTeilenWunsch } from './schnitt-ebenen-modell.js';

export function ruesteEbenen({wurzel,stand,lesen,tat,notenOeffnen,verlauf,merken}) {
  const baue=(tag,id,text,klasse)=>{const e=document.createElement(tag);if(id)e.id=id;if(text)e.textContent=text;if(klasse)e.className=klasse;return e;};
  const knopf=(id,text,aktion)=>{const b=baue('button',id,text,'knopf knopf-still knopf-schmal');b.type='button';if(aktion)b.addEventListener('click',aktion);return b;};
  const schirm=baue('dialog','schnitt-ebenen','','schnitt-ebenen');schirm.setAttribute('aria-labelledby','schnitt-ebenen-titel');
  const titel=baue('h2','schnitt-ebenen-titel','Abschnitte & Muster','karte-titel');
  const zu=knopf('schnitt-ebenen-zu','Zur Schnittfläche',()=>schirm.close());
  const kopf=baue('div',null,'','schnitt-ebenen-kopf');kopf.append(titel,zu);
  const brot=baue('nav','schnitt-ebenen-pfad');brot.setAttribute('aria-label','Abschnittspfad');
  const info=baue('p','schnitt-ebenen-info','','karte-hinweis');
  const verbindung=baue('p','schnitt-ebenen-geltung','','karte-hinweis');
  const flaeche=baue('div','schnitt-ebenen-flaeche','','schnitt-ebenen-flaeche');
  const auswahl=baue('section','schnitt-ebenen-auswahl','','schnitt-ebenen-auswahl');
  const entkoppeln=knopf('schnitt-ebenen-entkoppeln','Abschnitt eigenständig machen · alle Wiederholungen',async()=>{
    const b=nav.bild();if(!b.pfad.length)return;
    await mutation({tat:'entkoppeln',pfad:b.pfad},'Abschnitt entkoppeln');
  });
  const erneut=knopf('schnitt-ebenen-aktualisieren','Gesicherten Stand neu lesen',()=>void nav.oeffnen(nav.bild().pfad));
  const undo=knopf('schnitt-ebenen-undo','Projekt: zurücknehmen',()=>void fahre('rueckgaengig'));
  const redo=knopf('schnitt-ebenen-redo','Projekt: wiederholen',()=>void fahre('wiederholen'));
  const werkzeuge=baue('div',null,'','schnitt-ebenen-aktionen');werkzeuge.append(entkoppeln,erneut,undo,redo);
  const meldung=baue('p','schnitt-ebenen-stand','','karte-hinweis');meldung.setAttribute('role','status');

  const ablage=baue('details','schnitt-ebenen-ablegen','','schnitt-ebenen-ablegen');
  ablage.append(baue('summary',null,'Vorhandenes Muster als Clip ablegen'));
  const ablageFelder=baue('div',null,'','schnitt-ebenen-aktionen');
  const wahlFeld=(id,text)=>{const l=baue('label',null,text),s=baue('select',id);l.append(s);ablageFelder.append(l);return s;};
  const ablageMuster=wahlFeld('schnitt-ebenen-ablegen-muster','Musterquelle '),ablageSpur=wahlFeld('schnitt-ebenen-ablegen-spur','Instrumentenspur ');
  const zahlFeld=(id,text,v)=>{const l=baue('label',null,text),i=baue('input',id);i.type='number';i.min='0';i.step='any';i.value=String(v);l.append(i);ablageFelder.append(l);return i;};
  const ablageStart=zahlFeld('schnitt-ebenen-ablegen-start','Start lokal (Beats) ',0),ablageDauer=zahlFeld('schnitt-ebenen-ablegen-dauer','Dauer (Beats) ',4);
  const ablageHaken=(id,text,an)=>{const l=baue('label',null),i=baue('input',id);i.type='checkbox';i.checked=an;l.append(i,text);ablageFelder.append(l);return i;};
  const ablageLoop=ablageHaken('schnitt-ebenen-ablegen-loop',' Wiederholen',true),ablageEigen=ablageHaken('schnitt-ebenen-ablegen-eigen',' Unabhängige Musterkopie',false);
  const ablageStarten=knopf('schnitt-ebenen-ablegen-starten','Musterclip ablegen',()=>{
    const b=nav.bild();if(!b.sicht)return;
    try{const w=patternAblegenWunsch(b.sicht,b.pfad,{muster:ablageMuster.value,spur:ablageSpur.value,start:zeitAusBeats(ablageStart.value,b.sicht.ppq),duration:zeitAusBeats(ablageDauer.value,b.sicht.ppq),schleife:ablageLoop.checked,unabhaengig:ablageEigen.checked});void mutation(w,'Musterclip ablegen');}
    catch(e){meldung.textContent=e.message;}
  });
  const ablageHinweis=baue('p',null,'Eine verknüpfte Quelle teilt ihre Noten mit den vorhandenen Clips. Die unabhängige Kopie erhält eigene Noten.','karte-hinweis');
  ablageMuster.addEventListener('change',()=>{const d=nav.bild().sicht;if(d)frischeAblage(d);});
  ablageFelder.append(ablageStarten);ablage.append(ablageFelder,ablageHinweis);

  schirm.append(kopf,brot,info,verbindung,werkzeuge,ablage,flaeche,auswahl,meldung);document.body.append(schirm);
  const oeffnen=knopf('schnitt-ebenen-oeffnen','Abschnitte & Muster öffnen',()=>void zeige([]));wurzel?.append(oeffnen);
  let mutiert=false,gewaehlt=null,seite=0;
  const nav=ebenenNavigation({lesen,stand,beiStand:zeichne});
  const zeit=(t,ppq)=>{const beats=zeitBeats(t,ppq);return beats.toLocaleString('de-DE',{maximumFractionDigits:4})+(beats===1?' Beat':' Beats');};
  // Mit `clip` öffnet die Tafel an einer Ebene und wählt dort diesen Clip — der Weg von der Musterkachel der Zeitachse.
  async function zeige(pfad,clip=null){if(!schirm.open)schirm.showModal();seite=0;if(clip)gewaehlt=clip;await nav.oeffnen(pfad);}
  async function mutation(body,wort){
    if(mutiert)return;const b=nav.bild();if(!b.sicht)return;
    mutiert=true;meldung.textContent=wort+' …';zeichneGriffe();
    try{const r=await tat(body,b.revision);if(!r?.ok)throw Error(r?.grund||'Die Tat ist nicht bestätigt.');gewaehlt=null;await nav.oeffnen(r.pfad||b.pfad);meldung.textContent=wort+' bestätigt. Die Wiederholungen desselben Abschnitts bleiben zusammen.';}
    catch(e){meldung.textContent=e.message;}finally{mutiert=false;zeichneGriffe();}
  }
  async function fahre(aktion){
    if(mutiert)return;mutiert=true;zeichneGriffe();
    try{const r=await verlauf(aktion);if(!r.ok)throw Error(r.satz||'Der Schritt konnte nicht gefahren werden.');const pfad=nav.bild().pfad;if(!await nav.oeffnen(pfad)){await nav.oeffnen([]);meldung.textContent='Projektverlauf ausgeführt. Der vorherige Abschnittspfad existiert in diesem Stand nicht; die Übersicht ist geöffnet.';}}
    catch(e){meldung.textContent=e.message;}finally{mutiert=false;zeichneGriffe();}
  }
  function zeichneGriffe(){const b=nav.bild(),gesperrt=mutiert||b.beschaeftigt;entkoppeln.disabled=gesperrt||!b.pfad.length;erneut.disabled=gesperrt;undo.disabled=gesperrt;redo.disabled=gesperrt;flaeche.inert=gesperrt;auswahl.inert=gesperrt;ablage.inert=gesperrt;brot.inert=gesperrt;}
  function inspector(c,b){
    gewaehlt=c.id;auswahl.replaceChildren();
    const h=baue('h3',null,c.name||c.quelle,'eq-name');
    const beschreibung=baue('p',null,'Lokal '+zeit(c.start,b.sicht.ppq)+' · Projekt '+zeit(c.globalStart,b.sicht.ppq)+' bis '+zeit(c.globalEnde,b.sicht.ppq),'karte-hinweis');
    const geteilt=baue('p',null,c.direkteVerweise+' Verweis'+(c.direkteVerweise===1?'':'e')+' auf diese Quelle. Quellenänderungen gelten für ihre Verknüpfungen.','karte-hinweis');
    const schnitt=ebeneBeschnitt(c);
    const fenster=schnitt?baue('p','schnitt-ebenen-fenster',schnitt.ausserhalb?'Der Abschnitt schneidet diesen Clip in dieser Instanz ganz weg.':'Der Abschnitt zeigt davon nur Projekt '+zeit(schnitt.start,b.sicht.ppq)+' bis '+zeit(schnitt.ende,b.sicht.ppq)+'.','karte-hinweis'):null;
    auswahl.append(h,beschreibung,...(fenster?[fenster]:[]),geteilt);
    if(c.quellart==='pattern')auswahl.append(baue('p',null,'Musterschleife: Offset '+zeit(c.content.offset,b.sicht.ppq)+' · Länge '+zeit(c.content.loopLength||b.sicht.muster?.find(m=>m.id===c.quelle)?.length||c.duration,b.sicht.ppq)+' · Phase '+zeit(c.content.phase||{tick:0},b.sicht.ppq)+'. Noten werden in ihrer Originalquelle bearbeitet.','karte-hinweis'));
    if(c.quellart==='audio'||c.quellart==='pattern'){
      const felder=baue('div',null,'','schnitt-ebenen-aktionen');
      const feld=(id,titel,t)=>{const l=baue('label',null,titel),i=baue('input',id);i.type='number';i.min='0';i.step='any';i.value=String(zeitBeats(t,b.sicht.ppq));const original=i.value;l.append(i);felder.append(l);return {i,zeit:()=>i.value===original?t:zeitAusBeats(i.value,b.sicht.ppq)};};
      const start=feld('schnitt-ebenen-start','Start lokal (Beats)',c.start),dauer=feld('schnitt-ebenen-dauer','Dauer (Beats)',c.duration);
      felder.append(knopf('schnitt-ebenen-verschieben','Verschieben',()=>{try{void mutation({tat:'verschieben',pfad:b.pfad,clip:c.id,start:start.zeit()},'Clip verschieben');}catch(e){meldung.textContent=e.message;}}),knopf('schnitt-ebenen-trimmen','Anfang / Ende trimmen',()=>{try{void mutation({tat:'trimmen',pfad:b.pfad,clip:c.id,start:start.zeit(),duration:dauer.zeit()},'Clip trimmen');}catch(e){meldung.textContent=e.message;}}));
      if(c.quellart==='pattern'){const teilen=feld('schnitt-ebenen-teilstelle','Teilen bei lokalem Beat',c.start);felder.append(knopf('schnitt-ebenen-pattern-teilen','Musterclip teilen',()=>{try{void mutation(patternTeilenWunsch(b.pfad,c,teilen.zeit()),'Musterclip teilen');}catch(e){meldung.textContent=e.message;}}));}
      auswahl.append(felder,baue('p',null,'Verschieben hält den Quellanfang. Trimmen folgt der bisherigen Quellzeit. Beide wirken auf diese gemeinsame Ebene; für eine unabhängige Fassung zuerst den Abschnitt eigenständig machen.','karte-hinweis'));
    }
    if(c.quellart==='arrangement'){
      const l=baue('label',null,'Wiederholung');const w=baue('input','schnitt-ebenen-wiederholung');w.type='number';w.min='1';w.max=String(c.content.repeats);w.step='1';w.value='1';l.append(w);
      const rein=knopf('schnitt-ebenen-hinein','Abschnitt ansehen',()=>{try{void zeige(ebeneKindPfad(b.pfad,c,Number(w.value)-1));}catch(e){meldung.textContent=e.message;}});auswahl.append(l,rein);
    } else if(c.quellart==='pattern'){
      const oeffne=async(eigen)=>{
        if(mutiert)return;
        let ziel=ebeneNotenZiel(b.pfad,c),aktuell=b;
        try{
          if(eigen){mutiert=true;zeichneGriffe();const r=await tat({tat:'musterEntkoppeln',ziel},b.revision);if(!r?.ok||!r.ziel)throw Error(r?.grund||'Die neue Musteradresse fehlt.');ziel=r.ziel;await nav.oeffnen(ziel.instanz?.pfad||b.pfad);aktuell=nav.bild();}
          const muster=aktuell.sicht.muster.find(m=>m.id===ziel.muster);if(!muster)throw Error('Die Musterquelle fehlt in diesem Stand.');
          const ok=await notenOeffnen({projekt:aktuell.projekt,revision:aktuell.revision,ziel,muster,ppq:aktuell.sicht.ppq,name:c.name||muster.name,trackId:c.trackId,spuren:aktuell.sicht.spuren,globalesFenster:aktuell.sicht.clips.find(k=>k.id===ziel.instanz?.clip)?.globalesFenster,editRevision:aktuell.sicht.editRevision});
          if(ok)schirm.close();
        }catch(e){meldung.textContent=e.message;}finally{mutiert=false;zeichneGriffe();}
      };
      auswahl.append(knopf('schnitt-ebenen-noten-quelle','Gemeinsame Notenquelle bearbeiten',()=>void oeffne(false)),knopf('schnitt-ebenen-noten-eigen','Abschnitt entkoppeln und Noten bearbeiten',()=>void oeffne(true)));
    }else{auswahl.append(baue('p',null,c.quellart==='audio'?'Audioquelle im Abschnitt. Die Lage zeigt den gesicherten Projektstand.':'Die Automation bleibt an ihrem Projektziel.','karte-hinweis'));}
    for(const e of flaeche.querySelectorAll('[data-clip]'))e.setAttribute('aria-pressed',String(e.dataset.clip===c.id));
  }
  function frischeAblage(d){
    const angebot=d.musterAngebot||[],alt=ablageMuster.value;
    ablageMuster.replaceChildren(...angebot.map(a=>new Option(a.muster.name||a.muster.id,a.muster.id)));
    if(angebot.some(a=>a.muster.id===alt))ablageMuster.value=alt;
    const passend=angebot.find(a=>a.muster.id===ablageMuster.value),instrumente=d.spuren.filter(s=>passend?.spuren.includes(s.id));
    const vorher=ablageSpur.value;ablageSpur.replaceChildren(...instrumente.map(s=>new Option(s.name||s.id,s.id)));if(instrumente.some(s=>s.id===vorher))ablageSpur.value=vorher;
    ablageStarten.disabled=!angebot.length||!instrumente.length;
    ablageHinweis.textContent=!angebot.length?'Für diese Ebene wurde keine ablegbare Musterquelle mit passender Instrumentenspur gemeldet.':'Verknüpfte Clips teilen ihre Noten. Unabhängige Kopie legt eine eigene Musterquelle an; Wiederholungen desselben Clips bleiben zusammen.';
  }
  function zeichne(b){
    zeichneGriffe();if(b.fehler){meldung.textContent=b.fehler;return;}if(!b.sicht){meldung.textContent=b.beschaeftigt?'Gespeichertes Projekt wird gelesen …':'';return;}
    const d=b.sicht;
    frischeAblage(d);
    info.textContent=b.projekt+' · '+(d.arrangement.name||'Abschnitt')+' · '+d.spuren.length+(d.spuren.length===1?' Spur':' Spuren');
    verbindung.textContent=d.instanzGeteilt?'Dieser Abschnittspfad verwendet geteilte Quellen. Eigenständig machen löst den Abschnitt samt inneren Quellen; alle Wiederholungen desselben Abschnitts bleiben zusammen.':'Quellen bearbeiten wirkt auf die Verweise der Quelle. Die Navigation ändert weder Projekt noch Transport.';
    // Die letzte Brotkrume ist die geöffnete Ebene: aria-current für den Screenreader, Rahmen und Unterstrich in
    // Signalfarbe fürs Auge. Der Stil steht als CSSOM am Knopf (die CSP lässt el.style zu), damit der Hoverzustand
    // von .knopf (0,3,0) ihn unter dem Zeiger nicht überstimmt.
    brot.replaceChildren(...d.brotkrumen.map((k,i,alle)=>{const b=knopf(null,ebeneKrumenText(k),()=>void zeige(k.pfad));b.dataset.ebene=String(i);if(i===alle.length-1){b.setAttribute('aria-current','page');b.style.borderColor='var(--signal)';b.style.boxShadow='inset 0 -3px 0 var(--signal)';}return b;}));
    flaeche.replaceChildren();const clips=d.clips.slice(seite*32,(seite+1)*32);
    const max=Math.max(1,...d.clips.map(c=>zeitBeats(c.start,d.ppq)+zeitBeats(c.duration,d.ppq)));
    for(const spur of d.spuren){
      const cs=clips.filter(c=>c.trackId===spur.id);if(!cs.length)continue;
      const reihe=baue('section',null,'','schnitt-ebenen-spur');reihe.append(baue('h3',null,spur.name||'Spur','eq-name'));
      for(const c of cs){const clip=knopf(null,(c.name||c.quellart)+' · '+zeit(c.start,d.ppq),()=>inspector(c,b));clip.className='schnitt-ebenen-clip';clip.dataset.clip=c.id;clip.dataset.art=c.quellart;clip.setAttribute('aria-pressed',String(c.id===gewaehlt));clip.style.setProperty('--von',Math.max(0,zeitBeats(c.start,d.ppq))/max*100+'%');clip.style.setProperty('--anteil',Math.max(1,zeitBeats(c.duration,d.ppq)/max*100)+'%');clip.title='Lokal '+zeit(c.start,d.ppq)+' · Projekt '+zeit(c.globalStart,d.ppq);reihe.append(clip);}
      flaeche.append(reihe);
    }
    if(!d.clips.length)flaeche.append(baue('p',null,'In dieser Ebene liegen keine Clips.','karte-hinweis'));
    if(d.clips.length>32){const paging=baue('div',null,'','schnitt-ebenen-aktionen');const vor=knopf(null,'Vorherige Clips',()=>{seite--;zeichne(b);});vor.disabled=seite===0;const nach=knopf(null,'Weitere Clips',()=>{seite++;zeichne(b);});nach.disabled=(seite+1)*32>=d.clips.length;paging.append(vor,baue('span',null,(seite*32+1)+'–'+Math.min((seite+1)*32,d.clips.length)+' von '+d.clips.length),nach);flaeche.append(paging);}
    auswahl.replaceChildren();const c=d.clips.find(c=>c.id===gewaehlt);if(c)inspector(c,b);else auswahl.append(baue('p',null,'Eine Kachel wählen, um ihre Quelle oder ihren Abschnitt zu öffnen.','karte-hinweis'));
    if(!b.beschaeftigt)meldung.textContent='Gesicherte Ebene geladen.';
  }
  // Dialogtasten dürfen keine Transport-/Löschtasten der Fläche auslösen.
  schirm.addEventListener('keydown',e=>e.stopPropagation());
  const tafel={oeffnen:zeige,aktualisiere:()=>schirm.open?nav.oeffnen(nav.bild().pfad):Promise.resolve(false)};
  merken?.(tafel);
  return tafel;
}
