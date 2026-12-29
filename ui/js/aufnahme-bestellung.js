/** Besitznachweis aus eigenen Befehlsnummern, Takekennung und Writerquittung.
 * Eine Statusflanke oder gleichnamige Datei allein beweist keinen Abschluss. */
export function erstelleAufnahmeBestellung() {
  let start=null,kennung=null,halt=null,abschluss=null,abgeholt=false;
  const id=wert=>Number.isSafeInteger(wert)&&wert>0;
  const pfade=wert=>Array.isArray(wert)&&wert.length>0&&wert.every(p=>typeof p==='string'&&p.length>0)
    ? [...wert]:null;
  function reset() {start=null;kennung=null;halt=null;abschluss=null;abgeholt=false;}
  return {
    reset,
    vorbereiten(b) {
      // Wer selbst eine Nummer nennt, meint genau diese.
      return b?.type==='recStop'&&id(kennung)&&!id(b.aufnahmeId)?{...b,aufnahmeId:kennung}:b;
    },
    gesendet(b) {
      // Die laufende bleibt zugeordnet, bis die neue bestätigt ist: Lehnt die Engine sie ab, läuft ja die alte weiter.
      if (b?.type==='recStart') {start=b.id;abschluss=null;abgeholt=false;}
      if (b?.type==='recStop') halt=id(kennung)&&b.aufnahmeId===kennung?{id:b.id,kennung}:null;
    },
    empfangen(e) {
      if (e.type==='status' && id(kennung) && e.audio?.aufnahmeLaeuft && e.audio.aufnahmeId!==kennung) {
        reset();return null;
      }
      if (!['ok','error'].includes(e.type)) return null;
      if (start!==null && e.id===start) {
        start=null;
        const dateien=pfade(e.pfade);
        if (e.type==='error') return null;
        reset();
        if (!id(e.aufnahmeId)||!dateien) return null;
        kennung=e.aufnahmeId;
        return {gestartet:dateien};
      }
      if (halt && e.id===halt.id) {
        const erwartet=halt.kennung;halt=null;
        const dateien=pfade(e.pfade);
        if (e.type!=='ok'||e.aufnahmeId!==erwartet||!dateien) return null;
        abschluss={aufnahmeId:erwartet,pfade:dateien};abgeholt=false;kennung=null;
        return {beendet:dateien};
      }
      return null;
    },
    abholen(audio) {
      if (!abschluss||abgeholt||audio?.aufnahmeLaeuft) return null;
      abgeholt=true;return {...abschluss,pfade:[...abschluss.pfade]};
    },
  };
}

/** Der Zeitstempel im Namen einer Aufnahme, in Ortszeit: `2026-12-24-22-10-05`. */
export function aufnahmeStempel(datum) {
  const zwei = (n) => String(n).padStart(2, '0');
  return [datum.getFullYear(), datum.getMonth() + 1, datum.getDate(), datum.getHours(), datum.getMinutes(), datum.getSeconds()]
    .map(zwei).join('-');
}
