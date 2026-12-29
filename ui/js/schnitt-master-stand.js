// Klangziel und einmaliger Summenpegel für denselben gespeicherten Auftrag.
export function masterAuftragGueltig(a) {
  return !!a&&a.version===1&&typeof a.id==='string'&&a.id.length>0&&typeof a.name==='string'
    &&['projektmaster','aktuellesPult'].includes(a.quelle?.art)&&!!a.zustand;
}
export function masterRenderFelder(modell,ziel) {
  if(ziel!=='mastermix')return {masterDb:modell.masterDb};
  const a=modell.renderMaster;
  if(!masterAuftragGueltig(a))throw Error('Zuerst einen benannten Masterstand übernehmen.');
  // Der Projektmaster enthält den kanonischen Schnitt-Summenpegel bereits.
  return {masterDb:a.quelle.art==='projektmaster'?0:modell.masterDb,masterAuftrag:JSON.parse(JSON.stringify(a))};
}
export function masterAuftragText(a) {
  if(!masterAuftragGueltig(a))return 'Noch kein Masterstand übernommen.';
  return '„'+a.name+'“ · '+(a.quelle.art==='projektmaster'?'Projektmaster':'Pult beim Übernehmen')
    +' · fester Stand für Vorhören und Export';
}
