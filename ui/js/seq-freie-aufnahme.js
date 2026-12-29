import { SEQ_STIMMEN } from './protocol.js';
import { kreisAus, rundlauf } from './seq-abspielkopf.js';

/**
 * Fensterlokaler, begrenzter Notenentwurf. Zeit stammt vom bestätigten Plan und wird höchstens 500 ms fortgeschrieben; kein
 * Samplegenauigkeitsversprechen. Gerechnet hat die Engine da schon weiter, um die Ausgabelatenz: 32 bis 112 ms, je nach Vorrat,
 * über Bluetooth mehr.
 */
export function erstelleSeqFreieAufnahme() {
  let wahl=null, punkt=null, an=false, ende=null, grund=null;
  const paare=new Map(), antworten=new Map(), noten=[];
  const MAX=512;
  const zustand=()=>({offen:!!wahl,an,pending:antworten.size,noten:noten.length,gehalten:paare.size,grund});
  const ort=t=>((t%wahl.laenge)+wahl.laenge)%wahl.laenge;
  /** Der Rest des Musters, den eine Runde im Kreis überspringt. */
  const rest=k=>wahl.laenge-(k.bis-k.von);
  /** Die gehörte Stelle zur Zeit `jetzt`, in Ticks über alle Umläufe. */
  function zeit(jetzt) {
    if (!punkt || !Number.isFinite(jetzt) || jetzt<punkt.zeit || jetzt-punkt.zeit>500) return null;
    const t=punkt.ticks+(jetzt-punkt.klingt)*wahl.bpm*wahl.ppq/60000,umlauf=punkt.ticks-ort(punkt.ticks);
    // Im Kreis liegt vor seinem Anfang sein Ende. Jede Runde zählt wie in der Meldung eine Musterlänge weiter.
    const [stelle,runden]=rundlauf(t-umlauf,{tick:punkt.ticks-umlauf,kreis:punkt.kreis});
    return Math.max(0,umlauf+stelle+runden*wahl.laenge);
  }
  function fertig(key,paar) {
    if (!paar.an || paar.bis===null || (!paar.aus && ende===null)) return;
    const fach=wahl.ppq/(wahl.raster==='1/8'?2:4),k=punkt?.kreis,schluss=Math.min(paar.bis,ende??Infinity);
    const runden=Math.floor(schluss/wahl.laenge)-Math.floor(paar.von/wahl.laenge);
    const start=Math.round(paar.von/fach)*fach;
    const bis=Math.round((schluss-(k?runden*rest(k):0))/fach)*fach;
    // Kurz vor dem Ende eines Kreises gespielt, meint ein Ton seine Eins und nicht den Schritt dahinter.
    const zurEins=k && ort(paar.von)<k.bis && Math.round(ort(paar.von)/fach)*fach>=k.bis;
    noten.push({trackId:paar.trackId,pitch:paar.pitch,velocity:paar.velocity,
      start:{tick:zurEins?k.von:ort(start),subTick:0},
      duration:{tick:Math.max(fach,Math.min(wahl.laenge,bis-start)),subTick:0}});
    paare.delete(key);
  }
  function unterbrechen(text) {
    if (!wahl) return;
    an=false;grund=text;ende=punkt?zeit(punkt.zeit):0;
    antworten.clear();
    for (const [key,paar] of paare) {
      if (paar.an) {paar.bis=ende;fertig(key,paar);} else paare.delete(key);
    }
  }
  return {
    zustand,
    starten(config,messpunkt,jetzt,klingt=jetzt) {
      if (wahl) throw Error('Die vorhandene Aufnahme zuerst sichern oder verwerfen.');
      if (!config || !['1/16','1/8'].includes(config.raster) || !(config.bpm>0)
          || !Number.isSafeInteger(config.ppq) || config.ppq<=0 || config.ppq%4!==0
          || !Number.isSafeInteger(config.laenge) || config.laenge<=0 || !config.spuren?.length) {
        throw Error('Die Aufnahme braucht ein einzelnes Muster mit gültigem Tempo und Raster.');
      }
      wahl=JSON.parse(JSON.stringify(config));punkt=null;ende=null;grund=null;an=true;
      this.messen(messpunkt,jetzt,klingt);
      if (zeit(jetzt)===null || !an) {wahl=null;an=false;throw Error('Zum Aufnehmen das Muster starten und einen frischen Abspielkopf abwarten.');}
    },
    /** Ein Messpunkt der Engine, angekommen bei `jetzt`; zu hören ist seine Stelle erst um `klingt`. */
    messen(p,jetzt,klingt=jetzt) {
      if (!wahl || !an) return;
      if (!p || p.adresse!==(wahl.adresse==='global'?255:wahl.adresse.charCodeAt(0)-97)
          || p.streamEpoche!==wahl.streamEpoche || p.zeitlinienEpoche!==wahl.zeitlinienEpoche
          || !Number.isSafeInteger(p.umlauf) || p.umlauf<0
          || !Number.isSafeInteger(p.position?.tick) || p.position.tick<0
          || !Number.isFinite(jetzt)) {unterbrechen('Abspielkopf unterbrochen · bestätigte Noten bleiben als Entwurf.');return;}
      const ticks=p.umlauf*wahl.laenge+p.position.tick+(p.position.subTick??0)/4294967296;
      if (!Number.isSafeInteger(p.geraeteframe) || (punkt && p.geraeteframe<punkt.frame)
          || !Number.isFinite(ticks) || (punkt && ticks<punkt.ticks)) return;
      punkt={ticks,zeit:jetzt,klingt,frame:p.geraeteframe,kreis:kreisAus(p.kreis)};
    },
    gesendet(b,jetzt) {
      if (!an || !['seqNoteAn','seqNoteAus'].includes(b?.type) || (b.seqDeck??'global')!==wahl.adresse) return;
      if (antworten.has(b.id)) return;
      if (antworten.size>=MAX*2) {unterbrechen('Zu viele offene Notenbestätigungen · Aufnahme angehalten.');return;}
      const tick=zeit(jetzt),nr=SEQ_STIMMEN.findIndex(s=>String(s.wert)===String(b.stimme));
      if (tick===null) {unterbrechen('Kein frischer Abspielkopf · Aufnahme angehalten.');return;}
      if (!Number.isSafeInteger(b.id) || !Number.isInteger(b.instanz) || !Number.isInteger(b.note)
          || b.note<0 || b.note>127 || !wahl.spuren[nr]) return;
      const key=`${nr}:${b.note}:${b.instanz}`;
      if (b.type==='seqNoteAn') {
        if (noten.length+paare.size>=MAX || antworten.size>=MAX*2) {unterbrechen('512 Noten erreicht · Aufnahme angehalten.');return;}
        if (paare.has(key)) {unterbrechen('Tastendruck doppelt belegt · Aufnahme angehalten.');return;}
        paare.set(key,{von:tick,bis:null,an:false,aus:false,trackId:wahl.spuren[nr],pitch:b.note,velocity:b.velocity});
      } else {
        const paar=paare.get(key);if (!paar) return;
        paar.bis=tick;
      }
      antworten.set(b.id,{key,an:b.type==='seqNoteAn',zeit:jetzt});
    },
    ereignis(e) {
      if (!wahl || (Number.isFinite(e.sessionId) && e.sessionId!==wahl.sessionId)) return;
      const q=antworten.get(e.id);if (!q || !['ok','error'].includes(e.type)) return;
      antworten.delete(e.id);
      if (e.type==='error') {unterbrechen('Eine Note wurde abgewiesen · nur bestätigte Noten bleiben.');return;}
      const paar=paare.get(q.key);if (!paar) return;
      if (q.an) paar.an=true;else paar.aus=true;
      fertig(q.key,paar);
    },
    beenden(jetzt) {
      if (!wahl || !an) return;
      const tick=zeit(jetzt);
      if (tick===null) {unterbrechen('Abspielkopf fehlt am Ende · bestätigte Noten am letzten Messpunkt beendet.');return;}
      an=false;ende=tick;
      for (const [key,paar] of paare) {
        paar.bis=paar.aus?Math.min(paar.bis??tick,tick):tick;
        fertig(key,paar);
      }
    },
    unterbrechen,
    pruefen(jetzt) {
      if (wahl && ((an && zeit(jetzt)===null) || [...antworten.values()].some(q=>jetzt-q.zeit>10000))) {
        unterbrechen('Abspielkopf oder Notenbestätigung fehlt · bestätigte Noten als Entwurf erhalten.');
      }
    },
    entwurf() {
      if (!wahl || an || antworten.size) throw Error('Aufnahme beenden und die Notenbestätigungen abwarten.');
      return {wahl:JSON.parse(JSON.stringify(wahl)),noten:JSON.parse(JSON.stringify(noten))};
    },
    leeren() {wahl=null;punkt=null;an=false;ende=null;grund=null;paare.clear();antworten.clear();noten.length=0;},
  };
}
