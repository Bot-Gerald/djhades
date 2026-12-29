/** Bereich unmittelbar ueber den vorhandenen Clipwellen waehlen. */
import { ziehe } from './ziehen.js';
import { bereichKante } from './export-bindung.js';

export function ruesteExportBereich(anker, haken) {
  const ns = 'http://www.w3.org/2000/svg';
  const box = document.createElement('div');
  box.id = 'schnitt-export-bereich-bild';
  box.style.position = 'relative';
  box.style.margin = '12px 10px';
  const bild = document.createElementNS(ns, 'svg');
  bild.setAttribute('viewBox', '0 0 1000 100');
  bild.setAttribute('width', '100%'); bild.setAttribute('height', '86');
  bild.setAttribute('aria-label', 'Wellen der Schnittfläche mit gewähltem Exportbereich');
  const text = document.createElement('p'); text.className = 'karte-hinweis';
  text.textContent = 'Bereich in der Welle: Anfang und Ende ziehen oder mit Pfeiltasten stellen. Die Taktfelder bleiben verfügbar.';
  box.append(bild); anker.append(text, box);
  let vorschau = null, letztesModell=null, letztesEnde=null;
  // Ob ein Zug an einer Kante läuft. Die Karte fragt es, bevor sie Escape für sich nimmt.
  let zugLaeuft = false;
  const wellen=document.createElementNS(ns,'g'), band=document.createElementNS(ns,'rect');
  band.dataset.exportBereich='true';
  bild.append(wellen,band);
  const griffe = ['von', 'bis'].map(kante => {
    const griff = document.createElement('button');
    griff.type = 'button'; griff.className = 'knopf knopf-still knopf-schmal';
    griff.dataset.exportKante = kante;
    griff.textContent = kante === 'von' ? 'Anfang' : 'Ende';
    griff.setAttribute('role', 'slider'); griff.setAttribute('aria-label', 'Exportbereich ' + griff.textContent);
    Object.assign(griff.style, {position:'absolute',top:'0',height:'86px',padding:'0 3px',touchAction:'none',transform:'translateX(-50%)'});
    box.append(griff);
    ziehe(griff, {
      aktiv: () => haken.ende() >= 1/16,
      einheit: () => box.getBoundingClientRect().width / Math.max(1/16,haken.ende()) / 16,
      schritt: 1, fein: 1, schwelle: 3,
      lies: () => { zugLaeuft = true; return {bereich: haken.bereich() ?? {vonTakt:0,bisTakt:haken.ende()}}; },
      bewege: (stand, dx) => ({bereich: bereichKante(stand.bereich,kante,stand.bereich[kante+'Takt']+dx/16,haken.ende())}),
      vorschau: (stand, an) => { if (!an) zugLaeuft = false; vorschau = an ? stand.bereich : null; zeichne(); },
      ablegen: stand => { zugLaeuft = false; vorschau=null; haken.setze(stand.bereich); },
    });
    return griff;
  });
  function zeichne(frischeWellen = false) {
    if (box.closest('[hidden]')) return;
    if (box.getBoundingClientRect().width <= 0) return;
    const m = haken.modell(), ende = Math.max(1/16,haken.ende());
    const bereich = vorschau ?? haken.bereich() ?? {vonTakt:0,bisTakt:ende};
    // Im Zug aendern sich nur Band und Griffe; die Wellen bleiben im DOM.
    if (frischeWellen || letztesModell!==m || letztesEnde!==ende) {
    wellen.replaceChildren();
    const spuren = Math.max(1,m.spuren?.length ?? 1);
    for (const clip of [...(m.clips ?? []),...(m.gruppen ?? [])]) {
      const x = clip.startTakt/ende*1000, breite = clip.laengeTakte/ende*1000;
      const y = (clip.spur ?? 0)/spuren*100, hoehe = 100/spuren;
      const werte = haken.welle?.(clip);
      const n = document.createElementNS(ns,werte?.length ? 'polygon' : 'rect');
      if (werte?.length) {
        const oben=[],unten=[];
        for(const [takt,amplitude] of werte) {
          const links=x+Math.max(0,Math.min(clip.laengeTakte,takt))/ende*1000;
          const h=Math.max(0.02,Math.min(1,amplitude))*hoehe/2;
          oben.push(links+','+(y+hoehe/2-h));unten.unshift(links+','+(y+hoehe/2+h));
        }
        n.setAttribute('points',oben.concat(unten).join(' '));
      } else {
        n.setAttribute('x',x); n.setAttribute('y',y); n.setAttribute('width',breite); n.setAttribute('height',hoehe);
      }
      n.setAttribute('fill','currentColor'); n.setAttribute('opacity',werte?.length ? '0.7' : '0.15');
      wellen.append(n);
    }
    letztesModell=m;letztesEnde=ende;
    }
    band.setAttribute('x',bereich.vonTakt/ende*1000); band.setAttribute('y','0');
    band.setAttribute('width',Math.max(0,bereich.bisTakt-bereich.vonTakt)/ende*1000); band.setAttribute('height','100');
    band.setAttribute('fill','currentColor');band.setAttribute('opacity','0.18');
    griffe.forEach((griff,i) => {
      const takt = i ? bereich.bisTakt : bereich.vonTakt;
      griff.style.left = Math.max(0,Math.min(100,takt/ende*100))+'%';
      griff.setAttribute('aria-valuemin','1');griff.setAttribute('aria-valuemax',String(ende+1));
      griff.setAttribute('aria-valuenow',String(takt+1));
      griff.setAttribute('aria-valuetext','Takt '+(takt+1));
    });
  }
  const flaeche=document.getElementById('schnitt-spuren');
  if (flaeche) new MutationObserver(()=>zeichne(true)).observe(flaeche,{childList:true,subtree:true});
  return {zeichne, zieht: () => zugLaeuft};
}
