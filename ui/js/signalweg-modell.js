import {Befehl, DECK_KUERZEL, EqBand} from './protocol.js';
import {reglerBelegeNeu} from './regler-beleg-adapter.js';

const bandIndex = (band) => [EqBand.LOW, EqBand.MID, EqBand.HIGH].indexOf(band);
// Ein Zahlenformat je Stellenzahl, einmal gebaut: `toLocaleString` mit Optionen baut bei jedem Aufruf ein neues
// Intl.NumberFormat, und der Signalweg rechnet bei jedem Ereignis, auch zugeklappt. `format` gibt dieselbe Zeichenkette wie
// `toLocaleString` mit denselben Argumenten.
const zahlFormate = new Map();
const zahl = (x, stellen = 1) => {
  if (!Number.isFinite(x)) return '—';
  let f = zahlFormate.get(stellen);
  if (!f) { f = new Intl.NumberFormat('de-DE', {maximumFractionDigits: stellen, minimumFractionDigits: stellen}); zahlFormate.set(stellen, f); }
  return f.format(x);
};
const db = (x) => Number.isFinite(x) ? (x > 0 ? '+' : '') + zahl(x) + ' dB' : '—';
const prozent = (x) => Number.isFinite(x) ? zahl(x * 100, 0) + ' %' : '—';
export function signalPeak(x) { return Number.isFinite(x) && x >= 0 ? (x === 0 ? '−∞ dBFS' : zahl(20 * Math.log10(x)) + ' dBFS') : '—'; }
const gleich = (a, b) => typeof a === 'number' && typeof b === 'number'
  ? Number.isFinite(a) && Number.isFinite(b) && Math.abs(a-b) <= 0.0001 : a === b;

// Die Stille-Grenze der Engine (`dsp/gain.rs`, STILLE_DB): darunter ist ein Faktor exakt 0. Beide Seiten eines
// Vergleichs werden dort abgeschnitten, sonst wäre „Regler ganz unten“ gegen „Faktor 0“ eine erfundene Abweichung.
const STILLE_DB = -120;
const faktorDb = (x) => Number.isFinite(x) && x >= 0 ? (x === 0 ? STILLE_DB : Math.max(STILLE_DB, 20 * Math.log10(x))) : NaN;
const bodenDb = (x) => Number.isFinite(x) ? Math.max(STILLE_DB, x) : NaN;
const pegelText = (x) => !Number.isFinite(x) ? '—' : x <= STILLE_DB ? '−∞ dB' : db(x);
export function kanalWirksamBild(m, d, fx) {
  const i = DECK_KUERZEL.indexOf(d?.deck), w = d?.kanalWirksam;
  const gemessen = !!w && Number.isFinite(w.fader) && Number.isFinite(w.crossfader) && Number.isFinite(w.send);
  const handDb = bodenDb(m?.deckGainDb?.[i]), handSend = m?.deckSend?.[i];
  const faderDb = gemessen ? faktorDb(w.fader) : NaN, xfadeDb = gemessen ? faktorDb(w.crossfader) : NaN;
  // Eine Rampe dauert Millisekunden, eine Zeitlinie hält: 0,1 dB und 0,5 Prozentpunkte sind die Grenze des Wortes „weicht ab“.
  const faderWeicht = gemessen && Number.isFinite(handDb) && Math.abs(faderDb - handDb) > 0.1;
  const sendWeicht = gemessen && Number.isFinite(handSend) && Math.abs(w.send - handSend) > 0.005;
  const fxZu = Number.isFinite(fx?.send) && fx.send <= 0;
  return {
    gemessen, faderWeicht, sendWeicht, fxZu,
    faderStumm: gemessen && w.fader === 0, xfadeStumm: gemessen && w.crossfader === 0,
    // Die erste Zeile ist immer der angelegte Wert; nur wo der Regler abweicht, steht er als zweite Zeile darunter
    // (`.signalweg-wert` bricht an \n).
    fader: !gemessen ? db(m?.deckGainDb?.[i]) : faderWeicht ? pegelText(faderDb) + '\nRegler ' + pegelText(handDb) : pegelText(faderDb),
    xfade: !gemessen ? '' : w.crossfader === 0 ? 'Kanal stumm' : 'Kanal ' + pegelText(xfadeDb),
    send: (!gemessen ? prozent(handSend) : sendWeicht ? prozent(w.send) + '\nRegler ' + prozent(handSend) : prozent(w.send)) + (fxZu ? ' · Master-FX zu' : ''),
    grund: faderWeicht || sendWeicht
      ? 'Der Kanal legt ' + (faderWeicht ? 'am Fader ' + pegelText(faderDb) : '') + (faderWeicht && sendWeicht ? ' und ' : '')
        + (sendWeicht ? 'am Send ' + prozent(w.send) : '') + ' an, nicht den Reglerwert: Eine Zeitlinie (Schnitt-Automation) oder eine laufende Rampe stellt ihn.'
      : '',
  };
}

/** Was an den Kanälen vorbei direkt in die Summe geht (Mischschleife `audio/engine.rs`): Schnittfläche, Sequenzer auf der
 * Summe, Mikrofon-Mithören, Testton. Sie haben keinen Send und gehen ganz in den Master-FX. Nur aus dem gemeldeten Stand;
 * fehlt ein Feld, steht dort nichts statt einer erfundenen Ruhe. */
export function direktBild({mischung: m, audio: a, sequenzer: seq, schnitt: s, mic, effekt: fx} = {}) {
  const teile = [];
  if (s?.laeuft === true) teile.push('Schnittfläche spielt');
  // `seqZiel` null heißt Summe; ein Ziel jenseits der aktiven Kanäle fällt in der Engine ebenfalls auf die Summe zurück.
  if (seq?.laeuft === true && m && 'seqZiel' in m && (m.seqZiel === null
    || (Number.isSafeInteger(m.seqZiel) && Number.isSafeInteger(m.aktiveKanaele) && m.seqZiel >= m.aktiveKanaele))) teile.push('Sequenzer auf der Summe');
  if (mic?.aktiv === true && mic.mithoerenAnlage === true && !mic.mithoerenFehler) teile.push('Mikrofon hörbar ' + db(mic.mithoerenDb));
  if (a?.tonAn === true) teile.push('Testton an');
  // `status.schnitt` fehlt, solange keine Fläche geladen ist (dann spielt sie nicht); bekannt ist der Stand mit dem Audiostatus.
  const bekannt = !!a;
  const fxOffen = Number.isFinite(fx?.send) && fx.send > 0;
  return {
    aktiv: teile.length > 0,
    text: teile.length ? teile.join(' · ') + (fxOffen ? ' · geht ohne Send ganz in den Master-FX' : '') : bekannt ? 'Nichts' : '—',
    vorschau: a?.dateivorschau?.ausgabeAktiv === true,
  };
}

/** Darstellung des gemeldeten Stands. Fehlende Telemetrie ist keine gemessene Null. */
export function signalwegBild({mischung: m, deck: d, audio: a, effekt: fx, sequenzer: globalSeq, schnitt: s, mic} = {}) {
  const i = DECK_KUERZEL.indexOf(d?.deck);
  const eq = m?.eq?.[i], f = m?.filter?.[i], kfx = d?.kanalEffekt;
  const seite = m?.xfadeSeite?.[i];
  const route = {a:'A-Seite', b:'B-Seite', durch:'Direkt'}[seite] ?? '—';
  const k = kanalWirksamBild(m, d, fx), direkt = direktBild({mischung: m, audio: a, sequenzer: globalSeq, schnitt: s, mic, effekt: fx});
  const pitch = d?.pitchGrenze?.begrenzt === true ? d.pitchGrenze.maxProzent : d?.pitchProzent;
  const tempo = Number.isFinite(d?.effektiveBpm) ? zahl(d.effektiveBpm) + ' BPM' : 'Tempo unbekannt';
  const eqGeaendert = Array.isArray(eq) && eq.some(x=>!gleich(x,0.5));
  const filterGeaendert = Number.isFinite(f) && Math.abs(f) > 0;
  const masterEq = Array.isArray(m?.masterEq) && m.masterEq.some(x=>!gleich(x,0.5));
  const transportWartet = Number.isSafeInteger(d?.transportAngefordert) && d.transportAngefordert > 0
    && (!Number.isSafeInteger(d?.transportAngewendet) || d.transportAngefordert > d.transportAngewendet);
  const seq = d?.sequenzer;
  let sequenzer = '';
  if (seq || d?.inhalt === 'sequenzer') {
    const gueltig = Number.isSafeInteger(a?.streamGeneration) && a.streamGeneration > 0
      && Number.isSafeInteger(a?.herzschlag) && a.herzschlag > 0
      && typeof seq?.laeuft === 'boolean' && Number.isSafeInteger(seq?.platz) && seq.platz >= 0 && seq.platz < 8
      && Number.isSafeInteger(seq?.klingt) && seq.klingt >= 0 && seq.klingt < 8;
    // Callback-Momentaufnahme, keine Einzelquittung eines Musterwechsels.
    sequenzer = transportWartet ? 'Sequenzerlauf ausstehend' : !gueltig ? 'Sequenzerstatus unbekannt'
      : 'Gemeldet: ' + (seq.laeuft ? 'Muster ' + (seq.klingt + 1) + ' läuft' : 'Sequenzer angehalten')
        + ' · Bearbeitet ' + (seq.platz + 1);
  }
  return {
    sequenzer,
    quelle: transportWartet ? 'Transport wird vorbereitet' : d ? (d.laeuft ? 'Spielt' : (d.hatTrack || d.inhalt === 'sequenzer') ? 'Bereit' : 'Leer') : 'Kein Status',
    tempo: tempo + ' · ' + db(pitch).replace(' dB',' %') + (d?.keylock === true ? ' · Tonhöhe gehalten' : d?.keylock === false ? ' · Tonhöhe folgt Tempo' : ''),
    trim: db(m?.deckTrimDb?.[i]),
    eq: eq ? (eqGeaendert || filterGeaendert ? 'EQ / Filter aktiv' : 'Neutral') : '—',
    eqAktiv: eqGeaendert || filterGeaendert,
    insert: kfx ? (kfx.umgangen ? 'Umgangen' : (kfx.typ === 'hall' ? 'Hall' : 'Echo') + ' · ' + prozent(kfx.anteil)) : '—',
    insertAktiv: kfx?.umgangen === false,
    vor: signalPeak(d?.pegel?.vorFader?.spitze),
    // Kanalfader, Crossfader und Send: der angelegte Faktor aus dem Callback, der Regler nur, wo er abweicht.
    fader: k.fader,
    faderWeicht: k.faderWeicht, faderStumm: k.faderStumm,
    nach: signalPeak(d?.pegel?.spitze),
    route,
    crossfader: (Number.isFinite(m?.crossfader) ? route + ' · ' + zahl(m.crossfader,2) : route) + (k.xfade ? ' · ' + k.xfade : ''),
    xfadeStumm: k.xfadeStumm,
    send: k.send,
    sendWeicht: k.sendWeicht,
    wirksamGrund: k.grund,
    kanalGemessen: k.gemessen,
    direkt: direkt.text, direktAktiv: direkt.aktiv, vorschau: direkt.vorschau,
    fx: fx ? (fx.typ === 'hall' ? 'Hall' : 'Echo') + ' · Send ' + prozent(fx.send) : '—',
    fxAktiv: Number.isFinite(fx?.send) && fx.send > 0,
    masterEq: m ? (masterEq || Math.abs(m.masterFilter ?? 0) > 0 ? 'EQ / Filter aktiv' : 'Neutral') : '—',
    masterEqAktiv: masterEq || Math.abs(m?.masterFilter ?? 0) > 0,
    summe: db(m?.masterGainDb),
    ausgang: (a?.masterModus ? ({transparent:'Transparent',saturator:'Saturator',clipper:'Clipper',legacy:'Legacy'}[a.masterModus] ?? a.masterModus) : '—')
      + (direkt.vorschau ? ' · Dateivorschau ersetzt den Ausgang' : ''),
    masterVor: signalPeak(a?.masterVorPeak), masterNach: signalPeak(a?.masterNachPeak),
    reduktion: Number.isFinite(a?.limiterReduktionDb) ? zahl(a.limiterReduktionDb) + ' dB' : '—',
    reduziert: Number.isFinite(a?.limiterReduktionDb) && a.limiterReduktionDb > .1,
    pfl: typeof m?.pfl?.[i] === 'boolean' ? (m.pfl[i] ? 'PFL → Kopfhörer, vor dem Fader' : 'PFL nicht gewählt') : 'PFL-Zustand unbekannt',
  };
}

/** Der eine erwartete Wert je Bedienziel. Nur Engine-Echo/Status + passende Quittung schließen ihn ab. */
function zielFuer(b) {
  if (typeof b?.type !== 'string') return null;
  const i = DECK_KUERZEL.indexOf(b?.deck), band = bandIndex(b?.band);
  const deck = b?.deck ?? null;
  const z = (stufe, wert, lesen, extra='') => ({key:[deck ?? 'master',b.type,extra].join(':'),deck,stufe,wert,lesen,befehl:b.type});
  switch(b?.type) {
    case Befehl.SET_DECK_GAIN: return z('fader',b.gainDb,s=>s.mischung?.deckGainDb?.[i]);
    case Befehl.SET_DECK_TRIM: return z('eq',b.gainDb,s=>s.mischung?.deckTrimDb?.[i]);
    case Befehl.SET_DECK_SEND: return z('send',b.wert,s=>s.mischung?.deckSend?.[i]);
    case Befehl.SET_EQ: return z('eq',[b.wert,b.isolator],s=>[s.mischung?.eq?.[i]?.[band],s.mischung?.isolator?.[i]],b.band);
    case Befehl.SET_FILTER: return z('eq',[b.stellung,b.guete],s=>[s.mischung?.filter?.[i],s.mischung?.guete?.[i]]);
    case Befehl.SET_FILTER_TYP: return z('eq',b.typ,s=>s.mischung?.filterTyp?.[i]);
    case Befehl.SET_EQ_KENNLINIE: return z('eq',[b.boostDb,b.cutDb],s=>[s.mischung?.boostDb?.[i],s.mischung?.cutDb?.[i]]);
    case Befehl.SET_EQ_TRENNUNG: return z('eq',[b.tiefHz,b.hochHz],s=>s.mischung?.eqTrennung?.[i]);
    case Befehl.SET_PITCH: return z('quelle',b.prozent,s=>s.decks?.find(x=>x.deck===deck)?.pitchProzent);
    case Befehl.SET_KEYLOCK: return z('quelle',b.an,s=>s.decks?.find(x=>x.deck===deck)?.keylock);
    case Befehl.SET_DECK_FOLGT_TEMPO: return z('quelle',b.an,s=>s.decks?.find(x=>x.deck===deck)?.folgtTempo);
    case Befehl.SET_XFADE_SEITE: return z('crossfader',b.seite,s=>s.mischung?.xfadeSeite?.[i]);
    case Befehl.SET_CROSSFADER: return z('crossfader',b.position,s=>s.mischung?.crossfader);
    case Befehl.SET_MASTER_GAIN: return z('summe',b.gainDb,s=>s.mischung?.masterGainDb);
    case Befehl.SET_MASTER_EQ: return z('masterEq',[b.wert,b.isolator],s=>[s.mischung?.masterEq?.[band],s.mischung?.masterIsolator],b.band);
    case Befehl.SET_MASTER_FILTER: return z('masterEq',[b.stellung,b.guete,b.typ],s=>[s.mischung?.masterFilter,s.mischung?.masterGuete,s.mischung?.masterFilterTyp]);
    case Befehl.SET_LIMITER: return z('ausgang',b.stufe,s=>s.mischung?.limiter);
    case Befehl.SET_MASTER_AUSGANG: return z('ausgang',[b.modus,b.driveDb,b.qualitaet],s=>[s.audio?.masterModus,s.mischung?.masterDriveDb,s.audio?.masterQualitaet]);
    case Befehl.SET_KANAL_EFFEKT: return z('insert',[b.typ,b.umgangen,b.anteil,b.beats,b.laenge,b.daempfung],s=>{const f=s.decks?.find(x=>x.deck===deck)?.kanalEffekt;return f?[f.typ,f.umgangen,f.anteil,f.beats,f.laenge,f.daempfung]:undefined;});
    case Befehl.SET_EFFEKT: return z('fx',[b.typ,b.send,b.beats,b.laenge,b.daempfung],s=>{const f=s.effekt;return f?[f.typ,f.send,f.beats,f.laenge,f.daempfung]:undefined;});
    case Befehl.SET_CUE_MIX: return {...z('ausgang',b.wert,s=>s.mischung?.cueMix),titel:'Kopfhörer-Mix'};
    case Befehl.SET_CUE_PEGEL: return {...z('ausgang',b.gainDb,s=>s.mischung?.cuePegelDb),titel:'Kopfhörerpegel'};
    case Befehl.SET_BOOTH_PEGEL: return {...z('ausgang',b.gainDb,s=>s.mischung?.boothPegelDb),titel:'Booth-Pegel'};
    case 'setMicGain': return {...z('quelle',b.gainDb,s=>s.mischung?.micGainDb),titel:'Mikrofon-Mithörpegel'};
    case Befehl.SEQ_AUTOMATION: return {...z('quelle',[b.an,b.ziel,b.von,b.bis,b.start,b.laenge],()=>undefined,b.seqDeck??'global'),deck:b.seqDeck??null,titel:'Sequenzer-Automation'};
    default:return null;
  }
}
const werteGleich=(a,b)=>Array.isArray(a)?Array.isArray(b)&&a.length===b.length&&a.every((v,i)=>gleich(v,b[i])):gleich(a,b);
// Exakt die 19 Einzelbefehle der Backendhülle; Mehrfachpfade wie Tempo bleiben getrennt.
export const VERFOLGBARE_REGLER = new Set([
  Befehl.SET_DECK_GAIN,Befehl.SET_DECK_TRIM,Befehl.SET_DECK_SEND,Befehl.SET_EQ,Befehl.SET_FILTER,
  Befehl.SET_MASTER_FILTER,Befehl.SET_CROSSFADER,Befehl.SET_MASTER_GAIN,Befehl.SET_MASTER_EQ,
  Befehl.SET_CUE_MIX,Befehl.SET_CUE_PEGEL,Befehl.SET_BOOTH_PEGEL,'setMicGain',
  Befehl.SET_PITCH,Befehl.SET_KEYLOCK,Befehl.SET_XFADE_SEITE,Befehl.SET_EFFEKT,Befehl.SET_KANAL_EFFEKT,Befehl.SEQ_AUTOMATION,
]);
export function signalAuftraege({beiStand=()=>{},warte=setTimeout,loesche=clearTimeout,timeoutMs=10000,jetzt=Date.now}={}) {
  const auftraege=new Map(),fehler=new Map(),abgeglichen=new Map(),angewendet=new Map();
  const belege=reglerBelegeNeu(),belegteAuftraege=new Map(),letzteZiele=new Map();
  let stand={},generation=0,herzschlag=0,mischungsStand=0,statusGueltig=false,epoche=0,ownSitzung=0,letzteAntwort=null;
  const fertig=(key)=>{const p=auftraege.get(key);if(p&&!p.verfolgt)loesche(p.timer);auftraege.delete(key);};
  const beende=(r)=>{
    const p=belegteAuftraege.get(r.id);if(!p)return;
    loesche(p.timer);belegteAuftraege.delete(r.id);
    // Ein Ende des alten Auftrags besitzt keinen späteren Reglerwunsch.
    if(!r.aktuell||auftraege.get(p.z.key)!==p)return;
    auftraege.delete(p.z.key);
    if(r.art==='angewendet')angewendet.set(p.z.key,{...p.z,text:r.grund});
    else fehler.set(p.z.key,{...p.z,text:r.grund});
  };
  const ungewiss=(text)=>{for(const [key,p] of auftraege){loesche(p.timer);auftraege.delete(key);fehler.set(key,{...p.z,text});}abgeglichen.clear();angewendet.clear();};
  const ablauf=()=>{for(const r of belege.ablaufen(jetzt(),timeoutMs))beende(r);};
  const pruefe=()=>{
    ablauf();
    for(const [key,p] of auftraege){
      // Verfolgte Regler schließen ausschließlich durch ihren eigenen Callbackbeleg.
      // Normal-OK und Mischungsecho bleiben beim getrennten Steuerwerteabgleich.
      if(p.verfolgt||!p.ok||!statusGueltig||p.generation===0||generation!==p.generation||herzschlag<=p.okHerzschlag
        ||(p.mischung&&mischungsStand<=p.mischungsStand)||!werteGleich(p.z.wert,p.z.lesen(stand)))continue;
      abgeglichen.set(key,{...p.z,text:'Reglerwert abgeglichen · Audioanwendung nicht einzeln bestätigt'});fertig(key);
    }
    beiStand();
  };
  function merke(b,z,verfolgt){
    fertig(z.key);fehler.delete(z.key);abgeglichen.delete(z.key);angewendet.delete(z.key);letzteZiele.set(z.key,b.id);
    const ausStatus=[Befehl.SET_PITCH,Befehl.SET_KEYLOCK,Befehl.SET_DECK_FOLGT_TEMPO,Befehl.SET_KANAL_EFFEKT,Befehl.SET_EFFEKT].includes(b.type);
    const p={id:b.id,b:{...b},z,ok:false,verfolgt,generation:statusGueltig?generation:0,okHerzschlag:herzschlag,
      mischung:!ausStatus,mischungsStand,timer:null};
    p.timer=warte(()=>{ablauf();if(auftraege.get(z.key)!==p){beiStand();return;}fertig(z.key);fehler.set(z.key,{...z,text:'Keine Bestätigung · Ergebnis unbekannt'});beiStand();},timeoutMs);
    auftraege.set(z.key,p);if(verfolgt)belegteAuftraege.set(b.id,p);beiStand();return p;
  }
  return {
    verbindung(neueEpoche){
      if(!Number.isSafeInteger(neueEpoche)||neueEpoche<=epoche)return;
      for(const r of belege.verbindung(neueEpoche,0))beende(r);
      ungewiss('Verbindung gewechselt · Ergebnis unbekannt');stand={};generation=0;herzschlag=0;mischungsStand=0;statusGueltig=false;epoche=neueEpoche;ownSitzung=0;letzteAntwort=null;beiStand();
    },
    vorbereiten(b){
      const z=zielFuer(b);
      if(!z||!VERFOLGBARE_REGLER.has(b.type)||!statusGueltig||epoche===0||generation===0||ownSitzung===0)return b;
      if(!belege.vormerken({id:b.id,schluessel:z.key,wert:z.wert,herzschlag,jetzt:jetzt()}))return b;
      merke(b,z,true);
      return {type:Befehl.REGLER_VERFOLGT,id:b.id,streamGeneration:generation,regler:b};
    },
    sende(b,gesendet=true){
      const z=zielFuer(b);if(!z||!Number.isSafeInteger(b.id))return;
      const p=auftraege.get(z.key);
      if(p?.verfolgt&&p.id===b.id){
        if(!gesendet){auftraege.delete(z.key);fehler.set(z.key,{...z,text:'Nicht gesendet · Verbindung fehlt'});beiStand();}
        return;
      }
      fertig(z.key);fehler.delete(z.key);abgeglichen.delete(z.key);angewendet.delete(z.key);letzteZiele.set(z.key,b.id);
      if(!gesendet){fehler.set(z.key,{...z,text:'Nicht gesendet · Verbindung fehlt'});beiStand();return;}
      merke(b,z,false);
    },
    letztesZiel(b){const z=zielFuer(b);return !z||letzteZiele.get(z.key)===b.id;},
    steuerAntwort(e){return letzteAntwort?.ereignis===e?letzteAntwort:null;},
    empfange(e,vonEpoche=epoche){
      const abgelehnt=[];letzteAntwort=null;
      if(vonEpoche!==epoche)return abgelehnt;
      if(e?.type==='hello'){
        // sessionId stammt aus dem Dispatcher-Hello dieses tatsächlichen Sockets.
        // Keine negative Reglerantwort darf eine eigene Sitzung erfinden.
        if(epoche>0&&ownSitzung===0&&Number.isSafeInteger(e.sessionId)&&e.sessionId>0)ownSitzung=e.sessionId;
      }else if(e?.type==='reglerAntwort'){
        if(ownSitzung===0||e.sitzung!==ownSitzung){pruefe();return abgelehnt;}
        const p=belegteAuftraege.get(e.id),r=belege.annahme(e,vonEpoche);
        if(r?.art==='angenommen'){
          if(p)p.ok=true;letzteAntwort={ereignis:e,angenommen:true,aktuell:r.aktuell};
        }else if(r){
          if(r.art==='abgewiesen'){
            letzteAntwort={ereignis:e,angenommen:false,aktuell:r.aktuell};
            if(r.aktuell&&p&&auftraege.get(p.z.key)===p&&e.code!=='ueberlastet')abgelehnt.push(p.b);
          }
          beende(r);
        }
      }else if(e?.type==='reglerAbschluesse'){
        for(const r of belege.abschluesse(e,vonEpoche))beende(r);
      }else if(e?.type==='mischungGeaendert'||(e?.type==='einstellungen'&&e.mischung)){
        stand={...stand,mischung:e.mischung};mischungsStand++;
      }else if(e?.type==='status'){
        const g=e.audio?.streamGeneration,h=e.audio?.herzschlag;
        if(!Number.isSafeInteger(g)||g<=0||!Number.isSafeInteger(h)||h<=0){
          statusGueltig=false;stand={...stand,audio:undefined,decks:undefined,effekt:undefined,sequenzer:undefined,schnitt:undefined,mic:undefined};
        }else if(g>generation||(g===generation&&h>herzschlag)){
          // Der Wächter bleibt vor der Adapterbindung: alte Generation derselben Epoche verwirft nichts.
          if(generation!==0&&g!==generation){ungewiss('Audioausgabe gewechselt · Ergebnis unbekannt');stand={};mischungsStand=0;}
          if(g!==generation&&epoche>0)for(const r of belege.verbindung(epoche,g))beende(r);
          // Sequenzer und Schnittfläche gehören demselben gültigen Bericht: Die Regelquelle liest sie, nie mehr. Das
          // Mikrofon gehört dazu: Sein Mithören geht direkt in die Summe.
          generation=g;herzschlag=h;statusGueltig=true;stand={...stand,audio:e.audio,decks:e.decks,effekt:e.effekt,sequenzer:e.sequenzer,schnitt:e.schnitt,mic:e.mic};
        }
      }else if((e?.type==='ok'||e?.type==='error')&&Number.isSafeInteger(e.id)){
        for(const [key,p] of auftraege)if(p.id===e.id){
          if(p.verfolgt){
            // Eine normale Absage kann z.B. den unbekannten Umschlag betreffen; sie ist kein Callbackbeleg.
            if(e.type==='error'&&e.code!=='ueberlastet'){abgelehnt.push(p.b);auftraege.delete(key);fehler.set(key,{...p.z,text:e.message||'Von Engine abgelehnt'});}
          }else if(e.type==='ok'){if(!p.ok)p.okHerzschlag=herzschlag;p.ok=true;}
          else if(e.code!=='ueberlastet'){abgelehnt.push(p.b);fertig(key);fehler.set(key,{...p.z,text:e.message||'Von Engine abgelehnt'});}
        }
      }
      pruefe();return abgelehnt;
    },
    mischung(m){if(m){stand={...stand,mischung:m};mischungsStand++;pruefe();}},
    getrennt(vonEpoche=epoche){
      if(vonEpoche!==epoche)return;
      for(const r of belege.abriss(vonEpoche))beende(r);
      ungewiss('Verbindung weg · Ergebnis unbekannt');stand={};generation=0;herzschlag=0;mischungsStand=0;statusGueltig=false;ownSitzung=0;letzteAntwort=null;beiStand();
    },
    bild(deck){const fuer=z=>z.deck===null||z.deck===deck;return {stand,
      offen:[...auftraege.values()].filter(p=>fuer(p.z)).map(p=>({stufe:p.z.stufe,titel:p.z.titel,wert:p.z.wert,befehl:p.z.befehl,angenommen:p.ok})),
      fehler:[...fehler.values()].filter(fuer),abgeglichen:[...abgeglichen.values()].filter(fuer),angewendet:[...angewendet.values()].filter(fuer)};},
  };
}

/** Nur die abgelehnten Felder zurückstellen; neuere Wünsche anderer Regler bleiben stehen. */
export function signalRuecknahme(b,m) {
  if(!m)return null;const i=DECK_KUERZEL.indexOf(b?.deck),patch={};
  const kanal=(...namen)=>{for(const n of namen)if(m[n]?.[i]!==undefined){patch[n]=[];patch[n][i]=m[n][i];}};
  const master=(...namen)=>{for(const n of namen)if(m[n]!==undefined)patch[n]=m[n];};
  switch(b?.type){
    case Befehl.SET_DECK_GAIN:kanal('deckGainDb');break;
    case Befehl.SET_DECK_TRIM:kanal('deckTrimDb');break;
    case Befehl.SET_DECK_SEND:kanal('deckSend');break;
    case Befehl.SET_EQ:{const band=bandIndex(b.band);if(m.eq?.[i]?.[band]!==undefined){patch.eq=[];patch.eq[i]=[];patch.eq[i][band]=m.eq[i][band];}kanal('isolator');break;}
    case Befehl.SET_FILTER:kanal('filter','guete');break;
    case Befehl.SET_FILTER_TYP:kanal('filterTyp');break;
    case Befehl.SET_EQ_KENNLINIE:kanal('boostDb','cutDb');break;
    case Befehl.SET_EQ_TRENNUNG:kanal('eqTrennung');break;
    case Befehl.SET_XFADE_SEITE:kanal('xfadeSeite');break;
    case Befehl.SET_CROSSFADER:master('crossfader','kurve','kurveWert','cutIn','hamster');break;
    case Befehl.SET_MASTER_GAIN:master('masterGainDb');break;
    case Befehl.SET_MASTER_EQ:{const band=bandIndex(b.band);if(m.masterEq?.[band]!==undefined){patch.masterEq=[];patch.masterEq[band]=m.masterEq[band];}master('masterIsolator');break;}
    case Befehl.SET_MASTER_FILTER:master('masterFilter','masterGuete','masterFilterTyp');break;
    case Befehl.SET_MASTER_AUSGANG:master('masterModus','masterDriveDb','masterQualitaet');break;
    case Befehl.SET_LIMITER:master('limiter');break;
    default:return null;
  }
  return patch;
}

/** Lesbare Zielwerte statt Drahtfeldlisten. */
export function signalZielText(p) {
  const v=p.wert;
  switch(p.befehl){
    case Befehl.SET_DECK_GAIN:case Befehl.SET_DECK_TRIM:case Befehl.SET_MASTER_GAIN:return db(v);
    case Befehl.SET_DECK_SEND:case Befehl.SET_CUE_MIX:return prozent(v);
    case Befehl.SET_CUE_PEGEL:case Befehl.SET_BOOTH_PEGEL:case 'setMicGain':return db(v);
    case Befehl.SEQ_AUTOMATION:return (v[0]?'An':'Aus')+' · '+(v[1]==='lautstaerke'?'Lautstärke':'Bassfilter')+' · '+prozent(v[2])+' → '+prozent(v[3]);
    case Befehl.SET_EQ:case Befehl.SET_MASTER_EQ:return prozent(v[0])+' · '+(v[1]?'Isolator':'EQ');
    case Befehl.SET_FILTER:case Befehl.SET_MASTER_FILTER:return zahl(v[0],2)+' · Güte '+zahl(v[1],2);
    case Befehl.SET_MASTER_AUSGANG:return v[0]+' · Drive '+db(v[1])+' · '+(v[2]==='oversampled4x'?'4×':'1×');
    case Befehl.SET_KANAL_EFFEKT:return (v[0]==='hall'?'Hall':'Echo')+' · '+(v[1]?'umgangen':prozent(v[2]));
    case Befehl.SET_EFFEKT:return (v[0]==='hall'?'Hall':'Echo')+' · Send '+prozent(v[1]);
    case Befehl.SET_XFADE_SEITE:return {a:'A-Seite',b:'B-Seite',durch:'Direkt'}[v]??'—';
    case Befehl.SET_KEYLOCK:return v?'Tonhöhe halten':'Tonhöhe folgt Tempo';
    case Befehl.SET_DECK_FOLGT_TEMPO:return v?'Gesamttempo folgen':'Eigenes Tempo';
    case Befehl.SET_PITCH:return zahl(v)+' %';
    case Befehl.SET_LIMITER:return 'Schutzstufe '+v;
    default:return Array.isArray(v)?v.map(x=>typeof x==='number'?zahl(x):String(x)).join(' · '):typeof v==='number'?zahl(v,2):String(v);
  }
}
