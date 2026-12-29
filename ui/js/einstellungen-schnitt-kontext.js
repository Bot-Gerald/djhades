// Ansichtsdaten und Fensterwechsel zwischen Schnittfenstern desselben Ursprungs.
// Keine Engine-Verbindung, keine Projektmutation; Namen/IDs kommen aus der echten Piano-Roll.
const KANAL = 'hades-schnitt-einstellungen-kontext';

export function schnittKontextAnbieten(fenster, lies) {
  if (!fenster?.BroadcastChannel) return null;
  const kanal = new fenster.BroadcastChannel(KANAL);
  const id = fenster.crypto?.randomUUID?.() ?? String(Date.now()) + '-' + String(Math.random());
  kanal.onmessage = ({ data }) => {
    if (data?.art === 'frage') kanal.postMessage({ art: 'stand', id, ...lies() });
    if (data?.art === 'fenster-wer' && typeof data.auftrag === 'string') {
      kanal.postMessage({art:'fenster-hier',auftrag:data.auftrag,fenster:id});
    }
    if (data?.art === 'fenster-zeigen' && data.fenster === id && typeof data.auftrag === 'string') {
      try {
        fenster.focus?.();
        kanal.postMessage({art:'fenster-gezeigt',auftrag:data.auftrag,fenster:id});
      } catch {
        kanal.postMessage({art:'fenster-abgelehnt',auftrag:data.auftrag,fenster:id});
      }
    }
  };
  fenster.addEventListener('pagehide', () => kanal.close(), { once: true });
  return kanal;
}

export function schnittKontextLesen(fenster, beiStand) {
  if (!fenster?.BroadcastChannel) return { frage() {} };
  const kanal = new fenster.BroadcastChannel(KANAL);
  kanal.onmessage = ({ data }) => {
    if (data?.art === 'stand' && typeof data.id === 'string' && Array.isArray(data.muster)) beiStand(data);
  };
  fenster.addEventListener('pagehide', () => kanal.close(), { once: true });
  return { frage() { kanal.postMessage({ art: 'frage' }); } };
}

/**
 * Wie der Notenruecksprung: ein vorhandenes Fenster ansprechen, andernfalls im
 * selben Fenster wechseln. Ein gemeldetes Fenster muss quittieren.
 */
export function showCutWindow({
  kanal = typeof BroadcastChannel === 'function' ? new BroadcastChannel(KANAL) : null,
  navigiere = url => globalThis.location.assign(url), meldenMs = 300, annehmenMs = 3000,
} = {}) {
  if (!kanal) { navigiere('./schnitt.html'); return Promise.resolve('navigiert'); }
  const auftrag = globalThis.crypto?.randomUUID?.() ?? `${Date.now()}-${Math.random()}`;
  return new Promise((resolve,reject) => {
    let fenster = null, frist;
    const ende = (fn,wert) => {
      clearTimeout(frist);kanal.removeEventListener('message',hoeren);kanal.close();fn(wert);
    };
    function hoeren({data:m}) {
      if(m?.auftrag!==auftrag)return;
      if(m.art==='fenster-hier' && fenster===null && typeof m.fenster==='string') {
        fenster=m.fenster;clearTimeout(frist);
        frist=setTimeout(()=>ende(reject,Error('Das offene Schnittfenster hat nicht bestätigt; dort nachsehen.')),annehmenMs);
        kanal.postMessage({art:'fenster-zeigen',auftrag,fenster});
      } else if(fenster!==null && m.fenster===fenster) {
        if(m.art==='fenster-gezeigt')ende(resolve,'schnitt');
        else if(m.art==='fenster-abgelehnt')ende(reject,Error('Das offene Schnittfenster konnte nicht angezeigt werden; dort nachsehen.'));
      }
    }
    kanal.addEventListener('message',hoeren);
    frist=setTimeout(()=>{ende(resolve,'navigiert');navigiere('./schnitt.html');},meldenMs);
    kanal.postMessage({art:'fenster-wer',auftrag});
  });
}
