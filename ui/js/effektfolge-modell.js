/** Gemeinsame, zielgebundene Effektabsichten; niemals Sekunden als Rückkopplung kopieren. */
import { effektParameter, effektParameterVollstaendig } from './schnitt-fx-modell.js';
import { SPUREFFEKTE, spureffekt, spurVorgaben, spurWerte } from './spureffekte.js';
import { TOR_VORGABE } from './takttor-modell.js';

export function neuerEffekt(art, id = `fx:${crypto.randomUUID()}`) {
  if (!effektParameter(art)) throw Error('Unbekannte Effektart.');
  const parameters = spureffekt(art) ? spurVorgaben(art) : {
    filter: { mode:'lowpass', cutoffHz:1000, resonanceQ:Math.SQRT1_2 },
    // Fassung 2: Der Pegel bleibt beim Aufdrehen, und hohe Töne kratzen nicht. Alte Effekte ohne sie klingen wie bisher.
    saturation: { driveDb:0, fassung:2 },
    compressor: { thresholdDbfs:-12, ratio:4, attackMs:10, releaseMs:100, kneeDb:6, makeupDb:0 },
    // Verzerrer: dieselben Vorgaben wie `VERZERRER_REGLER` der Engine, Mischung 0,8.
    distortionChain: { splitHz:150, bodyDb:0, biteHz:500, distortionDb:24, hardness:0.25, asymmetry:0.15, toneHz:6500, tightness:0.5 },
    // Bewegung: dieselben Vorgaben wie `BEWEGUNG_REGLER` der Engine, Chorus II, Mischung 0,5.
    movement: { mode:'chorus', stages:2, rateHz:0.863, rateBeats:0, depth:1, width:1, color:0 },
    // Takttor: dieselben Vorgaben wie `TOR_REGLER` der Engine, offene Achtel.
    gate: structuredClone(TOR_VORGABE),
  }[art] ?? {};
  const mix = spureffekt(art) ? spureffekt(art).mix : art==='echo'||art==='hall' ? 0.3 : (art==='distortionChain' ? 0.8 : art==='movement' ? 0.5 : 1);
  return {id,kind:art,enabled:true,bypassed:false,mix,
    beats:art==='echo'?0.5:1,length:art==='echo'||art==='hall'?0.4:0.5,damping:0.5,parameters};
}

export function pruefeFolge(effekte, vorher = []) {
  if (!Array.isArray(effekte) || effekte.length>8) throw Error('Höchstens acht Effekte je Kanal.');
  const ids=new Set();
  for(const e of effekte) {
    if(typeof e.id!=='string'||!e.id||e.id.length>128||/[\u0000-\u001f\u007f]/.test(e.id)||ids.has(e.id)) throw Error('Effektkennungen müssen eindeutig sein.');
    ids.add(e.id);
    if(!effektParameterVollstaendig(e)||typeof e.enabled!=='boolean'||typeof e.bypassed!=='boolean') throw Error('Unvollständiger Effekt.');
    for(const [feld,min,max] of [['mix',0,1],['beats',0,8],['length',0,e.kind==='echo'?0.99:1],['damping',0,1]]) {
      const historisch=feld==='length'&&['echo','hall'].includes(e.kind)&&e[feld]<=20
        &&vorher.some(alt=>alt.id===e.id&&alt.kind===e.kind&&alt.length===e[feld]);
      if(!Number.isFinite(e[feld])||e[feld]<min||(e[feld]>max&&!historisch)) throw Error(`Ungültiger Effektwert: ${feld}.`);
    }
    if(['echo','hall'].includes(e.kind)&&Object.keys(e.parameters??{}).length) throw Error('Echo und Hall tragen keine zusätzlichen Parameter.');
    if(!['echo','hall'].includes(e.kind)&&(e.beats!==1||e.length!==0.5||e.damping!==0.5)) throw Error('Insert-Metadaten sind nicht neutral.');
  }
  return effekte;
}

/** Die benannten Parameter, die ein Live-Wert stellen kann. */
const LIVE_PARAMETER = ['cutoffHz', 'resonanceQ', 'driveDb', 'thresholdDbfs', 'ratio', 'attackMs', 'releaseMs', 'kneeDb', 'makeupDb',
  'splitHz', 'bodyDb', 'biteHz', 'distortionDb', 'hardness', 'asymmetry', 'toneHz', 'tightness',
  'rateHz', 'depth', 'width', 'color', 'rateBeats', 'openMs', 'closeMs', 'gloss', 'holdBeats', 'stepBeats', 'stepCount',
  ...Object.values(SPUREFFEKTE).flatMap((t) => t.regler.map((r) => r.feld))];
/** Baut die Engine diesen Effekt ein? Eingeschaltet, nicht umgangen, Mix über null — dieselbe Regel wie dort. */
const klingt = (e) => e?.enabled !== false && e?.bypassed !== true && Number(e?.mix) > 0;

/**
 * Nur Werte geändert? Dieselbe Regel wie `effekt_nur_werte` der Engine: gleiche Länge, Kennungen, Arten,
 * Ein/Aus, Umgehen, dieselben eingebauten Effekte (ein Mix, der auf null fällt oder von null kommt, ist Struktur)
 * und dieselben Parameterschlüssel; ein geänderter Parameter muss ein Live-Parameter mit Zahl sein (die Filterart
 * und die Sidechain sind keine).
 */
export function nurWertAenderung(alt, neu) {
  if (!Array.isArray(alt) || !Array.isArray(neu) || alt.length !== neu.length) return false;
  return alt.every((a, i) => {
    const n = neu[i];
    if (!a || !n || a.id !== n.id || a.kind !== n.kind || (a.enabled !== false) !== (n.enabled !== false)
      || (a.bypassed === true) !== (n.bypassed === true) || klingt(a) !== klingt(n)) return false;
    const pa = spurWerte(a), pn = spurWerte(n);
    const schluessel = Object.keys(pa).sort();
    if (schluessel.join('|') !== Object.keys(pn).sort().join('|')) return false;
    return schluessel.every((k) => pa[k] === pn[k]
      // Die Schritte des Takttors gehen einzeln live hinaus (`step`); ihre Zahl im Projekt bleibt.
      || (k === 'steps' && Array.isArray(pa[k]) && Array.isArray(pn[k]) && pa[k].length === pn[k].length)
      || (LIVE_PARAMETER.includes(k) && typeof pa[k] === 'number' && typeof pn[k] === 'number'));
  });
}

/** Einmalige, klangneutrale Trennung der bisherigen Sendkopplung. */
export function kanalMitSeriellenEffekten(channel) {
  const c=structuredClone(channel);
  if(c.legacyParameters?.lv2SerialEffects===true) return c;
  c.effects=(c.effects??[]).map(e=>['echo','hall'].includes(e.kind)?{...e,mix:e.mix*c.effectSend}:e);
  c.legacyParameters={...c.legacyParameters,lv2SerialEffects:true};
  return c;
}

export function effektTat(alt, inhalt, id) {
  let effekte=structuredClone(alt),effektId=inhalt.effektId;
  if(inhalt.tat==='effektAnlegen') {
    const effekt=inhalt.effekt??neuerEffekt(inhalt.art,id);effektId=effekt.id;
    // Ein neuer Effekt darf Wahlen mitbringen, etwa die Tonart des Stücks.
    if(!inhalt.effekt&&inhalt.parameters) effekt.parameters={...effekt.parameters,...structuredClone(inhalt.parameters)};
    // Ohne Platz ans Ende; sonst genau dorthin, gezählt ab 1 wie beim Verschieben.
    const platz=inhalt.platz??effekte.length+1;
    if(!Number.isInteger(platz)||platz<1||platz>effekte.length+1) throw Error('Ungültiger Effektplatz.');
    effekte.splice(platz-1,0,effekt);
  } else if(inhalt.tat==='folgeErsetzen') effekte=structuredClone(inhalt.effekte);
  else {
    const index=effekte.findIndex(e=>e.id===effektId);
    if(index<0) throw Error('Effekt gehört nicht zu diesem Kanal.');
    if(inhalt.tat==='effektEntfernen') effekte.splice(index,1);
    else if(inhalt.tat==='effektVerschieben') {
      if(!Number.isInteger(inhalt.platz)||inhalt.platz<1||inhalt.platz>effekte.length) throw Error('Ungültiger Effektplatz.');
      effekte.splice(inhalt.platz-1,0,effekte.splice(index,1)[0]);
    } else if(inhalt.tat==='effektSetzen') {
      const erlaubte=['enabled','bypassed','mix','beats','length','damping','parameters'];
      for(const feld of erlaubte) if(Object.hasOwn(inhalt,feld)) effekte[index][feld]=structuredClone(inhalt[feld]);
    } else throw Error('Unbekannte Effektabsicht.');
  }
  return {effekte:pruefeFolge(effekte,alt),effektId};
}

/** Nur ausdrückliche Übernahme eines alten Slots verwendet diese Umrechnung. */
export function rueckkopplungAusNachhall(zeitS,nachhallS) {
  if(!Number.isFinite(zeitS)||zeitS<=0||!Number.isFinite(nachhallS)||nachhallS<0) throw Error('Ungültige Echozeit.');
  return nachhallS===0?0:Math.min(0.99,Math.max(0,10**(-3*zeitS/nachhallS)));
}
