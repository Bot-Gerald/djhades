import { seqHerkunftBereiche, seqQuellzielUrl, SEQ_QUELLKANAL } from './seq-herkunft.js';
import { seqBesitzer } from './seq-projekt.js';
import { seqPatternName } from './seq-anzeigenamen.js';

/** So lange wartet das Schnittfenster auf ein Pult, das sich meldet. */
const MELDEN_MS = 300;
/** So lange darf das gemeldete Pult für die Antwort auf den Auftrag brauchen. */
const ANNEHMEN_MS = 3000;

/**
 * Zeigt eine Notenquelle — nie in einem zweiten Pult.
 *
 * Meldet sich keines, wird im selben Fenster navigiert. Hat sich eines gemeldet,
 * nimmt den Auftrag aber nicht an, gibt es eine Absage statt eines zweiten.
 *
 * @returns {Promise<'pult'|'navigiert'>} wo die Noten jetzt stehen
 */
export function seqQuelleZeigen(ziel, {
  kanal = typeof BroadcastChannel === 'function' ? new BroadcastChannel(SEQ_QUELLKANAL) : null,
  navigiere = url => (globalThis.top ?? globalThis).location.assign(url),
  meldenMs = MELDEN_MS, annehmenMs = ANNEHMEN_MS,
} = {}) {
  const url = seqQuellzielUrl(ziel);
  if (!kanal) { navigiere(url); return Promise.resolve('navigiert'); }
  const id = globalThis.crypto?.randomUUID?.() ?? `${Date.now()}-${Math.random()}`;
  return new Promise((resolve, reject) => {
    let pult = null, frist = 0;
    const ende = (fn, wert) => { clearTimeout(frist); kanal.removeEventListener('message', hoeren); kanal.close?.(); fn(wert); };
    function hoeren(e) {
      const m = e.data ?? {};
      if (m.id !== id) return;
      if (m.art === 'hier' && pult === null) {
        pult = m.pult; clearTimeout(frist);
        kanal.postMessage({art:'oeffnen', id, pult, ziel});
        frist = setTimeout(() => ende(reject, Error('Das offene Pult hat den Auftrag nicht bestätigt; dort nachsehen.')), annehmenMs);
      } else if (m.art === 'angenommen' && m.pult === pult) ende(resolve, 'pult');
      else if (m.art === 'abgelehnt' && m.pult === pult) ende(reject, Error(m.grund || 'Das offene Pult hat abgelehnt.'));
    }
    kanal.addEventListener('message', hoeren);
    frist = setTimeout(() => { if (pult === null) { ende(resolve, 'navigiert'); navigiere(url); } }, meldenMs);
    kanal.postMessage({art:'wer', id});
  });
}

/**
 * Rein lesende Karte an der gewählten Audioquelle. Antworten gehören zur
 * vollständigen Clipauswahl einschließlich Ausschnitt, Dauer und Tonhöhe.
 *
 * Nur mit Herkunft sichtbar.
 */
export function ruesteSeqHerkunft(h, nachbar, {zeigen = seqQuelleZeigen} = {}) {
  const wurzel = document.createElement('section'); wurzel.className='schnitt-quelle';
  wurzel.id='schnitt-seq-herkunft'; wurzel.hidden=true;
  const titel=document.createElement('h2');titel.className='schnitt-quelle-titel';titel.textContent='Notenquelle';
  const stand=document.createElement('p');stand.className='schnitt-quelle-text';stand.setAttribute('role','status');
  const liste=document.createElement('div');liste.style.maxHeight='12rem';liste.style.overflowY='auto';
  wurzel.append(titel,stand,liste);nachbar.before(wurzel);
  let key='', nr=0, anfrage=null, namesKey='', patternNames=[];
  async function readSourceNames(herkunft,signal) {
    const key=JSON.stringify([herkunft.projekt,herkunft.projektId,herkunft.revision,herkunft.adresse]);
    if(key===namesKey)return patternNames;
    // Nur Namen behalten, kein zweites Notenprojekt. Ein Clipwechsel derselben
    // Renderfassung braucht damit keinen weiteren Projektabruf.
    let namen=[];
    try {
      const r=await fetch(`/projekt?${new URLSearchParams({name:herkunft.projekt,format:'kanonisch',token:h.token()})}`,{cache:'no-store',signal});
      if(r.ok && r.headers.get('x-hades-revision')===herkunft.revision) {
        const p=await r.json();
        if(p.id===herkunft.projektId)namen=seqBesitzer(p,herkunft.adresse).muster.map(m=>({id:m.id,name:m.name}));
      }
    } catch { /* Herkunft bleibt nutzbar, auch wenn ihre alte Namensfassung fehlt. */ }
    if(!signal.aborted){namesKey=key;patternNames=namen;}
    return namen;
  }
  async function auffrischen(neu=false) {
    const clips=h.gewaehlteClips(), tempo=h.modell().tempo;
    const k=JSON.stringify([tempo,clips]);
    if (!neu && key===k) return;
    const andereWahl=key!==k;
    key=k;const n=++nr;anfrage?.abort();
    // Verborgen, bis eine Herkunft da ist: Für Audio ohne Herkunft springt nichts.
    // Dieselbe Wahl wird nur still nachgelesen (Fensterfokus).
    if (andereWahl || clips.length!==1) { wurzel.hidden=true; liste.replaceChildren(); }
    if (clips.length!==1) return;
    const clip=structuredClone(clips[0]);
    const controller=new AbortController();anfrage=controller;
    const frist=setTimeout(()=>controller.abort(),10000);
    if (andereWahl) stand.textContent='Notenherkunft wird gelesen …';
    try {
      const r=await fetch(`/seq-herkunft?${new URLSearchParams({pfad:clip.pfad,token:h.token()})}`,{cache:'no-store',signal:controller.signal});
      if(n!==nr)return;
      if(r.status===404){stand.textContent='Für diese Datei ist keine Sequenzerherkunft festgehalten.';wurzel.hidden=true;liste.replaceChildren();return;}
      if(!r.ok)throw Error(`Die Engine antwortet mit ${r.status}.`);
      const herkunft=await r.json();if(n!==nr)return;
      const bereiche=seqHerkunftBereiche(herkunft,clip,tempo);
      const namen=await readSourceNames(herkunft,controller.signal);if(n!==nr)return;
      liste.replaceChildren();
      stand.textContent=`${herkunft.projekt} · Revision ${herkunft.revision} · öffnet im Studio des offenen Pults`;
      for(const z of bereiche){
        // Ein Knopf, kein Link: Ein Link liesse sich in einem neuen Tab öffnen
        // — ein zweites Pult. Die Adresse steht trotzdem dabei (data-url).
        const knopf=document.createElement('button');knopf.type='button';knopf.className='knopf knopf-still';
        knopf.dataset.url=seqQuellzielUrl(z);
        knopf.textContent=`${seqPatternName(z.muster,namen)} · Tick ${z.start.tick}:${z.start.subTick} bis ${z.end.tick}:${z.end.subTick} · Noten öffnen`;
        knopf.addEventListener('click',()=>{
          knopf.disabled=true;stand.textContent='Offenes Pult wird gesucht …';
          void zeigen(z).then(wo=>{
            if(wo==='pult')stand.textContent=`${herkunft.projekt} · im Studio des offenen Pults geöffnet – dort weiterarbeiten.`;
          }).catch(e=>{stand.textContent=`Notenquelle nicht geöffnet: ${e.message}`;})
            .finally(()=>{knopf.disabled=false;});
        });
        liste.append(knopf);
      }
      wurzel.hidden=false;
    } catch(e) {if(n===nr){stand.textContent=`Notenquelle nicht geöffnet: ${e.message}`;wurzel.hidden=false;}}
    finally {clearTimeout(frist);if(anfrage===controller)anfrage=null;}
  }
  const fokus=()=>{void auffrischen(true);};
  globalThis.addEventListener?.('focus',fokus);
  globalThis.addEventListener?.('pagehide',e=>{if(!e.persisted){++nr;anfrage?.abort();globalThis.removeEventListener?.('focus',fokus);}});
  return {auffrischen};
}
