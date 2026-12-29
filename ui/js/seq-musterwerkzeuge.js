/** Musterwerkzeuge arbeiten auf dem Entwurf von SeqProjektClient.aendere.
 * Projekt-CAS, Undo und Live-Aktivierung bleiben beim vorhandenen Client. */
import { seqBesitzer } from './seq-projekt.js';
import { zeitEinheiten } from './schnitt-ebenen-modell.js';
import { seqKlangSpuren, seqAutomationKopieren, seqObjektIds, seqSchleifenNachziehen } from './seq-varianten-modell.js';
import { seqLaengePruefen } from './seq-laenge.js';
import { eigenerKlang, musterKlangSetzen } from './geraet-musterklang.js';
import { fahrtKurve, streckenWert } from './geraet-fahrtwert.js';
import { PUNKTE_MAX } from './fahrt-grenzen.js';
import { schleifenSperre } from './fahrt-schleife.js';
import { eigenesTempo, kettenTempoSatz } from './muster-tempo.js';

const SUB = 4294967296n;
const kopie = wert => JSON.parse(JSON.stringify(wert));

/** Kette gehört dem kanonischen Besitzer, nicht dem alten 16-Schritt-Raster. */
export function seqKetteSetzen(projekt,adresse,glieder,an) {
  const o=seqBesitzer(projekt,adresse);
  if (!Array.isArray(glieder)||glieder.length>64||typeof an!=='boolean'||(an&&!glieder.length)) throw Error('Eine Kette mit 1 bis 64 Gliedern wählen.');
  const chain=glieder.map(g=>{
    const muster=musterplatz(o,g.platz);
    if (!Number.isInteger(g.wiederholungen)||g.wiederholungen<1||g.wiederholungen>64) throw Error('1 bis 64 Wiederholungen je Kettenglied wählen.');
    return {patternId:muster.id,repeats:g.wiederholungen,...(g.name?{name:g.name}:{}),...(g.pausen?.length?{pauses:g.pausen}:{}),...g.rest};
  });
  const satz=an ? kettenTempoSatz(projekt,adresse,chain) : null;
  if (satz) throw Error(satz);
  o.zustand.chain=chain;o.zustand.chainEnabled=an;
  return projekt;
}

function musterplatz(besitzer, platz) {
  if (!Number.isInteger(platz) || platz < 0 || platz >= 8 || !besitzer.muster[platz]) {
    throw Error('Einen vorhandenen Musterplatz von 1 bis 8 wählen.');
  }
  return besitzer.muster[platz];
}

function laengeVon(muster) {
  seqLaengePruefen(muster.length);
  const laenge = zeitEinheiten(muster.length);
  if (laenge <= 0n) throw Error('Die Musterlänge muss positiv sein.');
  if (!Array.isArray(muster.notes) || muster.notes.some(n =>
    zeitEinheiten(n.start) < 0n || zeitEinheiten(n.start) >= laenge || zeitEinheiten(n.duration) <= 0n)) {
    throw Error('Eine Note liegt außerhalb der Musterquelle.');
  }
  return laenge;
}

function zeitAusEinheiten(wert) {
  const tick = Number(wert / SUB);
  if (!Number.isSafeInteger(tick)) throw Error('Die musikalische Zeit ist nicht exakt darstellbar.');
  return {tick, subTick:Number(wert % SUB)};
}

/** Kennungen müssen im gesamten Dokument frei sein, auch gegenüber Samples,
 * Clips und Automationsspuren. Der kurze Präfix bleibt unter der ID-Grenze. */
function neueIds(projekt) {
  const ids = new Set();
  function sammeln(wert) {
    if (!wert || typeof wert !== 'object') return;
    if (typeof wert.id === 'string') ids.add(wert.id);
    for (const kind of Object.values(wert)) sammeln(kind);
  }
  sammeln(projekt);
  let zaehler = 0;
  return (art='note') => {
    let id;
    do { id = `${art}:seq-kopie:${++zaehler}`; } while (ids.has(id));
    ids.add(id);
    return id;
  };
}

/** Ein Projektgriff fügt die bestätigte mehrstimmige Aufnahme hinzu. */
export function seqFreieNotenAnhaengen(projekt,adresse,musterId,noten) {
  const owner=seqBesitzer(projekt,adresse),muster=owner.muster.find(m=>m.id===musterId);
  if (!muster) throw Error('Das Aufnahmemuster fehlt inzwischen. Der Entwurf bleibt erhalten.');
  const laenge=laengeVon(muster),tracks=new Set(owner.spuren.map(s=>s.id)),neueId=neueIds(projekt);
  if (!Array.isArray(noten)||noten.length>512) throw Error('Höchstens 512 aufgenommene Noten sichern.');
  const hinzu=noten.map(n=>{
    if (!tracks.has(n.trackId) || !Number.isInteger(n.pitch) || n.pitch<0 || n.pitch>127
        || !Number.isInteger(n.velocity) || n.velocity<1 || n.velocity>127
        || zeitEinheiten(n.start)<0n || zeitEinheiten(n.start)>=laenge || zeitEinheiten(n.duration)<=0n) {
      throw Error('Eine aufgenommene Note passt nicht mehr ins Muster. Der Entwurf bleibt erhalten.');
    }
    const instrument=owner.spuren.find(s=>s.id===n.trackId).content?.instrument;
    return {...kopie(n),id:neueId(),releaseVelocity:0,ratchet:1,originalStart:null,
      mode:instrument?.noteMode==='oneShot'?'oneShot':'gate'};
  });
  muster.notes.push(...hinzu);
  return projekt;
}

/**
 * Die Musterplätze, auf denen eine Kopie nichts ersetzt, vom Platz hinter `von` aus der Reihe nach (hinter dem letzten
 * geht es vorn weiter); leer, wenn keiner frei ist. Belegt machen einen Platz Noten, für die vollständige Kopie auch eine
 * eingeschaltete Fahrt. Ausgeschaltete Bahnen und ein eigener Klang ohne Noten zählen nicht: Sie liegen auf vielen leeren
 * Mustern, und keiner hört sie.
 */
export function seqFreiePlaetze(projekt, adresse, von, modus = 'vollstaendig') {
  const {muster} = seqBesitzer(projekt, adresse);
  const schutz = projekt.extensions?.favoriteProtection;
  if (schutz?.project) return [];
  let fahrten = null;
  const faehrt = m => {
    if (modus!=='vollstaendig' || !m.automationIds?.length) return false;
    fahrten ??= new Set((projekt.automation??[]).filter(b=>b.enabled!==false && b.points?.length).map(b=>b.id));
    return m.automationIds.some(id=>fahrten.has(id));
  };
  const frei = [];
  for (let schritt=1; schritt<8; schritt++) {
    // Ein Platz, auf dem noch kein Muster liegt, ist frei: `seqMusterKopieren` legt es an.
    const nr = (von+schritt)%8, m = muster[nr];
    if (!m) frei.push(nr);
    else if (!m.notes.length && !schutz?.patternIds?.includes(m.id) && !faehrt(m)) frei.push(nr);
  }
  return frei;
}

/**
 * „nurNoten“ behält Zielgroove, Zieltempo, Zielautomation und Zielklang. „vollstaendig“ nimmt alles mit, was das Muster
 * klingen lässt: Groove, eigenes Tempo, eigene Bahnen samt Schleifenvermerk, die Spurbindung und den Klang je Muster — hat
 * die Quelle keinen eigenen, spielt auch die Kopie den gemeinsamen, und ohne eigenes Tempo im Grundtempo. Beide Modi
 * behalten Zielkennung/Besitzer; jede Absage ist unteilbar.
 */
export function seqMusterKopieren(projekt, adresse, quellPlatz, zielPlatz, modus = 'nurNoten') {
  if (!['nurNoten','vollstaendig'].includes(modus)) throw Error('Nur Noten oder vollständig wählen.');
  const fehlt = Number.isInteger(zielPlatz) && zielPlatz>=0 && zielPlatz<8 && !seqBesitzer(projekt, adresse).muster[zielPlatz];
  const entwurf = kopie(fehlt ? seqMusterAnlegen(projekt, adresse, zielPlatz, quellPlatz) : projekt), besitzer = seqBesitzer(entwurf, adresse);
  const quelle = musterplatz(besitzer, quellPlatz), ziel = musterplatz(besitzer, zielPlatz);
  if (quelle.id === ziel.id) throw Error('Zum Kopieren einen anderen Musterplatz wählen.');
  laengeVon(quelle);
  const quellKlang = seqKlangSpuren(entwurf,adresse,quelle);
  const zielKlang = seqKlangSpuren(entwurf,adresse,ziel);
  if (modus==='nurNoten' && quellKlang.length!==zielKlang.length) throw Error('Nur Noten braucht dieselbe Anzahl gebundener Klangspuren in Quelle und Ziel.');
  const bindung = new Map(quellKlang.map((t,i)=>[t.id,modus==='nurNoten'?zielKlang[i].id:t.id]));
  const neueId = neueIds(entwurf);
  const noten = quelle.notes.map(n => ({...kopie(n), id:neueId(),trackId:bindung.get(n.trackId)}));
  const laenge = kopie(quelle.length);
  ziel.notes = noten;
  ziel.length = laenge;
  if (modus==='vollstaendig') {
    ziel.name = `${quelle.name} Kopie`;
    ziel.groove = kopie(quelle.groove);
    const tempo = eigenesTempo(quelle);
    if (tempo===null) delete ziel.tempoBpm; else ziel.tempoBpm = tempo;
    seqAutomationKopieren(entwurf,quelle,ziel,new Map([[quelle.id,ziel.id]]),seqObjektIds(entwurf));
    entwurf.extensions ??= {};
    entwurf.extensions.patternSounds = {...entwurf.extensions.patternSounds,[ziel.id]:quellKlang.map(t=>t.id)};
    musterKlangSetzen(entwurf,ziel.id,eigenerKlang(entwurf,quelle.id));
    if(entwurf.extensions.variantRatings) delete entwurf.extensions.variantRatings[ziel.id];
  }
  Object.assign(projekt,entwurf);
  return projekt;
}

/** Leeren nimmt ausschließlich die Noten aus dieser gemeinsamen Quelle. */
export function seqMusterLeeren(projekt, adresse, platz) {
  musterplatz(seqBesitzer(projekt, adresse), platz).notes = [];
  return projekt;
}

/** Geräte- und Effektregler fahren Strecken von Punkt zu Punkt; alle übrigen Bahnen (Pegel, alte Namen) setzen ihren Wert
 * nur an den Punkten — dieselbe Unterscheidung wie in der Engine (`planung/bindung.rs`, `planung/compiler.rs`). */
const istFahrt = bahn => !!bahn.effectId || String(bahn.parameter??'').includes('.');

/**
 * Die Punkte einer Bahn für das doppelt so lange Muster: Jede Hälfte klingt wie bisher ein Durchlauf. Punkte am alten
 * Ende und dahinter spielt die Engine heute nicht, in der Mitte des längeren Musters täte sie es: Eine Stufe fällt dort
 * weg, eine Strecke endet einen Tick vor der Naht, und an der Naht steht wieder der Anfangswert.
 */
function punkteVerdoppeln(bahn, laenge, neueId) {
  const punkte = (bahn.points??[]).map(punkt=>({punkt,t:zeitEinheiten(punkt.at)}));
  const setze = (punkt,t,mehr) => ({...kopie(punkt),at:zeitAusEinheiten(t),...mehr});
  const zweite = punkte.map(({punkt,t})=>setze(punkt,t+laenge,{id:neueId('punkt')}));
  const erste = punkte.filter(p=>p.t<laenge).map(p=>p.punkt);
  if (!punkte.length || !istFahrt(bahn)) return [...erste,...zweite];
  const anfang = punkte[0], letzter = punkte[erste.length-1], danach = punkte[erste.length], naht = [];
  // Vor dem ersten Punkt gilt sein Wert: Liegen alle hinter dem Ende, steht der Regler die ganze Zeit darauf.
  if (!letzter) return [setze(anfang.punkt,0n,{curve:'gehalten'}),...zweite];
  const kurve = fahrtKurve(letzter.punkt.curve), ende = laenge-SUB;
  if (danach && kurve!=='gehalten' && ende>letzter.t) {
    const wert = danach.t===laenge ? danach.punkt.value
      : streckenWert(kurve,letzter.punkt.value,danach.punkt.value,Number(ende-letzter.t)/Number(danach.t-letzter.t));
    naht.push(setze(danach.punkt,ende,{value:wert,curve:'gehalten'}));
  } else if (kurve!=='gehalten') erste[erste.length-1] = {...letzter.punkt,curve:'gehalten'};
  if (anfang.t>0n) naht.push(setze(anfang.punkt,laenge,{id:neueId('punkt'),curve:'gehalten'}));
  return [...erste,...naht,...zweite];
}

/**
 * Wiederholt das Muster: alle Noten und alle Fahrten mit exakt der bisherigen MusicalTime-Länge als Versatz. Die erste
 * Hälfte und sämtliche Notenmetadaten bleiben erhalten. Eine Bahn, die auch ein anderes Muster benutzt, bekommt dieses
 * Muster als eigene Kopie.
 */
export function seqMusterVerdoppeln(projekt, adresse, platz, neueId = neueIds(projekt)) {
  const muster = musterplatz(seqBesitzer(projekt, adresse), platz);
  const laenge = laengeVon(muster);
  if (!Number.isSafeInteger(projekt.ppq) || projekt.ppq <= 0) throw Error('Der Projektzeitmaßstab fehlt.');
  const neueLaenge = seqLaengePruefen(zeitAusEinheiten(laenge * 2n));
  const wiederholung = muster.notes.map(n => ({...kopie(n), id:neueId(),
    start:zeitAusEinheiten(zeitEinheiten(n.start) + laenge)}));
  const eigene = new Set(muster.automationIds??[]), schleifen = {}, vorher = {};
  const geteilt = new Set(projekt.patterns.filter(m=>m!==muster).flatMap(m=>m.automationIds??[]));
  const ersatz = new Map(), dazu = [];
  for (const bahn of projekt.automation??[]) {
    if (!eigene.has(bahn.id)) continue;
    const points = punkteVerdoppeln(bahn,laenge,neueId);
    if (istFahrt(bahn) && points.length>PUNKTE_MAX) {
      const weite = projekt.extensions?.fahrtschleifen?.[bahn.id];
      throw Error((weite && schleifenSperre(projekt,bahn,weite,neueLaenge.tick)) || `Eine Fahrt dieses Musters hätte doppelt so lang ${points.length} Punkte, höchstens ${PUNKTE_MAX} sind möglich. Nichts geändert.`);
    }
    // Die Fahrt, die „Schleife beenden“ zurückholt, muss danach ebenso weit reichen.
    const davor = projekt.extensions?.fahrtVorher?.[bahn.id], doppelt = davor && {...davor,points:punkteVerdoppeln(davor,laenge,neueId)};
    if (!geteilt.has(bahn.id)) { ersatz.set(bahn.id,{...bahn,points}); if (davor) vorher[bahn.id] = doppelt; continue; }
    const neu = {...kopie(bahn),id:neueId('bahn'),points:points.map(q=>({...q,id:neueId('punkt')}))};
    dazu.push([bahn.id,neu]);
    if (projekt.extensions?.fahrtschleifen?.[bahn.id]) schleifen[neu.id] = projekt.extensions.fahrtschleifen[bahn.id];
    if (davor) vorher[neu.id] = doppelt;
  }
  muster.notes = [...muster.notes, ...wiederholung];
  muster.length = neueLaenge;
  if (ersatz.size || dazu.length) projekt.automation = [...projekt.automation.map(b=>ersatz.get(b.id)??b),...dazu.map(([,neu])=>neu)];
  if (dazu.length) {
    const neuFuer = new Map(dazu.map(([alt,neu])=>[alt,neu.id]));
    muster.automationIds = muster.automationIds.map(id=>neuFuer.get(id)??id);
  }
  if (dazu.length || Object.keys(vorher).length) seqSchleifenNachziehen(projekt,schleifen,vorher);
  return projekt;
}

/** Was nur dieses Stück beschreibt: Schutz und Bewertung, seine Verwandtschaft, gehörte Fassungen und die Vermerke an
 * seinen Fahrten. */
const NUR_DIESES_STUECK = ['favoriteProtection','variantRatings','variantFamily','variantOf','objektUrsprung','seqVersion',
  'reviewRounds','fahrtschleifen','fahrtVorher','stueckBau','startprojekt'];

/** Eine eingefrorene Spur klingt aus einer Datei; ihr Instrument und ihre Noten liegen nur im Vermerk des Einfrierens. */
export function seqEingefroren(projekt) {
  return !!projekt.sources?.some(q=>q.origin?.operation==='seqFreeze');
}

/**
 * Das nächste Stück mit dem Klang dieses Stücks. Geräte, Klänge, Klang je Muster, Mischung, Effekte, Tempo, Schwung
 * und Musterlängen bleiben; Noten, Fahrten, Kette und Schnitt sind leer.
 */
export function seqStueckOhneNoten(projekt) {
  if (seqEingefroren(projekt)) throw Error('Dieses Stück hat eingefrorene Spuren: zuerst auftauen.');
  const p = kopie({...projekt, automation:[], clips:[], legacy:[],
    patterns:projekt.patterns.map(m=>({...m,notes:[],automationIds:[]})),
    arrangements:(projekt.arrangements??[]).filter(a=>a.id===projekt.rootArrangementId).map(a=>({...a,markers:[],regions:[]}))});
  for (const name of NUR_DIESES_STUECK) delete p.extensions?.[name];
  const neueId = neueIds(p), muster = new Map(p.patterns.map(m=>[m.id,m]));
  for (const z of [p.globalSequencer?.state,...(p.decks??[]).map(d=>d.sequencer)].filter(Boolean)) {
    const vorbild = muster.get(z.patternIds.at(-1));
    while (vorbild && z.patternIds.length<8) {
      const m = {...kopie(vorbild),id:neueId('muster')};
      p.patterns.push(m); muster.set(m.id,m); z.patternIds.push(m.id);
    }
    z.patternIds.forEach((id,i)=>{ if (muster.has(id)) muster.get(id).name = `Muster ${i+1}`; });
    Object.assign(z,{chain:[],chainEnabled:false,playing:false,selectedPatternId:z.patternIds[0],playingPatternId:z.patternIds[0]});
  }
  return p;
}

/**
 * Ein leeres Muster auf einem Platz, den es noch nicht gibt: so lang wie das Muster auf `wie`, im gleichen Schwung und
 * Tempo, ohne Noten und Fahrten. Wer neben einem Muster mit eigenem Tempo weiterbaut, bleibt in dem, was er hört. Fehlen
 * Plätze davor, entstehen sie mit, sonst rückte es nach vorn.
 */
export function seqMusterAnlegen(projekt, adresse, nr, wie = 0) {
  if (!Number.isInteger(nr) || nr<0 || nr>=8) throw Error('Einen Musterplatz von 1 bis 8 wählen.');
  if (projekt.extensions?.favoriteProtection?.project) throw Error('Dieses Stück ist geschützt.');
  const p = {...projekt, patterns:[...projekt.patterns]}, neueId = neueIds(projekt);
  const {muster} = seqBesitzer(projekt,adresse), vorbild = muster[wie] ?? muster.at(-1);
  if (!vorbild || muster[nr]) return projekt;
  const neue = [];
  for (let i=muster.length; i<=nr; i++) neue.push({...kopie(vorbild), id:neueId('muster'), name:`Muster ${i+1}`, notes:[], automationIds:[]});
  p.patterns.push(...neue);
  const mitPlaetzen = z => ({...z, patternIds:[...z.patternIds, ...neue.map(m=>m.id)]});
  if (adresse==='global') p.globalSequencer = {...p.globalSequencer, state:mitPlaetzen(p.globalSequencer.state)};
  else p.decks = p.decks.map(d=>d.address===adresse.charCodeAt(0)-97 ? {...d,sequencer:mitPlaetzen(d.sequencer)} : d);
  return p;
}

/**
 * Der Name des nächsten Stücks. Groß und klein zählt nicht, der Name ist auch ein Dateiname; die Engine nimmt
 * höchstens 64 Bytes.
 */
export function seqNeuerName(name, belegt = []) {
  const da = new Set([...belegt].map(n=>n.toLowerCase())), bytes = t => new TextEncoder().encode(t).length;
  let stamm = name.replace(/ neu( \d+)?$/,'');
  while (bytes(stamm)>56) stamm = [...stamm].slice(0,-1).join('');
  stamm = stamm.trimEnd();
  for (let nr=1; ; nr++) {
    const voll = `${stamm} neu${nr>1?` ${nr}`:''}`;
    if (!da.has(voll.toLowerCase())) return voll;
  }
}
