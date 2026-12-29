/** Die Brücke zum Fenster der App. Es hört nur auf die oberste Seite: Der Schnitt im Reiter nimmt die des Hauptfensters. */
function bruecke() {
  try { return (globalThis.top ?? globalThis).chrome?.webview; } catch { return globalThis.chrome?.webview; }
}

/** WebView-Download mit nativem Dialog und Abschlussquittung. */
export function fensterKopie(adresse, {webview = bruecke(), starte = url => {
  const anker=document.createElement('a');anker.href=url;anker.download='';document.body.append(anker);anker.click();anker.remove();
}, timeout = 300000} = {}) {
  if (!webview?.addEventListener) return null;
  return new Promise((resolve,reject) => {
    const uri=new URL(adresse,globalThis.location?.href ?? 'http://127.0.0.1/').href;
    const fertig=e=>{
      const d=e.data;
      if(d?.type!=='hadesExportKopie'||d.uri!==uri)return;
      clearTimeout(timer);webview.removeEventListener('message',fertig);
      if(d.phase==='gespeichert')resolve({weg:'datei',bytes:d.bytes});
      else if(d.phase==='abgebrochen')reject(Object.assign(Error('Speichern abgebrochen'),{name:'AbortError'}));
      else reject(Error(d.grund||'Kopie im Fenster nicht gespeichert'));
    };
    const timer=setTimeout(()=>{webview.removeEventListener('message',fertig);reject(Error('Speichern im Fenster noch nicht bestätigt'));},timeout);
    webview.addEventListener('message',fertig);
    try {starte(uri);} catch(e){clearTimeout(timer);webview.removeEventListener('message',fertig);reject(e);}
  });
}
