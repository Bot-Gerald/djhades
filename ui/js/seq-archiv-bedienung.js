/** Bank und Verlauf benutzen ausschließlich den bestätigten Projektclient. */
import { seqBankListe, seqBankSichern, seqBankFavorit, seqBankLaden } from './seq-musterbank.js';
import { fokusParken } from './fokus-parken.js';

export function ruesteSeqArchiv({el, host, read, change, history, liste = null}) {
  const button = text => { const b = el('button','knopf knopf-still knopf-schmal',text); b.type='button'; return b; };
  const input = label => { const x=el('input',''); x.type='text'; x.setAttribute('aria-label',label); return x; };
  const field = (text, control) => { const l=el('label',''); l.append(el('span','',text),control); return l; };
  const bank=el('details','seq-ketteneditor seq-musterbank'),summary=el('summary','','Musterbank');
  const row=el('div','seq-musteraufnahme'),search=input('Musterbank durchsuchen'),name=input('Name der neuen Bankfassung');
  name.maxLength=120;
  // Projektmaß wie jede Checkbox: die Klasse trägt die 24 px aus index.css.
  const favorites=el('input','seq-haken'); favorites.type='checkbox';
  const list=el('select',''); list.setAttribute('aria-label','Gespeicherte Musterfassungen');
  const save=button('In Bank sichern'),load=button('Auf gewählten Platz laden'),favorite=button('Favorit setzen');
  const notice=el('span','seq-aufnahme-stand','Noten, Länge, Groove, Fahrten und der eigene Klang des Musters.');
  row.append(field('Suchen ',search),field('Nur Favoriten ',favorites),list,favorite,
    field('Name ',name),save,load,notice);
  bank.append(summary,row); bank.name='seq-muster-register'; host.append(bank);
  const log=el('details','seq-ketteneditor seq-projektverlauf'),logrow=el('div','seq-musteraufnahme');
  const back=button('Rückgängig'),forward=button('Wiederholen');
  // Der Verlauf ist eine Liste zum Lesen, kein Auswahlfeld. Zurück und vor gehen
  // über die beiden Knöpfe daneben.
  const steps=el('ol','seq-verlaufliste'); steps.setAttribute('aria-label','Projektverlauf dieser Sitzung');
  const state=el('span','seq-aufnahme-stand');state.setAttribute('role','status');
  logrow.append(back,forward,state,steps);log.append(el('summary','','Verlauf'),logrow);log.name='seq-muster-register';host.append(log);
  let documentState=null,blocked=true,rows=[],last='',verlaufStand='';
  function selection() { return rows.find(e=>e.id===list.value); }
  function controls() {
    save.disabled=blocked || !name.value.trim();
    load.disabled=favorite.disabled=blocked || !selection();
    const wort=selection()?.favorite?'Favorit lösen':'Favorit setzen';
    // Diese Zeile läuft in jedem Bild: Text nur bei Änderung.
    if (favorite.textContent!==wort) favorite.textContent=wort;
    back.disabled=blocked || !(documentState?.verlauf?.rueckgaengig>0);
    forward.disabled=blocked || !(documentState?.verlauf?.wiederholen>0);
  }
  function filter() {
    const selected=list.value;
    rows=documentState?seqBankListe(documentState.projekt,documentState.adresse,search.value,!!favorites.checked):[];
    list.replaceChildren();
    for(const entry of rows) {const o=el('option','',`${entry.favorite?'★ ':''}${entry.name} · ${entry.notes} Noten`);o.value=entry.id;list.append(o);}
    list.value=rows.some(e=>e.id===selected)?selected:rows[0]?.id??'';
    summary.textContent=rows.length?`Bank ${rows.length}`:'Bank';
    controls();
  }
  /**
   * Ein Knopf sperrt sich während seiner Tat; den Fokus hält solange seine Klappe
   * statt <body>, danach geht er zurück.
   */
  const mitFokus=(knopf,platz,tat)=>{ const zurueck=fokusParken(knopf,platz); void Promise.resolve(tat()).finally(zurueck); };
  search.addEventListener('input',filter);favorites.addEventListener('change',filter);
  list.addEventListener('change',controls);name.addEventListener('input',controls);
  save.addEventListener('click',()=>{const title=name.value;mitFokus(save,bank,()=>change((p,a,s)=>seqBankSichern(p,a,s,title),false));});
  load.addEventListener('click',()=>{const id=list.value;mitFokus(load,bank,()=>change((p,a,s)=>seqBankLaden(p,a,id,s),true));});
  favorite.addEventListener('click',()=>{const e=selection();if(e)mitFokus(favorite,bank,()=>change((p,a)=>seqBankFavorit(p,a,e.id,!e.favorite),false));});
  back.addEventListener('click',()=>mitFokus(back,log,()=>history('rueckgaengig')));
  forward.addEventListener('click',()=>mitFokus(forward,log,()=>history('wiederholen')));
  // Gezeichnet wird nur, solange Bank oder Verlauf offen ist; ein zugeklappter Stand wird beim Aufklappen nachgeholt.
  let veraltet=true,geholt=null;
  function zeichneStand() {
    veraltet=false;
    filter();
    const h=documentState?.verlauf;
    // Die Quittung einer Tat nennt nur die Tiefe; die Schritte holt erst, wer den Verlauf offen hat.
    if (log.open && h?.listeAlt && liste && geholt!==documentState) {
      geholt=documentState;
      void Promise.resolve(liste()).then(neu=>{ if (neu) api.bind(); },()=>{});
    }
    const eintraege=(h?.verlauf??[]).map(step=>`${step.nr}. ${step.zustand==='gilt'?'✓':'↶'} ${step.marke} · ${step.art}`);
    const neu=eintraege.join('\n');
    if (neu!==verlaufStand) {
      verlaufStand=neu;
      steps.replaceChildren(...eintraege.map(text=>el('li','',text)));
    }
    const text=documentState?`${h?.rueckgaengig??0} zurück · ${h?.wiederholen??0} vor · gespeichert: ${documentState.revision}`:'Kein Projekt geöffnet';
    if(last!==text){state.textContent=text;last=text;}
    controls();
  }
  for (const klappe of [bank,log]) klappe.addEventListener('toggle',()=>{
    if (klappe.open && (veraltet || (klappe===log && documentState?.verlauf?.listeAlt))) zeichneStand();
  });
  const api={
    bind(erzwungen=false) {
      const s=read();
      if (!erzwungen && s===documentState) return;
      documentState=s; veraltet=true;
      if (bank.open || log.open) zeichneStand(); else controls();
    },
    disabled(value) { blocked=value; controls(); },
  };
  return api;
}
