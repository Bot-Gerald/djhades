import { clipDehnung, clipQuelleSpanneS, clipGain, wirksameFades, naehte, takteInSekunden, spurEingefroren, clipAnzeigeName } from './schnitt-modell.js';
import { SEQ_STIMMEN, SEQ_VORGABE_STIMMEN, seqClipStapel, seqClipStapelZurueck } from './protocol.js';
const PCM_MAX = 12 * 1024 * 1024;
const kurven = new Set(['linear', 'equalPower', 'sKurve']);

/** Originalframes bleiben Originalframes, unabhängig von der späteren Geräterate. */
export function slicePadPlan(modell, ids, quellen, ersteStimme, seqDeck = null, aktiveStimmen = SEQ_VORGABE_STIMMEN) {
  const gewollt = new Set(ids);
  if (!Number.isInteger(aktiveStimmen) || aktiveStimmen < 1 || aktiveStimmen > SEQ_STIMMEN.length) throw Error('Die aktive Stimmenzahl des Samplers ist noch nicht bestätigt.');
  if (gewollt.size < 1 || gewollt.size > SEQ_STIMMEN.length) throw Error(`Ein bis ${SEQ_STIMMEN.length} Audioclips auswählen. Die zeitliche Reihenfolge wird zur Reihenfolge der Stimmen.`);
  const clips = modell.clips.filter(c => gewollt.has(c.id)).sort((a,b) => a.startTakt-b.startTakt || a.spur-b.spur || a.id.localeCompare(b.id));
  if (clips.length !== gewollt.size) throw Error('Die Auswahl enthält keinen übertragbaren Audioclip.');
  if (clips.length > aktiveStimmen) throw Error(`Der Sampler hat ${aktiveStimmen} aktive Stimmen für ${clips.length} Ausschnitte. Erhöhe die Stimmenzahl im Pult; sie wird nicht automatisch verändert.`);
  const start = SEQ_STIMMEN.findIndex(s => s.wert === String(ersteStimme));
  if (start < 0 || start + clips.length > aktiveStimmen) throw Error(`Ab dieser Stimme reichen die ${aktiveStimmen} aktiven Sampler-Stimmen nicht für die ganze Auswahl. Eine frühere Startstimme wählen oder die Stimmenzahl im Pult erhöhen.`);
  const innen = naehte(modell).filter(n => n.klasse === 'innen' && !n.blende);
  return clips.map((c,i) => {
    const klang = [];
    if (clipDehnung(c,modell) !== 1 || (c.warp !== false && (c.warpMarker?.length || c.warpKontext))) klang.push('Tempo-/Warpänderung');
    if (Number(c.tonhoeheHalbtoene || 0) !== 0) klang.push('Tonhöhe');
    if (c.polaritaet === true) klang.push('Polarität');
    if (Number(c.versatzMs || 0) !== 0) klang.push('Zeitlage');
    if (Math.abs(clipGain(c)-1) > 1e-9) klang.push('Clippegel');
    if (klang.length) throw Error(clipAnzeigeName(c)+': '+klang.join(', ')+' zuerst als Audio rendern. Der Originalausschnitt enthält diese Bearbeitung nicht.');
    const q = quellen.get(c.pfad);
    if (!q || q.pfad !== c.pfad || !Number.isSafeInteger(q.abtastrate) || q.abtastrate <= 0 || !Number.isSafeInteger(q.frames) || q.frames <= 0) throw Error(clipAnzeigeName(c)+': Original-Abtastrate und Quellenlänge sind noch unbekannt.');
    if (typeof q.quellenFassung !== 'string' || !q.quellenFassung.trim()) throw Error(clipAnzeigeName(c)+': Bestaetigte Quellenfassung fehlt. Originalquelle erneut pruefen.');
    const rate=q.abtastrate, ab=Number(c.quelleStartS || 0), dauer=clipQuelleSpanneS(c,modell);
    if (!Number.isFinite(ab) || ab < 0 || !Number.isFinite(dauer) || dauer <= 0) throw Error('Der gewählte Ausschnitt hat keine gültige Quellzeit.');
    const anfang=Math.round(ab*rate), ende=Math.round((ab+dauer)*rate), laenge=ende-anfang;
    if (!Number.isSafeInteger(anfang) || !Number.isSafeInteger(ende) || laenge <= 0 || ende > q.frames) throw Error(clipAnzeigeName(c)+': Der Ausschnitt liegt außerhalb der Originalquelle.');
    if (laenge*8 > PCM_MAX) throw Error(clipAnzeigeName(c)+': Der Ausschnitt ist für eine Stimme zu lang (mehr als 12 MiB PCM). Zuerst kürzen.');
    const f=wirksameFades(modell,c.id);
    const boden=spurEingefroren(modell,c.spur)?0:Math.round(.005*rate);
    const kante=seite=>{
      const laengeTakte=f[seite+'Takte']||0;
      const abTakt=seite==='ein'?c.startTakt:c.startTakt+c.laengeTakte-laengeTakte;
      const gesetzt=Math.min(laenge,Math.round(takteInSekunden(laengeTakte,modell,abTakt)*rate));
      const innere=innen.some(n => n[seite==='ein'?'rechts':'links']===c.id);
      return f[seite+'Kante']==='ueberlappt'?gesetzt:Math.max(gesetzt,innere?0:boden);
    };
    let ein=kante('ein'),aus=kante('aus');
    if (ein+aus>laenge) { const summe=BigInt(ein+aus);ein=Number(BigInt(ein)*BigInt(laenge)/summe);aus=Number(BigInt(aus)*BigInt(laenge)/summe); }
    if (!kurven.has(f.einArt)||!kurven.has(f.ausArt)) throw Error('Die Blendenkurve lässt sich nicht auf eine Stimme übertragen.');
    return { clipId:c.id, name:clipAnzeigeName(c), stimme:SEQ_STIMMEN[start+i].wert, stimmname:SEQ_STIMMEN[start+i].name, pfad:c.pfad, seqDeck, quellenFassung:q.quellenFassung,
      ausschnitt:{abtastrate:rate,anfang,laenge,einblendFrames:ein,ausblendFrames:aus,einblendKurve:f.einArt,ausblendKurve:f.ausArt} };
  });
}

export function neueRueckwegId(krypto=globalThis.crypto) {
  if(!krypto||typeof krypto.getRandomValues!=='function')throw Error('Sichere Zufallsquelle für Rückweg-Kennung fehlt.');
  const bytes=new Uint8Array(16);krypto.getRandomValues(bytes);
  return [...bytes].map(b=>b.toString(16).padStart(2,'0')).join('');
}

/** Ein einziger Drahtauftrag ersetzt den ganzen Stapel oder nichts davon. */
export function slicePadUebertragung({ sende, neueId, neueNonce=neueRueckwegId, beiStand=()=>{}, warte=setTimeout, loesche=clearTimeout, timeoutMs=15000 }) {
  let zeilen=[],aktiv=null,timer=null,meldung='',rueckweg=null,letztesErgebnis=null;
  const eigene=new Set();
  const bild=()=>({zeilen:zeilen.map(z=>({...z})),meldung,laeuft:aktiv!==null,aktion:aktiv?.art||null,letztesErgebnis,rueckwegId:rueckweg?.id||null,rueckwegDeck:rueckweg?.deck||null});
  const melde=()=>beiStand(bild());
  const stopp=()=>{if(timer!==null)loesche(timer);timer=null;aktiv=null;};
  function unbestaetigt(text) {
    letztesErgebnis='stapelFehler';
    for(const z of zeilen)z.stand='unbestaetigt';
    stopp();meldung=text+' Der gesamte Stapel bleibt unbestätigt; es gibt keinen Teilabschluss.'+(rueckweg?' Der Rückweg zur letzten bestätigten Übernahme bleibt verfügbar.':'');melde();
  }
  function bestaetigeStapel() {
    letztesErgebnis='stapelOk';
    for(const z of zeilen)z.stand='bestaetigt';
    rueckweg={id:aktiv.nonce,deck:aktiv.deck};
    stopp();meldung=zeilen.length+' Ausschnitte als ganzer Stapel bestätigt. Du kannst diese Übernahme einmal zurücknehmen.';melde();
  }
  function unbekannteAntwort(art) {
    letztesErgebnis='unbekannt';
    if(art==='stapel')for(const z of zeilen)z.stand='unbestaetigt';
    rueckweg=null;stopp();
    meldung=art==='stapel'
      ? 'Keine passende Antwort. Zustand und Rückweg des ganzen Stapels sind unbekannt; erneut prüfen.'
      : 'Keine passende Antwort auf den Rückweg. Sein Zustand ist unbekannt; die Kennung wurde verworfen.';
    melde();
  }
  function starteTimer(art) { timer=warte(()=>unbekannteAntwort(art),timeoutMs); }
  return {
    bild,
    starte(plan) {
      if(aktiv||!Array.isArray(plan)||!plan.length)return false;
      letztesErgebnis=null;
      let nonce;
      try { nonce=neueNonce();if(typeof nonce!=='string'||!/^[0-9a-fA-F]{32}$/.test(nonce))throw Error('Rückweg-Kennung muss genau 32 Hexzeichen haben.'); }
      catch(e){meldung=e.message||'Rückweg-Kennung konnte nicht erzeugt werden.';melde();return false;}
      zeilen=plan.map(z=>({...z,ausschnitt:{...z.ausschnitt},stand:'unterwegs'}));
      const id=neueId();eigene.add(id);aktiv={art:'stapel',id,nonce,deck:plan[0].seqDeck||null};meldung='Der ganze Stapel wird auf einmal übertragen …';melde();
      starteTimer('stapel');
      try {
        if(sende(seqClipStapel(id,plan,aktiv.deck,nonce))===false)unbestaetigt('Keine Verbindung.');
      } catch(e) {unbestaetigt(e.message||'Stapel konnte nicht gesendet werden.');}
      return true;
    },
    rueckgaengig() {
      if(aktiv||!rueckweg)return false;
      letztesErgebnis=null;
      const ziel={...rueckweg},id=neueId();eigene.add(id);aktiv={art:'rueckweg',id,nonce:ziel.id,deck:ziel.deck};
      meldung='Rückweg wird von der Engine geprüft …';melde();starteTimer('rueckweg');
      try {
        if(sende(seqClipStapelZurueck(id,ziel.id,ziel.deck))===false){unbekannteAntwort('rueckweg');return true;}
      } catch(e) {unbekannteAntwort('rueckweg');meldung=(e.message||'Rückweg konnte nicht gesendet werden.')+' Der Abschluss ist unbekannt; die Kennung wurde verworfen.';melde();}
      return true;
    },
    empfange(e) {
      if(!['ok','error'].includes(e?.type)||!eigene.has(e.id))return false;
      if(!aktiv||e.id!==aktiv.id)return true;
      const art=aktiv.art;
      if(e.type==='error'){
        if(art==='stapel')unbestaetigt(e.message||'Die Engine hat den Ausschnitt abgewiesen.');
        else {
          const verworfen=e.code==='verworfen';
          letztesErgebnis=verworfen?'rueckwegVerworfen':'rueckwegFehler';
          if(verworfen)rueckweg=null;
          stopp();meldung=(e.message||'Die Engine hat den Rückweg abgewiesen.')+(verworfen?' Die Übernahme ist nicht mehr zurücknehmbar.':' Der Rückweg bleibt für einen erneuten Versuch verfügbar.');melde();
        }
        return true;
      }
      if(art==='stapel')bestaetigeStapel();
      else {letztesErgebnis='rueckwegOk';for(const z of zeilen)z.stand='zurueckgenommen';rueckweg=null;stopp();meldung='Die Engine hat die vorherigen Padquellen atomar wiederhergestellt.';melde();}
      return true;
    },
    getrennt() {if(aktiv)unbekannteAntwort(aktiv.art);},
  };
}
