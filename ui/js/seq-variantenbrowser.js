import { seqFamilie, seqFamilienListe } from './seq-varianten-familie.js';
import { seqProjektAnzeige } from './seq-projekt.js';

/** Was der Browser von einer Projektdatei braucht — nicht das ganze Dokument.
 * Die Besitzlisten bleiben je Sequenzer erhalten, damit derselbe Eintrag für
 * Global und jedes Deck gilt. */
export function seqVariantenMeta(project, revision = null) {
  const ids = sequencer => sequencer ? [...((sequencer.state ?? sequencer).patternIds ?? [])] : null;
  const decks = {};
  for (const d of project.decks ?? []) { const liste = ids(d.sequencer); if (liste) decks[d.address] = liste; }
  return {revision, besitz:{global:ids(project.globalSequencer), decks},
    project:{id:project.id, name:project.name, extensions:project.extensions,
      patterns:(project.patterns ?? []).map(p => ({id:p.id, name:p.name})),
      sources:(project.sources ?? []).map(s => ({name:s.name, origin:s.origin}))}};
}

/** Der Listeneintrag für eine Adresse, oder `null`, wenn ihr Sequenzer fehlt. */
export function seqVariantenEintrag(name, meta, adresse) {
  const ids = adresse === 'global' ? meta.besitz.global : meta.besitz.decks[adresse?.charCodeAt(0) - 97];
  if (!ids) return null;
  return {name, revision:meta.revision,
    project:{...meta.project, patterns:meta.project.patterns.filter(p => ids.includes(p.id))}};
}

/** Der Dateiname hinter dem letzten Trenner (die Engine meldet Windows-Pfade mit `\` und andere mit `/`); ein Pfad
 * ohne Trenner bleibt, wie er ist. */
export function seqPfadName(pfad) {
  const text = String(pfad ?? '');
  const teile = text.split(/[\\/]/).filter(Boolean);
  return teile.length ? teile[teile.length - 1] : text;
}

/**
 * Erst beim Öffnen werden Projektmetadaten gelesen, mit zwei Anfragen zugleich.
 * Keine Projektdatei wird aus dem Browsercache als Schreibbasis verwendet.
 */
export function ruesteSeqVariantenBrowser({host,token,stand,oeffnen,bewerten}) {
  const el = (tag,text='',cls='') => Object.assign(document.createElement(tag),{textContent:text,className:cls});
  const button = text => {const b=el('button',text,'knopf knopf-still knopf-schmal');b.type='button';return b;};
  const launch=button('Varianten'),dialog=el('dialog','','seq-variantenfenster');
  launch.setAttribute('aria-haspopup','dialog'); host.append(launch); document.body.append(dialog);
  const title=el('h2','Variantenbrowser'),close=button('Schließen'),status=el('p');
  title.id='seq-varianten-titel';dialog.setAttribute('aria-labelledby',title.id);status.setAttribute('role','status');
  dialog.tabIndex=-1;
  const current=el('p'),controls=el('div','','seq-variantenzeile');
  const rating=el('select'),kind=el('select'),scope=el('select'),save=button('Bewertung sichern'),refresh=button('Neu lesen');
  for (let i=0;i<=5;i++) {const o=el('option',i?`${i} / 5`:'Unbewertet');o.value=String(i);rating.append(o);}
  for (const [value,text] of [['variant','Musikvariante'],['probe','Technischer Proberender'],['final','Finale Fassung']]) {
    const o=el('option',text);o.value=value;kind.append(o);
  }
  for (const [value,text] of [['family','Diese Familie'],['all','Alle Familien']]) {
    const o=el('option',text);o.value=value;scope.append(o);
  }
  rating.setAttribute('aria-label','Bewertung der geöffneten Fassung');kind.setAttribute('aria-label','Art der geöffneten Fassung');
  scope.setAttribute('aria-label','Angezeigte Variantenfamilien');
  const list=el('div','','seq-variantenliste'),hint=el('p','Höchste Bewertung zuerst. Proberender und finale Fassungen sind eigene Arten. Öffnen lädt die gespeicherte Fassung.');
  controls.append(rating,kind,save,scope,refresh);dialog.append(title,close,current,controls,status,list,hint);
  dialog.addEventListener('keydown',e=>e.stopPropagation());
  /** Name → {schluessel, meta}; lebt so lange wie die Seite. */
  const metaSpeicher=new Map();
  const schluessel=e=>Number.isFinite(e?.zeit_ms)&&Number.isFinite(e?.bytes)?`${e.zeit_ms}:${e.bytes}`:null;
  let entries=[],epoch=0,busy=false,disabled=false,geparkt=null;
  function draw() {
    const s=stand(),family=s?seqFamilie(s.projekt,s.name,s.revision):null;
    const matching=entries.find(e=>e.name===s?.name)?.family??family;
    const rows=entries.filter(e=>scope.value==='all'||e.family.id===matching?.id);
    list.replaceChildren();
    for (const entry of rows) {
      const row=el('article','','seq-variantenzeile'),open=button(seqProjektAnzeige(entry.name)),meta=entry.family;
      if (open.textContent!==entry.name) open.title=entry.name;
      open.disabled=busy||disabled;
      open.addEventListener('click',async()=>{
        setBusy(true);
        try {await oeffnen(entry.name);dialog.close();} catch(e) {status.textContent=e.message;}
        finally {setBusy(false);}
      });
      const origin=meta.parent??meta.root;
      const detail=el('span',`${meta.rating} / 5 · ${meta.kind==='probe'?'Proberender':meta.kind==='final'?'Final':'Variante'} · Familie: ${seqProjektAnzeige(meta.root.project)} · Quelle: ${seqProjektAnzeige(origin.project)}${origin.revision?` @ ${origin.revision}`:''}`);
      row.append(open,detail);
      const patterns=[...(entry.project.patterns??[])].sort((a,b)=>(entry.project.extensions?.variantRatings?.[b.id]??0)-(entry.project.extensions?.variantRatings?.[a.id]??0));
      for (const pattern of patterns) {
        const pick=button(`${pattern.name} · ${entry.project.extensions?.variantRatings?.[pattern.id]??0} / 5`);
        pick.disabled=busy||disabled;
        pick.addEventListener('click',async()=>{
          setBusy(true);
          try {await oeffnen(entry.name,pattern.id);dialog.close();}catch(e){status.textContent=e.message;}
          finally{setBusy(false);}
        });
        row.append(pick);
      }
      for (const output of meta.exports??[]) {
        // Die Zeile nennt die Datei, der ganze Pfad der Engine steht im Titel.
        const zeile=el('p',`Export: ${seqPfadName(output.path)} · Quelle: ${seqProjektAnzeige(output.source.project)} @ ${output.source.revision}`);
        zeile.title=String(output.path??'');row.append(zeile);
      }
      const exports=(entry.project.sources??[]).filter(source=>source.origin?.kind==='derived'||source.origin?.kind==='generated');
      if (exports.length) row.append(el('p',`Ableitungen: ${exports.map(source=>source.name).join(', ')}`));
      list.append(row);
    }
    if (!rows.length) list.append(el('p','Keine lesbare Sequenzerfassung in dieser Familie.'));
  }
  function setBusy(value) {
    busy=value;dialog.setAttribute('aria-busy',String(value));
    // Ein gesperrter Knopf gäbe den Fokus an <body> ab: Während der Arbeit hält ihn
    // der Dialog selbst, danach geht er an den Knopf zurück.
    const aktiv=document.activeElement;
    if (value && aktiv && aktiv!==dialog && dialog.contains?.(aktiv)) { geparkt=aktiv; dialog.focus?.({preventScroll:true}); }
    for (const control of [save,refresh,rating,kind,scope]) control.disabled=value||disabled;
    for (const control of list.querySelectorAll('button')) control.disabled=value||disabled;
    if (!value && geparkt) {
      const ziel=geparkt; geparkt=null;
      if (document.activeElement===dialog && ziel.isConnected && !ziel.disabled) ziel.focus({preventScroll:true});
    }
  }
  async function load() {
    const request=++epoch;setBusy(true);status.textContent='Varianten werden gelesen …';
    const s=stand();
    try {
      const response=await fetch(`/projekte?token=${encodeURIComponent(token())}`);
      if (!response.ok) throw Error('Projektliste nicht erreichbar.');
      const liste=(await response.json()).projekte??[],failures=[];
      const offen=liste.filter(e=>{const k=schluessel(e);return k===null||metaSpeicher.get(e.name)?.schluessel!==k;});
      let index=0,fertig=0,gezeigt=0;
      const fortschritt=()=>{
        if (request!==epoch || (fertig<offen.length && Date.now()-gezeigt<250)) return;
        gezeigt=Date.now();
        status.textContent=`Varianten werden gelesen … ${fertig} von ${offen.length}`
          +`${liste.length>offen.length?` · ${liste.length-offen.length} unverändert`:''}`;
      };
      if (offen.length) fortschritt();
      async function worker() {
        while (index<offen.length && request===epoch) {
          const eintrag=offen[index++];
          try {
            const query=new URLSearchParams({token:token(),name:eintrag.name,format:'kanonisch'});
            const r=await fetch(`/projekt?${query}`);
            if (!r.ok) throw Error(`HTTP ${r.status}`);
            metaSpeicher.set(eintrag.name,{schluessel:schluessel(eintrag),meta:seqVariantenMeta(await r.json(),r.headers.get('x-hades-revision'))});
          } catch(e) {metaSpeicher.delete(eintrag.name);failures.push(`${seqProjektAnzeige(eintrag.name)}: ${e.message}`);}
          fertig++;fortschritt();
        }
      }
      await Promise.all([worker(),worker()]);
      if (request!==epoch) return;
      const namen=new Set(liste.map(e=>e.name));
      for (const name of [...metaSpeicher.keys()]) if (!namen.has(name)) metaSpeicher.delete(name);
      const found=[];
      for (const e of liste) {
        const meta=metaSpeicher.get(e.name)?.meta;
        const eintrag=meta?seqVariantenEintrag(e.name,meta,s?.adresse):null;
        if (eintrag) found.push(eintrag);
      }
      entries=seqFamilienListe(found);draw();
      status.textContent=`${entries.length} ${entries.length===1?'Fassung':'Fassungen'} gelesen`
        +`${liste.length>offen.length?` · ${liste.length-offen.length} unverändert aus dieser Sitzung`:''}`
        +`${failures.length?` · Nicht lesbar: ${failures.join('; ')}`:''}`;
    } catch(e) {if(request===epoch)status.textContent=e.message;}
    finally {if(request===epoch)setBusy(false);}
  }
  launch.addEventListener('click',()=>{
    const s=stand();if(!s||disabled)return;
    const meta=seqFamilie(s.projekt,s.name,s.revision);
    current.textContent=`Geöffnet: ${seqProjektAnzeige(s.name)} · Ausgangspunkt: ${seqProjektAnzeige(meta.root.project)}`;
    rating.value=String(meta.rating);kind.value=meta.kind;
    dialog.showModal();void load();
  });
  close.addEventListener('click',()=>dialog.close());
  dialog.addEventListener('close',()=>{epoch++;geparkt=null;setBusy(false);launch.focus();});
  refresh.addEventListener('click',()=>void load());scope.addEventListener('change',draw);
  save.addEventListener('click',async()=>{
    const value=Number(rating.value),type=kind.value;setBusy(true);
    try {await bewerten(value,type);await load();}
    catch(e) {status.textContent=e.message;}
    finally {setBusy(false);}
  });
  return {sperren(value) {
    if(disabled===value)return;disabled=value;launch.disabled=value;setBusy(busy);
  }};
}
