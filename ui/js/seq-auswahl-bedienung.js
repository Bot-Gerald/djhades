import { seqNotenFiltern, seqAuswahlVerschieben } from './seq-notenauswahl.js';
import { zeitAusBeats } from './schnitt-ebenen-modell.js';
import { seqKonfliktText } from './seq-feldkonflikte.js';

/** Eingeklappter Filter und feldweise Entscheidungen, ohne zweiten Editorstand. */
export function ruesteSeqAuswahl({host,client,quelle,aendern,auswaehlen,loesen,bereit}) {
  const el=(tag,text='')=>Object.assign(document.createElement(tag),{textContent:text});
  const area=el('details'),summary=el('summary','Auswahl');summary.setAttribute('aria-label','Notenauswahl filtern und aufteilen');area.name='seq-muster-register';
  area.className='seq-auswahl seq-ketteneditor';area.append(summary);
  const form=el('div');form.className='seq-musteraktionen';area.append(form);
  const inputs={};
  for(const [key,text,min,max] of [['tonVon','Ton ab',0,127],['tonBis','Ton bis',0,127],
    ['laengeVon','Länge ab (Viertel)',0,null],['laengeBis','Länge bis (Viertel)',0,null],
    ['anschlagVon','Anschlag ab',1,127],['anschlagBis','Anschlag bis',1,127],
    ['von','Bereich ab (Viertel)',0,null],['bis','Bereich bis, exklusiv (Viertel)',0,null]]) {
    const label=el('label',text),input=el('input');input.type='number';input.min=String(min);
    if(max!==null)input.max=String(max);input.step=max===null?'any':'1';input.setAttribute('aria-label',text);
    input.style.width=max===null?'7em':'5em';label.append(input);form.append(label);inputs[key]=input;
  }
  const role=el('input');role.type='text';role.setAttribute('aria-label','Rolle filtern, leer für alle Rollen');
  const label=el('label','Rolle ');label.append(role);form.append(label);
  const only=el('input');only.type='checkbox';only.checked=true;
  const onlyLabel=el('label','Nur gewählte Spur');onlyLabel.append(only);form.append(onlyLabel);
  const status=el('p','Filter gelten gemeinsam im gewählten Muster. Bereich prüft Notenanfänge; Längengrenzen sind einschließlich. Klang und Kanalzug werden kopiert; Automation bleibt auf der Quellspur.');
  status.setAttribute('role','status');area.append(status);
  let shown=null,choices=[];
  const conflict=el('div');conflict.className='seq-feldkonflikte';conflict.hidden=true;
  Object.assign(conflict.style,{flex:'1 0 100%',minWidth:'0',maxHeight:'16em',overflow:'auto'});
  const rows=el('div'),save=el('button','Feldentscheidungen speichern');save.type='button';save.className='knopf knopf-schmal';
  conflict.append(rows,save);
  host.append(area,conflict);
  const current=()=>{const q=quelle();if(!q||!bereit())throw Error('Zuerst Projektgriffe sichern oder den Feldkonflikt lösen.');return q;};
  const filter=q=>{
    const f={};if(only.checked)f.spur=q.trackId;if(role.value.trim())f.rolle=role.value.trim();
    for(const [key,input] of Object.entries(inputs))if(input.value!=='') {
      const n=Number(input.value);if(!Number.isFinite(n))throw Error('Eine gültige Filterzahl eingeben.');
      f[key]=['laengeVon','laengeBis','von','bis'].includes(key)?zeitAusBeats(n,q.ppq):n;
    }
    return f;
  };
  const button=(text,action)=>{const b=el('button',text);b.type='button';b.className='knopf knopf-schmal';
    b.addEventListener('click',()=>{try{action();}catch(e){status.textContent=e.message;}});form.append(b);return b;};
  button('Treffer auswählen',()=>{const q=current(),ids=seqNotenFiltern(client.roh().projekt,q.adresse,q.muster.id,filter(q));
    auswaehlen(ids);status.textContent=only.checked?`${ids.length} Noten ausgewählt.`
      :`${ids.length} Treffer im Muster · Piano Roll markiert die Treffer der sichtbaren Spur. Aufteilen übernimmt alle Treffer.`;});
  button('Auswahl auf neue Spur mit Klangkopie',()=>{const q=current(),f=filter(q);
    const preview=seqAuswahlVerschieben(client.stand().projekt,q.adresse,q.muster.id,f);
    void aendern(p=>seqAuswahlVerschieben(p,q.adresse,q.muster.id,f).projekt,true)
      .then(()=>{status.textContent=`${preview.noten.length} Noten auf ${preview.spuren.length} neue Spur(en) verschoben · Klang kopiert · Automation bleibt auf der Quelle.`;})
      .catch(e=>{status.textContent=e.message;});});
  button('Rolle der gewählten Spur merken',()=>{const q=current(),value=role.value.trim();
    if(!value)throw Error('Eine Rolle eingeben, etwa Haupttöne oder Übergang.');
    void aendern(p=>{p.extensions??={};p.extensions.seqRoles??={};p.extensions.seqRoles[q.trackId]=value;return p;})
      .then(()=>{status.textContent=`Rolle „${value}“ gespeichert.`;}).catch(e=>{status.textContent=e.message;});});
  save.addEventListener('click',()=>{const selection=Object.fromEntries(choices.map(([path,select])=>[path,select.value]));
    void loesen(selection).catch(e=>{status.textContent=e.message;});});
  // Welcher Konflikt gerade offen ist, sagt eine Kennung.
  const kennung=()=>client.konfliktKennung ? client.konfliktKennung() : (client.konflikt?.()?.revision ?? null);
  return {
    /** Ob ein Feldkonflikt auf Entscheidung wartet (für den Griff der Klappe). */
    offen:()=>kennung()!==null,
    zeichnen(){
      const key=kennung();
      if(conflict.hidden!==(key===null))conflict.hidden=key===null;
      if(key===shown)return;shown=key;
      // Schon getroffene Entscheidungen gelten weiter für dieselben Felder.
      const vorher=new Map(choices.map(([pfad,select])=>[pfad,select.value]));
      rows.replaceChildren();choices=[];
      if(key===null)return;
      const c=client.konflikt();
      if(!c)return;
      const basis=client.stand?.()?.projekt??null;
      rows.append(el('p',`Gleichzeitig geänderte Felder · Stand ${c.revision}. Eigener Entwurf erhalten. „Neu laden“ verwirft ihn.`));
      for(const field of c.konflikte) {
        // Lesbar statt JSON: wo, und die drei Werte in Worten. Der technische Pfad steht
        // im Titel für die Fehlersuche.
        const t=seqKonfliktText(field,basis);
        const row=el('div'),text=el('p',`${t.ort} · Basis: ${t.basis} · deine Änderung: ${t.eigen} · von außen: ${t.extern}`);
        text.title=t.pfad;text.style.overflowWrap='anywhere';
        const select=el('select');select.setAttribute('aria-label',`Entscheidung für ${t.ort}`);
        for(const [value,text] of [['','Bitte wählen'],['extern','Extern behalten'],['eigen','Eigene Änderung übernehmen']]){const o=el('option',text);o.value=value;select.append(o);}
        if(vorher.has(field.pfad))select.value=vorher.get(field.pfad);
        choices.push([field.pfad,select]);row.append(text,select);rows.append(row);
      }
    },
  };
}
