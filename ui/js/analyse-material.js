import { warpKontextVon, warpSicht } from './schnitt-warp-modell.js';

const kopie=x=>JSON.parse(JSON.stringify(x));
// Wie `pfadSchluessel` (projekt-zustand.js): Die Engine nennt den Ursprung kanonisch, unter Windows mit dem Präfix `\\?\`
// (`server/projekte/herkunft.rs`, `kanonischer_pfad`). Derselbe Ort ohne Präfix ist derselbe Clip.
const pfad=x=>{let p=String(x??'').replaceAll('\\','/');if(p.startsWith('//?/'))p=p.slice(4);return p.toLowerCase();};

/** Ein begrenztes Analyseergebnis darf nur den wirklich enthaltenen Clip ersetzen. */
export function analyseMaterialClip(c,d,spanne,tempo,basis=1) {
  if (!d?.material) return {...c};
  const m=d.material,fs=Number(d.abtastrate),frames=Number(d.frames),von=Number(m.vonS),bis=Number(m.bisS);
  const q0=Number(c.quelleStartS)||0,q1=q0+spanne,luft=fs>0?0.51/fs:0;
  if (pfad(m.originalPfad)!==pfad(c.pfad) || typeof m.quellenFassung!=='string' || !m.quellenFassung
      || !(fs>0) || !Number.isSafeInteger(frames) || frames<=0 || !Number.isFinite(von) || von<0
      || !(bis>von) || !Number.isFinite(spanne) || !(spanne>0)
      || Math.abs((bis-von)-frames/fs)>luft) throw Error('Die Ableitung nennt keinen passenden belegten Originalbereich.');
  if (q0<von-luft || q1>bis+luft) {
    throw Error(`Das Ergebnis enthält nur ${von.toFixed(2)}–${bis.toFixed(2)} s der Quelle. Den Clip zuerst auf diesen Bereich kürzen; das Original bleibt.`);
  }
  const neu={...c,quelleStartS:Math.max(0,q0-von),dauerS:frames/fs,
    analyseHerkunft:{v:1,operation:d.operation==='stimme'?'stimme':d.quelle?'spektrumDaempfung':'stems',
      originalPfad:m.originalPfad,quellenFassung:m.quellenFassung}};
  // Dieselbe erste Eins wie ankerVersatzTakte, nur auf WAV-Zeit0 bezogen.
  const periode=(Number(c.intervallS)||0)*(Number(c.schlaegeJeTakt)||4),anker=Number(c.ankerS)||0;
  neu.ankerS=periode>0?Math.max(0,anker+Math.max(0,Math.ceil((von-anker)/periode-1e-9))*periode-von):0;
  if (warpKontextVon(c)) {
    if (c.warp===true) {
      const marker=warpSicht(c,tempo,basis).map(p=>({...p,quelleS:Math.max(0,p.quelleS-von)}));
      neu.warpMarker=marker;
      neu.warpKontext={phaseTakt:0,punkte:marker.map(({quelleS,takt})=>({quelleS,takt}))};
    } else {
      const ctx=warpKontextVon(c);
      if (ctx.punkte.some(p=>p.quelleS<von-luft||p.quelleS>bis+luft)) throw Error('Gespeicherte inaktive Warpmarker reichen über das Ergebnisfenster. Warp zuerst einschalten oder Marker ausdrücklich entfernen.');
      neu.warpKontext={...kopie(ctx),punkte:ctx.punkte.map(p=>({...p,quelleS:Math.max(0,p.quelleS-von)}))};
      neu.warpMarker=(c.warpMarker??[]).map(p=>({...p,quelleS:Math.max(0,p.quelleS-von)}));
    }
  }
  return neu;
}

/** Ausschließlich Quellkoordinaten für den rücknehmbaren A/B-Wechsel. */
export function analyseQuellstand(c) {
  const s={analyseHerkunft:c.analyseHerkunft?kopie(c.analyseHerkunft):null};
  for (const k of ['pfad','quelleStartS','dauerS','ankerS','warpMarker','warpKontext']) if (c[k]!==undefined) s[k]=kopie(c[k]);
  return s;
}

export function analyseMaterialAbfrage(c,praefix='') {
  const von=Number(c?.quelleStartS)||0,spanne=Number(c?.quelleSpanneS);
  return Number.isFinite(von)&&von>=0&&Number.isFinite(spanne)&&spanne>0
    ? `&${praefix}von_s=${von}&${praefix}bis_s=${von+spanne}`:'';
}
