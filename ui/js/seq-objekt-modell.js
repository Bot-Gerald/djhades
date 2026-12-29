/** Objektgriffe auf dem kanonischen Dokument; CAS und Verlauf gehören dem Editor. */
import { seqBesitzer } from './seq-projekt.js';
import { zeitEinheiten } from './schnitt-ebenen-modell.js';
import { schleifenFuellen } from './fahrt-schleife.js';
import { bpmVon } from './muster-tempo.js';

const SUB = 4294967296n;
const clone = value => structuredClone(value);
function time(value) {
  const tick = Number(value / SUB);
  if (!Number.isSafeInteger(tick) || tick < 0) throw Error('Die musikalische Zeit ist zu groß.');
  return {tick, subTick:Number(value % SUB)};
}

/** Die Auswahl wird beim Klick an genau eine bestätigte Revision gebunden. */
export function seqObjektQuelle(stand, platz, trackId, art, {noteIds = [], vonTick = 0, bisTick = null} = {}) {
  if (!stand?.revision || stand.nachladenNoetig) throw Error('Zuerst das Projekt vollständig laden.');
  const owner = seqBesitzer(stand.projekt, stand.adresse), muster = owner.muster[platz];
  if (!muster || !['stimme','muster','bereich','auswahl','projekt'].includes(art)) throw Error('Ein vorhandenes musikalisches Objekt wählen.');
  if (!owner.spuren.some(t => t.id === trackId)) throw Error('Die gewählte Stimme fehlt.');
  const length = zeitEinheiten(muster.length);
  let start = 0n, end = length;
  const tracks = art === 'stimme' || art === 'auswahl' ? [trackId] : owner.spuren.map(t => t.id);
  let ids = null;
  if (art === 'bereich') {
    if (!Number.isSafeInteger(vonTick) || !Number.isSafeInteger(bisTick) || vonTick < 0 || bisTick <= vonTick) {
      throw Error('Einen Bereich mit Anfang vor Ende in ganzen Ticks wählen.');
    }
    start = BigInt(vonTick) * SUB; end = BigInt(bisTick) * SUB;
    if (end > length) throw Error('Der Bereich liegt hinter dem Musterende.');
  }
  if (art === 'auswahl') {
    ids = [...new Set(noteIds)];
    const notes = muster.notes.filter(n => ids.includes(n.id) && n.trackId === trackId);
    if (!ids.length || notes.length !== ids.length) throw Error('Zuerst Noten dieser Stimme in der Piano Roll wählen.');
    start = notes.reduce((s,n) => zeitEinheiten(n.start) < s ? zeitEinheiten(n.start) : s, length);
    end = notes.reduce((s,n) => {
      const e = zeitEinheiten(n.start) + zeitEinheiten(n.duration);
      return e > s ? e : s;
    }, start);
    if (end > length) end = length;
  }
  return {art, quelle:{projekt:stand.name, projektId:stand.projekt.id, revision:stand.revision,
    editRevision:stand.editRevision ?? stand.projekt.editRevision, seqDeck:stand.adresse, musterId:muster.id},
    auswahl:{trackIds:tracks, ...(ids ? {noteIds:ids} : {})},
    bereich:art === 'projekt' ? null : {start:time(start), end:time(end)},
    ppq:stand.projekt.ppq};
}

export function seqObjektPruefen(projekt, adresse, objekt) {
  const owner = seqBesitzer(projekt, adresse), muster = owner.muster.find(m => m.id === objekt.quelle.musterId);
  if (projekt.id !== objekt.quelle.projektId || !muster || owner.adresse !== objekt.quelle.seqDeck) throw Error('Die Objektquelle hat gewechselt. Erneut wählen.');
  return {owner, muster};
}

/** Wiederholt die gewählten Noten hinter ihrem Fenster, ohne fremde Stimmen zu kopieren. */
export function seqObjektDuplizieren(projekt, adresse, objekt) {
  const {muster} = seqObjektPruefen(projekt, adresse, objekt);
  if (!objekt.bereich) throw Error('Zum Duplizieren Stimme, Muster, Notenauswahl oder Bereich wählen.');
  const start = zeitEinheiten(objekt.bereich.start), end = zeitEinheiten(objekt.bereich.end), offset = end - start;
  const tracks = new Set(objekt.auswahl.trackIds), selected = objekt.auswahl.noteIds && new Set(objekt.auswahl.noteIds);
  const notes = muster.notes.filter(n => tracks.has(n.trackId) && (!selected || selected.has(n.id))
    && zeitEinheiten(n.start) >= start && zeitEinheiten(n.start) < end);
  if (!notes.length) throw Error('Das gewählte Objekt enthält keine Notenanfänge.');
  const nextLength = end + offset > zeitEinheiten(muster.length) ? end + offset : zeitEinheiten(muster.length);
  if (nextLength > BigInt(projekt.ppq) * 64n * SUB) throw Error('Die Wiederholung überschreitet 16 Takte.');
  const used = new Set();
  function collect(value) {
    if (!value || typeof value !== 'object') return;
    if (typeof value.id === 'string') used.add(value.id);
    Object.values(value).forEach(collect);
  }
  collect(projekt); let number = 0;
  const copies = notes.map(n => {
    let id; do { id = `note:objekt:${++number}`; } while (used.has(id)); used.add(id);
    return {...clone(n), id, start:time(zeitEinheiten(n.start) + offset)};
  });
  // Wächst das Muster dabei, schwingt weiter, was darin schwingt.
  if (projekt.automation) projekt.automation = schleifenFuellen(projekt, muster.id, time(nextLength).tick);
  muster.notes.push(...copies); muster.length = time(nextLength);
  return projekt;
}

/** Klangkopie enthält Instrument und Kanalparameter; Zielnoten und Routing bleiben bestehen. */
export function seqObjektKlangkopie(projekt, adresse, objekt, zielId) {
  const {owner} = seqObjektPruefen(projekt, adresse, objekt);
  const source = owner.spuren.find(t => t.id === objekt.auswahl.trackIds[0]), target = owner.spuren.find(t => t.id === zielId);
  if (objekt.auswahl.trackIds.length !== 1 || !source || !target || source === target) throw Error('Eine andere Zielstimme für die Klangkopie wählen.');
  const instrument = clone(source.content.instrument);
  const channel = clone(source.channel ?? {});
  // Effektinstanzen besitzen eigene IDs. Sie werden nicht als Klangregler verdoppelt.
  if (target.channel?.effects) channel.effects = clone(target.channel.effects);
  else delete channel.effects;
  target.content.instrument = instrument; target.channel = channel;
  return projekt;
}

export function seqObjektSchuetzen(projekt, adresse, objekt) {
  seqObjektPruefen(projekt, adresse, objekt);
  projekt.extensions ??= {};
  const old = projekt.extensions.favoriteProtection ?? {};
  projekt.extensions.favoriteProtection = {project:objekt.art === 'projekt' || !!old.project,
    patternIds:[...new Set([...(old.patternIds ?? []), ...(objekt.art === 'projekt' ? [] : [objekt.quelle.musterId])])]};
  return projekt;
}

/** Eigenes Schnittdokument: originale Notenzeiten und Automation bleiben erhalten.
 * Das Clipfenster liest den gewünschten Bereich, statt Noten und Regler zu verschieben. */
export function seqObjektSchnittDokument(stand, objekt, name, suffix) {
  const p=clone(stand.projekt),{owner,muster}=seqObjektPruefen(p,stand.adresse,objekt);
  if(!objekt.bereich)throw Error('Für Schnitt und Vorschau Stimme, Muster, Auswahl oder Bereich wählen.');
  const tracks=new Set(objekt.auswahl.trackIds),notes=objekt.auswahl.noteIds&&new Set(objekt.auswahl.noteIds);
  muster.notes=muster.notes.filter(n=>tracks.has(n.trackId)&&(!notes||notes.has(n.id)));
  const start=zeitEinheiten(objekt.bereich.start),end=zeitEinheiten(objekt.bereich.end);
  const host=owner.spuren.find(t=>tracks.has(t.id)&&t.enabled);
  if(!host)throw Error('Das Objekt enthält keine eingeschaltete Stimme.');
  const duration=time(end-start),arrangementId=`arrangement:objekt:${suffix}`,clipId=`clip:objekt:${suffix}`;
  const allIds=new Set();
  function collect(value){if(!value||typeof value!=='object')return;if(typeof value.id==='string')allIds.add(value.id);Object.values(value).forEach(collect);}
  collect(p);if(allIds.has(arrangementId)||allIds.has(clipId))throw Error('Die Objektkennung ist schon vergeben.');
  p.name=name;p.extensions??={};delete p.extensions.favoriteProtection;
  p.extensions.objektUrsprung=clone(objekt);
  p.arrangements??=[];p.clips??=[];
  p.arrangements.push({id:arrangementId,name:'Sequenzer-Objekt',length:duration,
    trackIds:owner.spuren.filter(t=>tracks.has(t.id)).map(t=>t.id),markers:[],regions:[]});
  p.clips.push({id:clipId,name:'Sequenzer-Objekt',arrangementId,trackId:host.id,
    start:time(0n),duration,gainDb:0,fades:{fadeIn:time(0n),fadeOut:time(0n),inCurve:'auto',outCurve:'auto',minimumMs:5},
    content:{kind:'pattern',patternId:muster.id,offset:clone(objekt.bereich.start),loopLength:null,phase:time(0n)},processing:[]});
  p.rootArrangementId=arrangementId;p.tempo=[{at:time(0n),bpm:bpmVon(p,owner.adresse,muster.id)}];
  return {projekt:p,clipId};
}
