import { uebungsStandGleich } from './uebung-kopie.js';
export function paketBytes(bytes) {
  if (typeof bytes !== 'number' || !Number.isFinite(bytes) || bytes < 0) return 'unbekannt';
  if (bytes < 1024) return bytes + ' B';
  for (const [d,e] of [[1024**3,'GiB'],[1024**2,'MiB'],[1024,'KiB']]) if (bytes>=d) return (bytes/d).toLocaleString('de-DE',{maximumFractionDigits:2})+' '+e;
}
/** Nur ein eigener Kopierjob. 202 bedeutet angenommen, erst fertig + Pfad bedeutet fertig. */
export function paketAuftraege({ frage, sichern, stand, oeffnen, beiStand = () => {}, warte = setTimeout, loesche = clearTimeout }) {
  let vorbereitung = null, basis = null, job = null, ergebnis = null, beschaeftigt = false, meldung = '', fehler = false, timer = null, fragtStatus = false, unklar = false;
  const bild=()=>({vorbereitung,job,ergebnis,beschaeftigt,meldung,fehler,unklar});
  const melde=()=>beiStand(bild());
  const stopp=()=>{if(timer!==null)loesche(timer);timer=null;};
  const fail=e=>{meldung=e.message||String(e);fehler=true;melde();};
  const laeuft=()=>job && !['fertig','abgebrochen','fehler'].includes(job.phase);
  async function aktualisieren() {
    if (!laeuft() || fragtStatus) return;
    stopp();fragtStatus=true;const id=job.auftrag;
    try {
      const r=await frage('status',{auftrag:id});
      if(job?.auftrag!==id)return;
      if(r.daten?.auftrag!==id)throw Error('Die Statusantwort gehört zu einem anderen Auftrag. Erneut prüfen.');
      if(!['vorbereiten','kopieren','veröffentlichen','fertig','abgebrochen','fehler'].includes(r.daten.phase))throw Error('Unbekannter Kopierstatus. Erneut prüfen.');
      job=r.daten;
      if(job.phase==='fertig') {
        if(typeof job.pfad!=='string'||!job.pfad.trim()){unklar=true;throw Error('Fertigmeldung ohne Paketordner. Der Abschluss ist nicht belegt.');}
        ergebnis={pfad:job.pfad,projekt:vorbereitung?.projekt,revision:vorbereitung?.revision};meldung='Paket fertig: '+job.pfad;fehler=false;
      } else if(job.phase==='abgebrochen'){meldung='Kopieren abgebrochen. Kein fertiges Paket gemeldet.';fehler=false;}
      else if(job.phase==='fehler'){meldung=job.fehler||'Das Paket konnte nicht erstellt werden.';fehler=true;}
      else {meldung=job.phase==='veröffentlichen'?'Paket wird abgeschlossen …':'Medien werden kopiert …';fehler=false;timer=warte(()=>void aktualisieren(),600);}
      melde();
    } catch(e){if(job?.auftrag===id)fail(e);} finally{fragtStatus=false;}
  }
  return {
    bild,
    async vorbereiten() {
      if(beschaeftigt||laeuft()||unklar)return false;
      stopp();job=null;beschaeftigt=true;vorbereitung=null;basis=null;ergebnis=null;meldung='Projektstand und Medien werden geprüft …';fehler=false;melde();
      try {
        const b=await sichern(true);
        if(!b)throw Error('Projekt zuerst vollständig sichern.');
        const r=await frage('vorbereiten',{name:b.name,erwartet:b.revision});
        if(!uebungsStandGleich(b,stand()))throw Error('Während der Prüfung wurde weitergearbeitet. Bitte erneut vorbereiten.');
        const p=r.daten;
        if(p?.projekt!==b.name||p.revision!==b.revision||typeof p.manifest!=='string'||!p.manifest)throw Error('Die Vorbereitung bestätigt nicht den angefragten Projektstand.');
        if(!Array.isArray(p.medien)||!Number.isFinite(p.platzbedarfBytes)||p.platzbedarfBytes<0)throw Error('Die Quellen-/Platzbedarfsauskunft ist unvollständig.');
        vorbereitung=p;basis=b;meldung=p.medien.length+' Medien · '+paketBytes(p.platzbedarfBytes)+' benötigt. Das ist keine Auskunft über freien Speicherplatz.';fehler=false;return true;
      }catch(e){fail(e);return false;}finally{beschaeftigt=false;melde();}
    },
    async kopieren(paketname) {
      if(beschaeftigt||laeuft()||unklar||!vorbereitung)return false;
      if(!paketname?.trim()){fail(Error('Bitte einen Paketnamen eingeben.'));return false;}
      if(!uebungsStandGleich(basis,stand())){vorbereitung=null;fail(Error('Das Projekt wurde seit der Vorbereitung geändert. Bitte erneut vorbereiten.'));return false;}
      beschaeftigt=true;meldung='Kopierauftrag wird gesendet …';fehler=false;melde();
      try {
        const r=await frage('kopieren',{name:basis.name,erwartet:basis.revision,paketname:paketname.trim(),manifest:vorbereitung.manifest});
        if(r.code!==202||!Number.isSafeInteger(r.daten?.auftrag)||r.daten.auftrag<=0){unklar=true;throw Error('Kein eindeutiger Kopierauftrag bestätigt. Abschluss unbekannt; nicht erneut ungeprüft kopieren.');}
        job={...r.daten,bytes:0,gesamtBytes:vorbereitung.medienBytes,pfad:null};meldung='Kopierauftrag angenommen. Noch kein fertiges Paket.';fehler=false;
        timer=warte(()=>void aktualisieren(),0);return true;
      }catch(e){if(!e.abgelehnt)unklar=true;fail(e);return false;}finally{beschaeftigt=false;melde();}
    },
    aktualisieren,
    async abbrechen() {
      if(!laeuft()||beschaeftigt)return false;
      const id=job.auftrag;beschaeftigt=true;meldung='Abbruch wird angefordert …';melde();
      try {
        const r=await frage('abbrechen',{auftrag:id});
        if(r.code!==202)throw Error('Der Abbruch wurde nicht bestätigt.');
        meldung='Abbruch angefordert · endgültiger Status steht noch aus.';fehler=false;return true;
      }catch(e){fail(e);return false;}finally{beschaeftigt=false;melde();if(job?.auftrag===id)void aktualisieren();}
    },
    async paketOeffnen(pfad,name) {
      if(beschaeftigt||laeuft())return false;
      if(!pfad?.trim()||!name?.trim()){fail(Error('Paketordner und neuen Projektnamen eingeben.'));return false;}
      beschaeftigt=true;meldung='Paket und Quellen werden geprüft …';fehler=false;melde();
      let angelegt=null;
      try {
        const b=await sichern(false);if(!b)throw Error('Die offene Arbeit zuerst vollständig sichern.');
        const r=await frage('oeffnen',{pfad:pfad.trim(),name:name.trim()});
        if(r.code!==201||r.daten?.projekt!==name.trim()||!r.daten.revision)throw Error('Das neue Projekt ist nicht eindeutig bestätigt. Die offene Arbeit bleibt.');
        angelegt=r.daten.projekt;
        if(!uebungsStandGleich(b,stand())||!await oeffnen(angelegt,b)){meldung='Paket als „'+angelegt+'“ angelegt. Inzwischen wurde weitergearbeitet; die offene Fläche bleibt.';fehler=false;return false;}
        meldung='Paket als neues Projekt „'+angelegt+'“ geöffnet.';fehler=false;vorbereitung=null;basis=null;return true;
      }catch(e){fail(Error(e.message+(angelegt?' Das angelegte Projekt bleibt in der Projektliste.':'')));return false;}finally{beschaeftigt=false;melde();}
    },
  };
}
