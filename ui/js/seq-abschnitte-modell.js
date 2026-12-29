import { zeitBeats, zeitAusBeats, zeitEinheiten } from './schnitt-ebenen-modell.js';
import { rolleAusMuster, pruefeNotenQuelle, notenWunsch } from './piano-roll-quelle.js';

export const ABSCHNITTSNAMEN = ['Intro','Aufbau','Pause','Basspassage','Leadteil','Rückkehr','Höhepunkt'];
export const ABSCHNITTSMODI = {
  wiederholen:'Verknüpfter Abschnitt gleicher Länge. Noten, Groove und Automation bleiben gemeinsam; Änderungen wirken auf alle Verweise. Ein Rückgängig-Schritt.',
  leerVerlaengern:'Gleich langer leerer Abschnitt. Keine Noten, Musterclips oder Automationspunkte werden kopiert. Bestehende Instrumente bleiben verfügbar. Ein Rückgängig-Schritt.',
  entwickeln:'Eigenständiger Abschnitt gleicher Länge. Noten, Groove, Instrumente und Automation werden unverändert kopiert und danach unabhängig bearbeitet. Keine automatische Variation. Ein Rückgängig-Schritt.',
};

export function seqAbschnitte(p) {
  const root = p.arrangements?.find(a=>a.id===p.rootArrangementId);
  if (!root) throw Error('Das Hauptarrangement fehlt.');
  const arrangements=new Map(p.arrangements.map(a=>[a.id,a])),references=new Map();
  for(const c of p.clips)if(c.content?.kind==='arrangement') {
    const id=c.content.arrangementId;references.set(id,(references.get(id)??0)+1);
  }
  return p.clips.filter(c=>c.arrangementId===root.id && c.content?.kind==='arrangement').map(c=>{
    const inner=arrangements.get(c.content.arrangementId);
    if (!inner) throw Error('Die Abschnittsquelle fehlt.');
    return {id:c.id,name:c.name||inner.name,start:zeitBeats(c.start,p.ppq)/4,
      duration:zeitBeats(c.duration,p.ppq)/4,inner:inner.id,
      verknuepft:references.get(inner.id)>1};
  }).sort((a,b)=>a.start-b.start||a.id.localeCompare(b.id));
}

/** Alle Ansichten benutzen dieselben exakten kanonischen Zeiten. */
export function seqAbschnittWunsch(aktion, {clip,name,start,duration,muster}, ppq) {
  if (aktion==='umbenennen') return {tat:'seqAbschnitt',aktion,clip,name};
  if (!['anlegen',...Object.keys(ABSCHNITTSMODI)].includes(aktion)) throw Error('Einen Abschnittsmodus wählen.');
  const time=zeitAusBeats(Number(start)*4,ppq);
  if (aktion==='anlegen') {
    const length=zeitAusBeats(Number(duration)*4,ppq);
    if (zeitEinheiten(length)<=0n) throw Error('Eine positive Abschnittslänge wählen.');
    return {tat:'seqAbschnitt',aktion,muster,name,start:time,duration:length};
  }
  return {tat:'seqAbschnitt',aktion,clip,start:time,...(aktion==='wiederholen'?{}:{name})};
}

export function seqAbschnittMuster(p, clipId) {
  const section=seqAbschnitte(p).find(c=>c.id===clipId);
  if (!section) return [];
  const ids=new Set(p.clips.filter(c=>c.arrangementId===section.inner&&c.content?.kind==='pattern').map(c=>c.content.patternId));
  return p.patterns.filter(m=>ids.has(m.id));
}

export function seqAbschnittQuelle(s,clipId,patternId,trackId=null) {
  const p=s.projekt, section=seqAbschnitte(p).find(c=>c.id===clipId);
  const muster=seqAbschnittMuster(p,clipId).find(m=>m.id===patternId);
  if (!muster) throw Error('Dieser Abschnitt hat keine direkt bearbeitbare Musterquelle.');
  const ids=p.clips.filter(c=>c.arrangementId===section.inner&&c.content?.kind==='pattern'&&c.content.patternId===muster.id).map(c=>c.trackId);
  const spuren=p.tracks.filter(t=>ids.includes(t.id)&&t.content?.kind==='instrument');
  if (!spuren.some(t=>t.id===trackId)) trackId=spuren[0]?.id;
  if (!trackId) throw Error('Die Instrumentenspur fehlt.');
  // Ein neuer Rollentwurf darf keine Kennung einer früheren Geste übernehmen.
  const rolle=rolleAusMuster(muster,p.ppq,trackId,`abschnitt:${crypto.randomUUID()}`);
  return {projekt:s.name,revision:s.revision,ppq:p.ppq,muster:structuredClone(muster),
    ziel:{muster:muster.id},rolle,spuren:structuredClone(spuren),trackId,verlauf:s.verlauf};
}

export function seqAbschnittNotenWunsch(s,bindung,rolle) {
  pruefeNotenQuelle(s.projekt,bindung);
  return notenWunsch(bindung,rolle);
}
