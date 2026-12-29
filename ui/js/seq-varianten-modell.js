/** Klangbindungen verwenden reguläre Spuren. Live, Vorhören und Offline-Render
 * lesen damit denselben Patch, ohne ein zweites Klangmodell im Callback. */
import { seqBesitzer } from './seq-projekt.js';
import { SEQ_MAX_STIMMEN } from './protocol.js';
const copy = value => JSON.parse(JSON.stringify(value));

export function seqObjektIds(project, prefix = 'variant') {
  const ids = new Set();
  function collect(value) {
    if (!value || typeof value !== 'object') return;
    if (typeof value.id === 'string') ids.add(value.id);
    Object.values(value).forEach(collect);
  }
  collect(project);
  let counter = 0;
  return () => {
    let id;
    do { id = `${prefix}:${++counter}`; } while (ids.has(id));
    ids.add(id); return id;
  };
}

export function seqKlangSpuren(project, address, pattern) {
  return klangSpuren(project,seqBesitzer(project,address).spuren,pattern);
}
function klangSpuren(project, spuren, pattern) {
  const jeId=new Map(spuren.map(t=>[t.id,t])), noten=new Set(pattern.notes.map(n=>n.trackId));
  let ids = project.extensions?.patternSounds?.[pattern.id];
  if (ids==null) {
    // Alte Snapshots enthalten aufgefüllte, ausgeschaltete Reserveplätze. Sie
    // belegen keinen Variantenklang, solange keine Note/Bahn sie adressiert.
    const used=new Set(noten), bahnen=new Set(pattern.automationIds??[]);
    for (const lane of project.automation??[]) if (bahnen.has(lane.id)) used.add(lane.targetId);
    const active=spuren.filter(t=>t.enabled!==false||used.has(t.id));
    ids=(active.length?active:[spuren[0]]).map(t=>t.id);
  }
  // Ein bewusster Notengriff auf eine weitere Rackspur bindet auch deren Klang.
  const alle=new Set([...(Array.isArray(ids)?ids:[]),...noten]);
  if (!Array.isArray(ids) || !ids.length || new Set(ids).size !== ids.length || [...alle].some(id=>!jeId.has(id))) {
    throw Error('Die Klangbindung dieses Musters ist unvollständig.');
  }
  return [...alle].map(id=>jeId.get(id));
}

/** Die anderen Muster, die mindestens eine Klangspur mit diesem teilen. */
function mitgenutzt(project,address,pattern,tracks) {
  const {muster,spuren}=seqBesitzer(project,address), eigene=new Set(tracks.map(t=>t.id));
  return muster.filter(other=>other.id!==pattern.id && klangSpuren(project,spuren,other).some(t=>eigene.has(t.id)));
}

/** Die Klangbindung in wenigen Wörtern für die Klappe; den ganzen Satz (`seqKlangText`) trägt der Hinweis. */
export function seqKlangKurz(project,address,pattern) {
  const shared = mitgenutzt(project,address,pattern,seqKlangSpuren(project,address,pattern));
  if (!shared.length) return 'Eigener Klang';
  return `Klang mit ${shared.length === 1 ? shared[0].name : `${shared.length} Mustern`} geteilt`;
}

export function seqKlangText(project,address,pattern) {
  const owner = seqBesitzer(project,address), tracks = seqKlangSpuren(project,address,pattern);
  const shared = mitgenutzt(project,address,pattern,tracks);
  // Kleine Bindungen bleiben konkret; grosse brauchen keine Liste aller 64 Stimmen.
  const voices = tracks.length <= 4
    ? `Stimmen ${tracks.map(t=>owner.spuren.findIndex(s=>s.id===t.id)+1).join(', ')}`
    : `${tracks.length} Stimmen`;
  const others = shared.length <= 2 ? shared.map(m=>m.name).join(', ')
    : `${shared.length} weiteren Mustern`;
  return `Klang: ${voices} · ${shared.length
    ? `gemeinsam mit ${others}` : 'unabhängig von den anderen Mustern'}`;
}

/**
 * Eine Fahrtschleife ist eine gewöhnliche Bahn; nur ihre Länge steht daneben. Wer Bahnen kopiert, gibt hier die Einträge der
 * neuen Kennungen mit: Ohne sie klingt die Fahrt, aber am Regler fehlen Kreis, Längenwahl und „Schleife beenden“. `vorher`
 * ebenso für `extensions.fahrtVorher`, die Fahrt, die das Beenden zurückholt.
 */
export function seqSchleifenNachziehen(project, laengen = {}, vorher = {}) {
  const da = new Set((project.automation??[]).map(l=>l.id));
  for (const [name,neue] of [['fahrtschleifen',laengen],['fahrtVorher',vorher]]) {
    const alt = project.extensions?.[name];
    if (!alt && !Object.keys(neue).length) continue;
    const gilt = Object.fromEntries(Object.entries({...alt,...neue}).filter(([id])=>da.has(id)));
    project.extensions ??= {};
    if (Object.keys(gilt).length) project.extensions[name] = gilt;
    else delete project.extensions[name];
  }
}

/** Kopiert Automationsbahnen samt Punktkennungen und Schleifenvermerk; unbenutzte alte
 * Zielbahnen dürfen nicht als freie, projektweite Automation weiterklingen. */
export function seqAutomationKopieren(project, source, target, remap = new Map(), next = seqObjektIds(project)) {
  const schleifen = {}, vorher = {};
  const lanes = source.automationIds.map(id=>{
    const original = project.automation?.find(l=>l.id===id);
    if (!original) throw Error('Eine Automationsbahn der Quelle fehlt.');
    const lane = copy(original);
    lane.id = next(); lane.targetId = remap.get(lane.targetId) ?? lane.targetId;
    if (project.extensions?.fahrtschleifen?.[id]) schleifen[lane.id] = project.extensions.fahrtschleifen[id];
    if (project.extensions?.fahrtVorher?.[id]) vorher[lane.id] = copy(project.extensions.fahrtVorher[id]);
    if (lane.effectId) lane.effectId = remap.get(lane.effectId) ?? lane.effectId;
    lane.points = lane.points.map(point=>({...point,id:next()}));
    return lane;
  });
  const old = new Set(target.automationIds);
  const used = new Set(project.patterns.filter(p=>p.id!==target.id).flatMap(p=>p.automationIds));
  project.automation = (project.automation??[]).filter(l=>!old.has(l.id)||used.has(l.id));
  project.automation.push(...lanes);
  target.automationIds = lanes.map(l=>l.id);
  seqSchleifenNachziehen(project,schleifen,vorher);
}

/** Alles wird auf einem Entwurf vorbereitet; jede Absage lässt das Original
 * unverändert. Zusätzliche Klänge belegen reguläre, sichtbar benannte Stimmen. */
export function seqKlangAbzweigen(project, address, slot) {
  const draft = copy(project), owner = seqBesitzer(draft,address), pattern = owner.muster[slot];
  if (!pattern) throw Error('Ein vorhandenes Muster wählen.');
  const tracks = seqKlangSpuren(draft,address,pattern);
  if (owner.spuren.length+tracks.length > SEQ_MAX_STIMMEN) {
    throw Error(`Klangkopie braucht ${tracks.length} freie Stimmen; höchstens ${SEQ_MAX_STIMMEN} je Sequenzer. Alternativ das Projekt kopieren.`);
  }
  const next = seqObjektIds(draft), remap = new Map(tracks.map(t=>[t.id,next()]));
  const clones = tracks.map(track=>{
    const clone = copy(track); clone.id = remap.get(track.id);
    clone.name = `${track.name} · ${pattern.name}`;
    for (const effect of clone.channel?.effects??[]) {
      const id = next(); remap.set(effect.id,id); effect.id = id;
    }
    return clone;
  });
  const sounds = {...draft.extensions?.patternSounds};
  for (const p of owner.muster) sounds[p.id] ??= seqKlangSpuren(draft,address,p).map(t=>t.id);
  sounds[pattern.id] = clones.map(t=>t.id);
  for (const arrangement of draft.arrangements??[]) {
    const added = tracks.filter(t=>arrangement.trackIds.includes(t.id)).map(t=>remap.get(t.id));
    if (arrangement.trackIds.length+added.length > 64) throw Error('Die Klangkopie überschreitet 64 Arrangementspuren. Alternativ das Projekt kopieren.');
    arrangement.trackIds.push(...added);
  }
  const routes = (draft.routes??[]).filter(r=>r.from.kind==='track'&&remap.has(r.from.id))
    .map(r=>({...copy(r),id:next(),from:{...r.from,id:remap.get(r.from.id)},
      to:{...r.to,id:remap.get(r.to.id)??r.to.id}}));
  draft.tracks.push(...clones);
  const entity = owner.adresse==='global' ? draft.globalSequencer : draft.decks.find(d=>d.id===owner.id);
  entity.trackIds.push(...clones.map(t=>t.id));
  pattern.notes.forEach(n=>{n.trackId=remap.get(n.trackId);});
  // Das Muster spielt jetzt auf eigenen Spuren: Die Pausen seiner Kettenglieder nennen sie mit. Glieder anderer
  // Muster behalten ihre.
  for (const glied of owner.zustand.chain??[]) {
    if (glied.patternId!==pattern.id) continue;
    for (const pause of glied.pauses??[]) pause.trackIds=pause.trackIds.map(id=>remap.get(id)??id);
  }
  seqAutomationKopieren(draft,pattern,pattern,remap,next);
  draft.routes ??= []; draft.routes.push(...routes);
  draft.extensions ??= {}; draft.extensions.patternSounds = sounds;
  // Auch freie Spurbahnen gehören zum Klang. Die Kopie bekommt eigene Ziele.
  const local = new Set(draft.patterns.flatMap(p=>p.automationIds));
  for (const lane of [...draft.automation]) {
    if (local.has(lane.id) || !remap.has(lane.targetId)) continue;
    const cloned = copy(lane); cloned.id=next(); cloned.targetId=remap.get(lane.targetId);
    if (cloned.effectId) cloned.effectId=remap.get(cloned.effectId)??cloned.effectId;
    cloned.points=cloned.points.map(p=>({...p,id:next()})); draft.automation.push(cloned);
  }
  Object.assign(project,draft);
  return project;
}
