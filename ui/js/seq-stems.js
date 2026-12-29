import { schlagWort } from './schlag-name.js';

/** Gemeinsame Exportwahl für das Studio; keine Änderung des Projektroutings. */
export function seqStemWunsch({abgriff = 'nachKanal', master = false, tailArt = 'schwellwert', sekunden = 10,
  dbfs = -60, spuren = [], gruppen = new Map(), sends = new Set(), einzelspuren = true} = {}) {
  if (!['mix','instrument','vorFader','nachKanal'].includes(abgriff)) throw Error('Einen Signalabgriff wählen.');
  if (!['abschneiden','fest','schwellwert'].includes(tailArt)) throw Error('Eine Ausklangregel wählen.');
  if (!Number.isFinite(sekunden) || sekunden < 0 || sekunden > 10) throw Error('Ausklang: 0 bis 10 Sekunden wählen.');
  if (!Number.isFinite(dbfs) || dbfs < -120 || dbfs > -20) throw Error('Schwellwert: −120 bis −20 dBFS wählen.');
  if (!spuren.length || new Set(spuren.map(s => s.id)).size !== spuren.length) throw Error('Keine eindeutigen Spuren in der Folge.');
  const ids = new Set(spuren.map(s => s.id)), gruppiert = new Map();
  for (const [id, roh] of gruppen) {
    const name = roh.trim();
    if (!name) continue;
    if (!ids.has(id) || name.length > 80 || /[\u0000-\u001f]/.test(name)) throw Error('Eine Stemgruppe ist ungültig.');
    const key = name.toLocaleLowerCase('de');
    if (!gruppiert.has(key)) gruppiert.set(key, {name,spuren:[]});
    gruppiert.get(key).spuren.push(id);
  }
  const groups = [...gruppiert.values()];
  if (groups.length > 32) throw Error('Höchstens 32 Stemgruppen bilden.');
  if (!einzelspuren && groups.reduce((n,g) => n + g.spuren.length, 0) !== spuren.length) throw Error('Für Gruppenausgabe jede Spur einer Gruppe zuordnen.');
  if ([...sends].some(id => !ids.has(id))) throw Error('Eine Sendspur fehlt in der Folge.');
  const tail = tailArt === 'abschneiden' ? {art:tailArt} : tailArt === 'fest'
    ? {art:tailArt,sekunden} : {art:tailArt,dbfs,maxSekunden:sekunden};
  // Im Mixer stehen die Rückwege selbst als Dateien daneben; einen gemeinsamen Return gibt es dort nicht.
  return {abgriff,master,tail,einzelspuren,gruppen:groups,sendSpuren:abgriff==='mix'?[]:[...sends]};
}

/** Was „Wie im Mixer“ nicht mitnehmen kann, weil es über die ganze Summe rechnet. */
const OHNE = {summenkette:'Summenkette',clubfilter:'Clubfilter'};

export function seqStemErgebnis(e) {
  const m = e?.stems;
  if (!m || m.version !== 1 || !Array.isArray(m.dateien) || !m.dateien.length || m.summenpruefung?.bestanden !== true
      || !Number.isSafeInteger(m.frames) || m.frames<=0 || !Number.isSafeInteger(m.musikFrames) || m.musikFrames<=0
      || !Number.isSafeInteger(m.tailFrames) || m.tailFrames<0 || m.frames!==m.musikFrames+m.tailFrames
      || !Number.isFinite(m.abtastrate) || m.abtastrate<=0) {
    throw Error('Der Stem-Dateisatz oder seine Summenprüfung wurde nicht bestätigt.');
  }
  if (m.dateien.some(f => f.startFrame !== 0 || f.frames !== m.frames || f.musikFrames !== m.musikFrames)) {
    throw Error('Die Stemdateien haben keine gemeinsamen Grenzen.');
  }
  const ohne = (m.ohne ?? []).map(k => OHNE[k]).filter(Boolean);
  return `${m.dateien.length} Dateien${ohne.length ? `, ohne ${ohne.join(' und ')}` : ''} · ${(m.musikFrames/m.abtastrate).toFixed(2).replace('.',',')} s Musik + ${(m.tailFrames/m.abtastrate).toFixed(2).replace('.',',')} s Ausklang · Summe geprüft${m.tailAmLimit ? ' · Tailgrenze erreicht' : ''} · ${m.manifestPfad}`;
}

/** Abgriffe ohne gemeinsamen Return: Die Häkchen je Spur bewirken dort nichts. */
const OHNE_RETURN = ['instrument','mix'];

export function ruesteStemWahl(host, spurenLesen) {
  const el = (tag,text='') => Object.assign(document.createElement(tag), {textContent:text});
  // Keine Klappe: Der Schalter steht offen im Format, und was nur für Stems gilt, kommt mit ihm.
  const details = el('div');
  details.className = 'seq-stems'; details.id = 'seq-stems';
  const feld = (text,node) => {const label = el('label',text);label.append(node);return label;};
  // Erst der Schalter, dann das Wort, wie bei „Datei ersetzen“ daneben: Sonst schaut man in derselben Zeile auf den falschen.
  const kipper = (text,node,satz='') => {const label = el('label');label.className='schalter';label.append(node,el('span',text));if(satz)label.title=satz;return label;};
  const select = (id,options) => {const node = el('select');node.id=id;for(const [value,text] of options){const o=el('option',text);o.value=value;node.append(o);}return node;};
  const aktiv = el('input'); aktiv.type='checkbox'; aktiv.id='seq-stems-aktiv';
  const abgriff = select('seq-stems-abgriff', [['mix','Wie im Mixer'],['nachKanal','Spurklang, ohne Mixer'],['vorFader','Mit Effekten, vor dem Fader'],['instrument','Nur das Instrument']]);
  const tail = select('seq-stems-tail',[['schwellwert','Bis es still ist'],['fest','Feste Zeit'],['abschneiden','Am Ende abschneiden']]);
  const sekunden=el('input');Object.assign(sekunden,{type:'number',min:'0',max:'10',step:'0.1',value:'10',id:'seq-stems-sekunden'});
  const dbfs=el('input');Object.assign(dbfs,{type:'number',min:'-120',max:'-20',step:'1',value:'-60',id:'seq-stems-dbfs'});
  const master=el('input');master.type='checkbox';master.id='seq-stems-master';
  const einzel=el('input');einzel.type='checkbox';einzel.checked=true;einzel.id='seq-stems-einzel';
  const controls=el('div');controls.className='seq-stems-felder';
  const laengeWort=el('span','Höchstens (s)'),laenge=feld('',laengeWort),leiser=feld('Leiser als (dBFS)',dbfs);
  laenge.append(sekunden);
  const nurStems=[feld('Klang',abgriff),feld('Ausklang',tail),laenge,leiser,
    kipper('Jede Spur',einzel,'Jede Spur als eigene Datei; aus: nur die Gruppen'),kipper('Mix dazu',master,'Dazu der fertige Mix mit der Summenkette')];
  controls.append(kipper('Als Stems',aktiv,'Spuren und Gruppen als einzelne Dateien statt einer'),...nurStems);
  aktiv.setAttribute('aria-description','Alle Dateien beginnen bei Frame 0. Trockene Spuren oder Gruppen plus Returns ergeben die Referenz vor Master. Der Master wird einmal auf dem Mix gerechnet. Keine Einzelnormalisierung.');
  const tabelle=el('div');tabelle.className='seq-stems-spuren';tabelle.id='seq-stems-spuren';
  abgriff.setAttribute('aria-description','Wie im Mixer: jede Spur mit Fader, Breite, Pan und Pumpen, dazu Effekt, Raum, Echo und Glanz als eigene Dateien. Summenkette und Clubfilter bleiben draußen, sie rechnen über die ganze Summe.');
  tabelle.setAttribute('aria-description','Gemeinsamer Return: Häkchen wählen die Sendspuren; gespeicherte Sendpegel gelten. Bass und Kick ohne Häkchen bleiben dort trocken. Gleicher Gruppenname fasst Spuren zusammen; leer lässt sie einzeln.');
  details.append(controls,tabelle);host.append(details);
  nurStems.push(tabelle);for(const node of nurStems)node.hidden=true;
  const gruppen=new Map(),sends=new Set();let key='',spuren=[],inputs=[];
  function aktualisiere(gesperrt) {
    spuren=spurenLesen?.()??[];
    const neu=spuren.map(s=>`${s.id}:${s.name}:${s.channel?.effectSend}`).join('|');
    if (neu!==key && !details.contains(document.activeElement)) {
      key=neu;tabelle.replaceChildren();inputs=[];
      for(const [nr,s] of spuren.entries()) {
        // Kurz wie im Rack („Hat zu“), nur auf dem Schirm: Der Auftrag trägt den ganzen Namen.
        const zeile=el('div'),send=el('input'),gruppe=el('input'),name=schlagWort(s.name);zeile.className='seq-stems-spur';send.type='checkbox';
        // Die Vorgabe des Exportauftrags ist trocken; kein Projekt-Send wird verändert.
        send.checked=sends.has(s.id);send.disabled=!(s.channel?.effectSend>0);
        send.setAttribute('aria-label',`${name}: in gemeinsamen Return senden`);
        send.addEventListener('change',()=>send.checked?sends.add(s.id):sends.delete(s.id));
        gruppe.type='text';gruppe.maxLength=80;gruppe.placeholder='keine Gruppe';gruppe.value=gruppen.get(s.id)??'';
        gruppe.setAttribute('aria-label',`${name}: Stemgruppe`);gruppe.addEventListener('input',()=>gruppen.set(s.id,gruppe.value));
        zeile.append(el('span',`${nr+1} · ${name}`),feld(`Send (${Number(s.channel?.effectSend??0).toFixed(2).replace('.',',')})`,send),feld('Gruppe',gruppe));
        inputs.push({send,gruppe,spur:s});tabelle.append(zeile);
      }
    }
    // Nur bei Aenderung: Dieser Haken laeuft im Bildtakt.
    const sperre=(node,wert)=>{if(node.disabled!==wert)node.disabled=wert;};
    sperre(aktiv,gesperrt);
    // Ein Feld, das bei dieser Regel nichts tut, steht nicht da; das Wort der Länge folgt ihr.
    const ohne=[...(tail.value==='abschneiden'?[laenge]:[]),...(tail.value==='schwellwert'?[]:[leiser])];
    for(const node of nurStems){const weg=!aktiv.checked||ohne.includes(node);if(node.hidden!==weg)node.hidden=weg;}
    const wort=tail.value==='fest'?'Dauer (s)':'Höchstens (s)';if(laengeWort.textContent!==wort)laengeWort.textContent=wort;
    const aus=gesperrt||!aktiv.checked;
    for(const node of [abgriff,tail,master,einzel])sperre(node,aus);
    sperre(sekunden,aus||tail.value==='abschneiden');sperre(dbfs,aus||tail.value!=='schwellwert');
    for(const {send,gruppe,spur} of inputs){sperre(send,aus||OHNE_RETURN.includes(abgriff.value)||!(spur.channel?.effectSend>0));sperre(gruppe,aus);}
    return aktiv.checked;
  }
  for(const node of [aktiv,tail,abgriff])node.addEventListener('change',()=>aktualisiere(aktiv.disabled));
  return {
    zeichne:aktualisiere,
    wunsch:()=>aktiv.checked?seqStemWunsch({abgriff:abgriff.value,master:master.checked,tailArt:tail.value,
      sekunden:Number(sekunden.value),dbfs:Number(dbfs.value),spuren,gruppen:new Map([...gruppen].filter(([id])=>spuren.some(s=>s.id===id))),
      sends:OHNE_RETURN.includes(abgriff.value)?new Set():new Set([...sends].filter(id=>spuren.some(s=>s.id===id))),einzelspuren:einzel.checked}):null,
  };
}
