// Dateifingerprint und kanonische Bearbeitungsnummer benennen unterschiedliche Dinge.
// Nur eine Antwort, die beide aus demselben Projektobjekt liefert, darf sie verbinden.
export function editRevisionZahl(wert) {
  if(typeof wert==='string') {
    if(!/^\d+$/.test(wert))return null;
    wert=Number(wert);
  }
  return typeof wert==='number'&&Number.isSafeInteger(wert)&&wert>=0?wert:null;
}
export function projektRevisionen() {
  const staende=new Map();
  const schluessel=(name,revision)=>typeof name==='string'&&name&&typeof revision==='string'&&revision&&revision!=='neu'
    ?JSON.stringify([name,revision]):null;
  return {
    merke(name,revision,editRevision) {
      const k=schluessel(name,revision);if(k===null)return;
      staende.delete(k);staende.set(k,editRevisionZahl(editRevision));
      while(staende.size>24)staende.delete(staende.keys().next().value);
    },
    hole(name,revision) {const k=schluessel(name,revision);return k===null?null:staende.get(k)??null;},
  };
}
export function kanonischerKlangstand(stand,sichtText,haende=[]) {
  if(!stand?.name)return {};
  const editRevision=editRevisionZahl(stand.editRevision);
  if(editRevision===null||!stand.revision||stand.revision==='neu') {
    throw Error('Der bestätigte Projektstand für Audio und Muster ist noch unbekannt. Projekt zuerst sichern oder neu laden.');
  }
  const sicht=typeof sichtText==='string'?JSON.parse(sichtText):JSON.parse(JSON.stringify(sichtText));
  if(sicht?.v!==2||!Array.isArray(sicht.clips))throw Error('Der aktuelle Schnittstand ist nicht lesbar.');
  // Eine Altfläche braucht den kanonischen Handanbieter gar nicht aufzurufen.
  const aktuell=typeof haende==='function'?haende():haende;
  return {kanonisch:{projekt:stand.name,editRevision,revision:stand.revision,sicht,
    ...(aktuell.length?{haende:JSON.parse(JSON.stringify(aktuell))}:{})}};
}
