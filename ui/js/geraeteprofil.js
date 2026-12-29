/** Native Endpunktidentitäten bleiben auch bei gleichen Anzeigenamen eindeutig. */
export function geraeteSchluessel(g) { return g?.endpunktId ? 'id:' + g.endpunktId : 'name:' + (g?.name ?? ''); }
export function gleicherEndpunkt(g, profil, name, geraete = []) {
  if (profil?.endpunktId) return g.endpunktId === profil.endpunktId;
  return g.name === name && geraete.filter(x => x.name === name).length === 1;
}
export function geraeteWunschWert(geraete, name, id) {
  if (id) return 'id:' + id;
  if (!name) return '';
  const trifft = geraete.filter(g => g.name === name);
  return trifft.length === 1 ? geraeteSchluessel(trifft[0]) : 'fehlt:' + name;
}
export function geraeteWahl(select) {
  const o = select?.selectedOptions?.[0];
  if (!o || o.disabled) return null;
  if (!o.value) return { name: '', endpunktId: null };
  return { name: o.dataset.name ?? o.value, endpunktId: o.dataset.endpunktId || null };
}
export function kennzeichneGeraeteOption(option, g, geraete) {
  option.value = geraeteSchluessel(g);
  option.dataset.name = g.name;
  if (g.endpunktId) option.dataset.endpunktId = g.endpunktId;
  const gleiche = geraete.filter(x => x.name === g.name);
  if (gleiche.length > 1) {
    option.textContent += g.endpunktId ? ' · Endpunkt ' + (gleiche.indexOf(g) + 1) + ' [' + g.endpunktId.slice(-12) + ']' : ' · Identität fehlt';
    if (!g.endpunktId) option.disabled = true;
  }
}
export function stelleGeraeteWunsch(select, geraete, name, id) {
  const wert = geraeteWunschWert(geraete, name, id);
  if (wert && ![...select.options].some(o => o.value === wert)) {
    const o = select.ownerDocument.createElement('option');
    o.value = wert; o.disabled = true; o.textContent = (name || 'Gespeicherter Endpunkt') + ' · fehlt oder nicht eindeutig'; select.append(o);
  }
  select.value = wert;
}
const positiv = v => typeof v === 'number' && Number.isFinite(v) && v > 0;
const dez = (v,n=1) => v.toFixed(n).replace('.', ',');
export function geraeteProfilBild(profil) {
  if (!profil) return { kurz: 'Konfiguration unbekannt', puffer: 'unbekannt', id: 'unbekannt', generation: 'unbekannt', bestaetigt: 'unbekannt' };
  const rate = positiv(profil.abtastrate) ? dez(profil.abtastrate/1000) + ' kHz' : 'Rate unbekannt';
  const kanaele = positiv(profil.kanaele) ? profil.kanaele + ' Kanäle' : 'Kanäle unbekannt';
  let puffer = positiv(profil.pufferFrames) ? profil.pufferFrames + ' Frames' : 'Frames unbekannt';
  if (positiv(profil.pufferFrames) && positiv(profil.abtastrate)) puffer += ' (' + dez(1000*profil.pufferFrames/profil.abtastrate,2) + ' ms)';
  if (positiv(profil.pufferMinFrames) && positiv(profil.pufferMaxFrames)) puffer += ' · gemessen ' + profil.pufferMinFrames + '–' + profil.pufferMaxFrames;
  if (profil.pufferwahl) puffer += ' · ' + profil.pufferwahl;
  return {
    kurz: [profil.backend || 'Backend unbekannt', rate, kanaele, profil.sampleformat || 'Format unbekannt'].join(' · '),
    puffer, id: profil.endpunktId || 'unbekannt', generation: positiv(profil.streamGeneration) ? String(profil.streamGeneration) : 'unbekannt',
    bestaetigt: profil.formatBestaetigt === true ? 'bestätigt' : profil.formatBestaetigt === false ? 'noch nicht bestätigt' : 'unbekannt',
  };
}
/** Ausschliesslich gemeldeter Anschluss, keine neue Gerätewahl oder Hörzusage. */
export function geraeteAnschlussBild(selectId, { aktiv, profil, verbunden, gemeldet, weg, eingangAktiv }) {
  const anschluss = {
    geraeteliste: ['Musik', 'Hauptausgang'],
    'cue-geraeteliste': ['Vorhören\u2060', 'Kopfhörer'],
    'booth-geraeteliste': ['Hauptmix', 'Booth / Monitor'],
    'mic-geraeteliste': ['Mikrofon', 'App-Eingang'],
  }[selectId];
  if (!anschluss) return null;
  const mikrofon = selectId === 'mic-geraeteliste';
  const bus = selectId === 'cue-geraeteliste' || selectId === 'booth-geraeteliste';
  const kanalpaar = selectId === 'cue-geraeteliste' ? 'kanal34' : 'kanal56';
  const aus = verbunden && gemeldet === true && ((bus && weg === 'aus') || (mikrofon && eingangAktiv === false));
  const bekannterWeg = !bus || weg === kanalpaar || weg === 'zweiterStream';
  const bekannt = verbunden && gemeldet === true && !aus && bekannterWeg && (!mikrofon || eingangAktiv === true) && typeof aktiv === 'string' && aktiv.length > 0 && !!profil;
  const geraet = bekannt ? aktiv : aus ? 'kein aktiver Anschluss gemeldet' : 'aktiver Anschluss unbekannt';
  const route = !bekannt ? (aus ? 'aus' : 'Weg unbekannt')
    : mikrofon ? 'Eingang aktiv gemeldet'
    : weg === 'kanal34' ? 'Kanal 3/4 desselben Streams'
    : weg === 'kanal56' ? 'Kanal 5/6 desselben Streams'
    : weg === 'zweiterStream' ? 'eigener Stream' : 'Hauptstream';
  return { quelle: anschluss[0], ziel: anschluss[1], geraet, route, zustand: bekannt ? 'gemeldet' : aus ? 'aus' : 'unbekannt' };
}

const profile = new WeakMap();
export function zeichneEndpunktProfil(select, { name, id, aktiv, profil, verbunden, gemeldet, weg, eingangAktiv }) {
  if (!select) return;
  let el = profile.get(select);
  if (!el) {
    const doc=select.ownerDocument, k=doc.createElement('div');k.className='geraeteprofil';k.dataset.profilFuer=select.id;
    const bild=doc.createElement('figure');bild.className='geraete-anschluss';bild.setAttribute('role','img');
    const quelle=doc.createElement('span'),pfeil=doc.createElement('span'),ziel=doc.createElement('span'),route=doc.createElement('figcaption');
    quelle.className='geraete-anschluss-knoten';ziel.className='geraete-anschluss-knoten';pfeil.className='geraete-anschluss-pfeil';pfeil.textContent='\u2192';pfeil.setAttribute('aria-hidden','true');
    route.dataset.profilAnschluss='';bild.append(quelle,pfeil,ziel,route);
    const w=doc.createElement('p'),a=doc.createElement('p'),p=doc.createElement('p');
    w.dataset.profilWunsch='';a.dataset.profilAktiv='';p.dataset.profilKurz='';
    const details=doc.createElement('details'),summary=doc.createElement('summary');summary.textContent='Profil';details.append(summary);
    const werte=doc.createElement('dl');werte.className='werte';
    const felder={};
    for(const [key,titel] of [['wunschId','Gewünschter Endpunkt'],['id','Aktiver Endpunkt'],['generation','Stream-Generation'],['bestaetigt','Format'],['puffer','Puffer / Block']]){const zeile=doc.createElement('div'),dt=doc.createElement('dt'),dd=doc.createElement('dd');dt.textContent=titel;dd.dataset.profilWert=key;zeile.append(dt,dd);werte.append(zeile);felder[key]=dd;}
    const hinweis={"cue-geraeteliste":"Ohne zweiten Ausgang gibt es kein Vorhören. Dasselbe Gerät wie oben wählen heisst Kanal 3/4 desselben Streams — das setzt ein Interface mit vier Kanälen voraus und kostet keine zusätzliche Latenz. Ein anderes Gerät läuft über einen eigenen Stream; zwei Uhren driften, deshalb stehen die Zähler darunter. Der Wechsel wirkt sofort und baut beide Ausgänge neu. Beide Geräte müssen am Rechner auf derselben Abtastrate stehen.","booth-geraeteliste":"Der Monitorausgang für die Kabine: dasselbe Programm wie der Master, aber mit eigenem Pegel — er hängt nicht am Summenregler. Dasselbe Gerät wie oben wählen heisst Kanal 5/6 desselben Streams und setzt sechs Kanäle voraus; Kanal 3/4 gehört dem Kopfhörer, auch wenn gerade keiner läuft. Ein anderes Gerät läuft über einen eigenen Stream. Der Wechsel wirkt sofort und baut alle Ausgänge neu. Beide Geräte müssen am Rechner auf derselben Abtastrate stehen."}[select.id];
    if(hinweis){const absatz=doc.createElement('p');absatz.textContent=hinweis;details.append(absatz);}
    details.append(werte);k.append(bild,w,a,p,details);select.closest('.geraetewahl')?.append(k);el={w,a,p,felder,bild,quelle,ziel,route};profile.set(select,el);
  }
  const bild=geraeteProfilBild(verbunden?profil:null);
  // Als Zeichenkette vergleichen: Generation und Puffer kommen als Zahlen.
  const setze=(e,wert)=>{const text=String(wert);if(e.textContent!==text)e.textContent=text;};
  const anschluss=geraeteAnschlussBild(select.id,{aktiv,profil,verbunden,gemeldet,weg,eingangAktiv});
  if(el.bild.hidden!==!anschluss)el.bild.hidden=!anschluss;
  if(anschluss){
    setze(el.quelle,anschluss.quelle);setze(el.ziel,anschluss.ziel);setze(el.route,anschluss.geraet+' \u00b7 '+anschluss.route);
    if(el.bild.dataset.zustand!==anschluss.zustand)el.bild.dataset.zustand=anschluss.zustand;
    const name=anschluss.quelle+' zu '+anschluss.ziel+': '+anschluss.geraet+'; '+anschluss.route;
    if(el.bild.getAttribute('aria-label')!==name)el.bild.setAttribute('aria-label',name);
  }
  setze(el.w,'Gewünscht: '+(name || (select.id==='geraeteliste'?'Systemstandard':'aus')));
  setze(el.a,'Aktiv: '+(anschluss?.zustand==='aus'?'aus (bestätigt)':verbunden?(aktiv || (profil?'Name unbekannt':'nicht bestätigt')):'unbekannt · Verbindung getrennt'));
  setze(el.p,bild.kurz);
  for(const [key,e] of Object.entries(el.felder))setze(e,key==='wunschId'?(id || 'keine native ID gemeldet'):bild[key]);
}
